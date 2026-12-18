#!/usr/bin/env node
/* 原型验收：迭代功能逻辑与交互原型 v4（2026-12-18，页内聚合分类版）
 *
 * 验收重点：
 *   ① 顶栏无全局「账号空间 / 工作区」切换器；4 组 10 目的地 + 设置
 *   ② 账号页默认聚合全部平台：页内平台筛选 + 按平台 / 区域分组；外部平台无签到动作
 *   ③ 写操作作用域安全：「设为当前」只影响所属 scope；批量签到先确认受影响作用域；添加账号必须显式选平台 + 区域
 *   ④ 额度页聚合所有平台（含豆包外部余额卡）+ 平台筛选；保留 4 个 tab
 *   ⑤ 会话页聚合 + 平台 / 客户端筛选；列表 / 项目树切换
 *   ⑥ 网关：Key 授权作用域、新建 Key 必须显式选作用域、账号池跨平台列、请求日志平台筛选与解释
 *   ⑦ 路由：全局管理 + platform / scope 条件说明 + What-if 样本平台筛选
 *   ⑧ 配置与接入 / 自动化 / 隐私与安全：页内平台 tab（只列有贡献平台）+ 常驻通用能力；Qoder 无隐私 tab；无占位页
 *   ⑨ 扩展页：全局插件清单 + 平台插件分组卡片；外部插件授权流程
 *   ⑩ 设置去向说明、边界说明、命令面板、悬浮窗、设计说明、主题 / 标注 / 侧栏 / 只读
 *
 * 运行：node docs/prototype/verify-iteration-2026-12-v4.cjs
 * 退出码：0 全过 / 1 有 FAIL。
 */
const path = require("node:path");
const fs = require("node:fs");
const { JSDOM, VirtualConsole } = require("jsdom");

const FILE = "iteration-2026-12-v4.html";
const results = [];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function check(name, fn) {
  try {
    const detail = fn();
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
  console.log("\n迭代功能逻辑与交互原型 v4（2026-12）· 行为验收（页内聚合分类版）\n");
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
  const setSelect = (sel, val) => {
    const el = doc.querySelector(sel);
    if (!el) throw new Error("找不到下拉框：" + sel);
    el.value = val;
    el.dispatchEvent(new w.Event("change", { bubbles: true }));
    return el;
  };
  const fill = (sel, val) => {
    const el = doc.querySelector(sel);
    if (!el) throw new Error("找不到输入框：" + sel);
    el.value = val;
    return el;
  };
  const nav = (dest) => click(`[data-act="nav|${dest}"]`);
  const scopeKeys = () => $$(".acct-group").map((el) => el.getAttribute("data-scope"));
  const toastText = () => txt("#toasts");
  const clearToasts = () => { const t = $("#toasts"); if (t) t.innerHTML = ""; };

  check("脚本零异常加载 · v4 版本标识 · 自包含无外链", () => {
    expect(dom.__errors.length === 0, dom.__errors.slice(0, 2).join(" | ") || "jsdom error");
    expect(doc.body.getAttribute("data-prototype-version") === "v4", "缺少 data-prototype-version=v4");
    expect(txt("#sidebar .brand").includes("v4"), "侧栏品牌未显示 v4");
    expect(txt("#view h1") === "概览", "默认页应为概览");
    const src = dom.__source;
    expect(!/<script[^>]+src=|<link[^>]+stylesheet|<img[^>]+src=/i.test(src), "不得引入外链资源");
    expect(src.includes("v4 重新设计层") && src.includes(".v4-subnav") && src.includes(".v4-plugin-hero"), "缺少 v4 样式层");
    return "v4 self-contained";
  });

  check("壳层：顶栏已移除全局账号空间 / 工作区切换器，4 组 10 目的地 + 设置", () => {
    const top = txt("#topbar");
    for (const bad of ["账号空间", "工作区", "自动跟随", "切换账号空间"]) expect(!top.includes(bad), "顶栏仍出现：" + bad);
    expect(!$("#topbar .ctx-menu") && !$("#topbar .scope-btn") && !$("#topbar .ctx-wrap"), "顶栏仍保留旧上下文控件");
    expect(!doc.querySelector('[data-act="popover|scope"]') && !doc.querySelector('[data-act="pick-scope|wb-cn"]'), "仍存在旧 scope 弹层动作");
    for (const act of ["toggle-sidebar", "open-palette", "toggle-companion", "toggle-anno", "open-design-notes", "toggle-theme"]) {
      expect($(`#topbar [data-act="${act}"]`), "顶栏缺少控件：" + act);
    }
    expect($$("#sidebar .nav-item").length === 11, "侧栏应为 10 目的地 + 设置共 11 项");
    const sideBad = txt("#sidebar");
    expect(sideBad.includes("概览") && sideBad.includes("账号") && sideBad.includes("额度") && sideBad.includes("会话") && sideBad.includes("网关") && sideBad.includes("路由"), "侧栏缺少主要目的地");
    expect(!doc.querySelector('[data-role="platform-placeholder"]'), "不应存在整页占位视图");
    return "topbar clean · 11 nav items";
  });

  check("账号页：默认聚合全部平台 · 页内平台筛选 + 按 scope 分组 · 平台徽标", () => {
    nav("accounts");
    expect(JSON.stringify(scopeKeys()) === JSON.stringify(["wb-cn", "wb-global", "trae-cn", "qoder-cn", "doubao"]), "默认应按 5 个 scope 分组：" + scopeKeys().join(","));
    expect($$(".acct-card").length === 14, "应聚合 14 个账号，实际 " + $$(".acct-card").length);
    expect($('[data-role="platform-filter"]'), "缺少页内平台筛选条");
    const filterActs = $$('[data-role="platform-filter"] [data-act]').map((e) => e.getAttribute("data-act"));
    for (const k of ["account-platform|all", "account-platform|workbuddy", "account-platform|trae", "account-platform|qoder", "account-platform|external"]) {
      expect(filterActs.includes(k), "平台筛选缺少：" + k);
    }
    expect(txt('[data-role="account-current-hint"]').includes("按平台独立维护"), "缺少当前账号按平台独立维护提示");
    click('[data-act="account-platform|external"]');
    expect(JSON.stringify(scopeKeys()) === JSON.stringify(["doubao"]), "外部平台筛选应只显示豆包分组");
    expect($$(".acct-card").length === 2, "豆包应有 2 个账号");
    expect(!$('.acct-card [data-act^="account-checkin|"]'), "外部平台账号不应出现签到按钮");
    expect(txt("#view").includes("外部平台 · 独立计费与余额"), "豆包账号备注应说明独立计费");
    click('[data-act="account-platform|trae"]');
    expect(JSON.stringify(scopeKeys()) === JSON.stringify(["trae-cn"]) && $$(".acct-card").length === 3, "Trae 筛选应只显示 trae-cn 的 3 个账号");
    click('[data-act="account-clear"]');
    expect(scopeKeys().length === 5, "清空筛选后应恢复 5 组");
    return "5 scopes · 14 accounts aggregated";
  });

  check("账号作用域写操作：「设为当前」只更新目标账号所属 scope", () => {
    nav("accounts");
    click('[data-act="account-use|trae-work"]');
    expect($('.acct-card[data-account="trae-work"]').classList.contains("current"), "trae-work 应成为 trae-cn 当前账号");
    expect($('.acct-card[data-account="trae-main"]').classList.contains("current") === false, "trae-main 应取消当前标记");
    expect($('.acct-card[data-account="jackey"]').classList.contains("current"), "wb-cn 的当前账号 jackey 不应被改动");
    expect($('.acct-card[data-account="jackey-global"]').classList.contains("current"), "wb-global 的当前账号不应被改动");
    expect($('.acct-card[data-account="qoder-main"]').classList.contains("current"), "qoder-cn 的当前账号不应被改动");
    expect($('.acct-card[data-account="doubao-main"]').classList.contains("current"), "doubao 的当前账号不应被改动");
    expect(txt('[data-role="switch-survival"]').includes("work"), "切号存活确认应记录 trae-work");
    expect(toastText().includes("仅影响该平台 / 区域"), "切号提示应说明只影响该平台 / 区域");
    expect($(".acct-group[data-scope='trae-cn']").textContent.includes("当前 work@example.com"), "trae-cn 分组标题应更新当前账号");
    // 复原 trae-cn 当前账号，避免影响后续用例
    click('[data-act="account-use|trae-main"]');
    return "scope-isolated current switch";
  });

  check("批量签到：先弹确认抽屉列出受影响作用域，确认后仅对非外部作用域记账", () => {
    nav("accounts");
    clearToasts();
    click('[data-act="checkin-all"]');
    expect(txt(".drawer").includes("批量签到 · 确认影响范围"), "应打开批量签到确认抽屉");
    const batchScopes = $$("[data-batch-scope]").map((e) => e.getAttribute("data-batch-scope"));
    expect(JSON.stringify(batchScopes) === JSON.stringify(["wb-cn", "wb-global", "trae-cn", "qoder-cn"]), "确认抽屉应列出 4 个非外部作用域：" + batchScopes.join(","));
    expect(!batchScopes.includes("doubao"), "外部平台不应进入批量签到");
    const before = $('.acct-card[data-account="trae-trial"] .acct-metrics b').textContent;
    click('[data-act="checkin-batch-confirm"]');
    expect(!$(".drawer"), "确认后应关闭抽屉");
    expect(toastText().includes("已按作用域批量签到 9 个账号"), "批量签到应汇总 9 个可签到账号：" + toastText());
    const after = $('.acct-card[data-account="trae-trial"] .acct-metrics b').textContent;
    expect(after === "130" && before === "120", "可签到账号积分应 +10，实际 " + before + " → " + after);
    // 外部平台筛选下打开批量签到：确认按钮应禁用且提示无可用账号
    click('[data-act="account-platform|external"]');
    click('[data-act="checkin-all"]');
    expect($('[data-act="checkin-batch-confirm"]').disabled === true, "外部平台筛选下不应允许确认批量签到");
    expect(txt(".drawer").includes("外部平台账号不支持批量签到"), "外部平台批量签到应给出明确说明");
    click('[data-act="close-drawer"]');
    click('[data-act="account-clear"]');
    return "confirmation drawer · 4 scopes";
  });

  check("添加账号：必须显式选择平台 + 区域（fail-closed），保存后写入对应数据分区", () => {
    nav("accounts");
    clearToasts();
    click('[data-act="open-add-account"]');
    expect($("#acc-platform").value === "", "平台下拉默认应为未选择");
    expect($("#acc-scope-region").options.length === 1 && $("#acc-scope-region").value === "", "未选平台前区域下拉不应有默认值");
    fill("#acc-email", "new-user@example.com");
    click('[data-act="acc-save"]');
    expect(!!$(".drawer"), "未选平台与区域时不应保存");
    expect(toastText().includes("请先显式选择所属平台与区域 / 作用域"), "应提示必须显式选择平台与作用域");
    expect($$(".acct-card").length === 14, "失败校验不应新增账号");
    setSelect("#acc-platform", "trae");
    const regions = Array.from($("#acc-scope-region").options).map((o) => o.value);
    expect(JSON.stringify(regions) === JSON.stringify(["", "trae-cn"]), "切换平台后区域选项应重建：" + regions.join(","));
    setSelect("#acc-scope-region", "trae-cn");
    fill("#acc-email", "new-user@example.com");
    fill("#acc-note", "验收测试账号");
    click('[data-act="acc-save"]');
    expect(!$(".drawer"), "保存成功后应关闭抽屉");
    const traeCards = $$('.acct-group[data-scope="trae-cn"] .acct-card');
    expect(traeCards.length === 4, "trae-cn 应新增到 4 个账号");
    expect(traeCards.some((c) => c.textContent.includes("new-user@example.com") && c.getAttribute("data-scope") === "trae-cn"), "新账号应出现在 trae-cn 分组且带 scope");
    expect($$(".acct-card").length === 15, "总账号数应为 15");
    return "explicit platform + scope required";
  });

  check("额度页：默认聚合全部平台 + 豆包外部余额卡 · 页内平台筛选 · 保留 4 个 tab", () => {
    nav("quota");
    expect($('[data-role="external-balance"]'), "默认聚合应显示外部平台余额卡");
    expect(txt('[data-role="external-balance"]').includes("豆包") && txt('[data-role="external-balance"]').includes("¥86.40"), "外部余额卡应显示豆包与余额");
    expect($$(".tabs .tab").length === 4, "额度页应保留 4 个 tab");
    const filterActs = $$('[data-role="platform-filter"] [data-act]').map((e) => e.getAttribute("data-act"));
    expect(filterActs.includes("quota-platform|all") && filterActs.includes("quota-platform|trae") && filterActs.includes("quota-platform|external"), "额度页缺少平台筛选");
    click('[data-act="quota-platform|workbuddy"]');
    expect(!$('[data-role="external-balance"]'), "筛选 WorkBuddy 时不应显示豆包余额卡");
    expect(txt("#view").includes("WorkBuddy") && !txt("#view").includes("Qoder · 国内版"), "筛选 WorkBuddy 时应只显示 WorkBuddy 账号");
    click('[data-act="quota-platform|trae"]');
    expect(!$('[data-role="external-balance"]'), "筛选 Trae 时不显示豆包余额卡");
    expect(txt("#view").includes("Trae · 国内版"), "筛选 Trae 应显示 Trae 账号徽标");
    click('[data-act="quota-platform|external"]');
    expect($('[data-role="external-balance"]'), "筛选外部平台应显示余额卡");
    click('[data-act="quota-platform|all"]');
    expect($('[data-role="external-balance"]'), "回到全部平台应恢复余额卡");
    return "aggregated quota + external balance";
  });

  check("会话页：聚合全部平台 · 项目平台筛选 + 平台徽标 · 列表 / 项目树", () => {
    nav("sessions");
    expect($$(".session-card").length === 5, "默认应聚合 5 条会话，实际 " + $$(".session-card").length);
    const scopes = $$(".session-card").map((e) => e.getAttribute("data-scope"));
    expect(scopes.includes("wb-cn") && scopes.includes("trae-cn") && scopes.includes("qoder-cn"), "会话应覆盖多平台 scope：" + scopes.join(","));
    expect($(".session-card").textContent.includes("·"), "会话卡应带平台 / 区域徽标");
    click('[data-act="session-platform|workbuddy"]');
    expect($$(".session-card").length === 3, "WorkBuddy 筛选应为 3 条");
    click('[data-act="session-platform|trae"]');
    expect($$(".session-card").length === 1 && $(".session-card").getAttribute("data-scope") === "trae-cn", "Trae 筛选应为 1 条 trae-cn");
    click('[data-act="session-platform|qoder"]');
    expect($$(".session-card").length === 1 && $(".session-card").getAttribute("data-scope") === "qoder-cn", "Qoder 筛选应为 1 条 qoder-cn");
    click('[data-act="session-clear"]');
    expect($$(".session-card").length === 5, "清空筛选应恢复 5 条");
    click('[data-act="session-view|tree"]');
    expect($$(".list-row").length === 5, "项目树应展示 5 条会话");
    expect(txt("#view").includes("Trae") || $(".list-row .chip"), "项目树条目应保留平台徽标");
    click('[data-act="session-view|list"]');
    return "5 sessions · platform filter + tree";
  });

  check("网关：Key 授权作用域显式必选 · 新建 Key 校验 · 账号池跨平台列 · 日志平台筛选与解释", () => {
    nav("gateway");
    click('[data-act="gw-sub|keys"]');
    const keyRowsBefore = $$("[data-key]").length;
    expect(txt("#view").includes("WorkBuddy · 国内版"), "Key 表应显示平台 · 区域作用域");
    clearToasts();
    click('[data-act="open-key-new"]');
    expect($("#key-scope").value === "", "新建 Key 作用域下拉应默认未选择");
    fill("#key-name", "verify-key");
    click('[data-act="save-key"]');
    expect(!!$(".drawer") && toastText().includes("请选择授权作用域"), "未选作用域时不得创建 Key");
    expect($$("[data-key]").length === keyRowsBefore, "校验失败不应新增 Key");
    setSelect("#key-scope", "wb-global");
    click('[data-act="save-key"]');
    expect(!$(".drawer"), "选择作用域后应创建成功");
    expect($$("[data-key]").length === keyRowsBefore + 1, "Key 数量应 +1");
    expect(txt("#view").includes("WorkBuddy · 国际版"), "新 Key 应绑定 wb-global");
    clearToasts();
    click('[data-act="gw-sub|pool"]');
    expect(txt("#view").includes("账号池（跨平台统一入口）"), "账号池应为跨平台统一入口");
    expect(txt("#view thead").includes("平台"), "账号池表格应有平台列");
    expect(txt("#view").includes("Trae") && txt("#view").includes("Qoder"), "账号池应包含 Trae / Qoder 账号");
    click('[data-act="gw-sub|logs"]');
    expect($$("[data-log]").length === 5, "请求日志应聚合 5 条");
    expect(txt("#view thead").includes("平台 / 区域"), "日志表应有平台 / 区域列");
    click('[data-act="log-platform|qoder"]');
    expect($$("[data-log]").length === 1 && $("[data-log]").getAttribute("data-scope") === "qoder-cn", "Qoder 日志筛选应剩 1 条");
    click('[data-act="open-trace|4"]');
    expect(txt(".drawer").includes("qoder-cn") && txt(".drawer").includes("Qoder"), "请求解释抽屉应显示平台 / 作用域");
    click('[data-act="close-drawer"]');
    click('[data-act="log-clear"]');
    expect($$("[data-log]").length === 5, "清空日志筛选应恢复 5 条");
    return "key scope required · cross-platform pool · log filter";
  });

  check("路由：全局管理 · platform / scope 条件说明 · What-if 样本平台筛选", () => {
    nav("routing");
    expect(txt("#view").includes("platform = workbuddy") && txt("#view").includes("scope = wb-cn"), "规则页应说明 platform / scope 条件");
    expect(!doc.querySelector('[data-role="platform-placeholder"]'), "路由页不应出现外部平台占位");
    click('[data-act="route-tab|sim"]');
    expect(txt("#view").includes("近 7 天 · 428 条"), "全部平台样本应为 428 条");
    click('[data-act="sim-platform|trae"]');
    expect(txt("#view").includes("近 7 天 · 74 条"), "Trae 样本应为 74 条");
    click('[data-act="sim-platform|qoder"]');
    expect(txt("#view").includes("近 7 天 · 42 条"), "Qoder 样本应为 42 条");
    click('[data-act="sim-platform|external"]');
    expect(txt("#view").includes("近 7 天 · 0 条"), "外部平台样本应为 0 条");
    click('[data-act="sim-platform|all"]');
    click('[data-act="sim-toggle"]');
    expect(txt('[data-role="sim-cost"]').includes("$10.14"), "开启仿真后应显示预计成本");
    click('[data-act="sim-apply"]');
    expect(txt("#view").includes("已应用"), "仿真应用后应显示已应用");
    return "global routing · sample platform filters";
  });

  check("配置与接入：页内平台 tab（WorkBuddy / Trae / Qoder）+ 常驻通用能力 · 项目 Profile 仍可用", () => {
    nav("config");
    const tabs = $$('[data-role="nav-group-platforms"] .v4-subtab').map((e) => e.textContent.replace(/\s+/g, " ").trim());
    expect(tabs.some((t) => t.includes("WorkBuddy")) && tabs.some((t) => t.includes("Trae")) && tabs.some((t) => t.includes("Qoder")) && tabs.some((t) => t.includes("通用能力")), "平台 tab 应含 3 平台 + 通用能力：" + tabs.join(" | "));
    expect(!tabs.some((t) => t.includes("豆包")), "配置页不应出现豆包平台 tab");
    expect(!doc.querySelector('[data-role="platform-placeholder"]'), "不应存在占位页");
    expect($('[data-role="plugin-contrib"]').textContent.includes("WorkBuddy 平台插件"), "默认应显示 WorkBuddy 插件分区");
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "workbuddy" && $('[data-role="platform-section"]').getAttribute("data-section") === "account", "配置默认分区应为 WorkBuddy 账号与登录");
    click('[data-act="v4-tab|config:p:workbuddy:cli"]');
    expect($('[data-role="platform-section"]').getAttribute("data-section") === "cli" && txt("#view").includes("CodeBuddy CLI"), "WorkBuddy CLI 分区应切换");
    click('[data-act="v4-platform|config:trae"]');
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "trae" && $('[data-role="plugin-contrib"]').textContent.includes("Trae 平台插件"), "应切换到 Trae 配置分区");
    click('[data-act="v4-platform|config:qoder"]');
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "qoder", "应切换到 Qoder 配置分区");
    click('[data-act="v4-platform-generic|config"]');
    expect($('[data-role="generic-contrib"]'), "应切换到通用能力");
    const genSections = $$('[data-role="nav-group-sections"] .v4-subtab').map((e) => e.textContent.trim());
    expect(JSON.stringify(genSections) === JSON.stringify(["项目配置", "客户端接入", "内容库", "预设包"]), "通用能力分区应为 4 项：" + genSections.join(","));
    // 默认项目已绑定；先解除绑定验证空态，再重新绑定验证 Profile 生效与继承链
    expect(txt("#view").includes(".buddy/profile.json") && txt("#view").includes("已生效"), "项目 Profile 默认应已生效");
    expect(txt("#view").includes("全局默认") && txt("#view").includes("项目覆盖"), "继承链应显示全局默认 → 数据作用域 → 项目覆盖");
    click('[data-act="pick-project|none"]');
    expect(txt("#view").includes("未绑定项目"), "应可解除项目绑定回到全局默认");
    click('[data-act="pick-project|workbuddy-switch"]');
    expect(txt("#view").includes(".buddy/profile.json") && txt("#view").includes("已生效"), "重新绑定后项目 Profile 应生效");
    return "3 platform tabs + generic";
  });

  check("自动化：页内平台 tab + 通用能力 · WorkBuddy 分区配置保存 · 通用规则新建", () => {
    nav("automation");
    const tabs = $$('[data-role="nav-group-platforms"] .v4-subtab').map((e) => e.textContent.replace(/\s+/g, " ").trim());
    expect(tabs.some((t) => t.includes("WorkBuddy")) && tabs.some((t) => t.includes("Trae")) && tabs.some((t) => t.includes("Qoder")) && tabs.some((t) => t.includes("通用能力")), "自动化平台 tab 不完整");
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "workbuddy", "自动化默认应为 WorkBuddy 分区");
    click('[data-act="v4-tab|automation:p:workbuddy:checkin"]');
    expect($('[data-role="platform-section"]').getAttribute("data-section") === "checkin", "应切到签到与积分分区");
    const sw = $('[data-act="v4-toggle|wbAutoCheckin"]');
    expect(sw, "缺少自动签到开关");
    const before = sw.getAttribute("aria-checked");
    sw.click();
    const after = $('[data-act="v4-toggle|wbAutoCheckin"]').getAttribute("aria-checked");
    expect(before !== after, "自动签到开关应切换");
    expect(toastText().includes("已开启") || toastText().includes("已关闭"), "平台插件设置切换应提示");
    click('[data-act="v4-platform|automation:trae"]');
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "trae", "应切到 Trae 自动化分区");
    click('[data-act="v4-platform|automation:qoder"]');
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "qoder", "应切到 Qoder 自动化分区");
    click('[data-act="v4-platform-generic|automation"]');
    expect($('[data-role="generic-contrib"]'), "应切到自动化通用能力");
    expect(txt("#view").includes("自动化规则") && txt("#view").includes("通知渠道") && txt("#view").includes("运行历史"), "通用自动化应保留规则 / 通知渠道 / 运行历史");
    const rulesBefore = $$("[data-auto]").length;
    click('[data-act="gen-auto-new"]');
    expect(txt(".drawer").includes("新建自动化规则"), "应打开新建规则抽屉");
    fill("#auto-name", "验收新规则");
    click('[data-act="save-auto"]');
    expect($$("[data-auto]").length === rulesBefore + 1, "保存后自动化规则应 +1");
    return "platform tabs + generic rules";
  });

  check("隐私与安全：平台 tab 只列 WorkBuddy / Trae（Qoder 无分区不出现）· 通用隐私能力常驻", () => {
    nav("trust");
    const tabs = $$('[data-role="nav-group-platforms"] .v4-subtab').map((e) => e.textContent.replace(/\s+/g, " ").trim());
    expect(tabs.some((t) => t.includes("WorkBuddy")) && tabs.some((t) => t.includes("Trae")) && tabs.some((t) => t.includes("通用能力")), "隐私页平台 tab 应含 WorkBuddy / Trae / 通用能力");
    expect(!tabs.some((t) => t.includes("Qoder")), "Qoder 无隐私分区，不应出现平台 tab");
    expect(!tabs.some((t) => t.includes("豆包")), "豆包不应出现在隐私页平台 tab");
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "workbuddy", "隐私页默认应显示 WorkBuddy 分区");
    click('[data-act="v4-platform|trust:trae"]');
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "trae", "应切到 Trae 隐私分区");
    click('[data-act="v4-platform-generic|trust"]');
    expect($('[data-role="generic-contrib"]'), "应切到通用隐私能力");
    const genSections = $$('[data-role="nav-group-sections"] .v4-subtab').map((e) => e.textContent.trim());
    expect(JSON.stringify(genSections) === JSON.stringify(["隐私遮罩", "审计", "诊断包", "出站监视", "同步与远程"]), "通用隐私分区不完整：" + genSections.join(","));
    click('[data-act="v4-tab|trust:gen:mask"]');
    click('[data-act="mask-mode|block"]');
    expect(txt("#view").includes("已阻断"), "隐私遮罩 block 模式应显示阻断结果");
    click('[data-act="mask-mode|mask"]');
    expect(txt("#view").includes("{{KEY_"), "隐私遮罩 mask 模式应显示占位符");
    expect(!doc.querySelector('[data-role="platform-placeholder"]'), "隐私页不应出现外部平台占位");
    return "WorkBuddy + Trae only · generic 5";
  });

  check("扩展：全局插件清单 + 平台插件分组卡片 · 外部扩展授权不回归", () => {
    nav("plugins");
    expect(!txt("#view").includes("按账号空间切换，"), "不应再出现按账号空间切换的旧描述");
    expect($('[data-role="platform-plugin-group"]'), "缺少平台功能插件分组卡片");
    const groups = $$("[data-plugin-group]").map((e) => e.getAttribute("data-plugin-group"));
    expect(JSON.stringify(groups) === JSON.stringify(["workbuddy", "trae", "qoder"]), "平台插件分组应为 workbuddy / trae / qoder");
    expect(txt('[data-role="platform-plugin-group"]').includes("豆包（外部平台）"), "分组卡应说明豆包外部平台不产生占位");
    expect($$("[data-plugin]").length >= 9, "扩展页应保留全局插件清单");
    expect($('[data-plugin="feishu-bridge"]'), "应保留外部扩展 feishu-bridge");
    click('[data-act="open-consent"]');
    expect(txt(".drawer").includes("能力授权") || txt(".drawer").includes("feishu-bridge"), "应打开授权抽屉");
    click('[data-act="consent|always"]');
    expect(txt('[data-role="plugin-status"]').includes("已授权（始终）"), "授权后状态应更新");
    click('[data-act="plugin-tab|permissions"]');
    expect(txt("#view").includes("始终允许"), "权限台账应记录始终允许");
    click('[data-act="plugin-tab|runtime"]');
    const snapBefore = txt('[data-role="plugin-snapshot"]');
    click('[data-act="plugin-reload"]');
    expect(txt('[data-role="plugin-snapshot"]') !== snapBefore, "热重载应更新快照");
    click('[data-act="open-platform-dest|config:qoder"]');
    expect(txt("#view h1") === "配置与接入" && $('[data-role="platform-section"]').getAttribute("data-plugin") === "qoder", "平台分组卡片应可跳到对应配置分区");
    return "global plugins + platform groups";
  });

  check("概览 / 设置 / 边界说明 / 设计说明 / 命令面板 / 悬浮窗 / 外观控件", () => {
    nav("overview");
    expect($('[data-role="overview-platforms"]') && txt('[data-role="overview-platforms"]').includes("3 个平台插件"), "概览应显示平台覆盖");
    expect(txt('[data-role="overview-plugin"]').includes("WorkBuddy 17") && txt('[data-role="overview-plugin"]').includes("Trae 10") && txt('[data-role="overview-plugin"]').includes("Qoder 6"), "概览应显示平台插件贡献");
    expect($(".inbox-item .chip"), "概览收件箱应带平台徽标");
    nav("settings");
    expect($('[data-role="settings-plugins"]'), "设置页应保留平台功能插件说明");
    expect(txt('[data-role="settings-plugins"]').includes("页内平台 tab") && txt('[data-role="settings-plugins"]').includes("豆包"), "设置页应说明平台插件页内分类与豆包边界");
    click('[data-act="open-axes"]');
    const axes = $$(".axis-card").map((e) => e.getAttribute("data-axis"));
    expect(JSON.stringify(axes) === JSON.stringify(["data", "config", "cap"]), "边界说明应为 平台与数据作用域 / 项目 Profile / 扩展");
    expect(txt(".drawer").includes("不设顶栏全局账号空间切换器") && txt(".drawer").includes("不是插件"), "边界说明应包含顶栏收敛与边界");
    click('[data-act="close-drawer"]');
    click('[data-act="open-design-notes"]');
    expect(txt(".drawer").includes("无全局切换器，页内聚合分类") && txt(".drawer").includes("外部平台不再占位") && txt(".drawer").includes("写操作作用域安全"), "设计说明应覆盖 v4 本轮变更");
    click('[data-act="close-drawer"]');
    // 命令面板
    click('[data-act="open-palette"]');
    fill("#palette-input", "账号空间");
    $("#palette-input").dispatchEvent(new w.Event("input", { bubbles: true }));
    expect(txt("#palette-list").includes("没有匹配"), "命令面板不应再有账号空间切换动作");
    fill("#palette-input", "项目配置");
    $("#palette-input").dispatchEvent(new w.Event("input", { bubbles: true }));
    expect(txt("#palette-list").includes("打开项目配置"), "命令面板应能跳到项目配置");
    click('[data-act="pal-run|0"]');
    expect(txt("#view h1") === "配置与接入" && $('[data-role="generic-contrib"]'), "命令面板跳转项目配置应落在通用能力");
    // 悬浮窗
    click('[data-act="toggle-companion"]');
    expect($(".companion") && txt(".companion").includes("全部平台"), "悬浮窗应聚合展示全部平台");
    expect(txt(".companion").includes("临期积分"), "悬浮窗应保留临期积分汇总");
    click('[data-act="toggle-companion"]');
    // 外观 / 标注 / 侧栏
    const themeBefore = doc.documentElement.classList.contains("dark");
    click('[data-act="toggle-theme"]');
    expect(doc.documentElement.classList.contains("dark") !== themeBefore, "主题切换应生效");
    click('[data-act="toggle-theme"]');
    const annoBefore = doc.body.classList.contains("anno-on");
    click('[data-act="toggle-anno"]');
    expect(doc.body.classList.contains("anno-on") !== annoBefore, "标注开关应生效");
    click('[data-act="toggle-sidebar"]');
    expect($("#sidebar").classList.contains("collapsed"), "侧栏折叠应生效");
    click('[data-act="toggle-sidebar"]');
    return "overview · settings · palette · companion · shell controls";
  });

  check("全程无运行时异常", () => {
    expect(dom.__errors.length === 0, dom.__errors.slice(0, 3).join(" | ") || "no errors");
    return "no errors";
  });

  const pass = results.filter((r) => r.ok).length;
  console.log(`\n结果：${pass} / ${results.length} 通过`);
  if (pass < results.length) {
    console.log("失败项：");
    results.filter((r) => !r.ok).forEach((r) => console.log(` - ${r.name}: ${r.error}`));
    process.exit(1);
  }
})();