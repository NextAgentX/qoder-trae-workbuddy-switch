/**
 * WS-26 / X2 终端一键续会话 —— `session-resume` 纯函数单测。
 *
 * 覆盖：
 * 1. 会话 id → 命令文本（Claude Code / Codex，含别名归一）；
 * 2. 客户端判定：规范 id / 别名命中，未知 / 缺失 / 非字符串 → null（不瞎猜）；
 * 3. 会话 id 缺失 / 空白 → 不生成命令；
 * 4. `resolveSessionResume` 一步解析；
 * 5. `sessionResumeClientOf` 只提取显式客户端字段，忽略 region/variant/accountUid/platform。
 */
import { describe, expect, it } from "vitest";

import {
  buildResumeCommand,
  normalizeResumeClient,
  normalizeSessionId,
  resolveSessionResume,
  sessionResumeClientOf,
} from "@/lib/session-resume";

describe("normalizeResumeClient", () => {
  it.each([
    ["claude-code", "claude-code"],
    ["claude", "claude-code"],
    ["claude_code", "claude-code"],
    ["Claude-Code", "claude-code"],
    ["Claude Code", "claude-code"],
    ["codex", "codex"],
    ["openai-codex", "codex"],
    ["openai_codex", "codex"],
  ])("显式标识 %j 归一为 %s", (raw, expected) => {
    expect(normalizeResumeClient(raw)).toBe(expected);
  });

  it.each([
    // 会话工作台现有的客户端枚举（不同客户端，不得猜成 Claude/Codex）。
    ["workbuddy"],
    ["codebuddyIde"],
    ["vscodeExt"],
    // 产品平台 / 区域 / 变体字段值。
    ["trae"],
    ["qoder"],
    ["cn"],
    ["ai"],
    // 缺失 / 脏值。
    [""],
    ["   "],
    [null],
    [undefined],
    [123],
    [{}],
  ])("未知 / 缺失客户端 %j → null（fail-closed）", (raw) => {
    expect(normalizeResumeClient(raw)).toBeNull();
  });
});

describe("normalizeSessionId", () => {
  it("非空字符串 trim 后原样返回", () => {
    expect(normalizeSessionId(" sess-1 ")).toBe("sess-1");
  });

  it.each([[""], ["   "], [null], [undefined], [123], [{}]])("缺失 / 空白 / 非字符串 id %j → null", (id) => {
    expect(normalizeSessionId(id)).toBeNull();
  });
});

describe("buildResumeCommand", () => {
  it("Claude Code → `claude --resume <id>`", () => {
    expect(buildResumeCommand("sess-claude-1", "claude-code")).toBe("claude --resume sess-claude-1");
  });

  it("Codex → `codex resume <id>`", () => {
    expect(buildResumeCommand("sess-codex-2", "codex")).toBe("codex resume sess-codex-2");
  });

  it("接受别名客户端（claude / openai-codex）", () => {
    expect(buildResumeCommand("id-a", "claude")).toBe("claude --resume id-a");
    expect(buildResumeCommand("id-b", "openai-codex")).toBe("codex resume id-b");
  });

  it.each([
    // 客户端未知 / 缺失 ⇒ 不生成。
    ["id-1", "workbuddy"],
    ["id-2", "vscodeExt"],
    ["id-3", "codebuddyIde"],
    ["id-4", ""],
    ["id-5", null],
    ["id-6", undefined],
    // 会话 id 缺失 / 空白 ⇒ 不生成。
    ["", "claude-code"],
    ["   ", "claude-code"],
    [null, "codex"],
    [undefined, "codex"],
    [123, "codex"],
  ])("id=%j client=%j → null（不生成命令文本）", (id, client) => {
    expect(buildResumeCommand(id, client)).toBeNull();
  });
});

describe("resolveSessionResume", () => {
  it("命中时返回 { client, command }", () => {
    expect(resolveSessionResume({ sessionId: "s1", client: "codex" })).toEqual({
      client: "codex",
      command: "codex resume s1",
    });
    expect(resolveSessionResume({ sessionId: "s2", client: "claude-code" })).toEqual({
      client: "claude-code",
      command: "claude --resume s2",
    });
  });

  it("入参为 null / undefined / 非对象 → null", () => {
    expect(resolveSessionResume(null)).toBeNull();
    expect(resolveSessionResume(undefined)).toBeNull();
    expect(resolveSessionResume("x")).toBeNull();
  });

  it("缺 client 或 sessionId → null", () => {
    expect(resolveSessionResume({ sessionId: "s1" })).toBeNull();
    expect(resolveSessionResume({ client: "codex" })).toBeNull();
    expect(resolveSessionResume({ sessionId: "s1", client: "workbuddy" })).toBeNull();
  });
});

describe("sessionResumeClientOf", () => {
  it("按 client → clientId → appKind 顺序提取显式客户端字段", () => {
    expect(sessionResumeClientOf({ client: "claude-code" })).toBe("claude-code");
    expect(sessionResumeClientOf({ clientId: "codex" })).toBe("codex");
    expect(sessionResumeClientOf({ appKind: "claude" })).toBe("claude");
    // 多个字段同时存在时取第一个（client 优先）。
    expect(sessionResumeClientOf({ client: "codex", clientId: "claude-code" })).toBe("codex");
  });

  it("忽略 region / variant / accountUid / platform 等非终端标识字段", () => {
    expect(
      sessionResumeClientOf({
        region: "cn",
        variant: "ai",
        accountUid: "uid-1",
        platform: "workbuddy",
        sessionId: "s1",
      }),
    ).toBeUndefined();
  });

  it("非对象 / null / undefined / 空字符串字段 → undefined", () => {
    expect(sessionResumeClientOf(null)).toBeUndefined();
    expect(sessionResumeClientOf(undefined)).toBeUndefined();
    expect(sessionResumeClientOf("row")).toBeUndefined();
    expect(sessionResumeClientOf({ client: "   " })).toBeUndefined();
    expect(sessionResumeClientOf({ client: 123 })).toBeUndefined();
  });
});
