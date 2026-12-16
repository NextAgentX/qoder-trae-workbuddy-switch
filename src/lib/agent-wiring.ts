/**
 * 方向 D · 客户端接入闭环 —— 前端纯函数与常量元数据。
 *
 * 这里只放**无副作用**的映射 / 归一化：目标元数据、状态 / 测通结论到词条键的映射、
 * 端点归一化。真实读写走 `@/lib/api` 的 `agent_wiring_*` 命令；本模块不直接碰命令面，
 * 便于在 node 环境的 vitest 里单测。
 *
 * 与 Rust 侧 `crates/buddy-switch-core/src/modules/agent_wiring.rs` 的目标 id、状态串、
 * 分类串**逐字对齐**（发布后不得改名）。
 */

import type { ProbeClass, WiringPlanEntry, WiringVerifyStatus } from "./types";

/** 首批接入目标的静态元数据（展示用；文件路径以 Rust 侧规格为准）。 */
export interface WiringTargetMeta {
  /** 稳定目标 id（命令参数 / 状态目录名）。 */
  id: string;
  /** 品牌展示名。 */
  name: string;
  /** 配置格式档位。 */
  format: "json" | "jsonc" | "toml";
  /** 托管块名（JSON 顶层键 / TOML provider 块）。 */
  managedBlock: string;
  /** 相对用户主目录的配置路径段（展示用）。 */
  pathRel: string[];
}

/** 首批 4 个接入目标（与 core `TARGETS` 一一对应）。 */
export const WIRING_TARGETS: WiringTargetMeta[] = [
  {
    id: "claude-code",
    name: "Claude Code",
    format: "json",
    managedBlock: "env",
    pathRel: [".claude", "settings.json"],
  },
  {
    id: "codex",
    name: "Codex",
    format: "toml",
    managedBlock: "model_providers.buddy-switch",
    pathRel: [".codex", "config.toml"],
  },
  {
    id: "opencode",
    name: "opencode",
    format: "jsonc",
    managedBlock: "provider",
    pathRel: [".config", "opencode", "opencode.jsonc"],
  },
  {
    id: "dsh",
    name: "DeepSeek Harness",
    format: "json",
    managedBlock: "profiles",
    pathRel: [".dsh", "profiles.json"],
  },
];

/** 按 id 取目标元数据；未知 id 返回 `null`（前端不编造目标）。 */
export function wiringTargetMeta(id: string): WiringTargetMeta | null {
  return WIRING_TARGETS.find((target) => target.id === id) ?? null;
}

/** 接入状态 → 共享词条键。 */
export function wiringStatusLabelKey(status: WiringVerifyStatus): string {
  switch (status) {
    case "wired":
      return "shared.wiring.status.wired";
    case "drifted":
      return "shared.wiring.status.drifted";
    case "parse-failed":
      return "shared.wiring.status.parseFailed";
    case "not-wired":
    default:
      return "shared.wiring.status.notWired";
  }
}

/** 测通分类 → 共享词条键（四类错误 + 成功）。 */
export function probeClassLabelKey(probeClass: ProbeClass): string {
  switch (probeClass) {
    case "ok":
      return "shared.wiring.test.ok";
    case "auth_failed":
      return "shared.wiring.test.authFailed";
    case "quota_exceeded":
      return "shared.wiring.test.quotaExceeded";
    case "model_not_found":
      return "shared.wiring.test.modelNotFound";
    case "unreachable":
    default:
      return "shared.wiring.test.unreachable";
  }
}

/**
 * 从 OpenAI 兼容 base（含 `/v1`）推导网关根地址（去掉末尾 `/v1` 与多余斜杠）。
 * Anthropic 系客户端需要根地址自己拼端点；取不到有意义的根时原样返回。
 */
export function rootUrlOf(baseUrl: string): string {
  const trimmed = baseUrl.trim().replace(/\/+$/, "");
  return trimmed.replace(/\/v1$/i, "");
}

/** 预检条目里是否存在需要改动的字段（`same` 之外都算要改）。 */
export function planHasChanges(entries: WiringPlanEntry[]): boolean {
  return entries.some((entry) => entry.state !== "same");
}

/** 漂移条目数（面板提示用）。 */
export function driftEntryCount(entries: WiringPlanEntry[]): number {
  return entries.filter((entry) => entry.state !== "same").length;
}

// ---------------------------------------------------------------------------
// D3 · Key 绑定（client / model_plan / models）前端口径
// ---------------------------------------------------------------------------

/** 模型方案枚举（与后端 `model_plan` 线串一致，发布后不得改名）。 */
export const MODEL_PLANS = ["primary", "backup", "default"] as const;

/** 绑定客户端 id 集合（= 首批接入目标；空 ⇒ 通用 Key）。 */
export const BINDING_CLIENT_IDS: string[] = WIRING_TARGETS.map((target) => target.id);

/**
 * 模型清单文本解析：按逗号 / 分号 / 换行 / 空白分隔，逐项 trim、去空、去重保序。
 * 与后端「models 不得含空值」口径一致；空清单表示不限模型。
 */
export function parseModelList(text: string): string[] {
  return [
    ...new Set(
      text
        .split(/[\s,;，；\n]+/)
        .map((item) => item.trim())
        .filter(Boolean),
    ),
  ];
}

/** 方案是否在册：空 ⇒ 跟随默认（合法）；否则必须是 `primary` / `backup` / `default`。 */
export function isValidModelPlan(plan: string | null | undefined): boolean {
  return plan == null || plan === "" || (MODEL_PLANS as readonly string[]).includes(plan);
}

/** 客户端是否在册：空 ⇒ 通用 Key（合法）；否则必须是首批目标 id。 */
export function isValidBindingClient(client: string | null | undefined): boolean {
  return client == null || client === "" || BINDING_CLIENT_IDS.includes(client);
}

/** 方案 → 展示词条键；空方案返回 `null`（不渲染方案徽章）。 */
export function modelPlanLabelKey(plan: string | null | undefined): string | null {
  if (plan == null || plan === "") return null;
  return `shared.wiring.key.plan.${plan}`;
}
