// P6 · 供应商导入演示夹具（screenshot / demo 模式）。
//
// 纯内存夹具，不读真实文件 / 不读系统剪贴板 / 不触网络 / 不写任何真实台账。
// - `providers_import_preview` 属只读命令（DEMO_READ_COMMANDS）；
// - `providers_import_apply` 属模拟写（DEMO_SIMULATED_WRITE_COMMANDS），用模块内 `appliedIds`
//   模拟「id 冲突跳过、不覆盖」的语义（与 core `providers_import::apply` 同口径）。
import type {
  ProvidersImportApplyResult,
  ProvidersImportApplySkipped,
  ProvidersImportCandidate,
  ProvidersImportSourcePreview,
  ProvidersImportSkipped,
} from "../api/providers-import";

const MASKED_KEY = "sk-d••••4f2a";

const LABELS: Record<string, string> = {
  "cc-switch": "CC Switch",
  "claude-code": "Claude Code",
  codex: "Codex",
  alma: "Alma",
  clipboard: "剪贴板",
  link: "导入链接",
};

interface DemoSourceFixture {
  path: string | null;
  candidates: ProvidersImportCandidate[];
  skipped: ProvidersImportSkipped[];
}

// 注意：契约校验脚本会把 `src/lib/demo/**` 里任何 switch 分支标签当作 demo 命令名，
// 所以这里用 if/else 分支而不是 switch，避免把来源名误判为死 case。
function fixtureFor(source: string): DemoSourceFixture {
  if (source === "cc-switch") {
    return {
        path: "~/.cc-switch/cc-switch.db",
        candidates: [
          {
            id: "import-cc-switch-1a2b3c4d5e6f",
            name: "Relay · Claude",
            baseUrl: "https://relay.example.com",
            apiFormat: "anthropic",
            apiKeyMasked: MASKED_KEY,
            models: ["claude-sonnet-4-5"],
            from: "CC Switch · Claude Code",
            ref: "claude/relay-claude",
          },
          {
            id: "import-cc-switch-6f5e4d3c2b1a",
            name: "Relay · Codex",
            baseUrl: "https://relay.example.com/v1",
            apiFormat: "openai-responses",
            apiKeyMasked: MASKED_KEY,
            models: ["gpt-5-codex"],
            from: "CC Switch · Codex",
            ref: "codex/relay-codex",
          },
        ],
        skipped: [
          { name: "Official", reason: "仅为官方登录配置（无第三方地址/密钥），未导入授权账号" },
        ],
      };
  }
  if (source === "claude-code") {
    return {
        path: "~/.claude/settings.json",
        candidates: [
          {
            id: "import-claude-code-0a1b2c3d4e5f",
            name: "Claude Code · claude-relay.example.com",
            baseUrl: "https://claude-relay.example.com",
            apiFormat: "anthropic",
            apiKeyMasked: MASKED_KEY,
            models: ["claude-opus-4-5"],
            from: "Claude Code · settings.json",
            ref: "settings",
          },
        ],
        skipped: [],
      };
  }
  if (source === "codex") {
    return {
        path: "~/.codex/config.toml",
        candidates: [
          {
            id: "import-codex-112233445566",
            name: "Codex · My Relay",
            baseUrl: "https://codex-relay.example.com/v1",
            apiFormat: "openai-responses",
            apiKeyMasked: MASKED_KEY,
            models: ["gpt-5-codex"],
            from: "Codex · config.toml",
            ref: "relay",
          },
        ],
        skipped: [
          {
            name: "Keyless",
            reason: "缺少 experimental_bearer_token（不读取 auth.json 登录态）",
          },
        ],
      };
  }
  if (source === "alma") {
    return {
        path: "~/.config/alma/chat_threads.db",
        candidates: [
          {
            id: "import-alma-778899aabbcc",
            name: "DeepSeek Relay",
            baseUrl: "https://api.deepseek.com/v1",
            apiFormat: "openai-chat",
            apiKeyMasked: MASKED_KEY,
            models: ["deepseek-chat"],
            from: "Alma · chat_threads.db",
            ref: "a1",
          },
        ],
        skipped: [
          { name: "My Codex Sign-in", reason: "是登录态类型（不是 API Key），未导入授权账号" },
        ],
      };
  }
  return { path: null, candidates: [], skipped: [] };
}

function textPreview(source: string, text: string): ProvidersImportSourcePreview {
  const label = LABELS[source] ?? source;
  const trimmed = text.trim();
  if (!trimmed) {
    return {
      source,
      label,
      status: "empty",
      path: null,
      candidates: [],
      skipped: [],
      error: `请粘贴${label}内容后再预览`,
    };
  }
  const lower = trimmed.toLowerCase();
  const looksLikeLink =
    lower.startsWith("buddy-switch://") ||
    lower.startsWith("magpie://") ||
    lower.startsWith("ccswitch://");
  const looksLikeCurl = lower.startsWith("curl ");
  const looksLikeEnv = /(?:^|\n)\s*(?:export\s+)?[A-Z_]+=/.test(trimmed);
  const looksLikeJson = trimmed.startsWith("{");
  if (!looksLikeLink && !looksLikeCurl && !looksLikeEnv && !looksLikeJson) {
    return {
      source,
      label,
      status: "parse_error",
      path: null,
      candidates: [],
      skipped: [],
      error:
        source === "link"
          ? "不是导入链接：需要 buddy-switch://import?… / magpie://import?… / ccswitch://v1/import?…"
          : "无法识别剪贴板内容：支持导入链接、curl 命令、KEY=VALUE 环境变量行或供应商 JSON",
    };
  }
  const from =
    source === "link"
      ? "导入链接"
      : looksLikeCurl
        ? "剪贴板 · curl"
        : looksLikeEnv
          ? "剪贴板 · 环境变量"
          : looksLikeJson
            ? "剪贴板 · JSON"
            : "剪贴板 · 导入链接";
  const apiFormat = looksLikeEnv && /ANTHROPIC/i.test(trimmed)
    ? "anthropic"
    : looksLikeCurl && /\/messages/.test(lower)
      ? "anthropic"
      : looksLikeCurl && /\/responses/.test(lower)
        ? "openai-responses"
        : "openai-chat";
  return {
    source,
    label,
    status: "ok",
    path: null,
    candidates: [
      {
        id: `import-${source}-demo0000000001`,
        name: "Pasted Relay",
        baseUrl: "https://pasted-relay.example.com/v1",
        apiFormat,
        apiKeyMasked: MASKED_KEY,
        models: ["demo-model"],
        from,
        ref: source === "link" ? "pasted-relay" : "demo",
      },
    ],
    skipped: [],
    error: null,
  };
}

/** 只读预览夹具：返回单个来源的可读状态 + 脱敏候选（与 core `providers_import::preview` 同形）。 */
export function demoProvidersImportPreview(args?: Record<string, unknown>): ProvidersImportSourcePreview {
  const source = typeof args?.source === "string" ? args.source : "";
  const label = LABELS[source] ?? source;
  if (!source) {
    return {
      source,
      label,
      status: "parse_error",
      path: null,
      candidates: [],
      skipped: [],
      error: "未知的导入来源",
    };
  }
  if (source === "clipboard" || source === "link") {
    const text = typeof args?.text === "string" ? args.text : "";
    return textPreview(source, text);
  }
  if (!(source in LABELS)) {
    return {
      source,
      label,
      status: "parse_error",
      path: null,
      candidates: [],
      skipped: [],
      error: `未知的导入来源：${source}`,
    };
  }
  const fixture = fixtureFor(source);
  return {
    source,
    label,
    status: fixture.candidates.length > 0 ? "ok" : "empty",
    path: fixture.path,
    candidates: fixture.candidates,
    skipped: fixture.skipped,
    error: null,
  };
}

/** 演示模式模拟写：已「应用」过的 id 记录在内存里，重复应用按 id 冲突跳过（不覆盖）。 */
const appliedIds = new Set<string>();

/** 仅测试用：重置演示内存态。 */
export function resetDemoProvidersImportState(): void {
  appliedIds.clear();
}

/** 模拟写夹具（DEMO_SIMULATED_WRITE_COMMANDS）：只落内存态，不写真实台账 / 授权账号。 */
export function demoProvidersImportApply(args?: Record<string, unknown>): ProvidersImportApplyResult {
  const source = typeof args?.source === "string" ? args.source : "";
  const preview = demoProvidersImportPreview(args);
  const rawIds = args?.candidateIds;
  const candidateIds = Array.isArray(rawIds) ? rawIds.filter((id): id is string => typeof id === "string") : undefined;

  const imported: ProvidersImportApplyResult["imported"] = [];
  const skipped: ProvidersImportApplySkipped[] = [];

  if (candidateIds && candidateIds.length === 0) {
    return { ok: true, source, imported, skipped: [{ reason: "未选中任何候选" }] };
  }

  const selected: ProvidersImportCandidate[] = [];
  if (candidateIds) {
    for (const id of candidateIds) {
      const found = preview.candidates.find((candidate) => candidate.id === id);
      if (found) selected.push(found);
      else skipped.push({ id, reason: "未在当前预览候选中找到该 id（请重新预览后重试）" });
    }
  } else {
    selected.push(...preview.candidates);
  }

  for (const candidate of selected) {
    if (appliedIds.has(candidate.id)) {
      skipped.push({ id: candidate.id, reason: "id 冲突：台账已存在同 id 供应商，已跳过（不覆盖）" });
      continue;
    }
    appliedIds.add(candidate.id);
    imported.push({
      id: candidate.id,
      name: candidate.name,
      baseUrl: candidate.baseUrl,
      apiKeyMasked: candidate.apiKeyMasked,
    });
  }
  return { ok: true, source, imported, skipped };
}