// 请求详情面板：点击日志行打开，展示单条请求的完整计量 / 成本 / 性能 / 错误信息。
// 对应 cc-switch RequestDetailPanel；A4 E-5 增加「复制详情」按钮（剪贴板失败降级 + 已复制反馈）。
import { useEffect, useRef, useState } from "react";
import { Check, Copy } from "lucide-react";
import { V4Drawer } from "@/v4/ui";
import type { RequestLog } from "@/lib/api/usage-stats";
import { fetchRequestDetail } from "./api";
import { useAsync } from "./useUsageData";
import {
  formatDateTime,
  formatDurationMs,
  formatFirstTokenSeconds,
  formatMoney,
  fmtInt,
  getUsageProviderLabel,
  resolveMoneyDisplay,
} from "./logic";
import { APP_DISPLAY_NAME, type UsageDisplaySettings } from "./types";

function Row({ k, children, mono }: { k: string; children: React.ReactNode; mono?: boolean }) {
  return (
    <div className="cc-detail-row">
      <span className="cc-detail-k">{k}</span>
      <span className={`cc-detail-v${mono ? " cc-mono" : ""}`}>{children}</span>
    </div>
  );
}

/** 剪贴板写入：优先 Clipboard API，失败 / 非安全上下文降级到 textarea + execCommand。 */
async function copyToClipboard(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // 继续走降级路径
  }
  try {
    const textarea = document.createElement("textarea");
    textarea.value = text;
    textarea.setAttribute("readonly", "");
    textarea.style.position = "fixed";
    textarea.style.top = "-9999px";
    textarea.style.opacity = "0";
    document.body.appendChild(textarea);
    textarea.focus();
    textarea.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(textarea);
    return ok;
  } catch {
    return false;
  }
}

/** 把详情面板展示的全部字段拼成纯文本，供「复制详情」一次性复制。 */
function buildDetailText(log: RequestLog, money: ReturnType<typeof resolveMoneyDisplay>): string {
  const lines: string[] = [];
  const push = (k: string, v: string | number | null | undefined) => {
    if (v !== null && v !== undefined && v !== "") lines.push(`${k}: ${v}`);
  };
  push("请求 ID", log.requestId);
  push("时间", formatDateTime(log.createdAt));
  push("应用", APP_DISPLAY_NAME[log.appType] ?? log.appType);
  push("供应商", getUsageProviderLabel(log.providerName).label);
  push("模型", log.model);
  push("计价模型", log.pricingModel);
  push("请求模型", log.requestModel);
  push("状态码", log.statusCode);
  push("流式", log.isStreaming != null ? (log.isStreaming ? "是" : "否") : null);
  push("成本倍率", log.costMultiplier);
  push("数据来源", log.dataSource);
  push("新增输入", fmtInt(log.freshInputTokens ?? log.inputTokens));
  push("输出", fmtInt(log.outputTokens));
  push("缓存读取", fmtInt(log.cacheReadTokens));
  push("缓存写入", fmtInt(log.cacheCreationTokens));
  push("输入成本", formatMoney(log.inputCostUsd ?? "0", 6, money));
  push("输出成本", formatMoney(log.outputCostUsd ?? "0", 6, money));
  push("缓存读取成本", formatMoney(log.cacheReadCostUsd ?? "0", 6, money));
  push("缓存写入成本", formatMoney(log.cacheCreationCostUsd ?? "0", 6, money));
  push("总成本", formatMoney(log.totalCostUsd, 6, money));
  push("总耗时", formatDurationMs(log.durationMs ?? log.latencyMs));
  push("首字耗时", formatFirstTokenSeconds(log.firstTokenMs) ?? "—");
  push("延迟", formatDurationMs(log.latencyMs));
  push("错误信息", log.errorMessage);
  return lines.join("\n");
}

export function RequestDetailPanel({
  requestId,
  onClose,
  display,
}: {
  requestId: string | null;
  onClose: () => void;
  display: UsageDisplaySettings;
}) {
  const { data, loading, error } = useAsync(
    () => (requestId ? fetchRequestDetail(requestId) : Promise.resolve(null)),
    [requestId],
  );
  const money = resolveMoneyDisplay(display);
  const log = data?.record ?? null;
  const [copyState, setCopyState] = useState<"idle" | "copied" | "failed">("idle");
  const copyTimer = useRef<number | null>(null);

  useEffect(() => {
    setCopyState("idle");
    return () => {
      if (copyTimer.current !== null) window.clearTimeout(copyTimer.current);
    };
  }, [requestId]);

  const handleCopy = async () => {
    if (!log || copyState !== "idle") return;
    const ok = await copyToClipboard(buildDetailText(log, money));
    setCopyState(ok ? "copied" : "failed");
    if (copyTimer.current !== null) window.clearTimeout(copyTimer.current);
    copyTimer.current = window.setTimeout(() => setCopyState("idle"), 2000);
  };

  return (
    <V4Drawer title="请求详情" onClose={onClose} wide dirty={false} data-role="usage-request-detail">
      {!requestId ? null : loading ? (
        <div className="cc-detail-loading">加载中…</div>
      ) : error ? (
        <div className="cc-detail-error">加载失败：{error}</div>
      ) : !log ? (
        <div className="cc-detail-loading">未找到该请求记录</div>
      ) : (
        <div className="cc-detail">
          <div className="cc-detail-copy-bar">
            <button
              type="button"
              className="cc-btn small"
              onClick={() => void handleCopy()}
              disabled={copyState !== "idle"}
              aria-label="复制请求详情"
            >
              {copyState === "copied" ? <Check size={13} /> : <Copy size={13} />}
              {copyState === "copied" ? "已复制" : copyState === "failed" ? "复制失败，请手动选择" : "复制详情"}
            </button>
          </div>

          <div className="cc-detail-section">
            <h4>基本信息</h4>
            <Row k="请求 ID" mono>{log.requestId}</Row>
            <Row k="时间">{formatDateTime(log.createdAt)}</Row>
            <Row k="应用">{APP_DISPLAY_NAME[log.appType] ?? log.appType}</Row>
            <Row k="供应商">{getUsageProviderLabel(log.providerName).label}</Row>
            <Row k="模型" mono>{log.model}</Row>
            {log.pricingModel && log.pricingModel !== log.model ? (
              <Row k="计价模型" mono>{log.pricingModel}</Row>
            ) : null}
            {log.requestModel && log.requestModel !== log.model ? (
              <Row k="请求模型" mono>{log.requestModel}</Row>
            ) : null}
            <Row k="状态码">
              <span className={`cc-status-chip ${log.statusCode >= 200 && log.statusCode < 300 ? "ok" : "bad"}`}>
                {log.statusCode}
              </span>
            </Row>
            {log.isStreaming != null ? <Row k="流式">{log.isStreaming ? "是" : "否"}</Row> : null}
            {log.costMultiplier ? <Row k="成本倍率">{log.costMultiplier}</Row> : null}
            {log.dataSource ? <Row k="数据来源">{log.dataSource}</Row> : null}
          </div>

          <div className="cc-detail-section">
            <h4>Tokens</h4>
            <Row k="新增输入">{fmtInt(log.freshInputTokens ?? log.inputTokens)}</Row>
            <Row k="输出">{fmtInt(log.outputTokens)}</Row>
            <Row k="缓存读取">{fmtInt(log.cacheReadTokens)}</Row>
            <Row k="缓存写入">{fmtInt(log.cacheCreationTokens)}</Row>
          </div>

          <div className="cc-detail-section">
            <h4>成本（美元 / {money.currency}）</h4>
            <Row k="输入成本">{formatMoney(log.inputCostUsd ?? "0", 6, money)}</Row>
            <Row k="输出成本">{formatMoney(log.outputCostUsd ?? "0", 6, money)}</Row>
            <Row k="缓存读取成本">{formatMoney(log.cacheReadCostUsd ?? "0", 6, money)}</Row>
            <Row k="缓存写入成本">{formatMoney(log.cacheCreationCostUsd ?? "0", 6, money)}</Row>
            <Row k="总成本">
              <b>{formatMoney(log.totalCostUsd, 6, money)}</b>
            </Row>
          </div>

          <div className="cc-detail-section">
            <h4>性能</h4>
            <Row k="总耗时">{formatDurationMs(log.durationMs ?? log.latencyMs)}</Row>
            <Row k="首字耗时">{formatFirstTokenSeconds(log.firstTokenMs) ?? "—"}</Row>
            <Row k="延迟">{formatDurationMs(log.latencyMs)}</Row>
          </div>

          {log.errorMessage ? (
            <div className="cc-detail-section">
              <h4>错误信息</h4>
              <pre className="cc-detail-error-msg">{log.errorMessage}</pre>
            </div>
          ) : null}
        </div>
      )}
    </V4Drawer>
  );
}
