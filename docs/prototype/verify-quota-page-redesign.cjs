#!/usr/bin/env node
/* 额度页重新设计原型 · 行为验收（JSDOM）
 *
 * 打开 docs/prototype/quota-page-redesign.html，逐条断言方案（docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md）里的关键口径：
 *   3 tab、无页级 KPI、带账本+单位的 tab 内 KPI、账本覆盖条、Agent 分支（全部 / WorkBuddy / Trae / 豆包 / Claude Code）、
 *   用量 tab 的 5 KPI + 4 明细 + 质量两源分列给区间、账期改起始日、定价抽屉、同步单入口、处方排序与今日优先。
 *
 * 用法：node docs/prototype/verify-quota-page-redesign.cjs
 * 退出码：0 全过 / 1 有 FAIL
 */
const path = require("node:path");
const fs = require("node:fs");
const { JSDOM, VirtualConsole } = require("jsdom");

const BASE = __dirname;
const results = [];
const pageErrors = [];

async function check(name, fn) {
  try {
    const detail = await fn();
    results.push({ ok: true, name });
    console.log(`  ok   ${name}${detail ? "  → " + detail : ""}`);
  } catch (error) {
    results.push({ ok: false, name, error: error.message });
    console.log(` FAIL  ${name}  → ${error.message}`);
  }
}
function expect(cond, message) { if (!cond) throw new Error(message); }
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

async function boot() {
  const html = fs.readFileSync(path.join(BASE, "quota-page-redesign.html"), "utf8");
  const vc = new VirtualConsole();
  vc.on("jsdomError", (e) => pageErrors.push(e.message || String(e)));
  const dom = new JSDOM(html, { runScripts: "dangerously", url: "https://proto.local/quota-page-redesign.html", pretendToBeVisual: true, virtualConsole: vc });
  await wait(60);
  return dom;
}

(async () => {
  console.log("\n额度页重新设计原型 · 行为验收\n");
  const dom = await boot();
  const { window } = dom;
  const doc = window.document;
  const q = (sel) => doc.querySelector(sel);
  const qa = (sel) => [...doc.querySelectorAll(sel)];
  const text = (el) => (el ? el.textContent.replace(/\s+/g, " ").trim() : "");
  const click = (sel) => { const el = q(sel); if (!el) throw new Error("找不到可点元素: " + sel); el.click(); };
  const tabBody = () => q('[data-role="tab-body"]');

  await check("加载无脚本错误", () => {
    expect(pageErrors.length === 0, "页面脚本报错: " + pageErrors.join(" | "));
    expect(!!q('[data-role="tab-body"]'), "tab-body 未渲染");
  });

  await check("只有 3 个顶层 tab：额度 / 用量 / 成本（默认落在额度）", () => {
    const tabs = qa('[data-role="tabs"] .tab');
    expect(tabs.length === 3, `顶层 tab 应 3 个，实际 ${tabs.length}`);
    expect(tabs.map((t) => t.textContent.trim()).join("/") === "额度/用量/成本", "tab 文案不对: " + tabs.map((t) => t.textContent.trim()).join("/"));
    expect(q('[data-role="tabs"] .tab.active').dataset.tab === "quota", "默认应为额度 tab");
    expect(doc.body.dataset.agent === "all", "默认 Agent 应为全部");
  });

  await check("页级 KPI / 账期节奏 / 页底余额卡不在 tab 之外；不再有旧版双层切换器", () => {
    expect(q('[data-role="page-kpi"]') === null, "不应有页级 KPI 条");
    const html = text(q("#view"));
    ["用量统计（cc-switch 新版）", "旧版总览", "额度日历与预测", "预计耗尽", "全部 Agent 合计"].forEach((bad) => {
      expect(!html.includes(bad), `页面不应出现「${bad}」`);
    });
    expect(!!tabBody().querySelector('[data-role="quota-kpi"]'), "额度 KPI 应在 tab-body 内");
  });

  await check("额度 KPI 带账本小签 + 单位（积分 / WB 积分账本）", () => {
    const kpi = text(q('[data-role="quota-kpi"]'));
    expect(kpi.includes("WB 积分账本"), "缺账本小签「WB 积分账本」");
    expect(kpi.includes("积分"), "缺单位「积分」");
    expect(kpi.includes("可用积分") && kpi.includes("临期积分"), "KPI 卡不全");
  });

  await check("账本覆盖条：全部 Agent → 5 本账命中（Token 仅参考），写明不相加", () => {
    const bar = q('[data-role="coverage-bar"]');
    expect(bar.dataset.agent === "all", "覆盖条 agent 应为 all");
    const chips = bar.querySelectorAll(".ledger-chip");
    expect(chips.length === 5, `应有 5 个账本 chip，实际 ${chips.length}`);
    expect(bar.querySelectorAll(".ledger-chip.on").length === 5, "全部 Agent 应命中 5 个 chip（含 Token 仅参考）");
    const tokenChip = bar.querySelector('[data-ledger="token"]');
    expect(text(tokenChip).includes("仅参考"), "Token 账本 chip 应标「仅参考」");
    expect(text(q('[data-role="coverage-note"]')).includes("不做跨账本相加"), "覆盖条应写明不做跨账本相加");
    expect(text(q('[data-role="synced-at"]')).includes("数据截至"), "缺数据截至时间");
  });

  await check("切 WorkBuddy：命中 WB 积分 + Token + 网关；额度 tab 出 WB 积分账本图", () => {
    click('[data-act="agent"][data-agent="wb"]');
    expect(q('[data-role="coverage-bar"]').dataset.agent === "wb", "覆盖条未切换");
    const on = qa('[data-role="coverage-bar"] .ledger-chip.on').map((x) => x.dataset.ledger).sort().join(",");
    expect(on === "credit,gateway,token", "命中账本不对: " + on);
    expect(!!q('[data-role="credit-chart"]'), "应渲染 WB 积分账本图");
    expect(text(q('[data-role="credit-chart"]')).includes("WB 积分账本"), "图表应标账本名");
  });

  await check("切 Trae：不渲染 WB 积分图；写明没有 WB 积分账本；额度取账号余额", () => {
    click('[data-act="agent"][data-agent="trae"]');
    expect(q('[data-role="credit-chart"]') === null, "Trae 不应渲染 WB 积分图");
    const body = text(tabBody());
    expect(body.includes("Trae 没有 WB 积分账本"), "应写明 Trae 没有 WB 积分账本");
    expect(body.includes("账号余额"), "应显示账号余额");
    const on = qa('[data-role="coverage-bar"] .ledger-chip.on').map((x) => x.dataset.ledger).sort().join(",");
    expect(on === "gateway,token", "Trae 命中账本不对: " + on);
  });

  await check("切 豆包：独立账本卡（只读余额）", () => {
    click('[data-act="agent"][data-agent="doubao"]');
    const card = q('[data-role="ext-card"]');
    expect(!!card, "缺独立账本卡");
    expect(text(card).includes("独立账本") && text(card).includes("只读"), "独立账本卡文案不对");
    expect(text(q('[data-role="quota-kpi"]')).includes("额度"), "KPI 单位应为额度");
    const on = qa('[data-role="coverage-bar"] .ledger-chip.on').map((x) => x.dataset.ledger).join(",");
    expect(on === "ext", "豆包命中账本应只有 ext: " + on);
  });

  await check("切 Claude Code：额度空态 → 查看用量 → 用量 tab 写成 Claude Code（不是 all）", () => {
    click('[data-act="agent"][data-agent="claude"]');
    const empty = q('[data-role="quota-empty"]');
    expect(!!empty, "缺额度空态卡");
    expect(text(empty).includes("Claude Code 没有额度账本"), "空态文案不对");
    click('[data-act="goto-usage"]');
    expect(doc.body.dataset.tab === "usage", "点击后应切到用量 tab");
    expect(text(q('[data-role="usage-toolbar"]')).includes("Claude Code"), "用量工具栏应写 Claude Code");
    const kpi = text(q('[data-role="usage-kpi"]'));
    expect(kpi.includes("总成本") && kpi.includes("USD"), "用量 KPI 应含总成本 + USD");
    expect(kpi.includes("$1.06"), "Claude Code 今日总成本应为 $1.06（实际: " + kpi.slice(0, 80) + "）");
    expect(kpi.includes("会话用量账本"), "用量 KPI 应带账本小签");
  });

  await check("选 WorkBuddy + 用量 tab：明说网关流量不进入会话用量账本，不伪造全量数据", () => {
    click('[data-act="agent"][data-agent="wb"]');
    click('[data-act="tab"][data-tab="usage"]');
    const notice = q('[data-role="usage-notice"]');
    expect(!!notice, "缺网关提示");
    expect(text(notice).includes("网关流水账本") && text(notice).includes("不进入会话用量账本"), "网关提示文案不对");
    expect(q('[data-role="usage-kpi"]') === null, "不应显示用量 KPI（不拿全量数据冒充）");
  });

  await check("全部 Agent + 用量：5 张 KPI、4 个明细子页签；范围切换改变总成本", () => {
    click('[data-act="agent"][data-agent="all"]');
    click('[data-act="tab"][data-tab="usage"]');
    expect(qa('[data-role="usage-kpi"] .kpi').length === 5, "应 5 张 KPI");
    const subs = qa('[data-role="detail-subtabs"] .seg-btn').map((b) => b.textContent.trim()).join("/");
    expect(subs === "请求日志/供应商/模型/质量", "明细子页签不对: " + subs);
    expect(text(q('[data-role="usage-kpi"]')).includes("$1.49"), "全部·今日总成本应为 $1.49");
    click('[data-act="range"][data-range="7d"]');
    expect(text(q('[data-role="usage-kpi"]')).includes("$8.88"), "全部·7 天总成本应为 $8.88");
    click('[data-act="range"][data-range="today"]');
  });

  await check("质量子页签：两源分列，合计只给区间（26 – 236），写明不直接相加", () => {
    click('[data-act="subtab"][data-subtab="quality"]');
    const table = q('[data-role="quality-table"]');
    expect(!!table, "缺质量表");
    expect(!!table.querySelector('[data-src="session"]') && !!table.querySelector('[data-src="gateway"]'), "应分列会话记录与网关流水");
    const combined = text(table.querySelector('[data-src="combined"]'));
    expect(combined.includes("26 – 236"), "合计应为区间 26 – 236，实际: " + combined.slice(0, 80));
    expect(combined.includes("不合并"), "合计不应给单一成功率");
    expect(text(q('[data-role="detail-body"]')).includes("不做两源相加"), "缺口径说明");
    expect(text(table.querySelector('[data-src="gateway"]')).includes("—"), "网关侧延迟应为 —（不是 0）");
    click('[data-act="subtab"][data-subtab="logs"]');
  });

  await check("成本 tab：3 个订阅、3 张 KPI；写明不随 Agent 筛选变化", () => {
    click('[data-act="tab"][data-tab="cost"]');
    expect(qa('[data-role="cost-kpi"] .kpi').length === 3, "成本 KPI 应 3 张");
    expect(qa('[data-role="sub-row"]').length === 3, "订阅应 3 行");
    expect(text(q('[data-role="cost-notice"]')).includes("不随上方 Agent 筛选变化"), "应写明成本不随 Agent 变");
    click('[data-act="agent"][data-agent="trae"]');
    expect(text(q('[data-role="cost-kpi"]')).includes("¥274.00"), "切 Agent 后成本数字不应变");
  });

  await check("模型定价：唯一抽屉 → 改价保存 → 定价表更新", () => {
    click('[data-act="open-pricing"]');
    expect(q("#overlay").classList.contains("open"), "抽屉未打开");
    const rows = qa("#drawer [data-price-row]");
    expect(rows.length === 4, `定价抽屉应 4 行，实际 ${rows.length}`);
    const first = rows[0].querySelector("[data-price-in]");
    first.value = "4.5";
    click('[data-act="pricing-save"]');
    expect(!q("#overlay").classList.contains("open"), "保存后抽屉应关闭");
    expect(text(q('[data-role="pricing-card"]')).includes("$4.50"), "定价表应更新为 $4.50");
  });

  await check("账期设置：改起始日 5 日 → 账期文案 12-05 → 01-04", () => {
    click('[data-act="tab"][data-tab="usage"]');
    click('[data-act="agent"][data-agent="all"]');
    click('[data-act="open-period"]');
    expect(!!q('[data-role="period-modal"]'), "账期弹窗未打开");
    q("#period-preset").value = "自定义";
    q("#period-start").value = "5";
    click('[data-act="save-period"]');
    const cycle = text(q('[data-role="cycle-card"]'));
    expect(cycle.includes("12-05 → 01-04"), "账期文案未更新: " + cycle.slice(0, 80));
    expect(cycle.includes("每月 5 日"), "起始日未更新");
    expect(!cycle.includes("预计耗尽"), "账期卡不应出现「预计耗尽」");
  });

  await check("同步单入口：点页头同步 → 同步中 → 已同步 toast + 数据截至 = 刚刚", async () => {
    const btn = q('[data-role="sync-btn"]');
    btn.click();
    expect(text(q('[data-role="sync-btn"]')).includes("同步中"), "应显示同步中");
    return wait(560).then(() => {
      expect(text(q('[data-role="synced-at"]')).includes("刚刚"), "数据截至应更新为刚刚");
      expect(text(q("#toasts")).includes("已同步会话用量"), "缺同步成功 toast");
    });
  });

  await check("今日处方：按到期时间排序（qa-bot 12-26 最先），可展开 / 设为今日优先", () => {
    click('[data-act="tab"][data-tab="quota"]');
    click('[data-act="agent"][data-agent="wb"]');
    const items = qa('[data-role="rx-list"] .rx-item');
    expect(items.length === 2, "默认应显示前 2 条");
    expect(items[0].dataset.rx === "qa", "第一条应是最近到期的 qa（12-26），实际: " + items[0].dataset.rx);
    items[0].querySelector('[data-act="priority"]').click();
    expect(!!q('[data-role="rx-list"] .rx-item [data-role="priority-chip"]'), "应出现今日优先标记");
    click('[data-act="expand-rx"]');
    expect(qa('[data-role="rx-list"] .rx-item').length === 3, "展开后应 3 条");
  });

  await check("点账本 chip → 口径抽屉（来源 / 覆盖 / 口径），可关闭", () => {
    click('[data-act="ledger-info"][data-ledger="credit"]');
    expect(q("#overlay").classList.contains("open"), "抽屉未打开");
    const d = text(q("#drawer"));
    expect(d.includes("get_credit_statistics") && d.includes("WorkBuddy 账号池") && d.includes("不相加"), "口径抽屉内容不全");
    click('[data-act="close-drawer"]');
    expect(!q("#overlay").classList.contains("open"), "抽屉未关闭");
  });

  await check("余额对账：折叠 → 展开 4 行对账", () => {
    click('[data-act="agent"][data-agent="all"]');
    expect(q('[data-role="reconcile-body"]') === null, "默认应折叠");
    click('[data-act="toggle-reconcile"]');
    expect(q('[data-role="reconcile-body"]').querySelectorAll(".kv").length === 4, "应对账 4 行");
  });

  await check("设计说明抽屉：列出相对现状的差异（≥ 8 条）", () => {
    click('[data-act="open-notes"]');
    const d = text(q("#drawer"));
    expect(d.includes("3 个 tab：额度 / 用量 / 成本"), "设计说明缺首条");
    expect(q("#drawer").querySelectorAll(".notes-list li").length >= 8, "差异条目不足 8 条");
    click('[data-act="close-drawer"]');
  });

  await check("无脚本异常（全流程结束后 pageErrors 仍为空）", () => {
    expect(pageErrors.length === 0, "脚本错误: " + pageErrors.join(" | "));
  });

  const failed = results.filter((r) => !r.ok);
  console.log(`\n${results.length - failed.length} passed / ${failed.length} failed`);
  process.exit(failed.length ? 1 : 0);
})().catch((error) => {
  console.error(error);
  process.exit(1);
});