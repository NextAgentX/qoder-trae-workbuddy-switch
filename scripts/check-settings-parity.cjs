#!/usr/bin/env node
"use strict";
/**
 * §12.2 L5884（FP-22）· Settings / CLI 写路由对齐 ratchet 门禁（等价上游 settings_parity_test.go 增量约束思路）。
 *
 * 本门禁不把「存量 GUI 写接口 100% 都有上游 CLI 命令」伪装成已完成，而是建立诚实的增量防退化契约：
 * 1. 从 `crates/buddy-switch-server/src/api/mod.rs` 解析所有显式 `.route("/api/...", post/put/delete/patch(...))` 管理写路由；
 * 2. 从 core `fusion_cli_contract/data/cli_contract_golden.json` 读取上游契约 CLI 顶层命令族（`name` + `aliases`），
 *    按路径域前缀映射判定该写路由是否落在已有 CLI 命令族覆盖域内（映射表 `CLI_DOMAIN_MAP` 显式声明，非模糊乱猜）；
 * 3. 未被 CLI 族映射覆盖的写路由必须出现在基线 `scripts/settings-parity-baseline.json` 的
 *    `legacyUnmappedWriteRoutes`（评审过的存量基线快照，只减不增）或 `explicitWaivers`（每条必须带 ≥12 字且非 todo/待定 的理由 `reason`）中；
 *    新增任何既无 CLI 族覆盖又未登记理由豁免的管理写路由 → 门禁 exit 1！
 * 4. 每次执行先跑合成正反例自测，确保解析和豁免校验真实生效。
 *
 * 用法：`node scripts/check-settings-parity.cjs` 或 `--write-baseline`（仅显式评审时更新基线）。
 */

const fs = require("fs");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const API_MOD = path.join(ROOT, "crates", "buddy-switch-server", "src", "api", "mod.rs");
const GOLDEN_PATH = path.join(ROOT, "crates", "buddy-switch-core", "src", "modules", "fusion_cli_contract", "data", "cli_contract_golden.json");
const BASELINE_PATH = path.join(__dirname, "settings-parity-baseline.json");

// 显式声明 API 路径第二段（或特定前缀）映射到的 CLI 顶层族候选名（全部对照上游 golden `topLevel` 真实族名）：
const CLI_DOMAIN_MAP = {
  providers: ["provider", "providers", "presets"],
  presets: ["presets"],
  models: ["models", "model", "sync"],
  model: ["model", "models"],
  accounts: ["accounts", "account"],
  account: ["accounts"],
  keys: ["gateway-key"],
  "gateway-keys": ["gateway-key"],
  "child-keys": ["gateway-key"],
  groups: ["group", "groups"],
  group: ["group", "groups"],
  routing: ["group", "route", "groups"],
  routes: ["route"],
  settings: ["settings"],
  config: ["settings"],
  preferences: ["settings"],
  "app-prefs": ["settings"],
  profiles: ["profiles", "save", "use"],
  library: ["library"],
  skills: ["library"],
  mcp: ["mcp", "library"],
  "mcp-servers": ["mcp", "library"],
  sessions: ["sessions"],
  quota: ["quota", "accounts"],
  quotas: ["quota", "accounts"],
  usage: ["usage"],
  plugins: ["plugin"],
  backup: ["backup"],
  restore: ["restore"],
  sync: ["sync", "webdav", "s3", "github"],
  webdav: ["webdav"],
  s3: ["s3"],
  github: ["github"],
  azure: ["azure"],
  drive: ["drive"],
  deeplink: ["import"],
  import: ["import"],
  update: ["update"],
  lan: ["lan"],
  https: ["https", "mtls"],
  mtls: ["mtls"],
  network: ["lan", "https"],
  "network-proxy": ["lan"],
  notifications: ["settings"],
  appearance: ["settings"],
  agents: ["agents", "agent"],
  agent: ["agent", "agents"],
  "agent-bindings": ["agents", "agent"],
  bindings: ["agents", "agent"],
  bridge: ["group", "provider"],
  failover: ["provider"],
  "provider-fallback": ["provider"],
  balance: ["quota", "providers"],
  "balance-providers": ["quota", "providers"],
  search: ["search"],
  artifacts: ["artifacts"],
  relay: ["serve", "daemon"],
  "upstream-privacy": ["settings"],
  privacy: ["settings"],
  security: ["settings"],
  audit: ["settings"],
  claude: ["claude-code", "provider"],
  codex: ["provider"],
  gemini: ["provider"],
  oauth: ["accounts"],
  checkin: ["accounts", "checkin"],
  warmup: ["accounts"],
  "model-probe": ["models", "provider"],
  "provider-probe": ["provider"],
  stack: ["mode", "provider"],
  mode: ["provider"],
};

const ROUTE_RE = /\.route\(\s*"(\/api\/[^"]+)"\s*,\s*(post|put|delete|patch)\s*\(/g;

function extractWriteRoutes(apiModText) {
  const set = new Set();
  let m;
  ROUTE_RE.lastIndex = 0;
  while ((m = ROUTE_RE.exec(apiModText)) !== null) {
    set.add(`${m[2].toUpperCase()} ${m[1]}`);
  }
  return [...set].sort();
}

function loadCliFamilyNames(golden) {
  const set = new Set();
  for (const item of golden.topLevel || []) {
    if (item.name) set.add(String(item.name).toLowerCase());
    for (const a of item.aliases || []) set.add(String(a).toLowerCase());
  }
  return set;
}

function routeCoveredByCli(routeKey, cliFamilies) {
  const p = routeKey.split(" ")[1];
  const seg2 = (p.split("/")[2] || "").toLowerCase();
  const candidates = CLI_DOMAIN_MAP[seg2];
  if (candidates && candidates.some((c) => cliFamilies.has(c.toLowerCase()))) return true;
  return false;
}

function validateAgainstBaseline(unmappedRoutes, baseline) {
  const errors = [];
  const legacySet = new Set(baseline.legacyUnmappedWriteRoutes || []);
  const waiverMap = new Map();
  for (const w of baseline.explicitWaivers || []) {
    if (!w || typeof w.route !== "string" || typeof w.reason !== "string" || w.reason.trim().length < 12 || /todo|待定|tbd/i.test(w.reason)) {
      errors.push(`explicitWaivers 中存在非法条目（缺少 ≥12 字非占位理由 reason）：${JSON.stringify(w)}`);
      continue;
    }
    waiverMap.set(w.route, w.reason);
  }
  const uncovered = [];
  for (const r of unmappedRoutes) {
    if (legacySet.has(r) || waiverMap.has(r)) continue;
    uncovered.push(r);
  }
  if (uncovered.length > 0) {
    errors.push(`发现 ${uncovered.length} 条新增且无 CLI 族覆盖、未登记豁免理由的管理写路由（前 10 条：${uncovered.slice(0, 10).join(", ")}）`);
  }
  // ratchet：基线 legacyUnmappedWriteRoutes 自身数量只减不增（防止通过随意把新路由塞进 legacy 数组绕过评审理由）
  if (baseline.expectedLegacyCount !== undefined && (baseline.legacyUnmappedWriteRoutes || []).length > baseline.expectedLegacyCount) {
    errors.push(`legacyUnmappedWriteRoutes 数量 ${(baseline.legacyUnmappedWriteRoutes || []).length} 超过钉住基线 ${baseline.expectedLegacyCount}（ratchet 只减不增；新增豁免必须走带理由的 explicitWaivers）`);
  }
  return errors;
}

function runSelfTest() {
  const fakeGolden = { topLevel: [{ name: "settings", aliases: ["cfg"] }, { name: "provider", aliases: [] }] };
  const fams = loadCliFamilyNames(fakeGolden);
  if (!fams.has("cfg") || !fams.has("settings")) {
    console.error("[self-test FAILED] loadCliFamilyNames failed");
    process.exit(2);
  }
  if (!routeCoveredByCli("POST /api/settings/save", fams)) {
    console.error("[self-test FAILED] /api/settings/save should map to settings CLI family");
    process.exit(2);
  }
  const parsed = extractWriteRoutes('Router::new().route("/api/foo", post(f)).route("/api/bar", get(g)).route("/api/foo", put(f2));');
  if (parsed.length !== 2 || !parsed.includes("POST /api/foo") || !parsed.includes("PUT /api/foo")) {
    console.error("[self-test FAILED] same path POST+PUT extraction broken: " + JSON.stringify(parsed));
    process.exit(2);
  }
  const parsed2 = extractWriteRoutes('Router::new().route("/api/foo", post(f)).route("/api/bar", get(g));');
  if (parsed2.length !== 1 || parsed2[0] !== "POST /api/foo") {
    console.error("[self-test FAILED] extractWriteRoutes must extract only non-GET explicit routes");
    process.exit(2);
  }

  const base = { legacyUnmappedWriteRoutes: ["POST /api/old-unmapped"], expectedLegacyCount: 1, explicitWaivers: [] };
  // 正例：旧基线路由通过
  if (validateAgainstBaseline(["POST /api/old-unmapped"], base).length !== 0) {
    console.error("[self-test FAILED] legacy baseline route should pass");
    process.exit(2);
  }
  // 反例：新增未覆盖未豁免路由必须拒绝
  if (validateAgainstBaseline(["POST /api/old-unmapped", "POST /api/new-unmapped"], base).length === 0) {
    console.error("[self-test FAILED] new unmapped route was NOT rejected");
    process.exit(2);
  }
  // 反例：空/占位理由拒绝
  if (validateAgainstBaseline(["POST /api/new-unmapped"], { ...base, explicitWaivers: [{ route: "POST /api/new-unmapped", reason: "todo" }] }).length === 0) {
    console.error("[self-test FAILED] placeholder reason was NOT rejected");
    process.exit(2);
  }
  // 正例：带充分理由的豁免放行
  if (validateAgainstBaseline(["POST /api/old-unmapped", "POST /api/new-unmapped"], { ...base, explicitWaivers: [{ route: "POST /api/new-unmapped", reason: "本机桌面端专属预检写端点，上游 CLI 契约无对应交互面" }] }).length !== 0) {
    console.error("[self-test FAILED] valid explicit waiver should pass");
    process.exit(2);
  }
}

function main() {
  runSelfTest();
  const golden = JSON.parse(fs.readFileSync(GOLDEN_PATH, "utf8"));
  const cliFamilies = loadCliFamilyNames(golden);
  const apiText = fs.readFileSync(API_MOD, "utf8");
  const allWrites = extractWriteRoutes(apiText);
  const covered = allWrites.filter((r) => routeCoveredByCli(r, cliFamilies));
  const unmapped = allWrites.filter((r) => !routeCoveredByCli(r, cliFamilies));

  if (process.argv.includes("--write-baseline")) {
    const out = {
      generatedAt: new Date().toISOString(),
      expectedLegacyCount: unmapped.length,
      legacyUnmappedWriteRoutes: unmapped,
      explicitWaivers: [],
    };
    fs.writeFileSync(BASELINE_PATH, JSON.stringify(out, null, 2) + "\n", "utf8");
    console.log(`[check-settings-parity] baseline written: writes=${allWrites.length}, cliFamilyMapped=${covered.length}, legacyUnmapped=${unmapped.length}`);
    return;
  }

  const baseline = JSON.parse(fs.readFileSync(BASELINE_PATH, "utf8"));
  const errors = validateAgainstBaseline(unmapped, baseline);
  if (errors.length > 0) {
    console.error("[check-settings-parity] FAILED:");
    for (const e of errors) console.error("  - " + e);
    process.exit(1);
  }
  console.log(`[check-settings-parity] OK: explicit non-GET routes=${allWrites.length}, mapped to CLI top-level families=${covered.length}, legacy waived baseline=${unmapped.length} (ratchet cap ${baseline.expectedLegacyCount}), explicitWaivers=${(baseline.explicitWaivers || []).length}`);
}

main();
