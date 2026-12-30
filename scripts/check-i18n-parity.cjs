#!/usr/bin/env node
/**
 * B9 · i18n 词包一致性门禁（核心集 100% 覆盖 + 占位符一致 + 反造假译文）。
 *
 * 用法：`node scripts/check-i18n-parity.cjs`
 *
 * 断言：
 * 1. **核心键 100% 覆盖**：`fusion-i18n/core-keys.json` 中的每个核心键，在 8 个语言包
 *    （zh / zh-TW / en / de / ja / ko / ru / tr）里都必须存在且为非空字符串。
 * 2. **占位符一致**：某语言译文中出现的占位符集合必须与英文源串完全一致
 *    （`{name}`、`{n}`、`%s`、`%d` 等），防止漏配/多配。
 * 3. **反造假译文**：
 *    - 非中文语言包里，译文不得原样复制英文源串（白名单内的品牌名、缩写、URL、术语除外）；
 *    - `ru` / `tr` 译文中不得出现 CJK 表意文字（禁止拿中文/日文冒充俄/土译文）；
 *    - 空串、纯空白译文一律判失败。
 *
 * 非核心扩展键不要求覆盖；覆盖率由本脚本如实写入
 * `target/agent-coord/wave8/i18n-coverage-report.json`。
 *
 * 退出码：全部通过 0；任一断言失败 1。
 */
"use strict";

const fs = require("fs");
const path = require("path");
const ts = require("typescript");

const root = path.join(__dirname, "..");
const SRC = path.join(root, "src");
const FUSION_DIR = path.join(SRC, "locales", "fusion-i18n");
const REPORT_PATH = path.join(root, "target", "agent-coord", "wave8", "i18n-coverage-report.json");

const LOCALES = ["zh", "zh-TW", "en", "de", "ja", "ko", "ru", "tr"];

/** 允许在各语言包中保持英文原样的术语（品牌名、产品代号、缩写、URL、协议名等）。 */
const KEEP_EN = new Set([
  // 品牌名 / 产品代号 / 服务名
  "WorkBuddy", "Trae", "Qoder", "Loomy", "Doubao", "SenseTime Raccoon", "Raccoon",
  "Kimi Code", "ZCode", "Gemini CLI", "GitHub Copilot", "Pi", "MiniMax Code", "CodeBuddy CLI",
  // 协议 / 缩写 / 技术术语（各语言通用，保留原样）
  "ASN", "ISP", "ntfy", "Webhook", "Generic Webhook", "Telegram Bot", "Chat ID", "Bot token",
  "Webhook URL", "HTTP", "HTTP error", "API", "OAuth", "ZIP", ".zip", "frontmatter", "Skill",
  "Agent", "CLI", "DNS", "hosts", "URL", "GitHub Releases", "Feishu bot", "DingTalk bot",
  "WeCom bot", "OK", "English", "简体中文",
  // 界面通用借词 / 技术标签（在各语言中通常沿用原拼写）
  "Demo", "Test", "Check-in", "System", "Client", "Info", "Debug", "Filter", "Name",
  "Community", "Domain", "Skills",
]);

const PH_RE = /\{\{?\s*[A-Za-z_][\w]*\s*\}?\}|%[sd]/g;
const CJK_RE = /[一-鿿぀-ヿ가-힯]/;

// ---------- 加载 zh / en TS 词表（内存转译，不落盘、不跑打包） ----------
const moduleCache = new Map();
function loadTsModule(absPath) {
  if (moduleCache.has(absPath)) return moduleCache.get(absPath);
  const code = fs.readFileSync(absPath, "utf8");
  const js = ts.transpileModule(code, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 },
  }).outputText;
  const module = { exports: {} };
  const requireShim = (spec) => {
    let resolved;
    if (spec.startsWith("@/")) resolved = path.join(SRC, spec.slice(2));
    else if (spec.startsWith(".")) resolved = path.resolve(path.dirname(absPath), spec);
    else throw new Error(`外部导入不在 i18n 词表内: ${spec}`);
    if (!/\.(ts|js|json)$/.test(resolved)) resolved += ".ts";
    return loadTsModule(resolved);
  };
  const fn = new Function("require", "module", "exports", "__filename", "__dirname", js);
  fn(requireShim, module, module.exports, absPath, path.dirname(absPath));
  moduleCache.set(absPath, module.exports);
  return module.exports;
}

const zhTable = loadTsModule(path.join(SRC, "locales", "zh.ts")).zh;
const enTable = loadTsModule(path.join(SRC, "locales", "en.ts")).en;
const coreKeys = JSON.parse(fs.readFileSync(path.join(FUSION_DIR, "core-keys.json"), "utf8"));

function loadPack(locale) {
  if (locale === "zh") return zhTable;
  if (locale === "en") return enTable;
  const file = path.join(FUSION_DIR, `${locale}.json`);
  if (!fs.existsSync(file)) return null;
  return JSON.parse(fs.readFileSync(file, "utf8"));
}

function phSet(str) {
  return (String(str).match(PH_RE) || []).slice().sort().join("|");
}

const errors = [];
const report = {
  generatedAt: new Date().toISOString(),
  baseLocale: "en",
  baseTotalKeyCount: Object.keys(enTable).length,
  coreKeyCount: coreKeys.length,
  locales: {},
  checks: { coreCoverage: "pass", placeholderParity: "pass", antiFake: "pass" },
};

// 核心键必须是英文源词表中真实存在的键（键的权威在 en/zh 源表）。
for (const key of coreKeys) {
  if (!(key in enTable)) errors.push(`核心键 ${key} 不在 en 源词表中`);
  if (!(key in zhTable)) errors.push(`核心键 ${key} 不在 zh 源词表中`);
}

for (const locale of LOCALES) {
  const table = loadPack(locale);
  if (!table) {
    errors.push(`语言包 ${locale} 缺失`);
    report.locales[locale] = { present: 0, missing: coreKeys.length, nonCorePresent: 0, coverage: 0 };
    continue;
  }

  let corePresent = 0;
  const coreMissing = [];
  const phBad = [];
  const fake = [];

  for (const key of coreKeys) {
    const source = enTable[key];
    const value = table[key];
    if (typeof value !== "string" || value.trim() === "") {
      coreMissing.push(key);
      continue;
    }
    corePresent += 1;

    // 占位符一致
    if (phSet(source) !== phSet(value)) {
      phBad.push({ key, source, value });
    }

    // 反造假：非中文包、且不是英文包本身，不得原样复制英文
    if (locale !== "zh" && locale !== "zh-TW" && locale !== "en") {
      const src = String(source);
      const trimmed = value.trim();
      const hasLatin = /[A-Za-z]/.test(src);
      if (hasLatin && trimmed === src.trim() && !KEEP_EN.has(src.trim())) {
        fake.push({ key, source, value });
      }
    }
    // ru / tr 不得出现 CJK
    if (locale === "ru" || locale === "tr") {
      if (CJK_RE.test(value)) fake.push({ key, source, value, reason: "CJK 字符" });
    }
  }

  const nonCorePresent = Object.keys(table).length - corePresent;
  report.locales[locale] = {
    present: corePresent,
    missing: coreMissing.length,
    nonCorePresent,
    coverage: Number((Object.keys(table).length / report.baseTotalKeyCount).toFixed(4)),
  };

  if (coreMissing.length) {
    errors.push(`${locale}: ${coreMissing.length} 个核心键缺失/为空: ${coreMissing.slice(0, 12).join(", ")}`);
  }
  if (phBad.length) {
    errors.push(`${locale}: 占位符不一致 ${phBad.length} 处: ${phBad.slice(0, 6).map((x) => x.key).join(", ")}`);
  }
  if (fake.length) {
    errors.push(`${locale}: 疑似造假译文 ${fake.length} 处: ${fake.slice(0, 6).map((x) => `${x.key}→${x.value}`).join(", ")}`);
  }
}

if (errors.length) report.checks.coreCoverage = "fail";
// 上面把三类错误合并收集；按类别复核标记。
const anyPlaceholder = errors.some((e) => e.includes("占位符不一致"));
const anyFake = errors.some((e) => e.includes("造假译文"));
if (anyPlaceholder) report.checks.placeholderParity = "fail";
if (anyFake) report.checks.antiFake = "fail";

fs.mkdirSync(path.dirname(REPORT_PATH), { recursive: true });
fs.writeFileSync(REPORT_PATH, JSON.stringify(report, null, 2));

if (errors.length) {
  console.error("✗ i18n 一致性门禁失败：");
  for (const e of errors) console.error("  - " + e);
  console.error(`\n覆盖率报告：${path.relative(root, REPORT_PATH)}`);
  process.exit(1);
}

console.log(`✓ i18n 一致性门禁通过：核心键 ${coreKeys.length} / 8 语言包 100% 覆盖，占位符一致，无造假译文。`);
console.log(`  基础英文总键数：${report.baseTotalKeyCount}；覆盖率报告：${path.relative(root, REPORT_PATH)}`);
for (const locale of LOCALES) {
  const r = report.locales[locale];
  console.log(`  ${locale}: 核心 ${r.present}/${coreKeys.length}，词包总键 ${r.nonCorePresent + r.present}，覆盖率 ${(r.coverage * 100).toFixed(1)}%`);
}
