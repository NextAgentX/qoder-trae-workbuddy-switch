/**
 * 统一网关「供给源」分组与展示模型（P4 · 全供给源接入，§9.1）。
 *
 * 旧后端不下发 `sources` 载荷时，组件仍按 `allNamespaces` / `namespaces` 渲染；
 * 本模块的纯函数只负责把 §9.1 的 `sources[]` 条目归组、判健康态、取展示名，
 * 不持有任何状态，可在命名空间页 / 密钥抽屉 / 账号池之间复用。
 */
import type { GatewaySource } from "@/lib/api/gateway";
import { gatewayNamespaceKind, scopeAgentMeta, type Scope } from "@/lib/scope";
import type { Translate } from "@/lib/i18n";
import type { TranslationKey } from "@/locales/zh";

/** 供给源四组（与后端 `sources[].kind` 字面量一致）。 */
export type SourceKind = "platform" | "external" | "upstream" | "provider";

/** 分组展示顺序：平台账号池 → 外部平台 → 上游账本账号 → 供应商。 */
export const SOURCE_GROUP_ORDER: readonly SourceKind[] = ["platform", "external", "upstream", "provider"];

/** 供给源健康态（在后端 readyState 之外补一个「已停用」派生态）。 */
export type SourceHealth = "ok" | "no_credential" | "needs_reauth" | "conflict" | "disabled";

const HEALTH_LABEL_KEY: Record<SourceHealth, TranslationKey> = {
  ok: "unifiedGateway.health.ready",
  no_credential: "unifiedGateway.health.noCredential",
  needs_reauth: "unifiedGateway.health.needsReauth",
  conflict: "unifiedGateway.health.conflict",
  disabled: "unifiedGateway.health.disabled",
};

const HEALTH_CHIP_CLASS: Record<SourceHealth, string> = {
  ok: "ok",
  no_credential: "bad",
  needs_reauth: "warn",
  conflict: "bad",
  disabled: "outline",
};

/** 条目 → 四组归属；未知 id 回落供应商组。 */
export function sourceKindOf(id: string): SourceKind {
  return gatewayNamespaceKind(id);
}

/** 纯 id 分组（无 `sources` 载荷时的回落路径）：把在册命名空间按四组归桶。 */
export function groupNamespaces(ids: readonly string[]): Record<SourceKind, string[]> {
  const buckets: Record<SourceKind, string[]> = { platform: [], external: [], upstream: [], provider: [] };
  for (const id of ids) buckets[sourceKindOf(id)].push(id);
  return buckets;
}

/** 接入授权中心的 10 家 Agent（命名空间来源徽标「授权」判据）。 */
const AUTH_NAMESPACE_AGENTS: Record<string, string> = {
  wb: "workbuddy",
  workbuddy: "workbuddy",
  qoder: "qoder",
  kimi: "kimi",
  codebuddy: "codebuddy",
  copilot: "copilot",
  grokbuild: "grokbuild",
  agy: "agy",
  codex: "codex",
  claude: "claude",
  dsh: "dsh",
};

/**
 * 命名空间 → 授权 Agent id（非授权来源返回 null）。
 * 兼容裸 id（`codex`）与带区域后缀（`codex-cn` / `wb-cn` / `copilot-cn`）。
 */
export function authAgentForNamespace(id: string): string | null {
  const raw = String(id ?? "").trim().toLowerCase();
  if (!raw) return null;
  const bare = raw.replace(/-(cn|global)$/, "");
  return AUTH_NAMESPACE_AGENTS[raw] ?? AUTH_NAMESPACE_AGENTS[bare] ?? null;
}

export function isAuthNamespace(id: string): boolean {
  return authAgentForNamespace(id) !== null;
}

/** 把 `sources[]` 按四组归桶，保持后端返回顺序。 */
export function groupSources(sources: readonly GatewaySource[]): Record<SourceKind, GatewaySource[]> {
  const buckets: Record<SourceKind, GatewaySource[]> = { platform: [], external: [], upstream: [], provider: [] };
  for (const source of sources) {
    buckets[sourceKindOf(source.id)].push(source);
  }
  return buckets;
}

/**
 * 取展示名：后端 `labelKey` 命中词表优先；其次用上游账本本地元数据；
 * 都缺省回落 id（不隐藏、不伪造品牌名）。
 */
export function sourceLabel(source: Pick<GatewaySource, "id" | "labelKey">, t: Translate): string {
  if (source.labelKey) {
    const rendered = t(source.labelKey as TranslationKey);
    if (rendered && rendered !== source.labelKey) return rendered;
  }
  const meta = scopeAgentMeta(source.id as Scope);
  if (meta) return meta.label;
  return source.id;
}

/** 健康态：未启用优先判停用；其余直接采用后端 readyState，缺省按 usable 回落。 */
export function sourceHealth(source: GatewaySource): SourceHealth {
  if (!source.enabled) return "disabled";
  if (source.readyState) return source.readyState;
  return source.usable ? "ok" : "no_credential";
}

export function healthLabelKey(health: SourceHealth): TranslationKey {
  return HEALTH_LABEL_KEY[health];
}

export function healthChipClass(health: SourceHealth): string {
  return HEALTH_CHIP_CLASS[health];
}

export function sourceGroupLabelKey(kind: SourceKind): TranslationKey {
  return `unifiedGateway.sourceGroup.${kind}` as TranslationKey;
}
