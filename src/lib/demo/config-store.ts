// 第四轮 B4：Config 页 MCP 中心 + 客户端接入（agent_wiring）demo 内存态实现。
// 上一轮的只读 builder 与本轮三个写 mock（apply_mcp_sync / agent_wiring_apply /
// agent_wiring_restore）统一收敛到本域 store：模块级可变状态 + 懒初始化，
// get 类 builder 返回深拷贝快照，apply/restore 只改内存态，不触真实文件 / 网络。
// 导出名经 shared.ts 与 gateway/plugins 域 barrel 再导出，screenshot-demo 导入路径不变。
import type { McpApplyResult, McpPlanChange, McpServersView, McpServer, McpSyncPlan, McpTargetStatus } from "../api/gateway";
import type { McpProbeResult } from "../api/config-center";
import type {
  ProbeOutcome,
  WiringApplyReport,
  WiringPlanReport,
  WiringRestoreReport,
  WiringTargetStatus,
} from "../api/agent";
import type { LocalProfileSnapshot, ProjectLocalProfileSnapshot } from "../api/policies";
import { WIRING_TARGETS, wiringTargetMeta } from "../agent-wiring";
import { demoV4Policies } from "./policies-store";
import { demoPersistGet, demoPersistSet, demoPersistRemove, DEMO_PERSIST_KEYS } from "./_persist";

const clone = <T>(value: T): T => JSON.parse(JSON.stringify(value)) as T;

/* 第六轮：config-store（MCP / agent_wiring）写状态持久化；真实模式 _persist 自动 no-op。 */
function hydrateConfigStore(): { mcp: DemoMcpState; wiring: DemoWiringState } {
  const fallback = {
    mcp: { servers: initialMcpServers(), targets: initialMcpTargets() },
    wiring: { targets: initialWiringTargets() },
  };
  const persisted = demoPersistGet<{ mcp?: DemoMcpState; wiring?: DemoWiringState } | null>(
    DEMO_PERSIST_KEYS.configStore,
    null,
  );
  const mcp =
    persisted?.mcp && Array.isArray(persisted.mcp.servers) && Array.isArray(persisted.mcp.targets)
      ? persisted.mcp
      : fallback.mcp;
  const wiring =
    persisted?.wiring && Array.isArray(persisted.wiring.targets) ? persisted.wiring : fallback.wiring;
  return { mcp, wiring };
}
const initialConfigStore = hydrateConfigStore();
function persistConfigStore(): void {
  demoPersistSet(DEMO_PERSIST_KEYS.configStore, { mcp: demoMcpState, wiring: demoWiringState });
}

/* ─────────────────────────── MCP 中心 ─────────────────────────── */

function initialMcpTargets(): McpTargetStatus[] {
  return [
    { target: "claude-code", label: "Claude Code", path: "~/.claude.json", exists: true, status: "not-wired", managedIds: [] },
    { target: "codex", label: "Codex", path: "~/.codex/config.toml", exists: false, status: "not-wired", managedIds: [] },
    { target: "opencode", label: "OpenCode", path: "~/.config/opencode/opencode.json", exists: false, status: "not-wired", managedIds: [] },
  ];
}

function initialMcpServers(): McpServersView["servers"] {
  return [
    {
      id: "demo-mcp-filesystem",
      name: "本地文件系统（演示）",
      description: "demo 只读 MCP 服务器样本，不启动真实进程",
      transport: "stdio",
      command: "npx",
      args: ["-y", "@modelcontextprotocol/server-filesystem", "D:\\_03_WorkBuddy\\workbuddy-switch"],
      env: {},
      url: "",
      headers: {},
      enabled: true,
      createdAt: "2026-12-20T00:00:00.000Z",
      updatedAt: "2026-12-20T00:00:00.000Z",
    },
  ];
}

interface DemoMcpState {
  servers: McpServersView["servers"];
  targets: McpTargetStatus[];
}

let demoMcpState: DemoMcpState = initialConfigStore.mcp;

/** get_mcp_servers：返回当前内存态快照（apply_mcp_sync 后对应 target 变 wired）。 */
export function demoMcpServersView(): McpServersView {
  return clone(demoMcpState);
}

/** apply_mcp_sync：把 server_ids 写入目标视图（demo 内存态模拟，不写真实客户端配置）。 */
export function demoApplyMcpSync(target?: string, serverIds?: string[]): { ok: boolean; result: McpApplyResult } {
  const t = typeof target === "string" && target.length > 0 ? target : "claude-code";
  const ids = Array.isArray(serverIds) ? serverIds.filter((id): id is string => typeof id === "string") : [];
  let targetState = demoMcpState.targets.find((x) => x.target === t);
  if (!targetState) {
    targetState = { target: t, label: t, path: `~/.config/${t}/mcp.json`, exists: true, status: "not-wired", managedIds: [] };
    demoMcpState.targets.push(targetState);
  }
  targetState.exists = true;
  targetState.status = "wired";
  targetState.managedIds = ids;
  targetState.appliedAt = new Date().toISOString();
  persistConfigStore();
  const result: McpApplyResult = {
    ok: true,
    target: t,
    path: targetState.path,
    applied: ids,
    removed: [],
    status: "wired",
  };
  return { ok: true, result };
}

/**
 * plan_mcp_sync：只读 dry-run 预检夹具（不写盘、不触真实客户端配置）。
 * 形状对齐 core `mcp::plan_mcp_sync` 的 `{ plan: McpSyncPlan }`；
 * 目标当前 wired 时变更动作给 `unchanged`，否则给 `add`；serverIds 缺省取当前启用服务器。
 * 空参（screenshot smoke 以 {} 调用）安全：回退默认目标与启用服务器。
 */
export function demoPlanMcpSync(target?: string, serverIds?: string[]): { plan: McpSyncPlan } {
  const t = typeof target === "string" && target.length > 0 ? target : "claude-code";
  const requested = Array.isArray(serverIds)
    ? serverIds.filter((id): id is string => typeof id === "string" && id.length > 0)
    : [];
  const ids = requested.length > 0
    ? requested
    : demoMcpState.servers.filter((s) => s.enabled).map((s) => s.id);
  const targetState = demoMcpState.targets.find((x) => x.target === t);
  const wired = targetState?.status === "wired";
  const path = targetState?.path ?? `~/.config/${t}/mcp.json`;
  const changes: McpPlanChange[] = ids.map((serverId) => ({
    serverId,
    action: wired ? "unchanged" : "add",
    externalConflict: false,
  }));
  const plan: McpSyncPlan = {
    target: t,
    path,
    changes,
    warnings: [],
  };
  return { plan };
}

/**
 * probe_mcp_server：只读探测夹具。真实 core 仅做配置校验 + TCP 可达性
 * （stdio 解析命令路径；http/sse 做 TcpStream connect；**不 spawn 进程、不做 MCP initialize 握手**）。
 * demo 不触真实网络 / 进程，恒返回模拟可达结论，形状对齐 core `mcp::McpProbeResult`（camelCase）。
 * 入参缺省（smoke 空参）时回退内存态首个服务器，保证不抛。
 */
export function demoProbeMcpServer(server?: unknown): McpProbeResult {
  const fallback = demoMcpState.servers[0];
  const candidate = (server && typeof server === "object" ? server : fallback) as Partial<McpServer> | undefined;
  const id = typeof candidate?.id === "string" && candidate.id ? candidate.id : fallback?.id ?? "demo-mcp-server";
  const name = typeof candidate?.name === "string" && candidate.name ? candidate.name : fallback?.name ?? id;
  const transport = typeof candidate?.transport === "string" && candidate.transport ? candidate.transport : "stdio";
  const url = typeof candidate?.url === "string" ? candidate.url : "";
  const command = typeof candidate?.command === "string" ? candidate.command : "";
  const target = url || command || "demo://local";
  return {
    id,
    name,
    transport,
    reachable: true,
    target,
    detail: "演示模式：未发起真实进程 / 网络探测，返回模拟可达结论；桌面端真实模式将执行配置校验与 TCP 可达性检查。",
    checkedAt: new Date().toISOString(),
  };
}

/* ─────────────────────────── agent_wiring ─────────────────────────── */

/** demo 目标路径：与 `WIRING_TARGETS` 元数据同源（`~/` + pathRel），不硬编码清单。 */
function wiringPath(rel: string[]): string {
  return `~/${rel.join("/")}`;
}

function initialWiringTargets(): WiringTargetStatus[] {
  return WIRING_TARGETS.map((meta) => ({
    target: meta.id,
    name: meta.name,
    format: meta.format,
    path: wiringPath(meta.pathRel),
    status: "not-wired",
    fingerprint: null,
    appliedAt: null,
    driftEntries: [],
  }));
}

interface DemoWiringState {
  targets: WiringTargetStatus[];
}

let demoWiringState: DemoWiringState = initialConfigStore.wiring;

function wiringMeta(t: string): { name: string; format: string; path: string } {
  const meta = wiringTargetMeta(t);
  if (meta) {
    return { name: meta.name, format: meta.format, path: wiringPath(meta.pathRel) };
  }
  return { name: t, format: "json", path: `~/.config/${t}/${t}.json` };
}

/** agent_wiring_status：返回当前接入状态快照（apply 后 wired、restore 后 not-wired）。 */
export function demoAgentWiringStatus(): { targets: WiringTargetStatus[] } {
  return { targets: clone(demoWiringState.targets) };
}

/** agent_wiring_plan：只读 dry-run；demo 无真实托管块，恒返回空变更（apply 后再查亦为空）。 */
export function demoAgentWiringPlan(target?: string): WiringPlanReport {
  const t = typeof target === "string" && target.length > 0 ? target : "claude-code";
  const meta = wiringMeta(t);
  const current = demoWiringState.targets.find((x) => x.target === t);
  const wired = current?.status === "wired";
  return {
    target: t,
    name: meta.name,
    format: meta.format,
    managedBlock: wired ? "/* buddy-switch demo managed block */" : "",
    path: meta.path,
    exists: wired,
    parseOk: wired,
    entries: [],
    changed: false,
    fingerprint: wired ? current?.fingerprint ?? `demo-fp-${t}` : "",
  };
}

/** agent_wiring_apply：应用计划到 demo 内存态，目标变 wired / 无漂移，返回与后端同形报告。 */
export function demoAgentWiringApply(target?: string): WiringApplyReport {
  const t = typeof target === "string" && target.length > 0 ? target : "claude-code";
  const meta = wiringMeta(t);
  const fingerprint = `demo-fp-${t}`;
  let current = demoWiringState.targets.find((x) => x.target === t);
  if (!current) {
    current = { target: t, name: meta.name, format: meta.format, path: meta.path, status: "not-wired", fingerprint: null, appliedAt: null, driftEntries: [] };
    demoWiringState.targets.push(current);
  }
  current.status = "wired";
  current.fingerprint = fingerprint;
  current.driftEntries = [];
  current.appliedAt = new Date().toISOString();
  persistConfigStore();
  return {
    target: t,
    name: meta.name,
    path: meta.path,
    changed: true,
    backupId: `demo-backup-${t}`,
    fingerprint,
    managedBlock: "/* buddy-switch demo managed block */",
  };
}

/** agent_wiring_restore：把目标恢复为 not-wired（回到初始状态），返回与后端同形报告。 */
export function demoAgentWiringRestore(target?: string): WiringRestoreReport {
  const t = typeof target === "string" && target.length > 0 ? target : "claude-code";
  const meta = wiringMeta(t);
  const current = demoWiringState.targets.find((x) => x.target === t);
  if (current) {
    current.status = "not-wired";
    current.fingerprint = null;
    current.driftEntries = [];
    current.appliedAt = null;
  }
  persistConfigStore();
  return {
    target: t,
    restored: true,
    hadFile: true,
    path: meta.path,
  };
}

/** agent_wiring_test：无副作用探测；demo 不发真实请求，返回不可达结论（与 ProbeOutcome 同形）。 */
export function demoAgentWiringTest(): ProbeOutcome {
  return {
    class: "unreachable",
    status: null,
    message: "演示模式不发起真实补全探测；请在桌面端真实模式填写网关参数后测试。",
    latencyMs: 0,
  };
}

/* ─────────────────────────── local profile 个人覆写层 ─────────────────────────── */

const DEMO_LOCAL_PROFILE_PATH = "demo/profile.local.json";
const DEMO_PROFILE_MAX_BYTES = 256 * 1024;

interface DemoLocalProfileState {
  content: string;
  exists: boolean;
  valid: boolean;
}

// 初始无文件（exists=false / content="" / valid=false）；save 成功后存在且合法。
// 第六轮：可从 localStorage hydrate（真实模式 _persist no-op）。
let demoLocalProfile: DemoLocalProfileState = demoPersistGet<DemoLocalProfileState>(
  DEMO_PERSIST_KEYS.localProfile,
  { content: "", exists: false, valid: false },
);

function profileSnapshot(): LocalProfileSnapshot {
  return {
    path: DEMO_LOCAL_PROFILE_PATH,
    exists: demoLocalProfile.exists,
    valid: demoLocalProfile.valid,
    content: demoLocalProfile.content,
  };
}

/** get_local_profile：返回 demo 内存态快照（不存在时 content 为空串，与后端 LocalProfileSnapshot 一致）。 */
export function demoGetLocalProfile(): LocalProfileSnapshot {
  return profileSnapshot();
}

/** save_local_profile：demo 内存态模拟，语义对齐后端 local_profile.rs：
 *  content 必须是 JSON 对象文本；超 256KiB 拒绝；已有文件损坏且 force!==true 拒绝覆盖；
 *  force=true 可覆盖损坏文件。成功后写回内存态并返回同形快照。 */
export function demoSaveLocalProfile(content: unknown, force?: boolean): LocalProfileSnapshot {
  if (typeof content !== "string") {
    throw new Error("content 必须是字符串（JSON 对象文本）");
  }
  const byteLength = new TextEncoder().encode(content).length;
  if (byteLength > DEMO_PROFILE_MAX_BYTES) {
    throw new Error("profile.local.json 内容超过 256 KiB 上限");
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(content);
  } catch {
    throw new Error("content 不是合法 JSON 文本");
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new Error("content 必须是 JSON 对象（非数组 / 非原始值）");
  }
  if (demoLocalProfile.exists && !demoLocalProfile.valid && force !== true) {
    throw new Error("已有 profile.local.json 损坏；force=true 可强制覆盖");
  }
  demoLocalProfile = { content, exists: true, valid: true };
  demoPersistSet(DEMO_PERSIST_KEYS.localProfile, demoLocalProfile);
  return profileSnapshot();
}

/* ─────────────────────────── 项目级 .buddy/profile.local.json ─────────────────────────── */

const DEMO_PROJECT_PROFILE_MAX_BYTES = 256 * 1024;

interface DemoProjectProfileRecord {
  projectId: string;
  projectRoot: string;
  path: string;
  exists: boolean;
  valid: boolean;
  content: string;
}

// 按 projectId 聚合的内存态（持久化为一个 map）；缺失项目不预建。
let demoProjectProfiles: Record<string, DemoProjectProfileRecord> = demoPersistGet<
  Record<string, DemoProjectProfileRecord>
>(DEMO_PERSIST_KEYS.projectLocalProfile, {});

/** 解析项目根：优先 demo policies config.projects[].path，否则回退 demo/<projectId>。 */
function demoProjectRoot(projectId: string): { projectId: string; projectRoot: string; path: string } {
  const id = projectId.trim() || "default";
  let projectRoot = `demo/${id}`;
  try {
    const policies = demoV4Policies();
    const project = policies.config?.projects?.find((p) => p.id === id);
    if (project && typeof project.path === "string" && project.path.trim()) {
      projectRoot = project.path.trim();
    }
  } catch {
    // policies-store 尚未就绪时使用回退根。
  }
  const normalizedRoot = projectRoot.replace(/[\\/]+$/, "");
  return { projectId: id, projectRoot: normalizedRoot, path: `${normalizedRoot}/.buddy/profile.local.json` };
}

/** get_project_local_profile：按 projectId 返回快照；缺失时 exists=false / valid=true / content=""。 */
export function demoGetProjectLocalProfile(projectId?: string): ProjectLocalProfileSnapshot {
  const { projectId: id, projectRoot, path } = demoProjectRoot(
    typeof projectId === "string" ? projectId : "",
  );
  const record = demoProjectProfiles[id];
  if (record && record.exists) {
    return { projectId: id, projectRoot, path, exists: true, valid: record.valid, content: record.content };
  }
  return { projectId: id, projectRoot, path, exists: false, valid: true, content: "" };
}

/** save_project_local_profile：按 projectId 内存态模拟，校验语义对齐后端 local_profile.rs。 */
export function demoSaveProjectLocalProfile(
  projectId: unknown,
  content: unknown,
  force?: boolean,
): ProjectLocalProfileSnapshot {
  const id = typeof projectId === "string" && projectId.trim() ? projectId.trim() : "default";
  const { projectRoot, path } = demoProjectRoot(id);
  if (typeof content !== "string") {
    throw new Error("content 必须是字符串（JSON 对象文本）");
  }
  const byteLength = new TextEncoder().encode(content).length;
  if (byteLength > DEMO_PROJECT_PROFILE_MAX_BYTES) {
    throw new Error("项目 profile.local.json 内容超过 256 KiB 上限");
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(content);
  } catch {
    throw new Error("content 不是合法 JSON 文本");
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new Error("content 必须是 JSON 对象（非数组 / 非原始值）");
  }
  const existing = demoProjectProfiles[id];
  if (existing && existing.exists && !existing.valid && force !== true) {
    throw new Error("已有项目 profile.local.json 损坏；force=true 可强制覆盖");
  }
  const record: DemoProjectProfileRecord = {
    projectId: id,
    projectRoot,
    path,
    exists: true,
    valid: true,
    content,
  };
  demoProjectProfiles[id] = record;
  demoPersistSet(DEMO_PERSIST_KEYS.projectLocalProfile, demoProjectProfiles);
  return { ...record };
}

/** 测试专用：重置本域内存态（不经过 barrel，仅 vitest 直接 import）。 */
export function __resetDemoConfigStore(): void {
  demoMcpState = { servers: initialMcpServers(), targets: initialMcpTargets() };
  demoWiringState = { targets: initialWiringTargets() };
  demoLocalProfile = { content: "", exists: false, valid: false };
  demoProjectProfiles = {};
  demoPersistRemove(DEMO_PERSIST_KEYS.configStore);
  demoPersistRemove(DEMO_PERSIST_KEYS.localProfile);
  demoPersistRemove(DEMO_PERSIST_KEYS.projectLocalProfile);
}
