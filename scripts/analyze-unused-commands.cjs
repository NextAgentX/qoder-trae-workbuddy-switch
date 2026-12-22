#!/usr/bin/env node
/**
 * A4-05 只读分析：核对 src-tauri 注册命令 vs 前端 call/invoke 直接调用，分类差集。
 *
 * ## 用法
 *   node scripts/analyze-unused-commands.cjs            # 报告打印到 stdout（不写任何文件）
 *   node scripts/analyze-unused-commands.cjs --out <相对/绝对路径.md>
 *                                                       # 额外把 Markdown 报告写到指定文件
 *
 * ## 口径（与 scripts/check-api-contract.cjs 对齐）
 * 1. 注册名：解析 `src-tauri/src/lib.rs` 的 `tauri::generate_handler![ ... ]` 块内
 *    `commands::<name>`（B1/B2 拆分实现到子模块后，lib.rs 仍以 `commands::name` 扁平注册）。
 * 2. 前端语料：`src/lib/api.ts` + 递归扫描 `src/lib/api` 目录下全部 .ts（含 client/ 子目录）+
 *    `src/v4`、`src/pages`、`src/components` 的 .ts/.tsx。
 * 3. 调用提取：`call/httpCall/invoke("literal")` 静态首参；另列首参为变量/模板的动态调用点。
 * 4. 差集分类：
 *    - exempt        桌面专属豁免（运行时从 check-api-contract.cjs 的 ROUTE_EXEMPT_COMMANDS 解析，
 *                    webui 无 server 路由，wrapper 内 isWebui/demo 早退）；
 *    - alias         ALIASES 旧名（前端改调新名，旧注册保留兼容，见 src/lib/api/client.ts）；
 *    - frontend      前端其它层（v4/pages/components）经 call/invoke 直接调用；
 *    - dynamic       字面量出现于前端但非 `call("…")` 静态形态（动态分发，需人工确认）；
 *    - dead          前端源码无任何字面量引用（内部/遗留；**期望为 0**，否则需 owner 确认清理或加注释）。
 *
 * ## 只读保证
 * 本脚本只 `readFileSync` 扫描源码，默认不写盘；仅在显式 `--out` 时写用户指定的报告文件。
 * 退出码恒为 0（分析工具，非门禁）；仅在读取/解析发生致命错误时 exit 1。
 */

const fs = require("fs");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const read = (p) => fs.readFileSync(p, "utf8");
const rel = (abs) => path.relative(ROOT, abs).replace(/\\/g, "/");

function walk(d, exts) {
  const out = [];
  if (!fs.existsSync(d)) return out;
  for (const e of fs.readdirSync(d, { withFileTypes: true })) {
    const full = path.join(d, e.name);
    if (e.isDirectory()) out.push(...walk(full, exts));
    else if (exts.some((x) => e.name.endsWith(x))) out.push(full);
  }
  return out;
}

// 1) lib.rs 注册名（括号配对截取 generate_handler![ ... ] 块，避免误匹配块后代码）。
const libRsPath = path.join(ROOT, "src-tauri", "src", "lib.rs");
const libRs = read(libRsPath);
const registered = [];
{
  const anchor = libRs.indexOf("generate_handler![");
  if (anchor >= 0) {
    const open = libRs.indexOf("[", anchor);
    let depth = 0;
    let end = open;
    for (let i = open; i < libRs.length; i += 1) {
      if (libRs[i] === "[") depth += 1;
      else if (libRs[i] === "]") {
        depth -= 1;
        if (depth === 0) {
          end = i;
          break;
        }
      }
    }
    const block = libRs.slice(open + 1, end);
    for (const m of block.matchAll(/commands::([A-Za-z_][A-Za-z0-9_]*)/g)) registered.push(m[1]);
  }
}
const registeredSet = [...new Set(registered)].sort();

// 2) 前端语料（对齐 check-api-contract.cjs：api.ts + src/lib/api/** + v4/pages/components）。
const apiFiles = [path.join(ROOT, "src", "lib", "api.ts"), ...walk(path.join(ROOT, "src", "lib", "api"), [".ts"])];
const extraDirs = ["src/v4", "src/pages", "src/components"].map((d) => path.join(ROOT, d));
const extraFiles = extraDirs.flatMap((d) => walk(d, [".ts", ".tsx"]));
const allFrontendFiles = [...new Set([...apiFiles, ...extraFiles])].filter((f) => fs.existsSync(f));
const apiCorpus = apiFiles.filter((f) => fs.existsSync(f)).map((f) => read(f)).join("\n");
const allCorpus = allFrontendFiles.map((f) => read(f)).join("\n");

const CALL_RE = /(?<![\w.$])(?:call|httpCall|invoke)\s*(?:<[^(]*?>\s*)?\(\s*["'`]([A-Za-z0-9_]+)["'`]/g;
const extractCalls = (text) => {
  const s = new Set();
  let m;
  while ((m = CALL_RE.exec(text))) s.add(m[1]);
  return s;
};
const calledInApi = extractCalls(apiCorpus);
const calledInFrontend = extractCalls(allCorpus);

// 3) ALIASES（旧名 -> 新名）。ALIASES 定义在 src/lib/api/client.ts（经 apiCorpus 递归聚合解析）。
const aliasAnchor = apiCorpus.indexOf("const ALIASES");
const aliasKeys = new Set();
const aliasMap = new Map();
if (aliasAnchor >= 0) {
  const open = apiCorpus.indexOf("{", aliasAnchor);
  let depth = 0;
  let end = open;
  for (let i = open; i < apiCorpus.length; i += 1) {
    if (apiCorpus[i] === "{") depth += 1;
    else if (apiCorpus[i] === "}") {
      depth -= 1;
      if (depth === 0) {
        end = i;
        break;
      }
    }
  }
  const block = apiCorpus.slice(open, end + 1);
  for (const m of block.matchAll(/([A-Za-z0-9_]+)\s*:\s*"([^"]+)"/g)) {
    aliasKeys.add(m[1]);
    aliasMap.set(m[1], m[2]);
  }
}

// 4) 桌面专属豁免：运行时从门禁脚本 ROUTE_EXEMPT_COMMANDS 解析（单一事实源，防漂移）；
//    解析失败时回退到内置清单（与 check-api-contract.cjs 保持一致）。
const FALLBACK_EXEMPT = [
  "open_permission_settings",
  "check_auth_permission",
  "reveal_app_in_finder",
  "relaunch_app",
  "get_app_prefs",
  "set_app_prefs",
  "get_launch_at_login_enabled",
  "set_launch_at_login_enabled",
  "dedicated_port_status",
];
function parseExemptFromContract() {
  try {
    const gate = read(path.join(ROOT, "scripts", "check-api-contract.cjs"));
    const m = gate.match(/const ROUTE_EXEMPT_COMMANDS\s*=\s*new Set\(\[([\s\S]*?)\]\)/);
    if (!m) return null;
    return new Set([...m[1].matchAll(/"([A-Za-z0-9_]+)"/g)].map((x) => x[1]));
  } catch {
    return null;
  }
}
const EXEMPT = parseExemptFromContract() ?? new Set(FALLBACK_EXEMPT);

// 5) 逐文件字面量出现位置（动态/间接判定）。
const occurrenceFiles = new Map();
for (const f of allFrontendFiles) {
  const txt = read(f);
  for (const cmd of registeredSet) {
    if (new RegExp(`["'\`]${cmd}["'\`]`).test(txt)) {
      if (!occurrenceFiles.has(cmd)) occurrenceFiles.set(cmd, []);
      occurrenceFiles.get(cmd).push(rel(f));
    }
  }
}

const diffApi = registeredSet.filter((c) => !calledInApi.has(c));
const diffFrontend = registeredSet.filter((c) => !calledInFrontend.has(c));

function classify(cmd) {
  if (EXEMPT.has(cmd)) {
    return { cat: "exempt", label: `桌面专属豁免(${EXEMPT.size})`, note: "ROUTE_EXEMPT_COMMANDS：webui 无路由，wrapper 内有 isWebui/demo 早退守卫" };
  }
  if (aliasKeys.has(cmd)) {
    return { cat: "alias", label: "别名(旧名)", note: `ALIASES: ${cmd} → ${aliasMap.get(cmd)}（前端改调新名，旧注册保留兼容）` };
  }
  if (calledInFrontend.has(cmd)) {
    return { cat: "frontend", label: "前端其它层直接调用", note: "在 v4/pages/components 经 call/invoke 调用（不在 src/lib/api 桶）" };
  }
  if (occurrenceFiles.has(cmd)) {
    return { cat: "dynamic", label: "动态/间接引用", note: `字面量出现于 ${occurrenceFiles.get(cmd).slice(0, 3).join(", ")}（非 call(\"…\") 静态形态，需人工确认动态分发）` };
  }
  return { cat: "dead", label: "真未被前端调用(内部/遗留)", note: "前端源码无任何字面量引用；可能为内部/遗留/仅 Rust 侧使用，建议 owner 确认后清理或加注释" };
}

const rows = diffApi.map((cmd) => ({ cmd, ...classify(cmd) }));
const order = { exempt: 0, alias: 1, frontend: 2, dynamic: 3, dead: 4 };
rows.sort((x, y) => order[x.cat] - order[y.cat] || x.cmd.localeCompare(y.cmd));

// 6) 动态调用点（首参非字面量）。
const dynamicSites = [];
const DYN_RE = /(?:call|httpCall|invoke)\s*(?:<[^(]*?>\s*)?\(\s*([^)"'`][\s\S]{0,60}?)(?:,|\))/g;
for (const f of allFrontendFiles) {
  const txt = read(f);
  let m;
  while ((m = DYN_RE.exec(txt))) {
    const arg = m[1].trim();
    if (!arg) continue;
    dynamicSites.push(`${rel(f)}: ${arg.slice(0, 60)}`);
  }
}

const byCat = {};
for (const r of rows) byCat[r.cat] = (byCat[r.cat] || 0) + 1;
// 「真死命令」= 经豁免 / 别名 / 前端直调 / 动态形态排除后仍无任何解释（期望 0）。
const trulyDead = rows.filter((r) => r.cat === "dead").map((r) => r.cmd);
// 附录口径：全前端语料都没有 call/invoke 静态字面量的注册命令（含 ALIASES 旧名，分类见明细表）。
const noStaticCall = diffFrontend.filter((c) => !calledInFrontend.has(c));

// ── 输出 ──────────────────────────────────────────────────────────────────
const summary = {
  registered: registeredSet.length,
  calledInApi: calledInApi.size,
  calledInFrontend: calledInFrontend.size,
  diffApi: diffApi.length,
  diffFrontend: diffFrontend.length,
  exempt: EXEMPT.size,
  alias: aliasKeys.size,
  byCat,
  trulyDead: trulyDead.length,
  noStaticCall: noStaticCall.length,
  dynamicSites: new Set(dynamicSites).size,
};

function buildMarkdown() {
  let md = `# A4-05 未调用命令核对（只读分析）\n\n`;
  md += `- 生成方式：\`node scripts/analyze-unused-commands.cjs\`（只读，不改源码；默认 stdout，\`--out\` 写本文件）\n`;
  md += `- lib.rs \`generate_handler!\` 注册命令数：**${summary.registered}**\n`;
  md += `- \`src/lib/api.ts\` + \`src/lib/api/**\` 中 \`call/httpCall/invoke("…")\` 直接调用去重数：**${summary.calledInApi}**\n`;
  md += `- 含 v4/pages/components 后前端直接调用去重数：**${summary.calledInFrontend}**\n`;
  md += `- 注册但**未被 src/lib/api 桶直接调用**的差集：**${summary.diffApi}**（评审口径 invoke=397 vs call=380 差集来自扫描面/别名/动态形态，见下分类）\n\n`;
  md += `## 分类汇总\n\n`;
  for (const [c, n] of Object.entries(byCat).sort()) md += `- ${c}: **${n}**\n`;
  md += `\n## 差集明细（${rows.length}）\n\n| 命令 | 分类 | 说明 |\n|---|---|---|\n`;
  for (const r of rows) md += `| \`${r.cmd}\` | ${r.label} | ${r.note.replace(/\|/g, "\\|")} |\n`;
  md += `\n## 附：全前端语料（含 v4/pages/components）无 call/invoke 静态字面量的注册命令\n\n`;
  md += `共 **${noStaticCall.length}** 个（多为 ALIASES 旧名；分类以明细表为准）：\n\n`;
  md += noStaticCall.length
    ? noStaticCall.map((c) => `- \`${c}\` — [${classify(c).label}] ${classify(c).note}`).join("\n") + "\n"
    : "（无）\n";
  md += `\n## 附：首参为变量/模板的动态调用点（人工映射别名/动态名）\n\n`;
  md += dynamicSites.length ? [...new Set(dynamicSites)].slice(0, 60).map((s) => `- ${s}`).join("\n") + "\n" : "（未发现明显动态首参）\n";
  return md;
}

function buildStdout() {
  const lines = [];
  lines.push(`A4-05 未调用命令只读分析（root=${ROOT}）`);
  lines.push(`注册=${summary.registered}  api桶调用=${summary.calledInApi}  全前端调用=${summary.calledInFrontend}`);
  lines.push(`差集(api桶)=${summary.diffApi}  差集(全前端)=${summary.diffFrontend}  豁免=${summary.exempt}  ALIASES=${summary.alias}`);
  lines.push(`分类：${Object.entries(byCat).map(([k, v]) => `${k}=${v}`).join(" / ") || "（无差集）"}`);
  lines.push(`真死命令(dead)=${summary.trulyDead}  动态调用点=${summary.dynamicSites}`);
  lines.push("");
  for (const r of rows) lines.push(`  [${r.cat}] ${r.cmd} — ${r.note}`);
  if (trulyDead.length) {
    lines.push("");
    lines.push(`⚠ 真死命令 ${trulyDead.length} 个：${trulyDead.join(", ")}（需 owner 确认）`);
  } else {
    lines.push("✓ 0 真死命令：差集均由桌面豁免 / ALIASES 旧名 / 前端其它层 / 动态形态解释。");
  }
  return lines.join("\n");
}

const outIdx = process.argv.indexOf("--out");
if (outIdx >= 0 && process.argv[outIdx + 1]) {
  const outPath = path.resolve(process.cwd(), process.argv[outIdx + 1]);
  fs.writeFileSync(outPath, buildMarkdown());
  console.log(`wrote ${rel(outPath)}`);
} else {
  console.log(buildStdout());
}
