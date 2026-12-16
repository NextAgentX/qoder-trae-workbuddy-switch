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
