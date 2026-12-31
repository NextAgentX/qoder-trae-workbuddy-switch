// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { fusionExecConfigApply, type FusionExecEnvelope } from "@/lib/api/fusion-exec";
import { demoFusionExec } from "@/lib/demo/fusion-exec-demo";
import { FusionConfigPanel } from "../features/fusion/config/FusionConfigPanel";

vi.mock("@/lib/api/fusion-exec", () => ({ fusionExecConfigApply: vi.fn(), fusionExecModeSwitch: vi.fn() }));
vi.mock("@/lib/api/fusion-wave4", () => ({ fusionYamlMergePreview: vi.fn(), fusionSchemaSafetyCheck: vi.fn() }));

const apply = vi.mocked(fusionExecConfigApply);
const demo: typeof fusionExecConfigApply = async args =>
  demoFusionExec("fusion_exec_config_apply", { ...args }) as FusionExecEnvelope;
const control = (name: string) => screen.getByTestId(`fusion-config-${name}`) as HTMLButtonElement;
const preview = async () => {
  fireEvent.click(control("preview-button"));
  await screen.findByTestId("fusion-config-preview-result");
};
afterEach(() => { cleanup(); apply.mockReset(); });

it("失败无确认；A 晚于 B 返回不能覆盖，修改输入使计划作废", async () => {
  let finish!: (v: FusionExecEnvelope) => void;
  const late = new Promise<FusionExecEnvelope>(resolve => { finish = resolve; });
  apply.mockRejectedValueOnce(new Error("503")).mockReturnValueOnce(late).mockImplementation(demo);
  render(<FusionConfigPanel />);
  expect(control("apply-button").disabled).toBe(true);
  fireEvent.click(control("preview-button"));
  await screen.findByTestId("fusion-config-preview-error");
  expect(control("apply-button").disabled).toBe(true);
  fireEvent.click(control("preview-button"));
  fireEvent.change(control("target-root"), { target: { value: "fusion-sandbox/B" } });
  await preview();
  await act(async () => finish({ ok: false, error: "late" }));
  expect(control("preview-result").textContent).toContain("fusion-sandbox/B");
  expect(control("preview-result").textContent).not.toContain("EXAMPLE");
  expect(control("apply-button").disabled).toBe(false);
  fireEvent.change(control("files"), { target: { value: "[]" } });
  expect(control("apply-button").disabled).toBe(true);
});

it("取消默认聚焦、关闭回到预览；失败需重新预览，重复点击只提交一次", async () => {
  apply.mockImplementation(demo);
  render(<FusionConfigPanel />);
  await preview();
  fireEvent.click(control("apply-button"));
  await waitFor(() => expect(document.activeElement).toBe(control("apply-cancel")));
  fireEvent.click(control("apply-cancel"));
  await waitFor(() => expect(document.activeElement).toBe(control("preview-button")));
  expect(control("apply-button").disabled).toBe(true);
  expect(apply).toHaveBeenCalledTimes(1);
  await preview();
  fireEvent.click(control("apply-button"));
  apply.mockRejectedValueOnce(new Error("冲突"));
  const confirm = control("apply-confirm");
  fireEvent.click(confirm);
  fireEvent.click(confirm);
  await screen.findByTestId("fusion-config-apply-error");
  expect(apply).toHaveBeenCalledTimes(3);
  expect(control("apply-button").disabled).toBe(true);
  await preview();
  fireEvent.click(control("apply-button"));
  fireEvent.click(control("apply-confirm"));
  await screen.findByTestId("fusion-config-apply-success");
  expect(control("apply-success").textContent).toContain("仅内存");
});
