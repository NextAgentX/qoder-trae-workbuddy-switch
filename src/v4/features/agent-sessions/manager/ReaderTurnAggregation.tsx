// 工作流 B4 · 阅读器 turn 富聚合层（对照 cc-switch reader/SessionChapterRow、SessionTimeline、
// SessionStep、SessionStepDetails、SessionEventRow、SessionNoteRow、SessionQuestion）。
// 数据来自 reader-turns.buildTurns 的 SessionTurn；本组件只负责按参考语义渲染：
// 章节分隔行、时间线折叠摘要、连续工具合并步骤组、失败步骤置顶预览、事件/备注行、
// 步骤详情状态边框与 token/cost。提问块长文本折叠 + 专属复制常量也从这里导出。

import { memo, useMemo, useState } from "react";
import { Icon } from "../../../ui";
import type { NormalizedBlock } from "../blocks";
import { SessionMarkdown } from "./SessionMarkdown";
import { SessionDiffView } from "./SessionDiffView";
import { SessionImageGallery } from "./SessionImageGallery";
import { SessionStructuredImageGrid } from "./SessionStructuredImage";
import { PaginatedBlockContent } from "./PaginatedBlockContent";
import { getBlockDiffMemo } from "./session-diff";
import {
  FAILURE_PREVIEW_LINES,
  isTimelineExpanded,
  MAX_PINNED_FAILURES,
  STEP_PREVIEW_LINES,
  stepSearchText,
  type EventStep,
  type MergedStep,
  type NoteStep,
  type SearchHits,
  type SessionTurn,
  type TimelineStep,
  type ToolStep,
  type TurnChapter,
} from "./reader-turns";
import {
  formatDuration,
  formatMergedTitle,
  formatStepMeta,
  formatStepTitle,
  formatTokens,
  getReaderStyle,
  isFailureStep,
  summarizeTurn,
  type ReaderStyle,
} from "./reader-tool-summary";

/** 提问超过 3000 字折叠到 1500 字（对照参考 SessionQuestion COLLAPSE_THRESHOLD/COLLAPSED_LENGTH）。 */
export const COLLAPSE_THRESHOLD = 3000;
export const COLLAPSED_LENGTH = 1500;

export function formatCharCount(count: number): string {
  return count >= 1000 ? `${(count / 1000).toFixed(1)}k` : String(count);
}

/* ---------------- 章节行 ---------------- */

function ChapterRow({ chapter }: { chapter: TurnChapter }) {
  return (
    <div className="sm-agg-chapter" data-chapter-id={chapter.id}>
      <Icon name="sparkles" size={13} className="sm-agg-chapter-icon" />
      <span className="sm-agg-chapter-title">{chapter.title}</span>
      {chapter.summary ? (
        <span className="sm-agg-chapter-summary" title={chapter.summary}>
          {chapter.summary}
        </span>
      ) : null}
    </div>
  );
}

/* ---------------- 事件行（含注入事件标签） ---------------- */

interface EventDisplay {
  label: string;
  detail?: string;
  tone: "muted" | "danger";
  injected?: boolean;
}

/** 注入内容标签：AGENTS.md / environment_context / system-reminder / developer… */
export function injectedLabel(text: string, role?: string): string | undefined {
  const agents = /^#\s*(AGENTS\.md|CLAUDE\.md|GEMINI\.md)\b/.exec(text.trim());
  if (agents) return agents[1];
  const tag = /^<([a-zA-Z][\w-]*)/.exec(text.trim());
  if (tag) return tag[1];
  if (role && role !== "user") return role;
  return undefined;
}

function describeReaderEvent(block: NormalizedBlock): EventDisplay {
  const text = block.text?.trim() ?? "";
  const kind = block.eventKind ?? "";
  const injected =
    /^(system-reminder|agent_message|environment_context|developer|injected)/i.test(kind) ||
    /^<[a-zA-Z][\w-]*>/.test(text);
  switch (kind) {
    case "aborted":
      return { label: "已中断", tone: "muted" };
    case "compaction":
      return { label: "上下文已压缩", detail: text || undefined, tone: "muted" };
    case "model_change":
      return { label: `模型切换：${text}`, tone: "muted" };
    case "thinking_level":
      return { label: `思考级别：${text}`, tone: "muted" };
    case "hook":
      return { label: "Hook 错误", detail: text || undefined, tone: "danger" };
    case "pr_link": {
      const number =
        /#(\d+)/.exec(text)?.[1] ?? /\/pull\/(\d+)/.exec(block.url ?? "")?.[1];
      return { label: number ? `PR #${number}` : "PR 链接", tone: "muted" };
    }
    case "slash_command":
      return { label: `斜杠命令：${text}`, tone: "muted" };
    case "sub_agent": {
      const match = /^([^:\s]{1,40}):\s*([\s\S]*)$/.exec(text);
      return {
        label: match ? `子代理 ${match[1]}` : "子代理消息",
        detail: match?.[2] || undefined,
        tone: "muted",
      };
    }
    case "goal":
      return { label: text ? `目标状态：${text}` : "目标更新", tone: "muted" };
    case "error":
      return { label: text || "事件错误", detail: undefined, tone: "danger" };
    default:
      return { label: text || kind || "事件", tone: injected ? "muted" : "muted", injected };
  }
}

function EventRow({ step }: { step: EventStep }) {
  const [open, setOpen] = useState(false);
  const display = describeReaderEvent(step.block);
  const detail = [display.detail, step.body?.trim()].filter(Boolean).join("\n\n") || undefined;
  const hasDetail = Boolean(detail);
  return (
    <div className={`sm-agg-event sm-agg-event-${display.tone}`}>
      <span className="sm-agg-event-glyph">·</span>
      {display.injected ? <span className="sm-agg-injected-tag">注入</span> : null}
      {hasDetail ? (
        <button
          type="button"
          className="sm-agg-event-toggle"
          aria-expanded={open}
          onClick={() => setOpen((v) => !v)}
        >
          <span className="sm-agg-event-label">{display.label}</span>
          <Icon name="chevronRight" size={12} className={open ? "sm-rotate-90" : ""} />
        </button>
      ) : (
        <span className="sm-agg-event-label">{display.label}</span>
      )}
      {open && hasDetail ? <div className="sm-agg-event-detail">{detail}</div> : null}
    </div>
  );
}

/* ---------------- 备注行 ---------------- */

function isLongNote(text: string): boolean {
  return text.length > 240 || text.split("\n").length > 3;
}

function NoteRow({
  step,
  providerId,
  sourcePath,
}: {
  step: NoteStep;
  providerId: string;
  sourcePath: string;
}) {
  const [open, setOpen] = useState(false);
  const long = isLongNote(step.text);
  const clamped = long && !open;
  return (
    <div className="sm-agg-note">
      <span className="sm-agg-note-glyph">◦</span>
      <div className="sm-agg-note-body">
        <div className={clamped ? "sm-agg-note-clamp" : ""}>
          <SessionMarkdown content={step.text} providerId={providerId} sourcePath={sourcePath} />
        </div>
        {long ? (
          <button type="button" className="sm-agg-note-toggle" onClick={() => setOpen((v) => !v)}>
            {open ? "收起" : "展开全文"}
          </button>
        ) : null}
      </div>
    </div>
  );
}

/* ---------------- 步骤详情 ---------------- */

function StepDetails({
  step,
  providerId,
  sourcePath,
  previewLines,
}: {
  step: ToolStep;
  providerId: string;
  sourcePath: string;
  previewLines: number;
}) {
  const { call, result, status } = step;
  const callDiff = call ? getBlockDiffMemo(call) : null;
  const resultDiff = result ? getBlockDiffMemo(result) : null;
  const outputPreview = result?.text
    ? result.text.split("\n").slice(0, previewLines).join("\n")
    : "";
  const statusClass = `sm-step-status-${status ?? "unknown"}`;

  return (
    <div className={`sm-agg-step-detail ${statusClass}`} role="region">
      {call?.inputText || call?.inputFull ? (
        <div className="sm-agg-step-section">
          <div className="sm-agg-step-section-label">参数</div>
          <PaginatedBlockContent
            providerId={providerId}
            sourcePath={sourcePath}
            contentRef={call.inputFull}
            preview={call.inputText || call.title || ""}
            variant="pre"
            maxHeight={260}
          />
        </div>
      ) : null}

      {callDiff ? (
        <div className="sm-agg-step-section">
          <div className="sm-agg-step-section-label">改动</div>
          <SessionDiffView text={callDiff.text} />
        </div>
      ) : null}

      {resultDiff ? (
        <div className="sm-agg-step-section">
          <SessionDiffView text={resultDiff.text} />
        </div>
      ) : result?.text || result?.full ? (
        <div className="sm-agg-step-section">
          <div className="sm-agg-step-section-label">输出</div>
          <PaginatedBlockContent
            providerId={providerId}
            sourcePath={sourcePath}
            contentRef={result.full}
            preview={outputPreview || "（无输出）"}
            variant="pre"
            maxHeight={320}
          />
        </div>
      ) : null}

      {result?.images && result.images.length > 0 ? (
        <SessionStructuredImageGrid providerId={providerId} sourcePath={sourcePath} images={result.images} variant="result" />
      ) : null}
      {result?.text ? (
        <SessionImageGallery text={result.text} providerId={providerId} sourcePath={sourcePath} />
      ) : null}

      {step.cost?.tokens || step.cost?.costUsd ? (
        <div className="sm-agg-step-cost">
          {step.cost.tokens ? <span>tokens {formatTokens(step.cost.tokens)}</span> : null}
          {step.cost.costUsd ? <span>费用 ${step.cost.costUsd.toFixed(4)}</span> : null}
        </div>
      ) : null}
    </div>
  );
}

/* ---------------- 工具 / 合并步骤行 ---------------- */

interface StepCtx {
  providerId: string;
  sourcePath: string;
  projectDir?: string | null;
  style: ReaderStyle;
  searchHits?: SearchHits | null;
  overrides: Map<string, boolean>;
  toggle: (id: string) => void;
}

function resolveExpanded(step: TimelineStep, ctx: StepCtx): boolean {
  const override = ctx.overrides.get(step.id);
  if (override !== undefined) return override;
  return isFailureStep(step) || Boolean(ctx.searchHits?.stepIds.has(step.id));
}

function StepRow({ step, depth, ctx }: { step: TimelineStep; depth: 0 | 1; ctx: StepCtx }) {
  if (step.kind === "thinking" || step.kind === "image") {
    // 思考 / 图片仍由消息流的 ReaderBlock 渲染，聚合层不重复。
    return null;
  }
  if (step.kind === "event") return <EventRow step={step} />;
  if (step.kind === "note")
    return (
      <NoteRow
        step={step}
        providerId={ctx.providerId}
        sourcePath={ctx.sourcePath}
      />
    );

  const expanded = resolveExpanded(step, ctx);
  const isMerged = step.kind === "merged";
  const title = isMerged
    ? formatMergedTitle(step as MergedStep)
    : formatStepTitle(step as ToolStep, ctx.style, { projectDir: ctx.projectDir });
  const meta = formatStepMeta(step as ToolStep | MergedStep, ctx.style);
  const failure = step.status === "error" || step.status === "interrupted";
  const previewLines = failure ? FAILURE_PREVIEW_LINES : STEP_PREVIEW_LINES;

  return (
    <div className={`sm-agg-step${depth === 1 ? " sm-agg-step-child" : ""}`}>
      <button
        type="button"
        className="sm-agg-step-row"
        aria-expanded={expanded}
        onClick={() => ctx.toggle(step.id)}
        title={title.text}
      >
        <span className={`sm-agg-step-glyph sm-tone-${meta.tone}`}>{meta.glyph}</span>
        <span className="sm-agg-step-title">
          <span className="sm-agg-step-verb">{title.verb}</span>
          {title.target ? <span className="sm-agg-step-target"> {title.target}</span> : null}
        </span>
        {title.detail ? <span className="sm-agg-step-detail-text">{title.detail}</span> : null}
        <span className="sm-agg-step-meta">
          {failure ? <span className={`sm-tone-${meta.tone} sm-agg-step-status`}>{step.status === "interrupted" ? "中断" : "失败"}</span> : null}
          {meta.exitCode !== undefined ? <span>exit {meta.exitCode}</span> : null}
          {meta.durationMs ? <span>{formatDuration(meta.durationMs)}</span> : null}
          {meta.lineCount !== undefined ? <span>{meta.lineCount} 行</span> : null}
          {meta.diff ? <span className="sm-agg-step-diff">+{meta.diff.added} −{meta.diff.removed}</span> : null}
          {meta.tokens !== undefined ? <span>{formatTokens(meta.tokens)} tok</span> : null}
          <Icon name="chevronRight" size={12} className={expanded ? "sm-rotate-90" : ""} />
        </span>
      </button>
      {expanded && isMerged ? (
        <div className="sm-agg-children">
          {(step as MergedStep).children.map((child) => (
            <StepRow key={child.id} step={child} depth={1} ctx={ctx} />
          ))}
        </div>
      ) : null}
      {expanded && !isMerged && step.kind === "tool" ? (
        <StepDetails step={step} providerId={ctx.providerId} sourcePath={ctx.sourcePath} previewLines={previewLines} />
      ) : null}
    </div>
  );
}

/* ---------------- 时间线折叠摘要行 ---------------- */

function TimelineSummary({
  turn,
  expanded,
  hiddenFailures,
  noFinal,
  onToggle,
  onCopyTurn,
}: {
  turn: SessionTurn;
  expanded: boolean;
  hiddenFailures: number;
  noFinal: boolean;
  onToggle: () => void;
  onCopyTurn: () => void;
}) {
  const summary = summarizeTurn(turn);
  const parts: { text: string; danger?: boolean }[] = [];
  if (summary.commandCount > 0) parts.push({ text: `${summary.commandCount} 个命令` });
  if (summary.filesChanged > 0) parts.push({ text: `改了 ${summary.filesChanged} 个文件` });
  if (summary.errorCount > 0) parts.push({ text: `${summary.errorCount} 个失败`, danger: true });
  if (summary.durationMs !== undefined && summary.durationMs > 0) {
    parts.push({ text: `⏱ ${formatDuration(summary.durationMs)}` });
  }
  if (summary.tokens !== undefined) parts.push({ text: `${formatTokens(summary.tokens)} tokens` });

  return (
    <div className="sm-agg-timeline">
      <button type="button" className="sm-agg-timeline-toggle" aria-expanded={expanded} onClick={onToggle}>
        <Icon name="chevronRight" size={13} className={expanded ? "sm-rotate-90" : ""} />
        <span className="sm-agg-timeline-label">执行过程 · {summary.stepCount || turn.steps.length} 步</span>
        {parts.map((part, i) => (
          <span key={i} className={part.danger ? "sm-agg-timeline-part sm-tone-danger" : "sm-agg-timeline-part"}>
            · {part.text}
          </span>
        ))}
        {hiddenFailures > 0 ? <span className="sm-agg-timeline-more">另有 {hiddenFailures} 个失败未展开</span> : null}
        {noFinal ? <span className="sm-agg-timeline-more">本轮无最终回复</span> : null}
      </button>
      <button type="button" className="sm-icon-btn sm-agg-copy-turn" title="复制本轮执行过程" aria-label="复制本轮执行过程" onClick={onCopyTurn}>
        <Icon name="copy" size={12} />
      </button>
    </div>
  );
}

function turnPlainText(turn: SessionTurn): string {
  const parts: string[] = [];
  if (turn.question?.text) parts.push(turn.question.text);
  turn.steps.forEach((step) => {
    const text = stepSearchText(step);
    if (text) parts.push(text);
  });
  if (turn.final?.text) parts.push(turn.final.text);
  return parts.join("\n\n");
}

/* ---------------- 主组件 ---------------- */

export interface ReaderTurnAggregationProps {
  turn: SessionTurn;
  providerId: string;
  sourcePath: string;
  projectDir?: string | null;
  searchHits?: SearchHits | null;
  onCopyText: (text: string, okMessage: string) => void;
}

export const ReaderTurnAggregation = memo(function ReaderTurnAggregation({
  turn,
  providerId,
  sourcePath,
  projectDir,
  searchHits,
  onCopyText,
}: ReaderTurnAggregationProps) {
  const style = useMemo(() => getReaderStyle(providerId), [providerId]);
  const [userOverride, setUserOverride] = useState<boolean | null>(null);
  const [stepOverrides, setStepOverrides] = useState<Map<string, boolean>>(new Map());

  const expanded = userOverride ?? isTimelineExpanded(turn, { search: searchHits });
  const toggleTimeline = () => setUserOverride((v) => !(v ?? expanded));
  const toggleStep = (id: string) =>
    setStepOverrides((prev) => {
      const next = new Map(prev);
      const target = turn.steps.find((s) => s.id === id);
      const fallback = target
        ? isFailureStep(target) || Boolean(searchHits?.stepIds.has(target.id))
        : false;
      const current = next.get(id) ?? fallback;
      next.set(id, !current);
      return next;
    });

  const ctx: StepCtx = {
    providerId,
    sourcePath,
    projectDir,
    style,
    searchHits,
    overrides: stepOverrides,
    toggle: toggleStep,
  };

  const failures = turn.steps.filter(isFailureStep);
  const pinned = expanded ? [] : failures.slice(0, MAX_PINNED_FAILURES);
  const hiddenFailures = expanded ? 0 : failures.length - pinned.length;
  const noFinal = !turn.final;
  const singleNonFailure = turn.steps.length === 1 && !isFailureStep(turn.steps[0]);

  const chaptersBefore = (stepId?: string) =>
    turn.chapters.filter((c) => c.beforeStepId === stepId);

  return (
    <div className="sm-turn-aggregation" data-turn-key={turn.key}>
      {turn.leadingEvents.map((event) => (
        <EventRow key={event.id} step={{ kind: "event", id: event.id, messageIndex: event.messageIndex, block: event.block, body: event.body }} />
      ))}

      {singleNonFailure ? (
        <>
          {chaptersBefore(turn.steps[0].id).map((c) => <ChapterRow key={c.id} chapter={c} />)}
          <StepRow step={turn.steps[0]} depth={0} ctx={ctx} />
          {chaptersBefore().map((c) => <ChapterRow key={c.id} chapter={c} />)}
        </>
      ) : (
        <>
          {!expanded ? turn.chapters.map((c) => <ChapterRow key={c.id} chapter={c} />) : null}
          {turn.steps.length > 0 ? (
            <TimelineSummary
              turn={turn}
              expanded={expanded}
              hiddenFailures={hiddenFailures}
              noFinal={noFinal}
              onToggle={toggleTimeline}
              onCopyTurn={() => onCopyText(turnPlainText(turn), "已复制本轮执行过程")}
            />
          ) : null}
          {(expanded ? turn.steps : pinned).map((step) => (
            <div key={step.id}>
              {expanded ? chaptersBefore(step.id).map((c) => <ChapterRow key={c.id} chapter={c} />) : null}
              <StepRow step={step} depth={0} ctx={ctx} />
            </div>
          ))}
          {expanded ? chaptersBefore().map((c) => <ChapterRow key={c.id} chapter={c} />) : null}
        </>
      )}

      {turn.trailingEvents.map((event) => (
        <EventRow key={event.id} step={{ kind: "event", id: event.id, messageIndex: event.messageIndex, block: event.block, body: event.body }} />
      ))}
    </div>
  );
});
