// WS-5：本文件由 src/lib/api.ts 按域机械拆分（agent）。函数体/签名/运行行为保持不变；
// 共享基础设施见 ./client.ts，对外统一由 src/lib/api.ts barrel 重导出。

import { type ProbeClass, call } from "./client";
import type { WiringModelInput, WiringTargetLegacy } from "@/lib/agent-wiring";



// ---------------------------------------------------------------------------
// 外部 Agent 会话监听（P15 · hook 安装面）
// ---------------------------------------------------------------------------
//
// ★ 这与悬浮窗的**只读红线不冲突**：那一条约束的是**窗口**（`companion_*`）。
//   本段改的是**上游客户端的配置文件**（装 / 卸 hook），必须是用户显式动作，
//   且默认关（`app_prefs.watch_agent_sessions = false`）。
//
// ★ 装 / 卸**不新造写入路径**：一律走 `client_settings` 的补丁 ——
//   它自带格式保持、写前备份、**进程守卫**（客户端在运行就拒写，会被它的内存态覆盖）。

/** 单个客户端的 hook 安装状态。 */
export interface AgentHookSlot {
  /** `client_settings` 的槽位键（如 `workbuddy-cn`）。 */
  slot: string;
  /** 会话来源 id（同时是 hook 命令 `--source` 的取值）。 */
  source: string;
  /** 该客户端**是否安装**（未安装的槽位不会被写配置）。 */
  clientInstalled: boolean;
  /**
   * 该客户端**是否正在运行**。
   *
   * ⚠️ 运行中改不了它的配置（进程守卫）⇒ 这一位为 `true` 时开启会失败，
   * 调用方必须提示用户「先退出客户端」，**不能只说一句失败**。
   */
  clientRunning: boolean;
  /** 是否已装了我们**至少一条** hook。 */
  installed: boolean;
  /** 已装了哪些事件（空数组 = 一条都没有）。 */
  events: string[];
  /** 装出去的那条命令（诊断用；取不到当前程序路径时为 `null`）。 */
  command: string | null;
}


/** hook 安装状态（**只读**）。 */
export interface AgentHookStatus {
  /** 用户偏好里的开关（**唯一事实来源**）。 */
  enabled: boolean;
  /** 接收端端口。 */
  port: number;
  slots: AgentHookSlot[];
}


/** 读取 hook 安装状态（**只读**）。 */
export function getAgentHookStatus(): Promise<AgentHookStatus> {
  return call<AgentHookStatus>("get_agent_hook_status");
}


/** 开启 / 关闭外部 Agent 会话监听的结果。 */
export interface AgentHookToggleResult {
  enabled: boolean;
  /** 真正改动的槽位。 */
  changed: Array<{ slot: string; ok: boolean }>;
  /**
   * 失败原因（**逐槽位**）。
   *
   * ★ 部分成功是常态（国内版装了、国际版没装，或某个客户端正在运行）——
   * 调用方必须把 `errors` 如实呈现，**不静默失败**。
   */
  errors: string[];
}


/**
 * 开启 / 关闭外部 Agent 会话监听。
 *
 * ⚠️ 开启会**往上游客户端 `settings.json` 写 hook 配置**（默认关，须用户显式同意）。
 */
export function setAgentHookEnabled(enabled: boolean): Promise<AgentHookToggleResult> {
  return call<AgentHookToggleResult>("set_agent_hook_enabled", { enabled });
}


// ---------------------------------------------------------------------------
// 方向 D · 客户端接入闭环（目标清单以后端 agent_wiring::TARGETS 为准）
// ---------------------------------------------------------------------------

/** 接入状态：已接入 / 漂移 / 未接入 / 解析失败（线串发布后不得改名）。 */
export type WiringVerifyStatus = "wired" | "drifted" | "not-wired" | "parse-failed";


/** 单条托管字段差异。 */
export interface WiringPlanEntry {
  key: string;
  current: unknown;
  desired: unknown;
  state: "same" | "changed" | "added" | "removed";
}


/** 单个目标的当前接入状态（漂移检测结果）。 */
export interface WiringTargetStatus {
  target: string;
  name: string;
  format: string;
  path: string;
  status: WiringVerifyStatus;
  fingerprint: string | null;
  appliedAt: unknown;
  driftEntries: WiringPlanEntry[];
  /** fail-closed：目标真实结构当前不可写（后端 verify 上报）。 */
  unsupported?: boolean;
  unsupportedReason?: string | null;
  /**
   * dsh 旧命名条目只读探测（core `verify_dsh` 的 `legacy` 报告子集；仅 dsh 目标返回）。
   * 前端据此决定清理入口显隐：仅 `detected === true` 时渲染。
   */
  legacy?: WiringTargetLegacy | null;
}


/** 预检计划报告（dry-run，不写文件）。 */
export interface WiringPlanReport {
  target: string;
  name: string;
  format: string;
  managedBlock: string;
  path: string;
  exists: boolean;
  parseOk: boolean;
  entries: WiringPlanEntry[];
  changed: boolean;
  fingerprint: string;
}


/** 接入写入结果。 */
export interface WiringApplyReport {
  target: string;
  name: string;
  path: string;
  changed: boolean;
  backupId: string | null;
  fingerprint: string;
  managedBlock: string;
}


/** 还原结果。 */
export interface WiringRestoreReport {
  target: string;
  restored: boolean;
  hadFile: boolean;
  backupId?: string;
  path: string;
}


/** 一次极小补全探测的结论。 */
export interface ProbeOutcome {
  class: ProbeClass;
  status: number | null;
  message: string;
  latencyMs: number;
}


/** 接入期望值（端点 / Key / 模型）。 */
export interface WiringDesiredInput {
  /** OpenAI 兼容 base（含 `/v1`）。 */
  baseUrl: string;
  /** 网关根地址（去掉 `/v1`，Anthropic 系客户端自己拼端点）。 */
  rootUrl: string;
  /** 本网关 Key。 */
  key: string;
  /** 示例 / 默认模型名。 */
  model: string;
  /** 可选多模型清单（camelCase，与 core WiringModel 对齐）；缺省回落单 model。 */
  models?: WiringModelInput[];
}


/** 读取接入目标的状态清单（目标清单以后端 agent_wiring::TARGETS 为准）。 */
export function getAgentWiringStatus(): Promise<{ targets: WiringTargetStatus[] }> {
  return call<{ targets: WiringTargetStatus[] }>("agent_wiring_status");
}


/** 只读预检：接入后会改哪些字段，不写文件。 */
export function planAgentWiring(
  target: string,
  desired: WiringDesiredInput,
): Promise<WiringPlanReport> {
  return call<WiringPlanReport>("agent_wiring_plan", { target, ...desired });
}


/** 执行接入（先备份 → 写入 → 回读校验 → 失败回滚）。 */
export function applyAgentWiring(
  target: string,
  desired: WiringDesiredInput,
): Promise<WiringApplyReport> {
  return call<WiringApplyReport>("agent_wiring_apply", { target, ...desired });
}


/** 剔除本工具托管块，还原到接入前状态。 */
export function restoreAgentWiring(target: string): Promise<WiringRestoreReport> {
  return call<WiringRestoreReport>("agent_wiring_restore", { target });
}


/** 一次极小补全探测，归类四类错误。 */
export function testAgentWiring(
  rootUrl: string,
  key: string,
  model: string,
): Promise<ProbeOutcome> {
  return call<ProbeOutcome>("agent_wiring_test", { rootUrl, key, model });
}


/** dsh 旧命名条目清理范围（routes 旧路由 / refs 旧凭据引用 / env 旧环境变量）。 */
export interface WiringLegacyCleanupInput {
  /** 旧 buddy 路由（各 profile 目录下 cordis.patch.yml 中的 provider 节点）。 */
  routes?: boolean;
  /** 旧凭据引用（.credentials.yaml 的 BUDDY_SWITCH_API_KEY / BUDDY_API_KEY）。 */
  refs?: boolean;
  /** 旧 .env 引用。 */
  env?: boolean;
}


/** 显式清理 dsh 旧命名条目的结果（core `cleanup_legacy` 返回，字段名与 Rust 逐字对齐）。 */
export interface WiringLegacyCleanupReport {
  target: string;
  name: string;
  /**
   * core 幂等口径：无旧条目时也返回 `true`（`removedCount = 0`，未写任何文件）。
   * 调用方不能只看 `cleaned` 就宣称「清理成功 N 项」，必须结合 `removedCount`。
   */
  cleaned: boolean;
  removed: {
    /** 被清理的旧路由所在 profile 名列表。 */
    routes: string[];
    /** 被清理的旧凭据 ref 键名列表。 */
    refs: string[];
    /** 被清理的旧 .env 键名列表。 */
    env: string[];
  };
  /** 实际删除的条目总数（routes + refs + env）；0 表示幂等空操作。 */
  removedCount: number;
}


/**
 * 显式清理 dsh 旧命名条目（v17，仅 dsh；桌面命令 `agent_wiring_cleanup_legacy`）。
 *
 * 与默认 apply 的区别：apply 只在「旧-only」时自动改名迁移，新旧并存默认不删、
 * 只在 `legacy` 报告里提示；本 wrapper 是用户显式二次确认后的清理入口，
 * 默认 routes/refs/env 三类全清，可传 `false` 收窄范围。
 * 写前备份 / 回读校验 / 失败回滚由 core 保证；不触碰新 `buddy-switch` 托管条目
 * 与 `.credentials.yaml` 的 `records:` OAuth grant。
 */
export function agentWiringCleanupLegacy(
  target: string,
  scope: WiringLegacyCleanupInput = {},
): Promise<WiringLegacyCleanupReport> {
  return call<WiringLegacyCleanupReport>("agent_wiring_cleanup_legacy", {
    target,
    ...scope,
  });
}
