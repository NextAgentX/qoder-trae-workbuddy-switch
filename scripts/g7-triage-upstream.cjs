#!/usr/bin/env node
/**
 * G7.7 上游 Magpie 2,672 个 `.test.cjs` 全量分诊 + Golden 向量提取器（W8-B6）。
 *
 * 只读上游缓存（固定 SHA 1161d7fa...），不修改任何上游文件。
 *
 * 分类规则（基于对上游测试真实结构的抽样观察制定，见 HANDOFF-B6）：
 *   - C 强耦合内部实现/非黑盒：
 *       * 不依赖 playwright（node:test + 纯函数/纯数据断言）；
 *       * 用 node:vm / runInContext 在沙箱里求值上游打包 JS 源码；
 *       * readFileSync 读取 `../assets/*.js` 打包源码并切片内部函数；
 *       * require 指向 tests 目录之外的内部私有源码；
 *       * 耦合 playwright-core 内部 utilsBundle。
 *   - B 黑盒 HTTP/JSON/SSE/协议契约可回放：
 *       * 断言主要围绕 mock 的 `/api/...`、`/v1/...` 端点、SSE 流、
 *         fetch 响应、状态码与响应 JSON 字段；命中可枚举的协议信号。
 *   - A 纯 DOM / 页面可观察行为：
 *       * 其余 Playwright 页面行为断言（可见性 / 文本 / 点击 / 表单 / 弹窗 / 主题 / 过滤）。
 *
 * 用法：
 *   node scripts/g7-triage-upstream.cjs            # 生成产物
 *   node scripts/g7-triage-upstream.cjs --check   # 只读校验，exit 0/1
 *
 * 产物（crates/buddy-switch-core/testdata/g7/）：
 *   triage_manifest.json / triage_summary.json / golden_vectors.json
 */
"use strict";

const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");

const REPO_ROOT = path.resolve(__dirname, "..");
const UPSTREAM_SHA = "1161d7fa77716470b9113980abd2404f0cfa0b2b";
const UPSTREAM_ROOT = process.env.MAGPIE_CACHE
  ? process.env.MAGPIE_CACHE
  : path.join(REPO_ROOT, "target", "agent-coord", "upstream-cache", `magpie-${UPSTREAM_SHA}`);
const TESTS_DIR = path.join(UPSTREAM_ROOT, "internal", "gui", "tests");
const OUT_DIR = path.join(REPO_ROOT, "crates", "buddy-switch-core", "testdata", "g7");

const STATUS_CODES = new Set([200, 201, 204, 301, 302, 304, 400, 401, 403, 404, 405, 409, 410, 413, 422, 429, 500, 502, 503, 504]);

/* ------------------------------------------------------------------ */
/* 信号提取                                                            */
/* ------------------------------------------------------------------ */

function countMatches(text, regex) {
  const m = text.match(regex);
  return m ? m.length : 0;
}

function extractRequireSpecs(text) {
  const out = [];
  const re = /require\(\s*["']([^"']+)["']\)/g;
  let m;
  while ((m = re.exec(text)) !== null) out.push(m[1]);
  return out;
}

function classifyInternalCoupling(text, specs) {
  const reasons = [];
  if (!specs.includes("playwright") && !/playwright/.test(text)) {
    reasons.push("无 playwright 依赖：纯 node:test 函数/数据断言");
  }
  if (/node:vm|runInContext|vm\.runInNewContext/.test(text)) {
    reasons.push("使用 node:vm 在上下文沙箱中求值上游内部 JS 函数");
  }
  if (/readFileSync\([^)]*assets\/[^\s"']+\.js/.test(text)) {
    reasons.push("readFileSync 读取打包 assets/*.js 内部源码并切片求值");
  }
  if (/\/\.\.\/\.\.\/library\/|require\(["']\.\.\/\.\.\/[^"']+["']\)/.test(text)) {
    reasons.push("require 指向 tests 目录之外的内部私有源码");
  }
  if (/playwright-core\/lib\/utilsBundle/.test(text)) {
    reasons.push("耦合 playwright-core 内部 utilsBundle 模块");
  }
  if (/node:child_process/.test(text)) {
    reasons.push("调用 node:child_process 直接操作本地进程/二进制");
  }
  return reasons;
}

function extractHttpPaths(text) {
  const set = new Set();
  const re = /["'`](\/(?:api|v1|wails)[^\s"'`)]*)["'`]/g;
  let m;
  while ((m = re.exec(text)) !== null) set.add(m[1]);
  const boot = /["'`](\/(?:boot\.js|wails\/runtime\.js))["'`]/g;
  while ((m = boot.exec(text)) !== null) set.add(m[1]);
  return [...set].slice(0, 20);
}

function extractMethodHints(text) {
  const methods = new Set();
  const re = /method\s*:\s*["'](GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS)["']/g;
  let m;
  while ((m = re.exec(text)) !== null) methods.add(m[1]);
  for (const kw of ["POST", "PUT", "PATCH", "DELETE"]) {
    if (new RegExp(`\\b${kw}\\b`).test(text)) methods.add(kw);
  }
  return [...methods].sort();
}

function extractStatusAssertions(text) {
  const set = new Set();
  const re = /status(?:Code)?\s*:\s*(\d{3})\b/g;
  let m;
  while ((m = re.exec(text)) !== null) {
    const code = Number(m[1]);
    if (STATUS_CODES.has(code)) set.add(code);
  }
  const eq = /assert\.(?:equal|deepEqual|strictEqual)\([^\n,]+,\s*(\d{3})\b/g;
  while ((m = eq.exec(text)) !== null) {
    const code = Number(m[1]);
    if (STATUS_CODES.has(code)) set.add(code);
  }
  return [...set].sort((a, b) => a - b);
}

function extractSelectorHints(text) {
  const out = [];
  const seen = new Set();
  const push = (v) => {
    const clean = v.trim();
    if (clean && !seen.has(clean) && out.length < 10) {
      seen.add(clean);
      out.push(clean);
    }
  };
  const loc = /locator\(\s*["'`]([^"'`]+)["'`]/g;
  let m;
  while ((m = loc.exec(text)) !== null) push(m[1]);
  const role = /getByRole\(\s*["'`]([^"'`]+)["'`]/g;
  while ((m = role.exec(text)) !== null) push(`role=${m[1]}`);
  const txt = /getByText\(\s*["'`]([^"'`]+)["'`]/g;
  while ((m = txt.exec(text)) !== null) push(`text=${m[1]}`);
  const id = /["'`](#[a-zA-Z][\w-]*)["'`]/g;
  while ((m = id.exec(text)) !== null) push(m[1]);
  const data = /["'`](\[[^\]"']*(?:data-|aria-)[^\]"']*\])["'`]/g;
  while ((m = data.exec(text)) !== null) push(m[1]);
  return out;
}

function extractTestTitles(text) {
  const out = [];
  const seen = new Set();
  const re = /(?:test|it|describe)\(\s*["'`]([^"'`]{1,120})["'`]/g;
  let m;
  while ((m = re.exec(text)) !== null) {
    const title = m[1].trim();
    if (title && !seen.has(title)) {
      seen.add(title);
      out.push(title);
    }
    if (out.length >= 10) break;
  }
  return out;
}

/**
 * B / A 打分：分别统计协议信号与 DOM 可观察信号出现次数。
 * 协议信号占优 → B；否则 → A。
 */
function scoreBrowserTest(text) {
  // 注意：page.route / route.fulfill 只是回放夹具装配（setup），不计入协议断言权重；
  // 夹具对象里的 `status: 200` 也不是协议断言信号。B 类只认真实的协议层信号。
  const httpSignals =
    countMatches(text, /\/v1\//g) * 3 +
    countMatches(text, /text\/event-stream/g) * 2 +
    countMatches(text, /fetch\(/g) * 2 +
    countMatches(text, /node:http|http\.createServer/g) * 2;

  const domSignals =
    countMatches(text, /getByRole\(/g) * 2 +
    countMatches(text, /getByText\(/g) * 2 +
    countMatches(text, /\.locator\(/g) * 1 +
    countMatches(text, /isVisible\(|waitFor\(\s*\{/g) * 1 +
    countMatches(text, /innerText|textContent/g) * 1 +
    countMatches(text, /\.click\(/g) * 1 +
    countMatches(text, /\.fill\(|\.check\(|\.selectOption\(|\.press\(/g) * 1 +
    countMatches(text, /data-state|aria-|classList|getAttribute\(/g) * 1 +
    countMatches(text, /assert\.[^\n]*(innerText|textContent|visible|count|title|label|badge|caption)/gi) * 2;

  return { httpSignals, domSignals };
}

function classifyFile(relPath, text) {
  const specs = extractRequireSpecs(text);
  const cReasons = classifyInternalCoupling(text, specs);
  if (cReasons.length > 0) {
    return { category: "C", reasons: cReasons };
  }

  const { httpSignals, domSignals } = scoreBrowserTest(text);
  const bReasons = [];
  if (/\/v1\//.test(text)) bReasons.push("命中 /v1/ 上游协议端点字符串");
  if (/text\/event-stream/.test(text)) bReasons.push("构造/解析 SSE 流事件载荷（text/event-stream）");
  if (/fetch\(/.test(text)) bReasons.push("用 fetch 发起协议请求并断言响应");
  if (/node:http|http\.createServer/.test(text)) bReasons.push("在进程内起 node:http 服务并契约断言");
  const sseEvents = countMatches(text, /event: /g);
  if (sseEvents >= 2) bReasons.push(`构造 SSE 事件序列（${sseEvents} 个 event: 载荷）`);
  if (httpSignals > domSignals) bReasons.push(`协议信号加权分 ${httpSignals} ≥ DOM 信号加权分 ${domSignals}`);

  if (bReasons.length > 0) {
    return { category: "B", reasons: bReasons };
  }
  return {
    category: "A",
    reasons: [
      `DOM 可观察信号加权分 ${domSignals} ≥ 协议信号加权分 ${httpSignals}`,
      "断言页面元素可见性/文本/交互/弹窗/主题/过滤等可观察结果",
    ],
  };
}

/* ------------------------------------------------------------------ */
/* 扫描                                                                */
/* ------------------------------------------------------------------ */

function listUpstreamFiles() {
  const topLevel = fs.readdirSync(TESTS_DIR, { withFileTypes: true })
    .filter((d) => d.isFile() && d.name.endsWith(".test.cjs"))
    .map((d) => d.name);
  const recursive = [];
  const walk = (dir, prefix) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const rel = prefix ? `${prefix}/${entry.name}` : entry.name;
      if (entry.isDirectory()) walk(path.join(dir, entry.name), rel);
      else if (entry.name.endsWith(".test.cjs")) recursive.push(rel);
    }
  };
  walk(TESTS_DIR, "");
  return { topLevel: topLevel.sort(), recursive: recursive.sort() };
}

function buildManifest() {
  const { topLevel, recursive } = listUpstreamFiles();
  const files = [];
  const golden = [];

  for (const rel of recursive) {
    const abs = path.join(TESTS_DIR, rel);
    const buf = fs.readFileSync(abs);
    const text = buf.toString("utf8");
    const sha256 = crypto.createHash("sha256").update(buf).digest("hex");
    const { category, reasons } = classifyFile(rel, text);
    const entry = {
      relPath: rel,
      sha256,
      bytes: buf.length,
      category,
      reasons,
      httpPaths: extractHttpPaths(text),
      methodHints: extractMethodHints(text),
      statusAssertions: extractStatusAssertions(text),
      selectorHints: extractSelectorHints(text),
      testTitles: extractTestTitles(text),
    };
    files.push(entry);

    if (entry.httpPaths.length > 0 || entry.testTitles.length > 0) {
      golden.push({
        relPath: rel,
        sha256,
        category,
        httpPaths: entry.httpPaths,
        methodHints: entry.methodHints,
        statusAssertions: entry.statusAssertions,
        selectorHints: entry.selectorHints,
        testTitles: entry.testTitles,
      });
    }
  }

  files.sort((a, b) => (a.relPath < b.relPath ? -1 : a.relPath > b.relPath ? 1 : 0));

  const counts = { A: 0, B: 0, C: 0 };
  for (const f of files) counts[f.category] += 1;

  const manifest = {
    upstreamSha: UPSTREAM_SHA,
    upstreamRoot: path.relative(REPO_ROOT, UPSTREAM_ROOT),
    testsDir: path.relative(REPO_ROOT, TESTS_DIR),
    totalFiles: files.length,
    topLevelCount: topLevel.length,
    recursiveCount: recursive.length,
    counts,
    unclassified: 0,
    files,
  };

  const summary = {
    upstreamSha: UPSTREAM_SHA,
    totalFiles: files.length,
    topLevelCount: topLevel.length,
    recursiveCount: recursive.length,
    counts,
    unclassified: 0,
    goldenVectorCount: golden.length,
    notes: [
      "分类为基于源码信号的确定性启发式判定；B/A 混合用例按主要断言方式加权归类。",
      "C 类为强耦合上游内部打包 JS / 非浏览器运行时，等价回归需在本仓以新测试重写。",
    ],
  };

  const goldenDoc = {
    upstreamSha: UPSTREAM_SHA,
    count: golden.length,
    vectors: golden,
  };

  return { manifest, summary, goldenDoc };
}

function writeJson(file, doc) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify(doc, null, 2) + "\n", "utf8");
}

function verifyManifest(manifest) {
  const problems = [];
  const { recursive } = listUpstreamFiles();
  if (manifest.totalFiles !== recursive.length) {
    problems.push(`totalFiles=${manifest.totalFiles} 与磁盘实际 ${recursive.length} 不一致`);
  }
  if (manifest.files.length !== recursive.length) {
    problems.push(`files 数组长度 ${manifest.files.length} 与磁盘 ${recursive.length} 不一致`);
  }
  const onDisk = new Set(recursive);
  const seen = new Set();
  for (const f of manifest.files) {
    seen.add(f.relPath);
    const abs = path.join(TESTS_DIR, f.relPath);
    if (!fs.existsSync(abs)) {
      problems.push(`manifest 中的文件不存在：${f.relPath}`);
      continue;
    }
    const buf = fs.readFileSync(abs);
    const sha = crypto.createHash("sha256").update(buf).digest("hex");
    if (sha !== f.sha256) problems.push(`sha256 不一致：${f.relPath}`);
    if (buf.length !== f.bytes) problems.push(`字节数不一致：${f.relPath}`);
  }
  for (const rel of recursive) {
    if (!seen.has(rel)) problems.push(`磁盘存在但 manifest 缺失：${rel}`);
  }
  const counts = { A: 0, B: 0, C: 0 };
  for (const f of manifest.files) counts[f.category] += 1;
  if (counts.A !== manifest.counts.A || counts.B !== manifest.counts.B || counts.C !== manifest.counts.C) {
    problems.push(`计数不一致：manifest ${JSON.stringify(manifest.counts)} 实算 ${JSON.stringify(counts)}`);
  }
  if (manifest.unclassified !== 0) problems.push("unclassified 必须为 0");
  return problems;
}

function main() {
  const check = process.argv.includes("--check");
  fs.mkdirSync(OUT_DIR, { recursive: true });
  const manifestPath = path.join(OUT_DIR, "triage_manifest.json");
  const summaryPath = path.join(OUT_DIR, "triage_summary.json");
  const goldenPath = path.join(OUT_DIR, "golden_vectors.json");

  if (check) {
    if (!fs.existsSync(manifestPath)) {
      console.error(`[G7.7] manifest 不存在：${manifestPath}`);
      process.exit(1);
    }
    const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
    const problems = verifyManifest(manifest);
    if (problems.length > 0) {
      console.error(`[G7.7] 校验失败，${problems.length} 处差异：`);
      for (const p of problems.slice(0, 20)) console.error(`  - ${p}`);
      process.exit(1);
    }
    console.log(`OK triage manifest verified (${manifest.totalFiles} files) A=${manifest.counts.A} B=${manifest.counts.B} C=${manifest.counts.C}`);
    process.exit(0);
  }

  const { manifest, summary, goldenDoc } = buildManifest();
  writeJson(manifestPath, manifest);
  writeJson(summaryPath, summary);
  writeJson(goldenPath, goldenDoc);

  console.log(`[G7.7] 扫描完成：${manifest.totalFiles} 个 .test.cjs（顶层 ${manifest.topLevelCount}，递归 ${manifest.recursiveCount}）`);
  console.log(`[G7.7] 分类：A=${manifest.counts.A} B=${manifest.counts.B} C=${manifest.counts.C} unclassified=${manifest.unclassified}`);
  console.log(`[G7.7] Golden 向量：${goldenDoc.count} 条`);
  console.log(`[G7.7] 产物：${path.relative(REPO_ROOT, manifestPath)}`);

  const problems = verifyManifest(manifest);
  if (problems.length > 0) {
    console.error("[G7.7] 写入后自检失败：");
    for (const p of problems) console.error(`  - ${p}`);
    process.exit(1);
  }
}

main();
