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
  SAMPLE_PLAN, SAMPLE_PATCH, SAMPLE_BASE,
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
    expect(html).toContain("差分升级与试解码");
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
  it("读取真实压缩计划、字节数和原因", () => {
    expect(summarizeCompression({ plan: "compress-zstd", bodyLen: 131072, reason: "eligible" })).toContain("zstd 压缩 · 131072 B · eligible");
    expect(summarizeCompression({ plan: "send-plain", bodyLen: 128, reason: "body below minimum" })).toContain("不额外压缩 · 128 B · body below minimum");
  });

  it("summarizeWireDecode 抽取编码与解码字节数", () => {
    const s = summarizeWireDecode({ ok: true, encodingChain: ["gzip"], plainSize: 2048, jsonEquivalent: "private" });
    expect(s).toBe("gzip · 解码后 2048 B");
    expect(summarizeWireDecode({ ok: true, encodingChain: [], plainSize: 0 })).toContain("明文直通");
    expect(() => summarizeWireDecode({ ok: false, error: "invalid gzip header" })).toThrow("invalid gzip header");
  });

  it("清单含可匹配的补丁条目，计划保留动作和原因", () => {
    const manifest = JSON.parse(SAMPLE_PLAN.manifestJson);
    expect(manifest.version).toBe(SAMPLE_PLAN.manifestVersion);
    expect(manifest.patches[0]).toMatchObject({ asset: SAMPLE_PLAN.asset, base: SAMPLE_PLAN.currentSha256, size: SAMPLE_PATCH.length / 2 });
    expect(Buffer.from(SAMPLE_BASE, "hex").toString()).toBe("hello");
    expect(summarizeDeltaPlan({ action: "patch", found: true, file: "a.zst", reason: "patch candidate found" })).toContain("a.zst");
    expect(summarizeDeltaPlan({ action: "whole", found: false, reason: "no patch" })).toBe("全量升级 · no patch");
  });

  it("试解码不是验签，错误信息直接显示", () => {
    expect(summarizePatchVerify({ ok: true, decodedSize: 5, sha256: "a".repeat(64) })).toContain("未验证发布者");
    expect(() => summarizePatchVerify({ ok: false, error: "invalid frame" })).toThrow("invalid frame");
  });

  it("自检读取实际目录和冲突，不把占位响应作为成功", () => {
    const plan = { plan: "compress-zstd", bodyLen: 131072 };
    expect(selfCheckSummary(plan, { entries: [{}], conflicts: [] })).toContain("模型目录 1 项，冲突 0 项");
    expect(() => selfCheckSummary(plan, {})).toThrow("缺少目录");
    for (const summarize of [summarizeCompression, summarizeDeltaPlan, summarizeWireDecode, summarizePatchVerify]) {
      expect(() => summarize({ ok: true, demo: true })).toThrow("演示模式");
      expect(() => summarize({ ok: true })).toThrow("缺少");
      expect(() => summarize(null)).toThrow("缺少");
    }
  });
});
