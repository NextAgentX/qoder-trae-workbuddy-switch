#!/usr/bin/env node
/* 迭代原型 v12 生成脚本（幂等）：v11（冻结）→ v12
 *
 * 输入：iteration-2026-12-v11.html（只读，不改）+ v12-style.css + v12-layer.js
 * 输出：iteration-2026-12-v12.html（单文件自包含：v11 全文 + 版本标识迁移 + 追加 v12 style / layer）
 *
 * 幂等：每次都从冻结的 v11 重新生成（若目标已存在先删再写），可反复运行。
 * 用法：node docs/prototype/build-iteration-2026-12-v12.cjs
 */
const fs = require("node:fs");
const path = require("node:path");

const dir = __dirname;
const SRC = path.join(dir, "iteration-2026-12-v11.html");
const OUT = path.join(dir, "iteration-2026-12-v12.html");
const CSS = path.join(dir, "v12-style.css");
const JS = path.join(dir, "v12-layer.js");

const V12_TITLE = "Buddy Switch — 迭代功能逻辑与交互原型 v12（2026-12 · 四 tab 真实口径 + Agent 会话）";

function mustReplace(html, from, to, label) {
  if (!html.includes(from)) throw new Error("锚点缺失：" + label);
  return html.split(from).join(to);
}

let html = fs.readFileSync(SRC, "utf8");
const css = fs.readFileSync(CSS, "utf8");
const js = fs.readFileSync(JS, "utf8");

/* ---- 1. 版本标识迁移（v11 → v12） ---- */
html = mustReplace(
  html,
  "<title>Buddy Switch — 迭代功能逻辑与交互原型 v11（2026-12 · 官方 Logo）</title>",
  "<title>" + V12_TITLE + "</title>",
  "title"
);
html = mustReplace(html, '<body data-prototype-version="v11">', '<body data-prototype-version="v12">', "body[data-prototype-version]");
html = mustReplace(html, '<div class="kv"><span class="k">版本</span><span class="v">v2026.12.19 · v11</span></div>', '<div class="kv"><span class="k">版本</span><span class="v">v2026.12.19 · v12</span></div>', "设置页版本行");
html = mustReplace(html, '<span class="v7-sr">v11 原型</span>', '<span class="v7-sr">v12 原型</span>', "侧栏 brand 隐藏版本");
html = mustReplace(
  html,
  '<div class="ver-row"><i class="dot"></i><span>v2026.12.19</span><span class="grow"></span><span>v11</span></div>',
  '<div class="ver-row"><i class="dot"></i><span>v2026.12.19</span><span class="grow"></span><span>v12 · 四 tab 对齐</span></div>',
  "侧栏 ver-row"
);
html = mustReplace(html, 'role="menuitem">设计说明 <small>v11</small>', 'role="menuitem">设计说明 <small>v12</small>', "命令面板 设计说明 版本");

/* ---- 2. 追加 v12 style + layer（放在 </body> 之前） ---- */
const tail = `\n<style id="v12-style">\n${css}\n</style>\n<script id="v12-layer">\n${js}\n</script>\n`;
if (!html.includes("</body>")) throw new Error("锚点缺失：</body>");
html = html.replace("</body>", tail + "</body>");

fs.writeFileSync(OUT, html, "utf8");
const lines = html.split("\n").length;
console.log(`已生成 ${path.basename(OUT)}：${lines} 行 / ${(Buffer.byteLength(html, "utf8") / 1024).toFixed(0)} KB（源 v11 ${fs.statSync(SRC).size} B + v12 style ${css.length} B + v12 layer ${js.length} B）`);