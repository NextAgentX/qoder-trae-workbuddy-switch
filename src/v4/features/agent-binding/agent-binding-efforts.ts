// Agent 绑定 tab 纯逻辑 · 平台模型思考档位选择与提交载荷构造（v17.2 方案 A）。
//
// 数据源边界（如实）：
// - 平台投影通道（listGatewayProviders → extractPlatformProjections）在网关 WB 预览
//   带 reasoning_efforts 时，modelInfos 含真实档位；
// - API Key 供应商通道（providers.json 在册模型）与实时抓取通道（fetchGatewayProviderModels
//   返回 string[]）当前无档位数据源，buildPlatformApplyModels 不会为其构造档位对象；
// - 台账已绑定模型回显时不含档位信息，UI 默认全选预览档位（见报告边界说明）。
import { normalizeReasoningEfforts, type WiringModelInput } from "@/lib/agent-wiring";
import type { PlatformModelInfo } from "@/lib/api/providers";
import type { AgentDraft, BindingCandidate } from "./agent-binding-draft";

/**
 * 从平台模型信息提取可选思考档位字符串列表：
 * - 网关 WB 预览为 `string[]`（如 `["low","high"]`）；
 * - 对象映射形态取其键（dsh 形状 `{ low: "low" }`）；
 * - `false` / 缺失 / 其它类型 → 空数组（UI 诚实禁用，不臆造档位）。
 */
export function platformModelEffortOptions(info: PlatformModelInfo | undefined): string[] {
  const raw = info?.reasoningEfforts;
  if (Array.isArray(raw)) {
    return raw.filter((item): item is string => typeof item === "string" && item.trim().length > 0);
  }
  if (raw && typeof raw === "object") {
    return Object.keys(raw as Record<string, unknown>).filter((key) => key.trim().length > 0);
  }
  return [];
}

/**
 * 取某模型当前应勾选的档位：
 * - 草稿未初始化（selection === undefined）→ 默认全选可选项；
 * - 已初始化 → 与可选项求交并保持可选项顺序（过滤掉已失效档位）；
 * - 显式空数组 → 全部取消（与「未初始化」区分，提交时映射为 `false`）。
 */
export function selectedEffortOptions(
  options: readonly string[],
  selection: string[] | undefined,
): string[] {
  if (selection === undefined) return [...options];
  const valid = new Set(options);
  return selection.filter((effort) => valid.has(effort));
}

/**
 * 切换某模型的一个档位并返回新的草稿选择映射（不可变更新）。
 * 未初始化时以「默认全选」为底再 toggle；切换结果只保留当前可选项内的档位。
 */
export function toggleEffortSelection(
  selection: Record<string, string[]> | undefined,
  modelId: string,
  options: readonly string[],
  effort: string,
): Record<string, string[]> {
  const current = selectedEffortOptions(options, selection?.[modelId]);
  const nextSet = new Set(current);
  if (nextSet.has(effort)) {
    nextSet.delete(effort);
  } else {
    nextSet.add(effort);
  }
  // 始终按可选项的规范顺序输出，避免反复 toggle 后顺序漂移。
  const next = options.filter((item) => nextSet.has(item));
  return { ...(selection ?? {}), [modelId]: next };
}

/** 按裸模型 id 查找平台候选的结构化模型信息。 */
export function findCandidateModelInfo(
  candidate: BindingCandidate | undefined,
  modelId: string,
): PlatformModelInfo | undefined {
  return candidate?.modelInfos?.find((info) => info.id === modelId);
}

/**
 * 构造 platform 绑定提交的 `models` 载荷（与 core `parse_payload_models` 契约对齐）：
 * - 无档位数据的模型 → 裸 id 字符串（旧行为；core 字符串路径与既有渲染测试不变）；
 * - 有档位的模型 → 对象 `{ id, name?, contextWindow?, maxTokens?, input?, reasoningEfforts? }`，
 *   选中子集经 `normalizeReasoningEfforts` 归一为 dsh 真实形状（`{ low: "low" }`）；
 * - 用户全部取消 → `reasoningEfforts: false`（dsh `model_value` 对 `Some(false)` 原样写入，
 *   见 agent_wiring/dsh.rs model_value；`normalizeReasoningEfforts([])` 会丢键，故此处显式 false）。
 *
 * 候选缺失时返回空数组（调用方仅在 platform 分支使用）。
 */
export function buildPlatformApplyModels(
  candidate: BindingCandidate | undefined,
  draft: AgentDraft,
): Array<string | WiringModelInput> {
  if (!candidate) return [];
  const selection = draft.effortSelection ?? {};
  return candidate.models.map((modelId) => {
    const info = findCandidateModelInfo(candidate, modelId);
    const options = platformModelEffortOptions(info);
    if (options.length === 0) {
      // 无真实档位数据源：保持裸字符串，不构造假档位对象。
      return modelId;
    }
    const selected = selectedEffortOptions(options, selection[modelId]);
    const reasoningEfforts =
      selected.length === 0 ? false : normalizeReasoningEfforts(selected);
    const model: WiringModelInput = { id: modelId };
    if (info?.name) model.name = info.name;
    if (info?.contextWindow !== undefined) model.contextWindow = info.contextWindow;
    if (info?.maxTokens !== undefined) model.maxTokens = info.maxTokens;
    if (info?.input && info.input.length > 0) model.input = info.input;
    if (reasoningEfforts !== undefined) model.reasoningEfforts = reasoningEfforts;
    return model;
  });
}
