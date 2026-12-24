#!/usr/bin/env node
/* 额度页重新设计原型 · 生成脚本（幂等）
 *
 * 输入：docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md（方案）
 *       docs/prototype/ui-redesign-batch1-2026-12-24.html（只读：取其 <style> 与外壳 DOM，保持同一套设计语言）
 *       docs/prototype/quota-redesign.css + quota-redesign.js（本页新增样式 / 交互）
 * 输出：docs/prototype/quota-page-redesign.html（单文件自包含：可直接双击打开）
 *
 * 用法：node docs/prototype/build-quota-page-redesign.cjs
 * 幂等：每次从只读源重建，重复运行 SHA256 一致。
 */
const fs = require("node:fs");
const path = require("node:path");

const dir = __dirname;
const BASE = path.join(dir, "ui-redesign-batch1-2026-12-24.html");
const CSS = path.join(dir, "quota-redesign.css");
const JS = path.join(dir, "quota-redesign.js");
const OUT = path.join(dir, "quota-page-redesign.html");

const base = fs.readFileSync(BASE, "utf8");
const css = fs.readFileSync(CSS, "utf8");
const js = fs.readFileSync(JS, "utf8");

/* 1. 从 batch1 取 style 内容 */
const s0 = base.indexOf("<style>");
const s1 = base.indexOf("</style>", s0);
if (s0 < 0 || s1 < 0) throw new Error("batch1 中找不到 <style>");
const baseCss = base.slice(s0 + "<style>".length, s1);

/* 2. 从 batch1 取 body 外壳（从 <body 到 <script> 之前） */
const b0 = base.indexOf("<body");
const sc0 = base.indexOf("<script>", b0);
if (b0 < 0 || sc0 < 0) throw new Error("batch1 中找不到 <body> / <script>");
let shell = base.slice(b0, sc0);

/* 3. 版本行改成验稿标识（只改我们能控制的一处；缺锚点则报错而不是静默） */
const VER_FROM = '<div class="ver-row"><span>v2026.12.24</span><span>v4 · 全量原型</span></div>';
const VER_TO = '<div class="ver-row"><span>v2026.12.25</span><span>额度页重设计 · 验稿</span></div>';
if (!shell.includes(VER_FROM)) throw new Error("batch1 外壳里找不到版本行锚点");
shell = shell.split(VER_FROM).join(VER_TO);

const out = `<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>Buddy Switch · 额度页重新设计原型（2026-12-25 · 3 tab + 账本覆盖条）</title>
<style id="batch1-style">
${baseCss}
</style>
<style id="quota-style">
${css}
</style>
</head>
${shell}<script>
${js}
</script>
</body>
</html>
`;

fs.writeFileSync(OUT, out, "utf8");
console.log(`已生成 ${path.basename(OUT)}：${out.split("\n").length} 行 / ${(Buffer.byteLength(out, "utf8") / 1024).toFixed(0)} KB`);