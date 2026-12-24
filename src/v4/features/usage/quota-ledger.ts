// 额度页重设计的「账本」模型 —— 对应 docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md §1.3 / §3.1。
//
// 页面上流通 5 本互不相通的账（L1 WB 积分 / L2 统一 Token / L3 会话用量 /
// L4 网关流水 / L5 独立账本）。本模块只回答两件事：
//   1. 每本账叫什么、单位是什么、数据源 / 覆盖对象 / 口径一句话（账本覆盖条 chip 与 KPI 小签用）；
//   2. 选中某个 Agent 时命中哪几本账（未命中的账本不展示、不相加）。
//
// 纯数据 / 纯函数，无 React / api 依赖，vitest 直接覆盖。

import { getAgentPlugin } from "../plugins/agent-plugins";

export type QuotaLedgerId = "credit" | "token" | "session" | "gateway" | "independent";

export interface QuotaLedgerMeta {
  id: QuotaLedgerId;
  /** 账本全名（覆盖条 chip / 口径说明）。 */
  name: string;
  /** 账本小签文案（KPI 卡上贴着数字的那个，≤ 6 字）。 */
  tag: string;
  /** 单位（积分 / Token / USD …）；一个数字只有一个单位。 */
  unit: string;
  /** 数据源一句话。 */
  source: string;
  /** 覆盖对象。 */
  covers: string;
  /** 口径一句话（点开覆盖条 chip 看）。 */
  note: string;
}

export const QUOTA_LEDGERS: Record<QuotaLedgerId, QuotaLedgerMeta> = {
  credit: {
    id: "credit",
    name: "WB 积分账本",
    tag: "WB 积分",
    unit: "积分",
    source: "get_credit_statistics（本地观察 + 官方用量）",
    covers: "WorkBuddy 账号池（国内 + 海外）",
    note: "只统计 WorkBuddy 账号池的积分；本地观察与官方用量是同一本账的两种口径，二选一显示来源，不相加。",
  },
  token: {
    id: "token",
    name: "统一 Token 账本",
    tag: "统一 Token",
    unit: "Token",
    source: "get_token_statistics（近 7 天）",
    covers: "WorkBuddy / Trae（+ CodeBuddy CLI / IDE）",
    note: "按请求上报的 Token 汇总，仅参考；不与会话用量账本（USD）换算或比较。",
  },
  session: {
    id: "session",
    name: "会话用量账本",
    tag: "会话用量",
    unit: "USD",
    source: "usage_stats_*（扫描本机 CLI 会话日志）",
    covers: "Claude Code / Codex / OpenCode / Gemini 本机 CLI",
    note: "按模型定价把 Token 折算成 USD；只覆盖本机会话日志，不含网关流水，也不含积分。",
  },
  gateway: {
    id: "gateway",
    name: "网关流水账本",
    tag: "网关流水",
    unit: "Token / 积分",
    source: "gateway_usage/<日期>.jsonl",
    covers: "WorkBuddy / Trae / Qoder 统一网关请求",
    note: "统一网关记下的请求流水；本期只进「用量 › 明细 › 质量」子页签，不并入会话用量账本的成本。",
  },
  independent: {
    id: "independent",
    name: "独立账本",
    tag: "独立账本",
    unit: "额度 / 积分",
    source: "账号 raw.remaining 最新采样",
    covers: "豆包 / Loomy / 小浣熊",
    note: "各平台自己的余额，不进统一 Token 账本，也不进会话用量账本。",
  },
};

/** 覆盖条 chip 的固定顺序（与 §1.3 五本账表一致）。 */
export const QUOTA_LEDGER_ORDER: QuotaLedgerId[] = ["credit", "token", "session", "gateway", "independent"];

/**
 * 当前选中的 Agent 属于哪一类（决定「额度」tab 的分支渲染与账本命中）：
 * - all：全部 Agent；credit：WorkBuddy；gateway：Trae / Qoder；
 * - independent：豆包 / Loomy / 小浣熊；
 * - session：接入 / 用量型且后端有 appType 映射；
 * - session-unmapped：接入 / 用量型但后端没有用量扫描器（kimi / zcode 等）。
 */
export type QuotaLedgerKind = "all" | "credit" | "gateway" | "independent" | "session" | "session-unmapped";

const INDEPENDENT_AGENT_IDS = ["doubao", "loomy", "raccoon"];

export function quotaLedgerKind(agentId: string | null | undefined): QuotaLedgerKind {
  if (!agentId || agentId === "all") return "all";
  if (agentId === "workbuddy") return "credit";
  if (agentId === "trae" || agentId === "qoder") return "gateway";
  if (INDEPENDENT_AGENT_IDS.includes(agentId)) return "independent";
  const plugin = getAgentPlugin(agentId);
  if (plugin?.kind === "client") return plugin.appType ? "session" : "session-unmapped";
  return "session-unmapped";
}

/**
 * 选中某 Agent 时命中的账本（覆盖条只列这些 chip）。
 * - 全部：五本全列；
 * - WorkBuddy：积分 + Token + 网关流水；
 * - Trae：Token + 网关流水；Qoder：网关流水（统一 Token 账本的 sources 不含 Qoder）；
 * - 独立账本型：独立账本；client：会话用量；无 appType 的 client：一本都不命中。
 */
export function ledgersForAgent(agentId: string | null | undefined): QuotaLedgerId[] {
  switch (quotaLedgerKind(agentId)) {
    case "all":
      return [...QUOTA_LEDGER_ORDER];
    case "credit":
      return ["credit", "token", "gateway"];
    case "gateway":
      return agentId === "trae" ? ["token", "gateway"] : ["gateway"];
    case "independent":
      return ["independent"];
    case "session":
      return ["session"];
    default:
      return [];
  }
}

/** 覆盖条右侧那句「不相加 / 各自口径」的说明（随选中 Agent 变）。 */
export function coverageNote(agentId: string | null | undefined): string {
  switch (quotaLedgerKind(agentId)) {
    case "all":
      return "各账本由不同数据源产生，不相加";
    case "credit":
      return "WorkBuddy 的积分 / Token / 网关流水分属三本账，不相加";
    case "gateway":
      return "网关流量记在网关流水账本，不进入会话用量账本";
    case "independent":
      return "独立账本只记录该平台自己的余额，不进统一账本";
    case "session":
      return "会话用量账本只统计本机会话日志（USD）";
    default:
      return "该 Agent 暂未接入用量账本映射";
  }
}

/** 选中 Agent 未命中任何账本时的去向提示（覆盖条下方一行）。 */
export function unmappedAgentNote(agentName: string): string {
  return `${agentName} 暂未接入用量账本映射：它的请求可在网关请求日志里按 Agent 查看。`;
}

/**
 * 用量 tab 的「网关流量不在这本账里」说明（WorkBuddy / Trae / Qoder 选中时）。
 * 不再假装 appType="all" 拉全量会话用量。
 */
export function gatewayUsageNotice(agentName: string): string {
  return `${agentName} 是网关平台 Agent：它的模型请求记在网关流水账本，不进入会话用量账本（本机会话日志）。`;
}

/** 质量账本 / 覆盖条里「两源分列」口径的一句话。 */
export const QUALITY_SPLIT_NOTE =
  "会话记录与网关流水来自两个独立数据源（无共享请求 id，无法去重）：分列显示，合计只给区间，不相加。";