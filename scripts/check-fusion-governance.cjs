#!/usr/bin/env node
/**
 * G0.3 融合词汇与治理门禁（2026-12-30 新增，挂入 npm run check:scope 与 npm run check:governance）。
 *
 * 依据 docs/specs/VOCABULARY.md §8.3 与 D64–D81 拍板口径：
 *  1. VOCABULARY.md §8.1 / §8.2 规定词目完整且表格列数齐全（含 Magpie 兼容词目）；
 *  2. 新增融合模块禁止把 AI 客户端命名为 AppType（防混淆平台层级），禁止遗留 todo!/unimplemented!；
 *  3. 前端融合面板必须走五层 API wrapper（禁直接 import @tauri-apps invoke），禁原生 details / window.confirm；
 *  4. DECISIONS.md 标题范围 D1–D81 且 D64–D81 唯一齐全。
 */
const fs = require("fs");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const failures = [];
let assertions = 0;

function assertTrue(cond, msg) {
  assertions++;
  if (!cond) failures.push(msg);
}

function readUtf8(rel) {
  return fs.readFileSync(path.join(ROOT, rel), "utf8");
}

function walkFiles(dirAbs, exts, out) {
  if (!fs.existsSync(dirAbs)) return;
  for (const ent of fs.readdirSync(dirAbs, { withFileTypes: true })) {
    const p = path.join(dirAbs, ent.name);
    if (ent.isDirectory()) walkFiles(p, exts, out);
    else if (exts.some((e) => ent.name.endsWith(e))) out.push(p);
  }
}

// 1. VOCABULARY.md checks
const vocab = readUtf8("docs/specs/VOCABULARY.md");
const sec81Idx = vocab.indexOf("### 8.1");
const sec82Idx = vocab.indexOf("### 8.2");
const sec83Idx = vocab.indexOf("### 8.3");
assertTrue(sec81Idx !== -1 && sec82Idx > sec81Idx && sec83Idx > sec82Idx, "VOCABULARY.md 缺少 §8.1/§8.2/§8.3 小节顺序结构");
const sec81 = vocab.slice(sec81Idx, sec82Idx);
const sec82 = vocab.slice(sec82Idx, sec83Idx);

const required81 = [
  "**AI 客户端**", "**AI 客户端规格**", "**路由组**", "**座位（候选座位）**", "**首内容**",
  "**特性插件（内置特性插件）**", "**外部插件**", "**中间件**", "**所有权轨道**", "**授权范围**",
  "**个人覆写层**", "**记忆笔记**",
];
for (const term of required81) {
  const row = sec81.split("\n").find((l) => l.includes(term));
  assertTrue(!!row, `VOCABULARY §8.1 缺少词目：${term}`);
  if (row) assertTrue(row.split("|").length - 2 >= 4, `词目 ${term} 表格列数不足 4 列`);
}
const required82 = [
  "Magpie", "held Key", "Tree 差分", "Carry（会话交接）", "Skill Router", "一次性审批消费",
  "模式栈", "DotEnv 解析方言", "路由事件游标", "请求内故障转移", "13 非 Smart 策略", "兼容深链 scheme",
];
for (const term of required82) {
  const row = sec82.split("\n").find((l) => l.startsWith("|") && l.includes(term));
  assertTrue(!!row, `VOCABULARY §8.2 缺少词目：${term}`);
  if (row) assertTrue(row.split("|").length - 2 >= 4, `词目 ${term} 表格列数不足 4 列`);
}
assertTrue(/^\|\s*\*\*Magpie[^|]*\|/m.test(sec82), "VOCABULARY §8.2 必须包含独立的 Magpie 词目首列");

// 2. New fusion module lexical checks
const rustDirs = [
  "crates/buddy-switch-core/src/modules/fusion_w8_exec_core",
  "crates/buddy-switch-core/src/modules/fusion_w8_gap_b",
  "crates/buddy-switch-gateway/src/fusion_w8_online_bridge",
];
for (const relDir of rustDirs) {
  const files = [];
  walkFiles(path.join(ROOT, relDir), [".rs"], files);
  for (const f of files) {
    const rel = path.relative(ROOT, f).replace(/\\/g, "/");
    const lines = readUtf8(rel).split("\n");
    lines.forEach((line, idx) => {
      const code = line.replace(/\/\/.*$/, "");
      assertTrue(!/\b(todo|unimplemented)!\s*\(/.test(code), `${rel}:${idx + 1} 禁止遗留 todo!/unimplemented!`);
      assertTrue(!/\bpub\s+(enum|struct)\s+AppType\b/.test(code), `${rel}:${idx + 1} 禁止把 AI 客户端枚举/结构命名为 AppType（见 VOCABULARY §8.1 AI 客户端）`);
    });
  }
}

const tsFusionDir = path.join(ROOT, "src/v4/features/fusion");
const tsFiles = [];
walkFiles(tsFusionDir, [".ts", ".tsx"], tsFiles);
for (const f of tsFiles) {
  const rel = path.relative(ROOT, f).replace(/\\/g, "/");
  const text = readUtf8(rel);
  assertTrue(!/<details\b/i.test(text), `${rel} 禁止原生 <details> 冒充交互组件（AGENTS.md UI 政策）`);
  assertTrue(!/window\.confirm\s*\(/.test(text), `${rel} 禁止 window.confirm(（应用 AlertDialog 受控确认）`);
  assertTrue(!/@tauri-apps\/api/.test(text) && !/\binvoke\s*\(/.test(text), `${rel} 必须走 src/lib/api 五层 wrapper，禁止直接调用 invoke`);
}

// 3. DECISIONS.md D64-D81 integrity
const dec = readUtf8("docs/specs/DECISIONS.md");
assertTrue(dec.includes("# 决策清单（D1–D81）"), "DECISIONS.md 标题范围必须为 D1–D81");
for (let n = 64; n <= 81; n++) {
  const re = new RegExp(`^### D${n}\\s`, "gm");
  const matches = dec.match(re) || [];
  assertTrue(matches.length === 1, `DECISIONS.md 中 ### D${n} 条目应恰好出现 1 次，实际 ${matches.length} 次`);
}

console.log(`\n双上游融合词汇与治理门禁（G0.3 / D64–D81）`);
console.log(`  词表词目：§8.1 12 词 + §8.2 12 词（含 Magpie 词目）；融合模块扫描：Rust 目录 ${rustDirs.length} 个 + 前端 fusion 目录`);
console.log(`  断言数：${assertions}；失败数：${failures.length}\n`);
if (failures.length) {
  for (const f of failures) console.error("  FAIL: " + f);
  process.exit(1);
}
console.log("check-fusion-governance OK (exit 0)");
