#!/usr/bin/env node
/* 原型验收：迭代功能逻辑与交互原型 v5（2026-12-18，在 v4 上整合供应商 + Agent 绑定）
 *
 * 验收重点：
 *   ⓪ v5 整合（本轮新增）：统一网关子导航 7 项（独立网关保持 5 项）、供应商页（我的供应商 + 平台只读投影）、
 *      76 条 magpie 预设 + 2 自定义两步抽屉添加、参数校验、OAuth 内联状态机、独立端口冲突、删除级联、
 *      Agent 绑定 / 漂移重应用 / 解绑、Agent 专用 Key 联动、网关停止阻断、只读拦截、命令面板与设计说明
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
 * 运行：node docs/prototype/verify-iteration-2026-12-v5.cjs
 * 退出码：0 全过 / 1 有 FAIL。
 */
const path = require("node:path");
const fs = require("node:fs");
const { JSDOM, VirtualConsole } = require("jsdom");

const FILE = "iteration-2026-12-v5.html";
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
  console.log("\n迭代功能逻辑与交互原型 v5（2026-12）· 行为验收（v4 全量 + 供应商 / Agent 绑定整合）\n");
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

  await check("脚本零异常加载 · v4 版本标识 · 自包含无外链", () => {
    expect(dom.__errors.length === 0, dom.__errors.slice(0, 2).join(" | ") || "jsdom error");
    expect(doc.body.getAttribute("data-prototype-version") === "v5", "缺少 data-prototype-version=v5");
    expect(txt("#sidebar .brand").includes("v5"), "侧栏品牌未显示 v5");
    expect(txt("#view h1") === "概览", "默认页应为概览");
    const src = dom.__source;
    expect(!/<script[^>]+src=|<link[^>]+stylesheet|<img[^>]+src=/i.test(src), "不得引入外链资源");
    expect(src.includes("v4 重新设计层") && src.includes(".v4-subnav") && src.includes(".v4-plugin-hero"), "缺少 v4 样式层");
    expect(src.includes("v5 整合层") && src.includes(".pv-card") && src.includes(".ag-row") && src.includes("PROVIDER_PRESETS"), "缺少 v5 整合层");
    return "v5 self-contained";
  });

  await check("壳层：顶栏已移除全局账号空间 / 工作区切换器，4 组 10 目的地 + 设置", () => {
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

  await check("账号页：默认聚合全部平台 · 页内平台筛选 + 按 scope 分组 · 平台徽标", () => {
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

  await check("账号作用域写操作：「设为当前」只更新目标账号所属 scope", () => {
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

  await check("批量签到：先弹确认抽屉列出受影响作用域，确认后仅对非外部作用域记账", () => {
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

  await check("添加账号：必须显式选择平台 + 区域（fail-closed），保存后写入对应数据分区", () => {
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

  await check("额度页：默认聚合全部平台 + 豆包外部余额卡 · 页内平台筛选 · 保留 4 个 tab", () => {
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

  await check("会话页：聚合全部平台 · 项目平台筛选 + 平台徽标 · 列表 / 项目树", () => {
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

  await check("网关：Key 授权作用域显式必选 · 新建 Key 校验 · 账号池跨平台列 · 日志平台筛选与解释", () => {
    nav("gateway");
    click('[data-act="gw-sub|keys"]');
    const keyRowsBefore = $$("[data-key]").length;
    expect(txt("#view").includes("WorkBuddy · 国内版"), "Key 表应显示平台 · 区域作用域");
    expect(txt("#view").includes("Agent 专用") && txt('#view [data-key="k-uni-1"]').includes("deepseek") && txt("#view").includes("deepseek-chat"), "密钥表应展示 Agent 专用 Key、供应商命名空间与模型白名单");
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

  await check("路由：全局管理 · platform / scope 条件说明 · What-if 样本平台筛选", () => {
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

  await check("配置与接入：页内平台 tab（WorkBuddy / Trae / Qoder）+ 常驻通用能力 · 项目 Profile 仍可用", () => {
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

  await check("自动化：页内平台 tab + 通用能力 · WorkBuddy 分区配置保存 · 通用规则新建", () => {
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

  await check("隐私与安全：平台 tab 只列 WorkBuddy / Trae（Qoder 无分区不出现）· 通用隐私能力常驻", () => {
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

  await check("扩展：全局插件清单 + 平台插件分组卡片 · 外部扩展授权不回归", () => {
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

  await check("概览 / 设置 / 边界说明 / 设计说明 / 命令面板 / 悬浮窗 / 外观控件", () => {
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
    expect(txt(".drawer").includes("供给侧：供应商") && txt(".drawer").includes("需求端：Agent 绑定") && txt(".drawer").includes("76 条 magpie 预设"), "设计说明应覆盖 v5 供应商 / Agent 绑定整合（09–11）");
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

/* ======================================================================
     v5 新增：供应商（供给端）+ Agent 绑定（需求端）整合验收
     ====================================================================== */
  const typeInto = (sel, val) => { const el = $(sel); if (!el) throw new Error("找不到输入框：" + sel); el.value = val; el.dispatchEvent(new w.Event("input", { bubbles: true })); };
  const setCheck = (sel, on) => { const el = $(sel); if (!el) throw new Error("找不到复选框：" + sel); if (el.checked !== on) { el.checked = on; el.dispatchEvent(new w.Event("change", { bubbles: true })); } };

  await check("v5 · 统一网管子导航 7 项 · 独立网关保持 5 项 · 概览供给/消费快捷卡", () => {
    nav("gateway");
    click('[data-act="gw-type|independent"]');
    expect(JSON.stringify($$(".tabs .tab").map((e) => e.textContent.trim())) === JSON.stringify(["概览", "密钥", "模型目录", "账号池", "请求日志"]), "独立网关应保持 5 项子导航");
    expect(!$('[data-role="gw-quick-pv"]'), "独立网关概览不应出现供应商 / Agent 绑定入口");
    click('[data-act="gw-type|unified"]');
    const tabs = $$(".tabs .tab").map((e) => e.textContent.trim());
    expect(JSON.stringify(tabs) === JSON.stringify(["概览", "供应商", "Agent 绑定", "命名空间", "密钥", "账号池", "请求日志"]), "统一网关子导航应为 7 项：" + tabs.join(" / "));
    expect(txt("#view").includes("供给侧 · 供应商与 Agent 绑定"), "统一网关概览应显示供给侧卡片");
    const quick = txt('[data-role="gw-quick-pv"]');
    expect(quick.includes("5 / 6 已启用") && quick.includes("2 / 4 已绑定") && quick.includes("5 个平台账号池命名空间"), "概览快捷卡应显示供应商与 Agent 绑定统计：" + quick);
    return "7 unified tabs · 5 independent tabs · quick card";
  });

  await check("v5 · 供应商页：统计条 · 6 张供应商卡 · 5 个平台只读投影（来自真实命名空间，不虚构平台）", () => {
    click('[data-act="gw-sub|u-prov"]');
    expect($$("[data-provider]").length === 6, "我的供应商应有 6 张卡，实际 " + $$("[data-provider]").length);
    expect($$("[data-platform-provider]").length === 5, "平台只读投影应为 5 个命名空间，实际 " + $$("[data-platform-provider]").length);
    expect(!$('[data-platform-provider="doubao"]'), "豆包是外部平台而非统一网关命名空间，不应投影为供应商");
    const sum = txt('[data-role="pv-summary"]');
    expect(sum.includes("5 / 6") && sum.includes("5 个命名空间") && sum.includes("57892") && sum.includes("2 / 4"), "统计条应显示供应商 5/6、5 个命名空间、:57892 与 Agent 2/4：" + sum);
    const ds = txt('[data-provider="deepseek"]');
    expect(ds.includes("OpenAI Chat") && ds.includes("Anthropic") && ds.includes("deepseek-chat") && ds.includes("已保存"), "DeepSeek 卡应显示协议徽标、模型与掩码 Key：" + ds);
    expect(!ds.includes("sk-demo-1234"), "卡片不得显示 API Key 原值");
    expect(txt('[data-provider="mistral"]').includes("已授权"), "Mistral 应显示 OAuth 已授权");
    expect($('[data-provider="copilot"]').classList.contains("hot") && txt('[data-provider="copilot"]').includes("需重新授权"), "Copilot 应高亮 OAuth 授权过期");
    expect(txt('[data-provider="ollama"]').includes("连接失败"), "Ollama 应显示上次连接失败");
    expect(txt('[data-provider="openrouter"]').includes("独立端口 57893"), "OpenRouter 应显示独立端口 57893");
    expect($('[data-provider="siliconflow"] [data-act="pv-toggle|siliconflow"]').getAttribute("aria-checked") === "false", "硅基流动默认应为停用");
    const wb = txt('[data-platform-provider="wb-cn"]');
    expect(wb.includes("只读") && wb.includes("账号 4 个") && wb.includes("可用 3") && wb.includes("deepseek-chat"), "wb-cn 投影应只读并显示 4 账号 / 可用 3 / 模型：" + wb);
    expect(txt('[data-platform-provider="trae-global"]').includes("暂无可用账号"), "trae-global 无账号应提示暂无可用账号");
    expect(!$('[data-platform-provider="wb-cn"] [data-act^="pv-toggle"]') && !$('[data-platform-provider="wb-cn"] [data-act^="pv-edit"]'), "平台投影卡不得出现编辑 / 启停开关");
    return "6 providers · 5 read-only platform projections";
  });

  await check("v5 · 添加供应商（一）：76 条 magpie 预设 + 2 自定义 · 搜索与类型分段 · 地区切换 · 保存后自动拉取模型", async () => {
    clearToasts();
    click('[data-act="pv-add"]');
    expect(txt(".drawer .drawer-title") === "添加供应商 · 选择预设", "应打开选择预设抽屉");
    expect($$(".pv-preset").length === 78, "全部预设应为 78 项（76 内置 + 2 自定义），实际 " + $$(".pv-preset").length);
    expect(txt('[data-role="pv-preset-count"]') === "78 条", "计数应为 78 条");
    expect(txt(".drawer").includes("厂商 44 / 聚合 25 / 本机 6 / 远程 1"), "抽屉应写明预设来源与口径");
    click('[data-act="pv-kind|vendor"]');
    expect($$(".pv-preset").length === 44, "厂商类应为 44 条，实际 " + $$(".pv-preset").length);
    click('[data-act="pv-kind|relay"]');
    expect($$(".pv-preset").length === 25, "聚合类应为 25 条，实际 " + $$(".pv-preset").length);
    click('[data-act="pv-kind|all"]');
    typeInto("#pv-preset-search", "kimi");
    expect($$(".pv-preset").length >= 1 && $$(".pv-preset").some((b) => /Kimi/i.test(b.textContent)), "搜索 kimi 应命中 Kimi 预设");
    typeInto("#pv-preset-search", "zzz-no-such");
    expect($$(".pv-preset").length === 0 && txt(".drawer").includes("没有匹配的预设"), "无结果应给出空态与自定义建议");
    typeInto("#pv-preset-search", "");
    click('[data-act="pv-pick|zhipu"]');
    expect(txt(".drawer .drawer-title") === "添加供应商 · Zhipu GLM", "应进入第 2 步表单");
    expect($("#pv-name").value === "Zhipu GLM" && $("#pv-id").value === "zhipu", "应预填显示名与建议标识：" + $("#pv-id").value);
    expect(txt('[data-role="pv-steps"]').includes("填写配置与凭据"), "步骤条应高亮第 2 步");
    const regionOpts = $$("#pv-region option").map((o) => o.textContent);
    expect(regionOpts.length === 2 && regionOpts[1].includes("Coding Plan"), "应带地区切换（Pay as you go / Coding Plan）：" + regionOpts.join(" | "));
    expect($("#pv-chat").value === "https://open.bigmodel.cn/api/paas/v4", "默认地区 Chat URL 应为按量计费地址：" + $("#pv-chat").value);
    setSelect("#pv-region", "1");
    expect($("#pv-chat").value === "https://open.bigmodel.cn/api/coding/paas/v4" && $("#pv-responses").value === "https://open.bigmodel.cn/api/v1", "切换地区应替换 Base URL：" + $("#pv-chat").value);
    typeInto("#pv-name", "智谱 GLM（验收）");
    typeInto("#pv-apikey", "sk-test-zhipu-0001");
    setCheck('[data-pv-field="dedicatedEnabled"]', true);
    expect($("#pv-port") && $("#pv-port").value === "57894", "独立端口应从 57894 起自动分配，实际 " + ($("#pv-port") ? $("#pv-port").value : "无"));
    click('[data-act="pv-save"]');
    expect(!$(".drawer"), "保存成功后应关闭抽屉");
    expect($$("[data-provider]").length === 7, "供应商应 +1 = 7");
    const card = $('[data-provider="zhipu"]');
    expect(!!card, "新供应商 zhipu 应出现在列表");
    const ct = txt('[data-provider="zhipu"]');
    expect(ct.includes("智谱 GLM（验收）") && ct.includes("独立端口 57894") && ct.includes("已保存"), "新卡片应显示名称、独立端口与掩码 Key：" + ct);
    expect(!ct.includes("sk-test-zhipu-0001"), "API Key 不得回显原值");
    expect(toastText().includes("已添加「智谱 GLM（验收）」"), "应提示已添加并启用命名空间：" + toastText());
    await sleep(260);
    expect(w.__v5.getState().providers.find((p) => p.id === "zhipu").models.length === 3, "保存后应异步拉取 3 个 zhipu 模型");
    expect(txt('[data-provider="zhipu"]').includes("glm-5"), "卡片应显示拉取到的模型");
    return "78 presets · search · region switch · saved + fetched";
  });

  await check("v5 · 添加供应商（二）：校验就地报错（显示名 / 保留字 / 平台冲突 / 前缀冲突 / URL / 端口冲突）· 修复后保存", () => {
    clearToasts();
    click('[data-act="pv-add"]');
    click('[data-act="pv-pick|custom-api"]');
    expect(txt(".drawer .drawer-title").includes("自定义 API Key 兼容端点"), "应进入自定义 API 表单");
    expect($("#pv-id").value === "my-provider", "自定义预设默认标识应为 my-provider，实际 " + $("#pv-id").value);
    const before = $$("[data-provider]").length;
    click('[data-act="pv-save"]');
    expect(!!$(".drawer") && txt('[data-role="pv-error"]').includes("请填写显示名"), "空显示名应就地报错");
    typeInto("#pv-name", "验收自定义");
    typeInto("#pv-id", "wb-cn");
    click('[data-act="pv-save"]');
    expect(txt('[data-role="pv-error"]').includes("平台命名空间冲突"), "与平台命名空间冲突应报错：" + txt('[data-role="pv-error"]'));
    typeInto("#pv-id", "api");
    click('[data-act="pv-save"]');
    expect(txt('[data-role="pv-error"]').includes("保留字"), "保留字应报错：" + txt('[data-role="pv-error"]'));
    typeInto("#pv-id", "deep");
    click('[data-act="pv-save"]');
    expect(txt('[data-role="pv-error"]').includes("互为前缀"), "前缀冲突应报错：" + txt('[data-role="pv-error"]'));
    typeInto("#pv-id", "my-custom");
    click('[data-act="pv-save"]');
    expect(txt('[data-role="pv-error"]').includes("至少填写一条 Base URL"), "缺 Base URL 应报错：" + txt('[data-role="pv-error"]'));
    typeInto("#pv-chat", "http://api.example.com/v1");
    click('[data-act="pv-save"]');
    expect(txt('[data-role="pv-error"]').includes("非回环地址必须使用 https://"), "非回环 http 应报错：" + txt('[data-role="pv-error"]'));
    typeInto("#pv-chat", "https://api.example.com/v1");
    setCheck('[data-pv-field="dedicatedEnabled"]', true);
    typeInto("#pv-port", "57892");
    click('[data-act="pv-save"]');
    expect(txt('[data-role="pv-error"]').includes("统一网关占用") && txt('[data-role="pv-error"]').includes("provider_port_conflict"), "统一网关端口冲突应报错：" + txt('[data-role="pv-error"]'));
    typeInto("#pv-port", "57893");
    click('[data-act="pv-save"]');
    expect(txt('[data-role="pv-error"]').includes("已被 OpenRouter 占用"), "独立端口与其它供应商冲突应报错：" + txt('[data-role="pv-error"]'));
    expect($$("[data-provider]").length === before, "校验失败期间不得新增供应商");
    typeInto("#pv-port", "58001");
    typeInto("#pv-models", "my-model-a\nmy-model-b");
    click('[data-act="pv-save"]');
    expect(!$(".drawer"), "修复后应保存成功并关闭抽屉");
    expect($$("[data-provider]").length === before + 1, "供应商应 +1");
    const card = txt('[data-provider="my-custom"]');
    expect(card.includes("验收自定义") && card.includes("独立端口 58001") && card.includes("my-model-a") && card.includes("API Key"), "新供应商卡片内容不完整：" + card.slice(0, 160));
    expect(w.__v5.getState().providers.find((p) => p.id === "my-custom").chatBaseUrl === "https://api.example.com/v1", "应保存自定义 Chat URL");
    return "inline validation ×9 · saved my-custom :58001";
  });

  await check("v5 · 添加供应商（三）：OAuth 2.0 内联状态机（未授权拦截 → 等待 → 拒绝 → 重试 → 成功 → 保存）", () => {
    clearToasts();
    click('[data-act="pv-add"]');
    expect(txt(".drawer .drawer-title") === "添加供应商 · 选择预设", "应重新打开选择预设抽屉");
    click('[data-act="pv-kind|custom"]');
    expect($$(".pv-preset").length === 2, "自定义类应为 2 项");
    click('[data-act="pv-pick|custom-oauth"]');
    expect($("#pv-id").value === "my-oauth", "自定义 OAuth 默认标识应为 my-oauth");
    typeInto("#pv-name", "验收 OAuth");
    typeInto("#pv-chat", "https://oauth.example.com/v1");
    typeInto("#pv-oauth-authorize", "https://oauth.example.com/authorize");
    typeInto("#pv-oauth-token", "https://oauth.example.com/token");
    click('[data-act="pv-save"]');
    expect(txt('[data-role="pv-error"]').includes("请先完成 OAuth 登录授权"), "未授权不应保存：" + txt('[data-role="pv-error"]'));
    click('[data-act="pv-oauth|start"]');
    expect($('[data-role="pv-oauth"]').getAttribute("data-oauth-status") === "waiting" && txt('[data-role="pv-oauth"]').includes("等待 OAuth 授权"), "应进入等待授权状态");
    click('[data-act="pv-oauth|denied"]');
    expect($('[data-role="pv-oauth"]').getAttribute("data-oauth-status") === "denied" && txt('[data-role="pv-oauth"]').includes("access_denied"), "拒绝后应显示 access_denied 并可重试");
    click('[data-act="pv-oauth|start"]');
    expect($('[data-role="pv-oauth"]').getAttribute("data-oauth-status") === "waiting", "重试应回到等待状态");
    click('[data-act="pv-oauth|ok"]');
    expect($('[data-role="pv-oauth"]').getAttribute("data-oauth-status") === "ok" && txt('[data-role="pv-oauth"]').includes("OAuth 已授权"), "模拟成功后应显示已授权");
    click('[data-act="pv-save"]');
    expect(!$(".drawer"), "授权成功后应可保存");
    const card = $('[data-provider="my-oauth"]');
    expect(!!card && txt('[data-provider="my-oauth"]').includes("OAuth") && txt('[data-provider="my-oauth"]').includes("已授权") && txt('[data-provider="my-oauth"]').includes("jackey@example.com"), "OAuth 供应商卡片应显示账号与已授权：" + (card ? txt('[data-provider="my-oauth"]') : ""));
    return "oauth waiting → denied → ok → saved";
  });

  await check("v5 · OAuth 重新授权（Copilot needs_reauth → ok）· 编辑供应商（硅基流动启用，标识只读，Key 掩码占位）", () => {
    clearToasts();
    expect($('[data-provider="copilot"]').classList.contains("hot"), "Copilot 默认应为需重新授权（hot）");
    click('[data-act="pv-reauth|copilot"]');
    expect(txt(".drawer .drawer-title") === "重新授权 · GitHub Copilot（OAuth）", "应打开重新授权抽屉");
    expect(txt(".drawer").includes("已过期") && txt(".drawer").includes("Device Code"), "抽屉应显示过期状态与设备码流程");
    click('[data-act="pv-oauth|start"]');
    expect($('[data-role="pv-oauth"]').getAttribute("data-oauth-status") === "waiting" && txt(".drawer").includes("WDJB-MJHT"), "设备码流程应显示演示设备码");
    click('[data-act="pv-oauth|ok"]');
    expect($('[data-role="pv-oauth"]').getAttribute("data-oauth-status") === "ok", "重新授权应成功");
    click('[data-act="close-drawer"]');
    expect(!$('[data-provider="copilot"]').classList.contains("hot") && txt('[data-provider="copilot"]').includes("已授权") && !txt('[data-provider="copilot"]').includes("需重新授权"), "Copilot 卡片应恢复正常已授权");
    expect(w.__v5.getState().providers.find((p) => p.id === "copilot").oauth.state === "ok", "copilot.oauth.state 应为 ok");

    click('[data-act="pv-edit|siliconflow"]');
    expect(txt(".drawer .drawer-title") === "编辑供应商 · 硅基流动", "应打开编辑供应商抽屉");
    expect($("#pv-id").readOnly === true, "编辑时标识应为只读");
    expect($("#pv-apikey").placeholder.includes("已保存") && $("#pv-apikey").placeholder.includes("••••"), "已保存 Key 应以掩码占位：" + $("#pv-apikey").placeholder);
    expect($('[data-pv-field="enableNamespace"]').checked === false, "硅基流动默认未启用");
    setCheck('[data-pv-field="enableNamespace"]', true);
    const countBefore = $$("[data-provider]").length;
    click('[data-act="pv-save"]');
    expect(!$(".drawer") && $$("[data-provider]").length === countBefore, "保存编辑不应新增供应商");
    expect(!$('[data-provider="siliconflow"]').classList.contains("off") && $('[data-provider="siliconflow"] [data-act="pv-toggle|siliconflow"]').getAttribute("aria-checked") === "true", "保存后硅基流动卡片应移除 off 且开关为启用");
    expect(w.__v5.getState().providers.find((p) => p.id === "siliconflow").apiKeyHint === "sk-••••7c1d", "未填新 Key 时不得覆盖原有 Key 掩码");
    return "copilot reauth · siliconflow edit";
  });

  await check("v5 · 删除供应商级联：影响清单（解绑 Agent / 吊销 Key / 移除命名空间）→ 确认后清理干净", () => {
    clearToasts();
    const keysBefore = w.__v5.getState().keys.length;
    expect($$("[data-provider]").length === 9, "删除前应有 9 个供应商，实际 " + $$("[data-provider]").length);
    click('[data-act="pv-ask-delete|deepseek"]');
    expect(txt(".drawer .drawer-title") === "删除供应商 · 影响确认", "应打开删除影响确认抽屉");
    expect(txt('[data-role="pv-delete-impact"]').includes("3 类引用"), "影响提示应写明清理 3 类引用：" + txt('[data-role="pv-delete-impact"]'));
    const impact = txt(".drawer");
    expect(impact.includes("Claude Code") && impact.includes("全量测试 Key") && impact.includes("deepseek/"), "影响清单应列出 Claude Code、全量测试 Key 与命名空间：" + impact);
    expect(txt(".drawer").includes("k-uni-1") && txt(".drawer").includes("k-uni-2") && txt(".drawer").includes("~/.claude/settings.json"), "影响清单应列出 Key id 与还原的配置文件路径");
    expect(txt('[data-act="pv-delete-confirm"]').includes("1 绑定 · 2 Key"), "确认按钮应汇总影响数量");
    click('[data-act="pv-delete-confirm"]');
    expect(!$(".drawer") && !$('[data-provider="deepseek"]'), "确认后应删除并关闭抽屉");
    expect($$("[data-provider]").length === 8, "供应商应从 9 减为 8，实际 " + $$("[data-provider]").length);
    expect(toastText().includes("已删除 DeepSeek；解绑 1 个 Agent；吊销 2 把 Key"), "应汇总级联结果：" + toastText());
    const st = w.__v5.getState();
    expect(!st.keys.some((k) => k.scopes.includes("deepseek")), "引用 deepseek 的 Key 应全部吊销");
    expect(st.keys.length === keysBefore - 2, "Key 数应 -2");
    expect(st.clients["claude-code"] === "not-wired" && !st.bindings["claude-code"], "Claude Code 应解绑且客户端状态回 not-wired");
    click('[data-act="gw-sub|u-agents"]');
    expect($('[data-agent="claude-code"]').getAttribute("data-state") === "unbound", "Claude Code 行应变为未绑定");
    expect($('#ag-provider-claude-code option[value="deepseek"]') === null, "下拉不应再有已删除的 deepseek");
    click('[data-act="gw-sub|u-keys"]');
    expect(!$('[data-key="k-uni-1"]') && !$('[data-key="k-uni-2"]') && !!$('[data-key="k-uni-3"]'), "密钥表应移除 k-uni-1 / k-uni-2，保留 k-uni-3");
    click('[data-act="gw-sub|u-ns"]');
    expect(!$('[data-ns="deepseek"]') && !!$('[data-ns="wb-cn"]') && !!$('[data-ns="zhipu"][data-ns-kind="provider"]'), "命名空间表应移除 deepseek，保留平台命名空间与供应商 zhipu");
    expect(txt('#view [data-ns="zhipu"]').includes("供应商"), "供应商命名空间行应带「供应商」标记");
    return "cascade delete · 1 agent + 2 keys + namespace";
  });

  await check("v5 · Agent 绑定：四行状态来自 clients 单一真源 · 漂移差异与重新应用 · 平台投影与禁用项", () => {
    click('[data-act="gw-sub|u-agents"]');
    expect(txt('[data-role="ag-count"]').includes("已绑定 1 / 4"), "删除 deepseek 后应只剩 1 个绑定：" + txt('[data-role="ag-count"]'));
    expect($('[data-agent="codex"]').getAttribute("data-state") === "drifted", "Codex 应为已漂移");
    const drift = txt('[data-agent="codex"] [data-role="ag-drift"]');
    expect(drift.includes("- model: deepseek-chat") && drift.includes("+ model: openrouter/deepseek/deepseek-chat"), "漂移框应显示实际值与期望值：" + drift);
    expect(txt('[data-agent="claude-code"]').includes("未绑定") && !$('[data-agent="claude-code"] [data-role="ag-drift"]'), "Claude Code 已解绑，不应显示漂移");
    expect(txt('[data-agent="dsh"]').includes("未检测到配置文件"), "DSH 应标注未检测到配置文件");
    const opts = $$("#ag-provider-opencode option");
    const traeG = opts.find((o) => o.value === "trae-global");
    expect(traeG && traeG.disabled, "trae-global 无可用账号，选项应禁用");
    expect(opts.some((o) => o.value === "__add__"), "供应商下拉应带「＋ 添加供应商…」");
    expect(opts.some((o) => o.value === "wb-cn") && opts.some((o) => o.value === "zhipu"), "下拉应含平台投影与我的供应商");
    expect($("#ag-model-opencode").disabled === true && $('#ag-provider-opencode').value === "", "未选供应商时模型下拉应禁用");
    expect(txt('[data-agent="codex"] [data-act="ag-apply|codex"]') === "重新应用", "漂移行主按钮应为「重新应用」");
    click('[data-act="ag-apply|codex"]');
    expect($('[data-agent="codex"]').getAttribute("data-state") === "bound" && !$('[data-agent="codex"] [data-role="ag-drift"]'), "重新应用后漂移应消除并变为已生效");
    expect(txt('[data-agent="codex"]').includes("openrouter/deepseek/deepseek-chat"), "Codex 行应显示写入的模型 id");
    expect(w.__v5.getState().clients["codex"] === "wired", "clients.codex 应为 wired");
    expect(!w.__v5.getState().bindings["codex"].drift, "重新应用后漂移记录应清除");
    return "4 rows · drift diff · reapply";
  });

  await check("v5 · 绑定 Agent：选供应商自动带出模型 · 自动建 Agent 专用 Key（密钥页可见）· 平台账号池投影可绑定 wb-cn", () => {
    clearToasts();
    const st = w.__v5.getState();
    const keysBefore = st.keys.length;
    setSelect("#ag-provider-opencode", "openrouter");
    expect($("#ag-model-opencode").value === "deepseek/deepseek-chat", "选 OpenRouter 后模型应自动选第一项：" + $("#ag-model-opencode").value);
    click('[data-act="ag-apply|opencode"]');
    expect($('[data-agent="opencode"]').getAttribute("data-state") === "bound", "OpenCode 应变为已生效");
    expect(toastText().includes("OpenCode 已绑定 OpenRouter / deepseek/deepseek-chat"), "应提示绑定结果与写入路径：" + toastText());
    expect(w.__v5.getState().keys.length === keysBefore + 1, "应新增一把 Agent 专用 Key");
    const nk = w.__v5.getState().keys.find((k) => k.client === "opencode");
    expect(!!nk && nk.dedicated && nk.scopes[0] === "openrouter" && nk.models[0] === "deepseek/deepseek-chat" && nk.token.indexOf("bs_uni_") === 0, "专用 Key 应按命名空间 + 模型白名单授权");
    expect(txt('[data-agent="opencode"]').includes("OpenRouter / deepseek/deepseek-chat") && txt('[data-agent="opencode"]').includes("专用 Key") && txt('[data-agent="opencode"]').includes(nk.id), "行内应显示绑定供应商 / 模型与专用 Key id");
    click('[data-act="gw-sub|u-keys"]');
    const keyRow = txt('#view [data-key="' + nk.id + '"]');
    expect(keyRow.includes("OpenCode · OpenRouter") && keyRow.includes("Agent 专用") && keyRow.includes("openrouter") && keyRow.includes("deepseek/deepseek-chat"), "密钥页应显示 Agent 专用标记、命名空间与模型白名单：" + keyRow);
    click('[data-act="gw-sub|u-agents"]');
    setSelect("#ag-provider-dsh", "wb-cn");
    expect($("#ag-model-dsh").value === "deepseek-chat", "选 WorkBuddy 国内版投影后模型应为 deepseek-chat：" + $("#ag-model-dsh").value);
    const keysBefore2 = w.__v5.getState().keys.length;
    click('[data-act="ag-apply|dsh"]');
    expect($('[data-agent="dsh"]').getAttribute("data-state") === "bound", "DSH 应绑定平台命名空间");
    expect(txt('[data-agent="dsh"]').includes("WorkBuddy 国内版 / deepseek-chat") && txt('[data-agent="dsh"]').includes("http://127.0.0.1:57892"), "DSH 行应显示平台供应商与网关地址");
    expect(w.__v5.getState().keys.length === keysBefore2 + 1 && w.__v5.getState().clients["dsh"] === "wired", "平台绑定同样建专用 Key 并置 wired");
    return "bind openrouter (dedicated key) · bind platform wb-cn";
  });

  await check("v5 · 从 Agent 行「＋ 添加供应商…」：建议标识 ollama-2 · 本地供应商拉取失败保留空模型并阻断应用 · 解绑（吊销 / 保留专用 Key）", async () => {
    clearToasts();
    setSelect("#ag-provider-claude-code", "__add__");
    expect(!!$(".drawer") && txt(".drawer .drawer-title") === "添加供应商 · 选择预设", "选「＋ 添加供应商…」应打开添加抽屉");
    typeInto("#pv-preset-search", "ollama");
    expect($$(".pv-preset").length >= 1 && !!$('[data-act="pv-pick|ollama"]'), "搜索 ollama 应命中");
    click('[data-act="pv-pick|ollama"]');
    expect($("#pv-id").value === "ollama-2", "已有 ollama 时应建议 ollama-2（后缀允许、前缀禁止），实际 " + $("#pv-id").value);
    expect($("#pv-chat").value.indexOf(":11434") >= 0, "Ollama 应预填本机地址：" + $("#pv-chat").value);
    click('[data-act="pv-save"]');
    expect(!$(".drawer"), "保存后应关闭抽屉");
    expect(w.__v5.getState().dest === "gateway" && w.__v5.getState().gwSub === "u-agents", "从 Agent 行添加后应回到 Agent 绑定页");
    expect($("#ag-provider-claude-code").value === "ollama-2", "Claude Code 供应商应预选刚添加的 ollama-2");
    expect($('[data-agent="claude-code"] [data-act="ag-apply|claude-code"]').disabled === true, "模型为空时应用绑定应禁用");
    expect(txt('[data-role="ag-block-claude-code"]').includes("暂无模型"), "应提示暂无模型并可到供应商页拉取");
    await sleep(260);
    expect(toastText().includes("未能拉取模型") && toastText().includes("127.0.0.1:11434"), "Ollama 拉取应失败并保留空模型清单：" + toastText());
    expect(w.__v5.getState().providers.find((p) => p.id === "ollama-2").models.length === 0, "拉取失败不得伪造模型");
    click('[data-act="gw-sub|u-prov"]');
    expect(txt('[data-provider="ollama-2"]').includes("未拉取到模型"), "ollama-2 卡片应显示未拉取到模型");
    click('[data-act="gw-sub|u-agents"]');
    const nk = w.__v5.getState().keys.find((k) => k.client === "opencode");
    click('[data-act="ag-unbind|opencode"]');
    expect(txt(".drawer .drawer-title") === "解绑 Agent · OpenCode", "应打开解绑确认抽屉");
    expect($('[data-pv-change="unbindRevoke"]').checked === true, "默认勾选同时吊销专用 Key");
    expect(txt(".drawer").includes("opencode.json") && txt(".drawer").includes(nk ? nk.id : "k-uni"), "解绑抽屉应显示配置文件路径与专用 Key");
    click('[data-act="pv-unbind-confirm"]');
    expect(!$(".drawer") && $('[data-agent="opencode"]').getAttribute("data-state") === "unbound", "确认后 OpenCode 应解绑");
    expect(toastText().includes("已解绑 OpenCode，配置已还原；专用 Key 已吊销"), "应提示解绑并吊销：" + toastText());
    expect(!w.__v5.getState().keys.some((k) => k.id === (nk ? nk.id : "")), "吊销后专用 Key 应移除");
    expect(w.__v5.getState().clients["opencode"] === "not-wired", "clients.opencode 应为 not-wired");
    clearToasts();
    const dk = w.__v5.getState().keys.find((k) => k.client === "dsh");
    click('[data-act="ag-unbind|dsh"]');
    setCheck('[data-pv-change="unbindRevoke"]', false);
    click('[data-act="pv-unbind-confirm"]');
    expect(!$(".drawer") && $('[data-agent="dsh"]').getAttribute("data-state") === "unbound", "DSH 应解绑");
    expect(toastText().includes("已解绑 DSH，配置已还原") && !toastText().includes("已吊销"), "不勾选吊销时不应吊销：" + toastText());
    expect(!!dk && w.__v5.getState().keys.some((k) => k.id === dk.id), "不吊销时专用 Key 应保留");
    return "add-from-row → ollama-2 · unbind revoke / keep";
  });

  await check("v5 · 网关停止阻断应用 · 只读模式拦截写操作 · 命令面板 / 设计说明 / 命名空间联动", () => {
    click('[data-act="gw-sub|u-ov"]');
    click('[data-act="gw-toggle"]');
    expect(w.__v5.getState().gwRunning === false, "应已停止网关");
    click('[data-act="gw-sub|u-agents"]');
    expect(!!$('[data-role="ag-gw-stopped"]') && txt('[data-role="ag-gw-stopped"]').includes("统一网关已停止"), "网关停止时 Agent 页应显示阻断提示");
    expect($$("[data-act^='ag-apply|']").every((b) => b.disabled === true), "网关停止时全部「应用 / 重新应用」应禁用");
    click('[data-role="ag-gw-stopped"] [data-act="gw-toggle"]');
    expect(w.__v5.getState().gwRunning === true && !$('[data-role="ag-gw-stopped"]'), "点击「启动网关」应恢复");
    expect($('[data-act="ag-apply|codex"]').disabled === false, "网关恢复后应用按钮应恢复可用");

    click('[data-act="open-palette"]');
    typeInto("#palette-input", "只读预览");
    expect(txt("#palette-list").includes("只读预览"), "命令面板应能搜到只读预览");
    click('[data-act="pal-run|0"]');
    expect(w.__v5.getState().readonly === true && $(".drawer") === null, "应进入只读模式");
    click('[data-act="gw-sub|u-prov"]');
    clearToasts();
    click('[data-act="pv-add"]');
    expect(!$(".drawer") && toastText().includes("只读模式：写操作已禁用"), "只读模式应拦截打开添加供应商：" + toastText());
    click('[data-act="gw-sub|u-agents"]');
    clearToasts();
    click('[data-act="ag-apply|codex"]');
    expect(toastText().includes("只读模式：写操作已禁用"), "只读模式应拦截应用绑定");
    click('[data-act="open-palette"]');
    typeInto("#palette-input", "只读预览");
    click('[data-act="pal-run|0"]');
    expect(w.__v5.getState().readonly === false, "再次执行应退出只读模式");

    click('[data-act="open-palette"]');
    typeInto("#palette-input", "供应商");
    expect(txt("#palette-list").includes("添加供应商…") && txt("#palette-list").includes("打开供应商列表"), "命令面板应有供应商动作：" + txt("#palette-list"));
    click('[data-act="pal-run|0"]');
    expect(txt("#view h1") === "网关" && !!$('[data-role="pv-my"]') && !!$(".drawer") && txt(".drawer .drawer-title") === "添加供应商 · 选择预设", "运行「添加供应商…」应跳到供应商页并打开抽屉");
    click('[data-act="close-drawer"]');

    click('[data-act="gw-sub|u-ns"]');
    const zrow = $('[data-ns="zhipu"]');
    expect(zrow && zrow.getAttribute("data-ns-kind") === "provider", "命名空间表应列出供应商命名空间 zhipu");
    click('[data-act="ns-toggle|zhipu"]');
    expect(w.__v5.getState().providers.find((p) => p.id === "zhipu").enabled === false && txt('#view [data-ns="zhipu"]').includes("已停用"), "命名空间页停用供应商应同步供应商启用状态");
    click('[data-act="ns-toggle|zhipu"]');
    expect(w.__v5.getState().providers.find((p) => p.id === "zhipu").enabled === true, "再次切换应恢复启用");

    click('[data-act="open-design-notes"]');
    const notes = txt(".drawer");
    expect(notes.includes("供给侧：供应商") && notes.includes("需求端：Agent 绑定") && notes.includes("76 条 magpie 预设"), "设计说明应覆盖 v5 整合（09–11）");
    click('[data-act="close-drawer"]');
    const annoOn = doc.body.classList.contains("anno-on");
    if (!annoOn) click('[data-act="toggle-anno"]');
    expect(doc.body.classList.contains("anno-on") && !!$(".anno"), "开启标注后应显示规格标注");
    return "gw stopped gate · readonly gate · palette · notes · ns sync";
  });

  await check("全程无运行时异常", () => {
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