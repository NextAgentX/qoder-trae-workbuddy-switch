// W8-B7 · 配置面板纯逻辑层：本地预检、两段式事务下发流、模式切换流；可注入 API 便于单测。
// 不依赖 React 与 DOM，便于 vitest（node 环境）直接单测。

import { fusionConfigApplyPreview } from "@/lib/api/fusion-wave4";
import { fusionExecConfigApply, fusionExecModeSwitch, type FusionExecEnvelope } from "@/lib/api/fusion-exec";
import { extractError, toPreviewView, type PreviewView } from "../routing/routing-logic";

export type { FusionExecEnvelope };

/** 运行模式枚举（与 core `fusion_mode_stack::state::Mode` serde lowercase 对齐：direct / proxy）。 */
export const CONFIG_MODES = ["direct", "proxy"] as const;
export type ConfigMode = (typeof CONFIG_MODES)[number];

/** 可注入的配置执行 API（默认指向真实五层 wrapper；测试传 mock）。 */
export interface ConfigExecApi {
  applyConfigApply: (args: {
    filesJson?: string;
    targetRoot?: string;
    confirm?: boolean;
  }) => Promise<FusionExecEnvelope>;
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
  const p = path.trim();
  if (p === "") return false;
  if (p.startsWith("/") || p.startsWith("\\")) return false;
  if (/^[A-Za-z]:/.test(p)) return false;
  const parts = p.split(/[\\/]/);
  return !parts.includes("..");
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
  if (!isValidTargetRelativePath(targetRoot)) {
    return { ok: false, fileCount: 0, files: [], error: "目标根必须是配置主目录下的相对路径，且不得包含 .. 段" };
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(filesJson);
  } catch (reason) {
    return { ok: false, fileCount: 0, files: [], error: `文件列表 JSON 解析失败：${extractError(reason)}` };
  }
  if (!Array.isArray(parsed)) {
    return { ok: false, fileCount: 0, files: [], error: "文件列表必须是 JSON 数组（如 [{\"path\":\"settings.json\",\"content\":\"...\"}]）" };
  }
  const files: string[] = [];
  for (const item of parsed) {
    const record = typeof item === "object" && item !== null ? (item as Record<string, unknown>) : null;
    const path = record && typeof record.path === "string" ? record.path : "";
    if (!isValidTargetRelativePath(path)) {
      return { ok: false, fileCount: 0, files: [], error: `文件路径非法（不得为绝对路径或包含 .. 段）：${path}` };
    }
    files.push(path);
  }
  return { ok: true, fileCount: files.length, files };
}

export interface FlowOutcome {
  view: PreviewView | null;
  error: string | null;
}

/** 配置下发预览交互流（只读预检 wrapper；本地预检先行）。 */
export async function runConfigPreviewFlow(
  input: { targetRoot: string; filesJson: string },
): Promise<FlowOutcome & { summary: ConfigPreviewSummary }> {
  const summary = buildConfigPreviewSummary(input.filesJson, input.targetRoot);
  if (!summary.ok) return { view: null, error: summary.error ?? "预检失败", summary };
  try {
    const result = await fusionConfigApplyPreview({
      clientId: input.targetRoot.trim(),
      providerJson: input.filesJson,
    });
    return { view: toPreviewView(result), error: null, summary };
  } catch (reason) {
    return { view: null, error: extractError(reason), summary };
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
  input: { filesJson: string; targetRoot: string },
  opts: { confirmed: boolean },
): Promise<ExecFlowResult> {
  const summary = buildConfigPreviewSummary(input.filesJson, input.targetRoot);
  if (!summary.ok) return { ok: false, confirmed: false, error: summary.error };
  if (!opts.confirmed) return { ok: false, confirmed: false, error: "未确认，未写入" };
  let envelope: FusionExecEnvelope;
  try {
    envelope = await api.applyConfigApply({
      filesJson: input.filesJson,
      targetRoot: input.targetRoot,
      confirm: true,
    });
  } catch (reason) {
    return { ok: false, confirmed: false, error: extractError(reason) };
  }
  if (!envelope.ok) {
    return { ok: false, confirmed: envelope.confirmed !== false, error: typeof envelope.error === "string" ? envelope.error : "写入失败", envelope };
  }
  if (envelope.confirmed === false) {
    return { ok: false, confirmed: false, error: "未确认，未写入", envelope };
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
