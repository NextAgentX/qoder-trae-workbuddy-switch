#!/usr/bin/env node
/* 迭代原型 v14 生成脚本（幂等）：v13（冻结）→ v14
 *
 * 输入：iteration-2026-12-v13.html（只读，不改）+ v14-style.css + v14-layer.js
 * 输出：iteration-2026-12-v14.html（单文件自包含：v13 全文 + 版本标识迁移 + 追加 v14 style / layer）
 *
 * 幂等：每次都从冻结的 v13 重新生成，可反复运行；重复运行两次 SHA256 一致。
 * 用法：node docs/prototype/build-iteration-2026-12-v14.cjs
 */
const fs = require("node:fs");
const path = require("node:path");

const dir = __dirname;
const SRC = path.join(dir, "iteration-2026-12-v13.html");
const OUT = path.join(dir, "iteration-2026-12-v14.html");
const CSS = path.join(dir, "v14-style.css");
const JS = path.join(dir, "v14-layer.js");

const V14_TITLE = "Buddy Switch — 迭代功能逻辑与交互原型 v14（2026-12 · 交互优化：命令面板 / 账号池 / 供应商 / Agent 绑定 / 用量 / 会话）";

function mustReplace(html, from, to, label) {
  if (!html.includes(from)) throw new Error("锚点缺失：" + label);
  return html.split(from).join(to);
}

let html = fs.readFileSync(SRC, "utf8");
const css = fs.readFileSync(CSS, "utf8");
const js = fs.readFileSync(JS, "utf8");

/* ---- 1. 版本标识迁移（v13 → v14） ---- */
html = mustReplace(
  html,
  "<title>Buddy Switch — 迭代功能逻辑与交互原型 v13（2026-12 · 供应商 / Agent 绑定迁入侧栏）</title>",
  "<title>" + V14_TITLE + "</title>",
  "title"
);
html = mustReplace(html, '<body data-prototype-version="v13">', '<body data-prototype-version="v14">', "body[data-prototype-version]");
html = mustReplace(html, '<span class="v">v2026.12.19 · v13</span>', '<span class="v">v2026.12.22 · v14</span>', "设置页版本行");
html = mustReplace(html, '<span class="v7-sr">v13 原型</span>', '<span class="v7-sr">v14 原型</span>', "侧栏 brand 隐藏版本");
html = mustReplace(html, '<span class="grow"></span><span>v13 · 侧栏迁入</span>', '<span class="grow"></span><span>v14 · 交互优化</span>', "侧栏 ver-row");
html = mustReplace(html, 'role="menuitem">设计说明 <small>v13</small>', 'role="menuitem">设计说明 <small>v14</small>', "命令面板 设计说明 版本");

/* ---- 2. 追加 v14 style + layer（放在 </body> 之前） ---- */
const tail = `\n<style id="v14-style">\n${css}\n</style>\n<script id="v14-layer">\n${js}\n</script>\n`;
if (!html.includes("</body>")) throw new Error("锚点缺失：</body>");
// 用函数替换器：tail 内含 v14$$ 标识符与 "$1" 等序列，字符串替换会把 $$ 折叠为 $、$1 当捕获组；
// 函数返回值按字面量处理，不做 $ 模式替换。
html = html.replace("</body>", () => tail + "</body>");

fs.writeFileSync(OUT, html, "utf8");
const lines = html.split("\n").length;
console.log(`已生成 ${path.basename(OUT)}：${lines} 行 / ${(Buffer.byteLength(html, "utf8") / 1024).toFixed(0)} KB（源 v13 ${fs.statSync(SRC).size} B + v14 style ${css.length} B + v14 layer ${js.length} B）`);
