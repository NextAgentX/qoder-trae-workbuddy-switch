// 用量总览 —— 模型定价管理抽屉。
// 打开时拉取内置 + 用户覆盖价；每行可编辑 displayName 与 4 项单价（USD/百万 tokens），
// 保存走 saveUsageStatsPricing（后端按 modelId upsert 到 pricing.json）。

import { useCallback, useEffect, useState, type CSSProperties } from "react";
import { toast } from "sonner";

import { Switch } from "@/components/ui/switch";
import {
  getUsageStatsPricing,
  saveUsageStatsPricing,
  syncModelsDevPricing,
  type ModelPricing,
} from "@/lib/api/usage-stats";
import { Icon, V4Drawer } from "@/v4/ui";
import { formatDateTime, toErrorMessage } from "./format";

interface UsagePricingDrawerProps {
  open: boolean;
  onClose: () => void;
  /** 定价保存成功后回调：触发用量总览 / 明细按新价表重取（后台刷新，不翻骨架屏）。 */
  onSaved?: () => void;
}

const PRICE_FIELDS: { key: keyof ModelPricing; label: string; hint: string }[] = [
  { key: "inputCostPerMillion", label: "输入", hint: "USD / 百万输入 tokens" },
  { key: "outputCostPerMillion", label: "输出", hint: "USD / 百万输出 tokens" },
  { key: "cacheReadCostPerMillion", label: "缓存读", hint: "USD / 百万缓存读 tokens" },
  { key: "cacheCreationCostPerMillion", label: "缓存写", hint: "USD / 百万缓存写 tokens" },
];

export function UsagePricingDrawer({ open, onClose, onSaved }: UsagePricingDrawerProps) {
  const [rows, setRows] = useState<ModelPricing[]>([]);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // R1-3：models.dev 在线价同步状态；网络失败保留本地价表，错误原因显式展示。
  const [syncing, setSyncing] = useState(false);
  const [lastSync, setLastSync] = useState<{ at: number | null; source: string; error: string | null }>({
    at: null,
    source: "models.dev",
    error: null,
  });
  // 自动同步开关：后端缺省（无 meta）按启用处理，故初始 true；打开抽屉后由后台探测回填真实值。
  const [autoSync, setAutoSync] = useState(true);
  const [autoSyncBusy, setAutoSyncBusy] = useState(false);

  const loadPricing = () => {
    let cancelled = false;
    setLoading(true);
    setError(null);
    getUsageStatsPricing()
      .then((data) => {
        if (!cancelled) setRows(data);
      })
      .catch((e: unknown) => {
        if (!cancelled) setError(toErrorMessage(e));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  };

  // 打开抽屉时后台探测一次同步状态（force=false）：
  // 后端在「已禁用 / 6h 内已同步」时直接 skip 不触网；过期且启用时则顺带完成一次自动同步。
  // 探测失败（demo 只读 / 命令未注册）静默回退，不阻塞定价编辑，手动按钮仍可重试。
  const refreshSyncStatus = useCallback(async () => {
    try {
      const result = await syncModelsDevPricing(false);
      setLastSync({
        at: result.lastSyncAt,
        source: result.source,
        error: result.lastError ?? null,
      });
      if (typeof result.autoSyncEnabled === "boolean") setAutoSync(result.autoSyncEnabled);
    } catch {
      // 后台状态探测失败不打扰用户。
    }
  }, []);

  useEffect(() => {
    if (!open) return;
    return loadPricing();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  useEffect(() => {
    if (!open) return;
    void refreshSyncStatus();
  }, [open, refreshSyncStatus]);

  // 关闭时不渲染遮罩 / 抽屉（V4Drawer 自身不接收 open，需在此早退；也避免关闭态残留 primary 按钮）。
  if (!open) return null;

  const updateRow = (modelId: string, field: keyof ModelPricing, value: string) => {
    setRows((prev) => prev.map((row) => (row.modelId === modelId ? { ...row, [field]: value } : row)));
  };

  const onSave = async () => {
    if (saving || rows.length === 0) return;
    setSaving(true);
    try {
      const result = await saveUsageStatsPricing(rows);
      const repriced = result.repriced ?? 0;
      toast.success(
        repriced > 0
          ? `定价已保存：更新 ${result.updated} 个模型，按新价重算 ${repriced} 条记录`
          : `定价已保存：更新 ${result.updated} 个模型`,
      );
      const fresh = await getUsageStatsPricing();
      setRows(fresh);
      onSaved?.();
    } catch (e) {
      toast.error(`保存定价失败：${toErrorMessage(e)}`);
    } finally {
      setSaving(false);
    }
  };

  // R1-3：拉取 models.dev 目录合并进本地价表；成功后重拉价表并通知用量总览按新价刷新。
  const onSyncModelsDev = async () => {
    if (syncing) return;
    setSyncing(true);
    try {
      const result = await syncModelsDevPricing();
      setLastSync({ at: result.lastSyncAt, source: result.source, error: result.lastError ?? null });
      if (typeof result.autoSyncEnabled === "boolean") setAutoSync(result.autoSyncEnabled);
      if (result.ok) {
        toast.success(
          `已从 ${result.source} 同步：导入 ${result.imported} 个模型，变更 ${result.changed} 个，重算 ${result.repriced ?? 0} 条记录`,
        );
        const fresh = await getUsageStatsPricing();
        setRows(fresh);
        onSaved?.();
      } else {
        toast.error(`models.dev 同步失败：${result.lastError ?? "未知错误"}`);
      }
    } catch (e) {
      const message = toErrorMessage(e);
      setLastSync((prev) => ({ ...prev, error: message }));
      toast.error(`models.dev 同步失败：${message}`);
    } finally {
      setSyncing(false);
    }
  };

  // 自动同步开关：force=false 走后端 skip 路径（命中新鲜度/禁用也会持久化开关选择）；
  // 乐观更新，失败回滚并提示。开启时若后端实际完成了同步（非 skipped），顺带刷新价表。
  const onToggleAutoSync = async (next: boolean) => {
    if (autoSyncBusy) return;
    setAutoSyncBusy(true);
    setAutoSync(next);
    try {
      const result = await syncModelsDevPricing(false, next);
      if (typeof result.autoSyncEnabled === "boolean") setAutoSync(result.autoSyncEnabled);
      setLastSync({ at: result.lastSyncAt, source: result.source, error: result.lastError ?? null });
      if (result.ok && !result.skipped) {
        const fresh = await getUsageStatsPricing();
        setRows(fresh);
        onSaved?.();
      }
    } catch (e) {
      setAutoSync(!next);
      toast.error(`自动同步设置失败：${toErrorMessage(e)}`);
    } finally {
      setAutoSyncBusy(false);
    }
  };

  return (
    <V4Drawer
      title="模型定价管理"
      onClose={onClose}
      wide
      data-role="usage-pricing-drawer"
      footer={
        <div style={{ display: "flex", gap: 8, justifyContent: "flex-end" }}>
          <button type="button" className="btn sm" onClick={onClose} disabled={saving}>
            关闭
          </button>
          <button type="button" className="btn sm primary" onClick={onSave} disabled={saving || loading || rows.length === 0}>
            <Icon name="check" size={13} />
            {saving ? "保存中…" : "保存定价"}
          </button>
        </div>
      }
    >
      <div className="stack" style={{ gap: 10 }}>
        <p className="tiny" style={{ margin: 0 }}>
          单价单位为 <b>USD / 百万 tokens</b>；内置价表可直接修改，保存后覆盖对应 modelId，未保存的修改不会生效。
        </p>

        {/* R1-3：models.dev 在线价同步状态 + 手动触发；离线 / 网络失败保留本地价表。 */}
        <div
          className="toolbar"
          data-role="usage-models-dev-sync"
          style={{ flexWrap: "wrap", gap: 8, alignItems: "center", padding: "8px 10px" }}
        >
          <span className="tiny" style={{ fontWeight: 600 }}>价格目录：{lastSync.source}</span>
          <span className="tiny" style={{ color: "var(--muted-fg)" }}>
            {lastSync.at ? `上次同步 ${formatDateTime(lastSync.at)}` : "尚未在线同步（使用内置价表）"}
          </span>
          <span className="grow" />
          <button
            type="button"
            className="btn sm"
            data-act="usage-models-dev-sync-now"
            onClick={() => void onSyncModelsDev()}
            disabled={syncing || loading}
          >
            <Icon name="refresh" size={13} />
            {syncing ? "同步中…" : "从 models.dev 同步"}
          </button>
        </div>

        {/* 自动同步开关：后端 6h 新鲜度 + autoSyncEnabled 协议；打开抽屉时后台检查一次。 */}
        <div
          className="toolbar"
          data-role="usage-models-dev-auto-sync"
          style={{ flexWrap: "wrap", gap: 8, alignItems: "center", padding: "0 10px 8px" }}
        >
          <Switch
            checked={autoSync}
            disabled={autoSyncBusy || loading}
            onCheckedChange={(checked) => void onToggleAutoSync(checked)}
            aria-label="自动同步 models.dev 价格目录"
          />
          <span className="tiny" style={{ fontWeight: 600 }}>自动同步价格目录</span>
          <span className="tiny" style={{ color: "var(--muted-fg)" }}>
            打开抽屉时检查，6 小时内不重复请求；关闭后仅保留手动同步
          </span>
        </div>
        {lastSync.error ? (
          <div className="notice bad" role="alert" data-role="usage-models-dev-sync-error">
            models.dev 同步失败：{lastSync.error}（本地价表与上次成功同步结果保留不变）
          </div>
        ) : null}

        {loading ? (
          <div className="notice">
            <Icon name="refresh" size={14} /> 正在加载定价…
          </div>
        ) : error ? (
          <div className="notice bad">
            <span>定价加载失败：{error}</span>
            <button type="button" className="btn sm" onClick={loadPricing}>
              重试
            </button>
          </div>
        ) : (
          <div className="stack" style={{ gap: 10 }}>
            {rows.map((row) => (
              <div key={row.modelId} className="card" style={{ padding: 12 }}>
                <div
                  style={{
                    display: "grid",
                    gridTemplateColumns: "minmax(140px,1.2fr) minmax(120px,1fr) repeat(4,minmax(96px,0.8fr))",
                    gap: 8,
                    alignItems: "end",
                  }}
                >
                  <label style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                    <span className="tiny" style={{ fontWeight: 600 }}>模型 ID</span>
                    <input
                      className="mono"
                      value={row.modelId}
                      readOnly
                      style={inputStyle}
                      aria-label={`${row.modelId} 模型 ID`}
                    />
                  </label>
                  <label style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                    <span className="tiny" style={{ fontWeight: 600 }}>显示名称</span>
                    <input
                      value={row.displayName}
                      onChange={(e) => updateRow(row.modelId, "displayName", e.target.value)}
                      style={inputStyle}
                      aria-label={`${row.modelId} 显示名称`}
                    />
                  </label>
                  {PRICE_FIELDS.map((field) => (
                    <label key={field.key} style={{ display: "flex", flexDirection: "column", gap: 4 }} title={field.hint}>
                      <span className="tiny" style={{ fontWeight: 600 }}>{field.label}</span>
                      <input
                        type="number"
                        min={0}
                        step={0.0001}
                        inputMode="decimal"
                        value={row[field.key]}
                        onChange={(e) => updateRow(row.modelId, field.key, e.target.value)}
                        style={inputStyle}
                        aria-label={`${row.modelId} ${field.label}单价`}
                      />
                    </label>
                  ))}
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    </V4Drawer>
  );
}

const inputStyle: CSSProperties = {
  height: 30,
  fontSize: 12,
  borderRadius: 8,
  border: "1px solid var(--border)",
  background: "var(--card-2)",
  color: "var(--foreground)",
  padding: "0 8px",
  width: "100%",
  boxSizing: "border-box",
};
