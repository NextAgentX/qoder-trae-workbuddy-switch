import { describe, expect, it } from "vitest";

import {
  buildSessionMarkdown,
  buildSessionsMarkdown,
  formatMarkdownTime,
  markdownFileName,
} from "../markdown";

describe("agent-sessions markdown 导出", () => {
  it("包含标题与全部可用元数据字段（会话 ID / 作用域 / 客户端 / 项目 / 账号 / 时间 / 模型）", () => {
    const md = buildSessionMarkdown(
      {
        title: "重构 Tauri 命令面",
        sessionId: "a7f3c2d1",
        scope: "wb-cn",
        client: "Claude Code",
        project: "workbuddy-switch",
        account: "jackey@example.com",
        updatedAt: new Date("2026-12-20T10:05:00+08:00").getTime(),
        model: "claude-sonnet-4-5",
      },
      new Date("2026-12-20T11:00:00+08:00").getTime(),
    );
    expect(md).toContain("# 重构 Tauri 命令面");
    expect(md).toContain("会话 ID");
    expect(md).toContain("a7f3c2d1");
    expect(md).toContain("作用域");
    expect(md).toContain("wb-cn");
    expect(md).toContain("客户端");
    expect(md).toContain("Claude Code");
    expect(md).toContain("项目");
    expect(md).toContain("workbuddy-switch");
    expect(md).toContain("绑定账号");
    expect(md).toContain("jackey@example.com");
    expect(md).toContain("更新时间");
    expect(md).toMatch(/2026-12-20 10:05/);
    expect(md).toContain("模型");
    expect(md).toContain("claude-sonnet-4-5");
    // 生成脚注
    expect(md).toContain("Buddy Switch 前端生成");
  });

  it("消息正文含角色 / 时间 / 模型 / 工具调用与工具结果摘要", () => {
    const md = buildSessionMarkdown({
      title: "工具摘要会话",
      messages: [
        {
          role: "user",
          ts: new Date("2026-12-20T09:00:00+08:00").getTime(),
          text: "帮我读一下 package.json",
        },
        {
          role: "assistant",
          ts: new Date("2026-12-20T09:01:00+08:00").getTime(),
          model: "claude-sonnet-4-5",
          blocks: [
            { kind: "text", text: "我来读取。" },
            {
              kind: "tool_call",
              toolName: "read_file",
              title: "读取 package.json",
              inputText: '{"path":"package.json"}',
            },
            { kind: "tool_result", text: '{"name":"workbuddy-switch","version":"1.0.0"}' },
          ],
        },
      ],
    });
    expect(md).toContain("## 会话消息");
    expect(md).toContain("### 用户 · 2026-12-20 09:00");
    expect(md).toContain("帮我读一下 package.json");
    expect(md).toContain("### 助手 · 2026-12-20 09:01");
    expect(md).toContain("模型：claude-sonnet-4-5");
    expect(md).toContain("read_file");
    expect(md).toContain("读取 package.json");
    expect(md).toContain("工具结果");
    expect(md).toContain("workbuddy-switch");
  });

  it("工具结果错误态带（错误）标记，思考块以引用形式输出", () => {
    const md = buildSessionMarkdown({
      title: "异常会话",
      messages: [
        {
          role: "assistant",
          blocks: [
            { kind: "thinking", text: "先检查路径是否存在" },
            { kind: "tool_result", text: "permission denied", isError: true },
          ],
        },
      ],
    });
    expect(md).toContain("💭 思考");
    expect(md).toContain("工具结果（错误）");
    expect(md).toContain("permission denied");
  });

  it("markdownFileName 去除非法文件名字符并补 .md 后缀", () => {
    expect(markdownFileName('重构/命令:面*?"<>|')).toBe("重构_命令_面_.md");
    expect(markdownFileName("正常标题", "sid-1")).toBe("正常标题.md");
    expect(markdownFileName(undefined, "sid-2")).toBe("sid-2.md");
    expect(markdownFileName("   ")).toBe("session.md");
  });

  it("buildSessionsMarkdown 合并多个会话并保留各自标题", () => {
    const md = buildSessionsMarkdown([
      { title: "会话 A", sessionId: "a" },
      { title: "会话 B", sessionId: "b" },
    ]);
    expect(md).toContain("# 会话 A");
    expect(md).toContain("# 会话 B");
    expect(md).toContain("会话 ID");
  });

  it("空输入不抛错并使用默认标题；字符串时间原样透传", () => {
    const md = buildSessionMarkdown({});
    expect(md).toContain("# 未命名会话");
    expect(formatMarkdownTime("昨天 22:41")).toBe("昨天 22:41");
    expect(formatMarkdownTime(undefined)).toBe("");
    expect(formatMarkdownTime(Number.NaN)).toBe("");
  });
});
