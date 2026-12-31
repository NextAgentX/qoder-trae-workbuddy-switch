// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { toast } from "sonner";

import {
  applyAgentBinding,
  listAgentBindings,
  unbindAgentBinding,
  verifyAgentBindings,
} from "@/lib/api/agent-bindings";
import { listGatewayProviders, saveGatewayProvider } from "@/lib/api/providers";
import {
  createUnifiedApiKey,
  getUnifiedGatewayConfig,
  listUnifiedApiKeys,
  revokeUnifiedApiKey,
  saveUnifiedGatewayConfig,
} from "@/lib/api/gateway";
import { getAgentWiringStatus } from "@/lib/api/agent";
import { AgentBindingTab } from "../AgentBindingTab";

// D5 渲染级测试：默认空态 + 显式「添加绑定」抽屉（选目标/供应商/模型 → 保存 → 刷新回显）、
// 编辑回填、解绑二次确认、校验、网关横幅、平台专用 Key 流程。
// 纯逻辑已由 agent-binding-logic.test.ts 覆盖，这里只测 DOM 交互与接线。
vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn() },
}));

vi.mock("react-router-dom", () => ({
  useNavigate: () => vi.fn(),
}));

vi.mock("@/lib/api/agent-bindings", () => ({
  listAgentBindings: vi.fn(),
  applyAgentBinding: vi.fn(),
  unbindAgentBinding: vi.fn(),
  verifyAgentBindings: vi.fn(),
}));

vi.mock("@/lib/api/providers", () => ({
  listGatewayProviders: vi.fn(),
  fetchGatewayProviderModels: vi.fn(),
  saveGatewayProvider: vi.fn(),
  listCustomIcons: vi.fn(),
  upsertCustomIcon: vi.fn(),
  deleteCustomIcon: vi.fn(),
}));

vi.mock("@/lib/api/gateway", () => ({
  getUnifiedGatewayConfig: vi.fn(),
  listUnifiedApiKeys: vi.fn(),
  revokeUnifiedApiKey: vi.fn(),
  saveUnifiedGatewayConfig: vi.fn(),
  createUnifiedApiKey: vi.fn(),
}));

vi.mock("@/lib/api/agent", () => ({
  getAgentWiringStatus: vi.fn(),
}));

const targets = [
  { agentId: "claude-code", label: "Claude Code", installed: true, configPath: "C:\\Users\\demo\\.claude\\settings.json" },
  { agentId: "codex", label: "Codex", installed: true, configPath: "C:\\Users\\demo\\.codex\\config.toml" },
  { agentId: "opencode", label: "OpenCode", installed: true, configPath: "C:\\Users\\demo\\.config\\opencode\\opencode.json" },
  { agentId: "dsh", label: "DSH", installed: false, configPath: "C:\\Users\\demo\\.dsh\\config.json" },
  { agentId: "kimi", label: "Kimi", installed: false, configPath: "C:\\Users\\demo\\.kimi-code\\config.toml" },
  { agentId: "zcode", label: "ZCode", installed: false, configPath: "C:\\Users\\demo\\.zcode\\v2\\provider_config.json" },
  { agentId: "codebuddy", label: "CodeBuddy", installed: false, configPath: "C:\\Users\\demo\\.codebuddy\\models.json" },
  { agentId: "gemini", label: "Gemini", installed: false, configPath: "C:\\Users\\demo\\.gemini\\.env" },
  { agentId: "copilot", label: "GitHub Copilot", installed: false, configPath: "C:\\Users\\demo\\.copilot\\providers.json" },
  { agentId: "pi", label: "Pi", installed: false, configPath: "C:\\Users\\demo\\.pi\\agent\\models.json" },
  { agentId: "grokbuild", label: "Grok Build", installed: false, configPath: "C:\\Users\\demo\\.grok\\config.toml" },
  { agentId: "mcode", label: "MiniMax Code", installed: false, configPath: "C:\\Users\\demo\\.minimax\\config.yaml" },
  { agentId: "agy", label: "Antigravity", installed: false, configPath: "C:\\Users\\demo\\.gemini\\config\\config.json" },
  { agentId: "omp", label: "Oh My Pi", installed: false, configPath: "C:\\Users\\demo\\.omp\\agent\\models.yml" },
];

const seededBindings = [
  {
    agentId: "claude-code",
    providerId: "p_anthropic",
    providerName: "Anthropic",
    model: "claude-sonnet-4-5",
    appliedAt: 1700000000000,
    status: "applied",
  },
  {
    agentId: "codex",
    providerId: "p_openai",
    providerName: "OpenAI",
    model: "gpt-5",
    appliedAt: 1700000000000,
    status: "applied",
  },
];

const providers = [
  {
    id: "p_anthropic",
    name: "Anthropic",
    baseUrl: "https://api.anthropic.com",
    apiKey: "sk-ant-x",
    apiFormat: "anthropic",
    models: ["claude-sonnet-4-5", "claude-opus-4-6"],
    enabled: true,
  },
  {
    id: "p_openai",
    name: "OpenAI",
    baseUrl: "https://api.openai.com/v1",
    apiKey: "sk-oai-y",
    apiFormat: "openai-responses",
    models: ["gpt-5", "gpt-4o"],
    enabled: true,
  },
  {
    id: "p_deepseek",
    name: "DeepSeek",
    baseUrl: "https://api.deepseek.com/v1",
    apiKey: "sk-ds-z",
    apiFormat: "openai-chat",
    models: ["deepseek-chat", "deepseek-reasoner"],
    enabled: true,
  },
];

const unifiedKeys = [
  {
    id: "uk-1",
    name: "Claude Code · Anthropic",
    client: "claude-code",
    revoked: false,
    createdAt: 1700000000000,
    revokedAt: null,
    lastUsedAt: null,
    namespaces: ["p_anthropic"],
    prefix: "bs_",
    suffix: "x",
    bizNamespace: null,
  },
];

const gatewaySnapshot = {
  running: true,
  addr: "127.0.0.1:57892",
  config: {
    enabled: true,
    bind_addr: "127.0.0.1",
    port: 57892,
    allow_non_loopback: false,
    log_keep: 7,
    log_bodies: false,
    per_key_rate_limit: null,
    max_rotate: 3,
    sanitize_fingerprints: true,
    prompt_mode: "off",
    prompt_file: null,
    sticky_ttl_ms: 0,
    max_body_mb: 10,
    namespaces: [],
    default_namespace: null,
  },
  namespaces: [],
  allNamespaces: [],
  namespaceAccounts: {},
  keys: { total: 1, active: 1 },
};

function rowFor(agentId: string): HTMLElement {
  const row = document.querySelector(`[data-role="agent-binding-row"][data-agent-id="${agentId}"]`);
  if (!row) throw new Error(`未找到绑定卡片：${agentId}`);
  return row as HTMLElement;
}

function openAddDrawer(): Promise<HTMLElement> {
  // 空态下工具栏按钮与空态 CTA 同名，统一走工具栏 data-role 定位。
  const trigger = document.querySelector('[data-role="ag-add-btn"]') as HTMLButtonElement;
  fireEvent.click(trigger);
  return screen.findByRole("dialog", { name: "添加 Agent 绑定" });
}

/** v20：在目标 Agent Combobox 中输入过滤并点击匹配选项完成选择。 */
async function selectAgentViaCombobox(dialog: HTMLElement, query: string): Promise<HTMLInputElement> {
  const input = within(dialog).getByLabelText("选择 Agent 目标") as HTMLInputElement;
  fireEvent.focus(input);
  fireEvent.click(input);
  fireEvent.change(input, { target: { value: query } });
  // agentId 用连字符（claude-code），可见文案用空格（Claude Code），正则兼容两种写法。
  const matcher = new RegExp(query.replace(/[-_]/g, "[\\s-]?"), "i");
  const option = await within(dialog).findByRole("option", { name: matcher });
  fireEvent.click(option);
  return input;
}

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(listAgentBindings).mockResolvedValue({ targets, bindings: seededBindings });
  vi.mocked(listGatewayProviders).mockResolvedValue({ providers, presets: [] });
  vi.mocked(saveGatewayProvider).mockResolvedValue({
    id: "p_new",
    name: "新供应商",
    baseUrl: "https://new.example.com",
    apiFormat: "openai-chat",
    models: [],
    enabled: true,
  } as never);
  vi.mocked(listUnifiedApiKeys).mockResolvedValue({ keys: unifiedKeys });
  vi.mocked(getUnifiedGatewayConfig).mockResolvedValue(gatewaySnapshot);
  vi.mocked(applyAgentBinding).mockResolvedValue({ ok: true, message: "已绑定" });
  vi.mocked(unbindAgentBinding).mockResolvedValue({ ok: true, message: "已解除" });
  vi.mocked(revokeUnifiedApiKey).mockResolvedValue({ ok: true });
  vi.mocked(saveUnifiedGatewayConfig).mockResolvedValue({
    ok: true,
    config: gatewaySnapshot.config,
    running: true,
    addr: gatewaySnapshot.addr,
  });
  vi.mocked(verifyAgentBindings).mockResolvedValue({ ok: true, results: [] });
  vi.mocked(getAgentWiringStatus).mockResolvedValue({ targets: [] });
  vi.mocked(createUnifiedApiKey).mockResolvedValue({
    ok: true,
    key: "bs_platform_secret",
    record: { id: "uk-new" } as never,
  });
});

afterEach(() => cleanup());

describe("AgentBindingTab · D5 默认空态", () => {
  it("首次失败不显示零绑定或新增入口，重试可恢复，刷新失败保留并标注快照", async () => {
    vi.mocked(listAgentBindings).mockRejectedValueOnce(new Error("离线"));
    render(<AgentBindingTab />);
    await screen.findByText("加载 Agent 绑定失败");
    expect(document.querySelector('[data-role="ag-count"]')).toBeNull();
    expect(document.querySelector('[data-role="ag-add-btn"]')).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /重试/ }));
    const refresh = await screen.findByRole("button", { name: "刷新" });
    vi.mocked(listAgentBindings).mockRejectedValueOnce(new Error("离线"));
    fireEvent.click(refresh);
    await screen.findByText(/以下为上次结果/);
    expect(document.querySelector('[data-role="ag-count"]')).toBeTruthy();
  });

  it("bindings 为空时展示诚实空态引导与「添加绑定」CTA，且不渲染任何绑定卡片", async () => {
    vi.mocked(listAgentBindings).mockResolvedValue({ targets, bindings: [] });
    render(<AgentBindingTab />);

    await waitFor(() => expect(screen.getByText("还没有 Agent 绑定")).toBeTruthy());
    expect(document.querySelectorAll('[data-role="agent-binding-row"]')).toHaveLength(0);
    const cta = document.querySelector('[data-role="ag-empty-add-btn"]') as HTMLButtonElement;
    expect(cta).toBeTruthy();
    expect(document.querySelector('[data-role="ag-add-btn"]')).toBeTruthy();

    // 空态 CTA 打开添加抽屉。
    fireEvent.click(cta);
    expect(await screen.findByRole("dialog", { name: "添加 Agent 绑定" })).toBeTruthy();
  });

  it("目标 Combobox 对未安装 Agent 诚实标注「未检测到配置文件」且不可选，已安装目标可选", async () => {
    vi.mocked(listAgentBindings).mockResolvedValue({ targets, bindings: [] });
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("还没有 Agent 绑定")).toBeTruthy());

    const dialog = await openAddDrawer();
    // 原生 <select> 也有隐式 combobox 角色，这里按 label 精确定位自定义 Combobox 输入。
    const combobox = within(dialog).getByLabelText("选择 Agent 目标") as HTMLInputElement;
    expect(combobox.getAttribute("role")).toBe("combobox");
    expect(combobox.getAttribute("aria-expanded")).toBe("false");
    fireEvent.focus(combobox);
    fireEvent.click(combobox);
    expect(combobox.getAttribute("aria-expanded")).toBe("true");
    expect(combobox.getAttribute("aria-controls")).toBe("ag-target-listbox");

    const dshOption = within(dialog).getByRole("option", { name: /DSH/ }) as HTMLElement;
    expect(dshOption.textContent).toContain("未检测到配置文件");
    expect(dshOption.getAttribute("aria-disabled")).toBe("true");
    expect(dshOption.dataset.selectable).toBe("false");
    fireEvent.click(dshOption);
    // 不可选目标点击后不改变选中值。
    expect(combobox.value).not.toContain("DSH");

    const claudeOption = within(dialog).getByRole("option", { name: /Claude Code/ }) as HTMLElement;
    expect(claudeOption.textContent).toContain("已安装");
    expect(claudeOption.getAttribute("aria-disabled")).toBe("false");
    expect(claudeOption.dataset.selectable).toBe("true");
  });
});

describe("AgentBindingTab · D5 显式添加保存与刷新回显", () => {
  it("保存按钮不预禁用；空表单点击校验展示摘要并聚焦错误摘要；完整填写后 apply 并在刷新后回显", async () => {
    vi.mocked(listAgentBindings).mockResolvedValue({ targets, bindings: [] });
    // 保存成功后的静默刷新返回新绑定，验证「刷新回显」。
    const echoBinding = {
      agentId: "claude-code",
      providerId: "p_deepseek",
      providerName: "DeepSeek",
      model: "deepseek-chat",
      appliedAt: 1700000000000,
      status: "applied",
    };

    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("还没有 Agent 绑定")).toBeTruthy());

    const dialog = await openAddDrawer();

    // v20：保存按钮不再预禁用（仅 submitting 时禁用）。
    const submit = within(dialog).getByRole("button", { name: /保存绑定/ }) as HTMLButtonElement;
    expect(submit.disabled).toBe(false);
    expect(submit.getAttribute("aria-disabled")).toBe("false");

    // 空表单点击保存：错误摘要 + ag-form-missing 出现，焦点落到可聚焦摘要容器，不调用 apply。
    fireEvent.click(submit);
    const summary = (await waitFor(() => {
      const el = dialog.querySelector('[data-role="ag-error-summary"]');
      expect(el).toBeTruthy();
      return el;
    })) as HTMLElement;
    expect(summary.getAttribute("role")).toBe("alert");
    expect(summary.getAttribute("tabindex")).toBe("-1");
    expect(dialog.querySelector('[data-role="ag-form-missing"]')).toBeTruthy();
    const agentInput = within(dialog).getByLabelText("选择 Agent 目标") as HTMLInputElement;
    await waitFor(() => expect(document.activeElement).toBe(summary));
    expect(agentInput.getAttribute("aria-invalid")).toBe("true");
    expect(applyAgentBinding).not.toHaveBeenCalled();

    // 通过 Combobox 选择目标。
    await selectAgentViaCombobox(dialog, "claude-code");

    // 选供应商：模型仍为空；再次点击保存后摘要仍在，点击摘要「模型」条目可跳到模型字段。
    fireEvent.change(within(dialog).getByLabelText("选择供应商或 Agent"), {
      target: { value: "p_deepseek" },
    });
    fireEvent.click(submit);
    const modelInput = within(dialog).getByLabelText("选择模型") as HTMLInputElement;
    await waitFor(() => expect(dialog.querySelector('[data-role="ag-error-summary"]')).toBeTruthy());
    const modelSummaryLink = within(summary).getByRole("button", { name: /模型/ });
    fireEvent.click(modelSummaryLink);
    await waitFor(() => expect(document.activeElement).toBe(modelInput));

    // 显式输入模型后错误消失（不自动预填模型）。
    expect(modelInput.value).toBe("");
    fireEvent.change(modelInput, { target: { value: "deepseek-chat" } });
    await waitFor(() => expect(dialog.querySelector('[data-role="ag-error-summary"]')).toBeNull());
    expect(dialog.querySelector('[data-role="ag-form-missing"]')).toBeNull();

    // 仅让保存后的静默刷新拿到回显绑定（挂载加载已消费持久空列表）。
    vi.mocked(listAgentBindings).mockResolvedValueOnce({ targets, bindings: [echoBinding] });
    fireEvent.click(submit);

    await waitFor(() =>
      expect(applyAgentBinding).toHaveBeenCalledWith({
        agentId: "claude-code",
        providerId: "p_deepseek",
        model: "deepseek-chat",
      }),
    );

    // 抽屉关闭 + 静默刷新回显卡片。
    await waitFor(() => expect(document.querySelector('[data-role="agent-binding-row"][data-agent-id="claude-code"]')).toBeTruthy());
    expect(screen.getByText(/DeepSeek · deepseek-chat/)).toBeTruthy();
  });

  it("保存失败时抽屉内展示错误且不关闭，可修改后重试", async () => {
    vi.mocked(listAgentBindings).mockResolvedValue({ targets, bindings: [] });
    vi.mocked(applyAgentBinding).mockRejectedValueOnce(new Error("后端校验失败：模型不在目录"));
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("还没有 Agent 绑定")).toBeTruthy());

    const dialog = await openAddDrawer();
    await selectAgentViaCombobox(dialog, "codex");
    fireEvent.change(within(dialog).getByLabelText("选择供应商或 Agent"), { target: { value: "p_openai" } });
    fireEvent.change(within(dialog).getByLabelText("选择模型"), { target: { value: "gpt-5" } });
    const submit = within(dialog).getByRole("button", { name: /保存绑定/ }) as HTMLButtonElement;
    await waitFor(() => expect(submit.disabled).toBe(false));
    fireEvent.click(submit);

    await waitFor(() => expect(dialog.querySelector('[data-role="ag-form-error"]')).toBeTruthy());
    expect(dialog.textContent).toContain("模型不在目录");
    // 抽屉仍在（未关闭）。
    expect(screen.queryByRole("dialog", { name: "添加 Agent 绑定" })).toBeTruthy();
  });
});

describe("AgentBindingTab · D5 编辑已有绑定", () => {
  it("点编辑打开回填抽屉，改模型后以同一 agentId 显式保存", async () => {
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("Claude Code")).toBeTruthy());

    const row = rowFor("claude-code");
    fireEvent.click(within(row).getByRole("button", { name: /编辑/ }));

    const dialog = await screen.findByRole("dialog", { name: "编辑绑定 · Claude Code" });
    const agentCombobox = within(dialog).getByLabelText("选择 Agent 目标") as HTMLInputElement;
    expect(agentCombobox.value).toContain("Claude Code");
    expect(agentCombobox.disabled).toBe(true);
    expect(agentCombobox.getAttribute("role")).toBe("combobox");
    const providerSelect = within(dialog).getByLabelText("选择供应商或 Agent") as HTMLSelectElement;
    expect(providerSelect.value).toBe("p_anthropic");
    const modelInput = within(dialog).getByLabelText("选择模型") as HTMLInputElement;
    expect(modelInput.value).toBe("claude-sonnet-4-5");

    fireEvent.change(modelInput, { target: { value: "claude-opus-4-6" } });
    const save = within(dialog).getByRole("button", { name: /保存修改/ }) as HTMLButtonElement;
    await waitFor(() => expect(save.disabled).toBe(false));
    fireEvent.click(save);

    await waitFor(() =>
      expect(applyAgentBinding).toHaveBeenCalledWith({
        agentId: "claude-code",
        providerId: "p_anthropic",
        model: "claude-opus-4-6",
      }),
    );
  });
});

describe("AgentBindingTab · D5 删除（解绑二次确认）", () => {
  it("确认解绑调用 unbind；勾选吊销时同时调用 revokeUnifiedApiKey", async () => {
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("Claude Code")).toBeTruthy());

    fireEvent.click(within(rowFor("claude-code")).getByRole("button", { name: /解绑/ }));
    const dialog = await screen.findByRole("dialog", { name: "解绑 Agent · Claude Code" });
    const checkbox = within(dialog).getByRole("checkbox") as HTMLInputElement;
    expect(checkbox.checked).toBe(true);
    expect(within(dialog).getByText(/同时吊销专用 Key/)).toBeTruthy();

    fireEvent.click(within(dialog).getByRole("button", { name: "确认解绑" }));
    await waitFor(() => expect(unbindAgentBinding).toHaveBeenCalledWith("claude-code"));
    expect(revokeUnifiedApiKey).toHaveBeenCalledWith("uk-1");
  });

  it("解绑接口失败时提示错误，且不调用吊销", async () => {
    vi.mocked(unbindAgentBinding).mockRejectedValueOnce(new Error("网络中断"));
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("Claude Code")).toBeTruthy());

    fireEvent.click(within(rowFor("claude-code")).getByRole("button", { name: /解绑/ }));
    const dialog = await screen.findByRole("dialog", { name: "解绑 Agent · Claude Code" });
    fireEvent.click(within(dialog).getByRole("button", { name: "确认解绑" }));

    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(expect.stringContaining("解除绑定失败")));
    expect(revokeUnifiedApiKey).not.toHaveBeenCalled();
  });
});

describe("AgentBindingTab · 校验与网关横幅", () => {
  it("行内「校验」调用 verifyAgentBindings(agentId)；「校验全部」无参调用", async () => {
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("Claude Code")).toBeTruthy());

    fireEvent.click(within(rowFor("claude-code")).getByRole("button", { name: "校验" }));
    await waitFor(() => expect(verifyAgentBindings).toHaveBeenCalledWith("claude-code"));

    const verifyAll = screen.getByRole("button", { name: /校验全部/ }) as HTMLButtonElement;
    expect(verifyAll.disabled).toBe(false);
    fireEvent.click(verifyAll);
    await waitFor(() => expect(verifyAgentBindings).toHaveBeenCalledWith());
  });

  it("网关停止时显示横幅，点「启动网关」调用 saveUnifiedGatewayConfig", async () => {
    vi.mocked(getUnifiedGatewayConfig).mockResolvedValueOnce({ ...gatewaySnapshot, running: false });
    render(<AgentBindingTab />);

    const startButton = await screen.findByRole("button", { name: /启动网关/ });
    fireEvent.click(startButton);
    await waitFor(() =>
      expect(saveUnifiedGatewayConfig).toHaveBeenCalledWith(
        expect.objectContaining({ enabled: true, port: 57892 }),
      ),
    );
  });

  it("drift 卡片折叠展示 agent_wiring driftEntries（key/state/当前→期望）", async () => {
    vi.mocked(getAgentWiringStatus).mockResolvedValueOnce({
      targets: [
        {
          target: "claude-code",
          name: "Claude Code",
          format: "json",
          path: "C:\\Users\\demo\\.claude\\settings.json",
          status: "drifted",
          fingerprint: "fp-1",
          appliedAt: null,
          driftEntries: [
            { key: "model", current: "old-model", desired: "new-model", state: "changed" },
            { key: "base_url", current: "https://old.example", desired: "https://new.example", state: "changed" },
          ],
        },
      ],
    });
    vi.mocked(verifyAgentBindings).mockResolvedValueOnce({
      ok: false,
      results: [{ agentId: "claude-code", status: "drift", detail: "配置漂移" }],
    });

    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("Claude Code")).toBeTruthy());
    fireEvent.click(screen.getByRole("button", { name: /校验全部/ }));

    await waitFor(() => expect(document.querySelector('[data-role="ag-drift-block"]')).toBeTruthy());
    const details = document.querySelector('[data-role="ag-drift-details"]') as HTMLElement | null;
    expect(details).toBeTruthy();
    expect(details?.textContent).toContain("2 个字段");
    expect(details?.textContent).toContain("old-model");
    expect(details?.textContent).toContain("new-model");
    expect(document.querySelectorAll('[data-role="ag-drift-entry"]')).toHaveLength(2);
  });
});

describe("AgentBindingTab · §13.2 平台订阅账号显式绑定", () => {
  it("添加抽屉选可用平台 → 建专用 Key 并带 platform 载荷 apply", async () => {
    vi.mocked(listAgentBindings).mockResolvedValue({ targets, bindings: [] });
    vi.mocked(listGatewayProviders).mockResolvedValueOnce({
      providers: [],
      presets: [],
      platformProviders: [
        {
          id: "wb-cn",
          name: "WorkBuddy 国内版",
          kind: "platform",
          readOnly: true,
          enabled: true,
          accountCount: 2,
          usableAccountCount: 2,
          models: ["deepseek-chat", "gpt-5"],
        },
        {
          id: "trae-cn",
          name: "Trae 国内版",
          kind: "platform",
          readOnly: true,
          enabled: true,
          accountCount: 0,
          usableAccountCount: 0,
          models: [],
        },
      ],
    });
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("还没有 Agent 绑定")).toBeTruthy());

    const dialog = await openAddDrawer();
    await selectAgentViaCombobox(dialog, "claude-code");

    const providerSelect = within(dialog).getByLabelText("选择供应商或 Agent") as HTMLSelectElement;
    const wbOption = within(dialog).getByRole("option", { name: /WorkBuddy 国内版/ }) as HTMLOptionElement;
    expect(wbOption.disabled).toBe(false);
    const traeOption = within(dialog).getByRole("option", { name: /Trae 国内版/ }) as HTMLOptionElement;
    expect(traeOption.disabled).toBe(true);

    fireEvent.change(providerSelect, { target: { value: "wb-cn" } });
    const modelInput = within(dialog).getByLabelText("选择模型") as HTMLInputElement;
    fireEvent.change(modelInput, { target: { value: "deepseek-chat" } });

    const hint = dialog.querySelector('[data-role="ag-form-platform-hint"]');
    expect(hint?.textContent).toContain("只读");
    expect(hint?.textContent).toContain("2 个可用账号");

    const submit = within(dialog).getByRole("button", { name: /保存绑定/ }) as HTMLButtonElement;
    await waitFor(() => expect(submit.disabled).toBe(false));
    fireEvent.click(submit);

    await waitFor(() =>
      expect(createUnifiedApiKey).toHaveBeenCalledWith(
        expect.stringContaining("WorkBuddy"),
        ["wb-cn"],
        null,
        null,
        "claude-code",
        null,
        ["deepseek-chat"],
      ),
    );
    await waitFor(() =>
      expect(applyAgentBinding).toHaveBeenCalledWith(
        expect.objectContaining({
          agentId: "claude-code",
          providerId: "wb-cn",
          model: "deepseek-chat",
          apiKey: "bs_platform_secret",
          keyId: "uk-new",
          gatewayBaseUrl: "http://127.0.0.1:57892/v1",
          models: ["deepseek-chat", "gpt-5"],
        }),
      ),
    );
  });
});

describe("AgentBindingTab · v19 A1 空态三步指引与目标预览", () => {
  it("空态展示三步指引；「查看可绑定目标 (N)」切换预览并列出 label 与已检测/未检测", async () => {
    vi.mocked(listAgentBindings).mockResolvedValue({ targets, bindings: [] });
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("还没有 Agent 绑定")).toBeTruthy());

    // 三步指引：1 添加绑定 → 2 选择目标 Agent 与供应商 / 模型 → 3 保存写入本机配置。
    const steps = document.querySelector('[data-role="ag-empty-steps"]') as HTMLElement;
    expect(steps).toBeTruthy();
    expect(steps.textContent).toContain("添加绑定");
    expect(steps.textContent).toContain("选择目标 Agent 与供应商 / 模型");
    expect(steps.textContent).toContain("保存写入本机配置");

    const toggle = document.querySelector('[data-role="ag-target-preview-toggle"]') as HTMLButtonElement;
    expect(toggle).toBeTruthy();
    expect(toggle.textContent).toContain("查看可绑定目标 (14)");
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(document.querySelector('[data-role="ag-target-preview"]')).toBeNull();

    fireEvent.click(toggle);
    const preview = (await waitFor(() =>
      document.querySelector('[data-role="ag-target-preview"]'),
    )) as HTMLElement;
    expect(preview).toBeTruthy();
    expect(toggle.getAttribute("aria-expanded")).toBe("true");

    const items = preview.querySelectorAll('[data-role="ag-target-preview-item"]');
    expect(items).toHaveLength(14);
    expect(preview.textContent).toContain("Claude Code");
    expect(preview.textContent).toContain("已检测");
    expect(preview.textContent).toContain("未检测");

    // 再次点击收起。
    fireEvent.click(toggle);
    await waitFor(() => expect(document.querySelector('[data-role="ag-target-preview"]')).toBeNull());
  });
});

describe("AgentBindingTab · v20 表单点击校验与 aria", () => {
  it("三字段 aria-required；保存按钮初始可点；点击失败后摘要/缺失清单/aria-invalid 出现并聚焦错误摘要；摘要条目可跳转；改对后清除", async () => {
    vi.mocked(listAgentBindings).mockResolvedValue({ targets, bindings: [] });
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("还没有 Agent 绑定")).toBeTruthy());
    const dialog = await openAddDrawer();

    const agent = within(dialog).getByLabelText("选择 Agent 目标") as HTMLInputElement;
    const provider = within(dialog).getByLabelText("选择供应商或 Agent") as HTMLSelectElement;
    const model = within(dialog).getByLabelText("选择模型") as HTMLInputElement;
    expect(agent.getAttribute("aria-required")).toBe("true");
    expect(provider.getAttribute("aria-required")).toBe("true");
    expect(model.getAttribute("aria-required")).toBe("true");

    // v20：初始不预禁用；缺失清单在点击保存前不展示（避免提前报错）。
    const submit = within(dialog).getByRole("button", { name: /保存绑定/ }) as HTMLButtonElement;
    expect(submit.disabled).toBe(false);
    expect(submit.getAttribute("aria-disabled")).toBe("false");
    expect(dialog.querySelector('[data-role="ag-form-missing"]')).toBeNull();
    expect(dialog.querySelector('[data-role="ag-error-summary"]')).toBeNull();
    // footer 阻塞原因作为持续引导保留。
    expect(dialog.querySelector('[data-role="ag-form-block-reason"]')).toBeTruthy();

    // 点击保存失败：摘要 + 缺失清单 + 三字段 aria-invalid，焦点落到可聚焦错误摘要容器。
    fireEvent.click(submit);
    const summary = (await waitFor(() => {
      const el = dialog.querySelector('[data-role="ag-error-summary"]');
      expect(el).toBeTruthy();
      return el;
    })) as HTMLElement;
    expect(summary.getAttribute("role")).toBe("alert");
    expect(summary.getAttribute("tabindex")).toBe("-1");
    await waitFor(() => expect(document.activeElement).toBe(summary));
    const missing = dialog.querySelector('[data-role="ag-form-missing"]') as HTMLElement;
    expect(missing.textContent).toContain("目标 Agent");
    expect(missing.textContent).toContain("供应商");
    expect(missing.textContent).toContain("模型");
    expect(agent.getAttribute("aria-invalid")).toBe("true");
    expect(provider.getAttribute("aria-invalid")).toBe("true");
    expect(model.getAttribute("aria-invalid")).toBe("true");

    // 摘要条目可点击跳转到对应字段（焦点从摘要容器移到供应商下拉）。
    const providerSummaryLink = within(summary).getByRole("button", { name: /供应商/ });
    fireEvent.click(providerSummaryLink);
    await waitFor(() => expect(document.activeElement).toBe(provider));

    // 完整填写后：aria-invalid 清除、摘要 / 缺失清单 / footer 阻塞原因消失。
    await selectAgentViaCombobox(dialog, "claude-code");
    fireEvent.change(provider, { target: { value: "p_deepseek" } });
    fireEvent.change(model, { target: { value: "deepseek-chat" } });

    await waitFor(() => expect(dialog.querySelector('[data-role="ag-error-summary"]')).toBeNull());
    expect(dialog.querySelector('[data-role="ag-form-missing"]')).toBeNull();
    expect(dialog.querySelector('[data-role="ag-form-block-reason"]')).toBeNull();
    expect(agent.getAttribute("aria-invalid")).toBe("false");
    expect(provider.getAttribute("aria-invalid")).toBe("false");
    expect(model.getAttribute("aria-invalid")).toBe("false");
    expect(submit.disabled).toBe(false);
  });
});

describe("AgentBindingTab · v20 目标 Combobox 键盘 / 过滤 / 空态", () => {
  it("↑↓ 移动高亮、Enter 选中；无匹配空态可清空；Esc 先关浮层且不关闭抽屉", async () => {
    vi.mocked(listAgentBindings).mockResolvedValue({ targets, bindings: [] });
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("还没有 Agent 绑定")).toBeTruthy());
    const dialog = await openAddDrawer();
    const input = within(dialog).getByLabelText("选择 Agent 目标") as HTMLInputElement;

    fireEvent.focus(input);
    fireEvent.click(input);
    await waitFor(() => expect(input.getAttribute("aria-expanded")).toBe("true"));
    // 初始高亮第一个可选目标（claude-code）。
    const firstOption = within(dialog).getByRole("option", { name: /Claude Code/ });
    expect(firstOption.id).toBe(input.getAttribute("aria-activedescendant"));

    // ArrowDown 跳到 codex（前三个已安装，均可选）。
    fireEvent.keyDown(input, { key: "ArrowDown" });
    await waitFor(() => expect(input.getAttribute("aria-activedescendant")).toContain("codex"));
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(input.value).toContain("Codex"));
    expect(input.getAttribute("aria-expanded")).toBe("false");

    // 重新打开并输入无匹配词：空态 + 清空按钮。
    fireEvent.focus(input);
    fireEvent.click(input);
    fireEvent.change(input, { target: { value: "zzz-no-match" } });
    await within(dialog).findByRole("button", { name: "清除搜索" });
    expect(dialog.querySelector('[data-role="ag-form-agent-empty"]')).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: "清除搜索" }));
    await waitFor(() => expect(dialog.querySelector('[data-role="ag-form-agent-empty"]')).toBeNull());
    expect(input.value).toBe("");

    // Esc 只关浮层，外层绑定抽屉仍在。
    fireEvent.change(input, { target: { value: "claude" } });
    await waitFor(() => expect(within(dialog).getByRole("option", { name: /Claude Code/ })).toBeTruthy());
    fireEvent.keyDown(input, { key: "Escape" });
    await waitFor(() => expect(input.getAttribute("aria-expanded")).toBe("false"));
    expect(screen.queryByRole("dialog", { name: "添加 Agent 绑定" })).toBeTruthy();
  });
});

describe("AgentBindingTab · v20 嵌套添加供应商保留草稿", () => {
  it("「＋ 添加供应商…」叠开新增抽屉；保存后刷新并自动选中，绑定表单草稿保留", async () => {
    vi.mocked(listAgentBindings).mockResolvedValue({ targets, bindings: [] });
    const extraProviders: any[] = [];
    vi.mocked(listGatewayProviders).mockImplementation(async () => ({
      providers: [...providers, ...extraProviders],
      presets: [],
    }));
    vi.mocked(saveGatewayProvider).mockImplementation(async (payload: any) => {
      const saved = {
        id: "p_new",
        name: payload?.name ?? "新供应商",
        baseUrl: payload?.baseUrl ?? "",
        apiFormat: payload?.apiFormat ?? "openai-chat",
        models: [],
        enabled: true,
      };
      extraProviders.length = 0;
      extraProviders.push(saved);
      return saved as never;
    });

    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("还没有 Agent 绑定")).toBeTruthy());
    const dialog = await openAddDrawer();

    await selectAgentViaCombobox(dialog, "claude-code");
    const providerSelect = within(dialog).getByLabelText("选择供应商或 Agent") as HTMLSelectElement;
    fireEvent.change(providerSelect, { target: { value: "p_deepseek" } });
    const modelInput = within(dialog).getByLabelText("选择模型") as HTMLInputElement;
    fireEvent.change(modelInput, { target: { value: "deepseek-chat" } });

    // 「＋ 添加供应商…」不再 navigate，而是叠开嵌套新增抽屉。
    // 真实点击 <select> 选项会先聚焦 select；测试里显式 focus，使嵌套抽屉关闭后
    // 焦点回到供应商下拉（而非 Agent 输入框），避免 Combobox 因 focus 重新展开。
    fireEvent.focus(providerSelect);
    fireEvent.change(providerSelect, { target: { value: "__add__" } });
    const nested = await screen.findByRole("dialog", { name: "添加供应商" });
    expect(nested).toBeTruthy();
    expect(screen.getByRole("dialog", { name: "添加 Agent 绑定" })).toBeTruthy();

    fireEvent.change(within(nested).getByLabelText("供应商名称"), { target: { value: "新供应商" } });
    fireEvent.change(within(nested).getByLabelText("Base URL"), {
      target: { value: "https://new.example.com/v1" },
    });
    fireEvent.click(within(nested).getByRole("button", { name: /保存供应商/ }));

    await waitFor(() =>
      expect(saveGatewayProvider).toHaveBeenCalledWith(expect.objectContaining({ name: "新供应商" })),
    );
    // 嵌套抽屉关闭，回到绑定抽屉。
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "添加供应商" })).toBeNull());

    const bindingDialog = screen.getByRole("dialog", { name: "添加 Agent 绑定" });
    await waitFor(() =>
      expect(
        (within(bindingDialog).getByLabelText("选择供应商或 Agent") as HTMLSelectElement).value,
      ).toBe("p_new"),
    );
    const agentInput = within(bindingDialog).getByLabelText("选择 Agent 目标") as HTMLInputElement;
    expect(agentInput.value).toContain("Claude Code");
    const modelAfter = within(bindingDialog).getByLabelText("选择模型") as HTMLInputElement;
    expect(modelAfter.value).toBe("deepseek-chat");
    // 绑定尚未提交。
    expect(applyAgentBinding).not.toHaveBeenCalled();
  });
});
