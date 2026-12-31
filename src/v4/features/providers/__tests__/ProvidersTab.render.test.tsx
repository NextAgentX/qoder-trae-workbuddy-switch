// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useNavigate } from "react-router-dom";

import { listAgentBindings } from "@/lib/api/agent-bindings";
import { listApiKeys, getUnifiedGatewayPoolOverview } from "@/lib/api/gateway";
import { isDesktop } from "@/lib/api/client/env";
import {
  deleteCustomIcon,
  deleteGatewayProvider,
  getDedicatedPortStatus,
  listCustomIcons,
  listGatewayProviders,
  restartDedicatedPort,
  saveGatewayProvider,
  speedtestGatewayProviders,
  streamCheckGatewayProvider,
  upsertCustomIcon,
  type GatewayProvider,
} from "@/lib/api/providers";
import { useV4Store } from "../../../store";
import { ProvidersTab } from "../ProvidersTab";

// 渲染级测试：供应商卡片 / chips / 启用开关 / 空态 / 平台只读卡 / 抽屉。
// 纯逻辑（36 条）已由 providers-logic.test.ts 覆盖，这里只测 DOM 交互与真实接口接线。
vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), info: vi.fn(), warning: vi.fn() },
}));

vi.mock("react-router-dom", () => ({
  useNavigate: vi.fn(),
}));

vi.mock("@/lib/api/agent-bindings", () => ({
  listAgentBindings: vi.fn(),
}));

const accountsOverview = vi.hoisted(() => vi.fn());
vi.mock("@/lib/api/upstream-accounts", async (importOriginal) => ({
  ...await importOriginal<typeof import("@/lib/api/upstream-accounts")>(),
  accountsOverview,
}));

vi.mock("../LocalCliImportPanel", () => ({ LocalCliImportPanel: () => <div>模拟导入</div> }));

vi.mock("@/lib/api/gateway", () => ({
  listApiKeys: vi.fn(),
  getUnifiedGatewayPoolOverview: vi.fn(),
}));

// O1/O2 桌面专属守卫：默认 jsdom 视为 webui（isDesktop=false）；桌面用例在测试内 mockReturnValue(true)。
vi.mock("@/lib/api/client/env", () => ({
  isDesktop: vi.fn(() => false),
  isWebui: vi.fn(() => true),
  isDemoMode: vi.fn(() => false),
}));

vi.mock("@/lib/api/providers", () => ({
  listGatewayProviders: vi.fn(),
  saveGatewayProvider: vi.fn(),
  deleteGatewayProvider: vi.fn(),
  testGatewayProvider: vi.fn(),
  fetchGatewayProviderModels: vi.fn(),
  getDedicatedPortStatus: vi.fn(),
  restartDedicatedPort: vi.fn(),
  speedtestGatewayProviders: vi.fn(),
  streamCheckGatewayProvider: vi.fn(),
  listCustomIcons: vi.fn(),
  upsertCustomIcon: vi.fn(),
  deleteCustomIcon: vi.fn(),
}));

// cmdk 在 jsdom 下需要 ResizeObserver / scrollIntoView 桩（jsdom 未实现这两个浏览器 API）。
class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
(globalThis as Record<string, unknown>).ResizeObserver =
  (globalThis as Record<string, unknown>).ResizeObserver ?? ResizeObserverStub;
if (typeof Element !== "undefined" && !Element.prototype.scrollIntoView) {
  Element.prototype.scrollIntoView = () => {};
}

const providers = [
  {
    id: "p1",
    name: "DeepSeek 国内",
    baseUrl: "https://api.deepseek.com/v1",
    apiKey: "sk-secret-aaaa",
    apiFormat: "openai-chat",
    models: ["deepseek-chat", "deepseek-reasoner"],
    enabled: true,
    notes: "主力",
  },
  {
    id: "p2",
    name: "本地 Ollama",
    baseUrl: "http://127.0.0.1:11434/v1",
    apiKey: "",
    apiFormat: "openai-chat",
    models: ["llama3"],
    enabled: false,
  },
  {
    id: "p3",
    name: "Remote NoKey",
    baseUrl: "https://api.example.com/v1",
    apiKey: "",
    apiFormat: "openai-chat",
    models: [],
    enabled: true,
  },
];

const presets = [
  {
    id: "preset-deepseek",
    name: "DeepSeek",
    baseUrl: "https://api.deepseek.com/v1",
    apiFormat: "openai-chat",
    models: ["deepseek-chat"],
    category: "国内",
  },
];

const navigateMock = vi.fn();

function cardFor(providerId: string): HTMLElement {
  const card = document.querySelector(`[data-role="provider-row"][data-provider-id="${providerId}"]`);
  if (!card) throw new Error(`未找到供应商卡片：${providerId}`);
  return card as HTMLElement;
}

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(useNavigate).mockReturnValue(navigateMock);
  accountsOverview.mockResolvedValue({ agents: [] });
  vi.mocked(listGatewayProviders).mockResolvedValue({ providers, presets });
  vi.mocked(listAgentBindings).mockResolvedValue({ targets: [], bindings: [] });
  vi.mocked(listApiKeys).mockResolvedValue({ keys: [] });
  vi.mocked(getUnifiedGatewayPoolOverview).mockResolvedValue({ pools: [] });
  vi.mocked(saveGatewayProvider).mockResolvedValue({ id: "p1" } as GatewayProvider);
  vi.mocked(deleteGatewayProvider).mockResolvedValue({ ok: true });
  vi.mocked(getDedicatedPortStatus).mockResolvedValue({});
  vi.mocked(restartDedicatedPort).mockResolvedValue({ ok: true });
  vi.mocked(isDesktop).mockReturnValue(false);
  vi.mocked(speedtestGatewayProviders).mockResolvedValue({ ok: true, results: [] });
  vi.mocked(streamCheckGatewayProvider).mockResolvedValue({
    status: "operational",
    success: true,
    message: "可达（HTTP 200）",
    responseTimeMs: 80,
    httpStatus: 200,
  });
  vi.mocked(listCustomIcons).mockResolvedValue({ icons: [] });
  vi.mocked(upsertCustomIcon).mockResolvedValue({
    icon: { id: "i1", name: "图标", data: "data:image/png;base64,AA" },
  });
  vi.mocked(deleteCustomIcon).mockResolvedValue({ ok: true });
});

afterEach(() => {
  cleanup();
  // 命令面板跨页动作是瞬态：每个用例后复位，避免污染同文件后续渲染。
  useV4Store.getState().set({ pendingAction: null });
});

describe("ProvidersTab · 卡片渲染与启用开关", () => {
  it("渲染紧凑汇总、供应商卡片与模型 chips；开关点击调用 saveGatewayProvider", async () => {
    render(<ProvidersTab />);

    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());

    // 汇总：3 个供应商中 2 个启用（p1 / p3）。
    expect(screen.getByText("2 / 3")).toBeTruthy();
    // 独立端口无真实字段来源：诚实显示「—」而非伪造 0。
    const dedicatedTile = document.querySelector('[data-role="pv-summary-dedicated"]');
    expect(dedicatedTile?.textContent).toContain("—");
    expect(dedicatedTile?.textContent).not.toContain("dedicated_port");

    const card = cardFor("p1");
    expect(within(card).getByText("deepseek-chat")).toBeTruthy();
    expect(within(card).getByText("deepseek-reasoner")).toBeTruthy();
    expect(within(card).getByText("OpenAI Chat")).toBeTruthy();
    expect(within(card).getByText("p1/")).toBeTruthy();

    const toggle = within(card).getByRole("switch", { name: "启用 DeepSeek 国内" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(toggle);

    await waitFor(() =>
      expect(saveGatewayProvider).toHaveBeenCalledWith(expect.objectContaining({ id: "p1", enabled: false })),
    );

    // P2：唯一来源卡网格（5 种 kind 同网格）；授权订阅 10 张 + 外部 3 张 + 可编辑供应商卡；无独立「订阅来源 / Agent 账号池」分区。
    const grid = document.querySelector('[data-role="pv-source-grid"]');
    expect(grid).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /^展开其余/ }));
    expect(grid?.querySelectorAll('[data-source-kind="provider"]').length).toBe(3);
    expect(grid?.querySelectorAll('[data-source-kind="subscription"]').length).toBe(10);
    expect(grid?.querySelectorAll('[data-source-kind="external"]').length).toBe(3);
    expect(document.querySelector('[data-source-kind="subscription"][data-agent="codex"]')).toBeTruthy();
    // chips 过滤：切到「授权订阅」后只剩 10 张授权订阅卡（可编辑供应商卡隐藏）。
    fireEvent.click(screen.getByRole("button", { name: /^授权订阅/ }));
    fireEvent.click(screen.getByRole("button", { name: "展开其余 4 个来源" }));
    expect(grid?.querySelectorAll('[data-source-kind="subscription"]').length).toBe(10);
    expect(grid?.querySelector('[data-source-kind="provider"]')).toBeNull();
    expect(grid?.querySelector('[data-source-kind="external"]')).toBeNull();
  });

  it("大列表共用六个预览位，展开、收起和筛选都按完整来源计数", async () => {
    const many = Array.from({ length: 42 }, (_, i) => ({
      ...providers[0], id: `large-${i}`, name: `样例-${i}`, enabled: i !== 41,
    }));
    vi.mocked(listGatewayProviders).mockResolvedValueOnce({ providers: many, presets });
    render(<ProvidersTab />);
    await screen.findByText("显示 6 / 55 · 可编辑 42 · 只读 13");
    const cards = () => document.querySelectorAll('[data-role="pv-source-grid"] [data-source-kind]');
    expect(cards()).toHaveLength(6);
    fireEvent.click(screen.getByRole("button", { name: "展开其余 49 个来源" }));
    expect(cards()).toHaveLength(55);
    fireEvent.click(screen.getByRole("button", { name: "收起来源" }));
    expect(cards()).toHaveLength(6);
    const search = screen.getByLabelText("搜索供应商");
    fireEvent.change(search, { target: { value: "样例-41" } });
    expect(screen.getByText("样例-41")).toBeTruthy();
    expect(cards()).toHaveLength(1);
    fireEvent.click(screen.getByRole("button", { name: "已启用" }));
    expect(screen.getByText("没有匹配的供应商")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "外部 0" }));
    expect(screen.getByText("没有匹配的来源")).toBeTruthy();
    fireEvent.change(search, { target: { value: "" } });
    expect(screen.getByText("显示 3 / 3 · 可编辑 0 · 只读 3")).toBeTruthy();
    expect(cards()).toHaveLength(3);
  });

  it("卡片「连接测试」行展示后端 lastTestedAt；无值回退「未测试」（A2-11）", async () => {
    vi.mocked(listGatewayProviders).mockResolvedValueOnce({
      providers: [
        { ...providers[0], lastTestedAt: "2026-12-20T12:00:00.000Z" },
        providers[1],
      ],
      presets,
    });
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());

    const p1 = cardFor("p1");
    const p1Tested = p1.querySelector('[data-role="pv-last-tested"]');
    expect(p1Tested?.textContent).toMatch(/上次测试：\d{4}-\d{2}-\d{2} \d{2}:\d{2}/);

    const p2 = cardFor("p2");
    const p2Tested = p2.querySelector('[data-role="pv-last-tested"]');
    expect(p2Tested?.textContent).toContain("上次测试：未测试");
  });

  it("A2 独立端口：运行中 chip + 统计砖运行数 + 重启按钮调用 restartDedicatedPort", async () => {
    vi.mocked(listGatewayProviders).mockResolvedValueOnce({
      providers: [
        {
          ...providers[0],
          id: "p4",
          dedicatedPort: 18080,
          dedicatedStatus: { running: true },
        },
      ],
      presets,
    });
    vi.mocked(restartDedicatedPort).mockResolvedValueOnce({
      ok: true,
      dedicatedStatus: { running: true, port: 18080 },
    });
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());

    const card = cardFor("p4");
    expect(within(card).getByText("运行中 :18080")).toBeTruthy();
    const tile = document.querySelector('[data-role="pv-summary-dedicated"]');
    expect(tile?.textContent).toContain("1 个运行中");

    fireEvent.click(within(card).getByRole("button", { name: /重启端口/ }));
    await waitFor(() => expect(restartDedicatedPort).toHaveBeenCalledWith("p4"));
  });

  it("远程无 Key 供应商显「未配置 Key」警告；本机回环无 Key 显「本机免鉴权」", async () => {
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("Remote NoKey")).toBeTruthy());

    const remoteCard = cardFor("p3");
    expect(within(remoteCard).getByText("未配置 Key")).toBeTruthy();
    expect(within(remoteCard).getByText("未拉取到模型")).toBeTruthy();

    const localCard = cardFor("p2");
    // badge chip 与「鉴权」kv 各渲染一次，至少存在一处即可。
    expect(within(localCard).getAllByText("本机免鉴权").length).toBeGreaterThanOrEqual(1);
  });
});

describe("ProvidersTab · 空态与抽屉", () => {
  it("全部读取失败不下健康或空列表结论，保持添加入口", async () => {
    const failure = new Error("503");
    accountsOverview.mockRejectedValueOnce(failure);
    vi.mocked(listGatewayProviders).mockRejectedValueOnce(failure);
    vi.mocked(listAgentBindings).mockRejectedValueOnce(failure);
    vi.mocked(getUnifiedGatewayPoolOverview).mockRejectedValueOnce(failure);
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("已读 0/4"));
    expect(screen.queryByText(/无配置漂移|还没有供应商|尚未登录/)).toBeNull();
    expect(screen.getByRole("button", { name: "添加供应商" })).toBeTruthy();
  });

  it("绑定读取失败不显示无漂移；重试成功后清除错误", async () => {
    vi.mocked(listAgentBindings).mockRejectedValueOnce(new Error("故障 503"));
    render(<ProvidersTab />);
    expect((await screen.findByRole("alert")).textContent).toContain("Agent 绑定：故障 503");
    expect(screen.queryByText(/无配置漂移/)).toBeNull();
    expect(cardFor("p1")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  });

  it("静默刷新失败保留供应商并标出旧数据", async () => {
    render(<ProvidersTab />);
    await screen.findByText("DeepSeek 国内");
    vi.mocked(listGatewayProviders).mockRejectedValueOnce(new Error("列表 503"));
    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    expect((await screen.findByRole("alert")).textContent).toMatch(/列表 503.*上次成功于/);
    expect(cardFor("p1")).toBeTruthy();
    expect(screen.queryByText(/无配置漂移/)).toBeNull();
  });

  it("按状态筛选可编辑卡，并按需挂载导入与高级工具", async () => {
    render(<ProvidersTab><div>模拟校验</div></ProvidersTab>);
    await screen.findByText("DeepSeek 国内");
    fireEvent.click(screen.getByRole("button", { name: "已停用" }));
    expect(screen.queryByText("DeepSeek 国内")).toBeNull();
    expect(cardFor("p2")).toBeTruthy();
    expect(document.querySelector('[data-source-kind="subscription"]')).toBeNull();
    expect(screen.queryByText("模拟导入")).toBeNull();
    expect(screen.queryByText("模拟校验")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "导入与高级工具" }));
    expect(screen.getByText("模拟导入")).toBeTruthy();
    expect(screen.getByText("模拟校验")).toBeTruthy();
  });

  it("无供应商时显示空态，预设数为 0 时使用不写死数字的文案", async () => {
    vi.mocked(listGatewayProviders).mockResolvedValueOnce({ providers: [], presets: [] });
    render(<ProvidersTab />);

    const empty = await screen.findByText("还没有供应商");
    expect(empty).toBeTruthy();
    expect(screen.getByText(/从内置预设里挑一个/)).toBeTruthy();
  });

  it("点「添加供应商」打开抽屉并展示预设选择器", async () => {
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());

    fireEvent.click(screen.getByRole("button", { name: /添加供应商/ }));
    const drawer = await screen.findByRole("dialog", { name: "添加供应商" });
    expect(within(drawer).getByLabelText("选择供应商预设")).toBeTruthy();
  });

  it("删除供应商：确认抽屉中点确认调用 deleteGatewayProvider", async () => {
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());

    fireEvent.click(within(cardFor("p1")).getByRole("button", { name: /删除/ }));
    const drawer = await screen.findByRole("dialog", { name: "删除供应商 · 影响确认" });
    fireEvent.click(within(drawer).getByRole("button", { name: /确认删除/ }));

    await waitFor(() => expect(deleteGatewayProvider).toHaveBeenCalledWith("p1"));
  });

  it("供应商卡片渲染品牌 logo 瓦片（含 aria-label）", async () => {
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());

    const card = cardFor("p1");
    const logo = card.querySelector('[data-role="provider-logo"]');
    expect(logo).toBeTruthy();
    expect(logo?.getAttribute("aria-label")).toBe("DeepSeek");
  });

  it("预设选择器：浮层展示 logo / 名称 / 地址 / 协议徽章，选中后自动填充并给出反馈", async () => {
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());

    fireEvent.click(screen.getByRole("button", { name: /添加供应商/ }));
    const drawer = await screen.findByRole("dialog", { name: "添加供应商" });

    const trigger = within(drawer).getByLabelText("选择供应商预设");
    fireEvent.click(trigger);

    const item = await screen.findByText("DeepSeek", { selector: "[cmdk-item] b" });
    const itemRow = item.closest("[cmdk-item]") as HTMLElement;
    expect(itemRow.querySelector('[data-role="provider-logo"]')).toBeTruthy();
    expect(within(itemRow).getByText("https://api.deepseek.com/v1")).toBeTruthy();
    expect(within(itemRow).getByText("OpenAI Chat")).toBeTruthy();

    fireEvent.click(itemRow);

    // 选中后表单自动填充名称 / Base URL，并出现套用反馈。
    await waitFor(() => {
      const nameInput = within(drawer).getByLabelText("供应商名称") as HTMLInputElement;
      const urlInput = within(drawer).getByLabelText("Base URL") as HTMLInputElement;
      expect(nameInput.value).toBe("DeepSeek");
      expect(urlInput.value).toBe("https://api.deepseek.com/v1");
    });
    const status = within(drawer).getByRole("status");
    expect(status.textContent ?? "").toMatch(/已套用预设/);
  });

  it("预设搜索过滤：无匹配时显示空态", async () => {
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());

    fireEvent.click(screen.getByRole("button", { name: /添加供应商/ }));
    await screen.findByRole("dialog", { name: "添加供应商" });

    fireEvent.click(screen.getByLabelText("选择供应商预设"));
    const search = await screen.findByLabelText("搜索供应商预设");
    fireEvent.change(search, { target: { value: "moonshot" } });
    expect(await screen.findByText(/没有匹配「moonshot」的预设/)).toBeTruthy();
  });
});

describe("ProvidersTab · 平台账号池只读卡", () => {
  it("池总览投影渲染账号数 / 可用数，并提供跳转 Agent 绑定与账号页的入口", async () => {
    vi.mocked(getUnifiedGatewayPoolOverview).mockResolvedValueOnce({
      pools: [
        { target: "wb-cn", namespaces: ["wb-cn"], total: 3, available: 2, cooling: 0, disabled: 0, accounts: [] },
      ],
    });
    render(<ProvidersTab />);

    const card = await waitFor(() => {
      const node = document.querySelector('[data-role="pv-platform-card"][data-platform-id="wb-cn"]');
      if (!node) throw new Error("平台账号池卡片未渲染");
      return node as HTMLElement;
    });
    expect(within(card).getByText("账号 3 个 · 可用 2")).toBeTruthy();
    expect(within(card).getByText("wb-cn/ · Agent 账号池")).toBeTruthy();
    // 计数为 0 的状态 chip 不渲染，避免把「无冷却」误显示成警示。
    expect(within(card).queryByText(/冷却中/)).toBeNull();
    expect(within(card).queryByText(/停用账号/)).toBeNull();

    fireEvent.click(within(card).getByRole("button", { name: /去 Agent 绑定/ }));
    expect(navigateMock).toHaveBeenCalledWith("/v4/agent-binding");

    fireEvent.click(within(card).getByRole("button", { name: /管理账号/ }));
    expect(navigateMock).toHaveBeenCalledWith("/v4/accounts");
  });

  it("池总览的冷却 / 停用 / 待重新登录计数渲染为警示 chip", async () => {
    vi.mocked(getUnifiedGatewayPoolOverview).mockResolvedValueOnce({
      pools: [
        {
          target: "wb-cn",
          namespaces: ["wb-cn"],
          total: 5,
          available: 3,
          cooling: 1,
          disabled: 2,
          needs_relogin: 1,
          accounts: [],
        },
      ],
    });
    render(<ProvidersTab />);

    const card = await waitFor(() => {
      const node = document.querySelector('[data-role="pv-platform-card"][data-platform-id="wb-cn"]');
      if (!node) throw new Error("平台账号池卡片未渲染");
      return node as HTMLElement;
    });
    expect(within(card).getByText("冷却中 1")).toBeTruthy();
    expect(within(card).getByText("停用账号 2")).toBeTruthy();
    expect(within(card).getByText("待重新登录 1")).toBeTruthy();
  });

  it("list 内联 platformProviders 渲染只读卡片：展示账号/模型，且无编辑/删除入口", async () => {
    vi.mocked(listGatewayProviders).mockResolvedValueOnce({
      providers: [],
      presets: [],
      platformProviders: [
        {
          id: "doubao",
          name: "豆包",
          kind: "platform",
          readOnly: true,
          enabled: true,
          accountCount: 1,
          usableAccountCount: 1,
          models: ["doubao-seed-1-6"],
        },
      ],
    });
    render(<ProvidersTab />);

    const card = await waitFor(() => {
      const node = document.querySelector(
        '[data-role="pv-platform-card"][data-platform-id="doubao"]',
      );
      if (!node) throw new Error("未渲染内联平台只读卡片");
      return node as HTMLElement;
    });
    expect(within(card).getByText("豆包")).toBeTruthy();
    expect(within(card).getByText("账号 1 个 · 可用 1")).toBeTruthy();
    expect(within(card).getByText("doubao-seed-1-6")).toBeTruthy();
    expect(within(card).getByText("只读")).toBeTruthy();
    // 只读投影：卡片内不得出现编辑 / 删除操作。
    expect(within(card).queryByRole("button", { name: /编辑/ })).toBeNull();
    expect(within(card).queryByRole("button", { name: /删除/ })).toBeNull();
    // 保留跳转 Agent 绑定 / 账号页的入口。
    expect(within(card).getByRole("button", { name: /去 Agent 绑定/ })).toBeTruthy();
    expect(within(card).getByRole("button", { name: /管理账号/ })).toBeTruthy();
  });
});

describe("ProvidersTab · O1 测速 / O2 探活桌面守卫与接线", () => {
  it("webui（jsdom 默认）不渲染测速 / 连通探活按钮", async () => {
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());
    const card = cardFor("p1");
    expect(within(card).queryByRole("button", { name: /测速/ })).toBeNull();
    expect(within(card).queryByRole("button", { name: /连通探活/ })).toBeNull();
  });

  it("桌面端点击测速 / 探活调用对应 wrapper 并渲染结果行", async () => {
    vi.mocked(isDesktop).mockReturnValue(true);
    vi.mocked(speedtestGatewayProviders).mockResolvedValueOnce({
      ok: true,
      results: [{ url: "https://api.deepseek.com/v1", latencyMs: 120, status: 200 }],
    });
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());

    const card = cardFor("p1");
    fireEvent.click(within(card).getByRole("button", { name: /测速/ }));
    await waitFor(() =>
      expect(speedtestGatewayProviders).toHaveBeenCalledWith(
        expect.objectContaining({ urls: ["https://api.deepseek.com/v1"] }),
      ),
    );
    await waitFor(() => {
      const row = card.querySelector('[data-role="pv-speedtest-result"]');
      expect(row?.textContent).toContain("全部可达");
      expect(row?.textContent).toContain("120 ms");
    });

    fireEvent.click(within(card).getByRole("button", { name: /连通探活/ }));
    await waitFor(() =>
      expect(streamCheckGatewayProvider).toHaveBeenCalledWith(
        expect.objectContaining({ id: "p1", baseUrl: "https://api.deepseek.com/v1" }),
      ),
    );
    await waitFor(() => {
      const row = card.querySelector('[data-role="pv-streamcheck-result"]');
      expect(row?.textContent).toContain("HTTP 200");
    });
  });
});

describe("ProvidersTab · O6 自定义 Logo", () => {
  it("供应商带 logoDataUrl 时卡片渲染图片；编辑抽屉提供上传入口", async () => {
    const dataUrl = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    vi.mocked(listGatewayProviders).mockResolvedValueOnce({
      providers: [{ ...providers[0], logoDataUrl: dataUrl }],
      presets,
    });
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());

    const card = cardFor("p1");
    const img = card.querySelector('[data-role="provider-logo-img"]') as HTMLImageElement | null;
    expect(img).toBeTruthy();
    expect(img?.src).toContain("data:image/png;base64,");

    fireEvent.click(screen.getByRole("button", { name: /添加供应商/ }));
    const drawer = await screen.findByRole("dialog", { name: "添加供应商" });
    expect(within(drawer).getByRole("button", { name: /上传 Logo/ })).toBeTruthy();
    expect(drawer.querySelector('[data-role="pv-logo-file-input"]')).toBeTruthy();
  });
});

describe("ProvidersTab · O4 平台卡账号绑定接线（hook → impact → 卡片）", () => {
  it("池总览账号经 useProvidersTab 只读 join 到平台卡：渲染登录态摘要与账号名", async () => {
    vi.mocked(getUnifiedGatewayPoolOverview).mockResolvedValueOnce({
      pools: [
        {
          target: "wb-cn",
          namespaces: ["wb-cn"],
          total: 2,
          available: 2,
          cooling: 0,
          disabled: 0,
          accounts: [
            { uid: "a1", name: "账号A", status: "active", credits: 100 },
            { uid: "a2", name: "账号B", status: "active", credits: 50 },
          ],
        },
      ],
    });
    render(<ProvidersTab />);

    const card = await waitFor(() => {
      const node = document.querySelector('[data-role="pv-platform-card"][data-platform-id="wb-cn"]');
      if (!node) throw new Error("平台账号池卡片未渲染");
      return node as HTMLElement;
    });
    const row = card.querySelector('[data-role="pv-auth-binding"]') as HTMLElement | null;
    expect(row).toBeTruthy();
    expect(row?.getAttribute("data-logged-in")).toBe("true");
    expect(within(row!).getByText(/已登录 · 可用 2/)).toBeTruthy();
    expect(within(row!).getByText("账号A")).toBeTruthy();
    expect(within(row!).getByText("账号B")).toBeTruthy();
  });

  it("平台投影与池无匹配时该卡不渲染绑定行（不造 0）；池卡自身仍渲染", async () => {
    vi.mocked(listGatewayProviders).mockResolvedValueOnce({
      providers: [],
      presets: [],
      platformProviders: [
        {
          id: "doubao",
          name: "豆包",
          kind: "platform",
          readOnly: true,
          enabled: true,
          models: [],
        },
      ],
    });
    vi.mocked(getUnifiedGatewayPoolOverview).mockResolvedValueOnce({
      pools: [
        {
          target: "wb-cn",
          namespaces: ["wb-cn"],
          total: 1,
          available: 1,
          cooling: 0,
          disabled: 0,
          accounts: [],
        },
      ],
    });
    render(<ProvidersTab />);

    const doubaoCard = await waitFor(() => {
      const node = document.querySelector('[data-role="pv-platform-card"][data-platform-id="doubao"]');
      if (!node) throw new Error("doubao 平台卡未渲染");
      return node as HTMLElement;
    });
    expect(doubaoCard.querySelector('[data-role="pv-auth-binding"]')).toBeNull();

    const wbCard = document.querySelector('[data-role="pv-platform-card"][data-platform-id="wb-cn"]');
    expect(wbCard?.querySelector('[data-role="pv-auth-binding"]')).toBeTruthy();
  });
});

describe("ProvidersTab · O5 表单高级请求（UA / 请求头 / 非聊天开关）", () => {
  it("UA、请求头键值与开关随保存载荷提交", async () => {
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());

    fireEvent.click(screen.getByRole("button", { name: /添加供应商/ }));
    const drawer = await screen.findByRole("dialog", { name: "添加供应商" });

    fireEvent.change(within(drawer).getByLabelText("供应商名称"), { target: { value: "测试 O5" } });
    fireEvent.change(within(drawer).getByLabelText("Base URL"), {
      target: { value: "https://api.example.com/v1" },
    });
    fireEvent.change(within(drawer).getByLabelText("User-Agent"), { target: { value: "ua-test/1.0" } });

    fireEvent.click(within(drawer).getByRole("button", { name: /添加请求头/ }));
    fireEvent.change(within(drawer).getByLabelText("请求头名称"), { target: { value: "X-Trace" } });
    fireEvent.change(within(drawer).getByLabelText("请求头值"), { target: { value: "abc" } });

    fireEvent.click(within(drawer).getByRole("switch", { name: "抓取模型时保留非聊天模型" }));

    fireEvent.click(within(drawer).getByRole("button", { name: /保存供应商/ }));

    await waitFor(() =>
      expect(saveGatewayProvider).toHaveBeenCalledWith(
        expect.objectContaining({
          userAgent: "ua-test/1.0",
          requestHeaders: { "X-Trace": "abc" },
          includeNonChatModels: true,
        }),
      ),
    );
  });

  it("非法请求头名就地报错并阻止保存（前端同口径校验）", async () => {
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());

    fireEvent.click(screen.getByRole("button", { name: /添加供应商/ }));
    const drawer = await screen.findByRole("dialog", { name: "添加供应商" });

    fireEvent.change(within(drawer).getByLabelText("供应商名称"), { target: { value: "测试" } });
    fireEvent.change(within(drawer).getByLabelText("Base URL"), {
      target: { value: "https://api.example.com/v1" },
    });
    fireEvent.click(within(drawer).getByRole("button", { name: /添加请求头/ }));
    fireEvent.change(within(drawer).getByLabelText("请求头名称"), { target: { value: "Bad Name" } });
    fireEvent.change(within(drawer).getByLabelText("请求头值"), { target: { value: "v" } });

    fireEvent.click(within(drawer).getByRole("button", { name: /保存供应商/ }));

    // 同一错误同时出现在字段内联提示与顶部 formError 横幅，至少一处即可。
    const errorNodes = await within(drawer).findAllByText(/非法字符/);
    expect(errorNodes.length).toBeGreaterThanOrEqual(1);
    expect(saveGatewayProvider).not.toHaveBeenCalled();
  });
});

describe("ProvidersTab · O6 图标库最小形态（桌面端）", () => {
  it("webui（jsdom 默认 isDesktop=false）不渲染图标库入口", async () => {
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());

    fireEvent.click(screen.getByRole("button", { name: /添加供应商/ }));
    const drawer = await screen.findByRole("dialog", { name: "添加供应商" });
    expect(drawer.querySelector('[data-role="pv-icon-library"]')).toBeNull();
  });

  it("桌面端拉取图标库：列表渲染、选用写入表单、删除调用 wrapper", async () => {
    vi.mocked(isDesktop).mockReturnValue(true);
    const icon = { id: "i1", name: "我的图标", data: "data:image/png;base64,AAAA" };
    vi.mocked(listCustomIcons).mockResolvedValueOnce({ icons: [icon] });
    vi.mocked(deleteCustomIcon).mockResolvedValueOnce({ ok: true });

    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());

    fireEvent.click(screen.getByRole("button", { name: /添加供应商/ }));
    const drawer = await screen.findByRole("dialog", { name: "添加供应商" });

    await waitFor(() => expect(drawer.querySelector('[data-role="pv-icon-grid"]')).toBeTruthy());
    expect(within(drawer).getByAltText("我的图标")).toBeTruthy();

    fireEvent.click(within(drawer).getByRole("button", { name: "选用图标 我的图标" }));
    expect(within(drawer).getByText(/已选用图标/)).toBeTruthy();

    fireEvent.click(within(drawer).getByRole("button", { name: "删除图标 我的图标" }));
    await waitFor(() => expect(deleteCustomIcon).toHaveBeenCalledWith("i1"));
  });
});

describe("ProvidersTab · v19 P1/P2 抽屉反馈与命令面板入口", () => {
  async function openAddDrawer() {
    fireEvent.click(screen.getByRole("button", { name: /添加供应商/ }));
    return screen.findByRole("dialog", { name: "添加供应商" });
  }

  it("P1 预设计数随过滤变化；0 结果显示空态与「改为自定义供应商」并切回自定义模式", async () => {
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());
    const drawer = await openAddDrawer();

    // 初始计数：mock 预设数组长度 1（总数取实际长度，不写死 76）。
    const count = drawer.querySelector('[data-role="pv-preset-count"]') as HTMLElement;
    expect(count.textContent).toContain("匹配 1 / 1 条预设");

    // 打开预设浮层并输入无匹配关键字。
    fireEvent.click(within(drawer).getByLabelText("选择供应商预设"));
    const search = await screen.findByLabelText("搜索供应商预设");
    fireEvent.change(search, { target: { value: "zzz-no-match" } });

    await waitFor(() => expect(document.querySelector('[data-role="pv-preset-empty"]')).toBeTruthy());
    const empty = document.querySelector('[data-role="pv-preset-empty"]') as HTMLElement;
    expect(empty.textContent).toContain("没有匹配「zzz-no-match」的预设");

    const customBtn = document.querySelector('[data-role="pv-preset-custom"]') as HTMLButtonElement;
    expect(customBtn.textContent).toContain("改为自定义供应商");
    fireEvent.click(customBtn);

    // 点击后切回自定义表单模式：触发器显示「自定义（不使用预设）」，浮层关闭。
    await waitFor(() => {
      const trigger = within(drawer).getByLabelText("选择供应商预设");
      expect(trigger.textContent ?? "").toContain("自定义");
    });
    expect(document.querySelector('[data-role="pv-preset-empty"]')).toBeNull();
  });

  it("P2 空表单进度 0/2 并列出缺失字段；填完后进度 2/2 且原因条消失；保存按钮文案与 aria-disabled 同步", async () => {
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());
    const drawer = await openAddDrawer();

    const progress = drawer.querySelector('[data-role="pv-form-progress"]') as HTMLElement;
    expect(progress.textContent).toContain("必填项 0 / 2 已填完");

    const reason = drawer.querySelector('[data-role="pv-form-block-reason"]') as HTMLElement;
    expect(reason.textContent).toContain("供应商名称");
    expect(reason.textContent).toContain("接口地址");

    const submit = within(drawer).getByRole("button", { name: /保存供应商/ }) as HTMLButtonElement;
    expect(submit.disabled).toBe(false);
    expect(submit.getAttribute("aria-disabled")).toBe("false");

    fireEvent.change(within(drawer).getByLabelText("供应商名称"), {
      target: { value: "测试 P2" },
    });
    fireEvent.change(within(drawer).getByLabelText("Base URL"), {
      target: { value: "https://api.example.com/v1" },
    });

    await waitFor(() => expect(progress.textContent).toContain("必填项 2 / 2 已填完"));
    expect(drawer.querySelector('[data-role="pv-form-block-reason"]')).toBeNull();
  });

  it("v19 P2：新建空表单不立刻整屏报红；点击保存后才显示字段级错误", async () => {
    render(<ProvidersTab />);
    await waitFor(() => expect(screen.getByText("DeepSeek 国内")).toBeTruthy());
    const drawer = await openAddDrawer();

    // 初始：只有温和的进度 + 阻塞原因条，没有字段级红色错误。
    expect(drawer.querySelectorAll(".pv-field-error").length).toBe(0);
    expect(drawer.querySelector('[data-role="pv-form-progress"]')?.textContent).toContain("必填项 0 / 2");

    // 点保存后：字段级错误出现，且仍保留可见阻塞原因。
    const submit = within(drawer).getByRole("button", { name: /保存供应商/ });
    fireEvent.click(submit);
    await waitFor(() => {
      const errors = Array.from(drawer.querySelectorAll(".pv-field-error")).map((el) => el.textContent ?? "");
      expect(errors.join("|")).toContain("请填写供应商名称");
      expect(errors.join("|")).toContain("请填写 Base URL");
    });
  });

  it("共用命令面板入口：pendingAction=provider-add 时自动打开添加抽屉并清空 store", async () => {
    useV4Store.getState().set({ pendingAction: "provider-add" });
    render(<ProvidersTab />);

    const drawer = await screen.findByRole("dialog", { name: "添加供应商" });
    expect(drawer).toBeTruthy();
    await waitFor(() => expect(useV4Store.getState().pendingAction).toBeNull());
  });
});
