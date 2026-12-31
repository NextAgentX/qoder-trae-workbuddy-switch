// W8-B7 · 配置面板纯逻辑层：本地预检、两段式事务下发流、模式切换流；可注入 API 便于单测。
// 不依赖 React 与 DOM，便于 vitest（node 环境）直接单测。

import { fusionExecConfigApply, fusionExecModeSwitch, type FusionExecEnvelope } from "@/lib/api/fusion-exec";
import { extractError } from "../routing/routing-logic";

export type { FusionExecEnvelope };

/** 运行模式枚举（与 core `fusion_mode_stack::state::Mode` serde lowercase 对齐：direct / proxy）。 */
export const CONFIG_MODES = ["direct", "proxy"] as const;
export type ConfigMode = (typeof CONFIG_MODES)[number];

/** 可注入的配置执行 API（默认指向真实五层 wrapper；测试传 mock）。 */
export interface ConfigExecApi {
  applyConfigApply: typeof fusionExecConfigApply;
  execModeSwitch: (args: {
    app: string;
    mode: string;
    proxyRoute?: string;
    confirm?: boolean;
  }) => Promise<FusionExecEnvelope>;
}

export const defaultConfigExecApi: ConfigExecApi = {
  applyConfigApply: (args) => fusionExecConfigApply(args),
  execModeSwitch: (args) => fusionExecModeSwitch(args),
};

/** 校验相对路径：非空、不含 `..` 段、不是绝对路径、不带盘符。 */
export function isValidTargetRelativePath(path: string): boolean {
  return path.split("/").every(part => part && part.trim() === part && !part.endsWith(".") && !/[\\:\p{Cc}]/u.test(part));
}

export interface ConfigPreviewSummary {
  ok: boolean;
  fileCount: number;
  files: string[];
  error?: string;
}

/**
 * 前端本地预检：解析文件列表 JSON、校验目标根与每个文件路径合法性。
 * JSON 语法错误 / 顶层非数组 / 路径含 `..` 或绝对路径均在本地拦截，不发执行请求。
 */
export function buildConfigPreviewSummary(filesJson: string, targetRoot: string): ConfigPreviewSummary {
  if (!targetRoot.startsWith("fusion-sandbox/") || !isValidTargetRelativePath(targetRoot)) {
    return { ok: false, fileCount: 0, files: [], error: "目标根必须是 fusion-sandbox/ 下的相对路径，且不得包含 .. 段" };
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(filesJson);
  } catch {
    return { ok: false, fileCount: 0, files: [], error: "文件列表 JSON 解析失败" };
  }
  if (!Array.isArray(parsed)) {
    return { ok: false, fileCount: 0, files: [], error: "文件列表必须是 JSON 数组（如 [{\"path\":\"settings.json\",\"content\":\"...\"}]）" };
  }
  if (!parsed.length || parsed.length > 64) return { ok: false, fileCount: 0, files: [], error: "请提供 1 至 64 个文件" };
  const files: string[] = [];
  const paths = new Set<string>();
  for (const item of parsed) {
    const record = typeof item === "object" && item !== null ? (item as Record<string, unknown>) : null;
    const path = record && typeof record.path === "string" ? record.path : "";
    if (!isValidTargetRelativePath(path)) {
      return { ok: false, fileCount: 0, files: [], error: `文件路径非法（不得为绝对路径或包含 .. 段）：${path}` };
    }
    if (typeof record?.content !== "string" || paths.has(path.toLowerCase())) {
      return { ok: false, fileCount: 0, files: [], error: "文件路径重复或 content 不是字符串" };
    }
    paths.add(path.toLowerCase());
    files.push(path);
  }
  return { ok: true, fileCount: files.length, files };
}

interface ConfigInput { targetRoot: string; filesJson: string }
export interface ConfigPlan extends ConfigInput {
  planId: string;
  demo: boolean;
  files: { path: string; action: string; bytes: number; before: string | null; after: string; fields?: string }[];
}

export interface ConfigPreview { plan?: ConfigPlan; error?: string }

/** 配置下发预览交互流（只读预检 wrapper；本地预检先行）。 */
export async function runConfigPreviewFlow(
  input: ConfigInput, api = defaultConfigExecApi,
): Promise<ConfigPreview> {
  const summary = buildConfigPreviewSummary(input.filesJson, input.targetRoot);
  if (!summary.ok) return { error: summary.error ?? "预检失败" };
  try {
    const result = await api.applyConfigApply({ ...input, confirm: false });
    const preview = result.preview as Record<string, unknown> | undefined;
    const demo = result.demo === true;
    if (result.ok !== true || result.confirmed !== false || result.applied !== false ||
        !preview || preview.targetRoot !== input.targetRoot || typeof preview.planId !== "string" || !preview.planId.trim() ||
        !Array.isArray(preview.files) || preview.files.length !== summary.fileCount) {
      return { error: typeof result.error === "string" ? result.error : "未取得有效的文件计划" };
    }
    const files = preview.files.map((f, i) => {
      const before = demo ? f?.beforeVersion : f?.beforeSha256;
      const after = demo ? f?.afterVersion : f?.afterSha256;
      if (f?.path !== summary.files[i] || !["create", "overwrite", "noop"].includes(f.action) ||
          !Number.isSafeInteger(f.bytes) || f.bytes < 0 || typeof after !== "string" || !after ||
          (!demo && (!/^[a-f0-9]{64}$/.test(after) || (before !== null && !/^[a-f0-9]{64}$/.test(before)))) ||
          (f.action === "noop") !== (before === after) ||
          (f.action === "create" ? before !== null : typeof before !== "string" || !before)) {
        throw new Error("文件计划与输入不符");
      }
      const fields = f.fields && [f.fields.added, f.fields.removed, f.fields.changed].every(Number.isSafeInteger)
        ? `顶层字段：新增 ${f.fields.added}，移除 ${f.fields.removed}，修改 ${f.fields.changed}` : undefined;
      return { path: f.path, action: f.action, bytes: f.bytes, before, after, fields };
    });
    return { plan: { ...input, demo, files, planId: preview.planId } };
  } catch (reason) {
    return { error: extractError(reason) || "预览失败" };
  }
}

export interface ExecFlowResult {
  ok: boolean;
  confirmed: boolean;
  error?: string;
  envelope?: FusionExecEnvelope;
}

/**
 * 两段式事务下发流：
 * 1. 本地预检失败 → 不调用执行接口；
 * 2. 未二次确认（confirmed=false）→ 不调用执行接口；
 * 3. 确认后以 `confirm: true` 调用执行接口；信封 `ok:false` 或 `confirmed === false` 均判失败。
 */
export async function runConfigApplyFlow(
  api: ConfigExecApi,
  input: ConfigInput,
  opts: { confirmed: boolean; plan?: ConfigPlan },
): Promise<ExecFlowResult> {
  const summary = buildConfigPreviewSummary(input.filesJson, input.targetRoot);
  if (!summary.ok) return { ok: false, confirmed: false, error: summary.error };
  if (!opts.confirmed) return { ok: false, confirmed: false, error: "未确认，未写入" };
  const plan = opts.plan;
  if (!plan?.planId || plan.filesJson !== input.filesJson || plan.targetRoot !== input.targetRoot) {
    return { ok: false, confirmed: false, error: "请重新预览" };
  }
  let envelope: FusionExecEnvelope;
  try {
    envelope = await api.applyConfigApply({
      filesJson: input.filesJson,
      targetRoot: input.targetRoot,
      planId: plan.planId,
      confirm: true,
    });
  } catch (reason) {
    return { ok: false, confirmed: false, error: extractError(reason) };
  }
  if (!envelope) return { ok: false, confirmed: true, error: "缺少写入回执，请检查文件状态" };
  if (!envelope.ok) {
    return { ok: false, confirmed: envelope.confirmed !== false, error: typeof envelope.error === "string" ? envelope.error : "写入失败", envelope };
  }
  if (envelope.confirmed === false) {
    return { ok: false, confirmed: false, error: "未确认，未写入", envelope };
  }
  const files = envelope.files;
  if (envelope.ok !== true || envelope.confirmed !== true || envelope.applied !== true ||
      envelope.planId !== plan.planId || envelope.targetRoot !== plan.targetRoot || (envelope.demo === true) !== plan.demo ||
      envelope.writtenCount !== plan.files.filter(f => f.action !== "noop").length ||
      !Array.isArray(files) || files.length !== plan.files.length || plan.files.some((file, i) => {
        const f = files[i];
        return f?.path !== file.path || f.action !== file.action || f.bytes !== file.bytes ||
          (plan.demo ? f.beforeVersion : f.beforeSha256) !== file.before ||
          (plan.demo ? f.afterVersion : f.afterSha256) !== file.after ||
          (plan.demo ? f.readbackVersion : f.readbackSha256) !== file.after;
      })) {
    return { ok: false, confirmed: true, error: "回读与确认计划不一致，请检查文件状态" };
  }
  return { ok: true, confirmed: true, envelope };
}

/** 运行模式切换流：未确认不调用；确认后以 `confirm: true` 调用执行接口。 */
export async function runModeSwitchFlow(
  api: ConfigExecApi,
  input: { app: string; mode: ConfigMode; proxyRoute?: string },
  opts: { confirmed: boolean },
): Promise<ExecFlowResult> {
  const app = input.app.trim();
  if (!app) return { ok: false, confirmed: false, error: "应用名不能为空" };
  if (!opts.confirmed) return { ok: false, confirmed: false, error: "未确认，未切换" };
  let envelope: FusionExecEnvelope;
  try {
    envelope = await api.execModeSwitch({
      app,
      mode: input.mode,
      proxyRoute: input.proxyRoute && input.proxyRoute.trim() !== "" ? input.proxyRoute.trim() : undefined,
      confirm: true,
    });
  } catch (reason) {
    return { ok: false, confirmed: false, error: extractError(reason) };
  }
  if (!envelope.ok) {
    return { ok: false, confirmed: envelope.confirmed !== false, error: typeof envelope.error === "string" ? envelope.error : "模式切换失败", envelope };
  }
  if (envelope.confirmed === false) {
    return { ok: false, confirmed: false, error: "未确认，未切换", envelope };
  }
  return { ok: true, confirmed: true, envelope };
}
