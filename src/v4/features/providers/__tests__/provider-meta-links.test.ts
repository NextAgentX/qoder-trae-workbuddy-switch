import { describe, expect, it } from "vitest";
import { filterHiddenProviders, resolveProviderMetaLinks } from "../provider-capabilities";

describe("G0.1 meta 展示元数据真实消费（resolveProviderMetaLinks / filterHiddenProviders）", () => {
  it("website / keysUrl 仅放行合法 http(s) URL", () => {
    const r = resolveProviderMetaLinks({
      meta: { website: "https://example.com", keysUrl: "http://keys.example.com/get", iconFrom: "https://cdn.example.com/icon.svg", hidden: false },
    });
    expect(r).toEqual({
      websiteUrl: "https://example.com",
      keysUrl: "http://keys.example.com/get",
      iconFrom: "https://cdn.example.com/icon.svg",
      hidden: false,
    });
  });

  it("拒绝 javascript:/ftp:/非 URL 形态的 website 与 keysUrl（返回 null）", () => {
    const r = resolveProviderMetaLinks({ meta: { website: "javascript:alert(1)", keysUrl: "ftp://files.example.com", iconFrom: "" } });
    expect(r.websiteUrl).toBeNull();
    expect(r.keysUrl).toBeNull();
    expect(r.iconFrom).toBeNull();
    expect(r.hidden).toBe(false);
  });

  it("首尾空白被去除，纯空白 iconFrom 归一为 null", () => {
    const r = resolveProviderMetaLinks({ meta: { website: "  https://a.example  ", keysUrl: " https://b.example/k ", iconFrom: "   " } });
    expect(r.websiteUrl).toBe("https://a.example");
    expect(r.keysUrl).toBe("https://b.example/k");
    expect(r.iconFrom).toBeNull();
  });

  it("meta.iconFrom 正常字符串保留", () => {
    expect(resolveProviderMetaLinks({ meta: { iconFrom: "custom:logo-key" } }).iconFrom).toBe("custom:logo-key");
  });

  it("meta.hidden 非 true 时为 false（undefined / null / 显式 false）", () => {
    expect(resolveProviderMetaLinks({}).hidden).toBe(false);
    expect(resolveProviderMetaLinks({ meta: null }).hidden).toBe(false);
    expect(resolveProviderMetaLinks({ meta: { hidden: false } }).hidden).toBe(false);
  });

  it("meta.hidden === true 时为 true", () => {
    expect(resolveProviderMetaLinks({ meta: { hidden: true } }).hidden).toBe(true);
  });

  it("null/undefined 入参安全降级为全空默认", () => {
    expect(resolveProviderMetaLinks(undefined)).toEqual({ websiteUrl: null, keysUrl: null, iconFrom: null, hidden: false });
    expect(resolveProviderMetaLinks(null)).toEqual({ websiteUrl: null, keysUrl: null, iconFrom: null, hidden: false });
  });

  it("filterHiddenProviders 过滤隐藏项但不删除数组中的原记录引用", () => {
    const visible = { id: "p1", meta: { hidden: false } };
    const hidden = { id: "p2", meta: { hidden: true } };
    const noMeta = { id: "p3" };
    const input = [visible, hidden, noMeta];
    const out = filterHiddenProviders(input);
    expect(out).toEqual([visible, noMeta]);
    expect(input).toHaveLength(3);
    expect(hidden.meta.hidden).toBe(true);
  });

  it("filterHiddenProviders 对全部 hidden=true 返回空数组，原数组不变", () => {
    const input = [{ id: "a", meta: { hidden: true } }, { id: "b", meta: { hidden: true } }];
    expect(filterHiddenProviders(input)).toEqual([]);
    expect(input).toHaveLength(2);
  });

  it("filterHiddenProviders 空输入返回新空数组", () => {
    const input: Array<{ id: string }> = [];
    const out = filterHiddenProviders(input);
    expect(out).toEqual([]);
    expect(out).not.toBe(input);
  });
});
