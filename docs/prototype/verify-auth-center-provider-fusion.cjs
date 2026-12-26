#!/usr/bin/env node
/* 授权中心 × 供应商融合重设计原型 · 行为验收（JSDOM）
 *
 * 打开 docs/prototype/auth-center-provider-fusion-2026-12.html，逐条断言
 * docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md（§5.7 / §5.8 / §5.10 / §6.1 / §14）里的融合口径：
 *   账号页三视图（服务视图 / 授权中心 / 表格）共用一份 accounts_overview 投影；
 *   一个 Agent 一张 SourceCard（平台池 + 授权登录 + 上游 + 外部）；授权中心 10 家按 Agent 目录 auth.order 排序；
 *   登录流（设备码 / 浏览器 / CLI / 快照）、设为默认、切换 App（需关 App 的先走「完全退出」确认抽屉）、删除影响清单；
 *   WorkBuddy 切换：平台账号池「设为当前」（服务视图 / 供应商页 / 表格三处同数据）+ 5 个程序位抽屉（WB / IDE / CLI / VSC / JB）；
 *   供应商页 22 张来源卡同网格（含 10 张授权订阅卡）、5 段表单抽屉 + 生效预览 + 账号池引用；
 *   网关命名空间 / 账号池、额度页三 tab（额度同一个 CapacityMeter / 用量按命名空间 / 成本与预算）；
 *   其余 8 个导航页（E 段，均为可点真页面）：概览 / 会话 / Agent 绑定（14 个 wiring 目标）/ 路由（规则·中间件·路由组·仿真）/
 *     配置与接入（全局默认值驱动供应商抽屉）/ 自动化（规则·通知·运行历史）/ 扩展（Agent 插件·功能插件）/ 隐私与安全（遮罩·审计·诊断包·危险操作）。
 *
 * 用法：node docs/prototype/verify-auth-center-provider-fusion.cjs
 * 退出码：0 全过 / 1 有 FAIL
 */
const path = require("node:path");
const fs = require("node:fs");
const { JSDOM, VirtualConsole } = require("jsdom");

const BASE = __dirname;
const FILE = "auth-center-provider-fusion-2026-12.html";
const AUTH_ORDER = ["claude", "codex", "copilot", "grokbuild", "kimi", "dsh", "agy", "workbuddy", "codebuddy", "qoder"];
const results = [];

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
const norm = (s) => String(s == null ? "" : s).replace(/\s+/g, " ").trim();

async function boot() {
  const html = fs.readFileSync(path.join(BASE, FILE), "utf8");
  const pageErrors = [];
  const vc = new VirtualConsole();
  vc.on("jsdomError", (e) => pageErrors.push(e.message || String(e)));
  const dom = new JSDOM(html, { runScripts: "dangerously", url: "https://proto.local/" + FILE, pretendToBeVisual: true, virtualConsole: vc });
  await wait(60);
  const { window } = dom;
  const doc = window.document;
  const q = (sel) => doc.querySelector(sel);
  const qa = (sel) => [...doc.querySelectorAll(sel)];
  const text = (el) => (el ? norm(el.textContent) : "");
  const clickEl = (el, label) => { if (!el) throw new Error("找不到可点元素: " + label); el.click(); };
  const click = (sel) => clickEl(q(sel), sel);
  const input = (sel, value) => {
    const el = q(sel);
    if (!el) throw new Error("找不到输入框: " + sel);
    el.value = value;
    el.dispatchEvent(new window.Event("input", { bubbles: true }));
  };
  const change = (sel, value) => {
    const el = q(sel);
    if (!el) throw new Error("找不到控件: " + sel);
    if (value !== undefined) el.value = value;
    el.dispatchEvent(new window.Event("change", { bubbles: true }));
  };
  const toast = () => q('[data-role="toast"]');
  return { dom, window, doc, q, qa, text, click, clickEl, input, change, toast, pageErrors };
}

(async () => {
  console.log("\n授权中心 × 供应商融合重设计原型 · 行为验收\n");

  /* ============ A. 账号页：服务视图 / 授权中心 ============ */
  const A = await boot();
  const { q, qa, text, click, clickEl, input, change, toast } = A;

  await check("A0 加载无脚本错误", () => {
    expect(A.pageErrors.length === 0, "页面报错: " + A.pageErrors.join(" | "));
    expect(!!q("#view .page"), "#view 未渲染");
  });

  await check("A1 默认落在账号页 · 服务视图；三视图切换器只有 3 项（服务视图 / 授权中心 / 表格）", () => {
    expect(q('.nav-item.on').dataset.page === "accounts", "默认导航应为账号");
    const tabs = qa('[data-role="view-switch"] .seg-btn');
    expect(tabs.length === 3, `视图切换应 3 项，实际 ${tabs.length}`);
    expect(tabs.map((t) => norm(t.textContent)).join("/") === "服务视图/授权中心/表格", "文案不对: " + tabs.map((t) => norm(t.textContent)).join("/"));
    expect(q('[data-role="view-switch"] .seg-btn.on').dataset.view === "service", "默认应为服务视图");
    expect(q('[data-role="accounts-view"]').dataset.view === "service", "accounts-view 应为 service");
    expect(text(q('[data-role="deep-link"]')) === "#/v4/accounts?view=service", "深链文案不对: " + text(q('[data-role="deep-link"]')));
  });

  await check("A2 服务视图：20 个 Agent 各一张 SourceCard（不按来源拆成多张）", () => {
    const cards = qa('[data-role="source-card"]');
    expect(cards.length === 20, `应有 20 张来源卡，实际 ${cards.length}`);
    expect(new Set(cards.map((c) => c.dataset.agent)).size === 20, "来源卡 data-agent 应互不重复");
  });

  await check("A3 一个 Agent 一张卡聚合多来源：WorkBuddy = 平台账号池 3 + 授权登录 1；Kimi = 授权登录 + 上游 2API", () => {
    const wb = q('[data-role="source-card"][data-agent="workbuddy"]');
    expect(!!wb, "缺 WorkBuddy 卡");
    expect(wb.querySelectorAll('[data-source-section="platform"] [data-role="account-row"]').length === 3, "WorkBuddy 平台账号池应 3 个账号");
    expect(wb.querySelectorAll('[data-source-section="auth"] [data-role="account-row"]').length === 1, "WorkBuddy 授权登录应 1 个账号");
    expect(text(wb).includes("平台账号池") && text(wb).includes("授权登录"), "WorkBuddy 卡缺两类来源徽标");
    const kimi = q('[data-role="source-card"][data-agent="kimi"]');
    expect(!!kimi.querySelector('[data-source-section="auth"]') && !!kimi.querySelector('[data-source-section="upstream"]'), "Kimi 卡应同时有授权登录与上游两节");
  });

  await check("A4 能力筛选叠加：点「可官方登录」→ 只剩 10 张卡；点「平台账号池」→ 只剩 WorkBuddy / Trae / Qoder 3 张；切回全部 → 20 张", () => {
    click('[data-cap="auth"]');
    expect(qa('[data-role="source-card"]').length === 10, "可官方登录应 10 张卡，实际 " + qa('[data-role="source-card"]').length);
    click('[data-cap="platform"]');
    const plat = qa('[data-role="source-card"]');
    expect(plat.length === 3 && plat.map((c) => c.dataset.agent).join(",") === "workbuddy,trae,qoder", "平台账号池筛选应 3 张卡（workbuddy,trae,qoder），实际 " + plat.map((c) => c.dataset.agent).join(","));
    click('[data-cap="all"]');
    expect(qa('[data-role="source-card"]').length === 20, "切回全部应 20 张卡");
  });

  await check("A5 搜索只刷新列表容器、不重建输入框（不失焦）", () => {
    const inp = q('[data-role="account-search"]');
    input('[data-role="account-search"]', "codex");
    const cards = qa('[data-role="source-card"]');
    expect(cards.length === 1 && cards[0].dataset.agent === "codex", "搜 codex 应只剩 1 张卡");
    expect(q('[data-role="account-search"]') === inp, "搜索输入框被整页重绘了（会失焦）");
    input('[data-role="account-search"]', "");
    expect(qa('[data-role="source-card"]').length === 20, "清空搜索应回到 20 张卡");
  });

  await check("A6 切「授权中心」→ 10 张卡，严格按 Agent 目录 auth.order（= cc-switch 授权中心顺序）", () => {
    click('[data-view="auth"]');
    const cards = qa('[data-role="auth-card"]');
    expect(cards.length === 10, `授权中心应 10 张卡，实际 ${cards.length}`);
    expect(cards.map((c) => c.dataset.agent).join(",") === AUTH_ORDER.join(","), "顺序不对: " + cards.map((c) => c.dataset.agent).join(","));
    expect(text(q('[data-role="deep-link"]')) === "#/v4/accounts?view=auth", "深链应切到 view=auth");
  });

  await check("A7 授权中心卡只露「授权登录」一节（不把平台池 / 上游混进来）", () => {
    qa('[data-role="auth-card"]').forEach((c) => {
      const secs = [...c.querySelectorAll("[data-source-section]")];
      expect(secs.length === 1 && secs[0].dataset.sourceSection === "auth", c.dataset.agent + " 卡在授权中心视图混入了非授权来源");
    });
    const kimi = q('[data-role="auth-card"][data-agent="kimi"]');
    expect(!kimi.querySelector('[data-source-section="upstream"]'), "Kimi 授权卡不应带上游 2API 节");
  });

  await check("A8 偏好开关：关掉「登录时自动打开浏览器」→ 设备码登录流提示「手动打开」", () => {
    const cb = q('input[data-pref="autoOpenBrowser"]');
    expect(cb.checked, "默认应勾选自动打开浏览器");
    cb.click();
    expect(!q('input[data-pref="autoOpenBrowser"]').checked, "开关应已关闭");
    clickEl(q('[data-action="add-account"][data-agent="copilot"]'), "copilot 添加账号");
    const flow = q('[data-role="login-flow"]');
    expect(!!flow && flow.dataset.agent === "copilot" && flow.dataset.mode === "device", "应出现 copilot 设备码登录流");
    expect(text(flow).includes("手动打开"), "关掉偏好后应提示手动打开: " + text(flow));
    expect(text(flow.querySelector('[data-role="user-code"]')).length >= 6, "缺设备码");
  });

  await check("A9 完成登录 → 新增账号行、登录流关闭、toast 提示", () => {
    click('[data-action="login-complete"]');
    expect(q('[data-role="login-flow"]') === null, "登录完成后登录流应关闭");
    const card = q('[data-role="auth-card"][data-agent="copilot"]');
    expect(card.querySelectorAll('[data-role="account-row"]').length === 2, "copilot 应有 2 个账号");
    expect(!!card.querySelector('[data-role="account-row"][data-account^="a-copilot-new"]'), "缺新账号行");
    expect(text(toast()).includes("已添加 GitHub Copilot 账号"), "toast 文案不对: " + text(toast()));
  });

  await check("A10 单账号服务 DSH「添加账号」按钮禁用；普通服务可用", () => {
    const dsh = q('[data-action="add-account"][data-agent="dsh"]');
    expect(!!dsh && dsh.disabled === true, "DSH 添加账号按钮应禁用");
    const codex = q('[data-action="add-account"][data-agent="codex"]');
    expect(!!codex && codex.disabled === false, "Codex 添加账号按钮应可用");
  });

  await check("A11 设为默认：codex-2 变默认，codex-1 去掉默认徽标", () => {
    click('[data-action="set-default"][data-account="a-codex-2"]');
    expect(!!q('[data-role="account-row"][data-account="a-codex-2"] .b-accent'), "codex-2 应有默认徽标");
    expect(!q('[data-role="account-row"][data-account="a-codex-1"] .b-accent'), "codex-1 不应再有默认徽标");
    expect(text(toast()).includes("设为 Codex 默认账号"), "toast 文案不对: " + text(toast()));
  });

  await check("A12 切换 App：需关 App 的账号（agy）先走「完全退出」确认抽屉（不再是死路报错）；取消不生效", () => {
    click('[data-action="switch-app"][data-account="a-agy-1"]');
    const dr = q('[data-role="close-app-drawer"]');
    expect(!!dr, "应弹出退出确认抽屉（不能是死路报错）");
    expect(text(dr).includes("完全退出 Antigravity") && text(dr).includes("托盘"), "抽屉文案不对: " + text(dr));
    expect(!!q('[data-action="confirm-switch"]'), "缺「我已退出，继续切换」按钮");
    clickEl(q('[data-role="close-app-drawer"] .dfoot [data-action="close-drawer"]'), "取消切换");
    expect(q('[data-role="close-app-drawer"]') === null, "取消后抽屉应关闭");
  });

  await check("A12b 退出确认抽屉点「我已退出，继续切换」→ 抽屉关闭、toast 报已切换 Antigravity", () => {
    click('[data-action="switch-app"][data-account="a-agy-1"]');
    click('[data-action="confirm-switch"]');
    expect(q('[data-role="close-app-drawer"]') === null, "确认后抽屉应关闭");
    expect(!toast().classList.contains("bad") && text(toast()).includes("已切换 Antigravity 到「jackey@gmail.com」"), "toast 不对: " + text(toast()));
    const row = q('[data-role="account-row"][data-account="a-agy-1"]');
    expect(!!row.querySelector(".b-accent") && !!row.querySelector(".b-ok"), "确认后该账号应为 默认 + 在用");
  });

  await check("A13 切换 App：普通账号成功（不弹「请关闭」）", () => {
    click('[data-action="switch-app"][data-account="a-codex-1"]');
    expect(!toast().classList.contains("bad"), "普通切换不应报错: " + text(toast()));
    expect(text(toast()).includes("已切换 Codex"), "toast 文案不对: " + text(toast()));
  });

  await check("A14 删除影响清单 modal：取消不删；确认后账号消失，默认账号移交给下一个", () => {
    click('[data-action="remove-account"][data-account="a-codex-2"]');
    let modal = q('[data-role="impact-modal"]');
    expect(!!modal, "应弹出影响清单 modal");
    const mt = text(modal);
    ["删除账号", "默认账号", "当前在用", "被引用的供应商", "Key 账号范围"].forEach((k) => expect(mt.includes(k), "影响清单缺字段: " + k));
    click('[data-action="cancel-remove"]');
    expect(q('[data-role="impact-modal"]') === null, "取消后 modal 应关闭");
    expect(!!q('[data-role="account-row"][data-account="a-codex-2"]'), "取消后不应删除账号");

    click('[data-action="remove-account"][data-account="a-codex-2"]');
    click('[data-action="confirm-remove"]');
    expect(q('[data-role="account-row"][data-account="a-codex-2"]') === null, "确认后账号应被删除");
    expect(q('[data-role="impact-modal"]') === null, "确认后 modal 应关闭");
    expect(!!q('[data-role="account-row"][data-account="a-codex-1"] .b-accent'), "默认账号应移交给 codex-1");
    expect(text(toast()).includes("已删除本机保存的登录"), "toast 文案不对: " + text(toast()));
  });

  await check("A15 表格视图：同一份投影列成表；来源筛选只剩授权登录；「在授权中心查看」深链带 agent 筛选", () => {
    click('[data-view="table"]');
    expect(!!q('[data-role="account-table"]'), "表格视图未渲染");
    const all = qa('[data-role="account-table-row"]').length;
    expect(all === 21, `表格应有 21 行（原 21 + 新增 1 - 删除 1），实际 ${all}`);
    click('[data-srcfilter="auth"]');
    const rows = qa('[data-role="account-table-row"]');
    expect(rows.length > 0 && rows.every((r) => r.dataset.source === "auth"), "来源筛选应只剩 auth 行");
    click('[data-action="focus-auth"][data-agent="codex"]');
    expect(q('[data-role="view-switch"] .seg-btn.on').dataset.view === "auth", "应跳到授权中心视图");
    const pill = q('[data-role="agent-filter-pill"]');
    expect(!!pill && text(pill).includes("Codex"), "应带 Codex 筛选 pill");
    expect(qa('[data-role="auth-card"]').length === 1 && q('[data-role="auth-card"]').dataset.agent === "codex", "应只剩 Codex 一张卡");
    expect(text(q('[data-role="deep-link"]')).includes("agent=codex"), "深链应带 agent=codex");
    click('[data-action="clear-agent-filter"]');
    expect(qa('[data-role="auth-card"]').length === 10, "清筛选后应回到 10 张卡");
  });

  await check("A16 管理显示 / 排序抽屉：隐藏 DSH 只影响授权中心卡；可排序；关闭后恢复", () => {
    click('[data-action="manage-order"]');
    expect(!!q('[data-role="order-drawer"]'), "缺排序抽屉");
    const toggle = q('[data-order-toggle="dsh"]');
    expect(!!toggle && toggle.checked, "DSH 默认应显示");
    toggle.click();
    expect(q('[data-role="auth-card"][data-agent="dsh"]') === null, "隐藏后授权中心不应有 DSH 卡");
    expect(qa('[data-role="auth-card"]').length === 9, "应剩 9 张卡");
    q('[data-order-toggle="dsh"]').click();
    expect(qa('[data-role="auth-card"]').length === 10, "重新勾选后应回到 10 张卡");
    click('[data-action="order-down"][data-agent="claude"]');
    expect(q('[data-role="auth-card"]').dataset.agent === "codex", "下移 Claude 后首卡应为 Codex");
    click('[data-action="order-up"][data-agent="claude"]');
    expect(q('[data-role="auth-card"]').dataset.agent === "claude", "上移 Claude 后首卡应回到 Claude");
    clickEl(q('[data-role="order-drawer"] .dhead [data-action="close-drawer"]'), "关闭排序抽屉");
    expect(q('[data-role="order-drawer"]') === null, "排序抽屉应关闭");
  });

  await check("A17 全部刷新 → toast 提示已刷新 10 个授权服务", () => {
    click('[data-action="refresh-all"]');
    expect(text(toast()).includes("已刷新 10 个授权服务"), "toast 文案不对: " + text(toast()));
  });

  await check("A18 主题切换：深色 ↔ 浅色", () => {
    click('[data-action="toggle-theme"]');
    expect(A.doc.documentElement.dataset.theme === "light", "应切到浅色");
    click('[data-action="toggle-theme"]');
    expect(A.doc.documentElement.dataset.theme === "dark", "应切回深色");
  });

  /* ============ B. 供应商页：一张来源卡网格 + 5 段抽屉 ============ */
  const B = await boot();
  const bq = B.q, bqa = B.qa, btext = B.text, bclick = B.click, bclickEl = B.clickEl, btoast = B.toast;

  await check("B0 加载无脚本错误", () => {
    expect(B.pageErrors.length === 0, "页面报错: " + B.pageErrors.join(" | "));
  });

  await check("B1 供应商页：22 张来源卡同网格（3 可编辑 + 4 平台 + 10 授权订阅 + 3 外部 + 2 上游）", () => {
    bclick('.nav-item[data-page="providers"]');
    const cards = bqa('[data-role="provider-card"]');
    expect(cards.length === 22, `应有 22 张来源卡，实际 ${cards.length}`);
    const byKind = {};
    cards.forEach((c) => { byKind[c.dataset.kind] = (byKind[c.dataset.kind] || 0) + 1; });
    expect(byKind.provider === 3, "可编辑供应商应 3 张，实际 " + byKind.provider);
    expect(byKind.platform === 4, "平台卡应 4 张，实际 " + byKind.platform);
    expect(byKind.subscription === 10, "授权订阅卡应 10 张，实际 " + byKind.subscription);
    expect(byKind.external === 3, "外部卡应 3 张，实际 " + byKind.external);
    expect(byKind.upstream === 2, "上游卡应 2 张，实际 " + byKind.upstream);
    expect(bqa('[data-role="providers-grid"] > .scard').length === 22, "所有来源卡应同在一个网格里（不分独立分区）");
  });

  await check("B2 10 家授权订阅卡与授权中心一一对应（同序、同数据），卡上「管理」而非编辑", () => {
    const subs = bqa('[data-role="provider-card"][data-kind="subscription"]');
    expect(subs.map((c) => c.dataset.agent).join(",") === AUTH_ORDER.join(","), "授权订阅卡顺序/集合不对: " + subs.map((c) => c.dataset.agent).join(","));
    subs.forEach((c) => {
      expect(text(c).includes("授权订阅"), c.dataset.agent + " 卡缺「授权订阅」标记");
      expect(!!c.querySelector('[data-action="goto-auth"]'), c.dataset.agent + " 卡缺「管理」入口");
    });
    const codex = bq('[data-role="provider-card"][data-kind="subscription"][data-agent="codex"]');
    expect(btext(codex).includes("codex/*") && btext(codex).includes("可进网关"), "Codex 订阅卡应写明注入 codex/*");
    const kimi = bq('[data-role="provider-card"][data-kind="subscription"][data-agent="kimi"]');
    expect(btext(kimi).includes("入现有上游池"), "Kimi 订阅卡应注明入现有上游池（附带，不新开命名空间）");
    expect(!btext(kimi).includes("kimi/*"), "Kimi 订阅卡不应写成网关注入");
  });

  await check("B3 来源筛选芯片：可编辑 → 3 张；授权订阅 → 10 张；全部 → 22 张", () => {
    bclick('[data-pkind="provider"]');
    expect(bqa('[data-role="provider-card"]').length === 3, "可编辑筛选应 3 张");
    bclick('[data-pkind="subscription"]');
    expect(bqa('[data-role="provider-card"]').length === 10, "授权订阅筛选应 10 张");
    bclick('[data-pkind="all"]');
    expect(bqa('[data-role="provider-card"]').length === 22, "全部应 22 张");
  });

  await check("B4 订阅卡「管理」→ 跳账号页授权中心视图并带 Agent 筛选 pill（同数据，不是第二套）", () => {
    bclickEl(bq('[data-role="provider-card"][data-kind="subscription"][data-agent="kimi"] [data-action="goto-auth"]'), "kimi 订阅卡管理");
    expect(bq('.nav-item.on').dataset.page === "accounts", "应跳到账号页");
    expect(bq('[data-role="view-switch"] .seg-btn.on').dataset.view === "auth", "应落在授权中心视图");
    const pill = bq('[data-role="agent-filter-pill"]');
    expect(!!pill && btext(pill).includes("Kimi"), "应带 Kimi 筛选 pill");
    const cards = bqa('[data-role="auth-card"]');
    expect(cards.length === 1 && cards[0].dataset.agent === "kimi", "应只剩 Kimi 一张授权卡");
    bclick('.nav-item[data-page="providers"]');
    expect(bqa('[data-role="provider-card"]').length === 22, "回到供应商页应仍是 22 张卡");
  });

  await check("B5 打开可编辑供应商：5 段抽屉（基础 / 目录 / 密钥 / 账号池 / 路由）", () => {
    bclick('[data-action="open-provider"][data-provider="pv-anthropic"]');
    const dr = bq('[data-role="provider-drawer"]');
    expect(!!dr, "缺供应商抽屉");
    const segs = [...dr.querySelectorAll('[data-role="drawer-segments"] .dseg-btn')];
    expect(segs.length === 5, `抽屉应 5 段，实际 ${segs.length}`);
    expect(segs.map((s) => s.textContent.replace(/\s+/g, "")).join("|").includes("1基础与身份"), "第 1 段文案不对");
    expect(dr.querySelectorAll('[data-role="form-seg"]').length === 1 && bq('[data-role="form-seg"]').dataset.seg === "1", "默认应在第 1 段");
    bclick('[data-action="provider-seg"][data-seg="3"]');
    expect(bq('[data-role="form-seg"]').dataset.seg === "3", "应切到第 3 段");
    expect(bqa('[data-role="key-row"]').length === 3, "Anthropic 应有 3 条密钥行");
    bclick('[data-action="add-key"]');
    expect(bqa('[data-role="key-row"]').length === 4, "添加密钥后应 4 行");
    B.doc.querySelector('[data-role="provider-drawer"] .dbody').scrollTop = 0;
  });

  await check("B6 账号池段：把「引用的 Agent」切到 Codex → 账号预览显示 Codex 授权账号，预览文案同步；保存后卡片出现账号池 chip", () => {
    bclick('[data-action="provider-seg"][data-seg="4"]');
    const sel = bq("#f-account-agent");
    expect(!!sel, "第 4 段缺 #f-account-agent");
    B.change("#f-account-agent", "codex");
    const pool = bq('[data-role="pool-preview"]');
    expect(!!pool, "选 Codex 后应出现账号池预览");
    expect(pool.querySelectorAll('[data-role="account-row"]').length === 2, "Codex 应显示 2 个授权账号");
    expect(btext(pool).includes("jackey@gmail.com"), "账号池预览缺 Codex 账号名");
    expect(btext(bq('[data-role="resolve-preview"]')).includes("账号池：Codex（2 个账号）"), "生效预览未同步账号池: " + btext(bq('[data-role="resolve-preview"]')));
    expect(!!bq('[data-role="drawer-dirty"]') && !bq('[data-role="drawer-dirty"]').style.display.includes("none"), "改动后应显示「未保存的修改」");
    // 草稿模型：未保存前卡片不变；保存后才落到供应商卡
    expect(!btext(bq('[data-role="provider-card"][data-provider="pv-anthropic"]')).includes("账号池"), "未保存前供应商卡不应先变");
    bclick('[data-action="save-provider"]');
    expect(bq('[data-role="provider-drawer"]') === null, "保存后抽屉应关闭");
    expect(btext(bq('[data-role="provider-card"][data-provider="pv-anthropic"]') || { textContent: "" }).includes("账号池"), "保存后供应商卡应出现账号池 chip");
  });

  await check("B7 并发覆盖：DeepSeek 继承全局 8 → 改 4 → 生效预览变「全局 8 → 本供应商 4」，保存后卡片显示新值", () => {
    expect(bq('[data-role="provider-drawer"]') === null, "B6 保存后抽屉应已关闭");
    bclick('button[data-action="open-provider"][data-provider="pv-deepseek"]');
    bclick('[data-action="provider-seg"][data-seg="5"]');
    const finp = bq("#f-max-concurrency");
    expect(!!finp, "第 5 段缺 #f-max-concurrency");
    expect(finp.value === "", "DeepSeek 默认并发应为空（继承全局）");
    expect(btext(bq('[data-role="resolve-preview"]')).includes("最大并发：继承全局 8"), "初始预览应写继承全局 8: " + btext(bq('[data-role="resolve-preview"]')));
    B.input("#f-max-concurrency", "4");
    expect(btext(bq('[data-role="resolve-preview"]')).includes("全局 8 → 本供应商 4"), "改 4 后预览应显示覆盖: " + btext(bq('[data-role="resolve-preview"]')));
    bclick('[data-action="save-provider"]');
    expect(bq('[data-role="provider-drawer"]') === null, "保存后抽屉应关闭");
    expect(btext(btoast()).includes("已保存「DeepSeek 平台」"), "保存 toast 不对: " + btext(btoast()));
    expect(btext(bq('[data-role="provider-card"][data-provider="pv-deepseek"]')).includes("最大并发 4"), "保存后卡片应显示最大并发 4");
  });

  /* ============ C. 网关 / 额度（三 tab） / 全部导航页真页面 ============ */
  const C = await boot();
  const cq = C.q, cqa = C.qa, ctext = C.text, cclick = C.click;

  await check("C0 加载无脚本错误", () => {
    expect(C.pageErrors.length === 0, "页面报错: " + C.pageErrors.join(" | "));
  });

  await check("C1 网关：五段管线只在顶部画一遍（Resolver → Planner → Gate → Outbound → Accounting）", () => {
    cclick('.nav-item[data-page="gateway"]');
    const pipe = cq('[data-role="pipeline"]');
    expect(!!pipe, "缺五段管线条");
    const pt = ctext(pipe);
    ["Resolver", "Planner", "Gate", "Outbound", "Accounting"].forEach((s) => expect(pt.includes(s), "管线缺 " + s));
    expect(cqa('[data-role="gw-row"]').length === 9, "命名空间应 9 行，实际 " + cqa('[data-role="gw-row"]').length);
  });

  await check("C2 命名空间：Codex 新命名空间带「新」徽标；其余与平台池 / 上游同表", () => {
    const row = cq('[data-role="gw-row"][data-ns="codex"]');
    expect(!!row, "缺 codex 命名空间行");
    expect(ctext(row).includes("新"), "codex 行应带「新」");
    expect(ctext(row).includes("codex/*"), "应写 codex/*");
    const kimi = cq('[data-role="gw-row"][data-ns="kimi"]');
    expect(ctext(kimi).includes("授权"), "kimi 行应注明授权登录入池");
  });

  await check("C3 账号池 tab：来源徽标区分「授权」/「上游 2API」，至少 7 行（5 授权 + 2 上游）", () => {
    cclick('[data-gwtab="pool"]');
    const pool = cq('[data-role="gw-pool"]');
    expect(!!pool, "缺账号池表");
    const rows = cqa('[data-role="gw-pool-row"]');
    expect(rows.length === 7, `账号池应 7 行，实际 ${rows.length}`);
    expect(cqa('[data-role="gw-pool-row"][data-source="auth"]').length === 5, "授权来源应 5 行");
    expect(pool.querySelectorAll(".src-badge.auth").length >= 1, "缺授权徽标");
    expect(ctext(pool).includes("授权") && ctext(pool).includes("上游 2API"), "账号池应区分两种来源");
  });

  await check("C4 额度页：10 张授权服务卡；CapacityMeter ≥ 6 个（复用同一组件）；用量 / 成本两个 tab 为真页面", () => {
    cclick('.nav-item[data-page="quota"]');
    expect(cqa('[data-role="cap-card"]').length === 10, "额度页应有 10 张授权服务卡");
    const meters = cqa('[data-role="capacity-meter"]');
    expect(meters.length >= 6, `CapacityMeter 应 ≥ 6，实际 ${meters.length}`);
    expect(cqa('.meter.wide').length === meters.length, "额度页 meter 应全部为 wide 变体（同组件变体）");
    // 用量 tab：9 行命名空间用量表，占比列复用同一个 CapacityMeter
    cclick('[data-qt="usage"]');
    expect(cq(".stub") === null, "用量 tab 不应再有占位");
    expect(!!cq('[data-role="usage-table"]') && cqa('[data-role="usage-row"]').length === 9, "用量 tab 应有 9 行命名空间用量表");
    const usageText = ctext(cq('[data-role="usage-table"]'));
    expect(usageText.includes("codex/*") && usageText.includes("wb-cn/*") && usageText.includes("tokens"), "用量表应含命名空间与 tokens: " + usageText.slice(0, 90));
    expect(cqa('[data-role="usage-table"] [data-role="capacity-meter"]').length === 9, "用量占比列应复用 CapacityMeter");
    expect(ctext(cq('[data-role="deep-link"]')) === "#/v4/quota?tab=usage", "用量深链不对: " + ctext(cq('[data-role="deep-link"]')));
    // 成本 tab：3 行按量供应商 + 预算 CapacityMeter（只有设了预算的才有）
    cclick('[data-qt="cost"]');
    expect(cq(".stub") === null, "成本 tab 不应再有占位");
    expect(cqa('[data-role="cost-row"]').length === 3, "成本 tab 应 3 行供应商");
    const costText = ctext(cq('#view [data-page="quota"]'));
    expect(costText.includes("¥3.84") && costText.includes("¥108.80"), "成本合计应为今日 ¥3.84 / 本月 ¥108.80");
    expect(cqa('[data-role="cost-table"] [data-role="capacity-meter"]').length === 1, "只有有预算的供应商显示预算 CapacityMeter");
    expect(ctext(cq('[data-role="deep-link"]')) === "#/v4/quota?tab=cost", "成本深链不对");
    cclick('[data-qt="quota"]');
  });

  await check("C5 全部 12 个导航页都是真页面：无占位页，各有 data-page / h1 / 定位副标题，导航高亮与面包屑同步", () => {
    const pages = ["overview","accounts","quota","sessions","gateway","providers","agent-binding","routing","config","automation","plugins","trust"];
    const labels = ["概览","账号","额度","会话","网关","供应商","Agent 绑定","路由","配置与接入","自动化","扩展","隐私与安全"];
    pages.forEach((p, i) => {
      cclick(`.nav-item[data-page="${p}"]`);
      expect(cq(".stub") === null, `${p} 不应再是占位页`);
      expect(cq(".nav-item.on").dataset.page === p, `导航高亮应为 ${p}`);
      const page = cq("#view .page");
      expect(!!page && page.dataset.page === p, `${p} 页根节点 data-page 应为 ${p}`);
      expect(ctext(cq("#view .page-head h1")) === labels[i], `${p} 标题应为「${labels[i]}」，实际「${ctext(cq("#view .page-head h1"))}」`);
      expect(ctext(cq("#view .page-head .sub")).length > 10, `${p} 应有一句定位副标题`);
      expect(ctext(cq("#crumb")) === labels[i], `面包屑应为 ${labels[i]}`);
    });
  });

  await check("C6 不是拼盘：授权中心 / 账号池 / 订阅卡 / 额度页共用同一份 Agent 名与账号名", () => {
    // 抽一个账号名来核对：三处都能查到同一个账号（同数据同投影）
    cclick('.nav-item[data-page="quota"]');
    cclick('[data-qt="quota"]');
    const quotaText = ctext(cq('[data-role="cap-card"][data-agent="kimi"]'));
    expect(quotaText.includes("138****6021"), "额度页缺 Kimi 账号");
    cclick('.nav-item[data-page="accounts"]');
    cclick('[data-view="auth"]');
    expect(ctext(cq('[data-role="auth-card"][data-agent="kimi"]')).includes("138****6021"), "授权中心缺同一账号");
    cclick('.nav-item[data-page="providers"]');
    expect(ctext(cq('[data-role="provider-card"][data-kind="subscription"][data-agent="kimi"]')).includes("138****6021"), "供应商订阅卡缺同一账号");
    expect(ctext(cq('[data-role="provider-card"][data-kind="upstream"][data-agent="kimi"]')).includes("2API"), "供应商上游卡应单独注明 2API");
  });

  /* ============ D. WorkBuddy 切换：平台账号池 / 程序位 / 先退出再切换 ============ */
  const D = await boot();
  const dq = D.q, dqa = D.qa, dtext = D.text, dclick = D.click, dclickEl = D.clickEl, dtoast = D.toast, dchange = D.change;

  await check("D0 加载无脚本错误", () => {
    expect(D.pageErrors.length === 0, "页面报错: " + D.pageErrors.join(" | "));
  });

  await check("D1 服务视图 WorkBuddy 卡：平台池「当前」徽标 + 非当前账号可切换；5 个程序位全展示（WB/IDE/VSC 开，CLI/JB 关）", () => {
    const wb = dq('[data-role="source-card"][data-agent="workbuddy"]');
    expect(!!wb, "缺 WorkBuddy 卡");
    const rows = [...wb.querySelectorAll('[data-source-section="platform"] [data-role="account-row"]')];
    expect(rows.length === 3, "平台池应 3 行");
    const cur = rows.filter((r) => r.dataset.account === "p-wb-cn-1")[0];
    expect(!!cur.querySelector(".b-ok") && cur.querySelector('[data-action="set-current"]') === null, "p-wb-cn-1 应为当前且无切换按钮");
    const other = rows.filter((r) => r.dataset.account === "p-wb-cn-2")[0];
    expect(!other.querySelector(".b-ok") && !!other.querySelector('[data-action="set-current"]'), "非当前账号应有切换按钮");
    const gl = rows.filter((r) => r.dataset.account === "p-wb-gl-1")[0];
    expect(!!gl.querySelector(".b-ok") && gl.querySelector('[data-action="set-current"]') === null, "国际版账号应独立为当前");
    const prog = wb.querySelector('[data-role="wb-programs"]');
    expect(!!prog, "WorkBuddy 卡缺程序位行");
    expect(prog.querySelectorAll("[data-wb-slot]").length === 5, "程序位应 5 个");
    ["WB", "IDE", "VSC"].forEach((s) => expect(prog.querySelector('[data-wb-slot="' + s + '"]').classList.contains("on"), s + " 应默认开"));
    ["CLI", "JB"].forEach((s) => expect(prog.querySelector('[data-wb-slot="' + s + '"]').classList.contains("off"), s + " 应默认关（已走网关 / 未检测）"));
    expect(dqa('[data-role="wb-programs"]').length === 1, "程序位行只应出现在 WorkBuddy 卡");
  });

  await check("D2 平台账号「设为当前」：只影响同 Agent 同一区域（wb-cn），toast 带区域，国际版不动", () => {
    dclick('[data-role="source-card"][data-agent="workbuddy"] [data-action="set-current"][data-account="p-wb-cn-2"]');
    expect(dtext(dtoast()).includes("已切换 国内版 当前账号：qa-bot@corp.cn") && dtext(dtoast()).includes("仅影响 WorkBuddy / 国内版"), "toast 不对: " + dtext(dtoast()));
    const wb = dq('[data-role="source-card"][data-agent="workbuddy"]');
    const cur = wb.querySelector('[data-role="account-row"][data-account="p-wb-cn-2"]');
    expect(cur.classList.contains("two-line"), "平台行应走两行布局");
    expect(!!cur.querySelector(".b-ok") && !cur.querySelector('[data-action="set-current"]'), "p-wb-cn-2 应变成当前");
    const prev = wb.querySelector('[data-role="account-row"][data-account="p-wb-cn-1"]');
    expect(!prev.querySelector(".b-ok") && !!prev.querySelector('[data-action="set-current"]'), "p-wb-cn-1 应让出当前");
    const gl = wb.querySelector('[data-role="account-row"][data-account="p-wb-gl-1"]');
    expect(!!gl.querySelector(".b-ok"), "国际版当前账号不应被影响");
  });

  await check("D3 供应商页平台卡：账号行可切换；「当前 · 账号名」chip 同步；仍 22 张卡", () => {
    dclick('.nav-item[data-page="providers"]');
    const card = dq('[data-role="provider-card"][data-kind="platform"][data-key="workbuddy:wb-cn"]');
    expect(!!card, "缺 WorkBuddy · 国内版 平台卡");
    expect(dtext(card.querySelector('[data-role="platform-current"]')) === "当前 · qa-bot@corp.cn", "当前 chip 未同步: " + dtext(card.querySelector('[data-role="platform-current"]')));
    expect(!!card.querySelector('[data-action="set-current"][data-account="p-wb-cn-1"]'), "供应商页平台卡应可切换");
    dclick('[data-role="provider-card"][data-key="workbuddy:wb-cn"] [data-action="set-current"][data-account="p-wb-cn-1"]');
    expect(dtext(dtoast()).includes("已切换 国内版 当前账号：jackey@corp.cn"), "toast 不对: " + dtext(dtoast()));
    expect(dtext(dq('[data-role="provider-card"][data-key="workbuddy:wb-cn"] [data-role="platform-current"]')) === "当前 · jackey@corp.cn", "切回后 chip 应更新");
    expect(dqa('[data-role="provider-card"]').length === 22, "供应商页仍应 22 张卡");
  });

  await check("D4 表格视图平台行：非当前有「设为当前」，当前行无按钮；授权行仍是「在授权中心查看」", () => {
    dclick('.nav-item[data-page="accounts"]');
    dclick('[data-view="table"]');
    const row = dq('[data-role="account-table-row"][data-account="p-wb-cn-2"]');
    expect(!!row.querySelector('[data-action="set-current"]'), "非当前平台行应有设为当前");
    expect(dq('[data-role="account-table-row"][data-account="p-wb-cn-1"] [data-action="set-current"]') === null, "当前平台行不应有设为当前");
    expect(!!dq('[data-role="account-table-row"][data-account="a-codex-1"] [data-action="focus-auth"]'), "授权行应仍是在授权中心查看");
  });

  await check("D5 WorkBuddy 程序位抽屉：5 槽位、CLI/JB 禁用；换目标账号 + 取消勾 IDE → 主账号与程序位一起切换", () => {
    dclick('[data-view="service"]');
    dclick('[data-action="open-wb-programs"]');
    const dr = dq('[data-role="wb-programs-drawer"]');
    expect(!!dr, "缺程序位抽屉");
    expect(dr.querySelectorAll(".slot-row").length === 5, "应有 5 个程序位槽");
    expect(dr.querySelector('[data-wb-toggle="CLI"]').disabled && dr.querySelector('[data-wb-toggle="JB"]').disabled, "CLI/JB 应禁用");
    expect(dtext(dr).includes("已走本机网关"), "应写明 CLI 走本机网关");
    dchange('[data-role="wb-target"]', "p-wb-cn-2");
    dclickEl(dq('[data-role="wb-programs-drawer"] [data-wb-toggle="IDE"]'), "取消勾选 IDE");
    dclick('[data-action="confirm-wb-programs"]');
    expect(dq('[data-role="wb-programs-drawer"]') === null, "确认后抽屉应关闭");
    expect(dtext(dtoast()).includes("已切换 国内版 当前账号：qa-bot@corp.cn") && dtext(dtoast()).includes("WB / VSC") && dtext(dtoast()).includes("需重启"), "toast 不对: " + dtext(dtoast()));
    const wb = dq('[data-role="source-card"][data-agent="workbuddy"]');
    expect(!!wb.querySelector('[data-account="p-wb-cn-2"] .b-ok'), "主账号应切到 qa-bot");
    expect(wb.querySelector('[data-wb-slot="IDE"]').classList.contains("off") && wb.querySelector('[data-wb-slot="VSC"]').classList.contains("on"), "程序位状态应同步");
  });

  await check("D6 授权中心 WorkBuddy 快照账号「切换」→ 先退出确认抽屉（含托盘）；取消不生效，确认后生效", () => {
    dclick('[data-view="auth"]');
    const wb = dq('[data-role="auth-card"][data-agent="workbuddy"]');
    expect(!!wb, "缺 WorkBuddy 授权卡");
    expect(dtext(wb).includes("桌面端 · 国内版"), "WorkBuddy 授权卡应标注桌面端快照");
    expect(dtext(wb).includes("切换前须退出 WorkBuddy"), "授权卡页脚应提前写明「切换前须退出 WorkBuddy」: " + dtext(wb));
    dclick('[data-role="auth-card"][data-agent="workbuddy"] [data-action="switch-app"]');
    const dr = dq('[data-role="close-app-drawer"]');
    expect(!!dr, "应弹出先退出 App 确认抽屉（而不是直接报错）");
    expect(dtext(dr).includes("完全退出 WorkBuddy") && dtext(dr).includes("托盘"), "抽屉应提示完全退出（含托盘）: " + dtext(dr));
    expect(dtext(dr).includes("我已退出，继续切换"), "缺确认按钮文案");
    dclickEl(dq('[data-role="close-app-drawer"] .dfoot [data-action="close-drawer"]'), "取消");
    expect(dq('[data-role="close-app-drawer"]') === null, "取消后抽屉应关闭");
    expect(!dtext(dtoast()).includes("已切换 WorkBuddy"), "取消不应触发切换");
    dclick('[data-role="auth-card"][data-agent="workbuddy"] [data-action="switch-app"]');
    dclick('[data-action="confirm-switch"]');
    expect(dq('[data-role="close-app-drawer"]') === null, "确认后抽屉应关闭");
    expect(dtext(dtoast()).includes("已切换 WorkBuddy 到「jackey@corp.cn」") && dtext(dtoast()).includes("重新打开 WorkBuddy 生效"), "toast 不对: " + dtext(dtoast()));
    const row = dq('[data-role="auth-card"][data-agent="workbuddy"] [data-role="account-row"][data-account="a-wb-desk"]');
    expect(!!row.querySelector(".b-ok") && !!row.querySelector(".b-accent"), "确认后该账号应为 默认 + 在用");
  });

  await check("D7 授权中心搜索框：输入过滤授权卡且不重建输入框；切视图清空搜索回到 10 张", () => {
    const inp = dq('[data-role="account-search"]');
    expect(!!inp, "授权中心视图应带搜索框");
    D.input('[data-role="account-search"]', "codex");
    const cards = dqa('[data-role="auth-card"]');
    expect(cards.length === 1 && cards[0].dataset.agent === "codex", "授权中心搜 codex 应只剩 1 张卡");
    expect(dq('[data-role="account-search"]') === inp, "搜索输入框不应被重绘");
    dclick('[data-view="table"]');
    dclick('[data-view="auth"]');
    expect(dqa('[data-role="auth-card"]').length === 10, "切视图应清空搜索回到 10 张卡");
  });

  /* ============ E. 其余全部导航页（概览 / 会话 / Agent 绑定 / 路由 / 配置与接入 / 自动化 / 扩展 / 隐私与安全） ============ */
  const E = await boot();
  const eq = E.q, eqa = E.qa, etext = E.text, eclick = E.click, einput = E.input, echange = E.change, etoast = E.toast;
  const efire = (sel, checked) => { const el = eq(sel); if (!el) throw new Error("找不到开关: " + sel); el.checked = checked; el.dispatchEvent(new E.window.Event("change", { bubbles: true })); };

  await check("E0 加载无脚本错误", () => {
    expect(E.pageErrors.length === 0, "页面报错: " + E.pageErrors.join(" | "));
  });

  await check("E1 概览：统计 / 命名空间流量 9 条 / 待处理 3 项（可跳到对应页）/ 最近活动 4 条；清空后新操作重新记流水", () => {
    eclick('.nav-item[data-page="overview"]');
    expect(!!eq('[data-role="overview-page"]'), "缺概览页");
    expect(etext(eq(".stats .stat b")) === "318", "今日请求应为 318: " + etext(eq(".stats .stat b")));
    expect(eqa('[data-role="ov-ns"]').length === 9, "命名空间流量条应 9 条");
    const todos = eqa('[data-role="ov-todo"]');
    expect(todos.length === 3, "待处理应 3 项，实际 " + todos.length);
    const todoText = todos.map((t) => etext(t)).join(" | ");
    ["待重登", "绑定漂移", "供应商停用"].forEach((k) => expect(todoText.includes(k), "待处理缺 " + k + ": " + todoText));
    expect(eqa('[data-role="ov-activity"]').length === 4, "最近活动应 4 条");
    eclick('[data-action="clear-activity"]');
    expect(eqa('[data-role="ov-activity"]').length === 0 && etext(eq('[data-role="overview-page"]')).includes("暂无活动记录"), "清空后应显示暂无活动记录");
    eclick('[data-role="ov-todo"] [data-page="agent-binding"]');
    expect(eq(".nav-item.on").dataset.page === "agent-binding", "待处理「绑定漂移」应跳到 Agent 绑定");
    eclick('.nav-item[data-page="overview"]');
    eclick('[data-role="ov-todo"] [data-action="focus-auth"]');
    const authCards = eqa('[data-role="auth-card"]');
    expect(eq(".nav-item.on").dataset.page === "accounts" && authCards.length === 1 && authCards[0].dataset.agent === "codex", "待重登应跳到授权中心视图并定位 Codex");
    eclick('.nav-item[data-page="overview"]');
    eclick('.page-head [data-action="refresh-all"]');
    const acts = eqa('[data-role="ov-activity"]');
    expect(acts.length === 1 && etext(acts[0]).includes("已刷新 10 个授权服务"), "新操作应记入最近活动: " + (acts[0] ? etext(acts[0]) : "无"));
  });

  await check("E2 会话：列表 6 条 → 搜索不重建输入框 → 按 Agent 筛选 → 进阅读器 → 复制续跑命令 → 删除需弹窗确认", () => {
    eclick('.nav-item[data-page="sessions"]');
    expect(eqa('[data-role="session-row"]').length === 6, "会话应 6 条");
    const inp = eq('[data-role="session-search"]');
    einput('[data-role="session-search"]', "WorkBuddy");
    expect(eqa('[data-role="session-row"]').length === 1, "搜 WorkBuddy 应只剩 1 条");
    expect(eq('[data-role="session-search"]') === inp, "搜索不应重建输入框");
    einput('[data-role="session-search"]', "");
    expect(eqa('[data-role="session-row"]').length === 6, "清空搜索应回到 6 条");
    eclick('[data-session-agent="codex"]');
    expect(eqa('[data-role="session-row"]').length === 2, "筛 Codex 应 2 条");
    eclick('[data-session-agent="all"]');
    eclick('[data-role="session-row"][data-session="s-1"]');
    const rd = eq('[data-role="session-reader"]');
    expect(!!rd && etext(rd).includes("codex/*"), "应进入会话阅读器");
    expect(rd.querySelectorAll(".msg").length === 4, "s-1 应 4 条消息");
    eclick('[data-action="session-resume"]');
    expect(etext(etoast()).includes("codex resume 1"), "续跑命令 toast 不对: " + etext(etoast()));
    eclick('[data-action="session-delete"]');
    expect(!!eq('[data-role="session-delete-modal"]'), "删除应弹确认弹窗");
    eclick('[data-action="session-cancel-delete"]');
    expect(eq('[data-role="session-delete-modal"]') === null && !!eq('[data-role="session-reader"]'), "取消应留在阅读器");
    eclick('[data-action="session-delete"]');
    eclick('[data-action="session-confirm-delete"]');
    expect(eq('[data-role="session-reader"]') === null && eq('[data-role="session-delete-modal"]') === null, "确认删除后应回到列表");
    expect(eqa('[data-role="session-row"]').length === 5, "删除后应剩 5 条");
    expect(etext(etoast()).includes("已删除会话"), "删除 toast 不对: " + etext(etoast()));
  });

  await check("E3 Agent 绑定：14 行 wiring 目标 · chip「已绑定 6 / 14 · 漂移 1」· 未绑定 / mcode 不可写 · 预览抽屉按格式生成托管块 · 改下拉绑定并写入 · 重写消除漂移", () => {
    eclick('.nav-item[data-page="agent-binding"]');
    expect(eqa('[data-role="wiring-row"]').length === 14, "应有 14 行 wiring 目标");
    expect(etext(eq('[data-role="wiring-bound-count"]')) === "已绑定 6 / 14 · 漂移 1", "chip 不对: " + etext(eq('[data-role="wiring-bound-count"]')));
    const cc = eq('[data-role="wiring-row"][data-target="claude-code"]');
    expect(!!cc.querySelector(".b-warn") && etext(cc).includes("漂移"), "claude-code 应显示漂移");
    const oc = eq('[data-role="wiring-row"][data-target="opencode"]');
    expect(oc.querySelector('[data-action="wiring-write"]').disabled, "未绑定目标的写入按钮应禁用");
    const mc = eq('[data-role="wiring-row"][data-target="mcode"]');
    expect(mc.querySelector('[data-wire-ns="mcode"]').disabled && mc.querySelector('[data-action="wiring-write"]').disabled, "mcode 应 fail-closed 不可写");
    // 预览抽屉：toml（已绑定）
    eclick('[data-role="wiring-row"][data-target="codex"] [data-action="wiring-preview"]');
    const dr = eq('[data-role="wiring-drawer"]');
    expect(!!dr, "缺写入预览抽屉");
    const code = etext(dr.querySelector('[data-role="wiring-code"]'));
    expect(code.includes("[model_providers.buddy-switch]") && code.includes("http://127.0.0.1:57892/codex/v1"), "toml 预览不对: " + code);
    eclick('[data-role="wiring-drawer"] .dhead [data-action="close-drawer"]');
    // 预览抽屉：json（未绑定 → default，且抽屉里也不能写入）
    eclick('[data-role="wiring-row"][data-target="opencode"] [data-action="wiring-preview"]');
    const code2 = etext(eq('[data-role="wiring-code"]'));
    expect(code2.includes('"provider"') && code2.includes("http://127.0.0.1:57892/default/v1"), "未绑定目标预览应指向 default: " + code2);
    expect(eq('[data-role="wiring-drawer"] [data-action="wiring-write"]').disabled, "未绑定目标在抽屉里也不能写入");
    eclick('[data-role="wiring-drawer"] .dhead [data-action="close-drawer"]');
    // 改下拉即绑定 → 写入
    echange('[data-wire-ns="opencode"]', "copilot");
    expect(etext(eq('[data-role="wiring-bound-count"]')) === "已绑定 7 / 14 · 漂移 1", "绑定后计数应为 7 / 14: " + etext(eq('[data-role="wiring-bound-count"]')));
    expect(!!eq('[data-role="wiring-row"][data-target="opencode"] .b-ok'), "opencode 应变成已绑定");
    eclick('[data-role="wiring-row"][data-target="opencode"] [data-action="wiring-write"]');
    expect(etext(etoast()).includes("已写入 opencode 托管块 → copilot/*"), "写入 toast 不对: " + etext(etoast()));
    // 重写 claude-code 消除漂移
    eclick('[data-role="wiring-row"][data-target="claude-code"] [data-action="wiring-write"]');
    expect(etext(eq('[data-role="wiring-bound-count"]')) === "已绑定 7 / 14 · 漂移 0", "重写后漂移应清零: " + etext(eq('[data-role="wiring-bound-count"]')));
  });

  await check("E4 路由：4 个 tab 都可用；规则新增 / 删除 / 启停；中间件上移与恢复默认；路由组；What-if 仿真开关驱动结果与应用", () => {
    eclick('.nav-item[data-page="routing"]');
    expect(eqa('[data-role="routing-tabs"] .seg-btn').length === 4, "路由应有 4 个 tab");
    expect(eqa('[data-role="rule-row"]').length === 5, "初始 5 条规则");
    eclick('[data-action="rule-add"]');
    expect(!!eq('[data-role="rule-modal"]'), "新增规则应弹表单弹窗（不再是点一下直接塞一条）");
    expect(E.doc.activeElement === eq("[data-rule-when]"), "弹窗打开后应聚焦第一个输入框");
    eclick('[data-action="rule-create"]');
    expect(!!eq('[data-role="rule-modal"]') && !!eq('[data-role="error-summary"]') && eqa('[data-role="field-err"]').length === 2, "空表单提交应留弹窗并显示错误摘要 + 2 条字段错误");
    expect(eqa('[data-role="rule-row"]').length === 5, "校验失败不应新增规则");
    einput("[data-rule-when]", "header x-tier: cheap");
    einput("[data-rule-do]", "路由到 cheap/* · 加权轮询");
    eclick('[data-action="rule-create"]');
    expect(eq('[data-role="rule-modal"]') === null, "创建成功后弹窗应关闭");
    expect(eqa('[data-role="rule-row"]').length === 6, "新增后 6 条规则");
    const lastRule = eqa('[data-role="rule-row"]')[5];
    expect(etext(lastRule).includes("header x-tier: cheap") && etext(lastRule).includes("路由到 cheap/*"), "新规则应带填写的匹配条件与动作: " + etext(lastRule));
    eclick('[data-role="rule-row"][data-rule="r4"] [data-action="rule-del"]');
    expect(eqa('[data-role="rule-row"]').length === 5 && eq('[data-role="rule-row"][data-rule="r4"]') === null, "删除 r4 后应 5 条且无 r4");
    efire('[data-rule-enabled="r1"]', false);
    expect(etext(etoast()).includes("停用规则"), "停用规则应有 toast: " + etext(etoast()));
    eclick('[data-routetab="mw"]');
    expect(eqa('[data-role="mw-list"]').length === 3, "三段中间件应 3 个列表");
    const order = () => eqa('[data-role="mw-list"][data-mw="on_request"] [data-role="mw-item"]').map((i) => i.dataset.mwId).join(",");
    expect(order() === "privacy-mask,quota-gate,alias,rule", "默认顺序不对: " + order());
    eclick('[data-mw-id="quota-gate"][data-action="mw-up"]');
    expect(order() === "quota-gate,privacy-mask,alias,rule", "上移后顺序不对: " + order());
    eclick('[data-action="mw-reset"]');
    expect(order() === "privacy-mask,quota-gate,alias,rule", "恢复默认顺序不对: " + order());
    eclick('[data-routetab="groups"]');
    expect(eqa('[data-role="group-card"]').length === 3, "应 3 个路由组");
    expect(etext(eq('[data-role="group-card"][data-group="fast/*"]')).includes("codex/*"), "fast/* 应含 codex/*");
    eclick('[data-routetab="sim"]');
    expect(eq('[data-role="sim-result"]').dataset.on === "0" && etext(eq('[data-role="sim-result"]')).includes("—"), "仿真默认关闭应显示 —");
    expect(eq('[data-action="sim-apply"]').disabled, "未开仿真时应用按钮应禁用");
    efire("[data-sim-toggle]", true);
    const simText = etext(eq('[data-role="sim-result"]'));
    expect(eq('[data-role="sim-result"]').dataset.on === "1" && simText.includes("$10.14") && simText.includes("省 18%"), "开启仿真应显示结果: " + simText);
    eclick('[data-action="sim-apply"]');
    expect(etext(etoast()).includes("已应用路由变更"), "应用仿真 toast 不对: " + etext(etoast()));
  });

  await check("E5 配置与接入：端点 / Key 可复制；改全局默认值并保存后，供应商抽屉第 5 段「继承全局」与生效预览同步变化；恢复默认还原", () => {
    eclick('.nav-item[data-page="config"]');
    expect(etext(eq('[data-role="cfg-endpoint"]')) === "http://127.0.0.1:57892/v1", "端点不对");
    expect(etext(eq('[data-role="cfg-key"]')) === "bs-local-••••7f2a", "Key 文案不对");
    eclick('[data-action="copy-text"]');
    expect(etext(etoast()).includes("已复制：http://127.0.0.1:57892/v1"), "复制 toast 不对: " + etext(etoast()));
    einput('[data-gcfg="maxConcurrency"]', "12");
    einput('[data-gcfg="firstTokenMs"]', "45000");
    eclick('[data-action="cfg-save"]');
    expect(etext(etoast()).includes("最大并发 12") && etext(etoast()).includes("45000ms"), "保存 toast 不对: " + etext(etoast()));
    expect(etext(eq('[data-role="cfg-hint"]')).includes("并发 12") && etext(eq('[data-role="cfg-hint"]')).includes("首字 45000ms"), "提示行未同步: " + etext(eq('[data-role="cfg-hint"]')));
    eclick('.nav-item[data-page="providers"]');
    eclick('[data-action="open-provider"][data-provider="pv-deepseek"]');
    expect(!!eq('[data-role="provider-drawer"]'), "应打开供应商抽屉");
    eclick('[data-action="provider-seg"][data-seg="5"]');
    const seg = etext(eq('[data-role="provider-seg-body"]'));
    expect(seg.includes("全局 12") && seg.includes("全局 45000"), "第 5 段应读全局值: " + seg.slice(0, 170));
    expect(etext(eq('[data-role="resolve-preview"]')).includes("继承全局 12"), "生效预览应读全局值: " + etext(eq('[data-role="resolve-preview"]')));
    eclick('[data-role="provider-drawer"] .dhead [data-action="close-drawer"]');
    eclick('.nav-item[data-page="config"]');
    eclick('[data-action="cfg-reset"]');
    expect(etext(eq('[data-role="cfg-hint"]')).includes("并发 8") && etext(eq('[data-role="cfg-hint"]')).includes("首字 30000ms"), "恢复默认不对: " + etext(eq('[data-role="cfg-hint"]')));
    eclick('[data-action="cfg-export"]');
    expect(etext(etoast()).includes("buddy-switch-config.json"), "导出 toast 不对: " + etext(etoast()));
  });

  await check("E6 自动化：3 个 tab；新建规则 / 规则开关 / 立即运行写入运行历史；通知渠道开关 + 测试校验（空 Webhook 报错、填好成功）", () => {
    eclick('.nav-item[data-page="automation"]');
    expect(eqa('[data-role="auto-tabs"] .seg-btn').length === 3, "自动化应 3 个 tab");
    expect(eqa('[data-role="auto-rule-row"]').length === 4, "初始 4 条规则");
    eclick('[data-action="auto-new"]');
    expect(!!eq('[data-role="auto-modal"]'), "新建规则应弹表单弹窗");
    expect(E.doc.activeElement === eq("[data-auto-name]"), "弹窗打开后应聚焦规则名称输入框");
    eclick('[data-action="auto-create"]');
    expect(!!eq('[data-role="auto-modal"]') && !!eq('[data-role="error-summary"]'), "空名称提交应显示错误摘要且不关闭");
    einput("[data-auto-name]", "夜间额度巡检");
    eclick('[data-action="auto-create"]');
    expect(eq('[data-role="auto-modal"]') === null, "创建成功后弹窗应关闭");
    expect(eqa('[data-role="auto-rule-row"]').length === 5, "新建后 5 条规则");
    expect(etext(eqa('[data-role="auto-rule-row"]')[4]).includes("夜间额度巡检"), "新规则应带填写的名称");
    efire('[data-auto-rule="ar4"]', true);
    expect(etext(etoast()).includes("已启用「每周配置加密备份」"), "启用 toast 不对: " + etext(etoast()));
    eclick('[data-role="auto-rule-row"][data-rule="ar1"] [data-action="auto-run-now"]');
    expect(etext(etoast()).includes("已运行「WorkBuddy 每日签到」"), "立即运行 toast 不对: " + etext(etoast()));
    eclick('[data-autotab="runs"]');
    const rows = eqa('[data-role="auto-run-row"]');
    expect(rows.length === 5 && etext(rows[0]).includes("刚刚") && etext(rows[0]).includes("WorkBuddy 每日签到"), "运行历史首行应为刚运行的规则: " + (rows[0] ? etext(rows[0]) : "无"));
    eclick('[data-autotab="notify"]');
    eclick('[data-action="notify-test"]');
    expect(etext(etoast()).includes("已发送测试通知 · 系统通知"), "测试通知 toast 不对: " + etext(etoast()));
    efire('[data-notify="webhook"]', true);
    eclick('[data-action="notify-test"]');
    expect(etext(etoast()).includes("http(s)://"), "空 Webhook 应报错: " + etext(etoast()));
    einput("[data-notify-url]", "https://hooks.example.com/bs");
    eclick('[data-action="notify-test"]');
    expect(etext(etoast()).includes("系统通知 + Webhook"), "带 Webhook 的测试通知文案不对: " + etext(etoast()));
  });

  await check("E7 扩展：Agent 插件 20 张卡可开关（tab 计数 / 摘要 / 置灰同步）；功能插件 10 条（planned 禁用、control-only、外部、可开关）", () => {
    eclick('.nav-item[data-page="plugins"]');
    expect(eqa('[data-role="agent-plugin-card"]').length === 20, "Agent 插件应 20 张");
    expect(etext(eq('[data-role="plugin-tabs"] .seg-btn.on')) === "Agent 插件 20 / 20", "tab 文案不对: " + etext(eq('[data-role="plugin-tabs"] .seg-btn.on')));
    const sum = etext(eq('[data-role="agent-plugin-summary"]'));
    expect(sum.includes("已打开 20 / 20") && sum.includes("提供 2API") && sum.includes("支持签到"), "摘要不对: " + sum);
    efire('[data-plugin-agent="trae"]', false);
    expect(etext(eq('[data-role="plugin-tabs"] .seg-btn.on')) === "Agent 插件 19 / 20", "关掉一个后 tab 应 19 / 20: " + etext(eq('[data-role="plugin-tabs"] .seg-btn.on')));
    expect(eq('[data-role="agent-plugin-card"][data-agent="trae"]').classList.contains("off"), "关掉的插件卡应置灰");
    expect(etext(eq('[data-role="agent-plugin-summary"]')).includes("已打开 19 / 20"), "摘要应同步");
    eclick('[data-plugintab="functions"]');
    expect(eqa('[data-role="fn-plugin-row"]').length === 10, "功能插件应 10 条");
    const text = etext(eq('[data-role="fn-plugin-table"]'));
    ["platform-workbuddy","entry-claude-code","protocol-openai","protocol-anthropic","proto-gemini","export-markdown","routing-rule-engine","middleware-privacy-mask","wiring-agent","feishu-bridge"].forEach((id) => expect(text.includes(id), "缺功能插件 " + id));
    expect(eq('[data-plugin-fn="proto-gemini"]').disabled, "planned 的 proto-gemini 应禁用");
    expect(text.includes("规划中") && text.includes("仅控制面") && text.includes("外部"), "状态徽标应含 规划中 / 仅控制面 / 外部");
    efire('[data-plugin-fn="export-markdown"]', false);
    expect(etext(etoast()).includes("export-markdown") && etext(etoast()).includes("关闭"), "功能插件开关应有 toast: " + etext(etoast()));
  });

  await check("E8 隐私与安全：遮罩总开关联动规则禁用；审计按类型筛选；诊断包生成；危险操作二次确认", () => {
    eclick('.nav-item[data-page="trust"]');
    expect(eqa('[data-role="mask-rule-row"]').length === 4, "遮罩规则应 4 条");
    expect(!eq('[data-mask-rule="idcard"]').disabled && eq('[data-mask-rule="idcard"]').checked === false, "idcard 默认关且可选");
    efire('[data-mask="master"]', false);
    expect(etext(etoast()).includes("隐私遮罩已关闭"), "关闭遮罩应有提示: " + etext(etoast()));
    expect(eq('[data-mask-rule="email"]').disabled, "总开关关闭后规则应禁用");
    efire('[data-mask="master"]', true);
    expect(!eq('[data-mask-rule="email"]').disabled, "重新开启后规则应可用");
    expect(eqa('[data-role="audit-row"]').length === 6, "审计初始 6 条");
    eclick('[data-auditfilter="策略拒绝"]');
    const rows = eqa('[data-role="audit-row"]');
    expect(rows.length === 1 && etext(rows[0]).includes("非白名单"), "策略拒绝应 1 条");
    eclick('[data-auditfilter="all"]');
    expect(eqa('[data-role="audit-row"]').length === 6, "回到全部应 6 条");
    expect(!!eq('[data-role="diag-empty"]'), "初始应显示尚未生成");
    eclick('[data-action="diag-generate"]');
    expect(etext(eq('[data-role="diag-result"]')).includes("diagnostics-2026-12-26.zip"), "诊断包结果文案不对");
    expect(etext(etoast()).includes("已生成脱敏诊断包"), "诊断包 toast 不对");
    eclick('[data-action="danger-clear"]');
    expect(!!eq('[data-role="danger-modal"]'), "应弹危险操作二次确认");
    eclick('[data-action="danger-cancel"]');
    expect(eq('[data-role="danger-modal"]') === null, "取消应关闭弹窗");
    eclick('[data-action="danger-clear"]');
    eclick('[data-action="danger-confirm"]');
    expect(eq('[data-role="danger-modal"]') === null && etext(etoast()).includes("未真正清除"), "确认应关闭并提示");
  });

  await check("E9 跨页同源：绑定漂移清零后概览「待处理」同步减少；Agent 绑定的命名空间下拉 = 网关同一份 9 个命名空间", () => {
    eclick('.nav-item[data-page="overview"]');
    const todos = eqa('[data-role="ov-todo"]');
    const todoText = todos.map((t) => etext(t)).join(" | ");
    expect(todos.length === 2 && !todoText.includes("绑定漂移"), "漂移清零后待处理应 2 项且无绑定漂移: " + todos.length + " / " + todoText);
    eclick('.nav-item[data-page="agent-binding"]');
    const opts = [...eq('[data-wire-ns="codex"]').options].map((o) => o.value).filter(Boolean);
    const opts2 = [...eq('[data-wire-ns="gemini"]').options].map((o) => o.value).filter(Boolean);
    expect(opts.join(",") === opts2.join(",") && opts.length === 9, "绑定下拉应来自同一份 9 个命名空间表: " + opts.length);
    expect(opts.includes("wb-cn") && opts.includes("codex"), "命名空间下拉应含 wb-cn / codex");
  });

  await check("E10 细节：Esc 关闭最上层抽屉 / 弹窗；导航「待重登」徽标是实时数据（不是写死的装饰）", () => {
    eclick('.nav-item[data-page="agent-binding"]');
    eclick('[data-role="wiring-row"][data-target="codex"] [data-action="wiring-preview"]');
    expect(!!eq('[data-role="wiring-drawer"]'), "预览抽屉应打开");
    E.doc.dispatchEvent(new E.window.KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(eq('[data-role="wiring-drawer"]') === null, "Esc 应关闭抽屉");
    eclick('[data-role="wiring-row"][data-target="codex"] [data-action="wiring-preview"]');
    eclick('[data-role="wiring-drawer"] [data-action="wiring-write"]');
    expect(eq('[data-role="wiring-drawer"]') === null, "从抽屉里写入后应关闭抽屉");
    eclick('.nav-item[data-page="trust"]');
    eclick('[data-action="danger-clear"]');
    E.doc.dispatchEvent(new E.window.KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(eq('[data-role="danger-modal"]') === null, "Esc 应关闭危险操作弹窗");
    expect(etext(eq('.nav-item[data-page="accounts"] .nav-badge')) === "1 待重登", "导航徽标应显示 1 待重登: " + etext(eq('.nav-item[data-page="accounts"] .nav-badge')));
  });

  /* ============ F. 交互深度（对齐现行 GUI：命令面板 / 模态栈 / 脏检查 / 校验 / 本页说明 / 焦点保持 / Toast 栈 / 空态） ============ */
  const F = await boot();
  const fq = F.q, fqa = F.qa, ftext = F.text, fclick = F.click, fclickEl = F.clickEl, finput = F.input, fchange = F.change, ftoast = F.toast;
  const fkey = (init) => {
    const ae = F.doc.activeElement && F.doc.activeElement !== F.doc.body ? F.doc.activeElement : F.doc;
    return ae.dispatchEvent(new F.window.KeyboardEvent("keydown", Object.assign({ bubbles: true, cancelable: true }, init)));
  };
  const fesc = () => fkey({ key: "Escape" });

  await check("F0 加载无脚本错误", () => {
    expect(F.pageErrors.length === 0, "页面报错: " + F.pageErrors.join(" | "));
  });

  await check("F1 壳层：skip link / aria-current / 实时徽标；侧栏折叠（按钮 + ⌘B）与 aria-expanded", () => {
    expect(!!fq('[data-role="skip-link"]'), "缺「跳到主要内容」skip link");
    expect(fq("#view").getAttribute("tabindex") === "-1", "主内容区应可编程聚焦");
    expect(fq('.nav-item[data-page="accounts"]').getAttribute("aria-current") === "page", "当前导航应有 aria-current=page");
    expect(fq('.nav-item[data-page="providers"]').getAttribute("aria-current") === null, "非当前导航不应有 aria-current");
    expect(ftext(fq('[data-badge="providers"]')) === "1 停用", "供应商徽标不对: " + ftext(fq('[data-badge="providers"]')));
    expect(ftext(fq('[data-badge="agent-binding"]')) === "1 漂移", "Agent 绑定徽标不对: " + ftext(fq('[data-badge="agent-binding"]')));
    expect(fq('[data-badge="plugins"]').style.display === "none", "扩展待授权默认应隐藏");
    fclick('[data-action="toggle-sidebar"]');
    expect(fq(".app").classList.contains("sidebar-collapsed") && fq('[data-action="toggle-sidebar"]').getAttribute("aria-expanded") === "false", "点折叠后应 collapsed + aria-expanded=false");
    expect(fq('[data-action="toggle-sidebar"]').getAttribute("aria-label") === "展开侧栏", "折叠后 aria-label 应改为展开侧栏");
    fkey({ key: "b", ctrlKey: true });
    expect(!fq(".app").classList.contains("sidebar-collapsed") && fq('[data-action="toggle-sidebar"]').getAttribute("aria-expanded") === "true", "Ctrl/⌘+B 应取消折叠并还原 aria-expanded");
    fclick('[data-role="skip-link"]');
    expect(F.doc.activeElement === fq("#view"), "点跳过导航后焦点应落在主内容区");
  });

  await check("F2 命令面板 ⌘K：分组结果 / 输入过滤（不重建输入框）/ ↑↓ + aria-activedescendant / Esc 分两级清空再关闭 / 关闭还焦 / 回车运行跳转 / 模态打开时不叠加", () => {
    fclick('.nav-item[data-page="overview"]');
    const trigger = fq('[data-action="open-palette"]');
    trigger.focus();
    fkey({ key: "k", ctrlKey: true });
    expect(!!fq('[data-role="palette-dialog"]'), "Ctrl+K 应打开命令面板");
    expect(F.doc.activeElement === fq('[data-role="palette-input"]'), "打开后焦点应在搜索框");
    const groups = fqa(".pal-group").map(g => ftext(g));
    ["页面", "动作", "账号", "供应商"].forEach(g => expect(groups.includes(g), "应含分组 " + g + "（实际 " + groups.join(",") + "）"));
    expect(fqa(".pal-item").length === 44, "默认应列 44 条（12 页 + 8 动作 + 21 账号 + 3 供应商）: " + fqa(".pal-item").length);
    expect(ftext(fq('[data-role="palette-count"]')).includes("44"), "结果计数应为 44: " + ftext(fq('[data-role="palette-count"]')));
    const pinp = fq('[data-role="palette-input"]');
    finput('[data-role="palette-input"]', "路由");
    expect(fq('[data-role="palette-input"]') === pinp, "过滤不应重建输入框（中文输入法不丢组合串）");
    const g2 = fqa(".pal-group").map(g => ftext(g));
    expect(g2.includes("页面") && g2.includes("动作"), "搜「路由」应同时命中页面与动作: " + g2.join(","));
    expect(fq('[data-role="palette-input"]').getAttribute("aria-activedescendant") === "pal-opt-0", "默认高亮第 1 条");
    fkey({ key: "ArrowDown" });
    expect(fq('[data-role="palette-input"]').getAttribute("aria-activedescendant") === "pal-opt-1" && fq("#pal-opt-1").getAttribute("aria-selected") === "true", "↓ 应把 aria-activedescendant 移到第 2 条");
    fkey({ key: "ArrowUp" });
    expect(fq('[data-role="palette-input"]').getAttribute("aria-activedescendant") === "pal-opt-0", "↑ 应回到第 1 条");
    fesc();
    expect(!!fq('[data-role="palette-dialog"]') && fq('[data-role="palette-input"]').value === "", "Esc 有输入时应先清空而不是关闭");
    finput('[data-role="palette-input"]', "跳转到路由");
    expect(fqa(".pal-item").length === 1, "精确搜索应只剩 1 条: " + fqa(".pal-item").length);
    fkey({ key: "Enter" });
    expect(fq('[data-role="palette-dialog"]') === null && fq(".nav-item.on").dataset.page === "routing", "回车运行应关闭面板并跳到路由页");
    const t2 = fq('[data-action="open-palette"]'); t2.focus();
    fkey({ key: "k", ctrlKey: true });
    expect(!!fq('[data-role="palette-dialog"]'), "应再次打开");
    fesc();
    expect(fq('[data-role="palette-dialog"]') === null && F.doc.activeElement === t2, "Esc 关闭后焦点应还原到触发按钮");
    fkey({ key: "k", ctrlKey: true });
    finput('[data-role="palette-input"]', "zzzz-不存在");
    expect(!!fq('[data-role="palette-empty"]') && ftext(fq('[data-role="palette-count"]')).includes("0 条"), "无结果应显示空态 + 0 条");
    fclick('[data-action="palette-clear"]');
    expect(fq('[data-role="palette-input"]').value === "" && fqa(".pal-item").length === 44, "点清空搜索应恢复全部 44 条");
    fclick('[data-action="palette-close"]');
    expect(fq('[data-role="palette-dialog"]') === null, "点遮罩应关闭面板");
    fclick('.nav-item[data-page="providers"]');
    fclick('[data-action="open-provider"][data-provider="pv-anthropic"]');
    fkey({ key: "k", ctrlKey: true });
    expect(fq('[data-role="palette-dialog"]') === null, "抽屉打开时 ⌘K 不应叠加打开面板");
    fclick('[data-role="provider-drawer"] .dhead [data-action="close-drawer"]');
  });

  await check("F3 模态栈：抽屉打开焦点进抽屉（关闭按钮）· Tab / Shift+Tab 在抽屉内循环 · 滚动锁 · Esc 关抽屉并解锁 · 关闭还焦到打开按钮", () => {
    fclick('.nav-item[data-page="providers"]');
    const opener = fq('button[data-action="open-provider"][data-provider="pv-deepseek"]');
    opener.focus();
    fclickEl(opener, "打开 DeepSeek 供应商抽屉");
    expect(!!fq('[data-role="provider-drawer"]'), "抽屉应打开");
    const closeBtn = fq('[data-role="provider-drawer"] .dhead [data-action="close-drawer"]');
    expect(F.doc.activeElement === closeBtn, "抽屉打开后焦点应落在关闭按钮");
    expect(fq("#view").classList.contains("ov-locked"), "抽屉打开时主内容应锁定滚动");
    const fbs = [...fq('[data-role="provider-drawer"]').querySelectorAll("button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled])")];
    const first = fbs[0], last = fbs[fbs.length - 1];
    last.focus();
    const ev1 = new F.window.KeyboardEvent("keydown", { key: "Tab", bubbles: true, cancelable: true });
    F.doc.dispatchEvent(ev1);
    expect(ev1.defaultPrevented && F.doc.activeElement === first, "Tab 到最后一个应绕回抽屉内第一个可聚焦元素");
    const ev2 = new F.window.KeyboardEvent("keydown", { key: "Tab", shiftKey: true, bubbles: true, cancelable: true });
    F.doc.dispatchEvent(ev2);
    expect(ev2.defaultPrevented && F.doc.activeElement === last, "Shift+Tab 在第一个上应绕回最后一个");
    fesc();
    expect(fq('[data-role="provider-drawer"]') === null && !fq("#view").classList.contains("ov-locked"), "Esc 应关闭抽屉并解锁滚动");
    expect(F.doc.activeElement === fq('button[data-action="open-provider"][data-provider="pv-deepseek"]'), "关闭后焦点应还原到打开抽屉的按钮");
  });

  await check("F4 脏检查：改动显示「未保存的修改」；Esc / 点遮罩 → 「放弃未保存的修改？」；继续编辑保留草稿；放弃修改还原；未保存不落盘，保存才落盘", () => {
    fclick('.nav-item[data-page="providers"]');
    fclick('[data-action="open-provider"][data-provider="pv-anthropic"]');
    const nameInp = () => fq('[data-role="provider-drawer"] [data-cfg="name"]');
    const orig = nameInp().value;
    finput('[data-role="provider-drawer"] [data-cfg="name"]', orig + "（改）");
    const chip = fq('[data-role="drawer-dirty"]');
    expect(!!chip && chip.style.display === "", "改动后应显示「未保存的修改」");
    fesc();
    expect(!!fq('[data-role="discard-confirm"]') && !!fq('[data-role="provider-drawer"]'), "Esc 应先弹「放弃未保存的修改？」而不是直接关抽屉");
    expect(F.doc.activeElement === fq('[data-action="discard-stay"]'), "确认层打开后焦点应落在「继续编辑」");
    fclick('[data-action="discard-stay"]');
    expect(fq('[data-role="discard-confirm"]') === null && nameInp().value === orig + "（改）", "继续编辑应保留草稿");
    fclickEl(fq('[data-role="provider-drawer"]').previousElementSibling, "点抽屉遮罩");
    expect(!!fq('[data-role="discard-confirm"]'), "点遮罩也应先触发确认");
    fclick('[data-action="discard-discard"]');
    expect(fq('[data-role="provider-drawer"]') === null, "放弃修改后抽屉应关闭");
    const cardText = () => ftext(fq('[data-role="provider-card"][data-provider="pv-anthropic"]'));
    expect(cardText().includes(orig) && !cardText().includes("（改）"), "放弃后卡片不应带未保存改动");
    fclick('[data-action="open-provider"][data-provider="pv-anthropic"]');
    expect(nameInp().value === orig, "重新打开应还是原值（草稿已丢弃）");
    finput('[data-role="provider-drawer"] [data-cfg="name"]', "Anthropic 自建");
    expect(!!fq('[data-role="discard-confirm"]') === false, "未关闭时不应出现确认层");
    fclick('[data-action="save-provider"]');
    expect(fq('[data-role="provider-drawer"]') === null && cardText().includes("Anthropic 自建"), "保存后卡片名应更新");
  });

  await check("F5 本页说明「?」：12 个页面都有帮助按钮 → 抽屉含 what / 怎么用 / 边界 → 「知道了」关闭且 aria-expanded 同步", () => {
    const pages = ["overview","accounts","quota","sessions","gateway","providers","agent-binding","routing","config","automation","plugins","trust"];
    pages.forEach(p => {
      fclick(`.nav-item[data-page="${p}"]`);
      const btn = fq('.page-head .help-btn[data-action="open-page-help"]');
      expect(!!btn && btn.getAttribute("aria-expanded") === "false", `${p} 页头缺「?」本页说明按钮`);
      fclick('.page-head .help-btn[data-action="open-page-help"]');
      const dr = fq('[data-role="page-help-drawer"]');
      expect(!!dr && ftext(dr).includes("怎么用") && ftext(dr).includes("边界"), `${p} 本页说明抽屉缺「怎么用 / 边界」`);
      expect(btn.getAttribute("aria-expanded") === "true", `${p} 打开后 aria-expanded 应为 true`);
      expect(F.doc.activeElement === dr.querySelector('.dhead [data-action="close-drawer"]'), `${p} 打开本页说明后焦点应在关闭按钮`);
      const kb = [...dr.querySelectorAll("button")].filter(b => ftext(b) === "知道了")[0];
      expect(!!kb, `${p} 本页说明缺「知道了」`);
      fclickEl(kb, "知道了");
      expect(fq('[data-role="page-help-drawer"]') === null && fq('.page-head .help-btn').getAttribute("aria-expanded") === "false", `${p} 点「知道了」应关闭并还原 aria-expanded`);
    });
  });

  await check("F6 Tabs：所有 tab 带 aria-selected；路由页 ←/→ 键切换 tab 并保持焦点", () => {
    fclick('.nav-item[data-page="routing"]');
    const tabs = fqa('[data-role="routing-tabs"] [role="tab"]');
    expect(tabs.length === 4 && tabs[0].getAttribute("aria-selected") === "true" && tabs[1].getAttribute("aria-selected") === "false", "路由 tabs aria-selected 不对");
    tabs[0].focus();
    fkey({ key: "ArrowRight" });
    expect(fq('[data-routetab="mw"]').getAttribute("aria-selected") === "true" && !!fq('[data-role="mw-list"]'), "→ 应切到中间件 tab");
    expect(F.doc.activeElement === fq('[data-routetab="mw"]'), "键盘切换后焦点应留在新 tab 上");
    fkey({ key: "ArrowLeft" });
    expect(fq('[data-routetab="rules"]').getAttribute("aria-selected") === "true" && !!fq('[data-role="rule-row"]'), "← 应切回策略规则 tab");
    fclick('.nav-item[data-page="quota"]');
    expect(fqa('[data-role="quota-tabs"] [role="tab"]').every(t => t.hasAttribute("aria-selected")), "额度 tabs 应全部带 aria-selected");
    fclick('.nav-item[data-page="accounts"]');
    expect(fqa('[data-role="view-switch"] [role="tab"]').every(t => t.hasAttribute("aria-selected")), "账号视图切换应带 aria-selected");
  });

  await check("F7 配置校验：非法值保存被拦下（错误摘要 + aria-invalid + 字段错误 + 焦点首错 + toast bad + 全局值不变 + 输入保留），改回合法保存成功并清错", () => {
    fclick('.nav-item[data-page="config"]');
    const before = ftext(fq('[data-role="cfg-hint"]'));
    finput('[data-gcfg="maxConcurrency"]', "0");
    finput('[data-gcfg="firstTokenMs"]', "500");
    expect(fq('[data-role="cfg-dirty"]').style.display === "", "改动后应出现「有未保存的修改」");
    fclick('[data-action="cfg-save"]');
    expect(!!fq('[data-role="error-summary"]'), "应显示错误摘要");
    expect(fq('[data-gcfg="maxConcurrency"]').getAttribute("aria-invalid") === "true" && fq('[data-gcfg="maxConcurrency"]').classList.contains("invalid"), "非法并发输入应 aria-invalid + invalid");
    expect(fqa('[data-role="field-err"]').length === 2, "应有 2 条字段错误: " + fqa('[data-role="field-err"]').length);
    expect(F.doc.activeElement === fq('[data-gcfg="maxConcurrency"]'), "焦点应落在第一个出错输入框");
    expect(ftext(ftoast()).includes("未保存"), "toast 应提示未保存: " + ftext(ftoast()));
    expect(ftext(fq('[data-role="cfg-hint"]')) === before, "全局值不应被写坏");
    expect(fq('[data-gcfg="maxConcurrency"]').value === "0", "非法输入应保留在输入框里让用户改（不被清空回旧值）");
    finput('[data-gcfg="maxConcurrency"]', "10");
    finput('[data-gcfg="firstTokenMs"]', "30000");
    fclick('[data-action="cfg-save"]');
    expect(fq('[data-role="error-summary"]') === null, "保存成功后错误摘要应消失");
    expect(ftext(fq('[data-role="cfg-hint"]')).includes("并发 10"), "保存后 hint 应更新");
    expect(ftext(ftoast()).includes("已保存全局设置"), "保存成功 toast 不对");
    fclick('[data-action="cfg-reset"]');
    expect(ftext(fq('[data-role="cfg-hint"]')).includes("并发 8"), "恢复默认应回 8");
  });

  await check("F8 表单弹窗：打开聚焦第一个输入框；Esc 关闭并还焦到「新增规则」；重开是空表单；错误摘要 role=alert 且焦点首错", () => {
    fclick('.nav-item[data-page="routing"]');
    const addBtn = fq('[data-action="rule-add"]'); addBtn.focus();
    fclickEl(addBtn, "新增规则");
    expect(F.doc.activeElement === fq("[data-rule-when]"), "打开弹窗应先聚焦第一个输入框");
    finput("[data-rule-when]", "只填一半");
    fesc();
    expect(fq('[data-role="rule-modal"]') === null, "Esc 应关闭表单弹窗");
    expect(F.doc.activeElement === addBtn, "关闭后焦点应还原到「新增规则」按钮");
    fclickEl(addBtn, "新增规则");
    expect(fq("[data-rule-when]").value === "" && fq("[data-rule-do]").value === "", "重开弹窗应是空表单（草稿不残留）");
    fclick('[data-action="rule-create"]');
    expect(fq('[data-role="error-summary"]').getAttribute("role") === "alert" && F.doc.activeElement === fq("[data-rule-when]"), "错误摘要应 role=alert 且焦点落到第一个出错字段");
    fclick('[data-action="rule-cancel"]');
    expect(fq('[data-role="rule-modal"]') === null, "取消应关闭弹窗");
  });

  await check("F9 焦点保持：开关 / 下拉经整页重绘后焦点不丢（与现行 GUI 的 React 重渲染一致）", () => {
    fclick('.nav-item[data-page="plugins"]');
    const cb = fq('[data-plugin-agent="trae"]'); cb.focus();
    cb.checked = false; cb.dispatchEvent(new F.window.Event("change", { bubbles: true }));
    const cb2 = fq('[data-plugin-agent="trae"]');
    expect(cb2 !== cb && cb2.checked === false, "开关应重绘并保持关闭");
    expect(F.doc.activeElement === cb2, "重绘后焦点应仍在同一个开关上");
    fclick('.nav-item[data-page="agent-binding"]');
    const sel = fq('[data-wire-ns="opencode"]'); sel.focus();
    fchange('[data-wire-ns="opencode"]', "copilot");
    const sel2 = fq('[data-wire-ns="opencode"]');
    expect(sel2.value === "copilot" && F.doc.activeElement === sel2, "改下拉后焦点应仍在同一个下拉上");
  });

  await check("F10 Toast 栈：最多 3 条、最新在前、可点 × 关闭", () => {
    fclick('.nav-item[data-page="config"]');
    let guard = 0;
    while (fq('[data-role="toast"]') && guard++ < 10) fclickEl(fq('[data-role="toast"] [data-action="toast-close"]'), "关闭一条 toast");
    expect(fqa('[data-role="toast"]').length === 0, "应能全部关闭");
    const cp = fqa('[data-action="copy-text"]');
    cp[0].click(); cp[0].click(); cp[0].click(); cp[1].click();
    const ts = fqa('[data-role="toast"]');
    expect(ts.length === 3, "最多保留 3 条 toast，实际 " + ts.length);
    expect(ftext(ts[0]).includes("已复制：bs-local") && ftext(ts[1]).includes("已复制：http://127.0.0.1:57892/v1") && ftext(ts[2]).includes("已复制：http://127.0.0.1:57892/v1"), "最新 toast 应在最前、超出 3 条丢最旧: " + ts.map(t => ftext(t)).join(" | "));
    expect(!!ts[0].querySelector('[data-action="toast-close"]'), "toast 应带关闭按钮");
    fclickEl(ts[0].querySelector('[data-action="toast-close"]'), "关闭第一条 toast");
    expect(fqa('[data-role="toast"]').length === 2, "点 × 后应剩 2 条");
  });

  await check("F11 空态可恢复：账号页搜无结果 → 空态带「清空搜索与筛选」→ 点击恢复 20 张卡并聚焦搜索框；会话空态同样可恢复", () => {
    fclick('.nav-item[data-page="accounts"]');
    fclick('[data-view="service"]');
    finput('[data-role="account-search"]', "zzz-no-such-agent");
    expect(!!fq(".empty-list") && !!fq('.empty-list [data-action="reset-account-filters"]'), "空态应带清空按钮");
    fclick('.empty-list [data-action="reset-account-filters"]');
    expect(fq('[data-role="account-search"]').value === "" && fqa('[data-role="source-card"]').length === 20, "清空后应恢复 20 张 Agent 卡，实际 " + fqa('[data-role="source-card"]').length);
    expect(F.doc.activeElement === fq('[data-role="account-search"]'), "清空后焦点应回到搜索框");
    fclick('.nav-item[data-page="sessions"]');
    finput('[data-role="session-search"]', "zzz-no-such-session");
    expect(!!fq('.empty-list [data-action="reset-session-filters"]'), "会话空态应带清空按钮");
    fclick('.empty-list [data-action="reset-session-filters"]');
    expect(fqa('[data-role="session-row"]').length === 6, "会话应恢复 6 条");
  });

  /* ============ 汇总 ============ */
  const failed = results.filter((r) => !r.ok);
  console.log(`\n${results.length - failed.length}/${results.length} 通过` + (failed.length ? `，${failed.length} 失败` : ""));
  if (failed.length) {
    console.log("\n失败项:");
    failed.forEach((f) => console.log(" - " + f.name + ": " + f.error));
    process.exit(1);
  }
})().catch((e) => { console.error(e); process.exit(1); });