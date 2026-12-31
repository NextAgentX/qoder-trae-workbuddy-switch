// Wave 8 · 执行型命令的 demo 会话内内存态承接（仅浏览器截图/演示模式，绝不触真实文件/进程）。
// 对应 client.ts 的 DEMO_SIMULATED_WRITE_COMMANDS；真实模式在 client.ts 中走 invoke / httpCall。
const demoStore: Record<string, unknown[]> = {
  modeSwitches: [],
  migrations: [],
  deltas: [],
  backups: [],
  approvals: [],
  providers: [],
};

const configFiles = new Map<string, { content: string; version: string }>();
let pending: { planId: string; targetRoot: string; raw: string } | undefined;
let revision = 0;

function str(v: unknown, fallback = ""): string {
  return typeof v === "string" ? v : fallback;
}

export function demoFusionExec(cmd: string, args?: Record<string, unknown>): Record<string, unknown> {
  const a = args || {};
  const confirmed = a.confirm !== false;
  const requireConfirm = (fn: () => Record<string, unknown>): Record<string, unknown> => {
    if (!confirmed) {
      return { ok: false, demo: true, command: cmd, error: "confirmation required: set confirm=true", confirmed: false };
    }
    return fn();
  };
  switch (cmd) {
    case "fusion_exec_config_apply": {
      const targetRoot = str(a.targetRoot);
      const raw = str(a.filesJson);
      const error = { ok: false, demo: true, confirmed: false, error: "演示计划无效，请重新预览" };
      const previous = pending;
      pending = undefined;
      let input: { path: string; content: string }[];
      try { input = JSON.parse(raw); } catch { return error; }
      if (!targetRoot.startsWith("fusion-sandbox/") || !Array.isArray(input) || !input.length ||
          input.some(f => typeof f?.path !== "string" || typeof f.content !== "string")) return error;
      const planId = a.confirm === true ? str(a.planId) : `demo-${++revision}`;
      const files = input.map(({ path, content }) => {
        const old = configFiles.get(`${targetRoot}/${path}`);
        const action = !old ? "create" : old.content === content ? "noop" : "overwrite";
        return { path, action, bytes: new TextEncoder().encode(content).length,
          beforeVersion: old?.version ?? null, afterVersion: action === "noop" ? old?.version : planId };
      });
      if (a.confirm !== true) {
        pending = { planId, targetRoot, raw };
        return { ok: true, demo: true, confirmed: false, applied: false, preview: { planId, targetRoot, files } };
      }
      if (!previous || planId !== previous.planId || targetRoot !== previous.targetRoot || raw !== previous.raw) return error;
      for (const [i, f] of files.entries()) {
        if (f.action !== "noop") configFiles.set(`${targetRoot}/${f.path}`, { content: input[i].content, version: planId });
      }
      return { ok: true, demo: true, confirmed: true, applied: true, planId, targetRoot,
        writtenCount: files.filter(f => f.action !== "noop").length,
        files: files.map(f => ({ ...f, readbackVersion: configFiles.get(`${targetRoot}/${f.path}`)?.version })) };
    }
    case "fusion_exec_mode_switch":
      return requireConfirm(() => {
        demoStore.modeSwitches.push({ app: str(a.app), mode: str(a.mode), proxyRoute: a.proxyRoute });
        return { ok: true, demo: true, command: cmd, confirmed: true, app: str(a.app), mode: str(a.mode), liveStatePath: "fusion-mode/live-state.json" };
      });
    case "fusion_exec_migration_apply":
      return requireConfirm(() => {
        demoStore.migrations.push({ dbPath: str(a.dbPath), appliedAt: "demo" });
        return { ok: true, demo: true, command: cmd, confirmed: true, dbPath: str(a.dbPath), applied: true, batchId: `demo-batch-${demoStore.migrations.length}` };
      });
    case "fusion_exec_migration_undo":
      return requireConfirm(() => {
        demoStore.migrations.pop();
        return { ok: true, demo: true, command: cmd, confirmed: true, undone: true, journalPath: str(a.journalPath) };
      });
    case "fusion_exec_delta_tree_apply":
      return requireConfirm(() => {
        demoStore.deltas.push({ outDir: str(a.outDir) });
        return { ok: true, demo: true, command: cmd, confirmed: true, outDir: str(a.outDir), upgraded: true, treeSha256: str(a.expectedTreeSha256) };
      });
    case "fusion_exec_backup_seal":
      return requireConfirm(() => {
        demoStore.backups.push({ outFile: str(a.outFile) });
        return { ok: true, demo: true, command: cmd, confirmed: true, outFile: str(a.outFile), envelopeMagic: "BPBK", sealed: true };
      });
    case "fusion_exec_backup_open":
      return requireConfirm(() => {
        demoStore.backups.pop();
        return { ok: true, demo: true, command: cmd, confirmed: true, outDir: str(a.outDir), restored: true };
      });
    case "fusion_exec_library_skill_approve": {
      const action = str(a.action, "approve");
      const id = str(a.requestId, `demo-req-${demoStore.approvals.length + 1}`);
      demoStore.approvals.push({ id, action });
      if (action === "register") return { ok: true, demo: true, command: cmd, id, state: "Pending" };
      if (action === "approve") return { ok: true, demo: true, command: cmd, id, state: "Approved" };
      if (action === "deny") return { ok: true, demo: true, command: cmd, id, state: "Denied" };
      if (action === "consume_once") {
        const last = demoStore.approvals[demoStore.approvals.length - 1];
        return { ok: true, demo: true, command: cmd, id, state: "Consumed", firstConsume: (last as { action?: string } | undefined)?.action !== "consumed" };
      }
      return { ok: false, demo: true, command: cmd, error: `unsupported action: ${action}` };
    }
    case "fusion_exec_models_fetch":
      return { ok: true, demo: true, command: cmd, baseUrl: str(a.baseUrl), models: ["gpt-5-codex", "claude-sonnet-4-6", "gemini-3-pro"], modelCount: 3, pagesFetched: 1 };
    case "fusion_exec_provider_import":
      return requireConfirm(() => {
        demoStore.providers.push({ name: "demo-provider" });
        return { ok: true, demo: true, command: cmd, confirmed: true, imported: true, providerName: "demo-imported-provider" };
      });
    default:
      return { ok: false, demo: true, command: cmd, error: `unknown fusion exec command: ${cmd}` };
  }
}
