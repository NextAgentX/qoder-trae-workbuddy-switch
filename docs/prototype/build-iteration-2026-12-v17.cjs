#!/usr/bin/env node
/* 迭代原型 v17 生成脚本（幂等）：v16（冻结基线）→ v17「对齐当前 GUI」
 *
 * 输入：iteration-2026-12-v16.html（只读，不改）+ v17-style.css + v17-layer.js
 * 输出：iteration-2026-12-v17.html（单文件自包含：v16 全文 + 版本标识迁移 + 追加 v17 style / layer）
 *
 * v17 主题：v16 原型与 src/v4「当前 GUI」（V4 demo 模式 2026-12-25 抓取基准）在功能结构上分叉的页面，
 * 按当前 GUI 重写 —— 概览 / 账号 / 会话 / 配置与接入 / 扩展 / Agent 绑定 / 供应商；
 * 额度页沿用 v16（已按 QUOTA-PAGE-REDESIGN-2026-12 对齐）；路由 / 网关 / 自动化 / 隐私与安全 / 设置 不动。
 * 差异清单见 docs/specs/PROTOTYPE-V17-2026-12.md。
 *
 * 幂等：每次都从冻结的 v16 重新生成，可反复运行；重复运行两次 SHA256 一致。
 * 用法：node docs/prototype/build-iteration-2026-12-v17.cjs
 */
const fs = require("node:fs");
const path = require("node:path");

const dir = __dirname;
const SRC = path.join(dir, "iteration-2026-12-v16.html");
const OUT = path.join(dir, "iteration-2026-12-v17.html");
const CSS = path.join(dir, "v17-style.css");
const JS = path.join(dir, "v17-layer.js");

const V16_TITLE = "Buddy Switch — 迭代功能逻辑与交互原型 v16（2026-12 · 额度页 3 tab 信息架构：额度 / 用量 / 成本 · 账本覆盖条 · tab 头 KPI）";
const V17_TITLE = "Buddy Switch — 迭代功能逻辑与交互原型 v17（2026-12 · 对齐当前 GUI：概览 / 账号 / 会话 / 配置与接入 / 扩展 / Agent 绑定 / 供应商 按 src/v4 实际实现重写）";

function mustReplace(html, from, to, label, expected) {
  const count = html.split(from).length - 1;
  if (count === 0) throw new Error("锚点缺失：" + label);
  if (expected != null && count !== expected) throw new Error("锚点数量不符：" + label + " 期望 " + expected + " 实际 " + count);
  return html.split(from).join(to);
}

let html = fs.readFileSync(SRC, "utf8");
const css = fs.readFileSync(CSS, "utf8");
const js = fs.readFileSync(JS, "utf8");

/* ---- 1. 版本标识迁移（v16 → v17） ---- */
html = mustReplace(html, "<title>" + V16_TITLE + "</title>", "<title>" + V17_TITLE + "</title>", "title", 1);
html = mustReplace(html, '<body data-prototype-version="v16">', '<body data-prototype-version="v17">', "body[data-prototype-version]", 1);
html = mustReplace(html, '<span class="v">v2026.12.25 · v16</span>', '<span class="v">v2026.12.25 · v17</span>', "设置页版本行", 1);
html = mustReplace(html, '<span class="v7-sr">v16 原型</span>', '<span class="v7-sr">v17 原型</span>', "侧栏 brand 隐藏版本", 1);
html = mustReplace(html, '<span class="grow"></span><span>v16 · 额度页 3 tab</span>', '<span class="grow"></span><span>v17 · 对齐当前 GUI</span>', "侧栏 ver-row", 1);
html = mustReplace(html, 'role="menuitem">设计说明 <small>v16</small>', 'role="menuitem">设计说明 <small>v17</small>', "命令面板 设计说明 版本", 1);

/* ---- 2. 追加 v17 style + layer（放在 </body> 之前） ---- */
const tail = `\n<style id="v17-style">\n${css}\n</style>\n<script id="v17-layer">\n${js}\n</script>\n`;
if (!html.includes("</body>")) throw new Error("锚点缺失：</body>");
// 函数替换器：tail 含反引号模板与 $ 序列，按字面量处理
html = html.replace("</body>", () => tail + "</body>");

fs.writeFileSync(OUT, html, "utf8");
const lines = html.split("\n").length;
const sha = require("node:crypto").createHash("sha256").update(html, "utf8").digest("hex").toUpperCase();
console.log(`已生成 ${path.basename(OUT)}：${lines} 行 / ${(Buffer.byteLength(html, "utf8") / 1024).toFixed(0)} KB（源 v16 ${fs.statSync(SRC).size} B + v17 style ${css.length} B + v17 layer ${js.length} B）\nSHA-256 ${sha}`);