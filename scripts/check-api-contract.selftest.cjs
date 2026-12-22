#!/usr/bin/env node
"use strict";

/**
 * check-api-contract.cjs 的**变异自测**（A3-01 / A4-02）。
 *
 * 目的：证明门禁不是「假绿」——
 *  1. 第 8 条逐 handler scope 检查：把某个真实 handler 里的 `"scope"` 读取全部变异掉后，
 *     handlerReadsScope 必须从 true 变 false（main 据此 push error → 退出码 1）；
 *  2. 已登记 helper（qoder_region_from_query 等）仍被认可，避免误红；
 *  3. 第 12 条多参键名比对能抓到 extra / missingRequired；Tauri 注入参数被排除；
 *  4. demo 白名单 / 死 case 删除等提取器基线。
 *
 * 运行：`node scripts/check-api-contract.selftest.cjs`
 * 注意：**故意不接入 package.json 的 check:api / build 链**（它是开发期变异测试，
 * 依赖真实源码与固定仓库布局），仅在需要验证门禁有效性时手动运行。
 */

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const gate = require("./check-api-contract.cjs");

const ROOT = path.resolve(__dirname, "..");
// 兼容并行 Rust 重构：server/src/api.rs 拆成 api/ 目录时，旧文件缺失则递归聚合
// 同名目录下同后缀文件（仅在缺失且目录存在时启用；存在文件行为不变）。
const read = (rel) => {
  const abs = path.join(ROOT, rel);
  if (fs.existsSync(abs)) return fs.readFileSync(abs, "utf8");
  const ext = path.extname(abs);
  const dir = abs.slice(0, abs.length - ext.length);
  if (fs.existsSync(dir) && fs.statSync(dir).isDirectory()) {
    const files = [];
    const walk = (d) => {
      for (const entry of fs.readdirSync(d, { withFileTypes: true })) {
        const full = path.join(d, entry.name);
        if (entry.isDirectory()) walk(full);
        else if (entry.isFile() && (!ext || entry.name.endsWith(ext))) files.push(full);
      }
    };
    walk(dir);
    files.sort();
    return files.map((f) => fs.readFileSync(f, "utf8")).join("\n");
  }
  return fs.readFileSync(abs, "utf8");
};

let passed = 0;
function check(name, fn) {
  fn();
  passed += 1;
  console.log(`  ✓ ${name}`);
}

console.log("check-api-contract 变异自测：");

// ── 1. A3-01：逐 handler scope 检查有牙齿 ──────────────────────────────────
check("真实直接读 scope 的 handler 基线为 true", () => {
  const apiRs = read("crates/buddy-switch-server/src/api.rs");
  const handlerMap = gate.extractServerRouteHandlers(apiRs);
  const hasHelper = (body) =>
    [...gate.SCOPE_READ_HELPERS].some((h) => new RegExp(`\\b${h}\\s*\\(`).test(body));

  let target = null;
  for (const methods of handlerMap.values()) {
    for (const fnName of methods.values()) {
      const body = gate.extractRustFnBody(apiRs, fnName);
      if (!body) continue;
      // 只选「直接读 scope、且不经已登记 helper」的 handler，变异才确定能翻成 false。
      if (gate.handlerReadsScope(body) && !hasHelper(body) && /"scope"/.test(body)) {
        target = { fnName, body };
        break;
      }
    }
    if (target) break;
  }
  assert.ok(target, "应至少找到一个直接读 scope 的 handler（api.rs 源码布局变化时需更新本自测）");
  assert.equal(gate.handlerReadsScope(target.body), true);

  // 变异「去掉读 scope」：同时 (a) 把 resolve_scope_param 调用名改坏、(b) 把 "scope" 键
  // 字面量改坏 —— 覆盖判定器的全部直接模式（resolve_scope_param / query_value("scope") /
  // .get("scope")）。仅改键名时 resolve_scope_param( 标记仍在，会被误判为读过，故两者都要改。
  const mutated = target.body
    .replaceAll("resolve_scope_param", "resolve_scope_param_MUTATED")
    .replaceAll('"scope"', '"scope_MUTATED"');
  assert.notEqual(mutated, target.body, "变异应实际命中 scope 读取代码");
  assert.equal(
    gate.handlerReadsScope(mutated),
    false,
    `handler ${target.fnName} 去掉 scope 读取后必须判 false（否则第 8 条是假绿）`,
  );
});

check("经登记 helper 读 scope 的 qoder handler 仍判通过（不误红）", () => {
  const apiRs = read("crates/buddy-switch-server/src/api.rs");
  const body = gate.extractRustFnBody(apiRs, "api_qoder_accounts");
  assert.ok(body, "api_qoder_accounts handler 应存在");
  assert.equal(gate.handlerReadsScope(body), true);
  assert.equal(gate.handlerReadsScope("fn x(){ qoder_region_from_query(q); }"), true);
  assert.equal(gate.handlerReadsScope("fn x(){ qoder_region_from_body(b); }"), true);
  assert.equal(gate.handlerReadsScope("fn x(){ do_something_else(); }"), false);
});

// ── 2. A4-02：多参键名比对 ─────────────────────────────────────────────────
check("findParamShapeMismatches 抓到多余键与缺失必填键，基线匹配为零", () => {
  const callArgKeys = new Map([
    ["ok_cmd", ["accountId", "scope"]],
    ["bad_extra", ["accountId", "scope", "typO"]],
    ["missing_scope", ["accountId"]],
  ]);
  const rustFnParams = new Map([
    ["ok_cmd", [
      { name: "account_id", type: "String", hasDefault: false },
      { name: "scope", type: "String", hasDefault: false },
    ]],
    ["bad_extra", [
      { name: "account_id", type: "String", hasDefault: false },
      { name: "scope", type: "String", hasDefault: false },
    ]],
    ["missing_scope", [
      { name: "account_id", type: "String", hasDefault: false },
      { name: "scope", type: "String", hasDefault: false },
    ]],
  ]);
  const mismatches = gate.findParamShapeMismatches(callArgKeys, rustFnParams, new Set());
  const byCmd = Object.fromEntries(mismatches.map((m) => [m.cmd, m]));
  assert.equal(byCmd.ok_cmd, undefined, "camelCase↔snake 匹配时不应报 mismatch");
  assert.ok(byCmd.bad_extra?.extra.includes("typO"), "多余 TS 键应被抓出");
  assert.ok(byCmd.missing_scope?.missingRequired.includes("scope"), "缺失必填 Rust 形参应被抓出");
});

check("extractRustFnParamsMap 排除 Tauri 注入参数（app/window/state）", () => {
  const fakeCommands = `
    pub async fn demo_cmd(
      app: tauri::AppHandle,
      window: tauri::Window,
      account_id: String,
      scope: String,
    ) -> Result<()> { Ok(()) }
  `;
  const params = gate.extractRustFnParamsMap(fakeCommands).get("demo_cmd");
  assert.ok(params, "应解析出 demo_cmd");
  assert.deepEqual(
    params.map((p) => p.name),
    ["account_id", "scope"],
    "AppHandle/Window 是注入参数，不得参与前端键名比对",
  );
});

// ── 3. demo 白名单 / 死 case 提取基线 ──────────────────────────────────────
check("DEMO_READ / DEMO_ONLY_BYPASS 提取与死 case 删除符合 A3-02/04/05", () => {
  const clientTs = read("src/lib/api/client.ts");
  const demoRead = gate.extractDemoReadCommands(clientTs);
  for (const cmd of ["cache_scan", "qoder_pro_pack_status", "qoder_pro_pack_claim", "get_checkin_status"]) {
    assert.ok(demoRead.has(cmd), `DEMO_READ_COMMANDS 应含 ${cmd}`);
  }
  const bypass = gate.extractDemoBypassCommands(clientTs);
  assert.ok(bypass.has("switch_codebuddy_cli_account"), "手工假延迟旁路应登记在 DEMO_ONLY_BYPASS");

  const demoCases = gate.extractDemoCaseCommands(read("src/lib/screenshot-demo.ts"));
  assert.ok(demoCases.has("switch_codebuddy_cli_account"), "bypass 命令必须有 demo case");
  assert.ok(!demoCases.has("get_external_credit_trash"), "不可达死 case get_external_credit_trash 应已删除");
});

console.log(`\n全部通过：${passed} 组变异/基线断言。`);
