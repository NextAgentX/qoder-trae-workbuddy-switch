// 会话用量汇总：本项目后端暂未提供「会话日志导入用量」，返回空使汇总行隐藏。
export function useSessionUsageSummary(_providerId: string, _sessionId: string) {
  return { data: null as null | {
    totalRequests: number;
    totalCost?: string | number;
    totalInputTokens: number;
    totalOutputTokens: number;
    totalCacheCreationTokens: number;
    totalCacheReadTokens: number;
    realTotalTokens: number;
  } };
}