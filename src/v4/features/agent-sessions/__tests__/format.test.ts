import { describe, expect, it } from "vitest";

import { agentSessionProviderLabel } from "../../shared/agent-registry";
import {
  basenameOfPath,
  buildResumeCommand,
  deleteConfirmationCopy,
  deleteRestrictionReason,
  formatBytes,
  formatDateTime,
  formatRelativeTime,
  formatTokenCount,
  isDeleteRestricted,
  isResumeable,
  providerLabel,
  resumeCommandFor,
} from "../format";

describe("agent-sessions format", () => {
  it("providerLabel 优先后端 label，其次内置表，最后回退 id", () => {
    expect(providerLabel("claude")).toBe("Claude Code");
    expect(providerLabel("codex")).toBe("Codex");
    expect(providerLabel("claude", [{ providerId: "claude", label: "Claude 定制" }])).toBe(
      "Claude 定制",
    );
    expect(providerLabel("unknown-provider")).toBe("unknown-provider");
    // 后端空 label 不覆盖内置名
    expect(providerLabel("codex", [{ providerId: "codex", label: "  " }])).toBe("Codex");
  });

  it("第四轮：gemini / antigravity 经 registry 显示专属标签；后端 label 优先；claude/codex 不变", () => {
    expect(providerLabel("gemini")).toBe("Gemini CLI");
    expect(providerLabel("antigravity")).toBe("Antigravity");
    // 后端登记 label 优先于 registry 覆盖
    expect(providerLabel("gemini", [{ providerId: "gemini", label: "Gemini 定制" }])).toBe(
      "Gemini 定制",
    );
    // 既有外观不回退
    expect(providerLabel("claude")).toBe("Claude Code");
    expect(providerLabel("codex")).toBe("Codex");
    // registry 单一来源
    expect(agentSessionProviderLabel("gemini")).toBe("Gemini CLI");
    expect(agentSessionProviderLabel("antigravity")).toBe("Antigravity");
    expect(agentSessionProviderLabel("unknown-provider")).toBeNull();
    expect(agentSessionProviderLabel(null)).toBeNull();
    // 第五轮契约 §5：codebuddy / opencode 专属标签；cursor / qoder / trae 保持通用原始标签
    expect(providerLabel("codebuddy")).toBe("CodeBuddy");
    expect(providerLabel("opencode")).toBe("OpenCode");
    expect(agentSessionProviderLabel("codebuddy")).toBe("CodeBuddy");
    expect(agentSessionProviderLabel("opencode")).toBe("OpenCode");
    expect(providerLabel("cursor")).toBe("cursor");
    expect(providerLabel("qoder")).toBe("qoder");
    expect(providerLabel("trae")).toBe("trae");
  });

  it("W6：新增 provider 内置标签；mcode 续跑命令；受限删除口径", () => {
    expect(providerLabel("kimi")).toBe("Kimi Code");
    expect(providerLabel("zcode")).toBe("ZCode");
    expect(providerLabel("copilot")).toBe("Copilot CLI");
    expect(providerLabel("pi")).toBe("Pi");
    expect(providerLabel("omp")).toBe("Oh My Pi");
    expect(providerLabel("grokbuild")).toBe("Grok Build");
    expect(providerLabel("mcode")).toBe("MCode");
    expect(providerLabel("agy")).toBe("Antigravity CLI");
    expect(providerLabel("dsh")).toBe("DeepSeek Harness");

    expect(buildResumeCommand({ providerId: "mcode", sessionId: "m-9" })).toBe(
      "mcode --session m-9",
    );

    // 受限删除：客户端自管 / 共享库 provider 会话页不提供删除
    for (const id of ["codebuddy", "copilot", "zcode", "mcode", "agy", "dsh", "opencode"]) {
      expect(isDeleteRestricted(id)).toBe(true);
      expect(deleteRestrictionReason(id)).toBeTruthy();
    }
    for (const id of ["claude", "codex", "kimi", "grokbuild", "pi", "omp", "gemini"]) {
      expect(isDeleteRestricted(id)).toBe(false);
      expect(deleteRestrictionReason(id)).toBeNull();
    }
  });

  it("formatDateTime 输出 YYYY-MM-DD HH:mm，非法值为空串", () => {
    expect(formatDateTime(new Date("2026-03-06T10:05:00Z").getTime())).toMatch(
      /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}$/,
    );
    expect(formatDateTime(undefined)).toBe("");
    expect(formatDateTime(null)).toBe("");
    expect(formatDateTime(Number.NaN)).toBe("");
  });

  it("formatRelativeTime 按固定 now 计算相对时间", () => {
    const now = new Date("2026-03-06T12:00:00Z").getTime();
    expect(formatRelativeTime(now - 30_000, now)).toBe("刚刚");
    expect(formatRelativeTime(now - 5 * 60_000, now)).toBe("5 分钟前");
    expect(formatRelativeTime(now - 3 * 3_600_000, now)).toBe("3 小时前");
    expect(formatRelativeTime(now - 2 * 86_400_000, now)).toBe("2 天前");
    // 超过 30 天回退绝对时间
    expect(formatRelativeTime(now - 40 * 86_400_000, now)).toMatch(/^\d{4}-\d{2}-\d{2} /);
    // 缺失值为空串
    expect(formatRelativeTime(undefined, now)).toBe("");
  });

  it("buildResumeCommand 按 provider 生成续跑命令，未知 provider 返回空串", () => {
    expect(buildResumeCommand({ providerId: "claude", sessionId: "s-1" })).toBe(
      "claude --resume s-1",
    );
    expect(buildResumeCommand({ providerId: "codex", sessionId: "c-2" })).toBe(
      "codex resume c-2",
    );
    expect(buildResumeCommand({ providerId: "opencode", sessionId: "x" })).toBe("");
  });

  it("resumeCommandFor / isResumeable：后端命令优先，无契约 provider 返回 null", () => {
    // 后端 resumeCommand 优先
    expect(
      resumeCommandFor({
        providerId: "kimi",
        sessionId: "k-1",
        sourcePath: "/x/wire.jsonl",
        resumeCommand: "kimi --session k-1",
      }),
    ).toBe("kimi --session k-1");
    expect(isResumeable({ providerId: "kimi", sessionId: "k-1", sourcePath: "", resumeCommand: "kimi --session k-1" })).toBe(true);

    // 兜底：claude / codex / mcode
    expect(
      resumeCommandFor({ providerId: "claude", sessionId: "s-1", sourcePath: "", resumeCommand: undefined }),
    ).toBe("claude --resume s-1");
    expect(
      resumeCommandFor({ providerId: "codex", sessionId: "c-2", sourcePath: "", resumeCommand: "" }),
    ).toBe("codex resume c-2");

    // 无稳定 CLI 契约：null，不可续跑
    for (const id of ["zcode", "dsh", "agy", "opencode", "kimi", "grokbuild"]) {
      const session = { providerId: id, sessionId: "x-1", sourcePath: "", resumeCommand: undefined };
      expect(resumeCommandFor(session)).toBeNull();
      expect(isResumeable(session)).toBe(false);
    }
  });

  it("basenameOfPath 兼容 Windows 反斜杠、Unix 斜杠与尾部斜杠", () => {
    expect(basenameOfPath("C:\\Users\\jackey\\.claude\\projects\\demo\\sess.jsonl")).toBe(
      "sess.jsonl",
    );
    expect(basenameOfPath("/home/jackey/.codex/sessions/2026/03/06/rollout.jsonl")).toBe(
      "rollout.jsonl",
    );
    expect(basenameOfPath("/proj/demo/")).toBe("demo");
    expect(basenameOfPath("")).toBe("");
    expect(basenameOfPath(undefined)).toBe("");
  });

  it("formatBytes 把后端 sizeBytes 转成人类可读大小，缺失/非法返回空串", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(12_480)).toBe("12.2 KB");
    expect(formatBytes(204_931)).toBe("200.1 KB");
    expect(formatBytes(1_042_773)).toBe("1018.3 KB");
    expect(formatBytes(1_073_741_824)).toBe("1.0 GB");
    expect(formatBytes(undefined)).toBe("");
    expect(formatBytes(null)).toBe("");
    expect(formatBytes(-1)).toBe("");
    expect(formatBytes(Number.NaN)).toBe("");
  });

  it("formatTokenCount：小数值原样、K/M 一位小数、缺失/非法返回 —（不造 0）", () => {
    expect(formatTokenCount(0)).toBe("0");
    expect(formatTokenCount(999)).toBe("999");
    expect(formatTokenCount(1_500)).toBe("1.5K");
    expect(formatTokenCount(2_000_000)).toBe("2.0M");
    expect(formatTokenCount(undefined)).toBe("—");
    expect(formatTokenCount(null)).toBe("—");
    expect(formatTokenCount(-1)).toBe("—");
    expect(formatTokenCount(Number.NaN)).toBe("—");
  });

  it("deleteConfirmationCopy：claude 说明同名附属目录，codex 说明客户端残留，默认通用", () => {
    const claude = deleteConfirmationCopy(
      "claude",
      "C:\\Users\\demo\\.claude\\projects\\D--x\\sess-1.jsonl",
    );
    expect(claude.title).toContain("附属目录");
    expect(claude.fileNote).toContain("sess-1.jsonl");
    expect(claude.sidecarNote).toContain("tool-results");
    expect(claude.permanentNote).toContain("无法撤销");

    const codex = deleteConfirmationCopy("codex", "/home/demo/.codex/sessions/rollout.jsonl");
    expect(codex.title).toContain("Codex");
    expect(codex.sidecarNote).toBeNull();
    expect(codex.permanentNote).toContain("任务列表");

    const kimi = deleteConfirmationCopy("kimi", "/x/wire.jsonl");
    expect(kimi.sidecarNote).toContain("会话目录");

    const generic = deleteConfirmationCopy("pi", "/x/session.jsonl");
    expect(generic.sidecarNote).toBeNull();
    expect(generic.title).toContain("永久删除");

    // 缺路径时不崩，文件名回退通用文案
    const noPath = deleteConfirmationCopy("claude", null);
    expect(noPath.fileNote).toContain("该会话文件");
  });
});
