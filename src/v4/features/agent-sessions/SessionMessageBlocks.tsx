// 「Agent 会话」tab —— 消息阅读区的块级渲染：可折叠工具/思考块、消息行。
// 从 AgentSessionsTab.tsx 纯搬移；props 显式传入，DOM 与交互保持原样。

import { useState, type ComponentProps, type ReactNode } from "react";

import { Chip, Icon } from "../../ui";
import { formatMessageTime } from "./format";
import { messageMetaLine, roleLabel, type NormalizedBlock, type NormalizedMessage } from "./blocks";

type IconName = ComponentProps<typeof Icon>["name"];

/** 可折叠的工具 / 思考块（用状态切换，不使用 details/summary 原生交互）。 */
export function CollapsibleBlock({
  icon,
  label,
  summary,
  children,
  defaultOpen = false,
  tone = "tool",
}: {
  icon: IconName;
  label: string;
  summary?: string;
  children: ReactNode;
  defaultOpen?: boolean;
  tone?: "tool" | "result" | "thinking";
}) {
  const [open, setOpen] = useState(defaultOpen);
  const accent =
    tone === "result" ? "var(--destructive)" : tone === "thinking" ? "var(--warning)" : "var(--info)";
  return (
    <div
      style={{
        border: "1px solid var(--border)",
        borderRadius: 9,
        overflow: "hidden",
        background: "var(--background)",
      }}
    >
      <button
        type="button"
        onClick={() => setOpen((value) => !value)}
        style={{
          display: "flex",
          alignItems: "center",
          gap: 7,
          width: "100%",
          padding: "6px 9px",
          border: "none",
          background: "transparent",
          cursor: "pointer",
          color: "var(--muted-fg)",
          fontSize: 11.6,
          textAlign: "left",
          fontFamily: "inherit",
        }}
      >
        <Icon name={open ? "chevronDown" : "chevronRight"} size={12} />
        <span style={{ color: accent, display: "inline-flex" }}>
          <Icon name={icon} size={12} />
        </span>
        <span style={{ fontWeight: 650, color: "var(--foreground)" }}>{label}</span>
        {summary ? (
          <span
            className="tiny"
            style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", flex: 1, minWidth: 0 }}
          >
            {summary}
          </span>
        ) : (
          <span style={{ flex: 1 }} />
        )}
      </button>
      {open ? <div style={{ padding: "0 9px 9px" }}>{children}</div> : null}
    </div>
  );
}

export function BlockView({ block }: { block: NormalizedBlock }) {
  if (block.kind === "text") {
    return (
      <div style={{ whiteSpace: "pre-wrap", wordBreak: "break-word", fontSize: 12.6, lineHeight: 1.65 }}>
        {block.text}
      </div>
    );
  }
  if (block.kind === "thinking") {
    return (
      <CollapsibleBlock icon="bot" label="思考过程" tone="thinking" summary={block.text.slice(0, 80)}>
        <pre className="pre" style={{ maxHeight: 260, margin: 0 }}>
          {block.text}
        </pre>
      </CollapsibleBlock>
    );
  }
  if (block.kind === "tool_call") {
    return (
      <CollapsibleBlock
        icon="terminal"
        label={`工具调用 · ${block.toolName ?? "unknown"}`}
        summary={block.title ?? block.inputText?.slice(0, 80)}
      >
        <pre className="pre" style={{ maxHeight: 260, margin: 0 }}>
          {block.inputText || block.title || block.text}
        </pre>
      </CollapsibleBlock>
    );
  }
  if (block.kind === "tool_result") {
    return (
      <CollapsibleBlock
        icon={block.isError ? "alert" : "checkCircle"}
        label={block.isError ? "工具结果（错误）" : "工具结果"}
        tone="result"
        summary={block.text.slice(0, 80)}
      >
        <pre className="pre" style={{ maxHeight: 260, margin: 0 }}>
          {block.text || "（无输出）"}
        </pre>
      </CollapsibleBlock>
    );
  }
  return (
    <pre className="pre" style={{ margin: 0 }}>
      {block.text || "（未知消息块）"}
    </pre>
  );
}

export function MessageRow({ message }: { message: NormalizedMessage }) {
  const metaLine = messageMetaLine(message);
  const roleTone =
    message.role === "user" ? "info" : message.role === "assistant" ? "ok" : message.role === "tool" ? "warn" : "";
  return (
    <div
      style={{
        display: "flex",
        flexDirection: "column",
        gap: 7,
        padding: "10px 12px",
        border: "1px solid var(--border)",
        borderRadius: 10,
        background: "var(--card-2)",
      }}
    >
      <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
        <Chip tone={roleTone}>{roleLabel(message.role)}</Chip>
        {message.ts ? <span className="tiny">{formatMessageTime(message.ts)}</span> : null}
        {metaLine ? <span className="tiny">{metaLine}</span> : null}
      </div>
      {message.blocks.map((block, index) => (
        <BlockView key={`${message.id ?? "m"}-${index}`} block={block} />
      ))}
    </div>
  );
}
