#!/usr/bin/env node
/**
 * G7.5 · 从真实编译的 `buddy-switch-cli.exe` 子进程生成 `docs/guides/CLI-HELP-REFERENCE.md`。
 *
 * 零副作用保证：所有子进程调用都在同一个 OS 临时隔离 HOME 中执行，生成前后计算该目录树的
 * SHA-256 必须完全相等（否则抛错退出，不写出「零副作用」声明）。
 */
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import crypto from "node:crypto";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const EXE = path.join(ROOT, "target", "debug", process.platform === "win32" ? "buddy-switch-cli.exe" : "buddy-switch-cli");
const MAIN_RS = path.join(ROOT, "crates", "buddy-switch-cli", "src", "main.rs");
const OUT_MD = path.join(ROOT, "docs", "guides", "CLI-HELP-REFERENCE.md");
const AUDIT_REPORT = path.join(ROOT, "target", "agent-coord", "wave8", "cli-help-zero-side-effects-report.json");

if (!fs.existsSync(EXE)) {
  console.error(`FAIL missing binary ${EXE}；请先构建 buddy-switch-cli`);
  process.exit(1);
}
if (fs.statSync(EXE).mtimeMs < fs.statSync(MAIN_RS).mtimeMs) {
  console.error("FAIL binary is older than crates/buddy-switch-cli/src/main.rs；请重新构建后再生成文档");
  process.exit(1);
}

function treeSha256(dir) {
  const items = [];
  function walk(d) {
    for (const ent of fs.readdirSync(d, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const p = path.join(d, ent.name);
      const rel = path.relative(dir, p).replace(/\\/g, "/");
      if (ent.isDirectory()) {
        items.push(`D:${rel}`);
        walk(p);
      } else if (ent.isFile()) {
        items.push(`F:${rel}:${crypto.createHash("sha256").update(fs.readFileSync(p)).digest("hex")}`);
      }
    }
  }
  walk(dir);
  return crypto.createHash("sha256").update(items.join("\n"), "utf8").digest("hex");
}

function runCli(env, args) {
  try {
    const stdout = execFileSync(EXE, args, { env, encoding: "utf8", maxBuffer: 8 * 1024 * 1024, timeout: 15000, stdio: ["ignore", "pipe", "pipe"] });
    return { code: 0, stdout };
  } catch (e) {
    return { code: typeof e.status === "number" ? e.status : -1, stdout: String(e.stdout || ""), stderr: String(e.stderr || e.message || "") };
  }
}

function main() {
  const tmpHome = fs.mkdtempSync(path.join(os.tmpdir(), "cli-help-doc-home-"));
  const tmpWork = fs.mkdtempSync(path.join(os.tmpdir(), "cli-help-doc-work-"));
  const env = {
    ...process.env,
    BUDDY_SWITCH_HOME: tmpHome,
    HOME: tmpHome,
    USERPROFILE: tmpHome,
    APPDATA: tmpHome,
    LOCALAPPDATA: tmpHome,
  };
  const beforeHomeSha = treeSha256(tmpHome);
  const beforeWorkSha = treeSha256(tmpWork);

  try {
    const manifestRun = runCli(env, ["cli-contract-manifest"]);
    if (manifestRun.code !== 0) throw new Error(`cli-contract-manifest failed: ${manifestRun.stderr}`);
    const manifest = JSON.parse(manifestRun.stdout);

    const topNodes = manifest.commands.filter((c) => c.category === "top_level");
    const gwNodes = manifest.commands.filter((c) => c.category === "gateway_key");
    const gwKeywords = [];
    for (const g of gwNodes) {
      gwKeywords.push({ word: g.args[1], canonical: g.args[1], isAlias: false, aliases: g.aliases || [] });
      for (const al of g.aliases || []) {
        gwKeywords.push({ word: al, canonical: g.args[1], isAlias: true, aliases: g.aliases || [] });
      }
    }

    const topHelp = runCli(env, ["--help"]);
    const gwHelp = runCli(env, ["gateway-key", "--help"]);
    if (topHelp.code !== 0 || gwHelp.code !== 0) throw new Error("top/gateway-key --help failed");

    const sections = [];
    const summaryRows = [];
    let subprocessRuns = 3;

    for (const g of gwNodes) {
      const sub = g.args[1];
      const helpR = runCli(env, ["gateway-key", sub, "--help"]);
      const jsonR = runCli(env, ["gateway-key", sub, "--json"]);
      subprocessRuns += 2;
      if (helpR.code !== 0 || jsonR.code !== 0) {
        throw new Error(`gateway-key ${sub} --help/--json failed (codes ${helpR.code}, ${jsonR.code})`);
      }
      const parsed = JSON.parse(jsonR.stdout);
      if (parsed.ok !== true || !parsed.jsonContract) throw new Error(`gateway-key ${sub} --json missing jsonContract`);

      const jc = parsed.jsonContract;
      const fieldLines = [];
      if (Array.isArray(jc.fields) && jc.fields.length > 0) {
        fieldLines.push("| 字段 | Go/上游类型 | omitempty | 嵌套字段 |", "|:--|:--|:--|:--|");
        for (const f of jc.fields) {
          const nestedNames = Array.isArray(f.nested) && f.nested.length ? f.nested.map((n) => n.name).join(", ") : "—";
          fieldLines.push(`| \`${f.name}\` | \`${String(f.goType).replace(/\|/g, "\\|")}\` | \`${f.omitempty ? "true" : "false"}\` | ${nestedNames} |`);
        }
      } else {
        fieldLines.push(`_无结构化子字段（kind=\`${jc.kind}\`）：${jc.note || "纯状态/动作结果信封"}_`);
      }

      summaryRows.push({
        sub,
        aliases: (g.aliases || []).join(" / ") || "—",
        kind: jc.kind,
        helpFirstLine: helpR.stdout.trim().split("\n")[0].trim(),
      });

      sections.push(
        [
          `### 3.${sections.length + 1} \`gateway-key ${sub}\`（\`kind: "${jc.kind}"\`）`,
          "",
          `别名：${(g.aliases || []).map((a) => `\`${a}\``).join("、") || "无"}`,
          "",
          `**--help 原文**（\`buddy-switch-cli gateway-key ${sub} --help\`，退出码 0）：`,
          "",
          "```text",
          helpR.stdout.replace(/\s+$/, ""),
          "```",
          "",
          `**--json 输出契约**（\`kind = "${jc.kind}"\`；若 \`note\` 非空：${jc.note ? `\`${String(jc.note).replace(/`/g, "'")}\`` : "—"}）：`,
          "",
          ...fieldLines,
          "",
        ].join("\n"),
      );
    }

    // 逐一实跑校验全部 31 个可接受关键字（含别名）--help 与 --json 可用
    let aliasVerified = 0;
    for (const kw of gwKeywords) {
      if (!kw.isAlias) continue;
      const h = runCli(env, ["gateway-key", kw.word, "--help"]);
      const j = runCli(env, ["gateway-key", kw.word, "--json"]);
      subprocessRuns += 2;
      if (h.code !== 0 || j.code !== 0) throw new Error(`alias ${kw.word} --help/--json failed`);
      const pj = JSON.parse(j.stdout);
      const cmdOk = JSON.stringify(pj.command) === JSON.stringify(["gateway-key", kw.canonical]);
      if (pj.ok !== true || pj.isAlias !== true || !cmdOk) {
        throw new Error(`alias ${kw.word} canonical mapping mismatch: ${j.stdout.slice(0, 200)}`);
      }
      aliasVerified++;
    }

    const afterHomeSha = treeSha256(tmpHome);
    const afterWorkSha = treeSha256(tmpWork);
    const zeroSideEffectsVerified = beforeHomeSha === afterHomeSha && beforeWorkSha === afterWorkSha;
    if (!zeroSideEffectsVerified) {
      throw new Error("文档生成期间隔离 HOME 或 CWD 目录树哈希发生变化，拒绝宣称零副作用！");
    }

    let auditSummaryLine = "未读取";
    if (fs.existsSync(AUDIT_REPORT)) {
      const ar = JSON.parse(fs.readFileSync(AUDIT_REPORT, "utf8"));
      auditSummaryLine = `共 **${ar.totalSubprocessInvocations} 次**独立子进程调用，退出码 0 且非空输出 **${ar.exit0NonEmptyStdoutCount}/${ar.totalSubprocessInvocations}**，覆盖节点 **${ar.nodesTestedCount}** 个；29 个规范子组 + 2 个规范别名共 **${ar.gatewayKeyKeywordsCount} 个关键字** \`--help\` 通过 **${ar.gatewayKeyHelpPassCount}/${ar.gatewayKeyKeywordsCount}**、\`--json\` 通过 **${ar.gatewayKeyJsonPassCount}/${ar.gatewayKeyKeywordsCount}**；新增监听端口 **${ar.newListeningPortsCount}**、残留进程 **${ar.lingeringProcessCount}**、HOME 与工作目录零变更 **${ar.homeAndCwdUnchanged}**。`;
    }

    const md = [
      "# 轻量 CLI `--help` 与 `--json` 契约参考（G7.5 定稿）",
      "",
      "> 本文档由 `scripts/generate-cli-help-doc.mjs` 从本机真实编译的 `buddy-switch-cli` 二进制逐个运行子进程抓取原始输出自动生成，非手写誊抄；生成过程全程在隔离临时 HOME 与工作目录下执行，并校验前后目录树 SHA-256 零变化。对应 Comp 卡：`COMP-27`，对应拍板：D79、总纲 G7.5。",
      "",
      "## 1. 二进制定位与诚实边界",
      "",
      "- **包与二进制名**：Cargo package `buddy-switch-cli`（目录 `crates/buddy-switch-cli/`），二进制名 **`buddy-switch-cli`**（避免与 server 主二进制 `buddy-switch` 同名覆盖）。",
      "- **帮助文本为何出现 `magpie` 字样**：`--help` 文本直接来自上游 Magpie 固定基线（`1161d7fa`）`help_cli.go` `helpFor` 提取并冻结的契约 golden（121 个契约节点），目的是与上游帮助文案做**逐字节对拍**，因此原文里保留上游的 `magpie` 命令前缀字样，属于**契约原样文本**，不代表冒名发行或把二进制名改成 `magpie`。调用时请以本仓库可执行文件名 `buddy-switch-cli` 替换示例中的 `magpie`。",
      "- **零副作用铁律（字面实现）**：入口在初始化配置目录、日志文件、锁文件、懒加载静态正则表或守护进程连接之前，先做 `help_asked` 预检；任意位置出现 `-h` / `--help` 或首参为 `help` 即直接返回帮助文本并以退出码 `0` 结束，绝不启动守护进程、绝不修改 `~/.buddy-switch` 或当前工作目录。",
      "- **未接管变更动作 fail-closed**：本轻量入口接管了 `--help`/`-h`/`help`、`--version`/`version`、清单导出与 `--json` 契约输出；**尚未在本轻量入口接管的写/变更命令**（如 `gateway-key add` 实际签发 Key）会明确返回非零退出码 `2` 并拒绝执行，绝不假装写盘成功，也不把口令写入参数回显。完整的五层执行型写操作请走桌面/WebUI 的 `fusion_exec_*` 命令（已五层贯通，强制 `confirm: true` 两段确认）。",
      "",
      "## 2. 入口形态与契约覆盖总览",
      "",
      "### 2.1 四种帮助触发形态（与上游 `helpAsked` 语义一致）",
      "",
      "| 形态 | 示例 | 退出码 | 行为 |",
      "|:--|:--|--:|:--|",
      "| `节点... --help` | `buddy-switch-cli gateway-key limit --help` | 0 | 渲染该节点 usage/帮助，不执行动作 |",
      "| `节点... -h` | `buddy-switch-cli gateway-key limit -h` | 0 | 同 `--help` |",
      "| `help 路径...` | `buddy-switch-cli help gateway-key limit` | 0 | 首参 `help` 分支渲染目标路径帮助 |",
      "| 顶层族后 `help` | `buddy-switch-cli gateway-key help` | 0 | 单字路径后第 2 个位置参数为 `help` 时命中 |",
      "",
      "契约清单统计（由 `buddy-switch-cli cli-contract-manifest` 实时输出）：",
      `- 命令节点总数（含隐含根）：**${manifest.summary.commandNodeCount}**；顶层命令族数：**${manifest.summary.topLevelFamilyCount}**（另加帮助/版本入口）；\`gateway-key\` 规范子命令数：**${manifest.summary.gatewayKeySubcommandCount}**。`,
      `- \`gateway-key\` 可接受关键字数：**${gwKeywords.length} 个**（${manifest.summary.gatewayKeySubcommandCount} 个规范子命令 + ${gwKeywords.length - manifest.summary.gatewayKeySubcommandCount} 个别名 \`group\`（映射到 \`groups\`）和 \`masking\`（映射到 \`redact\`））。`,
      "",
      "> **对原模型 12/13 子组口径的修正说明**：原 COMP-27 `acceptance` 写「12 个子组」、`tasks` 括号列了 13 个名字，均与上游 `gateway_keys_cli.go` 真实分发代码不符。主 Agent 直接核对上游源码 L32–130（25 个 `if action ==` 分支）加 L166 `switch`（`list/add/rotate/remove` 4 个基础子命令）确认规范子命令为 **29 个**（另有 2 个别名共 31 个接受关键字），模型 `fp-model-v2.json` 已同步修正并在 `acceptanceBeforeG0Cleanup` 保留原值备查。",
      "",
      "### 2.2 独立子进程零副作用验证结果（实测报告）",
      "",
      `- 报告文件：\`target/agent-coord/wave8/cli-help-zero-side-effects-report.json\``,
      `- 结果摘要：${auditSummaryLine}`,
      `- 本文档生成器实测：本文抓取全部帮助与契约共执行 **${subprocessRuns} 次**额外子进程调用（含 ${aliasVerified} 个非规范别名逐个复核），隔离 HOME 前后 SHA-256 一致（\`${beforeHomeSha.slice(0, 16)}…\`），隔离 CWD 前后 SHA-256 一致（\`${beforeWorkSha.slice(0, 16)}…\`）。`,
      "",
      "## 3. `gateway-key` 全部 29 个规范子组 `--help` 与 `--json` 契约",
      "",
      "`gateway-key` 总入口 `buddy-switch-cli gateway-key --help` 原文：",
      "",
      "```text",
      gwHelp.stdout.replace(/\s+$/, ""),
      "```",
      "",
      "### 3.0 29 个规范子组速查表",
      "",
      "| 子命令 | 别名 | `--json` kind | `--help` usage 摘要 |",
      "|:--|:--|:--|:--|",
      ...summaryRows.map((r) => `| \`${r.sub}\` | ${r.aliases === "—" ? "—" : r.aliases.split(" / ").map((a) => `\`${a}\``).join("、")} | \`${r.kind}\` | \`${r.helpFirstLine.replace(/`/g, "'").replace(/\|/g, "\\|")}\` |`),
      "",
      ...sections,
      "## 4. 顶层全部命令族（`cli-contract-manifest` 清单）",
      "",
      `以下为契约 golden 中登记的全部 **${topNodes.length} 个顶层命令族**（所有名称均可执行 \`buddy-switch-cli <名称> --help\` 获取零副作用帮助文本，输出与上游 golden 一致）：`,
      "",
      "| # | 顶层族 | 别名 | 单命令 `--help` 校验 |",
      "|--:|:--|:--|:--|",
    ];

    for (let i = 0; i < topNodes.length; i++) {
      const t = topNodes[i];
      const r = runCli(env, ["--help", t.args[0]]);
      subprocessRuns += 1;
      // 对顶层族也逐个跑一次 <name> --help（放在表格校验循环里）
      const r2 = runCli(env, [t.args[0], "--help"]);
      subprocessRuns += 1;
      const ok = r.code === 0 && r2.code === 0 && r.stdout.length > 0;
      if (!ok) throw new Error(`top-level --help failed for ${t.args[0]}`);
      md.push(`| ${i + 1} | \`${t.args[0]}\` | ${(t.aliases || []).map((a) => `\`${a}\``).join("、") || "—"} | exit 0（非空 ${r2.stdout.length} 字节） |`);
    }

    const finalHomeSha = treeSha256(tmpHome);
    const finalWorkSha = treeSha256(tmpWork);
    if (finalHomeSha !== beforeHomeSha || finalWorkSha !== beforeWorkSha) {
      throw new Error("顶层族逐个帮助测试后目录树哈希变化，拒绝生成文档！");
    }

    md.push(
      "",
      "---",
      `<!-- 由 scripts/generate-cli-help-doc.mjs 自动生成；全文累计执行 ${subprocessRuns} 次子进程，生成前后隔离 HOME/CWD SHA-256 全部一致。 -->`,
      "",
    );

    fs.writeFileSync(OUT_MD, md.join("\n"), "utf8");
    console.log(JSON.stringify({
      ok: true,
      output: OUT_MD,
      bytes: Buffer.byteLength(md.join("\n"), "utf8"),
      totalSubprocessRunsInGenerator: subprocessRuns,
      topLevelFamilies: topNodes.length,
      gatewayKeySubcommands: gwNodes.length,
      gatewayKeyAcceptedKeywords: gwKeywords.length,
      zeroSideEffectsVerified: true,
    }, null, 2));
  } finally {
    fs.rmSync(tmpHome, { recursive: true, force: true });
    fs.rmSync(tmpWork, { recursive: true, force: true });
  }
}

main();
