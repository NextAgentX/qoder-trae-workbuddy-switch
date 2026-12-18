/**
 * Trae 网关配置的**整份覆盖**护栏（issue #154）。
 *
 * 保存走「整份覆盖」：前端把配置对象整体 POST 回去，后端按结构反序列化。
 * 因此前端类型里**少一个键**，就等于「用户手开的开关在任意一次保存后被静默打回默认」。
 * `capture_enabled`（诊断抓取）当年就踩过这一坑；A02/D5/D7/D9 的五个开关同样没有界面入口，
 * 必须和抓取一样完整往返。
 */
import { describe, expect, it } from "vitest";

import {
  DEFAULT_TRAE_GATEWAY_CONFIG,
  normalizeTraeGatewayConfig,
  toTraeGatewayConfigRaw,
} from "@/lib/trae-gateway";

describe("Trae 网关配置往返", () => {
  it("五个无界面开关必须写回后端（缺键 = 静默打回默认）", () => {
    const raw = toTraeGatewayConfigRaw({
      ...DEFAULT_TRAE_GATEWAY_CONFIG,
      captureEnabled: true,
      budgetInject: true,
      maxModeWire: true,
      auth401: true,
      planLimitModelScope: true,
      planFilter: true,
    });

    expect(raw.capture_enabled).toBe(true);
    expect(raw.budget_inject).toBe(true);
    expect(raw.max_mode_wire).toBe(true);
    expect(raw.auth_401).toBe(true);
    expect(raw.plan_limit_model_scope).toBe(true);
    expect(raw.plan_filter).toBe(true);
  });

  it("从后端读回时同样不能丢（含 camelCase / snake_case 两种拼法）", () => {
    const snake = normalizeTraeGatewayConfig({
      budget_inject: true,
      max_mode_wire: true,
      auth_401: true,
      plan_limit_model_scope: true,
      plan_filter: true,
    });
    expect(snake.budgetInject).toBe(true);
    expect(snake.maxModeWire).toBe(true);
    expect(snake.auth401).toBe(true);
    expect(snake.planLimitModelScope).toBe(true);
    expect(snake.planFilter).toBe(true);

    const camel = normalizeTraeGatewayConfig({
      budgetInject: true,
      maxModeWire: true,
      auth401: true,
      planLimitModelScope: true,
      planFilter: true,
    });
    expect(camel.budgetInject).toBe(true);
    expect(camel.maxModeWire).toBe(true);
    expect(camel.auth401).toBe(true);
    expect(camel.planLimitModelScope).toBe(true);
    expect(camel.planFilter).toBe(true);
  });

  it("老配置缺键时仅 Max Mode 默认开启，其余开关回落「关」", () => {
    const old = normalizeTraeGatewayConfig({ enabled: true });
    expect(old.budgetInject).toBe(false);
    // issue #310：Max Mode 请求侧默认开启（__max + user_message_context）。
    expect(old.maxModeWire).toBe(true);
    expect(old.auth401).toBe(false);
    expect(old.planLimitModelScope).toBe(false);
    expect(old.planFilter).toBe(false);

    expect(DEFAULT_TRAE_GATEWAY_CONFIG.budgetInject).toBe(false);
    expect(DEFAULT_TRAE_GATEWAY_CONFIG.maxModeWire).toBe(true);
    expect(DEFAULT_TRAE_GATEWAY_CONFIG.auth401).toBe(false);
    expect(DEFAULT_TRAE_GATEWAY_CONFIG.planLimitModelScope).toBe(false);
    expect(DEFAULT_TRAE_GATEWAY_CONFIG.planFilter).toBe(false);
  });
});
