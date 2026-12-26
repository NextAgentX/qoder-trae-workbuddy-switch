// 账号页抽屉组共享常量 / 小工具（S6）。
// 只放纯数据与无 React 依赖的函数，便于抽屉组件与后续 vitest 复用。

import type { AccountTokenTodayEntry } from "@/lib/types";
import type { Scope } from "@/lib/scope";
import type { V4Account } from "../../useAccountsData";
import { formatCreditNumber } from "../../accounts-credit";
import { formatDateTime as formatSharedDateTime, formatTokens } from "../shared/format";

/**
 * 导入 / 导出账号备份支持的网关作用域（accounts_import / accounts_export 真实命令口径：
 * WorkBuddy / Trae / Qoder 三平台；豆包 / Loomy / 小浣熊为独立账本，不走该备份格式）。
 */
export const GATEWAY_ACCOUNT_SCOPES: Scope[] = [
  "wb-cn",
  "wb-global",
  "trae-cn",
  "trae-global",
  "qoder-cn",
  "qoder-global",
];

/**
 * 回收站聚合读取的全部可登录 Agent 作用域（account_trash_list 按 scope 隔离，allSettled 容错）。
 * v14 W9 起含图2 客户端 Agent 的作用域；这些作用域尚未并入 src/lib/scope 的 Scope 联合，
 * 因此此处按 string 处理，调用方按既有 Scope 签名传入。
 */
export const ALL_ACCOUNT_SCOPES: readonly string[] = [
  "wb-cn",
  "wb-global",
  "trae-cn",
  "trae-global",
  "qoder-cn",
  "qoder-global",
  "doubao-cn",
  "loomy-cn",
  "raccoon-cn",
  // v14 W9：图2 客户端 Agent 的作用域（手动导入账号入库后纳入同一台账）。
  "kimi-cn",
  "zcode-cn",
  "codebuddy-cn",
  "gemini-cn",
  "copilot-cn",
  "pi-cn",
  "grokbuild-cn",
  "mcode-cn",
  "agy-cn",
  "omp-cn",
];

/** 导出 / 删除回传键：WorkBuddy=id，Trae=userId，Qoder=uid（与 AccountsPage.setCurrent 同一兜底口径）。 */
export function accountWireId(account: V4Account): string {
  return account.rawId || account.ref.split(":")[1] || account.ref;
}

/** 回收站时间格式（ms → YYYY-MM-DD HH:mm，本地时区；二.8 起走 shared 选项化 full 口径，输出不变）。 */
export function formatTrashTime(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "—";
  return formatSharedDateTime(ms, { style: "full", fallback: "—" });
}

/** 导出备份文件名：buddy-switch-accounts-YYYY-MM-DD.json（与旧导出对话框一致）。 */
export function accountsExportFileName(): string {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `buddy-switch-accounts-${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}.json`;
}

/* ── 卡片指标：今日消耗 Token / 今日签到语义色 ─────────────────────────────── */

/**
 * 今日消耗 Token 合计 = 客户端（入 + 出）+ 网关（入 + 出）。
 * `entry` 缺席或字段非法 ⇒ `null`（未知，**绝不当 0**）；`entry` 里的 0 是真实 0。
 */
export function todayTokensTotal(entry: AccountTokenTodayEntry | null | undefined): number | null {
  if (!entry) return null;
  const total = entry.clientIn + entry.clientOut + entry.gatewayIn + entry.gatewayOut;
  return Number.isFinite(total) ? total : null;
}

/**
 * 卡片「今日消耗 Token」的展示串（与旧账号卡同一套诚实边界）：
 * - `entry` 缺席 / 未知 ⇒「—」；
 * - 真实 0 ⇒「0」；
 * - `truncated`（网关今日日志可能被裁）⇒ 网关部分只是下界 ⇒ 整串带 `≥`。
 */
export function formatTodayTokens(
  entry: AccountTokenTodayEntry | null | undefined,
  truncated: boolean,
): string {
  const total = todayTokensTotal(entry);
  if (total === null) return "—";
  const text = formatTokens(total);
  return truncated ? `≥${text}` : text;
}

/**
 * 卡片「今日消耗 Token」的悬停明细（客户端 / 网关 各自 输入·输出）。
 * 客户端与网关是两条独立记录，两侧都非零时追加「可能重复计数」说明；`truncated` 时说明网关为下界。
 * `entry` 缺席 ⇒ 空串（无明细可讲）。
 */
export function todayTokensBreakdown(
  entry: AccountTokenTodayEntry | null | undefined,
  truncated: boolean,
): string {
  if (!entry) return "";
  const parts = [
    `客户端 入 ${formatCreditNumber(entry.clientIn)} · 出 ${formatCreditNumber(entry.clientOut)}`,
    `网关 入 ${formatCreditNumber(entry.gatewayIn)} · 出 ${formatCreditNumber(entry.gatewayOut)}`,
  ];
  const clientTotal = entry.clientIn + entry.clientOut;
  const gatewayTotal = entry.gatewayIn + entry.gatewayOut;
  if (clientTotal > 0 && gatewayTotal > 0) {
    parts.push("客户端与网关为两条独立记录，同一请求可能重复计数");
  }
  if (truncated) parts.push("网关今日日志可能已被裁剪，网关用量为下界（实际更多）");
  return parts.join("；");
}

/** 今日签到状态的语义色档：ok=已签到 / warn=未签到 / info=冷却中 / muted=未开放·不适用·已停用·未知。 */
export type CheckinTone = "ok" | "warn" | "info" | "muted";

export interface CheckinState {
  label: string;
  tone: CheckinTone;
  /** 直接挂到指标值 / 表格单元格上的语义色类名（见 v4.css 的 `.acct-checkin-*`）。 */
  className: string;
}

/**
 * 今日签到状态（卡片指标与表格同列共用的唯一口径）。
 *
 * 判定顺序与旧 `checkinLabelOf` 逐条一致，只是同时给出语义色档 —— 文案与颜色一处产出，
 * 避免「同一状态两处不同色 / 不同词」。`isExternal` 由调用方按原有口径传入。
 */
export function checkinStateOf(account: V4Account, isExternal: boolean): CheckinState {
  const state = (label: string, tone: CheckinTone): CheckinState => ({
    label,
    tone,
    className: `acct-checkin-${tone}`,
  });
  const checkinBlocked = Boolean(account.checkinDetail?.unsupported)
    || (account.platform === "qoder" && (account.checkinDetail?.active === false || account.checkinDetail?.status === "DISABLED"));
  if (account.upstreamId) {
    if (account.upstreamDisabled) return state("已停用", "muted");
    if (!account.upstreamCheckinReady) return state("未开放", "muted");
  }
  if (account.checkedIn === true) return state("已签到", "ok");
  if (checkinBlocked) return state("未开放", "muted");
  if (account.checkedIn === false) return state("未签到", "warn");
  if (isExternal) return state("不适用", "muted");
  if (account.cooling) return state("冷却中", "info");
  return state("—", "muted");
}
