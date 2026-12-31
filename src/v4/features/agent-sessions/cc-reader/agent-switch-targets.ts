// Wave C · C3 S2/S3：「换 Agent 继续」的目标 Agent 注册表（与 Rust core 黄金对拍）。
//
// 设计依据：`docs/specs/AGENT-SWITCH-DESIGN-2026-12.md` §3。
// - 只收录有公开、稳定 CLI 新会话入口的 Agent；实际执行的完整命令（含环境变量前缀）
//   一律由 core `open_target_command` 现算，前端只做展示，不拼接、不执行。
// - `importable` 逐 Agent 核对「是否有公开导入为新会话接口」：当前全部为 false，
//   因此 UI 不提供导入控件（绝不写目标 Agent 私有会话目录）。
// - 黄金对拍：`crates/buddy-switch-core/tests/golden/session-open-targets.json`
//   ↔ 本文件，由 `agent-switch-targets.test.ts` 校验；新增/删除目标必须两边同步。

export interface AgentSwitchTarget {
  providerId: string;
  label: string;
  /** 展示用公开启动命令名（不是完整命令串）。 */
  command: string;
  /** S3：是否已核对存在公开「导入为新会话」接口（当前全为 false）。 */
  importable: boolean;
}

/** S3：逐 Agent 核对后公开允许「导入为新会话」的目标（当前为空）。 */
export const IMPORTABLE_SWITCH_TARGETS: readonly string[] = [];

export const AGENT_SWITCH_TARGETS: readonly AgentSwitchTarget[] = [
  { providerId: "claude", label: "Claude Code", command: "claude", importable: false },
  { providerId: "codex", label: "Codex", command: "codex", importable: false },
  { providerId: "gemini", label: "Gemini CLI", command: "gemini", importable: false },
  { providerId: "opencode", label: "OpenCode", command: "opencode", importable: false },
  { providerId: "kimi", label: "Kimi CLI", command: "kimi", importable: false },
  { providerId: "codebuddy", label: "CodeBuddy", command: "codebuddy", importable: false },
  { providerId: "copilot", label: "Copilot CLI", command: "copilot", importable: false },
  { providerId: "pi", label: "Pi", command: "pi", importable: false },
  { providerId: "omp", label: "OMP", command: "omp", importable: false },
  { providerId: "grokbuild", label: "Grok Build", command: "grok", importable: false },
  { providerId: "mcode", label: "MCode", command: "mcode", importable: false },
];

/**
 * 可供「在新会话中打开」的目标（排除源 Agent 本身）。
 * 不可程序化启动 / 无公开 CLI 的 Agent（agy / zcode / dsh 等）不在注册表内，自然不显示。
 */
export function launchableSwitchTargets(sourceProviderId?: string | null): AgentSwitchTarget[] {
  return AGENT_SWITCH_TARGETS.filter(
    (target) => target.providerId !== (sourceProviderId ?? "").trim(),
  );
}
