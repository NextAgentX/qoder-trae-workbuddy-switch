// 自定义路由策略（custom_routings）注册 / 列表 / 删除包装层。
//
// 与 gateway unified state / core routing_registry 对齐：
//  - `listRoutingStrategies()`：GET 清单 `{ builtin, reserved, custom: [{ name, base }] }`；
//  - `registerRoutingStrategy(name, base)`：`base` 必须是内置基础策略（别名归一为规范名），
//    不允许链式引用另一条自定义策略；
//  - `deleteRoutingStrategy(name)`：不存在 / 内置 / 保留名，或仍被 `upstream_routing` 引用时
//    后端返回明确错误码（`routing_strategy_not_found` / `routing_strategy_in_use`）。
//
// 演示模式返回本地桩，不触后端；真实模式走 Tauri / HTTP 双通道。

import { demoModeEnabled } from "../demo-mode";
import { call } from "./client";

/** 已注册自定义策略条目：`name` → 内置基础策略（规范名）。 */
export interface RoutingStrategyEntry {
  name: string;
  base: string;
}

/** 策略清单响应：内置基础策略 / 保留名 / 已注册自定义策略。 */
export interface RoutingStrategiesListResult {
  builtin: string[];
  reserved: string[];
  custom: RoutingStrategyEntry[];
}

/** 注册 / 删除响应：`{ ok, name | deleted, base?, strategies }`。 */
export interface RoutingStrategyMutationResult {
  ok: boolean;
  name?: string;
  deleted?: string;
  base?: string;
  strategies: RoutingStrategiesListResult;
}

const EMPTY_LIST: RoutingStrategiesListResult = { builtin: [], reserved: [], custom: [] };

/** 读取内置 / 保留 / 已注册自定义策略清单。 */
export function listRoutingStrategies(): Promise<RoutingStrategiesListResult> {
  if (demoModeEnabled) return Promise.resolve({ ...EMPTY_LIST });
  return call<RoutingStrategiesListResult>("list_routing_strategies");
}

/** 注册 / 覆盖一条自定义策略（`base` 必须是内置基础策略名，别名归一为规范名）。 */
export function registerRoutingStrategy(
  name: string,
  base: string,
): Promise<RoutingStrategyMutationResult> {
  if (demoModeEnabled) {
    return Promise.resolve({
      ok: true,
      name,
      base,
      strategies: { ...EMPTY_LIST, custom: [{ name, base }] },
    });
  }
  return call<RoutingStrategyMutationResult>("register_routing_strategy", { name, base });
}

/** 删除一条自定义策略；被 `upstream_routing` 引用或不存在时后端返回明确错误码。 */
export function deleteRoutingStrategy(name: string): Promise<RoutingStrategyMutationResult> {
  if (demoModeEnabled) {
    return Promise.resolve({ ok: true, deleted: name, strategies: { ...EMPTY_LIST } });
  }
  return call<RoutingStrategyMutationResult>("delete_routing_strategy", { name });
}
