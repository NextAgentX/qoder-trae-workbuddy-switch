// 工作流 B · 会话阅读器（对照 cc-switch components/sessions/reader/** 能力集合）。
// 已覆盖：turns 分段、Markdown 正文（GFM/高亮/安全链接/图片）、思考/工具调用/结果折叠、
// 大纲跳转、时间线、最终回复、消息定位高亮、上一条/下一条、刷新、复制恢复命令/ID/源路径/项目目录、
// 导出 Markdown、删除、纯前端 diff 渲染、文本块内联图片画廊 + 灯箱。
// B2 新增：消息渐进分页（useProgressiveMessages）、结构化图片真实加载 + 灯箱、
// 超长块分页加载（PaginatedBlockContent）、event/step/question/note 防御分支、复制整段、Esc 关闭、AppGlyph。

import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Icon } from "../../../ui";
import type { AgentSessionMeta } from "@/lib/api/agent-sessions";
import { roleLabel, type NormalizedBlock, type NormalizedMessage } from "../blocks";
import { CollapsibleBlock } from "../SessionMessageBlocks";
import { SessionMarkdown } from "./SessionMarkdown";
import { SessionDiffView } from "./SessionDiffView";
import { SessionImageGallery } from "./SessionImageGallery";
import { SessionStructuredImageGrid } from "./SessionStructuredImage";
import { PaginatedBlockContent } from "./PaginatedBlockContent";
import { useProgressiveMessages } from "./message-pagination";
import { getBlockDiffMemo } from "./session-diff";
import {
  appDisplayName,
  buildCdResumeCommand,
  buildOutline,
  buildTurns,
  findFinalReply,
  formatFullDateTime,
  formatMessageTime,
  formatSessionTitle,
  getBaseName,
  isArchivedSession,
  type ReaderTurn,
} from "./session-manager-utils";
import {
  currentMessageIndexFromScroll,
  findMatchPositionForMessage,
  findReaderMatches,
  isReaderNavigationTarget,
  nextMessageIndex,
} from "./reader-find";
import { AppGlyph } from "./AppGlyph";
import {
  ReaderTurnAggregation,
  COLLAPSE_THRESHOLD,
  COLLAPSED_LENGTH,
  formatCharCount,
} from "./ReaderTurnAggregation";
import { buildTurns as buildReaderTurns, findSearchHits, type SessionTurn } from "./reader-turns";
import { getReaderStyle } from "./reader-tool-summary";

export interface ReaderInitialFind {
  query: string;
  messageIndex?: number | null;
}

interface SessionReaderProps {
  session: AgentSessionMeta;
  initialFind?: ReaderInitialFind | null;
  hasPrev: boolean;
  hasNext: boolean;
  launchTerminal: string | null;
  onBack: () => void;
  onPrev: () => void;
  onNext: () => void;
  onDelete: () => void;
  onLaunch: () => void;
  onCopyResume: () => void;
  onCopySource: () => void;
  onRevealSource?: () => void;
  onCopyId: () => void;
  onCopyProject: () => void;
  onCopyText: (text: string, okMessage: string) => void;
  onExportMarkdown: () => void;
  /** B3：打开首选终端设置对话框（与 cc-switch 阅读器恢复菜单入口对齐）。 */
  onOpenTerminalSettings: () => void;
}

/* ---------------- 单条消息复制 ---------------- */

function CopyMessageButton({ message }: { message: NormalizedMessage }) {
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      className="sm-icon-btn sm-msg-copy"
      title="复制整段消息"
      aria-label="复制整段消息"
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(message.text || "");
          setCopied(true);
          window.setTimeout(() => setCopied(false), 1400);
        } catch {
          /* 剪贴板不可用 */
        }
      }}
    >
      <Icon name={copied ? "checkCircle" : "copy"} size={13} />
    </button>
  );
}

/* ---------------- 提问块：长文本折叠 + 专属复制（B4 对照 SessionQuestion） ---------------- */

function QuestionBlock({ block }: { block: NormalizedBlock }) {
  const [expanded, setExpanded] = useState(false);
  const [copied, setCopied] = useState(false);
  const text = block.text || "";
  const long = text.length > COLLAPSE_THRESHOLD;
  const shown = long && !expanded ? text.slice(0, COLLAPSED_LENGTH) : text;

  const copyQuestion = async () => {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      try {
        document.execCommand("copy");
      } catch {
        /* 降级也失败时静默 */
      }
      document.body.removeChild(ta);
    }
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1500);
  };

  return (
    <div className="sm-reader-question">
      <Icon name="message" size={13} />
      <div className="sm-reader-question-body">
        <span className={long && !expanded ? "sm-reader-question-clamped" : ""}>{shown || "（提问）"}</span>
        {long ? (
          <button type="button" className="sm-link-btn" onClick={() => setExpanded((v) => !v)}>
            {expanded ? "收起" : `展开全文（${formatCharCount(text.length)} 字）`}
          </button>
        ) : null}
      </div>
      <button
        type="button"
        className="sm-icon-btn"
        title="复制提问"
        aria-label="复制提问"
        onClick={copyQuestion}
      >
        <Icon name={copied ? "checkCircle" : "copy"} size={13} />
      </button>
    </div>
  );
}

/* ---------------- 块渲染 ---------------- */

const ReaderBlock = memo(function ReaderBlock({
  block,
  providerId,
  sourcePath,
  highlight,
}: {
  block: NormalizedBlock;
  providerId: string;
  sourcePath: string;
  highlight?: string;
}) {
  const diff = getBlockDiffMemo(block);
  const diffBadge = diff ? `  +${diff.count.added} −${diff.count.removed}` : "";

  if (block.kind === "image") {
    return block.image ? (
      <SessionStructuredImageGrid providerId={providerId} sourcePath={sourcePath} images={[block.image]} variant="result" />
    ) : null;
  }

  if (block.kind === "text") {
    return (
      <div className="sm-reader-block">
        <PaginatedBlockContent
          providerId={providerId}
          sourcePath={sourcePath}
          contentRef={block.full}
          preview={block.text}
          variant="markdown"
          highlight={highlight}
        />
        <SessionImageGallery text={block.text ?? ""} providerId={providerId} sourcePath={sourcePath} />
      </div>
    );
  }

  if (block.kind === "thinking") {
    return (
      <CollapsibleBlock icon="bot" label="思考过程" tone="thinking" summary={block.text.slice(0, 90)}>
        <PaginatedBlockContent
          providerId={providerId}
          sourcePath={sourcePath}
          contentRef={block.full}
          preview={block.text}
          variant="pre"
          maxHeight={320}
        />
      </CollapsibleBlock>
    );
  }

  if (block.kind === "tool_call") {
    return (
      <CollapsibleBlock
        icon="terminal"
        label={`工具调用 · ${block.toolName ?? "unknown"}`}
        summary={`${block.title ?? block.inputText?.slice(0, 90) ?? ""}${diffBadge}`}
      >
        {diff ? <SessionDiffView text={diff.text} /> : null}
        <PaginatedBlockContent
          providerId={providerId}
          sourcePath={sourcePath}
          contentRef={block.inputFull}
          preview={block.inputText || block.title || block.text}
          variant="pre"
          maxHeight={diff ? 200 : 320}
        />
        <SessionImageGallery text={block.inputText ?? ""} providerId={providerId} sourcePath={sourcePath} />
      </CollapsibleBlock>
    );
  }

  if (block.kind === "tool_result") {
    return (
      <CollapsibleBlock
        icon={block.isError ? "alert" : "checkCircle"}
        label={block.isError ? "工具结果（错误）" : "工具结果"}
        tone="result"
        summary={`${block.text.slice(0, 90)}${diffBadge}`}
      >
        {diff ? (
          <SessionDiffView text={diff.text} />
        ) : (
          <PaginatedBlockContent
            providerId={providerId}
            sourcePath={sourcePath}
            contentRef={block.full}
            preview={block.text || "（无输出）"}
            variant="pre"
            maxHeight={320}
          />
        )}
        {block.images && block.images.length > 0 ? (
          <SessionStructuredImageGrid providerId={providerId} sourcePath={sourcePath} images={block.images} variant="result" />
        ) : null}
        <SessionImageGallery text={block.text ?? ""} providerId={providerId} sourcePath={sourcePath} />
      </CollapsibleBlock>
    );
  }

  if (block.kind === "event") {
    return (
      <div className="sm-reader-event">
        <Icon name="clock" size={12} />
        <span className="sm-reader-event-kind">{block.eventKind || "事件"}</span>
        {block.url ? (
          <a href={block.url} target="_blank" rel="noopener noreferrer" className="sm-md-link">{block.url}</a>
        ) : null}
        {block.text ? <span className="sm-reader-event-text">{block.text}</span> : null}
      </div>
    );
  }

  if (block.kind === "step") {
    return (
      <div className="sm-reader-step">
        <Icon name={block.phase === "finish" ? "checkCircle" : "refresh"} size={12} />
        <span>步骤{block.phase === "finish" ? "完成" : block.phase === "start" ? "开始" : ""}</span>
        {typeof block.tokens === "number" ? <span className="tiny">· {block.tokens} tokens</span> : null}
        {block.reason ? <span className="tiny">{block.reason}</span> : null}
      </div>
    );
  }

  if (block.kind === "question") {
    return <QuestionBlock block={block} />;
  }

  if (block.kind === "note") {
    return (
      <div className="sm-reader-note">
        <Icon name="file" size={12} />
        <span>{block.text || "（备注）"}</span>
      </div>
    );
  }

  return (
    <div className="sm-reader-block">
      <pre className="pre" style={{ margin: 0 }}>
        {block.text || "（未知消息块）"}
      </pre>
      <SessionImageGallery text={block.text ?? ""} providerId={providerId} sourcePath={sourcePath} />
    </div>
  );
});

/** 被 B4 聚合层（ReaderTurnAggregation）接管的块类型：消息流里不再重复渲染。 */
const AGGREGATED_BLOCK_KINDS = new Set(["tool_call", "tool_result", "event", "step", "note"]);

const ReaderMessage = memo(function ReaderMessage({
  message,
  index,
  flash,
  providerId,
  sourcePath,
  highlight,
  hideExecutionKinds = false,
}: {
  message: NormalizedMessage;
  index: number;
  flash: boolean;
  providerId: string;
  sourcePath: string;
  highlight?: string;
  /** B4：该消息属于已接入聚合层的 turn，隐藏工具/事件/步骤/备注块，避免与聚合面板重复。 */
  hideExecutionKinds?: boolean;
}) {
  const visibleBlocks = hideExecutionKinds
    ? message.blocks.filter((block) => !AGGREGATED_BLOCK_KINDS.has(block.kind))
    : message.blocks;
  return (
    <div id={`reader-msg-${index}`} data-message-index={index} className={`sm-reader-msg${flash ? " sm-flash" : ""}`}>
      <div className="sm-reader-msg-head">
        <span className={`sm-role-tag sm-role-${message.role}`}>{roleLabel(message.role)}</span>
        {message.ts ? <span className="tiny">{formatMessageTime(message.ts)}</span> : null}
        {message.model ? <span className="tiny sm-reader-model">{message.model}</span> : null}
        <span className="sm-grow" />
        <CopyMessageButton message={message} />
      </div>
      <div className="sm-reader-msg-body">
        {visibleBlocks.length > 0 ? (
          visibleBlocks.map((block, bi) => (
            <ReaderBlock
              key={`${message.id ?? "m"}-${bi}`}
              block={block}
              providerId={providerId}
              sourcePath={sourcePath}
              highlight={highlight}
            />
          ))
        ) : (
          <SessionMarkdown content={message.text ?? ""} providerId={providerId} sourcePath={sourcePath} highlight={highlight} />
        )}
      </div>
    </div>
  );
});

/* ---------------- R5b 消息流窗口化渲染 ---------------- */

/** 每个 turn 作为一个渲染块；离屏块不挂载 DOM，仅用 spacer 占位。 */
interface ReaderChunk {
  turn: ReaderTurn;
  /** 块内首条消息在 messages 中的下标。 */
  start: number;
  /** 块内末条消息在 messages 中的下标。 */
  end: number;
  /** 未测量时的估算高度（px）。 */
  estimate: number;
}

/** 视口上下各预留的块数（按估算消息高度折算为像素）。 */
const OVERSCAN_BLOCKS = 3;
/** 单条消息估算高度（无真实测量值时兜底）。 */
const ESTIMATED_MSG_HEIGHT = 140;
/** 单个 turn 头部估算高度。 */
const ESTIMATED_TURN_HEAD = 36;

/**
 * 测量块：挂载后上报真实高度（ResizeObserver 监听尺寸变化），
 * 父级据此修正前缀和；未测量期间沿用估算高度定位。
 */
const MeasuredChunk = memo(function MeasuredChunk({
  index,
  top,
  onMeasure,
  children,
}: {
  index: number;
  top: number;
  onMeasure: (index: number, height: number) => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return undefined;
    const measure = () => onMeasure(index, el.offsetHeight);
    measure();
    let ro: ResizeObserver | undefined;
    if (typeof ResizeObserver !== "undefined") {
      ro = new ResizeObserver(measure);
      ro.observe(el);
    }
    return () => ro?.disconnect();
  }, [index, onMeasure]);
  return (
    <div ref={ref} style={{ position: "absolute", top, left: 0, right: 0 }}>
      {children}
    </div>
  );
});

export function SessionReader(props: SessionReaderProps) {
  const {
    session,
    initialFind = null,
    hasPrev,
    hasNext,
    launchTerminal,
    onBack,
    onPrev,
    onNext,
    onDelete,
    onLaunch,
    onCopyResume,
    onCopySource,
    onRevealSource,
    onCopyId,
    onCopyProject,
    onCopyText,
    onExportMarkdown,
    onOpenTerminalSettings,
  } = props;

  const progressive = useProgressiveMessages({
    providerId: session.providerId,
    sourcePath: session.sourcePath ?? "",
    sessionId: session.sessionId,
    active: true,
  });
  const { messages, loadingFirst, loadingMore, error, total, done, reload, sentinelRef } = progressive;

  const scrollRef = useRef<HTMLDivElement>(null);
  const [activeOutline, setActiveOutline] = useState<string>("");
  const [flashIndex, setFlashIndex] = useState<number | null>(null);
  /** R5b：待修正的离屏跳转目标消息（块挂载测量后归位）。 */
  const pendingJumpRef = useRef<number | null>(null);
  const [showTimeline, setShowTimeline] = useState(false);
  const [resumeMenuOpen, setResumeMenuOpen] = useState(false);

  // B3 页内查找（对照 cc-switch SessionReader find bar）。
  const findInputRef = useRef<HTMLInputElement>(null);
  const findButtonRef = useRef<HTMLButtonElement>(null);
  const [findOpen, setFindOpen] = useState(Boolean(initialFind?.query));
  const [findQuery, setFindQuery] = useState(initialFind?.query ?? "");
  const [findIndex, setFindIndex] = useState(1);

  const turns = useMemo(() => buildTurns(messages), [messages]);
  const outline = useMemo(() => buildOutline(messages), [messages]);
  const finalReply = useMemo(() => findFinalReply(messages), [messages]);

  // R5b：按 turn 切块，前缀和定位；只挂载视口 ± overscan 的块，离屏块不渲染 DOM。
  const chunks = useMemo<ReaderChunk[]>(
    () =>
      turns.map((turn) => ({
        turn,
        start: turn.startMessageIndex,
        end: turn.endMessageIndex,
        estimate: ESTIMATED_TURN_HEAD + Math.max(1, turn.messageIndices.length) * ESTIMATED_MSG_HEIGHT,
      })),
    [turns],
  );
  const chunkHeightsRef = useRef<Map<number, number>>(new Map());
  const [layoutTick, setLayoutTick] = useState(0);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewport, setViewport] = useState(0);

  const prefix = useMemo(() => {
    const sums = [0];
    chunks.forEach((chunk, i) => {
      sums.push(sums[i] + (chunkHeightsRef.current.get(i) ?? chunk.estimate));
    });
    return sums;
  }, [chunks, layoutTick]);
  const streamHeight = prefix[prefix.length - 1] ?? 0;

  const reportChunkHeight = useCallback((chunkIndex: number, height: number) => {
    if (height <= 0) return;
    const prev = chunkHeightsRef.current.get(chunkIndex);
    if (prev === undefined || Math.abs(prev - height) > 1) {
      chunkHeightsRef.current.set(chunkIndex, height);
      setLayoutTick((t) => t + 1);
    }
  }, []);

  // 测量滚动容器视口高度，用于确定可见块区间。
  useLayoutEffect(() => {
    const container = scrollRef.current;
    if (!container) return undefined;
    const measure = () => setViewport(container.clientHeight || 600);
    measure();
    let ro: ResizeObserver | undefined;
    if (typeof ResizeObserver !== "undefined") {
      ro = new ResizeObserver(measure);
      ro.observe(container);
    }
    return () => ro?.disconnect();
  }, []);

  // 二分定位当前可见块区间（视口上下各留 overscan）。
  const overscanPx = OVERSCAN_BLOCKS * ESTIMATED_MSG_HEIGHT;
  let startChunk = 0;
  let endChunk = chunks.length;
  if (chunks.length > 0) {
    let lo = 0;
    let hi = chunks.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (prefix[mid + 1] < scrollTop - overscanPx) lo = mid + 1;
      else hi = mid;
    }
    startChunk = Math.min(lo, chunks.length - 1);
    endChunk = startChunk;
    while (endChunk < chunks.length && prefix[endChunk] < scrollTop + viewport + overscanPx) endChunk += 1;
  }

  // B4：reader-turns 富聚合模型（连续工具合并 / 章节 / 失败置顶 / 时间线折叠 / 搜索展开）。
  const readerTurns = useMemo(
    () => buildReaderTurns(messages, { style: getReaderStyle(session.providerId) }),
    [messages, session.providerId],
  );
  const readerSearchHits = useMemo(() => findSearchHits(readerTurns, findQuery), [readerTurns, findQuery]);
  // 旧分段（utils.buildTurns，驱动消息流 / j-k / 大纲）与新聚合 turn 按消息区间重叠配对。
  const readerTurnByOldIndex = useMemo(() => {
    // 先建 消息索引 → 聚合 turn 的 Map，配对时按消息计数取最大重叠，避免双层 forEach O(n²)。
    const indexToRt = new Map<number, number>();
    readerTurns.forEach((rt, rtIndex) => {
      for (let i = rt.firstMessageIndex; i <= rt.lastMessageIndex; i++) {
        if (!indexToRt.has(i)) indexToRt.set(i, rtIndex);
      }
    });
    const map = new Map<number, SessionTurn>();
    turns.forEach((oldTurn) => {
      const counts = new Map<number, number>();
      for (let i = oldTurn.startMessageIndex; i <= oldTurn.endMessageIndex; i++) {
        const rtIndex = indexToRt.get(i);
        if (rtIndex !== undefined) counts.set(rtIndex, (counts.get(rtIndex) ?? 0) + 1);
      }
      let bestRtIndex: number | undefined;
      let bestCount = 0;
      counts.forEach((count, rtIndex) => {
        if (count > bestCount) {
          bestCount = count;
          bestRtIndex = rtIndex;
        }
      });
      if (bestRtIndex !== undefined) map.set(oldTurn.index, readerTurns[bestRtIndex]);
    });
    return map;
  }, [turns, readerTurns]);
  // 已接入聚合面板的消息：消息流里隐藏工具 / 事件 / 步骤 / 备注块，避免重复渲染。
  const aggregatedMessageIndices = useMemo(() => {
    const set = new Set<number>();
    readerTurnByOldIndex.forEach((rt) => {
      for (let i = rt.firstMessageIndex; i <= rt.lastMessageIndex; i += 1) set.add(i);
    });
    return set;
  }, [readerTurnByOldIndex]);

  const archived = isArchivedSession(session);
  const title = formatSessionTitle(session);

  const findMatches = useMemo(() => findReaderMatches(messages, findQuery), [messages, findQuery]);
  const findTotal = findMatches.length;
  const findCurrent = findTotal ? Math.min(findIndex, findTotal) : 0;
  const activeFindMatch = findCurrent > 0 ? findMatches[findCurrent - 1] : null;
  const findHighlight = findOpen && findQuery.trim() ? findQuery.trim() : undefined;

  const scrollToMessage = (index: number) => {
    const container = scrollRef.current;
    if (!container) return;
    const chunkIndex = chunks.findIndex((c) => index >= c.start && index <= c.end);
    let top: number;
    if (chunkIndex >= 0) {
      // 离屏块：先按估算前缀和滚动触发挂载；块测量后由下方 effect 修正到真实偏移。
      top = prefix[chunkIndex] + 12;
      pendingJumpRef.current = index;
    } else {
      const el = document.getElementById(`reader-msg-${index}`);
      top = el ? el.offsetTop - container.offsetTop - 12 : 0;
    }
    // jsdom / 旧内核可能没有 Element.scrollTo，降级为直接设置 scrollTop。
    if (typeof container.scrollTo === "function") {
      container.scrollTo({ top: Math.max(0, top), behavior: "smooth" });
    } else {
      container.scrollTop = Math.max(0, top);
    }
    setFlashIndex(index);
    window.setTimeout(() => setFlashIndex(null), 1600);
  };

  // 离屏跳转：目标块挂载并测量后，若真实偏移与估算偏差较大则归位到真实位置。
  useLayoutEffect(() => {
    const target = pendingJumpRef.current;
    if (target === null) return;
    const container = scrollRef.current;
    if (!container) return;
    const chunkIndex = chunks.findIndex((c) => target >= c.start && target <= c.end);
    if (chunkIndex < 0) return;
    const el = document.getElementById(`reader-msg-${target}`);
    if (!el) return; // 块尚未挂载，等下一帧再修正。
    const realTop = el.offsetTop - container.offsetTop;
    if (Math.abs(realTop - (prefix[chunkIndex] + 12)) > 4) {
      if (typeof container.scrollTo === "function") {
        container.scrollTo({ top: Math.max(0, realTop - 12) });
      } else {
        container.scrollTop = Math.max(0, realTop - 12);
      }
    }
    pendingJumpRef.current = null;
  }, [prefix, chunks, layoutTick]);

  /* ---------------- B3 页内查找 ---------------- */

  const openFind = useCallback(() => {
    setFindOpen(true);
    setFindIndex(1);
    window.setTimeout(() => findInputRef.current?.focus(), 0);
  }, []);

  const closeFind = useCallback(() => {
    setFindOpen(false);
    setFindQuery("");
    setFindIndex(1);
    window.setTimeout(() => findButtonRef.current?.focus(), 0);
  }, []);

  const stepFind = useCallback(
    (delta: number) => {
      if (!findTotal) return;
      setFindIndex((current) => {
        const next = Math.min(current, findTotal) + delta;
        if (next < 1) return findTotal;
        if (next > findTotal) return 1;
        return next;
      });
    },
    [findTotal],
  );

  // 打开查找栏时若带正文搜索词（从列表摘录进入），首批消息到达后把序号定到目标消息的命中。
  const pendingFindMessageRef = useRef<number | null>(initialFind?.messageIndex ?? null);
  useEffect(() => {
    const target = pendingFindMessageRef.current;
    if (target === null || loadingFirst || messages.length === 0) return;
    if (target < messages.length) {
      setFindIndex(findMatchPositionForMessage(findMatches, target));
      pendingFindMessageRef.current = null;
    }
  }, [messages.length, loadingFirst, findMatches]);

  // 当前命中变化时滚动到所在消息并闪烁。
  useEffect(() => {
    if (!activeFindMatch) return;
    scrollToMessage(activeFindMatch.messageIndex);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [findCurrent, findQuery, findMatches]);

  // Ctrl/Cmd+F 打开页内查找（浏览器默认查找被拦截，阅读器内查找更贴合会话内容）。
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "f") {
        event.preventDefault();
        openFind();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [openFind]);

  // 当前消息定位：优先已挂载 DOM；离屏块未挂载时按滚动位置落到对应 chunk 首条。
  const currentMessageFromScroll = (): number => {
    const container = scrollRef.current;
    if (!container) return 0;
    let mounted = false;
    for (let i = 0; i < messages.length; i += 1) {
      if (document.getElementById(`reader-msg-${i}`)) {
        mounted = true;
        break;
      }
    }
    if (mounted) return currentMessageIndexFromScroll(container, messages.length);
    if (chunks.length === 0) return 0;
    const top = container.scrollTop;
    let ci = 0;
    while (ci < chunks.length - 1 && prefix[ci + 1] <= top) ci += 1;
    return chunks[ci].start;
  };

  // j / k 在消息之间导航（输入框 / 菜单 / 模态聚焦时不触发）。
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "j" && event.key !== "k") return;
      if (event.metaKey || event.ctrlKey || event.altKey || event.defaultPrevented) return;
      if (isReaderNavigationTarget(event.target) || messages.length === 0) return;
      const container = scrollRef.current;
      if (!container) return;
      const current = currentMessageFromScroll();
      const next = nextMessageIndex(current, messages.length, event.key === "j" ? 1 : -1);
      if (next === null) return;
      event.preventDefault();
      scrollToMessage(next);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [messages.length]);

  // Esc：查找栏打开时先关查找；否则关闭阅读器。删除对话框等模态以 capture 拦截并 stopPropagation，不会误触。
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (findOpen) {
        event.stopPropagation();
        closeFind();
        return;
      }
      event.stopPropagation();
      onBack();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onBack, findOpen, closeFind]);

  // 打开 / 正文命中跳转：定位到指定消息；首批或后台追加到达后重试，全部加载完仍缺失则回顶部。
  useEffect(() => {
    if (loadingFirst || messages.length === 0) return;
    const target = initialFind?.messageIndex;
    if (target != null && target >= 0 && target < messages.length) {
      const timer = window.setTimeout(() => scrollToMessage(target), 60);
      return () => window.clearTimeout(timer);
    }
    if (done && typeof scrollRef.current?.scrollTo === "function") {
      scrollRef.current.scrollTo({ top: 0 });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session.sessionId, messages.length, initialFind?.messageIndex, done, loadingFirst]);

  // 大纲节点偏移量预计算：滚动时不再每次 getElementById 读布局，命中定位直接查缓存。
  const outlineOffsetsRef = useRef<Map<string, number>>(new Map());
  useLayoutEffect(() => {
    const container = scrollRef.current;
    if (!container) return;
    const measure = () => {
      const offsets = new Map<string, number>();
      const containerTop = container.offsetTop;
      for (const item of outline) {
        const el = document.getElementById(item.id);
        if (el) offsets.set(item.id, el.offsetTop - containerTop);
      }
      outlineOffsetsRef.current = offsets;
    };
    measure();
    if (typeof ResizeObserver !== "undefined") {
      const observer = new ResizeObserver(measure);
      observer.observe(container);
      return () => observer.disconnect();
    }
    return undefined;
  }, [outline, messages]);

  const onScroll = () => {
    const container = scrollRef.current;
    if (!container) return;
    const top = container.scrollTop;
    setScrollTop(top);
    const offsets = outlineOffsetsRef.current;
    let current = "";
    for (const item of outline) {
      const elTop = offsets.get(item.id);
      if (elTop !== undefined && elTop - 80 <= top) current = item.id;
    }
    setActiveOutline(current);
  };

  const timeline = useMemo(
    () =>
      messages.map((message, index) => {
        const text =
          message.blocks
            .filter((b) => b.kind === "text")
            .map((b) => b.text ?? "")
            .join(" ")
            .replace(/\s+/g, " ")
            .trim() || message.text?.replace(/\s+/g, " ").trim() || "";
        return { index, role: message.role, ts: message.ts, text: text.slice(0, 80) };
      }),
    [messages],
  );

  return (
    <div className="sm-reader-overlay" role="dialog" aria-modal="true" aria-label={`会话阅读：${title}`}>
      <header className="sm-reader-header">
        <div className="sm-reader-header-left">
          <button type="button" className="sm-icon-btn" title="返回列表（Esc）" aria-label="返回列表" onClick={onBack}>
            <Icon name="arrowRight" size={16} className="sm-back-flip" />
          </button>
          <div className="sm-reader-title-wrap">
            <div className="sm-reader-title" title={title}>
              {title}
            </div>
            <div className="sm-reader-sub">
              <span className="sm-app-tag" data-app={session.providerId}>
                <AppGlyph app={session.providerId} size={15} />
                {appDisplayName(session.providerId)}
              </span>
              {session.model ? <span className="tiny">{session.model}</span> : null}
              {session.projectDir ? (
                <button type="button" className="sm-reader-project" title="复制项目目录" onClick={onCopyProject}>
                  <Icon name="file" size={11} />
                  {getBaseName(session.projectDir)}
                </button>
              ) : null}
              {archived ? <span className="sm-badge-archived">已归档</span> : null}
              {session.lastActiveAt ? <span className="tiny">{formatFullDateTime(session.lastActiveAt)}</span> : null}
            </div>
          </div>
        </div>
        <div className="sm-reader-header-actions">
          <button type="button" className="sm-icon-btn" title="上一条会话" disabled={!hasPrev} onClick={onPrev}>
            <Icon name="arrowUp" size={15} />
          </button>
          <button type="button" className="sm-icon-btn" title="下一条会话" disabled={!hasNext} onClick={onNext}>
            <Icon name="arrowDown" size={15} />
          </button>
          <span className="sm-reader-sep" />
          <button
            ref={findButtonRef}
            type="button"
            className="sm-icon-btn"
            title="在会话中查找（Ctrl/⌘+F）"
            aria-label="在会话中查找"
            aria-expanded={findOpen}
            onClick={openFind}
          >
            <Icon name="search" size={15} />
          </button>
          {launchTerminal && session.resumeCommand ? (
            <button type="button" className="btn sm-btn-mini" title={`在 ${launchTerminal} 中恢复`} onClick={onLaunch}>
              <Icon name="terminal" size={13} /> 终端续跑
            </button>
          ) : null}
          {session.resumeCommand ? (
            <button type="button" className="sm-icon-btn" title="复制恢复命令" onClick={onCopyResume}>
              <Icon name="copy" size={14} />
            </button>
          ) : null}
          {session.resumeCommand ? (
            <div className="sm-menu-wrap">
              <button
                type="button"
                className="sm-icon-btn"
                title="更多恢复方式"
                aria-label="更多恢复方式"
                aria-haspopup="menu"
                aria-expanded={resumeMenuOpen}
                onClick={() => setResumeMenuOpen((v) => !v)}
              >
                <Icon name="chevronDown" size={14} />
              </button>
              {resumeMenuOpen ? (
                <div className="sm-menu sm-menu-right" role="menu">
                  {launchTerminal ? (
                    <button
                      type="button"
                      role="menuitem"
                      onClick={() => { setResumeMenuOpen(false); onLaunch(); }}
                    >
                      <Icon name="play" size={13} /> 在{launchTerminal}中恢复
                    </button>
                  ) : null}
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => { setResumeMenuOpen(false); onCopyResume(); }}
                  >
                    <Icon name="copy" size={13} /> 复制恢复命令
                  </button>
                  {session.projectDir ? (
                    <button
                      type="button"
                      role="menuitem"
                      onClick={() => {
                        setResumeMenuOpen(false);
                        onCopyText(
                          buildCdResumeCommand(session.projectDir as string, session.resumeCommand as string),
                          "已复制「进入目录并恢复」命令",
                        );
                      }}
                    >
                      <Icon name="file" size={13} /> 复制「进入目录并恢复」命令
                    </button>
                  ) : null}
                  <div className="sm-menu-sep" />
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => { setResumeMenuOpen(false); onOpenTerminalSettings(); }}
                  >
                    <Icon name="settings2" size={13} /> 首选终端设置…
                  </button>
                </div>
              ) : null}
            </div>
          ) : (
            <button
              type="button"
              className="sm-icon-btn"
              title="首选终端设置"
              aria-label="首选终端设置"
              onClick={onOpenTerminalSettings}
            >
              <Icon name="settings2" size={14} />
            </button>
          )}
          <button type="button" className="sm-icon-btn" title="导出 Markdown" onClick={onExportMarkdown}>
            <Icon name="download" size={15} />
          </button>
          <button type="button" className="sm-icon-btn" title="复制源文件路径" disabled={!session.sourcePath} onClick={onCopySource}>
            <Icon name="file" size={14} />
          </button>
          {onRevealSource ? (
            <button
              type="button"
              className="sm-icon-btn"
              title="在文件夹中显示"
              disabled={!session.sourcePath}
              onClick={onRevealSource}
            >
              <Icon name="external" size={14} />
            </button>
          ) : null}
          <button type="button" className="sm-icon-btn" title="复制会话 ID" onClick={onCopyId}>
            <Icon name="copy" size={14} />
          </button>
          <button type="button" className="sm-icon-btn" title="重新加载消息" onClick={reload} disabled={loadingFirst}>
            <Icon name="refresh" size={14} className={loadingFirst ? "sm-spin" : ""} />
          </button>
          <button type="button" className="sm-icon-btn sm-icon-danger" title="删除该会话" onClick={onDelete}>
            <Icon name="trash" size={15} />
          </button>
        </div>
      </header>

      {findOpen ? (
        <div className="sm-reader-findbar" role="search" aria-label="在会话中查找">
          <Icon name="search" size={13} className="sm-reader-find-icon" />
          <input
            ref={findInputRef}
            className="sm-reader-find-input"
            value={findQuery}
            placeholder="查找会话内容…"
            aria-label="查找内容"
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => { setFindQuery(event.target.value); setFindIndex(1); }}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.stopPropagation();
                closeFind();
              } else if (event.key === "Enter") {
                event.preventDefault();
                stepFind(event.shiftKey ? -1 : 1);
              }
            }}
          />
          <span
            className={`sm-reader-find-count${findQuery.trim() && findTotal === 0 ? " is-empty" : ""}`}
            role="status"
          >
            {findQuery.trim() ? (findTotal > 0 ? `${findCurrent} / ${findTotal}` : "无结果") : ""}
          </span>
          <button type="button" className="sm-icon-btn" title="上一个匹配（Shift+Enter）" aria-label="上一个匹配" disabled={!findTotal} onClick={() => stepFind(-1)}>
            <Icon name="arrowUp" size={14} />
          </button>
          <button type="button" className="sm-icon-btn" title="下一个匹配（Enter）" aria-label="下一个匹配" disabled={!findTotal} onClick={() => stepFind(1)}>
            <Icon name="arrowDown" size={14} />
          </button>
          <button type="button" className="sm-icon-btn" title="关闭查找（Esc）" aria-label="关闭查找" onClick={closeFind}>
            <Icon name="x" size={14} />
          </button>
        </div>
      ) : null}

      <div className="sm-reader-body">
        <main className="sm-reader-main" ref={scrollRef} onScroll={onScroll}>
          {loadingFirst ? (
            <div className="sm-reader-state">
              <Icon name="refresh" size={20} className="sm-spin" />
              <span>正在加载会话消息…</span>
            </div>
          ) : error ? (
            <div className="sm-reader-state sm-reader-error">
              <Icon name="alert" size={20} />
              <span>{error}</span>
              <button type="button" className="btn" onClick={reload}>重试</button>
            </div>
          ) : messages.length === 0 ? (
            <div className="sm-reader-state">
              <Icon name="message" size={20} />
              <span>该会话没有可展示的消息。</span>
            </div>
          ) : (
            <div className="sm-reader-stream-wrap">
              {finalReply ? (
                <section className="sm-final-reply">
                  <div className="sm-final-reply-head">
                    <Icon name="checkCircle" size={14} /> 最终回复
                    <button
                      type="button"
                      className="sm-icon-btn sm-final-copy"
                      title="复制最终回复"
                      aria-label="复制最终回复"
                      onClick={() => onCopyText(finalReply.text, "已复制最终回复")}
                    >
                      <Icon name="copy" size={13} />
                    </button>
                  </div>
                  <SessionMarkdown
                    content={finalReply.text}
                    providerId={session.providerId}
                    sourcePath={session.sourcePath ?? ""}
                    highlight={findHighlight}
                  />
                </section>
              ) : null}

              <div className="sm-reader-stream" style={{ position: "relative", height: streamHeight }}>
                <div style={{ height: prefix[startChunk] }} aria-hidden="true" />
                {chunks.slice(startChunk, endChunk).map((chunk, i) => {
                  const chunkIndex = startChunk + i;
                  const turn = chunk.turn;
                  const aggregatedTurn = readerTurnByOldIndex.get(turn.index);
                  const showAggregation =
                    aggregatedTurn &&
                    (aggregatedTurn.steps.length > 0 ||
                      aggregatedTurn.chapters.length > 0 ||
                      aggregatedTurn.leadingEvents.length > 0 ||
                      aggregatedTurn.trailingEvents.length > 0);
                  return (
                    <MeasuredChunk
                      key={turn.index}
                      index={chunkIndex}
                      top={prefix[chunkIndex]}
                      onMeasure={reportChunkHeight}
                    >
                      <section className="sm-turn">
                        <div className="sm-turn-head">
                          <span className="sm-turn-index">第 {turn.index + 1} 轮</span>
                          {turn.userText ? (
                            <span className="sm-turn-user" title={turn.userText}>
                              {turn.userText.replace(/\s+/g, " ").slice(0, 120)}
                            </span>
                          ) : null}
                        </div>
                        {showAggregation && aggregatedTurn ? (
                          <ReaderTurnAggregation
                            turn={aggregatedTurn}
                            providerId={session.providerId}
                            sourcePath={session.sourcePath ?? ""}
                            projectDir={session.projectDir ?? null}
                            searchHits={findOpen ? readerSearchHits : null}
                            onCopyText={onCopyText}
                          />
                        ) : null}
                        {turn.messageIndices.map((messageIndex) => (
                          <ReaderMessage
                            key={messageIndex}
                            index={messageIndex}
                            message={messages[messageIndex]}
                            flash={flashIndex === messageIndex}
                            providerId={session.providerId}
                            sourcePath={session.sourcePath ?? ""}
                            highlight={findHighlight}
                            hideExecutionKinds={aggregatedMessageIndices.has(messageIndex)}
                          />
                        ))}
                      </section>
                    </MeasuredChunk>
                  );
                })}
                <div style={{ height: Math.max(0, streamHeight - prefix[endChunk]) }} aria-hidden="true" />

                <div ref={sentinelRef} className="sm-reader-sentinel" aria-hidden="true" />

                {loadingMore ? (
                  <div className="sm-reader-loading-more">
                    <Icon name="refresh" size={13} className="sm-spin" />
                    正在加载剩余消息… 已加载 {messages.length}{total > 0 ? ` / ${total}` : ""} 条
                  </div>
                ) : null}
                {!loadingMore && done && messages.length > 0 ? (
                  <div className="sm-reader-loaded-done">
                    已加载全部 {messages.length} 条消息{total > 0 ? `（共 ${total} 条）` : ""}
                  </div>
                ) : null}
              </div>
            </div>
          )}
        </main>

        <aside className="sm-reader-aside">
          <div className="sm-aside-section">
            <button type="button" className="sm-aside-toggle" onClick={() => setShowTimeline((v) => !v)}>
              <Icon name="clock" size={13} /> 时间线
              <Icon name={showTimeline ? "chevronDown" : "chevronRight"} size={12} />
            </button>
            {showTimeline ? (
              <ul className="sm-timeline">
                {timeline.map((item) => (
                  <li key={item.index}>
                    <button
                      type="button"
                      className="sm-timeline-item"
                      onClick={() => scrollToMessage(item.index)}
                      title={item.text}
                    >
                      <span className={`sm-timeline-dot sm-role-${item.role}`} />
                      <span className="sm-timeline-text">
                        <span className="sm-timeline-role">{roleLabel(item.role)}</span>
                        {item.ts ? <span className="tiny">{formatMessageTime(item.ts)}</span> : null}
                        <span className="sm-timeline-snippet">{item.text || "（无文本）"}</span>
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            ) : null}
          </div>

          <div className="sm-aside-section">
            <div className="sm-aside-title">
              <Icon name="layers" size={13} /> 大纲
            </div>
            {outline.length === 0 ? (
              <p className="sm-aside-empty">该会话没有 Markdown 标题。</p>
            ) : (
              <ul className="sm-outline">
                {outline.map((item) => (
                  <li key={item.id}>
                    <button
                      type="button"
                      className={`sm-outline-item sm-outline-l${item.level}${activeOutline === item.id ? " sm-outline-active" : ""}`}
                      onClick={() => scrollToMessage(item.messageIndex)}
                      title={item.text}
                    >
                      {item.text}
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </aside>
      </div>
    </div>
  );
}
