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
 * 装配抽屉「健康时间线」区块；事件为空时返回 `null`（该区块不渲染，不摆空数据）。
 *
 * 三平台复用同一份口径：刷新成功 / 被吊销 / 归因 / 距上次刷新间隔，按时刻升序取前 `limit` 条。
 */
export function buildHealthTimelineSection(
  events: CredentialHealthTimelineEvent[],
  translate: Translate,
  limit = 8,
): DetailSection | null {
  if (events.length === 0) return null;
  return {
    key: "healthTimeline",
    title: translate("shared.drawer.health.title"),
    rows: events.slice(0, limit).map((event) => rowFor(event, translate)),
  };
}
