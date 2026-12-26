#!/usr/bin/env node
/* 迭代原型 v15 生成脚本（幂等）：v14（冻结基线，含 v13+v14 全部层）→ v15
 *
 * 输入：iteration-2026-12-v14.html（只读，不改）+ v15-style.css + v15-layer.js
 * 输出：iteration-2026-12-v15.html（单文件自包含：v14 全文 + 版本标识迁移 + 追加 v15 style / layer）
 *
 * 说明：PLAN-V20.md「原型 v15」节括号中的「v13→v15」按 v14 构建器同构模式落地：
 * v15 以已冻结的 iteration-2026-12-v14.html 为基线（否则 v14 层 7 项断言与 v14 内嵌 DOM 锚点会缺失），
 * 在其上追加 v15 层；v13→v14 的迁移链保持原样可复现。
 *
 * 幂等：每次都从冻结的 v14 重新生成，可反复运行；重复运行两次 SHA256 一致。
 * 用法：node docs/prototype/build-iteration-2026-12-v15.cjs
 */
const fs = require("node:fs");
const path = require("node:path");

const dir = __dirname;
const SRC = path.join(dir, "iteration-2026-12-v14.html");
const OUT = path.join(dir, "iteration-2026-12-v15.html");
const CSS = path.join(dir, "v15-style.css");
const JS = path.join(dir, "v15-layer.js");

const V15_TITLE = "Buddy Switch — 迭代功能逻辑与交互原型 v15（2026-12 · v20 交互深化：模态栈 / 未保存确认 / 池三态 / 可搜索绑定 / 嵌套表单 / 重试 / 删除抽屉 / 无障碍）";

function mustReplace(html, from, to, label) {
  if (!html.includes(from)) throw new Error("锚点缺失：" + label);
  return html.split(from).join(to);
}

let html = fs.readFileSync(SRC, "utf8");
const css = fs.readFileSync(CSS, "utf8");
const js = fs.readFileSync(JS, "utf8");

/* ---- 1. 版本标识迁移（v14 → v15） ---- */
html = mustReplace(
  html,
  "<title>Buddy Switch — 迭代功能逻辑与交互原型 v14（2026-12 · 交互优化：命令面板 / 账号池 / 供应商 / Agent 绑定 / 用量 / 会话）</title>",
  "<title>" + V15_TITLE + "</title>",
  "title"
);
html = mustReplace(html, '<body data-prototype-version="v14">', '<body data-prototype-version="v15">', "body[data-prototype-version]");
html = mustReplace(html, '<span class="v">v2026.12.22 · v14</span>', '<span class="v">v2026.12.22 · v15</span>', "设置页版本行");
html = mustReplace(html, '<span class="v7-sr">v14 原型</span>', '<span class="v7-sr">v15 原型</span>', "侧栏 brand 隐藏版本");
html = mustReplace(html, '<span class="grow"></span><span>v14 · 交互优化</span>', '<span class="grow"></span><span>v15 · 交互深化</span>', "侧栏 ver-row");
html = mustReplace(html, 'role="menuitem">设计说明 <small>v14</small>', 'role="menuitem">设计说明 <small>v15</small>', "命令面板 设计说明 版本");

/* ---- 2. 追加 v15 style + layer（放在 </body> 之前） ---- */
const tail = `\n<style id="v15-style">\n${css}\n</style>\n<script id="v15-layer">\n${js}\n</script>\n`;
if (!html.includes("</body>")) throw new Error("锚点缺失：</body>");
// 用函数替换器：tail 内含 v15$$ 标识符与 "$1" 等序列，字符串替换会把 $$ 折叠为 $、$1 当捕获组；
// 函数返回值按字面量处理，不做 $ 模式替换。
html = html.replace("</body>", () => tail + "</body>");

fs.writeFileSync(OUT, html, "utf8");
const lines = html.split("\n").length;
console.log(`已生成 ${path.basename(OUT)}：${lines} 行 / ${(Buffer.byteLength(html, "utf8") / 1024).toFixed(0)} KB（源 v14 ${fs.statSync(SRC).size} B + v15 style ${css.length} B + v15 layer ${js.length} B）`);
