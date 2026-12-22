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
  /** 2API 真实状态：`ready`（已接通）/ `planned`（适配位，转发待接线）。 */
  status: "ready" | "planned";
  running: boolean;
  port: number | null;
  /** 监听回环地址（含端口），未启动为 null。 */
  addr: string | null;
  baseUrl: string | null;
  protocol: UpstreamProtocol | null;
  models: string[];
  /** 监听 / 规划失败的真实原因（无则 null）。 */
  error?: string | null;
  loginable?: boolean;
  api2?: boolean;
  api2Status?: "ready" | "planned" | null;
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
