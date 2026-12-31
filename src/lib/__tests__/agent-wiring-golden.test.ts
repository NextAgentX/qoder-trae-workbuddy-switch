/**
 * P4 A1：ClientSpec 前后端黄金对拍。
 *
 * 后端黄金 `crates/buddy-switch-core/tests/golden/agent_targets.json` 由 Rust 测试
 * `client_spec_golden_is_stable` 生成（`UPDATE_GOLDEN=1` 重生成）；本测试把前端静态镜像
 * `WIRING_TARGETS` 与它逐条比对。任一侧新增 / 改名目标、改写入语义或改能力都会在这里变红，
 * 从而把「前后端能力漂移」挡在 CI。
 */
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

import { WIRING_TARGETS } from "@/lib/agent-wiring";

interface GoldenEntry {
  id: string;
  clientId: string;
  additive: boolean;
  name: string;
  format: string;
  managedBlock: string;
  pathRel: string[];
  caps: { sessions: boolean; mcp: boolean };
}

const golden = JSON.parse(
  readFileSync(
    path.resolve(process.cwd(), "crates/buddy-switch-core/tests/golden/agent_targets.json"),
    "utf8",
  ),
) as GoldenEntry[];

/** 只取参与对拍的字段（后端还有 processImage / extraFiles 等运行期字段）。 */
function comparable(entry: GoldenEntry) {
  return {
    id: entry.id,
    clientId: entry.clientId,
    additive: entry.additive,
    name: entry.name,
    format: entry.format,
    managedBlock: entry.managedBlock,
    pathRel: entry.pathRel,
    caps: entry.caps,
  };
}

describe("WIRING_TARGETS ↔ ClientSpec 黄金对拍", () => {
  it("目标数量与顺序逐条一致", () => {
    expect(WIRING_TARGETS.map((target) => target.id)).toEqual(golden.map((entry) => entry.id));
  });

  it("展示 / 路径 / 写入语义 / 能力与后端一致", () => {
    expect(
      WIRING_TARGETS.map((target) =>
        comparable({
          id: target.id,
          clientId: target.clientId,
          additive: target.additive,
          name: target.name,
          format: target.format,
          managedBlock: target.managedBlock,
          pathRel: target.pathRel,
          caps: target.caps,
        }),
      ),
    ).toEqual(golden.map(comparable));
  });

  it("clientId 唯一（跨子系统键不得复用）", () => {
    const ids = WIRING_TARGETS.map((target) => target.clientId);
    expect(new Set(ids).size).toBe(ids.length);
  });
});
