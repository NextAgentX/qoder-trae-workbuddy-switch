#!/usr/bin/env node
"use strict";

// WS-27：clippy 增量冻结预算检查（零依赖，仅用 Node 标准库）。
//
// 背景：仓库历史 clippy 告警存量大（见 .github/workflows/pr-check.yml 的 rust job
// 「Clippy」step 注释），无法一步清零。本脚本不追求零告警，只保证**不新增**：
//   1. 调用 `cargo clippy -p <crate> --all-targets --message-format=json`；
//   2. 从 stdout 的 JSON message 中筛出 reason=="compiler-message" 且
//      code.code 以 `clippy::` 开头的告警；
//   3. 按 `crate | targetName | targetKind`（如 buddy-switch-core|buddy-switch-core|lib）
//      分组，组内再按 clippy 规则（clippy::xxx）计数；
//   4. 与 scripts/clippy-baseline.json 的同口径计数比较：任一「组+规则」当前计数
//      超过基线即 exit 1，并打印超支桶内的告警明细（文件:行:规则）；全部不超则 exit 0。
//
// 口径说明（为什么按计数而不是按行号指纹）：
//   行号会随代码增删漂移，按 `文件:行:规则` 做精确指纹会把「同一处告警挪了行」误判成新增。
//   按「组 + 规则」计数冻结总量：某规则从 3 条变 4 条才是增量；挪行、改文案不影响预算。
//   基线里消失的组/规则（告警被修掉）不判失败，只在摘要里提示。
//
// 用法：
//   node scripts/check-clippy-budget.cjs                      # 实跑 clippy 并与基线比较（默认 core+gateway）
//   node scripts/check-clippy-budget.cjs --crates buddy-switch-core
//                                                             # 只统计指定 crate（逗号分隔）
//   node scripts/check-clippy-budget.cjs --write-baseline      # 实跑并重新生成 scripts/clippy-baseline.json
//   node scripts/check-clippy-budget.cjs --write-baseline --from-json clippy.json
//                                                             # 离线：从已保存的 cargo JSON 输出生成基线
//   node scripts/check-clippy-budget.cjs --from-json clippy.json
//                                                             # 离线：不调 cargo，直接解析已保存的 JSONL/JSON 数组
//   node scripts/check-clippy-budget.cjs --baseline path/to/baseline.json
//   node scripts/check-clippy-budget.cjs --save-json clippy-raw.json
//                                                             # 实跑时把原始 stdout 落盘，便于离线复跑
//   node scripts/check-clippy-budget.cjs --date 2026-12-18     # 覆盖基线 generatedAt（仅 --write-baseline）
//
// CI 用法见 .github/workflows/pr-check.yml 的 clippy-budget job；该 step 必须
// `env: RUSTFLAGS: ""`，否则 setup-rust-toolchain@v1 注入的 `-D warnings` 会让历史
// 告警直接把 cargo clippy 判成失败，脚本拿不到完整 JSON。

const fs = require("fs");
const path = require("path");
const { execFileSync } = require("child_process");

const ROOT = path.resolve(__dirname, "..");
const DEFAULT_BASELINE = path.join(ROOT, "scripts", "clippy-baseline.json");
const DEFAULT_CRATES = ["buddy-switch-core", "buddy-switch-gateway"];
const SCHEMA_VERSION = 1;

function parseArgs(argv) {
  const opts = {
    writeBaseline: false,
    fromJson: null,
    saveJson: null,
    baseline: DEFAULT_BASELINE,
    crates: DEFAULT_CRATES.slice(),
    date: null,
    help: false,
  };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    const next = () => {
      if (i + 1 >= argv.length) throw new Error(`参数 ${arg} 缺少值`);
      return argv[++i];
    };
    switch (arg) {
      case "--write-baseline":
        opts.writeBaseline = true;
        break;
      case "--from-json":
        opts.fromJson = next();
        break;
      case "--save-json":
        opts.saveJson = next();
        break;
      case "--baseline":
        opts.baseline = next();
        break;
      case "--crates":
        opts.crates = next()
          .split(",")
          .map((s) => s.trim())
          .filter(Boolean);
        if (opts.crates.length === 0) throw new Error("--crates 至少需要一个 crate 名");
        break;
      case "--date":
        opts.date = next();
        break;
      case "-h":
      case "--help":
        opts.help = true;
        break;
      default:
        throw new Error(`未知参数: ${arg}`);
    }
  }
  return opts;
}

function printHelp() {
  console.log(`clippy 增量冻结预算检查

用法:
  node scripts/check-clippy-budget.cjs [--write-baseline] [--from-json <file>]
      [--save-json <file>] [--baseline <file>] [--crates <a,b>] [--date <YYYY-MM-DD>]

默认 crate: ${DEFAULT_CRATES.join(", ")}
默认基线:   scripts/clippy-baseline.json
`);
}

// 调用 cargo clippy，返回 { stdout, cargoExitCode }。
// clippy 仅在有编译错误时非零退出；普通 warning（无 -D warnings）退出码为 0。
function runCargoClippy(crates, saveJson) {
  const args = ["clippy"];
  for (const crate of crates) args.push("-p", crate);
  args.push("--all-targets", "--message-format=json");

  let stdout = "";
  let stderr = "";
  let exitCode = 0;
  try {
    stdout = execFileSync("cargo", args, {
      cwd: ROOT,
      encoding: "utf8",
      maxBuffer: 128 * 1024 * 1024,
      stdio: ["ignore", "pipe", "pipe"],
    });
  } catch (err) {
    // 非零退出（如编译错误 101）时 stdout/stderr 仍可能已产出，先保留再判定。
    stdout = (err.stdout && err.stdout.toString()) || "";
    stderr = (err.stderr && err.stderr.toString()) || "";
    exitCode = err.status || 1;
  }

  if (saveJson) {
    fs.writeFileSync(path.resolve(ROOT, saveJson), stdout, "utf8");
  }
  return { stdout, stderr, exitCode, args };
}

// cargo 目标名把包名里的连字符换成下划线（buddy-switch-core → buddy_switch_core），
// 统一归一化为连字符形式，便于与 -p 参数/基线对照。
function normalizeCrateName(name) {
  return String(name || "unknown").replace(/_/g, "-");
}

// 从 package_id 解析**包名**（注意不是 target 名：集成测试 target 名如
// wb_model_fallback_e2e 属于 buddy-switch-gateway 包，target.name 不能当包名）。
// cargo 1.100 的 package_id 是 URL 形态：
//   path+file:///abs/path/crates/buddy-switch-core#2026.12.171100
//   registry+https://github.com/rust-lang/crates.io-index#serde/1.0.0
// 旧格式 "buddy-switch-core 2026.12.171100 (path+...)" 也兼容；
// git+ 形态不含包名时回退 target.name。
function extractCrateName(packageId, targetName) {
  const pid = packageId ? String(packageId) : "";
  if (pid) {
    if (pid.startsWith("path+file://")) {
      const beforeHash = pid.split("#")[0];
      const m = beforeHash.match(/\/([^/]+)\/?$/);
      if (m) return normalizeCrateName(m[1]);
    } else if (pid.startsWith("registry+")) {
      const afterHash = pid.split("#")[1] || "";
      const name = afterHash.split("/")[0];
      if (name) return normalizeCrateName(name);
    } else if (!pid.includes("://") && !pid.startsWith("git+")) {
      const first = pid.split(" ")[0];
      if (first) return normalizeCrateName(first);
    }
  }
  return normalizeCrateName(targetName || "unknown");
}

// 解析 cargo --message-format=json 的 stdout（JSONL）；也兼容整个文件是 JSON 数组。
// allowedCrates 非空时，只保留属于这些包（连字符/下划线两种写法都接受）的告警。
function parseClippyJsonl(text, allowedCrates) {
  const records = [];
  const allowed = allowedCrates
    ? new Set(allowedCrates.map(normalizeCrateName))
    : null;
  const pushObj = (obj) => {
    if (!obj || obj.reason !== "compiler-message") return;
    const message = obj.message || {};
    const code = message.code && message.code.code;
    if (!code || typeof code !== "string" || !code.startsWith("clippy::")) return;

    const target = obj.target || {};
    const crateName = extractCrateName(obj.package_id, target.name);
    if (allowed && !allowed.has(crateName)) return;
    const targetKind =
      Array.isArray(target.kind) && target.kind.length > 0
        ? target.kind.join("+")
        : "unknown";
    const spans = Array.isArray(message.spans) ? message.spans : [];
    const primary = spans.find((s) => s.is_primary) || spans[0] || {};

    records.push({
      crate: crateName,
      targetName: target.name || crateName,
      targetKind,
      rule: code,
      file: primary.file_name || "<unknown>",
      line: primary.line_start || 0,
      column: primary.column_start || 0,
      message: String(message.message || "").split("\n")[0].trim(),
    });
  };

  const trimmed = text.trim();
  if (trimmed.startsWith("[")) {
    try {
      const arr = JSON.parse(trimmed);
      if (Array.isArray(arr)) {
        for (const obj of arr) pushObj(obj);
        return records;
      }
    } catch {
      // 落到逐行解析
    }
  }

  for (const line of text.split(/\r?\n/)) {
    const t = line.trim();
    if (!t.startsWith("{")) continue;
    let obj;
    try {
      obj = JSON.parse(t);
    } catch {
      continue;
    }
    pushObj(obj);
  }
  return records;
}

// 按 crate|targetName|targetKind 分组，组内按规则计数。
function aggregate(records) {
  const groups = new Map();
  for (const r of records) {
    const key = `${r.crate}|${r.targetName}|${r.targetKind}`;
    if (!groups.has(key)) {
      groups.set(key, {
        key,
        crate: r.crate,
        targetName: r.targetName,
        targetKind: r.targetKind,
        total: 0,
        rules: new Map(),
        records: [],
      });
    }
    const g = groups.get(key);
    g.total += 1;
    g.rules.set(r.rule, (g.rules.get(r.rule) || 0) + 1);
    g.records.push(r);
  }
  return groups;
}

function loadBaseline(file) {
  if (!fs.existsSync(file)) return null;
  return JSON.parse(fs.readFileSync(file, "utf8"));
}

function toolVersion(cmd, args) {
  try {
    return execFileSync(cmd, args, { encoding: "utf8" }).trim();
  } catch {
    return "unknown";
  }
}

function todayLocal() {
  const d = new Date();
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

function writeBaseline(file, records, meta) {
  const groups = aggregate(records);
  const groupObj = {};
  for (const key of [...groups.keys()].sort()) {
    const g = groups.get(key);
    const rules = {};
    for (const rule of [...g.rules.keys()].sort()) {
      rules[rule] = g.rules.get(rule);
    }
    groupObj[key] = {
      crate: g.crate,
      targetName: g.targetName,
      targetKind: g.targetKind,
      total: g.total,
      rules,
    };
  }

  const doc = {
    schemaVersion: SCHEMA_VERSION,
    generatedAt: meta.date,
    generatedBy: "node scripts/check-clippy-budget.cjs --write-baseline",
    command: meta.command,
    rustcVersion: meta.rustc,
    cargoVersion: meta.cargo,
    platform: meta.platform,
    sourceJson: meta.sourceJson || undefined,
    note:
      "clippy 增量冻结基线：groups 按 crate|targetName|targetKind 分组，" +
      "rules 为各 clippy:: 规则告警计数；当前计数 > 基线即超预算。" +
      "行号漂移不影响计数口径（详见脚本头注释）。重新生成：" +
      "node scripts/check-clippy-budget.cjs --write-baseline",
    groups: groupObj,
  };
  fs.writeFileSync(file, JSON.stringify(doc, null, 2) + "\n", "utf8");
  return { groupCount: Object.keys(groupObj).length, total: records.length };
}

// 返回超支桶列表：{ key, group, rule, current, baseline, records }
function compare(groups, baseline) {
  const baseGroups = (baseline && baseline.groups) || {};
  const violations = [];
  for (const [key, g] of groups) {
    const bg = baseGroups[key];
    const baseRules = (bg && bg.rules) || {};
    for (const [rule, count] of g.rules) {
      const baseCount = baseRules[rule] || 0;
      if (count > baseCount) {
        violations.push({
          key,
          group: g,
          rule,
          current: count,
          baseline: baseCount,
          records: g.records.filter((r) => r.rule === rule),
        });
      }
    }
  }
  return violations;
}

function printCheckReport(groups, baseline, violations, crates) {
  const baseGroups = (baseline && baseline.groups) || {};
  const totalCurrent = [...groups.values()].reduce((s, g) => s + g.total, 0);
  const totalBaseline = Object.values(baseGroups).reduce(
    (s, g) => s + (g.total || 0),
    0,
  );

  console.log("clippy 增量预算检查");
  console.log(`  crate: ${crates.join(", ")}`);
  console.log(
    `  基线: ${path.relative(ROOT, baseline.__file || DEFAULT_BASELINE)}` +
      (baseline.generatedAt ? `（generatedAt ${baseline.generatedAt}）` : ""),
  );
  console.log(`  当前 clippy 告警: ${totalCurrent} 条 / ${groups.size} 组；基线合计 ${totalBaseline} 条`);

  for (const [key, g] of [...groups.keys()].sort().map((k) => [k, groups.get(k)])) {
    const bg = baseGroups[key];
    const baseTotal = bg ? bg.total : 0;
    const mark = g.total > baseTotal ? "✗" : "✓";
    console.log(`  ${mark} ${key}: 当前 ${g.total} 条 / 基线 ${baseTotal} 条`);
  }
  for (const key of Object.keys(baseGroups).sort()) {
    if (!groups.has(key)) {
      console.log(`  · ${key}: 基线 ${baseGroups[key].total} 条，本次无告警（减少，不判失败）`);
    }
  }

  if (violations.length > 0) {
    console.log("");
    console.log(`✗ 超预算：${violations.length} 个「组+规则」桶计数超过基线，新增明细如下：`);
    for (const v of violations) {
      console.log(`  [${v.key}] ${v.rule} 当前 ${v.current} > 基线 ${v.baseline}`);
      const shown = v.records.slice(0, 50);
      for (const r of shown) {
        console.log(`    ${r.file}:${r.line}:${r.rule}`);
        if (r.message) console.log(`      └ ${r.message}`);
      }
      if (v.records.length > shown.length) {
        console.log(`    … 其余 ${v.records.length - shown.length} 条略（共 ${v.records.length} 条）`);
      }
    }
    console.log("");
    console.log("未超预算失败：请先消除上述新增 clippy 告警，或在确认存量冻结口径后运行");
    console.log("  node scripts/check-clippy-budget.cjs --write-baseline  更新基线（需在 PR 中说明原因）。");
    return false;
  }

  console.log("");
  console.log("未超预算：所有 crate/target/规则计数均 ≤ 基线。");
  return true;
}

function main() {
  let opts;
  try {
    opts = parseArgs(process.argv.slice(2));
  } catch (err) {
    console.error(`参数错误: ${err.message}`);
    printHelp();
    process.exit(2);
  }
  if (opts.help) {
    printHelp();
    return;
  }

  let rawText;
  if (opts.fromJson) {
    const jsonPath = path.resolve(ROOT, opts.fromJson);
    if (!fs.existsSync(jsonPath)) {
      console.error(`找不到 --from-json 输入文件: ${opts.fromJson}`);
      process.exit(2);
    }
    rawText = fs.readFileSync(jsonPath, "utf8");
  } else {
    const ran = runCargoClippy(opts.crates, opts.saveJson);
    rawText = ran.stdout;
    if (ran.exitCode !== 0) {
      console.error("cargo clippy 执行失败（非预算问题，可能是编译错误），stderr 尾部：");
      console.error(ran.stderr.slice(-4000));
      process.exit(1);
    }
  }

  const records = parseClippyJsonl(rawText, opts.crates);
  const groups = aggregate(records);

  if (opts.writeBaseline) {
    const rustc = toolVersion("rustc", ["--version"]);
    const cargo = toolVersion("cargo", ["--version"]);
    const platform = `${process.platform}-${process.arch}` +
      (opts.fromJson ? " (offline --from-json)" : "");
    // 命令字段始终记录 CI/本地复现用的标准 cargo 命令；离线输入来源放 sourceJson。
    const command = `cargo clippy -p ${opts.crates.join(" -p ")} --all-targets --message-format=json`;
    const out = path.resolve(ROOT, opts.baseline);
    const summary = writeBaseline(out, records, {
      date: opts.date || todayLocal(),
      command,
      rustc,
      cargo,
      platform,
      sourceJson: opts.fromJson || null,
    });
    console.log(`已写入基线 ${path.relative(ROOT, out)}：${summary.groupCount} 个组、${summary.total} 条 clippy 告警`);
    console.log(`  rustc: ${rustc}`);
    console.log(`  cargo: ${cargo}`);
    return;
  }

  const baseline = loadBaseline(opts.baseline);
  if (!baseline) {
    console.error(`找不到基线文件: ${path.relative(ROOT, opts.baseline)}`);
    console.error("请先运行: node scripts/check-clippy-budget.cjs --write-baseline");
    process.exit(2);
  }
  baseline.__file = opts.baseline;

  const violations = compare(groups, baseline);
  if (
    !opts.fromJson &&
    groups.size === 0 &&
    baseline &&
    Object.keys(baseline.groups || {}).length > 0
  ) {
    console.warn(
      "⚠ 本次实跑未解析到任何 clippy 告警但基线非空：cargo 可能复用了缓存诊断" +
        "（未重放 compiler-message），预算结果可能不完整；可 `cargo clean -p <crate>` " +
        "后重跑，或用 --from-json 喂入完整 JSON。",
    );
  }
  const ok = printCheckReport(groups, baseline, violations, opts.crates);
  process.exit(ok ? 0 : 1);
}

main();
