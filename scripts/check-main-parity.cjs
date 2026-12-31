#!/usr/bin/env node
"use strict";

// main 主干能力回归门禁（P0）。
//
// 背景：`next_version` 是 `main` 的严格后代（merge-base = main HEAD），不存在需要
// cherry-pick 的提交；真正的风险是重写把已发布行为悄悄改掉。本脚本读取
// `scripts/parity/capabilities.json`，逐条断言每条能力至少还有一个可在代码中指到的
// 锚点（文件 / 目录 / Tauri 命令 / Rust 文本 / 前端文本）。
//
// 用法：node scripts/check-main-parity.cjs
// 失败即非零退出，构建链会因此变红。
//
// 设计约束：
// - 零第三方依赖，只用 Node 标准库；
// - 锚点只增不改：能力 id 发布后不得改名，避免门禁自己漂移；
// - 只做"存在性"校验，不替代单测；它的价值是防止整块能力被删/被改名后无人发现。

const fs = require("fs");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const MANIFEST_PATH = path.join(__dirname, "parity", "capabilities.json");
const RUST_ROOTS = [path.join(ROOT, "crates"), path.join(ROOT, "src-tauri", "src")];
const TS_API_ROOT = path.join(ROOT, "src", "lib", "api");
const TS_SRC_ROOT = path.join(ROOT, "src");

const SKIP_DIRS = new Set(["node_modules", "target", "dist", "dist-demo", ".git"]);

function walk(dir, exts, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (SKIP_DIRS.has(entry.name)) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      walk(full, exts, out);
    } else if (exts.some((ext) => entry.name.endsWith(ext))) {
      out.push(full);
    }
  }
  return out;
}

function read(file) {
  try {
    return fs.readFileSync(file, "utf8");
  } catch {
    return "";
  }
}

const rustFiles = RUST_ROOTS.flatMap((root) => walk(root, [".rs"]));
const rustText = rustFiles.map(read).join("\n");
const tsApiText = walk(TS_API_ROOT, [".ts"]).map(read).join("\n");
const tsSrcText = walk(TS_SRC_ROOT, [".ts", ".tsx"]).map(read).join("\n");

// `#[tauri::command]` 后面可能跟 `(rename_all = "camelCase")`、其他属性或注释，
// 再跟 `pub async fn` / `pub fn` / `async fn` / `fn`。
const COMMAND_RE =
  /#\[tauri::command[^\]]*\]\s*(?:(?:#\[[^\]]*\]|\/\/[^\n]*)\s*)*(?:pub\s+)?(?:async\s+)?fn\s+([A-Za-z0-9_]+)/g;
const commandNames = new Set();
for (const match of rustText.matchAll(COMMAND_RE)) commandNames.add(match[1]);

const CALL_RE = /\b(?:call|invoke|httpCall)\s*(?:<[^>]*>)?\(\s*["'`]([A-Za-z0-9_]+)["'`]/g;
const callNames = new Set();
for (const match of tsApiText.matchAll(CALL_RE)) callNames.add(match[1]);

function checkOne(check) {
  switch (check.type) {
    case "file":
      return { ok: fs.existsSync(path.join(ROOT, check.path)), detail: check.path };
    case "dir": {
      const full = path.join(ROOT, check.path);
      let ok = false;
      try {
        ok = fs.statSync(full).isDirectory();
      } catch {
        ok = false;
      }
      return { ok, detail: `${check.path}/` };
    }
    case "command":
      return { ok: commandNames.has(check.name), detail: `#[tauri::command] ${check.name}` };
    case "call":
      return { ok: callNames.has(check.name), detail: `call("${check.name}")` };
    case "rust":
      return { ok: rustText.includes(check.text), detail: `Rust 文本 "${check.text}"` };
    case "ts":
      return { ok: tsApiText.includes(check.text), detail: `前端 API 文本 "${check.text}"` };
    case "src":
      return { ok: tsSrcText.includes(check.text), detail: `前端源码文本 "${check.text}"` };
    default:
      return { ok: false, detail: `未知检查类型 ${check.type}` };
  }
}

function main() {
  if (!fs.existsSync(MANIFEST_PATH)) {
    console.error(`[parity] 清单不存在：${path.relative(ROOT, MANIFEST_PATH)}`);
    process.exit(1);
  }

  let manifest;
  try {
    manifest = JSON.parse(fs.readFileSync(MANIFEST_PATH, "utf8"));
  } catch (error) {
    console.error(`[parity] 清单 JSON 解析失败：${error.message}`);
    process.exit(1);
  }

  const capabilities = Array.isArray(manifest.capabilities) ? manifest.capabilities : [];
  if (capabilities.length === 0) {
    console.error("[parity] 清单为空：至少需要一条能力锚点");
    process.exit(1);
  }

  const seen = new Set();
  const failures = [];

  for (const capability of capabilities) {
    const id = capability.id || "(missing-id)";
    if (seen.has(id)) {
      failures.push({ id, bad: [`能力 id 重复：${id}`] });
      continue;
    }
    seen.add(id);

    const checks = Array.isArray(capability.checks) ? capability.checks : [];
    if (checks.length === 0) {
      failures.push({ id, bad: ["没有配置任何锚点"] });
      continue;
    }

    const bad = [];
    for (const check of checks) {
      const result = checkOne(check);
      if (!result.ok) bad.push(result.detail);
    }
    if (bad.length > 0) failures.push({ id, label: capability.label, bad });
  }

  const passed = capabilities.length - failures.length;
  console.log(
    `[parity] 能力锚点：${capabilities.length} 条，通过 ${passed}，失败 ${failures.length}`,
  );

  if (failures.length > 0) {
    console.error("");
    for (const failure of failures) {
      console.error(`✗ ${failure.id}${failure.label ? ` · ${failure.label}` : ""}`);
      for (const detail of failure.bad) console.error(`  - 缺失锚点：${detail}`);
    }
    console.error("");
    console.error("[parity] 修复方式：恢复被删/被改名的锚点，或在确有行为变更时同步更新清单与文档。");
    process.exit(1);
  }
}

main();
