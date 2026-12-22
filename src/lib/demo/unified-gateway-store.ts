// 第四轮 B4 拆分：从 ./shared.ts 按域搬移（纯搬移，行为不变）。
// 导出名经 shared.ts re-export；域 barrel 与 screenshot-demo 导入路径不变。
import { t } from "../i18n";
import type { UnifiedGatewaySnapshot, UnifiedApiKeyView, UnifiedGatewayPoolOverview, UnifiedModelsPreview } from "../api/gateway";
export const DEMO_UNIFIED_NAMESPACES = ["wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "doubao"];

export function demoUnifiedGatewaySnapshot(): UnifiedGatewaySnapshot {
  return {
    config: {
      enabled: true,
      bind_addr: "127.0.0.1",
      port: 57892,
      allow_non_loopback: false,
      log_keep: 2000,
      log_bodies: false,
      per_key_rate_limit: null,
      max_rotate: 3,
      sanitize_fingerprints: true,
      prompt_mode: "passthrough",
      prompt_file: null,
      sticky_ttl_ms: 900_000,
      max_body_mb: 16,
      namespaces: [...DEMO_UNIFIED_NAMESPACES],
      default_namespace: null,
    },
    namespaces: [...DEMO_UNIFIED_NAMESPACES],
    allNamespaces: [...DEMO_UNIFIED_NAMESPACES],
    namespaceAccounts: { "wb-cn": 8, "wb-global": 4, "trae-cn": 2, "trae-global": 1, "qoder-cn": 2, "doubao": 1 },
    running: true,
    addr: "127.0.0.1:57892",
    keys: { total: 2, active: 2 },
  };
}

export function demoUnifiedGatewayKeys(): { keys: UnifiedApiKeyView[] } {
  const now = Date.now();
  return {
    keys: [
      {
        id: "uk_demo_01", name: "Claude Code · 本机", prefix: "bs-uk-demo", suffix: "a1b2", plaintext: null,
        namespaces: ["wb-cn", "trae-cn"], bizNamespace: null,
        createdAt: now - 9 * 86_400_000, revokedAt: null, revoked: false, lastUsedAt: now - 18 * 60_000,
        client: "claude-code", modelPlan: null,
      },
      {
        id: "uk_demo_02", name: "Qoder · 通用", prefix: "bs-uk-demo", suffix: "c3d4", plaintext: null,
        namespaces: ["qoder-cn", "wb-global"], bizNamespace: null,
        createdAt: now - 3 * 86_400_000, revokedAt: null, revoked: false, lastUsedAt: null,
        client: null, modelPlan: null,
      },
    ],
  };
}

export function demoUnifiedGatewayPool(): UnifiedGatewayPoolOverview {
  const account = (suffix: string, name: string, status: string, credits: number) => ({ uid: `demo-${suffix}`, name, status, credits });
  return {
    pools: [
      {
        target: "wb-cn", namespaces: ["wb-cn"], total: 3, available: 2, cooling: 1, disabled: 0, needs_relogin: 0, in_flight_full: 0, total_credits: 286.5,
        accounts: [account("wb-cn-1", t("shared.demo.account.a"), "available", 128), account("wb-cn-2", t("shared.demo.account.b"), "available", 96.5), account("wb-cn-3", t("shared.demo.account.c"), "cooling", 62)],
      },
      {
        target: "trae-cn", namespaces: ["trae-cn"], total: 1, available: 1, cooling: 0, disabled: 0,
        accounts: [account("trae-cn-1", t("shared.demo.account.d"), "available", 40)],
      },
      {
        target: "qoder-cn", namespaces: ["qoder-cn"], total: 1, available: 1, cooling: 0, disabled: 0, model_cooling: 0,
        accounts: [account("qoder-cn-1", t("shared.demo.account.e"), "available", 75)],
      },
      {
        /* v13 原型账号池断言：统一入口包含豆包账号，不包含未接入统一网关的 Loomy。 */
        target: "doubao", namespaces: ["doubao"], total: 1, available: 1, cooling: 0, disabled: 0,
        accounts: [{ uid: "doubao-main", name: "jackey@example.com", status: "available", credits: null }],
      },
    ],
  };
}

export function demoUnifiedGatewayModels(): UnifiedModelsPreview {
  const namespaces: UnifiedModelsPreview["namespaces"] = {};
  for (const ns of DEMO_UNIFIED_NAMESPACES) namespaces[ns] = { source: "demo", fetched_at: null, note: null };
  return {
    object: "list",
    data: [
      { id: "wb-cn/GLM-5.3", object: "model", owned_by: "wb-cn" },
      { id: "wb-cn/DeepSeek-V4-Pro", object: "model", owned_by: "wb-cn" },
      { id: "trae-global/kimi-k2", object: "model", owned_by: "trae-global" },
      { id: "qoder-cn/qwen3-coder-plus", object: "model", owned_by: "qoder-cn" },
    ],
    namespaces,
  };
}

