// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { RiskControlCard } from "../RiskControlCard";

vi.mock("@/lib/api", () => ({
  getRiskControlSettings: vi.fn(),
  saveRiskControlSettings: vi.fn(),
  asError: (e: unknown) => (e instanceof Error ? e.message : String(e)),
}));

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn() },
}));

const getRiskControlSettings = vi.mocked(api.getRiskControlSettings);
const saveRiskControlSettings = vi.mocked(api.saveRiskControlSettings);
const toastSuccess = vi.mocked(toast.success);
const toastError = vi.mocked(toast.error);

const SAVED = {
  enabled: true,
  requests_per_minute: 42,
  max_in_flight_per_account: 3,
  max_in_flight_global: 7,
  min_account_gap_ms: 1200,
  max_transient_attempts: 2,
  fallback_cooldown_secs: 90,
};

beforeEach(() => {
  vi.clearAllMocks();
  getRiskControlSettings.mockResolvedValue({ ...SAVED });
  saveRiskControlSettings.mockResolvedValue({ ...SAVED });
});

afterEach(() => cleanup());

describe("RiskControlCard · 真实后端读写", () => {
  it("挂载调用 getRiskControlSettings，卡片指标砖与抽屉表单都回填返回值", async () => {
    render(<RiskControlCard />);

    await waitFor(() => expect(getRiskControlSettings).toHaveBeenCalledTimes(1));
    // 卡片指标砖：42 次 / 分钟
    expect(screen.getByText(/42 次 \/ 分钟/)).toBeTruthy();
    expect(screen.getByText(/1200 毫秒/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /编辑风控设置/ }));
    const dialog = await screen.findByRole("dialog", { name: "请求风控设置" });
    expect(dialog).toBeTruthy();

    expect((document.getElementById("risk-rpm") as HTMLInputElement).value).toBe("42");
    expect((document.getElementById("risk-conc-acct") as HTMLInputElement).value).toBe("3");
    expect((document.getElementById("risk-conc-global") as HTMLInputElement).value).toBe("7");
    expect((document.getElementById("risk-gap") as HTMLInputElement).value).toBe("1200");
    expect((document.getElementById("risk-retry") as HTMLInputElement).value).toBe("2");
    expect((document.getElementById("risk-cooldown") as HTMLInputElement).value).toBe("90");
    expect((document.getElementById("risk-enabled") as HTMLInputElement).checked).toBe(true);
  });

  it("保存调用 saveRiskControlSettings，成功后用返回值回填并关闭抽屉", async () => {
    saveRiskControlSettings.mockResolvedValue({ ...SAVED, requests_per_minute: 55 });
    render(<RiskControlCard />);
    await waitFor(() => expect(getRiskControlSettings).toHaveBeenCalled());

    fireEvent.click(screen.getByRole("button", { name: /编辑风控设置/ }));
    await screen.findByRole("dialog", { name: "请求风控设置" });

    const rpm = document.getElementById("risk-rpm") as HTMLInputElement;
    fireEvent.change(rpm, { target: { value: "55" } });
    fireEvent.click(screen.getByRole("button", { name: /保存风控设置/ }));

    await waitFor(() => expect(saveRiskControlSettings).toHaveBeenCalledTimes(1));
    expect(saveRiskControlSettings).toHaveBeenCalledWith(
      expect.objectContaining({ requests_per_minute: 55, enabled: true }),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    // 卡片砖回填保存后的返回值
    expect(screen.getByText(/55 次 \/ 分钟/)).toBeTruthy();
    expect(toastSuccess).toHaveBeenCalledWith("风控设置已保存");
  });

  it("保存失败时抽屉保持打开、用户输入保留、错误可见且不假装成功", async () => {
    saveRiskControlSettings.mockRejectedValue(new Error("后端校验失败：requests_per_minute must be 0..=600"));
    render(<RiskControlCard />);
    await waitFor(() => expect(getRiskControlSettings).toHaveBeenCalled());

    fireEvent.click(screen.getByRole("button", { name: /编辑风控设置/ }));
    await screen.findByRole("dialog", { name: "请求风控设置" });

    const rpm = document.getElementById("risk-rpm") as HTMLInputElement;
    fireEvent.change(rpm, { target: { value: "42" } });
    fireEvent.click(screen.getByRole("button", { name: /保存风控设置/ }));

    await waitFor(() => expect(saveRiskControlSettings).toHaveBeenCalledTimes(1));
    const errorBox = document.querySelector('[data-role="risk-error"]');
    expect(errorBox?.textContent).toContain("保存失败");
    expect(errorBox?.textContent).toContain("must be 0..=600");
    // 抽屉仍在、输入未丢
    expect(screen.getByRole("dialog", { name: "请求风控设置" })).toBeTruthy();
    expect((document.getElementById("risk-rpm") as HTMLInputElement).value).toBe("42");
    expect(toastError).toHaveBeenCalled();
    expect(toastSuccess).not.toHaveBeenCalled();
  });

  it("卡片总开关切换直接持久化 enabled（无需开抽屉）", async () => {
    render(<RiskControlCard />);
    await waitFor(() => expect(getRiskControlSettings).toHaveBeenCalled());

    const toggle = screen.getByRole("switch", { name: "启用或关闭请求风控" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(toggle);

    await waitFor(() => expect(saveRiskControlSettings).toHaveBeenCalledTimes(1));
    expect(saveRiskControlSettings).toHaveBeenCalledWith(
      expect.objectContaining({ enabled: false }),
    );
  });

  it("客户端校验：越界整数不发请求并在抽屉内提示", async () => {
    render(<RiskControlCard />);
    await waitFor(() => expect(getRiskControlSettings).toHaveBeenCalled());

    fireEvent.click(screen.getByRole("button", { name: /编辑风控设置/ }));
    await screen.findByRole("dialog", { name: "请求风控设置" });

    const rpm = document.getElementById("risk-rpm") as HTMLInputElement;
    fireEvent.change(rpm, { target: { value: "9999" } });
    fireEvent.click(screen.getByRole("button", { name: /保存风控设置/ }));

    expect(saveRiskControlSettings).not.toHaveBeenCalled();
    const errorBox = document.querySelector('[data-role="risk-error"]');
    expect(errorBox?.textContent).toContain("范围为 0–600");
  });
});
