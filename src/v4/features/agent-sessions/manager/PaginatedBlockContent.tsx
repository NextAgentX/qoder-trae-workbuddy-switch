// 工作流 B2 · 超长块分页内容组件：block 带 full/contentRef 时先显示预览，
// 点击「加载完整内容」调 agent_sessions_block_content 分页取全文，支持加载更多 / 失败重试。
// text 块用 Markdown 渲染；thinking / tool_call / tool_result 用 <pre> 纯文本。

import { memo } from "react";
import { Icon } from "../../../ui";
import type { AgentSessionContentRef } from "@/lib/api/agent-sessions";
import { useBlockContentLoader } from "./block-content-pagination";
import { SessionMarkdown } from "./SessionMarkdown";

export interface PaginatedBlockContentProps {
  providerId: string;
  sourcePath: string;
  contentRef?: AgentSessionContentRef;
  /** 后端给的截断预览（block.text）。 */
  preview: string;
  /** markdown：正文块；pre：思考 / 工具入参 / 工具结果。 */
  variant?: "markdown" | "pre";
  /** B3：阅读器页内查找高亮词（仅 markdown 变体）。 */
  highlight?: string;
  /** 折叠区展开后的最大高度（pre 变体）。 */
  maxHeight?: number;
}

export const PaginatedBlockContent = memo(function PaginatedBlockContent({
  providerId,
  sourcePath,
  contentRef,
  preview,
  variant = "pre",
  highlight,
  maxHeight = 320,
}: PaginatedBlockContentProps) {
  const loader = useBlockContentLoader({
    providerId,
    sourcePath,
    contentRef,
    preview,
  });

  const renderText = (text: string) => {
    if (variant === "markdown") {
      return <SessionMarkdown content={text} providerId={providerId} sourcePath={sourcePath} highlight={highlight} />;
    }
    return (
      <pre className="pre" style={{ maxHeight, margin: 0, whiteSpace: "pre-wrap", wordBreak: "break-word" }}>
        {text}
      </pre>
    );
  };

  // 没有完整引用：直接展示预览（旧后端 / 未截断块）。
  if (!loader.hasFull) {
    return renderText(preview);
  }

  return (
    <div className="sm-block-paged">
      {renderText(loader.text)}

      {loader.status === "loading" ? (
        <div className="sm-block-paged-hint">
          <Icon name="refresh" size={12} className="sm-spin" /> 正在加载完整内容…
        </div>
      ) : null}

      {loader.status === "error" && !loader.loadingMore ? (
        <div className="sm-block-paged-error">
          <Icon name="alert" size={12} />
          <span>{loader.error || "加载完整内容失败"}</span>
          <button type="button" className="sm-link-btn" onClick={loader.retry}>重试</button>
        </div>
      ) : null}

      {loader.status === "ready" && loader.hasMore ? (
        <button
          type="button"
          className="sm-block-paged-more"
          disabled={loader.loadingMore}
          onClick={loader.loadMore}
        >
          {loader.loadingMore ? (
            <>
              <Icon name="refresh" size={12} className="sm-spin" /> 正在加载更多…
            </>
          ) : (
            <>加载更多（已加载 {loader.offset} / {loader.total || "?"} 字符）</>
          )}
        </button>
      ) : null}

      {loader.status === "ready" && !loader.hasMore && loader.total > 0 ? (
        <div className="sm-block-paged-done">已加载全部内容（{loader.total} 字符）</div>
      ) : null}

      {loader.status === "idle" ? (
        <button type="button" className="sm-block-paged-more" onClick={loader.loadFull}>
          加载完整内容
        </button>
      ) : null}

      {loader.error && loader.loadingMore ? (
        <div className="sm-block-paged-error">
          <Icon name="alert" size={12} />
          <span>{loader.error}</span>
          <button type="button" className="sm-link-btn" onClick={loader.retry}>重试</button>
        </div>
      ) : null}
    </div>
  );
});
