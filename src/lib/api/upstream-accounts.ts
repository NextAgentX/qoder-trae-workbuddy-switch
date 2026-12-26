// v14 W9：跨 Agent 账号 / 2API / 签到统一适配包装层。
//
// 职责：把图2 的 10 个客户端 Agent 与既有 6 个账号型统一成「可登录账号 + 可转 2API 上游 +
// （有协议的）可签到」的适配位。上游协议 / 端点口径对齐 magpie `internal/provider/*.go` 与
// cc-switch 参考实现；本机注册表事实来源在 `src/v4/features/plugins/agent-plugins.ts`，
// Rust 侧镜像见 `buddy_switch_core::modules::upstream_providers`。
//
// 纪律：
// - 新命令在此文件内直连，不改动 `src/lib/api.ts` barrel（PLAN §0.5）；
// - 演示模式走本地桩数据，不抛 demoUnavailable；真实模式调用 Tauri 命令，
//   后端尚未接线的命令会在运行时返回明确错误（前端不伪造成功）。

import { demoModeEnabled } from "../demo-mode";
import { call } from "./client";
import { demoAccountsAuth } from "@/lib/demo/accounts-auth";
import {
  AGENT_PLUGINS,
  type AgentPlugin,
  type LoginKind,
  type UpstreamProtocol,
} from "@/v4/features/plugins/agent-plugins";

/** 上游账号 / 2API 适配位摘要（不含任何凭据）。 */
export interface UpstreamProviderSummary {
  id: string;
  name: string;
  kind: AgentPlugin["kind"];
  loginable: boolean;
  loginKinds: LoginKind[];
  /** 可转换为 2API 上游。 */
  api2: boolean;
  upstreamProtocol: UpstreamProtocol | null;
  upstreamBase: string | null;
  /** 是否存在真实可调度签到。 */
  checkin: boolean;
  checkinEndpoint: string | null;
  accountScopes: string[];
}

function summaryOf(agent: AgentPlugin): UpstreamProviderSummary {
  return {
    id: agent.id,
    name: agent.name,
    kind: agent.kind,
    loginable: agent.loginable,
    loginKinds: agent.loginKinds,
    api2: agent.api2,
    upstreamProtocol: agent.upstreamProtocol,
    upstreamBase: agent.upstreamBase,
    checkin: agent.checkin,
    checkinEndpoint: agent.checkinEndpoint,
    accountScopes: agent.accountScopes,
  };
}

/** 全部适配位（演示模式与真实模式同一份注册表；真实模式可由后端按区域覆盖）。 */
export function listUpstreamProviders(): Promise<UpstreamProviderSummary[]> {
  if (demoModeEnabled) {
    return Promise.resolve(AGENT_PLUGINS.map(summaryOf));
  }
  return call<{ providers: UpstreamProviderSummary[] }>("upstream_provider_list").then(
    (r) => r.providers ?? AGENT_PLUGINS.map(summaryOf),
  );
}

/** 手动导入凭据入参（token / cookie / API Key；refresh 可选）。 */
export interface UpstreamAccountInput {
  agentId: string;
  scope: string;
  name: string;
  credential: string;
  refreshCredential?: string;
  note?: string;
  /** 路由权重（1..=100，可选；`weight` 选号策略使用）。 */
  weight?: number;
}

/** 手动导入一个上游账号（设备码 / OAuth / CLI 流程未落地时的兜底入口）。 */
export function addUpstreamAccount(input: UpstreamAccountInput): Promise<{ id: string }> {
  if (demoModeEnabled) {
    return Promise.resolve({ id: `demo-upstream-${input.agentId}-${Date.now()}` });
  }
  return call<{ id: string }>("upstream_manual_add", { ...input } as Record<string, unknown>);
}

/** 签到结果（与 magpie WorkBuddyCheckin 结果口径对齐）。 */
export interface UpstreamCheckinResult {
  status: "claimed" | "done" | "failed" | "inactive" | "ineligible" | "auth" | "unknown";
  message: string;
  reward: number | null;
  streak: number | null;
}

/** 对指定账号执行一次签到（手动触发；自动调度由既有 schedule 通道挂载）。 */
export function runUpstreamCheckin(
  input: { agentId: string; accountId: string },
): Promise<UpstreamCheckinResult> {
  if (demoModeEnabled) {
    return Promise.resolve({
      status: "done",
      message: "演示模式：签到状态为本地桩数据",
      reward: null,
      streak: null,
    });
  }
  return call<UpstreamCheckinResult>("upstream_checkin", input);
}

/** 2API 专用端口 / 网关状态（复用外部账号专用端口与统一网关 namespace 机制）。 */
export interface UpstreamGatewayStatus {
  agentId: string;
  /** 2API 真实状态：`ready`（已接通）/ `planned`（适配位，转发待接线）/ `config`（按本地 CLI 配置或显式覆盖发现 base）。 */
  status: "ready" | "planned" | "config";
  running: boolean;
  port: number | null;
  /** 监听回环地址（含端口），未启动为 null。 */
  addr: string | null;
  baseUrl: string | null;
  protocol: UpstreamProtocol | null;
  models: string[];
  /** 监听 / 规划失败的真实原因（无则 null）。 */
  error?: string | null;
  /** planned 适配位不可接线的源码证据 / 替代路径（仅 planned 有值）。 */
  plannedEvidence?: string | null;
  /** config 位本地配置发现规则 / 支持协议 / 跳过原因（仅 config 有值）。 */
  configEvidence?: string | null;
  alternative?: string | null;
  loginable?: boolean;
  api2?: boolean;
  api2Status?: "ready" | "planned" | "config" | null;
  checkin?: boolean;
  checkinStatus?: "ready" | "planned" | null;
}

/** 查询某 Agent 账号对应的 2API 专用端口状态（未启动时 running=false）。 */
export function getUpstreamGatewayStatus(agentId: string): Promise<UpstreamGatewayStatus> {
  const agent = AGENT_PLUGINS.find((p) => p.id === agentId);
  const stub: UpstreamGatewayStatus = {
    agentId,
    status: agent?.api2Status ?? "planned",
    running: false,
    port: agent?.port ?? null,
    addr: null,
    baseUrl: agent?.upstreamBase ?? null,
    protocol: agent?.upstreamProtocol ?? null,
    models: [],
    error: null,
    loginable: agent?.loginable,
    api2: agent?.api2,
    api2Status: agent?.api2Status ?? null,
    checkin: agent?.checkin,
    checkinStatus: agent?.checkinStatus ?? null,
  };
  if (demoModeEnabled) return Promise.resolve(stub);
  return call<UpstreamGatewayStatus>("upstream_gateway_status", { agentId })
    .then((r) => ({ ...stub, ...r }))
    .catch(() => stub);
}

/** 账本内单条上游账号（脱敏：不含任何凭据）。 */
export interface UpstreamAccountSummary {
  id: string;
  agentId: string;
  scope: string;
  name: string;
  note: string;
  /** false = 已被手动停用（不参与 2API 上游与签到）。 */
  enabled: boolean;
  createdAt: number;
  updatedAt: number;
  lastError: string | null;
  /** 路由权重（1..=100；null/缺省 = 默认权重）。 */
  weight?: number | null;
}

/** 列出账本内全部上游账号（脱敏；演示模式返回空列表，不造假账号）。 */
export function listUpstreamAccounts(): Promise<UpstreamAccountSummary[]> {
  if (demoModeEnabled) return Promise.resolve([]);
  return call<{ accounts: UpstreamAccountSummary[] }>("upstream_account_list").then(
    (r) => r.accounts ?? [],
  );
}

/** 彻底删除一条账本账号（删除即移除，不进回收站）。 */
export function deleteUpstreamAccount(accountId: string): Promise<{ ok: boolean }> {
  if (demoModeEnabled) return Promise.resolve({ ok: true });
  return call<{ ok: boolean }>("upstream_account_delete", { accountId });
}

/** 禁用 / 启用一条上游账号（停用后不参与 2API 上游与签到）。 */
export function setUpstreamAccountDisabled(
  accountId: string,
  disabled: boolean,
): Promise<{ ok: boolean; enabled: boolean }> {
  if (demoModeEnabled) return Promise.resolve({ ok: true, enabled: !disabled });
  return call<{ ok: boolean; enabled: boolean }>("upstream_account_set_disabled", {
    accountId,
    disabled,
  });
}

/** 更新一条上游账号的路由权重（`weight` 为 null = 清除恢复默认权重）。 */
export function updateUpstreamAccountWeight(
  accountId: string,
  weight: number | null,
): Promise<{ ok: boolean; id: string; weight: number | null }> {
  if (demoModeEnabled) {
    return Promise.resolve({ ok: true, id: accountId, weight });
  }
  return call<{ ok: boolean; id: string; weight: number | null }>(
    "upstream_account_update_weight",
    { accountId, weight },
  );
}

/** 单条批量权重更新入参（`weight` 为 null = 清除恢复默认权重）。 */
export interface UpstreamWeightUpdate {
  id: string;
  weight: number | null;
}

/** 批量权重更新结果条目（按输入顺序返回）。 */
export interface UpstreamWeightUpdatedEntry {
  id: string;
  weight: number | null;
}

/** 原子批量更新多条上游账号路由权重；任一校验失败整体不落盘、不部分改值。 */
export function updateUpstreamAccountWeights(
  updates: UpstreamWeightUpdate[],
): Promise<{ ok: boolean; updated: UpstreamWeightUpdatedEntry[] }> {
  if (demoModeEnabled) {
    return Promise.resolve({
      ok: true,
      updated: updates.map((u) => ({ id: u.id, weight: u.weight })),
    });
  }
  return call<{ ok: boolean; updated: UpstreamWeightUpdatedEntry[] }>(
    "upstream_accounts_update_weights",
    { updates },
  );
}

/** 设备码发起结果（对齐后端 DeviceStart；camelCase）。 */
export interface DeviceStart {
  deviceCode: string;
  userCode: string;
  verificationUri: string;
  verificationUriComplete: string | null;
  expiresIn: number;
  interval: number;
}

/** 设备码轮询结果（对齐后端 DevicePoll）。 */
export interface DevicePoll {
  status: "pending" | "authorized" | "expired" | "denied" | "failed";
  accessToken: string | null;
  message: string;
}

/** 发起可自跑设备流的登录（当前仅 GitHub Copilot）。 */
export function startDeviceLogin(agentId: string): Promise<DeviceStart> {
  if (demoModeEnabled) {
    return Promise.resolve({
      deviceCode: "demo-device-code",
      userCode: "DEMO-1234",
      verificationUri: "https://github.com/login/device",
      verificationUriComplete: null,
      expiresIn: 900,
      interval: 5,
    });
  }
  return call<DeviceStart>("upstream_device_start", { agentId });
}

/** 轮询设备码令牌；授权成功后由后端落本机账本。 */
export function pollDeviceLogin(agentId: string, deviceCode: string): Promise<DevicePoll> {
  if (demoModeEnabled) {
    return Promise.resolve({
      status: "authorized",
      accessToken: "demo-ghu-token",
      message: "演示模式：已授权",
    });
  }
  return call<DevicePoll>("upstream_device_poll", { agentId, deviceCode });
}

// ---------------------------------------------------------------------------
// 授权中心 P0 · 跨 Agent 账号族（accounts_*）
// ---------------------------------------------------------------------------

/** 凭据来源类型。 */
export type CredentialKind = "manual" | "api-key" | "oauth" | "snapshot";

/** 账号身份摘要（脱敏：不含凭据）。 */
export interface AccountIdentity {
  login: string | null;
  plan: string | null;
  org: string | null;
  edition: string | null;
}

/** 限额窗口（按周 / 按日等）。 */
export interface AccountQuotaWindow {
  id: string;
  used?: number | null;
  limit?: number | null;
  resetAt?: number | null;
}

/** 账号额度 / 积分快照。 */
export interface AccountQuota {
  plan?: string | null;
  windows?: AccountQuotaWindow[];
  credits?: {
    balance?: number | null;
    used?: number | null;
    remaining?: number | null;
    unlimited?: boolean;
    resetCredits?: number | null;
  } | null;
  balance?: number | null;
  fetchedAt?: number | null;
  source?: string | null;
}

/** 单条账号视图（脱敏：不含任何凭据）。 */
export interface AccountView {
  id: string;
  agentId: string;
  credentialKind: CredentialKind;
  identity: AccountIdentity;
  default: boolean;
  inUse: boolean;
  nativeSlot: string | null;
  needsRelogin: boolean;
  expiresAt: number | null;
  quota: AccountQuota | null;
  hasSecret: boolean;
}

/** 某 Agent 的账号容量统计。 */
export interface AgentAccountsCapacity {
  total: number;
  enabled: number;
  needsRelogin: number;
  defaultAccountId: string | null;
}

/** 账号分组投影（平台 / 外部 / 账本 / 授权位）。 */
export interface AgentAccountsSections {
  platform?: Record<string, unknown>;
  external?: Record<string, unknown>;
  ledger?: Record<string, unknown>;
  auth?: Record<string, unknown>;
}

/** 单 Agent 的账号视图。 */
export interface AgentAccountsView {
  agentId: string;
  capacity: AgentAccountsCapacity;
  sections: AgentAccountsSections;
  accounts: AccountView[];
}

/** 全部 Agent 的账号总览。 */
export interface AgentAccountsOverview {
  agents: AgentAccountsView[];
}

/** 登录流发起结果。 */
export interface LoginStartResult {
  flowId: string;
  kind: "device" | "browser" | "paste" | "cli" | "snapshot";
  url?: string | null;
  userCode?: string | null;
  verifyUrl?: string | null;
  expiresAt?: number | null;
}

/** 登录流轮询 / 提交结果。 */
export interface LoginPollResult {
  status: "pending" | "done" | "error" | "expired";
  accountId?: string | null;
  error?: string | null;
}

/** 删除影响评估（删除前预览）。 */
export interface RemoveImpact {
  isDefault: boolean;
  inUse: boolean;
  providerRefs: string[];
  agentBindings: string[];
  keyScopes: string[];
}

/** 删除预览结果。 */
export interface RemovePreviewResult {
  impact: RemoveImpact;
}

/** 全部 Agent 的账号总览（可按 agentId 过滤）。 */
export function accountsOverview(agentId?: string): Promise<AgentAccountsOverview> {
  if (demoModeEnabled) {
    return Promise.resolve(
      demoAccountsAuth("accounts_overview", { agentId }) as AgentAccountsOverview,
    );
  }
  return call<AgentAccountsOverview>("accounts_overview", { agentId });
}

/** 发起一条登录流（设备码 / 浏览器 / 粘贴 / CLI / 快照）。 */
export function accountsLoginStart(input: {
  agentId: string;
  method: string;
  options?: Record<string, unknown>;
}): Promise<LoginStartResult> {
  if (demoModeEnabled) {
    return Promise.resolve(
      demoAccountsAuth("accounts_login_start", {
        agentId: input.agentId,
        method: input.method,
        options: input.options,
      }) as LoginStartResult,
    );
  }
  return call<LoginStartResult>("accounts_login_start", {
    agentId: input.agentId,
    method: input.method,
    options: input.options,
  });
}

/** 轮询一条登录流的授权状态。 */
export function accountsLoginPoll(flowId: string): Promise<LoginPollResult> {
  if (demoModeEnabled) {
    return Promise.resolve(
      demoAccountsAuth("accounts_login_poll", { flowId }) as LoginPollResult,
    );
  }
  return call<LoginPollResult>("accounts_login_poll", { flowId });
}

/** 提交设备码 / 回调 URL 完成登录流。 */
export function accountsLoginSubmit(flowId: string, codeOrUrl: string): Promise<LoginPollResult> {
  if (demoModeEnabled) {
    return Promise.resolve(
      demoAccountsAuth("accounts_login_submit", { flowId, codeOrUrl }) as LoginPollResult,
    );
  }
  return call<LoginPollResult>("accounts_login_submit", { flowId, codeOrUrl });
}

/** 取消一条进行中的登录流。 */
export function accountsLoginCancel(flowId: string): Promise<{ ok: boolean }> {
  if (demoModeEnabled) {
    return Promise.resolve(
      demoAccountsAuth("accounts_login_cancel", { flowId }) as { ok: boolean },
    );
  }
  return call<{ ok: boolean }>("accounts_login_cancel", { flowId });
}

/** 从本机客户端采集一条已登录账号入账本。 */
export function accountsCollect(agentId: string): Promise<{ accountId: string }> {
  if (demoModeEnabled) {
    return Promise.resolve(
      demoAccountsAuth("accounts_collect", { agentId }) as { accountId: string },
    );
  }
  return call<{ accountId: string }>("accounts_collect", { agentId });
}

/** 把某 Agent 下指定账号设为默认账号。 */
export function accountsSetDefault(agentId: string, accountId: string): Promise<{ ok: boolean }> {
  if (demoModeEnabled) {
    return Promise.resolve(
      demoAccountsAuth("accounts_set_default", { agentId, accountId }) as { ok: boolean },
    );
  }
  return call<{ ok: boolean }>("accounts_set_default", { agentId, accountId });
}

/** 把指定账号切换进对应客户端（可能需要重启客户端进程）。 */
export function accountsSwitchApp(
  agentId: string,
  accountId: string,
): Promise<{ ok: boolean; requiresRestart: boolean; appRunning?: boolean }> {
  if (demoModeEnabled) {
    return Promise.resolve(
      demoAccountsAuth("accounts_switch_app", { agentId, accountId }) as {
        ok: boolean;
        requiresRestart: boolean;
        appRunning?: boolean;
      },
    );
  }
  return call<{ ok: boolean; requiresRestart: boolean; appRunning?: boolean }>(
    "accounts_switch_app",
    { agentId, accountId },
  );
}

/** 对一条既有账号重新发起登录（凭据失效时刷新授权）。 */
export function accountsRelogin(accountId: string): Promise<LoginStartResult> {
  if (demoModeEnabled) {
    return Promise.resolve(
      demoAccountsAuth("accounts_relogin", { accountId }) as LoginStartResult,
    );
  }
  return call<LoginStartResult>("accounts_relogin", { accountId });
}

/** 删除前预览：评估一条账号被删除后的影响面。 */
export function accountsRemovePreview(accountId: string): Promise<RemovePreviewResult> {
  if (demoModeEnabled) {
    return Promise.resolve(
      demoAccountsAuth("accounts_remove_preview", { accountId }) as RemovePreviewResult,
    );
  }
  return call<RemovePreviewResult>("accounts_remove_preview", { accountId });
}

/** 彻底删除一条账号。 */
export function accountsRemove(accountId: string): Promise<{ ok: boolean }> {
  if (demoModeEnabled) {
    return Promise.resolve(demoAccountsAuth("accounts_remove", { accountId }) as { ok: boolean });
  }
  return call<{ ok: boolean }>("accounts_remove", { accountId });
}

/** 刷新账号额度 / 积分快照（可按账号 / Agent / 全量刷新）。 */
export function accountsQuotaRefresh(input?: {
  accountId?: string;
  agentId?: string;
  all?: boolean;
}): Promise<{ refreshed: number }> {
  if (demoModeEnabled) {
    return Promise.resolve(
      demoAccountsAuth("accounts_quota_refresh", {
        accountId: input?.accountId,
        agentId: input?.agentId,
        all: input?.all,
      }) as { refreshed: number },
    );
  }
  return call<{ refreshed: number }>("accounts_quota_refresh", {
    accountId: input?.accountId,
    agentId: input?.agentId,
    all: input?.all,
  });
}

/** 在本机终端中打开指定账号对应的客户端会话。 */
export function accountsOpenTerminal(accountId: string): Promise<{ ok: boolean }> {
  if (demoModeEnabled) {
    return Promise.resolve(
      demoAccountsAuth("accounts_open_terminal", { accountId }) as { ok: boolean },
    );
  }
  return call<{ ok: boolean }>("accounts_open_terminal", { accountId });
}
