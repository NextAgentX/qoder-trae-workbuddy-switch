// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { RealPlatformSection } from "../RealPlatformSections";

const api = vi.hoisted(() => ({ getScheduleConfig: vi.fn(), saveScheduleConfig: vi.fn(), asError: String }));
vi.mock("@/lib/api", () => api);
vi.mock("@/plugins/platforms/doubao/sections", () => ({}));
vi.mock("@/components/settings/exit-ip-card", () => ({}));
vi.mock("../useAccountsData", () => ({}));
vi.mock("../ui", () => ({ Icon: () => null }));
vi.mock("sonner", () => ({ toast: vi.fn() }));

beforeEach(() => {
  let stored = { trae_checkin_enabled: true, trae_checkin_times: ["08:30"], trae_jwt_refresh_times: ["21:00"], cat_times: ["01:00"] };
  api.getScheduleConfig.mockImplementation(async () => stored);
  api.saveScheduleConfig.mockImplementation(async (next) => (stored = next));
});
afterEach(() => { cleanup(); vi.resetAllMocks(); });

async function mount() {
  render(<RealPlatformSection product="trae" dest="automation" sectionId="schedule" />);
  return await screen.findByLabelText("Trae 自动签到执行时点") as HTMLInputElement;
}
const save = () => fireEvent.click(screen.getByRole("button", { name: "保存" }));

it("逐字录入保留逗号，粘贴后排序去重，重载保持且不影响其它平台", async () => {
  const input = await mount();
  fireEvent.change(input, { target: { value: "" } });
  for (const c of "09:00,18:00") fireEvent.change(input, { target: { value: input.value + c } });
  expect(input.value).toBe("09:00,18:00");
  fireEvent.change(input, { target: { value: `${input.value}，0:5；23:59;9:00` } });
  save();
  await waitFor(() => expect(input.value).toBe("00:05, 09:00, 18:00, 23:59"));
  expect(api.saveScheduleConfig).toHaveBeenCalledWith(expect.objectContaining({ cat_times: ["01:00"] }));
  cleanup();
  expect((await mount()).value).toBe("00:05, 09:00, 18:00, 23:59");
});

it("空且启用时拦截，显式停用保留空表，恢复默认不启用", async () => {
  const input = await mount();
  fireEvent.change(input, { target: { value: "， ;" } });
  save();
  expect(api.saveScheduleConfig).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "停用任务" }));
  save();
  await waitFor(() => expect(input.value).toBe(""));
  expect(api.saveScheduleConfig).toHaveBeenCalledWith(expect.objectContaining({ trae_checkin_enabled: false, trae_checkin_times: [] }));
  fireEvent.click(screen.getAllByRole("button", { name: "恢复默认" })[0]);
  expect(input.value).toBe("09:00, 21:00");
  expect(screen.getByRole("switch", { name: "Trae 自动签到" }).getAttribute("aria-checked")).toBe("false");
});

it("非法分钟与保存失败均保留输入", async () => {
  const input = await mount();
  fireEvent.change(input, { target: { value: "09:60" } });
  save();
  expect(screen.getByRole("alert").textContent).toContain("23:59");
  expect(api.saveScheduleConfig).not.toHaveBeenCalled();
  api.saveScheduleConfig.mockRejectedValueOnce(new Error("失败"));
  fireEvent.change(input, { target: { value: "9:5,18:00" } });
  save();
  await waitFor(() => expect(input.disabled).toBe(false));
  expect(input.value).toBe("9:5,18:00");
});
