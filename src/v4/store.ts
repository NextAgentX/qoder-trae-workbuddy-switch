import { create } from "zustand";
import { persist, createJSONStorage } from "zustand/middleware";

import {
  INITIAL_AUTO_RULES,
  INITIAL_MIDDLEWARE,
  INITIAL_NOTIFY_CHANNELS,
  INITIAL_PROFILE,
  INITIAL_ROUTE_GROUPS,
  INITIAL_RULES,
  INITIAL_V4_SETTINGS,
  INITIAL_V4_TABS,
} from "./store/seed";

// A2-24 / A1-16：V4Dest 已迁至 ./route-registry 单表；此处 re-export 保持既有 `from "./store"` 导入路径。
export type { V4Dest } from "./route-registry";

export type V4PlatformKey = "all" | "workbuddy" | "trae" | "qoder" | "external";

export const PLATFORM_FILTERS: Record<V4PlatformKey, { label: string }> = {
  all: { label: "全部 Agent" },
  workbuddy: { label: "WorkBuddy" },
  trae: { label: "Trae" },
  qoder: { label: "Qoder" },
  external: { label: "外部 Agent" },
};

// A2-24 / A1-16：NAV / ALL_DESTS / DEST_LABEL 已迁至 ./route-registry 单表；
// 此处 re-export，保持既有 `import { NAV, ALL_DESTS, DEST_LABEL } from "./store"` 可用。
export { NAV, ALL_DESTS, DEST_LABEL } from "./route-registry";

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
    "doubao-cn": "豆包 · 外部 Agent",
    "loomy-cn": "Loomy · 外部 Agent",
    "raccoon-cn": "Raccoon · 外部 Agent",
  };
  return map[scope] ?? scope;
}

export type V4Drawer =
  | { type: "axes" }
  | { type: "design-notes" }
  | {
      type: "add-account";
      /** 重新登录 / 定向入口：预选 Agent、作用域与账号标识（不携带任何凭据）。 */
      payload?: {
        agentId?: string;
        scope?: string;
        accountName?: string;
        relogin?: boolean;
      };
    }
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

/* 演示种子数据（INITIAL_RULES / INITIAL_MIDDLEWARE / INITIAL_AUTO_RULES / INITIAL_PROFILE 等）
 * 已外移到 ./store/seed.ts，供初始状态与 persist 迁移共用。 */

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
  /** v19：命令面板触发的跨页瞬态动作（如「添加供应商…」→ providers 页消费后打开添加抽屉并清空）；不持久化。 */
  pendingAction: "provider-add" | null;
  showDesignNotes: boolean;
  activeProject: string | null;

  /* page filters */
  accountPlatform: V4PlatformKey;
  accountFilter: string;
  accountQuery: string;
  /** 账号页视图：卡片 / 表格（v10 · 刷新后保持）。 */
  accountView: "cards" | "table";
  /** 账号页多选中的账号 ref 列表（刷新后保持；退出多选即清空）。 */
  accountSelected: string[];
  /** 账号页 Agent 筛选条当前选中的 Agent（`"all"` = 全部 Agent；刷新后保持）。 */
  accountAgent: string;
  quotaPlatform: V4PlatformKey;
  quotaTab: string;
  qPriority: boolean;
  sessionPlatform: V4PlatformKey;
  sessionSource: "platform" | "agents";
  sessionView: "list" | "tree";
  sessionFilter: string;
  sessionQuery: string;
  gwSub: string;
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
  /** 第五轮：跨页定位高亮信号（如概览「查看差异」→ 配置页接线分区）；瞬态，不持久化。 */
  configHighlight: string | null;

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
}

/**
 * 旧版本持久化快照 → 与当前种子合并：
 * - 顶层缺失键由 zustand 与初始 state 合并补齐；这里负责按 id / 键合并的数组与对象，
 *   保留用户已有值，补入新增种子项（rules / middleware / autoRules / notifyChannels / routeGroups）。
 * - middlewareOrder 取用户顺序并追加种子新 id；middlewareTimeout 保留用户数值并补默认 50。
 * - v4Settings / v4Tabs / profile 浅合并补键；形状非法（非对象 / 数组类型错误）时回退种子默认。
 */
export function migrateV4Persisted(persisted: unknown): Partial<V4State> {
  if (!persisted || typeof persisted !== "object" || Array.isArray(persisted)) return {};
  const p = persisted as Record<string, unknown>;
  const out: Record<string, unknown> = { ...p };

  const mergeById = <T extends { id: string }>(raw: unknown, seed: T[]): T[] => {
    if (!Array.isArray(raw)) return seed.map((x) => ({ ...x }));
    const byId = new Map<string, T>();
    for (const item of seed) byId.set(item.id, { ...item });
    for (const rawItem of raw) {
      if (!rawItem || typeof rawItem !== "object" || typeof (rawItem as { id?: unknown }).id !== "string") continue;
      const id = (rawItem as { id: string }).id;
      const seedItem = byId.get(id);
      byId.set(id, seedItem ? ({ ...seedItem, ...(rawItem as T) } as T) : (rawItem as T));
    }
    return [...byId.values()];
  };

  const mergeOrder = (raw: unknown, seedIds: string[]): string[] => {
    const user = Array.isArray(raw) ? raw.filter((x): x is string => typeof x === "string") : [];
    const seen = new Set<string>();
    const order: string[] = [];
    for (const id of user) {
      if (!seen.has(id)) { seen.add(id); order.push(id); }
    }
    for (const id of seedIds) {
      if (!seen.has(id)) { seen.add(id); order.push(id); }
    }
    return order;
  };

  const mergeTimeout = (raw: unknown, seedIds: string[]): Record<string, number> => {
    const result: Record<string, number> = {};
    for (const id of seedIds) result[id] = 50;
    if (raw && typeof raw === "object" && !Array.isArray(raw)) {
      for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
        if (typeof v === "number" && Number.isFinite(v)) result[k] = v;
      }
    }
    return result;
  };

  const mergeStringMap = (raw: unknown, seed: Record<string, boolean | string>): Record<string, boolean | string> => {
    const result: Record<string, boolean | string> = { ...seed };
    if (raw && typeof raw === "object" && !Array.isArray(raw)) {
      for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
        if (typeof v === "boolean" || typeof v === "string") result[k] = v;
      }
    }
    return result;
  };

  const mergeTabs = (raw: unknown, seed: Record<string, string | null>): Record<string, string | null> => {
    const result: Record<string, string | null> = { ...seed };
    if (raw && typeof raw === "object" && !Array.isArray(raw)) {
      for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
        if (v === null || typeof v === "string") result[k] = v;
      }
    }
    return result;
  };

  out.rules = mergeById(p.rules, INITIAL_RULES);
  out.middleware = mergeById(p.middleware, INITIAL_MIDDLEWARE);
  out.autoRules = mergeById(p.autoRules, INITIAL_AUTO_RULES);
  out.notifyChannels = mergeById(p.notifyChannels, INITIAL_NOTIFY_CHANNELS);
  out.routeGroups = mergeById(p.routeGroups, INITIAL_ROUTE_GROUPS);
  out.middlewareOrder = mergeOrder(p.middlewareOrder, INITIAL_MIDDLEWARE.map((m) => m.id));
  out.middlewareTimeout = mergeTimeout(p.middlewareTimeout, INITIAL_MIDDLEWARE.map((m) => m.id));
  out.v4Settings = mergeStringMap(p.v4Settings, INITIAL_V4_SETTINGS);
  out.v4Tabs = mergeTabs(p.v4Tabs, INITIAL_V4_TABS);
  if (p.profile && typeof p.profile === "object" && !Array.isArray(p.profile)) {
    out.profile = { ...INITIAL_PROFILE, ...(p.profile as Record<string, unknown>) };
  }
  return out as Partial<V4State>;
}

export const useV4Store = create<V4State>()(
  persist<V4State, [], [], Partial<V4State>>(
    (set, get) => ({
      theme: "dark",
      sidebarCollapsed: false,
      readonly: false,
      anno: false,
      companion: false,
      drawer: null,
      paletteOpen: false,
      pendingAction: null,
      showDesignNotes: true,
      activeProject: "workbuddy-switch",
      accountPlatform: "all",
      accountFilter: "all",
      accountQuery: "",
      accountView: "cards",
      accountSelected: [],
      accountAgent: "all",
      quotaPlatform: "all",
      // 额度页重设计后的 3 tab：quota（额度）/ usage（用量）/ cost（成本）；旧值由 QuotaPage.normalizeQuotaTab 归一。
      quotaTab: "quota",
      qPriority: false,
      sessionPlatform: "all",
      sessionSource: "platform",
      sessionView: "list",
      sessionFilter: "all",
      sessionQuery: "",
      gwSub: "u-ov",
      logPlatform: "all",
      logFilter: "all",
      logQuery: "",
      routeTab: "rules",
      simPlatform: "all",
      simOn: false,
      simApplied: false,
      simCandidateId: "night-cheap",
      v4Tabs: INITIAL_V4_TABS,
      configHighlight: null,
      v4Settings: INITIAL_V4_SETTINGS,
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
      version: 1,
      storage: createJSONStorage(() => localStorage),
      migrate: migrateV4Persisted,
      partialize: (s) => ({
        theme: s.theme,
        sidebarCollapsed: s.sidebarCollapsed,
        anno: s.anno,
        companion: s.companion,
        activeProject: s.activeProject,
        accountView: s.accountView,
        accountSelected: s.accountSelected,
        accountAgent: s.accountAgent,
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
        // localKeys 含本地生成的 API Key 明文，仅保留在内存态，不写入 localStorage（A1-07）。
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