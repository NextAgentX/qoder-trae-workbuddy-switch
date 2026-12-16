/**
 * 概览「待处理」派生规则（A1 体检 / B5 吊销预警）。
 *
 * 抽成纯函数便于单测：概览页只做装配，判定口径在这里收口。
 */

import type { CredentialHealthAlert, DoctorCheckItem } from "./types";

/** 体检项里需要上概览待办的：仅 warn / fail；ok / skip 不挂待办。 */
export function doctorConcernItems(items: DoctorCheckItem[]): DoctorCheckItem[] {
  return items.filter((item) => item.status === "warn" || item.status === "fail");
}

/** 只保留当前作用域（产品 + 区域）下的吊销 / 预警账号。 */
export function alertsForScope(
  alerts: CredentialHealthAlert[],
  product: string,
  region: string,
): CredentialHealthAlert[] {
  return alerts.filter((alert) => alert.product === product && alert.region === region);
}

/**
 * A4 · 版本待办的**客户端版本**取值口径（与方向稿 §A4「客户端版本超出已验证区间」对齐）。
 *
 * 待办判越界用的是**客户端**版本（本机装的 WorkBuddy / Trae / Qoder），不是本工具自身版本。
 *
 * 取值规则：
 * - 作用域快照探测到客户端版本 ⇒ 用探测值；
 * - WorkBuddy 探测缺失时，回落 WB 切片 `status.version`（同为 WB 客户端版本）；
 * - 非 WorkBuddy 产品（Trae / Qoder）探测源缺失时返回 `null`（`unknown`）——
 *   不拿 WB 切片版本或工具版本冒充，避免把别的产品版本丢进本产品的兼容区间判定。
 */
export function pendingClientVersion(opts: {
  product: string;
  /** 作用域快照探测到的客户端版本（`ScopeStatus.clientVersion`）。 */
  scopeClientVersion?: string | null;
  /** WB 切片 `status.version`（仅 WorkBuddy 回落用）。 */
  sliceStatusVersion?: string | null;
}): string | null {
  if (opts.scopeClientVersion && opts.scopeClientVersion.trim() !== "") {
    return opts.scopeClientVersion;
  }
  if (opts.product === "workbuddy") {
    return opts.sliceStatusVersion ?? null;
  }
  return null;
}
