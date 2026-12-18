/**
 * Trae 账号页（`TraeAccountsPage.tsx`）抽离出的无副作用纯函数。
 *
 * 不依赖 React / DOM；`t` 作为参数注入（`Translate` 是纯查找函数），
 * 页面保留全部 JSX、事件处理与组件签名。
 */
import { displayText } from "@/lib/display-text";
import type { Translate } from "@/lib/i18n";
import type { TraeAccount } from "@/lib/trae-types";

/** 跳过原因 → 文案（issue #305）；未知原因原样回显，不吞掉诊断信息。 */
export function traeSkipReasonLabel(t: Translate, reason: string): string {
  switch (reason) {
    case "checked_today":
      return t("trae.page.accounts.skipReason.checked_today");
    case "jwt_expired":
      return t("trae.page.accounts.skipReason.jwt_expired");
    case "jwt_unknown":
      return t("trae.page.accounts.skipReason.jwt_unknown");
    case "cooldown":
      return t("trae.page.accounts.skipReason.cooldown");
    case "scope_filtered":
      return t("trae.page.accounts.skipReason.scope_filtered");
    default:
      return reason;
  }
}

/** 账号展示名（表格 / 无障碍标签共用；过 `displayText` 归一，防脏值白屏）。 */
export function traeAccountDisplayName(account: TraeAccount): string {
  return displayText(account.name) || `UID · ${displayText(account.userId) ?? "—"}`;
}

/**
 * Trae 账号可用积分 —— **未知就是 `null`，不要回落成 0**（issue #186）。
 * 与原页面内 `traeCreditsOrNull` 一致：`remainingCredits ?? credits ?? null`。
 */
export function traeCreditsOrNull(account: TraeAccount): number | null {
  return account.remainingCredits ?? account.credits ?? null;
}

/** 排序用数值版（未知按 0 参与「积分优先」排序 ⇒ 落在最后，符合直觉）。 */
export function traeCredits(account: TraeAccount): number {
  return traeCreditsOrNull(account) ?? 0;
}
