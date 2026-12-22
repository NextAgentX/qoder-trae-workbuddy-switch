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
  buildWiringModels,
  driftEntryCount,
  isValidBindingClient,
  isValidModelPlan,
  modelPlanLabelKey,
  normalizeReasoningEfforts,
  parseModelList,
  planHasChanges,
  probeClassLabelKey,
  rootUrlOf,
  wiringCleanupEntryVisible,
  wiringStatusLabelKey,
  wiringTargetMeta,
} from "@/lib/agent-wiring";

describe("接入目标元数据", () => {
  it("14 个目标 id 与冻结接口一致", () => {
    expect(WIRING_TARGETS.map((target) => target.id)).toEqual([
      "claude-code",
      "codex",
      "opencode",
      "dsh",
      "kimi",
      "zcode",
      "codebuddy",
      "gemini",
      "copilot",
      "pi",
      "grokbuild",
      "mcode",
      "agy",
      "omp",
    ]);
  });

  it("按 id 取元数据；未知 id 返回 null", () => {
    expect(wiringTargetMeta("codex")?.name).toBe("Codex");
    expect(wiringTargetMeta("does-not-exist")).toBeNull();
  });

  it("dsh 三件联动已落地：元数据不再标记 fail-closed", () => {
    const dsh = wiringTargetMeta("dsh");
    expect(dsh).not.toBeNull();
    expect(dsh?.disabled).toBeUndefined();
    expect(dsh?.disabledReason).toBeUndefined();
  });
});

describe("dsh 清理入口显隐 wiringCleanupEntryVisible（v17.2）", () => {
  it("仅 legacy.detected === true 时可见", () => {
    expect(wiringCleanupEntryVisible({ detected: true })).toBe(true);
    expect(wiringCleanupEntryVisible({ detected: true, coexistence: true })).toBe(true);
  });

  it("detected=false / 缺省 / null / undefined 均隐藏（无旧条目不常驻）", () => {
    expect(wiringCleanupEntryVisible({ detected: false })).toBe(false);
    expect(wiringCleanupEntryVisible({ coexistence: true })).toBe(false);
    expect(wiringCleanupEntryVisible(null)).toBe(false);
    expect(wiringCleanupEntryVisible(undefined)).toBe(false);
    expect(wiringCleanupEntryVisible({})).toBe(false);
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

  it("客户端校验：空合法，仅接入目标 id 在册", () => {
    expect(isValidBindingClient(null)).toBe(true);
    expect(isValidBindingClient("")).toBe(true);
    expect(isValidBindingClient("codex")).toBe(true);
    expect(isValidBindingClient("mcode")).toBe(true);
    expect(isValidBindingClient("omp")).toBe(true);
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

describe("v17 多模型清单透传 buildWiringModels", () => {
  it("裸字符串按 { id, name: id } 透传，trim/去空/去重保序", () => {
    expect(buildWiringModels(["wb-a", " wb-b ", "wb-a", "  "])).toEqual([
      { id: "wb-a", name: "wb-a" },
      { id: "wb-b", name: "wb-b" },
    ]);
  });

  it("null/undefined/空数组返回 []", () => {
    expect(buildWiringModels(null)).toEqual([]);
    expect(buildWiringModels(undefined)).toEqual([]);
    expect(buildWiringModels([])).toEqual([]);
  });

  it("网关目录 snake_case → camelCase，reasoning_efforts 字符串数组归一为对象映射", () => {
    const models = buildWiringModels([
      {
        id: "wb-cn-deepseek-v4-pro",
        name: "DeepSeek V4 Pro",
        context_window: 1_000_000,
        max_tokens: 128_000,
        input: ["text", "image"],
        reasoning_efforts: ["low", "medium", "high"],
      },
    ]);
    expect(models).toEqual([
      {
        id: "wb-cn-deepseek-v4-pro",
        name: "DeepSeek V4 Pro",
        contextWindow: 1_000_000,
        maxTokens: 128_000,
        input: ["text", "image"],
        reasoningEfforts: { low: "low", medium: "medium", high: "high" },
      },
    ]);
  });

  it("supports_images=true 且无显式 input 时映射 text/image", () => {
    expect(buildWiringModels([{ id: "m1", supports_images: true }])[0]?.input).toEqual([
      "text",
      "image",
    ]);
  });

  it("reasoningEfforts=false 与对象原样保留；空数组/非法值不写键", () => {
    const models = buildWiringModels([
      { id: "off", reasoningEfforts: false },
      { id: "obj", reasoningEfforts: { high: "high" } },
      { id: "empty", reasoning_efforts: [] },
      // 运行时可能收到非数组脏数据；TS 侧用双重断言模拟，验证归一器不臆造档位。
      { id: "bad", reasoning_efforts: "high" as unknown as string[] },
    ]);
    expect(models[0]?.reasoningEfforts).toBe(false);
    expect(models[1]?.reasoningEfforts).toEqual({ high: "high" });
    expect(models[2]?.reasoningEfforts).toBeUndefined();
    expect(models[3]?.reasoningEfforts).toBeUndefined();
  });

  it("已归一 camelCase reasoningEfforts 优先于 snake_case", () => {
    const models = buildWiringModels([
      { id: "m1", reasoningEfforts: false, reasoning_efforts: ["high"] },
    ]);
    expect(models[0]?.reasoningEfforts).toBe(false);
  });

  it("去空 id、按 id 去重；非法数值字段丢弃", () => {
    const models = buildWiringModels([
      { id: "  ", context_window: 100 },
      { id: "m1", context_window: -1, max_tokens: Number.NaN },
      { id: "m1", context_window: 200 },
    ]);
    expect(models).toHaveLength(1);
    expect(models[0]?.id).toBe("m1");
    expect(models[0]?.contextWindow).toBeUndefined();
    expect(models[0]?.maxTokens).toBeUndefined();
  });

  it("normalizeReasoningEfforts 边界", () => {
    expect(normalizeReasoningEfforts(undefined)).toBeUndefined();
    expect(normalizeReasoningEfforts(null)).toBeUndefined();
    expect(normalizeReasoningEfforts(false)).toBe(false);
    expect(normalizeReasoningEfforts(["low", ""])).toEqual({ low: "low" });
    expect(normalizeReasoningEfforts({ x: 1 })).toEqual({ x: 1 });
    expect(normalizeReasoningEfforts("high")).toBeUndefined();
  });
});
