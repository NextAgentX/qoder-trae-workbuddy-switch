#!/usr/bin/env node
/**
 * G0.5 · 不可变上游测试语料打包与 SHA-256 完整性门禁（Node 原生，CI 可直接调用）。
 *
 * 用法：
 *   node scripts/package-upstream-corpus.mjs           # 首次/明确更新：从固定基线源复制语料并写 manifest.json
 *   node scripts/package-upstream-corpus.mjs --check   # CI 只读校验：磁盘语料与 manifest 逐字节 SHA-256 一致
 *
 * 语料范围（严格对应总纲 L5974）：
 * - cc-switch v4.0.65 (`c4c6674d53fcbe511d9880bd089f2ee062ab169a`)：
 *   golden fixtures（`src-tauri/tests/integration/golden`、`src-tauri/tests/fixtures`、`tests/fixtures`、
 *   `src-tauri/src/services/plugin_manager/fixtures`）+ gitleaks 规则与脱敏测试（`src-tauri/src/proxy/privacy_filter` 整目录，
 *   含 `gitleaks.toml`、`secrets.rs`、`pii.rs`、`tests.rs` 内嵌样本）。
 * - Magpie (`1161d7fa77716470b9113980abd2404f0cfa0b2b`)：
 *   `internal/edit`（含 testdata）、`internal/routes`、`internal/redact`（含 testdata）、
 *   `internal/skillscan`（含 testdata）整包 `.go` + testdata 文件；以及 Switchyard 移植模块 `stepsignals`
 *   （`internal/gateway/stepsignals*.go` 源码与测试 + `internal/gui/tests/routing-rule-step.test.cjs`）。
 */
import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const OUT_DIR = path.join(ROOT, "crates", "buddy-switch-core", "testdata", "upstream-corpus");
const MANIFEST_PATH = path.join(OUT_DIR, "manifest.json");

const CC_SHA = "c4c6674d53fcbe511d9880bd089f2ee062ab169a";
const MG_SHA = "1161d7fa77716470b9113980abd2404f0cfa0b2b";

const CC_SRC_CANDIDATES = [
  process.env.CC_SWITCH_PINNED_SRC,
  path.join(
    ROOT, "..", "..", "..", "Users", "Jackey", "AppData", "Local", "Doubao", "User Data", "Default", ".doubao",
  ),
  "C:\\Users\\Jackey\\AppData\\Local\\Doubao\\User Data\\Default\\.doubao\\agent_mode\\workspace\\.sessions\\38412532716016421\\agents\\m_0cLyf5Gptlm\\analysis\\upstream\\cc-switch-c4c6674d",
  path.join(ROOT, "target", "agent-coord", "upstream-cache", "cc-switch-c4c6674d53fcbe511d9880bd089f2ee062ab169a"),
].filter(Boolean);

const MG_SRC = path.join(
  ROOT, "target", "agent-coord", "upstream-cache", `magpie-${MG_SHA}`,
);

const sha256Buf = (buf) => crypto.createHash("sha256").update(buf).digest("hex");
const toPosix = (p) => p.split(path.sep).join("/");

function listFilesRecursive(absDir, filterFn = () => true) {
  const out = [];
  if (!fs.existsSync(absDir)) return out;
  for (const ent of fs.readdirSync(absDir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
    const p = path.join(absDir, ent.name);
    if (ent.isDirectory()) out.push(...listFilesRecursive(p, filterFn));
    else if (ent.isFile() && filterFn(p)) out.push(p);
  }
  return out;
}

function resolveCcSrc() {
  for (const cand of CC_SRC_CANDIDATES) {
    if (!fs.existsSync(path.join(cand, "src-tauri", "tauri.conf.json"))) continue;
    const conf = JSON.parse(fs.readFileSync(path.join(cand, "src-tauri", "tauri.conf.json"), "utf8"));
    const dbDir = path.join(cand, "src-tauri", "src", "database");
    let schemaOk = false;
    if (fs.existsSync(dbDir)) {
      for (const f of fs.readdirSync(dbDir).filter((n) => n.endsWith(".rs"))) {
        const txt = fs.readFileSync(path.join(dbDir, f), "utf8");
        if (/SCHEMA_VERSION[^=\n]{0,30}=\s*32\b/.test(txt)) schemaOk = true;
      }
    }
    if (String(conf.version).startsWith("4.0.65") && schemaOk) {
      return cand;
    }
  }
  throw new Error(`未找到验证通过的 cc-switch v4.0.65 (${CC_SHA}) 源目录（候选：${CC_SRC_CANDIDATES.join(", ")}）`);
}

function collectBuildPlan() {
  const ccSrc = resolveCcSrc();
  if (!fs.existsSync(MG_SRC)) throw new Error(`Magpie 缓存目录不存在: ${MG_SRC}`);

  const ccPrefix = `cc-switch-${CC_SHA.slice(0, 8)}`;
  const mgPrefix = `magpie-${MG_SHA.slice(0, 8)}`;

  const categories = {
    cc_gitleaks: { root: ccSrc, prefix: `${ccPrefix}/gitleaks`, files: [] },
    cc_golden_fixtures: { root: ccSrc, prefix: `${ccPrefix}/golden`, files: [] },
    mg_edit: { root: MG_SRC, prefix: `${mgPrefix}/edit`, files: [] },
    mg_routes: { root: MG_SRC, prefix: `${mgPrefix}/routes`, files: [] },
    mg_redact: { root: MG_SRC, prefix: `${mgPrefix}/redact`, files: [] },
    mg_skillscan: { root: MG_SRC, prefix: `${mgPrefix}/skillscan`, files: [] },
    mg_stepsignals: { root: MG_SRC, prefix: `${mgPrefix}/stepsignals`, files: [] },
  };

  // cc gitleaks：privacy_filter 全部源码/规则/测试文件
  categories.cc_gitleaks.files.push(
    ...listFilesRecursive(path.join(ccSrc, "src-tauri", "src", "proxy", "privacy_filter")).map((p) => ({
      srcAbs: p,
      dstRel: toPosix(path.join(ccPrefix, "privacy_filter", path.relative(path.join(ccSrc, "src-tauri", "src", "proxy", "privacy_filter"), p))),
      relInCategory: toPosix(path.relative(path.join(ccSrc, "src-tauri", "src", "proxy", "privacy_filter"), p)),
    })),
  );

  // cc golden fixtures：四个真实 fixtures/golden 目录全量
  const ccFixtureRoots = [
    "src-tauri/tests/integration/golden",
    "src-tauri/tests/fixtures",
    "tests/fixtures",
    "src-tauri/src/services/plugin_manager/fixtures",
  ];
  for (const relRoot of ccFixtureRoots) {
    const absRoot = path.join(ccSrc, ...relRoot.split("/"));
    for (const p of listFilesRecursive(absRoot)) {
      categories.cc_golden_fixtures.files.push({
        srcAbs: p,
        dstRel: toPosix(path.join(ccPrefix, "golden", relRoot, path.relative(absRoot, p))),
        relInCategory: toPosix(path.join(relRoot, path.relative(absRoot, p))),
      });
    }
  }

  // magpie edit / routes / redact / skillscan：包内全部 .go 源码与测试 + testdata 下全部输入样本
  for (const [catKey, subDir] of [
    ["mg_edit", "internal/edit"],
    ["mg_routes", "internal/routes"],
    ["mg_redact", "internal/redact"],
    ["mg_skillscan", "internal/skillscan"],
  ]) {
    const absDir = path.join(MG_SRC, ...subDir.split("/"));
    const files = listFilesRecursive(absDir, (fp) => {
      const rel = toPosix(path.relative(absDir, fp));
      return rel.endsWith(".go") || rel.startsWith("testdata/") || rel.includes("/testdata/");
    });
    for (const p of files) {
      categories[catKey].files.push({
        srcAbs: p,
        dstRel: toPosix(path.join(categories[catKey].prefix, path.relative(absDir, p))),
        relInCategory: toPosix(path.relative(absDir, p)),
      });
    }
  }

  // magpie stepsignals（Switchyard 移植）：stepsignals*.go 源码与测试 + routing-rule-step.test.cjs
  const gwDir = path.join(MG_SRC, "internal", "gateway");
  const stepFiles = fs.readdirSync(gwDir)
    .filter((n) => n.startsWith("stepsignals") && n.endsWith(".go"))
    .sort()
    .map((n) => path.join(gwDir, n));
  stepFiles.push(path.join(MG_SRC, "internal", "gui", "tests", "routing-rule-step.test.cjs"));
  for (const p of stepFiles) {
    const sub = p.includes(`${path.sep}gateway${path.sep}`) ? "gateway" : "gui_tests";
    const rel = toPosix(path.join(sub, path.basename(p)));
    categories.mg_stepsignals.files.push({
      srcAbs: p,
      dstRel: toPosix(path.join(categories.mg_stepsignals.prefix, sub, path.basename(p))),
      relInCategory: rel,
    });
  }

  return { ccSrc, categories };
}

function buildManifestFromPlan(plan) {
  const catSummaries = {};
  const allEntries = [];
  for (const [key, cat] of Object.entries(plan.categories)) {
    const entries = cat.files
      .map((f) => {
        const buf = fs.readFileSync(f.srcAbs);
        return { relPath: f.relInCategory, dstRel: f.dstRel, bytes: buf.length, sha256: sha256Buf(buf) };
      })
      .sort((a, b) => a.relPath.localeCompare(b.relPath));
    catSummaries[key] = {
      fileCount: entries.length,
      totalBytes: entries.reduce((s, e) => s + e.bytes, 0),
      categorySha256: sha256Buf(
        Buffer.from(entries.map((e) => `${e.relPath}:${e.sha256}`).join("\n"), "utf8"),
      ),
      files: entries.map(({ dstRel, ...rest }) => ({ dst: dstRel, ...rest })),
    };
    allEntries.push(...entries);
  }
  const globalSorted = [...allEntries].sort((a, b) => a.dstRel.localeCompare(b.dstRel));
  const corpusSha256 = sha256Buf(
    Buffer.from(globalSorted.map((e) => `${e.dstRel}:${e.sha256}`).join("\n"), "utf8"),
  );
  return {
    schemaVersion: 1,
    generatedBy: "scripts/package-upstream-corpus.mjs",
    purpose: "G0.5 不可变上游测试语料包（只读测试输入，不含上游运行时改动；CI 用 --check 校验逐字节 SHA-256）",
    upstreamPins: {
      "cc-switch": { commit: CC_SHA, version: "v4.0.65", licenseNote: "MIT (cc-switch); 仅抽取测试夹具与脱敏规则样本用于本仓等价回放测试" },
      magpie: { commit: MG_SHA, stepsignalsOrigin: "internal/gateway/stepsignals*.go (ported from NVIDIA Switchyard tool_signals.rs/stage.rs, see upstream THIRD_PARTY_NOTICES)", licenseNote: "详见上游 LICENSE / THIRD_PARTY_NOTICES，本仓仅内部测试语料复用，不随产品分发" },
    },
    corpusSha256,
    totalFileCount: globalSorted.length,
    totalBytes: globalSorted.reduce((s, e) => s + e.bytes, 0),
    categories: catSummaries,
  };
}

function runBuild() {
  const plan = collectBuildPlan();
  // 先清空旧的 corpus 子目录（只清理本脚本专属 OUT_DIR 下的子目录，不动其它 testdata）
  fs.rmSync(OUT_DIR, { recursive: true, force: true });
  fs.mkdirSync(OUT_DIR, { recursive: true });

  const manifest = buildManifestFromPlan(plan);
  // 按 dst 复制原始字节（绝不重编码、绝不修改任何字符/换行）
  for (const [key, cat] of Object.entries(manifest.categories)) {
    for (const item of cat.files) {
      const srcItem = plan.categories[key].files.find((f) => toPosix(f.dstRel) === item.dst);
      const dest = path.join(OUT_DIR, ...item.dst.split("/"));
      fs.mkdirSync(path.dirname(dest), { recursive: true });
      fs.copyFileSync(srcItem.srcAbs, dest);
    }
  }
  fs.writeFileSync(MANIFEST_PATH, JSON.stringify(manifest, null, 2) + "\n", "utf8");
  console.log(`OK wrote immutable upstream corpus: ${manifest.totalFileCount} files, ${manifest.totalBytes} bytes, corpusSha256=${manifest.corpusSha256.slice(0, 16)}...`);
}

function runCheck() {
  if (!fs.existsSync(MANIFEST_PATH)) {
    console.error("FAIL: manifest.json missing at " + MANIFEST_PATH);
    process.exit(1);
  }
  const manifest = JSON.parse(fs.readFileSync(MANIFEST_PATH, "utf8"));
  let checked = 0;
  let failures = 0;
  const seenDst = [];
  for (const [key, cat] of Object.entries(manifest.categories || {})) {
    for (const item of cat.files || []) {
      checked++;
      seenDst.push(item.dst);
      const abs = path.join(OUT_DIR, ...item.dst.split("/"));
      if (!fs.existsSync(abs)) {
        console.error(`FAIL missing [${key}]: ${item.dst}`);
        failures++;
        continue;
      }
      const buf = fs.readFileSync(abs);
      const h = sha256Buf(buf);
      if (buf.length !== item.bytes || h !== item.sha256) {
        console.error(`FAIL hash/bytes mismatch [${key}]: ${item.dst} (expected ${item.bytes}/${item.sha256.slice(0, 12)}, got ${buf.length}/${h.slice(0, 12)})`);
        failures++;
      }
    }
  }
  seenDst.sort();
  const expectedCount = manifest.totalFileCount || 0;
  if (checked !== expectedCount || seenDst.length !== new Set(seenDst).size) {
    console.error(`FAIL manifest file count/uniqueness mismatch: checked=${checked}, expected=${expectedCount}`);
    failures++;
  }
  if (failures > 0) {
    console.error(`FAIL corpus check: ${failures} issue(s)`);
    process.exit(1);
  }
  console.log(`OK corpus check verified (${checked} files byte-identical to manifest, corpusSha256=${manifest.corpusSha256.slice(0, 16)}...)`);
}

const args = process.argv.slice(2);
if (args.includes("--check")) runCheck();
else runBuild();
