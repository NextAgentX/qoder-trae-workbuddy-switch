import type { ClientLimitEntry, ClientLimitsResponse } from "@/lib/types";

/** 与 core 的 DEFAULT_SINCE_DAYS 一致，网关被动标记始终取默认窗口。 */
export const DEFAULT_LIMIT_DAYS = 7;

export function clientName(entry: ClientLimitEntry): string {
  return entry.source === "codebuddy" ? "CodeBuddy" : "WorkBuddy";
}

export function limitRowKey(entry: ClientLimitEntry): string {
  return JSON.stringify([
    clientName(entry), entry.accountUid, entry.model,
    String(entry.code ?? entry.codeText ?? ""), entry.resetAt,
  ]);
}

/** 保留后端的顺序（仍受限优先、同状态最近优先），未知账号只显示在台账。 */
export function accountLimits(data?: ClientLimitsResponse) {
  const byUid = new Map<string, ClientLimitEntry[]>();
  let nextReset: number | undefined;
  for (const entry of data?.limits ?? []) {
    if (entry.state === "recovered") continue;
    if (entry.resetAt !== null && (nextReset === undefined || entry.resetAt < nextReset)) {
      nextReset = entry.resetAt;
    }
    if (!entry.accountUid) continue;
    const group = byUid.get(entry.accountUid);
    if (group) group.push(entry);
    else byUid.set(entry.accountUid, [entry]);
  }
  return { byUid, nextReset };
}
