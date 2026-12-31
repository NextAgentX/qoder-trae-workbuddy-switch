#!/usr/bin/env node
// P6 门禁：首屏 chunk 不得包含图表库（recharts）。
//
// 背景：v4 页面已按路由 lazy（V4App 只留壳层），recharts 只应出现在页面 / 图表 chunk；
// 一旦有人把 `components/ui/chart.tsx` 或图表组件静态 import 进壳层，recharts 会重新
// 进入首屏（palette 实测约 379 KB）。本脚本扫 `dist/assets/index-*.js` 与
// `dist/assets/V4App-*.js`，出现 recharts 标记即判红；同时打印首屏 JS 体积便于观察。
const fs = require("node:fs");
const path = require("node:path");

const assetsDir = path.resolve(__dirname, "..", "dist", "assets");
const MARKERS = ["recharts", "CartesianGrid"];
const FIRST_LOAD = [/^index-.*\.js$/, /^V4App-.*\.js$/];

if (!fs.existsSync(assetsDir)) {
  console.error(`[first-load] 找不到 ${assetsDir}，请先运行 vite build`);
  process.exit(1);
}

const files = fs.readdirSync(assetsDir).filter((name) => name.endsWith(".js"));
const firstLoad = files.filter((name) => FIRST_LOAD.some((re) => re.test(name)));
if (firstLoad.length === 0) {
  console.error("[first-load] 未找到 index-*.js / V4App-*.js，构建产物命名可能已变化");
  process.exit(1);
}

let totalKb = 0;
const hits = [];
for (const name of firstLoad) {
  const full = path.join(assetsDir, name);
  const text = fs.readFileSync(full, "utf8");
  totalKb += fs.statSync(full).size / 1024;
  for (const marker of MARKERS) {
    if (text.includes(marker)) hits.push(`${name}: ${marker}`);
  }
}

if (hits.length > 0) {
  console.error("[first-load] 首屏 chunk 包含图表库（recharts），检查是否有静态 import 绕过了页面懒加载：");
  for (const hit of hits) console.error(`  - ${hit}`);
  process.exit(1);
}

console.log(
  `[first-load] ${firstLoad.length} 个首屏 JS 共 ${totalKb.toFixed(1)} KB，无 recharts 标记（${MARKERS.join(
    ", ",
  )}）`,
);
