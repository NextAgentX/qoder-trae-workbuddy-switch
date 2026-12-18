// WS-6：本文件由 src/lib/types.ts 按域机械拆分（agent）。声明体/签名保持不变；对外统一由 src/lib/types.ts barrel 重导出。




// ---------------------------------------------------------------------------
// 方向 D · 客户端接入闭环（Claude Code / Codex / OpenCode / DSH）
// ---------------------------------------------------------------------------

/** 接入状态：已接入 / 漂移 / 未接入 / 解析失败。 */
export type WiringVerifyStatus = "wired" | "drifted" | "not-wired" | "parse-failed";


/** 测通结论分类。 */
export type ProbeClass =
  | "ok"
  | "auth_failed"
  | "quota_exceeded"
  | "model_not_found"
  | "unreachable";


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
