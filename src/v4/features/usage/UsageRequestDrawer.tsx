// 用量总览 —— 单条请求明细抽屉（点击日志行打开）。

import { Chip, KV, V4Drawer } from "@/v4/ui";
import type { RequestLog } from "@/lib/api/usage-stats";
import { appTypeLabel, formatDateTime, formatTokens, formatUsd, statusLabel } from "./format";

interface UsageRequestDrawerProps {
  log: RequestLog | null;
  onClose: () => void;
}

export function UsageRequestDrawer({ log, onClose }: UsageRequestDrawerProps) {
  if (!log) return null;
  const ok = log.statusCode < 400;

  return (
    <V4Drawer title="请求明细" onClose={onClose} wide data-role="usage-request-drawer">
      <div className="stack" style={{ gap: 12 }}>
        <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
          <Chip tone={ok ? "ok" : "bad"}>{statusLabel(log.statusCode)}</Chip>
          <Chip outline>{appTypeLabel(log.appType)}</Chip>
          <Chip outline>{log.model}</Chip>
          {log.pricingModel ? <Chip tone="info">计价模型：{log.pricingModel}</Chip> : null}
        </div>

        <div className="card" style={{ padding: 12 }}>
          <div className="card-head" style={{ marginBottom: 8 }}>
            <h3 style={{ fontSize: 13 }}>基本信息</h3>
          </div>
          <KV k="请求 ID"><span className="mono tiny">{log.requestId}</span></KV>
          <KV k="时间">{formatDateTime(log.createdAt)}</KV>
          <KV k="供应商">{log.providerName ?? log.providerId}</KV>
          <KV k="应用">{appTypeLabel(log.appType)}</KV>
          <KV k="模型">{log.model}</KV>
          {log.requestModel ? <KV k="请求模型">{log.requestModel}</KV> : null}
          {log.latencyMs != null ? <KV k="延迟">{log.latencyMs} ms</KV> : null}
          {log.dataSource ? <KV k="数据来源">{log.dataSource}</KV> : null}
        </div>

        <div className="card" style={{ padding: 12 }}>
          <div className="card-head" style={{ marginBottom: 8 }}>
            <h3 style={{ fontSize: 13 }}>Token 拆分</h3>
          </div>
          <KV k="输入 Tokens">{formatTokens(log.inputTokens)}</KV>
          {log.freshInputTokens != null ? (
            <KV k="新增输入 Tokens">{formatTokens(log.freshInputTokens)}</KV>
          ) : null}
          <KV k="输出 Tokens">{formatTokens(log.outputTokens)}</KV>
          <KV k="缓存读取">{formatTokens(log.cacheReadTokens)}</KV>
          <KV k="缓存写入">{formatTokens(log.cacheCreationTokens)}</KV>
        </div>

        <div className="card" style={{ padding: 12 }}>
          <div className="card-head" style={{ marginBottom: 8 }}>
            <h3 style={{ fontSize: 13 }}>成本拆分（USD）</h3>
          </div>
          <KV k="输入成本">{formatUsd(log.inputCostUsd)}</KV>
          <KV k="输出成本">{formatUsd(log.outputCostUsd)}</KV>
          <KV k="缓存读成本">{formatUsd(log.cacheReadCostUsd)}</KV>
          <KV k="缓存写成本">{formatUsd(log.cacheCreationCostUsd)}</KV>
          <KV k="合计成本">
            <b>{formatUsd(log.totalCostUsd)}</b>
          </KV>
        </div>

        {log.errorMessage ? (
          <div className="notice bad" style={{ whiteSpace: "pre-wrap", wordBreak: "break-word" }}>
            <b>错误信息</b>
            <div className="tiny" style={{ marginTop: 4 }}>{log.errorMessage}</div>
          </div>
        ) : null}
      </div>
    </V4Drawer>
  );
}
