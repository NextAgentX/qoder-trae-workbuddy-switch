/**
 * v14 W9 接入的 10 个客户端 Agent 作用域（`kimi-cn` 等）纯函数单测。
 *
 * 覆盖：类型白名单解析（fail-closed）、元数据映射（agentId / label / slug）、
 * scopeParts 往返一致；并确认 core / 外部平台作用域不被误判为客户端 Agent。
 */
import { describe, expect, it } from "vitest";

import { WIRING_TARGETS } from "@/lib/agent-wiring";
import {
  CLIENT_AGENT_SCOPES,
  CLIENT_AGENT_SCOPE_META,
  CORE_SCOPES,
  EXTERNAL_SCOPES,
  SCOPES,
  isClientAgentScope,
  parseScope,
  scopeAgentMeta,
  scopeParts,
  type Scope,
} from "@/lib/scope";

/** 客户端作用域 → 接入目标 id（与 agent-wiring.ts WIRING_TARGETS 对齐）。 */
const EXPECTED_META: Record<string, { agentId: string; label: string }> = {
  "kimi-cn": { agentId: "kimi", label: "Kimi Code" },
  "zcode-cn": { agentId: "zcode", label: "ZCode" },
  "codebuddy-cn": { agentId: "codebuddy", label: "CodeBuddy" },
  "gemini-cn": { agentId: "gemini", label: "Gemini CLI" },
  "copilot-cn": { agentId: "copilot", label: "GitHub Copilot" },
  "pi-cn": { agentId: "pi", label: "Pi" },
  "grokbuild-cn": { agentId: "grokbuild", label: "Grok Build" },
  "mcode-cn": { agentId: "mcode", label: "MiniMax Code" },
  "agy-cn": { agentId: "agy", label: "Antigravity" },
  "omp-cn": { agentId: "omp", label: "Oh My Pi" },
};

describe("客户端 Agent 作用域白名单", () => {
  it("恰好 10 条，且与 WIRING_TARGETS 后 10 个目标 id 对齐", () => {
    expect(CLIENT_AGENT_SCOPES).toHaveLength(10);
    const wiringIds = WIRING_TARGETS.map((meta) => meta.id);
    for (const scope of CLIENT_AGENT_SCOPES) {
      expect(wiringIds).toContain(CLIENT_AGENT_SCOPE_META[scope].agentId);
    }
  });

  it("与 core / 外部平台作用域互不重叠", () => {
    const coreSet = new Set(SCOPES);
    for (const scope of CLIENT_AGENT_SCOPES) {
      expect(coreSet.has(scope)).toBe(false);
    }
    expect(CORE_SCOPES).toHaveLength(6);
    expect(EXTERNAL_SCOPES).toHaveLength(3);
    expect(SCOPES).toHaveLength(9);
  });

  it("parseScope 接受全部 10 条合法作用域；拼错 / 空串 / 大小写折叠一律拒绝", () => {
    for (const scope of CLIENT_AGENT_SCOPES) {
      expect(parseScope(scope)).toBe(scope);
    }
    for (const bad of ["", null, undefined, "kimi", "kimi-global", "kimi-cn ", "KIMI-CN", "foo-cn"]) {
      expect(parseScope(bad)).toBeNull();
    }
  });

  it("isClientAgentScope 类型守卫只命中 10 条客户端作用域", () => {
    for (const scope of CLIENT_AGENT_SCOPES) {
      expect(isClientAgentScope(scope)).toBe(true);
    }
    for (const scope of SCOPES) {
      expect(isClientAgentScope(scope)).toBe(false);
    }
  });
});

describe("客户端 Agent 作用域元数据映射", () => {
  it("agentId / label / slug 与接线目标元数据一致", () => {
    for (const [scope, expected] of Object.entries(EXPECTED_META)) {
      const meta = scopeAgentMeta(scope as Scope);
      expect(meta).not.toBeNull();
      expect(meta?.agentId).toBe(expected.agentId);
      expect(meta?.label).toBe(expected.label);
      expect(meta?.slug).toBe(expected.agentId);
    }
  });

  it("core / 外部平台作用域的元数据返回 null", () => {
    for (const scope of SCOPES) {
      expect(scopeAgentMeta(scope)).toBeNull();
    }
  });

  it("scopeParts 往返一致：短标识 + -cn 拼回自身，区域恒为 cn", () => {
    for (const scope of CLIENT_AGENT_SCOPES) {
      const parts = scopeParts(scope);
      expect(parts.region).toBe("cn");
      expect(parts.product).toBe(EXPECTED_META[scope].agentId);
      expect(`${parts.product}-${parts.region}`).toBe(scope);
    }
  });
});
