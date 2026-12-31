import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

import {
  AGENT_SWITCH_TARGETS,
  IMPORTABLE_SWITCH_TARGETS,
  launchableSwitchTargets,
} from "@/v4/features/agent-sessions/cc-reader/agent-switch-targets";

describe("C3 S2/S3 换 Agent 目标注册表", () => {
  it("与 Rust core 黄金文件逐项一致（providerId / command / importable）", () => {
    const goldenPath = resolve(
      process.cwd(),
      "crates/buddy-switch-core/tests/golden/session-open-targets.json",
    );
    const golden = JSON.parse(readFileSync(goldenPath, "utf-8")) as Array<{
      providerId: string;
      command: string;
      importable: boolean;
    }>;
    expect(
      AGENT_SWITCH_TARGETS.map(({ providerId, command, importable }) => ({
        providerId,
        command,
        importable,
      })),
    ).toEqual(golden);
  });

  it("逐 Agent 核对无公开导入接口：importable 全 false 且不提供假导入控件", () => {
    expect(IMPORTABLE_SWITCH_TARGETS).toEqual([]);
    expect(AGENT_SWITCH_TARGETS.every((target) => target.importable === false)).toBe(true);
    expect(
      AGENT_SWITCH_TARGETS.every((target) =>
        target.importable === IMPORTABLE_SWITCH_TARGETS.includes(target.providerId),
      ),
    ).toBe(true);
  });

  it("不可程序化启动 / 无公开 CLI 的 Agent 不在可打开目标里", () => {
    const ids = AGENT_SWITCH_TARGETS.map((target) => target.providerId);
    for (const blocked of ["agy", "zcode", "dsh", "workbuddy"]) {
      expect(ids).not.toContain(blocked);
    }
    // 排除源 Agent 本身
    expect(launchableSwitchTargets("claude").map((target) => target.providerId)).not.toContain(
      "claude",
    );
    expect(launchableSwitchTargets("claude").length).toBe(AGENT_SWITCH_TARGETS.length - 1);
    expect(launchableSwitchTargets(null).length).toBe(AGENT_SWITCH_TARGETS.length);
  });
});
