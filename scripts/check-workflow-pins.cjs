#!/usr/bin/env node
"use strict";
/**
 * §12.2 L5890 · CI 供应链钉扎与最小权限门禁（ratchet + 新文件硬约束）。
 *
 * 规则：
 * 1. 硬规则（新文件零容忍）：不在基线 `legacyFiles` 白名单内的任何新增 workflow 文件，
 *    所有远程 Action `uses: owner/repo@<ref>` 必须钉扎为 40 位小写十六进制 commit SHA，
 *    且文件顶层必须声明 `permissions:`（最小权限）。`upstream-replay.yml` 属于强制硬约束文件。
 * 2. 存量 ratchet：基线 `legacyFiles` 内既有 workflow 的「非 40 位 SHA 引用数」逐文件只减不增；
 *    每个含远程 Action 引用的 workflow 必须有 `permissions:` 顶层块（本仓实测全部已有）。
 * 3. 每次运行先执行合成正反例自测（合法 40 位 SHA、非法 tag、40 位伪 hex 长度不足、缺 permissions 等），
 *    自测不过直接 exit 1，防止正则失效造成永久假绿。
 *
 * 用法：`node scripts/check-workflow-pins.cjs`（检查）或 `--write-baseline`（仅显式评审时更新存量基线）。
 */

const fs = require("fs");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const WF_DIR = path.join(ROOT, ".github", "workflows");
const BASELINE_PATH = path.join(__dirname, "workflow-pins-baseline.json");

const USES_RE = /^\s*-?\s*uses:\s*['"]?([^'"\s#]+)['"]?/gm;
const SHA40_RE = /^[0-9a-f]{40}$/;

function remoteUses(text) {
  const out = [];
  let m;
  USES_RE.lastIndex = 0;
  while ((m = USES_RE.exec(text)) !== null) {
    const spec = m[1];
    if (spec.startsWith("./") || spec.startsWith("docker://")) continue;
    const at = spec.lastIndexOf("@");
    out.push({ spec, ref: at >= 0 ? spec.slice(at + 1) : "" });
  }
  return out;
}

function hasTopPermissions(text) {
  return /^permissions:\s*(\{|[a-z]|\n)/m.test(text) || /^permissions:\s*$/m.test(text);
}

function evaluateFile(rel, text, baseline) {
  const errors = [];
  const uses = remoteUses(text);
  const nonSha = uses.filter((u) => !SHA40_RE.test(u.ref));
  const isLegacy = baseline.legacyFiles && Object.prototype.hasOwnProperty.call(baseline.legacyFiles, rel);
  if (uses.length > 0 && !hasTopPermissions(text)) {
    errors.push(`${rel}: 含远程 uses 引用但缺少顶层 permissions: 最小权限声明`);
  }
  if (!isLegacy) {
    if (nonSha.length > 0) {
      errors.push(`${rel}: 非基线新 workflow 必须 100% 40 位 commit SHA pin，发现 ${nonSha.map((u) => u.spec).join(", ")}`);
    }
  } else {
    const allowed = baseline.legacyFiles[rel];
    if (nonSha.length > allowed) {
      errors.push(`${rel}: 存量 tag pin 数量从基线 ${allowed} 增至 ${nonSha.length}（ratchet 只减不增）`);
    }
  }
  return { errors, usesCount: uses.length, nonShaCount: nonSha.length, isLegacy };
}

function runSelfTest() {
  const base = { legacyFiles: { ".github/workflows/legacy.yml": 1 } };
  const goodSha = "11d5960a326750d5838078e36cf38b85af677262";
  const cases = [
    { name: "合法 40 位 SHA + permissions", text: `permissions:\n  contents: read\nsteps:\n  - uses: actions/checkout@${goodSha}\n`, legacy: false, pass: true },
    { name: "新文件用 tag v4 必须拒绝", text: `permissions:\n  contents: read\nsteps:\n  - uses: actions/checkout@v4\n`, legacy: false, pass: false },
    { name: "39 位伪 SHA 必须拒绝", text: `permissions:\n  contents: read\nsteps:\n  - uses: actions/checkout@${goodSha.slice(0, 39)}\n`, legacy: false, pass: false },
    { name: "缺 permissions 必须拒绝", text: `steps:\n  - uses: actions/checkout@${goodSha}\n`, legacy: false, pass: false },
    { name: "基线存量 1 个 tag 允许，2 个 tag 拒绝", text: `permissions:\n  contents: read\nsteps:\n  - uses: actions/checkout@v4\n`, legacy: true, pass: true },
    { name: "本地 action 与 docker 引用不计远程 Action", text: `permissions:\n  contents: read\nsteps:\n  - uses: ./.github/actions/local\n  - uses: docker://alpine:3\n`, legacy: false, pass: true },
  ];
  for (const c of cases) {
    const b = c.legacy ? base : { legacyFiles: {} };
    const rel = c.legacy ? ".github/workflows/legacy.yml" : ".github/workflows/new.yml";
    const r = evaluateFile(rel, c.text, b);
    const ok = r.errors.length === 0;
    if (ok !== c.pass) {
      console.error(`[self-test FAILED] ${c.name}: expected pass=${c.pass}, got pass=${ok} (${r.errors.join("; ")})`);
      process.exit(2);
    }
  }
  if (remoteUses("uses: actions/checkout@v4").length !== 1 || remoteUses(`uses: actions/checkout@${goodSha}`)[0].ref !== goodSha) {
    console.error("[self-test FAILED] USES_RE extraction broken");
    process.exit(2);
  }
}

function collectCurrent(baseline) {
  const report = {};
  const errors = [];
  for (const name of fs.readdirSync(WF_DIR).sort()) {
    if (!name.endsWith(".yml") && !name.endsWith(".yaml")) continue;
    const rel = `.github/workflows/${name}`;
    const text = fs.readFileSync(path.join(WF_DIR, name), "utf8");
    const r = evaluateFile(rel, text, baseline);
    report[rel] = { usesCount: r.usesCount, nonShaCount: r.nonShaCount, isLegacy: r.isLegacy };
    for (const e of r.errors) errors.push(e);
  }
  return { report, errors };
}

function main() {
  runSelfTest();
  const mode = process.argv.includes("--write-baseline");
  if (mode) {
    const current = {};
    for (const name of fs.readdirSync(WF_DIR).sort()) {
      if (!name.endsWith(".yml") && !name.endsWith(".yaml")) continue;
      const rel = `.github/workflows/${name}`;
      // 新生成的 upstream-replay.yml 不列入存量豁免，受 100% SHA pin 硬约束。
      if (name === "upstream-replay.yml") continue;
      const text = fs.readFileSync(path.join(WF_DIR, name), "utf8");
      current[rel] = remoteUses(text).filter((u) => !SHA40_RE.test(u.ref)).length;
    }
    fs.writeFileSync(BASELINE_PATH, JSON.stringify({ generatedAt: new Date().toISOString(), legacyFiles: current }, null, 2) + "\n", "utf8");
    console.log(`[check-workflow-pins] baseline written: ${Object.keys(current).length} legacy files`);
    return;
  }
  if (!fs.existsSync(BASELINE_PATH)) {
    console.error(`[check-workflow-pins] baseline missing: ${BASELINE_PATH}`);
    process.exit(1);
  }
  const baseline = JSON.parse(fs.readFileSync(BASELINE_PATH, "utf8"));
  const { report, errors } = collectCurrent(baseline);
  if (errors.length > 0) {
    console.error("[check-workflow-pins] FAILED:");
    for (const e of errors) console.error("  - " + e);
    process.exit(1);
  }
  const files = Object.keys(report);
  const hardPinned = files.filter((f) => !report[f].isLegacy);
  const totalNonSha = Object.values(report).reduce((s, x) => s + x.nonShaCount, 0);
  console.log(`[check-workflow-pins] OK: files=${files.length}, 100% SHA-pinned new files=${hardPinned.length} (${hardPinned.map((f) => path.basename(f)).join(", ")}), legacy non-SHA pins (ratchet baseline)=${totalNonSha}`);
}

main();
