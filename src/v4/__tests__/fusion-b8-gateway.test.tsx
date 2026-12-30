// B8 · 网关页融合面板测试：静态 markup 断言 + base64 / 摘要纯逻辑。
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

vi.mock("@/lib/api/fusion-wave4", () => ({
  fusionDeltaPlanUpgrade: vi.fn(),
  fusionDeltaVerifyPatch: vi.fn(),
}));
vi.mock("@/lib/api/fusion-wave56", () => ({
  fusionAggregateCatalogPreview: vi.fn(),
  fusionOutboundCompressionPreview: vi.fn(),
  fusionWireDecodePreview: vi.fn(),
}));
vi.mock("@/lib/api/fusion-exec", () => ({}));

import { FusionGatewayWorkbench } from "../features/fusion/gateway/FusionGatewayWorkbench";
import {
  selfCheckSummary,
  summarizeCompression,
  summarizeDeltaPlan,
  summarizePatchVerify,
  summarizeWireDecode,
  utf8ToBase64,
} from "../features/fusion/gateway/gateway-logic";

function renderMarkup(): string {
  return renderToStaticMarkup(createElement(FusionGatewayWorkbench));
}

function findTag(html: string, testid: string): string {
  const idx = html.indexOf(`data-testid="${testid}"`);
  expect(idx, `markup 中应存在 ${testid}`).toBeGreaterThan(-1);
  const open = html.lastIndexOf("<", idx);
  const close = html.indexOf(">", idx);
  return html.slice(open, close + 1);
}

describe("B8 · FusionGatewayWorkbench 静态 markup", () => {
  it("渲染面板容器与标题", () => {
    const html = renderMarkup();
    expect(html).toContain('data-testid="fusion-gateway-workbench"');
    expect(html).toContain("融合网关 · 压缩 / 差分 / 能力自检");
  });

  it("目标 URL 输入框带默认值", () => {
    const tag = findTag(renderMarkup(), "fusion-gateway-url-input");
    expect(tag).toContain("https://chatgpt.com/backend-api/codex/responses");
  });

  it("请求体内容输入框就位", () => {
    expect(renderMarkup()).toContain('data-testid="fusion-gateway-body-input"');
  });

  it("请求体文本内容出现在完整 markup 中", () => {
    expect(renderMarkup()).toContain("prompt");
  });

  it("HTTP 方法切换与压缩 / 解码按钮就位", () => {
    const html = renderMarkup();
    expect(html).toContain('data-testid="fusion-gateway-method-btn"');
    expect(html).toContain('data-testid="fusion-gateway-compress-btn"');
    expect(html).toContain('data-testid="fusion-gateway-wire-decode-btn"');
  });

  it("差分升级与能力自检 Tab 触发器就位", () => {
    const html = renderMarkup();
    expect(html).toContain("差分升级与验签");
    expect(html).toContain("能力自检");
  });
});

describe("B8 · utf8ToBase64 纯编码", () => {
  it("ASCII 与 Buffer 标准结果一致", () => {
    expect(utf8ToBase64("hello")).toBe(Buffer.from("hello", "utf8").toString("base64"));
  });

  it("中文与 Buffer 标准结果一致", () => {
    expect(utf8ToBase64("中文测试")).toBe(Buffer.from("中文测试", "utf8").toString("base64"));
  });

  it("空字符串返回空 base64", () => {
    expect(utf8ToBase64("")).toBe("");
  });

  it("1 / 2 / 3 字节补齐结果正确", () => {
    expect(utf8ToBase64("f")).toBe("Zg==");
    expect(utf8ToBase64("fo")).toBe("Zm8=");
    expect(utf8ToBase64("foo")).toBe("Zm9v");
  });

  it("emoji 代理对与 Buffer 标准结果一致", () => {
    expect(utf8ToBase64("🚀")).toBe(Buffer.from("🚀", "utf8").toString("base64"));
  });
});

describe("B8 · 预览结果摘要纯逻辑", () => {
  it("summarizeCompression 抽取协商编码与字节数", () => {
    const s = summarizeCompression({ ok: true, contentEncoding: "gzip", bodyLen: 1024 });
    expect(s.negotiated).toBe("gzip");
    expect(s.bodyLen).toBe(1024);
    expect(s.ok).toBe(true);
  });

  it("summarizeWireDecode 抽取编码与解码字节数", () => {
    const s = summarizeWireDecode({ ok: true, encoding: "gzip", decodedBytes: 2048 });
    expect(s.encoding).toBe("gzip");
    expect(s.decodedBytes).toBe(2048);
  });

  it("summarizeDeltaPlan 抽取升级策略与补丁大小", () => {
    const s = summarizeDeltaPlan({ strategy: "delta", sizeBytes: 512 });
    expect(s.mode).toBe("delta");
    expect(s.sizeBytes).toBe(512);
  });

  it("summarizePatchVerify 识别验签通过 / 失败", () => {
    expect(summarizePatchVerify({ ok: true, detail: "match" }).valid).toBe(true);
    expect(summarizePatchVerify({ valid: false, reason: "hash mismatch" }).valid).toBe(false);
  });

  it("selfCheckSummary 合并压缩自检与成员数", () => {
    const s = selfCheckSummary(
      { ok: true },
      { members: [{ id: "a" }, { id: "b" }, { id: "c" }] },
    );
    expect(s.compressionOk).toBe(true);
    expect(s.members).toBe(3);
  });
});
