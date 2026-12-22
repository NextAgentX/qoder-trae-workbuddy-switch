#!/usr/bin/env node
"use strict";

// 「每页 / 每组件主按钮唯一」静态门禁（零依赖，仅用 Node 标准库）。
//
// 背景：A1-19 指出「每页 .btn.primary ≤ 1」此前只靠人工约束，scripts 下无 v4 检查。
// 本脚本只做**启发式静态扫描**，不解析完整 TSX AST：
//
//   1. 扫描 src/v4/**/*.tsx（排除 __tests__ 与 *.test.tsx），统计原生 <button> 中
//      className 同时含 `btn` 与 `primary` 两个类 token 的主按钮（兼容 `btn sm primary`
//      这类类名顺序 / 附加类，以及模板字符串里的条件 primary）。
//   2. 白名单（不参与「多主按钮」拦截）：
//        - 位于 V4Drawer / DrawerFoot / Drawer / Modal / Dialog / AlertDialog 等抽屉、
//          模态组件子树内（含其 footer）；
//        - 或按钮标签 / 紧邻上一行带 `primary-ok` 标记（如 `// primary-ok: modal-footer`
//          或互斥 tab / 空态的人工登记）。
//   3. 对非白名单主按钮按「最近的顶层组件函数」分组：
//        - 组内仅 1 个：通过；
//        - 组内 ≥2 且在**同一个操作容器**（同一 footer / toolbar / card-head /
//          actions 行）内、且全部没有互斥条件证据：报 ERROR，退出码 1（两个主按钮
//          挤在同一操作行，属真实视觉/交互缺陷）；
//        - 其余组内 ≥2（跨卡片 / 跨容器，或至少 1 个处于 `{cond && ...}` /
//          `{cond ? ... : ...}` 条件分支）：报 WARN 列出供人工确认，不阻断基线
//          （典型：rules/sim 互斥 tab、showAdd 切换、不同卡片各自的主操作）。
//
// 用法：node scripts/check-primary-buttons.cjs   （npm run check:primary）
// 基线要求：ERROR 数为 0；WARN 组若已在 WARN_EXEMPTIONS 显式登记（file+组件+行锚点+理由），
// 则视为「跨容器 / 互斥分支 / 不同卡片」的已知合法情形放行，目标 0 ERROR / 0 WARN。
// 注意：豁免只作用于 WARN 级（跨容器或有条件分支证据）；同一操作容器内无互斥的多主按钮
// 仍走 ERROR 硬红线并 exit 1，豁免表不会压制真实缺陷。新增未登记的多主按钮组仍会 WARN。

const fs = require("fs");
const path = require("path");

const ROOT = path.resolve(__dirname, "..");
const V4_DIR = path.join(ROOT, "src", "v4");

// 常见小写 HTML/SVG 标签，用于把 JSX 标签和 TS 泛型（如 useState<string>）区分开。
const HTML_TAGS = new Set([
  "button", "div", "span", "section", "header", "footer", "main", "nav", "aside",
  "ul", "ol", "li", "p", "a", "label", "input", "select", "textarea", "form",
  "table", "thead", "tbody", "tr", "td", "th", "svg", "path", "g", "circle",
  "rect", "line", "polyline", "polygon", "br", "img", "h1", "h2", "h3", "h4",
  "b", "small", "em", "strong", "code", "pre", "fragment", "option", "i", "u",
]);

// 抽屉 / 模态容器：其子树内的 primary 视为「模态 footer / 模态内主操作」，放行。
const DRAWER_TAGS = new Set([
  "V4Drawer", "DrawerFoot", "DrawerShell", "Drawer", "Modal", "Dialog",
  "AlertDialog", "V4Modal",
]);

const MARKER = "primary-ok";

function walkTsx(dir, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, ent.name);
    if (ent.isDirectory()) {
      if (ent.name === "__tests__") continue; // 测试不纳入页面门禁
      walkTsx(p, out);
    } else if (/\.tsx$/.test(ent.name) && !/\.test\.tsx$/.test(ent.name)) {
      out.push(p);
    }
  }
  return out;
}

function lineOf(src, idx) {
  return src.slice(0, idx).split("\n").length;
}

/** 从 `<` 起始位置扫描到该开标签的结束 `>`；引号与属性表达式花括号内的 `>` 不计。 */
function scanTagEnd(src, start) {
  let i = start + 1;
  let quote = null;
  let brace = 0;
  while (i < src.length) {
    const c = src[i];
    if (quote) {
      if (c === "\\") { i += 2; continue; }
      if (c === quote) quote = null;
      i += 1;
      continue;
    }
    if (c === '"' || c === "'" || c === "`") { quote = c; i += 1; continue; }
    if (c === "{") brace += 1;
    else if (c === "}") { if (brace > 0) brace -= 1; }
    else if (c === ">" && brace === 0) return i;
    i += 1;
  }
  return -1;
}

/** 若 src[i] 是一个 JSX 开/闭标签，返回 {name,end,closing,selfClosing,tagText}，否则 null。 */
function jsxTagAt(src, i) {
  if (src[i] !== "<") return null;
  const m = /^<(\/?)([A-Za-z][\w.]*)/.exec(src.slice(i, i + 64));
  if (!m) return null;
  const name = m[2];
  const known = /^[A-Z]/.test(name) || name.includes(".") || HTML_TAGS.has(name.toLowerCase());
  if (!known) return null;
  const end = scanTagEnd(src, i);
  if (end === -1) return null;
  const tagText = src.slice(i, end + 1);
  return {
    name,
    end,
    closing: m[1] === "/",
    selfClosing: /\/\s*>$/.test(tagText),
    tagText,
  };
}

/** 取出 <button> 开标签里 className 的原始值（静态字符串或 {...} 表达式）。 */
function extractClassName(tagText) {
  const m = /\bclassName\s*=\s*/.exec(tagText);
  if (!m) return null;
  let i = m.index + m[0].length;
  while (i < tagText.length && /\s/.test(tagText[i])) i += 1;
  const q = tagText[i];
  if (q === '"' || q === "'") {
    let j = i + 1;
    let val = "";
    while (j < tagText.length && tagText[j] !== q) {
      if (tagText[j] === "\\") { val += tagText[j] + tagText[j + 1]; j += 2; }
      else { val += tagText[j]; j += 1; }
    }
    return val;
  }
  if (q === "{") {
    let depth = 1;
    let j = i + 1;
    while (j < tagText.length && depth > 0) {
      if (tagText[j] === "{") depth += 1;
      else if (tagText[j] === "}") depth -= 1;
      j += 1;
    }
    return tagText.slice(i + 1, j - 1);
  }
  return null;
}

/** className 是否构成主按钮：静态串按类 token 精确匹配；表达式（模板/三元）找独立 btn/primary 词。 */
function isPrimaryClass(classValue) {
  if (classValue == null) return false;
  if (!classValue.includes("{")) {
    const tokens = classValue.split(/\s+/);
    return tokens.includes("btn") && tokens.includes("primary");
  }
  // 排除 `btn-primary` / `primary-btn` 这类连字符单类名（本仓约定是两个独立类）。
  if (/btn-primary|primary-btn/.test(classValue)) return false;
  const hasBtn = /(^|[\s"'`{])btn(?=[\s"'`}$]|$)/.test(classValue);
  const hasPrimary = /(^|[\s"'`{])primary(?=[\s"'`}$]|$)/.test(classValue);
  return hasBtn && hasPrimary;
}

/**
 * 判断 offset 处的按钮是否处于某个条件表达式帧内（`{cond && ...}` / `{cond ? ... : ...}`）。
 * 全字符扫描 `{ }` 帧（引号内跳过），同时覆盖 JSX 文本表达式与组件 props 里的
 * `actions={cond ? <button/> : null}`；按钮 offset 之前未闭合的帧若含 `&&` 或三元 `?`
 * 即视为存在互斥条件证据。
 */
function isGuardedByConditional(src, offset) {
  const frames = [];
  let i = 0;
  let quote = null;
  while (i < src.length) {
    const c = src[i];
    if (quote) {
      if (c === "\\") { i += 2; continue; }
      if (c === quote) quote = null;
      i += 1;
      continue;
    }
    if (c === '"' || c === "'" || c === "`") { quote = c; i += 1; continue; }
    if (c === "{") { frames.push({ start: i, end: -1 }); i += 1; continue; }
    if (c === "}") { const f = frames.pop(); if (f) f.end = i; i += 1; continue; }
    i += 1;
  }
  for (const f of frames) {
    if (f.start < offset && (f.end === -1 || offset < f.end)) {
      const prefix = src.slice(f.start + 1, offset);
      if (/&&/.test(prefix)) return true;
      // 三元 `?`，排除可选链 `?.` 与空值合并 `??`。
      if (/(^|[^.?])\?(?!\.)/.test(prefix)) return true;
    }
  }
  return false;
}

/** 按钮标签自身或紧邻上 3 行是否带 primary-ok 人工登记标记。 */
function hasExplicitMarker(btn, lines) {
  const from = Math.max(0, btn.line - 4);
  const windowText = lines.slice(from, btn.line).join("\n") + "\n" + btn.tagText;
  return windowText.includes(MARKER);
}

function inDrawerSubtree(btn) {
  return btn.stack.some(
    (e) => DRAWER_TAGS.has(e.name) || /drawer-foot|modal-footer|drawer-footer/.test(e.tagText),
  );
}

// 操作容器：同一行内并列主按钮才构成「两个主操作抢焦点」的真实缺陷。
const ACTION_CLASS_RE = /(plugin-foot|toolbar|card-head|drawer-foot|modal-footer|card-foot|form-foot|empty-actions|client-empty-actions|actions)/;

/** 取按钮最近的操作容器（footer 标签 / 含操作类名的祖先 / 组件 action(s) 属性）。 */
function findActionContainer(stack) {
  for (let k = stack.length - 1; k >= 0; k -= 1) {
    const e = stack[k];
    if (e.name === "footer") return { key: e.start, label: "footer" };
    if (ACTION_CLASS_RE.test(e.tagText)) return { key: e.start, label: e.name };
    if (/\baction[s]?\s*=/.test(e.tagText)) return { key: e.start, label: `${e.name} action` };
  }
  return null;
}

/** 取按钮最近的顶层组件函数名（function 声明或大写箭头组件），用于组件内分组。 */
function nearestComponent(lines, line1) {
  let name = "<file-top>";
  const re = /^\s*(?:export\s+)?(?:default\s+)?(?:function\s+([A-Z][\w]*)|const\s+([A-Z][\w]*)\s*(?::[^=]+?)?=\s*(?:async\s*)?(?:\([^)]*\)|[A-Za-z_$][\w$]*)\s*=>)/;
  for (let i = 0; i < line1 - 1 && i < lines.length; i += 1) {
    const mm = lines[i].match(re);
    if (mm) name = mm[1] || mm[2];
  }
  return name;
}

/**
 * A1-19 显式 WARN 豁免表：仅登记经人工核实为「运行时互斥 / 跨卡片跨容器 / 冗余入口」的组。
 * 匹配键 = 规范化相对路径 + 最近顶层组件名 + 按钮行号集合（行锚点漂移则豁免不命中，
 * WARN 重新出现，fail-closed 提醒重新登记）。reason 必须写清互斥/分容器证据。
 * 本表**不**影响 sameRowDuplicate 的 ERROR 判定。
 */
const WARN_EXEMPTIONS = [
  {
    file: "src/v4/features/agent-sessions/SessionListPane.tsx",
    comp: "SessionListPane",
    lines: [160, 171],
    reason: "空态/错误态三元链互斥：L160「重试」在 listError 分支，L171「重新扫描」在 sessions.length===0 的 EmptyState 分支，同一时刻只渲染其一。",
  },
  {
    file: "src/v4/features/policies/ConfigProfilePanels.tsx",
    comp: "ConfigProjectSection",
    lines: [228, 251],
    reason: "showAdd 切换互斥：L251「新增并绑定项目」受 !showAdd 控制（触发入口），L228「新增并绑定」在 showAdd 表单 plugin-foot 内（提交），二者不同时挂载。",
  },
  {
    file: "src/v4/features/usage/SubscriptionsPanel.tsx",
    comp: "SubscriptionsPanel",
    lines: [169, 192, 300, 512],
    reason: "跨容器/条件表单：L169 卡片头「新增订阅」与 L192 空态 CTA 分处 card-head 与 empty 体（冗余入口、非同一操作行）；L300「保存汇率」与 L512「保存订阅」分属 showFinance/editing 两个互斥条件编辑表单的 toolbar。",
  },
  {
    file: "src/v4/pages/RoutingPage.tsx",
    comp: "RoutingDemoPage",
    lines: [285, 304],
    reason: "跨容器 + tab 互斥：L285「应用到规则」在规则仿真卡片 plugin-foot（单条候选操作），L304「新建规则」在 PageHead actions 且受 routeTab===\"rules\" 控制；不同操作容器、不同 tab 上下文。",
  },
  {
    file: "src/v4/pages/TrustPage.tsx",
    comp: "TrustDemoPage",
    lines: [140, 187],
    reason: "不同卡片各一主按钮：L140「生成脱敏诊断包」属诊断包 section，L187「立即同步」属 E2EE 多设备同步 section，各自独立 card/plugin-foot，非同一操作行抢焦点。",
  },
  {
    file: "src/v4/real/RealTrustPage.tsx",
    comp: "RealTrustPage",
    lines: [78, 119],
    reason: "不同卡片各一主按钮：L78「生成诊断包」在诊断包 card-head，L119「保存 GitHub 配置」在 GitHub 配置 plugin-foot，分属独立 section。",
  },
];

function matchWarnExemption(rel, comp, bs) {
  const actual = bs.map((b) => b.line).sort((a, b) => a - b);
  for (const ex of WARN_EXEMPTIONS) {
    if (ex.file !== rel || ex.comp !== comp) continue;
    if (Array.isArray(ex.lines)) {
      const expected = [...ex.lines].sort((a, b) => a - b);
      if (expected.length !== actual.length || expected.some((n, i) => n !== actual[i])) continue;
    }
    return ex;
  }
  return null;
}

function analyzeFile(file) {
  const src = fs.readFileSync(file, "utf8");
  const lines = src.split(/\r?\n/);
  const buttons = [];
  const stack = [];
  const tagRe = /<(\/?)([A-Za-z][\w.]*)/g;
  let m;
  while ((m = tagRe.exec(src)) !== null) {
    const start = m.index;
    const tag = jsxTagAt(src, start);
    if (!tag) continue;
    if (tag.closing) {
      for (let k = stack.length - 1; k >= 0; k -= 1) {
        if (stack[k].name === tag.name) { stack.length = k; break; }
      }
      continue;
    }
    if (tag.name.toLowerCase() === "button") {
      const cv = extractClassName(tag.tagText);
      if (isPrimaryClass(cv)) {
        const container = findActionContainer(stack);
        buttons.push({
          file,
          line: lineOf(src, start),
          start,
          tagText: tag.tagText,
          stack: stack.map((e) => ({ name: e.name, tagText: e.tagText, start: e.start })),
          containerKey: container ? container.key : null,
          containerLabel: container ? container.label : null,
        });
      }
    }
    if (!tag.selfClosing) stack.push({ name: tag.name, tagText: tag.tagText, start });
  }
  return { src, lines, buttons };
}

function main() {
  const files = walkTsx(V4_DIR);
  const errors = [];
  const warnings = [];
  const exemptedWarnings = [];
  const perFile = [];
  let total = 0;
  let whitelisted = 0;

  for (const file of files) {
    const { src, lines, buttons } = analyzeFile(file);
    if (buttons.length === 0) continue;
    const rel = path.relative(ROOT, file).replace(/\\/g, "/");
    perFile.push({ file: rel, n: buttons.length });
    total += buttons.length;

    const groups = new Map();
    for (const b of buttons) {
      const drawer = inDrawerSubtree(b);
      const marker = hasExplicitMarker(b, lines);
      if (drawer || marker) {
        whitelisted += 1;
        continue;
      }
      b.guarded = isGuardedByConditional(src, b.start);
      const comp = nearestComponent(lines, b.line);
      if (!groups.has(comp)) groups.set(comp, []);
      groups.get(comp).push(b);
    }

    for (const [comp, bs] of groups) {
      if (bs.length < 2) continue;
      // 真缺陷：同一操作容器内 ≥2 个主按钮且全部无互斥条件证据。
      const byContainer = new Map();
      for (const b of bs) {
        if (b.containerKey == null) continue;
        if (!byContainer.has(b.containerKey)) byContainer.set(b.containerKey, []);
        byContainer.get(b.containerKey).push(b);
      }
      let sameRowDuplicate = false;
      for (const list of byContainer.values()) {
        if (list.length >= 2 && list.every((b) => !b.guarded)) sameRowDuplicate = true;
      }
      const payload = { file: rel, comp, bs };
      if (sameRowDuplicate) {
        // ERROR 硬红线：豁免表不参与，真实同操作行无互斥多主按钮仍 exit 1。
        errors.push(payload);
      } else {
        const ex = matchWarnExemption(rel, comp, bs);
        if (ex) exemptedWarnings.push({ payload, ex });
        else warnings.push(payload);
      }
    }
  }

  console.log("== check:primary · src/v4 主按钮静态扫描 ==");
  console.log(`扫描 tsx 文件 ${files.length} 个；主按钮合计 ${total} 个；抽屉/标记白名单 ${whitelisted} 个；非白名单 ${total - whitelisted} 个。`);
  console.log("");
  console.log("各文件主按钮数（含白名单）：");
  for (const { file, n } of perFile.sort((a, b) => a.file.localeCompare(b.file))) {
    console.log(`  ${String(n).padStart(2)}  ${file}`);
  }
  console.log("");

  if (warnings.length > 0) {
    console.log(`WARN · 同组件内 ≥2 个非白名单主按钮，部分处于条件分支（启发式，需人工确认是否运行时互斥）：${warnings.length} 组`);
    for (const w of warnings) {
      console.log(`  - ${w.file} :: ${w.comp}`);
      for (const b of w.bs) {
        console.log(`      L${b.line}  ${b.guarded ? "[条件分支内]" : "[未见互斥条件]"}  容器:${b.containerLabel ?? "跨卡片/无操作行"}`);
      }
    }
    console.log("");
  }

  if (exemptedWarnings.length > 0) {
    console.log(`EXEMPT · 按显式豁免表放行 ${exemptedWarnings.length} 组跨容器/互斥分支 WARN（不影响 ERROR 硬红线）：`);
    for (const { payload, ex } of exemptedWarnings) {
      console.log(`  ~ ${payload.file} :: ${payload.comp}  L${ex.lines.join("/")} — ${ex.reason}`);
    }
    console.log("");
  }

  if (errors.length > 0) {
    console.error(`ERROR · 同组件内 ≥2 个非白名单主按钮且均无互斥条件证据：${errors.length} 组`);
    for (const e of errors) {
      console.error(`  - ${e.file} :: ${e.comp}`);
      for (const b of e.bs) console.error(`      L${b.line}`);
    }
    console.error("处理方式：① 改为互斥 tab / 条件渲染；② 或在确认是模态 footer 时移入 V4Drawer/DrawerFoot；③ 或在按钮旁加 `// primary-ok: <原因>` 登记。");
    process.exit(1);
  }

  console.log(`PASS · 0 ERROR / 0 WARN（${exemptedWarnings.length} 组已知跨容器/互斥分支已按 WARN_EXEMPTIONS 显式放行；新增未登记多主按钮仍会 WARN/ERROR）。`);
}

main();
