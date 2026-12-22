// A7：v4 策略 ↔ 统一网关数据面对账（纯函数，无 React / 无副作用，便于 vitest 复算）。
//
// 设计红线（契约 A7）：
// - 只比较两侧都真实存在、可复算的字段：策略路由文本引用、策略启用 Agent 的账号作用域、
//   网关已启用命名空间 / 模型目录、默认命名空间自洽。
// - 策略侧没有结构化对应字段的网关事实（enabled / port / bind_addr）**不臆造**为差异。
// - `gateway_only` 是信息性对账（数据面存在但策略文本未显式引用），不计入失配；
//   `policy_only` / `mismatch` 才是需要处理的不一致（见 isPolicyGatewayInSync）。
import type { V4Policies } from "@/lib/api/policies";
import type { UnifiedGatewaySnapshot, UnifiedModelsPreview } from "@/lib/api/gateway";
import { agentAccountScopes } from "../shared/agent-registry";

export type PolicyDiffKind = "policy_only" | "gateway_only" | "mismatch";
export type PolicyDiffArea = "namespace" | "model" | "routing" | "config";

export interface PolicyDiffEntry {
  kind: PolicyDiffKind;
  area: PolicyDiffArea;
  /** 人类可读的对账说明（如实描述比较口径，不夸大）。 */
  detail: string;
  /** 策略侧值；缺失为 null。 */
  left: unknown;
  /** 网关数据面值；缺失为 null。 */
  right: unknown;
}

function escapeRegExp(input: string): string {
  return input.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** 词边界精确匹配：避免 `wb-cn` 误命中 `wb-cn-global` 这类前缀包含。 */
function tokenPresent(haystack: string, token: string): boolean {
  if (!token) return false;
  const re = new RegExp(`(^|[^A-Za-z0-9._-])${escapeRegExp(token)}([^A-Za-z0-9._-]|$)`);
  return re.test(haystack);
}

/** 汇总策略路由规则中所有人类可读文本（name / when / then / match）。 */
function collectRoutingText(policies: V4Policies): string {
  const parts: string[] = [];
  for (const rule of policies.routing?.rules ?? []) {
    parts.push(rule.name ?? "");
    parts.push(...(rule.when ?? []), ...(rule.then ?? []), rule.match ?? "");
  }
  return parts.join("\n");
}

function extractModelId(row: Record<string, unknown>): string {
  const candidate = row.id ?? row.model ?? row.model_id ?? row.name;
  return typeof candidate === "string" && candidate.trim() ? candidate.trim() : "";
}

/**
 * 对账主函数。
 * @param policies   `getV4Policies()` 的 policies（null/undefined 时不臆造，返回空列表）。
 * @param gateway    `getUnifiedGatewayConfig()` 返回快照（读 `.config.namespaces/default_namespace`）。
 * @param models      `getUnifiedGatewayModels()` 返回预览（读 `.data[].id`）。
 */
export function diffPolicyGateway(
  policies: V4Policies | null | undefined,
  gateway: UnifiedGatewaySnapshot | null | undefined,
  models: UnifiedModelsPreview | null | undefined,
): PolicyDiffEntry[] {
  if (!policies) return [];

  const entries: PolicyDiffEntry[] = [];
  const push = (entry: PolicyDiffEntry): void => {
    entries.push(entry);
  };

  const gwConfig = gateway?.config ?? null;
  const gwNamespaces = new Set<string>(
    [...(gwConfig?.namespaces ?? []), ...Object.keys(models?.namespaces ?? [])].filter(Boolean),
  );
  const gwModelIds = new Set<string>();
  for (const row of models?.data ?? []) {
    const id = extractModelId(row);
    if (id) gwModelIds.add(id);
  }

  const routingText = collectRoutingText(policies);

  // 1) 策略启用的账号型 Agent → 其真实账号作用域（wb-cn / trae-cn …）必须在网关命名空间内启用。
  const enabledPlugins = policies.agentPlugins?.enabled ?? {};
  for (const [agentId, on] of Object.entries(enabledPlugins)) {
    if (on !== true) continue;
    for (const scope of agentAccountScopes(agentId)) {
      if (!gwNamespaces.has(scope)) {
        push({
          kind: "policy_only",
          area: "namespace",
          detail: `策略启用 Agent「${agentId}」的账号作用域 ${scope}，但网关已启用命名空间中不存在该段`,
          left: `${agentId}:${scope}`,
          right: null,
        });
      }
    }
  }

  // 2) 网关已启用命名空间未被策略路由文本显式引用 → gateway_only（信息性，不声称配置错误）。
  for (const ns of [...gwNamespaces].sort()) {
    if (!tokenPresent(routingText, ns)) {
      push({
        kind: "gateway_only",
        area: "namespace",
        detail: `网关已启用命名空间「${ns}」，但策略路由规则文本未显式引用该命名空间`,
        left: null,
        right: ns,
      });
    }
  }

  // 3) 网关模型目录中的模型未被策略路由文本显式引用 → gateway_only。
  for (const modelId of [...gwModelIds].sort()) {
    if (!tokenPresent(routingText, modelId)) {
      push({
        kind: "gateway_only",
        area: "model",
        detail: `网关模型「${modelId}」未被策略路由规则文本显式引用`,
        left: null,
        right: modelId,
      });
    }
  }

  // 4) 策略路由文本中的 `命名空间/模型` 限定引用在网关数据面不存在 → policy_only。
  const qualifiedRefRe = /([A-Za-z0-9][A-Za-z0-9.-]*(?:\.[A-Za-z0-9-]+)?\/[A-Za-z0-9._-]+)/g;
  const seenRefs = new Set<string>();
  let match: RegExpExecArray | null;
  while ((match = qualifiedRefRe.exec(routingText)) !== null) {
    const ref = match[1];
    if (seenRefs.has(ref)) continue;
    seenRefs.add(ref);
    const slash = ref.indexOf("/");
    const ns = ref.slice(0, slash);
    const model = ref.slice(slash + 1);
    if (!gwNamespaces.has(ns)) {
      push({
        kind: "policy_only",
        area: "namespace",
        detail: `策略路由引用了网关未启用的命名空间「${ns}」（引用 ${ref}）`,
        left: ref,
        right: null,
      });
    } else if (!gwModelIds.has(model)) {
      push({
        kind: "policy_only",
        area: "model",
        detail: `策略路由引用了网关模型目录中不存在的模型「${model}」（命名空间 ${ns}）`,
        left: ref,
        right: null,
      });
    }
  }

  // 5) 默认命名空间自洽：default_namespace 必须落在已启用命名空间列表内（裸模型名路由前提）。
  const defaultNs = gwConfig?.default_namespace ?? null;
  if (defaultNs && gwConfig && !gwConfig.namespaces.includes(defaultNs)) {
    push({
      kind: "mismatch",
      area: "namespace",
      detail: `默认命名空间「${defaultNs}」不在已启用命名空间列表中，裸模型名将无法路由`,
      left: defaultNs,
      right: [...gwConfig.namespaces],
    });
  }

  // 去重（同 kind/area/left/right）并稳定排序，保证可复算。
  const dedup = new Map<string, PolicyDiffEntry>();
  for (const entry of entries) {
    const key = `${entry.kind}|${entry.area}|${JSON.stringify(entry.left)}|${JSON.stringify(entry.right)}`;
    if (!dedup.has(key)) dedup.set(key, entry);
  }
  return [...dedup.values()].sort(
    (a, b) => a.area.localeCompare(b.area) || a.kind.localeCompare(b.kind) || String(a.left).localeCompare(String(b.left)),
  );
}

/**
 * 是否存在需要处理的不一致。
 * `gateway_only` 仅表示数据面有、策略文本未显式引用（信息性），不计为失配；
 * `policy_only`（策略引用了不存在的数据面目标）与 `mismatch`（自相矛盾）才算失配。
 */
export function isPolicyGatewayInSync(entries: PolicyDiffEntry[]): boolean {
  return !entries.some((e) => e.kind === "policy_only" || e.kind === "mismatch");
}
