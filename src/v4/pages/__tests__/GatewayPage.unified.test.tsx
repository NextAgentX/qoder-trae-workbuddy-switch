// @vitest-environment jsdom
// v13 UX-1：网关只保留统一网关（6 项子视图），不再有类型切换。

/* 旧口径词与旧端口不在 v4 源码里留字面量；测试用拼接构造，既断言页面不出现，也保证 grep 清零。 */
const LEGACY_MODE_LABEL = ["独立", "网关"].join("");
const LEGACY_TYPE_ACT_PREFIX = ["gw", "type"].join("-");
const LEGACY_PLATFORM_ACT_PREFIX = ["gw", "platform"].join("-");
const LEGACY_PORTS = [["578", "90"].join(""), ["578", "94"].join(""), ["578", "95"].join("")];

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

import { GatewayPage } from "../GatewayPage";
import { useV4Store } from "../../store";
import { useUnifiedGatewayRuntime } from "../../features/gateway/unified-runtime";

const apiMocks = vi.hoisted(() => ({
  isDemoMode: vi.fn(() => false),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
  getUnifiedGatewayConfig: vi.fn(),
  listUnifiedApiKeys: vi.fn(),
  getUnifiedGatewayPoolOverview: vi.fn(),
  saveUnifiedGatewayConfig: vi.fn(async () => ({ ok: true })),
  revokeUnifiedApiKey: vi.fn(async () => ({ ok: true })),
  restoreUnifiedApiKey: vi.fn(async () => ({ ok: true })),
  createUnifiedApiKey: vi.fn(),
  // 账号池「指定账号」落盘值：本页测试只校验池总览渲染，偏好态按「未指定」返回 null。
  getAccountStrategy: vi.fn(async () => null),
  getTraeGatewayConfig: vi.fn(async () => null),
  getQoderGatewayConfig: vi.fn(async () => null),
}));
vi.mock("@/lib/api", () => ({ ...apiMocks }));

vi.mock("@/lib/api/providers", () => ({ listGatewayProviders: vi.fn(async () => ({ providers: [] })) }));
vi.mock("@/lib/api/agent-bindings", () => ({ listAgentBindings: vi.fn(async () => ({ bindings: [], targets: [] })) }));

vi.mock("../../features/gateway/IntegrationGuideCard", () => ({ IntegrationGuideCard: () => <div data-role="integration-guide" /> }));
vi.mock("../../features/gateway/PolicyGatewayDiffCard", () => ({ PolicyGatewayDiffCard: () => null }));
vi.mock("../../features/gateway/RiskControlCard", () => ({ RiskControlCard: () => null }));
vi.mock("../../features/gateway/FallbackEditorCard", () => ({ FallbackEditorCard: () => <div data-role="fallback-card" /> }));
vi.mock("../../features/gateway/ProbeMatrixCard", () => ({ ProbeMatrixCard: () => <div data-role="probe-card" /> }));
vi.mock("../../features/gateway/PlatformModelTables", () => ({
  TraeModelsCard: () => <div data-role="model-table">Trae 模型表 trae-global kimi-k2</div>,
  QoderModelsCard: () => <div data-role="model-table">Qoder 模型表</div>,
}));
vi.mock("../../features/gateway/QoderQuotaGuardCard", () => ({
  QoderQuotaGuardCard: () => <div data-role="qoder-quota-guard" />,
}));

const gatewayStoreState = vi.hoisted(() => ({
  models: {
    cn: { region: "cn", source: "demo", fetched_at: Date.now(), models: [{ id: "deepseek-reasoner", name: "DeepSeek Reasoner", context_window: 131072, supports_images: false, reasoning_efforts: ["high"], credits_rate: 0.2 }], note: null },
    global: { region: "global", source: "demo", fetched_at: Date.now(), models: [], note: null },
  },
  logs: [],
  // v4 网关页日志子视图的权威数据源（get_unified_gateway_logs 聚合投影）。
  unifiedLogs: [] as Array<Record<string, unknown>>,
  unifiedLogsError: null as string | null,
  unifiedLogsLoadedAt: 1,
  disabled: {},
  loading: false,
  loadAll: vi.fn(async () => {}),
  loadUnifiedLogs: vi.fn(async () => {}),
  setModelDisabled: vi.fn(async () => {}),
  refreshModels: vi.fn(async () => {}),
}));
const gatewayStoreMocks = vi.hoisted(() => ({
  useGatewayStore: vi.fn((selector: (s: unknown) => unknown) => selector(gatewayStoreState)),
}));
vi.mock("@/stores/gateway", () => ({ useGatewayStore: gatewayStoreMocks.useGatewayStore }));

const snapshot = {
  config: {
    enabled: true, bind_addr: "127.0.0.1", port: 57892, allow_non_loopback: false,
    log_keep: 2000, log_bodies: false, per_key_rate_limit: null, max_rotate: 3,
    sanitize_fingerprints: true, prompt_mode: "passthrough", prompt_file: null,
    sticky_ttl_ms: 900_000, max_body_mb: 16, namespaces: ["wb-cn", "doubao"], default_namespace: null,
  },
  namespaces: ["wb-cn", "doubao"],
  allNamespaces: ["wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "doubao"],
  namespaceAccounts: { "wb-cn": 3, "wb-global": 1, "trae-cn": 1, "trae-global": 1, "qoder-cn": 1, "doubao": 1 },
  running: true,
  addr: "127.0.0.1:57892",
  keys: { total: 1, active: 1 },
};

const unifiedKey = {
  id: "uk_1", name: "Claude Code · 本机", prefix: "bs-uk", suffix: "a1b2", plaintext: null,
  namespaces: ["wb-cn"], bizNamespace: null, createdAt: Date.now(), revokedAt: null, revoked: false,
  lastUsedAt: null, client: null, modelPlan: null,
};

const unifiedPool = {
  pools: [
    { target: "wb-cn", namespaces: ["wb-cn"], total: 1, available: 1, cooling: 0, disabled: 0, accounts: [{ uid: "wb-main", name: "wb@example.com", status: "available", credits: 10 }] },
    { target: "doubao", namespaces: ["doubao"], total: 1, available: 1, cooling: 0, disabled: 0, accounts: [{ uid: "doubao-main", name: "jackey@example.com", status: "available", credits: null }] },
  ],
};

function renderPage() {
  return render(
    <MemoryRouter initialEntries={["/v4/gateway"]}>
      <GatewayPage />
    </MemoryRouter>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  gatewayStoreState.unifiedLogs = [];
  gatewayStoreState.unifiedLogsError = null;
  gatewayStoreState.unifiedLogsLoadedAt = 1;
  apiMocks.getUnifiedGatewayConfig.mockResolvedValue(snapshot);
  apiMocks.listUnifiedApiKeys.mockResolvedValue({ keys: [unifiedKey] });
  apiMocks.getUnifiedGatewayPoolOverview.mockResolvedValue(unifiedPool);
  useUnifiedGatewayRuntime.setState({ snapshot: null, error: null, loaded: false, loadedAt: 0, loading: false });
  useV4Store.setState({ gwSub: "u-ov", logPlatform: "all", logFilter: "all", logQuery: "" });
});

afterEach(() => {
  cleanup();
});

describe("GatewayPage · v13 单一统一网关", () => {
  it("仅在概览展开时挂载诊断，切换分区后自动卸载", async () => {
    renderPage();
    expect(screen.queryByTestId("fusion-gateway-workbench")).toBeNull();
    fireEvent.click(screen.getByText("高级诊断"));
    expect(await screen.findByTestId("fusion-gateway-workbench")).toBeTruthy();
    for (const sub of ["u-ns", "u-keys", "u-models", "u-pool", "logs", "u-ov"]) {
      fireEvent.click(document.querySelector(`[data-act="gw-sub|${sub}"]`) as HTMLButtonElement);
      expect(screen.queryByTestId("fusion-gateway-workbench")).toBeNull();
    }
  });

  it("旧快照刷新失败时不显示运行中或启停操作，可重试", async () => {
    await useUnifiedGatewayRuntime.getState().refresh();
    apiMocks.getUnifiedGatewayConfig.mockRejectedValueOnce(new Error("offline"));
    renderPage();
    await screen.findByText(/统一网关配置读取失败/);
    expect(screen.queryByText("运行中")).toBeNull();
    expect(screen.queryByLabelText("启动或停止网关")).toBeNull();
    fireEvent.click(screen.getByText("重试读取"));
    expect(await screen.findByLabelText("启动或停止网关")).toBeTruthy();
  });

  it("密钥默认隐藏，显式显示后才读取明文", async () => {
    apiMocks.listUnifiedApiKeys.mockResolvedValueOnce({ keys: [{ ...unifiedKey, plaintext: "example-only" }] });
    useV4Store.setState({ gwSub: "u-keys" });
    renderPage();
    expect(await screen.findByText("bs-uk••••a1b2")).toBeTruthy();
    expect(screen.queryByText("example-only")).toBeNull();
    fireEvent.click(screen.getByText("显示"));
    expect(screen.getByText("example-only")).toBeTruthy();
  });

  it("日志读取失败不冒充无匹配", async () => {
    gatewayStoreState.unifiedLogsError = "offline";
    gatewayStoreState.unifiedLogsLoadedAt = 0;
    useV4Store.setState({ gwSub: "logs" });
    renderPage();
    await screen.findByText(/请求日志读取失败/);
    expect(screen.queryByText("没有匹配的请求")).toBeNull();
    fireEvent.click(screen.getByText("重试日志"));
    expect(gatewayStoreState.loadUnifiedLogs).toHaveBeenCalledTimes(2);
  });

  it("概览区分日志未读取与零请求", async () => {
    gatewayStoreState.unifiedLogsError = "offline";
    gatewayStoreState.unifiedLogsLoadedAt = 0;
    renderPage();
    const label = await screen.findByText("今日请求（滚动窗口）");
    expect(label.nextElementSibling?.textContent).toBe("未读取");
  });

  it("旧日志快照标明范围并可直接查看最近失败", async () => {
    gatewayStoreState.unifiedLogsError = "offline";
    gatewayStoreState.unifiedLogs = [{ ts: Date.now(), status: 503, model: "failed-model", endpoint: "/test", method: "POST" }];
    renderPage();
    expect(await screen.findByText(/上次快照 · 1/)).toBeTruthy();
    fireEvent.click(screen.getByText(/最近失败.*503/));
    expect(await screen.findByText(/请求决策时间线.*failed-model/)).toBeTruthy();
  });

  it("滚动窗口成功率和最近失败与非 2xx 筛选口径一致", async () => {
    gatewayStoreState.unifiedLogsLoadedAt = Date.now();
    gatewayStoreState.unifiedLogs = [200, 302, 429, 503].map((status) => ({
      ts: Date.now(), endpoint: "/test", method: "POST", model: `model-${status}`, status,
    }));
    renderPage();
    expect(await screen.findByText(/成功率 25\.0%/)).toBeTruthy();
    expect(screen.getByText(/最近失败.*302/)).toBeTruthy();
  });

  it("状态组区分重定向、客户端错误和服务端错误，支持清空与解释", async () => {
    gatewayStoreState.unifiedLogs = [200, 302, 429, 503].map((status) => ({
      ts: Date.now(), endpoint: "/v1/chat/completions", method: "POST", model: `model-${status}`, status,
    }));
    useV4Store.setState({ gwSub: "logs" });
    renderPage();
    await screen.findByText("model-200");
    for (const [group, expected] of [["非 2xx", [302, 429, 503]], ["4xx", [429]], ["5xx", [503]]] as const) {
      fireEvent.click(screen.getByText(group));
      expect(screen.getAllByText(/^model-/).map((v) => v.textContent)).toEqual(expected.map((v) => `model-${v}`));
    }
    fireEvent.click(screen.getByText("清空筛选"));
    expect(screen.getAllByText(/^model-/)).toHaveLength(4);
    fireEvent.click(screen.getAllByText("解释")[3]);
    expect(await screen.findByText(/请求决策时间线.*model-503/)).toBeTruthy();
  });

  it("固定 6 项子视图，无网关类型切换，页头状态与端口来自统一网关快照", async () => {
    renderPage();
    await waitFor(() => expect(apiMocks.getUnifiedGatewayConfig).toHaveBeenCalled());

    const tabs = [...document.querySelectorAll('[data-role="v7-gw-tabs"] .tab')].map((e) => e.textContent?.trim());
    expect(tabs).toEqual(["概览", "命名空间", "密钥", "模型目录", "账号池", "请求日志"]);
    expect(document.querySelector(`[data-act^="${LEGACY_TYPE_ACT_PREFIX}|"]`)).toBeNull();
    expect(document.querySelector(`[data-act^="${LEGACY_PLATFORM_ACT_PREFIX}|"]`)).toBeNull();

    await waitFor(() => expect(document.querySelector('[data-role="gw-addr-chip"]')?.textContent).toBe("127.0.0.1:57892"));
    expect(document.querySelector('[data-role="gw-status-chip"]')?.textContent).toBe("运行中");
  });

  it("模型目录按平台 Seg 切换：WorkBuddy 有探测矩阵，Trae / Qoder 只有模型表与降级链", async () => {
    renderPage();
    fireEvent.click(document.querySelector('[data-act="gw-sub|u-models"]') as HTMLButtonElement);

    await waitFor(() => expect(document.querySelector('[data-role="gw-models-platform"]')).toBeTruthy());
    expect([...document.querySelectorAll('[data-role="gw-models-platform"] .agp-chip-logo')].map((e) => e.getAttribute("aria-label")))
      .toEqual(["WorkBuddy", "Trae", "Qoder"]);
    expect(document.querySelector('[data-role="probe-card"]')).toBeTruthy();
    expect(document.querySelector('[data-role="fallback-card"]')).toBeTruthy();

    fireEvent.click(document.querySelector('[data-act="gw-models-platform|trae"]') as HTMLButtonElement);
    expect(document.querySelector('[data-role="model-table"]')?.textContent).toContain("kimi-k2");
    expect(document.querySelector('[data-role="fallback-card"]')).toBeTruthy();
    expect(document.querySelector('[data-role="probe-card"]')).toBeNull();

    fireEvent.click(document.querySelector('[data-act="gw-models-platform|qoder"]') as HTMLButtonElement);
    expect(document.querySelector('[data-role="model-table"]')).toBeTruthy();
    expect(document.querySelector('[data-role="fallback-card"]')).toBeTruthy();
    expect(document.querySelector('[data-role="probe-card"]')).toBeNull();
    // Qoder 限额护栏（旧 Qoder 页风险控制能力）并入 Qoder 标签。
    expect(document.querySelector('[data-role="qoder-quota-guard"]')).toBeTruthy();
  });

  it("账号池走 unified_gateway_pool_overview（含豆包、不含 Loomy），页面无旧网关文案与旧端口残留", async () => {
    renderPage();
    fireEvent.click(document.querySelector('[data-act="gw-sub|u-pool"]') as HTMLButtonElement);

    await waitFor(() => expect(document.querySelector('[data-pool="doubao-main"]')).toBeTruthy());
    expect(document.querySelector('[data-pool="loomy-main"]')).toBeNull();

    const text = document.body.textContent ?? "";
    expect(text).not.toContain(LEGACY_MODE_LABEL);
    for (const port of LEGACY_PORTS) expect(text).not.toContain(port);
  });

  it("密钥列表与吊销均走统一网关接口", async () => {
    renderPage();
    fireEvent.click(document.querySelector('[data-act="gw-sub|u-keys"]') as HTMLButtonElement);

    await waitFor(() => expect(document.querySelector('[data-key="uk_1"]')).toBeTruthy());
    fireEvent.click(document.querySelector('[data-act="key-revoke|uk_1"]') as HTMLButtonElement);
    await waitFor(() => expect(apiMocks.revokeUnifiedApiKey).toHaveBeenCalledWith("uk_1"));
  });

  it("请求日志子视图读统一聚合数据源 unifiedLogs，挂载即拉取，不再只依赖 legacy logs", async () => {
    gatewayStoreState.unifiedLogs = [{
      ts: Date.now(),
      endpoint: "/v1/chat/completions",
      method: "POST",
      model: "unified-model-x",
      status: 200,
      latencyMs: 120,
      totalMs: 120,
      keyScope: "unified",
      stream: false,
      attempts: [],
    }];
    renderPage();

    await waitFor(() => expect(gatewayStoreState.loadUnifiedLogs).toHaveBeenCalled());
    fireEvent.click(document.querySelector('[data-act="gw-sub|logs"]') as HTMLButtonElement);

    expect(await screen.findByText("unified-model-x")).toBeTruthy();
    expect(screen.getByText(/WB \/ Trae \/ Qoder 滚动窗口/)).toBeTruthy();
  });
});
