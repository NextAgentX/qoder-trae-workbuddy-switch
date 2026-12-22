#!/usr/bin/env node
/* 迭代原型 v13 生成脚本（幂等）：v12（冻结）→ v13
 *
 * 输入：iteration-2026-12-v12.html（只读，不改）+ v13-style.css + v13-layer.js
 * 输出：iteration-2026-12-v13.html（单文件自包含：v12 全文 + 版本标识迁移 + 追加 v13 style / layer）
 *
 * 幂等：每次都从冻结的 v12 重新生成，可反复运行。
 * 用法：node docs/prototype/build-iteration-2026-12-v13.cjs
 */
const fs = require("node:fs");
const path = require("node:path");

const dir = __dirname;
const SRC = path.join(dir, "iteration-2026-12-v12.html");
const OUT = path.join(dir, "iteration-2026-12-v13.html");
const CSS = path.join(dir, "v13-style.css");
const JS = path.join(dir, "v13-layer.js");

const V13_TITLE = "Buddy Switch — 迭代功能逻辑与交互原型 v13（2026-12 · 供应商 / Agent 绑定迁入侧栏）";

function mustReplace(html, from, to, label) {
  if (!html.includes(from)) throw new Error("锚点缺失：" + label);
  return html.split(from).join(to);
}

let html = fs.readFileSync(SRC, "utf8");
const css = fs.readFileSync(CSS, "utf8");
const js = fs.readFileSync(JS, "utf8");

/* ---- 1. 版本标识迁移（v12 → v13） ---- */
html = mustReplace(
  html,
  "<title>Buddy Switch — 迭代功能逻辑与交互原型 v12（2026-12 · 四 tab 真实口径 + Agent 会话）</title>",
  "<title>" + V13_TITLE + "</title>",
  "title"
);
html = mustReplace(html, '<body data-prototype-version="v12">', '<body data-prototype-version="v13">', "body[data-prototype-version]");
html = mustReplace(html, '<span class="v">v2026.12.19 · v12</span>', '<span class="v">v2026.12.19 · v13</span>', "设置页版本行");
html = mustReplace(html, '<span class="v7-sr">v12 原型</span>', '<span class="v7-sr">v13 原型</span>', "侧栏 brand 隐藏版本");
html = mustReplace(html, '<span class="grow"></span><span>v12 · 四 tab 对齐</span>', '<span class="grow"></span><span>v13 · 侧栏迁入</span>', "侧栏 ver-row");
html = mustReplace(html, 'role="menuitem">设计说明 <small>v12</small>', 'role="menuitem">设计说明 <small>v13</small>', "命令面板 设计说明 版本");

/* ---- 2. 追加 v13 style + layer（放在 </body> 之前） ---- */
const tail = `\n<style id="v13-style">\n${css}\n</style>\n<script id="v13-layer">\n${js}\n</script>\n`;
if (!html.includes("</body>")) throw new Error("锚点缺失：</body>");
html = html.replace("</body>", tail + "</body>");

fs.writeFileSync(OUT, html, "utf8");
const lines = html.split("\n").length;
console.log(`已生成 ${path.basename(OUT)}：${lines} 行 / ${(Buffer.byteLength(html, "utf8") / 1024).toFixed(0)} KB（源 v12 ${fs.statSync(SRC).size} B + v13 style ${css.length} B + v13 layer ${js.length} B）`);