/**
 * 凭据健康时间线 / 失效四态的共享派生规则（B1 / B3）。
 *
 * 抽成纯函数便于单测：WB / Trae / Qoder 三个账号页只做装配，归因文案与四态标签
 * 口径在这里收口，避免同一类失败在不同界面说出不同的话。
 */

import type { Translate } from "@/lib/i18n";
import type { TranslationKey } from "@/locales/zh";
import type { DetailSection, DetailRow } from "@/components/account-detail-drawer";
import type { CredentialHealthTimelineEvent } from "@/lib/types";
import { formatDate } from "@/lib/format";

/// B3 · 失效四态（与后端 `error_code.rs::FailureState` 的协议标识逐字对齐）。
export type FailureState =
  | "local_expired"
  | "revoked"
  | "device_unavailable"
  | "transient";

/** 归因 verdict 的 i18n 键。后端口径为 `externalRevocation` / `reuseSuspected` / `unknown`。 */
function verdictKey(verdict: string): string {
  switch (verdict) {
    case "externalRevocation":
      return "settings.credentialHealth.verdictExternal";
    case "reuseSuspected":
      return "settings.credentialHealth.verdictReuse";
    default:
      return "settings.credentialHealth.verdictUnknown";
  }
}

/** 归因 verdict 的可读标签（当前语言）。 */
export function verdictLabel(verdict: string, translate: Translate): string {
  return translate(verdictKey(verdict) as TranslationKey);
}

/** 四态标签的 i18n 键。 */
function failureStateKey(state: FailureState): string {
  switch (state) {
    case "local_expired":
      return "shared.failureState.localExpired";
    case "revoked":
      return "shared.failureState.revoked";
    case "device_unavailable":
      return "shared.failureState.deviceUnavailable";
    case "transient":
      return "shared.failureState.transient";
  }
}

/** 四态可读标签（当前语言）。 */
export function failureStateLabel(state: FailureState, translate: Translate): string {
  return translate(failureStateKey(state) as TranslationKey);
}

/** 四态「下一步动作」标签（当前语言）。 */
export function failureStateNextAction(state: FailureState, translate: Translate): string {
  return translate(`${failureStateKey(state)}.nextAction` as TranslationKey);
}

/**
 * B3 · 失效四态归类输入（三平台既有信号的只读消费；不新增后端契约）。
 *
 * 字段刻意宽松：WB 走 `needsRelogin` + `needsReloginReason` + `refreshTransientError`；
 * Trae 走 `jwtStatus` / `cooldownReason`；Qoder 走 `expiresAt` / 凭据摘要原因。
 */
export interface FailureStateInput {
  /** 后端 / 上游给出的可读原因（业务码、HTTP 片段都在内）。 */
  reason?: string | null;
  /** 已知 HTTP 状态码（调用方拿得到才传）。 */
  code?: number | null;
  /** 凭据本地已过期（WB/Qoder `expiresAt` 过期、Trae `jwtStatus === "expired"`）。 */
  expired?: boolean;
  /** 后端标记需重新登录（WB `needsRelogin`）。 */
  needsRelogin?: boolean;
  /** 暂时刷新失败原因（WB `refreshTransientError`）；有值按 transient 收口。 */
  transientError?: string | null;
  /** 终态作废信号（Trae `SessionDead` / `RefreshDead`）：不会自己好，归 revoked。 */
  terminal?: boolean;
  /** 可自愈的暂时失败（Trae 限流 / 上游抖动冷却）：归 transient。 */
  retryable?: boolean;
}

const REVOKED_KEYS = ["invalid_grant", "revoked", "12153", "unauthorized"];
const TRANSIENT_KEYS = ["timeout", "dns", "network", "connection", "transient", "unreachable"];
const DEVICE_KEYS = ["device", "4014", "unavailable", "not running", "client missing"];

function reasonHits(reason: string, keys: readonly string[]): boolean {
  const lower = reason.toLowerCase();
  return keys.some((key) => lower.includes(key));
}

/**
 * B3 · 把三平台既有失效信号归类为四态；判不准时返回 `null`（不渲染徽章，不臆断吊销）。
 *
 * 关键词 / 状态码口径与后端 `error_code.rs::FailureState::classify` 逐字对齐：
 * 吊销词 / 400·401·403 → `revoked`；网络词 / 5xx → `transient`；设备词 → `device_unavailable`；
 * 本地过期 / 需重登兜底 → `local_expired`。
 */
export function classifyFailureState(input: FailureStateInput): FailureState | null {
  const reason = [input.reason, input.transientError].filter(Boolean).join(" ");
  if (reason) {
    if (reasonHits(reason, REVOKED_KEYS)) return "revoked";
    if (reasonHits(reason, TRANSIENT_KEYS)) return "transient";
    if (reasonHits(reason, DEVICE_KEYS)) return "device_unavailable";
  }
  if (input.terminal) return "revoked";
  if (typeof input.code === "number") {
    if ((input.code === 400 || input.code === 401) || input.code === 403) return "revoked";
    if (input.code >= 500 && input.code <= 599) return "transient";
  }
  if (input.retryable || input.transientError) return "transient";
  if (input.expired || input.needsRelogin) return "local_expired";
  return null;
}

/** 四态徽章的行内色调（与抽屉既有 `bad` / `warn` 色板同源）。 */
export function failureStateTone(state: FailureState): "bad" | "warn" {
  return state === "revoked" || state === "device_unavailable" ? "bad" : "warn";
}

/**
 * 装配抽屉「失效状态」区块：徽章标签行 + 下一步动作行；`state` 为 `null` 时返回 `null`
 * （该区块不渲染，不摆空数据）。三平台复用同一份口径。
 */
export function buildFailureStateSection(
  state: FailureState | null,
  translate: Translate,
): DetailSection | null {
  if (state === null) return null;
  return {
    key: "failureState",
    title: translate("shared.failureState.sectionTitle" as TranslationKey),
    rows: [
      {
        label: translate("shared.failureState.statusLabel" as TranslationKey),
        value: failureStateLabel(state, translate),
        tone: failureStateTone(state),
      },
      {
        label: translate("shared.failureState.nextActionLabel" as TranslationKey),
        value: failureStateNextAction(state, translate),
      },
    ],
  };
}

/** 把一条时间线事件装配成抽屉一行。 */
function rowFor(event: CredentialHealthTimelineEvent, translate: Translate): DetailRow {
  const kindLabel =
    event.kind === "revoked"
      ? translate("settings.credentialHealth.lastRevoke", { time: "" }).trim()
      : translate("settings.credentialHealth.lastRefresh", { time: "" }).trim();
  const value = [kindLabel, verdictLabel(event.verdict, translate), event.detail]
    .filter(Boolean)
    .join(" · ");
  return {
    label: typeof event.at === "number" ? formatDate(event.at) : "—",
    value,
    mono: false,
  };
}

/**
 * 时间线排序：按时刻升序（旧 → 新）；缺时刻的项放末尾，同时刻保持输入原次序（稳定序）。
 *
 * 排序先于 `limit` 截取，避免乱序输入把最新的几条截掉。
 */
function sortTimeline(events: CredentialHealthTimelineEvent[]): CredentialHealthTimelineEvent[] {
  return events
    .map((event, index) => ({ event, index }))
    .sort((a, b) => {
      const aTime = typeof a.event.at === "number" ? a.event.at : null;
      const bTime = typeof b.event.at === "number" ? b.event.at : null;
      if (aTime === null && bTime === null) return a.index - b.index;
      if (aTime === null) return 1;
      if (bTime === null) return -1;
      return aTime - bTime || a.index - b.index;
    })
    .map(({ event }) => event);
}

/**
 * 装配抽屉「健康时间线」区块；事件为空时返回 `null`（该区块不渲染，不摆空数据）。
 *
 * 三平台复用同一份口径：刷新成功 / 被吊销 / 归因 / 距上次刷新间隔，先按时刻升序排好，
 * 再取前 `limit` 条；缺时刻的项排末尾。
 */
export function buildHealthTimelineSection(
  events: CredentialHealthTimelineEvent[],
  translate: Translate,
  limit = 8,
): DetailSection | null {
  if (events.length === 0) return null;
  const rows = sortTimeline(events)
    .slice(0, limit)
    .map((event) => rowFor(event, translate));
  return {
    key: "healthTimeline",
    title: translate("shared.drawer.health.title"),
    rows,
  };
}
