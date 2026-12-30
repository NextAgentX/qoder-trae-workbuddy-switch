#!/usr/bin/env node
"use strict";
/**
 * §12.2 L5887（FP-28 / D77 零默认遥测）· 无上游遥测端点与上报密钥硬编码门禁。
 *
 * 只扫描**字符串字面量**内容（自然跳过所有 //、//! 注释），规则：
 * 1. 禁止 `posthog.com` 域名与 `phc_...` PostHog 公开写入 Key 字面量；
 * 2. `fusion_redaction.rs` 的 `UPSTREAM_POSTHOG_KEY` 必须恒为 `None`；
 * 3. `usemagpie.ai` 字面量仅允许两类非上报用法：纯 Origin（`https://usemagpie.ai` / `www`）或本地解析的
 *    `/import` 深链前缀；其余任何路径（如 `/api/...`、`/capture`、`/track` 遥测上报）一律拒绝；
 * 4. 内置正反例合成自测，防止正则/白名单失效造成假绿。
 */
const fs = require("fs");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const STR_RE = /"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|`((?:[^`\\]|\\.)*)`/g;
const POSTHOG_KEY_RE = /phc_[A-Za-z0-9]{16,}/;

function walkFiles(dir, exts, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, ent.name);
    if (ent.isDirectory()) {
      if (["target", "node_modules", "testdata", "dist"].includes(ent.name)) continue;
      walkFiles(p, exts, out);
    } else if (ent.isFile() && exts.some((e) => ent.name.endsWith(e))) {
      out.push(p);
    }
  }
  return out;
}

const RAW_RUST_STR_RE = /r(#+)"([\s\S]*?)"\1/g;
const NORMAL_STR_RE = /"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|`((?:[^`\\]|\\.)*)`/g;

function extractStringLiterals(code, isRust) {
  const vals = [];
  if (isRust) {
    // Rust 生命周期 `'a` 不是字符串，绝不用单引号扫全文；只提取双引号与 r#"..."# 原始字符串
    let rm;
    RAW_RUST_STR_RE.lastIndex = 0;
    while ((rm = RAW_RUST_STR_RE.exec(code)) !== null) vals.push(rm[2]);
    const withoutRaw = code.replace(RAW_RUST_STR_RE, '""');
    const dqRe = /"((?:[^"\\]|\\.)*)"/g;
    let m;
    while ((m = dqRe.exec(withoutRaw)) !== null) vals.push(m[1]);
    return vals;
  }
  let m;
  NORMAL_STR_RE.lastIndex = 0;
  while ((m = NORMAL_STR_RE.exec(code)) !== null) vals.push(m[1] ?? m[2] ?? m[3] ?? "");
  return vals;
}

function isAllowedUseMagpieLiteral(v) {
  return /^(https?:\/\/)?(www\.)?usemagpie\.ai(\/import.*)?$/i.test(v);
}

function auditLiteral(v) {
  const issues = [];
  if (v.includes("posthog.com")) issues.push("hardcoded posthog.com endpoint");
  if (POSTHOG_KEY_RE.test(v)) issues.push("hardcoded PostHog phc_ project key");
  if (v.toLowerCase().includes("usemagpie.ai") && !isAllowedUseMagpieLiteral(v)) {
    issues.push(`usemagpie.ai literal is not allowed Origin or /import deep-link: ${v.slice(0, 80)}`);
  }
  return issues;
}

function selfTest() {
  const mustFail = [
    "https://us.i.posthog.com/capture/",
    "https://app.posthog.com",
    "phc_abcdefghijklmnopqrstuvwx1234",
    "https://usemagpie.ai/api/telemetry/track",
    "https://usemagpie.ai/capture",
  ];
  for (const s of mustFail) {
    if (auditLiteral(s).length === 0) {
      console.error(`SELF-TEST FAIL: expected literal to be flagged: ${s}`);
      process.exit(2);
    }
  }
  const mustPass = [
    "https://usemagpie.ai",
    "https://www.usemagpie.ai",
    "usemagpie.ai",
    "www.usemagpie.ai",
    "https://usemagpie.ai/import?foo=bar",
    "https://github.com/yetone/magpie.git",
  ];
  for (const s of mustPass) {
    if (auditLiteral(s).length !== 0) {
      console.error(`SELF-TEST FAIL: expected literal to pass: ${s} -> ${auditLiteral(s).join(",")}`);
      process.exit(2);
    }
  }
}

function main() {
  selfTest();
  const files = [
    ...walkFiles(path.join(ROOT, "crates"), [".rs"]),
    ...walkFiles(path.join(ROOT, "src"), [".ts", ".tsx"]),
  ];
  let failures = 0;
  let literalsChecked = 0;
  for (const f of files) {
    const rel = path.relative(ROOT, f).replace(/\\/g, "/");
    const isTestFile = /\.(test|spec)\.(ts|tsx)$/.test(rel) || rel.includes("/tests/") || rel.endsWith("_test.rs") || rel.includes("_tests.rs") || rel.endsWith("/integration_tests.rs") || rel.endsWith("/tests.rs");
    if (isTestFile) continue;
    const text = fs.readFileSync(f, "utf8");
    for (const lit of extractStringLiterals(text, f.endsWith(".rs"))) {
      literalsChecked++;
      const issues = auditLiteral(lit);
      if (issues.length) {
        failures += issues.length;
        for (const i of issues) console.error(`FAIL ${rel}: ${i}`);
      }
    }
  }

  // 显式验证去 PostHog 常量保持 None
  const redFile = path.join(ROOT, "crates", "buddy-switch-core", "src", "modules", "fusion_redaction.rs");
  if (!fs.existsSync(redFile)) {
    console.error("FAIL missing fusion_redaction.rs");
    failures++;
  } else {
    const redTxt = fs.readFileSync(redFile, "utf8");
    if (!/UPSTREAM_POSTHOG_KEY\s*:\s*Option<&str>\s*=\s*None\s*;/.test(redTxt)) {
      console.error("FAIL fusion_redaction.rs UPSTREAM_POSTHOG_KEY must remain Option<&str> = None");
      failures++;
    }
  }

  if (failures > 0) {
    console.error(`FAIL no-upstream-telemetry check: ${failures} issue(s)`);
    process.exit(1);
  }
  console.log(`OK no-upstream-telemetry check passed (${literalsChecked} production string literals audited, self-test ok)`);
}

main();
