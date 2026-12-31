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

/** 客户端跨子系统能力（与 core `ClientCaps` 逐字对齐；后端由会话 / MCP 注册表现算）。 */
export interface WiringTargetCaps {
  /** 有本地会话扫描器（会话浏览 / 用量回算）。 */
  sessions: boolean;
  /** 在 MCP 支持矩阵内（可下发 MCP 服务器）。 */
  mcp: boolean;
}

/** 接入目标的静态元数据（展示用；文件路径以 Rust 侧规格为准）。 */
export interface WiringTargetMeta {
  /** 稳定目标 id（命令参数 / 状态目录名）。 */
  id: string;
  /** 跨子系统统一客户端键（sessions / mcp 用同一套 id；`claude-code` → `claude`）。 */
  clientId: string;
  /** 写入语义：`true` = 合并式（只写托管块，保留客户端既有配置）。 */
  additive: boolean;
  /** 跨子系统能力（与后端 `caps` 现算结果对拍）。 */
  caps: WiringTargetCaps;
  /** 品牌展示名。 */
  name: string;
  /** 配置格式档位。 */
  format: "json" | "jsonc" | "toml" | "env" | "yaml";
  /** 托管块名（JSON 顶层键 / TOML provider 块 / Env·Yaml 顶层键；`__root__` 表示根级合并）。 */
  managedBlock: string;
  /** 相对用户主目录的配置路径段（展示用）。 */
  pathRel: string[];
  /** 不可写（fail-closed）：真实配置结构当前框架无法安全落盘，前端禁用写入并展示原因。 */
  disabled?: boolean;
  /** 不可写原因（与后端 `agent.wiring.unsupported` 口径一致）。 */
  disabledReason?: string;
}

/** 接入目标（与 core `TARGETS` 一一对应，共 14 个客户端 Agent）。 */
export const WIRING_TARGETS: WiringTargetMeta[] = [
  {
    id: "claude-code",
    clientId: "claude",
    additive: true,
    caps: { sessions: true, mcp: true },
    name: "Claude Code",
    format: "json",
    managedBlock: "env",
    pathRel: [".claude", "settings.json"],
  },
  {
    id: "codex",
    clientId: "codex",
    additive: true,
    caps: { sessions: true, mcp: true },
    name: "Codex",
    format: "toml",
    managedBlock: "model_providers.buddy-switch",
    pathRel: [".codex", "config.toml"],
  },
  {
    id: "opencode",
    clientId: "opencode",
    additive: true,
    caps: { sessions: true, mcp: true },
    name: "opencode",
    format: "jsonc",
    managedBlock: "provider",
    pathRel: [".config", "opencode", "opencode.jsonc"],
  },
  {
    // 已落地（v16 收尾）：多 profile 补丁序列（profiles/{web,desktop,headless,acp}/
    // cordis.patch.yml）+ .credentials.yaml 顶层 refs + .env 三件联动，后端见
    // crates/buddy-switch-core/src/modules/agent_wiring/dsh.rs。
    id: "dsh",
    clientId: "dsh",
    additive: true,
    caps: { sessions: true, mcp: true },
    name: "DeepSeek Harness",
    format: "yaml",
    managedBlock: "providers",
    pathRel: [".dsh", "cordis.patch.yml"],
  },
  {
    id: "kimi",
    clientId: "kimi",
    additive: true,
    caps: { sessions: true, mcp: true },
    name: "Kimi Code",
    format: "toml",
    managedBlock: "providers.buddy-switch",
    pathRel: [".kimi-code", "config.toml"],
  },
  {
    id: "zcode",
    clientId: "zcode",
    additive: true,
    caps: { sessions: true, mcp: true },
    name: "ZCode",
    format: "json",
    managedBlock: "provider",
    pathRel: [".zcode", "v2", "provider_config.json"],
  },
  {
    id: "codebuddy",
    clientId: "codebuddy",
    additive: true,
    caps: { sessions: true, mcp: true },
    name: "CodeBuddy",
    format: "json",
    managedBlock: "models",
    pathRel: [".codebuddy", "models.json"],
  },
  {
    id: "gemini",
    clientId: "gemini",
    additive: true,
    caps: { sessions: true, mcp: true },
    name: "Gemini CLI",
    format: "env",
    managedBlock: "buddy-switch",
    pathRel: [".gemini", ".env"],
  },
  {
    id: "copilot",
    clientId: "copilot",
    additive: true,
    caps: { sessions: true, mcp: true },
    name: "GitHub Copilot",
    format: "json",
    managedBlock: "providers",
    pathRel: [".copilot", "providers.json"],
  },
  {
    id: "pi",
    clientId: "pi",
    additive: true,
    caps: { sessions: true, mcp: true },
    name: "Pi",
    format: "json",
    managedBlock: "providers",
    pathRel: [".pi", "agent", "models.json"],
  },
  {
    id: "grokbuild",
    clientId: "grokbuild",
    additive: true,
    caps: { sessions: true, mcp: true },
    name: "Grok Build",
    format: "toml",
    managedBlock: "models.buddy-switch",
    pathRel: [".grok", "config.toml"],
  },
  {
    id: "mcode",
    clientId: "mcode",
    additive: true,
    caps: { sessions: true, mcp: true },
    name: "MiniMax Code",
    format: "yaml",
    managedBlock: "custom_provider",
    pathRel: [".minimax", "config.yaml"],
  },
  {
    id: "agy",
    clientId: "agy",
    additive: true,
    caps: { sessions: true, mcp: true },
    name: "Antigravity",
    format: "json",
    managedBlock: "__root__",
    pathRel: [".gemini", "config", "config.json"],
  },
  {
    id: "omp",
    clientId: "omp",
    additive: true,
    caps: { sessions: true, mcp: true },
    name: "Oh My Pi",
    format: "yaml",
    managedBlock: "providers",
    pathRel: [".omp", "agent", "models.yml"],
  },
];

/** 按 id 取目标元数据；未知 id 返回 `null`（前端不编造目标）。 */
export function wiringTargetMeta(id: string): WiringTargetMeta | null {
  return WIRING_TARGETS.find((target) => target.id === id) ?? null;
}

/** 目标是否 fail-closed 不可写（静态元数据口径；后端 verify 还会返回 `unsupported: true`）。 */
export function wiringTargetDisabled(id: string): boolean {
  return wiringTargetMeta(id)?.disabled === true;
}

/**
 * 接线目标 id → 插件 logo id 别名表。
 * 接线 `claude-code` 与插件 `claude` 是同一客户端；其余目标 id 与插件 id 一致，无需别名。
 */
const WIRING_LOGO_ALIASES: Record<string, string> = {
  "claude-code": "claude",
};

/** 取该接线目标对应的品牌 logo id（无别名时回退目标 id 本身）。 */
export function wiringLogoId(wiringId: string): string {
  return WIRING_LOGO_ALIASES[wiringId] ?? wiringId;
}

/**
 * dsh 旧命名条目只读探测（与 core `verify_dsh` 返回的 `legacy` 字段对齐；
 * 仅 dsh 目标可能返回，非 dsh 目标缺省）。
 */
export interface WiringTargetLegacy {
  /** 探测到任一旧 buddy 路由 / 旧 refs / 旧 env。 */
  detected?: boolean;
  /** 旧条目与新 buddy-switch 托管条目并存。 */
  coexistence?: boolean;
}

/**
 * dsh 旧条目清理入口是否可见（v17.2 产品裁决：无旧条目不再常驻入口）。
 *
 * 仅当后端状态明确返回 `legacy.detected === true` 时渲染；`status` 缺失、
 * `legacy` 缺失或 `detected === false` 一律隐藏（探测未返回时也不显示，避免误展示）。
 */
export function wiringCleanupEntryVisible(legacy: WiringTargetLegacy | null | undefined): boolean {
  return legacy?.detected === true;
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

/** 绑定客户端 id 集合（= 接入目标；空 ⇒ 通用 Key）。 */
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

/** 客户端是否在册：空 ⇒ 通用 Key（合法）；否则必须是接入目标 id。 */
export function isValidBindingClient(client: string | null | undefined): boolean {
  return client == null || client === "" || BINDING_CLIENT_IDS.includes(client);
}

/** 方案 → 展示词条键；空方案返回 `null`（不渲染方案徽章）。 */
export function modelPlanLabelKey(plan: string | null | undefined): string | null {
  if (plan == null || plan === "") return null;
  return `shared.wiring.key.plan.${plan}`;
}

// ---------------------------------------------------------------------------
// v17 · 多模型清单透传（桌面 agent_wiring_plan/apply 的 models 载荷）
//
// 与 Rust `agent_wiring::WiringModel` 的 `#[serde(rename_all = "camelCase")]`
// 逐字对齐：`contextWindow` / `maxTokens` / `reasoningEfforts`。
// 前端只做无副作用的目录归一，真实写入仍由 core 完成（不在此拼配置文件）。
// ---------------------------------------------------------------------------

/** 透传给 `agent_wiring_plan` / `agent_wiring_apply` 的单条模型（camelCase）。 */
export interface WiringModelInput {
  /** 模型 id（dsh `models[].id`）。 */
  id: string;
  /** 展示名；缺省由 core 回退为 id。 */
  name?: string;
  /** 上下文窗口。 */
  contextWindow?: number;
  /** 最大输出 token。 */
  maxTokens?: number;
  /** 输入模态（`text` / `image`）。 */
  input?: string[];
  /** 推理档位：dsh 口径为对象映射（`{ low: "low" }`）或 `false`；其它值原样透传。 */
  reasoningEfforts?: unknown;
}

/** 前端模型目录条目的最小结构（兼容网关 `CatalogModel` 的 snake_case 与已归一 camelCase）。 */
export interface WiringModelCatalogEntry {
  id: string;
  name?: string | null;
  context_window?: number | null;
  contextWindow?: number | null;
  max_tokens?: number | null;
  maxTokens?: number | null;
  input?: string[] | null;
  /** 网关目录的图片能力标记；无显式 `input` 时映射为 `["text","image"]`。 */
  supports_images?: boolean | null;
  /** 网关目录的思考档位（字符串数组，如 `["low","high"]`）。 */
  reasoning_efforts?: string[] | null;
  /** 已归一的 dsh 形状（对象 / `false`）；存在时优先于 snake_case 数组。 */
  reasoningEfforts?: unknown;
}

/** 台账 / 供应商模型来源：裸 id 字符串或目录对象。 */
export type WiringModelSource = string | WiringModelCatalogEntry;

function positiveInt(value: unknown): number | undefined {
  if (typeof value === "number" && Number.isFinite(value) && value >= 0) {
    return Math.floor(value);
  }
  return undefined;
}

/**
 * 归一 `reasoningEfforts` 为 core/dsh 可写形状：
 * - `undefined` / `null` → `undefined`（不写该键）；
 * - `false` → 原样保留（dsh 支持「显式关闭推理」口径）；
 * - 对象 → 原样透传；
 * - 非空字符串数组（网关目录档位）→ dsh 真实形状对象 `{ [effort]: effort }`；
 * - 空数组 / 其它类型 → `undefined`（不臆造档位）。
 */
export function normalizeReasoningEfforts(value: unknown): unknown {
  if (value === undefined || value === null) return undefined;
  if (value === false) return false;
  if (Array.isArray(value)) {
    const efforts = value.filter(
      (item): item is string => typeof item === "string" && item.trim().length > 0,
    );
    if (efforts.length === 0) return undefined;
    return Object.fromEntries(efforts.map((effort) => [effort, effort]));
  }
  if (typeof value === "object") return value;
  return undefined;
}

/**
 * 把台账 / 供应商模型列表归一为 `agent_wiring_plan/apply` 的 `models` 载荷：
 * 去空 id、按 id 去重保序；裸字符串按 `{ id, name: id }` 处理；目录对象做
 * snake_case → camelCase 映射与 `reasoning_efforts` 归一。空输入返回 `[]`。
 */
export function buildWiringModels(
  entries: readonly WiringModelSource[] | null | undefined,
): WiringModelInput[] {
  if (!entries) return [];
  const seen = new Set<string>();
  const out: WiringModelInput[] = [];
  for (const entry of entries) {
    if (typeof entry === "string") {
      const id = entry.trim();
      if (!id || seen.has(id)) continue;
      seen.add(id);
      out.push({ id, name: id });
      continue;
    }
    const id = (entry.id ?? "").trim();
    if (!id || seen.has(id)) continue;
    seen.add(id);

    const name =
      typeof entry.name === "string" && entry.name.trim().length > 0
        ? entry.name.trim()
        : undefined;
    const contextWindow = positiveInt(entry.contextWindow ?? entry.context_window);
    const maxTokens = positiveInt(entry.maxTokens ?? entry.max_tokens);

    let input: string[] | undefined;
    if (Array.isArray(entry.input)) {
      const list = entry.input.filter(
        (item): item is string => typeof item === "string" && item.trim().length > 0,
      );
      if (list.length > 0) input = list;
    } else if (entry.supports_images === true) {
      input = ["text", "image"];
    }

    const reasoningEfforts = normalizeReasoningEfforts(
      entry.reasoningEfforts !== undefined ? entry.reasoningEfforts : entry.reasoning_efforts,
    );

    const model: WiringModelInput = { id };
    if (name) model.name = name;
    if (contextWindow !== undefined) model.contextWindow = contextWindow;
    if (maxTokens !== undefined) model.maxTokens = maxTokens;
    if (input) model.input = input;
    if (reasoningEfforts !== undefined) model.reasoningEfforts = reasoningEfforts;
    out.push(model);
  }
  return out;
}
