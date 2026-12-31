#!/usr/bin/env node
// P5 · 死代码门禁（模块级孤儿，增量冻结）。
//
// 为什么自研而不是直接引 knip：本仓只需要先守住「**没有任何 import 的源文件**」这一类
// 确定性问题（37 个 demo 文件、旧壳页面都属于这种体量）；knip 的导出级 / 依赖级分析会
// 引入大量依赖与误报，留到后续评估。范围按方案限定：**只报告** `src/v4` 与
// `src/components/ui` 之外的文件（它们仍参与「被谁引用」的计算）。
//
// 判定：解析 `from "…"` / `import("…")` / `vi.mock("…")` / `require("…")`，
// 把相对路径与 `@/` 别名解析成真实文件；一个非测试源文件若从未被任何文件引用 ⇒ 孤儿。
//
// 基线（BASELINE）是**存量冻结**：新增孤儿会让本脚本 exit 1；接线或删除后记得从基线移除。
const fs = require("node:fs");
const path = require("node:path");

const ROOT = path.resolve(__dirname, "..");
const SRC = path.join(ROOT, "src");
const EXTS = [".ts", ".tsx", ".js", ".jsx"];

/** 已存在的孤儿（快去清；新增一律判红）。 */
const BASELINE = new Map([
  [
    "src/lib/ext-sessions.ts",
    "程序位 → 插件会话仓映射；当前无 import（仅注释提及），待接线或删除",
  ],
  [
    "src/lib/stacked-bar-visuals.ts",
    "旧堆叠柱视觉高度分配；当前无 import，待接线或删除",
  ],
  [
    "src/lib/usage-gateway.ts",
    "用量页「计入网关」语义表；当前无 import，待接线或删除",
  ],
]);

/** 构建期 alias 目标（不是 import 关系，但会进生产包）。 */
const ALIAS_TARGETS = new Set([
  "src/lib/screenshot-demo.prod.ts",
  "src/lib/demo/accounts-auth.prod.ts",
]);

/** 入口文件（不被 import 也合法）。 */
const ENTRIES = new Set(["src/main.tsx", "src/main.ts"]);

function walk(dir, out) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name === "node_modules") continue;
      walk(full, out);
    } else if (EXTS.includes(path.extname(entry.name))) {
      out.push(full);
    }
  }
}

function resolveSpecifier(spec, fromFile) {
  let base;
  if (spec.startsWith("@/")) {
    base = path.join(SRC, spec.slice(2));
  } else if (spec.startsWith("./") || spec.startsWith("../")) {
    base = path.resolve(path.dirname(fromFile), spec);
  } else {
    return null;
  }
  const candidates = [];
  for (const ext of EXTS) candidates.push(base + ext);
  for (const ext of EXTS) candidates.push(path.join(base, "index" + ext));
  candidates.push(base);
  for (const candidate of candidates) {
    if (fs.existsSync(candidate) && fs.statSync(candidate).isFile()) {
      return path.resolve(candidate);
    }
  }
  return null;
}

const files = [];
walk(SRC, files);

const IMPORT_RE =
  /(?:from\s*["']([^"']+)["']|import\s*\(\s*["']([^"']+)["']\s*\)|vi\.mock\s*\(\s*["']([^"']+)["']|require\s*\(\s*["']([^"']+)["']\s*\))/g;
const referenced = new Set();
for (const file of files) {
  const text = fs.readFileSync(file, "utf8");
  for (const match of text.matchAll(IMPORT_RE)) {
    const spec = match[1] || match[2] || match[3] || match[4];
    const target = resolveSpecifier(spec, file);
    if (target) referenced.add(target);
  }
}

const isTest = (file) =>
  /\.(test|spec)\.[tj]sx?$/.test(file) ||
  file.includes(`${path.sep}__tests__${path.sep}`);
const inScope = (file) =>
  !file.startsWith(path.join(SRC, "v4") + path.sep) &&
  !file.startsWith(path.join(SRC, "components", "ui") + path.sep);

const orphans = [];
for (const file of files) {
  if (isTest(file) || !inScope(file)) continue;
  if (file.endsWith(".d.ts")) continue;
  const relative = path.relative(ROOT, file).split(path.sep).join("/");
  if (ENTRIES.has(relative) || ALIAS_TARGETS.has(relative)) continue;
  if (!referenced.has(path.resolve(file))) orphans.push(relative);
}

const unexpected = orphans.filter((file) => !BASELINE.has(file));
const stale = [...BASELINE.keys()].filter((file) => !orphans.includes(file));

console.log(
  `[dead-code] 扫描 ${files.length} 个源文件（范围：src/v4、src/components/ui 之外）；` +
    `孤儿 ${orphans.length}（基线 ${BASELINE.size}，新增 ${unexpected.length}）`,
);
for (const file of unexpected) {
  console.error(`  ✗ 新增孤儿：${file}`);
}
for (const file of stale) {
  console.log(`  · 基线已失效（已接线或删除，可从 BASELINE 移除）：${file}`);
}
if (unexpected.length > 0) {
  console.error(
    "[dead-code] 新增孤儿必须接线使用、删除，或（确属过渡）登记到 BASELINE 并写明原因。",
  );
  process.exit(1);
}
