// 第四轮 B4 拆分：从 ./shared.ts 按域搬移（纯搬移，行为不变）。
// 导出名经 shared.ts re-export；域 barrel 与 screenshot-demo 导入路径不变。
// _kernel：跨域共享的账号/积分包可变内存态与纯 helper；只依赖叶子工具与外部模块，
// 不反向 import 任何 demo store，避免 shared↔store 循环。
import type { AccountMeta, TrashEntry, RiskControlSettings } from "..//types";
import { DEFAULT_RISK_CONTROL_SETTINGS } from "..//risk-controls";
import { t } from "..//i18n";
import type { TranslationKey } from "@/locales/zh";
import { MINUTE_MS, HOUR_MS, DAY_MS, ago, futureAt, atLocalTime } from "./_core-time";
import { demoPersistGet, demoPersistSet, DEMO_PERSIST_KEYS } from "./_persist";

export const MODEL_NAMES = ["deepseek-v4-flash", "kimi-k3-1", "deepseek-v4-pro", "glm-5.2", "hy3"] as const;

export interface ModelSeed {
  model: (typeof MODEL_NAMES)[number];
  requestCount: number;
  credit: number;
}

export interface AccountUsageSeed {
  requestCount: number;
  models: ModelSeed[];
}

/**
 * 假账号的展示名与备注。
 *
 * 按 `id` 取键（**不是**数组下标）：`id` 才是稳定身份，将来插一条演示账号也不会
 * 让所有名字整体错位 —— 键与实体一一对应是这类映射的最低要求。
 */
export const DEMO_ACCOUNT_KEYS: Record<string, { nickname: TranslationKey; remark?: TranslationKey }> = {
  "demo-account-a": { nickname: "shared.demo.account.a", remark: "shared.demo.account.aRemark" },
  "demo-account-b": { nickname: "shared.demo.account.b" },
  "demo-account-c": { nickname: "shared.demo.account.c" },
  "demo-account-d": { nickname: "shared.demo.account.d" },
  "demo-account-e": { nickname: "shared.demo.account.e" },
  "demo-account-f": { nickname: "shared.demo.account.f" },
  "demo-account-g": { nickname: "shared.demo.account.g" },
  "demo-account-h": { nickname: "shared.demo.account.h" },
};
/**
 * 演示账号的**静态部分**（`nickname` / `remark` 不在表内）。
 *
 * 把随语言切换的两个字段**排除在表外**是刻意的：`screenshot-demo.ts` 的夹具表在模块
 * 加载时定型，若在此处写死 `t(...)`，切语言后整张表不会更新；写成「表 + 读取时补名」
 * 又会让 `AccountMeta` 类型缺字段（它要求 `nickname` 必填）。
 * ⇒ 用 `Omit` 明确表达「这张表暂时没有那两个字段」，由 `withDemoNames` 补齐。
 */
export type DemoAccountSeed = Omit<AccountMeta, "nickname" | "remark"> & { id: keyof typeof DEMO_ACCOUNT_KEYS };

/** 相对时刻（「N 分钟前 / N 小时前 / N 天前」由指标行第三格现算）。 */
export const accountSeeds: DemoAccountSeed[] = [
  // ★ 2026-10-12：与原型 `SCOPES["wb-cn"].accounts`（`buddy-switch-prototype.html:1229-1266`）
  //   **逐账号对应** —— 名字 / 邮箱 / 最后使用 / 需重登 / 凭据过期全部照抄，
  //   演示站因此可以与原型**逐卡对照**（用户要求的 1:1 核验）。
  //   刻意覆盖的状态：当前登录 · 需重新登录 · 凭据已过期 · 今日未签到 · 优先 · 临期积分。
  { id: "demo-account-a", uid: "demo-user-001", email: "jackey@example.com", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, lastUsedAt: ago(2 * MINUTE_MS), refreshedAt: 0, createdAt: 0, needsRelogin: false, needsReloginReason: null },
  { id: "demo-account-b", uid: "demo-user-002", email: "shared@example.com", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, lastUsedAt: ago(1 * HOUR_MS), refreshedAt: 0, createdAt: 0, needsRelogin: false, needsReloginReason: null },
  { id: "demo-account-c", uid: "demo-user-003", email: "backup01@example.com", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, lastUsedAt: ago(3 * DAY_MS), refreshedAt: 0, createdAt: 0, needsRelogin: false, needsReloginReason: null },
  { id: "demo-account-d", uid: "demo-user-004", email: "qa@example.com", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, lastUsedAt: ago(5 * MINUTE_MS), refreshedAt: 0, createdAt: 0, needsRelogin: false, needsReloginReason: null },
  // design-lab：`expiresAt` 在过去 ⇒ 卡片状态标签走「凭据已过期」。
  { id: "demo-account-e", uid: "demo-user-005", email: "design@example.com", enterpriseName: "Demo Workspace", expiresAt: ago(1 * DAY_MS), refreshExpiresAt: 0, lastUsedAt: ago(8 * DAY_MS), refreshedAt: 0, createdAt: 0, needsRelogin: false, needsReloginReason: null },
  { id: "demo-account-f", uid: "demo-user-006", email: "ops02@example.com", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, lastUsedAt: ago(1 * DAY_MS), refreshedAt: 0, createdAt: 0, needsRelogin: false, needsReloginReason: null },
  // spare-global：需重新登录。
  { id: "demo-account-g", uid: "demo-user-007", email: "spare@example.com", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, lastUsedAt: ago(12 * DAY_MS), refreshedAt: 0, createdAt: 0, needsRelogin: true, needsReloginReason: null },
  { id: "demo-account-h", uid: "demo-user-008", email: "demo@example.com", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, lastUsedAt: ago(4 * HOUR_MS), refreshedAt: 0, createdAt: 0, needsRelogin: false, needsReloginReason: null },
];

/**
 * 给账号补上随语言切换的展示字段（`nickname` / `remark`）。
 *
 * 调用点必须**在渲染期**（不是模块加载期）：`nickname` 直接进 React 树，
 * 用户切语言时它们跟着变，而不是停留在建表时的那一种语言。
 */
export function withDemoNames(list: readonly DemoAccountSeed[]): AccountMeta[] {
  return list.map((account) => {
    const keys = DEMO_ACCOUNT_KEYS[account.id];
    return {
      ...account,
      nickname: t(keys.nickname),
      remark: keys.remark ? t(keys.remark) : null,
    };
  });
}

/**
 * 单条账号的展示名（`nickname → email → id`）。
 *
 * 给「手上只有 `accountSeeds[...]`（静态表，无 `nickname`）却要填 `accountName`」的
 * 调用点用 —— 与 `account.nickname ?? account.email ?? account.id` 同一条降级链，
 * 只是把第一环换成**现取**词表的昵称。
 */
export function demoAccountName(account: DemoAccountSeed): string {
  return t(DEMO_ACCOUNT_KEYS[account.id].nickname) || account.email || account.id;
}

/** 演示模式中的临时 CLI 当前账号，仅存在于本次页面会话。 */
/* ★ 2026-10-12：默认指向 **ops-02** 而不是 jackey —— 原型里 jackey 只绑了
   WB + IDE（卡片显示「使用中 2 个工具」），CLI / VSC 都不绑它。 */
export let demoActiveCliAccountId = accountSeeds[5].id;

/**
 * 应用级偏好（`app_prefs.json`）的演示态 —— 仅存在于本次页面会话。
 *
 * 为什么要有可变状态：`get_app_prefs` / `set_app_prefs` 是一对**读写同一份数据**的命令，
 * 若 `get` 恒返回常量，演示站里把开关关掉、重开抽屉又变回开 —— 看起来像开关坏了。
 * 后端那一侧的真值是文件，这里就对应「进程内的一份」。
 */
const DEFAULT_DEMO_APP_PREFS = {
  close_to_tray: true,
  legal_consent_at: 0,
  auth_in_app: true,
  watch_agent_sessions: false,
  language: "" as "" | "zh" | "zh-TW" | "en" | "de" | "ja" | "ko" | "ru" | "tr",
};
// 第六轮：demo 写状态可经 _persist 持久化（真实模式 no-op）；模块初始化从存储 hydrate。
export let demoAppPrefs = demoPersistGet(DEMO_PERSIST_KEYS.appPrefs, DEFAULT_DEMO_APP_PREFS);

// Counts and relative model roles follow anonymous aggregates from the sanitized local cache.
// No upstream request row or identifier is copied into this fixture.
export const usageSeeds: AccountUsageSeed[] = [
  {
    requestCount: 2243,
    models: [
      { model: "deepseek-v4-flash", requestCount: 2133, credit: 1794.39 },
      { model: "kimi-k3-1", requestCount: 24, credit: 2497.16 },
      { model: "deepseek-v4-pro", requestCount: 23, credit: 3.63 },
      { model: "glm-5.2", requestCount: 1, credit: 33.63 },
      { model: "hy3", requestCount: 62, credit: 0 },
    ],
  },
  {
    requestCount: 679,
    models: [
      { model: "deepseek-v4-flash", requestCount: 659, credit: 1270.62 },
      { model: "hy3", requestCount: 20, credit: 0 },
    ],
  },
  {
    requestCount: 318,
    models: [
      { model: "deepseek-v4-flash", requestCount: 309, credit: 595.08 },
      { model: "hy3", requestCount: 9, credit: 0 },
    ],
  },
];

/**
 * 演示数据的单账号明细上限，与后端 `OFFICIAL_USAGE_DETAIL_LIMIT` 保持一致。
 *
 * 夹具必须按同一上限生成行数，否则演示页会出现「提示说只截断了 N 条、实际却只给 100 行」
 * 这种自相矛盾的状态（截图会被当成真实界面参考）。
 */
export const DEMO_DETAIL_LIMIT = 3000;

/** 积分包名称的键（三组账号用同一批名字，数值不同 —— 值留在 `creditPackageSeeds`）。 */
export const PACK_FISSION: TranslationKey = "shared.demo.pack.fission";
export const PACK_CREDITS: TranslationKey = "shared.demo.pack.credits";
export const PACK_TRIAL: TranslationKey = "shared.demo.pack.trial";
export const PACK_CHECKIN: TranslationKey = "shared.demo.pack.checkin";
export const PACK_ACTIVITY: TranslationKey = "shared.demo.pack.activity";

/** `[包名键, 总量, 剩余, 距到期天数]` */
/**
 * 每个账号的积分包（`[名称键, 总量, 剩余, 到期天数][]`）—— 与原型逐账号对应。
 *
 * 卡片的「积分 `剩余`/`总量`」= 本行的求和；「`N` 积分 `M` 天后过期」= 行内
 * `expiringSoon`（≤7 天）那部分之和。jackey / qa-bot 刻意拆成**两个包**：
 * 这样「临期 320」与「总额 2000」能同时成立（单包做不到）。
 */
export const creditPackageSeeds: [TranslationKey, number, number, number][][] = [
  // jackey：积分 1,240/2,000，其中 320 三天后到期（原型 `expiring: 320, expireInDays: 3`）
  [
    [PACK_CREDITS, 500, 320, 3],
    [PACK_FISSION, 1500, 920, 30],
  ],
  [[PACK_CREDITS, 1000, 860, 21]],   // team-shared 860/1,000
  // backup-01 1,580/2,000（两个包 ⇒ 抽屉里的逐包明细仍有多个包名可看）
  [
    [PACK_CREDITS, 1500, 1180, 44],
    [PACK_TRIAL, 500, 400, 44],
  ],
  [[PACK_CREDITS, 2000, 120, 2]],    // qa-bot     120/2,000（全部两天后到期）
  [[PACK_CREDITS, 1000, 430, 12]],   // design-lab 430/1,000
  // ops-02 990/2,000
  [
    [PACK_CREDITS, 1800, 890, 27],
    [PACK_CHECKIN, 200, 100, 27],
  ],
  [[PACK_CREDITS, 3000, 2050, 58]],  // spare-global 2,050/3,000
  // demo 640/1,000
  [
    [PACK_CREDITS, 700, 440, 9],
    [PACK_ACTIVITY, 300, 200, 9],
  ],
];

export function hydratedAccounts(): AccountMeta[] {
  return withDemoNames(accountSeeds).map((account, index) => ({
    ...account,
    /* ⚠️ 种子给了**非 0** 的 `expiresAt` 就尊重它 —— 演示「凭据已过期」需要它落在过去，
       而此前这里无条件覆盖成未来时刻 ⇒ 那个状态**永远演示不出来**。 */
    expiresAt: account.expiresAt !== 0 && account.expiresAt !== null ? account.expiresAt : futureAt(12 + index * 5, 18, 30),
    refreshExpiresAt: futureAt(40 + index * 7),
    refreshedAt: atLocalTime(0, 9, 12 + index * 7),
    createdAt: atLocalTime(45 + index * 19, 10, 0),
  }));
}

/* ── v4 账号页：演示模式下的删除 / 回收站 / 导入 / 导出（会话内内存态） ──────────────
   v13 账号页的 4 个抽屉（导入 / 导出 / 回收站 / 删除）在真实模式走后端账号库；
   演示模式没有后端，但抽屉必须能演示**完整数据流**：删除 → 进回收站 → 恢复回列表 /
   永久删除 / 清空；导出得到可再次导入的 JSON 文本 → 预览 → 勾选导入。
   这里维护一份模块级内存态（刷新页面即重置），`accounts_list` / `get_accounts` 也读它 ——
   列表随操作真实变化，而不是点了没反应。形态与后端 `export_import.rs` 同口径
   （导出文件是**账号对象 JSON 数组**；缺 access_token 的记录导入时跳过）。 */
export const DEMO_ACCOUNT_SCOPE = "wb-cn";
export interface DemoAccountMemory {
  live: AccountMeta[];
  trash: TrashEntry[];
  nextId: number;
}
export let demoAccountMemory: DemoAccountMemory | null = null;
/** 非 WB 作用域（trae 系、qoder 系）各自独立的回收站内存态；wb 系共用默认 WB 种子库。 */
export const demoScopeMemories = new Map<string, DemoAccountMemory>();

/** 非 WB 作用域的最小演示账号种子（统一回收站内存态；平台专属账号列表仍由 demoTraeAccounts/demoQoderAccounts 提供）。 */
export function demoScopeSeedAccounts(scope: string): AccountMeta[] {
  const platform = scope.startsWith("trae") ? "trae" : scope.startsWith("qoder") ? "qoder" : "wb";
  const label = platform === "trae" ? "Trae" : platform === "qoder" ? "Qoder" : "WorkBuddy";
  const slug = scope.replace(/[^a-z0-9]+/gi, "-");
  const make = (suffix: string, nickname: string): AccountMeta => ({
    id: `demo-${platform}-${slug}-${suffix}`,
    uid: `demo-uid-${platform}-${slug}-${suffix}`,
    email: null,
    nickname,
    enterpriseName: null,
    expiresAt: futureAt(12, 18, 30),
    refreshExpiresAt: futureAt(40),
    refreshedAt: atLocalTime(0, 9, 12),
    createdAt: atLocalTime(3, 10, 0),
    needsRelogin: false,
    needsReloginReason: null,
  });
  return [make("a", `${label} 演示账号 A`), make("b", `${label} 演示账号 B`)];
}

export function demoAccountStore(scope: string = DEMO_ACCOUNT_SCOPE): DemoAccountMemory {
  // wb-* 作用域共用同一份 WB 种子内存（wb-cn 为默认，保持既有状态与 nextId）。
  if (scope.startsWith("wb")) {
    if (!demoAccountMemory) demoAccountMemory = { live: hydratedAccounts(), trash: [], nextId: 101 };
    return demoAccountMemory;
  }
  let mem = demoScopeMemories.get(scope);
  if (!mem) {
    mem = { live: demoScopeSeedAccounts(scope), trash: [], nextId: 201 };
    demoScopeMemories.set(scope, mem);
  }
  return mem;
}

export function demoTrashEntryOf(account: AccountMeta, deletedAt: number, scope: string = DEMO_ACCOUNT_SCOPE): TrashEntry {
  return {
    key: account.id,
    id: account.id,
    uid: account.uid ?? null,
    name: account.nickname || account.remark || account.id,
    deletedAt,
    expiresAt: deletedAt + 30 * 86_400_000,
    originScope: scope,
  };
}

/** 演示：按后端 `parse_accounts_json` 同一口径解析账号导出文件（JSON 数组，每项为对象）。 */
export function demoParseAccountsJson(text: string): Record<string, unknown>[] {
  if (!text.trim()) throw new Error("文件内容为空");
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch (error) {
    throw new Error(`文件不是合法的 JSON：${error instanceof Error ? error.message : String(error)}`);
  }
  if (!Array.isArray(parsed)) throw new Error("文件内容应为 JSON 数组（账号列表）");
  parsed.forEach((item, index) => {
    if (!item || typeof item !== "object" || Array.isArray(item)) {
      throw new Error(`文件第 ${index + 1} 项不是合法的账号对象`);
    }
  });
  return parsed as Record<string, unknown>[];
}

/** 展示字段归一（对齐后端 `account::display_str`）：字符串直取，对象取常见展示键，其余空串。 */
export function demoDisplayStr(value: unknown): string {
  if (typeof value === "string") return value.trim();
  if (typeof value === "number" && Number.isFinite(value)) return String(value);
  if (value && typeof value === "object" && !Array.isArray(value)) {
    const record = value as Record<string, unknown>;
    for (const key of ["name", "nickname", "displayName", "display_name", "value"]) {
      const inner = demoDisplayStr(record[key]);
      if (inner) return inner;
    }
  }
  return "";
}

/** 风控设置（演示内存态）：`get_risk_control_settings` / `save_risk_control_settings` 共用，
 * 保存后本次会话内回读一致（字段与后端 `RiskControlSettings` 同形：snake_case）。 */
export let demoRiskControlSettings: RiskControlSettings = demoPersistGet(
  DEMO_PERSIST_KEYS.riskControlSettings,
  { ...DEFAULT_RISK_CONTROL_SETTINGS },
);

/* 会话内写回 setter（与上方模块级 let 同模块，保证活绑定可写）；shared.ts re-export。 */
export function setDemoActiveCliAccountId(value: string): void {
  demoActiveCliAccountId = value;
}
export function setDemoAppPrefs(value: typeof demoAppPrefs): void {
  demoAppPrefs = value;
  demoPersistSet(DEMO_PERSIST_KEYS.appPrefs, value);
}
export function setDemoRiskControlSettings(value: typeof demoRiskControlSettings): void {
  demoRiskControlSettings = value;
  demoPersistSet(DEMO_PERSIST_KEYS.riskControlSettings, value);
}

/* ── v4 控制面策略（演示内存态）：`get_v4_policies` / `save_v4_policies` 共用 ────────────
   演示模式没有后端文件，但 v4 的若干真实持久化（Agent 插件开关、RealConfigPage 项目配置、
   路由 / 自动化 / 隐私 / 紧凑模式面板）都走 `get_v4_policies / save_v4_policies`。
   这里给一份与后端 `v4_policies::default_policies` 同形的默认结构 + 会话内写回，使
   「保存 → 刷新（不整页重载）→ 回读一致」在 demo 也成立。返回给调用方的始终是拷贝，
   避免调用方就地修改演示状态。 */
/* 第四轮 B4：本域实现已下沉到 ./policies-store；此处 re-export 保持 ./shared 导入面不变。 */
