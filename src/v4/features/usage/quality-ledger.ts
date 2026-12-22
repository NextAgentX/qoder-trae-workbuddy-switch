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
