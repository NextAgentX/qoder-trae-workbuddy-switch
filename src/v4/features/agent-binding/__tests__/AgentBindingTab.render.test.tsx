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
import { listGatewayProviders } from "@/lib/api/providers";
import {
  createUnifiedApiKey,
  getUnifiedGatewayConfig,
  listUnifiedApiKeys,
  revokeUnifiedApiKey,
  saveUnifiedGatewayConfig,
} from "@/lib/api/gateway";
import { getAgentWiringStatus } from "@/lib/api/agent";
import { AgentBindingTab } from "../AgentBindingTab";

// 渲染级测试：行内绑定下拉（供应商 / 模型 → apply 回调）、解绑 / 吊销 Key、
// 网关停止横幅、校验全部。纯逻辑已由 agent-binding-logic.test.ts 覆盖，这里只测 DOM 交互。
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

const bindings = [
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
  if (!row) throw new Error(`未找到 agent 行：${agentId}`);
  return row as HTMLElement;
}

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(listAgentBindings).mockResolvedValue({ targets, bindings });
  vi.mocked(listGatewayProviders).mockResolvedValue({ providers, presets: [] });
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

describe("AgentBindingTab · 行内绑定下拉", () => {
  it("选择供应商后联动模型下拉，点「重新应用」以所选值调用 applyAgentBinding", async () => {
    render(<AgentBindingTab />);

    await waitFor(() => expect(screen.getByText("Claude Code")).toBeTruthy());

    const row = rowFor("claude-code");
    const providerSelect = within(row).getByLabelText("选择供应商 Claude Code") as HTMLSelectElement;
    expect(providerSelect.value).toBe("p_anthropic");

    // 切换供应商 → 自动带出该供应商第一个模型。
    fireEvent.change(providerSelect, { target: { value: "p_deepseek" } });
    const modelSelect = (await within(row).findByLabelText("选择模型 Claude Code")) as HTMLSelectElement;
    await waitFor(() => expect(modelSelect.value).toBe("deepseek-chat"));

    // 再手动改模型。
    fireEvent.change(modelSelect, { target: { value: "deepseek-reasoner" } });

    const applyButton = within(row).getByRole("button", { name: /重新应用/ }) as HTMLButtonElement;
    expect(applyButton.disabled).toBe(false);
    fireEvent.click(applyButton);

    await waitFor(() =>
      expect(applyAgentBinding).toHaveBeenCalledWith({
        agentId: "claude-code",
        providerId: "p_deepseek",
        model: "deepseek-reasoner",
      }),
    );
  });

  it("dsh 已落地可写：不再展示「暂不可写」；未选供应商时由表单校验禁用应用，选供应商后可提交", async () => {
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("DSH")).toBeTruthy());

    const row = rowFor("dsh");

    // 元数据已解除 fail-closed：无「暂不可写」按钮与禁用原因提示，供应商下拉可用。
    expect(within(row).queryByRole("button", { name: /暂不可写/ })).toBeNull();
    expect(row.querySelector('[data-role="ag-disabled-dsh"]')).toBeNull();
    const providerSelect = within(row).getByLabelText("选择供应商 DSH") as HTMLSelectElement;
    expect(providerSelect.disabled).toBe(false);

    // 未选供应商：通用表单门禁拦截（validateBindingForm → 请选择供应商），不调用 apply。
    const applyButton = within(row).getByRole("button", { name: /应用绑定/ }) as HTMLButtonElement;
    expect(applyButton.disabled).toBe(true);
    expect(applyButton.title).toContain("供应商");
    fireEvent.click(applyButton);
    expect(applyAgentBinding).not.toHaveBeenCalled();

    // 选择供应商后模型自动带出，应用按钮解锁并以 dsh 提交（后端三件联动已落地）。
    fireEvent.change(providerSelect, { target: { value: "p_deepseek" } });
    const modelSelect = (await within(row).findByLabelText("选择模型 DSH")) as HTMLSelectElement;
    await waitFor(() => expect(modelSelect.value).toBe("deepseek-chat"));
    await waitFor(() => expect(applyButton.disabled).toBe(false));
    fireEvent.click(applyButton);
    await waitFor(() =>
      expect(applyAgentBinding).toHaveBeenCalledWith({
        agentId: "dsh",
        providerId: "p_deepseek",
        model: "deepseek-chat",
      }),
    );
  });

  it("模型字段为可输入框：供应商无候选模型时仍可手输并应用（A2-05）", async () => {
    vi.mocked(listGatewayProviders).mockResolvedValueOnce({
      providers: [
        {
          id: "p_empty",
          name: "空模型供应商",
          baseUrl: "https://x.example/v1",
          apiKey: "k",
          apiFormat: "openai-chat",
          models: [],
          enabled: true,
        },
      ],
      presets: [],
    });
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("Claude Code")).toBeTruthy());

    const row = rowFor("claude-code");
    const providerSelect = within(row).getByLabelText("选择供应商 Claude Code") as HTMLSelectElement;
    fireEvent.change(providerSelect, { target: { value: "p_empty" } });

    const modelInput = (await within(row).findByLabelText("选择模型 Claude Code")) as HTMLInputElement;
    expect(modelInput.disabled).toBe(false);
    fireEvent.change(modelInput, { target: { value: "manual-model-x" } });

    const applyButton = within(row).getByRole("button", { name: /重新应用/ }) as HTMLButtonElement;
    await waitFor(() => expect(applyButton.disabled).toBe(false));
    fireEvent.click(applyButton);

    await waitFor(() =>
      expect(applyAgentBinding).toHaveBeenCalledWith(
        expect.objectContaining({ providerId: "p_empty", model: "manual-model-x" }),
      ),
    );
  });
});

describe("AgentBindingTab · 解绑 / 吊销 Key", () => {
  it("确认解绑调用 unbind；勾选吊销时同时调用 revokeUnifiedApiKey", async () => {
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("Claude Code")).toBeTruthy());

    const row = rowFor("claude-code");
    fireEvent.click(within(row).getByRole("button", { name: /解绑/ }));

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

  it("解绑成功但吊销 Key 失败时：解绑已调用，错误 toast 提示手动处理", async () => {
    vi.mocked(revokeUnifiedApiKey).mockRejectedValueOnce(new Error("key 已被删除"));
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("Claude Code")).toBeTruthy());

    fireEvent.click(within(rowFor("claude-code")).getByRole("button", { name: /解绑/ }));
    const dialog = await screen.findByRole("dialog", { name: "解绑 Agent · Claude Code" });
    fireEvent.click(within(dialog).getByRole("button", { name: "确认解绑" }));

    await waitFor(() => expect(unbindAgentBinding).toHaveBeenCalledWith("claude-code"));
    expect(revokeUnifiedApiKey).toHaveBeenCalledWith("uk-1");
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(expect.stringContaining("专用 Key 吊销失败")));
  });
});

describe("AgentBindingTab · 网关横幅与校验", () => {
  it("网关停止时显示横幅，点「启动网关」调用 saveUnifiedGatewayConfig", async () => {
    vi.mocked(getUnifiedGatewayConfig).mockResolvedValueOnce({ ...gatewaySnapshot, running: false });
    render(<AgentBindingTab />);

    const startButton = await screen.findByRole("button", { name: /启动网关/ });
    expect(screen.getByRole("button", { name: /启动网关/ })).toBeTruthy();
    fireEvent.click(startButton);

    await waitFor(() =>
      expect(saveUnifiedGatewayConfig).toHaveBeenCalledWith(
        expect.objectContaining({ enabled: true, port: 57892 }),
      ),
    );
  });

  it("「校验全部」调用 verifyAgentBindings（无参）", async () => {
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("Claude Code")).toBeTruthy());

    const verifyAll = screen.getByRole("button", { name: /校验全部/ }) as HTMLButtonElement;
    expect(verifyAll.disabled).toBe(false);
    fireEvent.click(verifyAll);

    await waitFor(() => expect(verifyAgentBindings).toHaveBeenCalledWith());
  });
});

describe("AgentBindingTab · 漂移字段详情（A2-12）", () => {
  it("drift 行折叠展示 agent_wiring driftEntries（key/state/当前→期望）", async () => {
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

    await waitFor(() =>
      expect(document.querySelector('[data-role="ag-drift-block"]')).toBeTruthy(),
    );
    const details = document.querySelector('[data-role="ag-drift-details"]') as HTMLElement | null;
    expect(details).toBeTruthy();
    expect(details?.textContent).toContain("2 个字段");
    expect(details?.textContent).toContain("model");
    expect(details?.textContent).toContain("old-model");
    expect(details?.textContent).toContain("new-model");
    expect(details?.textContent).toContain("base_url");

    const entries = document.querySelectorAll('[data-role="ag-drift-entry"]');
    expect(entries).toHaveLength(2);
    expect(entries[0]?.getAttribute("data-field")).toBe("model");
  });
});

describe("AgentBindingTab · §13.2 平台订阅账号绑定", () => {
  it("平台分组渲染：无账号平台禁用；选可用平台后建专用 Key 并带 platform 载荷 apply", async () => {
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
    await waitFor(() => expect(screen.getByText("Claude Code")).toBeTruthy());

    const row = rowFor("claude-code");
    const select = within(row).getByLabelText("选择供应商 Claude Code") as HTMLSelectElement;

    // 平台 optgroup 选项：可用可选，无账号禁用。
    const wbOption = within(row).getByRole("option", { name: /WorkBuddy 国内版/ }) as HTMLOptionElement;
    expect(wbOption.disabled).toBe(false);
    const traeOption = within(row).getByRole("option", { name: /Trae 国内版/ }) as HTMLOptionElement;
    expect(traeOption.disabled).toBe(true);

    fireEvent.change(select, { target: { value: "wb-cn" } });
    const modelInput = (await within(row).findByLabelText("选择模型 Claude Code")) as HTMLInputElement;
    await waitFor(() => expect(modelInput.value).toBe("deepseek-chat"));

    // 只读提示与账号数。
    const hint = row.querySelector('[data-role="ag-platform-hint"]');
    expect(hint?.textContent).toContain("只读");
    expect(hint?.textContent).toContain("2 个可用账号");

    // 字符串模型通道无真实档位：UI 诚实展示禁用说明，不渲染可勾选 chips。
    const effortNote = row.querySelector('[data-role="ag-effort-unavailable"]');
    expect(effortNote?.textContent).toContain("暂无平台下发的思考档位数据");
    expect(row.querySelector('[data-role="ag-effort-chip"]')).toBeNull();

    const applyButton = within(row).getByRole("button", { name: /重新应用/ }) as HTMLButtonElement;
    await waitFor(() => expect(applyButton.disabled).toBe(false));
    fireEvent.click(applyButton);

    // 先为该 Agent + 命名空间创建专用 Key（client=agentId，models=所选模型）。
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
    // apply 携带明文 Key / keyId / 网关地址 / 模型目录。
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

  it("平台无可用账号时应用按钮禁用，且不调用 apply / 建 Key", async () => {
    vi.mocked(listGatewayProviders).mockResolvedValueOnce({
      providers: [],
      presets: [],
      platformProviders: [
        {
          id: "qoder-cn",
          name: "Qoder 国内版",
          kind: "platform",
          readOnly: true,
          enabled: true,
          accountCount: 0,
          usableAccountCount: 0,
          models: ["qoder-model"],
        },
      ],
    });
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("Claude Code")).toBeTruthy());

    const row = rowFor("claude-code");
    const select = within(row).getByLabelText("选择供应商 Claude Code") as HTMLSelectElement;
    // jsdom 不强制 disabled option 的选择约束，直接触发 change 验证表单门禁。
    fireEvent.change(select, { target: { value: "qoder-cn" } });
    const applyButton = within(row).getByRole("button", { name: /重新应用/ }) as HTMLButtonElement;
    await waitFor(() => expect(applyButton.disabled).toBe(true));
    fireEvent.click(applyButton);
    expect(applyAgentBinding).not.toHaveBeenCalled();
    expect(createUnifiedApiKey).not.toHaveBeenCalled();
  });

  it("平台模型带真实档位：渲染 chips，取消档位后 apply 提交子集 reasoningEfforts", async () => {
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
          models: [
            { id: "deepseek-chat", reasoningEfforts: ["low", "high"], defaultEffort: "high" },
            { id: "gpt-5" },
          ],
        },
      ],
    });
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("Claude Code")).toBeTruthy());

    const row = rowFor("claude-code");
    const select = within(row).getByLabelText("选择供应商 Claude Code") as HTMLSelectElement;
    fireEvent.change(select, { target: { value: "wb-cn" } });

    const modelInput = (await within(row).findByLabelText("选择模型 Claude Code")) as HTMLInputElement;
    await waitFor(() => expect(modelInput.value).toBe("deepseek-chat"));

    // 默认全选：low / high 两个 chip 均勾选，high 标记默认档。
    const lowChip = (await within(row).findByRole("checkbox", { name: /low/ })) as HTMLInputElement;
    const highChip = within(row).getByRole("checkbox", { name: /high/ }) as HTMLInputElement;
    expect(lowChip.checked).toBe(true);
    expect(highChip.checked).toBe(true);
    const highLabel = highChip.closest("label");
    expect(highLabel?.getAttribute("data-default")).toBe("true");

    // 取消 low → 仅 high 提交。
    fireEvent.click(lowChip);
    await waitFor(() => expect(lowChip.checked).toBe(false));

    const applyButton = within(row).getByRole("button", { name: /重新应用/ }) as HTMLButtonElement;
    await waitFor(() => expect(applyButton.disabled).toBe(false));
    fireEvent.click(applyButton);

    // 专用 Key 仍只授权当前选中模型。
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
    // apply 的 models：有档位模型为对象（子集归一为 dsh 形状），无档位模型保持裸字符串。
    await waitFor(() =>
      expect(applyAgentBinding).toHaveBeenCalledWith(
        expect.objectContaining({
          agentId: "claude-code",
          providerId: "wb-cn",
          model: "deepseek-chat",
          models: [
            expect.objectContaining({
              id: "deepseek-chat",
              reasoningEfforts: { high: "high" },
            }),
            "gpt-5",
          ],
        }),
      ),
    );
  });
});

describe("AgentBindingTab · 14 个接入目标渲染（v14 新增 10 客户端）", () => {
  it("全部后端目标行都渲染，新增目标可展示且未绑定时应用按钮禁用", async () => {
    render(<AgentBindingTab />);
    await waitFor(() => expect(screen.getByText("MiniMax Code")).toBeTruthy());

    const rows = document.querySelectorAll('[data-role="agent-binding-row"]');
    expect(rows).toHaveLength(14);

    for (const agentId of [
      "kimi",
      "zcode",
      "codebuddy",
      "gemini",
      "copilot",
      "pi",
      "grokbuild",
      "mcode",
      "agy",
      "omp",
    ]) {
      const row = rowFor(agentId);
      const applyButton = within(row).getByRole("button", { name: /应用绑定/ }) as HTMLButtonElement;
      expect(applyButton.disabled).toBe(true);
    }
  });
});
