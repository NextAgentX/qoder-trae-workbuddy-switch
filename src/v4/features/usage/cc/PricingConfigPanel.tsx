// 定价配置面板：新增 / 编辑 / 删除 / 批量保存 + models.dev 在线自动同步 + 模型选择器。
// 对应 cc-switch PricingConfigPanel / PricingEditModal / ModelsDevAutoSyncPanel / ModelsDevPickerDialog。
import { useEffect, useMemo, useState } from "react";
import { Plus, Pencil, Trash2, RefreshCw, CloudDownload, Check, Search, Database, Globe } from "lucide-react";
import type { ModelPricing, ModelsDevCatalogModel, ModelsDevCatalogProvider, ModelsDevSyncConfig } from "./types";
import {
  deleteModelPricing,
  fetchModelsDevCatalog,
  getModelsDevSyncConfig,
  getUsageStatsPricing,
  recordModelsDevSyncResult,
  saveModelsDevSyncConfig,
  saveUsageStatsPricing,
  syncModelsDevPricing,
} from "./api";
import { useAsync } from "./useUsageData";
import { Field, Modal, Spinner, type NotifyFn } from "./ui-kit";
import { formatDateTime } from "./logic";
import { ModelsDevImportDialog } from "./ModelsDevImportDialog";
import {
  DEFAULT_CONFIG_VISIBLE_ROWS,
  MAX_CONFIG_VISIBLE_ROWS,
  isNonNegativeDecimalString,
  modelsDevDefaultHint,
  modelsDevTruncatedHint,
  pricingSavedToast,
  selectVisibleRows,
} from "./pricing";

const EMPTY_PRICING: ModelPricing = {
  modelId: "",
  displayName: "",
  inputCostPerMillion: "0",
  outputCostPerMillion: "0",
  cacheReadCostPerMillion: "0",
  cacheCreationCostPerMillion: "0",
};

const DEFAULT_MODELS_DEV_CONFIG: ModelsDevSyncConfig = {
  autoSyncEnabled: true,
  includeCommonModels: true,
  selectedModelKeys: [],
  excludedCommonModelKeys: [],
  lastSyncAt: null,
  lastSyncError: null,
};

/* ── 编辑弹窗 ── */

const PRICE_FIELDS: Array<keyof ModelPricing> = [
  "inputCostPerMillion",
  "outputCostPerMillion",
  "cacheReadCostPerMillion",
  "cacheCreationCostPerMillion",
];

function PricingEditModal({
  initial,
  open,
  onClose,
  onSave,
  onImported,
  notify,
}: {
  initial: ModelPricing | null;
  open: boolean;
  onClose: () => void;
  onSave: (entry: ModelPricing) => Promise<void>;
  /** models.dev 导入成功后刷新父级定价列表。 */
  onImported: () => void;
  notify: NotifyFn;
}) {
  const [draft, setDraft] = useState<ModelPricing>(EMPTY_PRICING);
  const [saving, setSaving] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [importOpen, setImportOpen] = useState(false);

  useEffect(() => {
    if (open) {
      setDraft(initial ?? EMPTY_PRICING);
      setFormError(null);
      setImportOpen(false);
    }
  }, [open, initial]);

  const set = (key: keyof ModelPricing, value: string) => setDraft((d) => ({ ...d, [key]: value }));

  const submit = async () => {
    if (saving) return;
    if (!initial && !draft.modelId.trim()) {
      setFormError("模型 ID 不能为空");
      return;
    }
    for (const key of PRICE_FIELDS) {
      if (!isNonNegativeDecimalString(String(draft[key]))) {
        setFormError("价格必须为非负数");
        return;
      }
    }
    setFormError(null);
    setSaving(true);
    try {
      await onSave({
        ...draft,
        modelId: draft.modelId.trim(),
        displayName: draft.displayName.trim() || draft.modelId.trim(),
      });
      onClose();
    } catch (e) {
      setFormError(`保存失败：${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={() => {
        // 导入子弹窗打开时，Esc 只关子弹窗，不连带关闭编辑弹窗。
        if (!importOpen) onClose();
      }}
      title={initial ? `编辑模型定价 - ${initial.modelId}` : "新增定价"}
      footer={
        <>
          <button type="button" className="cc-btn" onClick={onClose} disabled={saving}>取消</button>
          <button type="button" className="cc-btn primary" disabled={saving} onClick={() => void submit()}>
            {saving ? <Spinner size={13} /> : null}
            {saving ? "保存中..." : initial ? "保存" : "新增"}
          </button>
        </>
      }
    >
      {!initial ? (
        <div className="cc-import-entry">
          <button type="button" className="cc-btn small" onClick={() => setImportOpen(true)}>
            <Globe size={13} />从 models.dev 导入
          </button>
          <span className="cc-muted tiny">无需手动填写，可从 models.dev 选择模型定价</span>
        </div>
      ) : null}

      {formError ? (
        <p className="cc-form-error" role="alert">{formError}</p>
      ) : null}

      <div className="cc-form-grid">
        {!initial ? (
          <Field label="模型 ID">
            <input
              className="cc-input"
              value={draft.modelId}
              onChange={(e) => set("modelId", e.target.value)}
              placeholder="例如: claude-3-5-sonnet-20241022"
              autoFocus
            />
          </Field>
        ) : null}
        <Field label="显示名称">
          <input
            className="cc-input"
            value={draft.displayName}
            onChange={(e) => set("displayName", e.target.value)}
            placeholder="例如: Claude 3.5 Sonnet"
          />
        </Field>
        <Field label="输入成本（每百万 tokens, USD）">
          <input className="cc-input" type="number" step="0.0001" min="0" value={draft.inputCostPerMillion} onChange={(e) => set("inputCostPerMillion", e.target.value)} />
        </Field>
        <Field label="输出成本（每百万 tokens, USD）">
          <input className="cc-input" type="number" step="0.0001" min="0" value={draft.outputCostPerMillion} onChange={(e) => set("outputCostPerMillion", e.target.value)} />
        </Field>
        <Field label="缓存读取成本（每百万 tokens, USD）">
          <input className="cc-input" type="number" step="0.0001" min="0" value={draft.cacheReadCostPerMillion} onChange={(e) => set("cacheReadCostPerMillion", e.target.value)} />
        </Field>
        <Field label="缓存写入成本（每百万 tokens, USD）">
          <input className="cc-input" type="number" step="0.0001" min="0" value={draft.cacheCreationCostPerMillion} onChange={(e) => set("cacheCreationCostPerMillion", e.target.value)} />
        </Field>
      </div>

      <ModelsDevImportDialog
        open={importOpen}
        onClose={() => setImportOpen(false)}
        onImported={() => {
          setImportOpen(false);
          onImported();
          onClose();
        }}
        notify={notify}
      />
    </Modal>
  );
}

/* ── models.dev 模型选择器 ── */

function formatPickerPrice(v: number | null | undefined): string {
  if (v == null || !Number.isFinite(v)) return "—";
  return `$${v.toFixed(v >= 1 ? 2 : 4)}`;
}

function ModelsDevPickerDialog({
  open,
  onClose,
  selected,
  excluded,
  includeCommon,
  onConfirm,
  notify,
}: {
  open: boolean;
  onClose: () => void;
  /** 显式选中的复合键（不受 excluded 影响）。 */
  selected: string[];
  /** 常用模型排除名单（仅对 common 自动纳入生效）。 */
  excluded: string[];
  includeCommon: boolean;
  onConfirm: (selected: string[], excluded: string[]) => Promise<void>;
  notify: NotifyFn;
}) {
  const catalog = useAsync(() => fetchModelsDevCatalog(), [open]);
  const [query, setQuery] = useState("");
  const [explicit, setExplicit] = useState<Set<string>>(new Set());
  const [excludedSet, setExcludedSet] = useState<Set<string>>(new Set());
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (open) {
      setExplicit(new Set(selected));
      setExcludedSet(new Set(excluded));
      setQuery("");
    }
  }, [open, selected, excluded]);

  const providers = catalog.data?.providers ?? [];
  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return providers;
    return providers
      .map((p) => ({
        ...p,
        models: p.models.filter(
          (m) =>
            m.key.toLowerCase().includes(q) ||
            m.id.toLowerCase().includes(q) ||
            m.name.toLowerCase().includes(q),
        ),
      }))
      .filter((p) => p.models.length > 0);
  }, [providers, query]);

  // A4 E-3：长列表截断（无筛选默认 80 条最新，筛选时放宽到 300），自写切片不引虚拟滚动依赖。
  const isFiltering = query.trim() !== "";
  const allRows = useMemo(
    () => filtered.flatMap((p) => p.models.map((m) => ({ provider: p, model: m }))),
    [filtered],
  );
  const visibleRows = useMemo(
    () => selectVisibleRows(allRows, isFiltering, DEFAULT_CONFIG_VISIBLE_ROWS, MAX_CONFIG_VISIBLE_ROWS),
    [allRows, isFiltering],
  );
  const visibleGroups = useMemo(() => {
    const map = new Map<string, { provider: ModelsDevCatalogProvider; models: ModelsDevCatalogModel[] }>();
    for (const row of visibleRows) {
      const group = map.get(row.provider.id) ?? { provider: row.provider, models: [] };
      group.models.push(row.model);
      map.set(row.provider.id, group);
    }
    return Array.from(map.values());
  }, [visibleRows]);

  /** 有效勾选 = 显式选中 ∪（常用且未被排除）；与后端 resolve_models_dev_selection 同口径。 */
  const isChecked = (key: string, common: boolean | undefined) =>
    explicit.has(key) || (!!common && includeCommon && !excludedSet.has(key));

  const toggle = (key: string, common: boolean | undefined) => {
    const checked = isChecked(key, common);
    setExplicit((prev) => {
      const next = new Set(prev);
      if (checked) next.delete(key);
      else next.add(key);
      return next;
    });
    setExcludedSet((prev) => {
      const next = new Set(prev);
      if (checked) {
        // 取消勾选：原本是显式选择就从显式集合移除；否则是常用自动纳入，加入排除名单。
        if (!explicit.has(key) && common) next.add(key);
      } else {
        // 重新勾选：若在排除名单里先移除；非常用模型走显式集合。
        next.delete(key);
      }
      return next;
    });
  };

  const selectAllFiltered = () => {
    setExplicit((prev) => {
      const next = new Set(prev);
      for (const p of filtered) {
        for (const m of p.models) {
          if (m.common) setExcludedSet((e) => { const n = new Set(e); n.delete(m.key); return n; });
          else next.add(m.key);
        }
      }
      return next;
    });
  };

  const clearAll = () => {
    setExplicit(new Set());
    // 常用模型全部加入排除，保证 includeCommon 开启时有效选择也为空。
    setExcludedSet((prev) => {
      const next = new Set(prev);
      for (const p of providers) for (const m of p.models) if (m.common) next.add(m.key);
      return next;
    });
  };

  const confirm = async () => {
    setSaving(true);
    try {
      await onConfirm(Array.from(explicit).sort(), Array.from(excludedSet).sort());
      onClose();
    } catch (e) {
      notify("error", `保存选择失败：${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      wide
      title="从 models.dev 选择模型"
      footer={
        <>
          <span className="cc-grow" />
          <span className="cc-muted">显式 {explicit.size} · 排除 {excludedSet.size}</span>
          <button type="button" className="cc-btn" onClick={onClose}>取消</button>
          <button type="button" className="cc-btn primary" disabled={saving} onClick={() => void confirm()}>
            {saving ? <Spinner size={13} /> : null}保存选择
          </button>
        </>
      }
    >
      <div className="cc-picker-search">
        <Search size={14} />
        <input className="cc-input" placeholder="搜索模型 ID、复合键或名称…" value={query} onChange={(e) => setQuery(e.target.value)} />
        <button type="button" className="cc-btn small" onClick={selectAllFiltered}>全选当前筛选</button>
        <button type="button" className="cc-btn small" onClick={clearAll}>清空</button>
      </div>
      <p className="cc-rate-hint">
        勾选常用模型会随「包含常用模型」自动纳入；取消常用模型会记入排除名单，显式勾选的模型不受排除影响。
      </p>
      {catalog.loading ? (
        <div className="cc-detail-loading"><Spinner /> 正在拉取 models.dev 目录…</div>
      ) : catalog.error ? (
        <div className="cc-detail-error">目录加载失败：{catalog.error}</div>
      ) : (
        <div className="cc-picker-list">
          {visibleGroups.map((p) => (
            <div key={p.provider.id} className="cc-picker-provider">
              <div className="cc-picker-provider-name">{p.provider.name}</div>
              {p.models.map((m) => {
                const checked = isChecked(m.key, m.common);
                return (
                  <button
                    key={m.key}
                    type="button"
                    className={`cc-picker-item${checked ? " checked" : ""}`}
                    onClick={() => toggle(m.key, m.common)}
                    title={`${m.key}${m.releaseDate ? ` · 发布 ${m.releaseDate}` : ""}`}
                  >
                    <span className="cc-check-box">{checked ? <Check size={11} /> : null}</span>
                    <span className="cc-mono">{m.key}</span>
                    <span className="cc-picker-model-name">{m.name}</span>
                    {m.common ? <span className="cc-picker-badge">常用</span> : null}
                    <span className="cc-picker-price">
                      入 {formatPickerPrice(m.input)} / 出 {formatPickerPrice(m.output)}
                    </span>
                  </button>
                );
              })}
            </div>
          ))}
          {filtered.length === 0 ? <div className="cc-empty-hint">没有匹配的模型</div> : null}
          {allRows.length > visibleRows.length ? (
            <div className="cc-picker-trunc-hint" role="status">
              {isFiltering
                ? modelsDevTruncatedHint(visibleRows.length, allRows.length)
                : modelsDevDefaultHint(visibleRows.length, allRows.length)}
            </div>
          ) : null}
        </div>
      )}
    </Modal>
  );
}

/* ── models.dev 自动同步面板 ── */

function ModelsDevAutoSyncPanel({
  config,
  configLoading,
  reloadConfig,
  reloadPricing,
  onOpenPicker,
  notify,
}: {
  config: ModelsDevSyncConfig;
  configLoading: boolean;
  reloadConfig: () => void;
  reloadPricing: () => void;
  onOpenPicker: () => void;
  notify: NotifyFn;
}) {
  const [syncing, setSyncing] = useState(false);
  const [savingCfg, setSavingCfg] = useState(false);

  const persist = async (next: ModelsDevSyncConfig) => {
    setSavingCfg(true);
    try {
      await saveModelsDevSyncConfig(next);
      reloadConfig();
    } catch (e) {
      notify("error", `保存 models.dev 配置失败：${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setSavingCfg(false);
    }
  };

  const toggleAuto = (enabled: boolean) => void persist({ ...config, autoSyncEnabled: enabled });
  const toggleCommon = (enabled: boolean) => void persist({ ...config, includeCommonModels: enabled });

  const syncNow = async () => {
    setSyncing(true);
    try {
      const result = await syncModelsDevPricing(true, config.autoSyncEnabled);
      if (result.ok) {
        notify("success", `models.dev 同步完成：新增 ${result.imported}，更新 ${result.changed}，重算 ${result.repriced ?? 0}`);
        // A4 E-4：成功后回写同步时间（后端 sync 成功分支已落盘 last_sync_at，
        // 此处让 usage_stats_record_models_dev_sync_result 四层命令处于真实调用链，重复写同值无害）。
        void recordModelsDevSyncResult(Date.now(), null).catch(() => {});
      } else {
        const message = result.lastError ?? "models.dev 同步未成功";
        notify("warning", `models.dev 同步未成功：${message}`);
        // 后端传输失败分支只在响应里带 lastError、不落盘；由前端上报持久化失败原因。
        void recordModelsDevSyncResult(null, message).catch(() => {});
      }
      reloadPricing();
      reloadConfig();
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      notify("error", `models.dev 同步失败：${message}`);
      void recordModelsDevSyncResult(null, message).catch(() => {});
    } finally {
      setSyncing(false);
    }
  };

  return (
    <div className="cc-modelsdev-panel">
      <div className="cc-modelsdev-head">
        <CloudDownload size={16} />
        <div>
          <div className="cc-modelsdev-title">models.dev 在线价同步</div>
          <div className="cc-muted tiny">从 models.dev 拉取最新模型单价并合并到本地价表，失败不覆盖已有价格。</div>
        </div>
        <span className="cc-grow" />
        <button type="button" className="cc-btn" onClick={() => void syncNow()} disabled={syncing || configLoading}>
          {syncing ? <Spinner size={13} /> : <RefreshCw size={13} />}立即同步
        </button>
      </div>
      <div className="cc-modelsdev-rows">
        <label className="cc-check-row">
          <input type="checkbox" checked={config.autoSyncEnabled} disabled={savingCfg} onChange={(e) => toggleAuto(e.target.checked)} />
          <span>启用自动同步（启动 / 后台每 6 小时检查一次）</span>
        </label>
        <label className="cc-check-row">
          <input type="checkbox" checked={config.includeCommonModels} disabled={savingCfg} onChange={(e) => toggleCommon(e.target.checked)} />
          <span>包含常用模型（按家族自动选取常见模型，每族前 6 个）</span>
        </label>
        <button type="button" className="cc-btn small" onClick={onOpenPicker}>
          <Database size={13} />选择要同步的模型（显式 {config.selectedModelKeys.length} · 排除 {config.excludedCommonModelKeys.length}）
        </button>
        <p className="cc-rate-hint">
          显式勾选的模型始终同步；「包含常用模型」开启时自动纳入常用家族，选择器中取消常用模型会进入排除名单。
        </p>
      </div>
      <div className="cc-modelsdev-meta">
        <span>最近同步：{config.lastSyncAt ? formatDateTime(config.lastSyncAt) : "从未"}</span>
        {config.lastSyncError ? <span className="cc-error-text">最近错误：{config.lastSyncError}</span> : null}
      </div>
    </div>
  );
}

/* ── 定价配置主面板 ── */

export function PricingConfigPanel({ notify }: { notify: NotifyFn }) {
  const pricing = useAsync(() => getUsageStatsPricing(), []);
  const configState = useAsync(() => getModelsDevSyncConfig(), []);
  const [entries, setEntries] = useState<ModelPricing[]>([]);
  const [editOpen, setEditOpen] = useState(false);
  const [editing, setEditing] = useState<ModelPricing | null>(null);
  const [pickerOpen, setPickerOpen] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState<ModelPricing | null>(null);
  const [batchSaving, setBatchSaving] = useState(false);

  useEffect(() => {
    if (pricing.data) setEntries(pricing.data);
  }, [pricing.data]);

  const config: ModelsDevSyncConfig = configState.data?.config ?? DEFAULT_MODELS_DEV_CONFIG;

  const openNew = () => {
    setEditing(null);
    setEditOpen(true);
  };
  const openEdit = (entry: ModelPricing) => {
    setEditing(entry);
    setEditOpen(true);
  };

  const saveOne = async (entry: ModelPricing, isNew: boolean) => {
    await saveUsageStatsPricing([entry]);
    notify("success", pricingSavedToast(isNew));
    pricing.reload();
  };

  const remove = async (entry: ModelPricing) => {
    try {
      await deleteModelPricing(entry.modelId);
      notify("success", `已删除 ${entry.modelId} 的自定义定价`);
      setConfirmDelete(null);
      pricing.reload();
    } catch (e) {
      notify("error", `删除失败：${e instanceof Error ? e.message : String(e)}`);
    }
  };

  const saveBatch = async () => {
    setBatchSaving(true);
    try {
      const res = await saveUsageStatsPricing(entries);
      notify("success", `批量保存完成（更新 ${res.updated} 条，重算 ${res.repriced ?? 0} 条记录）`);
      pricing.reload();
    } catch (e) {
      notify("error", `批量保存失败：${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setBatchSaving(false);
    }
  };

  const confirmPicker = async (keys: string[], excluded: string[]) => {
    await saveModelsDevSyncConfig({
      ...config,
      selectedModelKeys: keys,
      excludedCommonModelKeys: excluded,
    });
    configState.reload();
    notify("success", `已保存 ${keys.length} 个显式选择、${excluded.length} 个排除模型`);
  };

  return (
    <div className="cc-pricing">
      <ModelsDevAutoSyncPanel
        config={config}
        configLoading={configState.loading}
        reloadConfig={configState.reload}
        reloadPricing={pricing.reload}
        onOpenPicker={() => setPickerOpen(true)}
        notify={notify}
      />

      <div className="cc-pricing-head">
        <h4>自定义模型定价（{entries.length}）</h4>
        <span className="cc-grow" />
        <button type="button" className="cc-btn" onClick={() => void saveBatch()} disabled={batchSaving || entries.length === 0}>
          {batchSaving ? <Spinner size={13} /> : null}批量保存
        </button>
        <button type="button" className="cc-btn primary" onClick={openNew}>
          <Plus size={14} />新增定价
        </button>
      </div>

      {pricing.loading ? (
        <div className="cc-detail-loading"><Spinner /> 加载定价…</div>
      ) : pricing.error ? (
        <div className="cc-detail-error">定价加载失败：{pricing.error}</div>
      ) : entries.length === 0 ? (
        <div className="cc-empty-hint">
          还没有自定义定价。可新增模型单价，或使用上方 models.dev 在线同步。
        </div>
      ) : (
        <div className="cc-table-scroller">
          <table className="cc-table">
            <thead>
              <tr>
                <th>模型 ID</th>
                <th>显示名</th>
                <th className="cc-num">输入</th>
                <th className="cc-num">输出</th>
                <th className="cc-num">缓存读</th>
                <th className="cc-num">缓存写</th>
                <th></th>
              </tr>
            </thead>
            <tbody>
              {entries.map((e) => (
                <tr key={e.modelId}>
                  <td className="cc-mono">{e.modelId}</td>
                  <td>{e.displayName}</td>
                  <td className="cc-num">{e.inputCostPerMillion}</td>
                  <td className="cc-num">{e.outputCostPerMillion}</td>
                  <td className="cc-num">{e.cacheReadCostPerMillion}</td>
                  <td className="cc-num">{e.cacheCreationCostPerMillion}</td>
                  <td className="cc-row-actions">
                    <button type="button" className="cc-icon-btn" title="编辑" onClick={() => openEdit(e)}><Pencil size={13} /></button>
                    <button type="button" className="cc-icon-btn danger" title="删除" onClick={() => setConfirmDelete(e)}><Trash2 size={13} /></button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      <PricingEditModal
        open={editOpen}
        initial={editing}
        onClose={() => setEditOpen(false)}
        onSave={(entry) => saveOne(entry, !editing)}
        onImported={() => pricing.reload()}
        notify={notify}
      />
      <ModelsDevPickerDialog
        open={pickerOpen}
        onClose={() => setPickerOpen(false)}
        selected={config.selectedModelKeys}
        excluded={config.excludedCommonModelKeys}
        includeCommon={config.includeCommonModels}
        onConfirm={confirmPicker}
        notify={notify}
      />
      <Modal
        open={!!confirmDelete}
        onClose={() => setConfirmDelete(null)}
        title="删除定价"
        footer={
          <>
            <button type="button" className="cc-btn" onClick={() => setConfirmDelete(null)}>取消</button>
            <button type="button" className="cc-btn danger" onClick={() => confirmDelete && void remove(confirmDelete)}>确认删除</button>
          </>
        }
      >
        <p>确定删除模型 <b className="cc-mono">{confirmDelete?.modelId}</b> 的自定义定价吗？删除后该模型将回落到内置 / models.dev 价格。</p>
      </Modal>
    </div>
  );
}
