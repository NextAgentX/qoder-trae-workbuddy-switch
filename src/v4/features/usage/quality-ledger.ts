// A4 质量账本纯展示逻辑（无 React / 无 api 依赖，vitest 直接覆盖）。
// 数据来自 getQualityLedger（模型 × 账号聚合）；本模块只做成功率色调与延迟格式化。

/** 成功率 chip 色调：≥95% ok，≥80% warn，其余 bad；非法值按 warn 诚实呈现。 */
export function qualitySuccessTone(rate: number | null | undefined): "ok" | "warn" | "bad" {
  if (rate == null || !Number.isFinite(rate)) return "warn";
  if (rate >= 0.95) return "ok";
  if (rate >= 0.8) return "warn";
  return "bad";
}

/** 平均延迟：后端 avgLatencyMs 仅计有 latencyMs 的请求；0 / 缺失显示 "—"，不伪造 0ms。 */
export function formatQualityLatency(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms) || ms <= 0) return "—";
  return `${Math.round(ms)} ms`;
}

// —— 三.3 质量账本来源标识 ——
// B1 core 在 quality_ledger 每组追加 sources: string[] 与 sourceCounts: Record<string, number>
// （键：usage_records / gateway_logs）。src/lib/api 类型尚未补字段（B4 所有），这里按 unknown 安全收窄；
// 旧后端无字段时返回空数组，UI 不渲染 chip，不造假来源。

export interface QualitySourceChip {
  /** 后端原始键（usage_records / gateway_logs / 其它未知键原样保留）。 */
  key: string;
  /** 中文展示名；未知键回退原始键，避免吞数据。 */
  label: string;
  /** 该来源在本组的记录数（sourceCounts 可得时）。 */
  count: number | null;
}

const QUALITY_SOURCE_LABELS: Record<string, string> = {
  usage_records: "用量记录",
  gateway_logs: "网关日志",
};

/**
 * 从质量账本 group 安全提取来源列表（兼容 sources 数组与仅 sourceCounts 两种形状）。
 * 无字段 / 非法输入返回 []；键去重保序。
 */
export function normalizeQualitySources(group: unknown): QualitySourceChip[] {
  if (!group || typeof group !== "object") return [];
  const record = group as Record<string, unknown>;

  const counts: Record<string, number> = {};
  const countsRaw = record.sourceCounts;
  if (countsRaw && typeof countsRaw === "object") {
    for (const [key, raw] of Object.entries(countsRaw as Record<string, unknown>)) {
      const n = typeof raw === "number" ? raw : Number(raw);
      if (key.trim() && Number.isFinite(n)) counts[key.trim()] = n;
    }
  }

  const keys: string[] = [];
  if (Array.isArray(record.sources)) {
    for (const item of record.sources) {
      if (typeof item === "string" && item.trim()) keys.push(item.trim());
    }
  }
  // 兼容旧形状：只有 sourceCounts 时用其键作为来源。
  if (keys.length === 0) keys.push(...Object.keys(counts));

  const seen = new Set<string>();
  const chips: QualitySourceChip[] = [];
  for (const key of keys) {
    if (seen.has(key)) continue;
    seen.add(key);
    chips.push({
      key,
      label: QUALITY_SOURCE_LABELS[key] ?? key,
      count: Object.prototype.hasOwnProperty.call(counts, key) ? counts[key] : null,
    });
  }
  return chips;
}

/** 多来源时的混合 chip 文案：「混合（用量记录 / 网关日志）」；单来源返回其 label。 */
export function formatQualitySourceMixedLabel(chips: readonly QualitySourceChip[]): string {
  if (chips.length <= 1) return chips[0]?.label ?? "";
  return `混合（${chips.map((chip) => chip.label).join(" / ")}）`;
}

// —— 额度页重设计 §4.4：请求数「分列 + 区间」口径（推荐 A）——
// 后端 totalRequests = usage_count + gateway_count，两源无共享请求 id、无法去重（可能重复计一次）。
// 所以两源并存时 totalRequests 只能当区间上界：
//   - 单源（chips ≤ 1）：直接显示该源计数（或 totalRequests）；
//   - 两源及以上且计数齐全：显示「max(单源计数) – 合计」；
//   - 来源字段缺失（旧后端）：原样显示 totalRequests，不伪造区间。

export interface QualityRequestRange {
  kind: "single" | "range" | "unknown";
  /** 单源 = 请求数；区间 = 下界（max 单源计数）；unknown = null。 */
  low: number | null;
  /** 区间上界 / unknown 时的 totalRequests。 */
  high: number | null;
  /** 表格里直接显示的文案（「26 – 236」/「26」/「—」）。 */
  label: string;
  /** 口径说明（title / 小字）。 */
  note: string;
}

export function qualityRequestRange(group: unknown): QualityRequestRange {
  const rawTotal = group && typeof group === "object" ? (group as { totalRequests?: unknown }).totalRequests : undefined;
  const total = typeof rawTotal === "number" && Number.isFinite(rawTotal) ? rawTotal : null;
  const chips = normalizeQualitySources(group);
  const counted = chips.filter((chip): chip is QualitySourceChip & { count: number } => chip.count != null);

  if (total == null) {
    return { kind: "unknown", low: null, high: null, label: "—", note: "无请求数" };
  }
  if (chips.length === 0) {
    return { kind: "unknown", low: null, high: total, label: String(total), note: "旧后端未区分来源：合计未去重，可能重复计一次" };
  }
  if (chips.length === 1) {
    const only = chips[0].count ?? total;
    return { kind: "single", low: only, high: only, label: String(only), note: `${chips[0].label}单源` };
  }
  if (counted.length === chips.length) {
    const low = Math.max(...counted.map((chip) => chip.count));
    const high = total;
    if (low >= high) {
      return { kind: "single", low: high, high, label: String(high), note: `两源合计（其一为 0）` };
    }
    return {
      kind: "range",
      low,
      high,
      label: `${low} – ${high}`,
      note: `两源分列（${chips.map((chip) => `${chip.label} ${chip.count ?? "—"}`).join(" / ")}）；合计 ${high} 可能重复计一次，故给区间`,
    };
  }
  return { kind: "unknown", low: null, high: total, label: String(total), note: "两源计数不全，仅显示合计（可能重复计一次）" };
}
