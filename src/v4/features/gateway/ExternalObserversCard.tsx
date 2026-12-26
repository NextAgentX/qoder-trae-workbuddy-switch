/**
 * 外部 Observer 配置卡（`store_dir/observers.json`）：对 name / command / args /
 * timeoutMs / enabled 增删改，并可编辑共享池参数（worker 数 / 队列容量 / 最大重试次数 /
 * 退避基数 ms）。后端在 gateway `observability` 内完成校验（名称唯一、禁内置保留名、超时
 * 下限、池参数上下限）与注册表 reload；本卡只做表单态与保存载荷。
 */
import { useEffect, useState } from "react";
import { toast } from "sonner";

import {
  listExternalObservers,
  saveExternalObservers,
  type ExternalObserverConfig,
  type ExternalObserverPoolConfig,
  type ObserverStatsSnapshot,
} from "@/lib/api/external-observers";

import { argsToText, parseArgsText } from "./args-tokenizer";

/** 单条 Observer 编辑行（args / timeout 用文本承载，保存时折叠为数组 / 整数）。 */
interface ObserverRow {
  id: string;
  name: string;
  command: string;
  argsText: string;
  timeoutText: string;
  enabled: boolean;
}

/** 共享池参数编辑态（文本承载，保存时折叠为可选整数）。 */
interface PoolRow {
  workersText: string;
  queueCapacityText: string;
  maxAttemptsText: string;
  backoffBaseText: string;
}

/** core 缺省超时（ms）；与 gateway observability `default_observer_timeout_ms` 对齐。 */
const DEFAULT_TIMEOUT_MS = 500;
/** core 超时下限（ms），与 `EXTERNAL_OBSERVER_MIN_TIMEOUT_MS` 对齐。 */
const MIN_TIMEOUT_MS = 50;

// 池参数默认值 / 上下限，与 gateway `normalize_external_observer_pool` 对齐。
const DEFAULT_QUEUE_CAPACITY = 256;
const DEFAULT_MAX_ATTEMPTS = 3;
const DEFAULT_BACKOFF_BASE_MS = 20;
const POOL_MIN_WORKERS = 1;
const POOL_MAX_WORKERS = 16;
const POOL_MIN_QUEUE_CAPACITY = 1;
const POOL_MAX_QUEUE_CAPACITY = 4096;
const POOL_MIN_MAX_ATTEMPTS = 1;
const POOL_MAX_MAX_ATTEMPTS = 10;
const POOL_MIN_BACKOFF_BASE_MS = 0;
const POOL_MAX_BACKOFF_BASE_MS = 5000;

/** 空统计快照（初始态 / 缺省回填）。 */
const ZERO_STATS: ObserverStatsSnapshot = {
  totals: { sent: 0, failed: 0, dropped: 0, retried: 0 },
  observers: [],
};

function blankPool(): PoolRow {
  return {
    workersText: "",
    queueCapacityText: String(DEFAULT_QUEUE_CAPACITY),
    maxAttemptsText: String(DEFAULT_MAX_ATTEMPTS),
    backoffBaseText: String(DEFAULT_BACKOFF_BASE_MS),
  };
}

function poolRowFromConfig(pool: ExternalObserverPoolConfig | undefined): PoolRow {
  const fallback = blankPool();
  return {
    workersText: pool?.workers == null ? "" : String(pool.workers),
    queueCapacityText: pool?.queueCapacity == null ? fallback.queueCapacityText : String(pool.queueCapacity),
    maxAttemptsText: pool?.maxAttempts == null ? fallback.maxAttemptsText : String(pool.maxAttempts),
    backoffBaseText: pool?.backoffBaseMs == null ? fallback.backoffBaseText : String(pool.backoffBaseMs),
  };
}

/** 解析单个池整数字段；空串返回 `null`（缺省），非整数返回 `NaN`。 */
function poolInt(text: string): number | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  const value = Number(trimmed);
  return Number.isInteger(value) ? value : NaN;
}

/** 校验并折叠池参数；越界 / 非整数返回中文错误。 */
function resolvePool(row: PoolRow): { pool: ExternalObserverPoolConfig; error?: string } {
  const pool: ExternalObserverPoolConfig = {};
  const workers = poolInt(row.workersText);
  if (workers != null) {
    if (Number.isNaN(workers) || workers < POOL_MIN_WORKERS || workers > POOL_MAX_WORKERS) {
      return { pool, error: `worker 数须为 ${POOL_MIN_WORKERS}..=${POOL_MAX_WORKERS} 的整数` };
    }
    pool.workers = workers;
  }
  const queueCapacity = poolInt(row.queueCapacityText);
  if (queueCapacity == null || Number.isNaN(queueCapacity) || queueCapacity < POOL_MIN_QUEUE_CAPACITY || queueCapacity > POOL_MAX_QUEUE_CAPACITY) {
    return { pool, error: `队列容量须为 ${POOL_MIN_QUEUE_CAPACITY}..=${POOL_MAX_QUEUE_CAPACITY} 的整数` };
  }
  pool.queueCapacity = queueCapacity;
  const maxAttempts = poolInt(row.maxAttemptsText);
  if (maxAttempts == null || Number.isNaN(maxAttempts) || maxAttempts < POOL_MIN_MAX_ATTEMPTS || maxAttempts > POOL_MAX_MAX_ATTEMPTS) {
    return { pool, error: `最大重试次数须为 ${POOL_MIN_MAX_ATTEMPTS}..=${POOL_MAX_MAX_ATTEMPTS} 的整数` };
  }
  pool.maxAttempts = maxAttempts;
  const backoffBaseMs = poolInt(row.backoffBaseText);
  if (backoffBaseMs == null || Number.isNaN(backoffBaseMs) || backoffBaseMs < POOL_MIN_BACKOFF_BASE_MS || backoffBaseMs > POOL_MAX_BACKOFF_BASE_MS) {
    return { pool, error: `退避基数须为 ${POOL_MIN_BACKOFF_BASE_MS}..=${POOL_MAX_BACKOFF_BASE_MS} 的整数（ms）` };
  }
  pool.backoffBaseMs = backoffBaseMs;
  return { pool };
}

let rowSeq = 0;
function blankRow(): ObserverRow {
  rowSeq += 1;
  return {
    id: `observer-${Date.now().toString(36)}-${rowSeq}`,
    name: "",
    command: "",
    argsText: "",
    timeoutText: String(DEFAULT_TIMEOUT_MS),
    enabled: true,
  };
}

function rowFromConfig(cfg: ExternalObserverConfig): ObserverRow {
  return {
    id: `observer-${cfg.name}`,
    name: cfg.name,
    command: cfg.command,
    argsText: argsToText(cfg.args ?? []),
    timeoutText: String(cfg.timeoutMs ?? DEFAULT_TIMEOUT_MS),
    enabled: cfg.enabled,
  };
}

export function ExternalObserversCard({
  busy,
  guardWrite,
  setBusy,
}: {
  busy: boolean;
  guardWrite: () => boolean;
  setBusy: (b: boolean) => void;
}) {
  const [rows, setRows] = useState<ObserverRow[]>([]);
  const [pool, setPool] = useState<PoolRow>(blankPool);
  const [stats, setStats] = useState<ObserverStatsSnapshot>(ZERO_STATS);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");

  async function load() {
    setLoading(true);
    try {
      const result = await listExternalObservers();
      setRows(result.observers.map(rowFromConfig));
      setPool(poolRowFromConfig(result.pool));
      setStats(result.stats ?? ZERO_STATS);
      setError("");
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      setError(message);
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    void load();
  }, []);

  function updateRow(id: string, patch: Partial<ObserverRow>) {
    setRows((current) => current.map((row) => (row.id === id ? { ...row, ...patch } : row)));
  }

  function updatePool(patch: Partial<PoolRow>) {
    setPool((current) => ({ ...current, ...patch }));
  }

  function addRow() {
    setRows((current) => [...current, blankRow()]);
  }

  function removeRow(id: string) {
    setRows((current) => current.filter((row) => row.id !== id));
  }

  async function save() {
    if (!guardWrite() || busy) return;
    const observers: ExternalObserverConfig[] = [];
    for (const row of rows) {
      const name = row.name.trim();
      const command = row.command.trim();
      if (!name || !command) {
        const message = "名称与命令都不能为空（或删除该空行）";
        setError(message);
        toast(`保存失败：${message}`);
        return;
      }
      const timeout = Number(row.timeoutText.trim());
      if (!Number.isInteger(timeout) || timeout < MIN_TIMEOUT_MS) {
        const message = `超时不能小于 ${MIN_TIMEOUT_MS} ms`;
        setError(message);
        toast(`保存失败：${message}`);
        return;
      }
      let args: string[];
      try {
        args = parseArgsText(row.argsText);
      } catch (e) {
        const message = e instanceof Error ? e.message : "参数解析失败";
        setError("参数：" + message + '（含空格的参数请用引号包裹，如 "a b"）');
        toast(`保存失败：${message}`);
        return;
      }
      observers.push({
        name,
        command,
        args,
        timeoutMs: timeout,
        enabled: row.enabled,
      });
    }
    const resolvedPool = resolvePool(pool);
    if (resolvedPool.error) {
      setError(resolvedPool.error);
      toast(`保存失败：${resolvedPool.error}`);
      return;
    }
    setBusy(true);
    try {
      const result = await saveExternalObservers(observers, resolvedPool.pool);
      setRows(result.observers.map(rowFromConfig));
      setPool(poolRowFromConfig(result.pool));
      setStats(result.stats ?? ZERO_STATS);
      setError("");
      toast("Observer 配置已保存");
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      setError(message);
      toast(`保存失败：${message}`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card" data-role="external-observers-card">
      <div className="card-head">
        <h3>外部 Observer</h3>
        <span className="card-sub">observers.json · 名称 / 命令 / 参数 / 超时（ms）/ 启用；保存后后端自动 reload</span>
        <span className="grow" />
        <button
          type="button"
          className="btn sm"
          data-act="add-external-observer"
          onClick={addRow}
        >
          新增 Observer
        </button>
        <button
          type="button"
          className="btn sm primary"
          data-write=""
          data-act="save-external-observers"
          disabled={busy || loading}
          onClick={() => void save()}
        >
          {busy ? "保存中…" : "保存配置"}
        </button>
      </div>

      {loading ? (
        <div className="tiny" data-role="external-observers-loading">读取中…</div>
      ) : (
        <>
          <div className="stack" style={{ gap: 8 }}>
            {rows.length === 0 ? (
              <div className="tiny" data-role="external-observers-empty">暂无 Observer 配置，点击「新增 Observer」添加。</div>
            ) : (
              rows.map((row) => (
                <div
                  key={row.id}
                  className="grid cols-2"
                  data-role="external-observer-row"
                  style={{ gap: 8, alignItems: "center" }}
                >
                  <label className="field">
                    <span>名称</span>
                    <input
                      data-role="external-observer-name"
                      value={row.name}
                      placeholder="Observer 名称（唯一）"
                      onChange={(e) => updateRow(row.id, { name: e.target.value })}
                    />
                  </label>
                  <label className="field">
                    <span>命令</span>
                    <input
                      data-role="external-observer-command"
                      value={row.command}
                      placeholder="可执行命令（PATH 查找或绝对路径）"
                      onChange={(e) => updateRow(row.id, { command: e.target.value })}
                    />
                  </label>
                  <label className="field">
                    <span>参数（空格分隔，含空格请加引号）</span>
                    <input
                      data-role="external-observer-args"
                      value={row.argsText}
                      placeholder='arg1 "a b" --flag="x y"'
                      onChange={(e) => updateRow(row.id, { argsText: e.target.value })}
                    />
                  </label>
                  <label className="field">
                    <span>超时（ms）</span>
                    <input
                      data-role="external-observer-timeout"
                      inputMode="numeric"
                      value={row.timeoutText}
                      onChange={(e) => updateRow(row.id, { timeoutText: e.target.value })}
                    />
                  </label>
                  <label className="field" style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                    <input
                      type="checkbox"
                      data-role="external-observer-enabled"
                      checked={row.enabled}
                      onChange={(e) => updateRow(row.id, { enabled: e.target.checked })}
                    />
                    <span>启用</span>
                  </label>
                  <div style={{ textAlign: "right" }}>
                    <button
                      type="button"
                      className="btn sm ghost"
                      data-act={`remove-external-observer|${row.id}`}
                      data-role="external-observer-remove"
                      onClick={() => removeRow(row.id)}
                    >
                      删除
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>

          <div
            className="tiny"
            data-testid="external-observer-stats"
            data-role="external-observer-stats"
            style={{ marginTop: 12 }}
          >
            运行期计数：发送 {stats.totals.sent} · 失败 {stats.totals.failed} · 丢弃 {stats.totals.dropped} · 重试 {stats.totals.retried}
            {stats.observers.length > 0 ? (
              <span>
                （{stats.observers.map((o) => `${o.name} ${o.sent}/${o.failed}/${o.dropped}/${o.retried}`).join("，")}）
              </span>
            ) : null}
          </div>

          <fieldset className="stack" style={{ gap: 8, marginTop: 12, border: "1px solid var(--border, #e5e7eb)", borderRadius: 8, padding: 10 }}>
            <legend className="tiny">共享池参数（留空 worker 数表示按可用并行度自动）</legend>
            <div className="grid cols-2" style={{ gap: 8 }}>
              <label className="field">
                <span>worker 数（1–16，留空自动）</span>
                <input
                  data-role="external-observer-pool-workers"
                  inputMode="numeric"
                  value={pool.workersText}
                  placeholder="自动（2–4）"
                  onChange={(e) => updatePool({ workersText: e.target.value })}
                />
              </label>
              <label className="field">
                <span>队列容量（1–4096）</span>
                <input
                  data-role="external-observer-pool-queue-capacity"
                  inputMode="numeric"
                  value={pool.queueCapacityText}
                  onChange={(e) => updatePool({ queueCapacityText: e.target.value })}
                />
              </label>
              <label className="field">
                <span>最大重试次数（1–10）</span>
                <input
                  data-role="external-observer-pool-max-attempts"
                  inputMode="numeric"
                  value={pool.maxAttemptsText}
                  onChange={(e) => updatePool({ maxAttemptsText: e.target.value })}
                />
              </label>
              <label className="field">
                <span>退避基数（ms，0–5000）</span>
                <input
                  data-role="external-observer-pool-backoff-base"
                  inputMode="numeric"
                  value={pool.backoffBaseText}
                  onChange={(e) => updatePool({ backoffBaseText: e.target.value })}
                />
              </label>
            </div>
          </fieldset>
        </>
      )}

      {error ? <div className="notice bad" role="alert" data-role="external-observers-error">{error}</div> : null}
    </section>
  );
}
