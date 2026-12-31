// v4 store · 控制面演示数据 slice（P2 拆分；计划里的 `rules` slice）。
//
// ## 这里是什么
//
// 路由规则 / 中间件 / 路由组 / 自动化 / 通知渠道 / 隐私遮罩 / 出站策略 / TLS /
// 审计等**演示态**控制面数据。真实模式（`api.isDemoMode() === false`）下，
// 对应页面走 `RealRoutingPage` / `RealAutomationPage` / `RealTrustPage` 等，
// 数据由 `lib/api/policies` 的 core 持久化（`v4-policies.json`）提供；本 slice
// 只服务演示页与抽屉的初始展示。
//
// ## 为什么不持久化
//
// P2 纪律：localStorage 只留 UI 偏好（`./ui` / `./tabs` / `./plugins`）。
// 业务数据落 core，演示数据随会话重建 —— 否则旧快照里的演示规则会被当成
// 用户配置跨版本带下去，与真实页面的 core 值形成第二真源。

import {
  INITIAL_AUTO_RULES,
  INITIAL_MIDDLEWARE,
  INITIAL_NOTIFY_CHANNELS,
  INITIAL_PROFILE,
  INITIAL_ROUTE_GROUPS,
  INITIAL_RULES,
} from "../seed";
import type {
  AuditEntry,
  V4AccountOverrides,
  V4AutoRule,
  V4Middleware,
  V4Rule,
} from "../types";

export interface RulesSlice {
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
  /** 审计面板的筛选与搜索（成对放在审计数据旁，均为本次会话瞬时状态）。 */
  auditFilter: string;
  auditQuery: string;
  audit: AuditEntry[];
  accountOverrides: V4AccountOverrides;
  localKeys: { id: string; name: string; token: string; scopes: string[]; accounts: string[]; budget: string; conc: number; enabled: boolean; created: string }[];
  localLogs: { id: string; scope: string; time: string; model: string; account: string; result: string; latency: string; tags: string[]; masked: number; rule: string; cost: string; switched?: boolean }[];
}

export function createRulesSlice(): RulesSlice {
  return {
    rules: INITIAL_RULES,
    middleware: INITIAL_MIDDLEWARE,
    middlewareOrder: INITIAL_MIDDLEWARE.map((m) => m.id),
    middlewareTimeout: Object.fromEntries(INITIAL_MIDDLEWARE.map((m) => [m.id, 50])),
    routeGroups: INITIAL_ROUTE_GROUPS,
    autoRules: INITIAL_AUTO_RULES,
    autoRuns: [
      { time: "今天 11:20", rule: "额度临期提醒", result: "已发送 · 飞书" },
      { time: "今天 09:55", rule: "路由失败率告警", result: "未触发（失败率 4%）" },
      { time: "昨天 22:14", rule: "路由失败率告警", result: "已发送 · 飞书" },
    ],
    notifyChannels: INITIAL_NOTIFY_CHANNELS,
    profile: INITIAL_PROFILE,
    localProfile: null,
    clients: { "claude-code": "wired", codex: "drifted", opencode: "wired", dsh: "not-wired" },
    mcpServers: [
      { name: "filesystem", transport: "stdio", target: "npx -y @modelcontextprotocol/server-filesystem", status: "wired", clients: ["claude-code", "codex", "opencode"], desc: "本地文件读写" },
      { name: "github", transport: "stdio", target: "npx -y @modelcontextprotocol/server-github", status: "drifted", clients: ["codex"], desc: "GitHub 仓库与 issue" },
      { name: "playwright", transport: "http", target: "http://127.0.0.1:8931/mcp", status: "not-wired", clients: [], desc: "浏览器自动化" },
    ],
    prompts: [
      { id: "code-review-style", name: "代码评审风格", target: "CLAUDE.md", installed: true, origin: "Agent / 区域 · WorkBuddy 国内版", desc: "先给结论，再列证据与文件路径" },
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
  };
}
