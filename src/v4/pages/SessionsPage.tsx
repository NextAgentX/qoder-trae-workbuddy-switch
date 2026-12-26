import { useState } from "react";
import { PageHead } from "../ui";
import { SessionManagerPage } from "../features/agent-sessions/manager/SessionManagerPage";
import { useV4Store } from "../store";
import "./v4-owned-pages.css";

/**
 * 会话页：直接呈现本机 Agent 会话管理（只读扫描各 Agent CLI / IDE 的会话记录）。
 * 页面标题由 PageHead 提供；进入会话阅读页后隐藏页头与列表，由阅读器自己画页头占满内容区
 * （对齐 cc-switch：阅读页不显示页面标题和会话列表）。
 */
export function SessionsPage() {
  const anno = useV4Store((s) => s.anno);
  const [readerOpen, setReaderOpen] = useState(false);
  return (
    <div data-role="sessions-page" className={readerOpen ? "is-reading" : undefined}>
      {readerOpen ? null : (
        <PageHead
          eyebrow="工作台 · 全部 Agent 聚合"
          anno={anno ? "X2 · WP-G · 第二波 M" : undefined}
          title="会话"
          subtitle="查看本机各 Agent 的会话记录，搜索、阅读与续跑。"
        />
      )}
      <SessionManagerPage onReaderChange={setReaderOpen} />
    </div>
  );
}