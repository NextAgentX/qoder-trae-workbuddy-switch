// @vitest-environment jsdom
// Qoder 限额护栏并入统一网关：v4 封装负责作用域切换、配额读取与配置合并保存。
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { QoderQuotaGuardCard } from "../QoderQuotaGuardCard";

vi.mock("@/lib/api", () => ({
  qoderGatewayQuota: vi.fn(),
  getQoderGatewayConfig: vi.fn(),
  saveQoderGatewayConfig: vi.fn(),
  asError: (e: unknown) => (e instanceof Error ? e.message : String(e)),
}));

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn() },
}));

// 旧 UI 组件原样复用；测试里只验证 v4 封装的接线（作用域 / 保存合并 / 写守卫）。
vi.mock("@/components/gateway/qoder-quota-guard", () => ({
  QoderQuotaGuard: (props: {
    quota: unknown;
    onRefresh: () => void;
    onSave: (limits: Record<string, number>) => void;
  }) => (
    <div data-role="qoder-guard-child">
      <span data-role="guard-loaded">{props.quota ? "loaded" : "null"}</span>
      <button type="button" data-act="guard-refresh" onClick={() => void props.onRefresh()}>
        刷新
      </button>
      <button
        type="button"
        data-act="guard-save"
        onClick={() =>
          void props.onSave({
            reserveCredits: 1,
            dailyTokenLimit: 2,
            dailyCreditLimit: 3.5,
            modelDailyTokenLimit: 4,
          })
        }
      >
        保存
      </button>
    </div>
  ),
}));

const qoderGatewayQuota = vi.mocked(api.qoderGatewayQuota);
const getQoderGatewayConfig = vi.mocked(api.getQoderGatewayConfig);
const saveQoderGatewayConfig = vi.mocked(api.saveQoderGatewayConfig);
const toastSuccess = vi.mocked(toast.success);

const QUOTA_CN = {
  date: "2026-12-21",
  limits: { reserveCredits: 0, dailyTokenLimit: 0, dailyCreditLimit: 0, modelDailyTokenLimit: 0, enabled: false },
  accounts: [],
};

beforeEach(() => {
  vi.clearAllMocks();
  qoderGatewayQuota.mockResolvedValue(QUOTA_CN);
  getQoderGatewayConfig.mockResolvedValue({ enabled: true, port: 57895 });
  saveQoderGatewayConfig.mockResolvedValue({ ok: true });
});

afterEach(() => cleanup());

describe("QoderQuotaGuardCard · 统一网关 Qoder 风控并入", () => {
  it("挂载默认读 qoder-cn 配额；切到 qoder-global 按区域重新拉取（两区两本计数）", async () => {
    render(<QoderQuotaGuardCard />);

    await waitFor(() => expect(qoderGatewayQuota).toHaveBeenCalledWith("qoder-cn"));
    expect(document.querySelector('[data-role="guard-loaded"]')?.textContent).toBe("loaded");

    fireEvent.click(document.querySelector('[data-act="qoder-quota-scope|qoder-global"]') as HTMLButtonElement);
    await waitFor(() => expect(qoderGatewayQuota).toHaveBeenLastCalledWith("qoder-global"));
  });

  it("保存时读回 Qoder 配置、合并四条阈值并以 snake_case 整体保存，成功后重取配额", async () => {
    render(<QoderQuotaGuardCard />);
    await waitFor(() => expect(qoderGatewayQuota).toHaveBeenCalled());

    fireEvent.click(document.querySelector('[data-act="guard-save"]') as HTMLButtonElement);

    await waitFor(() => expect(getQoderGatewayConfig).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(saveQoderGatewayConfig).toHaveBeenCalledTimes(1));
    const saved = saveQoderGatewayConfig.mock.calls[0][0] as unknown as Record<string, unknown>;
    expect(saved).toMatchObject({
      reserve_credits: 1,
      daily_token_limit: 2,
      daily_credit_limit: 3.5,
      model_daily_token_limit: 4,
    });
    // 保存成功后重取当前作用域配额（挂载 1 次 + 保存后 1 次）。
    await waitFor(() => expect(qoderGatewayQuota).toHaveBeenCalledTimes(2));
    expect(toastSuccess).toHaveBeenCalled();
  });

  it("guardWrite 拒绝写入时不调用保存接口", async () => {
    const guardWrite = vi.fn(() => false);
    render(<QoderQuotaGuardCard guardWrite={guardWrite} />);
    await waitFor(() => expect(qoderGatewayQuota).toHaveBeenCalled());

    fireEvent.click(document.querySelector('[data-act="guard-save"]') as HTMLButtonElement);
    expect(guardWrite).toHaveBeenCalled();
    expect(saveQoderGatewayConfig).not.toHaveBeenCalled();
  });
});
