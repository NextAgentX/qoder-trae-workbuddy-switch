#!/usr/bin/env node
"use strict";
/**
 * §12.2 L5887（FP-19）· 外部 sidecar / 二进制不可信下载源门禁。
 *
 * 确保生产字符串字面量中不出现直接指向上游作者个人仓库（`yetone/magpie`）Release 二进制下载链接，
 * 也不出现其它未经审核的 Magpie 作者 Release 直链（避免供应链投毒与 D77/FP-19 不可信二进制源风险）。
 */
const fs = require("fs");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const STR_RE = /"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|`((?:[^`\\]|\\.)*)`/g;
const BAD_DOWNLOAD_RE = /(?:github\.com\/yetone\/magpie\/releases|yetone\/magpie\/releases\/download|objects\.githubusercontent\.com\/.*yetone.*magpie)/i;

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

function extractStrings(code) {
  const vals = [];
  let m;
  STR_RE.lastIndex = 0;
  while ((m = STR_RE.exec(code)) !== null) vals.push(m[1] ?? m[2] ?? m[3] ?? "");
  return vals;
}

function main() {
  // 合成自测
  if (!BAD_DOWNLOAD_RE.test("https://github.com/yetone/magpie/releases/download/v1/pf-serve.exe")) {
    console.error("SELF-TEST FAIL: release download detector broken");
    process.exit(2);
  }
  if (BAD_DOWNLOAD_RE.test("https://github.com/yetone/magpie.git")) {
    console.error("SELF-TEST FAIL: repo attribution URL must not be flagged as binary release download");
    process.exit(2);
  }

  const files = [
    ...walkFiles(path.join(ROOT, "crates"), [".rs"]),
    ...walkFiles(path.join(ROOT, "src"), [".ts", ".tsx"]),
  ];
  let hits = 0;
  for (const f of files) {
    const rel = path.relative(ROOT, f).replace(/\\/g, "/");
    if (/\.(test|spec)\.(ts|tsx)$/.test(rel) || rel.includes("/tests/") || rel.endsWith("_test.rs") || rel.endsWith("/tests.rs")) continue;
    const lits = extractStrings(fs.readFileSync(f, "utf8"));
    for (const lit of lits) {
      if (BAD_DOWNLOAD_RE.test(lit)) {
        console.error(`FAIL untrusted upstream binary release URL in ${rel}: ${lit}`);
        hits++;
      }
    }
  }
  if (hits > 0) process.exit(1);
  console.log("OK sidecar-source check passed (0 untrusted yetone/magpie Release binary URLs in production string literals, self-test ok)");
}

main();
