// R6-4 · 本机 CLI 配置 opt-in 导入面板。
//
// 合规口径（与 core `local_cli_import` 一致）：
// - 不自动预览：用户点「预览本机 CLI 配置」才读取对应来源；
// - 只读：导入只落既有 Provider 台账，不修改任何 CLI 文件；
// - 脱敏：界面只展示掩码 key，明文不下发前端；
// - 失败降级：单源缺失 / 损坏不影响其它来源；阻断来源（agy）只展示规则出处与替代，
//   不提供导入入口。
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";

import { asError } from "@/lib/api/client";
import {
  getLocalCliAutoSync,
  importLocalCliProviders,
  previewLocalCliProviders,
  runLocalCliAutoSync,
  saveLocalCliAutoSync,
  type LocalCliAutoSyncRunResult,
  type LocalCliAutoSyncStatus,
  type LocalCliCandidate,
  type LocalCliSourcePreview,
} from "@/lib/api/local-import";
import {
  PROVIDERS_IMPORT_SOURCES,
  applyProvidersImport,
  previewProvidersImport,
  type ProvidersImportApplyResult,
  type ProvidersImportCandidate,
  type ProvidersImportSourcePreview,
} from "@/lib/api/providers-import";
import { Icon, SectionCard } from "../../ui";

const STATUS_LABEL: Record<string, string> = {
  ok: "可导入",
  not_found: "未找到",
  empty: "无候选",
  parse_error: "解析失败",
  blocked: "已阻断",
};

const IMPORT_SOURCE_LABEL: Record<string, string> = {
  ok: "可导入",
  not_found: "未找到",
  empty: "无候选",
  parse_error: "解析失败",
};

interface LocalCliImportPanelProps {
  /** 导入成功后刷新上层供应商列表（由 ProvidersTab 传入 load({ silent: true })）。 */
  onImported?: () => void;
}

export function LocalCliImportPanel({ onImported }: LocalCliImportPanelProps) {
  const [loading, setLoading] = useState(false);
  const [sources, setSources] = useState<LocalCliSourcePreview[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<Record<string, Set<string>>>({});
  const [importing, setImporting] = useState<string | null>(null);

  // R8 · 后台自动同步（开关 / 周期 / 上次状态 / 最近一次手动结果）。
  const [syncStatus, setSyncStatus] = useState<LocalCliAutoSyncStatus | null>(null);
  const [syncResult, setSyncResult] = useState<LocalCliAutoSyncRunResult | null>(null);
  const [syncError, setSyncError] = useState<string | null>(null);
  const [syncBusy, setSyncBusy] = useState(false);

  // P6 · 其它应用供应商导入（cc-switch / claude-code / codex / alma / clipboard / link）。
  // 同样 opt-in：不自动预览；clipboard / link 的文本由用户在本面板显式粘贴（不自动读系统剪贴板）。
  const [importSource, setImportSource] = useState<string>(PROVIDERS_IMPORT_SOURCES[0].source);
  const [importText, setImportText] = useState("");
  const [importLoading, setImportLoading] = useState(false);
  const [importError, setImportError] = useState<string | null>(null);
  const [importPreview, setImportPreview] = useState<ProvidersImportSourcePreview | null>(null);
  const [importSelected, setImportSelected] = useState<Set<string>>(new Set());
  const [importApplying, setImportApplying] = useState(false);
  const [importApplyResult, setImportApplyResult] = useState<ProvidersImportApplyResult | null>(null);

  const loadSyncStatus = useCallback(async () => {
    try {
      setSyncError(null);
      setSyncStatus(await getLocalCliAutoSync());
    } catch (reason) {
      setSyncError(asError(reason));
    }
  }, []);

  useEffect(() => {
    void loadSyncStatus();
  }, [loadSyncStatus]);

  const onToggleSync = useCallback(
    async (enabled: boolean) => {
      setSyncBusy(true);
      setSyncError(null);
      try {
        const interval = syncStatus?.config.intervalMinutes ?? 5;
        setSyncStatus(await saveLocalCliAutoSync(enabled, interval));
      } catch (reason) {
        setSyncError(asError(reason));
      } finally {
        setSyncBusy(false);
      }
    },
    [syncStatus],
  );

  const onIntervalChange = useCallback(
    async (minutes: number) => {
      setSyncBusy(true);
      setSyncError(null);
      try {
        setSyncStatus(await saveLocalCliAutoSync(syncStatus?.config.enabled ?? false, minutes));
      } catch (reason) {
        setSyncError(asError(reason));
      } finally {
        setSyncBusy(false);
      }
    },
    [syncStatus],
  );

  const onRunSync = useCallback(async () => {
    setSyncBusy(true);
    setSyncError(null);
    try {
      const result = await runLocalCliAutoSync();
      setSyncResult(result);
      setSyncStatus(await getLocalCliAutoSync());
    } catch (reason) {
      setSyncError(asError(reason));
    } finally {
      setSyncBusy(false);
    }
  }, []);

  const onPreview = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const result = await previewLocalCliProviders();
      setSources(result.sources ?? []);
      setSelected({});
    } catch (reason) {
      setError(asError(reason));
    } finally {
      setLoading(false);
    }
  }, []);

  const toggleCandidate = useCallback((source: string, id: string) => {
    setSelected((prev) => {
      const next = new Set(prev[source] ?? []);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return { ...prev, [source]: next };
    });
  }, []);

  const onImport = useCallback(
    async (source: string) => {
      const ids = Array.from(selected[source] ?? []);
      if (ids.length === 0 || importing) return;
      setImporting(source);
      try {
        const result = await importLocalCliProviders(source, ids);
        if (result.imported.length > 0) {
          toast.success(`已导入 ${result.imported.length} 个供应商`);
        }
        if (result.skipped.length > 0) {
          toast.info(
            `${result.skipped.length} 个候选未导入：${result.skipped
              .map((item) => item.reason)
              .join("；")}`,
          );
        }
        onImported?.();
      } catch (reason) {
        toast.error(`导入失败：${asError(reason)}`);
      } finally {
        setImporting(null);
      }
    },
    [importing, onImported, selected],
  );

  const formatSyncTs = (ms: number): string => {
    if (!ms || ms <= 0) return "—";
    return new Date(ms).toLocaleString();
  };

  const importSourceOption =
    PROVIDERS_IMPORT_SOURCES.find((option) => option.source === importSource) ??
    PROVIDERS_IMPORT_SOURCES[0];

  const onImportSourceChange = useCallback((next: string) => {
    setImportSource(next);
    // 切换来源后清空旧来源的预览 / 勾选 / 应用结果，避免串源误应用。
    setImportPreview(null);
    setImportSelected(new Set());
    setImportError(null);
    setImportApplyResult(null);
  }, []);

  const onProvidersImportPreview = useCallback(async () => {
    setImportLoading(true);
    setImportError(null);
    setImportApplyResult(null);
    try {
      const text = importSourceOption.needsText ? importText : undefined;
      const result = await previewProvidersImport(importSource, text);
      setImportPreview(result);
      setImportSelected(new Set());
    } catch (reason) {
      setImportError(asError(reason));
      setImportPreview(null);
      setImportSelected(new Set());
    } finally {
      setImportLoading(false);
    }
  }, [importSource, importSourceOption.needsText, importText]);

  const toggleImportCandidate = useCallback((id: string) => {
    setImportSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  const onProvidersImportApply = useCallback(async () => {
    if (!importPreview) return;
    const ids = Array.from(importSelected);
    if (ids.length === 0 || importApplying) return;
    setImportApplying(true);
    setImportError(null);
    try {
      const text = importSourceOption.needsText ? importText : undefined;
      const result = await applyProvidersImport(importPreview.source, ids, text);
      setImportApplyResult(result);
      if (result.imported.length > 0) {
        toast.success(`已导入 ${result.imported.length} 个供应商`);
        // 已写入台账的候选从预览列表移除，避免重复勾选；冲突 / 未找到项保留在 skipped 中。
        const importedIds = new Set(result.imported.map((item) => item.id));
        setImportPreview((prev) =>
          prev
            ? { ...prev, candidates: prev.candidates.filter((item) => !importedIds.has(item.id)) }
            : prev,
        );
        setImportSelected(new Set());
        onImported?.();
      }
      if (result.skipped.length > 0) {
        toast.info(
          `${result.skipped.length} 个候选未导入：${result.skipped
            .map((item) => item.reason)
            .join("；")}`,
        );
      }
    } catch (reason) {
      setImportError(asError(reason));
    } finally {
      setImportApplying(false);
    }
  }, [importApplying, importPreview, importSelected, importSourceOption.needsText, importText, onImported]);

  const renderImportCandidate = (candidate: ProvidersImportCandidate) => {
    const checked = importSelected.has(candidate.id);
    return (
      <label
        key={candidate.id}
        className="pv-local-cli-row"
        data-role="providers-import-candidate"
        data-candidate-id={candidate.id}
      >
        <input
          type="checkbox"
          aria-label={`选择导入 ${candidate.name}`}
          checked={checked}
          onChange={() => toggleImportCandidate(candidate.id)}
        />
        <span className="grow" />
        <span className="pv-local-cli-name">{candidate.name}</span>
        <span className="pv-local-cli-url">{candidate.baseUrl}</span>
        <span className="chip">{candidate.apiFormat}</span>
        <span className="pv-local-cli-key">{candidate.apiKeyMasked}</span>
        {candidate.models.length > 0 ? (
          <span className="tiny">{candidate.models.join(", ")}</span>
        ) : null}
        {candidate.from ? <span className="tiny">{candidate.from}</span> : null}
      </label>
    );
  };

  const renderProvidersImportBlock = () => {
    const selectedCount = importSelected.size;
    const previewStatus = importPreview
      ? (IMPORT_SOURCE_LABEL[importPreview.status] ?? importPreview.status)
      : "";
    return (
      <div className="pv-local-cli-sync" data-role="providers-import">
        <div className="pv-local-cli-head">
          <strong>从其它应用导入供应商</strong>
          <span className="tiny">
            只读来源 / 只写 Provider 台账（id 冲突跳过并报告），不写授权账号，不修改源文件
          </span>
        </div>
        <div className="pv-local-cli-head">
          <select
            aria-label="供应商导入来源"
            data-testid="providers-import-source"
            value={importSource}
            disabled={importLoading || importApplying}
            onChange={(event) => onImportSourceChange(event.target.value)}
          >
            {PROVIDERS_IMPORT_SOURCES.map((option) => (
              <option key={option.source} value={option.source}>
                {option.label}
              </option>
            ))}
          </select>
          <button
            type="button"
            className="btn sm"
            data-testid="providers-import-preview"
            disabled={importLoading || importApplying}
            onClick={() => void onProvidersImportPreview()}
          >
            <Icon name="refresh" size={13} />
            {importLoading ? "预览中…" : "预览该来源"}
          </button>
        </div>
        <p className="tiny" data-testid="providers-import-hint">
          {importSourceOption.hint}
        </p>
        {importSourceOption.needsText ? (
          <textarea
            aria-label="粘贴导入内容"
            data-testid="providers-import-text"
            className="pv-local-cli-paste"
            rows={3}
            value={importText}
            disabled={importLoading || importApplying}
            placeholder={importSourceOption.placeholder}
            onChange={(event) => setImportText(event.target.value)}
          />
        ) : null}

        {importError ? <div className="notice" role="alert">{importError}</div> : null}

        {importPreview ? (
          <div
            className="notice"
            data-role="providers-import-result"
            data-source={importPreview.source}
            data-status={importPreview.status}
          >
            <div className="pv-local-cli-head">
              <strong>{importPreview.label}</strong>
              <span className="chip">{previewStatus}</span>
              {importPreview.path ? <span className="tiny">{importPreview.path}</span> : null}
              <span className="grow" />
              {importPreview.status === "ok" && importPreview.candidates.length > 0 ? (
                <button
                  type="button"
                  className="btn sm"
                  disabled={selectedCount === 0 || importApplying}
                  onClick={() => void onProvidersImportApply()}
                >
                  <Icon name="plus" size={13} />
                  应用所选{selectedCount > 0 ? `（${selectedCount}）` : ""}
                </button>
              ) : null}
            </div>

            {importPreview.status === "not_found" ? (
              <p className="tiny">
                未检测到配置文件{importPreview.path ? `（${importPreview.path}）` : ""}。
              </p>
            ) : importPreview.status === "empty" ? (
              <p className="tiny">
                {importPreview.error
                  ? importPreview.error
                  : "没有可导入的候选（详见下方跳过原因）。"}
              </p>
            ) : importPreview.status === "parse_error" ? (
              <p className="tiny">解析失败：{importPreview.error ?? "未知错误"}</p>
            ) : null}

            {importPreview.candidates.length > 0 ? (
              <div className="pv-local-cli-list">
                {importPreview.candidates.map(renderImportCandidate)}
              </div>
            ) : null}

            {importPreview.skipped.length > 0 ? (
              <ul className="pv-local-cli-skipped tiny" data-role="providers-import-skipped-list">
                {importPreview.skipped.map((item, index) => (
                  <li
                    key={`${item.name ?? "item"}-${index}`}
                    data-role="providers-import-skipped"
                    data-reason={item.reason}
                  >
                    <span className="pv-local-cli-name">{item.name ?? "—"}</span>
                    <span className="pv-local-cli-key">{item.reason}</span>
                  </li>
                ))}
              </ul>
            ) : null}
          </div>
        ) : (
          <p className="tiny" data-testid="providers-import-placeholder">
            选择来源后点击「预览该来源」：支持 CC Switch / Claude Code / Codex / Alma 本机配置，以及粘贴剪贴板内容或导入链接；不会自动读取系统剪贴板。
          </p>
        )}

        {importApplyResult ? (
          <p className="tiny" data-testid="providers-import-apply-summary">
            已应用：导入 {importApplyResult.imported.length} 个
            {importApplyResult.skipped.length > 0
              ? `，跳过 ${importApplyResult.skipped.length} 个（${importApplyResult.skipped
                  .map((item) => item.reason)
                  .join("；")}）`
              : ""}
          </p>
        ) : null}
      </div>
    );
  };

  const renderSyncBlock = () => {
    const enabled = syncStatus?.config.enabled ?? false;
    const interval = syncStatus?.config.intervalMinutes ?? 5;
    const lastChecked = syncStatus?.state.lastCheckedAt ?? 0;
    const lastSynced = syncStatus?.state.lastSyncedAt ?? 0;
    // 优先本轮手动结果；否则回显后端保存的上一轮脱敏汇总（刷新后仍可见）。
    const lastResult = syncResult ?? syncStatus?.state.lastResult ?? null;
    const importedCount = lastResult?.importedCount ?? 0;
    const skippedCount = lastResult?.skippedCount ?? 0;
    return (
      <div className="pv-local-cli-sync" data-role="local-cli-auto-sync">
        <div className="pv-local-cli-head">
          <strong>后台自动同步</strong>
          <label className="pv-local-cli-sync-toggle">
            <input
              type="checkbox"
              data-testid="local-cli-auto-sync-toggle"
              checked={enabled}
              disabled={syncBusy}
              onChange={(event) => void onToggleSync(event.target.checked)}
            />
            开启
          </label>
          <label htmlFor="local-cli-auto-sync-interval">同步间隔</label>
          <select
            id="local-cli-auto-sync-interval"
            data-testid="local-cli-auto-sync-interval"
            value={interval}
            disabled={!enabled || syncBusy}
            onChange={(event) => void onIntervalChange(Number(event.target.value))}
          >
            {[1, 5, 15, 30, 60].map((minutes) => (
              <option key={minutes} value={minutes}>
                每 {minutes} 分钟
              </option>
            ))}
          </select>
          <button
            type="button"
            className="btn sm"
            data-testid="local-cli-auto-sync-run"
            disabled={syncBusy}
            onClick={() => void onRunSync()}
          >
            立即同步
          </button>
        </div>
        <p className="tiny" data-testid="local-cli-auto-sync-status">
          最近检查：{formatSyncTs(lastChecked)}；最近同步：{formatSyncTs(lastSynced)}
          {lastResult ? `；上次导入 ${importedCount} 个，跳过 ${skippedCount} 个` : ""}
        </p>
        <p className="tiny">
          默认关闭；开启后定时只读本机 CLI 配置（codebuddy / omp / grokbuild），不读取登录态或 agy；
          仅更新供应商池，不删除已有条目。
        </p>
        {syncError ? <div className="notice" role="alert">{syncError}</div> : null}
      </div>
    );
  };

  const renderCandidate = (source: string, candidate: LocalCliCandidate) => {
    const checked = (selected[source] ?? new Set<string>()).has(candidate.id);
    return (
      <label
        key={candidate.id}
        className="pv-local-cli-row"
        data-role="local-cli-candidate"
      >
        <input
          type="checkbox"
          aria-label={`选择 ${candidate.name}`}
          checked={checked}
          onChange={() => toggleCandidate(source, candidate.id)}
        />
        <span className="grow" />
        <span className="pv-local-cli-name">{candidate.name}</span>
        <span className="pv-local-cli-url">{candidate.baseUrl}</span>
        <span className="chip">{candidate.apiFormat}</span>
        <span className="pv-local-cli-key">{candidate.apiKeyMasked}</span>
        {candidate.models.length > 0 ? (
          <span className="tiny">{candidate.models.join(", ")}</span>
        ) : null}
      </label>
    );
  };

  const renderSource = (source: LocalCliSourcePreview) => {
    const status = STATUS_LABEL[source.status] ?? source.status;
    const checkedCount = (selected[source.source] ?? new Set<string>()).size;

    if (source.status === "blocked") {
      return (
        <div className="notice" data-role="local-cli-source" data-source={source.source} key={source.source}>
          <div className="pv-local-cli-head">
            <strong>{source.label}</strong>
            <span className="chip" data-tone="warn">{status}</span>
          </div>
          <p className="tiny">{source.error}</p>
          {source.evidence && source.evidence.length > 0 ? (
            <ul className="pv-local-cli-evidence tiny">
              {source.evidence.map((ref) => (
                <li key={ref}>{ref}</li>
              ))}
            </ul>
          ) : null}
          {source.alternative ? <p className="tiny">{source.alternative}</p> : null}
        </div>
      );
    }

    return (
      <div className="notice" data-role="local-cli-source" data-source={source.source} key={source.source}>
        <div className="pv-local-cli-head">
          <strong>{source.label}</strong>
          <span className="chip">{status}</span>
          {source.path ? <span className="tiny">{source.path}</span> : null}
          <span className="grow" />
          {source.status === "ok" ? (
            <button
              type="button"
              className="btn sm"
              disabled={checkedCount === 0 || importing === source.source}
              onClick={() => void onImport(source.source)}
            >
              <Icon name="plus" size={13} />
              导入所选{checkedCount > 0 ? `（${checkedCount}）` : ""}
            </button>
          ) : null}
        </div>

        {source.status === "not_found" ? (
          <p className="tiny">未检测到本机配置文件{source.path ? `（${source.path}）` : ""}。</p>
        ) : source.status === "empty" ? (
          <p className="tiny">已找到配置，但没有可导入的候选。</p>
        ) : source.status === "parse_error" ? (
          <p className="tiny">配置解析失败：{source.error ?? "未知错误"}</p>
        ) : null}

        {source.status === "ok" && source.candidates.length > 0 ? (
          <div className="pv-local-cli-list">{source.candidates.map((c) => renderCandidate(source.source, c))}</div>
        ) : null}

        {source.skipped && source.skipped.length > 0 ? (
          <ul className="pv-local-cli-skipped tiny" data-role="local-cli-skipped-list">
            {source.skipped.map((item) => (
              <li key={item.name} data-role="local-cli-skipped" data-reason={item.reason}>
                <span className="pv-local-cli-name">{item.name}</span>
                <span className="pv-local-cli-key">{item.reason}</span>
              </li>
            ))}
          </ul>
        ) : null}
      </div>
    );
  };

  return (
    <SectionCard
      role="pv-local-cli"
      title="从本机 CLI 配置导入"
      subtitle="读取本机 CLI 的既有配置（只读、不修改原文件），按勾选导入为普通供应商；密钥仅在台账中保存，界面只显示掩码"
      actions={
        <button
          type="button"
          className="btn sm"
          onClick={() => void onPreview()}
          disabled={loading}
        >
          <Icon name="refresh" size={13} />
          {loading ? "预览中…" : "预览本机 CLI 配置"}
        </button>
      }
    >
      {renderSyncBlock()}
      {error ? <div className="notice" role="alert">{error}</div> : null}
      {sources === null ? (
        <p className="tiny">点击「预览本机 CLI 配置」后，在这里查看 CodeBuddy CLI / omp / Grok Build 的可导入项。</p>
      ) : (
        <div className="pv-local-cli-sources">{sources.map(renderSource)}</div>
      )}
      {renderProvidersImportBlock()}
    </SectionCard>
  );
}
