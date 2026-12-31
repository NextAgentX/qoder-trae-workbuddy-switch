// Wave C · C1：会话详情用量汇总（纯函数）。
//
// 数据来源就是读者已经解析出来的 `SessionMessage.meta`（token / 缓存由各 provider 解析器
// 归一成 `meta.tokens.*`）。因此这里**不读后端、不重扫文件**，也不做任何估算：
// - `realTotalTokens = 输入 + 输出 + 缓存写入 + 缓存读取`（Anthropic 口径：input 不含缓存）；
// - `totalCost` 只有消息自带 `costUsd` 时才求和；当前解析器未提供费用时返回 `null`，
//   汇总行据此不显示金额（**不按价表估算**，避免把估算值当账单）。
//
// 没有任何带 usage 的消息时返回 `null`（汇总行隐藏），而不是 0 —— 0 会被误读成「真的没花」。
import type { SessionMessage } from "./types";

export interface SessionUsageSummaryData {
  /** 带 usage 的消息条数（≈ 请求数）。 */
  totalRequests: number;
  /** 消息自带费用之和；无任何 `costUsd` 时为 `null`。 */
  totalCost: number | null;
  totalInputTokens: number;
  totalOutputTokens: number;
  totalCacheCreationTokens: number;
  totalCacheReadTokens: number;
  /** 输入 + 输出 + 缓存写入 + 缓存读取。 */
  realTotalTokens: number;
}

function finiteNonNegative(value: number | undefined): number {
  return typeof value === "number" && Number.isFinite(value) && value > 0 ? value : 0;
}

export function summarizeSessionUsage(
  messages: SessionMessage[],
): SessionUsageSummaryData | null {
  let totalRequests = 0;
  let totalInputTokens = 0;
  let totalOutputTokens = 0;
  let totalCacheCreationTokens = 0;
  let totalCacheReadTokens = 0;
  let totalCost = 0;
  let hasCost = false;

  for (const message of messages) {
    const meta = message.meta;
    if (!meta) continue;
    const hasUsage =
      meta.inputTokens != null ||
      meta.outputTokens != null ||
      meta.cacheReadTokens != null ||
      meta.cacheWriteTokens != null ||
      meta.costUsd != null;
    if (!hasUsage) continue;
    totalRequests += 1;
    totalInputTokens += finiteNonNegative(meta.inputTokens);
    totalOutputTokens += finiteNonNegative(meta.outputTokens);
    totalCacheCreationTokens += finiteNonNegative(meta.cacheWriteTokens);
    totalCacheReadTokens += finiteNonNegative(meta.cacheReadTokens);
    if (typeof meta.costUsd === "number" && Number.isFinite(meta.costUsd)) {
      totalCost += meta.costUsd;
      hasCost = true;
    }
  }

  if (totalRequests === 0) return null;
  return {
    totalRequests,
    totalCost: hasCost ? totalCost : null,
    totalInputTokens,
    totalOutputTokens,
    totalCacheCreationTokens,
    totalCacheReadTokens,
    realTotalTokens:
      totalInputTokens +
      totalOutputTokens +
      totalCacheCreationTokens +
      totalCacheReadTokens,
  };
}
