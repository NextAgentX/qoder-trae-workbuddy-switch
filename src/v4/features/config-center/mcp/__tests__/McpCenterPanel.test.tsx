// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { McpCenterPanel } from "../McpCenterPanel";

const api = vi.hoisted(() => ({ mcpCenterList: vi.fn(), mcpCenterToggleApp: vi.fn(), mcpCenterResync: vi.fn() }));
vi.mock("@/lib/api/center", () => api);
vi.mock("@/lib/api", () => ({ asError: String }));
vi.mock("@/lib/api/client", () => ({ asError: String }));
vi.mock("@/lib/update", () => ({ openReleaseUrl: vi.fn() }));
vi.mock("../McpServerDialog", () => ({ McpServerDialog: () => null }));

const view = {
  appInfos: ["claude", ...Array.from({ length: 15 }, (_, i) => `mock${i}`), "qoder"].map((app) => ({
    app, label: app === "qoder" ? "Qoder CLI" : app, available: true, path: "",
  })),
  servers: [{ name: "Demo", id: "demo", server: { command: "demo" }, apps: {}, tags: [] }],
  discovery: { servers: [], failedApps: [] },
};

beforeEach(() => {
  vi.stubGlobal("innerWidth", 720);
  api.mcpCenterList.mockResolvedValue(view);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

it("720 宽单列可用键盘选到末端 Qoder CLI，筛选不写入，开关失败保留端名和原因", async ({ onTestFinished }) => {
  // Radix 在键盘导航时滚动至选项；jsdom 不实现布局。
  const scroll = HTMLElement.prototype.scrollIntoView;
  HTMLElement.prototype.scrollIntoView = vi.fn();
  onTestFinished(() => { HTMLElement.prototype.scrollIntoView = scroll; });
  api.mcpCenterToggleApp.mockRejectedValue("配置冲突");
  render(<McpCenterPanel />);
  const trigger = await screen.findByRole("combobox", { name: "筛选矩阵客户端" });
  expect(screen.getAllByRole("switch")).toHaveLength(1);
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "ArrowDown" });
  const last = await screen.findByRole("option", { name: "Qoder CLI" });
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "End" });
  await waitFor(() => expect(document.activeElement).toBe(last));
  fireEvent.keyDown(last, { key: "Enter" });
  expect(trigger.textContent).toContain("Qoder CLI");
  expect(api.mcpCenterToggleApp).not.toHaveBeenCalled();
  const toggle = screen.getByRole("switch", { name: "Demo · Qoder CLI" });
  toggle.focus();
  expect(document.activeElement).toBe(toggle);
  fireEvent.click(toggle);
  expect(api.mcpCenterToggleApp).toHaveBeenCalledWith("demo", "qoder", true);
  expect((await screen.findByRole("alert")).textContent).toContain("Demo · Qoder CLI 切换失败：配置冲突");
});

it("宽窗保留全矩阵，同一同步冲突只显示一次，重试只针对失败端", async () => {
  vi.stubGlobal("innerWidth", 1440);
  api.mcpCenterResync.mockResolvedValueOnce([
    { app: "claude", label: "Claude Code", ok: false, error: "文件冲突" },
    { app: "qoder", label: "Qoder CLI", ok: false, error: "文件冲突" },
    { app: "mock0", ok: true },
  ]).mockResolvedValueOnce([{ app: "claude", ok: true }, { app: "qoder", ok: true }]);
  render(<McpCenterPanel />);
  expect(await screen.findAllByRole("switch")).toHaveLength(17);
  fireEvent.click(screen.getByRole("button", { name: "重新同步" }));
  expect((await screen.findByRole("alert")).textContent?.split("文件冲突")).toHaveLength(2);
  expect(screen.getByText("Claude Code、Qoder CLI：文件冲突")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "重试" }));
  expect(api.mcpCenterResync).toHaveBeenLastCalledWith(["claude", "qoder"]);
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
});

it("同步后刷新失败时隐藏旧矩阵与发现项，禁用同步和新增", async () => {
  api.mcpCenterList.mockResolvedValueOnce({
    ...view, discovery: { servers: [{ id: "old", apps: ["claude"] }], failedApps: [] },
  }).mockRejectedValueOnce("中心库读取冲突");
  api.mcpCenterResync.mockResolvedValueOnce([{ app: "claude", ok: true }]);
  render(<McpCenterPanel />);
  await screen.findByRole("button", { name: "全部导入" });
  fireEvent.click(screen.getByRole("button", { name: "重新同步" }));
  expect((await screen.findByRole("alert")).textContent).toContain("中心库读取冲突");
  expect(screen.queryByText(/共 .* 个服务器/)).toBeNull();
  expect(screen.queryByRole("switch")).toBeNull();
  expect(screen.queryByRole("button", { name: "全部导入" })).toBeNull();
  expect(screen.getByRole("button", { name: "重新同步" }).hasAttribute("disabled")).toBe(true);
  expect(screen.getByRole("button", { name: "添加服务器" }).hasAttribute("disabled")).toBe(true);
});
