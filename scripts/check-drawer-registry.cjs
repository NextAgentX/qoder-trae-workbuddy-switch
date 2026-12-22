#!/usr/bin/env node
/*
 * A1-16 抽屉登记校验（零依赖、只读）
 * 用法：node scripts/check-drawer-registry.cjs   （npm run check:drawers，已并入 check:primary 链）
 *
 * 背景 / 口径（src/v4 有两套抽屉，勿混）：
 *  1) 全局 store 抽屉：store.set({ drawer: { type: "<id>", payload? } })，
 *     由 src/v4/V4Drawers.tsx 的 `switch (drawer.type)` 集中渲染（V4App.tsx 挂载一次）。
 *     该 switch 的 `case "..."` 就是当前唯一的「全局抽屉事实注册表」（仓库尚无独立
 *     drawer-registry.ts；route-registry.tsx 不含 drawer 表）。default 分支 `return null`，
 *     因此一个未登记的全局 type 会静默渲染空抽屉——本脚本强校验它。
 *  2) 页面本地抽屉：页面内 `const [drawer,setDrawer]=useState(...)` + `setDrawer({ type })`，
 *     由同文件 `<XxxDrawer/>` 组件渲染（如 AccountsPage 的 import/export/recycle/delete）。
 *     自包含、不进 V4Drawers switch，故不参与全局登记强校验，仅清点（INFO）。
 *
 * 强校验（ERROR → exit 1）：
 *   1) 所有静态可解析的「全局 drawer.type 字符串字面量」必须在 V4Drawers.tsx 的 switch case 中登记；
 *   2) 每个注册 case 必须存在静态全局打开点（orphan 注册项 → ERROR）。命令面板 / 按钮 / 命令式
 *      store.set 入口只要写成 `drawer: { type: "x" }` 字面量，本脚本提取器同样覆盖
 *      （V4CommandPalette.tsx 的 run 回调即此形态），无需豁免；仅变量 / 成员表达式的真动态
 *      type 无法静态解析，保留 INFO 计数。
 * 仅清点（INFO，不阻断）：页面本地 setDrawer 类型、data-act="open-*" 动作、真动态 type 打开点。
 *
 * 局限：不做跨文件数据流 / 常量传播；动态 type（如 type: SOME_CONST）只计数不判定。
 * 只读保证：仅递归遍历读取 src/v4 目录下的 .tsx/.ts 文件（排除 __tests__、node_modules、.d.ts），
 *     不写任何文件、不跑 git。
 */
"use strict";

const fs = require("fs");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const V4_DIR = path.join(ROOT, "src", "v4");
/** 全局抽屉事实注册表宿主（switch(drawer.type) 所在文件）。 */
const REGISTRY_HOSTS = [path.join(V4_DIR, "V4Drawers.tsx")];

function walkSource(dir, out = []) {
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, ent.name);
    if (ent.isDirectory()) {
      if (ent.name === "__tests__" || ent.name === "node_modules") continue;
      walkSource(p, out);
    } else if (ent.name.endsWith(".tsx") || (ent.name.endsWith(".ts") && !ent.name.endsWith(".d.ts"))) {
      out.push(p);
    }
  }
  return out;
}

const read = (p) => fs.readFileSync(p, "utf8");
const rel = (p) => path.relative(ROOT, p).replace(/\\/g, "/");

/** 从 V4Drawers.tsx 的 `switch (drawer.type) { ... }` 块提取全部 `case "x":`。 */
function extractRegisteredTypes(hostSrc) {
  const types = new Set();
  const m = hostSrc.match(/switch\s*\(\s*drawer\.type\s*\)\s*\{/);
  if (!m) return { types, foundSwitch: false };
  const braceOpen = m.index + m[0].length - 1; // 指向 switch 块的 '{'
  let depth = 0;
  let end = -1;
  for (let i = braceOpen; i < hostSrc.length; i++) {
    const c = hostSrc[i];
    if (c === "{") depth++;
    else if (c === "}") {
      depth--;
      if (depth === 0) {
        end = i;
        break;
      }
    }
  }
  const body = end >= 0 ? hostSrc.slice(m.index, end + 1) : hostSrc.slice(m.index);
  const re = /\bcase\s+["'`]([a-z0-9][a-z0-9-]*)["'`]\s*:/g;
  let mm;
  while ((mm = re.exec(body))) types.add(mm[1]);
  return { types, foundSwitch: true };
}

/** 提取全局 drawer 打开点：`drawer: { ... type: "x" ... }`（对象括号配对，兼容嵌套 payload）。 */
function extractGlobalOpens(src) {
  const staticTypes = new Set();
  const dynamic = [];
  const re = /\bdrawer\s*:\s*\{/g;
  let m;
  while ((m = re.exec(src))) {
    const start = m.index + m[0].length;
    let depth = 1;
    let j = start;
    for (; j < src.length && depth > 0; j++) {
      if (src[j] === "{") depth++;
      else if (src[j] === "}") depth--;
    }
    const obj = src.slice(m.index, j);
    const tm = obj.match(/\btype\s*:\s*["'`]([a-z0-9][a-z0-9-]*)["'`]/);
    if (tm) {
      staticTypes.add(tm[1]);
    } else {
      const dyn = obj.match(/\btype\s*:\s*([A-Za-z_$][\w$.]*)/);
      if (dyn) dynamic.push(dyn[1]);
    }
  }
  return { staticTypes, dynamic };
}

/** 页面本地抽屉：`setDrawer({ type: "x" })`（不进全局 switch，仅清点）。 */
function extractLocalOpens(src) {
  const types = new Set();
  const re = /\bsetDrawer\s*\(\s*\{[^}]*?\btype\s*:\s*["'`]([a-z0-9][a-z0-9-]*)["'`]/g;
  let m;
  while ((m = re.exec(src))) types.add(m[1]);
  return types;
}

/** data-act="open-..." 静态动作（含 JSX 模板前缀 `open-x|${id}`；仅清点，非判定依据）。 */
function extractOpenDataActs(src) {
  const acts = new Set();
  const re = /data-act\s*=\s*\{?\s*["'`]\s*(open-[a-z0-9-]+)/g;
  let m;
  while ((m = re.exec(src))) acts.add(m[1]);
  return acts;
}

function main() {
  const files = walkSource(V4_DIR);

  const registered = new Set();
  let foundSwitch = false;
  for (const host of REGISTRY_HOSTS) {
    if (!fs.existsSync(host)) {
      console.error(`ERROR · 抽屉注册表宿主缺失：${rel(host)}`);
      process.exit(1);
    }
    const r = extractRegisteredTypes(read(host));
    foundSwitch = foundSwitch || r.foundSwitch;
    for (const t of r.types) registered.add(t);
  }
  if (!foundSwitch) {
    console.error("ERROR · 未在 V4Drawers.tsx 找到 switch(drawer.type) 全局抽屉注册表");
    process.exit(1);
  }

  const globalOpens = new Set();
  const localOpens = new Set();
  const openActs = new Set();
  const dynamic = [];

  for (const f of files) {
    const src = read(f);
    const g = extractGlobalOpens(src);
    const l = extractLocalOpens(src);
    const a = extractOpenDataActs(src);
    for (const t of g.staticTypes) globalOpens.add(t);
    for (const t of l) localOpens.add(t);
    for (const t of a) openActs.add(t);
    for (const expr of g.dynamic) dynamic.push({ file: rel(f), expr });
  }

  const missing = [...globalOpens].filter((t) => !registered.has(t)).sort();
  const orphanCases = [...registered].filter((t) => !globalOpens.has(t)).sort();

  console.log(`抽屉登记校验 · 全局注册表：${REGISTRY_HOSTS.map(rel).join(", ")}`);
  console.log(
    `  注册 case=${registered.size}；静态全局打开 type=${globalOpens.size}；` +
      `本地 setDrawer type=${localOpens.size}；data-act open-*=${openActs.size}；动态 type 打开点=${dynamic.length}；` +
      `orphan 注册无打开=${orphanCases.length}`
  );

  if (missing.length > 0) {
    console.error(`ERROR · ${missing.length} 个全局 drawer.type 未在 V4Drawers switch 登记（default 会静默 return null）：`);
    for (const t of missing) console.error(`  - ${t}`);
    process.exit(1);
  }
  console.log("PASS · 所有静态全局 drawer.type 均已在 V4Drawers switch 登记。");

  if (localOpens.size > 0) {
    console.log(`INFO · 页面本地抽屉（自包含，不进全局 switch，仅清点）：${[...localOpens].sort().join(", ")}`);
  }
  if (dynamic.length > 0) {
    console.log(`INFO · ${dynamic.length} 个动态 type 打开点未静态解析（不阻断；建议 B3b 用显式 drawer-registry.ts 收口）：`);
    for (const d of dynamic) console.log(`  ~ ${d.file}: ${d.expr}`);
  }
  if (orphanCases.length > 0) {
    console.error(
      `ERROR · ${orphanCases.length} 个注册 case 无静态全局打开点（orphan；命令面板 / 按钮须写成 drawer:{type} 字面量，或删除死 case）：${orphanCases.join(", ")}`
    );
    process.exit(1);
  }
  console.log("PASS · 所有注册 case 均有静态全局打开点（0 orphan）。");
}

main();
