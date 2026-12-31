// Wave C · C3：「换 Agent 继续」弹窗。
//
// S1：展示归一化统计与丢失项、复制引导 prompt、保存 `.md`；
// S2：选择有公开 CLI 新会话入口的目标 Agent，在新终端中打开（不 --resume 源会话，
//     打开前自动复制引导 prompt，用户粘贴即可继续）；
// S3：逐 Agent 核对无公开导入接口，不提供「导入为新会话」控件、不写目标 Agent 私有目录。
// 源会话只读，不会被执行 S2 时的操作修改。

import { useMemo, useState } from "react";
import { Copy, Download, ExternalLink } from "lucide-react";

import { openAgentSessionTarget } from "@/lib/api/agent-sessions";

import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "./ui/dialog";
import { buildAgentSwitchPrompt } from "./agent-switch";
import { launchableSwitchTargets } from "./agent-switch-targets";
import type { MarkdownExportOptions } from "./exportMarkdown";
import type { SessionTurn } from "./turns";

export interface AgentSwitchDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  turns: SessionTurn[];
  options: MarkdownExportOptions;
  /** 源 Agent 展示名（如 `Claude Code`）。 */
  sourceLabel: string;
  /** 源 Agent providerId（用于排除源 Agent 本身 & 定位源会话 cwd）。 */
  sourceProviderId?: string;
  /** 源会话 id（与 sourceProviderId 一起交给 core 推导目标新会话 cwd）。 */
  sourceSessionId?: string;
  onCopyPrompt: (prompt: string) => void;
  onSaveMarkdown: (prompt: string) => void;
}

const statItem = (label: string, value: string | number) => (
  <span
    key={label}
    className="inline-flex items-center gap-1 rounded-control border border-border bg-card px-2 py-0.5 text-caption text-fg-2"
  >
    <span className="text-fg-3">{label}</span>
    <b className="font-medium text-fg-1">{value}</b>
  </span>
);

export function AgentSwitchDialog({
  open,
  onOpenChange,
  title,
  turns,
  options,
  sourceLabel,
  sourceProviderId,
  sourceSessionId,
  onCopyPrompt,
  onSaveMarkdown,
}: AgentSwitchDialogProps) {
  const bundle = useMemo(
    () => (open ? buildAgentSwitchPrompt({ title, turns, options, sourceLabel }) : null),
    [open, title, turns, options, sourceLabel],
  );
  const targets = useMemo(
    () => launchableSwitchTargets(sourceProviderId),
    [sourceProviderId],
  );
  const [targetId, setTargetId] = useState("");
  const selected = targets.find((target) => target.providerId === targetId) ?? targets[0];
  const [opening, setOpening] = useState(false);
  const [openMessage, setOpenMessage] = useState("");
  const [openError, setOpenError] = useState("");

  const handleOpenTarget = async () => {
    if (!bundle || !selected || opening) return;
    setOpening(true);
    setOpenMessage("");
    setOpenError("");
    try {
      // 先把引导 prompt 放进剪贴板，目标新会话打开后直接粘贴即可继续。
      onCopyPrompt(bundle.prompt);
      const result = await openAgentSessionTarget({
        targetProviderId: selected.providerId,
        sourceProviderId,
        sourceSessionId,
      });
      const where = result.cwd ? `（${result.cwd}）` : "";
      setOpenMessage(
        `已在新终端打开 ${selected.label}${where}，引导 prompt 已复制，直接粘贴即可继续。`,
      );
    } catch (error) {
      setOpenError(error instanceof Error ? error.message : String(error));
    } finally {
      setOpening(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[720px] gap-3">
        <DialogHeader>
          <DialogTitle>换 Agent 继续</DialogTitle>
          <DialogDescription>
            把这段对话归一化成 Markdown，粘贴到目标 Agent 作为新会话的上下文。源会话只读，不会被修改。
          </DialogDescription>
        </DialogHeader>

        {bundle ? (
          <>
            <div className="flex flex-wrap gap-1.5" data-role="agent-switch-stats">
              {statItem("轮数", bundle.stats.turns)}
              {statItem("消息", bundle.stats.messages)}
              {statItem("工具调用", bundle.stats.toolCalls)}
              {statItem("图片", bundle.stats.images)}
              {statItem("估算 token", `≈${bundle.stats.approxTokens.toLocaleString()}`)}
            </div>

            <div className="rounded-control border border-border bg-subtle/60 p-2.5 text-caption text-fg-2">
              <div className="mb-1 font-medium text-fg-1">丢失 / 降级项</div>
              <ul className="m-0 list-disc space-y-0.5 ps-4">
                {bundle.losses.map((loss) => (
                  <li key={loss}>{loss}</li>
                ))}
              </ul>
            </div>

            <div data-role="agent-switch-targets">
              <div className="mb-1 text-caption font-medium text-fg-2">目标 Agent（新会话）</div>
              {selected ? (
                <>
                  <div className="flex flex-wrap gap-1.5" role="radiogroup" aria-label="目标 Agent">
                    {targets.map((target) => {
                      const active = target.providerId === selected.providerId;
                      return (
                        <button
                          key={target.providerId}
                          type="button"
                          role="radio"
                          aria-checked={active}
                          className={`inline-flex items-center gap-1.5 rounded-control border px-2 py-1 text-caption hover:bg-subtle ${
                            active
                              ? "border-primary bg-primary/10 text-fg-1"
                              : "border-border bg-card text-fg-2"
                          }`}
                          onClick={() => {
                            setTargetId(target.providerId);
                            setOpenMessage("");
                            setOpenError("");
                          }}
                        >
                          <span>{target.label}</span>
                          <code className="text-fg-3">{target.command}</code>
                        </button>
                      );
                    })}
                  </div>
                  <div className="mt-1 text-caption text-fg-3">
                    打开方式：<code>{selected.command}</code>（由本机现算的新会话启动命令，不带{" "}
                    <code>--resume</code>，不改源会话）。
                  </div>
                </>
              ) : (
                <div className="text-caption text-fg-3">
                  当前源 Agent 之外暂无可直接打开的目标 Agent。
                </div>
              )}
              <div className="mt-1 text-caption text-fg-3" data-role="agent-switch-import-note">
                导入为新会话：已逐 Agent 核对，暂无目标 Agent 提供公开导入接口，因此不提供格式直转，仍以引导 prompt 继续。
              </div>
              {openMessage ? (
                <div
                  role="status"
                  className="mt-1.5 rounded-control border border-border bg-subtle/60 px-2.5 py-1.5 text-caption text-success-text"
                >
                  {openMessage}
                </div>
              ) : null}
              {openError ? (
                <div
                  role="alert"
                  className="mt-1.5 rounded-control border border-border bg-subtle/60 px-2.5 py-1.5 text-caption text-danger-text"
                >
                  {openError}
                </div>
              ) : null}
            </div>

            <div>
              <div className="mb-1 text-caption font-medium text-fg-2">引导 prompt 预览</div>
              <pre
                className="m-0 max-h-[38vh] overflow-auto whitespace-pre-wrap rounded-control border border-border bg-card p-3 text-caption leading-relaxed text-fg-1"
                data-role="agent-switch-preview"
              >
                {bundle.prompt.slice(0, 8000)}
              </pre>
              <div className="mt-1 text-caption text-fg-3">
                预览最多 8,000 字；复制 / 保存的是完整内容（{bundle.stats.chars.toLocaleString()} 字符）。
              </div>
            </div>

            <DialogFooter className="gap-2">
              <button
                type="button"
                className="inline-flex h-8 items-center gap-1.5 rounded-control border border-border bg-card px-3 text-sm text-fg-1 hover:bg-subtle"
                onClick={() => onSaveMarkdown(bundle.prompt)}
              >
                <Download aria-hidden className="h-3.5 w-3.5" />
                保存 .md
              </button>
              <button
                type="button"
                disabled={!selected || opening}
                className="inline-flex h-8 items-center gap-1.5 rounded-control border border-border bg-card px-3 text-sm text-fg-1 hover:bg-subtle disabled:cursor-not-allowed disabled:opacity-50"
                onClick={() => void handleOpenTarget()}
                data-role="agent-switch-open"
              >
                <ExternalLink aria-hidden className="h-3.5 w-3.5" />
                {opening
                  ? "正在打开…"
                  : selected
                    ? `在 ${selected.label} 新会话中打开`
                    : "打开目标 Agent"}
              </button>
              <button
                type="button"
                className="inline-flex h-8 items-center gap-1.5 rounded-control bg-primary px-3 text-sm font-medium text-primary-foreground hover:opacity-90"
                onClick={() => onCopyPrompt(bundle.prompt)}
              >
                <Copy aria-hidden className="h-3.5 w-3.5" />
                复制引导 prompt
              </button>
            </DialogFooter>
          </>
        ) : null}
      </DialogContent>
    </Dialog>
  );
}
