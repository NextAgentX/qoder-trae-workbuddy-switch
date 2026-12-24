#!/usr/bin/env node
/* 原型验收：迭代功能逻辑与交互原型 v16（2026-12-25）· 额度页 3 tab 信息架构
 *
 * 基线：v15（15170 行 / 1.25 MB，109 项验收以 v15 HTML 为基线，见 verify-iteration-2026-12-v15.cjs）。
 * v16 = v15 全文 + 版本锚点迁移 + 4 处 quotaTab 值锚点迁移 + 追加 v16-style.css / v16-layer.js。
 * 本脚本只验 v16 delta + 回归 smoke（不复制 v15 的 109 项 —— 它们测的是 v15 的 4 tab 旧 DOM，已被 v16 有意替换）：
 *   V16-A 版本与自包含：零 jsdom 异常 · data-prototype-version=v16 · title / 侧栏 / 设置页 / 设计说明版本行 · v16 style+layer · __v15 / __v16 句柄
 *   V16-B 3 tab 骨架：额度/用量/成本 · 默认 quota · data-tab · 无页级 KPI 条 · 覆盖条 5 chip · chip 详情展开/收起
 *   V16-C 账本覆盖条随 Agent：Trae（token+gateway）/ 豆包（independent）/ Kimi（0 命中 + 去向）/ 文案逐 kind
 *   V16-D tab 头 KPI：全部→WB 积分 4 卡（小签/数值/单位/截至）· Trae→账号池 4 卡 ·
 *   V16-E 额度 tab：全部（14 天柱图含 2 天未记录 · 今日处方 2 条 + 展开 · 到期日历 7 格 · 余额对账折叠 · 独立账本汇总 3 行）·
 *           WorkBuddy（credit）· 豆包（独立账本卡 + 余额趋势 spark/delta + 最近请求 5 行）· Claude Code（接入型空态 → 去用量）· Kimi（无映射空态 → 网关请求日志）
 *   V16-F 用量 tab：全部（v9 总览 + 账期与成本预估卡 + 账期设置展开 + 底部网关流水折叠 3 平台卡 / Qoder 空态 / 落库日 / 缺日口径）·
 *           WorkBuddy / Trae（网关提示卡 + 近 14 天网关流水账本 4 KPI + 逐日）· 豆包（独立账本提示 → 回额度）· Kimi（空态）
 *   V16-G 成本 tab：3 KPI + 订阅台账 4 行 + 唯一模型定价入口 → 打开 v12 定价抽屉 → 关闭 · 不随 Agent 变化
 *   V16-H tab 值归一：goTab(calendar|overview|quality|subs|?) · 旧动作 quota-tab|overview / quality / subs 归一
 *   V16-I 旧层回归 smoke：__v15 句柄可用（poolState loading→ready、reset）· 其它页（网关/账号/会话/供应商/概览）仍渲染 · 回额度恢复
 *   V16-J 模型校验：__v16.kind / ledgersFor 全 20 Agent 口径（与 quota-ledger.ts 对齐）
 *
 * 运行：node docs/prototype/verify-iteration-2026-12-v16.cjs
 * 退出码：0 全过 / 1 有 FAIL。
 */
const path = require("node:path");
const fs = require("node:fs");
const { JSDOM, VirtualConsole } = require("jsdom");

const FILE = "iteration-2026-12-v16.html";
const results = [];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function check(name, fn) {
  try {
    const detail = await fn();
    results.push({ ok: true, name });
    console.log(`  ok   ${name}${detail ? "  → " + detail : ""}`);
  } catch (error) {
    results.push({ ok: false, name, error: error.message });
    console.log(` FAIL  ${name}  → ${error.message}${process.env.DEBUG_VERIFY ? "\n" + error.stack : ""}`);
  }
}
function expect(cond, message) {
  if (!cond) throw new Error(message);
}

async function boot() {
  const html = fs.readFileSync(path.join(__dirname, FILE), "utf8");
  const errors = [];
  const vc = new VirtualConsole();
  vc.on("jsdomError", (e) => errors.push(String((e && e.message) || e)));
  const dom = new JSDOM(html, {
    runScripts: "dangerously",
    url: "https://proto.local/" + FILE,
    pretendToBeVisual: true,
    virtualConsole: vc
  });
  await sleep(60);
  dom.__errors = errors;
  dom.__source = html;
  return dom;
}

(async () => {
  console.log("\n迭代功能逻辑与交互原型 v16（2026-12）· 额度页 3 tab 信息架构 验收（v16 delta + v15 回归 smoke）\n");
  const dom = await boot();
  const w = dom.window;
  const doc = w.document;
  const txt = (sel) => (sel ? doc.querySelector(sel) : doc.body).textContent.replace(/\s+/g, " ").trim();
  const $ = (sel) => doc.querySelector(sel);
  const $$ = (sel) => Array.from(doc.querySelectorAll(sel));
  const click = (sel) => {
    const el = doc.querySelector(sel);
    if (!el) throw new Error("找不到元素：" + sel);
    el.click();
    return el;
  };
  const nav = (dest) => click(`#sidebar [data-act="nav|${dest}"]`);
  const state = () => w.eval("state");
  const toQuota = () => { w.__v16.reset(); nav("quota"); };
  const pickAgent = (id) => w.__v16.pickAgent(id);
  const tabBody = () => $('[data-role="quota-tab-body"]');
  const kpiTexts = (scope) => $$(`[data-role="quota-tab-kpis"][data-scope="${scope}"] [data-role="quota-tab-kpi"]`).map((e) => e.textContent.replace(/\s+/g, " ").trim());

  /* ===================== V16-A ===================== */
  await check("V16-A 版本与自包含：零 jsdom 异常 · v16 版本锚点 · v16 style/layer · __v15 与 __v16 句柄", () => {
    expect(dom.__errors.length === 0, dom.__errors.slice(0, 2).join(" | ") || "jsdom error");
    expect(doc.body.getAttribute("data-prototype-version") === "v16", "data-prototype-version 应为 v16");
    expect(doc.title.includes("v16") && doc.title.includes("额度页 3 tab") && !doc.title.includes("v15"), "title 未迁移到 v16：" + doc.title);
    expect(txt("#sidebar .brand").includes("v16"), "侧栏品牌未显示 v16");
    expect(txt("#sidebar .ver-row").includes("v16") && txt("#sidebar .ver-row").includes("额度页 3 tab") && !txt("#sidebar .ver-row").includes("v15"), "侧栏版本行应只显示 v16 · 额度页 3 tab：" + txt("#sidebar .ver-row"));
    expect(txt("#sidebar").includes("v16 原型"), "侧栏隐藏版本标识应为 v16 原型");
    expect(dom.__source.includes("v2026.12.25 · v16"), "设置页版本行应迁移到 v2026.12.25 · v16");
    expect(dom.__source.includes('role="menuitem">设计说明 <small>v16</small>'), "命令面板设计说明版本应迁移到 v16");
    expect(dom.__source.includes('<style id="v16-style">') && dom.__source.includes('<script id="v16-layer">') && dom.__source.includes("window.__v16"), "缺少 v16 层（style / layer / __v16）");
    expect(dom.__source.includes("/* ===== v16 层：额度页按 3 个页签"), "缺少 v16 层注释头");
    const markupOnly = dom.__source.replace(/<script[\s\S]*?<\/script>/gi, "");
    expect(!/<script[^>]+src=|<link[^>]+stylesheet|<img[^>]+src=/i.test(markupOnly), "不得引入外链资源");
    expect(w.eval("window.__v16.version") === "v16", "__v16.version 应为 v16");
    expect(w.eval("window.__v15.version") === "v15" && w.eval("window.__v14.version") === "v14" && w.eval("window.__v12.version") === "v12", "v12–v15 旧层句柄应仍在");
    expect(w.eval("window.__v10.agentIds.length") === 20, "v10 应有 20 个 Agent");
    expect(txt("#view h1") === "概览", "默认页应仍为概览");
    return "v16 self-contained · v4–v15 层 + v16 层";
  });

  /* ===================== V16-B ===================== */
  await check("V16-B 额度页 3 tab 骨架：额度 / 用量 / 成本 · 默认「额度」· 无页级 KPI 条 · 覆盖条 5 chip · chip 详情展开/收起", () => {
    nav("quota");
    w.__v16.reset();
    const tabs = $$('[data-role="quota-tabs"] .tabs .tab');
    expect(tabs.length === 3, "应有 3 个 tab，实际 " + tabs.length);
    expect(tabs.map((t) => t.textContent.trim()).join("|") === "额度|用量|成本", "tab 文案应为 额度|用量|成本：" + tabs.map((t) => t.textContent.trim()).join("|"));
    expect(tabs[0].getAttribute("aria-selected") === "true" && tabs[0].getAttribute("data-act") === "quota-tab|quota", "默认应选中「额度」tab");
    expect(w.eval("state.quotaTab") === "quota", "state.quotaTab 默认应为 quota");
    expect(tabBody() && tabBody().getAttribute("data-tab") === "quota", "tab body 应带 data-tab=quota");
    expect(!$('[data-role="quota-kpi-strip"]'), "页级 KPI 条（quota-kpi-strip）应已退役");
    expect(txt("#view h1") === "额度", "页头应为 额度");
    const bar = $('[data-role="quota-coverage-bar"]');
    expect(!!bar, "缺少账本覆盖条");
    const chips = $$('[data-role="quota-ledger-chip"]');
    expect(chips.map((c) => c.getAttribute("data-ledger")).join(",") === "credit,token,session,gateway,independent", "全部 Agent 应命中 5 本账（顺序 credit,token,session,gateway,independent）");
    expect(chips.every((c) => c.getAttribute("data-on") === "true"), "全部 Agent 5 个 chip 都应点亮");
    expect(txt('[data-role="quota-coverage-note"]').includes("各账本由不同数据源产生，不相加"), "覆盖条口径文案不对：" + txt('[data-role="quota-coverage-note"]'));
    expect(txt('[data-role="quota-coverage-bar"]').includes("命中 5 / 5 本"), "覆盖条应显示 命中 5 / 5 本");
    expect(txt('[data-role="quota-coverage-asof"]').includes("数据截至 14:32"), "覆盖条应给 data-as-of 截至时间");
    expect(!$('[data-role="quota-ledger-detail"]'), "chip 详情默认应收起");
    click('[data-role="quota-ledger-chip"][data-ledger="credit"]');
    const detail = $('[data-role="quota-ledger-detail"]');
    expect(!!detail && detail.getAttribute("data-ledger") === "credit", "点 credit chip 应展开 credit 详情");
    const dt = detail.textContent.replace(/\s+/g, " ");
    expect(dt.includes("WB 积分账本") && dt.includes("数据源：get_credit_statistics") && dt.includes("覆盖：WorkBuddy 账号池") && dt.includes("口径：") && dt.includes("单位：积分"), "chip 详情应含 账本名 / 数据源 / 覆盖 / 口径 / 单位：" + dt);
    expect($('[data-role="quota-ledger-chip"][data-ledger="credit"]').getAttribute("aria-expanded") === "true", "展开的 chip aria-expanded 应为 true");
    click('[data-role="quota-ledger-chip"][data-ledger="gateway"]');
    expect($('[data-role="quota-ledger-detail"]').getAttribute("data-ledger") === "gateway", "点另一个 chip 应切换详情到 gateway");
    click('[data-role="quota-ledger-chip"][data-ledger="gateway"]');
    expect(!$('[data-role="quota-ledger-detail"]'), "再点同一 chip 应收起详情");
    click('[data-role="quota-ledger-chip"][data-ledger="session"]');
    expect($('[data-role="quota-ledger-detail"]').getAttribute("data-ledger") === "session", "session chip 详情应可展开");
    click('[data-role="quota-ledger-chip"][data-ledger="session"]');
    return "3 tabs · default quota · 5 chips · detail toggle";
  });

  /* ===================== V16-C ===================== */
  await check("V16-C 账本覆盖条随 Agent：Trae（token+gateway）· Qoder（gateway）· 豆包（independent）· Claude（session）· Kimi（0 命中 + 去向）", () => {
    toQuota();
    pickAgent("trae");
    let chips = $$('[data-role="quota-ledger-chip"]');
    expect(chips.filter((c) => c.getAttribute("data-on") === "true").map((c) => c.getAttribute("data-ledger")).join(",") === "token,gateway", "Trae 应命中 token,gateway");
    expect(txt('[data-role="quota-coverage-note"]').includes("网关流量记在网关流水账本，不进入会话用量账本"), "Trae 口径文案不对：" + txt('[data-role="quota-coverage-note"]'));
    expect(txt('[data-role="quota-coverage-bar"]').includes("命中 2 / 5 本"), "Trae 应显示 命中 2 / 5 本");
    pickAgent("qoder");
    chips = $$('[data-role="quota-ledger-chip"]');
    expect(chips.filter((c) => c.getAttribute("data-on") === "true").map((c) => c.getAttribute("data-ledger")).join(",") === "gateway", "Qoder 应只命中 gateway");
    pickAgent("doubao");
    chips = $$('[data-role="quota-ledger-chip"]');
    expect(chips.filter((c) => c.getAttribute("data-on") === "true").map((c) => c.getAttribute("data-ledger")).join(",") === "independent", "豆包应只命中 independent");
    expect(txt('[data-role="quota-coverage-note"]').includes("独立账本只记录该平台自己的余额，不进统一账本"), "豆包口径文案不对");
    pickAgent("workbuddy");
    chips = $$('[data-role="quota-ledger-chip"]');
    expect(chips.filter((c) => c.getAttribute("data-on") === "true").map((c) => c.getAttribute("data-ledger")).join(",") === "credit,token,gateway", "WorkBuddy 应命中 credit,token,gateway");
    expect(txt('[data-role="quota-coverage-note"]').includes("WorkBuddy 的积分 / Token / 网关流水分属三本账，不相加"), "WorkBuddy 口径文案不对");
    pickAgent("claude");
    chips = $$('[data-role="quota-ledger-chip"]');
    expect(chips.filter((c) => c.getAttribute("data-on") === "true").map((c) => c.getAttribute("data-ledger")).join(",") === "session", "Claude Code 应只命中 session");
    expect(txt('[data-role="quota-coverage-note"]').includes("会话用量账本只统计本机会话日志（USD）"), "Claude Code 口径文案不对");
    pickAgent("kimi");
    chips = $$('[data-role="quota-ledger-chip"]');
    expect(chips.filter((c) => c.getAttribute("data-on") === "true").length === 0, "Kimi 不应命中任何账本");
    expect(txt('[data-role="quota-coverage-note"]').includes("该 Agent 暂未接入用量账本映射"), "无映射 Agent 口径文案不对");
    const none = $('[data-role="quota-ledger-none"]');
    expect(!!none && none.textContent.includes("Kimi") && none.textContent.includes("暂未接入用量账本映射") && none.textContent.includes("网关请求日志"), "无映射 Agent 应给去向提示（不拿别本账凑数）：" + (none ? none.textContent : "缺 quota-ledger-none"));
    expect(txt('[data-role="quota-coverage-bar"]').includes("命中 0 / 5 本"), "Kimi 应显示 命中 0 / 5 本");
    return "trae/qoder/doubao/workbuddy/claude/kimi coverage";
  });

  /* ===================== V16-D ===================== */
  await check("V16-D tab 头 KPI：全部→WB 积分 4 卡（小签 / 数值 / 单位 / 截至）· Trae→账号池 4 卡 · Qoder→账号池 · 豆包无 KPI 条", () => {
    toQuota();
    const all = kpiTexts("quota");
    expect(all.length === 4, "全部 · 额度 tab 应有 4 张 KPI，实际 " + all.length);
    expect(all[0].includes("WB 积分") && all[0].includes("可用积分") && all[0].includes("2,480") && all[0].includes("积分") && all[0].includes("截至 14:32"), "首卡应为 WB 积分 · 可用积分 2,480 · 截至 14:32：" + all[0]);
    expect(all[1].includes("本周期已用") && all[1].includes("1,250"), "第 2 卡应为 本周期已用 1,250：" + all[1]);
    expect(all[2].includes("临期积分") && all[2].includes("920") && all[2].includes("个账号 · 7 天内到期"), "第 3 卡应为 临期积分（qa-bot 800 + trae-trial 120 = 920）· 2 个账号：" + all[2]);
    expect(all[3].includes("下次到期") && all[3].includes("12-28"), "第 4 卡应为 下次到期 12-28：" + all[3]);
    const ledgers = $$('[data-role="quota-tab-kpis"][data-scope="quota"] .qkpi-ledger').map((e) => e.textContent.trim());
    expect(ledgers.join(",") === "WB 积分,WB 积分,WB 积分,WB 积分", "4 张 KPI 小签应都是 WB 积分：" + ledgers.join(","));
    expect(ledgers.join(",").indexOf("WB 积分") >= 0, "小签应带 data-ledger");
    expect($$('[data-role="quota-tab-kpis"][data-scope="quota"] .qkpi-unit').length >= 2, "KPI 应带单位");
    expect($$('[data-role="quota-tab-kpis"][data-scope="quota"] .qkpi-asof').length >= 1, "KPI 应带截至时间");
    pickAgent("trae");
    const trae = kpiTexts("quota");
    expect(trae.length === 4, "Trae 额度 tab 应有 4 张 KPI");
    expect(trae[0].includes("账号池") && trae[0].includes("账号数") && trae[0].includes("3"), "Trae 首卡应是 账号池 · 账号数 3：" + trae[0]);
    expect(trae[1].includes("可用账号") && trae[3].includes("下次到期"), "Trae KPI 应含 可用账号 / 下次到期：" + trae.join(" | "));
    pickAgent("qoder");
    expect(kpiTexts("quota").length === 4 && kpiTexts("quota")[0].includes("账号数"), "Qoder 也应按账号池 4 卡");
    pickAgent("doubao");
    expect(!$('[data-role="quota-tab-kpis"]'), "独立账本型（豆包）不应有 tab 头 KPI 条");
    return "all=WB积分 ×4 · trae/qoder=账号池 ×4 · doubao=none";
  });

  /* ===================== V16-E ===================== */
  await check("V16-E 额度 tab · 全部：W B积分账本（14 天柱图 + 今日处方 + 到期日历 + 余额对账折叠 + 独立账本汇总 3 平台）", () => {
    toQuota();
    const body = tabBody();
    expect(body.getAttribute("data-tab") === "quota" && $('[data-role="quota-ledger-tab"]').getAttribute("data-kind") === "all", "全部 → quota kind=all");
    const chart = $('[data-role="quota-credit-ledger"]');
    expect(!!chart, "缺少 WB 积分账本 · 近 14 天柱图卡");
    const cols = $$('[data-role="quota-credit-ledger"] .q16-bar-col');
    expect(cols.length === 14, "柱图应有 14 天，实际 " + cols.length);
    expect($$('[data-role="quota-credit-ledger"] .q16-bar.missing').length === 2, "12-14 / 12-21 应标为未记录（不补零），实际 missing " + $$('[data-role="quota-credit-ledger"] .q16-bar.missing').length);
    expect(chart.textContent.includes("缺日 = 未记录") && chart.textContent.includes("本地观察") && chart.textContent.includes("官方用量"), "积分账本应写明 缺日=未记录 / 本地观察与官方用量分列");
    expect(chart.textContent.includes("430") && chart.textContent.includes("1,250") && chart.textContent.includes("1,190"), "积分账本应含 近 7 天 430 / 本月已用 1,250 / 官方 1,190");
    /* 今日处方 */
    const rx = $('[data-role="quota-prescription"]');
    expect(!!rx, "缺少今日处方卡");
    const rxItems = $$('[data-role="quota-rx-item"]');
    expect(rxItems.length === 2, "今日处方默认应只出 2 条，实际 " + rxItems.length);
    const toggle = $('[data-role="quota-rx-toggle"]');
    expect(!!toggle && toggle.textContent.includes("展开全部"), "今日处方 >2 条时应给 展开全部 按钮");
    click('[data-role="quota-rx-toggle"]');
    expect($$('[data-role="quota-rx-item"]').length > 2, "点 展开全部 后今日处方应出全部条目：" + $$('[data-role="quota-rx-item"]').length);
    expect(txt('[data-role="quota-rx-toggle"]').includes("收起"), "展开后按钮应变为 收起");
    /* 到期日历 */
    const cal = $('[data-role="quota-expiry-calendar"]');
    expect(!!cal && $$('[data-role="quota-expiry-calendar"] .q16-cal-day').length === 7, "到期日历应有 7 格");
    expect(cal.textContent.includes("12-25") && cal.textContent.includes("12-31") && cal.textContent.includes("800 积分到期") && cal.textContent.includes("续费日"), "到期日历应含 800 积分到期 / 续费日 / 月额度重置");
    /* 余额对账折叠 */
    expect(!!$('[data-role="quota-reconcile-fold"]') && !$('[data-role="quota-reconcile-body"]'), "余额对账默认应收起");
    click('[data-role="quota-reconcile-toggle"]');
    const rec = $('[data-role="quota-reconcile-body"]');
    expect(!!rec && rec.textContent.includes("上游余额") && rec.textContent.includes("2,480 积分") && rec.textContent.includes("1,250 积分") && rec.textContent.includes("1,190 积分") && rec.textContent.includes("+60 积分") && rec.textContent.includes("4.8%"), "对账明细应列 上游余额 / 本地观察 / 官方用量 / 偏差 +60（4.8%）");
    expect(txt('[data-role="quota-reconcile-toggle"]').includes("收起"), "对账展开后按钮应为 收起");
    click('[data-role="quota-reconcile-toggle"]');
    expect(!$('[data-role="quota-reconcile-body"]'), "对账应收起");
    /* 独立账本汇总（全部） */
    const sum = $('[data-role="independent-ledger-card"][data-agent="all"]');
    expect(!!sum, "全部 → 额度 tab 应含独立账本汇总卡（data-agent=all）");
    const sumTxt = sum.textContent.replace(/\s+/g, " ");
    expect(sumTxt.includes("豆包") && sumTxt.includes("Loomy") && sumTxt.includes("小浣熊") && sumTxt.includes("只读汇总"), "独立账本汇总应列 3 平台 + 只读汇总：" + sumTxt);
    expect($$('[data-role="independent-ledger-card"][data-agent="all"] .q16-ext-row').length === 3, "独立账本汇总应有 3 行");
    expect(!$('[data-role="quota-independent-details"]'), "全部汇总不带单平台明细（余额趋势/最近请求）");
    return "chart 14d(2 missing) · rx 2→all · calendar 7 · reconcile fold · ext summary 3";
  });

  await check("V16-E2 额度 tab · WorkBuddy（credit）：WB 积分 4 KPI + 柱图 + 处方 + 日历 + 对账，无独立账本汇总", () => {
    toQuota();
    pickAgent("workbuddy");
    expect($('[data-role="quota-ledger-tab"]').getAttribute("data-kind") === "credit", "WorkBuddy → kind=credit");
    expect(kpiTexts("quota").length === 4 && kpiTexts("quota")[0].includes("2,480"), "WorkBuddy 额度 tab 4 卡且首卡 2,480");
    expect(!!$('[data-role="quota-credit-ledger"]') && !!$('[data-role="quota-prescription"]') && !!$('[data-role="quota-expiry-calendar"]') && !!$('[data-role="quota-reconcile-fold"]'), "WorkBuddy 应含 柱图 / 处方 / 日历 / 对账");
    expect(!$('[data-role="independent-ledger-card"]'), "单平台 WorkBuddy 不应出现独立账本汇总卡");
    return "credit kind · 4 KPI + chart + rx + calendar + reconcile";
  });

  await check("V16-E3 额度 tab · Trae（账号池）：账号余额表（3 账号）+ 4 KPI + 无积分柱图 + 提示 + 今日处方 + 日历", () => {
    toQuota();
    pickAgent("trae");
    const tab = $('[data-role="quota-ledger-tab"]');
    expect(tab.getAttribute("data-kind") === "gateway", "Trae → kind=gateway");
    const acc = $('[data-role="quota-gateway-accounts"]');
    expect(!!acc, "Trae 额度 tab 应含 账号余额卡");
    const table = $('[data-role="quota-gateway-accounts-table"]');
    expect(!!table, "缺少账号余额表");
    const heads = $$('[data-role="quota-gateway-accounts-table"] thead th').map((e) => e.textContent.trim());
    expect(heads.join("|") === "账号|平台|可用余额|临期积分|到期日|状态", "账号余额表表头不对：" + heads.join("|"));
    expect($$('[data-role="quota-gateway-accounts-table"] tbody tr').length === 3, "Trae 账号余额表应有 3 行");
    expect(!$('[data-role="quota-credit-ledger"]'), "Trae 不应有 WB 14 天积分柱图");
    expect(txt('[data-role="quota-ledger-tab"]').includes("没有 WB 积分账本"), "Trae 应有「没有 WB 积分账本」提示");
    expect(txt('[data-role="quota-gateway-accounts"]').includes("不进 WB 积分账本") && txt('[data-role="quota-gateway-accounts"]').includes("不折算 USD"), "账号余额卡应写明 不进 WB 积分账本 / 不折 USD");
    expect(!!$('[data-role="quota-prescription"]') && !!$('[data-role="quota-expiry-calendar"]'), "Trae 应有今日处方与到期日历");
    expect(!$('[data-role="quota-reconcile-fold"]'), "Trae（非 credit）不应有余额对账折叠");
    return "gateway kind · account table 3 rows · no credit chart · rx + calendar";
  });

  await check("V16-E4 额度 tab · 豆包（独立账本）：单账本卡 + 余额趋势（spark / 最早·最新·变化）+ 最近请求表（时间/模型/协议/状态/Token）", () => {
    toQuota();
    pickAgent("doubao");
    expect($('[data-role="quota-ledger-tab"]').getAttribute("data-kind") === "independent", "豆包 → kind=independent");
    const card = $('[data-role="independent-ledger-card"][data-agent="doubao"]');
    expect(!!card, "缺少豆包单账本卡");
    const ct = card.textContent.replace(/\s+/g, " ");
    expect(ct.includes("豆包") && ct.includes("可用余额") && ct.includes("127.0.0.1:57896") && ct.includes("独立账本"), "单账本卡应含 豆包 / 可用余额 / 端口 / 独立账本：" + ct.slice(0, 120));
    const det = $('[data-role="quota-independent-details"][data-provider="doubao"]');
    expect(!!det, "缺少独立账本明细区（data-provider=doubao）");
    const trend = $('[data-role="quota-independent-trend"]');
    expect(!!trend && !!$('[data-role="quota-independent-spark"] svg'), "余额趋势应画 spark 折线（已有 ≥2 采样点）");
    const meta = $('[data-role="quota-independent-trend-meta"]');
    expect(!!meta && meta.textContent.includes("最早") && meta.textContent.includes("最新"), "余额趋势应给 最早 / 最新");
    const delta = $('[data-role="quota-independent-trend-delta"]');
    expect(!!delta && /[+-]?\d+\.\d+（-?\d+(\.\d+)?%）/.test(delta.textContent.replace(/\s+/g, "")), "余额趋势应给 变化量 + 百分比：" + (delta ? delta.textContent : "缺"));
    expect(!$('[data-role="quota-independent-trend-empty"]'), "豆包采样点足够，不应出采样不足空态");
    const reqs = $('[data-role="quota-independent-requests"]');
    expect(!!reqs, "缺少最近请求卡");
    const rows = $$('[data-role="quota-independent-request-row"]');
    const fxN = w.eval("(state.extUsage.doubao.requests||[]).length");
    const fxF = w.eval("(state.extUsage.doubao.requests||[]).filter(function(r){return String(r.status)!=='200';}).length");
    expect(fxN >= 3, "样例数据应有 ≥3 条豆包请求，实际 " + fxN);
    expect(rows.length === Math.min(fxN, 5), "豆包最近请求应出 min(样例 " + fxN + ", 5) = " + Math.min(fxN, 5) + " 行，实际 " + rows.length);
    const heads = $$('[data-role="quota-independent-requests-table"] thead th').map((e) => e.textContent.trim());
    expect(heads.join("|") === "时间|模型|协议|状态|Token", "最近请求表头不对：" + heads.join("|"));
    expect(rows.every((r) => r.querySelector(".chip")), "每行应有状态 chip（ok / bad）");
    expect(reqs.textContent.includes("共 " + fxN + " 条"), "最近请求头部应统计 共 " + fxN + " 条：" + reqs.textContent.replace(/\s+/g, " ").slice(0, 80));
    if (fxF > 0) expect(reqs.textContent.includes("失败 " + fxF), "最近请求头部应统计 失败 " + fxF + " 条");
    return "independent kind · card + spark + delta + " + rows.length + " requests";
  });

  await check("V16-E5 额度 tab · Claude Code（接入型空态 → 去用量）· Kimi（无映射空态 → 网关请求日志）", () => {
    toQuota();
    pickAgent("claude");
    const empty = $('[data-role="quota-client-agent-empty"]');
    expect(!!empty, "Claude Code 额度 tab 应为接入型空态");
    expect(empty.textContent.includes("Claude Code") && empty.textContent.includes("会话用量账本（USD）"), "空态应说明 它产生的请求记在会话用量账本（USD）");
    expect(!$('[data-role="quota-tab-kpis"]') && !$('[data-role="quota-credit-ledger"]'), "接入型空态不应带 KPI 条 / 积分柱图");
    click('[data-role="quota-go-usage"]');
    expect(w.eval("state.quotaTab") === "usage" && w.eval("state.v9.agent") === "claude", "点「查看 Claude Code 的用量」应切到 用量 tab 且保留 Agent 筛选");
    expect(tabBody().getAttribute("data-tab") === "usage" && !!$('[data-role="quota-usage-tab"]'), "应落在 用量 tab 的 quota-usage-tab");
    const u = $('[data-role="v9-usage"]');
    expect(!!u && txt("#view").includes("用量"), "接入型 Agent 的用量 tab 应复用既有 v9 用量总览");
    pickAgent("kimi");
    expect(w.eval("state.quotaTab") === "quota", "pickAgent 应回到 额度 tab");
    const em = $('[data-role="quota-ledger-empty"]');
    expect(!!em && em.textContent.includes("Kimi") && em.textContent.includes("不是 0，是未接入") && em.textContent.includes("网关 › 请求日志"), "Kimi 额度 tab 应为无映射空态，并说明不是 0 是未接入");
    click('[data-role="quota-ledger-empty"] [data-role="quota-goto-gateway-logs"]');
    expect(w.eval("state.dest") === "gateway" && w.eval("state.gwSub") === "logs", "点「去网关请求日志」应跳到 网关 › 请求日志");
    expect(!$('[data-role="quota-tabs"]') && txt("#view h1").length > 0, "应已离开额度页（无 quota-tabs）并渲染网关页：" + txt("#view h1"));
    return "client empty → usage · unmapped empty → gateway logs";
  });

  /* ===================== V16-F ===================== */
  await check("V16-F 用量 tab · 全部：既有用量总览 + 账期与成本预估卡（线性外推 + 账期设置折叠）", () => {
    toQuota();
    click('[data-role="quota-tabs"] .tab[data-act="quota-tab|usage"]');
    expect(w.eval("state.quotaTab") === "usage" && tabBody().getAttribute("data-tab") === "usage", "点「用量」tab 应切到 usage");
    const tab = $('[data-role="quota-usage-tab"]');
    expect(!!tab && tab.getAttribute("data-kind") === "all", "全部 → quota-usage-tab[data-kind=all]");
    expect(!!$('[data-role="quota-usage-tab"] [data-role="v9-usage"]'), "全部用量 tab 应复用既有 v9 用量总览");
    expect(!$('[data-role="quota-tab-kpis"]'), "用量 tab 不设 tab 头 KPI（页内即总览 KPI）");
    const period = $('[data-role="quota-period-card"]');
    expect(!!period, "全部用量 tab 应含 账期与成本预估卡");
    const pt = period.textContent.replace(/\s+/g, " ");
    expect(pt.includes("账期与成本预估") && pt.includes("12-01 → 12-31") && pt.includes("共 31 天"), "账期卡应给账期区间与天数：" + pt.slice(0, 140));
    expect(pt.includes("本期已用") && pt.includes("$48.60"), "账期卡应给 本期已用 $48.60");
    expect(pt.includes("本月预估成本") && pt.includes("$60.26"), "账期卡应给 本月预估成本 $60.26（48.60 ÷ 25 × 31）：" + pt);
    expect(pt.includes("不是预算") && pt.includes("不画进度条") && pt.includes("不做节奏判断"), "账期卡必须写明 不是预算 / 不画进度条 / 不做节奏判断");
    expect(!pt.includes("预计耗尽"), "账期卡不得出现「预计耗尽」");
    expect(!!$('[data-role="quota-forecast-anchor-source"]') && txt('[data-role="quota-forecast-anchor-source"]').includes("锚点来源：自然月"), "账期卡应带 锚点来源：自然月");
    expect(!$('[data-role="quota-period-settings"]') && !$('[data-role="quota-forecast-cycle-select"]'), "账期设置默认应收起，且不是 select.cycle-select（旧控件不再出现）");
    click('[data-role="quota-period-toggle"]');
    expect(!!$('[data-role="quota-period-settings"]') && !!$('[data-role="quota-forecast-cycle-select"]') && !!$('[data-role="quota-forecast-follow-select"]'), "点「账期设置」应展开折叠设置（起始日 / 跟随订阅）");
    expect(txt('[data-role="quota-period-toggle"]').includes("收起账期设置"), "展开后按钮应变为 收起账期设置");
    expect(txt('[data-role="quota-period-settings"]').includes("锚点来源：自然月 · 起始日：每月 1 日"), "设置区应显示锚点来源与起始日");
    click('[data-role="quota-period-toggle"]');
    expect(!$('[data-role="quota-period-settings"]'), "再点应收起账期设置");
    return "usage all · v9 overview + period card $48.60→$60.26 · settings fold";
  });

  await check("V16-F2 用量 tab · 全部底部网关流水账本折叠：默认不渲染 · 展开 3 平台卡（WorkBuddy 6 落库日 + 被裁提示 / Trae 4 日 / Qoder 空态）", () => {
    toQuota();
    click('[data-role="quota-tabs"] .tab[data-act="quota-tab|usage"]');
    const fold = $('[data-role="quota-gateway-ledger-fold"]');
    expect(!!fold, "全部用量 tab 底部应有 网关流水账本 折叠卡");
    expect(!$('[data-role="quota-gateway-ledger"]'), "折叠默认应收起（不渲染账本）");
    expect(txt('[data-role="quota-gateway-ledger-fold"]').includes("WorkBuddy / Trae / Qoder") && txt('[data-role="quota-gateway-ledger-fold"]').includes("与会话用量账本不相加"), "折叠头应说明三平台 + 与会话用量账本不相加");
    click('[data-role="quota-gateway-ledger-toggle"]');
    const list = $('[data-role="quota-gateway-ledger"][data-agent="all"]');
    expect(!!list, "展开后应出现 quota-gateway-ledger[data-agent=all]");
    const srcs = $$('[data-role="quota-gateway-ledger-source"]');
    expect(srcs.length === 3 && srcs.map((s) => s.getAttribute("data-platform")).join(",") === "workbuddy,trae,qoder", "应渲染 3 张平台卡 workbuddy / trae / qoder");
    /* WorkBuddy */
    const wb = $('[data-role="quota-gateway-ledger-source"][data-platform="workbuddy"]');
    expect(wb.textContent.includes("网关流水账本 · WorkBuddy") && wb.textContent.includes("只读 · 不进会话用量账本"), "WorkBuddy 卡头应有账本名 + 只读徽标");
    const wbDays = $$('[data-role="quota-gateway-ledger-source"][data-platform="workbuddy"] .qgw-day').map((e) => e.getAttribute("data-day"));
    expect(wbDays.join(",") === "2026-12-17,2026-12-18,2026-12-20,2026-12-22,2026-12-24,2026-12-25", "WorkBuddy 应只出 6 个落库日（缺日不补 0）：" + wbDays.join(","));
    const wbK = $('[data-role="quota-gateway-ledger-source"][data-platform="workbuddy"] [data-role="quota-gateway-ledger-kpis"]');
    expect(!!wbK, "WorkBuddy 卡应含 4 KPI 条（quota-gateway-ledger-kpis）");
    const kReq = wb.querySelector('[data-kpi="gateway-requests"]').textContent.replace(/\s+/g, " ");
    expect(kReq.includes("48") && kReq.includes("覆盖 6/14 天"), "WorkBuddy 请求数应为 48 次 · 覆盖 6/14 天：" + kReq);
    const kTok = wb.querySelector('[data-kpi="gateway-tokens"]').textContent.replace(/\s+/g, " ");
    expect(kTok.includes("21.6K") && kTok.includes("输入 / 输出"), "WorkBuddy 网关 Token 应为 21.6K：" + kTok);
    const kCred = wb.querySelector('[data-kpi="gateway-credit"]').textContent.replace(/\s+/g, " ");
    expect(kCred.includes("31") && kCred.includes("不折 USD"), "WorkBuddy 上游积分应为 31 且写明不折 USD：" + kCred);
    const kFail = wb.querySelector('[data-kpi="gateway-failed"]').textContent.replace(/\s+/g, " ");
    expect(kFail.includes("2") && kFail.includes("95.8%"), "WorkBuddy 失败 2 · 成功率 95.8%：" + kFail);
    const wbFoot = wb.querySelector('[data-role="quota-gateway-ledger-foot"]').textContent.replace(/\s+/g, " ");
    expect(wbFoot.includes("最近落库 2026-12-25") && wbFoot.includes("账本保留 30 天") && wbFoot.includes("缺日 = 未记录，不是 0") && wbFoot.includes("1 天日志被裁（≥ 为下界）"), "WorkBuddy 脚注不对：" + wbFoot);
    expect($('[data-role="quota-gateway-ledger-source"][data-platform="workbuddy"] .qgw-day[data-day="2026-12-22"]').textContent.includes("≥"), "12-22 被裁日应标 ≥ 下界");
    /* Trae */
    const tr = $('[data-role="quota-gateway-ledger-source"][data-platform="trae"]');
    const trDays = $$('[data-role="quota-gateway-ledger-source"][data-platform="trae"] .qgw-day').map((e) => e.getAttribute("data-day"));
    expect(trDays.join(",") === "2026-12-19,2026-12-21,2026-12-24,2026-12-25", "Trae 应有 4 个落库日：" + trDays.join(","));
    const trReq = tr.querySelector('[data-kpi="gateway-requests"]').textContent.replace(/\s+/g, " ");
    expect(trReq.includes("21") && trReq.includes("覆盖 4/14 天"), "Trae 请求数应为 21 次 · 覆盖 4/14 天：" + trReq);
    /* Qoder 空态 */
    const qd = $('[data-role="quota-gateway-ledger-source"][data-platform="qoder"]');
    const qdEmpty = qd.querySelector('[data-role="quota-gateway-ledger-empty"]');
    expect(!!qdEmpty && qdEmpty.textContent.includes("近 14 天没有落库的网关流水") && qdEmpty.textContent.includes("缺日 = 未记录，不是 0"), "Qoder 应出空态（不补 0，不隐藏卡）");
    expect(!qd.querySelector('[data-role="quota-gateway-ledger-kpis"]'), "Qoder 空态不应有 KPI 条");
    click('[data-role="quota-gateway-ledger-toggle"]');
    expect(!$('[data-role="quota-gateway-ledger"]'), "再点应折叠收起");
    return "fold closed → open 3 cards · wb 6 days 48 req 21.6K 31 95.8% ≥ · trae 4 days 21 · qoder empty";
  });

  await check("V16-F3 用量 tab · WorkBuddy（网关平台）：网关提示卡 + 近 14 天网关流水账本（不再出会话用量总览）", () => {
    toQuota();
    pickAgent("workbuddy");
    click('[data-role="quota-tabs"] .tab[data-act="quota-tab|usage"]');
    const wrap = $('[data-role="quota-usage-gateway-notice"]');
    expect(!!wrap, "WorkBuddy 用量 tab 应为网关提示分支");
    const notice = $('[data-role="quota-gateway-notice-text"]');
    expect(!!notice && notice.textContent.includes("WorkBuddy 是网关平台 Agent") && notice.textContent.includes("记在网关流水账本") && notice.textContent.includes("不进入会话用量账本"), "网关提示文案不对：" + (notice ? notice.textContent : "缺"));
    expect(!$('[data-role="v9-usage"]') && !$('[data-role="quota-usage-tab"]'), "网关平台不应出会话用量总览");
    expect(wrap.textContent.includes("网关 › 请求日志") && !!$('[data-role="quota-goto-gateway-logs"]'), "应给 去「网关 › 请求日志」按 Agent 查看 入口");
    const ledger = $('[data-role="quota-gateway-ledger"][data-agent="workbuddy"]');
    expect(!!ledger, "WorkBuddy 用量 tab 应直接内嵌网关流水账本（不折叠）");
    expect(!!ledger.querySelector('[data-role="quota-gateway-ledger-source"][data-platform="workbuddy"]'), "账本内应是 WorkBuddy 平台卡");
    expect(!!ledger.querySelector('[data-role="quota-gateway-ledger-badge"]'), "账本卡应带 只读 · 不进会话用量账本 徽标");
    expect($$('[data-role="quota-gateway-ledger"] .qgw-day').length === 6, "WorkBuddy 账本应出 6 个落库日");
    /* 去网关请求日志 */
    click('[data-role="quota-goto-gateway-logs"]');
    expect(w.eval("state.dest") === "gateway" && w.eval("state.gwSub") === "logs", "点「去网关请求日志」应跳 网关 › 请求日志");
    /* 查看全部 Agent 的会话用量 */
    toQuota();
    pickAgent("workbuddy");
    click('[data-role="quota-tabs"] .tab[data-act="quota-tab|usage"]');
    click('[data-role="quota-usage-view-all"]');
    expect(w.eval("state.v9.agent") === "all" && w.eval("state.quotaTab") === "usage", "点「查看全部 Agent 的会话用量」应把 Agent 筛选置 all 并留在 用量 tab");
    expect(!!$('[data-role="quota-usage-tab"] [data-role="v9-usage"]'), "回全部后应出 v9 用量总览");
    return "notice + inline ledger 6 days · goto gateway logs · view-all → all usage";
  });

  await check("V16-F4 用量 tab · Trae（网关型）· 豆包（独立账本提示 → 回额度）· Kimi（无映射空态）", () => {
    toQuota();
    pickAgent("trae");
    click('[data-role="quota-tabs"] .tab[data-act="quota-tab|usage"]');
    const ledger = $('[data-role="quota-gateway-ledger"][data-agent="trae"]');
    expect(!!ledger && !!ledger.querySelector('[data-role="quota-gateway-ledger-source"][data-platform="trae"]'), "Trae 用量 tab 应内嵌 Trae 网关流水账本");
    expect($$('[data-role="quota-gateway-ledger"] .qgw-day').length === 4, "Trae 网关流水应有 4 个落库日");
    pickAgent("doubao");
    click('[data-role="quota-tabs"] .tab[data-act="quota-tab|usage"]');
    const ind = $('[data-role="quota-usage-independent"]');
    expect(!!ind && ind.textContent.includes("豆包 的余额与消耗记在") && ind.textContent.includes("独立账本") && ind.textContent.includes("不进入会话用量账本"), "豆包用量 tab 应为独立账本提示分支");
    expect(!$('[data-role="quota-gateway-ledger"]') && !$('[data-role="v9-usage"]'), "豆包用量 tab 不应出网关流水 / 会话总览");
    click('[data-role="quota-usage-independent"] [data-role="quota-goto-ledger-tab"]');
    expect(w.eval("state.quotaTab") === "quota" && w.eval("state.v9.agent") === "doubao", "点「去额度看独立账本余额」应回 额度 tab 且保留豆包");
    expect(!!$('[data-role="quota-ledger-tab"][data-kind="independent"]'), "应回到豆包 独立账本 额度视图");
    pickAgent("kimi");
    click('[data-role="quota-tabs"] .tab[data-act="quota-tab|usage"]');
    const un = $('[data-role="quota-usage-unmapped"]');
    expect(!!un && un.textContent.includes("Kimi") && un.textContent.includes("不是 0，是未接入") && !!un.querySelector('[data-role="quota-goto-gateway-logs"]'), "Kimi 用量 tab 应为无映射空态 + 网关请求日志入口");
    expect(!$('[data-role="v9-usage"]'), "无映射空态不应出 v9 总览");
    return "trae inline ledger 4 days · doubao notice → ledger tab · kimi unmapped";
  });

  /* ===================== V16-G ===================== */
  await check("V16-G 成本 tab：全局不随 Agent 变 · 3 KPI（¥274.00 / $48.60 / 3 天后）· 订阅台账 4 行 · 唯一定价入口打开 v12 定价抽屉 · 汇率卡", () => {
    toQuota();
    pickAgent("trae"); /* 先选一个平台 Agent，验证成本 tab 不随筛选变化 */
    click('[data-role="quota-tabs"] .tab[data-act="quota-tab|cost"]');
    expect(w.eval("state.quotaTab") === "cost" && tabBody().getAttribute("data-tab") === "cost", "点「成本」tab 应切到 cost");
    const tab = $('[data-role="quota-cost-tab"]');
    expect(!!tab, "缺少 quota-cost-tab");
    expect(txt('[data-role="quota-cost-scope-note"]').includes("不随顶部 Agent 筛选变化"), "成本 tab 应说明 不随顶部 Agent 筛选变化");
    const kpis = kpiTexts("cost");
    expect(kpis.length === 3, "成本 tab 应有 3 张 KPI，实际 " + kpis.length);
    expect(kpis[0].includes("订阅台账") && kpis[0].includes("月订阅支出") && kpis[0].includes("¥274.00") && kpis[0].includes("4 个订阅"), "成本首卡应为 订阅台账 · 月订阅支出 ¥274.00：" + kpis[0]);
    expect(kpis[1].includes("会话用量") && kpis[1].includes("本月会话成本") && kpis[1].includes("$48.60") && kpis[1].includes("USD") && kpis[1].includes("不含网关与积分"), "成本第 2 卡应为 会话用量 · 本月会话成本 $48.60：" + kpis[1]);
    expect(kpis[2].includes("最近续费") && kpis[2].includes("3 天后") && kpis[2].includes("WorkBuddy"), "成本第 3 卡应为 最近续费 3 天后：" + kpis[2]);
    /* 选中不同 Agent 值不变 */
    const before = kpiTexts("cost").join("||");
    pickAgent("claude");
    click('[data-role="quota-tabs"] .tab[data-act="quota-tab|cost"]');
    expect(kpiTexts("cost").join("||") === before, "成本 tab KPI 不应随 Agent 筛选变化");
    /* 订阅台账 */
    const subs = $('[data-role="quota-subs-list"]');
    expect(!!subs, "缺少订阅台账卡");
    const rows = $$('[data-role="quota-sub-row"]');
    expect(rows.length === 4, "订阅台账应有 4 行，实际 " + rows.length);
    const st = subs.textContent.replace(/\s+/g, " ");
    expect(st.includes("WorkBuddy 国内版 · 月付") && st.includes("¥39 / 月") && st.includes("Trae 国内版") && st.includes("Qoder Pro") && st.includes("Claude Max") && st.includes("12-28 续费") && st.includes("利用率"), "订阅台账内容不全：" + st.slice(0, 160));
    expect(st.includes("ROI 的「本月用量成本」引用会话用量账本"), "订阅台账应说明 ROI 引用会话用量账本口径");
    /* 定价唯一入口 */
    const pe = $('[data-role="quota-pricing-entry"]');
    expect(!!pe, "缺少模型定价入口卡");
    expect($$('[data-role="quota-pricing-entry"] button[data-act]').length === 1 && !!pe.querySelector('[data-role="quota-open-pricing"]'), "定价入口卡内应有且仅有 1 个按钮（quota-open-pricing）");
    expect(pe.textContent.includes("唯一入口"), "定价卡应写明 唯一入口");
    click('[data-role="quota-open-pricing"]');
    const drawer = $(".drawer");
    expect(!!drawer && drawer.textContent.includes("模型定价"), "点「编辑模型定价」应打开模型定价抽屉");
    expect(!!$(".drawer [data-role='v9-price-list']") || !!$(".drawer [data-role='v12-pricing-save']"), "抽屉内应是 v12 定价编辑器（v9-price-list / v12-pricing-save）");
    click('.drawer [data-act="close-drawer"]');
    expect(!$(".drawer"), "关闭抽屉后 .drawer 应消失");
    expect(w.eval("state.quotaTab") === "cost" && !!$('[data-role="quota-cost-tab"]'), "关闭抽屉后仍应在 成本 tab");
    /* 汇率卡 */
    const fx = $('[data-role="quota-fx-card"]');
    expect(!!fx && fx.textContent.includes("CNY") && fx.textContent.includes("1 USD = 7.20 CNY"), "汇率卡应显示 基准币 CNY / 1 USD = 7.20 CNY");
    return "cost 3 KPI(¥274.00/$48.60/3天后) · subs 4 · pricing drawer open/close · fx";
  });

  /* ===================== V16-H ===================== */
  await check("V16-H tab 值归一：goTab(calendar→quota / overview→usage / quality→usage / subs→cost / ?→quota) · 旧动作 quota-tab|overview / quality / subs 归一后仍落 3 tab", () => {
    toQuota();
    expect(w.__v16.goTab("calendar") === "quota" && tabBody().getAttribute("data-tab") === "quota", "calendar 应归一到 quota");
    expect(w.__v16.goTab("overview") === "usage" && tabBody().getAttribute("data-tab") === "usage", "overview 应归一到 usage");
    expect(w.__v16.goTab("quality") === "usage" && tabBody().getAttribute("data-tab") === "usage", "quality 应归一到 usage");
    expect(w.__v16.goTab("subs") === "cost" && tabBody().getAttribute("data-tab") === "cost", "subs 应归一到 cost");
    expect(w.__v16.goTab("nonsense") === "quota", "未知 tab 应归一到 quota");
    /* 旧动作（走 handleAction，旧值不会再出现在 3 tab DOM 里，只能以旧值调用）：overview / quality → usage，subs → cost，calendar → quota */
    toQuota();
    w.eval("void handleAction('quota-tab','overview')");
    expect(w.eval("state.quotaTab") === "usage" && tabBody().getAttribute("data-tab") === "usage", "旧动作 quota-tab|overview 应落到 用量 tab");
    w.eval("void handleAction('quota-tab','quality')");
    expect(w.eval("state.quotaTab") === "usage" && tabBody().getAttribute("data-tab") === "usage", "旧动作 quota-tab|quality 应落到 用量 tab");
    w.eval("void handleAction('quota-tab','subs')");
    expect(w.eval("state.quotaTab") === "cost" && tabBody().getAttribute("data-tab") === "cost", "旧动作 quota-tab|subs 应落到 成本 tab");
    w.eval("void handleAction('quota-tab','calendar')");
    expect(w.eval("state.quotaTab") === "quota" && tabBody().getAttribute("data-tab") === "quota", "旧动作 quota-tab|calendar 应落到 额度 tab");
    /* 3 个新 tab 的点击动作仍是 quota-tab|<id> */
    const acts = $$('[data-role="quota-tabs"] .tab').map((e) => e.getAttribute("data-act"));
    expect(acts.join(",") === "quota-tab|quota,quota-tab|usage,quota-tab|cost", "tab 的 data-act 应为 quota-tab|quota|usage|cost：" + acts.join(","));
    return "calendar→quota · overview/quality→usage · subs→cost · unknown→quota · legacy handleAction ok";
  });

  /* ===================== V16-I ===================== */
  await check("V16-I 旧层回归 smoke：__v15 池三态/重置可用 · 网关/账号/会话/供应商/概览/设置仍渲染 · 回额度恢复 3 tab", () => {
    toQuota();
    expect(typeof w.__v15.poolState === "function" && typeof w.__v15.reset === "function", "__v15 句柄应可用");
    w.__v15.poolState("loading");
    expect(typeof w.__v15.poolState() === "string", "__v15.poolState() 可读");
    w.__v15.reset();
    for (const dest of ["overview", "accounts", "sessions", "gateway", "routing", "config", "automation", "plugins", "trust", "settings"]) {
      const el = doc.querySelector(`#sidebar [data-act="nav|${dest}"]`);
      expect(!!el, "侧栏缺少导航：" + dest);
      el.click();
      expect(w.eval("state.dest") === dest, `导航到 ${dest} 失败`);
      expect(!$('[data-role="quota-tabs"]'), `${dest} 页不应出现额度页 3 tab`);
      expect(txt("#view h1").length > 0, `${dest} 页应渲染出标题`);
    }
    nav("quota");
    expect(!!$('[data-role="quota-tabs"]') && $$('[data-role="quota-tabs"] .tabs .tab').length === 3, "回到额度页应恢复 3 tab");
    expect(w.eval("state.dest") === "quota" && tabBody().getAttribute("data-tab") === "quota", "回额度页默认落在 额度 tab");
    return "v15 handle ok · 10 dests render · quota restored";
  });

  /* ===================== V16-J ===================== */
  await check("V16-J 模型口径（与 quota-ledger.ts 对齐）：kind / ledgersFor 覆盖 20 个 Agent", () => {
    const r = w.eval(`(function(){
      var ids = window.__v10.agentIds.slice();
      var out = {};
      ids.forEach(function(id){ out[id] = { k: window.__v16.kind(id), l: window.__v16.ledgersFor(id).join("+") }; });
      out.all = { k: window.__v16.kind("all"), l: window.__v16.ledgersFor("all").join("+") };
      return JSON.stringify(out);
    })()`);
    const map = JSON.parse(r);
    expect(map.all.k === "all" && map.all.l === "credit+token+session+gateway+independent", "all 应为 all / 5 本账：" + JSON.stringify(map.all));
    expect(map.workbuddy.k === "credit" && map.workbuddy.l === "credit+token+gateway", "workbuddy 口径不对：" + JSON.stringify(map.workbuddy));
    expect(map.trae.k === "gateway" && map.trae.l === "token+gateway", "trae 口径不对：" + JSON.stringify(map.trae));
    expect(map.qoder.k === "gateway" && map.qoder.l === "gateway", "qoder 口径不对：" + JSON.stringify(map.qoder));
    expect(map.doubao.k === "independent" && map.doubao.l === "independent", "doubao 口径不对：" + JSON.stringify(map.doubao));
    expect(map.loomy.l === "independent" && map.raccoon.l === "independent", "loomy / raccoon 应为 independent");
    for (const id of ["claude", "codex", "opencode", "gemini"]) expect(map[id].k === "session" && map[id].l === "session", id + " 应为 session：" + JSON.stringify(map[id]));
    const others = Object.keys(map).filter((id) => !["all", "workbuddy", "trae", "qoder", "doubao", "loomy", "raccoon", "claude", "codex", "opencode", "gemini"].includes(id));
    expect(others.length === 10, "其余未映射 Agent 应为 10 个（20 = 6 账号型 + 4 会话型 + 10 未映射），实际 " + others.length + "：" + others.join(","));
    for (const id of others) expect(map[id].k === "session-unmapped" && map[id].l === "", id + " 应为 session-unmapped / []：" + JSON.stringify(map[id]));
    expect(Object.keys(w.__v16.ledgerMeta).join(",") === "credit,token,session,gateway,independent", "ledgerMeta 应含 5 本账");
    return "20 agents + all · credit/gateway/independent/session/unmapped 口径一致";
  });

  /* ===================== 汇总 ===================== */
  const fails = results.filter((r) => !r.ok);
  console.log(`\n共 ${results.length} 项：${results.length - fails.length} 通过 / ${fails.length} 失败\n`);
  if (fails.length) {
    for (const f of fails) console.log(` FAIL  ${f.name}  → ${f.error}`);
    process.exitCode = 1;
  }
})();