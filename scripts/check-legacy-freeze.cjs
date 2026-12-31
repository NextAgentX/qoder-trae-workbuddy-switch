#!/usr/bin/env node
"use strict";

// 旧壳冻结门禁（P0）。
//
// 规则（见 docs/specs/FUSION-PLAN-2026-12.md §6 P0）：
// 1. `src/pages/**` 只允许删除，不允许新增 —— 新增功能一律进 `src/v4`；
// 2. `src/pages` 之外的 `@/pages/` 引用只允许基线里登记的 4 个文件；
// 3. 删除页面不会让本门禁变红（基线缺失不算失败），便于 P1 分批删除。
//
// 用法：node scripts/check-legacy-freeze.cjs

const fs = require("fs");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const PAGES_DIR = path.join(ROOT, "src", "pages");
const SRC_DIR = path.join(ROOT, "src");
const BASELINE_PATH = path.join(__dirname, "parity", "legacy-pages.json");

const SKIP_DIRS = new Set(["node_modules", "target", "dist", "dist-demo", ".git"]);

function walk(dir, exts) {
  const out = [];
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (SKIP_DIRS.has(entry.name)) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      out.push(...walk(full, exts));
    } else if (!exts || exts.some((ext) => entry.name.endsWith(ext))) {
      out.push(full);
    }
  }
  return out;
}

function rel(file) {
  return path.relative(ROOT, file).split(path.sep).join("/");
}

function main() {
  if (!fs.existsSync(BASELINE_PATH)) {
    console.error(`[freeze] 基线不存在：${rel(BASELINE_PATH)}`);
    process.exit(1);
  }

  const baseline = JSON.parse(fs.readFileSync(BASELINE_PATH, "utf8"));
  const known = new Set(baseline.files || []);
  const allowedImporters = new Set(baseline.allowedExternalImporters || []);

  const current = walk(PAGES_DIR, null).map(rel);
  const added = current.filter((file) => !known.has(file)).sort();

  const importers = [];
  for (const file of walk(SRC_DIR, [".ts", ".tsx"])) {
    const relative = rel(file);
    if (relative.startsWith("src/pages/")) continue;
    const text = fs.readFileSync(file, "utf8");
    if (text.includes("@/pages/")) importers.push(relative);
  }
  const unauthorized = importers.filter((file) => !allowedImporters.has(file)).sort();

  console.log(
    `[freeze] src/pages：基线 ${known.size}，当前 ${current.length}，新增 ${added.length}；` +
      `外部引用 ${importers.length}（允许 ${allowedImporters.size}）`,
  );

  if (added.length === 0 && unauthorized.length === 0) return;

  if (added.length > 0) {
    console.error("");
    console.error("✗ src/pages 新增了文件（旧壳已冻结，新增功能请进 src/v4）：");
    for (const file of added) console.error(`  + ${file}`);
  }
  if (unauthorized.length > 0) {
    console.error("");
    console.error("✗ 出现未登记的 @/pages 外部引用（会阻止旧壳下线）：");
    for (const file of unauthorized) console.error(`  + ${file}`);
  }
  console.error("");
  console.error("修复方式：把新增页面放到 src/v4；若确需扩豁免，同步更新 scripts/parity/legacy-pages.json 与本方案。");
  process.exit(1);
}

main();
