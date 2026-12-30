// B8 · 信任安全面板纯逻辑：备份口令校验、深链风险识别、导入参数守卫、结果摘要格式化。
// 组件负责 React 状态、AlertDialog 二次确认与 API 调用；纯判定与格式化都在本文件。

export const MIN_PASSWORD_LENGTH = 8;

/** 备份口令本地校验：短于 8 位直接拦截，不打开确认框、不触达执行 wrapper。 */
export function validateBackupPassword(password: string): { ok: boolean; reason: string | null } {
  if (typeof password !== "string" || password.length === 0) {
    return { ok: false, reason: "请输入口令" };
  }
  if (password.length < MIN_PASSWORD_LENGTH) {
    return { ok: false, reason: `口令至少 ${MIN_PASSWORD_LENGTH} 位` };
  }
  return { ok: true, reason: null };
}

export function shouldAllowSeal(password: string): boolean {
  return validateBackupPassword(password).ok;
}

const RISK_PATTERNS: RegExp[] = [
  /mcp[_\s-]?command/i,
  /shell[_\s-]?command/i,
  /"command"\s*:/i,
  /\b(bash|powershell|cmd\.exe|zsh|sh)\b/i,
];

/** 深链预览风险识别：返回值里若携带命令字符串 / MCP 指令，标记 hasRisk。 */
export interface DeeplinkInspection {
  hasRisk: boolean;
  command: string | null;
  summary: string;
}

export function inspectDeeplinkPreview(preview: unknown): DeeplinkInspection {
  const r = (preview ?? {}) as Record<string, unknown>;
  const command =
    typeof r.command === "string" && r.command
      ? r.command
    : typeof r.mcpCommand === "string" && r.mcpCommand
      ? r.mcpCommand
    : typeof r.warning === "string" && r.warning
      ? r.warning
      : null;
  const text = JSON.stringify(preview ?? {});
  const patternHit = RISK_PATTERNS.some((p) => p.test(text));
  const hasRisk = patternHit || command !== null;
  const name = typeof r.providerName === "string" ? r.providerName : typeof r.name === "string" ? r.name : null;
  const summary = hasRisk
    ? `深链预览包含命令/MCP 风险项${name ? `（供应商：${name}）` : ""}，导入前请人工核对命令内容。`
    : name
      ? `供应商「${name}」配置预览未发现命令风险项。`
      : "深链预览未发现命令风险项。";
  return { hasRisk, command, summary };
}

/**
 * 深链导入参数守卫：未经确认步骤绝不产生执行参数（返回 null）。
 * 组件只有在 AlertDialog 确认按钮点击后，才会用本函数产出的参数调 `fusionExecProviderImport`。
 */
export interface ProviderImportArgs {
  deeplink: string;
  overwrite: boolean;
  confirm: boolean;
}

export function providerImportArgs(
  deeplink: string,
  confirmed: boolean,
  overwrite = false,
): ProviderImportArgs | null {
  if (!confirmed || !deeplink) return null;
  return { deeplink, overwrite, confirm: true };
}

/** 备份 / 恢复结果格式化：输出摘要中绝不回显口令字段。 */
export function formatBackupResult(result: unknown): { ok: boolean; summary: string; raw: unknown } {
  const r = (result ?? {}) as Record<string, unknown>;
  const ok = r.ok !== false;
  const bytes =
    typeof r.bytes === "number" ? r.bytes
    : typeof r.totalBytes === "number" ? r.totalBytes
    : typeof r.sizeBytes === "number" ? r.sizeBytes
    : null;
  const members =
    typeof r.memberCount === "number" ? r.memberCount
    : typeof r.members === "number" ? r.members
    : Array.isArray(r.members) ? r.members.length
    : null;
  const parts: string[] = [];
  if (bytes !== null) parts.push(`${bytes} 字节`);
  if (members !== null) parts.push(`${members} 个成员`);
  const summary = ok
    ? parts.length ? `完成（${parts.join(" · ")}）` : "执行完成"
    : typeof r.error === "string" && r.error ? r.error : "执行失败";
  // 剥离口令类字段，避免摘要里出现 password / openPassword。
  const safe: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(r)) {
    if (/password|passphrase|secret/i.test(k)) continue;
    safe[k] = v;
  }
  return { ok, summary, raw: safe };
}

export interface DataMoveSummary {
  sourceExists: boolean | null;
  destExists: boolean | null;
  conflicts: number | null;
  raw: unknown;
}

export function summarizeDataMove(result: unknown): DataMoveSummary {
  const r = (result ?? {}) as Record<string, unknown>;
  const conflicts =
    typeof r.conflictCount === "number" ? r.conflictCount
    : Array.isArray(r.conflicts) ? r.conflicts.length
    : typeof r.conflicts === "number" ? r.conflicts
    : null;
  return {
    sourceExists: typeof r.sourceExists === "boolean" ? r.sourceExists : null,
    destExists: typeof r.destExists === "boolean" ? r.destExists : null,
    conflicts,
    raw: result,
  };
}

export interface JournalSummary {
  ok: boolean;
  note: string | null;
  raw: unknown;
}

export function summarizeJournal(result: unknown): JournalSummary {
  const r = (result ?? {}) as Record<string, unknown>;
  const ok = r.ok !== false;
  const note =
    typeof r.note === "string" && r.note ? r.note
    : typeof r.message === "string" && r.message ? r.message
    : null;
  return { ok, note, raw: result };
}
