// 统一容量条（CapacityMeter）：授权中心 · 额度页 · 网关账号池共用同一个额度展示单元。
// 设计依据：docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §5.10 / §7.1。
// 口径：空值 ≠ 0 —— 未采集（used / limit 缺失）显示「—」并给出原因（note），不画假 0% 进度条。
import type { CSSProperties } from "react";

export interface CapacityMeterProps {
  /** 窗口名（如 5h / 7d / 月）；省略则只显示数值。 */
  label?: string;
  used?: number | null;
  limit?: number | null;
  /** 数值单位后缀（如 % / 积分 / $）；默认无。 */
  unit?: string;
  /** 重置时间（毫秒时间戳）：显示相对倒计时。 */
  resetAt?: number | null;
  /** 当前时间（毫秒时间戳，便于测试注入）；默认 Date.now()。 */
  now?: number;
  /** 紧凑模式：授权账号行内使用（单行、更细的条）。 */
  compact?: boolean;
  /** 空值原因 / 补充说明（没有数据时展示）。 */
  note?: string | null;
}

/** 百分比（0–100 的整数）；缺失 / 非法 / limit<=0 → null（不是 0）。 */
export function capacityPercent(used?: number | null, limit?: number | null): number | null {
  if (used == null || limit == null) return null;
  if (!Number.isFinite(used) || !Number.isFinite(limit) || limit <= 0) return null;
  return Math.max(0, Math.min(100, Math.round((used / limit) * 100)));
}

/** 额度重置倒计时：`重置 3h 12m` / `重置 12m` / `已到期`；缺失返回空串。 */
export function formatResetCountdown(resetAt?: number | null, now: number = Date.now()): string {
  if (resetAt == null || !Number.isFinite(resetAt)) return "";
  const diff = resetAt - now;
  if (diff <= 0) return "已到期";
  const minutes = Math.floor(diff / 60_000);
  if (minutes < 1) return "重置 <1m";
  if (minutes < 60) return `重置 ${minutes}m`;
  const hours = Math.floor(minutes / 60);
  const restMin = minutes % 60;
  if (hours < 24) return restMin > 0 ? `重置 ${hours}h ${restMin}m` : `重置 ${hours}h`;
  const days = Math.floor(hours / 24);
  const restHours = hours % 24;
  return restHours > 0 ? `重置 ${days}d ${restHours}h` : `重置 ${days}d`;
}

const trackStyle: CSSProperties = {
  position: "relative",
  height: 5,
  borderRadius: 99,
  background: "var(--muted)",
  overflow: "hidden",
  flex: "1 1 60px",
  minWidth: 42,
};

function toneOf(percent: number): string {
  if (percent >= 95) return "var(--destructive)";
  if (percent >= 80) return "var(--warning)";
  return "var(--primary)";
}

export function CapacityMeter({
  label,
  used,
  limit,
  unit = "",
  resetAt = null,
  now,
  compact = false,
  note = null,
}: CapacityMeterProps) {
  const percent = capacityPercent(used, limit);
  const countdown = formatResetCountdown(resetAt, now ?? Date.now());
  const valueText =
    percent == null
      ? "—"
      : `${used} / ${limit}${unit}`;

  return (
    <div
      data-role="capacity-meter"
      data-empty={percent == null ? "true" : undefined}
      style={{
        display: "grid",
        gap: compact ? 3 : 4,
        fontSize: compact ? 11 : 12,
        minWidth: compact ? 110 : 160,
      }}
    >
      <div style={{ display: "flex", alignItems: "baseline", gap: 6, whiteSpace: "nowrap" }}>
        {label ? <span style={{ color: "var(--muted-fg)" }}>{label}</span> : null}
        <span style={{ fontVariantNumeric: "tabular-nums", fontWeight: 600 }} data-role="capacity-value">
          {valueText}
        </span>
        {percent != null ? (
          <span style={{ color: "var(--muted-fg)", fontVariantNumeric: "tabular-nums" }}>{percent}%</span>
        ) : null}
        {countdown ? <span style={{ color: "var(--muted-fg)", fontSize: 10.5 }} data-role="capacity-reset">{countdown}</span> : null}
      </div>
      {percent != null ? (
        <div
          role="progressbar"
          aria-label={label ? `${label} 额度` : "额度"}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={percent}
          aria-valuetext={valueText}
          style={trackStyle}
        >
          <span
            style={{
              position: "absolute",
              inset: "0 auto 0 0",
              width: `${percent}%`,
              borderRadius: 99,
              background: toneOf(percent),
              transition: "width .2s ease",
            }}
          />
        </div>
      ) : note ? (
        <span className="tiny" data-role="capacity-note" style={{ color: "var(--muted-fg)" }}>{note}</span>
      ) : null}
    </div>
  );
}