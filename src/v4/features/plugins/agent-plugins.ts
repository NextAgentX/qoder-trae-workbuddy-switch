// Agent 插件统一模型（v13 原型对齐）。
//
// 唯一事实来源：docs/prototype/iteration-2026-12-v13.html
//   - V10_FEATURES / V10_AGENTS：第 10758–10813 行（v10 层，html 内联）
//   - V11_LOGOS：第 11766–11787 行（官方 logo，见 ./agent-logos）
//   - 额度页筛选条：v10-agentbar / v11 渲染（第 11323–11360、11834–11860 行）
// 规格：docs/specs/PROTOTYPE-AGENT-PLUGIN-V10-2026-12.md §1–§10。
//
// 本文件只放纯数据与查询函数，不依赖 React / store，便于 vitest 直接覆盖。

/** 功能集 id（原型 V10_FEATURES 的 8 个 key）。 */
export type AgentFeatureId =
  | "api2"
  | "checkin"
  | "quota"
  | "config"
  | "automation"
  | "privacy"
  | "bind"
  | "usage";

/** 插件分组：account = 提供账号与 2API（6 个）；client = 接入与用量（14 个）。 */
export type AgentPluginKind = "account" | "client";

/**
 * v14 可登录方式（机器可读，文案由 UI 统一映射）。
 *
 * - `browser-oauth`：内置浏览器走平台 OAuth 登录后收割会话；
 * - `device-code`：设备码授权（展示 user code → 平台页面确认 → 轮询换 token）；
 * - `oauth-callback`：第三方 OAuth 回调（Google / ChatGPT / 网页授权 loopback）；
 * - `sms`：手机号 + 短信验证码；
 * - `manual-credential`：手动粘贴 token / cookie / API Key；
 * - `local-import`：从本机对应客户端只读导入登录态；
 * - `cli-signin`：拉起平台 CLI 自身的登录命令并收割链接 / 凭据。
 */
export type LoginKind =
  | "browser-oauth"
  | "device-code"
  | "oauth-callback"
  | "sms"
  | "manual-credential"
  | "local-import"
  | "cli-signin";

/** 上游 2API 协议：转 API 后对外暴露 / 向上游适配的协议。 */
export type UpstreamProtocol = "openai" | "anthropic" | "gemini" | "mixed";

export interface AgentFeatureMeta {
  id: AgentFeatureId;
  /** 原型 chip 文案（2API / 签到 / 额度 / 配置 / 自动化 / 隐私 / 接入 / 用量）。 */
  label: string;
  /** 原型 title 提示（V10_FEATURES.tip）。 */
  tip: string;
}

export interface AgentPlugin {
  /** 原型 V10_AGENTS 的 key，同时是 V11_LOGOS 的 key。 */
  id: string;
  name: string;
  kind: AgentPluginKind;
  /** 功能集 id 列表，顺序与原型逐条一致。 */
  features: AgentFeatureId[];
  /** 卡片副标题（原型 role）。 */
  role: string;
  /** 卡片说明（原型 note，关闭态文案由 UI 统一生成）。 */
  note: string;
  /** 原型 monogram（仅数据对照/旧测试用；UI 一律使用官方 logo，不做字母替代）。 */
  mono: string;
  /** 原型品牌色（卡片强调色 / 关闭置灰参考）。 */
  color: string;
  /** 账号型：是否为网关平台（WorkBuddy / Trae / Qoder）。 */
  gateway?: boolean;
  /** 账号型：是否为独立账本（豆包 / Loomy / 小浣熊）。 */
  externalLedger?: boolean;
  /** 独立账本 2API 端口（原型 ext.port）。 */
  port?: number;
  /** 真实账号 scope 映射（对齐 src/v4/store.ts PLATFORM_SCOPES）；接入型为空。 */
  accountScopes: string[];
  /** 映射到旧额度平台筛选 V4PlatformKey（仅账号型）。 */
  legacyPlatform?: "workbuddy" | "trae" | "qoder" | "external";
  /** 映射到用量统计 appType（src/lib/api/usage-stats）；无后端映射时为 null。 */
  appType: string | null;

  /** v14：该 Agent 是否在「账号」页可登录（可持有账号）。 */
  loginable: boolean;
  /** v14：可行的登录方式（按推荐顺序）。 */
  loginKinds: LoginKind[];
  /** v14：账号是否可被转换为 2API 上游（仅指已接通可调度；适配位未接线为 false）。 */
  api2: boolean;
  /** v14：2API 真实状态：`ready`（已接通）/ `planned`（适配位，转发待接线）/ `config`（按本地 CLI 配置或显式覆盖发现 base）/ null。 */
  api2Status?: "ready" | "planned" | "config" | null;
  /** v14：是否存在真实可调度的签到动作。 */
  checkin: boolean;
  /** v14：签到真实状态：`ready` / `planned` / null。 */
  checkinStatus?: "ready" | "planned" | null;
  /** v14：上游适配协议；无上游时为 null。 */
  upstreamProtocol: UpstreamProtocol | null;
  /** v14：上游 base URL（参考 magpie provider 协议）；由后端按区域覆盖时为 null。 */
  upstreamBase: string | null;
  /** v15 R3：base 仅来自公开参考、未在仓内有 provider 实现时的标注（默认可用、可改）。 */
  upstreamBaseNote?: string;
  /** v14：签到端点（magpie/cc-switch 协议为准）；无签到时为 null。 */
  checkinEndpoint: string | null;
}

/** 8 种功能集（顺序即原型 V10_FEATURES 声明顺序）。 */
export const AGENT_FEATURE_ORDER: AgentFeatureId[] = [
  "api2",
  "checkin",
  "quota",
  "config",
  "automation",
  "privacy",
  "bind",
  "usage",
];

export const AGENT_FEATURES: Record<AgentFeatureId, AgentFeatureMeta> = {
  api2: { id: "api2", label: "2API", tip: "提供 2API 网关端口与账号池" },
  checkin: { id: "checkin", label: "签到", tip: "支持每日签到与签到状态" },
  quota: { id: "quota", label: "额度", tip: "额度、积分与用量总览" },
  config: { id: "config", label: "配置", tip: "配置分区与写入" },
  automation: { id: "automation", label: "自动化", tip: "自动化任务与定时" },
  privacy: { id: "privacy", label: "隐私", tip: "隐私与安全分区" },
  bind: { id: "bind", label: "接入", tip: "接入配置与模型绑定" },
  usage: { id: "usage", label: "用量", tip: "请求日志与用量统计" },
};

/** 额度页筛选条「全部」控件 id（原型 state.v9.agent = "all"）。 */
export const AGENT_FILTER_ALL_ID = "all";

/**
 * 20 个 Agent 插件，顺序与原型 V10_AGENTS 完全一致：
 * 前 6 个「提供账号与 2API」，后 14 个「接入与用量」。
 * 原型依据：v13 html 第 10767–10813 行。
 */
export const AGENT_PLUGINS: AgentPlugin[] = [
  // —— 提供账号与 2API（6） ——
  {
    id: "workbuddy",
    name: "WorkBuddy",
    kind: "account",
    features: ["api2", "checkin", "quota", "config", "automation", "privacy", "usage"],
    role: "账号池 · 配置 / 自动化 / 隐私分区",
    note: "账号与登录、客户端、CodeBuddy CLI、计划任务、签到与积分、权限与诊断、日志、存储与缓存；统一 Token 账本按 Agent 统计。",
    mono: "WB",
    color: "#0ec889",
    gateway: true,
    accountScopes: ["wb-cn", "wb-global"],
    legacyPlatform: "workbuddy",
    appType: null,
    loginable: true,
    loginKinds: ["browser-oauth", "manual-credential", "local-import"],
    api2: true,
    api2Status: "ready",
    checkin: true,
    checkinStatus: "ready",
    upstreamProtocol: "mixed",
    upstreamBase: null,
    checkinEndpoint: null,
  },
  {
    id: "trae",
    name: "Trae",
    kind: "account",
    features: ["api2", "checkin", "quota", "config", "automation", "privacy", "usage"],
    role: "账号池 · 配置 / 自动化 / 隐私分区",
    note: "账号与登录、客户端、端口与网络、计划任务、签到与积分、权限与诊断、日志；统一 Token 账本按 Agent 统计。",
    mono: "TR",
    color: "#32F08C",
    gateway: true,
    accountScopes: ["trae-cn", "trae-global"],
    legacyPlatform: "trae",
    appType: null,
    loginable: true,
    loginKinds: ["browser-oauth", "manual-credential", "local-import"],
    api2: true,
    api2Status: "ready",
    checkin: true,
    checkinStatus: "ready",
    upstreamProtocol: "mixed",
    upstreamBase: null,
    checkinEndpoint: "https://api.trae.cn/trae/api/v2/ug/checkin_credits",
  },
  {
    id: "qoder",
    name: "Qoder",
    kind: "account",
    features: ["api2", "checkin", "quota", "config", "automation", "usage"],
    role: "账号池 · 配置 / 自动化分区",
    note: "账号与登录、客户端、端口与网络、计划任务（含自动签到）；统一 Token 账本按 Agent 统计。",
    mono: "QD",
    color: "#1F6FEB",
    gateway: true,
    accountScopes: ["qoder-cn", "qoder-global"],
    legacyPlatform: "qoder",
    appType: null,
    loginable: true,
    loginKinds: ["device-code", "manual-credential", "local-import"],
    api2: true,
    api2Status: "ready",
    checkin: true,
    checkinStatus: "ready",
    upstreamProtocol: "mixed",
    upstreamBase: null,
    checkinEndpoint: "https://openapi.qoder.com.cn/sash/api/v1/me/campaigns",
  },
  {
    id: "doubao",
    name: "豆包",
    kind: "account",
    features: ["api2", "checkin", "quota", "automation"],
    role: "账号池 · 2API · 每日签到 · 自动化",
    note: "账号与登录（网页 Cookie / 应用内浏览器）、每日签到领积分、2API 端口 57896、余额与用量独立账本。",
    mono: "豆",
    color: "#3B82F6",
    externalLedger: true,
    port: 57896,
    accountScopes: ["doubao-cn"],
    legacyPlatform: "external",
    appType: null,
    loginable: true,
    loginKinds: ["browser-oauth", "manual-credential", "local-import"],
    api2: true,
    api2Status: "ready",
    checkin: true,
    checkinStatus: "ready",
    upstreamProtocol: "openai",
    upstreamBase: null,
    checkinEndpoint: null,
  },
  {
    id: "loomy",
    name: "Loomy",
    kind: "account",
    features: ["api2", "quota"],
    role: "账号池 · 2API",
    note: "账号与登录（客户端导入 / 短信验证码）、2API 端口 57897、余额与用量独立账本。",
    mono: "L",
    color: "#8B5CF6",
    externalLedger: true,
    port: 57897,
    accountScopes: ["loomy-cn"],
    legacyPlatform: "external",
    appType: null,
    loginable: true,
    loginKinds: ["sms", "local-import"],
    api2: true,
    api2Status: "ready",
    checkin: false,
    checkinStatus: "planned",
    upstreamProtocol: "openai",
    upstreamBase: null,
    checkinEndpoint: null,
  },
  {
    id: "raccoon",
    name: "小浣熊",
    kind: "account",
    features: ["api2", "quota"],
    role: "账号池 · 2API",
    note: "账号与登录（网页授权 / xhx_token）、2API 端口 57898、余额与用量独立账本。",
    mono: "浣",
    color: "#F59E0B",
    externalLedger: true,
    port: 57898,
    accountScopes: ["raccoon-cn"],
    legacyPlatform: "external",
    appType: null,
    loginable: true,
    loginKinds: ["oauth-callback", "manual-credential"],
    api2: true,
    api2Status: "ready",
    checkin: false,
    checkinStatus: "planned",
    upstreamProtocol: "openai",
    upstreamBase: null,
    checkinEndpoint: null,
  },
  // —— 接入与用量（14） ——
  {
    id: "claude",
    name: "Claude Code",
    kind: "client",
    features: ["bind", "usage"],
    role: "接入 · 用量",
    note: "Anthropic 官方 CLI；经 2API 网关接入，用量与请求日志归入本 Agent。",
    mono: "CC",
    color: "#D97757",
    accountScopes: [],
    appType: "claude-code",
    loginable: false,
    loginKinds: [],
    api2: false,
    checkin: false,
    upstreamProtocol: null,
    upstreamBase: null,
    checkinEndpoint: null,
  },
  {
    id: "codex",
    name: "Codex",
    kind: "client",
    features: ["bind", "usage"],
    role: "接入 · 用量",
    note: "OpenAI Codex CLI；经 2API 网关接入，用量与请求日志归入本 Agent。",
    mono: "CX",
    color: "#10A37F",
    accountScopes: [],
    appType: "codex",
    loginable: false,
    loginKinds: [],
    api2: false,
    checkin: false,
    upstreamProtocol: null,
    upstreamBase: null,
    checkinEndpoint: null,
  },
  {
    id: "opencode",
    name: "OpenCode",
    kind: "client",
    features: ["bind", "usage"],
    role: "接入 · 用量",
    note: "开源终端编码 Agent；经 2API 网关接入，用量与请求日志归入本 Agent。",
    mono: "OC",
    color: "#111827",
    accountScopes: [],
    appType: "opencode",
    loginable: false,
    loginKinds: [],
    api2: false,
    checkin: false,
    upstreamProtocol: null,
    upstreamBase: null,
    checkinEndpoint: null,
  },
  {
    id: "dsh",
    name: "DSH",
    kind: "client",
    features: ["bind", "usage"],
    role: "接入 · 用量",
    note: "DeepSeek 终端 Agent；经 2API 网关接入，用量与请求日志归入本 Agent。",
    mono: "DSH",
    color: "#6366F1",
    accountScopes: [],
    appType: null,
    loginable: false,
    loginKinds: [],
    api2: false,
    checkin: false,
    upstreamProtocol: null,
    upstreamBase: null,
    checkinEndpoint: null,
  },
  {
    id: "kimi",
    name: "Kimi",
    kind: "client",
    features: ["bind", "usage", "api2"],
    role: "接入 · 用量 · 2API",
    note: "月之暗面 Kimi Code；账号可手动导入本机 token / cookie，经 2API 网关作为上游，用量与请求日志归入本 Agent。",
    mono: "K",
    color: "#111827",
    accountScopes: ["kimi-cn"],
    appType: null,
    loginable: true,
    loginKinds: ["manual-credential", "local-import"],
    api2: true,
    api2Status: "ready",
    checkin: false,
    checkinStatus: "planned",
    upstreamProtocol: "openai",
    upstreamBase: "https://api.moonshot.cn/v1",
    upstreamBaseNote: "base 来自公开 OpenAI 兼容参考（仓内无 Kimi provider 实现），默认可用、可改",
    checkinEndpoint: null,
  },
  {
    id: "zcode",
    name: "ZCode",
    kind: "client",
    features: ["bind", "usage", "api2"],
    role: "接入 · 用量 · 2API",
    note: "智谱 ZCode；账号可从本机 CLI 配置导入或手动粘贴凭据，经 2API 网关按 Anthropic 协议作为上游（api.z.ai / bigmodel.cn）。",
    mono: "Z",
    color: "#0EA5E9",
    accountScopes: ["zcode-cn"],
    appType: null,
    loginable: true,
    loginKinds: ["local-import", "manual-credential"],
    api2: true,
    api2Status: "ready",
    checkin: false,
    checkinStatus: "planned",
    upstreamProtocol: "anthropic",
    upstreamBase: "https://api.z.ai/api/anthropic",
    checkinEndpoint: null,
  },
  {
    id: "codebuddy",
    name: "CodeBuddy",
    kind: "client",
    features: ["bind", "usage", "api2"],
    role: "接入 · 用量 · 2API",
    note: "腾讯 CodeBuddy；账号可经 CLI 登录或手动凭据导入。2API 按本机 models.json（~/.codebuddy/models.json 或 CODEBUDDY_CONFIG_DIR）发现 base 与模型，也可在 upstream_adapters.json / 环境变量显式覆盖；发现后经 2API 网关作为上游。",
    mono: "CB",
    color: "#0EA5E9",
    accountScopes: ["codebuddy-cn"],
    appType: null,
    loginable: true,
    loginKinds: ["cli-signin", "manual-credential", "local-import"],
    api2: true,
    api2Status: "config",
    checkin: false,
    checkinStatus: "planned",
    upstreamProtocol: "openai",
    upstreamBase: null,
    checkinEndpoint: null,
  },
  {
    id: "gemini",
    name: "Gemini",
    kind: "client",
    features: ["bind", "usage", "api2"],
    role: "接入 · 用量 · 2API",
    note: "Google Gemini CLI；Google OAuth 回调登录，经 2API 网关按 Gemini / OpenAI 兼容协议作为上游（generativelanguage.googleapis.com）。",
    mono: "G",
    color: "#4285F4",
    accountScopes: ["gemini-cn"],
    appType: "gemini",
    loginable: true,
    loginKinds: ["local-import", "manual-credential"],
    api2: true,
    api2Status: "ready",
    checkin: false,
    checkinStatus: "planned",
    upstreamProtocol: "gemini",
    upstreamBase: "https://generativelanguage.googleapis.com/v1beta",
    checkinEndpoint: null,
  },
  {
    id: "copilot",
    name: "GitHub Copilot",
    kind: "client",
    features: ["bind", "usage", "api2"],
    role: "接入 · 用量 · 2API",
    note: "GitHub Copilot CLI；GitHub 设备码授权登录，Copilot token 经 2API 网关作为上游，用量与请求日志归入本 Agent。",
    mono: "CP",
    color: "#24292F",
    accountScopes: ["copilot-cn"],
    appType: null,
    loginable: true,
    loginKinds: ["device-code"],
    api2: true,
    api2Status: "ready",
    checkin: false,
    checkinStatus: "planned",
    upstreamProtocol: "openai",
    upstreamBase: "https://api.githubcopilot.com",
    checkinEndpoint: null,
  },
  {
    id: "pi",
    name: "Pi",
    kind: "client",
    features: ["bind", "usage", "api2"],
    role: "接入 · 用量 · 2API",
    note: "Inflection Pi 终端 Agent；OpenAI Codex OAuth 登录态（access/refresh JWT）导入，经 2API 网关按 OpenAI 协议作为上游。",
    mono: "π",
    color: "#111827",
    accountScopes: ["pi-cn"],
    appType: null,
    loginable: true,
    loginKinds: ["local-import", "manual-credential"],
    api2: true,
    api2Status: "ready",
    checkin: false,
    checkinStatus: "planned",
    upstreamProtocol: "openai",
    upstreamBase: "https://chatgpt.com/backend-api/codex",
    checkinEndpoint: null,
  },
  {
    id: "grokbuild",
    name: "Grok Build",
    kind: "client",
    features: ["bind", "usage", "api2"],
    role: "接入 · 用量 · 2API",
    note: "xAI Grok Build；2API 按 ~/.grok/config.toml（或 GROK_HOME）中自带 api_key 的模型条目发现 base 与模型，也可显式覆盖；Responses 后端暂不支持。订阅走外部插件，固定端点未公开源码。",
    mono: "GB",
    color: "#000000",
    accountScopes: ["grokbuild-cn"],
    appType: null,
    loginable: true,
    loginKinds: ["cli-signin", "manual-credential", "local-import"],
    api2: true,
    api2Status: "config",
    checkin: false,
    checkinStatus: "planned",
    upstreamProtocol: "openai",
    upstreamBase: null,
    checkinEndpoint: null,
  },
  {
    id: "mcode",
    name: "MiniMax Code",
    kind: "client",
    features: ["bind", "usage", "api2", "checkin"],
    role: "接入 · 用量 · 2API · 每日签到",
    note: "MiniMax Code；手动导入 access token，经 2API 网关作为上游；支持每日签到（/status → /claim，agent.minimax.cn / .io）。",
    mono: "MC",
    color: "#FF6B35",
    accountScopes: ["mcode-cn"],
    appType: null,
    loginable: true,
    loginKinds: ["manual-credential", "local-import"],
    api2: true,
    api2Status: "ready",
    checkin: true,
    checkinStatus: "ready",
    upstreamProtocol: "openai",
    upstreamBase: "https://api.minimaxi.com/v1",
    upstreamBaseNote: "OpenAI 兼容 base 为参考推断（签到端点已核实为 agent.minimax.cn），默认可用、可改",
    checkinEndpoint: "https://agent.minimax.cn/minimax-cloud/api/v1/signin",
  },
  {
    id: "agy",
    name: "Antigravity",
    kind: "client",
    features: ["bind", "usage", "api2"],
    role: "接入 · 用量 · 2API",
    note: "Google Antigravity（Agy）；走 Google OAuth 与私有 /v1internal RPC，属合规阻断位：不读取登录态、不模拟桌面客户端协议，2API 暂不可接线，替代路径见状态页证据。",
    mono: "Agy",
    color: "#3B82F6",
    accountScopes: ["agy-cn"],
    appType: null,
    loginable: true,
    loginKinds: ["oauth-callback", "local-import"],
    api2: false,
    api2Status: "planned",
    checkin: false,
    checkinStatus: "planned",
    upstreamProtocol: "mixed",
    upstreamBase: null,
    checkinEndpoint: null,
  },
  {
    id: "omp",
    name: "Oh My Pi",
    kind: "client",
    features: ["bind", "usage", "api2"],
    role: "接入 · 用量 · 2API",
    note: "Oh My Pi 终端 Agent；2API 按本地 models.yml / models.json（~/.omp 或 PI_CONFIG_DIR / PI_CODING_AGENT_DIR）provider 表发现 base 与模型，也可显式覆盖；Responses 后端暂不支持。",
    mono: "OMP",
    color: "#111827",
    accountScopes: ["omp-cn"],
    appType: null,
    loginable: true,
    loginKinds: ["manual-credential", "local-import"],
    api2: true,
    api2Status: "config",
    checkin: false,
    checkinStatus: "planned",
    upstreamProtocol: "openai",
    upstreamBase: null,
    checkinEndpoint: null,
  },
];

/** id → 插件 索引。 */
export const AGENT_PLUGIN_MAP: Record<string, AgentPlugin> = Object.fromEntries(
  AGENT_PLUGINS.map((p) => [p.id, p]),
);

/** 全部 20 个 id（原型 V10_AGENT_IDS）。 */
export const AGENT_IDS: string[] = AGENT_PLUGINS.map((p) => p.id);

/** 6 个账号型 id（原型 V10_ACCOUNT_IDS）。 */
export const AGENT_ACCOUNT_IDS: string[] = AGENT_PLUGINS.filter(
  (p) => p.kind === "account",
).map((p) => p.id);

/** 14 个接入/用量型 id（原型 V10_CLIENT_IDS）。 */
export const AGENT_CLIENT_IDS: string[] = AGENT_PLUGINS.filter(
  (p) => p.kind === "client",
).map((p) => p.id);

/** 3 个独立账本 Agent（豆包 / Loomy / 小浣熊；原型 V10_EXT_IDS）。 */
export const AGENT_EXT_LEDGER_IDS: string[] = AGENT_PLUGINS.filter(
  (p) => p.externalLedger,
).map((p) => p.id);

/** 3 个网关平台 Agent（WorkBuddy / Trae / Qoder）。 */
export const AGENT_GATEWAY_IDS: string[] = AGENT_PLUGINS.filter(
  (p) => p.gateway,
).map((p) => p.id);

export function getAgentPlugin(id: string | null | undefined): AgentPlugin | undefined {
  if (!id) return undefined;
  return AGENT_PLUGIN_MAP[id];
}

export function isAgentPluginId(id: string | null | undefined): id is string {
  return Boolean(id && AGENT_PLUGIN_MAP[id]);
}

export function accountAgents(): AgentPlugin[] {
  return AGENT_PLUGINS.filter((p) => p.kind === "account");
}

export function clientAgents(): AgentPlugin[] {
  return AGENT_PLUGINS.filter((p) => p.kind === "client");
}

/** v14：所有可在账号页登录的 Agent（6 个账号型 + 已接入登录的客户端型）。 */
export function loginableAgents(): AgentPlugin[] {
  return AGENT_PLUGINS.filter((p) => p.loginable);
}

/** v14：2API 具备上游能力的 Agent（含 ready 已接通与 config 待配置；不含 planned 适配位）。 */
export function agentsWithApi2(): AgentPlugin[] {
  return AGENT_PLUGINS.filter((p) => p.api2);
}

/** v14：2API 仍为合规阻断 / 转发待接线的 Agent（徽标按 planned 置灰，不得呈现为可用；config 不入此列）。 */
export function plannedApi2Agents(): AgentPlugin[] {
  return AGENT_PLUGINS.filter((p) => p.api2Status === "planned");
}

/** v14：存在真实签到动作的 Agent。 */
export function agentsWithCheckin(): AgentPlugin[] {
  return AGENT_PLUGINS.filter((p) => p.checkin);
}

export function isLoginableAgent(id: string | null | undefined): boolean {
  return getAgentPlugin(id)?.loginable === true;
}

/** 登录方式机器枚举 → 中文文案（UI 统一映射，避免散落硬编码）。 */
export const LOGIN_KIND_LABELS: Record<LoginKind, string> = {
  "browser-oauth": "浏览器 OAuth 登录",
  "device-code": "设备码授权",
  "oauth-callback": "OAuth 回调登录",
  sms: "短信验证码登录",
  "manual-credential": "粘贴 token / Cookie",
  "local-import": "从本机客户端导入",
  "cli-signin": "CLI 登录",
};

/** 上游协议机器枚举 → 中文文案。 */
export const UPSTREAM_PROTOCOL_LABELS: Record<UpstreamProtocol, string> = {
  openai: "OpenAI 兼容",
  anthropic: "Anthropic 兼容",
  gemini: "Gemini 原生",
  mixed: "混合协议",
};

export function isAccountAgent(id: string | null | undefined): boolean {
  return getAgentPlugin(id)?.kind === "account";
}

export function isClientAgent(id: string | null | undefined): boolean {
  return getAgentPlugin(id)?.kind === "client";
}

export function isIndependentLedgerAgent(id: string | null | undefined): boolean {
  return Boolean(getAgentPlugin(id)?.externalLedger);
}

/** 功能集 id 列表 → 中文标签（按 AGENT_FEATURE_ORDER 排序，保证 chips 顺序稳定）。 */
export function agentFeatureLabels(agent: AgentPlugin): string[] {
  return AGENT_FEATURE_ORDER.filter((f) => agent.features.includes(f)).map(
    (f) => AGENT_FEATURES[f].label,
  );
}

/** 单个功能集徽标：planned 适配位追加「（待接线）」并置灰，不呈现为可用。 */
export function agentFeatureChip(
  agent: AgentPlugin,
  feature: AgentFeatureId,
): { id: AgentFeatureId; label: string; planned: boolean; tip: string } {
  const meta = AGENT_FEATURES[feature];
  const planned =
    feature === "api2"
      ? agent.api2Status === "planned"
      : feature === "checkin"
        ? agent.checkinStatus === "planned"
        : false;
  return {
    id: feature,
    label: planned ? `${meta.label}（待接线）` : meta.label,
    planned,
    tip: planned ? `${meta.tip}（转发待接线）` : meta.tip,
  };
}

/** 功能集徽标列表（含 planned 标记，供卡片 / 筛选条渲染）。 */
export function agentFeatureChips(agent: AgentPlugin) {
  return AGENT_FEATURE_ORDER.filter((f) => agent.features.includes(f)).map((f) => agentFeatureChip(agent, f));
}

/**
 * 筛选条控件 title / aria-label（spec §10.4）：
 * 「名称 · 功能集 · N 个账号」；接入型无账号数时省略末段。
 */
export function agentFilterTitle(agent: AgentPlugin, accountCount?: number): string {
  const feats = agentFeatureLabels(agent).join(" / ");
  const base = `${agent.name} · ${feats}`;
  if (typeof accountCount === "number" && Number.isFinite(accountCount)) {
    return `${base} · ${accountCount} 个账号`;
  }
  return base;
}
