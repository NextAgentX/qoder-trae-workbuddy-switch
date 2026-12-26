// magpie「Agent 绑定模型」移植：把本机 Agent 客户端（目标清单以后端 agent_wiring::TARGETS 为准）
// 绑定到某个供应商 + 模型（写入客户端配置 / 恢复 / 漂移校验）。
//
// 命令名与 `src/lib/api/client.ts` 的 ROUTES 一一对应；`payload` 包装约定见
// `src/lib/api/usage-stats.ts` 文件头。
import { call } from "./client";
import type { WiringModelInput } from "@/lib/agent-wiring";

export interface AgentBindingTarget {
  agentId: string;
  label: string;
  installed?: boolean;
  configPath?: string;
  supportsModel?: boolean;
}

export interface AgentBinding {
  agentId: string;
  providerId: string;
  providerName?: string;
  model: string;
  appliedAt?: number;
  /** 如 "applied" | "drift" | "error" */
  status?: string;
  /** §13.2 绑定来源：api（providers.json）| platform（订阅账号命名空间）。 */
  kind?: "api" | "platform" | string;
  /** platform 命名空间 id（如 wb-cn）。 */
  namespace?: string | null;
  /** 写入 Agent 的完整模型 id（platform 为 `wb-cn/<model>`）。 */
  modelId?: string | null;
  /** platform 绑定使用的统一网关专用 Key id。 */
  keyId?: string | null;
  /** platform 绑定写入的统一网关 base URL（含 /v1）。 */
  gatewayBaseUrl?: string | null;
  /**
   * 绑定来源：`manual`（用户显式添加 / 编辑保存，默认）| `auto`（旧自动默认，可被清理）。
   * 旧台账无该字段时后端 list 回退为 `manual`。
   */
  origin?: "manual" | "auto" | string;
}

export interface AgentBindingsPayload {
  targets: AgentBindingTarget[];
  bindings: AgentBinding[];
}

export interface AgentBindingApplyArgs {
  agentId: string;
  providerId: string;
  model: string;
  /** §13.2 platform 绑定：统一网关专用 Key 明文（前端创建/复用后传入）。 */
  apiKey?: string;
  /** 专用 Key id（台账记录，便于解绑吊销）。 */
  keyId?: string;
  /** 统一网关 base URL（含 /v1）；缺省由后端读本机配置。 */
  gatewayBaseUrl?: string;
  /**
   * 模型清单（后端做在册校验；缺省跳过白名单）：
   * - 裸 id 字符串：旧行为，core 按 id 解析 / 校验；
   * - 对象（`{ id, reasoningEfforts, contextWindow, ... }`）：core 保留完整
   *   `WiringModel` 并写入 dsh 等目标；仅在真实目录提供档位字段时由前端透传，
   *   无结构数据时保持 string[]，不臆造档位。
   */
  models?: Array<string | WiringModelInput>;
}

export interface AgentBindingResult {
  ok: boolean;
  message?: string;
  binding?: AgentBinding;
}

export interface AgentBindingVerifyItem {
  agentId: string;
  status: string;
  detail?: string;
}

export interface AgentBindingVerifyResult {
  ok: boolean;
  results: AgentBindingVerifyItem[];
}

export function listAgentBindings() {
  return call<AgentBindingsPayload>("agent_bindings_list", { payload: {} });
}

export function applyAgentBinding(args: AgentBindingApplyArgs) {
  return call<AgentBindingResult>("agent_bindings_apply", { payload: args });
}

export function unbindAgentBinding(agentId: string) {
  return call<AgentBindingResult>("agent_bindings_unbind", { payload: { agentId } });
}

export function verifyAgentBindings(agentId?: string) {
  return call<AgentBindingVerifyResult>("agent_bindings_verify", { payload: { agentId } });
}