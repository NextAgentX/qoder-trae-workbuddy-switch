/**
 * 方向 D · 客户端接入 —— 前端纯函数单测。
 *
 * 覆盖：目标元数据齐全且 id 与冻结接口一致；状态 / 测通分类映射到正确词条键；
 * 端点归一化去掉 `/v1`；预检 / 漂移条目统计。命令面（真实读写）不在此单测内，
 * 由 core 侧 Rust 单测与接入面板集成验收覆盖。
 */
import { describe, expect, it } from "vitest";

import {
  WIRING_TARGETS,
  driftEntryCount,
  isValidBindingClient,
  isValidModelPlan,
  modelPlanLabelKey,
  parseModelList,
  planHasChanges,
  probeClassLabelKey,
  rootUrlOf,
  wiringStatusLabelKey,
  wiringTargetMeta,
} from "@/lib/agent-wiring";

describe("接入目标元数据", () => {
  it("首批 4 个目标 id 与冻结接口一致", () => {
    expect(WIRING_TARGETS.map((target) => target.id)).toEqual([
      "claude-code",
      "codex",
      "opencode",
      "dsh",
    ]);
  });

  it("按 id 取元数据；未知 id 返回 null", () => {
    expect(wiringTargetMeta("codex")?.name).toBe("Codex");
    expect(wiringTargetMeta("does-not-exist")).toBeNull();
  });
});

describe("状态 / 测通分类映射", () => {
  it("四种接入状态各自映射到词条键", () => {
    expect(wiringStatusLabelKey("wired")).toBe("shared.wiring.status.wired");
    expect(wiringStatusLabelKey("drifted")).toBe("shared.wiring.status.drifted");
    expect(wiringStatusLabelKey("not-wired")).toBe("shared.wiring.status.notWired");
    expect(wiringStatusLabelKey("parse-failed")).toBe("shared.wiring.status.parseFailed");
  });

  it("测通四类错误 + 成功各自映射到词条键", () => {
    expect(probeClassLabelKey("ok")).toBe("shared.wiring.test.ok");
    expect(probeClassLabelKey("auth_failed")).toBe("shared.wiring.test.authFailed");
    expect(probeClassLabelKey("quota_exceeded")).toBe("shared.wiring.test.quotaExceeded");
    expect(probeClassLabelKey("model_not_found")).toBe("shared.wiring.test.modelNotFound");
    expect(probeClassLabelKey("unreachable")).toBe("shared.wiring.test.unreachable");
  });
});

describe("端点归一化", () => {
  it("去掉末尾 /v1 与多余斜杠", () => {
    expect(rootUrlOf("http://127.0.0.1:57892/v1")).toBe("http://127.0.0.1:57892");
    expect(rootUrlOf("http://example.com/v1/")).toBe("http://example.com");
  });

  it("没有 /v1 时保持原样", () => {
    expect(rootUrlOf("http://example.com")).toBe("http://example.com");
  });
});

describe("预检 / 漂移条目统计", () => {
  it("全 same 时判定无改动", () => {
    expect(
      planHasChanges([{ key: "a", current: "x", desired: "x", state: "same" }]),
    ).toBe(false);
  });

  it("任一 changed/added/removed 即有改动", () => {
    expect(
      planHasChanges([
        { key: "a", current: "x", desired: "x", state: "same" },
        { key: "b", current: null, desired: "y", state: "added" },
      ]),
    ).toBe(true);
  });

  it("漂移条目只统计非 same", () => {
    expect(
      driftEntryCount([
        { key: "a", current: "x", desired: "x", state: "same" },
        { key: "b", current: "old", desired: "new", state: "changed" },
        { key: "c", current: "old", desired: null, state: "removed" },
      ]),
    ).toBe(2);
  });
});

describe("D3 Key 绑定口径", () => {
  it("模型清单解析：分隔符兼容、trim、去空、去重保序", () => {
    expect(parseModelList("wb-model-a, wb-model-b；wb-model-a\n wb-model-c")).toEqual([
      "wb-model-a",
      "wb-model-b",
      "wb-model-c",
    ]);
    expect(parseModelList("   ")).toEqual([]);
  });

  it("方案校验：空合法，仅 primary/backup/default 在册", () => {
    expect(isValidModelPlan(null)).toBe(true);
    expect(isValidModelPlan("")).toBe(true);
    expect(isValidModelPlan("primary")).toBe(true);
    expect(isValidModelPlan("backup")).toBe(true);
    expect(isValidModelPlan("default")).toBe(true);
    expect(isValidModelPlan("hot")).toBe(false);
  });

  it("客户端校验：空合法，仅首批目标 id 在册", () => {
    expect(isValidBindingClient(null)).toBe(true);
    expect(isValidBindingClient("")).toBe(true);
    expect(isValidBindingClient("codex")).toBe(true);
    expect(isValidBindingClient("does-not-exist")).toBe(false);
  });

  it("方案映射词条键；空方案返回 null", () => {
    expect(modelPlanLabelKey("primary")).toBe("shared.wiring.key.plan.primary");
    expect(modelPlanLabelKey("backup")).toBe("shared.wiring.key.plan.backup");
    expect(modelPlanLabelKey("default")).toBe("shared.wiring.key.plan.default");
    expect(modelPlanLabelKey(null)).toBeNull();
    expect(modelPlanLabelKey("")).toBeNull();
  });
});
