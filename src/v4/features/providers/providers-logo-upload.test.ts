import { describe, expect, it } from "vitest";

import {
  isValidLogoDataUrl,
  LOGO_MAX_SOURCE_BYTES,
  validateLogoFile,
} from "./providers-logo-upload";

describe("validateLogoFile · O6 上传前纯校验", () => {
  it("接受 PNG / JPEG / WebP（MIME 或扩展名兜底）", () => {
    expect(validateLogoFile({ name: "a.png", type: "image/png", size: 100 })).toBeNull();
    expect(validateLogoFile({ name: "a.jpg", type: "image/jpeg", size: 100 })).toBeNull();
    expect(validateLogoFile({ name: "a.jpeg", type: "image/jpeg", size: 100 })).toBeNull();
    expect(validateLogoFile({ name: "a.webp", type: "image/webp", size: 100 })).toBeNull();
    // 某些环境 MIME 为空，扩展名仍可兜底。
    expect(validateLogoFile({ name: "a.PNG", type: "", size: 100 })).toBeNull();
  });

  it("拒绝非法类型 / 空文件 / 超过 8MB 原图", () => {
    expect(validateLogoFile({ name: "a.gif", type: "image/gif", size: 100 })).toContain("PNG");
    expect(validateLogoFile({ name: "a.svg", type: "image/svg+xml", size: 100 })).toContain("PNG");
    expect(validateLogoFile({ name: "a.png", type: "image/png", size: 0 })).toContain("空");
    expect(
      validateLogoFile({ name: "a.png", type: "image/png", size: LOGO_MAX_SOURCE_BYTES + 1 }),
    ).toContain("8MB");
  });
});

describe("isValidLogoDataUrl · O6 data URI 前端兜底", () => {
  it("仅接受 png base64 data URI 且长度受限", () => {
    expect(isValidLogoDataUrl("data:image/png;base64,iVBORw0KGgo=")).toBe(true);
    expect(isValidLogoDataUrl("data:image/svg+xml;base64,PHN2Zz4=")).toBe(false);
    expect(isValidLogoDataUrl("https://example.com/a.png")).toBe(false);
    expect(isValidLogoDataUrl("data:image/png;base64,!!!not-base64")).toBe(false);
    expect(isValidLogoDataUrl("data:image/png;base64,")).toBe(false);
    expect(isValidLogoDataUrl(`data:image/png;base64,${"A".repeat(70000)}`)).toBe(false);
  });
});
