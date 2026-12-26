// 供应商 / 模型统计列的纯函数口径（对应 cc-switch src/components/usage/statsColumns.tsx 的逻辑部分）。
// 后端 overview 为每个 provider/model 输出：
//   speedOutputTokens/speedGenerationMs（精确速度，本仓无 proxy 数据源，恒 0）
//   estSpeedOutputTokens/estSpeedDurationMs（会话日志估算速度）
//   firstTokenMedianMs/estFirstTokenMedianMs（首字中位数，本仓无 first_token 字段，恒 null）
// 展示规则与参考一致：精确速度优先，缺失时用估算值并带 ≈；首字缺失显示「—」。

/** 供应商 / 模型统计行共有的速度分子分母与首字中位数。 */
export interface SpeedTotals {
  speedOutputTokens?: number;
  speedGenerationMs?: number;
  estSpeedOutputTokens?: number;
  estSpeedDurationMs?: number;
  firstTokenMedianMs?: number | null;
  estFirstTokenMedianMs?: number | null;
}

/** 汇总速度：Σ输出 ÷ Σ生成时间（毫秒）→ tok/s；分母缺失返回 null。 */
export function aggregateTps(outputTokens?: number | null, generationMs?: number | null): number | null {
  const output = Number(outputTokens);
  const ms = Number(generationMs);
  if (!Number.isFinite(output) || !Number.isFinite(ms) || output <= 0 || ms <= 0) return null;
  const tps = output / (ms / 1000);
  return Number.isFinite(tps) && tps > 0 ? tps : null;
}

/** tok/s 显示：≥1 取整，否则一位小数；null 原样返回（界面显示「—」）。 */
export function formatTps(tps: number | null): string | null {
  if (tps == null) return null;
  return tps >= 1 ? String(Math.round(tps)) : tps.toFixed(1);
}

/** 一行的精确汇总速度（proxy 流式计时）；没有精确数据返回 null。 */
export function getStatsSpeed(stat: SpeedTotals): string | null {
  return formatTps(aggregateTps(stat.speedOutputTokens, stat.speedGenerationMs));
}

/**
 * 会话日志导入请求的汇总估算速度：Σ输出 ÷ Σ估算耗时（含首字等待）。
 * 没有精确速度时才拿它顶上，显示时前面带 ≈。
 */
export function getStatsEstimatedSpeed(stat: SpeedTotals): string | null {
  return formatTps(aggregateTps(stat.estSpeedOutputTokens, stat.estSpeedDurationMs));
}

/** 排序用数值：精确速度优先，否则估算速度；都没有返回 null（排序时按 -1 沉底）。 */
export function speedTpsOf(stat: SpeedTotals): number | null {
  return (
    aggregateTps(stat.speedOutputTokens, stat.speedGenerationMs) ??
    aggregateTps(stat.estSpeedOutputTokens, stat.estSpeedDurationMs)
  );
}

export interface SpeedCell {
  text: string;
  /** true 表示来自会话日志估算，UI 前导 ≈。 */
  estimated: boolean;
}

/** 单元格展示模型：精确优先，缺失回退估算；都没有返回 null（UI 显示「—」）。 */
export function speedCellOf(stat: SpeedTotals): SpeedCell | null {
  const exact = aggregateTps(stat.speedOutputTokens, stat.speedGenerationMs);
  if (exact != null) {
    const text = formatTps(exact);
    return text == null ? null : { text, estimated: false };
  }
  const estimated = aggregateTps(stat.estSpeedOutputTokens, stat.estSpeedDurationMs);
  const text = formatTps(estimated);
  return text == null ? null : { text, estimated: true };
}

/** 首字时间：毫秒换秒、一位小数；没有值返回 null（界面显示「—」）。 */
export function formatFirstTokenSeconds(ms?: number | null): string | null {
  if (ms == null) return null;
  const value = Number(ms);
  if (!Number.isFinite(value) || value < 0) return null;
  return `${(value / 1000).toFixed(1)}s`;
}

/**
 * 成功率展示：本仓后端为 0-1 小数（参考后端为 0-100），统一换算成百分比。
 * 与参考一致：≥99.95% 取整，否则保留一位小数。
 */
export function formatSuccessRate01(rate: number): string {
  const pct = (Number(rate) || 0) * 100;
  return `${pct.toFixed(pct >= 99.95 ? 0 : 1)}%`;
}
