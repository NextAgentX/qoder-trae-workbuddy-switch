/**
 * v4 控制面演示种子数据（store.ts 的初始状态与 persist 迁移共用）。
 * 仅放纯数据；类型仍从 ../store 导出，避免运行时循环依赖。
 */
import type { V4AutoRule, V4Middleware, V4Rule } from "../store";

export const INITIAL_RULES: V4Rule[] = [
  { id: "hard-filters", order: 0, name: "硬约束（内置）", locked: true, enabled: true, draft: false, when: ["disabled", "冷却中", "needs_relogin", "model_allowed"], then: ["skip 候选"], match: "内置 · 先于一切规则" },
  { id: "expiring-first", order: 10, name: "额度临期优先", enabled: true, draft: false, when: ["credits.expire_in < 6h"], then: ["prefer 临期账号"], match: "近 7 天命中 7.4%（32 / 428）" },
  { id: "long-context", order: 20, name: "长上下文硬过滤", enabled: true, draft: false, when: ["tokensGte >= 180000"], then: ["require contextWindowGte 200000"], match: "近 7 天命中 1.2%（5 / 428）" },
  { id: "night-cheap", order: 40, name: "非高峰优先低成本", enabled: false, draft: true, when: ["timeRange 22:00–08:00", "client = claude-code"], then: ["prefer 低成本组", "preserveTurn: true"], match: "草稿 · 近 7 天预计影响 20.1%（86 / 428）" },
];

export const INITIAL_MIDDLEWARE: V4Middleware[] = [
  { id: "mw-model-map", name: "模型别名映射", hook: "on_request", on: false, desc: "按别名 / 重定向映射模型名（/pattern/ 支持正则）；回复仍报请求时的模型名。" },
  { id: "mw-privacy-mask", name: "隐私遮罩", hook: "on_request / on_event / on_response", on: true, key: true, desc: "出站前替换 API Key / 邮箱 / 手机号 / 证件等为稳定占位符，响应与 tool_calls 增量回填；检测器异常返回 503。" },
  { id: "mw-system-prompt", name: "系统指令注入", hook: "on_request", on: false, desc: "按 client / 模型追加或替换固定 system 指令；默认仅追加，整体替换需显式配置。" },
  { id: "mw-param-override", name: "参数覆盖", hook: "on_request", on: false, desc: "按模型 / 条件覆盖 max_tokens、temperature、top_p、reasoning_effort（set / delete 白名单字段）。" },
  { id: "mw-history-trim", name: "历史裁剪", hook: "on_request", on: true, desc: "折叠空行、去重系统提示与连续重复消息、截断超长工具结果（词边界，保留 tool_call 配对）。" },
  { id: "mw-codex-history", name: "Codex 历史清理", hook: "on_request", on: false, desc: "切换供应商后清理 Responses 历史密文 / 条目 ID，保留工具调用配对；仅作用于 responses 协议。" },
  { id: "mw-think-tags", name: "思考标签转换", hook: "on_event / on_response", on: false, desc: "提取 <think> 在 reasoning_content 与 thinking 块之间互转；只对声明兼容的协议对生效。" },
  { id: "mw-empty-reply", name: "空回复保护", hook: "on_event / on_response", on: false, desc: "只有 reasoning 没有正文时丢弃尾部，让客户端重试而不是停住；有 tool_call 时不丢。" },
];

export const INITIAL_AUTO_RULES: V4AutoRule[] = [
  { id: "quota-expire", name: "额度临期提醒", on: true, when: "预测耗尽 < 2h 或 积分临期 < 6h", action: "发送通知（飞书）", last: "今天 11:20 · 已发送" },
  { id: "cred-expired", name: "凭据失效切换", on: false, when: "账号 needs_relogin 且为默认号", action: "切换默认账号 + 发送通知", last: "从未运行" },
  { id: "route-err", name: "路由失败率告警", on: true, when: "近 15 分钟失败率 > 20%", action: "生成诊断包 + 发送通知", last: "昨天 22:14 · 已发送" },
];

export const INITIAL_PROFILE = {
  schemaVersion: 1,
  project: "workbuddy-switch",
  model: "trae-global/kimi-k2",
  mcpServers: ["filesystem", "playwright", "github"],
  rules: ["code-review-style", "agents-fragment"],
  routeRules: ["night-cheap"],
  middleware: { "history-trim": { enabled: true } },
};

export const INITIAL_ROUTE_GROUPS = [
  { id: "coding", name: "coding（编程）", enabled: true, strategy: "按健康度 + 缓存粘性", members: ["wb-cn/deepseek-chat", "wb-cn/deepseek-reasoner", "qoder-cn/qwen3-coder-plus"] },
  { id: "vision", name: "vision（多模态）", enabled: true, strategy: "仅支持视觉的启用模型", members: ["wb-cn/glm-4v-plus"] },
  { id: "batch", name: "batch（夜间批处理）", enabled: false, strategy: "低成本优先 · 不保缓存粘性", members: ["trae-global/kimi-k2", "wb-cn/deepseek-chat"] },
];

export const INITIAL_NOTIFY_CHANNELS = [
  { id: "feishu", name: "飞书（加签）", enabled: true, url: "https://open.feishu.cn/open-apis/bot/v2/hook/••••", last: "今天 11:20 投递成功" },
  { id: "wecom", name: "企业微信", enabled: false, url: "", last: "从未发送" },
  { id: "dingtalk", name: "钉钉", enabled: false, url: "", last: "从未发送" },
  { id: "telegram", name: "Telegram", enabled: false, url: "", last: "从未发送" },
  { id: "ntfy", name: "ntfy", enabled: false, url: "", last: "从未发送" },
  { id: "webhook", name: "通用 Webhook", enabled: false, url: "", last: "从未发送" },
];

export const INITIAL_V4_TABS: Record<string, string | null> = { config: null, automation: null, trust: null };

export const INITIAL_V4_SETTINGS: Record<string, boolean | string> = {
  wbSwitchConfirm: true, wbAutoFallback: true, wbAgentWatch: true, wbCliMode: "env",
  wbTaskCheckin: true, wbTaskTravel: true, wbTaskRotate: false, wbTaskCredits: true, wbTaskDigest: true,
  wbAutoCheckin: true, wbAutoTravel: true, wbAutoRotate: false, wbRotateCooldown: "30", wbRotateMinCredits: "100",
  wbCredentialHealth: true, wbLogRetention: "30", wbCacheSize: "218 MB",
  traeProxyPort: "8899", traeProxyDomains: "*.trae.ai, *.byteintlapi.com",
  traePath: "C:\\Program Files\\Trae CN\\Trae.exe", traeAutoCheckin: true, traeRefresh: true,
  traeSkipChecked: true, traeSkipExpired: true, traeRetry: "1", traeLogRetention: "30",
  qoderProxyCn: "http://127.0.0.1:7890", qoderProxyGlobal: "系统代理", qoderKeepalive: true, qoderCheckin: true,
};
