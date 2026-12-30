// B8 · 技能审批状态机纯逻辑 + 预览结果摘要格式化。
// 组件只负责 React 状态、事件绑定与 AlertDialog 二次确认；所有可测的状态流转都放在这里。
// 严禁在本文件内 import 任何 React / Tauri / 浏览器专属全局。

export type SkillApproveAction = "register" | "approve" | "consume_once";

export interface SkillApproveApiArgs {
  action: SkillApproveAction;
  requestId?: string;
  source?: string;
  target?: string;
  confirm: boolean;
}

export interface SkillApproveApiResult {
  ok: boolean;
  id?: string;
  error?: string;
  message?: string;
  [key: string]: unknown;
}

/** 注入式 API：组件把 `fusionExecLibrarySkillApprove` 包成这个签名传入。 */
export type ApproveApiFn = (args: SkillApproveApiArgs) => Promise<SkillApproveApiResult>;

export type SkillMachineState = "idle" | "Pending" | "Approved" | "Consumed";

export interface SkillMachine {
  state: SkillMachineState;
  requestId: string | null;
  error: string | null;
}

export const initialSkillMachine = (): SkillMachine => ({
  state: "idle",
  requestId: null,
  error: null,
});

function errorOf(res: SkillApproveApiResult, fallback: string): string {
  if (typeof res.error === "string" && res.error) return res.error;
  if (typeof res.message === "string" && res.message) return res.message;
  return fallback;
}

/** 第 1 步：登记申请（Pending）。失败时保持 idle，不留下 requestId。 */
export async function registerSkill(
  api: ApproveApiFn,
  source: string,
  target: string,
): Promise<SkillMachine> {
  const res = await api({ action: "register", source, target, confirm: true });
  if (!res.ok) {
    return { state: "idle", requestId: null, error: errorOf(res, "登记申请失败") };
  }
  const id = res.id ?? (typeof res.requestId === "string" ? res.requestId : undefined);
  return { state: "Pending", requestId: id ?? null, error: null };
}

/** 第 2 步：审批通过（Approved）。失败时保持 Pending。 */
export async function approveSkill(api: ApproveApiFn, requestId: string | null): Promise<SkillMachine> {
  if (!requestId) return { state: "Pending", requestId, error: "缺少审批请求 ID" };
  const res = await api({ action: "approve", requestId, confirm: true });
  if (!res.ok) {
    return { state: "Pending", requestId, error: errorOf(res, "审批通过失败") };
  }
  return { state: "Approved", requestId, error: null };
}

/** 第 3 步：一次性消费安装（Consumed）。失败时保持 Approved，禁止进入 Consumed。 */
export async function consumeSkill(api: ApproveApiFn, requestId: string | null): Promise<SkillMachine> {
  if (!requestId) return { state: "Approved", requestId, error: "缺少审批请求 ID" };
  const res = await api({ action: "consume_once", requestId, confirm: true });
  if (!res.ok) {
    return { state: "Approved", requestId, error: errorOf(res, "一次性消费失败") };
  }
  return { state: "Consumed", requestId, error: null };
}

export function canRegister(m: SkillMachine): boolean {
  return m.state === "idle";
}

export function canApprove(m: SkillMachine): boolean {
  return m.state === "Pending";
}

export function canConsume(m: SkillMachine): boolean {
  return m.state === "Approved";
}

/** 归档预览摘要：从后端任意形状返回里尽量抽出文件数 / 字节数。 */
export interface ArchiveSummary {
  files: number | null;
  bytes: number | null;
  raw: unknown;
}

export function archiveSummary(result: unknown): ArchiveSummary {
  const r = (result ?? {}) as Record<string, unknown>;
  const files =
    typeof r.fileCount === "number" ? r.fileCount
    : typeof r.files === "number" ? r.files
    : typeof r.count === "number" ? r.count
    : null;
  const bytes =
    typeof r.totalBytes === "number" ? r.totalBytes
    : typeof r.bytes === "number" ? r.bytes
    : typeof r.sizeBytes === "number" ? r.sizeBytes
    : null;
  return { files, bytes, raw: result };
}

/** 拉取同步计划摘要：抽取计划条目数量。 */
export interface PullSyncSummary {
  ops: number | null;
  raw: unknown;
}

export function pullSyncSummary(result: unknown): PullSyncSummary {
  const r = (result ?? {}) as Record<string, unknown>;
  const ops =
    typeof r.planCount === "number" ? r.planCount
    : typeof r.operations === "number" ? r.operations
    : Array.isArray(r.plan) ? r.plan.length
    : Array.isArray(r.ops) ? r.ops.length
    : null;
  return { ops, raw: result };
}
