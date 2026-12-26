// 工作流 B · 阅读器 diff 渲染（对照 cc-switch reader/SessionDiff.tsx）。
// 只读、横向滚动、最高 480px；行号 + `+` success / `-` danger，hunk 间 `⋮`，多文件小标题。
// 样式全部 `sm-` 前缀并复用 v4 主题变量（见 manager.css）。

import { memo, useMemo } from "react";
import { parseDiff } from "./session-diff";

export interface SessionDiffViewProps {
  /** unified diff / apply_patch / 由 tool_call 入参还原出的 diff 文本 */
  text: string;
  className?: string;
}

export const SessionDiffView = memo(function SessionDiffView({ text, className }: SessionDiffViewProps) {
  const lines = useMemo(() => parseDiff(text), [text]);
  const hasNumbers = lines.some(
    (line) =>
      (line.type === "add" || line.type === "del" || line.type === "context") &&
      (line.oldNo !== undefined || line.newNo !== undefined),
  );

  return (
    <div
      tabIndex={0}
      role="region"
      aria-label="差异对比"
      className={`sm-diff${className ? ` ${className}` : ""}`}
    >
      <div className="sm-diff-inner">
        {lines.map((line, index) => {
          if (line.type === "file") {
            return (
              <div key={index} className="sm-diff-file" title={line.path}>
                {line.path}
              </div>
            );
          }
          if (line.type === "gap") {
            return (
              <div key={index} className="sm-diff-gap" aria-hidden>
                ⋮
              </div>
            );
          }
          return (
            <div key={index} className={`sm-diff-row sm-diff-${line.type}`}>
              {hasNumbers ? (
                <>
                  <span className="sm-diff-no sm-diff-old">
                    {line.type === "add" ? "" : (line.oldNo ?? "")}
                  </span>
                  <span className="sm-diff-no sm-diff-new">
                    {line.type === "del" ? "" : (line.newNo ?? "")}
                  </span>
                </>
              ) : null}
              <span aria-hidden className={`sm-diff-sign sm-diff-sign-${line.type}`}>
                {line.type === "add" ? "+" : line.type === "del" ? "−" : " "}
              </span>
              <span className="sm-diff-code">{line.text}</span>
            </div>
          );
        })}
      </div>
    </div>
  );
});
