#!/usr/bin/env node
/* 迭代原型 v16 生成脚本（幂等）：v15（冻结基线，含 v13 + v14 + v15 全部层）→ v16
 *
 * 输入：iteration-2026-12-v15.html（只读，不改）+ v16-style.css + v16-layer.js
 * 输出：iteration-2026-12-v16.html（单文件自包含：v15 全文 + 版本标识迁移 + 额度页 tab 值锚点迁移 + 追加 v16 style / layer）
 *
 * v16 主题：额度页按 3 个页签（额度 / 用量 / 成本）重做信息架构（docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md）。
 *   1) 版本标识锚点 v15 → v16（title / body[data-prototype-version] / 设置页版本行 / 侧栏 brand 隐藏版本 / 侧栏 ver-row / 命令面板 设计说明 版本）。
 *   2) 旧层「quotaTab」值锚点迁移（等价于发货实现 store.ts 的 normalizeQuotaTab；不改任何旧层的业务逻辑）：
 *      - 初始 state.quotaTab: "calendar" → "quota"（默认落在「额度」）；
 *      - 旧动作写入 state.quotaTab = "overview"（2 处：v10-agent-usage / ext 用量入口）→ "usage"；
 *      - v9 范围菜单关闭时的 renderView 守卫（2 处）与 v14 用量请求日志筛选汇总守卫（1 处）→ 同时接受 "usage"。
 *   3) </body> 前追加 <style id="v16-style"> + <script id="v16-layer">（v16 layer 重写 VIEWS.quota 并包装 handleAction / render）。
 *
 * 幂等：每次都从冻结的 v15 重新生成，可反复运行；重复运行两次 SHA256 一致。
 * 用法：node docs/prototype/build-iteration-2026-12-v16.cjs
 */
const fs = require("node:fs");
const path = require("node:path");

const dir = __dirname;
const SRC = path.join(dir, "iteration-2026-12-v15.html");
const OUT = path.join(dir, "iteration-2026-12-v16.html");
const CSS = path.join(dir, "v16-style.css");
const JS = path.join(dir, "v16-layer.js");

const V15_TITLE = "Buddy Switch — 迭代功能逻辑与交互原型 v15（2026-12 · v20 交互深化：模态栈 / 未保存确认 / 池三态 / 可搜索绑定 / 嵌套表单 / 重试 / 删除抽屉 / 无障碍）";
const V16_TITLE = "Buddy Switch — 迭代功能逻辑与交互原型 v16（2026-12 · 额度页 3 tab 信息架构：额度 / 用量 / 成本 · 账本覆盖条 · tab 头 KPI）";

function mustReplace(html, from, to, label, expected) {
  const count = html.split(from).length - 1;
  if (count === 0) throw new Error("锚点缺失：" + label);
  if (expected != null && count !== expected) throw new Error("锚点数量不符：" + label + " 期望 " + expected + " 实际 " + count);
  return html.split(from).join(to);
}

let html = fs.readFileSync(SRC, "utf8");
const css = fs.readFileSync(CSS, "utf8");
const js = fs.readFileSync(JS, "utf8");

/* ---- 1. 版本标识迁移（v15 → v16） ---- */
html = mustReplace(html, "<title>" + V15_TITLE + "</title>", "<title>" + V16_TITLE + "</title>", "title", 1);
html = mustReplace(html, '<body data-prototype-version="v15">', '<body data-prototype-version="v16">', "body[data-prototype-version]", 1);
html = mustReplace(html, '<span class="v">v2026.12.22 · v15</span>', '<span class="v">v2026.12.25 · v16</span>', "设置页版本行", 1);
html = mustReplace(html, '<span class="v7-sr">v15 原型</span>', '<span class="v7-sr">v16 原型</span>', "侧栏 brand 隐藏版本", 1);
html = mustReplace(html, '<span class="grow"></span><span>v15 · 交互深化</span>', '<span class="grow"></span><span>v16 · 额度页 3 tab</span>', "侧栏 ver-row", 1);
html = mustReplace(html, 'role="menuitem">设计说明 <small>v15</small>', 'role="menuitem">设计说明 <small>v16</small>', "命令面板 设计说明 版本", 1);

/* ---- 2. 旧层 quotaTab 值锚点迁移（对齐发货实现 normalizeQuotaTab） ---- */
html = mustReplace(html, 'quotaTab: "calendar",', 'quotaTab: "quota",', "初始 state.quotaTab", 1);
html = mustReplace(html, 'state.quotaTab = "overview";', 'state.quotaTab = "usage";', "旧动作写入 overview → usage", 2);
html = mustReplace(
  html,
  'if (state.dest === "quota" && state.quotaTab === "overview") renderView();',
  'if (state.dest === "quota" && (state.quotaTab === "overview" || state.quotaTab === "usage")) renderView();',
  "v9 范围菜单关闭守卫",
  2
);
html = mustReplace(
  html,
  'if (state.dest !== "quota" || state.quotaTab !== "overview") return;',
  'if (state.dest !== "quota" || (state.quotaTab !== "overview" && state.quotaTab !== "usage")) return;',
  "v14 用量请求日志筛选汇总守卫",
  1
);

/* ---- 3. 追加 v16 style + layer（放在 </body> 之前） ---- */
const tail = `\n<style id="v16-style">\n${css}\n</style>\n<script id="v16-layer">\n${js}\n</script>\n`;
if (!html.includes("</body>")) throw new Error("锚点缺失：</body>");
// 用函数替换器：tail 内含 v16$$ 标识符与 "$1" 等序列，字符串替换会把 $$ 折叠为 $、$1 当捕获组；
// 函数返回值按字面量处理，不做 $ 模式替换。
html = html.replace("</body>", () => tail + "</body>");

fs.writeFileSync(OUT, html, "utf8");
const lines = html.split("\n").length;
console.log(`已生成 ${path.basename(OUT)}：${lines} 行 / ${(Buffer.byteLength(html, "utf8") / 1024).toFixed(0)} KB（源 v15 ${fs.statSync(SRC).size} B + v16 style ${css.length} B + v16 layer ${js.length} B）`);