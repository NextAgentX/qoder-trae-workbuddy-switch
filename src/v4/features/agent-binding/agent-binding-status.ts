// Agent 绑定 tab 纯逻辑 · 状态/展示域：状态派生、中文标签、摘要、计数、时间与路径格式化。
// 不依赖 React / DOM，便于 vitest 在 node 环境直接覆盖。
import type { AgentBinding } from "@/lib/api/agent-bindings";

/** 前端展示用绑定状态（后端 vocab：applied / drift / missing / error）。 */
export type BindingUiStatus =
  | "applied"
  | "drift"
  | "missing"
  | "error"
  | "unbound";

export type ChipTone = "ok" | "warn" | "bad" | "info" | "outline";

/** 接入目标总数（与后端 agent_wiring::TARGETS 一致，14 个客户端 Agent）；后端 payload.targets 仅作运行时补充。 */
export const AGENT_TARGET_COUNT = 14;

export interface StatusMeta {
  label: string;
  tone: ChipTone;
}

const STATUS_META: Record<BindingUiStatus, StatusMeta> = {
  applied: { label: "已生效", tone: "ok" },
  drift: { label: "已漂移", tone: "warn" },
  missing: { label: "绑定丢失", tone: "bad" },
  error: { label: "校验错误", tone: "bad" },
  unbound: { label: "未绑定", tone: "outline" },
};

/** 后端状态字符串 → 前端状态；空值视为未绑定，非空未知值视为错误（不静默吞掉）。 */
export function mapBindingStatus(status: string | undefined | null): BindingUiStatus {
  const raw = (status ?? "").trim();
  if (!raw) return "unbound";
  switch (raw) {
    case "applied":
      return "applied";
    case "drift":
      return "drift";
    case "missing":
      return "missing";
    case "error":
      return "error";
    default:
      return "error";
  }
}

/**
 * 派生某个 target 的展示状态：
 * - 没有台账绑定 → unbound；
 * - 有实时校验结果（list/verify 刷新）→ 以实时结果为准；
 * - 否则回退台账已存 status。
 */
export function deriveBindingStatus(
  binding: AgentBinding | undefined,
  liveStatus?: string | null,
): BindingUiStatus {
  if (!binding) return "unbound";
  if (liveStatus && liveStatus.trim()) return mapBindingStatus(liveStatus);
  return mapBindingStatus(binding.status);
}

export function statusMeta(status: BindingUiStatus): StatusMeta {
  return STATUS_META[status] ?? STATUS_META.error;
}

/** 找到 target 对应的台账绑定记录。 */
export function bindingForTarget(
  bindings: AgentBinding[],
  agentId: string,
): AgentBinding | undefined {
  return bindings.find((item) => item.agentId === agentId);
}

/** 配置路径过长时中间截断，保留首尾（mono 展示用）。 */
export function formatConfigPath(path: string | undefined, max = 48): string {
  const value = (path ?? "").trim();
  if (!value) return "—";
  if (value.length <= max) return value;
  const head = Math.floor((max - 1) / 2);
  const tail = max - 1 - head;
  return `${value.slice(0, head)}…${value.slice(value.length - tail)}`;
}

/** 当前绑定摘要：供应商名 + 模型；无绑定返回「未绑定」。 */
export function bindingSummary(binding: AgentBinding | undefined): string {
  if (!binding) return "未绑定";
  const provider = binding.providerName?.trim() || binding.providerId;
  const model = binding.model?.trim() || "未指定模型";
  return `${provider} · ${model}`;
}

/** 台账 appliedAt（毫秒时间戳）→ 本地可读时间；非法值返回空串。 */
export function formatAppliedAt(ms: number | undefined): string {
  if (!ms || ms <= 0) return "";
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return "";
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(
    date.getHours(),
  )}:${pad(date.getMinutes())}`;
}

/** agent_wiring 漂移条目 current/desired 为 unknown（字符串/数字/对象），统一转可展示文本。 */
export function formatWiringEntryValue(value: unknown): string {
  if (value === null || value === undefined) return "—";
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  try {
    return JSON.stringify(value) ?? "—";
  } catch {
    return String(value);
  }
}

/** 已绑定记录数：空 status 视为未绑定；missing/error 仍是已存在的绑定记录。 */
export function countBoundBindings(bindings: readonly AgentBinding[]): number {
  return bindings.filter((binding) => mapBindingStatus(binding.status) !== "unbound").length;
}

/** 侧栏徽标与页头 chip 的漂移口径：严格使用后端 status === "drift"。 */
export function countDriftBindings(bindings: readonly AgentBinding[]): number {
  return bindings.filter((binding) => binding.status === "drift").length;
}

export interface AgentPageCount {
  bound: number;
  drift: number;
  targetCount: number;
  text: string;
}

export function agentPageCount(
  bindings: readonly AgentBinding[],
  targetCount: number = AGENT_TARGET_COUNT,
): AgentPageCount {
  const bound = countBoundBindings(bindings);
  const drift = countDriftBindings(bindings);
  return {
    bound,
    drift,
    targetCount,
    text: `已绑定 ${bound} / ${targetCount}${drift > 0 ? ` · 漂移 ${drift}` : ""}`,
  };
}

export function applyBindingButtonLabel(binding: AgentBinding | undefined): string {
  return binding ? "重新应用" : "应用绑定";
}
