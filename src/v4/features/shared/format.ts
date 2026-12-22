// v4 共享纯展示格式化（A1-14 / A2-23 收敛）。
// 无 React / DOM 依赖，便于 vitest。各域 format.ts 保留原导出名，改为从这里转发；
// 语义不一致的函数（如 usage 的 MM-DD 与 agent-sessions 的 YYYY-MM-DD、兜底 "—" vs ""）
// 不强行合并，分别提供 canonical 实现，由域文件按原名别名导出。

function pad2(n: number): string {
  return String(n).padStart(2, "0");
}

/** 毫秒时间戳 → `YYYY-MM-DD HH:mm`；非法 / 缺失返回 fallback（默认空串，兼容会话域）。 */
export function formatDateTimeYMD(ms?: number | null, fallback = ""): string {
  if (ms == null || !Number.isFinite(ms)) return fallback;
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return fallback;
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}

/** 毫秒时间戳 → `MM-DD HH:mm`；非法 / 缺失返回 "—"（用量域口径）。 */
export function formatDateTimeMD(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms)) return "—";
  const d = new Date(ms);
  return `${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}

/**
 * 二.8 统一日期时间格式化（选项化）：
 * - style="full"（默认）：`YYYY-MM-DD HH:mm`（会话域口径）；
 * - style="short"：`MM-DD HH:mm`（用量域口径）；
 * - fallback：非法 / 缺失兜底；缺省时 full→""、short→"—"（保持各域既有字节输出）。
 * 各域 format.ts 保留原导出名并转发到本函数，禁止再各自实现分叉格式。
 */
export interface FormatDateTimeOptions {
  style?: "short" | "full";
  fallback?: string;
}

export function formatDateTime(
  ms?: number | null,
  options: FormatDateTimeOptions = {},
): string {
  const style = options.style ?? "full";
  const fallback = options.fallback ?? (style === "short" ? "—" : "");
  if (ms == null || !Number.isFinite(ms)) return fallback;
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return fallback;
  const hm = `${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
  if (style === "short") {
    return `${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${hm}`;
  }
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${hm}`;
}

/** 毫秒时间戳 → `YYYY-MM-DD`；非法 / 缺失返回 "—"。 */
export function formatDateYMD(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms)) return "—";
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
}

/** 毫秒时间戳 → 相对时间（刚刚 / n 分钟前 / n 小时前 / n 天前）；超 30 天回退绝对时间。 */
export function formatRelativeTime(ms?: number | null, now: number = Date.now()): string {
  if (!ms || !Number.isFinite(ms)) return "";
  const diff = now - ms;
  if (diff < 0) return formatDateTimeYMD(ms);
  const minutes = Math.floor(diff / 60_000);
  if (minutes < 1) return "刚刚";
  if (minutes < 60) return `${minutes} 分钟前`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时前`;
  const days = Math.floor(hours / 24);
  if (days < 30) return `${days} 天前`;
  return formatDateTimeYMD(ms);
}

/** 字节数 → 人类可读大小（B / KB / MB / GB，保留 1 位小数）；缺失或负数返回空串。 */
export function formatBytes(bytes?: number | null): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes < 0) return "";
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let i = 0;
  while (value >= 1024 && i < units.length - 1) {
    value /= 1024;
    i += 1;
  }
  return `${value.toFixed(1)} ${units[i]}`;
}

/** 取路径最后一段作为项目 / 文件名展示（兼容 Windows 反斜杠与尾部斜杠）。 */
export function basenameOfPath(path?: string | null): string {
  if (!path) return "";
  const normalized = path.replace(/[\\/]+$/, "");
  const parts = normalized.split(/[\\/]/);
  return parts[parts.length - 1] ?? "";
}

/** 金额字符串 / 数字 → 展示文本（带 $ 前缀，千分位；小于 0.01 保留 4 位小数）。 */
export function formatUsd(value: string | number | null | undefined): string {
  if (value == null || value === "") return "—";
  const n = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(n)) return "—";
  if (n === 0) return "$0.00";
  const abs = Math.abs(n);
  if (abs >= 1) {
    return `$${n.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
  }
  if (abs >= 0.01) return `$${n.toFixed(2)}`;
  return `$${n.toFixed(4)}`;
}

/** token 数 → K / M / B 紧凑格式。 */
export function formatTokens(value: number | null | undefined): string {
  if (value == null || !Number.isFinite(value)) return "—";
  if (value >= 1_000_000_000) return `${(value / 1_000_000_000).toFixed(2)}B`;
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(2)}M`;
  if (value >= 10_000) return `${(value / 1_000).toFixed(1)}K`;
  return String(value);
}

/** 0–1 比率 → 百分比文本（如 63.2%）。 */
export function formatPercent(rate: number | null | undefined, digits = 1): string {
  if (rate == null || !Number.isFinite(rate)) return "—";
  return `${(rate * 100).toFixed(digits)}%`;
}

/** 密钥 / 令牌掩码：保留前 4 后 4，中间以 • 替代；过短则全掩。 */
export function maskSecret(value: string | null | undefined, visible = 4): string {
  if (!value) return "";
  if (value.length <= visible * 2) return "•".repeat(value.length);
  return `${value.slice(0, visible)}${"•".repeat(Math.max(4, value.length - visible * 2))}${value.slice(-visible)}`;
}
