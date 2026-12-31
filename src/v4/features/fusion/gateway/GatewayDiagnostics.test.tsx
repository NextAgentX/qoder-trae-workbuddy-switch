// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { FusionGatewayWorkbench } from "./FusionGatewayWorkbench";
import { SAMPLE_BASE, SAMPLE_PATCH, SAMPLE_PLAN } from "./gateway-logic";

const api = vi.hoisted(() => ({
  fusionOutboundCompressionPreview: vi.fn(), fusionWireDecodePreview: vi.fn(),
  fusionDeltaPlanUpgrade: vi.fn(), fusionDeltaVerifyPatch: vi.fn(), fusionAggregateCatalogPreview: vi.fn(),
}));
vi.mock("@/lib/api/fusion-wave4", () => api);
vi.mock("@/lib/api/fusion-wave56", () => api);

afterEach(() => { cleanup(); vi.resetAllMocks(); });

it("首次点击压缩使用未编码的 128 KiB POST 样本；切换已编码后明确不再压缩", async () => {
  api.fusionOutboundCompressionPreview
    .mockResolvedValueOnce({ plan: "compress-zstd", bodyLen: 131072, reason: "eligible" })
    .mockResolvedValueOnce({ plan: "send-plain", bodyLen: 131072, reason: "already carries content-encoding" });
  render(<FusionGatewayWorkbench />);
  fireEvent.click(screen.getByText("出站压缩预览"));
  await screen.findByText(/使用 zstd 压缩/);
  expect(api.fusionOutboundCompressionPreview).toHaveBeenCalledWith(expect.objectContaining({
    method: "POST", bodyLen: 131072, hasContentEncoding: false, sessionClientProvided: true,
  }));
  fireEvent.click(screen.getByRole("switch"));
  expect(screen.queryByText(/使用 zstd 压缩/)).toBeNull();
  fireEvent.click(screen.getByText("出站压缩预览"));
  await screen.findByText(/不额外压缩/);
  expect(api.fusionOutboundCompressionPreview).toHaveBeenLastCalledWith(expect.objectContaining({ hasContentEncoding: true }));
});

it("明文不标 gzip，不展示原文；演示响应清除上次结果", async () => {
  api.fusionWireDecodePreview.mockResolvedValueOnce({ ok: true, encodingChain: [], plainSize: 32, jsonEquivalent: "secret" })
    .mockResolvedValueOnce({ ok: true, demo: true });
  render(<FusionGatewayWorkbench />);
  fireEvent.click(screen.getByText("Wire 解码预览"));
  await screen.findByText(/明文直通/);
  expect(api.fusionWireDecodePreview).toHaveBeenCalledWith({ bodyB64: btoa('{"prompt":"hello","stream":true}') });
  expect(screen.queryByText(/secret/)).toBeNull();
  fireEvent.click(screen.getByText("Wire 解码预览"));
  await screen.findByText(/演示模式/);
  expect(screen.queryByText(/明文直通/)).toBeNull();
});

it("差分和目录默认参数匹配核心协议", async () => {
  api.fusionDeltaPlanUpgrade.mockResolvedValue({ action: "patch", found: true, reason: "patch candidate found", file: "sample.zst" });
  api.fusionDeltaVerifyPatch.mockResolvedValue({ ok: true, sha256: "a".repeat(64), decodedSize: 5 });
  api.fusionAggregateCatalogPreview.mockResolvedValue({ entries: [{}], conflicts: [] });
  api.fusionOutboundCompressionPreview.mockResolvedValue({ plan: "compress-zstd", bodyLen: 131072 });
  render(<FusionGatewayWorkbench />);
  fireEvent.mouseDown(screen.getByText("差分升级与试解码"), { button: 0 });
  fireEvent.click(screen.getByText("差分升级计划"));
  await screen.findByText(/候选补丁/);
  expect(api.fusionDeltaPlanUpgrade).toHaveBeenCalledWith(SAMPLE_PLAN);
  fireEvent.click(screen.getByTestId("fusion-gateway-patch-verify-btn"));
  await screen.findByText(/试解码 5 B/);
  expect(api.fusionDeltaVerifyPatch).toHaveBeenCalledWith({ baseHex: SAMPLE_BASE, patchHex: SAMPLE_PATCH });
  fireEvent.mouseDown(screen.getByText("能力自检"), { button: 0 });
  fireEvent.click(screen.getByTestId("fusion-gateway-selfcheck-btn"));
  await screen.findByText(/模型目录 1 项/);
  expect(JSON.parse(api.fusionAggregateCatalogPreview.mock.calls[0][0].membersJson)[0].models[0].model).toBe("m1");
});
