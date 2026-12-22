// 第四轮 B4 拆分：从 ./shared.ts 按域搬移（纯搬移，行为不变）。
// 导出名经 shared.ts re-export；域 barrel 与 screenshot-demo 导入路径不变。
import type { AccountTokenTodayResponse, CacheScanReport, RuntimeLogLevel, RuntimeLogsResponse } from "..//types";
import type { TraeAccount, TraeApiKeyRecord, TraeCapabilities, TraeCheckinStatus, TraeClientModel, TraeClientModelList, TraeCreditsOverview, TraeEnvStatus, TraeVariantsStatus, TraeGatewayConfigRaw, TraeGatewayLogEntry, TraeLogsResponse, TraeProfilesOverview, TraeSettings, TraeTokenStatistics, TraeVariantId } from "..//trae-types";
import type { CheckinStatusEntry, QoderCheckinLogView } from "..//api";
import { t } from "..//i18n";
import type { TranslationKey } from "@/locales/zh";
import { atLocalTime, futureAt, localDate } from "./_core-time";

export function traeDemoAccounts(): TraeAccount[] {
  /**
   * ★ 2026-10-12：与原型 `SCOPES["trae-cn"].accounts`（`buddy-switch-prototype.html:1292-1317`）
   * **逐账号对应** —— 名字 / 积分 / 临期 / 签到 / 最后使用全部照抄，
   * 演示站因此可以与原型**逐卡对照**（用户要求的 1:1 核验）。
   *
   * 每个账号拆**两个积分包**（月度包 + 临期包）是为了让「剩余 880」与「临期 140」同时成立：
   * 单包做不到「总量 1,500 里只有一部分快到期」。
   */
  return [
    // jackey：880/1,500，其中 140 五天后到期；work + code 两个程序位都绑
    {
      userId: "7481920", name: t("shared.demo.trae.name.jackey"), groupId: "g1", jwt: "", jwtExpHours: 320.5,
      jwtExpTimestamp: atLocalTime(0, 9, 12), jwtStatus: "ok", checkedToday: true,
      credits: 880, remainingCredits: 880, creditsExpireAt: Math.floor(futureAt(5, 0, 0) / 1000),
      creditPackages: [
        { packageCode: "pkg_work_month", packageName: t("shared.demo.trae.pack.month"), total: 1360, remaining: 740, used: 620, expireAt: Math.floor(futureAt(30, 0, 0) / 1000), expired: false, expiringSoon: false },
        { packageCode: "pkg_work_bonus", packageName: t("shared.demo.trae.pack.checkinBonus"), total: 140, remaining: 140, used: 0, expireAt: Math.floor(futureAt(5, 0, 0) / 1000), expired: false, expiringSoon: true },
      ],
      deviceIdMasked: "a1b2…9f", cooldownType: null, cooldownUntil: null, cooldownReason: null, cooldownSince: null,
      hasRefreshToken: true, deviceBound: true, jwtAutoRefresh: true,
      addedAt: "2026-09-10T02:11:00Z", updatedAt: new Date(Date.now() - 30 * 1000).toISOString(),
      remark: t("shared.demo.trae.remark.jackey"),
    },
    // code-lab：1,320/1,500，33 天后到期；只绑 code
    {
      userId: "7481999", name: t("shared.demo.trae.name.codeLab"), groupId: "g1", jwt: "", jwtExpHours: 210.4,
      jwtExpTimestamp: atLocalTime(0, 15, 20), jwtStatus: "ok", checkedToday: true,
      credits: 1320, remainingCredits: 1320, creditsExpireAt: Math.floor(futureAt(33, 0, 0) / 1000),
      creditPackages: [
        { packageCode: "pkg_cn_plan", packageName: t("shared.demo.trae.pack.cnPlan"), total: 1500, remaining: 1320, used: 180, expireAt: Math.floor(futureAt(33, 0, 0) / 1000), expired: false, expiringSoon: false },
      ],
      deviceIdMasked: "c3d4…7e", cooldownType: null, cooldownUntil: null, cooldownReason: null, cooldownSince: null,
      hasRefreshToken: true, deviceBound: true, jwtAutoRefresh: true,
      addedAt: "2026-09-12T08:00:00Z", updatedAt: new Date(Date.now() - 20 * 60_000).toISOString(),
      remark: null,
    },
    // solo-test：90/500，全部一天后到期；**今日未签到**
    {
      userId: "7482044", name: t("shared.demo.trae.name.soloTest"), groupId: "g2", jwt: "", jwtExpHours: 96.8,
      jwtExpTimestamp: atLocalTime(1, 5, 30), jwtStatus: "ok", checkedToday: false,
      credits: 90, remainingCredits: 90, creditsExpireAt: Math.floor(futureAt(1, 0, 0) / 1000),
      creditPackages: [
        { packageCode: "pkg_trial", packageName: t("shared.demo.trae.pack.trial"), total: 500, remaining: 90, used: 410, expireAt: Math.floor(futureAt(1, 0, 0) / 1000), expired: false, expiringSoon: true },
      ],
      deviceIdMasked: "e5f6…1a", cooldownType: null, cooldownUntil: null, cooldownReason: null, cooldownSince: null,
      hasRefreshToken: true, deviceBound: true, jwtAutoRefresh: true,
      addedAt: "2026-09-14T09:30:00Z", updatedAt: new Date(Date.now() - 2 * 86_400_000).toISOString(),
      remark: null,
    },
    // idle-01：480/500，15 天后到期；今日用量 0
    {
      userId: "7482101", name: t("shared.demo.trae.name.idle"), groupId: "g3", jwt: "", jwtExpHours: 640.2,
      jwtExpTimestamp: atLocalTime(3, 11, 0), jwtStatus: "ok", checkedToday: true,
      credits: 480, remainingCredits: 480, creditsExpireAt: Math.floor(futureAt(15, 0, 0) / 1000),
      creditPackages: [
        { packageCode: "pkg_cn_plan", packageName: t("shared.demo.trae.pack.cnPlan"), total: 500, remaining: 480, used: 20, expireAt: Math.floor(futureAt(15, 0, 0) / 1000), expired: false, expiringSoon: false },
      ],
      deviceIdMasked: "1122…3b", cooldownType: null, cooldownUntil: null, cooldownReason: null, cooldownSince: null,
      hasRefreshToken: true, deviceBound: true, jwtAutoRefresh: true,
      addedAt: "2026-09-18T03:20:00Z", updatedAt: new Date(Date.now() - 11 * 86_400_000).toISOString(),
      remark: null,
    },
    // snap-acc：700/1,500，25 天后到期
    {
      userId: "7482102", name: t("shared.demo.trae.name.snap"), groupId: "g3", jwt: "", jwtExpHours: 512.0,
      jwtExpTimestamp: atLocalTime(2, 14, 5), jwtStatus: "ok", checkedToday: true,
      credits: 700, remainingCredits: 700, creditsExpireAt: Math.floor(futureAt(25, 0, 0) / 1000),
      creditPackages: [
        { packageCode: "pkg_work_month", packageName: t("shared.demo.trae.pack.month"), total: 1500, remaining: 700, used: 800, expireAt: Math.floor(futureAt(25, 0, 0) / 1000), expired: false, expiringSoon: false },
      ],
      deviceIdMasked: "7788…4c", cooldownType: null, cooldownUntil: null, cooldownReason: null, cooldownSince: null,
      hasRefreshToken: true, deviceBound: true, jwtAutoRefresh: true,
      addedAt: "2026-09-20T06:45:00Z", updatedAt: new Date(Date.now() - 5 * 86_400_000).toISOString(),
      remark: null,
    },
  ];
}

/** 签到结果（演示）。`message` 是给人看的，`errorType` / `action` 是协议值。 */
export function traeDemoCheckinResults() {
  return [
    { name: t("shared.demo.trae.name.jackey"), userId: "7481920", ok: true, code: 200, message: t("shared.demo.trae.checkin.ok"), action: "claim", credits: 120, delta: 20, errorType: null, cooldownUntil: null },
    { name: t("shared.demo.trae.name.codeLab"), userId: "7481999", ok: true, code: 200, message: t("shared.demo.trae.checkin.already"), action: "skip_already", credits: 64.5, delta: 0, errorType: null, cooldownUntil: null },
    { name: t("shared.demo.trae.name.soloTest"), userId: "7482044", ok: false, code: 401, message: t("shared.demo.trae.checkin.sessionDead"), action: "claim", credits: null, delta: 0, errorType: "SessionDead", cooldownUntil: 9_999_999_999 },
  ];
}

/**
 * 演示数据：「清除缓存」的扫描结果。
 *
 * 数值取**真实量级**（会话复制备份是大头，与线上 18GB 的成因同构）——
 * 演示站要能显示「哪一类最占地方」，全 0 会让勾选与预估失去演示意义。
 */
export function demoCacheScan(): CacheScanReport {
  return {
    storePath: "C:\\Users\\demo\\.buddy-switch",
    totalBytes: 1823221145,
    categories: [
      { id: "session_backups", bytes: 1760937431, entries: 3042 },
      { id: "snapshots", bytes: 3984588, entries: 47 },
      { id: "caches", bytes: 87031807, entries: 12 },
      { id: "logs", bytes: 262019, entries: 9 },
    ],
  };
}

export function demoTraeEnv(): TraeEnvStatus {
  return {
    installed: true, running: true, version: "1.107.1",
    // 演示数据刻意用「装在非系统盘」的真实形态：这正是自动探测要覆盖的场景，
    // 也让「同机多产品线」的能力在截图里可见。平台是 win32，路径就用 Windows 形态。
    path: "D:\\Programs\\TRAE SOLO CN\\TRAE SOLO CN.exe",
    dataDir: "C:\\Users\\demo\\AppData\\Roaming\\TRAE SOLO CN",
    dataDirExists: true, platform: "win32", configuredPath: null,
    // `configuredPath` 为空 ⇒ 本字段恒 `false`（后端同款语义）：演示站上
    // 设置页的「路径已失效」提示因此不出现，符合「没填就没有失效」。
    configuredPathExists: false,
    // ★ 按区域分家的完整视图（issue #20）：键必须两个区域都在，否则设置页在
    // 缺键的区域上会读到 `undefined` —— 演示站能跑、真实站要等归一化才生效，
    // 这类差异只会在真机暴露。
    configuredPaths: { cn: null, global: null },
    configuredPathsExist: { cn: false, global: false },
    // 变体字段必须与真实 HTTP 响应同形状：fixture 少一个键，演示站就看不到
    // 产品线标签，而这个差异只会在真机暴露。
    variant: "trae_merged", variantLabel: t("trae.program.traeCn"),
  };
}

/**
 * 演示数据：**两条** Trae 产品线并排。
 *
 * 刻意让两条线的状态不同（一条运行中、一条未运行），这样截图/演示站上
 * 「并排两个图标各自独立」这件事才看得出来 —— 两条都同状态的话，
 * 分不清是「两条独立探测」还是「同一条画了两遍」。
 */
/**
 * 演示用的**区域 + 程序位**状态。
 *
 * 形状自 2026-09-21 起改为「按区域列条目、条目内含程序位」：区域才是账号体系的分界，
 * 程序位只决定客户端。演示数据刻意让两个区域状态不同（国内装齐两条程序、
 * 国际只装了 TraeWork），这样截图/演示站上能看出**区域与程序是两层**，
 * 而不是「同一条线画了两遍」。
 */
export function demoTraeVariants(): TraeVariantsStatus {
  /** 程序位展示名走词表（`shared.demo.trae.program.*`）；`variant` 是回传后端的标识，保持英文。 */
  const program = (
    labelKey: TranslationKey,
    nameAliasKey: TranslationKey,
    variant: "trae_merged" | "global_trae_merged",
    installed: boolean,
    running: boolean,
    path: string,
    dataDir: string,
  ) => ({
    // ★ issue #28 收敛：程序位标识恒为 `trae`（合并版），区域差异由 `variant` 承载。
    program: "trae" as const,
    label: t(labelKey),
    nameAlias: t(nameAliasKey),
    variant,
    installed,
    running,
    version: installed ? "1.107.1" : null,
    path: installed ? path : null,
    dataDir: installed ? dataDir : null,
    dataDirExists: installed,
    // 登录态文件是否存在（issue #136）：演示数据里「装了」就等于「写得出 storage.json」。
    storageJsonExists: installed,
    // 演示数据里两个目录取同一个值（真实机器上它们可能分叉，见
    // `TraeProgramStatus.writeDataDir` 的说明）—— 截图场景不需要复现那个分叉。
    writeDataDir: installed ? dataDir : null,
    writeDataDirExists: installed,
  });

  return {
    platform: "win32",
    variants: [
      {
        variant: "cn",
        variantLabel: t("trae.region.cn"),
        consoleBase: "https://www.trae.cn",
        installed: true,
        running: true,
        version: "1.107.1",
        path: "D:\\Programs\\Trae CN\\Trae CN.exe",
        dataDir: "C:\\Users\\demo\\AppData\\Roaming\\Trae CN",
        dataDirExists: true,
        // 登录态文件是否存在（issue #136）：演示里国内区已登录 ⇒ 文件存在。
        storageJsonExists: true,
        writeDataDir: "C:\\Users\\demo\\AppData\\Roaming\\Trae CN",
        writeDataDirExists: true,
        programs: [
          // ★ issue #28 收敛：每区域**只有一个**程序位（官方合并后的单一客户端）。
          //   演示数据让国内区「已安装 + 运行中」、国际区「未安装」，
          //   这样截图里能看出**两个区域各自的客户端状态**是独立探测的。
          program(
            "shared.demo.trae.program.trae",
            "shared.demo.trae.program.trae",
            "trae_merged",
            true,
            true,
            "D:\\Programs\\Trae CN\\Trae CN.exe",
            "C:\\Users\\demo\\AppData\\Roaming\\Trae CN",
          ),
        ],
      },
      {
        variant: "global",
        variantLabel: t("trae.region.global"),
        consoleBase: "https://www.trae.ai",
        installed: false,
        running: false,
        version: null,
        path: null,
        dataDir: null,
        dataDirExists: false,
        storageJsonExists: false,
        writeDataDir: null,
        writeDataDirExists: false,
        programs: [
          // 国际区的同一个客户端：演示数据里**未安装**（与国内区形成对比），
          // 便于截图展示「某区域没装客户端」时按钮的禁用态与文案。
          program(
            "shared.demo.trae.program.traeGlobalLabel",
            "shared.demo.trae.program.traeGlobalLabel",
            "global_trae_merged",
            false,
            false,
            "",
            "",
          ),
        ],
      },
    ],
  };
}

/**
 * 「平台做不到的维度」（置灰卡）的**键名表**。
 *
 * 形状与 Rust `handlers::unsupported_note` 逐字一致：`supportedOn` 里的
 * `"WorkBuddy"` / `"—"` 是**产品标识与占位符**（不是文案），故保持原样；
 * 只有 `label` / `reason` 是给人看的，走词表。
 *
 * ⚠️ 用 `as const` 让 `label`/`reason` 保留字面量类型 —— `TranslationKey` 才能校验。
 */
export const CAPABILITY_STUBS = {
  capabilities: [
    { capability: "auto_travel", label: "shared.demo.cap.travel", supportedOn: "WorkBuddy", reason: "shared.demo.cap.travelReason" },
    { capability: "codebuddy_cli", label: "shared.demo.cap.cli", supportedOn: "WorkBuddy", reason: "shared.demo.cap.cliReason" },
    { capability: "account_data_migration", label: "shared.demo.cap.migration", supportedOn: "WorkBuddy", reason: "shared.demo.cap.migrationReason" },
    { capability: "session_tree", label: "shared.demo.cap.sessionTree", supportedOn: "WorkBuddy", reason: "shared.demo.cap.sessionTreeReason" },
  ],
  credits: [
    { capability: "official_credit_by_model", label: "shared.demo.cap.officialByModel", supportedOn: "—", reason: "shared.demo.cap.officialByModelReason" },
  ],
  tokenStats: [
    { capability: "cache_metrics", label: "shared.demo.cap.cacheMetrics", supportedOn: "—", reason: "shared.demo.cap.cacheMetricsReason" },
    { capability: "project_dimension", label: "shared.demo.cap.projectDimension", supportedOn: "—", reason: "shared.demo.cap.projectDimensionReason" },
    { capability: "session_cost", label: "shared.demo.cap.sessionCost", supportedOn: "—", reason: "shared.demo.cap.sessionCostReason" },
  ],
} as const;

/** 把键名表化成实际文案。**每次读取都重算** —— 语言切换后才不会停在旧语言。 */
export function localizedStubs(stubs: readonly { capability: string; label: TranslationKey; supportedOn: string; reason: TranslationKey }[]) {
  return stubs.map((stub) => ({ ...stub, label: t(stub.label), reason: t(stub.reason) }));
}

export function demoTraeCapabilities(): TraeCapabilities {
  return {
    platform: "win32", processControl: true, clientDetection: true,
    userDataDir: "C:\\Users\\demo\\AppData\\Roaming\\TRAE SOLO CN",
    machineGuidReset: true, scheduledTask: true,
    // 产品级不支持项（WorkBuddy 有、Trae 无），形状与 `platform::Unsupported` 逐字一致。
    unsupported: localizedStubs(CAPABILITY_STUBS.capabilities),
  };
}

export function demoTraeAccounts(): unknown {
  const list = traeDemoAccounts();
  return {
    accounts: list,
    /* 分组照原型（常用 / 测试 / 闲置）；count 与上面 5 个账号的 groupId 一致。 */
    groups: [
      { id: "g1", name: t("shared.demo.trae.group.common"), color: "#888", order: 0, count: 2 },
      { id: "g2", name: t("shared.demo.trae.group.test"), color: "#888", order: 1, count: 1 },
      { id: "g3", name: t("shared.demo.trae.group.idle"), color: "#888", order: 2, count: 2 },
    ],
    total: list.length, cooling: 0, ungrouped: 0,
  };
}

/**
 * Qoder 演示账号（**只读**）—— 形状与真机 `qoder::account::accounts_view_for` 同构
 * （字段名 / 掩码 / 凭据形态逐字段对齐）。⚠️ 令牌**只给掩码**：演示数据也**不出现**明文。
 *
 * 账号与原型 `SCOPES["qoder-cn"|"qoder-global"].accounts` 的前两条对应，
 * 演示站因此可以与原型逐卡对照。
 */
/* 第四轮 B4：本域实现已下沉到 ./qoder-store；此处 re-export 保持 ./shared 导入面不变。 */
/* 第五轮 B4：qoder 主域 re-export 保留在 shared.ts（./demo/qoder barrel 经 shared 转发）；本文件仅 Trae/外部客户端实现。 */
export function demoTraeCheckinStatus(): TraeCheckinStatus {
  return {
    summary: {
      time: `${localDate(0)}T01:00:00+08:00`,
      results: traeDemoCheckinResults(),
      totalOk: 1, already: 1, failed: 1,
      warnings: [t("shared.demo.trae.warn.altBSessionDead")],
    },
    summaryIsToday: true,
    cooldowns: [
      { userId: "7481999", type: "SoftRate", until: Math.floor(Date.now() / 1000) + 5400, reason: t("shared.demo.trae.cooldown.reasonRateLimited"), permanent: false },
      { userId: "7482044", type: "SessionDead", until: 9_999_999_999, reason: t("shared.demo.trae.cooldown.reasonSessionDead"), permanent: true },
    ],
    cooldownCount: 2,
    logFile: "/demo/buddy-switch/trae/logs/checkin.log",
  };
}

/**
 * 演示夹具里 `accountIds` 的解析：**与线上同一形状**（逗号分隔串）。
 *
 * 演示若自己改成数组，就会掩盖「两端参数形状分叉」这类缺陷 —— 夹具必须与契约同形。
 */
export function demoAccountIds(args: unknown): string[] {
  const raw = (args as { accountIds?: unknown } | undefined)?.accountIds;
  return typeof raw === "string"
    ? raw.split(",").map((item) => item.trim()).filter((item) => item.length > 0)
    : [];
}

/**
 * 演示：Trae 逐账号「今日 Token」（`get_trae_account_token_today`；issue #47）。
 *
 * 刻意保留三条边界：① `clientSource: "unavailable"`（客户端一档不可得，**不是 0**）；
 * ② 某个账号**缺席**（`7482044`）⇒ 抽屉显示「—」；③ 有量的账号给干净数值。
 */
export function demoTraeAccountTokenToday(): AccountTokenTodayResponse {
  return {
    date: localDate(0),
    accounts: [
      { uid: "7481920", clientIn: 0, clientOut: 0, gatewayIn: 28000, gatewayOut: 9000 },
      { uid: "7481999", clientIn: 0, clientOut: 0, gatewayIn: 6000, gatewayOut: 2000 },
      // `7482044` 故意缺席：今日无记录 ⇒「—」（缺席 ≠ 0 的活样本）。
    ],
    unknownClient: { in: 0, out: 0 },
    gatewayTruncated: false,
    clientSource: "unavailable",
  };
}

/** 演示：Trae 逐账号签到状态（`get_trae_checkin_status_map`；issue #47）。 */
export function demoTraeCheckinStatusMap(ids: string[]): Record<string, CheckinStatusEntry> {
  const map: Record<string, CheckinStatusEntry> = {};
  for (const uid of ids) {
    // 缺席 ⇒「—」；读失败 ⇒「读不到」（与「未签到」区分开）。
    if (uid === "7482044") continue;
    if (uid === "7481999") {
      map[uid] = { ok: false, todayCheckedIn: false, error: "HTTP 503（演示：上游读不到）" };
      continue;
    }
    map[uid] = { ok: true, todayCheckedIn: true, dailyCredit: 150, source: "upstream" };
  }
  return map;
}

/** 演示：Qoder 逐账号签到状态（`qoder_checkin_status_map`；issue #47）。 */
export function demoQoderCheckinLogs(): QoderCheckinLogView {
  // 一轮「09:00 只重复签了昨天的实例、已排 10:05 补跑」的现实形态：截图里既能看到
  // 结果，也能看到「为什么要补跑」那句话，不必读代码才知道机制。
  const atMs = Date.parse("2026-11-09T09:00:00+08:00");
  return {
    region: "qoder-cn",
    pendingRetryMs: Date.parse("2026-11-09T10:05:00+08:00"),
    entries: [
      {
        atMs,
        at: "2026-11-09 09:00:02",
        total: 2,
        okCount: 2,
        earned: 0,
        progress: false,
        failures: 0,
        retryAtMs: Date.parse("2026-11-09T10:05:00+08:00"),
        accounts: [
          {
            uid: "demo-cn-a",
            name: "AndevJack",
            ok: true,
            already: true,
            earned: 0,
            disabled: false,
            error: null,
          },
          {
            uid: "demo-cn-b",
            name: "mryzj0716",
            ok: true,
            already: true,
            earned: 0,
            disabled: false,
            error: null,
          },
        ],
      },
    ],
  };
}

export function demoQoderCheckinStatusMap(ids: string[]): Record<string, CheckinStatusEntry> {
  const map: Record<string, CheckinStatusEntry> = {};
  for (const uid of ids) {
    if (uid === "demo-global-c") continue;
    if (uid === "demo-cn-d") {
      // 上游说「活动未开放」⇒ 有状态词但没签（前端据此说「本区域未开放」）。
      map[uid] = {
        ok: true,
        todayCheckedIn: false,
        status: "DISABLED",
        active: false,
        dailyCredit: 100,
        streakDays: 0,
      };
      continue;
    }
    map[uid] = {
      ok: true,
      todayCheckedIn: true,
      status: "CLAIMED",
      active: true,
      dailyCredit: 100,
      todayCredit: 100,
      totalCredits: 1200,
      streakDays: 3,
    };
  }
  return map;
}

export function demoTraeCredits(): TraeCreditsOverview {  const list = traeDemoAccounts();
  const daily = [188, 172.5, 180, 165.25, 158, 148.5, 140, 192.5].map((total, index, all) => ({
    date: localDate(all.length - 1 - index),
    total,
    earned: [0, 0, 12, 0, 0, 0, 0, 20][index],
    consumed: [0, 15.5, 4.5, 14.75, 7.25, 9.5, 8.5, 0][index],
  }));
  return {
    remaining: { "7481920": 120, "7481999": 64.5, "7482044": 8 },
    expireTimes: {
      "7481920": Math.floor(futureAt(26) / 1000),
      "7481999": Math.floor(futureAt(5) / 1000),
      "7482044": Math.floor(futureAt(3) / 1000),
    },
    // 逐包明细与账号卡共用同一份假数据（`traeDemoAccounts[..].creditPackages`）。
    packages: {
      "7481920": list[0].creditPackages ?? [],
      "7481999": list[1].creditPackages ?? [],
      "7482044": list[2].creditPackages ?? [],
    },
    updatedAt: `${localDate(0)}T09:12:00+08:00`,
    balances: list.map((account) => ({
      userId: account.userId,
      credits: account.credits ?? 0,
      date: localDate(0),
    })),
    /* 积分流水（原型「积分流水」表的数据源）：**与 `daily` 的 earned / consumed 同源**
       —— 每一行的 `delta` 都能在上面找到对应日的收支，不另编一套数。
       刻意**不给 `delta: 0` 的行**：那既不是入账也不是消耗，摆在流水里只会让人困惑。 */
    records: [
      { date: localDate(0), userId: "7481920", credits: 120, delta: 20 },
      { date: localDate(2), userId: "7481920", credits: 158, delta: 12 },
      { date: localDate(6), userId: "7481999", credits: 64.5, delta: -8.5 },
    ],
    daily,
    todayEarned: 20,
    historyDays: 8,
    // 「官方积分消耗按模型」在 Trae 侧无数据源——形状与 `handlers::unsupported_note` 逐字一致。
    unsupported: localizedStubs(CAPABILITY_STUBS.credits),
  };
}

/**
 * 演示用的登录态快照总览（**按程序位分家**）。
 *
 * 快照是**客户端级**的（只能恢复到采集它的那个客户端），因此这里按**程序位**给数据：
 * 国内 TraeWork / 国内 TraeCode / 国际版 TraeWork 三者槽位与目录都不同 ——
 * 截图上必须能一眼看出「这是各自独立的快照」，而不是同一份数据被渲染了两次。
 *
 * ★ issue #28 收敛后**只有两个程序位**：CN 合并版（`trae_merged`）与国际合并版
 * （`global_trae_merged`）。入参 `variant` 仍兼容**历史标识**（`cn` / `trae_work` /
 * `trae_cn` / `trae_code` …）—— 老界面、老链接、老脚本都还在传它们 ——
 * 判据只看它**落在哪个区域**，与后端 `variant.region()` 的映射一致。
 */
export function demoTraeProfiles(args?: Record<string, unknown>): TraeProfilesOverview {
  const raw = typeof args?.variant === "string" ? args.variant : "trae_merged";
  if (raw.startsWith("global")) {
    return {
      profiles: [
        { slot: "7481920", sizeBytes: 3_180_000, fileCount: 9, lastModified: `${localDate(2)} 09:31`, sizeText: "3.0 MB" },
      ],
      currentAccount: "9201733",
      // 刻意给 `null`：这个 uid 不在 `traeAccounts` 里，正好演示
      // 「客户端登录着一个库里没有的账号」这一**正常状态**——界面回落到 uid，
      // 而不是把它渲染成「未知账号」（那会抹掉唯一可核对的线索）。
      currentAccountName: null,
      dataDir: "C:\\Users\\demo\\AppData\\Roaming\\TRAE SOLO",
      clientRunning: false,
      coreEntryCount: 9,
    };
  }
  const isCn = raw === "trae_cn";
  if (isCn) {
    return {
      profiles: [
        { slot: "9201733", sizeBytes: 2_610_000, fileCount: 9, lastModified: `${localDate(1)} 14:05`, sizeText: "2.5 MB" },
      ],
      currentAccount: "7481920",
      // ★ 2026-10-12：与原型一致 —— jackey **两个程序位都绑**（卡片显示「使用中 2 个工具」）。
      //   原先这里是「客户端登录着一个库里没有的账号」的演示态，现挪到 `global` 分支
      //   （同一类正常状态，仍然被覆盖到）。
      currentAccountName: t("shared.demo.trae.name.jackey"),
      dataDir: "C:\\Users\\demo\\AppData\\Roaming\\Trae CN",
      clientRunning: false,
      coreEntryCount: 9,
    };
  }
  return {
    profiles: [
      { slot: "7481920", sizeBytes: 4_820_000, fileCount: 9, lastModified: `${localDate(0)} 09:12`, sizeText: "4.6 MB" },
      { slot: "7481999", sizeBytes: 3_140_000, fileCount: 9, lastModified: `${localDate(2)} 18:40`, sizeText: "3.0 MB" },
    ],
    currentAccount: "7481920",
    currentAccountName: t("shared.demo.trae.name.jackey"),
    dataDir: "C:\\Users\\demo\\AppData\\Roaming\\TRAE SOLO CN",
    clientRunning: true,
    coreEntryCount: 9,
  };
}

export function demoTraeSettings(): TraeSettings {
  return {
    proxyPort: 8899, theme: "dark", launchMinimized: false, autoStartProxy: true, tray: true,
    language: "zh-CN", checkinSkipChecked: true, checkinSkipExpired: true, retry: 2,
    notify: "system", traePaths: {}, traePath: null, browserPath: null, logRetentionDays: 7,
    proxyDomains: "", apiPort: 57894, apiKey: "sk-trae-9f2c1a4b6d8e0f3a5b7c9d1e2f4a6b8c",
    apiDefaultModel: "deepseek-v4-flash",
  };
}

/**
 * Trae 网关配置。
 *
 * 返回 **snake_case 原始形状**（`TraeGatewayConfigRaw`）而不是前端的 camelCase 形状：
 * 演示模式必须与 HTTP 通道返回同一种形状，页面才会走同一套 `normalizeTraeGatewayConfig`。
 * 用 camelCase 的话演示站能跑、真实站要等归一化才生效，差异只在真机暴露。
 */
export function demoTraeGatewayConfig(): TraeGatewayConfigRaw {
  return {
    enabled: true, bind_addr: "127.0.0.1", port: 57894, allow_non_loopback: false,
    log_keep: 200, log_bodies: false, max_body_mb: 64,
    default_model: "deepseek-v4-flash", max_rotate: 3,
    // 演示「已指定账号」的状态：指向下方账号池里那个可用的主账号
    // （`demoTraeGatewayStatus` 的 uid 必须与这里对得上，否则选择器会显示
    // 「已指定的账号（当前不在池中）」，看起来像 bug）。
    preferred_uid: "7481920",
    sticky_ttl_ms: 30 * 60 * 1000,
    // 抓取旁路默认关：演示站也不该呈现「已开启诊断抓取」的假状态。
    capture_enabled: false,
    max_mode: true,
    // ★ issue #129：与真实默认一致（关）。
    auto_failover: false,
    // ★ issue #154：五个灰度/语义开关，演示站按真实默认全关。
    budget_inject: false,
    max_mode_wire: false,
    auth_401: false,
    plan_limit_model_scope: false,
    plan_filter: false,
  };
}

/** Trae 网关状态（**snake_case**，含账号池与诊断）。 */
export function demoTraeGatewayStatus(): unknown {
  return {
    enabled: true, running: true, addr: "127.0.0.1:57894",
    base_url: "http://127.0.0.1:57894", bind_addr: "127.0.0.1", port: 57894,
    allow_non_loopback: false, version: "2026.9.17", total_requests: 137,
    last_error: null, api_key_prefix: "sk-trae-9f2c",
    // 演示位是 TraeWork：不读 `chat_v3` 条目预算，故没有 A02 灰度告警。
    warnings: [],
    pool: { total: 3, available: 1, cooling: 1, disabled: 1, expired: 0, zero_credits: 0, total_credits: 192.5 },
    accounts: [
      { uid: "7481920", name: t("shared.demo.trae.name.jackey"), status: "available", credits: 120, creditsExpireAt: Math.floor(futureAt(26) / 1000), cooling: false, cooldownUntil: null, cooldownReason: null, disabled: false, deviceIdMasked: "a1b2…9f0e" },
      { uid: "7481999", name: t("shared.demo.trae.name.codeLab"), status: "cooling", credits: 64.5, creditsExpireAt: Math.floor(futureAt(5) / 1000), cooling: true, cooldownUntil: Math.floor(Date.now() / 1000) + 5400, cooldownReason: t("shared.demo.trae.cooldown.reasonRateLimited"), disabled: false, deviceIdMasked: "c3d4…1122" },
      { uid: "7482044", name: t("shared.demo.trae.name.soloTest"), status: "disabled", credits: 8, creditsExpireAt: null, cooling: false, cooldownUntil: 9_999_999_999, cooldownReason: t("shared.demo.trae.cooldown.reasonSessionDead"), disabled: true, deviceIdMasked: "e5f6…3344" },
    ],
    diagnose: [
      t("shared.demo.trae.diagnose.main"),
      t("shared.demo.trae.diagnose.altA"),
      t("shared.demo.trae.diagnose.altB"),
    ],
    upstream: "https://trae-api-cn.mchost.guru",
  };
}

/**
 * TraeWork 的对外清单（演示用）= 本机实测的 `solo_work_lite` 分组。
 *
 * ⚠️ 名字必须与**客户端清单里逐字相同**（含大小写）：真实后端的 `/v1/models` 返回的
 * 就是客户端清单里的 `name`，卡片据此逐个标记「网关提不提供」。演示数据若写成小写
 * （例如 `doubao-seed-2.1-pro`），就会把**每一个**芯片都标成「网关不提供」——
 * 演示图会变成假象。
 */
export const TRAE_GATEWAY_MODEL_NAMES = [
  "Doubao-Seed-Evolving", "Doubao-Seed-2.1-Pro", "Doubao-Seed-2.1-Turbo",
  "step-5-preview", "glm-5.3", "glm-5.2", "deepseek-v4.1-flash",
  "DeepSeek-V4-Flash-Official", "DeepSeek-V4-Pro-Official", "kimi-k3",
  "kimi-k2.7-code", "kimi-k2.6", "minimax-m3", "qwen3.8-max",
  "qwen-3.7-plus",
];

/**
 * TraeCode 的对外清单（演示用）。
 *
 * 与 TraeWork 那份**刻意不同**：`/v1/models` 按 API Key 的归属程序位取，
 * 且只列该程序位 `function` 能调的那批（上游按 function 做白名单，2026-09-30 实测）。
 * 演示站若两份给一样的名字，就会把「归属程序位真的改变对外清单」这件事藏起来。
 */
export const TRAE_GATEWAY_MODEL_NAMES_TRAE_CODE = [
  "Doubao-Seed-Evolving", "Doubao-Seed-2.1-Pro", "step-5-preview",
  "glm-5.3-flashx", "glm-5.3-flash", "glm-5.3", "glm-5.2",
  "deepseek-v4.1-flash", "kimi-k3", "qwen3.8-flash", "qwen3.8-max",
];

/** `args.variant` 决定给哪份清单（缺省 = TraeWork，与后端默认变体一致）。
 *
 * ⚠️ 合并版（`trae_merged` / `global_trae_merged`）与遗留 TraeCode **同属 IDE 家族**
 * ⇒ 给同一份清单（客户端家族决定 chat 分组，见 Rust 侧 `function_for`）。 */
export function demoTraeGatewayModels(args?: Record<string, unknown>): unknown {
  const codeFamily = ["trae_cn", "global_trae_code", "trae_merged", "global_trae_merged"];
  const names =
    typeof args?.variant === "string" && codeFamily.includes(args.variant)
      ? TRAE_GATEWAY_MODEL_NAMES_TRAE_CODE
      : TRAE_GATEWAY_MODEL_NAMES;
  return {
    object: "list",
    data: names.map((name) => ({
      id: name, object: "model", created: 1753600000, owned_by: "trae",
    })),
  };
}

/**
 * 演示用的**客户端（上游下发）**模型清单，**按程序位各一份**。
 *
 * 刻意与 `demoTraeGatewayModels` 的静态清单**不同**（多出 `Doubao-Seed-Evolving`、
 * `deepseek-v4.1-flash` 这类真实名字，且按 function 分成两组）—— 截图要能看出
 * 「这是客户端里那份随上游刷新的清单，不是写死的对外清单」，否则演示站会掩盖两者的差别。
 * 目录与 uid 一律是**明显的虚构值**，不照抄任何真机数据。
 *
 * ⚠️ 两条程序位给的是**不同内容**（TraeCode 那份带 `builder` / `chat_v3` 分组与
 * 专有的 `glm-5.3-flash`）：演示站必须能看出「切程序位会换一份清单」，
 * 否则这个选择器在截图里看起来像个假控件。
 */
export function demoTraeClientModels(args?: Record<string, unknown>): TraeClientModelList {
  const model = (
    name: string,
    displayName: string,
    isDefault = false,
    // Max Mode 口径的上下文上限（`trae-types.ts` 的 `contextWindowMax`，必填）。
    // 默认 `null`（取不到）；旗舰模型给 1M，让演示站能看出这个新字段的差异。
    contextWindowMax: number | null = null,
    // 能力面（issue #65）：档位 + 积分倍率。不传 = 该条目没下发（渲染「未下发」）。
    ability: Partial<Pick<TraeClientModel, "efforts" | "defaultEffort" | "thinking" | "creditsRate">> = {},
  ): TraeClientModel => ({
    name,
    displayName,
    modelType: "reasoning_model",
    multimodal: true,
    isDefault,
    isPreset: true,
    isNew: false,
    isBeta: false,
    contextWindow: 256000,
    contextWindowMax,
    promptMaxTokens: 224000,
    ...ability,
  });

  // 合并版与遗留 TraeCode 同属 IDE 家族 ⇒ 同一份客户端清单；
  // 回显的 `variant` / `variantLabel` 用**请求值**，否则演示站会把 Trae 说成 TraeCode
  // （那正是用户报过一次的那类错位）。
  const requested = typeof args?.variant === "string" ? args.variant : "";
  const codeFamily = ["trae_cn", "global_trae_code", "trae_merged", "global_trae_merged"];
  if (codeFamily.includes(requested)) {
    const merged = requested === "trae_merged" || requested === "global_trae_merged";
    // 展示名与程序位表同源（`trae.program.*`），规则 = **国内带 ` CN`、国际不带后缀**。
    const variantLabel =
      requested === "trae_cn"
        ? "TraeCode CN"
        : requested === "global_trae_code"
          ? "TraeCode"
          : requested === "trae_merged"
            ? "Trae CN"
            : "Trae";
    return {
      variant: (merged ? requested : "trae_cn") as TraeVariantId,
      variantLabel,
      source: "client-cache",
      readAt: 1753600000000,
      dataDir: "C:\\Users\\Demo\\AppData\\Roaming\\Trae CN",
      uid: "7000000000000002",
      groups: [
        {
          function: "chat_v3",
          models: [
            model("Doubao-Seed-Evolving", "Seed-Evolving", false, null, {
              thinking: "unsupported",
              creditsRate: 0.8,
            }),
            model("glm-5.3-flash", "GLM-5.3-Flash", false, null, {
              efforts: ["light", "high"],
              defaultEffort: "high",
              thinking: "supported",
              creditsRate: 0.2,
            }),
            model("glm-5.3", "GLM-5.3", false, 1_000_000, {
              efforts: ["light", "high", "extra_high"],
              defaultEffort: "high",
              thinking: "supported",
              creditsRate: 0.83,
            }),
            model("deepseek-v4.1-flash", "DeepSeek-V4.1-Flash", false, null, {
              efforts: ["light", "high"],
              defaultEffort: "high",
              thinking: "supported",
              creditsRate: 0.06,
            }),
            model("openrouter//stealth/ox-alpha", "ox-alpha"),
          ],
        },
        {
          function: "builder",
          models: [model("Doubao-Seed-Code", "Seed-Code", true)],
        },
      ],
      note: null,
    };
  }

  return {
    variant: "trae_work",
    variantLabel: "TraeWork CN",
    source: "client-cache",
    readAt: 1753600000000,
    dataDir: "C:\\Users\\Demo\\AppData\\Roaming\\TRAE SOLO CN",
    uid: "7000000000000001",
    groups: [
      {
        function: "solo_work_lite",
        models: [
          model("Doubao-Seed-Evolving", "Seed-Evolving", false, 1_000_000, { creditsRate: 0.8 }),
          model("Doubao-Seed-2.1-Pro", "Seed-2.1-Pro-0915", false, null, { creditsRate: 0.8 }),
          /* ★ 真机实测（2026-10-21）：`solo_work_lite` 22 条里**只有 1 条**带档位，
             所以演示数据也只给这一条 —— 其余显示「该程序位未下发」，而不是假装
             「都不支持思考」。这条差异正是 issue #65 要暴露的事实。 */
          model("deepseek-v4.1-flash", "DeepSeek-V4.1-Flash", false, null, {
            efforts: ["light", "high"],
            defaultEffort: "high",
            thinking: "supported",
            creditsRate: 0.06,
          }),
          model("glm-5.3", "GLM-5.3", false, null, { creditsRate: 0.83 }),
          model("kimi-k3", "Kimi-K3", false, null, { creditsRate: 0.06 }),
          // 真实客户端清单里每个分组都带这一条（`provider = "openrouter"`）——
          // 演示数据也要有，否则「第三方路由条目被标成网关不提供」这条断言在演示下无从验证。
          model("openrouter//stealth/ox-alpha", "ox-alpha"),
        ],
      },
      {
        function: "solo_coder",
        models: [model("Doubao-Seed-2.0-Code", "Doubao-Seed-2.0-Code", true)],
      },
    ],
    note: null,
  };
}

/**
 * 演示用的 Trae 多 Key 列表（**4 个程序位各一把** + 一条历史归属）。
 *
 * 刻意覆盖全部 4 个程序位（`trae_work` / `trae_cn` / `global` / `global_trae_code`
 * 中的前三个，第四个本机未装国际版 TraeCode，演示里也不假装有），
 * 加一条**改造前建的历史 Key**（存的是区域标识 `cn`，且已吊销）：
 * 截图要能看出「归属程序位」列与「状态」列的差异，否则演示站会掩盖归属列的存在。
 *
 * ⚠️ **回归证据（2026-09-30 方向反转，别照着旧注释改回去）**：
 * 那条历史 Key 存的是 `cn`，后端 `TraeVariant::parse("cn")` 落**区域主程序 TraeWork**，
 * 因此它与第一条**必须都显示「TraeWork」**。旧注释要求它显示「国内版」——
 * 那个口径已随「归属列改回程序位」作废（程序位现在真的决定 `/v1/models` 与 `function`）。
 * 若哪天有人把归属列改回按区域取名，这条会显示成「国内版」，与第一条并列成一处**假差异**。
 *
 * 明文 / hash 一律不出现（与真实 `list_response` 的脱敏白名单一致）。
 */
export function demoTraeApiKeys(): { keys: TraeApiKeyRecord[] } {
  /* 与 WB 侧同规则：每条都带 `suffix`（新 Key 是明文末 4 位）。
     第 4 条是 **legacy 形态**：后端把 legacy 的展示串**拆成两段**
     （`prefix` = 前 12 字符、`suffix` = 末 4 位，见 `trae/apikey.rs` 的 `legacy_prefix`），
     所以这里也必须是 `sk-trae-0a1b` + `cdef`，**不是**带省略号的整串。 */
  return {
    keys: [
      { id: "demo-trae-key-1", name: t("shared.demo.trae.key.cursorCn"), variant: "trae_work", prefix: "sk-trae-9f2c", suffix: "7d31", plaintext: "sk-trae-9f2c1a3b5c7d9e0f2a4b6c8d0e1f7d31", createdAt: atLocalTime(3, 17, 3), revokedAt: null, revoked: false, lastUsedAt: atLocalTime(0, 17, 10) },
      { id: "demo-trae-key-2", name: t("shared.demo.trae.key.continueCode"), variant: "trae_cn", prefix: "sk-trae-6d18", suffix: "a0e9", plaintext: "sk-trae-6d180f1e2d3c4b5a69788796a5b4a0e9", createdAt: atLocalTime(2, 20, 12), revokedAt: null, revoked: false, lastUsedAt: atLocalTime(0, 16, 58) },
      { id: "demo-trae-key-3", name: t("shared.demo.trae.key.cherryGlobal"), variant: "global", prefix: "sk-trae-4b7e", suffix: "2f4a", createdAt: atLocalTime(2, 9, 40), revokedAt: null, revoked: false, lastUsedAt: atLocalTime(0, 16, 41) },
      { id: "demo-trae-key-4", name: t("shared.demo.trae.key.legacy"), variant: "cn", prefix: "sk-trae-0a1b", suffix: "cdef", createdAt: atLocalTime(9, 8, 0), revokedAt: atLocalTime(1, 12, 30), revoked: true, lastUsedAt: atLocalTime(3, 10, 5) },
    ],
  };
}

export function demoTraeGatewayLogs(): unknown {
  const now = Math.floor(Date.now() / 1000);
  const logs: TraeGatewayLogEntry[] = [
    { ts: (now - 60) * 1000, endpoint: "/v1/chat/completions", method: "POST", account: "7481920", model: "deepseek-v4-flash", status: 200, latencyMs: 1840, promptTokens: 1204, completionTokens: 386, stream: true, error: null },
    { ts: (now - 900) * 1000, endpoint: "/v1/chat/completions", method: "POST", account: "7481963", model: "glm-5.3", status: 429, latencyMs: 220, promptTokens: 0, completionTokens: 0, stream: true, error: t("shared.demo.trae.gatewayUpstreamError", { name: t("shared.demo.trae.name.codeLab"), status: 429 }) },
    { ts: (now - 3600) * 1000, endpoint: "/v1/chat/completions", method: "POST", account: "7481920", model: "glm-5.3", status: 200, latencyMs: 3120, promptTokens: 4021, completionTokens: 1188, stream: false, error: null },
  ];
  return { logs };
}

/**
 * Trae Token 统计（源 = 网关请求日志）。
 *
 * ★ **所有数字都从 `dayTotals` 派生**：同一个量在「统计卡 / 堆叠柱 / 环形 / 热力图」
 * 里显示成不同的数，就是**图在撒谎**（本仓的红线）。改造前这里各写各的常量，
 * `summary.total`（6791）与 `daily` 之和（15981）就对不上。
 */
export function demoTraeTokenStatistics(days?: number): TraeTokenStatistics {
  const dayTotals = [0, 0, 0, 0, 1860, 4210, 3120, 6791];
  const dayKeys = dayTotals.map((_, index) => localDate(dayTotals.length - 1 - index));
  const total = dayTotals.reduce((sum, value) => sum + value, 0);
  const records = dayTotals.filter((value) => value > 0).length;
  const errors = 1;
  /** 输入 / 输出按固定比例拆（保证 `input + output === total`）。 */
  const input = Math.round(total * 0.77);
  const output = total - input;

  const bucket = (key: string, value: number, count: number, failed = 0) => ({
    key,
    total: value,
    input: Math.round(value * 0.77),
    output: value - Math.round(value * 0.77),
    records: count,
    errors: failed,
    streamRequests: Math.max(0, count - 1),
    avgLatencyMs: value > 0 ? 1727 : 0,
    p95LatencyMs: value > 0 ? 3120 : 0,
  });

  /* 模型 / 账号各占多少：**第二个吃余数**，保证求和 === total。 */
  const modelSplit = [
    { key: "deepseek-v4-flash", share: 0.62, errors: 0 },
    { key: "glm-5.3", share: 0.38, errors },
  ];
  const accountSplit = [
    { key: "7481920", name: t("shared.demo.trae.name.jackey"), share: 0.85, errors: 0 },
    { key: "7481963", name: t("shared.demo.trae.name.codeLab"), share: 0.15, errors },
  ];
  const splitByShare = <T extends { share: number }>(rows: T[], value: number) => {
    let remaining = value;
    return rows.map((row, index) => {
      const part = index === rows.length - 1 ? remaining : Math.round(value * row.share);
      remaining -= part;
      return { ...row, value: part };
    });
  };

  const models = splitByShare(modelSplit, total).map((row) => bucket(row.key, row.value, 2, row.errors));
  const accounts = splitByShare(accountSplit, total).map((row) => ({
    ...bucket(row.key, row.value, 2, row.errors),
    name: row.name,
    shortId: row.key,
  }));

  /* 按天 × 模型：每天按同一比例拆（求和 === 当天总量 ⇒ 堆叠柱与逐日柱同源）。 */
  const modelDaily = dayKeys.flatMap((date, index) => {
    const dayTotal = dayTotals[index];
    if (dayTotal === 0) return [];
    return splitByShare(modelSplit, dayTotal).map((row) => ({
      date,
      model: row.key,
      total: row.value,
      input: Math.round(row.value * 0.77),
      output: row.value - Math.round(row.value * 0.77),
      records: 1,
    }));
  });

  /* 「周-小时」槽位（`"{weekday}-{HH}"`，周一 = 0）：只给**有调用的槽位**（后端亦然）。
     share 之和 = 1 ⇒ 槽位总量之和 === `total`（热力图与其它图同源）。 */
  const hotSlots = [
    { weekday: 0, hour: 10, share: 0.2 },
    { weekday: 1, hour: 11, share: 0.11 },
    { weekday: 2, hour: 10, share: 0.26 },
    { weekday: 3, hour: 14, share: 0.09 },
    { weekday: 4, hour: 9, share: 0.16 },
    { weekday: 5, hour: 15, share: 0.06 },
    { weekday: 6, hour: 16, share: 0.12 },
  ];
  const hours = splitByShare(hotSlots, total).map((slot) =>
    bucket(`${slot.weekday}-${String(slot.hour).padStart(2, "0")}`, slot.value, 1),
  );

  return {
    source: "trae-gateway", label: t("shared.demo.trae.tokenSource"),
    generatedAt: Date.now(), rangeDays: days ?? 30,
    logFile: "/demo/buddy-switch/trae/api_gateway_logs.json",
    summary: { total, input, output, records, errors, streamRequests: records - errors, avgLatencyMs: 1727, p95LatencyMs: 3120 },
    models,
    accounts,
    daily: dayKeys.map((key, index) =>
      bucket(key, dayTotals[index], dayTotals[index] > 0 ? 1 : 0, index === dayKeys.length - 1 ? errors : 0),
    ),
    hours,
    statuses: [{ key: "200", records: records - errors }, { key: "429", records: errors }],
    modelDaily,
    variantCounts: { cn: 3, global: 1, unlabeled: 1, all: 5 },
    unsupported: localizedStubs(CAPABILITY_STUBS.tokenStats),
    filesScanned: 1, parseErrors: 0,
    coverageStartAt: Date.now() - 3600_000, coverageEndAt: Date.now(),
    note: t("shared.demo.trae.tokenNote"),
  };
}

/**
 * 运行日志（演示数据）。
 *
 * 文案逐字取自 `store::append_log` 的真实调用点，这样演示站看到的行
 * 与真实运行时的行是同一种形状，视觉核对才有意义。
 */
/**
 * 运行日志（本工具自身）的演示数据。
 *
 * ⚠️ 演示站**只**演示读；`clear_runtime_logs` / `open_runtime_logs_dir` 是动作，
 * 刻意不在此列（演示环境不能真删本机日志或弹文件管理器）。
 */
export function demoRuntimeLogs(args?: Record<string, unknown>): RuntimeLogsResponse {
  const day0 = localDate(0);
  const day1 = localDate(1);
  const stamp = (daysAgo: number, hour: number, minute: number, second = 0) => {
    const date = new Date(atLocalTime(daysAgo, hour, minute));
    date.setSeconds(second);
    return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")} ${String(date.getHours()).padStart(2, "0")}:${String(date.getMinutes()).padStart(2, "0")}:${String(date.getSeconds()).padStart(2, "0")}`;
  };
  const all = [
    { level: "info" as const, scope: "startup", time: stamp(1, 9, 2), ts: atLocalTime(1, 9, 2), message: "Buddy Switch 桌面端 启动 · 版本 2026.10.221931 · windows x86_64 · pid 18244 · 日志级别 info" },
    { level: "info" as const, scope: "gateway", time: stamp(1, 9, 2, 1), ts: atLocalTime(1, 9, 2) + 1000, message: "已启动: http://127.0.0.1:57891" },
    { level: "warn" as const, scope: "trae-gateway", time: stamp(1, 9, 2, 2), ts: atLocalTime(1, 9, 2) + 2000, message: "启动失败: 端口 57894 已被占用" },
    { level: "info" as const, scope: "switch", time: stamp(0, 9, 14), ts: atLocalTime(0, 9, 14), message: "切换成功 · 目标账号 7481999 · 客户端已重启" },
    { level: "error" as const, scope: "checkin", time: stamp(0, 8, 6), ts: atLocalTime(0, 8, 6), message: "签到失败: 上游返回 401（凭据可能已过期）" },
    { level: "debug" as const, scope: "pool", time: stamp(0, 9, 15), ts: atLocalTime(0, 9, 15), message: "选号明细: 可用 3 / 冷却 1 / 熔断 0" },
  ].filter((entry) => entry.time.startsWith(day0) || entry.time.startsWith(day1));

  const level = typeof args?.level === "string" ? (args.level as RuntimeLogLevel) : "";
  const date = typeof args?.date === "string" ? args.date : "";
  const keyword = typeof args?.keyword === "string" ? args.keyword.toLowerCase() : "";
  const order: RuntimeLogLevel[] = ["error", "warn", "info", "debug"];
  const minRank = level ? order.indexOf(level) : -1;
  const entries = all.filter((entry) => {
    if (date && !entry.time.startsWith(date)) return false;
    if (minRank >= 0 && order.indexOf(entry.level) > minRank) return false;
    if (keyword && !`${entry.scope} ${entry.message}`.toLowerCase().includes(keyword)) return false;
    return true;
  });

  const counts: Record<RuntimeLogLevel, number> = { error: 0, warn: 0, info: 0, debug: 0 };
  for (const entry of all) counts[entry.level] += 1;

  return {
    entries: entries.slice().sort((a, b) => b.ts - a.ts),
    total: entries.length,
    truncated: false,
    limit: 500,
    dates: [day0, day1],
    counts,
    level: "info",
    logDir: "/demo/buddy-switch/logs",
    keepDays: 7,
    maxPartBytes: 4194304,
    maxPartsPerDay: 4,
  };
}

export function demoTraeLogs(args?: Record<string, unknown>): TraeLogsResponse {  const day0 = localDate(0);
  const day1 = localDate(1);
  const day2 = localDate(2);
  const stamp = (daysAgo: number, hour: number, minute: number) => {
    const date = new Date(atLocalTime(daysAgo, hour, minute));
    return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")} ${String(date.getHours()).padStart(2, "0")}:${String(date.getMinutes()).padStart(2, "0")}:${String(date.getSeconds()).padStart(2, "0")}`;
  };
  const all = [
    { kind: "checkin" as const, time: stamp(0, 8, 6), date: day0, message: t("shared.demo.trae.log.checkinDone", { ok: 1, already: 1, failed: 1, total: 3 }) },
    { kind: "app" as const, time: stamp(0, 8, 41), date: day0, message: t("shared.demo.trae.log.thawed", { uid: "7481999", credits: 64.5 }) },
    { kind: "switch" as const, time: stamp(0, 9, 12), date: day0, message: t("shared.demo.trae.log.savedLogin", { uid: "7481920", count: 9 }) },
    { kind: "checkin" as const, time: stamp(0, 9, 20), date: day0, message: t("shared.demo.trae.log.jwtRefreshed", { uid: "7481920", hours: 320.5 }) },
    { kind: "app" as const, time: stamp(0, 10, 3), date: day0, message: t("shared.demo.trae.log.deviceReset", { count: 6 }) },
    { kind: "checkin" as const, time: stamp(1, 8, 5), date: day1, message: t("shared.demo.trae.log.checkinDone", { ok: 3, already: 0, failed: 0, total: 3 }) },
    { kind: "switch" as const, time: stamp(1, 16, 20), date: day1, message: t("shared.demo.trae.log.savedLogin", { uid: "7481999", count: 9 }) },
    { kind: "app" as const, time: stamp(2, 22, 10), date: day2, message: t("shared.demo.trae.log.thawed", { uid: "7482044", credits: 8 }) },
  ];

  const kind = typeof args?.kind === "string" ? args.kind : "";
  const date = typeof args?.date === "string" ? args.date : "";
  const keyword = typeof args?.keyword === "string" ? args.keyword.toLowerCase() : "";
  const entries = all.filter((entry) => {
    if (kind && kind !== "all" && entry.kind !== kind) return false;
    if (date && entry.date !== date) return false;
    if (keyword && !entry.message.toLowerCase().includes(keyword)) return false;
    return true;
  });

  const dates = [...new Set(all.map((entry) => entry.date))].sort().reverse();
  return {
    entries,
    total: entries.length,
    limit: 500,
    dates,
    counts: {
      all: all.length,
      app: all.filter((entry) => entry.kind === "app").length,
      checkin: all.filter((entry) => entry.kind === "checkin").length,
      switch: all.filter((entry) => entry.kind === "switch").length,
    },
    sources: [
      { kind: "app", label: t("shared.demo.trae.log.app"), path: "/demo/buddy-switch/trae/logs/app.log", exists: true },
      { kind: "checkin", label: t("shared.demo.trae.log.checkin"), path: "/demo/buddy-switch/trae/logs/checkin.log", exists: true },
      { kind: "switch", label: t("shared.demo.trae.log.switch"), path: "/demo/buddy-switch/trae/logs/switcher.log", exists: true },
    ],
    logDir: "/demo/buddy-switch/trae/logs",
    note: t("shared.demo.trae.logNote"),
  };
}

/**
 * 全局备份导出（演示）。
 *
 * 形状与 `backup.rs` 的 envelope **同源**（`kind` / `formatVersion` / `exportedAt` /
 * `includesCredentials` / 按 scope 分组的 `scopes` / `appSettings`）。
 *
 * ⚠️ **刻意不含任何凭据键**：演示文件也必须满足红线（文件里搜 `access_token` ⇒ 0 命中），
 * 否则演示站会把「默认不含凭据」这件事演成反例。
 */
/* 第四轮 B4：本域实现已下沉到 ./backup-store；此处 re-export 保持 ./shared 导入面不变。 */
