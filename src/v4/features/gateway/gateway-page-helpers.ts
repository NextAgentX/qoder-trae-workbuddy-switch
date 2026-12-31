/**
 * GatewayPage 拆分后的共享纯函数 / 常量 / 类型（R1 重构，纯搬移，无行为变化）。
 * 原 src/v4/pages/GatewayPage.tsx 模块级定义迁移至此。
 */
import type { CSSProperties } from "react";

import type { ApiKeyRecord, GatewayLogEntry } from "@/lib/types";
import type { BudgetWindowLimit } from "@/lib/api/client/types";
import { PLATFORM_SCOPES, useV4Store } from "../../store";
import { useGatewayStore } from "@/stores/gateway";

export const POOL_STATUS_LABEL: Record<string, string> = {
  available: "可用",
  cooling: "冷却中",
  disabled: "已禁用",
  needs_relogin: "需重新登录",
  expired: "已过期",
  no_credits: "无积分",
  excluded: "已排除",
};

/* v13 概览供给侧快捷卡入口（原型 .pv-entry；v4 未内置该 class，用内联样式对齐卡片形态） */
export const quickEntryStyle: CSSProperties = {
  display: "flex",
  flexDirection: "column",
  gap: 4,
  textAlign: "left",
  padding: "12px 14px",
  border: "1px solid var(--border, rgba(127,127,127,.25))",
  borderRadius: 10,
  background: "var(--card, transparent)",
  cursor: "pointer",
  color: "inherit",
};

export const MODEL_PLATFORMS = [
  ["workbuddy", "WorkBuddy"],
  ["trae", "Trae"],
  ["qoder", "Qoder"],
] as const;

export function knownScope(scope: string): boolean {
  return Boolean(PLATFORM_SCOPES.all?.includes(scope));
}

export function isGatewaySuccess(status: number): boolean {
  return status >= 200 && status < 300;
}

export function fmtLatency(log: GatewayLogEntry): string {
  if (typeof log.totalMs === "number" && Number.isFinite(log.totalMs)) return `${(log.totalMs / 1000).toFixed(1)} s`;
  if (typeof log.latencyMs === "number" && Number.isFinite(log.latencyMs)) return `${Math.round(log.latencyMs)} ms`;
  return "—";
}

export function fmtTs(ts: number): string {
  return new Date(ts).toLocaleTimeString("zh-CN", { hour12: false, hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

/** 日志 keyScope 台账短名 → 中文来源（后端 logging.rs KeyActor.scope 口径）。 */
export function keyScopeLabel(ks: string | null | undefined): string {
  switch (ks) {
    case "unified": return "统一网关";
    case "wb": return "WorkBuddy";
    case "trae": return "Trae";
    case "qoder": return "Qoder";
    case null: return "无 Key";
    case undefined: return "未知来源（旧日志）";
    default: return ks;
  }
}

export interface KeyView {
  id: string;
  name: string;
  tokenMasked: string;
  plaintext: string | null;
  scopes: string[];
  accounts: string[];
  budget: string;
  enabled: boolean;
  created: string;
  revoked: boolean;
  /** 统一密钥绑定的接入客户端（claude-code / codex / opencode / dsh）；null = 通用 Key。 */
  client?: string | null;
  /** 统一密钥的模型白名单（UnifiedApiKeyView.models；空 = 不限制）。 */
  models?: string[];
  /** P5：模型方案（primary / backup / default）。 */
  modelPlan?: string | null;
  /** P5：模式化模型授权（含 `*` 通配与 `re:` 正则）。 */
  modelPatterns?: string[];
  /** P5：模型别名表（别名 → `{sourceId}/{model}`）。 */
  aliases?: Record<string, string>;
  /** B1：多窗口预算（每 key ≤3 条；`days` / `hours` 为定长周期）。 */
  budgetWindows?: BudgetWindowLimit[];
}

export function mapKey(k: ApiKeyRecord): KeyView {
  return {
    id: k.id,
    name: k.name,
    // A1-03：tokenMasked 永远只做前缀 + 后缀掩码，绝不回退 plaintext；
    // 明文仅在用户点击眼睛（revealed.has(id) && k.plaintext）时由表格渲染。
    tokenMasked: `${k.prefix || "sk-"}${k.suffix ? `••••${k.suffix}` : "••••••••"}`,
    plaintext: k.plaintext ?? null,
    scopes: [`wb-${k.region}`],
    accounts: k.scopeAccounts?.length ? k.scopeAccounts : ["全部"],
    budget: k.quotaLimit != null ? `${k.quotaLimit} ${k.quotaUnit ?? ""} / ${k.quotaPeriod ?? ""}` : "不限",
    enabled: !k.revoked,
    created: k.createdAt ? new Date(k.createdAt).toLocaleDateString("zh-CN") : "—",
    revoked: k.revoked,
  };
}

export interface LogRowView {
  id: string;
  raw: GatewayLogEntry;
  scope: string;
  time: string;
  model: string;
  account: string;
  result: string;
  ok: boolean;
  latency: string;
  tags: string[];
  rule: string;
}

/* 容器选中的 store / gateway 切片类型，供各 Section 显式 props 使用（非 Context）。 */
type V4State = ReturnType<typeof useV4Store.getState>;
type GatewayState = ReturnType<typeof useGatewayStore.getState>;

export type GatewayStoreSlice = Pick<
  V4State,
  "addAudit" | "gwSub" | "logFilter" | "logPlatform" | "logQuery" | "set" | "tls" | "readonly" | "anno"
>;

export type GatewaySlice = Pick<
  GatewayState,
  | "models"
  | "logs"
  | "unifiedLogs"
  | "disabled"
  | "loading"
  | "loadAll"
  | "loadUnifiedLogs"
  | "setModelDisabled"
  | "refreshModels"
>;
