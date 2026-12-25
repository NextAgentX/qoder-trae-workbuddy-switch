// 第四轮 B4 拆分：从 ./shared.ts 按域搬移（纯搬移，行为不变）。
// 导出名经 shared.ts re-export；域 barrel 与 screenshot-demo 导入路径不变。
import type { AccountStrategyMap, AccountTokenTodayResponse, ApiKeyRecord, AppStatus, CatalogSnapshot, ClientLimitsResponse, GatewayConfig, GatewayLogEntry, GatewayPoolAccount, GatewayStatus, GatewayTokenTrend, GatewayUsageDim, GatewayUsageRecon, Region, Session, SessionReplicaResponse } from "..//types";
import { t } from "..//i18n";
import { atLocalTime } from "./_core-time";
import { hydratedAccounts, withDemoNames } from "./_kernel";

export function demoRegionStatus(region: Region): AppStatus {
  const demoAccounts = hydratedAccounts();
  const isGlobal = region === "global";
  const account = isGlobal ? demoAccounts[1] : demoAccounts[0];
  return {
    running: true,
    authFile: isGlobal
      ? "/demo/WorkBuddy AI/auth/workbuddy-desktop-ai.info"
      : "/demo/WorkBuddy/auth/workbuddy-desktop.info",
    current: { uid: account.uid, nickname: account.nickname, email: account.email },
    appPath: isGlobal ? "/demo/WorkBuddy AI.app" : "/demo/WorkBuddy.app",
    /* ⚠️ 这是**本应用**的版本号（真机取自 `update::APP_VERSION`），侧栏与设置抽屉都显示它。
       演示值跟发行线走：截图会被直接放进 README，写着半年前的版本会让人以为项目停更了。 */
    version: "2026.12.242302",
    installed: true,
    regionMismatch: null,
    region,
  };
}

export function demoGatewayConfig(): GatewayConfig {
  return {
    enabled: true,
    bind_addr: "127.0.0.1",
    port: 57891,
    allow_non_loopback: false,
    log_keep: 200,
    log_bodies: false,
    per_key_rate_limit: null,
    max_context: true,
    // ★ issue #129：演示站与真实默认一致（关）。开启态要演示的话会改变对外报错语义，
    // 不适合作为默认截图状态。
    auto_failover: false,
    // 演示态与真实默认一致：上游直连。
    upstream_via_proxy: false,
  };
}

/**
 * 网关状态（演示）。
 *
 * ⚠️ 池数据必须与真实后端**同形**（`pools` 两个版本键恒定存在、`accounts` 带 `realm`、
 * `diagnose` 逐账号一行）——演示图/截图走的就是这条数据，形状错了会掩盖真实缺陷。
 * WorkBuddy 侧**不产出 `expired`**（池不存积分有效期），演示数据也不该造。
 */
export function demoGatewayStatus(): GatewayStatus {
  const cnA = { uid: "demo-cn-a", name: t("shared.demo.account.a") };
  const cnB = { uid: "demo-cn-b", name: t("shared.demo.account.b") };
  const cnD = { uid: "demo-cn-d", name: t("shared.demo.account.d") };
  const globalC = { uid: "demo-global-c", name: t("shared.demo.account.c") };
  const coolingUntil = Math.floor(Date.now() / 1000) + 5400;
  /* 模型级冷却（演示）：**按上游声明的时刻**冷却（2026-10-29 口径）。
     徽标显示「{time} 解冻」，这个时刻就是上游 `6004` 文案里写的那个 —— 演示数据必须
     与之同形，否则截图会教人以为界面上永远是兜底值。 */
  const modelUpstreamMs = Date.now() + 5 * 60 * 60_000;
  const accounts: GatewayPoolAccount[] = [
    {
      uid: cnA.uid,
      name: cnA.name,
      realm: "cn",
      status: "available",
      credits: 120,
      cooling: false,
      cooldownUntil: null,
      cooldownReason: null,
      disabled: false,
      // 账号可用、但**某个模型**在冷却（正交两维，演示这张卡最容易画错的地方）。
      modelCoolings: { "deepseek-v4.1-flash": modelUpstreamMs },
      modelCooldownDetails: {
        "deepseek-v4.1-flash": {
          untilMs: modelUpstreamMs,
          resetAtMs: modelUpstreamMs,
          upstreamResetAtMs: modelUpstreamMs,
          fallback: false,
          reason: "6004 model rate limit (probe)",
          hits: 0,
        },
      },
    },
    {
      uid: cnD.uid,
      name: cnD.name,
      realm: "cn",
      status: "available",
      credits: 96,
      cooling: false,
      cooldownUntil: null,
      cooldownReason: null,
      disabled: false,
      /* 演示「可用但在途已满」：状态照旧是 `available`（账号没问题），
         计数那一格会说「其中 1 个在途已满」。这正是 2026-10-17 那个
         「4 个可用却一个都跑不起来」报障的观感版本。 */
      inFlight: 3,
    },
    {
      uid: cnB.uid,
      name: cnB.name,
      realm: "cn",
      status: "cooling",
      credits: 64.5,
      cooling: true,
      cooldownUntil: coolingUntil,
      cooldownReason: t("shared.demo.pool.reasonRateLimited"),
      disabled: false,
    },
    {
      uid: globalC.uid,
      name: globalC.name,
      realm: "global",
      status: "disabled",
      credits: 8,
      cooling: false,
      cooldownUntil: null,
      cooldownReason: t("shared.demo.pool.reasonSessionDead"),
      disabled: true,
    },
  ];
  const diagnose = accounts.map((account) =>
    t("shared.demo.pool.diagnose", {
      name: account.name,
      tail: account.uid.slice(-8),
      reason: account.cooldownReason ?? t("shared.poolStatus.available"),
      credits: account.credits ?? t("shared.demo.pool.creditsUnknown"),
    }),
  );
  return {
    enabled: true,
    running: true,
    addr: "127.0.0.1",
    port: 57891,
    allowNonLoopback: false,
    baseUrl: "http://127.0.0.1:57891/v1",
    lastError: null,
    pools: {
      // cn：3 个号 = 2 可用（其中一个在途已满）+ 1 冷却。
      // ★ `inFlightFull` 是**正交**计数，已含在 `available` 里 —— 与真实后端同形。
      // ★ `modelCooling` 同样正交：cnA 可用但 `deepseek-v4.1-flash` 在冷却。
      cn: {
        total: 3,
        available: 2,
        cooling: 1,
        disabled: 0,
        expired: 0,
        zeroCredits: 0,
        excluded: 0,
        inFlightFull: 1,
        modelCooling: 1,
        totalCredits: 280.5,
      },
      global: { total: 1, available: 0, cooling: 0, disabled: 1, expired: 0, zeroCredits: 0, totalCredits: 8 },
    },
    accounts,
    diagnose,
  };
}

export function demoApiKeys(): ApiKeyRecord[] {
  /* ⚠️ 必须带 `suffix`（尾部 4 位）：真实后端自 E3 起**每把新 Key 都产出**它，
     列表按 `prefix••••••••suffix` 渲染。夹具缺它 ⇒ 演示站显示 `sk-wb-a1b2…`
     而真机显示 `sk-wb-a1b2••••••••7d31` —— 那正是「演示数据自造结构」的红线。 */
  return [
    /* ★ 前两把带 `plaintext`（列表里点眼睛可看，演示也能看到新形态）；
       第三把刻意**不带** —— 旧台账形态：只有掩码、没有眼睛。 */
    { id: "demo-key-1", name: "Cursor", region: "cn", prefix: "sk-wb-a1b2", suffix: "7d31", plaintext: "sk-wb-a1b2c3d4e5f60718293a4b5c6d7e7d31", createdAt: atLocalTime(3, 17, 3), revokedAt: null, revoked: false, lastUsedAt: atLocalTime(0, 17, 10) },
    { id: "demo-key-2", name: "Claude Code", region: "global", prefix: "sk-wb-c3d4", suffix: "9e02", plaintext: "sk-wb-c3d4e5f6a1b2c3d4e5f60718293a9e02", createdAt: atLocalTime(3, 17, 5), revokedAt: null, revoked: false, lastUsedAt: atLocalTime(0, 16, 41) },
    { id: "demo-key-3", name: "OpenWebUI", region: "cn", prefix: "sk-wb-e5f6", suffix: "b4a8", createdAt: atLocalTime(4, 10, 0), revokedAt: atLocalTime(1, 12, 30), revoked: true, lastUsedAt: atLocalTime(2, 9, 12) },
  ];
}

export function demoCatalog(region: Region): CatalogSnapshot {
  const models = region === "global"
    ? ["GPT-5.6", "Claude-Sonnet-4.5", "Gemini-3-Pro", "GLM-5.3", "DeepSeek-V4-Pro"]
    : ["GLM-5.3", "GLM-5.2", "DeepSeek-V4-Pro", "Kimi-K3", "hy3"];
  /* 能力面（issue #65）：「思考档位 / 积分倍率」两列。演示站**必须有值** ——
     否则新加的两列在截图里全是「—」，看起来像没做。数值取真机目录的典型值，
     `hy3` 刻意给倍率 0（= 免费），让「免费」这一档也能在演示里看到。 */
  const ability: Record<string, { rate: number; efforts: string[]; defaultEffort: string | null }> = {
    "GPT-5.6": { rate: 3.31, efforts: ["low", "medium", "high", "xhigh", "max"], defaultEffort: "high" },
    "Claude-Sonnet-4.5": { rate: 1.33, efforts: ["low", "high"], defaultEffort: "high" },
    "Gemini-3-Pro": { rate: 0.99, efforts: ["low", "high", "max"], defaultEffort: "high" },
    "GLM-5.3": { rate: 0.79, efforts: ["low", "high", "max"], defaultEffort: "high" },
    "GLM-5.2": { rate: 0.11, efforts: ["high", "xhigh"], defaultEffort: "high" },
    "DeepSeek-V4-Pro": { rate: 0.29, efforts: ["low", "high", "xhigh"], defaultEffort: "high" },
    "Kimi-K3": { rate: 0.03, efforts: ["medium"], defaultEffort: null },
    "hy3": { rate: 0, efforts: [], defaultEffort: null },
  };
  return {
    region,
    source: region === "global" ? "cached" : "live",
    fetched_at: Date.now() - 3 * 60 * 1000,
    models: models.map((name, index) => {
      const info = ability[name] ?? { rate: 0.2, efforts: [], defaultEffort: null };
      return {
        id: name.toLowerCase(),
        name,
        context_window: 131072,
        max_tokens: 8192,
        supports_images: index % 3 === 0,
        credits: null,
        credits_rate: info.rate,
        badges: index === 0 ? [t("shared.demo.catalog.promo")] : [],
        // 免费 = 倍率为 0（与后端 `is_free()` 同判据，别再各算一套）。
        free: info.rate === 0,
        reasoning_efforts: info.efforts,
        default_effort: info.defaultEffort,
        efforts_source: info.efforts.length > 0 ? "static" : null,
      };
    }),
    note: region === "global" ? t("shared.demo.catalog.globalStale") : null,
  };
}

export function demoStrategyMap(): AccountStrategyMap {
  const demoAccounts = withDemoNames(hydratedAccounts());
  return {
    cn: { region: "cn", strategy: { kind: "sequential" }, selected: demoAccounts[0] },
    global: { region: "global", strategy: { kind: "max_credits" }, selected: null, note: t("shared.demo.strategy.realtime") },
  };
}

/** 请求日志夹具 —— 带 `credit`，与真实日志同形（上游报 `usage.credit`）。
 *
 * ## 为什么 token 是十万级
 *
 * 真实日志的 prompt 动辄 12 万（长上下文 + 缓存命中）；一次本机抽样的每 1k token
 * 约 0.0003 ~ 0.0105 积分（中位 0.0013）—— **只用来给夹具取量级，不是计价口径**
 * （无持久化样本，上游改价即失效）。夹具若沿用「800 token / 0.06 积分」这种
 * 组合，两列放在一起就不成立 —— 那等于教读者「1k token = 0.06 积分」，差 40 倍。
 * 所以这里 token 取真实量级、`credit` 按同比例给。
 *
 * `credit: 0` 表示上游没带 usage（后端写 0.0），**与 status 无关**：失败行没有 usage，
 * 成功行也可能缺。真实数据里 `0` 主要来自 status 200 的上报缺失 —— 夹具因此特意放
 * 一条「200 且 0」的行，免得截图把「0」教成「失败专属」（那正是表头提示
 * 「0 ≠ 免费」要防的误解）。 */
export function demoGatewayLogs(): GatewayLogEntry[] {
  /* v13 走查：日志行要能看到 17px 平台 logo —— 真实日志的 `scope` 由命中 Key 所属台账推导
     （wb-cn / wb-global / trae-cn / …），统一网关的 Key 记 `unified`。演示夹具此前 5 条全部
     落在 `unified`（无显式 scope）⇒ demo 里平台筛选条与 17px logo 永远不出现。
     这里刻意混合两类来源：带平台前缀的 4 条（wb-cn ×2 / wb-global / trae-cn）+ 统一网关
     2 条，一次覆盖「平台筛选条」「来源（统一 / 独立）筛选」与「行首 logo」。 */
  const scoped = (entry: GatewayLogEntry, scope: string, keyScope: string): GatewayLogEntry =>
    ({ ...entry, scope, keyScope } as GatewayLogEntry);
  return [
    scoped({ ts: atLocalTime(0, 17, 10), endpoint: "/v1/chat/completions", method: "POST", region: "cn", account: t("shared.demo.account.a"), model: "GLM-5.3", status: 200, latencyMs: 1200, promptTokens: 121400, completionTokens: 1380, credit: 0.05, stream: true }, "wb-cn", "wb"),
    scoped({ ts: atLocalTime(0, 17, 9), endpoint: "/v1/messages", method: "POST", region: "global", account: t("shared.demo.account.b"), model: "GPT-5.6", status: 402, latencyMs: 800, promptTokens: null, completionTokens: null, credit: 0, stream: true }, "wb-global", "wb"),
    scoped({ ts: atLocalTime(0, 17, 7), endpoint: "/v1/chat/completions", method: "POST", region: "cn", account: t("shared.demo.account.a"), model: "DeepSeek-V4-Pro", status: 200, latencyMs: 2400, promptTokens: 142000, completionTokens: 2100, credit: 0.13, stream: true }, "wb-cn", "wb"),
    scoped({ ts: atLocalTime(0, 17, 6), endpoint: "/v1/chat/completions", method: "POST", region: "cn", account: t("shared.demo.account.c"), model: "Doubao-Seed-Code", status: 200, latencyMs: 1500, promptTokens: 86000, completionTokens: 940, credit: 0.02, stream: false }, "trae-cn", "trae"),
    { ts: atLocalTime(0, 17, 5), endpoint: "/v1/chat/completions", method: "POST", region: "cn", account: t("shared.demo.account.a"), model: "DeepSeek-V4-Pro", status: 200, latencyMs: 1900, promptTokens: 98000, completionTokens: 760, credit: 0, stream: true, keyScope: "unified" },
    { ts: atLocalTime(0, 17, 2), endpoint: "/v1/messages", method: "POST", region: "global", account: t("shared.demo.account.b"), model: "Claude-Sonnet-4.5", status: 429, latencyMs: 300, promptTokens: null, completionTokens: null, credit: 0, stream: true, keyScope: "unified" },
  ];
}

// ---------------------------------------------------------------------------
// 会话工作台（P8 T02 · 演示数据，只读）
// ---------------------------------------------------------------------------
//
// ⚠️ 两个 case 的 **uid / sessionId 必须自洽**：`list_session_replicas` 的副本 uid 指向
// `accountSeeds` 的 uid（`demo-user-001` …），会话 id 指向 `list_sessions` 的会话行 ——
// 否则演示站的「账号显示名 / 标题」会落兜底，把 join 的缺陷藏起来。

/** 演示：当前账号的会话行（供会话页 join 标题 / `updatedAt` / `hasHistory`）。 */
export function demoSessions(): Session[] {
  return [
    { id: "demo-session-1", title: t("shared.demo.session.replicaAlpha"), cwd: "/demo/projects/alpha", updatedAt: atLocalTime(0, 15, 20), hasHistory: true, isPlayground: false },
    { id: "demo-session-2", title: t("shared.demo.session.replicaBeta"), cwd: "/demo/projects/beta", updatedAt: atLocalTime(1, 9, 5), hasHistory: false, isPlayground: false },
  ];
}

/**
 * 演示：copy ledger 连通出的副本组。
 *
 * 形状与后端 `session::list_replica_groups_for` **逐字段一致**（只回
 * `accountUid` / `sessionId` / `region` + `previewToken` + `baseline` + `content` + `source`）
 * —— 演示站与真机走同一套归一化逻辑，形状不一致会让「演示好看、真机崩」在打包后才暴露。
 *
 * ⚠️ `previewToken` 是**照后端算法真算出来的**（`session::group_fingerprint`），
 * 不是随手编的 hex —— 本仓红线「演示数据不许自造结构」。那两个值与
 * `session.rs::tests::group_fingerprint_values_are_frozen_for_demo_fixtures`
 * **成对钉住**：算法一改，Rust 侧先红，演示夹具才不至于静默失真。
 *
 * ⚠️ `baseline` 刻意留 `null`：基线只在「复制成功 / 分歧统一成功」的那一刻建立，
 * 而演示站里没有发生过任何写操作。**编一条假基线**会让「上次一致点」这块 UI
 * 显示一个假的读数 —— 宁可演示站不展示这个特性，也不撒谎（§3.5）。
 *
 * ⚠️ `content` 由 core 算（前端不再自己派生）⇒ 演示值必须**自洽**（判据见
 * `session::derive_content_status`）：第一组 21 行 vs 18 行且公共前缀 = 18
 * ⇒ `behind`（有人多写了，无分叉）；第二组两侧同为 12 行 ⇒ `latest`。
 * **不臆造**第三种形态（分叉 / 未知）——演示站没有能证明它们的数据。
 */
export function demoSessionReplicas(): SessionReplicaResponse {
  return {
    groups: [
      {
        key: "demo-user-001\u001fdemo-session-1",
        replicas: [
          { accountUid: "demo-user-001", sessionId: "demo-session-1", region: "cn" },
          { accountUid: "demo-user-002", sessionId: "demo-session-1-copy", region: "cn" },
        ],
        previewToken: "71186784553e0e0b",
        baseline: null,
        content: {
          status: "behind",
          commonPrefix: 18,
          deltas: { "demo-session-1": 3, "demo-session-1-copy": 0 },
          latestLineCount: 21,
          sinceBaseline: {},
        },
      },
      {
        key: "demo-user-001\u001fdemo-session-2",
        replicas: [
          { accountUid: "demo-user-001", sessionId: "demo-session-2", region: "cn" },
          { accountUid: "demo-user-003", sessionId: "demo-session-2-copy", region: "cn" },
        ],
        previewToken: "7f64fb4bd44b030c",
        baseline: null,
        content: {
          status: "latest",
          commonPrefix: 12,
          deltas: { "demo-session-2": 0, "demo-session-2-copy": 0 },
          latestLineCount: 12,
          sinceBaseline: {},
        },
      },
    ],
    source: "ledger",
  };
}

// ---------------------------------------------------------------------------
// 「今日 Token」按账号聚合（演示数据，只读）
// ---------------------------------------------------------------------------

/**
 * 演示：「今日 Token」按账号聚合（`get_account_token_today`）。
 *
 * 演示数据**刻意覆盖四条诚实边界**（见 `AccountTokenTodayResponse`）：
 * - `demo-user-001`（有真值）+ `demo-user-003`（**真实 0**）出现在 `accounts`；
 * - `demo-user-002` **缺席** ⇒ 界面渲染「—」（今日无记录 / 未知，**不是 0**）；
 * - `gatewayTruncated: true` ⇒ 网关部分是下界 ⇒ 界面渲染 `≥N` 并说明；
 * - `client*` 与 `gateway*` **两侧都非零** ⇒ 明细追加「可能重复计数」说明。
 * 非有限值不会出现在这里（演示数据是「看起来像真的」的样本，不造脏值）。
 */
export function demoAccountTokenToday(): AccountTokenTodayResponse {
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  const date = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
  /**
   * ★ 2026-10-12：**八个账号全给**、且 `gatewayTruncated: false`。
   *
   * 此前只有两个账号、且 `gatewayTruncated: true` ⇒ 卡片上出现 `今日 —`（缺席）与
   * `今日 ≥N`（下界），而原型是**干净的数值**（`42.1K` / `0`）。
   * 诚实边界的**代码路径**仍由 `formatTodayTokens` 承担（门禁在钉），
   * 但演示数据本身应当与原型逐卡一致，否则无法做 1:1 目视核验。
   */
  return {
    date,
    accounts: [
      { uid: "demo-user-001", clientIn: 28000, clientOut: 9000, gatewayIn: 4000, gatewayOut: 1100 }, // 42.1K
      { uid: "demo-user-002", clientIn: 18000, clientOut: 7000, gatewayIn: 2600, gatewayOut: 800 }, // 28.4K
      { uid: "demo-user-003", clientIn: 0, clientOut: 0, gatewayIn: 0, gatewayOut: 0 }, // 0
      { uid: "demo-user-004", clientIn: 20000, clientOut: 8000, gatewayIn: 2400, gatewayOut: 800 }, // 31.2K
      { uid: "demo-user-005", clientIn: 0, clientOut: 0, gatewayIn: 0, gatewayOut: 0 }, // 0
      { uid: "demo-user-006", clientIn: 6000, clientOut: 2000, gatewayIn: 500, gatewayOut: 200 }, // 8.7K
      { uid: "demo-user-007", clientIn: 0, clientOut: 0, gatewayIn: 0, gatewayOut: 0 }, // 0
      { uid: "demo-user-008", clientIn: 12000, clientOut: 4500, gatewayIn: 1400, gatewayOut: 400 }, // 18.3K
    ],
    unknownClient: { in: 0, out: 0 },
    gatewayTruncated: false,
  };
}

/**
 * 演示：网关**逐日**用量趋势（`get_gateway_token_trend`，只读）。
 *
 * 演示数据**刻意覆盖三条边界**（与 `demoAccountTokenToday` 同一取向）：
 * ① 有量的天（柱子）；② **缺日**（中间空一天 —— 覆盖率披露「已记录 X/N 天」要能看见）；
 * ③ 一天标 `truncated: true` ⇒ 图注追加「1 天为下界」。
 * 尺度与演示账号的今日 Token（42.1K 等）同量级，保证小图看起来不违和。
 */
export function demoGatewayTokenTrend(): GatewayTokenTrend {
  const pad = (n: number) => String(n).padStart(2, "0");
  const dateKey = (daysAgo: number) => {
    const date = new Date(Date.now() - daysAgo * 86_400_000);
    return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
  };
  // 索引 0 = 最早一天；`-1` = **未记录**（App 没在跑），要被过滤掉以制造缺口。
  const perDay = [
    18600, 24300, 9800, 31500, 12400, 7600, -1, 41200, 28700, 15300, 22800, 19400, 8600, 33100,
    26800, 11200, 47500, 20900, 16700, 24300, 13800, 39400, 21600, 18400, 9200, 28700, 35600,
    24100, 17900, 26300,
  ];
  const days = perDay
    .map((total, index) => ({ total, key: dateKey(perDay.length - 1 - index) }))
    .filter((point) => point.total >= 0)
    .map((point, index) => {
      const input = Math.round(point.total * 0.86);
      return {
        key: point.key,
        input,
        output: point.total - input,
        total: point.total,
        truncated: index === 8,
      };
    });
  return {
    date: dateKey(0),
    retentionDays: 90,
    days,
    total: days.reduce((sum, point) => sum + point.total, 0),
    /* ★ 今日逐小时（`hourly`）—— 缺了它，「今天」窗口在演示里只剩日柱，
       而真实后端的 `gateway_token_trend` 是带小时桶的（见 `token_daily.rs`）。
       `requests` 与后端同口径：一条网关日志 = 一次请求。 */
    hourly: demoTodayHourly(1).map((point) => ({
      key: point.key,
      input: point.input,
      output: point.output,
      total: point.total,
      requests: point.requests,
      truncated: false,
    })),
    hourlyFromHour: 8,
  };
}

/**
 * 演示：网关四维度（密钥 / 模型 / 账号 / 端点）逐日历史。
 *
 * 与 `demoGatewayTokenTrend` **同一批日键**，且四条维度的合计**等于**该日网关总量
 * （按权重摊、末位吃余数）—— 演示数据也必须守住「按模型合计 = 网关卡」这条自洽约束，
 * 否则评审时会被当成真 bug。
 */
export function demoGatewayUsageDim(): GatewayUsageDim {
  const trend = demoGatewayTokenTrend();
  const models = ["claude-sonnet-4.5", "gpt-5-codex", "deepseek-v4.1-flash"];
  const weights = [0.56, 0.3, 0.14];
  const accounts = ["uid-a1", "uid-a2", "uid-a3"];
  const accountWeights = [0.52, 0.34, 0.14];
  const endpoints = ["/v1/chat/completions", "/v1/messages", "/v1/responses"];
  const endpointWeights = [0.92, 0.05, 0.03];
  /* 「按密钥」：演示站必须**有数**，否则该 Tab 全是「—」，看起来像没做。
     桶键带 `wb:` 归属（与后端 `token_daily::key_bucket_of` 同格式），
     `__none__` 留一小份「无 Key 调用」—— 那一行在真机上很常见。 */
  const keyBuckets = ["wb:demo-key-1", "wb:demo-key-2", "wb:demo-key-3", "__none__"];
  const keyWeights = [0.55, 0.32, 0.1, 0.03];

  const spread = (total: number, share: number[]) => {
    let acc = 0;
    return share.map((weight, index) => {
      const value = index === share.length - 1 ? Math.max(0, total - acc) : Math.round(total * weight);
      acc += value;
      return value;
    });
  };

  return {
    date: trend.date,
    retentionDays: trend.retentionDays,
    days: trend.days.map((day, index) => {
      const modelTokens = spread(day.total, weights);
      const keyTokens = spread(day.total, keyWeights);
      const accountTokens = spread(day.total, accountWeights);
      const endpointRequests = spread(Math.max(1, Math.round(day.total / 148000)), endpointWeights);
      const failed = index % 7 === 3 ? 5 : index % 5 === 0 ? 2 : 0;
      /* ★ issue #154：演示命中量。真实值 95%+，这里取 0.86 让「命中率」列**可辨认**
         （满格 99% 看不出对比）。命中量是 `input` 的子集，`total` 不因它变化。
         每个模型给不同比例 —— 命中率那一列的用处正是「哪个模型没命中」。 */
      const hitRatios = [0.94, 0.72, 0.55, 0.9];
      return {
        key: day.key,
        truncated: day.truncated,
        partial: index === 0,
        models: modelTokens.map((total, i) => {
          const input = Math.round(total * 0.9);
          return {
            model: models[i],
            input,
            output: total - input,
            total,
            cached: Math.round(input * (hitRatios[i] ?? 0.8)),
            requests: Math.max(1, Math.round(total / 148000)),
            failed: i === 0 ? failed : 0,
            credit: Math.round((total / 34000) * 1000) / 1000,
          };
        }),
        accounts: accountTokens.map((total, i) => {
          const input = Math.round(total * 0.9);
          return {
            account: accounts[i],
            input,
            output: total - input,
            total,
            cached: Math.round(input * (hitRatios[i] ?? 0.8)),
            requests: Math.max(1, Math.round(total / 148000)),
            failed: i === 0 ? failed : 0,
            credit: Math.round((total / 34000) * 1000) / 1000,
          };
        }),
        endpoints: endpointRequests.map((requests, i) => ({
          endpoint: endpoints[i],
          input: 0,
          output: 0,
          total: 0,
          requests,
          failed: i === 0 ? failed : 0,
          credit: 0,
        })),
        keys: keyTokens.map((total, i) => {
          const input = Math.round(total * 0.9);
          return {
            key: keyBuckets[i],
            input,
            output: total - input,
            total,
            cached: Math.round(input * (hitRatios[i] ?? 0.8)),
            requests: Math.max(1, Math.round(total / 148000)),
            failed: i === 0 ? failed : 0,
            credit: Math.round((total / 34000) * 1000) / 1000,
          };
        }),
        /* 首日只是下界（v4 之前没有 key 维度）—— 演示「覆盖披露」那一行。 */
        keysPartial: index === 0,
      };
    }),
    /* ★ 今日逐小时：演示站必须给，否则「用量 → 趋势 → 今天」在演示里退化成日柱，
       而真实后端早就按小时下发了 —— 看起来像小时视图没做。 */
    dailyHours: demoTodayHourly(0),
    hourlyFromHour: 8,
    hourlyPartial: false,
  };
}

/**
 * 演示：**今日**逐小时桶（`YYYY-MM-DD-HH`）。
 *
 * 覆盖三条真实形态：上午才有量、午休空档、下午拉起（用户看小时图正是为了看这种形状）。
 * `fromHour` 之前的小时不生成 —— 那是「还没记录」，补 0 会被读成「那会儿没用」。
 */
export function demoTodayHourly(offset: number): Array<{
  key: string;
  input: number;
  output: number;
  total: number;
  requests: number;
  credit: number;
}> {
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  const date = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
  const lastHour = now.getHours();
  /* 每小时的总量（从 8 点起）：刻意做出「稀疏上午 → 午休 → 下午高峰」的轮廓。 */
  const perHour = [4_200, 9_600, 14_800, 11_300, 18_600, 0, 0, 22_400, 27_900, 19_200, 31_500, 24_800, 12_100];
  return perHour
    .map((total, index) => ({ total: total * offset, hour: 8 + index }))
    .filter((point) => point.hour <= lastHour)
    .map((point) => {
      const input = Math.round(point.total * 0.88);
      return {
        key: `${date}-${pad(point.hour)}`,
        input,
        output: point.total - input,
        total: point.total,
        requests: Math.max(0, Math.round(point.total / 148)),
        credit: Math.round((point.total / 34_000) * 1000) / 1000,
      };
    });
}

/**
 * 演示：今日客户端 ↔ 网关对账。
 *
 * 刻意演示 **`independent`（两本账独立）**：issue #63 作者那台机器就是这个形态，
 * 也是「合计 = 相加」这一支。切到别的形态要看 `subset`，改 `matched` 即可。
 */
export function demoUsageReconcile(): GatewayUsageRecon {
  const clientTokens = 2_876_406;
  const gatewayTokens = 18_500_000;
  return {
    clientRows: 117,
    gatewayRows: 126,
    matched: 9,
    matchedTokens: 350_000,
    matchedCredit: 10.3,
    clientTokens,
    clientCredit: 84.6,
    gatewayTokens,
    gatewayCredit: 544.1,
    verdict: "independent",
    proxySignal: null,
    bounds: { lower: Math.max(clientTokens, gatewayTokens), upper: clientTokens + gatewayTokens },
    estimate: clientTokens + gatewayTokens - 350_000,
    unmatchedSamples: [
      { ts: Date.now() - 1_200_000, model: "step-5-preview", tokens: 42_100, credit: 1.24 },
      { ts: Date.now() - 900_000, model: "hy3", tokens: 28_600, credit: 0.84 },
      { ts: Date.now() - 600_000, model: "deepseek-v4.1-flash", tokens: 15_400, credit: 0.45 },
    ],
    window: { date: new Date().toISOString().slice(0, 10), logRows: 126 },
  };
}

// ---------------------------------------------------------------------------
// 客户端限流台账（演示数据，只读）
// ---------------------------------------------------------------------------

/**
 * 演示：客户端限流台账（账号 × 模型 × 恢复时刻）。
 *
 * 形状与 core `client_limits::ClientLimitEntry` **逐字段一致**。演示数据为**虚构**，
 * 覆盖三种状态与两条易错分支：
 * - `state: "active"`（`resetAt` 在未来 ⇒ 置顶高亮）；
 * - `state: "unknown"`（`resetAt` 为 `null`，且之后没再试过 ⇒ 「状态未知」，
 *   **不得**画成「已恢复」，也不得画成「仍受限」）；
 * - `state: "recovered"`（**实测**：该错误之后又有成功产出，故 `evidenceAt` 非空、
 *   且 `resetAt` 仍在未来 —— 上游文案里的恢复时刻是配额窗口，不是解锁时刻）；
 *   该条同时演示 `occurrences > 1`（同一次限流扇出到多个会话文件）；
 * - `account` / `model` 为 `null` 的条目表示 join 失败（未知兜底）。
 */
export function demoClientLimits(): ClientLimitsResponse {
  const now = Date.now();
  return {
    region: "cn",
    since: now - 7 * 24 * 60 * 60 * 1000,
    now,
    // `entries` 必须等于 `limits.length`（后端保证两者一致）；写错会让汇总条与列表自相矛盾。
    counts: { scanned: 7, entries: 3, active: 1, unknown: 1, skipped: 3 },
    limits: [
      {
        account: "demo-user-001",
        accountUid: "demo-user-001",
        model: "deepseek-v4.1-flash",
        code: 6004,
        codeText: null,
        status: 429,
        resetAt: now + 45 * 60 * 1000,
        occurredAt: now - 5 * 60 * 1000,
        evidenceAt: null,
        state: "active",
        occurrences: 2,
        message: "429 您的使用量已超出频率限制，将在 <时间> UTC+8 重置，您也可以切换其他模型继续使用。",
        sessionId: "demo-session-1",
        cwd: "/demo/projects/alpha",
        agent: "cli",
        region: "cn",
      },
      {
        account: null,
        accountUid: null,
        model: "hy4-preview-f",
        code: 6020,
        codeText: null,
        status: 429,
        resetAt: null,
        occurredAt: now - 40 * 60 * 1000,
        evidenceAt: null,
        state: "unknown",
        occurrences: 5,
        message: "429 queue.waiting.title",
        sessionId: "demo-session-2",
        cwd: null,
        agent: "Explore",
        region: "cn",
      },
      {
        account: "demo-user-002",
        accountUid: "demo-user-002",
        model: "deepseek-v4.1-flash",
        code: 6004,
        codeText: null,
        status: 429,
        resetAt: now + 9 * 60 * 60 * 1000,
        occurredAt: now - 90 * 60 * 1000,
        // 已恢复靠的是**实测**：该错误之后确实又产出了（配额窗口其实还没到点）。
        evidenceAt: now - 60 * 60 * 1000,
        state: "recovered",
        occurrences: 1,
        message: "429 usage exceeds frequency limit, your usage will reset at <时间> UTC+8.",
        sessionId: "demo-session-3",
        cwd: "/demo/projects/beta",
        agent: "cli",
        region: "cn",
      },
    ],
  };
}

/**
 * Skill 清单（演示数据，只读）—— 覆盖「启用 / 停用 / 状态不一致 / 无 frontmatter / 来源徽章」
 * 五种形态，便于截图一次看全列表的各个分支。
 *
 * 演示数据**虚构**：名称与描述都是通用示例，不照抄真实用户的 skill。
 */
/* 第四轮 B4：本域实现已下沉到 ./client-settings-store；此处 re-export 保持 ./shared 导入面不变。 */
