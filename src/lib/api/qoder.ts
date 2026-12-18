// WS-5：本文件由 src/lib/api.ts 按域机械拆分（qoder）。函数体/签名/运行行为保持不变；
// 共享基础设施见 ./client.ts，对外统一由 src/lib/api.ts barrel 重导出。

import type { GatewayUsageDim } from "../types";
import { type Scope } from "../scope";
import type { QoderGatewayConfigRaw } from "../qoder-gateway";
import { type CheckinStatusEntry, type GatewayPoolExclusionItem, type KeyPolicy, type KeyUsageSnapshot, call } from "./client";



/** Qoder 的网关逐日账本 —— 与 {@link getTraeGatewayUsageDim} 同一形状与口径。 */
export function getQoderGatewayUsageDim(scope?: string): Promise<GatewayUsageDim> {
  return call<GatewayUsageDim>(
    "get_qoder_gateway_usage_dim",
    scope ? { scope } : undefined,
  );
}


/** Qoder 侧：设置 / 取消排除（`scope` 形如 `qoder-cn`）。 */
export function setQoderGatewayPoolExclusion(
  scope: string,
  uid: string,
  excluded: boolean,
  note = ""
): Promise<{ scope: string; items: GatewayPoolExclusionItem[] }> {
  return call("set_qoder_gateway_pool_exclusion", { scope, uid, excluded, note });
}


// ---------------------------------------------------------------------------
// Qoder（第三个平台）
// ---------------------------------------------------------------------------
//
// ★ 全部命令**参数化 `scope`**：双区域是两本互不相通的账号库，缺 scope 就无从判断
//   该读哪本。`scope` 由 `resolve_scope_param` 在 core 侧 **fail-closed** 解析
//   （拼错即拒，绝不回落默认作用域）—— 前端这边只负责**如实传**。

/** Qoder 账号列表（按区域）。 */
export function getQoderAccounts(scope: Scope): Promise<QoderAccountsView> {
  return call<QoderAccountsView>("get_qoder_accounts", { scope });
}


/** 本机凭据来源探测（只读；**不落库**）。 */
export function getQoderLocalSources(scope: Scope): Promise<QoderLocalSourcesView> {
  return call<QoderLocalSourcesView>("get_qoder_local_sources", { scope });
}


/** 从本机已登录的 Qoder 客户端导入账号。 */
export function qoderImportLocal(scope: Scope): Promise<QoderImportOutcome> {
  return call<QoderImportOutcome>("qoder_import_local", { scope });
}


/** 由 PAT 导入一条账号（纯本地，不访问上游）。 */
export function qoderImportPat(
  scope: Scope,
  pat: string,
  nickname?: string,
): Promise<QoderImportOutcome> {
  return call<QoderImportOutcome>("qoder_import_pat", { scope, pat, nickname: nickname ?? null });
}


/** 改备注（唯一的「只改一个字段」入口）。 */
export function qoderSetAccountRemark(
  scope: Scope,
  uid: string,
  remark: string | null,
): Promise<{ ok: boolean }> {
  return call<{ ok: boolean }>("qoder_set_account_remark", { scope, uid, remark });
}


/** 删除一条账号。 */
export function qoderDeleteAccount(scope: Scope, uid: string): Promise<{ ok: boolean }> {
  return call<{ ok: boolean }>("qoder_delete_account", { scope, uid });
}


/** 刷新一条 Qoder 账号的令牌（device / job / PAT 三路由；见 `qoder::refresh` 模块头）。 */
export interface QoderRefreshResult {
  ok: boolean;
  uid: string;
  /** `device` / `job` / `pat-exchange`。 */
  plan: string;
  accessTokenMasked: string;
  /** 新令牌过期时刻（毫秒时间戳）。 */
  expiresAt: number;
}


export function qoderRefreshAccount(scope: Scope, uid: string): Promise<QoderRefreshResult> {
  return call<QoderRefreshResult>("qoder_refresh_account", { scope, uid });
}


/** 一条账号的签到状态行（`ok=false` 时带 `error`；`unavailable` 是区域级结论）。 */
export interface QoderCheckinRow {
  uid: string;
  name: string;
  ok: boolean;
  error?: string;
  unavailable?: boolean;
  status?: string;
  active?: boolean;
  todayCheckedIn?: boolean;
  streakDays?: number;
  totalClaimDays?: number;
  rewardCredits?: number;
  totalRewardCredits?: number;
  nextClaimAt?: number;
  lastClaimedAt?: number;
  /**
   * 状态来自哪条通道：`campaign`（活动平台，现行）/ `legacy`（旧签到通道兜底）。
   *
   * ⚠️ 只有 `campaign` 才能表达「本区域有活动但今天领不到」；`legacy` 只说明
   * 「活动平台这一发没打上」，不能据此告诉用户「未开放」。
   */
  source?: string;
  /** 风控身份来源：`runtime-info`（官方组件）/ `derived`（派生兜底）。 */
  identity?: string;
  /** 机器头状态：`native`（发了全套）/ `omitted`（一个都没发，见 `hint`）。 */
  machineHeaders?: string;
  /** 后端给出的可读说明（国际版无客户端时为什么会看不到活动）。 */
  hint?: string;
  /** 本地台账今天是否已盖章（只作提示，判据永远是 `todayCheckedIn`）。 */
  stampedToday?: boolean;
  /** 今日可得 / 今日已得 / 累计（活动平台口径）。 */
  dailyCredit?: number;
  todayCredit?: number | null;
  totalCredits?: number;
}


/** 区域签到视图（国际版 `unavailable=true` + `reason`，不代表失败）。 */
export interface QoderCheckinStatusView {
  region: string;
  unavailable: boolean;
  reason: string | null;
  summary: { total: number; checked: number; claimable: number };
  accounts: QoderCheckinRow[];
}


export function qoderCheckinStatus(scope: Scope): Promise<QoderCheckinStatusView> {
  return call<QoderCheckinStatusView>("qoder_checkin_status", { scope });
}


/**
 * 逐账号「今日签到状态」（`qoder_checkin_status_map`；issue #47）。
 *
 * 与 Trae 侧、WB 侧**同一个条目形状**（`CheckinStatusEntry`），前端共用一套渲染。
 * 边界：未知 uid 不进 map（显示「—」）；`ok:false` ⇒ 「读不到」；国际版接口不存在时
 * 条目带上游原因，前端据此显示「本区域未开放」而不是「未签到」。
 */
export function qoderCheckinStatusMap(
  scope: Scope,
  accountIds: string[],
): Promise<Record<string, CheckinStatusEntry>> {
  if (accountIds.length === 0) return Promise.resolve({});
  return call("qoder_checkin_status_map", { scope, accountIds: accountIds.join(",") });
}


/** 单账号签到结果（状态驱动：`already` 幂等 / `disabled` 活动未开放）。 */
export interface QoderCheckinClaimResult {
  ok: boolean;
  uid: string;
  already?: boolean;
  disabled?: boolean;
  rewardCredits?: number;
  status?: string;
  rechecked?: boolean;
}


export function qoderCheckinClaim(scope: Scope, uid: string): Promise<QoderCheckinClaimResult> {
  return call<QoderCheckinClaimResult>("qoder_checkin_claim", { scope, uid });
}


/** 自动签到台账里的一轮。 */
export interface QoderCheckinLogEntry {
  atMs: number;
  /** `YYYY-MM-DD HH:MM:SS`（本地时区）。 */
  at: string;
  total: number;
  okCount: number;
  /** 本轮真领到的额度合计。 */
  earned: number;
  /** 本轮**确实领到**（而不是只重复签了已领的实例）。 */
  progress: boolean;
  failures: number;
  /** 非空 = 已排到这个时刻（epoch ms）再跑一轮（上游 10:00 才刷新实例）。 */
  retryAtMs: number | null;
  accounts: Array<{
    uid: string;
    name: string;
    ok: boolean | null;
    already: boolean | null;
    earned: number | null;
    disabled: boolean | null;
    error: string | null;
  }>;
}


/**
 * 自动签到台账（**只读**，本地文件，零上游请求）。
 *
 * 后台签到不会弹任何提示；没有它，「跑了但今日实例已领完」「上游报错」「压根没跑」
 * 在界面上三者无法区分 —— 这正是用户报「Qoder 总是没有自动签到」时缺的那块证据。
 */
export interface QoderCheckinLogView {
  region: string;
  /** 最近的在前。 */
  entries: QoderCheckinLogEntry[];
  pendingRetryMs: number | null;
}


export function qoderCheckinLogs(scope: Scope): Promise<QoderCheckinLogView> {
  return call<QoderCheckinLogView>("qoder_checkin_logs", { scope });
}


/** Pro 升级包资格（**只读**；`available=false` = 活动已下线/本区域没有 ⇒ 不渲染入口）。 */
export interface QoderProPackStatus {
  available: boolean;
  eligible: boolean;
  /** 真正的失败（网络/5xx）；「不可领」不是错误。 */
  error?: string | null;
}


export interface QoderProPackClaimResult {
  ok: boolean;
  /** 已领过（幂等成功）。 */
  already: boolean;
  /** 活动是否仍在线；`false` ⇒ 入口应当消失。 */
  available: boolean;
  message: string;
}


/** 查询 Pro 升级包资格（单账号）。 */
export function qoderProPackStatus(scope: Scope, uid: string): Promise<QoderProPackStatus> {
  return call<QoderProPackStatus>("qoder_pro_pack_status", { scope, uid });
}


/** 领取 Pro 升级包（幂等；已领过返回 `ok=true, already=true`）。 */
export function qoderProPackClaim(
  scope: Scope,
  uid: string,
): Promise<QoderProPackClaimResult> {
  return call<QoderProPackClaimResult>("qoder_pro_pack_claim", { scope, uid });
}


// ---------------------------------------------------------------------------
// issue #111 · Qoder 网页端逐资源包明细
// ---------------------------------------------------------------------------
//
// ⚠️ 这三条**仅桌面端可用**：逐包数据在网页端私有接口，只认浏览器登录后的会话
// Cookie，而只有 Tauri 的 `Webview::cookies()` 能读到它。headless 形态（Docker /
// npm CLI / 裸二进制）调用会得到结构化的「仅桌面端可用」错误 —— 那**不是**「该账号
// 没有资源包」，两者不得混为一谈。

/** 逐包探针结果（认领会话 + 取一次明细；`raw` 是上游原始响应，不含 Cookie）。 */
export interface QoderWebCreditProbe {
  /** 是否拿到了会话（`window` 现读 / `staged` 关窗前暂存 / `stored` 缓存）。 */
  hasSession: boolean;
  /** 会话来源：登录窗现读 / 关窗前暂存 / 本地缓存 / 无。 */
  source?: "window" | "staged" | "stored" | "none";
  cookieCount: number;
  /** 只给名称，**不含值**（Cookie 等价于完整身份凭据）。 */
  cookieNames: string[];
  /** 会话归属者是否与 `uid` 一致；不一致 ⇒ 明细必须丢弃。 */
  uidMatches?: boolean;
  /** 响应形状摘要（分组名 / 行数 / 行内键名），不含额度数值。 */
  shape?: unknown;
  /** 解析后的资源包（S3，字段映射由真样本锚定）。 */
  packs?: QoderCreditPack[];
  /** 上游原始响应（仅探针返回）。 */
  raw?: unknown;
  message?: string;
}


/**
 * 打开（或前置）**该账号**的 Qoder 网页端登录窗，供用户登录一次。
 *
 * ★ 必须带 `uid`：登录窗与 Cookie 槽位都按账号分家，多账号可以各开一个窗并行登录；
 * 不带 uid 就会「登录 B 顶掉 A」（#155）。
 */
export function qoderWebLoginOpen(
  scope: Scope,
  uid: string,
): Promise<{ opened: boolean; url: string; label?: string }> {
  return call<{ opened: boolean; url: string; label?: string }>("qoder_web_login_open", {
    scope,
    uid,
  });
}


/** 关闭**该账号**的 Qoder 网页端登录窗（已关闭 ⇒ `closed=false`，不报错）。 */
export function qoderWebLoginClose(scope: Scope, uid: string): Promise<{ closed: boolean }> {
  return call<{ closed: boolean }>("qoder_web_login_close", { scope, uid });
}


/** 收割会话 Cookie 并探一次逐包接口（取证；命中即缓存，供下次免登录）。 */
export function qoderWebCreditPacksProbe(
  scope: Scope,
  uid: string,
): Promise<QoderWebCreditProbe> {
  return call<QoderWebCreditProbe>("qoder_web_credit_packs_probe", { scope, uid });
}


/** 网页会话状态（前端据此决定显示「登录」还是「已登录 / 需重新登录」）。 */
export interface QoderWebSessionStatus {
  /** 有新鲜且 uid 匹配的会话。 */
  hasSession: boolean;
  /** 有缓存但已过期或换过账号 ⇒ 该引导重新登录，而非当作「已登录」。 */
  expired: boolean;
  /**
   * 有会话但**还没被 uid 认领**（关窗前刚收割到）。
   *
   * ★ 这是「登录完关窗、还没探过一次」这个真实时刻的状态：此时 `hasSession` 仍是 false，
   * 但用户已经登录了 —— 界面必须给「读取逐包」而不是再说一次「去登录」。
   */
  pending?: boolean;
  source: "window" | "staged" | "stored" | "none";
  cookieNames: string[];
  savedAtMs: number;
  verifiedAtMs: number;
}


/**
 * 登录窗里现有的 Cookie（**只有名称 / 条数 / 指纹，没有值**）。
 *
 * 用途：前端轮询它来判断「用户是否已经在窗口里登录完」。为什么不轮询 probe ——
 * probe 一旦拿到非空 Cookie 就会真打上游，未登录时的匿名 Cookie 换来 401，
 * 401 又会清缓存，40 次轮询就是一串注定失败的请求 + 反复抹掉刚写的缓存。
 */
export interface QoderWebWindowCookies {
  /** 登录窗当前是否开着。 */
  windowOpen: boolean;
  cookieCount: number;
  cookieNames: string[];
  /** 集合指纹（不可逆）；空串 = 窗口没开 / 还没读到。变了即「登录态可能变了」。 */
  fingerprint: string;
}


/** 一个 Qoder 资源包（积分包）。字段名与上游 snake_case 逐字对应。 */
export interface QoderCreditPack {
  group: string;
  id?: string;
  source?: string;
  status?: string;
  limit: number;
  used: number;
  remaining: number;
  unit?: string;
  usagePercentage: number;
  isActive: boolean;
  /** 毫秒；缺省 = 无到期时间（上游 `expires_at = 0`）。 */
  expiresAtMs?: number;
}


/** 逐包汇总（后端算好，前端只显示）。 */
export interface QoderPackSummary {
  /** 有额度的包数（`limit > 0`）。 */
  count: number;
  /** 额度为 0 的占位条目数（套餐条目）。 */
  zeroCount: number;
  limit: number;
  used: number;
  remaining: number;
}


/** 「拿不到逐包」的原因 —— 前端按它选文案，不要统一显示「出错了」。 */
export type QoderPacksUnavailableReason =
  | "no_session"
  | "session_expired"
  | "session_mismatch"
  | "upstream";


export interface QoderWebCreditPacks {
  available: boolean;
  reason?: QoderPacksUnavailableReason;
  message?: string;
  packs: QoderCreditPack[];
  summary?: QoderPackSummary;
  verifiedAtMs?: number;
}


/** 读已缓存的网页会话取逐包明细（不弹登录窗；拿不到时给结构化原因）。 */
export function qoderWebCreditPacks(
  scope: Scope,
  uid: string,
): Promise<QoderWebCreditPacks> {
  return call<QoderWebCreditPacks>("qoder_web_credit_packs", { scope, uid });
}


/** 查询网页会话状态（只读）。 */
export function qoderWebSessionStatus(
  scope: Scope,
  uid: string,
): Promise<QoderWebSessionStatus> {
  return call<QoderWebSessionStatus>("qoder_web_session_status", { scope, uid });
}


/** 逐包取数的出站代理配置（两个区域各一个 URL；空 = 直连）。 */
export interface QoderWebProxyConfig {
  /** 国内版。缺省直连，一般不用填。 */
  cn: string;
  /** 国际版。国内网络直连会被上游按 IP 拦下 ⇒ 通常要填。 */
  global: string;
}


/** 读逐包出站代理配置（只读）。 */
export function qoderWebProxyGet(): Promise<QoderWebProxyConfig> {
  return call<QoderWebProxyConfig>("qoder_web_proxy_get", {});
}


/** 保存逐包出站代理配置（两个 URL 都先过后端形状校验）。 */
export function qoderWebProxySet(
  config: QoderWebProxyConfig,
): Promise<{ ok: boolean; config: QoderWebProxyConfig }> {
  return call("qoder_web_proxy_set", { config });
}


/**
 * 读**该账号**登录窗里现有的 Cookie **名称与条数**（只读、不打上游）。
 *
 * 登录窗开着时轮询它：`fingerprint` 变化 ⇒ 用户在窗口里登录完了 ⇒ 再调一次
 * {@link qoderWebCreditPacksProbe} 认领会话。副作用：后端会顺手把这份 Cookie
 * 暂存在内存里，于是渲染路径（{@link qoderWebCreditPacks}）立刻就能用上它。
 *
 * ★ 带 `uid`：多账号可能同时开着多个登录窗，不带 uid 读到的是「某个别人的窗口」。
 */
export function qoderWebWindowCookies(
  scope: Scope,
  uid: string,
): Promise<QoderWebWindowCookies> {
  return call<QoderWebWindowCookies>("qoder_web_window_cookies", { scope, uid });
}


/** 清除**该账号**的本地网页会话（「退出网页登录」；幂等）。 */
export function qoderWebSessionLogout(
  scope: Scope,
  uid: string,
): Promise<{ cleared: boolean }> {
  return call<{ cleared: boolean }>("qoder_web_session_logout", { scope, uid });
}


/** 限额护栏视图（`GET /api/qoder/gateway/quota`）。 */
export interface QoderGatewayQuotaView {
  /** 记账日期（CST，`YYYY-MM-DD`）。 */
  date: string;
  limits: {
    reserveCredits: number;
    dailyTokenLimit: number;
    /** G3：当日 credit 上限（浮点；0 = 关）。 */
    dailyCreditLimit: number;
    modelDailyTokenLimit: number;
    /** 三条是否有任意一条开着（全关时界面要说明「护栏未启用」）。 */
    enabled: boolean;
  };
  accounts: {
    uid: string;
    name: string;
    /** 今日经网关转发的 token 总量（prompt + completion）。 */
    tokens: number;
    /** 今日经网关消耗的 credits（上游 `usage.credits` 累加；浮点）。 */
    credits: number;
    perModel: { model: string; tokens: number }[];
    /** 被拦的原因代号（`null` = 放行）：`parked` / `reserve` / `daily_tokens` / `model_tokens`。 */
    blocked: string | null;
    blockedReason: string | null;
    /** 402 停放解冻时刻（毫秒；`null` = 没停放）。 */
    parkedUntil?: number | null;
    parkedReason?: string | null;
    /** 最近一次余额读数（未知 = `null`，不是 0）。 */
    creditsRemaining?: number | null;
    creditsAt?: number | null;
  }[];
}


/** 一条账号的额度行（`ok=false` 时带 `error`；部分失败不被伪装成全额）。 */
export interface QoderCreditsRow {
  uid: string;
  name: string;
  ok: boolean;
  error?: string;
  remaining?: number;
  used?: number;
  total?: number;
  isExceeded?: boolean;
  plan?: string | null;
  raw?: unknown;
}


/** 区域额度 / 套餐视图。 */
export interface QoderCreditsView {
  region: string;
  summary: { okAccounts: number; failedAccounts: number; remaining: number; total: number };
  accounts: QoderCreditsRow[];
}


export function qoderCredits(scope: Scope): Promise<QoderCreditsView> {
  return call<QoderCreditsView>("qoder_credits", { scope });
}


/**
 * 发起 Qoder 设备授权登录（PKCE S256）。
 *
 * ★ 形状与 WB 的 `oauthStart` **逐字同构**（`{loginId, verificationUri, expiresIn}`），
 * 因为前端复用同一套「发起 → 打开浏览器 → 轮询」的交互壳。差异只有一处：**必须带 scope**
 * —— 双区域各有自己的授权页与 `client_id`，缺 scope 无从判断该发哪一区的登录。
 */
export function qoderOauthStart(scope: Scope): Promise<QoderOAuthStartResult> {
  return call<QoderOAuthStartResult>("qoder_oauth_start", { scope });
}


/** 轮询一次 Qoder 登录结果（`{done, result?, error?}`；形状同 WB 的 `oauthStatus`）。 */
export function qoderOauthStatus(scope: Scope, loginId: string): Promise<QoderOAuthPollResult> {
  return call<QoderOAuthPollResult>("qoder_oauth_status", { scope, loginId });
}


/** OAuth 发起结果（与 `OAuthStartResult` 同形，独立命名以便按平台演进）。 */
export interface QoderOAuthStartResult {
  loginId: string;
  verificationUri: string;
  expiresIn: number;
}


/** OAuth 轮询结果：`result` 是**下发形态**的账号视图（不含令牌明文）。 */
export interface QoderOAuthPollResult {
  done: boolean;
  result?: QoderAccountView;
  error?: string;
}


/**
 * 一个程序位的状态（只读）。
 *
 * ★ `state` 是**四态**（`ready` / `missing` / `unreadable` / `empty`），不是布尔 ——
 * 四种状态对应四种不同的用户动作，压成「未检测到」会把用户引去重装一个装好的客户端。
 * ★ `running` 单独给：客户端在跑时不能切换（退出时内存态会覆盖我们写的）。
 */
export interface QoderProgramStatus {
  id: string;
  label: string;
  state: string;
  detail: string | null;
  running: boolean;
  /** 该程序位当前登着的账号 uid（`null` = 读不到）。 */
  currentUid: string | null;
}


export interface QoderProgramsView {
  region: string;
  programs: QoderProgramStatus[];
  /** 探测到的已装客户端版本；读不到为 `null` ⇒ Unknown（见 qoder/version_probe）。 */
  clientVersion?: string | null;
}


/** 切换结果（**不含令牌明文**，只有掩码与写入目标）。 */
export interface QoderSwitchResult {
  ok: boolean;
  program: string;
  region: string;
  uid: string;
  backupPath: string | null;
  written: { path: string; form: string; tokenMasked: string };
}


/** 程序位状态（只读）。 */
export function qoderProgramStatus(scope: Scope): Promise<QoderProgramsView> {
  return call<QoderProgramsView>("qoder_program_status", { scope });
}


/**
 * 切换账号：把该账号的凭据**写回**指定程序位的登录态。
 *
 * ⚠️ 这是写客户端文件的动作：客户端在跑时后端会拒绝（进程守卫），写后校验失败会自动还原备份。
 *
 * `closeFirst`：先**关闭**该程序位客户端、等进程消失再写回（界面「关闭并继续」按钮）。
 * 普通切换绝不要传 `true` —— 它会主动杀掉用户正在用的客户端。
 */
export function qoderSwitchAccount(
  scope: Scope,
  program: string,
  uid: string,
  closeFirst = false,
): Promise<QoderSwitchResult> {
  return call<QoderSwitchResult>("qoder_switch_account", {
    scope,
    program,
    uid,
    /* ★ camelCase：桌面端 `#[tauri::command]` 默认按 camelCase 取参，HTTP 通道也按同一
       名字读（`api.rs` 的 `closeFirst`）。两边同名才不会出现「桌面端生效、浏览器 no-op」。 */
    closeFirst,
  });
}


/** 改自定义分组（与备注同构；`null` / 空串 = 未分组）。 */
export function qoderSetAccountGroup(
  scope: Scope,
  uid: string,
  group: string | null,
): Promise<{ ok: boolean }> {
  return call<{ ok: boolean }>("qoder_set_account_group", { scope, uid, group });
}


/** 逐日用量的一天（**单位是 credits，不是 token** —— 见 `qoder::usage` 模块头）。 */
export interface QoderUsageDay {
  date: string;
  credits: number;
  requests: number;
  byModel: Array<{ model: string; credits: number }>;
}


/** 逐日用量视图。`unit` 恒为 `"credits"`；`source` 说明数据来源与局限（要展示给用户）。 */
export interface QoderUsageView {
  region: string;
  unit: string;
  days: QoderUsageDay[];
  /** Today-only date/hour buckets from timestamped client events. */
  dailyHours?: Array<{ key: string; credits: number; requests: number; byModel: Array<{ model: string; credits: number }> }>;
  totals: { credits: number; requests: number; sessions: number; models: number };
  byModel: Array<{ model: string; credits: number }>;
  /**
   * 会话排行（credits 降序，最多 200 行）。
   *
   * ⚠️ `title` 可能是**空串**（客户端那条会话没有 user 消息 / 结构不认识）——
   * 前端回落成短 id，不编「未命名会话」。
   */
  sessions: QoderUsageSession[];
  source: {
    kind: string;
    paths: string[];
    sessions: number;
    exists: boolean;
    tokenCountsAvailable: boolean;
    note: string;
  };
}


/** 一条会话的用量（会话视图的行；来自本机客户端 jsonl，按 sessionId 聚合）。 */
export interface QoderUsageSession {
  id: string;
  /** 首个 user 消息正文（截断 80 字）；空串 ⇒ 前端回落短 id。 */
  title: string;
  credits: number;
  requests: number;
  /** 该会话用过的模型（credits 降序）；空数组 = 全是没有模型名的行。 */
  models: string[];
  firstDate: string;
  lastDate: string;
}


/**
 * 逐日用量（`days` = 回看窗口，含今天；缺省由调用方决定）。
 *
 * ★ 单位是 **credits**：Qoder 客户端按 credits 计费，token 计数恒为 0 ⇒ 不伪造 token。
 */
export function qoderUsage(scope: Scope, days?: number): Promise<QoderUsageView> {
  // ⚠️ 实参必须是**对象字面量**（`check:api` 第 8 条要静态读出顶层 `scope`）——
  // 写成三元表达式会让门禁无法校验，从而漏掉「参数化只做一半」。
  return call<QoderUsageView>("qoder_usage", { scope, days: days ?? null });
}


// ---------------------------------------------------------------------------
// Qoder API 网关管理面（Tauri 命令 + webui 路由同源）
// ---------------------------------------------------------------------------
//
// ⚠️ 形状与 WB / Trae 两条网关线路**刻意对齐**（snake_case 状态视图 / 同一个脱敏
// `{keys:[…]}` 列表 / 同一份日志字段）；差异只有两处：归属轴是**区域**、
// **一个监听服务两个区域**。
//
// ⚠️ 三条命令登记在 `SCOPE_PARAMETERIZED`（`qoder_gateway_status` /
//   `get_qoder_gateway_models` / `create_qoder_api_key`）—— 参数化只做一半会在
//   桌面端与 webui 之间分叉，而构建全绿（见 `check-api-contract.cjs` 第 8 条）。

/** Qoder 网关配置（snake_case 原始形状，交给 `normalizeQoderGatewayConfig`）。 */
export function getQoderGatewayConfig(): Promise<unknown> {
  return call("get_qoder_gateway_config");
}


/** 保存配置并应用（启动 / 重启独立监听）。 */
export function saveQoderGatewayConfig(config: QoderGatewayConfigRaw): Promise<unknown> {
  return call("save_qoder_gateway_config", { config });
}


/** 网关运行状态 + 该区域账号池（`scope` 决定看哪本账号库）。 */
export function qoderGatewayStatus(scope: Scope): Promise<unknown> {
  return call("qoder_gateway_status", { scope });
}


/**
 * 限额护栏视图（逐账号当日用量 + 拦截原因 + 余额快照）。
 *
 * 与 `/gateway/status` 同一条纪律：`scope` 必填（两区两本计数文件，缺 scope 不该读任何一本）。
 */
export function qoderGatewayQuota(scope: Scope): Promise<QoderGatewayQuotaView> {
  return call<QoderGatewayQuotaView>("qoder_gateway_quota", { scope });
}


/** 对外暴露的模型清单（**未过滤**禁用 + 来源 / 原因）。`refresh` ⇒ 绕过 10 分钟缓存。 */
export function getQoderGatewayModels(scope: Scope, refresh = false): Promise<unknown> {
  // ⚠️ 两个分支都必须是**对象字面量**：门禁 `check-api-contract.cjs` 第 8 条据此校验
  //    `scope` 在场 —— 写成 `call("<cmd>", args)`（变量实参）会让「参数化只做一半」的
  //    漂移无法被机器拦住（桌面端与 webui 行为分叉，而构建全绿）。
  return refresh
    ? call("get_qoder_gateway_models", { scope, refresh: true })
    : call("get_qoder_gateway_models", { scope });
}


/** 多 Key 列表（含归属区域；脱敏）。 */
export function listQoderApiKeys(): Promise<unknown> {
  return call("list_qoder_api_keys");
}


/** 新建 Key —— **明文仅随本次响应返回**（创建时不落盘，用户选「保存到本软件」才写台账）。 */
export interface QoderCreateApiKeyResult {
  ok: boolean;
  /** 本次明文（`sk-qoder-` 前缀或用户自定义值）。 */
  key?: string;
  record?: { id: string; name: string; region: string; prefix: string };
  /** `ok === false` 时的原因（授权集不合法 / 自定义密钥重复）。 */
  error?: string;
}


export function createQoderApiKey(
  scope: Scope,
  name: string,
  customKey?: string | null,
): Promise<QoderCreateApiKeyResult> {
  return call<QoderCreateApiKeyResult>("create_qoder_api_key", {
    scope,
    name,
    customKey: customKey ?? null,
  });
}


/** 吊销 Key（置 `revokedAt`；可逆）。 */
export function revokeQoderApiKey(id: string): Promise<{ ok: boolean }> {
  return call<{ ok: boolean }>("revoke_qoder_api_key", { id });
}


/** ★ 2026-11-04：Qoder —— 用户选「保存到本软件」后落盘明文。 */
export function saveQoderApiKeyPlaintext(
  id: string,
  plaintext: string,
): Promise<{ ok: boolean }> {
  return call<{ ok: boolean }>("save_qoder_api_key_plaintext", { id, plaintext });
}


/** ★ issue #76：更新某把 Qoder Key 的策略（完整策略，非补丁）。 */
export function setQoderKeyPolicy(id: string, policy: KeyPolicy): Promise<{ ok: boolean }> {
  return call("set_qoder_key_policy", { id, policy });
}


/** ★ issue #76：读某把 Qoder Key 的用量快照。 */
export function qoderKeyUsage(id: string): Promise<KeyUsageSnapshot> {
  return call("qoder_key_usage", { id });
}


/** 撤销吊销（Key 重新可用；明文未变，客户端无需改配置）。 */
export function restoreQoderApiKey(id: string): Promise<{ ok: boolean }> {
  return call<{ ok: boolean }>("restore_qoder_api_key", { id });
}


/** 物理删除**已吊销**的 Key。 */
export function deleteQoderApiKey(id: string): Promise<{ ok: boolean }> {
  return call<{ ok: boolean }>("delete_qoder_api_key", { id });
}


/** 请求日志（元数据；条目含 `region` 归属）。 */
export function getQoderGatewayLogs(): Promise<unknown> {
  return call("get_qoder_gateway_logs");
}


/** 清空日志。 */
export function clearQoderGatewayLogs(): Promise<{ ok: boolean }> {
  return call<{ ok: boolean }>("clear_qoder_gateway_logs");
}


/** 一条 Qoder 账号的**下发形态**（**不含令牌明文**）。 */
export interface QoderAccountView {
  uid: string;
  name: string;
  nickname: string | null;
  domain: string;
  region: string;
  source: string | null;
  remark: string | null;
  /** 自定义分组（自由文本；`null` = 未分组）。 */
  group: string | null;
  expiresAt: number | null;
  hasAccessToken: boolean;
  hasRefreshToken: boolean;
  hasPersonalToken: boolean;
  accessTokenMasked: string | null;
  credential: {
    access: string | null;
    refresh: string | null;
    pat: boolean;
    unrecognized: boolean;
  };
  credentialSummary: string;
  hasCredential: boolean;
  domainMismatch: boolean;
  addedAt: string | null;
  updatedAt: string | null;
}


/** 账号列表（含归属不符计数）。 */
export interface QoderAccountsView {
  region: string;
  domain: string;
  accounts: QoderAccountView[];
  foreignDomainCount: number;
}


/** 一处本机凭据来源的探测结果。 */
export interface QoderLocalSource {
  kind: string;
  label: string;
  path: string;
  /** `missing` / `unreadable` / `empty` / `ready` —— 四态必须分开（引导动作不同）。 */
  state: "missing" | "unreadable" | "empty" | "ready";
  detail: string | null;
}


/** 本机来源探测视图。 */
export interface QoderLocalSourcesView {
  region: string;
  domain: string;
  sources: QoderLocalSource[];
}


/** 导入结果（新增 / 更新分开报，以及逐来源的问题说明）。 */
export interface QoderImportOutcome {
  region: string;
  imported?: number;
  updated?: number;
  found?: number;
  uid?: string;
  outcome?: "added" | "updated";
  masked?: string;
  problems?: Array<{ kind: string; label: string; state: string; detail: string }>;
  failed?: Array<{ uid: string; kind: string; error: string }>;
}
