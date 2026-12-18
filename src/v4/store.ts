import { create } from "zustand";
import { persist, createJSONStorage } from "zustand/middleware";

export type V4Dest =
  | "overview"
  | "accounts"
  | "quota"
  | "sessions"
  | "gateway"
  | "routing"
  | "config"
  | "automation"
  | "trust"
  | "plugins"
  | "settings";

export type V4PlatformKey = "all" | "workbuddy" | "trae" | "qoder" | "external";

export const PLATFORM_FILTERS: Record<V4PlatformKey, { label: string }> = {
  all: { label: "全部平台" },
  workbuddy: { label: "WorkBuddy" },
  trae: { label: "Trae" },
  qoder: { label: "Qoder" },
  external: { label: "外部平台" },
};

export const NAV: {
  group: string;
  items: { id: V4Dest; label: string; icon: string }[];
}[] = [
  {
    group: "工作台",
    items: [
      { id: "overview", label: "概览", icon: "dashboard" },
      { id: "accounts", label: "账号", icon: "user" },
      { id: "quota", label: "额度", icon: "chart" },
      { id: "sessions", label: "会话", icon: "session" },
    ],
  },
  {
    group: "连接",
    items: [
      { id: "gateway", label: "网关", icon: "server" },
      { id: "routing", label: "路由", icon: "route" },
    ],
  },
  {
    group: "配置",
    items: [
      { id: "config", label: "配置与接入", icon: "settings2" },
      { id: "automation", label: "自动化", icon: "bot" },
    ],
  },
  {
    group: "安全与扩展",
    items: [
      { id: "plugins", label: "扩展", icon: "plug" },
      { id: "trust", label: "隐私与安全", icon: "shield" },
    ],
  },
];

export const ALL_DESTS: V4Dest[] = [
  ...NAV.flatMap((group) => group.items.map((item) => item.id)),
  "settings",
];

export const DEST_LABEL: Record<V4Dest, string> = {
  overview: "概览",
  accounts: "账号",
  quota: "额度",
  sessions: "会话",
  gateway: "网关",
  routing: "路由",
  config: "配置与接入",
  automation: "自动化",
  trust: "隐私与安全",
  plugins: "扩展",
  settings: "设置",
};

/** 平台筛选项对应的真实作用域（真实应用为 6 个 core + 3 个外部平台）。 */
export const PLATFORM_SCOPES: Record<V4PlatformKey, string[]> = {
  all: ["wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "qoder-global", "doubao-cn", "loomy-cn", "raccoon-cn"],
  workbuddy: ["wb-cn", "wb-global"],
  trae: ["trae-cn", "trae-global"],
  qoder: ["qoder-cn", "qoder-global"],
  external: ["doubao-cn", "loomy-cn", "raccoon-cn"],
};

export function platformKeyOfScope(scope: string): V4PlatformKey {
  if (scope.startsWith("wb-")) return "workbuddy";
  if (scope.startsWith("trae-")) return "trae";
  if (scope.startsWith("qoder-")) return "qoder";
  return "external";
}

export function platformFilterOfScope(scope: string): Exclude<V4PlatformKey, "all"> {
  return platformKeyOfScope(scope) as Exclude<V4PlatformKey, "all">;
}

export function scopeLabelOf(scope: string): string {
  const map: Record<string, string> = {
    "wb-cn": "WorkBuddy · 国内版",
    "wb-global": "WorkBuddy · 国际版",
    "trae-cn": "Trae · 国内版",
    "trae-global": "Trae · 国际版",
    "qoder-cn": "Qoder · 国内版",
    "qoder-global": "Qoder · 国际版",
    "doubao-cn": "豆包 · 外部平台",
    "loomy-cn": "Loomy · 外部平台",
    "raccoon-cn": "Raccoon · 外部平台",
  };
  return map[scope] ?? scope;
}

export type V4Drawer =
  | { type: "axes" }
  | { type: "design-notes" }
  | { type: "add-account" }
  | { type: "batch-checkin" }
  | { type: "account"; payload: string }
  | { type: "trace"; payload: string }
  | { type: "key-new" }
  | { type: "rule"; payload: string }
  | { type: "mw-config"; payload: string }
  | { type: "group-new" }
  | { type: "auto-new" }
  | { type: "auto-edit"; payload: string }
  | { type: "consent" }
  | { type: "open-manifest" }
  | { type: "mask-rule-add" }
  | { type: "sync-config" }
  | { type: "plugin-detail"; payload: string }
  | { type: "profile" }
  | { type: "diff" }
  | { type: "profile-local" }
  | { type: "impact"; payload: string }
  | { type: "tls" }
  | { type: "help"; payload?: string };

export interface AuditEntry {
  time: string;
  kind: string;
  text: string;
  result: string;
}

export interface V4Rule {
  id: string;
  order: number;
  name: string;
  locked?: boolean;
  draft?: boolean;
  enabled: boolean;
  when: string[];
  then: string[];
  match: string;
}

export interface V4Middleware {
  id: string;
  name: string;
  hook: string;
  on: boolean;
  key?: boolean;
  desc: string;
}

export interface V4AutoRule {
  id: string;
  name: string;
  on: boolean;
  when: string;
  action: string;
  last: string;
}

export interface V4Alert {
  id: string;
  scope: string;
  title: string;
  desc: string;
  tone: "warn" | "bad" | "info" | "ok";
  at: string;
}

function nowHM(): string {
  const d = new Date();
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

const INITIAL_RULES: V4Rule[] = [
  { id: "hard-filters", order: 0, name: "硬约束（内置）", locked: true, enabled: true, draft: false, when: ["disabled", "冷却中", "needs_relogin", "model_allowed"], then: ["skip 候选"], match: "内置 · 先于一切规则" },
  { id: "expiring-first", order: 10, name: "额度临期优先", enabled: true, draft: false, when: ["credits.expire_in < 6h"], then: ["prefer 临期账号"], match: "近 7 天命中 7.4%（32 / 428）" },
  { id: "long-context", order: 20, name: "长上下文硬过滤", enabled: true, draft: false, when: ["tokensGte >= 180000"], then: ["require contextWindowGte 200000"], match: "近 7 天命中 1.2%（5 / 428）" },
  { id: "night-cheap", order: 40, name: "非高峰优先低成本", enabled: false, draft: true, when: ["timeRange 22:00–08:00", "client = claude-code"], then: ["prefer 低成本组", "preserveTurn: true"], match: "草稿 · 近 7 天预计影响 20.1%（86 / 428）" },
];

const INITIAL_MIDDLEWARE: V4Middleware[] = [
  { id: "mw-model-map", name: "模型别名映射", hook: "on_request", on: false, desc: "按别名 / 重定向映射模型名（/pattern/ 支持正则）；回复仍报请求时的模型名。" },
  { id: "mw-privacy-mask", name: "隐私遮罩", hook: "on_request / on_event / on_response", on: true, key: true, desc: "出站前替换 API Key / 邮箱 / 手机号 / 证件等为稳定占位符，响应与 tool_calls 增量回填；检测器异常返回 503。" },
  { id: "mw-system-prompt", name: "系统指令注入", hook: "on_request", on: false, desc: "按 client / 模型追加或替换固定 system 指令；默认仅追加，整体替换需显式配置。" },
  { id: "mw-param-override", name: "参数覆盖", hook: "on_request", on: false, desc: "按模型 / 条件覆盖 max_tokens、temperature、top_p、reasoning_effort（set / delete 白名单字段）。" },
  { id: "mw-history-trim", name: "历史裁剪", hook: "on_request", on: true, desc: "折叠空行、去重系统提示与连续重复消息、截断超长工具结果（词边界，保留 tool_call 配对）。" },
  { id: "mw-codex-history", name: "Codex 历史清理", hook: "on_request", on: false, desc: "切换供应商后清理 Responses 历史密文 / 条目 ID，保留工具调用配对；仅作用于 responses 协议。" },
  { id: "mw-think-tags", name: "思考标签转换", hook: "on_event / on_response", on: false, desc: "提取 <think> 在 reasoning_content 与 thinking 块之间互转；只对声明兼容的协议对生效。" },
  { id: "mw-empty-reply", name: "空回复保护", hook: "on_event / on_response", on: false, desc: "只有 reasoning 没有正文时丢弃尾部，让客户端重试而不是停住；有 tool_call 时不丢。" },
];

const INITIAL_AUTO_RULES: V4AutoRule[] = [
  { id: "quota-expire", name: "额度临期提醒", on: true, when: "预测耗尽 < 2h 或 积分临期 < 6h", action: "发送通知（飞书）", last: "今天 11:20 · 已发送" },
  { id: "cred-expired", name: "凭据失效切换", on: false, when: "账号 needs_relogin 且为默认号", action: "切换默认账号 + 发送通知", last: "从未运行" },
  { id: "route-err", name: "路由失败率告警", on: true, when: "近 15 分钟失败率 > 20%", action: "生成诊断包 + 发送通知", last: "昨天 22:14 · 已发送" },
];

const INITIAL_PROFILE = {
  schemaVersion: 1,
  project: "workbuddy-switch",
  model: "trae-global/kimi-k2",
  mcpServers: ["filesystem", "playwright", "github"],
  rules: ["code-review-style", "agents-fragment"],
  routeRules: ["night-cheap"],
  middleware: { "history-trim": { enabled: true } },
};

export type V4AccountOverrides = Record<string, { currentId?: string; added?: { id: string; scope: string; name: string; note: string }[]; switched?: { time: string; name: string; scope: string }[]; checkedIn?: string[] }>;

interface V4State {
  /* shell */
  theme: "dark" | "light";
  sidebarCollapsed: boolean;
  readonly: boolean;
  anno: boolean;
  companion: boolean;
  drawer: V4Drawer | null;
  paletteOpen: boolean;
  showDesignNotes: boolean;
  activeProject: string | null;

  /* page filters */
  accountPlatform: V4PlatformKey;
  accountFilter: string;
  accountQuery: string;
  quotaPlatform: V4PlatformKey;
  quotaTab: string;
  qPriority: boolean;
  sessionPlatform: V4PlatformKey;
  sessionView: "list" | "tree";
  sessionFilter: string;
  sessionQuery: string;
  gwSub: string;
  gwType: "independent" | "unified";
  logPlatform: V4PlatformKey;
  logFilter: string;
  logQuery: string;
  routeTab: "rules" | "mw" | "groups" | "sim";
  simPlatform: V4PlatformKey;
  simOn: boolean;
  simApplied: boolean;
  simCandidateId: string;
  v4Tabs: Record<string, string | null>;
  v4Settings: Record<string, boolean | string>;

  /* control plane data (local v4 config surfaces; core writes go through api) */
  rules: V4Rule[];
  middleware: V4Middleware[];
  middlewareOrder: string[];
  middlewareTimeout: Record<string, number>;
  routeGroups: { id: string; name: string; enabled: boolean; strategy: string; members: string[] }[];
  autoRules: V4AutoRule[];
  autoRuns: { time: string; rule: string; result: string }[];
  notifyChannels: { id: string; name: string; enabled: boolean; url: string; last: string }[];
  profile: typeof INITIAL_PROFILE;
  localProfile: { content: string } | null;
  clients: Record<string, string>;
  mcpServers: { name: string; transport: string; target: string; status: string; clients: string[]; desc: string }[];
  prompts: { id: string; name: string; target: string; installed: boolean; origin: string; desc: string }[];
  skills: { id: string; name: string; installed: boolean; desc: string }[];
  presets: { id: string; name: string; tag: string; items: string[]; applied: boolean }[];
  maskOn: boolean;
  maskMode: "mask" | "warn" | "block";
  maskCustom: { label: string; pattern: string; mode: "mask" | "block" }[];
  egress: { id: string; domain: string; purpose: string; trigger: string; status: string; suspicious: boolean; allowed: boolean }[];
  sync: { configured: boolean; provider: string; endpoint: string; last: string };
  pairingCode: string | null;
  tls: { caPath: string; loaded: number; mode: "system" | "custom"; formPath: string; lastError: string };
  pluginConsent: "pending" | "always" | "once" | "denied";
  pluginTab: "installed" | "permissions" | "runtime";
  pluginFilter: string;
  pluginSnapshot: number;
  auditFilter: string;
  auditQuery: string;
  audit: AuditEntry[];
  accountOverrides: V4AccountOverrides;
  localKeys: { id: string; name: string; token: string; scopes: string[]; accounts: string[]; budget: string; conc: number; enabled: boolean; created: string }[];
  localLogs: { id: string; scope: string; time: string; model: string; account: string; result: string; latency: string; tags: string[]; masked: number; rule: string; cost: string; switched?: boolean }[];
  set: (patch: Partial<V4State>) => void;
  addAudit: (kind: string, text: string, result?: string) => void;
  resetToasts?: never;
}

export const useV4Store = create<V4State>()(
  persist(
    (set, get) => ({
      theme: "dark",
      sidebarCollapsed: false,
      readonly: false,
      anno: false,
      companion: false,
      drawer: null,
      paletteOpen: false,
      showDesignNotes: true,
      activeProject: "workbuddy-switch",
      accountPlatform: "all",
      accountFilter: "all",
      accountQuery: "",
      quotaPlatform: "all",
      quotaTab: "calendar",
      qPriority: false,
      sessionPlatform: "all",
      sessionView: "list",
      sessionFilter: "all",
      sessionQuery: "",
      gwSub: "logs",
      gwType: "independent",
      logPlatform: "all",
      logFilter: "all",
      logQuery: "",
      routeTab: "rules",
      simPlatform: "all",
      simOn: false,
      simApplied: false,
      simCandidateId: "night-cheap",
      v4Tabs: { config: null, automation: null, trust: null },
      v4Settings: {
        wbSwitchConfirm: true, wbAutoFallback: true, wbAgentWatch: true, wbCliMode: "env",
        wbTaskCheckin: true, wbTaskTravel: true, wbTaskRotate: false, wbTaskCredits: true, wbTaskDigest: true,
        wbAutoCheckin: true, wbAutoTravel: true, wbAutoRotate: false, wbRotateCooldown: "30", wbRotateMinCredits: "100",
        wbCredentialHealth: true, wbLogRetention: "30", wbCacheSize: "218 MB",
        traeProxyPort: "8899", traeApiPort: "57894", traeProxyDomains: "*.trae.ai, *.byteintlapi.com",
        traePath: "C:\\Program Files\\Trae CN\\Trae.exe", traeAutoCheckin: true, traeRefresh: true,
        traeSkipChecked: true, traeSkipExpired: true, traeRetry: "1", traeLogRetention: "30",
        qoderProxyCn: "http://127.0.0.1:7890", qoderProxyGlobal: "系统代理", qoderKeepalive: true, qoderCheckin: true,
      },
      rules: INITIAL_RULES,
      middleware: INITIAL_MIDDLEWARE,
      middlewareOrder: INITIAL_MIDDLEWARE.map((m) => m.id),
      middlewareTimeout: Object.fromEntries(INITIAL_MIDDLEWARE.map((m) => [m.id, 50])),
      routeGroups: [
        { id: "coding", name: "coding（编程）", enabled: true, strategy: "按健康度 + 缓存粘性", members: ["wb-cn/deepseek-chat", "wb-cn/deepseek-reasoner", "qoder-cn/qwen3-coder-plus"] },
        { id: "vision", name: "vision（多模态）", enabled: true, strategy: "仅支持视觉的启用模型", members: ["wb-cn/glm-4v-plus"] },
        { id: "batch", name: "batch（夜间批处理）", enabled: false, strategy: "低成本优先 · 不保缓存粘性", members: ["trae-global/kimi-k2", "wb-cn/deepseek-chat"] },
      ],
      autoRules: INITIAL_AUTO_RULES,
      autoRuns: [
        { time: "今天 11:20", rule: "额度临期提醒", result: "已发送 · 飞书" },
        { time: "今天 09:55", rule: "路由失败率告警", result: "未触发（失败率 4%）" },
        { time: "昨天 22:14", rule: "路由失败率告警", result: "已发送 · 飞书" },
      ],
      notifyChannels: [
        { id: "feishu", name: "飞书（加签）", enabled: true, url: "https://open.feishu.cn/open-apis/bot/v2/hook/••••", last: "今天 11:20 投递成功" },
        { id: "wecom", name: "企业微信", enabled: false, url: "", last: "从未发送" },
        { id: "dingtalk", name: "钉钉", enabled: false, url: "", last: "从未发送" },
        { id: "telegram", name: "Telegram", enabled: false, url: "", last: "从未发送" },
        { id: "ntfy", name: "ntfy", enabled: false, url: "", last: "从未发送" },
        { id: "webhook", name: "通用 Webhook", enabled: false, url: "", last: "从未发送" },
      ],
      profile: INITIAL_PROFILE,
      localProfile: null,
      clients: { "claude-code": "wired", codex: "drifted", opencode: "wired", dsh: "not-wired" },
      mcpServers: [
        { name: "filesystem", transport: "stdio", target: "npx -y @modelcontextprotocol/server-filesystem", status: "wired", clients: ["claude-code", "codex", "opencode"], desc: "本地文件读写" },
        { name: "github", transport: "stdio", target: "npx -y @modelcontextprotocol/server-github", status: "drifted", clients: ["codex"], desc: "GitHub 仓库与 issue" },
        { name: "playwright", transport: "http", target: "http://127.0.0.1:8931/mcp", status: "not-wired", clients: [], desc: "浏览器自动化" },
      ],
      prompts: [
        { id: "code-review-style", name: "代码评审风格", target: "CLAUDE.md", installed: true, origin: "平台 / 区域 · WorkBuddy 国内版", desc: "先给结论，再列证据与文件路径" },
        { id: "commit-convention", name: "提交信息规范", target: "AGENTS.md", installed: true, origin: "内置", desc: "Conventional Commits，正文中文" },
        { id: "agents-fragment", name: "AGENTS 片段", target: "AGENTS.md", installed: true, origin: "项目 workbuddy-switch", desc: "项目约定与常用命令" },
      ],
      skills: [
        { id: "release-checklist", name: "发布检查单", installed: true, desc: "发版前逐项核对" },
        { id: "trellis-flow", name: "Trellis 工作流", installed: true, desc: "任务 / 规格 / 提交约定" },
        { id: "ui-audit", name: "界面走查", installed: false, desc: "截图 + 可访问性清单" },
      ],
      presets: [
        { id: "cn-daily", name: "国内开发日常", tag: "declarative · v1", items: ["模型别名：deepseek → wb-cn/deepseek-chat", "路由组 coding（3 个模型）", "中间件 history-trim 开", "项目 profile 片段（.buddy/profile.json）", "提示词规则：代码评审风格"], applied: false },
        { id: "privacy-first", name: "只读与隐私优先", tag: "declarative · v1", items: ["隐私遮罩切到 block 模式", "自动化规则全部关闭", "外部插件授权收紧", "远程只读默认需配对码"], applied: false },
        { id: "night-batch", name: "低成本夜间批处理", tag: "declarative · v1", items: ["路由规则 night-cheap 草稿", "虚拟模型 batch（night-cheap 组）", "缓存粘性 auto", "通知渠道：飞书（需已配置）"], applied: false },
      ],
      maskOn: true,
      maskMode: "mask",
      maskCustom: [],
      egress: [
        { id: "models-dev", domain: "models.dev", purpose: "价格目录同步", trigger: "用户显式点击「同步」", status: "idle", suspicious: false, allowed: false },
        { id: "feishu", domain: "open.feishu.cn", purpose: "飞书通知渠道", trigger: "已启用 & 规则命中", status: "allowed", suspicious: false, allowed: true },
        { id: "otlp", domain: "otlp.example.local", purpose: "OTLP 导出（WP-G）", trigger: "默认关", status: "idle", suspicious: false, allowed: false },
        { id: "plugin-webhook", domain: "feishu-bridge webhook", purpose: "外部插件 feishu-bridge", trigger: "仅授权后允许", status: "plugin", suspicious: false, allowed: false },
        { id: "unknown", domain: "unknown.analytics.example", purpose: "未识别外联（示例）", trigger: "子进程尝试", status: "suspicious", suspicious: true, allowed: false },
      ],
      sync: { configured: false, provider: "WebDAV", endpoint: "", last: "从未同步" },
      pairingCode: null,
      tls: { caPath: "", loaded: 0, mode: "system", formPath: "", lastError: "" },
      pluginConsent: "pending",
      pluginTab: "installed",
      pluginFilter: "all",
      pluginSnapshot: 4,
      auditFilter: "all",
      auditQuery: "",
      audit: [
        { time: "10:42", kind: "遮罩", text: "mw-privacy-mask 命中 4 类 · 42 次", result: "仅元数据" },
        { time: "10:15", kind: "价格", text: "models.dev 价格目录同步 · 512 模型", result: "成功" },
        { time: "09:58", kind: "路由", text: "规则 expiring-first 命中 32 次", result: "—" },
      ],
      accountOverrides: {},
      localKeys: [],
      localLogs: [
        { id: "req_01HQ8Z", scope: "wb-cn", time: "11:24:08", model: "wb-cn/deepseek-chat", account: "jackey@example.com", result: "200", latency: "1.8 s", tags: ["规则 expiring-first", "遮罩 2 处"], masked: 2, rule: "expiring-first", cost: "$0.021" },
        { id: "req_01HQ8Y", scope: "wb-cn", time: "11:23:41", model: "coding（路由组）", account: "qa-bot@example.com", result: "200", latency: "2.4 s", tags: ["组 coding", "遮罩 1 处"], masked: 1, rule: "route group coding", cost: "$0.018" },
        { id: "req_01HQ8X", scope: "wb-cn", time: "11:23:02", model: "wb-cn/deepseek-reasoner", account: "jackey@example.com", result: "200", latency: "2.9 s", tags: ["换号 1 次", "429 → jackey"], masked: 0, rule: "expiring-first", cost: "$0.058", switched: true },
        { id: "req_01HQ8W", scope: "trae-cn", time: "11:22:17", model: "trae-global/kimi-k2", account: "qa-bot@example.com", result: "200", latency: "1.1 s", tags: ["直连", "中间件 0"], masked: 0, rule: "未命中规则", cost: "$0.009" },
        { id: "req_01HQ8V", scope: "qoder-cn", time: "11:21:44", model: "qoder-cn/qwen3-coder-plus", account: "jackey@example.com", result: "200", latency: "1.5 s", tags: ["换号 1 次", "流式"], masked: 1, rule: "expiring-first", cost: "$0.012", switched: true },
      ],
      set: (patch) => set(patch),
      addAudit: (kind, text, result = "成功") => {
        const next = [{ time: nowHM(), kind, text, result }, ...get().audit].slice(0, 40);
        set({ audit: next });
      },
    }),
    {
      name: "buddy-switch:v4:control-plane",
      storage: createJSONStorage(() => localStorage),
      partialize: (s) => ({
        theme: s.theme,
        sidebarCollapsed: s.sidebarCollapsed,
        anno: s.anno,
        companion: s.companion,
        activeProject: s.activeProject,
        v4Tabs: s.v4Tabs,
        qPriority: s.qPriority,
        v4Settings: s.v4Settings,
        rules: s.rules,
        middleware: s.middleware,
        middlewareOrder: s.middlewareOrder,
        middlewareTimeout: s.middlewareTimeout,
        routeGroups: s.routeGroups,
        autoRules: s.autoRules,
        autoRuns: s.autoRuns,
        notifyChannels: s.notifyChannels,
        profile: s.profile,
        localProfile: s.localProfile,
        clients: s.clients,
        mcpServers: s.mcpServers,
        prompts: s.prompts,
        skills: s.skills,
        presets: s.presets,
        maskOn: s.maskOn,
        maskMode: s.maskMode,
        maskCustom: s.maskCustom,
        egress: s.egress,
        sync: s.sync,
        tls: s.tls,
        pluginConsent: s.pluginConsent,
        pluginSnapshot: s.pluginSnapshot,
        audit: s.audit,
        accountOverrides: s.accountOverrides,
        localKeys: s.localKeys,
      }),
    },
  ),
);

export function setActivePlatform(
  dest: "account" | "quota" | "session" | "log" | "sim",
  key: V4PlatformKey,
): void {
  const store = useV4Store.getState();
  switch (dest) {
    case "account":
      store.set({ accountPlatform: key });
      break;
    case "quota":
      store.set({ quotaPlatform: key });
      break;
    case "session":
      store.set({ sessionPlatform: key });
      break;
    case "log":
      store.set({ logPlatform: key });
      break;
    case "sim":
      store.set({ simPlatform: key });
      break;
  }
}