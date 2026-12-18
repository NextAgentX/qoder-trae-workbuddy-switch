// WS-6：本文件由 src/lib/trae-types.ts 按域机械拆分（accounts）。声明体/签名保持不变；对外统一由 src/lib/trae-types.ts barrel 重导出。

import type { TraeJwtStatus, TraeRegionId, TraeUnsupported } from "./common";



/** 单个积分资源包的逐包明细（账号卡进度条的数据源）。 */
export interface TraeCreditPackage {
  packageCode: string | null;
  packageName: string | null;
  total: number;
  remaining: number;
  used: number;
  expireAt: number | null;
  expired: boolean;
  /** 是否临期（窗口由后端 `EXPIRING_SOON_SECS` 决定，现为 **7 天**）。 */
  expiringSoon: boolean;
}


/** 账号视图。 */
export interface TraeAccount {
  userId: string;
  name: string;
  groupId: string | null;
  jwt: string;
  jwtExpHours: number | null;
  jwtExpTimestamp: number | null;
  jwtStatus: TraeJwtStatus;
  checkedToday: boolean;
  credits: number | null;
  remainingCredits: number | null;
  creditsExpireAt: number | null;
  /** 逐包明细；未刷新过积分时为 `null`。 */
  creditPackages: TraeCreditPackage[] | null;
  deviceIdMasked: string | null;
  cooldownType: string | null;
  cooldownUntil: number | null;
  cooldownReason: string | null;
  /**
   * 这条冷却判定**写入的时刻**（Unix **秒**）；旧数据为 `null`。
   *
   * issue #108 §P1-A：只给 `cooldownReason` 原文会让用户把「11 小时前失败过一次」
   * 读成「刚才又失败了」，于是反复重登、反复重启。
   */
  cooldownSince: number | null;
  hasRefreshToken: boolean;
  /**
   * 该账号是否绑定了「登录 / 导入时那台设备」（后端 `AccountsFile::device_bindings`）。
   *
   * `false` **不阻断任何功能**，但它是一个可观测的隐患：续期会回落「当前活跃
   * 目录那一条」设备私钥，私钥与账号当初用的那台对不上时，上游回
   * `20403 / 20405`（设备不匹配）—— 那是不可自动恢复的。
   *
   * 界面据此给一句「重新导入可重建设备绑定」的提示。本字段引入前导入的旧账号
   * 普遍是 `false`。
   */
  deviceBound: boolean;
  jwtAutoRefresh: boolean;
  addedAt: string | null;
  updatedAt: string | null;
  /**
   * 用户自填备注（例如「DS4.1 额度 · 10/03 解禁」）；未设置时 `null`。
   *
   * 与 WorkBuddy 账号卡片的 `remark` 同义：**就地编辑**，空串即清空。
   * ⚠️ 它会被**直接当 React 子节点**渲染，所以卡片侧仍过一遍 `displayText`
   * （后端是我们自己的账号库，正常不会出现脏值；但账号库是用户可见的文件，
   * 手改出一段 JSON 对象就能让整棵树崩掉 —— 见 `display-text.ts` 的 issue #2）。
   */
  remark: string | null;
}


/** 分组视图（含成员数）。 */
export interface TraeGroup {
  id: string;
  name: string;
  color: string;
  order: number;
  count: number;
}


/** 账号页聚合数据（`get_trae_accounts`）。 */
export interface TraeAccountsOverview {
  accounts: TraeAccount[];
  groups: TraeGroup[];
  total: number;
  cooling: number;
  ungrouped: number;
}


/**
 * 旧「产品线」账号库并入区域账号库的合并报告（`trae_merge_legacy_regions`）。
 *
 * 与 Rust 侧 `region_migrate::MergeReport::to_json()` 逐字对应。
 * `changed: false` 表示**没有发生改写**（无旧库 / 已并完）—— 幂等判据。
 */
export interface TraeLegacyMergeReport {
  /** 旧库里的账号总数。 */
  legacyAccounts: number;
  /** 本次并入国内版账号库的账号数。 */
  accountsAdded: number;
  /** 因国内版库已有同 uid 而**保留现有值**的账号数。 */
  accountsKept: number;
  /** 并入的设备绑定数。 */
  bindingsAdded: number;
  /** 并入的分组数（按名字去重）。 */
  groupsAdded: number;
  /** 并入的成员关系数。 */
  membershipAdded: number;
  /** 备份目录；`null` = 无需备份（未发生改写）或备份失败（见 `backupFailed`）。 */
  backup: string | null;
  /** 备份是否尝试过但失败 —— 与「无需备份」区分开。 */
  backupFailed: boolean;
  /** 本次是否真的改写了数据（`false` = 幂等空转）。 */
  changed: boolean;
  /**
   * 客户端**合并**（issue #20）后的登录态快照搬运报告。
   *
   * ## 为什么它挂在这条命令上
   *
   * 快照搬运与账号库合并同属「一次性遗留迁移」，因此共用同一个入口
   * （账号页挂载时调一次，幂等）。⚠️ 两者的 `changed` **互相独立** ——
   * 账号库早就并完了、但快照还没搬的机器上是「DB 空转 + 快照有变动」，
   * 调用方必须两个都看（见 `TraeAccountsPage` 的挂载 effect）。
   */
  snapshots: TraeSnapshotCarryReport;
}


/**
 * 登录态快照搬运报告（`trae_merge_legacy_regions().snapshots`）。
 *
 * 客户端把 TraeWork 与 TraeCode 合并成一个客户端后，用户在**合并前**保存的
 * 登录态快照落在遗留程序位的槽位里，合并后的客户端槽位是空的 ⇒
 * 「切换账号」会报「该账号的登录态快照不存在」。本报告描述那次**补齐搬运**。
 */
export interface TraeSnapshotCarryReport {
  /** 实际搬运的账号槽位数。 */
  slotsCopied: number;
  /** 因目标槽位已有同 uid 而**跳过**（只增不改）的账号数。 */
  slotsKept: number;
  /** 复制的文件总数。 */
  filesCopied: number;
  /** 逐条搬运明细。 */
  carried: {
    region: string;
    /** 来源**历史池目录名**（`profiles` / `profiles_trae_cn` / `profiles_global*`）。 */
    from: string;
    /** 账号槽位名（userId）。 */
    slot: string;
    files: number;
  }[];
  /** 未能搬运的槽位及原因（非空即「有东西没搬成」）。 */
  errors: string[];
  /** 诊断备注（为什么没搬），仅供排查。 */
  notes: string[];
  /** 本次是否真的搬了东西（`false` = 幂等空转）。 */
  changed: boolean;
  /**
   * 本次是**首次**执行收敛迁移（后端落的一次性标记）。
   *
   * ★ 它**不是** `changed`：`changed` 只在真搬了东西时为真，而全新安装没有存量快照
   * ⇒ `changed === false` 但用户**仍然需要**知道「Trae 已合并、旧程序位已退役」。
   * 前端的一次性升级引导只认这个字段。
   */
  firstRun: boolean;
}


/** 单账号签到结果。 */
export interface TraeCheckinOutcome {
  name: string;
  userId: string;
  ok: boolean;
  code: number | null;
  message: string;
  action: string;
  credits: number | null;
  delta: number;
  errorType: string | null;
  cooldownUntil: number | null;
}


/** 计划阶段被跳过的账号及原因（issue #305）。 */
export interface TraeCheckinSkipped {
  userId: string;
  name: string;
  /** `checked_today` | `jwt_expired` | `jwt_unknown` | `cooldown` | `scope_filtered` */
  reason: string;
  /** 补充信息（JWT 状态 / 冷却错误类型），可能为 null。 */
  detail?: string | null;
}


/** 签到摘要。 */
export interface TraeCheckinSummary {
  time: string | null;
  results: TraeCheckinOutcome[];
  /** 被跳过的账号与原因（旧后端 / 旧摘要可能没有该字段）。 */
  skipped?: TraeCheckinSkipped[];
  totalOk: number;
  already: number;
  failed: number;
  warnings: string[];
}


/** 冷却条目。 */
export interface TraeCooldown {
  userId: string;
  type: string;
  until: number;
  reason: string;
  permanent: boolean;
}


/** 签到状态（`get_trae_checkin_status`）。 */
export interface TraeCheckinStatus {
  summary: TraeCheckinSummary;
  summaryIsToday: boolean;
  cooldowns: TraeCooldown[];
  cooldownCount: number;
  logFile: string;
}


/** 一条签到积分明细。 */
export interface TraeCreditRecord {
  date: string;
  userId: string;
  credits: number;
  delta: number;
}


/** 每日积分快照。 */
export interface TraeDailySnapshot {
  date: string;
  total: number;
  earned: number;
  consumed: number;
  hourly?: Array<{ hour: number; earned: number; consumed: number }>;
  hourlyFromHour?: number | null;
  hourlyPartial?: boolean;
}


/** 积分总览（`get_trae_credits`）。 */
export interface TraeCreditsOverview {
  remaining: Record<string, number>;
  expireTimes: Record<string, number>;
  /** 逐包明细：`{ "<userId>": [CreditPackage…] }`（账号卡进度条的数据源）。 */
  packages: Record<string, TraeCreditPackage[]>;
  updatedAt: string | null;
  balances: { userId: string; credits: number; date: string }[];
  records: TraeCreditRecord[];
  daily: TraeDailySnapshot[];
  todayEarned: number;
  historyDays: number;
  /** 平台做不到的维度（置灰说明），形状见 {@link TraeUnsupported}。 */
  unsupported: TraeUnsupported[];
}


/** 登录态快照信息。 */
export interface TraeProfileInfo {
  slot: string;
  sizeBytes: number;
  fileCount: number;
  lastModified: string;
  sizeText: string;
}


/** 快照总览（`get_trae_profiles`）。 */
export interface TraeProfilesOverview {
  profiles: TraeProfileInfo[];
  /**
   * 当前登录账号的**身份**（uid）—— 卡片上「是不是当前账号」的相等比较用它。
   *
   * ⚠️ 不要拿它直接当**展示文本**（那是一串 16 位数字）；给人看的是
   * {@link currentAccountName}，后者查不到时由界面回落回本字段。
   */
  currentAccount: string | null;
  /**
   * 当前登录账号的**展示名**（账号库里的 `name`）。
   *
   * `null` = 账号库里没有这个 uid（用户刚在客户端登录、尚未采集）—— 这是**正常状态**，
   * 不是错误：此时界面回落显示 uid。键**始终存在**，`null` 与「键缺失」是两件事。
   */
  currentAccountName: string | null;
  dataDir: string | null;
  clientRunning: boolean;
  coreEntryCount: number;
}


/** Trae 模块设置。 */
export interface TraeSettings {
  proxyPort: number;
  theme: string;
  launchMinimized: boolean;
  autoStartProxy: boolean;
  tray: boolean;
  language: string;
  checkinSkipChecked: boolean;
  checkinSkipExpired: boolean;
  retry: number;
  notify: string;
  /**
   * 用户指定的 Trae 客户端可执行文件路径，**按区域分家**（issue #20）。
   *
   * 键 = {@link TraeRegionId}（`"cn"` / `"global"`），值 = exe 绝对路径；缺失 = 该区域未指定。
   *
   * ## 为什么不再是单个 `traePath`（issue #20）
   *
   * 国内版与国际版是**两个物理上不同的客户端**（`Trae CN.exe` / `Trae.exe`），
   * 单个全局字段会让「设置国际版路径」直接覆盖国内版 —— 用户报障原话：
   * 「设置Trae 路径国内版和国际版 两个都设置是一样的，以最后的设置为准了，没有隔离开来」。
   */
  traePaths: Partial<Record<TraeRegionId, string>>;
  /**
   * **旧版单值字段：只读回显，不要写。**
   *
   * 后端 `load()` 会把它单向迁移进 {@link traePaths} 并清空；前端保留它只为
   * 「升级前设过路径」的诊断提示，**保存时不得回写**（写了会让迁移反复发生）。
   */
  traePath: string | null;
  browserPath: string | null;
  logRetentionDays: number;
  proxyDomains: string;
  apiPort: number;
  apiKey: string;
  apiDefaultModel: string;
}


/** 签到报告（`trae_checkin`）。 */
export interface TraeCheckinReport {
  total: number;
  totalOk: number;
  already: number;
  failed: number;
  warnings: string[];
  results: TraeCheckinOutcome[];
  /** 被跳过的账号与原因（issue #305）。 */
  skipped?: TraeCheckinSkipped[];
}


/** 切换过程中的一步。 */
export interface TraeSwitchStep {
  stage: string;
  status: "ok" | "skip" | "fail";
  message: string;
  time: string;
}


/** 切换结果。 */
export interface TraeSwitchOutcome {
  success: boolean;
  steps: TraeSwitchStep[];
  error: string | null;
  /** 成功但需要提醒用户的告警（issue #304：同设备多账号令牌可能被上游吊销）。 */
  warnings?: string[];
}


/** 设备标识重置报告。 */
export interface TraeDeviceResetReport {
  resetCount: number;
  machineId: string;
  guid: string;
  totalLayers: number;
  steps: {
    layer: number;
    label: string;
    status: "ok" | "skip" | "unsupported";
    reason?: string;
    removed?: number;
    cleared?: number;
  }[];
}


// ---------------------------------------------------------------------------
// OAuth 登录（浏览器授权 + 本地回调监听）
// ---------------------------------------------------------------------------
//
// 与 WorkBuddy 的 `OAuthStartResult` / `OAuthPollResult`（`lib/types.ts`）刻意同构：
// 前端交互骨架完全一致，差异只在「多一个 `port` 字段」——Trae 是本机自建回调监听，
// 把端口回传出来便于用户排障（例如防火墙弹窗时能看到到底占了哪个口）。
// **不要为了「统一」把 `port` 去掉**：它是排障时唯一的抓手。

/** 发起登录的结果：前端拿 `verificationUri` 去开浏览器。 */
export interface TraeOAuthStartResult {
  loginId: string;
  /**
   * 授权页 URL。**域按区域分家**（不是同一个页面换参数）：
   * 国内版 `https://www.trae.cn/authorization?…`，
   * 国际版 `https://www.trae.ai/authorization?…`。
   * 后端按变体从端点表派生（`EndpointSet.console_base`），前端**不要**自己拼。
   */
  verificationUri: string;
  /** 会话有效期（秒）。 */
  expiresIn: number;
  /** 本机回调监听端口（`127.0.0.1:<port>/authorize`）。 */
  port: number;
}


/** 轮询结果：`done` 之后二选一（`account` 或 `error`）。 */
export interface TraeOAuthPollResult {
  done: boolean;
  /** 成功时的账号视图（形状同 {@link TraeAccount}）。 */
  account?: TraeAccount;
  /** 成功时的最新全量账号视图，省掉前端再拉一次列表。 */
  accounts?: TraeAccount[];
  error?: string;
  port?: number;
}


/** 签到进度事件（Tauri 事件 `trae-checkin-progress`）。 */
export type TraeCheckinEvent =
  | { type: "start"; total: number }
  | {
      type: "account";
      index: number;
      userId: string;
      name: string;
      status: "success" | "already" | "fail";
      code?: number;
      message?: string;
      credits?: number | null;
      delta?: number | null;
      errorType?: string | null;
      cooldownUntil?: number | null;
    }
  | { type: "done"; ok: number; already: number; failed: number; total: number };


// ---------------------------------------------------------------------------
// 账号迁移（导出 / 导入）
// ---------------------------------------------------------------------------

/**
 * 导出文件中的一条账号记录。
 *
 * **键名与 Trae 参考实现（`checkin_accounts.json`）一致**，含非常规大写 `UserID`：
 * 本工具既是消费者也是生产者，导出文件要能被参考实现 `device_proxy.py` 读回。
 * 因此这里不是 camelCase —— 与页面内数据形状（`TraeAccount`）刻意不同。
 */
export interface TraeExportRecord {
  UserID?: string;
  name?: string;
  refresh_token?: string;
  jwt?: string;
  added_at?: number;
  [key: string]: unknown;
}


/** 导入文件账号的脱敏预览：**不含 JWT / refresh_token 明文**，只报有无。 */
export interface TraeImportPreviewAccount {
  index: number;
  userId: string | null;
  name: string | null;
  hasJwt: boolean;
  hasRefreshToken: boolean;
}


/** 导入预览响应。 */
export interface TraeImportPreview {
  accounts: TraeImportPreviewAccount[];
  total: number;
}
