// @vitest-environment jsdom
// R6-4 · 本机 CLI 配置导入面板：opt-in 预览不自动触发、脱敏展示、阻断来源无导入入口、
// 勾选后只传选中 id、降级态文案。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";

import {
  getLocalCliAutoSync,
  importLocalCliProviders,
  previewLocalCliProviders,
  runLocalCliAutoSync,
  saveLocalCliAutoSync,
  type LocalCliAutoSyncStatus,
  type LocalCliPreviewResult,
} from "@/lib/api/local-import";
import {
  applyProvidersImport,
  previewProvidersImport,
  type ProvidersImportSourcePreview,
} from "@/lib/api/providers-import";
import {
  demoProvidersImportApply,
  demoProvidersImportPreview,
  resetDemoProvidersImportState,
} from "@/lib/demo/providers-import";
import { LocalCliImportPanel } from "../LocalCliImportPanel";

vi.mock("@/lib/api/local-import", () => ({
  previewLocalCliProviders: vi.fn(),
  importLocalCliProviders: vi.fn(),
  getLocalCliAutoSync: vi.fn(),
  saveLocalCliAutoSync: vi.fn(),
  runLocalCliAutoSync: vi.fn(),
}));

// P6 · 供应商导入 API mock：保留真实来源选项（组件渲染来源选择器需要），函数为 vi.fn。
vi.mock("@/lib/api/providers-import", () => ({
  PROVIDERS_IMPORT_SOURCES: [
    { source: "cc-switch", label: "CC Switch", hint: "只读 CC Switch 配置", needsText: false },
    { source: "claude-code", label: "Claude Code", hint: "只读 Claude Code settings.json", needsText: false },
    { source: "codex", label: "Codex", hint: "只读 Codex config.toml", needsText: false },
    { source: "alma", label: "Alma", hint: "只读 Alma 数据库", needsText: false },
    { source: "clipboard", label: "剪贴板", hint: "粘贴剪贴板内容", needsText: true, placeholder: "粘贴 curl / env / JSON" },
    { source: "link", label: "导入链接", hint: "粘贴导入链接文本", needsText: true, placeholder: "buddy-switch://import?…" },
  ],
  previewProvidersImport: vi.fn(),
  applyProvidersImport: vi.fn(),
}));

const DISABLED_SYNC: LocalCliAutoSyncStatus = {
  config: { enabled: false, intervalMinutes: 5 },
  state: { lastCheckedAt: 0, lastSyncedAt: 0, fingerprints: {}, lastResult: null },
};

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), info: vi.fn() },
}));

const PREVIEW: LocalCliPreviewResult = {
  sources: [
    {
      source: "codebuddy",
      label: "CodeBuddy CLI",
      status: "ok",
      path: "~/.codebuddy/models.json",
      candidates: [
        {
          id: "local-codebuddy-aaa111",
          name: "CodeBuddy · DeepSeek",
          baseUrl: "https://api.example.com/v1",
          apiFormat: "openai-chat",
          apiKeyMasked: "sk-…5678",
          models: ["deepseek-chat"],
        },
      ],
      error: null,
      evidence: null,
      alternative: null,
    },
    {
      source: "omp",
      label: "omp",
      status: "not_found",
      path: "~/.omp/agent/models.yml",
      candidates: [],
      error: null,
      evidence: null,
      alternative: null,
    },
    {
      source: "agy",
      label: "Antigravity",
      status: "blocked",
      path: null,
      candidates: [],
      error: "Antigravity / agy 登录态属合规红线：不读取、不复用本机凭据，也不模拟桌面客户端协议 / 指纹。",
      evidence: [
        "docs/specs/NEXT-DIRECTIONS-2026-12.md:226",
        "docs/specs/NEXT-DIRECTIONS-2026-12.md:292",
        "docs/specs/NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md:29",
      ],
      alternative: "如需接入 Antigravity，请走本机官方 agy CLI 驱动（既有 agy-cli adapter 路径）。",
    },
  ],
};

afterEach(() => cleanup());

beforeEach(() => {
  vi.mocked(getLocalCliAutoSync).mockResolvedValue(DISABLED_SYNC);
  vi.mocked(saveLocalCliAutoSync).mockResolvedValue(DISABLED_SYNC);
  vi.mocked(runLocalCliAutoSync).mockResolvedValue({
    enabled: false,
    ran: true,
    reason: "manual",
    checkedAt: 0,
    syncedAt: 0,
    sources: [],
    importedCount: 0,
    skippedCount: 0,
  });
});

function renderPanel(onImported = vi.fn()) {
  return render(<LocalCliImportPanel onImported={onImported} />);
}

describe("LocalCliImportPanel", () => {
  it("挂载时不自动预览，等待用户显式点击", () => {
    renderPanel();
    expect(previewLocalCliProviders).not.toHaveBeenCalled();
    expect(
      screen.getByText("点击「预览本机 CLI 配置」后，在这里查看 CodeBuddy CLI / omp / Grok Build 的可导入项。"),
    ).toBeTruthy();
  });

  it("点击预览后展示候选与脱敏掩码；阻断来源不出现导入按钮并列出规则出处", async () => {
    vi.mocked(previewLocalCliProviders).mockResolvedValue(PREVIEW);
    renderPanel();

    fireEvent.click(screen.getByRole("button", { name: /预览本机 CLI 配置/ }));
    await waitFor(() => expect(previewLocalCliProviders).toHaveBeenCalledTimes(1));

    expect(await screen.findByText("CodeBuddy · DeepSeek")).toBeTruthy();
    // 只展示掩码，不出现明文。
    expect(screen.getByText("sk-…5678")).toBeTruthy();

    // agy 阻断块：展示错误、规则出处、替代路径，且无「导入所选」按钮。
    expect(screen.getByText(/合规红线/)).toBeTruthy();
    expect(screen.getByText("docs/specs/NEXT-DIRECTIONS-2026-12.md:226")).toBeTruthy();
    expect(screen.getByText(/本机官方 agy CLI 驱动/)).toBeTruthy();
    const agyBlock = document.querySelector('[data-source="agy"]');
    expect(agyBlock).toBeTruthy();
    expect(within(agyBlock as HTMLElement).queryByRole("button", { name: /导入所选/ })).toBeNull();
  });

  it("未勾选时导入按钮禁用；勾选后只把选中 id 传给导入接口", async () => {
    vi.mocked(previewLocalCliProviders).mockResolvedValue(PREVIEW);
    vi.mocked(importLocalCliProviders).mockResolvedValue({
      ok: true,
      source: "codebuddy",
      imported: [
        {
          id: "local-codebuddy-aaa111",
          name: "CodeBuddy · DeepSeek",
          baseUrl: "https://api.example.com/v1",
          apiKeyMasked: "sk-…5678",
        },
      ],
      skipped: [],
    });
    const onImported = vi.fn();
    renderPanel(onImported);

    fireEvent.click(screen.getByRole("button", { name: /预览本机 CLI 配置/ }));
    await screen.findByText("CodeBuddy · DeepSeek");

    const importButtons = screen.queryAllByRole("button", { name: /导入所选/ });
    const importButton = importButtons[0] as HTMLButtonElement;
    expect(importButton.disabled).toBe(true);

    fireEvent.click(screen.getByRole("checkbox", { name: "选择 CodeBuddy · DeepSeek" }));
    await waitFor(() => expect(importButton.disabled).toBe(false));

    fireEvent.click(importButton);
    await waitFor(() => expect(importLocalCliProviders).toHaveBeenCalledTimes(1));
    expect(importLocalCliProviders).toHaveBeenCalledWith("codebuddy", ["local-codebuddy-aaa111"]);
    await waitFor(() => expect(onImported).toHaveBeenCalledTimes(1));
  });

  it("not_found 来源显示降级文案", async () => {
    vi.mocked(previewLocalCliProviders).mockResolvedValue(PREVIEW);
    renderPanel();
    fireEvent.click(screen.getByRole("button", { name: /预览本机 CLI 配置/ }));
    expect(await screen.findByText(/未检测到本机配置文件/)).toBeTruthy();
  });

  it("预览失败时展示错误，不抛到上层", async () => {
    vi.mocked(previewLocalCliProviders).mockRejectedValue(new Error("boom"));
    renderPanel();
    fireEvent.click(screen.getByRole("button", { name: /预览本机 CLI 配置/ }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("boom");
  });

  it("omp 未知 api 显式跳过：已知 api 仍成候选，未知 api 展示 skipped 原因且不出现勾选", async () => {
    vi.mocked(previewLocalCliProviders).mockResolvedValue({
      sources: [
        {
          source: "omp",
          label: "omp",
          status: "ok",
          path: "~/.omp/agent/models.yml",
          candidates: [
            {
              id: "local-omp-openai",
              name: "omp · OpenAI",
              baseUrl: "https://api.openai.com/v1",
              apiFormat: "openai-chat",
              apiKeyMasked: "sk-…1111",
              models: ["gpt-x"],
            },
          ],
          skipped: [{ name: "weird-http-provider", reason: "unsupported_omp_api:weird-http" }],
          error: null,
          evidence: null,
          alternative: null,
        },
      ],
    });
    renderPanel();
    fireEvent.click(screen.getByRole("button", { name: /预览本机 CLI 配置/ }));
    await screen.findByText("omp · OpenAI");

    // 未知 api 只在 skipped 列表中出现原因，不生成候选勾选。
    const skipped = document.querySelector('[data-role="local-cli-skipped"][data-reason="unsupported_omp_api:weird-http"]');
    expect(skipped).toBeTruthy();
    expect(skipped?.textContent).toContain("weird-http-provider");
    expect(screen.queryByRole("checkbox", { name: "选择 weird-http-provider" })).toBeNull();
    // 已知 api 候选勾选仍在。
    expect(screen.getByRole("checkbox", { name: "选择 omp · OpenAI" })).toBeTruthy();
  });

  it("自动同步默认关闭：开关未勾选，状态显示未检查", async () => {
    renderPanel();
    const toggle = (await screen.findByTestId("local-cli-auto-sync-toggle")) as HTMLInputElement;
    expect(toggle.checked).toBe(false);
    expect(screen.getByTestId("local-cli-auto-sync-status").textContent).toContain("最近检查：—");
  });

  it("切换开关调用保存接口并按回显状态更新勾选", async () => {
    vi.mocked(saveLocalCliAutoSync).mockResolvedValue({
      config: { enabled: true, intervalMinutes: 15 },
      state: { lastCheckedAt: 0, lastSyncedAt: 0, fingerprints: {} },
    });
    renderPanel();
    const toggle = (await screen.findByTestId("local-cli-auto-sync-toggle")) as HTMLInputElement;

    fireEvent.click(toggle);
    await waitFor(() => expect(saveLocalCliAutoSync).toHaveBeenCalledWith(true, 5));

    await waitFor(() => expect(toggle.checked).toBe(true));
    const interval = screen.getByTestId("local-cli-auto-sync-interval") as HTMLSelectElement;
    expect(interval.value).toBe("15");
  });

  it("立即同步调用执行接口并展示上次导入 / 跳过计数", async () => {
    vi.mocked(runLocalCliAutoSync).mockResolvedValue({
      enabled: true,
      ran: true,
      reason: "manual",
      checkedAt: 1_700_000_000_000,
      syncedAt: 1_700_000_000_000,
      sources: [],
      importedCount: 2,
      skippedCount: 1,
    });
    renderPanel();
    fireEvent.click(await screen.findByTestId("local-cli-auto-sync-run"));
    await waitFor(() => expect(runLocalCliAutoSync).toHaveBeenCalledTimes(1));
    await waitFor(() =>
      expect(screen.getByTestId("local-cli-auto-sync-status").textContent).toContain("上次导入 2 个，跳过 1 个"),
    );
  });

  it("刷新后回显后端保存的上一轮 lastResult 摘要", async () => {
    vi.mocked(getLocalCliAutoSync).mockResolvedValue({
      config: { enabled: true, intervalMinutes: 5 },
      state: {
        lastCheckedAt: 1_700_000_000_000,
        lastSyncedAt: 1_700_000_000_000,
        fingerprints: {},
        lastResult: {
          enabled: true,
          ran: true,
          reason: "auto",
          checkedAt: 1_700_000_000_000,
          syncedAt: 1_700_000_000_000,
          sources: [],
          importedCount: 3,
          skippedCount: 2,
        },
      },
    });
    renderPanel();
    await waitFor(() =>
      expect(screen.getByTestId("local-cli-auto-sync-status").textContent).toContain(
        "上次导入 3 个，跳过 2 个",
      ),
    );
  });

  it("保存开关失败时展示错误，不保持勾选态", async () => {
    vi.mocked(saveLocalCliAutoSync).mockRejectedValue(new Error("boom"));
    renderPanel();
    const toggle = (await screen.findByTestId("local-cli-auto-sync-toggle")) as HTMLInputElement;

    fireEvent.click(toggle);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("boom");
    expect(toggle.checked).toBe(false);
  });

  it("grokbuild 模型无自带 key 时不成候选，skipped 给出缺 key 原因", async () => {
    vi.mocked(previewLocalCliProviders).mockResolvedValue({
      sources: [
        {
          source: "grokbuild",
          label: "Grok Build",
          status: "empty",
          path: "~/.grok/config.toml",
          candidates: [],
          skipped: [{ name: "keyless-model", reason: "grokbuild_missing_api_key" }],
          error: null,
          evidence: null,
          alternative: null,
        },
      ],
    });
    renderPanel();
    fireEvent.click(screen.getByRole("button", { name: /预览本机 CLI 配置/ }));
    await screen.findByText("keyless-model");

    const skipped = document.querySelector('[data-reason="grokbuild_missing_api_key"]');
    expect(skipped).toBeTruthy();
    // 不出现候选勾选（自动同步开关是另一 checkbox，不计入候选）。
    expect(screen.queryByRole("checkbox", { name: /选择/ })).toBeNull();
    // 无候选来源不出现导入按钮。
    expect(screen.queryByRole("button", { name: /导入所选/ })).toBeNull();
  });
});

// ---------------------------------------------------------------------------
// P6 · 其它应用供应商导入（cc-switch / claude-code / codex / alma / clipboard / link）
// ---------------------------------------------------------------------------

const IMPORT_PREVIEW_CC_SWITCH: ProvidersImportSourcePreview = {
  source: "cc-switch",
  label: "CC Switch",
  status: "ok",
  path: "~/.cc-switch/cc-switch.db",
  candidates: [
    {
      id: "import-cc-switch-aaa111",
      name: "Relay · Claude",
      baseUrl: "https://relay.example.com",
      apiFormat: "anthropic",
      apiKeyMasked: "sk-d••••4f2a",
      models: ["claude-sonnet-4-5"],
      from: "CC Switch · Claude Code",
      ref: "claude/relay-claude",
    },
    {
      id: "import-cc-switch-bbb222",
      name: "Relay · Codex",
      baseUrl: "https://relay.example.com/v1",
      apiFormat: "openai-responses",
      apiKeyMasked: "sk-d••••4f2a",
      models: ["gpt-5-codex"],
      from: "CC Switch · Codex",
      ref: "codex/relay-codex",
    },
  ],
  skipped: [{ name: "Official", reason: "仅为官方登录配置（无第三方地址/密钥），未导入授权账号" }],
  error: null,
};

const IMPORT_PREVIEW_LINK_EMPTY: ProvidersImportSourcePreview = {
  source: "link",
  label: "导入链接",
  status: "empty",
  path: null,
  candidates: [],
  skipped: [{ name: "Relay", reason: "导入链接未带 API Key（缺少 key= 参数）" }],
  error: null,
};

describe("LocalCliImportPanel · P6 供应商导入", () => {
  beforeEach(() => {
    vi.mocked(previewProvidersImport).mockReset();
    vi.mocked(applyProvidersImport).mockReset();
  });

  it("挂载时渲染来源选择器但不自动预览；默认来源为 CC Switch 且不显示粘贴框", () => {
    renderPanel();
    expect(previewProvidersImport).not.toHaveBeenCalled();
    const select = screen.getByTestId("providers-import-source") as HTMLSelectElement;
    expect(select.value).toBe("cc-switch");
    expect(screen.queryByTestId("providers-import-text")).toBeNull();
    expect(screen.getByTestId("providers-import-placeholder").textContent).toContain("不会自动读取系统剪贴板");
  });

  it("选择 cc-switch 预览：展示脱敏候选与跳过原因；勾选后只把选中 id + source 传给应用接口", async () => {
    vi.mocked(previewProvidersImport).mockResolvedValue(IMPORT_PREVIEW_CC_SWITCH);
    vi.mocked(applyProvidersImport).mockResolvedValue({
      ok: true,
      source: "cc-switch",
      imported: [
        {
          id: "import-cc-switch-bbb222",
          name: "Relay · Codex",
          baseUrl: "https://relay.example.com/v1",
          apiKeyMasked: "sk-d••••4f2a",
        },
      ],
      skipped: [
        {
          id: "import-cc-switch-aaa111",
          reason: "id 冲突：台账已存在同 id 供应商，已跳过（不覆盖）",
        },
      ],
    });
    const onImported = vi.fn();
    renderPanel(onImported);

    fireEvent.click(screen.getByTestId("providers-import-preview"));
    await waitFor(() => expect(previewProvidersImport).toHaveBeenCalledWith("cc-switch", undefined));

    expect(await screen.findByText("Relay · Claude")).toBeTruthy();
    expect(screen.getByText("Relay · Codex")).toBeTruthy();
    expect(screen.getAllByText("sk-d••••4f2a").length).toBeGreaterThan(0);
    // 跳过原因展示（官方登录不导入授权账号）。
    const skipped = document.querySelector('[data-role="providers-import-skipped"]');
    expect(skipped?.textContent).toContain("Official");
    expect(skipped?.textContent).toContain("官方登录");

    // 未勾选时应用按钮禁用。
    const applyButton = screen.getByRole("button", { name: /应用所选/ }) as HTMLButtonElement;
    expect(applyButton.disabled).toBe(true);

    fireEvent.click(screen.getByRole("checkbox", { name: "选择导入 Relay · Claude" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "选择导入 Relay · Codex" }));
    await waitFor(() => expect(applyButton.disabled).toBe(false));

    fireEvent.click(applyButton);
    await waitFor(() => expect(applyProvidersImport).toHaveBeenCalledTimes(1));
    expect(applyProvidersImport).toHaveBeenCalledWith(
      "cc-switch",
      ["import-cc-switch-aaa111", "import-cc-switch-bbb222"],
      undefined,
    );
    await waitFor(() => expect(onImported).toHaveBeenCalledTimes(1));
    // 应用汇总：导入 1（id 冲突跳过 1）。
    const summary = await screen.findByTestId("providers-import-apply-summary");
    expect(summary.textContent).toContain("导入 1 个");
    expect(summary.textContent).toContain("跳过 1 个");
    expect(summary.textContent).toContain("id 冲突");
    // 已导入候选从预览列表移除，冲突候选保留。
    await waitFor(() => expect(screen.queryByText("Relay · Codex")).toBeNull());
    expect(screen.getByText("Relay · Claude")).toBeTruthy();
  });

  it("选 codex 时预览只传 source（无需粘贴文本）", async () => {
    vi.mocked(previewProvidersImport).mockResolvedValue({
      source: "codex",
      label: "Codex",
      status: "not_found",
      path: "~/.codex/config.toml",
      candidates: [],
      skipped: [],
      error: null,
    });
    renderPanel();
    fireEvent.change(screen.getByTestId("providers-import-source"), { target: { value: "codex" } });
    fireEvent.click(screen.getByTestId("providers-import-preview"));
    await waitFor(() => expect(previewProvidersImport).toHaveBeenCalledWith("codex", undefined));
    expect(await screen.findByText(/未检测到配置文件/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /应用所选/ })).toBeNull();
  });

  it("clipboard 来源显示粘贴框，预览时把粘贴文本注入接口；切换来源会清空旧预览", async () => {
    vi.mocked(previewProvidersImport).mockResolvedValue({
      source: "clipboard",
      label: "剪贴板",
      status: "parse_error",
      path: null,
      candidates: [],
      skipped: [],
      error: "无法识别剪贴板内容",
    });
    renderPanel();
    fireEvent.change(screen.getByTestId("providers-import-source"), { target: { value: "clipboard" } });
    const textarea = screen.getByTestId("providers-import-text") as HTMLTextAreaElement;
    fireEvent.change(textarea, { target: { value: "curl https://a.example/v1/chat/completions -H 'Authorization: Bearer sk-x'" } });
    fireEvent.click(screen.getByTestId("providers-import-preview"));
    await waitFor(() =>
      expect(previewProvidersImport).toHaveBeenCalledWith(
        "clipboard",
        "curl https://a.example/v1/chat/completions -H 'Authorization: Bearer sk-x'",
      ),
    );
    expect(await screen.findByText(/解析失败：无法识别剪贴板内容/)).toBeTruthy();

    // 切换来源后旧预览被清空。
    fireEvent.change(screen.getByTestId("providers-import-source"), { target: { value: "alma" } });
    expect(document.querySelector('[data-role="providers-import-result"]')).toBeNull();
    expect(screen.queryByTestId("providers-import-text")).toBeNull();
  });

  it("link 来源空态时展示跳过原因与 error 文案（缺 key 链接）", async () => {
    vi.mocked(previewProvidersImport).mockResolvedValue(IMPORT_PREVIEW_LINK_EMPTY);
    renderPanel();
    fireEvent.change(screen.getByTestId("providers-import-source"), { target: { value: "link" } });
    fireEvent.change(screen.getByTestId("providers-import-text"), {
      target: { value: "buddy-switch://import?name=Relay&chat=https://relay.example/v1" },
    });
    fireEvent.click(screen.getByTestId("providers-import-preview"));
    await waitFor(() =>
      expect(previewProvidersImport).toHaveBeenCalledWith(
        "link",
        "buddy-switch://import?name=Relay&chat=https://relay.example/v1",
      ),
    );
    await waitFor(() =>
      expect(document.querySelector('[data-role="providers-import-skipped"]')?.textContent).toContain("缺少 key="),
    );
    expect(screen.queryByRole("button", { name: /应用所选/ })).toBeNull();
  });

  it("预览失败时展示错误且不抛到上层", async () => {
    vi.mocked(previewProvidersImport).mockRejectedValue(new Error("providers_import_boom"));
    renderPanel();
    fireEvent.click(screen.getByTestId("providers-import-preview"));
    await waitFor(() =>
      expect(document.querySelector('[data-role="providers-import"] [role="alert"]')?.textContent).toContain(
        "providers_import_boom",
      ),
    );
  });
});

// ---------------------------------------------------------------------------
// demo 夹具（screenshot-demo.ts 的 providers_import_* case 走这里）：纯内存、id 冲突跳过
// ---------------------------------------------------------------------------

describe("providers-import demo fixtures", () => {
  beforeEach(() => resetDemoProvidersImportState());

  it("preview 返回脱敏候选；apply 只落内存态，重复应用按 id 冲突跳过", () => {
    const preview = demoProvidersImportPreview({ source: "codex" });
    expect(preview.status).toBe("ok");
    expect(preview.candidates.length).toBeGreaterThan(0);
    expect(preview.candidates[0].apiKeyMasked).toContain("•");
    expect(preview.skipped[0].reason).toContain("experimental_bearer_token");

    const id = preview.candidates[0].id;
    const first = demoProvidersImportApply({ source: "codex", candidateIds: [id] });
    expect(first.imported.map((item) => item.id)).toEqual([id]);
    expect(first.skipped).toEqual([]);

    const second = demoProvidersImportApply({ source: "codex", candidateIds: [id] });
    expect(second.imported).toEqual([]);
    expect(second.skipped[0].reason).toContain("id 冲突");

    const unknown = demoProvidersImportApply({ source: "codex", candidateIds: ["nope"] });
    expect(unknown.skipped[0].reason).toContain("未在当前预览候选中找到");
  });

  it("clipboard / link 文本预览：空文本 empty、不可识别 parse_error、可识别 ok", () => {
    expect(demoProvidersImportPreview({ source: "link", text: "  " }).status).toBe("empty");
    expect(demoProvidersImportPreview({ source: "link", text: "random words" }).status).toBe("parse_error");
    expect(
      demoProvidersImportPreview({
        source: "clipboard",
        text: "curl https://a.example/v1/chat/completions -H 'Authorization: Bearer sk-x'",
      }).status,
    ).toBe("ok");
    expect(
      demoProvidersImportPreview({ source: "clipboard", text: "ANTHROPIC_BASE_URL=https://a.example\nANTHROPIC_AUTH_TOKEN=sk-x" })
        .candidates[0].apiFormat,
    ).toBe("anthropic");
  });
});
