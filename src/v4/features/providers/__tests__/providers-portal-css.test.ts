// providers-v13.css 的 Radix Portal 例外规则静态守卫。
//
// 背景：供应商预设选择浮层经 Radix Popover（<PopoverPrimitive.Portal>）挂载到
// document.body，位于 #v4-app 子树之外；这些节点的样式规则必须保持无前缀，
// 否则后代选择器带 `#v4-app` 前缀会匹配失效。
//
// 本测试锁定这一例外集合，防止三类回归：
//   1. 规则被重构 / 重写时删除；
//   2. 误给这些选择器加上 #v4-app 前缀，导致浮层样式失效；
//   3. 新增未前缀规则却未纳入挂载复核。
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const cssPath = join(__dirname, "..", "providers-v13.css");
const source = readFileSync(cssPath, "utf8");

/** 经 Radix Portal 挂载到 body、必须保持无前缀的选择器白名单（共 10 条）。 */
const EXPECTED_UNPREFIXED = [
  ".pv-logo",
  ".pv-logo.is-generic",
  ".pv-logo.is-off",
  ".pv-preset-pop",
  ".pv-preset-empty",
  ".pv-preset-pop .pv-preset-item-text",
  ".pv-preset-pop .pv-preset-item-text b",
  ".pv-preset-pop .pv-preset-item-text .tiny",
  ".pv-preset-empty .pv-preset-custom-btn",
  '[data-radix-popper-content-wrapper]:has(.pv-preset-pop)',
];

/** 去掉 CSS 注释，避免注释里出现的类名被误判为选择器。 */
function stripComments(css: string): string {
  return css.replace(/\/\*[\s\S]*?\*\//g, "");
}

/** 收集所有规则选择器（跳过 @media / @keyframes 等 at-rule 预段）。 */
function collectSelectors(css: string): string[] {
  const clean = stripComments(css);
  const out: string[] = [];
  const re = /([^{}]+)\s*\{/g;
  let match: RegExpExecArray | null;
  while ((match = re.exec(clean))) {
    const prelude = match[1].trim();
    if (!prelude || prelude.startsWith("@")) continue;
    for (const part of prelude.split(",")) out.push(part.trim());
  }
  return out;
}

describe("providers-v13.css · Radix Portal 例外规则守卫", () => {
  it("无前缀规则恰好为白名单内 10 条（防丢失 / 防误加前缀 / 防新增未前缀）", () => {
    const unprefixed = collectSelectors(source).filter(
      (sel) => !sel.startsWith("#v4-app"),
    );
    expect([...unprefixed].sort()).toEqual([...EXPECTED_UNPREFIXED].sort());
  });

  it("保留 Portal 例外块头注释，写明挂载前提与改挂载时的复核义务", () => {
    expect(source).toContain("Radix Portal 例外");
    expect(source).toContain("document.body");
  });

  it("浮层类名仍挂在 Radix Popover 内容上（防重构丢失标记结构）", () => {
    const drawer = readFileSync(
      join(__dirname, "..", "ProviderFormDrawer.tsx"),
      "utf8",
    );
    expect(drawer).toContain('className="pv-preset-pop"');
    expect(drawer).toContain('className="pv-preset-empty"');
    expect(drawer).toContain("pv-preset-custom-btn");
    expect(drawer).toContain('className="pv-preset-item-text"');

    const logos = readFileSync(join(__dirname, "..", "providers-logos.tsx"), "utf8");
    expect(logos).toContain('"pv-logo"');
  });
});
