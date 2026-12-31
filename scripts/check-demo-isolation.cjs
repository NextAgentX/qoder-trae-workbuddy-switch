#!/usr/bin/env node
// P2 门禁：生产构建产物不得包含 demo 夹具。
//
// 背景：`client.ts` / `codebuddy.ts` / `upstream-accounts.ts` 曾经静态 import demo 模块，
// 使 `src/lib/demo/**`（37 文件）进入生产包。现在由 `vite.config.ts` 在非 demo 构建里把
// `@/lib/screenshot-demo` 与 `@/lib/demo/accounts-auth` alias 到同形替身。
//
// 本脚本扫 `dist/assets/*.js` 的哨兵字符串（只存在于 demo 模块的字面量）：
// - `sk-ext-demo`：screenshot-demo.ts 的外部网关演示 key；
// 一旦命中 ⇒ alias 失效，或有人又新增了直达 demo 模块的静态 import。
const fs = require("node:fs");
const path = require("node:path");

const SENTINELS = ["sk-ext-demo"];
const assetsDir = path.resolve(__dirname, "..", "dist", "assets");

if (!fs.existsSync(assetsDir)) {
  console.error(`[demo-isolation] 找不到 ${assetsDir}，请先运行 vite build`);
  process.exit(1);
}

const files = fs
  .readdirSync(assetsDir)
  .filter((name) => name.endsWith(".js") || name.endsWith(".mjs"));
const hits = [];
for (const name of files) {
  const text = fs.readFileSync(path.join(assetsDir, name), "utf8");
  for (const sentinel of SENTINELS) {
    if (text.includes(sentinel)) hits.push(`${name}: ${sentinel}`);
  }
}
if (hits.length > 0) {
  console.error("[demo-isolation] 生产包包含 demo 夹具，构建期 alias 失效：");
  for (const hit of hits) console.error(`  - ${hit}`);
  console.error(
    "[demo-isolation] 检查新增 import 是否绕过了 `@/lib/screenshot-demo` / `@/lib/demo/accounts-auth` 替身。",
  );
  process.exit(1);
}

console.log(
  `[demo-isolation] dist/assets ${files.length} 个 JS 无 demo 夹具哨兵（${SENTINELS.join(", ")}）`,
);
