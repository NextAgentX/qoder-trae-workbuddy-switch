/* C2/C3 路由观测看板 + 选号归因原型断言（2026-12）。
 *
 * 两条验收判据：
 *  1. 看板数值由请求日志复算；无样本时比率 / 延迟一律显示「—」，不回落 0。
 *  2. 请求详情展示「为什么是这个号 / 排除了谁」：选中候选 + 被排除候选逐条带原因。
 *
 * 用法：
 *   NODE_PATH=<managed workspace>/node_modules node docs/prototype/verify-route-observability.cjs
 *
 * 与 `verify-usage-window.cjs` 同款 jsdom harness；拆分形态（index.html）与单文件
 * （buddy-switch-prototype.html）各跑一遍。
 */
const path = require("path");
const fs = require("fs");
const os = require("os");
const { JSDOM, VirtualConsole } = require("jsdom");

const BASE = __dirname;
const results = [];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const MUT = (process.argv.find((a) => a.startsWith("--mutate")) || "").replace("--mutate", "").replace(/^=/, "");
const MUTATIONS = {
  attribution: {
    desc: "选号归因明细被移除（选中 / 排除清单不再渲染）",
    file: "demo-app.js",
    from: '      const detail = `<tr class="krow-detail-row"><td colspan="${colCount}">',
    to: '      const detail = ""; /* MUTATED: 归因明细被移除 */',
  },
  dash: {
    desc: "看板被移除（请求日志上方不再有路由观测块）",
    file: "demo-app.js",
    from: "main = `${routeDashboardHtml(g.logs)}<div class=\"tbl-wrap\">",
    to: 'main = `<div class="tbl-wrap"> /* MUTATED: 看板被移除 */',
  },
};

let DIR = BASE;
if (MUT) {
  if (!MUTATIONS[MUT]) {
    console.error("未知变异：" + MUT + "（可选 " + Object.keys(MUTATIONS).join(" / ") + "）");
    process.exit(2);
  }
  const m = MUTATIONS[MUT];
  DIR = fs.mkdtempSync(path.join(os.tmpdir(), "bsuw-"));
  for (const f of fs.readdirSync(BASE)) fs.copyFileSync(path.join(BASE, f), path.join(DIR, f));
  const p = path.join(DIR, m.file);
  const src = fs.readFileSync(p, "utf8");
  if (!src.includes(m.from)) {
    console.error("变异注入失败：锚点不匹配 → " + m.from.slice(0, 60));
    process.exit(2);
  }
  fs.writeFileSync(p, src.replace(m.from, m.to));
  console.log(`【变异注入】${m.desc}\n`);
}

function check(name, fn) {
  try {
    const r = fn();
    results.push({ name, ok: r !== false, detail: r === true || r === undefined ? "" : String(r) });
  } catch (e) {
    results.push({ name, ok: false, detail: e.message });
  }
}

async function boot(htmlFile) {
  const errors = [];
  const vc = new VirtualConsole();
  vc.on("jsdomError", (e) => errors.push(String(e && e.message ? e.message : e)));
  const file = path.join(DIR, htmlFile);
  const dom = await JSDOM.fromFile(file, {
    runScripts: "dangerously",
    resources: "usable",
    pretendToBeVisual: true,
    virtualConsole: vc,
    url: "file://" + file.replace(/\\/g, "/") + "?hint=0",
  });
  await new Promise((r) => dom.window.addEventListener("load", r));
  await sleep(150);
  dom.__errors = errors;
  return dom;
}

const $ = (w, s) => w.document.querySelector(s);
const $$ = (w, s) => [...w.document.querySelectorAll(s)];

async function runForm(htmlFile, label) {
  const dom = await boot(htmlFile);
  const w = dom.window;

  check(`${label}：脚本零异常加载`, () => {
    if (dom.__errors.length) throw new Error(dom.__errors.slice(0, 2).join(" | "));
    return true;
  });

  /* 进入网关 → 请求日志分区。 */
  w.document.querySelector('[data-act="nav|gateway"]')?.click();
  await sleep(60);
  w.document.querySelector('[data-act="gw-sub|logs"]')?.click();
  await sleep(60);

  check(`${label}：C3 看板块渲染（路由观测 + 四个指标格）`, () => {
    const text = w.document.body.textContent;
    if (!text.includes("路由观测")) throw new Error("看板标题「路由观测」缺失");
    for (const tile of ["成功率", "换号占比", "首字节 P50", "样本数"]) {
      if (!text.includes(tile)) throw new Error(`指标格缺失：${tile}`);
    }
    return true;
  });

  check(`${label}：C2 归因明细展示选中号与排除原因`, () => {
    const text = w.document.body.textContent;
    if (!text.includes("选号归因")) throw new Error("归因区块标题缺失");
    if (!text.includes("jackey")) throw new Error("选中候选 jackey 未展示");
    if (!text.includes("qa-bot") || !text.includes("余额为 0")) throw new Error("排除项 qa-bot / 原因缺失");
    if (!text.includes("team-shared") || !text.includes("冷却中")) throw new Error("排除项 team-shared / 原因缺失");
    return true;
  });

  check(`${label}：无样本时看板比率 / 延迟显示「—」，不回落 0`, () => {
    const html = w.eval("routeDashboardHtml([])");
    if (!html.includes("—")) throw new Error("空样本未显示「—」：" + html.slice(0, 120));
    if (/0\.0%/.test(html)) throw new Error("空样本比率被回落成 0.0%");
    return true;
  });

  w.close();
}

(async () => {
  await runForm("index.html", "拆分形态");
  await runForm("buddy-switch-prototype.html", "单文件");

  const pass = results.filter((r) => r.ok).length;
  const fail = results.length - pass;
  for (const r of results) {
    console.log(`${r.ok ? "  ok  " : " FAIL "} ${r.name}${r.detail && !r.ok ? "  → " + r.detail : ""}`);
  }
  console.log(`\n${pass} passed / ${fail} failed`);

  if (MUT) {
    console.log(fail > 0 ? "\n变异测试通过：断言在缺陷下确实变红。" : "\n变异测试失败：断言空转，注入缺陷后仍全绿。");
    process.exit(fail > 0 ? 0 : 1);
  }
  process.exit(fail === 0 ? 0 : 1);
})().catch((e) => {
  console.error("验证脚本自身异常：", e);
  process.exit(3);
});
