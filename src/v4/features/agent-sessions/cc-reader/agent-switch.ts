// Wave C · C3 S1：「换 Agent 继续」的归一化转录（纯函数）。
//
// 设计依据：`docs/specs/AGENT-SWITCH-DESIGN-2026-12.md` §3。**不直转厂商私有格式**，
// 只把阅读器已经解析出的 turn 归一化成一段 Markdown，交给用户复制 / 保存，由目标 Agent
// 作为新会话的上下文。本模块只读、无副作用、不发起任何网络 / 文件写入。

import { transcriptToMarkdown, type MarkdownExportOptions } from "./exportMarkdown";
import type { SessionTurn, TimelineStep } from "./turns";

export interface AgentSwitchStats {
  /** 轮数（一问一答为一轮）。 */
  turns: number;
  /** 用户 / 助手消息条数（不含工具步骤）。 */
  messages: number;
  /** 工具调用（含合并组的子步骤）。 */
  toolCalls: number;
  /** 图片 / 附件引用数。 */
  images: number;
  /** 思考 / reasoning 步骤数。 */
  thinking: number;
  /** 导出文本字符数。 */
  chars: number;
  /** 粗略 token 估算（字符数 ÷ 4，仅用于提示上下文长度，不是厂商口径）。 */
  approxTokens: number;
}

export interface AgentSwitchBundle {
  /** 可直接粘贴到目标 Agent 的引导 prompt（含原文转录）。 */
  prompt: string;
  stats: AgentSwitchStats;
  /** 预览必须明说的降级项。 */
  losses: string[];
}

const countSteps = (
  steps: readonly TimelineStep[],
  acc: { tool: number; image: number; thinking: number },
) => {
  for (const step of steps) {
    if (step.kind === "tool") acc.tool += 1;
    else if (step.kind === "image") acc.image += 1;
    else if (step.kind === "thinking") acc.thinking += 1;
    else if (step.kind === "merged") countSteps(step.children, acc);
  }
};

/** 统计轮数 / 消息数 / 工具 / 图片 / 思考（与导出内容同一份 turns）。 */
export function collectAgentSwitchStats(turns: readonly SessionTurn[]): AgentSwitchStats {
  const acc = { tool: 0, image: 0, thinking: 0 };
  let messages = 0;
  for (const turn of turns) {
    if (turn.question) messages += 1;
    if (turn.final) messages += 1;
    countSteps(turn.steps, acc);
    if (turn.question) acc.image += turn.question.images.length;
    if (turn.final) acc.image += turn.final.images.length;
  }
  return {
    turns: turns.length,
    messages,
    toolCalls: acc.tool,
    images: acc.image,
    thinking: acc.thinking,
    chars: 0,
    approxTokens: 0,
  };
}

/**
 * 按本次会话实际内容生成降级说明（不写死一堆无关警告）。
 * 抽成独立纯函数便于单测；`buildAgentSwitchPrompt` 直接复用。
 */
export function agentSwitchLosses(
  stats: AgentSwitchStats,
  includeThinking: boolean,
): string[] {
  const losses: string[] = [];
  if (stats.toolCalls > 0) {
    losses.push("工具调用只保留命令与结果摘要，参数完整性与二进制结果不迁移");
  }
  if (stats.thinking > 0 && !includeThinking) {
    losses.push("思考 / reasoning 默认不导出（可在 ⋯ 菜单勾选「包含思考」后重试）");
  }
  if (stats.images > 0) {
    losses.push("图片 / 附件只保留文件名与路径，内容不随导出迁移");
  }
  losses.push("目标 Agent 不会出现原生历史会话；导出只是一段可继续的上下文");
  return losses;
}

/**
 * 组装「换 Agent 继续」的引导 prompt。
 *
 * - `sourceLabel` 是源 Agent 展示名（如 `Claude Code`），只作说明，不冒充目标会话；
 * - 正文复用阅读器的 `transcriptToMarkdown`（工具写折叠摘要、图片只写文件名，
 *   思考是否导出由 `options.includeThinking` 决定）；
 * - 降级项按实际内容生成，不写死一堆与本次会话无关的警告。
 */
export function buildAgentSwitchPrompt(input: {
  title: string;
  turns: SessionTurn[];
  options: MarkdownExportOptions;
  sourceLabel: string;
}): AgentSwitchBundle {
  const { title, turns, options, sourceLabel } = input;
  const transcript = transcriptToMarkdown(title, turns, options);
  const prompt = [
    `# 接续对话（来自 ${sourceLabel}）`,
    "",
    "以下是我在另一个 AI 助手里的一段对话记录。请从这里继续，不要复述全文。",
    "",
    "约定：",
    "- 记录中的工具调用只是历史，不代表当前环境可用；需要时先确认环境再操作。",
    "- 如需修改文件，请先读取当前内容再修改。",
    "- 记录里的用量 / 费用属于原会话，不要当成当前会话的统计。",
    "",
    "---",
    "",
    transcript,
  ].join("\n");

  const stats = collectAgentSwitchStats(turns);
  stats.chars = prompt.length;
  stats.approxTokens = Math.ceil(prompt.length / 4);

  return {
    prompt,
    stats,
    losses: agentSwitchLosses(stats, options.includeThinking === true),
  };
}
