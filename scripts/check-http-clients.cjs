#!/usr/bin/env node
"use strict";
/**
 * §12.2 L5883（FP-03）· HTTP 客户端工厂唯一性 ratchet 预算门禁（等价上游 TestEveryClientHasARule 思路）。
 *
 * 规则：
 * 1. 计数门禁（ratchet）：统计 crates/{core,gateway,server}/src 下非 target 目录 .rs 文件中
 *    `reqwest::Client::new(` / `reqwest::Client::builder(` / `reqwest::blocking::Client::builder(` 出现次数，
 *    与 `scripts/http-clients-baseline.json` 逐 crate 比较——只允许持平或下降，新增必须先审查接入
 *    既有受控客户端入口（如 gateway `sources/http_client.rs` / `upstream_redirect_policy`）或显式评审后重生成基线。
 * 2. 硬红线断言（不受基线豁免）：
 *    - gateway 主上游客户端 `state.rs`、Qoder、Trae、`sources/http_client.rs` 必须挂 `upstream_redirect_policy()`；
 *    - `upstream_http.rs` 必须保留 `is_https_downgrade`（防 `x-api-key` 走 https→http 明文降级）与 `Policy::custom`；
 *    - `providers_http.rs` 探测客户端必须保留 `Policy::none()`（跨主机 302 绝不自动跟随）。
 * 3. 内置合成正反例自测：确认计数正则能抓到植入的 Client 调用，防止脚本因正则失效永远通过。
 *
 * 用法：`node scripts/check-http-clients.cjs`（检查）或 `--write-baseline`（仅显式评审时更新基线）。
 */

const fs = require("fs");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const BASELINE_PATH = path.join(__dirname, "http-clients-baseline.json");
const CLIENT_RE = /reqwest::(?:blocking::)?Client::(?:new|builder)\s*\(/g;

function walkRs(dir) {
  const out = [];
  if (!fs.existsSync(dir)) return out;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, ent.name);
    if (ent.isDirectory()) {
      if (ent.name === "target" || ent.name === "testdata") continue;
      out.push(...walkRs(p));
    } else if (ent.isFile() && ent.name.endsWith(".rs")) {
      out.push(p);
    }
  }
  return out;
}

function countRawClientsInText(text) {
  return (text.match(CLIENT_RE) || []).length;
}

function scanCrate(crateDirName) {
  const base = path.join(ROOT, "crates", crateDirName, "src");
  const counts = new Map();
  let total = 0;
  for (const file of walkRs(base)) {
    const text = fs.readFileSync(file, "utf8");
    const n = countRawClientsInText(text);
    if (n > 0) {
      const rel = path.relative(ROOT, file).replace(/\\/g, "/");
      counts.set(rel, n);
      total += n;
    }
  }
  return { crate: crateDirName, total, files: Object.fromEntries([...counts.entries()].sort()) };
}

function checkHardRedlines() {
  const failures = [];
  const mustContain = (rel, needles) => {
    const abs = path.join(ROOT, ...rel.split("/"));
    if (!fs.existsSync(abs)) {
      failures.push(`缺少关键客户端文件: ${rel}`);
      return;
    }
    const txt = fs.readFileSync(abs, "utf8");
    for (const needle of needles) {
      if (!txt.includes(needle)) failures.push(`${rel} 缺少硬红线要求片段: ${needle}`);
    }
  };
  mustContain("crates/buddy-switch-gateway/src/state.rs", [
    ".redirect(crate::upstream_http::upstream_redirect_policy())",
  ]);
  mustContain("crates/buddy-switch-gateway/src/qoder/mod.rs", ["upstream_redirect_policy()"]);
  mustContain("crates/buddy-switch-gateway/src/trae/mod.rs", ["upstream_redirect_policy()"]);
  mustContain("crates/buddy-switch-gateway/src/sources/http_client.rs", ["upstream_redirect_policy()"]);
  mustContain("crates/buddy-switch-gateway/src/upstream_http.rs", [
    "Policy::custom(",
    "fn is_https_downgrade(",
    "!is_https_downgrade(previous, next)",
  ]);
  mustContain("crates/buddy-switch-core/src/modules/providers_http.rs", [
    "reqwest::redirect::Policy::none()",
  ]);
  return failures;
}

function runSelfTest() {
  const sample = "let a = reqwest::Client::builder().build(); let b = reqwest::Client::new();";
  const n = countRawClientsInText(sample);
  if (n !== 2) {
    console.error(`SELF-TEST FAIL: synthetic client counter expected 2 got ${n}`);
    process.exit(2);
  }
  if (countRawClientsInText("use reqwest::Client;") !== 0) {
    console.error("SELF-TEST FAIL: import line should not count");
    process.exit(2);
  }
}

function main() {
  runSelfTest();
  const crateNames = ["buddy-switch-core", "buddy-switch-gateway", "buddy-switch-server"];
  const scanned = crateNames.map(scanCrate);

  if (process.argv.includes("--write-baseline")) {
    const doc = {
      generatedAt: new Date().toISOString().slice(0, 10),
      policy: "ratchet-only-decrease: 非受控工厂外的 reqwest 裸 Client 构造计数只减不增；需要新增上游请求请优先复用 gateway sources/http_client.rs 或 upstream_redirect_policy",
      perCrateTotals: Object.fromEntries(scanned.map((s) => [s.crate, s.total])),
      fileBreakdown: Object.fromEntries(scanned.map((s) => [s.crate, s.files])),
    };
    fs.writeFileSync(BASELINE_PATH, JSON.stringify(doc, null, 2) + "\n", "utf8");
    console.log("wrote baseline:", BASELINE_PATH, JSON.stringify(doc.perCrateTotals));
    return;
  }

  const redlineFailures = checkHardRedlines();
  for (const f of redlineFailures) console.error("REDLINE FAIL:", f);

  if (!fs.existsSync(BASELINE_PATH)) {
    console.error("缺少基线文件 scripts/http-clients-baseline.json，请评审后运行 --write-baseline");
    process.exit(1);
  }
  const baseline = JSON.parse(fs.readFileSync(BASELINE_PATH, "utf8"));
  let budgetFailures = 0;
  for (const s of scanned) {
    const baseN = baseline.perCrateTotals[s.crate];
    const ok = typeof baseN === "number" && s.total <= baseN;
    if (!ok) budgetFailures++;
    console.log(
      `[${s.crate}] raw reqwest Client constructors: ${s.total} (baseline ${baseN}) ${ok ? "OK" : "OVER BUDGET"}`,
    );
    if (!ok) {
      for (const [rel, n] of Object.entries(s.files)) {
        console.log(`    ${rel}: ${n}`);
      }
    }
  }

  if (redlineFailures.length > 0 || budgetFailures > 0) process.exit(1);
  console.log("OK HTTP client factory gate passed (self-test ok, redlines intact, 0 budget overruns)");
}

main();
