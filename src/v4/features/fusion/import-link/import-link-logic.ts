// COMP-04 UI 显示硬契约纯逻辑：
// 只有上游 Added 探测返回 (added=true, known=true)（statusKind=added 且 isConfirmedAdded=true）才允许显示“已接入”；
// 探测读取失败（known=false）或无探测器（Added=nil）一律显示“请在目标应用确认”，绝不显示成“已接入”或“未接入”。
import type { FusionNonfileLinkPreview } from "@/lib/api/fusion-nonfile-link";

export const CONFIRM_IN_TARGET_APP_TEXT = "请在目标应用确认";
export const ADDED_TEXT = "已接入";
export const NOT_ADDED_TEXT = "未接入";

export interface ImportLinkStatusView {
  label: string;
  tone: "ok" | "warn" | "muted";
  canClaimAdded: boolean;
  detailLines: string[];
}

export function computeImportLinkStatusView(
  raw: FusionNonfileLinkPreview | null | undefined,
): ImportLinkStatusView {
  if (!raw || raw.ok === false) {
    return {
      label: CONFIRM_IN_TARGET_APP_TEXT,
      tone: "muted",
      canClaimAdded: false,
      detailLines: raw?.error ? [String(raw.error)] : ["尚未完成目标应用 Added 探测，不能视作已接入。"],
    };
  }

  const confirmedByBackend = raw.isConfirmedAdded === true && raw.statusKind === "added";
  if (confirmedByBackend && raw.userFacingLabel === ADDED_TEXT) {
    return {
      label: ADDED_TEXT,
      tone: "ok",
      canClaimAdded: true,
      detailLines: Array.isArray(raw.checksPassed) ? raw.checksPassed : [],
    };
  }

  // 纵深防御：即便后端异常返回了“已接入”文案但 isConfirmedAdded 不为 true，UI 仍强制改写为确认提示。
  if (raw.statusKind === "not_added" && raw.isConfirmedAdded === false) {
    const label = raw.userFacingLabel === NOT_ADDED_TEXT ? NOT_ADDED_TEXT : NOT_ADDED_TEXT;
    return {
      label,
      tone: "muted",
      canClaimAdded: false,
      detailLines: Array.isArray(raw.checksFailed) ? raw.checksFailed : [],
    };
  }

  return {
    label: CONFIRM_IN_TARGET_APP_TEXT,
    tone: "warn",
    canClaimAdded: false,
    detailLines: Array.isArray(raw.checksFailed) ? raw.checksFailed : [],
  };
}

export const PROBE_MODE_OPTIONS: ReadonlyArray<{ value: string; label: string }> = [
  { value: "none", label: "刚唤起链接（未提供 Added 探测）" },
  { value: "read_failed", label: "探测读取失败（known=false）" },
  { value: "not_added", label: "探测确认尚未导入（added=false, known=true）" },
  { value: "added", label: "探测确认已导入（added=true, known=true）" },
];
