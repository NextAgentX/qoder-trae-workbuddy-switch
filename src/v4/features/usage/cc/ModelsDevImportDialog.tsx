// models.dev 单选导入对话框（A4 E-3：对照 cc-switch ModelsDevPickerDialog.tsx）。
// 默认展示最新发布的 50 个模型，搜索 / 供应商筛选时放宽到 200；截断提示与参考一致；
// 选中一条后导入为本地定价，成功 toast「已导入 xxx 的定价」。
import { useEffect, useMemo, useState } from "react";
import { Check, Search, Download } from "lucide-react";
import type { ModelsDevCatalogModel } from "./types";
import { fetchModelsDevCatalog, saveUsageStatsPricing } from "./api";
import { useAsync } from "./useUsageData";
import { Modal, Spinner, type NotifyFn } from "./ui-kit";
import {
  MAX_IMPORT_VISIBLE_ROWS,
  DEFAULT_IMPORT_VISIBLE_ROWS,
  formatCatalogPrice,
  modelsDevDefaultHint,
  modelsDevImportedToast,
  modelsDevTruncatedHint,
  selectVisibleRows,
} from "./pricing";

interface ImportRow {
  providerId: string;
  providerName: string;
  model: ModelsDevCatalogModel;
}

function formatPickerPrice(v: number | null | undefined): string {
  if (v == null || !Number.isFinite(v)) return "—";
  return `$${v.toFixed(v >= 1 ? 2 : 4)}`;
}

export function ModelsDevImportDialog({
  open,
  onClose,
  onImported,
  notify,
}: {
  open: boolean;
  onClose: () => void;
  /** 导入成功后回调（父级刷新定价列表）。 */
  onImported: () => void;
  notify: NotifyFn;
}) {
  const catalog = useAsync(() => fetchModelsDevCatalog(), [open]);
  const [query, setQuery] = useState("");
  const [providerFilter, setProviderFilter] = useState("all");
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);

  useEffect(() => {
    if (open) {
      setQuery("");
      setProviderFilter("all");
      setSelectedKey(null);
      setImporting(false);
    }
  }, [open]);

  const rows = useMemo<ImportRow[]>(
    () =>
      (catalog.data?.providers ?? []).flatMap((p) =>
        p.models.map((m) => ({ providerId: p.id, providerName: p.name, model: m })),
      ),
    [catalog.data],
  );

  const providers = useMemo(() => {
    const map = new Map<string, string>();
    for (const row of rows) {
      if (!map.has(row.providerId)) map.set(row.providerId, row.providerName);
    }
    return Array.from(map, ([id, name]) => ({ id, name })).sort((a, b) =>
      a.name.localeCompare(b.name, "zh-CN"),
    );
  }, [rows]);

  const isFiltering = query.trim() !== "" || providerFilter !== "all";

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return rows.filter((row) => {
      const m = row.model;
      if (providerFilter !== "all" && row.providerId !== providerFilter) return false;
      if (!q) return true;
      return (
        m.key.toLowerCase().includes(q) ||
        m.id.toLowerCase().includes(q) ||
        (m.normalizedId ?? "").toLowerCase().includes(q) ||
        m.name.toLowerCase().includes(q) ||
        row.providerName.toLowerCase().includes(q)
      );
    });
  }, [rows, query, providerFilter]);

  const visible = useMemo(
    () => selectVisibleRows(filtered, isFiltering, DEFAULT_IMPORT_VISIBLE_ROWS, MAX_IMPORT_VISIBLE_ROWS),
    [filtered, isFiltering],
  );

  const selected = useMemo(
    () => rows.find((r) => r.model.key === selectedKey) ?? null,
    [rows, selectedKey],
  );

  const toggleRow = (key: string) => setSelectedKey((prev) => (prev === key ? null : key));

  const handleImport = async () => {
    if (!selected || importing) return;
    const m = selected.model;
    setImporting(true);
    try {
      await saveUsageStatsPricing([
        {
          modelId: m.normalizedId || m.id || m.key,
          displayName: m.name,
          inputCostPerMillion: formatCatalogPrice(m.input),
          outputCostPerMillion: formatCatalogPrice(m.output),
          cacheReadCostPerMillion: formatCatalogPrice(m.cacheRead),
          cacheCreationCostPerMillion: formatCatalogPrice(m.cacheWrite),
        },
      ]);
      notify("success", modelsDevImportedToast(m.name));
      onImported();
      onClose();
    } catch (e) {
      notify("error", `导入失败：${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setImporting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      wide
      title="从 models.dev 导入定价"
      footer={
        <>
          <span className="cc-grow" />
          <button type="button" className="cc-btn" onClick={onClose} disabled={importing}>
            取消
          </button>
          <button
            type="button"
            className="cc-btn primary"
            disabled={!selected || importing}
            onClick={() => void handleImport()}
          >
            {importing ? <Spinner size={13} /> : <Download size={13} />}
            {importing ? "导入中..." : "导入"}
          </button>
        </>
      }
    >
      <p className="cc-rate-hint">选择要导入的模型（价格单位：USD / 百万 tokens），每次导入一个。</p>
      <div className="cc-picker-search">
        <select
          className="cc-input cc-picker-provider-select"
          value={providerFilter}
          onChange={(e) => setProviderFilter(e.target.value)}
          aria-label="按供应商筛选"
        >
          <option value="all">全部供应商</option>
          {providers.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>
        <Search size={14} />
        <input
          className="cc-input"
          placeholder="搜索模型或供应商（全量搜索）..."
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
      </div>

      {catalog.loading ? (
        <div className="cc-detail-loading"><Spinner /> 正在拉取 models.dev 目录…</div>
      ) : catalog.error ? (
        <div className="cc-detail-error">目录加载失败：{catalog.error}</div>
      ) : (
        <div className="cc-picker-list">
          {visible.length === 0 ? (
            <div className="cc-empty-hint">没有匹配的模型</div>
          ) : (
            visible.map((row) => {
              const m = row.model;
              const active = selectedKey === m.key;
              return (
                <div
                  key={m.key}
                  role="button"
                  tabIndex={0}
                  aria-pressed={active}
                  className={`cc-picker-item cc-import-row${active ? " checked" : ""}`}
                  onClick={() => toggleRow(m.key)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      toggleRow(m.key);
                    }
                  }}
                  title={`${m.key}${m.releaseDate ? ` · 发布 ${m.releaseDate}` : ""}`}
                >
                  <span className="cc-check-box">{active ? <Check size={11} /> : null}</span>
                  <span className="cc-import-main">
                    <span className="cc-import-title">
                      <span className="cc-picker-model-name">{m.name}</span>
                      <span className="cc-muted tiny">{row.providerName}</span>
                      {m.releaseDate ? <span className="cc-picker-badge">{m.releaseDate}</span> : null}
                    </span>
                    <span className="cc-mono cc-import-id">{m.normalizedId || m.key}</span>
                  </span>
                  <span className="cc-picker-price">
                    入 {formatPickerPrice(m.input)} / 出 {formatPickerPrice(m.output)}
                    {m.cacheRead != null ? ` / 读 ${formatPickerPrice(m.cacheRead)}` : ""}
                    {m.cacheWrite != null ? ` / 写 ${formatPickerPrice(m.cacheWrite)}` : ""}
                  </span>
                </div>
              );
            })
          )}
          {filtered.length > visible.length ? (
            <div className="cc-picker-trunc-hint" role="status">
              {isFiltering
                ? modelsDevTruncatedHint(visible.length, filtered.length)
                : modelsDevDefaultHint(visible.length, filtered.length)}
            </div>
          ) : null}
        </div>
      )}
    </Modal>
  );
}
