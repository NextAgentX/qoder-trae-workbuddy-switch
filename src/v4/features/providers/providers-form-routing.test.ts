// P5+ 供应商表单 routing 策略：表单默认值 / 回填 / 保存载荷折叠的纯逻辑测试。
// 权威校验在 crates/buddy-switch-core/src/modules/providers.rs（cargo test 覆盖）；
// 本文件只覆盖前端表单态与保存载荷，保证抽屉交互不回归。
import { describe, expect, it } from "vitest";

import type { GatewayProvider } from "@/lib/api/providers";
import {
  buildSavePayload,
  emptyForm,
  formFromProvider,
  presetToForm,
  PROVIDER_ROUTING_OPTIONS,
  isValidProviderRoutingName,
} from "./providers-form";

describe("routing 表单默认值与回填", () => {
  it("emptyForm / presetToForm 的 routing 为空串（默认权重轮转）", () => {
    expect(emptyForm().routing).toBe("");
    const preset = presetToForm({
      id: "openai",
      name: "OpenAI",
      baseUrl: "https://api.openai.com/v1",
      apiFormat: "openai-chat",
      defaultModels: ["gpt-4o"],
      category: "vendor",
    });
    expect(preset.routing).toBe("");
  });

  it("formFromProvider 回填 routing；缺失 / null 回退空串", () => {
    const withRouting = formFromProvider({
      id: "p1",
      name: "n",
      baseUrl: "https://api.x.com/v1",
      routing: "weight",
    } as unknown as GatewayProvider);
    expect(withRouting.routing).toBe("weight");

    const fallback = formFromProvider({
      id: "p2",
      name: "y",
      routing: null,
    } as unknown as GatewayProvider);
    expect(fallback.routing).toBe("");

    // 旧配置的 smart 等保留名等价于默认策略，回填为空串（默认项），不当作自定义策略名。
    const legacy = formFromProvider({
      id: "p3",
      name: "z",
      routing: "smart",
    } as unknown as GatewayProvider);
    expect(legacy.routing).toBe("");
  });

  it("下拉白名单覆盖任务约定策略，且默认项值为空串", () => {
    const values = PROVIDER_ROUTING_OPTIONS.map((option) => option.value);
    expect(values[0]).toBe("");
    for (const policy of ["order", "rotate", "usage", "pace", "weight", "fast", "cheap", "drain", "pace-drain", "free", "expiring", "free-cheap", "fit"]) {
      expect(values).toContain(policy);
    }
  });
});

describe("routing 保存载荷", () => {
  it("填写策略时提交 trim 后的策略名", () => {
    const form = { ...emptyForm(), name: "n", baseUrl: "https://api.x.com/v1", routing: "  weight  " };
    const payload = buildSavePayload(form, null);
    expect(payload.routing).toBe("weight");
  });

  it("留空提交 null（恢复默认权重轮转）", () => {
    const cleared = buildSavePayload({ ...emptyForm(), name: "n", baseUrl: "https://api.x.com/v1", routing: "   " }, "p1");
    expect(cleared.routing).toBeNull();

    const empty = buildSavePayload({ ...emptyForm(), name: "n", baseUrl: "https://api.x.com/v1" }, null);
    expect(empty.routing).toBeNull();
  });
});

describe("自定义策略名校验", () => {
  it("内置策略名放行；合法自定义名放行", () => {
    expect(isValidProviderRoutingName("weight")).toBe(true);
    expect(isValidProviderRoutingName("fast-pool-a")).toBe(true);
    expect(isValidProviderRoutingName("pool1")).toBe(true);
  });

  it("保留名 / 非法字符拒绝", () => {
    expect(isValidProviderRoutingName("smart")).toBe(false);
    expect(isValidProviderRoutingName("default")).toBe(false);
    expect(isValidProviderRoutingName("-leading")).toBe(false);
    expect(isValidProviderRoutingName("order;drop")).toBe(false);
    expect(isValidProviderRoutingName("")).toBe(false);
  });
});
