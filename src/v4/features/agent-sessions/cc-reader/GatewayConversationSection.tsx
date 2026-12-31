// C4 · 会话详情只读「网关对话」：按会话标识过滤统一网关请求日志。
//
// 数据口径（诚实边界）：
// - 只读 `getUnifiedGatewayLogs()` 里的**元数据**（时间 / 模型 / 状态 / token / 延时），
//   不展示正文，也不额外请求上游；
// - 只有统一网关 `log_session_id` 开启、且请求带会话头 / body 字段时日志才有 `sessionId`；
//   没有匹配 ⇒ 整块隐藏（不显示空壳，也不提示「未开启」去打扰用户）；
// - 会话标识与 Agent 会话 id 直接相等（Claude Code `x-claude-code-session-id` / Codex body
//   `session_id` 等由网关统一归一），匹配不上就不展示 —— 不做模糊归并。
import { useEffect, useState } from "react";

import { getUnifiedGatewayLogs } from "@/lib/api/gateway";
import type { GatewayLogEntry } from "@/lib/types";

import { formatTokensCompact } from "./shims/usage-format";

/** 列表最多展示的请求条数（其余折叠为「还有 N 条」）。 */
const MAX_ROWS = 8;

function formatTime(ts: number): string {
  const date = new Date(ts);
  if (Number.isNaN(date.getTime())) return "—";
  return date.toLocaleTimeString("zh-CN", { hour12: false });
}

function entryTokens(entry: GatewayLogEntry): number {
  return (entry.promptTokens ?? 0) + (entry.completionTokens ?? 0);
}

export function GatewayConversationSection({ sessionId }: { sessionId: string }) {
  const [logs, setLogs] = useState<GatewayLogEntry[] | null>(null);

  useEffect(() => {
    let alive = true;
    void getUnifiedGatewayLogs()
      .then((payload) => {
        if (alive) setLogs(payload.logs ?? []);
      })
      .catch(() => {
        if (alive) setLogs([]);
      });
    return () => {
      alive = false;
    };
  }, []);

  if (!logs || !sessionId) return null;
  const matched = logs.filter((entry) => entry.sessionId === sessionId);
  if (matched.length === 0) return null;

  const totalTokens = matched.reduce((sum, entry) => sum + entryTokens(entry), 0);
  const rows = matched.slice(0, MAX_ROWS);
  return (
    <section className="mx-3 mb-2 text-caption text-fg-2" data-testid="gateway-conversation">
      <div style={{ display: "flex", flexWrap: "wrap", gap: 6, alignItems: "baseline" }}>
        <span style={{ fontWeight: 600 }}>网关对话</span>
        <span>
          {matched.length} 条请求 · {formatTokensCompact(totalTokens, "zh-CN")} Tokens
        </span>
        <span>只读 · 按会话标识聚合，不含正文</span>
      </div>
      <ul style={{ margin: "2px 0 0", paddingLeft: 16 }}>
        {rows.map((entry) => (
          <li
            key={`${entry.ts}-${entry.model ?? ""}-${entry.status}`}
            data-testid="gateway-conversation-row"
          >
            {formatTime(entry.ts)} · {entry.model ?? "—"} · HTTP {entry.status} ·{" "}
            {formatTokensCompact(entryTokens(entry), "zh-CN")} tok · {entry.latencyMs} ms
          </li>
        ))}
      </ul>
      {matched.length > rows.length ? (
        <span>还有 {matched.length - rows.length} 条（在网关 › 请求日志查看）</span>
      ) : null}
    </section>
  );
}
