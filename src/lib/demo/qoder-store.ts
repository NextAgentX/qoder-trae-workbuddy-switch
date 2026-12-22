// 第四轮 B4 拆分：从 ./shared.ts 按域搬移（纯搬移，行为不变）。
// 导出名经 shared.ts re-export；域 barrel 与 screenshot-demo 导入路径不变。
import { atLocalTime, futureAt } from "./_core-time";
import { t } from "../i18n";
import type { QoderGatewayConfigRaw } from "../qoder-gateway";
import type { QoderGatewayQuotaView } from "../api";

export function demoQoderAccounts(scope: string): unknown {
  const global = scope.endsWith("global");
  const region = global ? "global" : "cn";
  const domain = global ? "qoder.com" : "qoder.com.cn";
  const account = (
    uid: string,
    name: string,
    remark: string,
    accessMasked: string,
    canRefresh: boolean,
  ): unknown => ({
    uid,
    name,
    nickname: null,
    domain,
    region,
    /* ★ 与后端常量逐字一致（`qoder::account::SOURCE_DESKTOP_APP = "desktop-app"`）——
       写 "desktop" 会让来源徽章查表落空、回落显示原始值（演示站与真机不同形）。 */
    source: "desktop-app",
    remark,
    expiresAt: futureAt(21, 0, 0),
    hasAccessToken: true,
    hasRefreshToken: canRefresh,
    hasPersonalToken: false,
    accessTokenMasked: accessMasked,
    credential: {
      access: "device_access",
      refresh: canRefresh ? "device_refresh" : null,
      pat: false,
      unrecognized: false,
    },
    credentialSummary: canRefresh
      ? t("shared.demo.qoder.cred.device")
      : t("shared.demo.qoder.cred.deviceOnly"),
    hasCredential: true,
    domainMismatch: false,
    /* ★ 2026-10-15 起 `account_view` 多一个 `group`（自定义分组，自由文本）——
       演示数据缺它会让「按分组分桶」在演示站里永远落空。 */
    group: null,
    addedAt: "2026-09-22T03:00:00Z",
    updatedAt: new Date(Date.now() - 5 * 60_000).toISOString(),
  });
  const accounts = global
    ? [account("qg1", t("shared.demo.qoder.name.intl"), t("shared.demo.qoder.remark.intl"), "dt-9a3f…2c", true)]
    : [
        account("q1", t("shared.demo.qoder.name.jackey"), t("shared.demo.qoder.remark.main"), "dt-a1b2…9f", true),
        account("q2", t("shared.demo.qoder.name.team"), t("shared.demo.qoder.remark.team"), "dt-c3d4…7e", false),
      ];
  return { region, domain, accounts, foreignDomainCount: 0 };
}

/**
 * Qoder 程序位状态（**只读**）。
 *
 * ⚠️ 演示场景与 `demoQoderLocalSources` **必须同源**：那边说「桌面版 ready、CLI missing」，
 * 这边就不能给 CLI 一个 `ready` —— 同一份事实显示成两种状态，用户会以为界面在随机跳。
 * `currentUid` 取演示账号里那个「主号」（cn = `q1` / global = `qg1`），这样卡片上的
 * 「当前登录」徽章与「切换到此账号」的可用性在演示站里也能看到真实形态。
 */
export function demoQoderPrograms(scope: string): unknown {
  const global = scope.endsWith("global");
  return {
    region: global ? "global" : "cn",
    programs: [
      {
        id: "desktop-app",
        label: t("qoder.page.accounts.program.desktop"),
        state: "ready",
        detail: null,
        /* 演示：桌面客户端「在跑」—— 界面上「切换」按钮应呈置灰并说明原因
           （客户端运行时写回会被它退出时的内存态覆盖）。 */
        running: true,
        currentUid: global ? "qg1" : "q1",
      },
      {
        id: "cli",
        label: t("qoder.page.accounts.program.cli"),
        state: "missing",
        detail: null,
        running: false,
        currentUid: null,
      },
    ],
  };
}

/**
 * Qoder 逐日用量（**只读**）。
 *
 * ★★ 单位是 **credits，不是 token** —— 演示数据也必须是 credits：Qoder CN 客户端按
 * credits 计费，客户端三处存储里的 token 计数**恒为 0**（见 `qoder::usage` 模块头）。
 * 演示站若把 credits 画成 token，等于把「图在撒谎」搬进演示环境。
 */
export function demoQoderUsage(scope: string): unknown {
  const global = scope.endsWith("global");
  const model = global ? "ultimate" : "dfmodel";
  const model2 = global ? "performance" : "gm51model";
  /* 固定偏移（不用随机）：演示截图要可复现，随机数会让同一份数据每次截图都不一样。 */
  const rows: Array<[number, number, number]> = [
    [6, 12.4, 9],
    [5, 0, 0],
    [4, 31.7, 22],
    [3, 8.2, 6],
    [2, 44.9, 31],
    [1, 17.3, 12],
    [0, 5.6, 4],
  ];
  const days = rows
    .filter(([, credits]) => credits > 0)
    .map(([offset, credits, requests]) => {
      const date = new Date();
      date.setDate(date.getDate() - offset);
      const key = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
      return {
        date: key,
        credits,
        requests,
        byModel: [
          { model, credits: Math.round(credits * 0.62 * 1000) / 1000 },
          { model: model2, credits: Math.round(credits * 0.38 * 1000) / 1000 },
        ],
      };
    })
    .reverse();
  const totalCredits = days.reduce((sum, day) => sum + day.credits, 0);
  const totalRequests = days.reduce((sum, day) => sum + day.requests, 0);
  /* 会话排行：与 `days` 同源（拆成 3 个会话，credits 加起来等于总量）——
     ⚠️ 演示数据也要守「分段和 = 总量」这条纪律，否则截图会自打嘴巴。
     `title` 是真实会出现在 Qoder jsonl 里那种「用户第一句话」。 */
  const sessions = days.length
    ? (() => {
        const titles = ["多账号轮询与冷却", "网关 429 定位", "签名链路排查"];
        const shares = [0.5, 0.3, 0.2];
        return titles.map((title, index) => {
          const credits = Math.round(totalCredits * shares[index] * 1000) / 1000;
          const requests = Math.max(1, Math.round(totalRequests * shares[index]));
          return {
            id: `demo-sess-${index + 1}`,
            title,
            credits,
            requests,
            models: index === 0 ? [model, model2] : [model],
            firstDate: days[0].date,
            lastDate: days[days.length - 1].date,
          };
        });
      })()
    : [];
  return {
    region: global ? "global" : "cn",
    unit: "credits",
    days,
    sessions,
    totals: {
      credits: Math.round(totalCredits * 1000) / 1000,
      requests: totalRequests,
      sessions: days.length,
      models: 2,
    },
    byModel: [
      { model, credits: Math.round(totalCredits * 0.62 * 1000) / 1000 },
      { model: model2, credits: Math.round(totalCredits * 0.38 * 1000) / 1000 },
    ],
    source: {
      kind: "client-sessions",
      paths: [],
      sessions: days.length,
      exists: true,
      tokenCountsAvailable: false,
      note: t("qoder.page.usage.sourceNote"),
    },
  };
}

/**
 * Qoder 本机来源探测（**只读**）。
 *
 * ⚠️ 演示场景**如实**取「有客户端、只有桌面版登录过」：桌面来源 `ready`（可导入）、
 * CLI `missing`（没装 / 没登录过）—— 四态是四种不同的引导动作，压成布尔会给错方向。
 * 路径按 Windows 形态写（演示环境即 Windows），与 `qoder::paths` 的派生一致。
 */
/** 演示用：Qoder 额度视图（issue #111 之后卡片指标行与浮层都需要它）。 */
export function demoQoderCredits(scope: string): unknown {
  const global = scope.endsWith("global");
  const rows = global
    ? [{ uid: "qg1", name: "Qoder Global", remaining: 300, used: 100, total: 400, plan: "Pro" }]
    : [
        { uid: "q1", name: "jackey", remaining: 890, used: 10, total: 900, plan: "Pro" },
        { uid: "q2", name: "team-qoder", remaining: 0, used: 100, total: 100, plan: null },
      ];
  const sum = rows.reduce(
    (acc, row) => ({ remaining: acc.remaining + row.remaining, total: acc.total + row.total }),
    { remaining: 0, total: 0 },
  );
  return {
    region: global ? "global" : "cn",
    summary: { okAccounts: rows.length, failedAccounts: 0, ...sum },
    accounts: rows.map((row) => ({
      uid: row.uid,
      name: row.name,
      ok: true,
      authRaw: null,
      refreshedAt: Date.now(),
      updatedAt: Date.now(),
      remaining: row.remaining,
      used: row.used,
      total: row.total,
      isExceeded: row.remaining <= 0,
      plan: row.plan,
    })),
  };
}

/**
 * 演示用：逐包明细。
 *
 * 刻意给四种形态：**正常 / 临期（5 天后）/ 已过期 / 零额度套餐条目** ——
 * 否则演示站只能看到一种颜色，等于没演示行内差异。
 */
export function demoQoderWebPacks(uid: string): unknown {
  const DAY = 24 * 3600 * 1000;
  const now = Date.now();
  const pack = (
    id: string,
    group: string,
    source: string,
    limit: number,
    used: number,
    expiresAtMs: number,
    extra: Record<string, unknown> = {},
  ) => ({
    id,
    group,
    source,
    status: expiresAtMs > 0 && expiresAtMs < now ? "EXPIRED" : "ACTIVE",
    limit,
    used,
    remaining: Math.max(0, limit - used),
    unit: "credits",
    usagePercentage: limit > 0 ? Math.round((used / limit) * 100) : 0,
    isActive: !(expiresAtMs > 0 && expiresAtMs < now),
    expiresAtMs: expiresAtMs > 0 ? expiresAtMs : undefined,
    ...extra,
  });

  const packs =
    uid === "q2"
      ? [pack("demo-p3", "resource_package_quota", "RESOURCE_PACKAGE_SOURCE_BONUS", 100, 100, now - DAY)]
      : [
          pack("demo-p0", "plan_quota", "PLAN", 0, 0, 0),
          pack("demo-p1", "resource_package_quota", "RESOURCE_PACKAGE_SOURCE_BONUS", 100, 0, now + 30 * DAY),
          pack("demo-p2", "resource_package_quota", "RESOURCE_PACKAGE_SOURCE_BONUS", 500, 110, now + 5 * DAY),
        ];

  const counted = packs.filter((p) => p.limit > 0);
  return {
    available: true,
    packs,
    summary: {
      count: counted.length,
      zeroCount: packs.length - counted.length,
      limit: counted.reduce((n, p) => n + p.limit, 0),
      used: counted.reduce((n, p) => n + p.used, 0),
      remaining: counted.reduce((n, p) => n + p.remaining, 0),
    },
    verifiedAtMs: now,
  };
}

export function demoQoderLocalSources(scope: string): unknown {
  const global = scope.endsWith("global");
  const region = global ? "global" : "cn";
  const domain = global ? "qoder.com" : "qoder.com.cn";
  return {
    region,
    domain,
    sources: [
      {
        kind: "desktop",
        label: "Qoder 桌面版",
        path: `%APPDATA%\\${global ? "com.qoder.app.stable" : "com.qodercn.app.stable"}\\auth.v1.dat`,
        state: "ready",
        detail: null,
      },
      {
        kind: "cli",
        label: "Qoder CLI",
        path: `~/${global ? ".qoder" : ".qoder-cn"}/.auth/user`,
        state: "missing",
        detail: null,
      },
    ],
  };
}

/**
 * Qoder 网关配置（**snake_case 原始形状**，与 HTTP 通道逐字同形 ⇒ 页面走同一套归一化）。
 *
 * ⚠️ `default_model` 演示**空串**（真机默认就是空，由清单第一条兜底）—— 演示站若填一个
 * 编出来的模型名，会掩盖「不清空就不写默认模型」的真实行为。
 * `preferred_uid` 指向下方账号池里那个可用的主账号（uid 必须对得上，否则选择器会显示
 * 「已指定的账号（当前不在池中）」，看起来像 bug）。
 */
export function demoQoderGatewayConfig(): QoderGatewayConfigRaw {
  return {
    enabled: true,
    bind_addr: "127.0.0.1",
    port: 57895,
    allow_non_loopback: false,
    log_keep: 200,
    log_bodies: false,
    max_body_mb: 0,
    default_model: "",
    max_rotate: 3,
    preferred_uid: "q1",
    sticky_ttl_ms: 30 * 60 * 1000,
    // 护栏演示：开着「当日 token」这一条（截图里要能看到「已拦」与用量列，
    // 全关的话面板只会显示「未启用」，等于没演示）。
    reserve_credits: 200,
    daily_token_limit: 500_000,
    daily_credit_limit: 50,
    model_daily_token_limit: 0,
    // ★ issue #129：与真实默认一致（关）。
    auto_failover: false,
  };
}

/**
 * 限额护栏视图（演示）：一条已拦、一条正常、一条停放。
 *
 * 三个账号故意各占一种状态 —— 截图能同时看到「可用 / 触到日限 / 余额耗尽停放」，
 * 也顺带证明表里没有「恒 0」的假指标（token 是实打实记出来的数）。
 */
export function demoQoderGatewayQuota(): QoderGatewayQuotaView {
  const date = new Date().toISOString().slice(0, 10);
  return {
    date,
    limits: {
      reserveCredits: 200,
      dailyTokenLimit: 500_000,
      dailyCreditLimit: 50,
      modelDailyTokenLimit: 0,
      enabled: true,
    },
    accounts: [
      {
        uid: "q1",
        name: "演示账号 · 主",
        tokens: 128_430,
        credits: 18.42,
        perModel: [
          { model: "qmodel_38max", tokens: 96_120 },
          { model: "glm-5.1", tokens: 32_310 },
        ],
        blocked: null,
        blockedReason: null,
        parkedUntil: null,
        parkedReason: null,
        creditsRemaining: 4_820,
        creditsAt: Date.now(),
      },
      {
        uid: "q2",
        name: "演示账号 · 备用",
        tokens: 500_000,
        credits: 62.5,
        perModel: [{ model: "qmodel_38max", tokens: 500_000 }],
        blocked: "daily_tokens",
        blockedReason: "已达当日 token 上限（500000 / 500000）",
        parkedUntil: null,
        parkedReason: null,
        creditsRemaining: 1_950,
        creditsAt: Date.now(),
      },
      {
        uid: "q3",
        name: "演示账号 · 待重置",
        tokens: 42_800,
        credits: 7.15,
        perModel: [{ model: "qmodel_38max", tokens: 42_800 }],
        blocked: "parked",
        blockedReason: "余额耗尽停放中（明天 10:00 后自动恢复）",
        parkedUntil: Date.now() + 12 * 3600 * 1000,
        parkedReason: "HTTP 402：余额不足",
        creditsRemaining: 0,
        creditsAt: Date.now(),
      },
    ],
  };
}

/**
 * Qoder 网关状态（**snake_case**；一个监听、两个区域 —— 池按 `scope` 分家）。
 *
 * ★ 三处数字**必须自洽**（本仓红线：同一个量在各处显示成不同的数就是图在撒谎）：
 * - `pool` 的三格 = `accounts` 里逐条状态数出来的（available + cooling + disabled = total）；
 * - `pool.modelCooling` = 带模型级冷却的条目数（与账号级 `cooling` 正交）；
 * - `api_key_prefix` = 下方 Key 列表里该区域那把**未吊销**的 Key 的前缀。
 */
export function demoQoderGatewayStatus(scope: string): unknown {
  const global = scope.endsWith("global");
  const coolingUntil = Math.floor(Date.now() / 1000) + 5400;
  const accounts = global
    ? [
        {
          uid: "qg1",
          name: t("shared.demo.qoder.name.intl"),
          status: "available",
          credits: null,
          cooling: false,
          cooldownUntil: null,
          cooldownReason: null,
          disabled: false,
        },
      ]
    : [
        {
          uid: "q1",
          name: t("shared.demo.qoder.name.jackey"),
          status: "available",
          credits: null,
          cooling: false,
          cooldownUntil: null,
          cooldownReason: null,
          disabled: false,
        },
        {
          uid: "q2",
          name: t("shared.demo.qoder.name.team"),
          status: "disabled",
          credits: null,
          cooling: false,
          cooldownUntil: null,
          // 需人工干预（刷新令牌）—— 与「临时冷却」是两个状态，卡片据此给「恢复」出口。
          cooldownReason: t("shared.demo.qoder.gateway.reasonSessionDead"),
          disabled: true,
        },
        {
          uid: "q3",
          name: t("shared.demo.qoder.name.trial"),
          status: "cooling",
          credits: null,
          cooling: true,
          cooldownUntil: coolingUntil,
          cooldownReason: t("shared.demo.qoder.gateway.reasonCooling"),
          disabled: false,
        },
      ];
  const available = accounts.filter((item) => item.status === "available").length;
  const cooling = accounts.filter((item) => item.status === "cooling").length;
  const disabled = accounts.filter((item) => item.status === "disabled").length;
  return {
    enabled: true,
    running: true,
    addr: "127.0.0.1:57895",
    base_url: "http://127.0.0.1:57895",
    bind_addr: "127.0.0.1",
    port: 57895,
    allow_non_loopback: false,
    version: "2026.9.17",
    total_requests: global ? 43 : 268,
    last_error: null,
    api_key_prefix: global ? "sk-qoder-3f61" : "sk-qoder-5b2e",
    pool: {
      total: accounts.length,
      available,
      cooling,
      disabled,
      expired: 0,
      zero_credits: 0,
      total_credits: 0,
      // 演示：国内版有一个账号「对某个模型冷着、对其它模型仍可用」（Qoder 的 429 是按模型报的）。
      model_cooling: global ? 0 : 1,
    },
    accounts,
    diagnose: global
      ? [`${t("shared.demo.qoder.name.intl")}(qg1:可用)`]
      : [
          `${t("shared.demo.qoder.name.jackey")}(q1:可用（模型冷却：MiniMax-M3）)`,
          `${t("shared.demo.qoder.name.team")}(q2:${t("shared.demo.qoder.gateway.reasonSessionDead")})`,
          `${t("shared.demo.qoder.name.trial")}(q3:${t("shared.demo.qoder.gateway.reasonCooling")})`,
        ],
    upstream: global
      ? "https://api1.qoder.com / https://api2.qoder.com / https://api3.qoder.com"
      : "https://api1.qoder.com.cn / https://api2.qoder.com.cn",
  };
}

/**
 * Qoder 对外模型清单（**未过滤** + 逐条 `disabled`；与真机同形）。
 *
 * ★ 与真机同一条纪律：管理面给**全量**清单（禁用的也在），才能让「已禁用」的行可见；
 * 「网关真正暴露的条数」= 全量 − 已禁用（前端按同一份偏好现算，与出口 ① 同源）。
 *
 * 两个区域**刻意不同**（国内 4 条、国际 2 条，且有 `Ultimate` 这样的区域独占模型），
 * 并**演示来源三级**：国内 = `live`；国际 = `cached` + 原因（「本次探测超时，用上次成功的结果」）
 * —— 「非实时必须带原因」是本仓的来源契约，演示站也必须遵守。
 */
export function demoQoderGatewayModels(scope: string): unknown {
  const global = scope.endsWith("global");
  /* `extra` 承载官方的计费与能力事实（价格倍率 / 免费 / 错峰徽标 / 思考档位），
     与真机管理面同形；演示里不填 = 该字段官方没给（渲染「—」）。 */
  const model = (
    name: string,
    displayName: string,
    reasoning: boolean,
    disabled = false,
    extra: Record<string, unknown> = {},
  ) => ({
    id: name,
    object: "model",
    owned_by: "qoder",
    display_name: displayName,
    is_reasoning: reasoning,
    max_input_tokens: 180_000,
    disabled,
    ...extra,
  });
  return global
    ? {
        object: "list",
        region: "global",
        source: "cached",
        fetchedAt: Date.now() - 15 * 60 * 60 * 1000,
        note: t("shared.demo.qoder.gateway.catalogCached"),
        data: [
          model("Ultimate", "Ultimate", true, false, { price_factor: 1, is_free: false }),
          model("Qwen3.8-Max", "Qwen3.8-Max", true, false, {
            price_factor: 0.5,
            thinking_efforts: ["low", "medium", "xhigh"],
          }),
        ],
      }
    : {
        object: "list",
        region: "cn",
        source: "live",
        fetchedAt: Date.now() - 8 * 60 * 1000,
        note: null,
        data: [
          model("Qwen3.8-Max", "Qwen3.8-Max", true, false, {
            price_factor: 0.5,
            is_free: true,
            thinking_efforts: ["low", "medium", "xhigh"],
          }),
          model("GLM-5.1", "GLM-5.1", true, false, {
            price_factor: 0.5,
            promotion: {
              badge: { zh: "错峰4折", en: "Off-peak 60% off" },
              window_start: "22:00",
              window_end: "08:00",
            },
            thinking_efforts: ["low", "medium"],
          }),
          // 已禁用：**仍留在清单里**（标灰 + 「启用」出口），与真机同形。
          model("Kimi-K3", "Kimi-K3", false, true, { price_factor: 0.1 }),
          model("MiniMax-M3", "MiniMax-M3", false, false, { is_free: true }),
        ],
      };
}

/**
 * Qoder 多 Key（脱敏；**不下发 hash**）。前两把带 `plaintext`（演示「保存到本软件」之后
 * 的形态，列表里点眼睛可看），第三把刻意保持旧形态（无明文 ⇒ 不出眼睛）。
 *
 * 每个区域各一组，且**都带一条已吊销的**（与 WB / Trae 演示数据同形）：已吊销行必须
 * 同时给出「恢复 + 删除」两个出口，这条产品纪律要在演示里就能看见。
 */
export function demoQoderApiKeys(): { keys: unknown[] } {
  return {
    keys: [
      {
        id: "demo-qoder-key-1",
        name: t("shared.demo.qoder.key.defaultCn"),
        region: "cn",
        prefix: "sk-qoder-5b2e",
        suffix: "c14f",
        plaintext: "sk-qoder-5b2e0f7c9a1d4b6e8f2a3c5d7e9b1c14f",
        createdAt: atLocalTime(23, 10, 12),
        revokedAt: null,
        revoked: false,
        lastUsedAt: atLocalTime(0, 17, 5),
      },
      {
        id: "demo-qoder-key-2",
        name: t("shared.demo.qoder.key.cliCn"),
        region: "cn",
        prefix: "sk-qoder-9a07",
        suffix: "4e83",
        plaintext: "sk-qoder-9a07123456789abcdef0123456789a4e83",
        createdAt: atLocalTime(13, 15, 40),
        revokedAt: atLocalTime(1, 9, 20),
        revoked: true,
        lastUsedAt: atLocalTime(0, 15, 2),
      },
      {
        id: "demo-qoder-key-3",
        name: t("shared.demo.qoder.key.global"),
        region: "global",
        prefix: "sk-qoder-3f61",
        suffix: "b7d2",
        createdAt: atLocalTime(15, 8, 0),
        revokedAt: null,
        revoked: false,
        lastUsedAt: atLocalTime(1, 22, 10),
      },
    ],
  };
}

/** Qoder 请求日志（元数据；条目带 `region` —— 一本日志记两个区域的请求）。
 *
 * `credits` 是**复数**：Rust 侧 `qoder/mod.rs` 的 `record_request` 写的就是这个键，
 * 与 WB 的单数 `credit` 不同名（前端由 `QoderGatewayLogEntry` 区分，别在这里"统一"）。
 * `0` 来自 `usage_credits` 的兜底（usage 没有可用 credits 就返回 0.0），**与 status 无关**：
 * 成功行也可能写 0，故夹具特意放一条「200 且 0」，与 WB 侧同一口径。
 *
 * ⚠️ 这里**不声称** token 与 credits 有可换算关系：本机没有任何 Qoder 历史日志可对照，
 * Qoder 的计价是上游按 credits 结算（可能含按次/模型倍率），不像 WB 那样近似线性于 token。
 * 取值只求与 WB 同数量级、看着不荒谬，别拿它当换算样例。 */
export function demoQoderGatewayLogs(): unknown {
  const now = Math.floor(Date.now() / 1000);
  const logs = [
    { ts: (now - 70) * 1000, endpoint: "/v1/chat/completions", method: "POST", region: "cn", account: "q1", model: "Qwen3.8-Max", status: 200, latencyMs: 764, promptTokens: 1420, completionTokens: 386, credits: 0.05, stream: true, error: null },
    { ts: (now - 620) * 1000, endpoint: "/v1/messages", method: "POST", region: "cn", account: "q1", model: "GLM-5.1", status: 200, latencyMs: 588, promptTokens: 986, completionTokens: 254, credits: 0.04, stream: false, error: null },
    { ts: (now - 1800) * 1000, endpoint: "/v1/chat/completions", method: "POST", region: "cn", account: "q3", model: "MiniMax-M3", status: 429, latencyMs: 96, promptTokens: 0, completionTokens: 0, credits: 0, stream: true, error: t("shared.demo.qoder.gateway.modelRateLimited") },
    { ts: (now - 2600) * 1000, endpoint: "/v1/messages", method: "POST", region: "cn", account: "q1", model: "GLM-5.1", status: 200, latencyMs: 612, promptTokens: 1208, completionTokens: 288, credits: 0, stream: false, error: null },
    { ts: (now - 4200) * 1000, endpoint: "/v1/chat/completions", method: "POST", region: "global", account: "qg1", model: "Ultimate", status: 200, latencyMs: 918, promptTokens: 1104, completionTokens: 312, credits: 0.11, stream: true, error: null },
  ];
  return { logs };
}

