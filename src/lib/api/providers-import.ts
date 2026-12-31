// P6 · 供应商导入（cc-switch / Claude Code / Codex / Alma / 剪贴板 / 导入链接）。
//
// 合规口径：仅用户在界面显式点击「预览」/「应用」时调用；预览只读、响应只回掩码 key
// （`apiKeyMasked`）；应用只把勾选候选写入既有 Provider 台账，id 冲突跳过并报告；
// 绝不写授权账号 / 凭据存储，不改任何来源文件。
//
// 命令名与 `src/lib/api/client.ts` 的 ROUTES 一一对应，并与 server 路由、Tauri invoke 对齐。
// 注意：本模块**不**用 `isDemoMode()` 提前短路，演示模式下由 `call()` 分发到
// `screenshot-demo.ts` 的对应 case（`src/lib/demo/providers-import.ts`）。
import { call } from "./client";

export type ProvidersImportSource =
  | "cc-switch"
  | "claude-code"
  | "codex"
  | "alma"
  | "clipboard"
  | "link";

export interface ProvidersImportSourceOption {
  source: ProvidersImportSource;
  label: string;
  /** 交互提示：说明该来源读什么 / 需要粘贴什么。 */
  hint: string;
  /** 是否需要用户在面板里粘贴文本（clipboard / link）。 */
  needsText: boolean;
  /** 粘贴框占位符。 */
  placeholder?: string;
}

/** 来源选择器顺序与说明（与 core `providers_import::SOURCES` 一致）。 */
export const PROVIDERS_IMPORT_SOURCES: ProvidersImportSourceOption[] = [
  {
    source: "cc-switch",
    label: "CC Switch",
    hint: "只读 ~/.cc-switch/cc-switch.db 或 config.json 中的供应商配置",
    needsText: false,
  },
  {
    source: "claude-code",
    label: "Claude Code",
    hint: "只读 ~/.claude/settings.json 的 env（ANTHROPIC_BASE_URL / ANTHROPIC_AUTH_TOKEN）",
    needsText: false,
  },
  {
    source: "codex",
    label: "Codex",
    hint: "只读 ~/.codex/config.toml 的 [model_providers.*]；不读取 auth.json 登录态",
    needsText: false,
  },
  {
    source: "alma",
    label: "Alma",
    hint: "只读 Alma chat_threads.db 里的 API Key 类型供应商；登录态类型不导入",
    needsText: false,
  },
  {
    source: "clipboard",
    label: "剪贴板",
    hint: "粘贴导入链接、curl 命令、KEY=VALUE 环境变量行或供应商 JSON；不自动读取系统剪贴板",
    needsText: true,
    placeholder:
      "粘贴 curl 命令 / ANTHROPIC_BASE_URL=…\nANTHROPIC_AUTH_TOKEN=… / 供应商 JSON / 导入链接",
  },
  {
    source: "link",
    label: "导入链接",
    hint: "粘贴 buddy-switch://import?…（兼容 magpie://import?… 与 ccswitch://v1/import?resource=provider&…）链接文本；不做系统协议注册或网页外链",
    needsText: true,
    placeholder:
      "buddy-switch://import?preset=deepseek&key=sk-… 或 ccswitch://v1/import?resource=provider&app=claude&name=Relay&endpoint=https://relay.example/v1&apiKey=sk-…",
  },
];

export type ProvidersImportSourceStatus =
  | "ok"
  | "not_found"
  | "empty"
  | "parse_error"
  | string;

export interface ProvidersImportCandidate {
  id: string;
  name: string;
  baseUrl: string;
  apiFormat: string;
  /** 脱敏密钥（明文永不进响应）。 */
  apiKeyMasked: string;
  models: string[];
  /** 来源展示标签（如 `CC Switch · Codex`）。 */
  from?: string;
  /** 来源内稳定引用（文件条目 id / app/id / curl / json …）。 */
  ref?: string;
}

/** 预览阶段被跳过的条目与原因（官方登录、缺 key、指向自身等；不进导入白名单）。 */
export interface ProvidersImportSkipped {
  name?: string;
  reason: string;
}

export interface ProvidersImportSourcePreview {
  source: string;
  label: string;
  status: ProvidersImportSourceStatus;
  path: string | null;
  candidates: ProvidersImportCandidate[];
  skipped: ProvidersImportSkipped[];
  error: string | null;
}

export interface ProvidersImportAppliedItem {
  id: string;
  name: string;
  baseUrl: string;
  apiKeyMasked: string;
}

export interface ProvidersImportApplySkipped {
  id?: string;
  name?: string;
  reason: string;
}

export interface ProvidersImportApplyResult {
  ok: boolean;
  source: string;
  imported: ProvidersImportAppliedItem[];
  skipped: ProvidersImportApplySkipped[];
}

/**
 * 预览指定来源（只读 / 脱敏 / 单源失败降级）。
 * `text` 仅对 `clipboard` / `link` 来源生效（用户粘贴的文本）。
 */
export function previewProvidersImport(
  source: ProvidersImportSource | string,
  text?: string,
): Promise<ProvidersImportSourcePreview> {
  return call<ProvidersImportSourcePreview>("providers_import_preview", { source, text });
}

/**
 * 把勾选候选应用到既有 Provider 台账；`candidateIds` 为预览候选 id 白名单。
 * 已存在同 id 的供应商会被跳过并在 `skipped` 中报告（不覆盖）。
 */
export function applyProvidersImport(
  source: ProvidersImportSource | string,
  candidateIds?: string[],
  text?: string,
): Promise<ProvidersImportApplyResult> {
  return call<ProvidersImportApplyResult>("providers_import_apply", {
    source,
    candidateIds,
    text,
  });
}