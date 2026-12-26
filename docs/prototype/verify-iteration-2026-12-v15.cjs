#!/usr/bin/env node
/* 原型验收：迭代功能逻辑与交互原型 v13（2026-12-19，供应商 / Agent 绑定迁入左侧功能栏）
 *
 * v13 = v12 全量 83 项（锚点迁移到 v13 口径：网关子导航 8 → 6 项；原「供应商 / Agent 绑定」tab 入口改成侧栏导航
 * data-act="nav|providers" / "nav|agent-binding"；侧栏 4 组 12 目的地 + 设置 = 13 项）
 *   + 新增 v13 验收（文末「v13 新增」）：
 *   N1 侧栏「连接」分组 = 网关 / 供应商 / Agent 绑定 / 路由；供应商独立页（h1 / 页头 / 统计条 / 卡片 / 平台只读投影）
 *      · Agent 绑定独立页（h1 / 4 行 / 校验全部 / 写入口径说明）· 侧栏高亮（active + aria-current）· 徽标（停用数 / 漂移数）
 *   N2 网关子导航 6 项（无 供应商 / Agent 绑定）· V7_GW_SECS 6 项 · 旧 gwSub 归一到 u-ov · 旧动作 gw-sub|u-prov|u-agents 跳独立页
 *      · 网关概览供给侧快捷卡两入口走侧栏（nav|providers / nav|agent-binding）· 平台只读投影脚注同样走侧栏
 *   N3 命令面板：跳转到供应商 / 跳转到Agent 绑定（来自 NAV）· 添加供应商… / 打开供应商列表 / 打开 Agent 绑定 跳独立页
 *   N4 本页说明：providers / agent-binding 各自「?」可打开；gateway 说明改为 6 项并写明 供应商 / Agent 绑定 已迁到左侧「连接」· 设计说明条目 26（置顶）
 *   X  window.__v13 调试句柄（version · connections · gatewayTabs · getDest · rewriteActs）
 *
 * —— 以下为 v12 遗产说明（验收仍全量保留，锚点已迁移到 v13 口径）——
 *
 * v12 = v11 全量 76 项（锚点迁移到 v12 口径）+ 新增 v12 验收（文末「v12 新增」，S1–S3 / Q1 / G1–G2 / X1）：
 *   S1 会话页两 tab「平台会话 | Agent 会话」：默认平台会话 5 张卡不变；切 Agent 会话 = 左列表 + 右阅读器双栏
 *   S2 Agent 会话列表：5 条 · Claude Code 3 / Codex 2 分组 · 搜索（保焦点 / 空态）· provider 过滤（3 / 2 / 5）· 刷新 toast
 *   S3 Agent 会话阅读器：元信息 chips / 路径 / 消息块（文本 / 思考过程 / 工具调用 · 名称 / 工具结果）· 复制续跑命令（claude --resume / codex resume）
 *      · 删除二次确认（Claude 额外说明清理 <sessionId>/ 附属目录）· 取消不删 · 确认删除 → 4 条 + tab 计数 4
 *   Q1 用量总览口径总检：5 档范围（无 24h）· 5 张只读 KPI · 趋势 4 指标 · 固定 9 列 · 第 X / Y 页 · 无热力图 / 无设置齿轮 / 无更多指标
 *   G1 Agent 绑定：说明改为真实写入口径（apiFormat 归一化 · wire_api）+ 校验全部 toast
 *   G2 供应商：原型仍保留 76 条预设展示数据（真实后端已落 75 条顶层预设，见 docs/specs/PROTOTYPE-V12-2026-12.md）
 *   X1 window.__v12 调试句柄
 *
 * —— 以下为 v11 遗产说明（验收仍全量保留，锚点已迁移到 v12 口径）——
 *
 * v11 验收（L1–L3，官方 Logo 层）：
 *   L1 版本与 logo 层：data-prototype-version=v11 · window.__v11（20 个内联官方 logo：16 SVG + 4 PNG）· 无外链
 *   L2 扩展页：6 张大卡 + 14 张紧凑卡全部换成官方 logo 瓦片；关插件后 logo 仍在（置灰）；无 glyph / plat-mark 残留
 *   L3 额度页：Agent 筛选条 = 全部 + 20 个 logo-only chip（无文字 / 无账号数徽标；title · aria-label 给名称 / 功能集 / 账号数）+ 2 个分隔；
 *          日志行 17px、独立账本提示卡 38px、接入型空态 48px 官方 logo；任意状态 glyph 残留 0
 *
 * 以下为 v10 新增验收（沿用；版本锚点与筛选条断言随 v11 logo 化迁移）：
 *
 * v9 新增验收（文末「v9 新增：用量统计（移植 cc-switch Agent 用量）验收」，A0–A14）：
 *   A0 设计说明条目 22 + 额度页「?」本页说明
 *   A1 用量总览默认态：当天 · 17 个应用 chip · 4 指标（$3.82 / 43 次 / 11.41M / 60%）· 趋势图 · 明细三页签 · 15 行 / 3 页
 *   A2 6 档时间范围：24h 按小时 · 7 天 7 桶（$19.20 / 230 条）· 30 天 30 桶 · 全部 → 53 周热力图（369 格 + 月份 + 图例）
 *   A3 应用筛选（claude 39 条 + 可移除 chip）· 无记录应用（pi）→ 暂无数据 空态 + 重置筛选
 *   A4 指标切换跟随趋势图（4 项）· 更多指标展开 4 个 Token 分项
 *   A5 供应商 → 模型级联筛选（wb-cn → 56 条）· 双 chip · Esc 关闭 · 重置筛选
 *   A6 请求日志分页 15/30/50 · 状态码筛选（失败 1 条 499）· 失败请求详情（错误信息 + 输出速度 —）
 *   A7 成功请求详情（4 段 + Tokens 4 项 + 成本拆分 + 性能）· 复制请求 ID · 查看该应用的用量
 *   A8 供应商统计 8 / 模型统计 17 · 表头排序升 / 降序
 *   A9 用量设置抽屉：自动扫描开关 · 扫描间隔 · 请求日志列 · 趋势图样式（柱形 ↔ 面积）· 显示币种（USD ↔ CNY）
 *   A10 模型定价抽屉：18 个模型 × 4 项单价 · 返回用量设置
 *   A11 同步按钮：toast 汇总 + 标签 刚刚同步
 *   A12 与额度页平台筛选联动：WorkBuddy 只剩 wb-cn / wb-global · 外部平台提示卡 · 回全部恢复 8 供应商
 *   A13 与平台插件开关联动：关 WorkBuddy → 供应商减少 · 全关 → 只剩网关直连 · 重开恢复 230 条
 *   A14 其它 3 个页签保持原样 · 页级 KPI 由账本派生（$3.82 / +6% / 63%）· 外部余额卡仍在
 *
 * 以下为 v8 新增验收（文末「v8 新增：融合重构 + 平台插件开关」）：
 *   FUSION 统一页面骨架：页头 → 平台 Seg（平台插件 + 通用能力）→ 一行下划线 tabs（带归属标签）→ 内容
 *   PLUGIN 平台即插件：4 张平台插件卡（WorkBuddy / Trae / Qoder / 外部平台）带开关；关闭后全站联动隐藏，
 *          数据保留，可重开；允许全部关闭并给空态；只读模式拦截开关
 *   F-1..F-8 开关断言：默认全开 / 关 Trae 账号 Seg 与计数 18→15 / 配置分区回退 / 模型目录 Seg / 筛选回退 /
 *          重开恢复 / 全关通用能力仍可用 / toast 文案与只读拦截
 *   JARGON 默认界面与网关 / 通用能力 / 功能插件页签不出现内部口径词（15 词 0 命中）
 *
 * 以下为 v7 / v6 / v5 / v4 继承的全量行为验收（语义保持，锚点随 v8 结构迁移）：
 *   v7 UX-1 网关只留统一网关 8 项子视图；UX-3 术语收进「?」本页说明；UX-4 危险动作统一确认模板；
 *      UX-5 通知渠道唯一入口；F1–F8 交互地基（滚动复位 / 搜索保焦点 / 抽屉焦点 / 只读文案等）
 *   ⓪ v6 补齐：豆包 / Loomy / 小浣熊 外部平台（登录、签到、用量、导出导入、回收站）；
 *      模型降级 / 限流探测 / 请求风控 / 模型能力 · 图像列 · 思考档 / 接入说明 / 统一网关健康四态 /
 *      账号导入导出 / 表格视图 + 多选批量 / 客户端限流 / 打赏
 *   ⓪ v5 整合：统一网关子导航 8 项、供应商页（我的供应商 + 平台只读投影）、
 *      76 条 magpie 预设 + 2 自定义两步抽屉添加、参数校验、OAuth 内联状态机、独立端口冲突、删除级联、
 *      Agent 绑定 / 漂移重应用 / 解绑、Agent 专用 Key 联动、网关停止阻断、只读拦截、命令面板与设计说明
 *   ① 顶栏无全局「账号空间 / 工作区」切换器；4 组 10 目的地 + 设置
 *   ② 账号页默认聚合全部平台：页内平台筛选 + 按平台 / 区域分组；外部平台无签到动作
 *   ③ 写操作作用域安全：「设为当前」只影响所属 scope；批量签到先确认受影响作用域；添加账号必须显式选平台 + 区域
 *   ④ 额度页聚合所有平台（含豆包外部余额卡）+ 平台筛选；保留 4 个 tab
 *   ⑤ 会话页聚合 + 平台 / 客户端筛选；列表 / 项目树切换
 *   ⑥ 网关：Key 授权作用域、新建 Key 必须显式选作用域、账号池跨平台列、请求日志平台筛选与解释
 *   ⑦ 路由：全局管理 + platform / scope 条件说明 + What-if 样本平台筛选
 *   ⑧ 配置与接入 / 自动化 / 隐私与安全：左侧 rail 页内平台分组（只列有贡献平台）+ 常驻通用能力；Qoder 无隐私 tab；无占位页
 *   ⑨ 扩展页：全局插件清单 + 平台插件分组卡片；外部插件授权流程
 *   ⑩ 设置去向说明、边界说明、命令面板、悬浮窗、设计说明、主题 / 标注 / 侧栏 / 只读
 *
 * 运行：node docs/prototype/verify-iteration-2026-12-v15.cjs
 * 退出码：0 全过 / 1 有 FAIL。
 */
const path = require("node:path");
const fs = require("node:fs");
const { JSDOM, VirtualConsole } = require("jsdom");

const FILE = "iteration-2026-12-v15.html";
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
  console.log("\n迭代功能逻辑与交互原型 v15（2026-12）· 行为验收（v14 全量 95 项锚点保留 + v15 v20 交互深化 V15-01…14）\n");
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
  /* v13：供应商 / Agent 绑定 迁入侧栏后，独立页上没有网关子导航条；点 gw-sub 前若不在网关页先回网关 */
  const gwSub = (id) => { const sel = '[data-act="gw-sub|' + id + '"]'; if (!$(sel)) click('[data-act="nav|gateway"]'); click(sel); };
  const scopeKeys = () => $$(".acct-group").map((el) => el.getAttribute("data-scope"));
  const toastText = () => txt("#toasts");
  const clearToasts = () => { const t = $("#toasts"); if (t) t.innerHTML = ""; };

  await check("脚本零异常加载 · v15 版本标识 · 自包含无外链 · v11–v15 层就位", () => {
    expect(dom.__errors.length === 0, dom.__errors.slice(0, 2).join(" | ") || "jsdom error");
    expect(doc.body.getAttribute("data-prototype-version") === "v15", "缺少 data-prototype-version=v15");
    expect(txt("#sidebar .brand").includes("v15"), "侧栏品牌未显示 v15");
    expect(doc.title.includes("v15") && !doc.title.includes("v14"), "页面标题应标 v15 且不含 v14：" + doc.title);
    expect(txt("#sidebar .ver-row").includes("v15") && txt("#sidebar .ver-row").includes("交互深化") && !txt("#sidebar .ver-row").includes("v14") && !txt("#sidebar .ver-row").includes("v13") && !txt("#sidebar .ver-row").includes("v12") && !txt("#sidebar .ver-row").includes("v11") && !txt("#sidebar .ver-row").includes("v10"), "侧栏版本行应只显示 v15 · 交互深化：" + txt("#sidebar .ver-row"));
    expect(txt("#sidebar").includes("v15 原型"), "侧栏隐藏版本标识应为 v15 原型");
    expect(dom.__source.includes("v2026.12.22 · v15"), "设置页版本行应迁移到 v15");
    expect(dom.__source.includes('role="menuitem">设计说明 <small>v15</small>'), "命令面板设计说明版本应迁移到 v15");
    expect(txt("#view h1") === "概览", "默认页应为概览");
    const src = dom.__source;
    const markupOnly = src.replace(/<script[\s\S]*?<\/script>/gi, "");
    expect(!/<script[^>]+src=|<link[^>]+stylesheet|<img[^>]+src=/i.test(markupOnly), "不得引入外链资源（logo 必须是内联 data URI）");
    expect(src.includes("v4 重新设计层") && src.includes(".v4-subnav") && src.includes(".v4-plugin-hero"), "缺少 v4 样式层");
    expect(src.includes("v5 整合层") && src.includes(".pv-card") && src.includes(".ag-row") && src.includes("PROVIDER_PRESETS"), "缺少 v5 整合层");
    expect(src.includes("v6 补齐层") && src.includes(".v6-batch-bar") && src.includes(".v6-qr-grid") && src.includes("V6_EXT_META") && src.includes("window.__v6"), "缺少 v6 补齐层");
    expect(src.includes("v7 优化层") && src.includes("window.__v7"), "缺少 v7 优化层");
    expect(src.includes("/* ===== v8 ===== */") && src.includes(".v8-plat-card") && src.includes("/* ===== v8 层 ===== */") && src.includes("window.__v8"), "缺少 v8 融合层");
    expect(src.includes("/* ===== v9 ===== */") && src.includes(".v9-usage-bar") && src.includes("/* ===== v9 层：数据 + 视图 ===== */") && src.includes("window.__v9") && src.includes("V9_AGENTS"), "缺少 v9 用量统计层");
    expect(src.includes("/* ===== v10 层：Agent 插件统一模型（20 个）+ 合并 Agent 筛选 ===== */") && src.includes(".v10-agentbar") && src.includes("const V10_AGENTS") && src.includes("window.__v10") && src.includes("V10_FEATURES"), "缺少 v10 Agent 插件统一模型层");
    expect(w.eval("window.__v10.version") === "v10" && w.eval("window.__v10.agentIds.length") === 20, "window.__v10 应暴露 20 个 Agent 插件");
    expect(src.includes("/* ===== v11 层：官方 Logo =====") && src.includes(".v11-logo") && src.includes("window.__v11") && src.includes("function v11AgentBar"), "缺少 v11 官方 Logo 层");
    expect(w.eval("window.__v11.version") === "v11" && w.eval("window.__v11.logos.length") === 20, "window.__v11 应暴露 20 个官方 logo");
    expect(src.includes('<style id="v12-style">') && src.includes(".v12-as-grid") && src.includes(".v12-kpi"), "缺少 v12 样式层");
    expect(src.includes('<script id="v12-layer">') && src.includes("/* ===== v12 层") && src.includes("window.__v12") && src.includes("function v12AgentSessionsView"), "缺少 v12 层脚本");
    expect(w.eval("window.__v12.version") === "v12" && w.eval("window.__v12.sessions.length") === 5 && w.eval("window.__v12.ranges.length") === 5 && w.eval("window.__v12.providers.length") === 2, "window.__v12 应暴露 5 条 Agent 会话 / 2 provider / 5 档范围 / 5 条消息映射");
    expect(src.includes('<style id="v13-style">') && src.includes('data-act="nav|providers"] .nav-ico') && src.includes('<script id="v13-layer">') && src.includes("/* ===== v13 层") && src.includes("window.__v13") && src.includes("V13_DESIGN_ENTRY"), "缺少 v13 层（style / layer / __v13 / 设计说明条目 26）");
    expect(w.eval("window.__v13.version") === "v13" && w.eval("window.__v13.connections().join(',')") === "gateway,providers,agent-binding,routing" && w.eval("window.__v13.gatewayTabs().length") === 6, "window.__v13 应暴露 连接 4 项 / 网关子导航 6 项");
    expect(src.includes('<style id="v14-style">') && src.includes('<script id="v14-layer">') && src.includes("/* ===== v14 层") && src.includes("window.__v14") && src.includes("V14_DESIGN_ENTRY"), "缺少 v14 层（style / layer / __v14 / 设计说明条目 27）");
    expect(w.eval("window.__v14.version") === "v14" && typeof w.eval("window.__v14.previewBindingsEmpty") === "function", "window.__v14 应暴露 version=v14 与 previewBindingsEmpty");
    expect(src.includes('<style id="v15-style">') && src.includes('<script id="v15-layer">') && src.includes("/* ===== v15 层") && src.includes("window.__v15") && src.includes("V15_DESIGN_ENTRY"), "缺少 v15 层（style / layer / __v15 / 设计说明条目 28）");
    expect(w.eval("window.__v15.version") === "v15" && w.eval("window.__v15.agTargetCount()") === 14, "window.__v15 应暴露 version=v15 与 14 个绑定目标");
    expect(src.includes("v15 · 交互深化") && !src.includes("data-prototype-version=\"v14\""), "v15 版本锚点应已从 v14 迁移");
    return "v15 self-contained · v4–v14 层 + v15 层（v20 交互深化 V15）";
  });

  await check("壳层：顶栏已移除全局账号空间 / 工作区切换器，4 组 12 目的地 + 设置", () => {
    const top = txt("#topbar");
    for (const bad of ["账号空间", "工作区", "自动跟随", "切换账号空间"]) expect(!top.includes(bad), "顶栏仍出现：" + bad);
    expect(!$("#topbar .ctx-menu") && !$("#topbar .scope-btn") && !$("#topbar .ctx-wrap"), "顶栏仍保留旧上下文控件");
    expect(!doc.querySelector('[data-act="popover|scope"]') && !doc.querySelector('[data-act="pick-scope|wb-cn"]'), "仍存在旧 scope 弹层动作");
    for (const act of ["toggle-sidebar", "open-palette", "toggle-companion", "toggle-anno", "open-design-notes", "toggle-theme"]) {
      expect($(`#topbar [data-act="${act}"]`), "顶栏缺少控件：" + act);
    }
    expect($$("#sidebar .nav-item").length === 13, "侧栏应为 12 目的地 + 设置共 13 项（v13：连接分组 +供应商 +Agent 绑定）");
    const sideBad = txt("#sidebar");
    expect(sideBad.includes("概览") && sideBad.includes("账号") && sideBad.includes("额度") && sideBad.includes("会话") && sideBad.includes("网关") && sideBad.includes("供应商") && sideBad.includes("Agent 绑定") && sideBad.includes("路由"), "侧栏缺少主要目的地（v13 连接分组应含 供应商 / Agent 绑定）");
    expect(!doc.querySelector('[data-role="platform-placeholder"]'), "不应存在整页占位视图");
    return "topbar clean · 13 nav items";
  });

  await check("v10 · 账号页：6 个账号型 Agent 同级 · 页内 Agent 筛选 + 7 个 scope 分组 · 账号池徽标", () => {
    nav("accounts");
    expect(JSON.stringify(scopeKeys()) === JSON.stringify(["wb-cn", "wb-global", "trae-cn", "qoder-cn", "doubao", "loomy", "raccoon"]), "默认应按 7 个 scope 分组：" + scopeKeys().join(","));
    expect($$(".acct-card").length === 18, "应聚合 18 个账号，实际 " + $$(".acct-card").length);
    expect($('[data-role="platform-filter"]'), "缺少页内 Agent 筛选条");
    const filterActs = $$('[data-role="platform-filter"] [data-act]').map((e) => e.getAttribute("data-act"));
    for (const k of ["account-platform|all", "account-platform|workbuddy", "account-platform|trae", "account-platform|qoder", "account-platform|doubao", "account-platform|loomy", "account-platform|raccoon"]) {
      expect(filterActs.includes(k), "Agent 筛选缺少：" + k);
    }
    expect(!filterActs.includes("account-platform|external"), "v10 不应再有 external（外部平台）筛选");
    expect(txt('[data-role="account-current-hint"]').includes("按 Agent 分区独立维护"), "缺少当前账号按 Agent 分区独立维护提示");
    click('[data-act="account-platform|doubao"]');
    expect(JSON.stringify(scopeKeys()) === JSON.stringify(["doubao"]), "豆包筛选应只显示豆包分组");
    expect($$(".acct-card").length === 2, "豆包应有 2 个账号");
    expect(!!$('[data-role="agent-group-actions"] [data-act="account-checkin|doubao-main"]') || !!$('[data-role="agent-group-actions"]') && !!$('.acct-card[data-account="doubao-main"] [data-act="ext-checkin|doubao-main"]'), "豆包作为账号型 Agent 应有签到按钮");
    expect(txt("#view").includes("豆包 · 账号池") && txt("#view").includes("独立账本与余额"), "豆包账号徽标应为 豆包 · 账号池，并说明独立账本");
    expect(!!$('[data-role="agent-group-actions"] [data-act="ext-checkin-all"]') && !!$('[data-role="ext-checkin-summary"]'), "豆包分组操作条应有 全部签到 与今日签到汇总");
    expect(!!$('[data-role="agent-group-actions"] [data-act="ext-usage-jump|doubao"]'), "豆包分组应有 查看用量 入口");
    click('[data-act="account-platform|loomy"]');
    expect(JSON.stringify(scopeKeys()) === JSON.stringify(["loomy"]) && $$(".acct-card").length === 2, "Loomy 筛选应只显示 loomy 的 2 个账号");
    expect(!$('[data-role="agent-group-actions"] [data-act="ext-checkin-all"]'), "Loomy 分组不应有 全部签到（不支持签到）");
    expect(!!$('[data-role="agent-group-actions"] [data-act="ext-login|loomy"]'), "Loomy 分组应有 登录 / 添加 入口");
    click('[data-act="account-platform|trae"]');
    expect(JSON.stringify(scopeKeys()) === JSON.stringify(["trae-cn"]) && $$(".acct-card").length === 3, "Trae 筛选应只显示 trae-cn 的 3 个账号");
    click('[data-act="account-clear"]');
    expect(scopeKeys().length === 7 && $$(".acct-card").length === 18, "清空筛选后应恢复 7 组 18 个账号");
    return "7 scopes · 18 accounts · same-level agents";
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
    expect(JSON.stringify(batchScopes) === JSON.stringify(["wb-cn", "wb-global", "trae-cn", "qoder-cn"]), "确认抽屉应列出 4 个非豆包作用域：" + batchScopes.join(","));
    expect(!batchScopes.includes("doubao"), "豆包有独立签到流程，不进入批量签到");
    expect(txt(".drawer").includes("豆包在「豆包 · 余额与用量」卡里单独签到"), "批量签到说明应指向豆包的独立签到入口");
    const before = $('.acct-card[data-account="trae-trial"] .acct-metrics b').textContent;
    click('[data-act="checkin-batch-confirm"]');
    expect(!$(".drawer"), "确认后应关闭抽屉");
    expect(toastText().includes("已按作用域批量签到 9 个账号"), "批量签到应汇总 9 个可签到账号：" + toastText());
    const after = $('.acct-card[data-account="trae-trial"] .acct-metrics b').textContent;
    expect(after === "130" && before === "120", "可签到账号积分应 +10，实际 " + before + " → " + after);
    // 不支持签到的账号型 Agent（Loomy）筛选下打开批量签到：确认按钮应禁用且提示无可用账号
    click('[data-act="account-platform|loomy"]');
    click('[data-act="checkin-all"]');
    expect($('[data-act="checkin-batch-confirm"]').disabled === true, "Loomy 筛选下不应允许确认批量签到");
    expect(txt(".drawer").includes("没有可签到的账号"), "Loomy 批量签到应给出明确说明");
    click('[data-act="close-drawer"]');
    click('[data-act="account-clear"]');
    return "confirmation drawer · 4 scopes · doubao excluded";
  });

  await check("添加账号：必须显式选择平台 + 区域（fail-closed），保存后写入对应数据分区", () => {
    nav("accounts");
    clearToasts();
    click('[data-act="open-add-account"]');
    expect($("#acc-platform").value === "", "平台下拉默认应为未选择");
    expect($("#acc-scope-region").options.length === 1 && $("#acc-scope-region").value === "", "未选平台前区域下拉不应有默认值");
    fill("#acc-email", "new-user@example.com");
    const cardsBeforeAdd = $$(".acct-card").length;
    expect(cardsBeforeAdd === 18, "前置：添加账号前应有 18 个账号，实际 " + cardsBeforeAdd);
    click('[data-act="acc-save"]');
    expect(!!$(".drawer"), "未选平台与区域时不应保存");
    expect(toastText().includes("请先显式选择所属平台与区域 / 作用域"), "应提示必须显式选择平台与作用域");
    expect($$(".acct-card").length === cardsBeforeAdd, "失败校验不应新增账号");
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
    expect($$(".acct-card").length === cardsBeforeAdd + 1, "总账号数应为 " + (cardsBeforeAdd + 1));
    return "explicit platform + scope required (19 after add)";
  });

  await check("v10 · 额度页：统一 Agent 筛选条（20 chip）取代平台 Seg · 选 Agent 联动账本 / 独立账本提示卡 / 余额卡", () => {
    nav("quota");
    expect(!!$('[data-role="v10-agent-filter"]'), "额度页顶部应有统一的 Agent 筛选条");
    expect($$(".tabs .tab").length === 4, "额度页应保留 4 个 tab");
    expect(!$('[data-role="platform-filter"]') && !$('[data-act^="quota-platform|"]'), "额度页不应再有独立的平台筛选 Seg");
    const chips = $$('[data-role="v10-agent-filter"] [data-agent-chip]');
    expect(chips.length === 20, "Agent 筛选条应为 6 个命名 chip + 14 个图标 chip = 20，实际 " + chips.length);
    expect(!!$('[data-role="v10-agent-filter"] .v10-agchip-all.on'), "默认应选中「全部」");
    click('[data-act="quota-tab|overview"]');
    expect(!!$('[data-role="v9-usage"]') && !!$('[data-role="agent-balance"]'), "全部 Agent：用量总览 + 余额与用量卡同时显示");
    expect(txt('[data-role="agent-balance"]').includes("豆包") && txt('[data-role="agent-balance"]').includes("¥86.40"), "余额卡应显示豆包与 ¥86.40");
    click('[data-act="v10-agent|workbuddy"]');
    expect(!$('[data-role="agent-balance"]') && !!$('[data-role="v9-usage"]'), "选 WorkBuddy：只显示统一 Token 账本，不显示独立余额卡");
    expect($('[data-role="v9-usage"]').getAttribute("data-agent") === "workbuddy" && txt('[data-role="v9-active-chips"]').includes("Agent：WorkBuddy"), "用量总览与激活筛选 chip 应联动到 WorkBuddy");
    expect(txt("#view").includes("按 Agent") && !txt("#view").includes("Qoder · 国内版"), "WorkBuddy 筛选下不应出现 Qoder 账号内容");
    click('[data-act="v10-agent|doubao"]');
    expect(!!$('[data-role="v10-usage-ext"]') && !!$('[data-role="agent-balance"].v10-balance-single'), "选豆包：独立账本提示卡 + 单 Agent 余额与用量卡");
    expect(txt('[data-role="agent-balance"]').includes("¥86.40") && txt('[data-role="agent-balance"]').includes("57896"), "豆包余额卡应显示余额与 2API 端口 57896");
    expect($('[data-agent-chip="doubao"]').classList.contains("on") && $('[data-agent-chip="doubao"]').getAttribute("aria-pressed") === "true", "豆包 chip 应为选中态");
    click('[data-act="v10-agent|all"]');
    expect(!!$('[data-role="v9-usage"]') && !!$('[data-role="agent-balance"]'), "回到全部 Agent 应恢复用量总览与余额卡");
    return "20 chips · no platform seg · agent drives ledger + ext card";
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
    gwSub("u-keys");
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
    gwSub("u-pool");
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
    const simChips = $$('[data-act^="sim-platform|"]').map((e) => e.getAttribute("data-act"));
    expect(JSON.stringify(simChips) === JSON.stringify(["sim-platform|all", "sim-platform|workbuddy", "sim-platform|trae", "sim-platform|qoder"]), "样本 Agent 筛选应只列 全部 + 3 个网关平台（无外部平台）：" + simChips.join(","));
    click('[data-act="sim-platform|all"]');
    click('[data-act="sim-toggle"]');
    expect(txt('[data-role="sim-cost"]').includes("$10.14"), "开启仿真后应显示预计成本");
    click('[data-act="sim-apply"]');
    expect(txt("#view").includes("已应用"), "仿真应用后应显示已应用");
    return "global routing · sample platform filters";
  });

  await check("配置与接入：平台 Seg（WorkBuddy / Trae / Qoder + 通用能力）· 归属标签 · 一行下划线分区 tabs · 项目 Profile 仍可用", () => {
    nav("config");
    expect(!!$('[data-role="nav-group-platforms"].v7-pf-bar'), "平台选择应为统一 Seg 条");
    const tabs = $$('[data-role="nav-group-platforms"] .seg button').map((e) => e.textContent.replace(/\s+/g, " ").trim());
    expect(tabs.length === 4 && tabs.some((t) => t.includes("WorkBuddy")) && tabs.some((t) => t.includes("Trae")) && tabs.some((t) => t.includes("Qoder")) && tabs.some((t) => t.includes("通用能力")), "平台 Seg 应含 3 平台 + 通用能力：" + tabs.join(" | "));
    expect(!tabs.some((t) => t.includes("豆包")), "配置页不应出现豆包平台");
    expect(!doc.querySelector('[data-role="platform-placeholder"]'), "不应存在占位页");
    expect($('[data-role="plugin-contrib"]').textContent.includes("WorkBuddy Agent 插件"), "默认应显示 WorkBuddy Agent 插件归属标签");
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "workbuddy" && $('[data-role="platform-section"]').getAttribute("data-section") === "account", "配置默认分区应为 WorkBuddy 账号与登录");
    const wbTabs = $$('[data-role="nav-group-sections"] .tab').map((e) => e.textContent.trim());
    expect(wbTabs.length === 3 && wbTabs[0] === "账号与登录", "WorkBuddy 配置应一行 3 个下划线 tabs：" + wbTabs.join(","));
    click('[data-act="v4-tab|config:p:workbuddy:cli"]');
    expect($('[data-role="platform-section"]').getAttribute("data-section") === "cli" && txt("#view").includes("CodeBuddy CLI"), "WorkBuddy CLI 分区应切换");
    click('[data-act="v4-platform|config:trae"]');
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "trae" && $('[data-role="plugin-contrib"]').textContent.includes("Trae Agent 插件"), "应切换到 Trae 配置分区");
    click('[data-act="v4-platform|config:qoder"]');
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "qoder", "应切换到 Qoder 配置分区");
    click('[data-act="v4-platform-generic|config"]');
    expect($('[data-role="generic-contrib"]') && $('[data-role="generic-contrib"]').textContent.includes("通用能力"), "应切换到通用能力");
    const genSections = $$('[data-role="nav-group-sections"] .tab').map((e) => e.textContent.trim());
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

  await check("自动化：平台 Seg + 一行 tabs · WorkBuddy 分区配置保存 · 通用规则新建", () => {
    nav("automation");
    const tabs = $$('[data-role="nav-group-platforms"] .seg button').map((e) => e.textContent.replace(/\s+/g, " ").trim());
    expect(tabs.length === 4 && tabs.some((t) => t.includes("WorkBuddy")) && tabs.some((t) => t.includes("Trae")) && tabs.some((t) => t.includes("Qoder")) && tabs.some((t) => t.includes("通用能力")), "自动化平台 Seg 不完整：" + tabs.join(" | "));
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
    const genAutoTabs = $$('[data-role="nav-group-sections"] .tab').map((e) => e.textContent.trim());
    expect(JSON.stringify(genAutoTabs) === JSON.stringify(["自动化规则", "通知渠道", "运行历史"]), "自动化通用能力应为 3 个 tabs：" + genAutoTabs.join(","));
    const rulesBefore = $$("[data-auto]").length;
    click('[data-act="gen-auto-new"]');
    expect(txt(".drawer").includes("新建自动化规则"), "应打开新建规则抽屉");
    fill("#auto-name", "验收新规则");
    click('[data-act="save-auto"]');
    expect($$("[data-auto]").length === rulesBefore + 1, "保存后自动化规则应 +1");
    return "platform tabs + generic rules";
  });

  await check("隐私与安全：平台 Seg 只列 WorkBuddy / Trae（Qoder 无分区不出现）· 通用能力 6 项含危险操作", () => {
    nav("trust");
    const tabs = $$('[data-role="nav-group-platforms"] .seg button').map((e) => e.textContent.replace(/\s+/g, " ").trim());
    expect(tabs.some((t) => t.includes("WorkBuddy")) && tabs.some((t) => t.includes("Trae")) && tabs.some((t) => t.includes("通用能力")), "隐私页平台 Seg 应含 WorkBuddy / Trae / 通用能力：" + tabs.join(" | "));
    expect(!tabs.some((t) => t.includes("Qoder")), "Qoder 无隐私分区，不应出现平台选项");
    expect(!tabs.some((t) => t.includes("豆包")), "豆包不应出现在隐私页平台 Seg");
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "workbuddy", "隐私页默认应显示 WorkBuddy 分区");
    click('[data-act="v4-platform|trust:trae"]');
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "trae", "应切到 Trae 隐私分区");
    click('[data-act="v4-platform-generic|trust"]');
    expect($('[data-role="generic-contrib"]'), "应切到通用隐私能力");
    const genSections = $$('[data-role="nav-group-sections"] .tab').map((e) => e.textContent.trim());
    expect(JSON.stringify(genSections) === JSON.stringify(["隐私遮罩", "审计", "诊断包", "出站监视", "同步与远程", "危险操作"]), "通用隐私分区不完整：" + genSections.join(","));
    click('[data-act="v4-tab|trust:gen:mask"]');
    click('[data-act="mask-mode|block"]');
    expect(txt("#view").includes("已阻断"), "隐私遮罩 block 模式应显示阻断结果");
    click('[data-act="mask-mode|mask"]');
    expect(txt("#view").includes("{{KEY_"), "隐私遮罩 mask 模式应显示占位符");
    expect(!doc.querySelector('[data-role="platform-placeholder"]'), "隐私页不应出现外部平台占位");
    return "WorkBuddy + Trae only · generic 5";
  });

  await check("v10 · 扩展页：Agent 插件 20 个（6 账号型大卡 + 14 接入型紧凑卡）· 功能集 chips · 计数 · 第三方功能插件不回归", () => {
    nav("plugins");
    expect(!txt("#view").includes("按账号空间切换，"), "不应再出现按账号空间切换的旧描述");
    expect(txt("#view").includes("平台即 Agent 插件") && txt("#view").includes("功能集"), "扩展页应说明「平台即 Agent 插件，功能集不同」");
    expect(txt('[data-role="agent-plugin-count"]') === "Agent 插件 20 / 20 已打开", "页头应显示 Agent 插件 20 / 20 已打开");
    expect(txt('[data-role="agent-plugin-summary"]') === "6 个提供 2API · 4 个支持签到", "页头应汇总 6 个提供 2API · 4 个支持签到");
    expect($('[data-role="agent-group-account"]') && $('[data-role="agent-group-client"]'), "应有 提供账号与 2API / 接入与用量 两组");
    const bigCards = $$('[data-role="platform-plugin-group"] [data-plugin-group]');
    expect(JSON.stringify(bigCards.map((c) => c.getAttribute("data-plugin-group"))) === JSON.stringify(["workbuddy", "trae", "qoder", "doubao", "loomy", "raccoon"]), "账号型 Agent 大卡应为 6 张（同组同级，不分内外）：" + bigCards.map((c) => c.getAttribute("data-plugin-group")).join(","));
    const cliCards = $$('[data-role="agent-client-group"] [data-plugin-group]');
    expect(cliCards.length === 14, "接入 / 用量型紧凑卡应为 14 张，实际 " + cliCards.length);
    const allIds = $$("#view [data-plugin-group]").map((e) => e.getAttribute("data-plugin-group"));
    expect(allIds.length === 20 && new Set(allIds).size === 20, "Agent 插件卡应共 20 张且不重复：" + allIds.length);
    for (const id of allIds) {
      const sw = $(`[data-plugin-group="${id}"] [data-role="platform-switch"]`);
      expect(!!sw && sw.getAttribute("role") === "switch" && sw.getAttribute("aria-checked") === "true", id + " 卡应有 role=switch 且默认打开");
      expect($(`[data-plugin-group="${id}"]`).getAttribute("data-plugin-enabled") === "true", id + " 卡默认 data-plugin-enabled=true");
    }
    const wbFeats = $$('[data-plugin-group="workbuddy"] .v10-feat').map((e) => e.textContent.trim());
    expect(JSON.stringify(wbFeats) === JSON.stringify(["2API", "签到", "额度", "配置", "自动化", "隐私", "用量"]), "WorkBuddy 功能集应为 7 项：" + wbFeats.join(","));
    const qdFeats = $$('[data-plugin-group="qoder"] .v10-feat').map((e) => e.textContent.trim());
    expect(qdFeats.length === 6 && !qdFeats.includes("隐私"), "Qoder 功能集不应含隐私：" + qdFeats.join(","));
    const dbTxt = txt('[data-plugin-group="doubao"]');
    expect(dbTxt.includes("2API") && dbTxt.includes("签到") && dbTxt.includes("额度") && dbTxt.includes("57896") && dbTxt.includes("每日签到"), "豆包大卡应显示功能集、签到与 2API 端口 57896");
    expect(txt('[data-plugin-group="loomy"]').includes("57897") && !txt('[data-plugin-group="loomy"] .v10-feat').includes("签到"), "Loomy 应为 2API · 额度（无签到）· 端口 57897");
    const cliFeats = $$('[data-plugin-group="claude"] .v10-feat').map((e) => e.textContent.trim());
    expect(JSON.stringify(cliFeats) === JSON.stringify(["接入", "用量"]), "Claude Code 功能集应为 接入 · 用量：" + cliFeats.join(","));
    const pageTabs = $$("#view .tabs .tab").map((e) => e.textContent.replace(/\s+/g, " ").trim());
    expect(pageTabs.length === 2 && pageTabs[0].includes("Agent 插件") && pageTabs[0].includes("20 / 20") && pageTabs[1].includes("功能插件"), "扩展页应有 Agent 插件 / 功能插件 两个页签：" + pageTabs.join(" | "));
    click('[data-act="plugin-page-tab|functions"]');
    expect($$("[data-plugin]").length >= 9, "功能插件页签应保留已安装插件清单");
    expect($('[data-plugin="feishu-bridge"]'), "应保留第三方扩展 feishu-bridge");
    expect(txt("#view").includes("第三方") && !txt("#view").includes("外部"), "功能插件页签应称「第三方」而非「外部」");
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
    click('[data-act="plugin-tab|installed"]');
    click('[data-act="plugin-page-tab|platform"]');
    click('[data-act="open-platform-dest|config:qoder"]');
    expect(txt("#view h1") === "配置与接入" && $('[data-role="platform-section"]').getAttribute("data-plugin") === "qoder", "Agent 插件卡应可跳到对应配置分区");
    nav("plugins");
    click('[data-act="plugin-page-tab|platform"]');
    return "20 cards (6 + 14) · feature chips · counts · third-party plugins";
  });

  await check("概览 / 设置 / 边界说明 / 设计说明 / 命令面板 / 悬浮窗 / 外观控件", () => {
    nav("overview");
    expect($('[data-role="overview-platforms"]') && txt('[data-role="overview-platforms"]').includes("4 / 4 已打开"), "概览应显示平台插件 4 / 4 已打开");
    expect(txt('[data-role="overview-plugin"]').includes("WorkBuddy 17") && txt('[data-role="overview-plugin"]').includes("Trae 10") && txt('[data-role="overview-plugin"]').includes("Qoder 6"), "概览应显示各平台能力数");
    expect($(".inbox-item .chip"), "概览收件箱应带平台徽标");
    nav("settings");
    expect($('[data-role="settings-plugins"]'), "设置页应保留平台插件说明");
    expect(txt('[data-role="settings-plugins"]').includes("Agent 插件") && txt('[data-role="settings-plugins"]').includes("共 20 个") && txt('[data-role="settings-plugins"]').includes("6 个提供账号与 2API") && txt('[data-role="settings-plugins"]').includes("扩展 › Agent 插件"), "设置页应说明 20 个 Agent 插件（6 个账号型 + 14 个接入 / 用量型）与开关位置");
    click('[data-act="open-axes"]');
    const axes = $$(".axis-card").map((e) => e.getAttribute("data-axis"));
    expect(JSON.stringify(axes) === JSON.stringify(["data", "config", "cap"]), "边界说明应为 平台与数据作用域 / 项目 Profile / 扩展");
    expect(txt(".drawer").includes("不设顶栏全局账号空间切换器") && txt(".drawer").includes("不是插件"), "边界说明应包含顶栏收敛与边界");
    click('[data-act="close-drawer"]');
    click('[data-act="open-design-notes"]');
    expect(txt(".drawer").includes("无全局切换器，页内聚合分类") && txt(".drawer").includes("外部平台不再占位") && txt(".drawer").includes("写操作作用域安全"), "设计说明应覆盖 v4 本轮变更");
    expect(txt(".drawer").includes("供给侧：供应商") && txt(".drawer").includes("需求端：Agent 绑定") && txt(".drawer").includes("76 条 magpie 预设"), "设计说明应覆盖 v5 供应商 / Agent 绑定整合（09–11）");
    expect(txt(".drawer").includes("v8 融合（21）") && txt(".drawer").includes("21 · v8 融合重构 + 平台即插件"), "设计说明应覆盖 v8 融合重构与平台插件开关（21）");
    expect(txt(".drawer").includes("23 · v10 Agent 插件统一模型 + 合并 Agent 筛选") && txt(".drawer").includes("没有外部平台") && txt(".drawer").includes("20 个 Agent 插件"), "设计说明应覆盖 v10 Agent 插件统一模型与合并 Agent 筛选（23）");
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
    expect($(".companion") && txt(".companion").includes("全部 Agent"), "悬浮窗应聚合展示全部 Agent");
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

  await check("v5 · 统一网关子导航 6 项（v13：供应商 / Agent 绑定 已迁侧栏）· 概览供给/消费快捷卡（入口改走侧栏）· 无独立网关入口", () => {
    nav("gateway");
    gwSub("u-ov");
    const tabs = $$(".tabs .tab").map((e) => e.textContent.trim());
    expect(JSON.stringify(tabs) === JSON.stringify(["概览", "命名空间", "密钥", "模型目录", "账号池", "请求日志"]), "统一网关子导航应为 6 项（v13 去掉 供应商 / Agent 绑定）：" + tabs.join(" / "));
    expect(!doc.querySelector('[data-act^="gw-type|"]') && !doc.querySelector('[data-act^="gw-platform|"]'), "不应再有网关类型 / 独立网关平台切换");
    expect(!!$('[data-role="gw-quick-pv"]'), "统一网关概览应显示供给侧卡片");
    expect(txt("#view").includes("供给侧 · 供应商与 Agent 绑定"), "统一网关概览应显示供给侧卡片");
    const quick = txt('[data-role="gw-quick-pv"]');
    expect(quick.includes("5 / 6 已启用") && quick.includes("2 / 4 已绑定") && quick.includes("5 个平台账号池命名空间"), "概览快捷卡应显示供应商与 Agent 绑定统计：" + quick);
    const qacts = $$('[data-role="gw-quick-pv"] [data-act]').map((e) => e.getAttribute("data-act"));
    expect(JSON.stringify(qacts) === JSON.stringify(["nav|providers", "nav|agent-binding"]), "供给侧快捷卡入口应改走侧栏导航（nav|providers / nav|agent-binding）：" + qacts.join(" / "));
    return "6 unified tabs · no independent gateway · quick card → sidebar";
  });

  await check("v5 · 供应商页：统计条 · 6 张供应商卡 · 5 个平台只读投影（来自真实命名空间，不虚构平台）", () => {
    click('[data-act="nav|providers"]');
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
    click('[data-act="nav|agent-binding"]');
    expect($('[data-agent="claude-code"]').getAttribute("data-state") === "unbound", "Claude Code 行应变为未绑定");
    expect($('#ag-provider-claude-code option[value="deepseek"]') === null, "下拉不应再有已删除的 deepseek");
    gwSub("u-keys");
    expect(!$('[data-key="k-uni-1"]') && !$('[data-key="k-uni-2"]') && !!$('[data-key="k-uni-3"]'), "密钥表应移除 k-uni-1 / k-uni-2，保留 k-uni-3");
    gwSub("u-ns");
    expect(!$('[data-ns="deepseek"]') && !!$('[data-ns="wb-cn"]') && !!$('[data-ns="zhipu"][data-ns-kind="provider"]'), "命名空间表应移除 deepseek，保留平台命名空间与供应商 zhipu");
    expect(txt('#view [data-ns="zhipu"]').includes("供应商"), "供应商命名空间行应带「供应商」标记");
    return "cascade delete · 1 agent + 2 keys + namespace";
  });

  await check("v5 · Agent 绑定：四行状态来自 clients 单一真源 · 漂移差异与重新应用 · 平台投影与禁用项", () => {
    click('[data-act="nav|agent-binding"]');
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
    gwSub("u-keys");
    const keyRow = txt('#view [data-key="' + nk.id + '"]');
    expect(keyRow.includes("OpenCode · OpenRouter") && keyRow.includes("Agent 专用") && keyRow.includes("openrouter") && keyRow.includes("deepseek/deepseek-chat"), "密钥页应显示 Agent 专用标记、命名空间与模型白名单：" + keyRow);
    click('[data-act="nav|agent-binding"]');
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
    expect(w.__v5.getState().dest === "agent-binding", "从 Agent 行添加后应回到 Agent 绑定独立页（dest=agent-binding）：" + w.__v5.getState().dest + " / " + w.__v5.getState().gwSub);
    expect($("#ag-provider-claude-code").value === "ollama-2", "Claude Code 供应商应预选刚添加的 ollama-2");
    expect($('[data-agent="claude-code"] [data-act="ag-apply|claude-code"]').disabled === true, "模型为空时应用绑定应禁用");
    expect(txt('[data-role="ag-block-claude-code"]').includes("暂无模型"), "应提示暂无模型并可到供应商页拉取");
    await sleep(260);
    expect(toastText().includes("未能拉取模型") && toastText().includes("127.0.0.1:11434"), "Ollama 拉取应失败并保留空模型清单：" + toastText());
    expect(w.__v5.getState().providers.find((p) => p.id === "ollama-2").models.length === 0, "拉取失败不得伪造模型");
    click('[data-act="nav|providers"]');
    expect(txt('[data-provider="ollama-2"]').includes("未拉取到模型"), "ollama-2 卡片应显示未拉取到模型");
    click('[data-act="nav|agent-binding"]');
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
    gwSub("u-ov");
    click('[data-act="gw-toggle"]');
    expect(w.__v5.getState().gwRunning === false, "应已停止网关");
    click('[data-act="nav|agent-binding"]');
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
    click('[data-act="nav|providers"]');
    clearToasts();
    click('[data-act="pv-add"]');
    expect(!$(".drawer") && toastText().includes("只读模式下无法执行此操作") && !toastText().includes("pv-add"), "只读模式应拦截打开添加供应商，且文案不泄漏动作名：" + toastText());
    click('[data-act="nav|agent-binding"]');
    clearToasts();
    click('[data-act="ag-apply|codex"]');
    expect(toastText().includes("只读模式下无法执行此操作"), "只读模式应拦截应用绑定");
    click('[data-act="open-palette"]');
    typeInto("#palette-input", "只读预览");
    click('[data-act="pal-run|0"]');
    expect(w.__v5.getState().readonly === false, "再次执行应退出只读模式");

    click('[data-act="open-palette"]');
    typeInto("#palette-input", "供应商");
    expect(txt("#palette-list").includes("添加供应商…") && txt("#palette-list").includes("打开供应商列表"), "命令面板应有供应商动作：" + txt("#palette-list"));
    const palItems = $$("#palette-list .pal-item");
    const palAdd = palItems.find((e) => e.textContent.includes("添加供应商…"));
    expect(!!palAdd, "命令面板应能找到 添加供应商… 项");
    palAdd.click();
    expect(txt("#view h1") === "供应商" && !!$('[data-role="pv-my"]') && !!$(".drawer") && txt(".drawer .drawer-title") === "添加供应商 · 选择预设", "运行「添加供应商…」应跳到供应商独立页并打开抽屉（v13：h1=供应商）：" + txt("#view h1"));
    click('[data-act="close-drawer"]');

    gwSub("u-ns");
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

/* ======================================================================
     v6 新增：外部平台（豆包 / Loomy / 小浣熊）· 网关补齐 · 账号补齐
     ====================================================================== */
  const S = () => w.__v6.getState();
  const toastHas = (part) => { const t = toastText(); expect(t.includes(part), "提示应包含「" + part + "」，实际：" + t); };

  await check("v6 · 账号页：卡片 / 表格视图切换 · 表格列口径 · 多选后底部批量条", () => {
    nav("accounts");
    click('[data-act="account-platform|all"]');
    expect(!!$('[data-role="account-toolbar"]'), "缺少账号工具栏（视图切换 / 多选 / 导入 / 导出 / 回收站）");
    const viewActs = $$('[data-role="account-view-seg"] [data-act]').map((e) => e.getAttribute("data-act"));
    expect(viewActs.includes("account-view|cards") && viewActs.includes("account-view|table"), "缺少卡片 / 表格视图切换");
    const toolActs = $$('[data-role="account-toolbar"] [data-act]').map((e) => e.getAttribute("data-act"));
    for (const k of ["account-multi", "open-import", "open-export", "open-recycle"]) expect(toolActs.includes(k), "账号工具栏缺少：" + k);
    expect($$(".acct-card").length === 19, "卡片视图应为 19 个账号（18 + 刚新增 1 个），实际 " + $$(".acct-card").length);
    expect(!$('[data-role="accounts-table"]'), "默认应为卡片视图");
    expect(!$('[data-role="ext-summary"]') && !$('[data-role="external-platforms"]'), "v10 不应再有独立的「外部平台」汇总入口或专区");

    click('[data-act="account-view|table"]');
    expect(!!$('[data-role="accounts-table"]'), "切换到表格视图后应渲染账号表格");
    const heads = $$('[data-role="accounts-table"] thead th').map((e) => e.textContent.trim());
    for (const col of ["账号", "Agent / 区域", "状态", "积分 / 余额", "健康", "当前", "操作"]) expect(heads.some((h) => h.includes(col)), "表格应有列：" + col + " → " + heads.join(" | "));
    expect($$("[data-table-account]").length === 19, "表格视图应列出全部 19 个账号（含豆包 / Loomy / 小浣熊），实际 " + $$("[data-table-account]").length);
    expect(!!$('[data-table-account="doubao-main"]') && !!$('[data-table-account="loomy-main"]') && !!$('[data-table-account="raccoon-main"]'), "表格应同时列出豆包 / Loomy / 小浣熊账号");
    expect(txt('[data-table-account="loomy-main"]').includes("Loomy · 账号池") && !txt('[data-role="accounts-table"]').includes("外部"), "表格徽标应为「Agent · 账号池」口径");

    clearToasts();
    click('[data-act="account-multi"]');
    expect(S().accountMulti === true, "应进入多选模式");
    setCheck('[data-table-account="trae-work"] [data-v6-check]', true);
    setCheck('[data-table-account="trae-trial"] [data-v6-check]', true);
    expect(S().accountSelect.size === 2, "应选中 2 个账号，实际 " + S().accountSelect.size);
    const bar = $('[data-role="account-batch-bar"]');
    expect(!!bar && bar.textContent.includes("已选 2 项"), "底部应出现批量条并显示已选 2 项");
    const barActs = $$('[data-role="account-batch-bar"] [data-act]').map((e) => e.getAttribute("data-act"));
    for (const k of ["batch-refresh", "batch-checkin", "batch-export", "batch-delete", "batch-clear"]) expect(barActs.includes(k), "批量条缺少：" + k);

    const creditsBefore = Number(String(S().accounts["trae-cn"].find((a) => a.id === "trae-trial").credits).replace(/,/g, ""));
    clearToasts();
    click('[data-act="batch-checkin"]');
    toastHas("已为所选账号签到 2 个（+20 积分）");
    const creditsAfter = Number(String(S().accounts["trae-cn"].find((a) => a.id === "trae-trial").credits).replace(/,/g, ""));
    expect(creditsAfter === creditsBefore + 10, "批量签到应只给所选账号 +10 积分：" + creditsBefore + " → " + creditsAfter);

    clearToasts();
    click('[data-act="batch-refresh"]');
    toastHas("已刷新 2 个账号");

    click('[data-act="batch-export"]');
    expect(txt(".drawer .drawer-title") === "导出账号备份", "批量导出应打开导出抽屉");
    expect(txt('[data-role="exp-count"]').includes("2"), "批量导出应默认勾选 2 个已选账号：" + txt('[data-role="exp-count"]'));
    expect(txt('[data-role="export-warning"]').includes("默认不包含凭据"), "默认导出应提示不包含凭据");
    click('[data-act="close-drawer"]');

    const recycleBefore = S().recycleBin.length;
    click('[data-act="batch-delete"]');
    expect(txt(".drawer .drawer-title").includes("批量删除"), "批量删除应先弹确认抽屉");
    expect(txt(".drawer").includes("work@example.com") && txt(".drawer").includes("trial@example.com"), "确认抽屉应列出被选账号");
    click('[data-act="batch-delete-confirm"]');
    expect(!$(".drawer"), "确认后应关闭抽屉");
    expect(S().recycleBin.length === recycleBefore + 2, "2 个账号应进入回收站");
    expect(!S().accounts["trae-cn"].some((a) => a.id === "trae-work") && !S().accounts["trae-cn"].some((a) => a.id === "trae-trial"), "被删账号应离开原作用域");
    expect(S().accountSelect.size === 0 && !$('[data-role="account-batch-bar"]'), "批量删除后应清空选择并隐藏批量条");

    click('[data-act="account-view|cards"]');
    expect($$(".acct-card").length === 17, "卡片视图应剩 17 个账号，实际 " + $$(".acct-card").length);
    return "table view · multi-select · batch bar · batch delete to recycle";
  });

  await check("v6 · 回收站：标准 + 外部统一 · 恢复（回到原作用域并保留原 id）· 永久删除 / 清空需二次确认", () => {
    nav("accounts");
    click('[data-act="account-platform|all"]');
    click('[data-role="account-toolbar"] [data-act="open-recycle"]');
    expect(txt(".drawer .drawer-title") === "回收站", "应打开回收站抽屉");
    expect(txt(".drawer").includes("保留 30 天后自动清理"), "回收站应说明 30 天保留策略");
    expect($$("[data-recycle-id]").length === 4, "回收站应同时列出 3 个标准账号 + 1 个外部平台账号 = 4 项，实际 " + $$("[data-recycle-id]").length);
    expect($$('[data-recycle-id] [data-act^="recycle-restore|"]').length === 4, "每项都应有恢复按钮");

    const workEntry = S().recycleBin.find((e) => e.name === "work@example.com");
    expect(!!workEntry, "批量删除的 work@example.com 应在回收站里");
    click('[data-act="recycle-restore|' + workEntry.id + '"]');
    toastHas("已恢复账号：work@example.com");
    expect(S().accounts["trae-cn"].some((a) => a.id === "trae-work"), "恢复后应回到原作用域并保留原账号 id（trae-work）");
    const trialEntry = S().recycleBin.find((e) => e.name === "trial@example.com");
    expect(!!trialEntry, "trial@example.com 应在回收站里");
    click('[data-act="recycle-restore|' + trialEntry.id + '"]');
    expect(S().accounts["trae-cn"].some((a) => a.id === "trae-trial"), "第二个账号也应恢复且保留原 id（trae-trial）");
    expect($$("[data-recycle-id]").length === 2, "恢复后回收站应剩 2 项（1 标准 + 1 外部示例），实际 " + $$("[data-recycle-id]").length);

    click('[data-act="recycle-purge|rb-std-1"]');
    expect(!!$('[data-role="recycle-confirm"]') && txt('[data-role="recycle-confirm"]').includes("无法恢复"), "永久删除应二次确认");
    click('[data-act="recycle-confirm-cancel"]');
    expect(S().recycleBin.some((e) => e.id === "rb-std-1"), "取消后不应删除");
    click('[data-act="recycle-purge|rb-std-1"]');
    click('[data-act="recycle-purge-confirm"]');
    expect(!S().recycleBin.some((e) => e.id === "rb-std-1"), "确认后应永久删除该条目");

    click('[data-act="recycle-clear"]');
    expect(!!$('[data-role="recycle-confirm"]') && txt('[data-role="recycle-confirm"]').includes("无法恢复"), "清空回收站应二次确认");
    click('[data-act="recycle-clear-confirm"]');
    expect(S().recycleBin.length === 0 && S().extRecycle.length === 0, "清空后两个回收站都应为空");
    expect(txt(".drawer").includes("回收站是空的"), "清空后抽屉应显示空状态");
    click('[data-act="close-drawer"]');
    return "unified recycle · restore keeps scope + id · purge / clear need confirm";
  });

  await check("v10 · 账号型 Agent 与豆包签到：豆包（全部签到 / 单账号 / 排程 / 抽屉）· Loomy / 小浣熊 无签到 · 切号 / 刷新 / 停用", () => {
    nav("accounts");
    click('[data-act="account-platform|doubao"]');
    expect(!!$('[data-role="agent-group-actions"]'), "豆包分组应有操作条");
    expect($$(".acct-card").length === 2, "豆包应有 2 张账号卡");
    expect(txt('[data-role="ext-checkin-summary"]').includes("今日签到 0 / 2"), "豆包分组应显示今日签到汇总 0 / 2");

    clearToasts();
    click('[data-act="ext-checkin-all"]');
    toastHas("豆包签到完成：成功 2 个，失败 0 个");
    expect(txt('[data-role="ext-checkin-summary"]').includes("今日签到 2 / 2"), "全部签到后汇总应变为 2 / 2");
    expect(S().extCheckin.accounts["doubao-main"].status === "done" && S().extCheckin.accounts["doubao-main"].streak === 13, "豆包主账号应已签到且连签 +1");
    clearToasts();
    click('[data-act="ext-checkin|doubao-main"]');
    toastHas("今天已签到");

    click('[data-act="ext-detail|doubao-main"]');
    expect(txt(".drawer .drawer-title").includes("Agent 账号"), "应打开 Agent 账号详情抽屉");
    expect(!!$('[data-role="ext-checkin-panel"]'), "豆包账号详情应有签到区");
    expect(txt('[data-role="ext-checkin-status"]') === "已签到", "签到状态应为已签到");
    expect(txt('[data-role="ext-checkin-streak"]').includes("13 天"), "连签天数应为 13 天");
    expect(txt('[data-role="ext-detail-balance"]').includes("¥86.40"), "详情应显示本机采样的可用余额");
    fill("#chk-time", "07:45");
    clearToasts();
    click('[data-act="ext-checkin-save"]');
    expect(S().extCheckin.schedule.time === "07:45" && S().extCheckin.schedule.auto === true, "签到排程时间应保存为 07:45");
    toastHas("07:45");
    click('[data-act="close-drawer"]');

    click('[data-act="account-platform|loomy"]');
    click('[data-act="ext-detail|loomy-main"]');
    expect(!!$('[data-role="ext-checkin-na"]') && !$('[data-role="ext-checkin-panel"]'), "Loomy 账号详情不应有签到区，只给「仅豆包支持签到」说明");
    expect(txt('[data-role="ext-detail-balance"]').includes("¥42.50"), "Loomy 详情应显示自己的余额");
    click('[data-act="close-drawer"]');

    clearToasts();
    click('[data-act="ext-use|loomy-alt"]');
    expect(S().extAccounts.find((a) => a.id === "loomy-alt").current === true && S().extAccounts.find((a) => a.id === "loomy-main").current === false, "Loomy 当前账号应切换为 studio@example.com");
    expect(S().accounts["doubao"].find((a) => a.id === "doubao-main").current === true, "切换 Loomy 当前账号不应影响豆包");
    toastHas("仅影响该平台");
    click('[data-act="ext-use|loomy-main"]');

    click('[data-act="account-platform|raccoon"]');
    click('[data-act="ext-detail|raccoon-main"]');
    expect(!$('[data-role="ext-checkin-panel"]') && !!$('[data-role="ext-checkin-na"]'), "小浣熊账号详情同样不应有签到区");
    clearToasts();
    click('[data-act="ext-refresh|raccoon-main"]');
    toastHas("已刷新 jackey@example.com 余额");
    expect(String(S().extProfiles["raccoon-main"].lastSample).indexOf("今天 ") === 0, "刷新余额应更新最近采样时间");
    click('[data-act="close-drawer"]');

    click('[data-act="ext-detail|raccoon-legacy"]');
    expect(txt(".drawer .drawer-title") === "Agent 账号 · legacy@example.com", "应打开小浣熊 legacy 账号详情");
    clearToasts();
    click('[data-act="ext-toggle|raccoon-legacy"]');
    expect(S().extAccounts.find((a) => a.id === "raccoon-legacy").enabled === false && S().extAccounts.find((a) => a.id === "raccoon-legacy").state === "已停用", "应可停用 Agent 账号");
    toastHas("已停用");
    click('[data-act="ext-toggle|raccoon-legacy"]');
    expect(S().extAccounts.find((a) => a.id === "raccoon-legacy").enabled === true && S().extAccounts.find((a) => a.id === "raccoon-legacy").state === "正常", "再次点击应恢复启用");
    click('[data-act="close-drawer"]');
    click('[data-act="account-platform|all"]');
    expect(!$('[data-role="ext-checkin-panel"]'), "已关闭详情抽屉");
    return "doubao checkin all/single/schedule · loomy / raccoon no checkin · switch / refresh / toggle";
  });

  await check("v10 · 账号型 Agent 登录：豆包 Cookie / 应用内 · Loomy 客户端 / 短信 · 小浣熊 授权 / 令牌 · 重新登录", () => {
    nav("accounts");
    click('[data-act="account-platform|all"]');
    const doubaoBefore = S().accounts.doubao.length;
    const loomyBefore = S().extAccounts.filter((a) => a.platform === "loomy").length;
    const raccoonBefore = S().extAccounts.filter((a) => a.platform === "raccoon").length;

    /* 豆包：Cookie 粘贴（空 → 校验失败；示例 → 保存）· 应用内浏览器 */
    click('[data-act="ext-login|doubao"]');
    expect(txt(".drawer .drawer-title") === "添加豆包账号 · 豆包", "应打开豆包登录抽屉");
    expect($$('[data-act^="ext-login-method|"]').length === 2, "豆包应有 2 种登录方式");
    clearToasts();
    click('[data-act="ext-login-submit"]');
    expect(txt('[data-role="ext-login-error"]').includes("请先粘贴或读取凭据"), "空凭据不得保存");
    expect(S().accounts.doubao.length === doubaoBefore, "校验失败不应新增账号");
    click('[data-act="ext-login-sample"]');
    expect($("#ext-credential").value.includes("sessionid="), "示例凭据应填入");
    click('[data-act="ext-login-submit"]');
    expect(!$(".drawer") && S().accounts.doubao.length === doubaoBefore + 1, "豆包 Cookie 登录应新增 1 个账号");
    expect(S().accounts.doubao.some((a) => a.name === "new-doubao@example.com" && a.scope === "doubao"), "新账号应写入 state.accounts.doubao（同 scope 分区）");

    click('[data-act="ext-login|doubao"]');
    click('[data-act="ext-login-method|1"]');
    expect(txt(".drawer").includes("应用内浏览器"), "第二种方式应为应用内浏览器登录");
    clearToasts();
    click('[data-act="ext-open-login-page"]');
    toastHas("已在浏览器打开 豆包 登录页");
    click('[data-act="ext-login-submit"]');
    expect(!$(".drawer") && S().accounts.doubao.length === doubaoBefore + 2, "应用内登录应再新增 1 个豆包账号");

    /* Loomy：客户端导入 · 短信验证码 */
    click('[data-act="ext-login|loomy"]');
    expect(txt(".drawer .drawer-title") === "添加 Loomy 账号 · Loomy", "应打开 Loomy 登录抽屉");
    clearToasts();
    click('[data-act="ext-login-submit"]');
    expect(txt('[data-role="ext-login-error"]').includes("请先粘贴或读取凭据"), "未读取客户端会话时不得保存");
    click('[data-act="ext-login-loomy-read"]');
    expect(!!$('[data-role="ext-client-session"]'), "读取客户端会话后应显示已读取凭据（掩码）");
    click('[data-act="ext-login-submit"]');
    expect(!$(".drawer") && S().extAccounts.filter((a) => a.platform === "loomy").length === loomyBefore + 1, "Loomy 客户端导入应新增 1 个账号");

    click('[data-act="ext-login|loomy"]');
    click('[data-act="ext-login-method|1"]');
    clearToasts();
    click('[data-act="ext-login-send-code"]');
    expect(txt('[data-role="ext-login-error"]').includes("11 位手机号"), "未填手机号不得发送验证码");
    fill("#ext-phone", "13800138000");
    click('[data-act="ext-login-send-code"]');
    expect(!!$('[data-role="ext-sms-sent"]'), "发送后应显示验证码已发送提示");
    fill("#ext-code", "123456");
    click('[data-act="ext-login-submit"]');
    expect(!$(".drawer") && S().extAccounts.filter((a) => a.platform === "loomy").length === loomyBefore + 2, "短信登录应再新增 1 个 Loomy 账号");
    expect(S().extAccounts.some((a) => a.platform === "loomy" && a.name === "138****8000"), "短信登录账号名应为脱敏手机号");

    /* 小浣熊：网页授权 · 粘贴 xhx_token */
    click('[data-act="ext-login|raccoon"]');
    expect(txt(".drawer .drawer-title") === "添加小浣熊账号 · 商汤小浣熊", "应打开小浣熊登录抽屉");
    click('[data-act="ext-login-oauth-start"]');
    expect(!!$('[data-role="ext-oauth-waiting"]'), "开始授权后应显示等待授权状态");
    click('[data-act="ext-login-oauth-finish"]');
    expect(!$(".drawer") && S().extAccounts.filter((a) => a.platform === "raccoon").length === raccoonBefore + 1, "完成授权应新增 1 个小浣熊账号");

    click('[data-act="ext-login|raccoon"]');
    click('[data-act="ext-login-method|1"]');
    click('[data-act="ext-login-sample"]');
    click('[data-act="ext-login-submit"]');
    expect(!$(".drawer") && S().extAccounts.filter((a) => a.platform === "raccoon").length === raccoonBefore + 2, "xhx_token 登录应再新增 1 个小浣熊账号");

    /* 重新登录：登录失效账号 → 正常 */
    expect(S().extAccounts.find((a) => a.id === "raccoon-legacy").needsLogin === true, "legacy 账号初始应为登录失效");
    click('[data-act="ext-login-account|raccoon-legacy"]');
    expect(txt(".drawer .drawer-title") === "重新登录 · legacy@example.com", "重新登录抽屉应带账号名");
    click('[data-act="ext-login-oauth-start"]');
    click('[data-act="ext-login-oauth-finish"]');
    expect(!$(".drawer"), "重新登录成功应关闭抽屉");
    const legacy = S().extAccounts.find((a) => a.id === "raccoon-legacy");
    expect(legacy.needsLogin === false && legacy.state === "正常", "重新登录后账号应恢复正常");
    return "doubao cookie / in-app · loomy client / sms · raccoon oauth / token · relogin";
  });

  await check("v10 · 账号型 Agent 导出导入：含凭据警示 · 导入校验（重复跳过 / 非法 JSON）", () => {
    nav("accounts");
    click('[data-act="account-platform|all"]');
    const loomyN = S().extAccounts.filter((a) => a.platform === "loomy").length;

    click('[data-act="ext-export-open|loomy"]');
    expect(txt(".drawer .drawer-title") === "导出 Agent 账号 · Loomy", "应打开 Loomy 导出抽屉");
    expect(txt('[data-role="ext-export-warning"]').includes("等同于账号密码"), "导出抽屉应先警示凭据等同于账号密码");
    expect(txt('[data-role="ext-export-count"]').includes(loomyN + " 个账号"), "导出应显示账号数：" + txt('[data-role="ext-export-count"]'));
    clearToasts();
    click('[data-act="ext-export-confirm|loomy"]');
    expect(txt('[data-role="ext-export-done"]').includes("buddy-switch-external-loomy-2026-12-18.json"), "导出完成后应显示文件名");
    expect(txt('[data-role="ext-export-done"]').includes("含登录凭据"), "导出完成提示应再次强调含凭据");
    toastHas("含登录凭据，请妥善保管");
    click('[data-act="close-drawer"]');

    click('[data-act="ext-import-open|doubao"]');
    expect(txt(".drawer .drawer-title") === "导入 Agent 账号", "应打开 Agent 账号导入抽屉");
    expect($("#ext-imp-json").value.includes("imported-loomy@example.com"), "导入抽屉应预填示例 JSON");
    clearToasts();
    click('[data-act="ext-import-confirm"]');
    expect(txt('[data-role="ext-import-done"]').includes("新增 1 个，跳过 1 个"), "导入应新增 1 个、重复跳过 1 个：" + txt('[data-role="ext-import-done"]'));
    expect(S().extAccounts.some((a) => a.platform === "loomy" && a.name === "imported-loomy@example.com"), "导入的新账号应进入 loomy 分区");
    toastHas("新增 1 个，跳过 1 个");

    fill("#ext-imp-json", "{ not json");
    click('[data-act="ext-import-confirm"]');
    expect(txt('[data-role="ext-import-done"]').includes("JSON 解析失败"), "非法 JSON 应报解析失败");
    click('[data-act="close-drawer"]');
    return "credential warning · export done · import dedupe + invalid json";
  });

  await check("v10 · 额度页余额卡：豆包 / Loomy / 小浣熊 三平台分段 + 采样折线 · 5 个用量子页 · 刷新采样 · 查看用量跳转", () => {
    nav("quota");
    click('[data-act="quota-tab|overview"]');
    click('[data-act="v10-agent|all"]');
    expect($$(".tabs .tab").length === 4, "额度页应保持 4 个主 tab");
    const bal = $('[data-role="agent-balance"]');
    expect(!!bal && bal.getAttribute("data-agent") === "all" && bal.textContent.includes("豆包") && bal.textContent.includes("¥86.40"), "默认应显示豆包余额 ¥86.40");
    const segActs = $$('[data-role="ext-quota-tabs"] [data-act]').map((e) => e.getAttribute("data-act"));
    for (const k of ["ext-quota-platform|doubao", "ext-quota-platform|loomy", "ext-quota-platform|raccoon"]) expect(segActs.includes(k), "余额卡平台分段缺少：" + k);
    expect(!!$('[data-role="ext-balance-spark"] svg'), "余额卡应有本机采样折线（内联 SVG）");
    expect(!!$('[data-role="ext-usage"]') && !!$('[data-role="ext-usage-tabs"]'), "全部 Agent 时独立账本用量以折叠区呈现");

    click('[data-act="ext-quota-platform|loomy"]');
    expect(txt('[data-role="agent-balance"]').includes("Loomy") && txt('[data-role="agent-balance"]').includes("¥42.50"), "切到 Loomy 应显示 Loomy 余额");
    expect(txt('[data-role="ext-usage"]').includes("Loomy"), "用量子页应跟随平台切换");
    click('[data-act="ext-quota-platform|raccoon"]');
    expect(txt('[data-role="agent-balance"]').includes("商汤小浣熊") && txt('[data-role="agent-balance"]').includes("¥18.00"), "切到小浣熊应显示小浣熊余额");

    const usageActs = $$('[data-role="ext-usage-tabs"] [data-act]').map((e) => e.getAttribute("data-act"));
    for (const k of ["ext-usage-tab|trend", "ext-usage-tab|models", "ext-usage-tab|requests", "ext-usage-tab|keys", "ext-usage-tab|credits"]) expect(usageActs.includes(k), "用量子 tab 缺少：" + k);
    expect(!!$('[data-role="ext-usage-bars"]'), "趋势子页应有每日 token 柱");
    click('[data-act="ext-usage-tab|models"]');
    expect(txt('[data-role="ext-usage-models"]').includes("xhx-coder-32b"), "模型子页应列出模型用量");
    click('[data-act="ext-usage-tab|requests"]');
    expect(txt('[data-role="ext-usage-requests"]').includes("Anthropic Messages") && txt('[data-role="ext-usage-requests"]').includes("401"), "请求子页应列出请求事实（含失败状态码）");
    click('[data-act="ext-usage-tab|keys"]');
    const maskedBefore = txt('[data-role="ext-key-masked"]');
    expect($$('[data-role="ext-key-masked"]').length === 1, "密钥子页应单 Key 展示本机 Key");
    clearToasts();
    click('[data-act="ext-key-rotate|raccoon"]');
    expect(txt('[data-role="ext-key-masked"]') !== maskedBefore, "轮换后本机 Key 掩码应变化");
    toastHas("已轮换本机 Key");
    click('[data-act="ext-usage-tab|credits"]');
    expect(txt('[data-role="ext-usage-credits"]').includes("¥18.00") && txt('[data-role="ext-usage-credits"]').includes("legacy@example.com"), "积分子页应列出各账号余额与签到");
    click('[data-act="ext-usage-tab|trend"]');

    const samplesBefore = S().extUsage.raccoon.samples.slice();
    const balBefore = S().extUsage.raccoon.balance;
    const kpiBefore = Number(S().extUsage.raccoon.kpis.samples);
    clearToasts();
    click('[data-act="ext-quota-refresh"]');
    const expectedNext = Math.round((balBefore - 0.1) * 100) / 100;
    const afterSamples = S().extUsage.raccoon.samples;
    expect(S().extUsage.raccoon.balance === expectedNext, "刷新余额应减去 0.10：" + balBefore + " → " + S().extUsage.raccoon.balance);
    expect(afterSamples[afterSamples.length - 1] === expectedNext, "最新采样点应为新余额");
    expect(afterSamples.length === Math.min(7, samplesBefore.length + 1), "采样点应追加并保留最近 7 个，实际 " + afterSamples.length);
    expect(Number(S().extUsage.raccoon.kpis.samples) === kpiBefore + 1, "采样点计数应 +1");
    toastHas("已刷新 商汤小浣熊 余额");

    click('[data-act="v10-agent|workbuddy"]');
    expect(!$('[data-role="agent-balance"]'), "选 WorkBuddy 时不应出现独立余额卡");
    click('[data-act="v10-agent|all"]');
    expect(!!$('[data-role="agent-balance"]'), "回到全部 Agent 应恢复余额卡");
    click('[data-act="ext-quota-platform|doubao"]');
    click('[data-act="ext-usage-tab|trend"]');

    nav("accounts");
    click('[data-act="account-platform|all"]');
    const jump = $('[data-role="agent-group-actions"] [data-act="ext-usage-jump|loomy"]');
    expect(!!jump, "Loomy 分组操作条应有「查看用量」入口");
    jump.click();
    expect(S().dest === "quota" && S().v9.agent === "loomy", "「查看用量」应跳到额度页并筛选到 Loomy，实际 " + S().dest + " / " + S().v9.agent);
    expect(!!$('[data-role="v10-usage-ext"]') && !!$('[data-role="agent-balance"].v10-balance-single'), "跳转后应显示 Loomy 的独立账本提示卡 + 单 Agent 余额卡");
    expect(txt('[data-role="agent-balance"]').includes("¥42.50"), "跳转后余额卡应显示 Loomy ¥42.50");
    click('[data-act="v10-agent|all"]');
    click('[data-act="ext-quota-platform|doubao"]');
    click('[data-act="ext-usage-tab|trend"]');
    return "3-platform balance · 5 usage tabs · refresh sample · jump";
  });

  await check("v7 · 统一网关 › 模型目录：平台 Seg（WorkBuddy / Trae / Qoder）· 各平台模型表 / 降级链 · WorkBuddy 才有探测矩阵", () => {
    nav("gateway");
    gwSub("u-models");
    expect(!!$('[data-role="gw-models-platform"]') && $$('[data-role="gw-models-platform"] [data-act]').length === 3, "模型目录应有 3 项平台 Seg");
    expect(!doc.querySelector('[data-act^="gw-type|"]') && !doc.querySelector('[data-act^="gw-platform|"]'), "不得再有独立网关 / 网关类型切换");

    /* WorkBuddy（默认） */
    expect(!!$('[data-role="model-table"]') && !!$('[data-model="wb-cn/deepseek-chat"]'), "默认应为 WorkBuddy 模型目录");
    expect(!!$('[data-role="probe-card"]'), "WorkBuddy 模型目录应带限流探测矩阵");
    expect(!!$('[data-role="fallback-card"] [data-fallback-chain="fb-w1"]'), "WorkBuddy 应有自己的降级链");

    /* Trae */
    click('[data-act="gw-models-platform|trae"]');
    expect(!!$('[data-model="trae-global/kimi-k2"]'), "切到 Trae 应显示 Trae 模型表");
    expect(!$('[data-role="probe-card"]'), "Trae 不应出现 WorkBuddy 的探测卡");
    expect(txt('[data-model="trae-global/kimi-k2"] [data-role="model-image"]') === "未声明", "Trae 模型的图片输入应为未声明");
    expect(!!$('[data-role="fallback-card"] [data-fallback-chain="fb-t1"]'), "Trae 应有自己的降级链（fb-t1）");
    click('[data-act="model-toggle|trae-cn/deepseek-v3.1"]');
    expect(S().traeGw.models.find((m) => m.id === "trae-cn/deepseek-v3.1").enabled === true, "应可启用 Trae 模型");
    expect(!S().models.some((m) => m.id === "trae-cn/deepseek-v3.1"), "Trae 模型不应写入 WorkBuddy 的 state.models");

    /* Qoder */
    click('[data-act="gw-models-platform|qoder"]');
    expect(!!$('[data-role="model-table"]') && !!$('[data-role="fallback-card"]'), "切到 Qoder 应显示 Qoder 模型表与降级链");

    /* 账号池仍是跨平台统一入口（单页） */
    gwSub("u-pool");
    expect(txt('[data-role="pool-card"]').includes("账号池（跨平台统一入口）"), "账号池仍是跨平台统一入口");
    const stdTotal = Object.keys(S().accounts).reduce((n, k) => n + S().accounts[k].length, 0);
    expect($$("[data-pool]").length === stdTotal, "跨平台账号池应列出全部标准账号 = " + stdTotal + "，实际 " + $$("[data-pool]").length);
    expect(!!$('[data-pool="doubao-main"]') && !$('[data-pool="loomy-main"]'), "跨平台账号池含豆包账号、不含 Loomy / 小浣熊（外部平台不进网关账号池）");

    /* 全页不应再出现独立网关术语 / 独立端口 */
    const gwTxt = txt("#view") + txt("#sidebar");
    expect(!gwTxt.includes("独立网关") && !/57890|57894|57895/.test(gwTxt), "网关页与侧栏不得再出现独立网关 / 旧端口");
    return "models platform seg · trae / qoder tables + fallback · unified pool";
  });

  await check("v6 · 统一网关健康四态：可调用 / 未识别模型 / 无可用账号 / 无账号 / 已停用 · 看池 · 结论条", () => {
    nav("gateway");
    gwSub("u-ns");
    expect(!!$('[data-role="unified-ns"]'), "统一网关命名空间页应渲染");
    const health = (id) => txt('[data-ns="' + id + '"] [data-role="ns-health"]');
    expect(health("wb-cn") === "可调用", "wb-cn 应为可调用，实际 " + health("wb-cn"));
    expect(health("wb-global") === "未识别模型", "wb-global 应为未识别模型，实际 " + health("wb-global"));
    expect(health("trae-cn") === "无可用账号", "trae-cn 应为无可用账号，实际 " + health("trae-cn"));
    expect(health("trae-global") === "无账号", "trae-global 应为无账号，实际 " + health("trae-global"));
    expect(health("qoder-cn") === "可调用", "qoder-cn 应为可调用，实际 " + health("qoder-cn"));
    expect(txt('[data-role="uni-verdict"]').includes("统一网关结论") && txt('[data-role="uni-verdict"]').includes("部分不可用"), "应给出统一网关结论条：" + txt('[data-role="uni-verdict"]'));
    expect(!!$('[data-ns="zhipu"][data-ns-kind="provider"]'), "供应商命名空间行应保留");

    click('[data-act="uni-pool|trae-cn"]');
    const detail = $('[data-role="uni-pool-detail"]');
    expect(!!detail && detail.textContent.includes("trae-cn 池") && detail.textContent.includes("限流冷却中"), "看池应展开账号与已识别模型");
    expect(detail.textContent.includes("trae-cn/doubao-seed-code"), "看池应列出已识别模型");
    click('[data-act="uni-pool|trae-cn"]');
    expect(!$('[data-role="uni-pool-detail"]'), "再次点击应收起池详情");

    clearToasts();
    click('[data-act="ns-toggle|trae-cn"]');
    expect(health("trae-cn") === "已停用", "停用命名空间后健康应变为已停用，实际 " + health("trae-cn"));
    click('[data-act="ns-toggle|trae-cn"]');
    expect(health("trae-cn") === "无可用账号", "恢复启用后应回到无可用账号，实际 " + health("trae-cn"));
    return "health states · pool detail · verdict";
  });

  await check("v6 · 网关：接入说明（协议 × 客户端）· 请求风控（就地校验 / 保存）· 模型降级链（校验 / 新建 / 启停 / 流水 / 删除）", () => {
    nav("gateway");
    gwSub("u-ov");
    expect(!!$('[data-role="integration-guide"]'), "统一网关概览应有接入说明卡");
    expect(txt('[data-role="guide-snippet"]').includes("model_provider") && txt('[data-role="guide-snippet"]').includes("57892/v1"), "默认 OpenAI × Codex 片段应带统一网关地址 57892");
    click('[data-act="guide-proto|anthropic"]');
    expect(S().gwGuide.protocol === "anthropic" && S().gwGuide.tool === "claude-code", "切到 Anthropic 后工具应回落到 Claude Code");
    expect(txt('[data-role="guide-snippet"]').includes("ANTHROPIC_BASE_URL") && txt('[data-role="guide-snippet"]').includes("57892/anthropic"), "Anthropic 片段应带 /anthropic 入口");
    expect(txt('[data-role="guide-curl"]').includes("curl") && txt('[data-role="guide-curl"]').includes("/v1/messages"), "应给出原始 curl 请求");
    click('[data-act="guide-tool|opencode"]');
    expect(txt('[data-role="guide-snippet"]').includes("@ai-sdk/anthropic"), "OpenCode 片段应使用 anthropic provider");
    click('[data-act="guide-proto|openai"]');
    expect(txt('[data-role="guide-snippet"]').includes("@ai-sdk/openai-compatible"), "切回 OpenAI 后工具保持 OpenCode");
    clearToasts(); click('[data-act="guide-copy"]');
    toastHas("已复制接入配置片段（opencode）");
    clearToasts(); click('[data-act="guide-copy-curl"]');
    toastHas("已复制 curl 请求");
    click('[data-act="guide-tool|codex"]');

    /* 请求风控 */
    expect(!!$('[data-role="risk-card"]') && txt('[data-role="risk-state"]') === "已关闭", "请求风控默认应为关闭");
    click('[data-act="risk-toggle"]');
    expect(S().risk.enabled === true && txt('[data-role="risk-state"]') === "已启用", "开关应启用请求风控");
    click('[data-act="risk-open"]');
    expect(txt(".drawer .drawer-title") === "请求风控设置", "应打开风控设置抽屉");
    expect($("#risk-rpm").value === "30", "速率上限初始应为 30");
    fill("#risk-rpm", "9999");
    click('[data-act="risk-save"]');
    expect(!!$('[data-role="risk-error"]') && txt('[data-role="risk-error"]').includes("范围为 0–600"), "超范围应就地报错：" + txt('[data-role="risk-error"]'));
    expect(S().risk.requests_per_minute === 30, "校验失败不得保存");
    fill("#risk-rpm", "120");
    fill("#risk-gap", "1500");
    clearToasts();
    click('[data-act="risk-save"]');
    expect(!$(".drawer"), "保存成功应关闭抽屉");
    expect(S().risk.requests_per_minute === 120 && S().risk.min_account_gap_ms === 1500 && S().risk.enabled === true, "风控设置应保存（120 次 / 分钟 · 间隔 1500ms）");
    toastHas("风控设置已保存");
    expect(txt('[data-role="risk-card"]').includes("120 次 / 分钟"), "风控卡应显示新参数");

    /* 模型降级链（v7：在「统一网关 › 模型目录」的平台维度下） */
    gwSub("u-models");
    click('[data-act="gw-models-platform|workbuddy"]');
    expect(!!$('[data-role="fallback-card"]') && txt('[data-role="fallback-badge"]') === "已关闭 · 2 条", "降级链默认应关闭并显示 2 条：" + txt('[data-role="fallback-badge"]'));
    click('[data-act="fallback-events|fb-w1"]');
    expect(txt('[data-fallback-chain="fb-w1"]').includes("模型级限流（6004）"), "应展开降级流水");
    click('[data-act="fallback-events|fb-w1"]');
    expect(!txt('[data-fallback-chain="fb-w1"]').includes("模型级限流（6004）"), "再次点击应收起流水");
    click('[data-act="fallback-chain-toggle|fb-w2"]');
    expect(S().fallbacks.workbuddy.chains.find((c) => c.id === "fb-w2").enabled === true, "单条降级链应可启用");
    click('[data-act="fallback-chain-toggle|fb-w2"]');
    expect(S().fallbacks.workbuddy.chains.find((c) => c.id === "fb-w2").enabled === false, "单条降级链应可停用");
    click('[data-act="fallback-toggle|workbuddy"]');
    expect(S().fallbacks.workbuddy.enabled === true && txt('[data-role="fallback-badge"]').includes("已启用"), "降级总开关应可启用");
    click('[data-act="fallback-toggle|workbuddy"]');
    expect(S().fallbacks.workbuddy.enabled === false, "降级总开关应可关闭");

    click('[data-act="fallback-new|workbuddy"]');
    expect(txt(".drawer .drawer-title") === "新建降级链 · workbuddy", "应打开新建降级链抽屉");
    click('[data-act="fallback-save"]');
    expect(!!$('[data-role="fb-error"]') && txt('[data-role="fb-error"]').includes("请选择主模型"), "未选主模型应就地报错");
    setSelect("#fb-from", "wb-cn/deepseek-reasoner");
    setCheck('[data-v6-fb-target][value="wb-cn/deepseek-chat"]', true);
    clearToasts();
    click('[data-act="fallback-save"]');
    expect(!$(".drawer"), "保存后应关闭抽屉");
    const chains = S().fallbacks.workbuddy.chains;
    expect(chains.length === 3, "应新增 1 条降级链，实际 " + chains.length);
    const newChain = chains.find((c) => c.id !== "fb-w1" && c.id !== "fb-w2");
    expect(!!newChain && newChain.from === "wb-cn/deepseek-reasoner" && JSON.stringify(newChain.targets) === JSON.stringify(["wb-cn/deepseek-chat"]), "新降级链的主模型与目标应正确");
    toastHas("已保存降级链");

    click('[data-act="fallback-new|workbuddy"]');
    setSelect("#fb-from", "wb-cn/deepseek-chat");
    const fbTargets = $$("[data-v6-fb-target]");
    expect(fbTargets.length >= 3, "新建降级链应至少列出 3 个备选模型，实际 " + fbTargets.length);
    fbTargets.slice(0, 3).forEach((el) => setCheck('[data-v6-fb-target][value="' + el.value + '"]', true));
    click('[data-act="fallback-save"]');
    expect(!!$('[data-role="fb-error"]') && txt('[data-role="fb-error"]').includes("最多 2 个"), "选了 3 个备选应报「最多 2 个」");
    click('[data-act="close-drawer"]');

    click('[data-act="fallback-edit|' + newChain.id + '"]');
    expect(txt(".drawer .drawer-title") === "编辑降级链 · workbuddy", "应打开编辑降级链抽屉");
    click('[data-act="fallback-del|' + newChain.id + '"]');
    expect(!$(".drawer") && S().fallbacks.workbuddy.chains.length === 2, "删除后应回到 2 条降级链");
    return "guide protocol × tool · risk validation / save · fallback CRUD + validation";
  });

  await check("v6 · 模型目录：能力列 · 图片输入三态覆盖 · 思考档默认档保存 · 限流探测矩阵（单格实测 / 批量 / 导出 / 刷新目录）", () => {
    nav("gateway");
    gwSub("u-models");
    click('[data-act="gw-models-platform|workbuddy"]');
    expect(!!$('[data-role="models-card"]') && !!$('[data-role="model-table"]'), "WorkBuddy 模型目录应渲染");
    expect(txt('[data-role="catalog-source"]').includes("目录来源") && txt('[data-role="catalog-source"]').includes("最近刷新"), "应有目录来源条");
    expect(txt('[data-model="wb-cn/deepseek-chat"] [data-role="model-image"]') === "不支持", "deepseek-chat 图片输入默认应为不支持");
    click('[data-act="model-image|wb-cn/deepseek-chat"]');
    expect(txt('[data-model="wb-cn/deepseek-chat"] [data-role="model-image"]') === "支持", "点击后应覆盖为支持");
    expect(S().modelMeta["wb-cn/deepseek-chat"].image.source === "override" && S().modelMeta["wb-cn/deepseek-chat"].image.cap === "yes", "覆盖来源应为用户覆盖");
    click('[data-act="model-image|wb-cn/deepseek-chat"]');
    expect(txt('[data-model="wb-cn/deepseek-chat"] [data-role="model-image"]') === "不支持" && S().modelMeta["wb-cn/deepseek-chat"].image.source === "upstream", "再次点击应还原为上游声明");
    expect(txt('[data-model="wb-cn/glm-4v-plus"] [data-role="model-image"]') === "支持", "glm-4v-plus 图片输入应为支持");

    expect(txt('[data-model="wb-cn/deepseek-chat"] [data-role="model-efforts"]').includes("high"), "应有思考档位列表");
    expect(txt('[data-model="wb-cn/deepseek-chat"] [data-role="model-effort-default"]') === "high", "默认思考档初始应为 high");
    setSelect('[data-v6-effort="wb-cn/deepseek-chat"]', "low");
    expect(S().modelMeta["wb-cn/deepseek-chat"].defaultEffort === "low", "默认思考档应保存为 low");
    expect(txt('[data-model="wb-cn/deepseek-chat"] [data-role="model-effort-default"]') === "low", "表格应标出新的默认档");
    toastHas("默认思考档");

    expect(!!$('[data-role="probe-card"]'), "WorkBuddy 模型目录下应有探测卡");
    expect($$("[data-probe-key]").length === 6, "默认 3 账号 × 2 模型 = 6 格，实际 " + $$("[data-probe-key]").length);
    expect(txt('[data-probe-key="qa-bot::wb-cn/deepseek-chat"]').includes("限流"), "种子数据里 qa-bot 应显示限流");
    click('[data-act="probe-model|wb-cn/deepseek-reasoner"]');
    expect(S().probe.models.length === 1 && $$("[data-probe-key]").length === 3, "取消勾选 1 个模型后应剩 3 格");
    click('[data-act="probe-model|wb-cn/deepseek-reasoner"]');
    expect(S().probe.models.length === 2 && $$("[data-probe-key]").length === 6, "重新勾选后应恢复 6 格");
    clearToasts();
    click('[data-act="probe-cell|jackey::wb-cn/deepseek-chat"]');
    expect(S().probe.results["jackey::wb-cn/deepseek-chat"].state === "ok", "单格实测 jackey 应为可用");
    expect(txt('[data-probe-key="jackey::wb-cn/deepseek-chat"]').includes("可用"), "单格实测后应更新格子文案");
    toastHas("已实测");
    clearToasts();
    click('[data-act="probe-start"]');
    toastHas("探测完成：共 6 格");
    expect(txt('[data-role="probe-summary"]').includes("命中 2 格"), "探测汇总应命中 2 格（qa-bot × 2 模型）：" + txt('[data-role="probe-summary"]'));
    clearToasts();
    click('[data-act="probe-export"]');
    toastHas("CSV");
    setCheck("#probe-adopt", false);
    expect(S().probe.adopt === false, "回填池冷却开关应可关闭");
    setCheck("#probe-adopt", true);
    clearToasts();
    const atBefore = S().catalogRefreshedAt;
    click('[data-act="catalog-refresh"]');
    expect(S().catalogRefreshedAt !== atBefore, "刷新目录来源应更新时间");
    toastHas("已刷新目录来源");
    clearToasts();
    click('[data-act="model-probe-one|wb-cn/deepseek-chat"]');
    toastHas("探测完成：wb-cn/deepseek-chat · 3 个账号");
    return "image override · efforts default · probe matrix 6 cells";
  });

  await check("v6 · 客户端限流卡（账号详情内嵌）：7 天 / 30 天 / 全部 · 实测 · 跳探测矩阵 · 原换号确认不回归", () => {
    nav("accounts");
    click('[data-act="account-platform|all"]');
    click('[data-act="open-account|trae-work"]');
    expect(!!$(".drawer"), "应打开账号详情抽屉");
    expect(!!$('[data-role="switch-confirm"]'), "账号详情原「切号存活确认」应保留");
    expect(!!$('[data-role="client-limits-card"]'), "账号详情应内嵌客户端限流卡");
    const winActs = $$('[data-role="limit-window"] [data-act]').map((e) => e.getAttribute("data-act"));
    expect(winActs.includes("limit-window|7") && winActs.includes("limit-window|30") && winActs.includes("limit-window|all"), "限流窗口应有 7 天 / 30 天 / 全部");
    expect($$("[data-limit-entry]").length === 1, "近 7 天 trae-work 应只有 1 条限流（cl-5），实际 " + $$("[data-limit-entry]").length);
    expect(txt('[data-limit-entry="cl-5"]').includes("仍受限"), "cl-5 状态应为仍受限（active）");
    click('[data-act="limit-window|all"]');
    expect($$("[data-limit-entry]").length === 2, "全部窗口应看到 2 条（cl-5 active / cl-6 recovered），实际 " + $$("[data-limit-entry]").length);
    expect(txt('[data-limit-entry="cl-6"]').includes("已恢复"), "cl-6 状态应为已恢复");
    click('[data-act="limit-window|30"]');
    expect($$("[data-limit-entry]").length === 2, "近 30 天应含 cl-5（今天）与 cl-6（17 天前）共 2 条，实际 " + $$("[data-limit-entry]").length);
    return "limits card · 7 / 30 / all windows";
  });

  await check("v6 · 客户端限流卡：实测结论写回 · 跳转探测矩阵 · 无限流记录空态", () => {
    nav("accounts");
    click('[data-act="account-platform|all"]');
    click('[data-act="open-account|trae-work"]');
    click('[data-act="limit-window|all"]');
    clearToasts();
    click('[data-act="limit-probe|cl-5"]');
    expect(txt('[data-limit-entry="cl-5"] [data-role="limit-probe-verdict"]').includes("限流"), "仍受限条目实测后应显示 限流（429）");
    toastHas("仍受限（429）");
    click('[data-act="open-probe-matrix"]');
    expect(S().dest === "gateway" && S().gwSub === "u-models" && S().gwModelPlatform === "workbuddy", "应跳到统一网关 › 模型目录 › WorkBuddy 的探测卡");
    expect(!$(".drawer"), "跳转后账号抽屉应关闭");
    expect(!!$('[data-role="probe-card"]'), "跳转后应看到探测卡");
    nav("accounts");
    click('[data-act="open-account|trae-work"]');
    click('[data-act="limit-window|7"]');
    click('[data-act="close-drawer"]');
    click('[data-act="open-account|intl-team"]');
    expect(!!$('[data-role="client-limits-card"]') && txt('[data-role="client-limits-card"]').includes("没有该账号的限流记录"), "没有限流记录的账号应给出空态说明");
    click('[data-act="close-drawer"]');
    return "probe verdict · jump to matrix · empty state";
  });

  await check("v6 · 打赏：侧栏入口 · 设置卡 · 抽屉（微信 / 支付宝收款码 + 爱发电 + Star）· 命令面板", () => {
    expect(!!$("#sidebar .side-donate"), "侧栏应有打赏入口");
    expect($("#sidebar .side-donate").getAttribute("data-act") === "open-donate", "侧栏打赏入口应触发 open-donate");
    click("#sidebar .side-donate");
    expect(txt(".drawer .drawer-title") === "支持 Buddy Switch", "应打开打赏抽屉");
    expect(!!$('[data-role="donate-qr-wechat"] svg') && !!$('[data-role="donate-qr-alipay"] svg'), "打赏抽屉应有微信 / 支付宝收款码（内联 SVG）");
    const dn = txt(".drawer");
    expect(dn.includes("微信支付") && dn.includes("支付宝") && dn.includes("爱发电") && dn.includes("GitHub"), "打赏抽屉应包含微信 / 支付宝 / 爱发电 / GitHub");
    expect(dn.includes("打赏完全自愿") && dn.includes("不影响任何功能"), "打赏应说明完全自愿、不影响功能");
    clearToasts(); click('[data-act="donate-ifdian"]'); toastHas("爱发电");
    clearToasts(); click('[data-act="donate-star"]'); toastHas("GitHub");
    clearToasts(); click('[data-act="donate-repo"]'); toastHas("项目主页");
    click('[data-act="close-drawer"]');

    nav("settings");
    expect(!!$('[data-role="settings-donate"]'), "设置页应有打赏卡");
    click('[data-role="settings-donate"] [data-act="open-donate"]');
    expect(txt(".drawer .drawer-title") === "支持 Buddy Switch", "设置页打赏卡应能打开抽屉");
    click('[data-act="close-drawer"]');

    click('[data-act="open-palette"]');
    typeInto("#palette-input", "打赏");
    expect(txt("#palette-list").includes("请作者喝杯饮料"), "命令面板应能搜到打赏");
    click('[data-act="pal-run|0"]');
    expect(txt(".drawer .drawer-title") === "支持 Buddy Switch", "命令面板运行打赏应打开抽屉");
    click('[data-act="close-drawer"]');

    click('[data-act="open-palette"]');
    typeInto("#palette-input", "回收站");
    expect(txt("#palette-list").includes("打开账号回收站"), "命令面板应能搜到回收站");
    click('[data-act="pal-run|0"]');
    expect(S().dest === "accounts" && !!S().drawer && S().drawer.type === "recycle-bin", "命令面板应能打开回收站");
    expect(txt(".drawer").includes("回收站是空的"), "清空后的回收站应为空态");
    click('[data-act="close-drawer"]');
    return "sidebar + settings + palette + donate drawer";
  });

  await check("v6 · 设计说明：覆盖 v6 外部平台 / 网关 / 账号补齐条目（12–19），保留 09–11", () => {
    click('[data-act="open-design-notes"]');
    const notes = txt(".drawer");
    for (const k of ["12 · 外部平台：登录（E1）", "13 · 外部平台：签到与账号卡", "14 · 外部平台：导出导入与回收站", "15 · 外部平台：用量与余额", "16 · 模型能力 / 图像列 / 思考档（G5）", "17 · 模型降级 / 探测 / 风控 / 接入说明（G2–G4 · G6）", "18 · 统一网关健康四态 + Trae / Qoder 独立网关（G8 · G9）", "19 · 账号导入导出 / 表格 + 多选批量 / 客户端限流 / 打赏（A2–A4 · K5）"]) {
      expect(notes.includes(k), "设计说明缺少 v6 条目：" + k);
    }
    expect(notes.includes("09 · 供给侧：供应商（PV-1…PV-3）") && notes.includes("10 · 添加供应商：预设优先的两步抽屉"), "v5 设计说明条目（09–10）应保留");
    click('[data-act="close-drawer"]');
    return "v6 notes 12–19 + v5 notes kept";
  });

  /* ======================================================================
       v7 新增：交互体验优化验收（UX-1 ～ UX-6 · F1–F8）
       ====================================================================== */
  const V7_PAGES = ["overview", "accounts", "quota", "sessions", "gateway", "providers", "agent-binding", "routing", "config", "automation", "plugins", "trust", "settings"];
  const numOf = (s) => Number((String(s).match(/\d+/) || [0])[0]);

  await check("v7 · UX-3 / v8 · 术语扫描：默认界面不出现内部口径词（13 页 + 网关 6 项 + 通用能力各 tab + 功能插件）", () => {
    if (doc.body.classList.contains("anno-on")) click('[data-act="toggle-anno"]');
    const banned = ["已注册", "未注册", "ready", "页内", "贡献", "只读投影", "S3", "内核托管", "VersionAccounts", "mode: mask", "不接管", "不产生整页占位", "fail-closed", "features[]", "规划中", "DP-", "WP-", "X2 ·", "口径："];
    const scan = (label) => {
      const t = txt("#view");
      for (const b of banned) expect(!t.includes(b), label + " 出现禁用词「" + b + "」…" + t.slice(Math.max(0, t.indexOf(b) - 30), t.indexOf(b) + 40) + "…");
    };
    for (const p of V7_PAGES) { nav(p); scan(p); }
    nav("gateway");
    for (const s of ["u-ov", "u-ns", "u-keys", "u-models", "u-pool", "logs"]) {
      click(`[data-act="gw-sub|${s}"]`);
      scan("网关 › " + s);
    }
    gwSub("u-ov");
    for (const d of ["config", "automation", "trust"]) {
      nav(d);
      click(`[data-act="v4-platform-generic|${d}"]`);
      const n = $$('[data-role="nav-group-sections"] .tab').length;
      for (let i = 0; i < n; i++) {
        const tb = $$('[data-role="nav-group-sections"] .tab')[i];
        const label = tb.textContent.trim();
        tb.click();
        scan(d + " › 通用能力 › " + label);
      }
    }
    nav("plugins");
    click('[data-act="plugin-page-tab|functions"]');
    for (const t of ["installed", "permissions", "runtime"]) { click(`[data-act="plugin-tab|${t}"]`); scan("扩展 › 功能插件 › " + t); }
    click('[data-act="plugin-tab|installed"]');
    click('[data-act="plugin-page-tab|platform"]');
    nav("overview");
    expect(!txt("#sidebar .ver-row").includes("v6"), "侧栏版本行不应再显示 v6");
    return "jargon-free · 13 pages (含 providers / agent-binding) + 6 gateway sub views + generic tabs + functions";
  });

  await check("v7 · R1 页面头模板：每页副标题 ≤ 30 字 · 主按钮 ≤ 1 · H1 旁「?」本页说明", () => {
    for (const p of V7_PAGES) {
      nav(p);
      const head = $("#view .page-head");
      expect(!!head, p + " 缺少页面头模板");
      const sub = head.querySelector("p");
      const subTxt = sub ? sub.textContent.trim() : "";
      expect(subTxt.length > 0 && subTxt.length <= 30, p + " 页副标题应为一句 ≤ 30 字（当前 " + subTxt.length + " 字）：" + subTxt);
      expect(head.querySelectorAll(".btn.primary").length <= 1, p + " 页头主按钮应 ≤ 1 个");
      expect(!!head.querySelector('[data-act="open-page-help"]'), p + " 页头缺少「?」本页说明按钮");
      expect(!head.querySelector(".anno"), p + " 默认态页头不应出现规格标注");
    }
    nav("accounts");
    click('[data-act="open-page-help"]');
    expect(txt(".drawer .drawer-title").includes("本页说明"), "点「?」应打开本页说明抽屉");
    expect(!!$(".drawer .v7-confirm-impact"), "本页说明应使用统一的说明块（怎么用 / 边界）");
    click('[data-act="close-drawer"]');
    return "page head × 13 · help drawer";
  });

  await check("v7 · 账号页：平台全部 = 状态全部 = 可见计数 · 激活筛选 token 可一键清除", () => {
    nav("accounts");
    click('[data-act="account-platform|all"]');
    click('[data-act="account-filter|all"]');
    if (S().accountQuery) { const q = $("#account-search"); q.value = ""; q.dispatchEvent(new w.Event("input", { bubbles: true })); }
    const total = w.eval("v7AllAccounts('all').length");
    const platAll = $('#view [data-act="account-platform|all"]');
    const statAll = $('#view [data-act="account-filter|all"]');
    expect(!!platAll && !!statAll, "缺少平台 / 状态「全部」分段按钮");
    expect(numOf(platAll.textContent) === total, "平台 Seg「全部」计数应 = " + total + "：" + platAll.textContent.trim());
    expect(numOf(statAll.textContent) === total, "状态 Seg「全部」计数应 = " + total + "：" + statAll.textContent.trim());
    const vis = txt('[data-role="account-visible-count"]');
    expect(vis.includes(total + " / " + total), "可见计数应显示 " + total + " / " + total + "：" + vis);
    const groupsAll = $$(".acct-group").length;
    expect(groupsAll === 7, "全部 Agent 默认应按 7 个 scope 分组，实际 " + groupsAll);
    click('[data-act="account-platform|trae"]');
    const tok = $('[data-role="active-filter"]');
    expect(!!tok && tok.textContent.includes("Trae"), "平台筛选后应出现「已筛选 · Trae」token");
    expect($$(".acct-group").length === 1, "筛 Trae 后只剩 Trae 分组");
    click('[data-act="v7-clear-platform|accounts"]');
    expect(!$('[data-role="active-filter"]'), "清除后筛选 token 应消失");
    expect(S().accountPlatform === "all" && $$(".acct-group").length === groupsAll, "清除后应回到全部平台并恢复全部分组");
    return "counts consistent (" + total + ") · active-filter clear";
  });

  await check("v7 · F1：切页后主内容区滚动复位到顶部", () => {
    nav("accounts");
    const mainEl = $(".main");
    expect(!!mainEl, "缺少 .main 滚动容器");
    mainEl.scrollTop = 500;
    expect(mainEl.scrollTop === 500, "测试前置：应能设置 .main.scrollTop");
    click('[data-act="nav|quota"]');
    expect($(".main").scrollTop === 0, "切到额度页后 scrollTop 应复位为 0，实际 " + $(".main").scrollTop);
    click('[data-act="nav|accounts"]');
    return "scrollTop reset on page change";
  });

  await check("v7 · F2：搜索框 input 即过滤，且过滤后焦点与输入值保留", () => {
    nav("accounts");
    const inp = $("#account-search");
    expect(!!inp, "缺少 #account-search");
    inp.focus();
    inp.value = "trae";
    inp.dispatchEvent(new w.Event("input", { bubbles: true }));
    expect(S().accountQuery === "trae", "input 事件应即时写入 state.accountQuery");
    const m = txt('[data-role="account-visible-count"]').match(/显示 (\d+) \/ (\d+)/);
    expect(m && Number(m[1]) > 0 && Number(m[1]) < Number(m[2]), "输入 trae 后应即时过滤出部分账号：" + txt('[data-role="account-visible-count"]'));
    expect(doc.activeElement && doc.activeElement.id === "account-search", "过滤后焦点应仍在搜索框");
    expect($("#account-search").value === "trae", "过滤后搜索框值应保留");
    const inp2 = $("#account-search");
    inp2.value = "";
    inp2.dispatchEvent(new w.Event("input", { bubbles: true }));
    expect(!S().accountQuery, "清空搜索后应恢复全部");
    return "input filter keeps focus";
  });

  await check("v7 · F3 / F4：抽屉焦点入内 · Esc 关闭并归还焦点 · 抽屉打开时 ⌘K 不叠开命令面板", () => {
    nav("accounts");
    const trig = $('[data-act="open-account|trae-work"]');
    expect(!!trig, "找不到账号详情触发按钮");
    trig.focus();
    trig.click();
    const dw = $(".drawer");
    expect(!!dw, "应打开账号详情抽屉");
    expect(dw.contains(doc.activeElement), "打开抽屉后焦点应移入抽屉内");
    expect(dw.getAttribute("aria-labelledby") === "v7-drawer-title" && !!$("#v7-drawer-title"), "抽屉应有 aria-labelledby=v7-drawer-title");
    expect(dw.getAttribute("tabindex") === "-1", "抽屉容器应可接收程序焦点（tabindex=-1）");
    doc.dispatchEvent(new w.KeyboardEvent("keydown", { key: "k", metaKey: true, bubbles: true, cancelable: true }));
    expect(S().paletteOpen === false && $("#palette").hidden === true, "抽屉打开时按 ⌘K 不应叠开命令面板");
    doc.dispatchEvent(new w.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    expect(!$(".drawer"), "Esc 应关闭抽屉");
    expect(doc.activeElement === $('[data-act="open-account|trae-work"]'), "关闭抽屉后焦点应归还到触发按钮");
    return "focus in drawer · esc closes · focus restored · cmd-k blocked";
  });

  await check("v7 · F5：抽屉内切换局部状态复用外壳（节点与滚动保留）", () => {
    nav("accounts");
    click('[data-act="open-account|trae-work"]');
    const shell = $(".drawer");
    expect(!!shell, "应打开账号详情抽屉");
    const bodyEl = shell.querySelector(".drawer-body");
    bodyEl.scrollTop = 120;
    click('[data-act="limit-window|all"]');
    expect($(".drawer") === shell, "局部更新后 .drawer 外壳应为同一节点（不重建）");
    expect(shell.querySelector(".drawer-body") === bodyEl, "局部更新后 .drawer-body 应为同一节点");
    expect(shell.querySelector(".drawer-body").scrollTop === 120, "局部更新应保留抽屉滚动位置");
    expect(!!$('[data-limit-entry="cl-6"]'), "切换窗口后内容应已更新（出现 cl-6）");
    click('[data-act="close-drawer"]');
    return "drawer shell reused · scroll kept";
  });

  await check("v7 · UX-1：统一网关 6 项子视图 · 模型目录平台 Seg · 无独立网关 / 旧端口", () => {
    nav("gateway");
    expect(!$('#view [data-act^="gw-type|"]') && !$('#view [data-act^="gw-platform|"]'), "网关页不应再有网关类型 / 平台子视图切换");
    const tabs = $$("#view .v7-gw-tabs .tab").map((e) => e.textContent.trim());
    expect(JSON.stringify(tabs) === JSON.stringify(["概览", "命名空间", "密钥", "模型目录", "账号池", "请求日志"]), "网关子导航应为 6 项：" + tabs.join(" / "));
    gwSub("u-models");
    const segs = $$('[data-role="gw-models-platform"] .seg button').map((e) => e.textContent.trim());
    expect(JSON.stringify(segs) === JSON.stringify(["WorkBuddy", "Trae", "Qoder"]), "模型目录平台 Seg 应为 WorkBuddy / Trae / Qoder：" + segs.join(","));
    expect(!!$('[data-role="probe-card"]') && !!$('[data-role="fallback-card"]') && txt("#view").includes("wb-cn/deepseek-reasoner"), "WorkBuddy 模型目录应有探测卡与降级链（wb-cn/deepseek-reasoner）");
    click('[data-act="gw-models-platform|trae"]');
    expect(!!$('[data-role="model-table"]') && !!$('[data-role="fallback-card"]') && txt("#view").includes("trae-global") && txt("#view").includes("kimi-k2"), "切 Trae 应显示 Trae 模型表与降级链");
    expect(!$('[data-role="probe-card"]'), "Trae 模型目录不应出现 WorkBuddy 的探测卡");
    click('[data-act="gw-models-platform|qoder"]');
    expect(!!$('[data-role="model-table"]') && !!$('[data-role="fallback-card"]'), "Qoder 应有模型表与降级链");
    gwSub("u-pool");
    expect(!!$('[data-pool="doubao-main"]') && !$('[data-pool="loomy-main"]'), "账号池应含豆包账号、不含 Loomy 外部账号");
    const allText = txt("#view") + " " + txt("#sidebar");
    expect(!allText.includes("独立网关"), "页面与侧栏不应再出现「独立网关」");
    for (const p of ["57890", "57894", "57895"]) expect(!allText.includes(p), "不应再出现旧独立网关端口 " + p);
    gwSub("u-ov");
    return "6 sub views · platform seg · single gateway";
  });

  await check("v7 · UX-4：危险动作统一确认模板 · 原占位 toast 改为真实确认抽屉", () => {
    expect(!$('[data-act="v4-toast|危险操作需要二次确认"]'), "不应再有只弹 toast 的占位确认按钮");
    nav("trust");
    click('[data-act="v4-platform|trust:workbuddy"]');
    click('[data-act="v4-tab|trust:p:workbuddy:diagnostics"]');
    expect(!$('[data-act="v7-ask-confirm|reset-client"]'), "WorkBuddy › 权限与诊断 不应再挂危险操作（v8 已归位到 通用能力 › 危险操作）");
    expect(txt("#view").includes("权限自检") && txt("#view").includes("体检报告"), "WorkBuddy › 权限与诊断 应保留权限自检与体检报告");
    click('[data-act="v4-platform-generic|trust"]');
    click('[data-act="v4-tab|trust:gen:danger"]');
    expect(!!$('[data-role="danger-zone"]'), "缺少 通用能力 › 危险操作 卡");
    const ask = $('[data-act="v7-ask-confirm|reset-client"]');
    expect(!!ask, "通用能力 › 危险操作 里应有重置客户端状态");
    ask.click();
    expect(txt(".drawer .drawer-title") === "重置客户端状态 · 确认", "应打开「重置客户端状态 · 确认」抽屉，实际：" + txt(".drawer .drawer-title"));
    expect(!!$(".drawer .v7-confirm-lead") && !!$(".drawer .v7-confirm-impact li"), "确认抽屉应为「一句后果 + 影响清单」模板");
    const yes = $('.drawer [data-act="v7-confirm-yes|reset-client"]');
    expect(!!yes && yes.classList.contains("danger") && yes.textContent.includes("确认重置"), "底栏应有 danger 确认按钮「确认重置」");
    click('[data-act="v7-confirm-yes|reset-client"]');
    expect(!$(".drawer") && S().v4Run.clientReset === true, "确认后应关闭抽屉并写入重置状态");
    // 账号删除确认抽屉同样使用统一模板（只验证模板，不实际删除）
    nav("accounts");
    click('[data-act="account-platform|all"]');
    click('[data-act="account-view|table"]');
    click('[data-act="account-delete|trae-work"]');
    expect(txt(".drawer .drawer-title") === "移入回收站 · 确认", "删除账号确认抽屉标题应为「移入回收站 · 确认」");
    expect(!!$(".drawer .v7-confirm-lead") && !!$(".drawer .v7-confirm-impact li"), "移入回收站确认抽屉应使用同一模板");
    click('[data-act="close-drawer"]');
    click('[data-act="account-view|cards"]');
    return "confirm template · reset-client real drawer · account delete same template";
  });

  await check("v7 · UX-5：通知渠道只在 自动化 › 通用能力 › 通知渠道 维护（WorkBuddy 分区不再重复）", () => {
    nav("automation");
    click('[data-act="v4-platform-generic|automation"]');
    const gen = $$('[data-role="nav-group-sections"] .tab').map((e) => e.textContent.trim());
    expect(gen.includes("通知渠道"), "自动化通用能力应保留通知渠道：" + gen.join(","));
    click('[data-act="v4-tab|automation:gen:notify"]');
    expect(!!$('[data-role="notify-channels"]') && $$('[data-role="notify-channels"] [data-notify]').length >= 1, "通知渠道卡应渲染渠道表");
    click('[data-act="v4-platform|automation:workbuddy"]');
    const secs = $$('[data-role="nav-group-sections"] .tab').map((e) => e.textContent.trim());
    expect(!secs.some((s) => s.includes("通知")), "WorkBuddy 自动化分区不应再有通知中心：" + secs.join(","));
    expect($$("[data-notify]").length === 0, "WorkBuddy 分区不应重复渲染通知渠道表");
    expect(!!$('[data-role="plugin-contrib"]'), "WorkBuddy 分区组头应保留 plugin-contrib 标识");
    return "notify channels single source";
  });

  await check("v7 · F7：批量条出现时 body 带 has-batch，toast 上移避让", () => {
    nav("accounts");
    click('[data-act="account-platform|all"]');
    click('[data-act="account-view|table"]');
    if (!S().accountMulti) click('[data-act="account-multi"]');
    setCheck('[data-table-account="trae-work"] [data-v6-check]', true);
    expect(!!$('[data-role="account-batch-bar"]'), "勾选后应出现批量条");
    expect(doc.body.classList.contains("has-batch"), "批量条出现时 body 应带 has-batch");
    const toasts = $(".toasts") || $("#toasts");
    const bottom = w.getComputedStyle(toasts).bottom;
    expect(parseFloat(bottom) >= 84, "has-batch 时 .toasts 应上移避让（bottom ≥ 84px），实际：" + bottom);
    click('[data-act="batch-clear"]');
    expect(!doc.body.classList.contains("has-batch"), "清空选择后 has-batch 应移除");
    if (S().accountMulti) click('[data-act="account-multi"]');
    click('[data-act="account-view|cards"]');
    return "batch bar + toast offset (" + bottom + ")";
  });

  await check("v7 · F6：只读模式拦截写操作，文案不泄漏内部动作名", () => {
    nav("accounts");
    click('[data-act="toggle-readonly"]');
    expect(S().readonly === true, "应进入只读模式");
    clearToasts();
    click('[data-act="open-add-account"]');
    const t = toastText();
    expect(t.includes("只读模式下无法执行此操作"), "只读拦截文案应为「只读模式下无法执行此操作」：" + t);
    expect(!t.includes("open-add-account") && !t.includes("pv-add"), "只读拦截文案不应泄漏内部动作名：" + t);
    expect(!$(".drawer"), "只读模式下写操作不应打开抽屉");
    click('[data-act="toggle-readonly"]');
    expect(S().readonly === false, "应退出只读模式");
    return "readonly toast clean";
  });

  /* ======================================================================
       v10 新增：Agent 插件统一模型（20 个）+ 打开 / 关闭联动验收
       ====================================================================== */
  const togglePid = (pid) => click(`[data-plugin-toggle="${pid}"]`);
  const V10_ALL_IDS = ["workbuddy", "trae", "qoder", "doubao", "loomy", "raccoon", "claude", "codex", "opencode", "dsh", "kimi", "zcode", "codebuddy", "gemini", "copilot", "pi", "grokbuild", "mcode", "agy", "omp"];
  const v10On = (id) => w.eval("v10AgentOn('" + id + "')");
  const onPids = () => V10_ALL_IDS.filter(v10On);
  const v10GoPlugins = () => { nav("plugins"); if (S().pluginPageTab !== "platform") click('[data-act="plugin-page-tab|platform"]'); };
  let v8AllBaseline = 0, v8TraeCnt = 0, v8WbCnCnt = 0;

  await check("v10 · P-1/2/3/4：20 个 Agent 插件默认全开 · 关闭 Trae → 账号筛选与计数 19→15 · 配置分区回退 · 模型目录 Seg 联动", () => {
    v10GoPlugins();
    expect(onPids().length === 20, "默认应 20 个 Agent 插件全开，实际 " + onPids().length);
    const cards = $$('#view [data-plugin-group]');
    expect(cards.length === 20, "扩展页应有 20 张 Agent 插件卡，实际 " + cards.length);
    for (const c of cards) {
      const sw = c.querySelector('[data-role="platform-switch"]');
      expect(!!sw && sw.getAttribute("role") === "switch", c.getAttribute("data-plugin-group") + " 卡应有 role=switch 的开关");
      expect(sw.getAttribute("aria-checked") === "true" && c.getAttribute("data-plugin-enabled") === "true", c.getAttribute("data-plugin-group") + " 默认应打开");
    }
    expect(txt('[data-role="agent-plugin-count"]') === "Agent 插件 20 / 20 已打开", "页头应显示 Agent 插件 20 / 20 已打开");
    v8AllBaseline = w.eval("v10AllAccounts('all').length");
    expect(v8AllBaseline === 26, "前置：账号总数应为 26（18 默认 + 1 新增 + 6 登录新增 + 1 导入），实际 " + v8AllBaseline);
    v8TraeCnt = S().accounts["trae-cn"].length;
    v8WbCnCnt = S().accounts["wb-cn"].length;
    // 先停在 Trae 的配置分区，再关闭 Trae
    nav("config");
    click('[data-act="v4-platform|config:trae"]');
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "trae", "应停在 Trae 配置分区");
    v10GoPlugins();
    clearToasts();
    togglePid("trae");
    expect(S().pluginEnabled.trae === false, "state.pluginEnabled.trae 应变为 false");
    expect(toastText().includes("已关闭 Trae") && toastText().includes("已隐藏") && toastText().includes("重新打开即恢复"), "关闭 toast 应说明已隐藏内容与可恢复：" + toastText());
    expect($('#view [data-plugin-group="trae"]').getAttribute("data-plugin-enabled") === "false" && $('#view [data-plugin-group="trae"] [data-role="platform-switch"]').getAttribute("aria-checked") === "false", "Trae 卡应变为关闭态");
    expect(txt('[data-role="agent-plugin-count"]') === "Agent 插件 19 / 20 已打开", "关闭 Trae 后页头应显示 19 / 20：" + txt('[data-role="agent-plugin-count"]'));
    // ② 账号页：筛选条无 Trae、计数 19 → 15、分组 7 → 6
    nav("accounts");
    click('[data-act="account-platform|all"]');
    const segActs = $$('[data-role="platform-filter"] [data-act]').map((e) => e.getAttribute("data-act"));
    expect(JSON.stringify(segActs) === JSON.stringify(["account-platform|all", "account-platform|workbuddy", "account-platform|qoder", "account-platform|doubao", "account-platform|loomy", "account-platform|raccoon"]), "账号页 Agent 筛选应只剩 all / workbuddy / qoder / doubao / loomy / raccoon：" + segActs.join(","));
    expect(w.eval("v10AllAccounts('all').length") === v8AllBaseline - v8TraeCnt, "关闭 Trae 后全部账号应为 " + (v8AllBaseline - v8TraeCnt) + "，实际 " + w.eval("v10AllAccounts('all').length"));
    expect(numOf($('[data-act="account-platform|all"]').textContent) === v8AllBaseline - v8TraeCnt, "Agent 筛选「全部」计数应为 " + (v8AllBaseline - v8TraeCnt) + "：" + $('[data-act="account-platform|all"]').textContent.trim());
    expect($$(".acct-group").length === 6, "应只剩 6 个账号分组（不含 trae-cn），实际 " + $$(".acct-group").length);
    expect($$(".acct-card").length === v8AllBaseline - v8TraeCnt, "卡片应显示 " + (v8AllBaseline - v8TraeCnt) + " 个账号，实际 " + $$(".acct-card").length);
    // ③ 配置回退：WorkBuddy 首分区 · destPlatforms 不含 Trae · 平台 Seg 无 Trae
    nav("config");
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "workbuddy" && $('[data-role="platform-section"]').getAttribute("data-section") === "account", "关闭 Trae 后配置分区应回退到 WorkBuddy 首分区（account），实际 " + $('[data-role="platform-section"]').getAttribute("data-plugin") + ":" + $('[data-role="platform-section"]').getAttribute("data-section"));
    expect(w.eval("JSON.stringify(destPlatforms('config'))") === JSON.stringify(["workbuddy", "qoder"]), "destPlatforms('config') 应为 workbuddy / qoder：" + w.eval("JSON.stringify(destPlatforms('config'))"));
    expect(!$('[data-role="nav-group-platforms"] [data-act="v4-platform|config:trae"]'), "配置页平台 Seg 不应再有 Trae");
    expect($('[data-role="plugin-contrib"]').textContent.includes("WorkBuddy Agent 插件"), "归属标签应回到 WorkBuddy Agent 插件");
    // ④ 模型目录：Seg 无 Trae
    nav("gateway");
    gwSub("u-models");
    const mseg = $$('[data-role="gw-models-platform"] .seg button').map((e) => e.getAttribute("data-act"));
    expect(JSON.stringify(mseg) === JSON.stringify(["gw-models-platform|workbuddy", "gw-models-platform|qoder"]), "模型目录平台 Seg 应只剩 WorkBuddy / Qoder：" + mseg.join(","));
    expect(!!$('[data-role="model-table"]') && !!$('[data-role="fallback-card"]'), "模型目录应正常渲染当前平台模型表与降级链");
    return "defaults 20/20 · trae off → accounts 19→15 · config fallback · models seg 2";
  });

  await check("v10 · P-5/6：Agent 筛选到 Qoder 时关闭 Qoder 回退「全部」· 重新打开 Trae / Qoder 恢复分区、计数与模型目录", () => {
    nav("quota");
    click('[data-act="v10-agent|qoder"]');
    expect(S().v9.agent === "qoder", "前置：额度页应筛选到 Qoder");
    v10GoPlugins();
    clearToasts();
    togglePid("qoder");
    expect(S().v9.agent === "all", "关闭 Qoder 后额度页 Agent 筛选应回退 all，实际 " + S().v9.agent);
    expect(toastText().includes("已关闭 Qoder"), "关闭 Qoder 应有 toast：" + toastText());
    nav("quota");
    expect(!$('[data-role="v10-agent-filter"] [data-agent-chip="qoder"]'), "额度页 Agent 筛选条不应再有 Qoder chip");
    expect($('[data-role="v10-agent-filter"] .v10-agchip-all').classList.contains("on"), "额度页应显示在「全部」");
    // 重开 Trae
    v10GoPlugins();
    clearToasts();
    togglePid("trae");
    expect(S().pluginEnabled.trae === true && toastText().includes("已打开 Trae") && toastText().includes("功能集："), "重开 Trae 应有「已打开」toast 并带功能集：" + toastText());
    // 重开 Qoder
    clearToasts();
    togglePid("qoder");
    expect(S().pluginEnabled.qoder === true && toastText().includes("已打开 Qoder"), "重开 Qoder 应有「已打开」toast：" + toastText());
    expect(onPids().length === 20, "20 个 Agent 插件应全部重新打开");
    // 账号计数恢复 19
    nav("accounts");
    click('[data-act="account-platform|all"]');
    expect(w.eval("v10AllAccounts('all').length") === v8AllBaseline, "重开后全部账号应恢复 " + v8AllBaseline + "，实际 " + w.eval("v10AllAccounts('all').length"));
    expect(numOf($('[data-act="account-platform|all"]').textContent) === v8AllBaseline, "Agent 筛选「全部」计数应恢复 " + v8AllBaseline);
    expect($$(".acct-group").length === 7 && $$(".acct-card").length === v8AllBaseline, "应恢复 7 个分组与 " + v8AllBaseline + " 个账号");
    // 配置分区恢复
    nav("config");
    click('[data-act="v4-platform|config:trae"]');
    expect($('[data-role="platform-section"]').getAttribute("data-plugin") === "trae" && $('[data-role="plugin-contrib"]').textContent.includes("Trae Agent 插件"), "重开后应可切回 Trae 配置分区");
    expect(w.eval("JSON.stringify(destPlatforms('config'))") === JSON.stringify(["workbuddy", "trae", "qoder"]), "destPlatforms('config') 应恢复 3 个平台");
    // 模型目录恢复
    nav("gateway");
    gwSub("u-models");
    const mseg = $$('[data-role="gw-models-platform"] .seg button').map((e) => e.getAttribute("data-act"));
    expect(JSON.stringify(mseg) === JSON.stringify(["gw-models-platform|workbuddy", "gw-models-platform|trae", "gw-models-platform|qoder"]), "模型目录平台 Seg 应恢复 3 项：" + mseg.join(","));
    click('[data-act="gw-models-platform|trae"]');
    expect(txt("#view").includes("trae-global") && txt("#view").includes("kimi-k2"), "切 Trae 模型目录应恢复显示 Trae 模型");
    return "filter fallback to all · reopen restores 19 / sections / model seg 3";
  });

  await check("v10 · P-7：20 个 Agent 插件全关 → 账号 / 会话 / 模型目录空态可跳扩展 · 通用能力 4 / 3 / 6 分区仍可用 · 数据保留", () => {
    v10GoPlugins();
    for (const pid of onPids()) togglePid(pid);
    expect(onPids().length === 0, "应可全部关闭，剩余开启：" + onPids().join(","));
    expect(txt('[data-role="agent-plugin-count"]') === "Agent 插件 0 / 20 已打开", "页头应显示 Agent 插件 0 / 20 已打开：" + txt('[data-role="agent-plugin-count"]'));
    expect(!!$('[data-role="agent-all-off"]') && txt('[data-role="agent-all-off"]').includes("所有 Agent 插件都已关闭"), "全关时应给出提示条");
    for (const c of $$('#view [data-plugin-group]')) {
      expect(c.getAttribute("data-plugin-enabled") === "false" && c.querySelector('[data-role="platform-switch"]').getAttribute("aria-checked") === "false", c.getAttribute("data-plugin-group") + " 应为关闭态");
    }
    expect(S().accounts["trae-cn"].length === v8TraeCnt && S().accounts["wb-cn"].length === v8WbCnCnt && S().extAccounts.length >= 4, "关闭不应删除账号数据（数据保留）");
    // 账号页空态
    nav("accounts");
    expect($$(".acct-card").length === 0, "全关后账号页不应有账号卡");
    expect(txt("#view .empty").includes("提供账号的 Agent 插件都已关闭") && !!$('#view .empty [data-act="nav|plugins"]'), "账号页应显示空态并可去扩展打开");
    click('#view .empty [data-act="nav|plugins"]');
    expect(txt("#view h1") === "扩展", "空态「去扩展打开」应跳到扩展页");
    // 会话页空态
    nav("sessions");
    expect(txt("#view .empty").includes("没有可显示会话的 Agent 插件") && !!$('#view .empty [data-act="nav|plugins"]'), "会话页应显示空态并可去扩展打开");
    // 模型目录空态
    nav("gateway");
    gwSub("u-models");
    expect(!!$('[data-role="models-empty"]') && txt('[data-role="models-empty"]').includes("没有可用的网关平台") && txt('[data-role="models-empty"]').includes("去扩展打开"), "模型目录应显示空态");
    expect($$('[data-role="gw-models-platform"] button').length === 0, "模型目录全关时不应有平台 Seg");
    expect(!$('[data-role="model-table"]') && !$('[data-role="fallback-card"]'), "模型目录全关时不应渲染模型表 / 降级链");
    // 网关概览：先确认页面能渲染，再看概览页 Agent 插件状态
    gwSub("u-ov");
    expect(txt("#view").includes("供给侧 · 供应商与 Agent 绑定"), "网关概览应正常渲染");
    nav("overview");
    expect(txt('[data-role="overview-platforms"]').includes("0 / 4 已打开"), "概览 Agent 插件应显示 0 / 4 已打开");
    expect(txt('[data-role="overview-plugin"]').includes("没有已打开的网关平台"), "概览平台能力应显示无已打开平台");
    // 通用能力仍可用：配置 4 / 自动化 3 / 隐私 6
    nav("config");
    expect($$('[data-role="nav-group-platforms"] .seg button').length === 1 && !!$('[data-role="nav-group-platforms"] [data-act="v4-platform-generic|config"]'), "全关后配置页平台 Seg 应只剩通用能力");
    click('[data-act="v4-platform-generic|config"]');
    const cTabs = $$('[data-role="nav-group-sections"] .tab').map((e) => e.textContent.trim());
    expect(JSON.stringify(cTabs) === JSON.stringify(["项目配置", "客户端接入", "内容库", "预设包"]), "全关后配置通用能力应仍为 4 项：" + cTabs.join(","));
    click('[data-act="v4-tab|config:gen:project"]');
    expect(txt("#view").includes(".buddy/profile.json") && txt("#view").includes("已生效"), "全关后项目配置仍应可读（Profile 已生效）");
    nav("automation");
    click('[data-act="v4-platform-generic|automation"]');
    const aTabs = $$('[data-role="nav-group-sections"] .tab').map((e) => e.textContent.trim());
    expect(JSON.stringify(aTabs) === JSON.stringify(["自动化规则", "通知渠道", "运行历史"]), "全关后自动化通用能力应仍为 3 项：" + aTabs.join(","));
    click('[data-act="v4-tab|automation:gen:runs"]');
    expect(!!$('[data-role="schedule-last-runs"]') && !$('[data-role="schedule-last-runs"] [data-act="v4-platform|automation:workbuddy"]'), "运行历史应含定时任务最近运行，且 WorkBuddy 关闭时不给跳转按钮");
    nav("trust");
    click('[data-act="v4-platform-generic|trust"]');
    const tTabs = $$('[data-role="nav-group-sections"] .tab').map((e) => e.textContent.trim());
    expect(tTabs.length === 6 && tTabs.includes("危险操作"), "全关后隐私通用能力应仍为 6 项：" + tTabs.join(","));
    click('[data-act="v4-tab|trust:gen:danger"]');
    expect(!!$('[data-role="danger-zone"]'), "全关后 危险操作 仍可用");
    nav("quota");
    expect(txt("#view h1") === "额度", "全关后额度页仍可渲染");
    expect($$('[data-role="v10-agent-filter"] [data-agent-chip]').length === 0 && txt('[data-role="v10-agent-filter"] .v10-agchip-all').includes("0"), "全关后额度页 Agent 筛选条只剩「全部 0」");
    // 重新打开全部 20 个
    v10GoPlugins();
    clearToasts();
    for (const pid of V10_ALL_IDS) togglePid(pid);
    expect(onPids().length === 20, "应可重新打开全部 20 个 Agent 插件");
    expect(toastText().includes("已打开"), "重开应有「已打开」toast");
    nav("accounts");
    expect(w.eval("v10AllAccounts('all').length") === v8AllBaseline && $$(".acct-card").length === v8AllBaseline, "重开全部后账号应恢复 " + v8AllBaseline);
    return "all-off → empty states + generic 4/3/6 still work · data kept · reopen 20/20";
  });

  await check("v10 · P-8：开关 toast 文案（账号型 / 接入型）· 只读模式下开关被拦截且不改状态", () => {
    v10GoPlugins();
    clearToasts();
    togglePid("doubao");
    expect(!S().pluginEnabled.doubao, "豆包应已关闭");
    const dbCnt = S().accounts.doubao.length;
    expect(toastText().includes("已关闭 豆包") && toastText().includes(dbCnt + " 个账号已隐藏") && toastText().includes("重新打开即恢复"), "关闭豆包 toast 文案：" + toastText());
    clearToasts();
    togglePid("doubao");
    expect(toastText().includes("已打开 豆包") && toastText().includes("功能集：2API · 签到 · 额度"), "打开豆包 toast 文案：" + toastText());
    clearToasts();
    togglePid("claude");
    expect(!S().pluginEnabled.claude, "Claude Code 应已关闭");
    expect(toastText().includes("已关闭 Claude Code") && toastText().includes("接入与用量入口已隐藏"), "关闭 Claude Code toast 文案：" + toastText());
    clearToasts();
    togglePid("claude");
    expect(toastText().includes("已打开 Claude Code") && toastText().includes("功能集：接入 · 用量"), "打开 Claude Code toast 文案：" + toastText());
    // 只读拦截
    click('[data-act="toggle-readonly"]');
    expect(S().readonly === true, "应进入只读模式");
    clearToasts();
    togglePid("workbuddy");
    expect(S().pluginEnabled.workbuddy === true, "只读模式下不得关闭 Agent 插件");
    expect(toastText().includes("只读模式下无法执行此操作"), "只读拦截文案应为「只读模式下无法执行此操作」：" + toastText());
    click('[data-act="toggle-readonly"]');
    expect(S().readonly === false, "应退出只读模式");
    expect(onPids().length === 20, "20 个 Agent 插件应保持打开");
    return "toast copy (account / client) · readonly gate";
  });

/* ======================================================================
       v9 新增：用量统计（移植 cc-switch Agent 用量）验收
       ====================================================================== */
  const v9Open = () => { if (S().quotaTab !== "overview") click('[data-act="quota-tab|overview"]'); };
  const v9ResetRange = (id) => { if (S().v9.range !== id) { click('[data-act="v9-range-toggle"]'); click('[data-act="v9-range|' + id + '"]'); } };
  const v9ClearFilters = () => {
    const btn = $('[data-role="v9-active-chips"] [data-act="v9-reset-filters"]') || $('[data-role="v9-empty"] [data-act="v9-reset-filters"]');
    if (btn) btn.click();
  };
  const v9CloseDrawer = () => { const b = $('.drawer [data-act="close-drawer"]'); if (b) b.click(); };
  const v9Compact = (sel) => txt(sel).replace(/\s+/g, " ").trim();

  await check("v12 · A0：设计说明条目 25 / 24 / 23 / 22 / 21 + 额度页「?」本页说明 覆盖 Agent 筛选条与用量统计口径", () => {
    click('[data-act="open-design-notes"]');
    const d = txt(".drawer");
    expect(d.includes("25 · v12 四 tab 真实口径 + Agent 会话") && d.includes("5 档") && d.includes("Agent 会话") && d.includes("7 个"), "设计说明应含 v12 条目 25");
    expect(d.includes("24 · v11 官方 Logo") && d.includes("全部换官方 logo") && d.includes("筛选条不再有文字"), "设计说明应含 v11 条目 24");
    expect(d.includes("23 · v10 Agent 插件统一模型 + 合并 Agent 筛选") && d.includes("没有外部平台"), "设计说明应含 v10 条目 23");
    expect(d.includes("v9 用量（22）") && d.includes("22 · v9 用量统计") && d.includes("cc-switch"), "设计说明应保留 v9 条目 22");
    expect(d.includes("v8 融合（21）") && d.includes("21 · v8 融合重构 + 平台即插件"), "设计说明应保留 v8 条目 21");
    v9CloseDrawer();
    nav("quota");
    expect(!!$('[data-act="open-page-help"]'), "额度页应有 本页说明 入口");
    click('[data-act="open-page-help"]');
    const h = txt(".drawer");
    expect(h.includes("Agent") && h.includes("筛选条") && h.includes("用量总览") && h.includes("热力图") && h.includes("模型定价") && h.includes("独立账本"), "本页说明应覆盖 Agent 筛选条 / 用量总览 / 热力图 / 模型定价 / 独立账本：" + h.slice(0, 80));
    v9CloseDrawer();
    return "design notes 25 / 24 / 23 / 22 + page help";
  });

  await check("v12 · A1：用量总览默认态（今日 · 全部 Agent）· 筛选条 21 控件 · 5 张只读 KPI 卡 · 趋势卡 4 指标 · 固定 9 列 / 每页 20 · 第 1 / 3 页", () => {
    nav("quota");
    v9Open();
    click('[data-act="v10-agent|all"]');
    expect(S().quotaTab === "overview", "应切到 用量总览 tab");
    const root = $('[data-role="v9-usage"]');
    expect(!!root, "缺少用量总览根节点 [data-role=v9-usage]");
    expect(root.getAttribute("data-range") === "today" && root.getAttribute("data-agent") === "all" && root.getAttribute("data-metric") === "cost" && root.getAttribute("data-dtab") === "logs", "默认应为 today / all / cost / logs");
    expect(!$('[data-role="quota-kpi-strip"]'), "用量总览 tab 不应显示页级 KPI strip（由指标条替代）");
    expect($$(".tabs .tab").length === 4, "额度页主 tab 应仍为 4 个（用量总览不占用 .tabs .tab）");
    const barEl = $('[data-role="v10-agent-filter"]');
    expect(!!barEl && !$('[data-role="platform-filter"]'), "额度页应只有一条统一的 Agent 筛选条，不再有平台 Seg");
    const allChip = $('[data-role="v10-agent-filter"] .v10-agchip-all');
    expect(!!allChip && allChip.classList.contains("on") && allChip.getAttribute("aria-pressed") === "true", "Agent 筛选条应有选中的「全部」");
    const acctTotal = w.eval("v10AccountCounts().all");
    expect(acctTotal === w.eval("v10AllAccounts('all').length") && acctTotal >= 18, "账号总数应与 v10AllAccounts(all) 一致且不少于 18：" + acctTotal);
    expect(numOf(allChip.textContent) === acctTotal, "全部 chip 应带账号总数 " + acctTotal + "：" + allChip.textContent.trim());
    const logoChips = $$('[data-role="v10-agent-filter"] .v10-agchip-logo');
    expect(logoChips.length === 20, "logo chip 应为 20 个（6 账号型 + 14 接入 / 用量型），实际 " + logoChips.length);
    expect(!$('[data-role="v10-agent-filter"] .v10-agchip-name') && !$('[data-role="v10-agent-filter"] .v10-agchip-ico'), "筛选条不应再有文字命名 chip / glyph chip");
    for (const id of ["workbuddy", "trae", "qoder", "doubao", "loomy", "raccoon", "claude", "codex", "opencode", "dsh", "kimi", "zcode", "codebuddy", "gemini", "copilot", "pi", "grokbuild", "mcode", "agy", "omp"]) {
      const c = $(`[data-agent-chip="${id}"]`);
      expect(!!c && c.classList.contains("v10-agchip-logo"), "logo chip 缺少：" + id);
      expect(c.textContent.trim() === "", id + " chip 不应带文字：" + c.textContent.trim());
      const img = c.querySelector(".v11-logo-chip img");
      expect(!!img && /^data:image\/(svg\+xml|png);base64,/.test(img.getAttribute("src")), id + " chip 应显示官方 logo（内联 data URI）");
      expect(c.querySelectorAll(".v10-agchip-n").length === 0, id + " chip 不应再带账号数徽标");
      expect(c.getAttribute("aria-label") === w.eval("V10_AGENTS['" + id + "'].name"), id + " chip 的 aria-label 应为 Agent 名");
    }
    expect($('[data-agent-chip="claude"]').getAttribute("title") === "Claude Code · 接入 · 用量", "Claude chip 的 title 应为 名称 · 功能集：" + $('[data-agent-chip="claude"]').getAttribute("title"));
    expect($('[data-agent-chip="workbuddy"]').getAttribute("title").startsWith("WorkBuddy · ") && $('[data-agent-chip="workbuddy"]').getAttribute("title").includes("7 个账号"), "WorkBuddy chip 的 title 应含名称 / 功能集 / 7 个账号：" + $('[data-agent-chip="workbuddy"]').getAttribute("title"));
    expect($$('[data-role="v10-agent-filter"] .v11-agbar-sep').length === 2 && $$('[data-role="v10-agent-filter"] .v11-agbar-grp').length === 2, "筛选条应为 全部 + 分隔 + 6 logo + 分隔 + 14 logo 两组");
    expect($$('[data-role="v9-logs-table"] tbody tr.v9-log-row .v11-logo-sm img').length === 20, "请求日志 20 行的应用图标应换成 17px 官方 logo");
    const kpis = $$('[data-role="v9-hero"] .v9-metric');
    expect(kpis.length === 5 && $$('[data-role="v9-hero"] .v12-kpi').length === 5, "用量 KPI 应为 5 张只读卡，实际 " + kpis.length);
    expect(kpis.map((m) => m.getAttribute("data-kpi")).join(",") === "requests,cost,tokens,hitRate,successRate", "KPI 顺序应为 请求数 / 总成本 / 真实 Tokens / 缓存命中率 / 成功率");
    expect(!$('[data-role="v9-hero"] button') && !kpis[0].hasAttribute("aria-pressed") && !kpis[0].hasAttribute("data-act"), "KPI 卡应为只读展示（不可点选）");
    expect(!$('[data-role="v9-hero"] .v9-q'), "v12 去掉指标「?」口径提示（真实 v4 无此控件）");
    const kpi = (id) => txt('[data-role="v12-kpi-' + id + '"]');
    expect(kpi("requests").includes("43") && kpi("requests").includes("成功率 97.7%"), "请求数应为 43 · 成功率 97.7%：" + kpi("requests"));
    expect(kpi("cost").includes("$3.82") && kpi("cost").includes("真实 Tokens 11.41M"), "总成本应为 $3.82：" + kpi("cost"));
    expect(kpi("tokens").includes("11.41M") && kpi("tokens").includes("新增输入") && kpi("tokens").includes("缓存写") && kpi("tokens").includes("缓存读") && kpi("tokens").includes("输出"), "真实 Tokens 应为 11.41M 且带 4 分项：" + kpi("tokens"));
    expect(kpi("hitRate").includes("60%") && kpi("hitRate").includes("可缓存输入"), "缓存命中率应为 60%：" + kpi("hitRate"));
    expect(kpi("successRate").includes("97.7%") && kpi("successRate").includes("43 条请求"), "成功率应为 97.7%：" + kpi("successRate"));
    const trend = $('[data-role="v9-trend"]');
    expect(!!trend && trend.textContent.includes("今日") && trend.textContent.includes("按小时") && trend.textContent.includes("使用趋势"), "默认应显示今日按小时趋势图：" + txt('[data-role="v9-trend"]').slice(0, 60));
    const tm = $$('[data-role="v9-trend-metrics"] [data-trend-metric]');
    expect(tm.map((b) => b.getAttribute("data-trend-metric")).join(",") === "cost,requests,tokens,hitRate", "趋势卡头部应有 4 个指标切换按钮（成本 / 请求数 / Tokens / 缓存命中率）：" + tm.map((b) => b.textContent.trim()).join(","));
    expect(tm[0].classList.contains("primary") && tm[0].getAttribute("aria-pressed") === "true" && tm[1].getAttribute("aria-pressed") === "false", "默认选中 成本");
    expect(txt('[data-role="v9-trend-sum"]').includes("合计 $3.82"), "趋势摘要应为 合计 $3.82：" + txt('[data-role="v9-trend-sum"]'));
    const bars = $$('[data-role="v9-trend"] svg rect.v9-bar');
    expect(bars.length >= 10 && bars.length <= 15, "当天最多 15 个小时桶，实际柱子 " + bars.length);
    const rectTitles = $$('[data-role="v9-trend"] svg rect.v9-bar title').map((t) => t.textContent);
    expect(rectTitles.length === bars.length && rectTitles.some((t) => t.includes("成本：$")), "柱子应有 title 悬停提示（时间 · 指标值）");
    const dtabs = $$('[data-role="v9-dtabs"] .v9-dtab');
    expect(dtabs.length === 3, "明细应有 3 个页签，实际 " + dtabs.length);
    expect(dtabs[0].classList.contains("on") && dtabs[0].getAttribute("aria-selected") === "true", "默认应选中 请求日志");
    expect(dtabs[0].textContent.includes("请求日志") && dtabs[0].textContent.includes("43"), "请求日志页签应带计数 43：" + dtabs[0].textContent.trim());
    expect(dtabs[1].textContent.includes("供应商统计") && dtabs[2].textContent.includes("模型统计"), "缺 供应商统计 / 模型统计 页签");
    const rows = $$('[data-role="v9-logs-table"] tbody tr.v9-log-row');
    expect(rows.length === 20, "请求日志每页默认 20 行，实际 " + rows.length);
    expect(txt('[data-role="v9-pagination"]').includes("共 43 条记录") && txt('[data-role="v9-page-info"]') === "第 1 / 3 页", "分页应为 共 43 条记录 · 第 1 / 3 页：" + txt('[data-role="v9-pagination"]'));
    const ths = $$('[data-role="v9-logs-table"] thead th').map((t) => t.textContent.trim());
    expect(ths.join(",") === "时间,应用,模型,输入,输出,缓存读,缓存写,成本,状态", "默认列应为 固定 9 列 时间 / 应用 / 模型 / 输入 / 输出 / 缓存读 / 缓存写 / 成本 / 状态：" + ths.join(","));
    const psOpts = $$('[data-v9-select="pageSize"] option').map((o) => o.value);
    expect(psOpts.join(",") === "20,50,100" && $('[data-v9-select="pageSize"]').value === "20", "每页条数应为 20 / 50 / 100 且默认 20：" + psOpts.join(","));
    const stOpts = $$('[data-v9-select="status"] option').map((o) => o.textContent.trim());
    expect(stOpts.join(",") === "全部状态,成功（<400）,失败（≥400）", "状态筛选应为 全部状态 / 成功（<400）/ 失败（≥400）：" + stOpts.join(","));
    expect(txt('[data-role="v9-sync-label"]') === "同步会话日志", "同步按钮文案应为 同步会话日志：" + txt('[data-role="v9-sync-label"]'));
    expect(txt('[data-role="v9-sync-line"]') === "最近同步：2026-12-18 14:30", "最近同步行应为 最近同步：2026-12-18 14:30：" + txt('[data-role="v9-sync-line"]'));
    expect(!$('[data-role="v9-settings-btn"]') && !!$('[data-role="v9-sync"]') && !!$('[data-role="v9-pricing-btn"]'), "工具栏应去掉设置齿轮，改为 模型定价 + 同步会话日志");
    return "today $3.82 · 43 reqs · 5 KPI + 4 trend metrics · 21 controls (全部 + 20 logos) · 20 rows / 第 1 / 3 页 · 9 cols";
  });

  await check("v12 · A2：时间范围下拉（5 档，无 24h）· 近 7 天 7 桶 / $19.20 · 近 30 天 30 桶 · 全部 → 按天趋势（369 桶）不再用热力图", () => {
    v9Open();
    click('[data-act="v9-range-toggle"]');
    const menu = $('[data-role="v9-range-menu"]');
    expect(!!menu, "点范围按钮应打开范围菜单");
    const items = $$('[data-role="v9-range-menu"] [data-act^="v9-range|"]').map((e) => e.getAttribute("data-act"));
    expect(JSON.stringify(items) === JSON.stringify(["v9-range|today", "v9-range|7d", "v9-range|14d", "v9-range|30d", "v9-range|all"]), "范围菜单应为 5 档（今日 / 近 7 / 14 / 30 天 / 全部，无 24h）：" + items.join(","));
    expect(txt('[data-role="v9-range-btn"]').includes("今日"), "默认范围应为 今日：" + txt('[data-role="v9-range-btn"]'));
    expect(!$('[data-act="v9-range|24h"]'), "不应再有 近 24 小时 选项");
    click('[data-act="v9-range|7d"]');
    expect(!$('[data-role="v9-range-menu"]'), "选完范围后菜单应关闭");
    expect(S().v9.range === "7d" && txt('[data-role="v9-range-btn"]').includes("近 7 天"), "应切到 近 7 天");
    expect($('[data-role="v9-trend"]').textContent.includes("按天") && $('[data-role="v9-trend"]').textContent.includes("近 7 天"), "近 7 天应显示按天趋势图");
    expect($$('[data-role="v9-trend"] .v9-chart svg rect.v9-bar').length === 7, "近 7 天应有 7 根柱子，实际 " + $$('[data-role="v9-trend"] .v9-chart svg rect.v9-bar').length);
    expect(txt('[data-role="v12-kpi-cost"]').includes("$19.20"), "近 7 天总成本应为 $19.20：" + v9Compact('[data-role="v12-kpi-cost"]').slice(0, 100));
    expect(txt('[data-role="v9-pagination"]').includes("共 230 条记录"), "近 7 天请求日志应为 230 条：" + txt('[data-role="v9-pagination"]'));
    click('[data-act="v9-range-toggle"]');
    click('[data-act="v9-range|30d"]');
    expect($$('[data-role="v9-trend"] .v9-chart svg rect.v9-bar').length === 30, "近 30 天应有 30 根柱子");
    click('[data-act="v9-range-toggle"]');
    click('[data-act="v9-range|all"]');
    expect(!$('[data-role="v9-heatmap"]') && !$('[data-role="v9-heat-grid"]'), "全部范围不应再渲染 53 周热力图");
    expect(!!$('[data-role="v9-trend"]') && $('[data-role="v9-trend"]').textContent.includes("按天"), "全部范围应改为按天趋势图");
    const allBars = $$('[data-role="v9-trend"] .v9-chart svg rect.v9-bar');
    expect(allBars.length >= 300 && allBars.length <= 369, "全部范围趋势应按天最多 369 桶（有数据的桶渲染柱子），实际 " + allBars.length);
    expect(txt('[data-role="v12-kpi-cost"]').includes("$776.79"), "全部范围总成本应为 $776.79：" + v9Compact('[data-role="v12-kpi-cost"]').slice(0, 90));
    expect(txt('[data-role="v9-pagination"]').includes("10,137"), "全部范围请求日志应为 10,137 条：" + txt('[data-role="v9-pagination"]'));
    return "5 ranges (no 24h) · 7d 7 bars $19.20/230 · 30d 30 · all → 按天趋势 " + allBars.length + " 桶（无热力图）";
  });

  await check("v12 · A3：Agent 筛选联动：选 Claude Code 只留该 Agent + 可移除 chip · 无记录 Agent 给「当前范围暂无用量数据」空态 + 同步会话日志 · 移除筛选恢复", () => {
    v9Open();
    v9ResetRange("7d");
    click('[data-act="v10-agent|claude"]');
    expect(S().v9.agent === "claude", "应选中 claude");
    expect($('[data-agent-chip="claude"]').classList.contains("on") && $('[data-agent-chip="claude"]').getAttribute("aria-pressed") === "true", "claude chip 应为选中态");
    expect(!$('[data-agent-chip="workbuddy"]').classList.contains("on"), "其它 chip 不应选中");
    const rows = w.eval("v9Query()");
    expect(rows.length === 39 && rows.every((r) => r.agent === "claude"), "近 7 天 claude 应为 39 条且只含 claude，实际 " + rows.length);
    const chips = $('[data-role="v9-active-chips"]');
    expect(!!chips && chips.textContent.includes("Agent：Claude Code"), "应显示可移除的筛选 chip：Agent：Claude Code");
    expect(txt('[data-role="v9-pagination"]').includes("共 39 条记录"), "分页条数应跟随 claude 的记录数 39：" + txt('[data-role="v9-pagination"]'));
    expect(txt('[data-role="v12-kpi-requests"]').includes("39"), "KPI 卡应跟随筛选：39 次请求：" + txt('[data-role="v12-kpi-requests"]'));
    click('[data-role="v9-active-chips"] [data-act="v10-agent|all"]');
    expect(S().v9.agent === "all" && !$('[data-role="v9-active-chips"]'), "移除 chip 后应回到全部 Agent 并隐藏 chip 行");
    // 今天没有用量的 Agent → 空态
    v9ResetRange("today");
    click('[data-act="v10-agent|pi"]');
    expect(!!$('[data-role="v9-empty"]') && txt('[data-role="v9-empty"]').includes("当前范围暂无用量数据") && !!$('[data-role="v9-empty"] [data-act="v9-sync"]'), "无记录筛选应显示「当前范围暂无用量数据」空态 + 同步会话日志按钮：" + v9Compact('[data-role="v9-empty"]').slice(0, 80));
    expect(txt('[data-role="v9-empty"] [data-act="v9-sync"]') === "同步会话日志", "空态按钮应为 同步会话日志");
    expect(txt('[data-role="v9-chart-empty"]').includes("暂无用量数据") && !!$('[data-role="v9-trend"]'), "指标全为 0 时应显示趋势空态文案而不是空白坐标轴");
    expect(txt('[data-role="v12-kpi-cost"]').includes("$0.00"), "无记录时 KPI 总成本应为 $0.00：" + txt('[data-role="v12-kpi-cost"]'));
    const zr = txt('[data-role="v12-kpi-requests"]');
    expect(zr.includes("0") && zr.includes("成功率 0.0%"), "无记录时请求数应为 0、成功率 0.0%：" + zr);
    expect(!$('[data-role="v9-logs-table"]'), "空态时不应渲染空的请求日志表");
    // 空态按钮是「同步会话日志」（真实 v4 口径，不再有 重置筛选）；移除 Agent 筛选后恢复
    click('[data-role="v9-active-chips"] [data-act="v10-agent|all"]');
    expect(S().v9.agent === "all" && !$('[data-role="v9-empty"]') && $$('[data-role="v9-logs-table"] tbody tr.v9-log-row').length === 20, "移除 Agent 筛选后应恢复 20 行日志");
    return "agent=claude 39 rows + chip · pi today → 当前范围暂无用量数据 + 同步会话日志 · reset 20 rows";
  });

  await check("v12 · A4：趋势指标切换（4 个按钮在趋势卡头部）· 去掉更多指标 · KPI 卡保持只读", () => {
    v9Open();
    v9ResetRange("today");
    v9ClearFilters();
    expect(!$('[data-act="v9-more-metrics"]') && !$('[data-role="v9-submetrics"]'), "v12 去掉「更多指标」展开");
    expect(!$('[data-role="v9-hero"] .v9-q') && !$('[data-role="v9-hero"] [data-act^="v9-metric|"]'), "KPI 卡不再承担指标切换（切换在趋势卡头部）");
    click('[data-act="v9-metric|requests"]');
    expect(S().v9.metric === "requests" && $('[data-trend-metric="requests"]').classList.contains("primary") && $('[data-trend-metric="requests"]').getAttribute("aria-pressed") === "true" && $('[data-trend-metric="cost"]').getAttribute("aria-pressed") === "false", "点 请求数 应切换趋势指标选中态");
    expect($('[data-role="v9-trend"]').textContent.includes("请求数") && txt('[data-role="v9-trend-sum"]').includes("43"), "趋势图标题应跟随指标变为 请求数：" + txt('[data-role="v9-trend-sum"]'));
    expect($$('[data-role="v9-trend"] svg rect.v9-bar title').some((t) => t.textContent.includes("次请求")), "趋势图悬停提示应切到请求数单位");
    click('[data-act="v9-metric|tokens"]');
    expect($('[data-role="v9-trend"]').textContent.includes("Tokens") && $('[data-trend-metric="tokens"]').classList.contains("primary"), "趋势图应跟随为 Tokens");
    click('[data-act="v9-metric|hitRate"]');
    expect($('[data-role="v9-trend"]').textContent.includes("缓存命中率"), "趋势图应跟随为 缓存命中率");
    expect($$('[data-role="v9-trend"] svg text').some((t) => t.textContent.includes("%")), "命中率 Y 轴应以 % 标注");
    expect($$('[data-role="v9-trend"] svg rect.v9-bar title').some((t) => t.textContent.includes("%")), "命中率悬停提示应为百分比");
    click('[data-act="v9-metric|cost"]');
    expect($('[data-role="v9-trend"]').textContent.includes("成本") && $('[data-role="v9-trend"]').textContent.includes("合计 $3.82"), "切回成本，趋势摘要应为 合计 $3.82");
    expect($$('[data-role="v9-hero"] .v9-metric').length === 5 && !$('[data-role="v9-hero"] [data-act^="v9-metric|"]'), "切指标不应影响 5 张 KPI 卡（全量展示）");
    return "4 trend metrics drive chart · no more-metrics · 5 KPI read-only";
  });

  await check("v9 · A5：供应商 → 模型级联筛选（菜单 · 右列只列其模型 · 双 chip · Esc 关闭 · 重置）", () => {
    v9Open();
    v9ResetRange("7d");
    click('[data-act="v9-pm-toggle"]');
    expect(!!$('[data-role="v9-pm-menu"]') && $('[data-role="v9-pm-btn"]').getAttribute("aria-expanded") === "true", "点 供应商 / 模型 应打开菜单");
    const provBtns = $$('[data-role="v9-pm-providers"] [data-act^="v9-prov|"]').map((e) => e.getAttribute("data-act"));
    expect(provBtns.length === 9 && provBtns[0] === "v9-prov|all" && provBtns.includes("v9-prov|wb-cn") && provBtns.includes("v9-prov|deepseek"), "供应商列应为 全部 + 8 个供应商：" + provBtns.join(","));
    click('[data-act="v9-prov|wb-cn"]');
    expect(S().v9.provider === "wb-cn" && S().v9.pmOpen === true && !!$('[data-role="v9-pm-menu"]'), "选供应商后应级联保持菜单打开");
    const modelBtns = $$('[data-role="v9-pm-models"] [data-act^="v9-model|"]');
    const modelActs = modelBtns.map((e) => e.getAttribute("data-act"));
    expect(modelActs.length === 4 && modelActs[0] === "v9-model|all" && modelActs.slice(1).every((a) => a.startsWith("v9-model|wb-cn/")), "右列应只列 wb-cn 的 3 个模型 + 全部模型：" + modelActs.join(","));
    modelBtns[1].click();
    expect(S().v9.model === "wb-cn/deepseek-chat" && S().v9.pmOpen === false && !$('[data-role="v9-pm-menu"]'), "点模型后应选中并关闭菜单，实际 " + S().v9.model);
    const chipsTxt = txt('[data-role="v9-active-chips"]');
    expect(chipsTxt.includes("供应商：WorkBuddy 国内版") && chipsTxt.includes("模型：wb-cn/deepseek-chat"), "应显示 供应商 / 模型 两个可移除 chip：" + chipsTxt);
    expect(w.eval("v9Query().length") === 56, "近 7 天 wb-cn/deepseek-chat 应为 56 条，实际 " + w.eval("v9Query().length"));
    expect(txt('[data-role="v12-kpi-requests"]').includes("56"), "KPI 卡应跟随筛选：56 次请求：" + txt('[data-role="v12-kpi-requests"]'));
    expect(txt('[data-role="v9-pm-label"]') === "WorkBuddy 国内版 · wb-cn/deepseek-chat", "筛选按钮文案应显示 供应商 · 模型：" + txt('[data-role="v9-pm-label"]'));
    click('[data-role="v9-active-chips"] [data-act="v9-model|all"]');
    expect(S().v9.model === "all" && S().v9.provider === "wb-cn" && w.eval("v9Query().length") === 73, "移除模型 chip 后应保留供应商筛选（wb-cn 近 7 天 73 条）");
    click('[data-act="v9-pm-toggle"]');
    expect(S().v9.pmOpen === true, "再次打开菜单");
    doc.dispatchEvent(new w.KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(S().v9.pmOpen === false && !$('[data-role="v9-pm-menu"]') && !!$('[data-role="v9-usage"]'), "Esc 应只关闭 供应商 / 模型 菜单且页面保持");
    click('[data-role="v9-active-chips"] [data-act="v9-reset-filters"]');
    expect(S().v9.provider === "all" && S().v9.model === "all" && !$('[data-role="v9-active-chips"]') && w.eval("v9Query().length") === 230, "重置筛选后应回到近 7 天全部 230 条");
    return "cascade wb-cn → 56 rows · chip removal · Esc · reset 230";
  });

  await check("v12 · A6：请求日志：分页（第 X / Y 页）· 每页 20/50/100 · 状态筛选（成功 42 / 失败 1）· 失败请求明细（请求明细 4 段 + 错误信息 + 延迟 —）", () => {
    v9Open();
    v9ResetRange("today");
    v9ClearFilters();
    expect($$('[data-role="v9-logs-table"] tbody tr.v9-log-row').length === 20, "前置：今天默认 20 行");
    click('[data-role="v9-pagination"] [data-act="v9-log-page|1"]');
    expect(txt('[data-role="v9-page-info"]') === "第 2 / 3 页", "下一页应到 第 2 / 3 页：" + txt('[data-role="v9-page-info"]'));
    const p2First = $('[data-role="v9-logs-table"] tbody tr.v9-log-row').getAttribute("data-req");
    const p1First = "req_10123";
    expect(p2First !== p1First, "第 2 页首行应与第 1 页不同");
    click('[data-role="v9-pagination"] [data-act="v9-log-page|-1"]');
    expect(txt('[data-role="v9-page-info"]') === "第 1 / 3 页", "上一页回到 第 1 / 3 页");
    expect($('[data-role="v9-pagination"] [data-act="v9-log-page|-1"]').disabled === true, "第 1 页时上一页应禁用");
    expect($('[data-role="v9-pagination"] [data-act="v9-log-page|1"]').disabled === false, "第 1 页时下一页应可用");
    setSelect('[data-v9-select="pageSize"]', "50");
    expect(S().v9.logPageSize === 50 && $$('[data-role="v9-logs-table"] tbody tr.v9-log-row').length === 43, "每页 50 应一页显示 43 行：" + $$('[data-role="v9-logs-table"] tbody tr.v9-log-row').length);
    expect(txt('[data-role="v9-page-info"]') === "第 1 / 1 页", "每页 50 → 第 1 / 1 页：" + txt('[data-role="v9-page-info"]'));
    setSelect('[data-v9-select="pageSize"]', "100");
    expect(S().v9.logPageSize === 100 && $$('[data-role="v9-logs-table"] tbody tr.v9-log-row').length === 43, "每页 100 应显示 43 行");
    setSelect('[data-v9-select="status"]', "err");
    const errRows = $$('[data-role="v9-logs-table"] tbody tr.v9-log-row');
    expect(errRows.length === 1, "今天失败请求应为 1 条，实际 " + errRows.length);
    expect(txt('[data-role="v9-logs-table"]').includes("499") && !!$('[data-role="v9-logs-table"] .v9-code.bad'), "失败请求应带 499 状态码（bad 徽标）");
    errRows[0].click();
    expect(!!$(".drawer") && txt(".drawer").includes("请求明细"), "点行应打开 请求明细 抽屉");
    expect(!!$('[data-role="v9-req-error"]') && txt('[data-role="v9-req-error"]').includes("客户端提前断开"), "失败请求明细应显示错误信息：" + txt(".drawer").slice(0, 120));
    const dTxt = txt(".drawer");
    expect(dTxt.includes("基本信息") && dTxt.includes("Token 拆分") && dTxt.includes("成本拆分（USD）") && dTxt.includes("错误信息") && dTxt.includes("输入 Tokens") && dTxt.includes("新增输入 Tokens") && dTxt.includes("真实 Tokens 合计") && dTxt.includes("输出成本"), "请求明细应分 4 段：基本信息 / Token 拆分 / 成本拆分（USD）/ 错误信息");
    expect($$(".drawer .v9-dsec h4").map((h) => h.textContent.trim()).join(",") === "基本信息,Token 拆分,成本拆分（USD）,错误信息", "4 段标题顺序：" + $$(".drawer .v9-dsec h4").map((h) => h.textContent.trim()).join(","));
    const latKv = $$(".drawer .kv").find((k) => k.textContent.includes("延迟"));
    expect(!!latKv && latKv.textContent.trim().endsWith("—"), "失败请求的延迟应为 —：" + (latKv && latKv.textContent));
    expect(!dTxt.includes("输出速度") && !dTxt.includes("性能"), "v12 不再有 性能 / 输出速度 段");
    expect(!$('.drawer [data-act^="v9-view-agent|"]'), "v12 请求明细底栏不再有「查看该应用的用量」");
    v9CloseDrawer();
    expect(!$(".drawer") && S().drawer === null, "关闭请求明细抽屉");
    setSelect('[data-v9-select="status"]', "ok");
    expect($$('[data-role="v9-logs-table"] tbody tr.v9-log-row').length === 42, "成功（<400）应为 42 条，实际 " + $$('[data-role="v9-logs-table"] tbody tr.v9-log-row').length);
    setSelect('[data-v9-select="status"]', "all");
    setSelect('[data-v9-select="pageSize"]', "20");
    expect($$('[data-role="v9-logs-table"] tbody tr.v9-log-row').length === 20 && txt('[data-role="v9-page-info"]') === "第 1 / 3 页", "状态 / 每页恢复默认后 20 行 · 第 1 / 3 页");
    return "paging 20/50/100 · err 1 row (499) + ok 42 · 请求明细 4 段 + error + 延迟 —";
  });

  await check("v12 · A7：成功请求明细（4 段 + Token 拆分 6 项 + 成本拆分（USD）+ 错误信息 无错误）· 复制请求 ID toast · 底栏仅关闭", () => {
    v9Open();
    v9ResetRange("today");
    v9ClearFilters();
    const first = $('[data-role="v9-logs-table"] tbody tr.v9-log-row');
    const rid = first.getAttribute("data-req");
    first.click();
    expect(!!$(".drawer"), "点行应打开 请求明细 抽屉");
    expect(txt(".drawer").includes("请求明细"), "抽屉标题应为 请求明细");
    expect($('[data-role="v9-req-id"]').textContent === rid, "请求明细应显示被点行的请求 ID：" + rid);
    expect(!$('[data-role="v9-req-error"]'), "成功请求不应显示错误信息 notice");
    const d = txt(".drawer");
    expect(d.includes("请求 ID") && d.includes("供应商") && d.includes("应用") && d.includes("模型") && d.includes("请求模型") && d.includes("延迟") && d.includes("数据来源") && d.includes("会话 / 路由账本"), "基本信息应含 请求 ID / 供应商 / 应用 / 模型 / 请求模型 / 延迟 / 数据来源：" + d.slice(0, 200));
    expect(d.includes("Token 拆分") && d.includes("输入 Tokens") && d.includes("新增输入 Tokens") && d.includes("输出 Tokens") && d.includes("缓存读取") && d.includes("缓存写入") && d.includes("真实 Tokens 合计"), "Token 拆分应含 6 项 + 合计");
    expect(d.includes("成本拆分（USD）") && d.includes("输入成本") && d.includes("输出成本") && d.includes("缓存读成本") && d.includes("缓存写成本") && d.includes("合计成本"), "成本拆分应含 4 项 + 合计并标注 USD");
    expect(d.includes("无错误（状态码 200）"), "成功请求的错误信息段应写 无错误（状态码 200）");
    expect(!d.includes("性能") && !d.includes("输出速度") && !d.includes("首字"), "v12 不再有 性能 / 输出速度 / 首字 段");
    expect($$(".drawer .v9-dsec h4").map((h) => h.textContent.trim()).join(",") === "基本信息,Token 拆分,成本拆分（USD）,错误信息", "4 段标题顺序：" + $$(".drawer .v9-dsec h4").map((h) => h.textContent.trim()).join(","));
    expect(!$('.drawer [data-act^="v9-view-agent|"]'), "底栏不再有「查看该应用的用量」");
    expect($$('.drawer [data-act="close-drawer"]').length >= 1 && !!$('.drawer-foot [data-act="close-drawer"], .drawer [data-act="close-drawer"]'), "底栏应有 关闭 按钮");
    clearToasts();
    click('.drawer [data-act="v9-copy-req|' + rid + '"]');
    expect(toastText().includes("已复制请求 ID"), "复制按钮应 toast 已复制请求 ID：" + toastText());
    expect(!!$(".drawer") && S().drawer.type === "v9-req", "复制后抽屉应保持打开");
    v9CloseDrawer();
    expect(!$(".drawer") && S().drawer === null, "关闭请求明细抽屉");
    return "ok 明细 (" + rid + ") · 4 段 · copy toast · 底栏仅关闭";
  });

  await check("v12 · A8：供应商统计 / 模型统计（真实列口径）· 8 供应商 · 17 模型（近 7 天）· 表头排序升 / 降序 · 页签计数", () => {
    v9Open();
    v9ResetRange("7d");
    v9ClearFilters();
    click('[data-act="v9-dtab|providers"]');
    expect(S().v9.dtab === "providers", "应切到 供应商统计");
    const ptable = $('[data-role="v9-provider-table"]');
    expect(!!ptable, "缺少供应商统计表");
    const pHead = $$('[data-role="v9-provider-table"] thead th').map((t) => t.textContent.replace(/[↓↑]/g, "").trim()).join(",");
    expect(pHead === "供应商,应用,请求数,总 Tokens,成本,成功率,平均延迟,缓存读", "供应商统计列应为 供应商 / 应用 / 请求数 / 总 Tokens / 成本 / 成功率 / 平均延迟 / 缓存读：" + pHead);
    const pRows = $$('[data-role="v9-provider-table"] tbody tr');
    expect(pRows.length === 8, "近 7 天应有 8 个供应商，实际 " + pRows.length);
    const costOf = (tr) => Number((tr.children[4].textContent.match(/[\d.]+/) || [0])[0]);
    expect(costOf(pRows[0]) >= costOf(pRows[pRows.length - 1]), "供应商默认应按总成本降序");
    expect(pRows.some((tr) => tr.children[5].textContent.includes("%") && tr.children[6].textContent.trim().length > 0 && tr.children[7].textContent.trim().length > 0), "供应商行应带 成功率 % / 平均延迟 / 缓存读");
    expect(pRows.some((tr) => tr.children[1].textContent.trim().length > 0), "供应商行应带 应用 列（用到该供应商的 Agent 名）");
    click('[data-act="v9-sort-p|requests"]');
    expect(S().v9.sortP.key === "requests" && S().v9.sortP.dir === "desc", "点请求数表头应改为按请求数降序");
    let rRows = $$('[data-role="v9-provider-table"] tbody tr');
    const reqOf = (tr) => Number((tr.children[2].textContent.replace(/,/g, "").match(/\d+/) || [0])[0]);
    expect(reqOf(rRows[0]) >= reqOf(rRows[1]) && reqOf(rRows[1]) >= reqOf(rRows[rRows.length - 1]), "按请求数降序不成立");
    click('[data-act="v9-sort-p|requests"]');
    expect(S().v9.sortP.dir === "asc", "再点同一表头应切换升序");
    rRows = $$('[data-role="v9-provider-table"] tbody tr');
    expect(reqOf(rRows[0]) <= reqOf(rRows[rRows.length - 1]), "按请求数升序不成立");
    expect($('[data-act="v9-sort-p|requests"]').classList.contains("on") && $('[data-act="v9-sort-p|requests"]').textContent.includes("↑"), "当前排序列应高亮并带箭头");
    click('[data-act="v9-dtab|models"]');
    const mtable = $('[data-role="v9-model-table"]');
    expect(!!mtable && $$('[data-role="v9-model-table"] tbody tr').length === 17, "近 7 天模型统计应为 17 行，实际 " + $$('[data-role="v9-model-table"] tbody tr').length);
    const mHead = $$('[data-role="v9-model-table"] thead th').map((t) => t.textContent.replace(/[↓↑]/g, "").trim()).join(",");
    expect(mHead === "模型,请求数,总 Tokens,成本,平均每请求,成功率,缓存读", "模型统计列应为 模型 / 请求数 / 总 Tokens / 成本 / 平均每请求 / 成功率 / 缓存读：" + mHead);
    click('[data-act="v9-sort-m|avgCost"]');
    expect(S().v9.sortM.key === "avgCost" && S().v9.sortM.dir === "desc", "点 平均每请求 应改为按其降序");
    const mRows = $$('[data-role="v9-model-table"] tbody tr');
    const avgOf = (tr) => Number((tr.children[4].textContent.match(/[\d.]+/) || [0])[0]);
    expect(avgOf(mRows[0]) >= avgOf(mRows[mRows.length - 1]), "平均每请求降序不成立");
    const dtabs = $$('[data-role="v9-dtabs"] .v9-dtab');
    expect(dtabs[1].textContent.includes("8") && dtabs[2].textContent.includes("17"), "页签计数应为 供应商 8 / 模型 17：" + dtabs.map((d) => d.textContent.trim()).join(" | "));
    click('[data-act="v9-dtab|logs"]');
    expect(!!$('[data-role="v9-logs-table"]'), "切回请求日志");
    return "providers 8 · models 17 · 真实列口径（应用 / 成功率 / 平均延迟 / 缓存读 / 平均每请求）· sort desc/asc";
  });

  await check("v12 · A9：用量工具栏（无设置齿轮）→ 模型定价入口 · 可编辑草稿 → 保存定价 toast · 旧动作 v9-open-settings 归一到定价抽屉", () => {
    v9Open();
    v9ResetRange("7d");
    v9ClearFilters();
    { const stale = $('.drawer [data-act="close-drawer"]'); if (stale) stale.click(); }
    expect(S().drawer === null, "前置：无抽屉");
    expect(!$('[data-role="v9-settings-btn"]') && !$('[data-act="v9-open-settings"]'), "v12 工具栏不应再有设置齿轮");
    expect(!!$('[data-role="v9-pricing-btn"]') && txt('[data-role="v9-pricing-btn"]') === "模型定价", "工具栏应有 模型定价 按钮");
    expect(txt('[data-role="v9-sync-label"]') === "同步会话日志" && txt('[data-role="v9-sync-line"]').startsWith("最近同步："), "工具栏应有 同步会话日志 + 最近同步行");
    click('[data-role="v9-pricing-btn"]');
    expect(S().drawer && S().drawer.type === "v9-pricing" && !!$(".drawer"), "点 模型定价 应打开 模型定价管理 抽屉");
    expect(txt(".drawer").includes("模型定价管理"), "抽屉标题应为 模型定价管理：" + txt(".drawer").slice(0, 40));
    expect(txt(".drawer").includes("USD / 百万 tokens") && txt(".drawer").includes("未保存的修改不会生效"), "抽屉应有单价单位与保存语义说明");
    const firstRow = $('.v12-price-card[data-price-model="deepseek-chat"]');
    expect(!!firstRow, "定价列表首行应为 deepseek-chat 卡片");
    const inInput = firstRow.querySelector('[data-v12-price$="|input"]');
    expect(!!inInput && Number(inInput.value) === 0.27, "首行 deepseek-chat 输入单价应为 0.27：" + (inInput && inInput.value));
    inInput.value = "0.3";
    inInput.dispatchEvent(new w.Event("input", { bubbles: true }));
    expect(w.eval("state.v12.pricing[0].input") === 0.3, "输入事件应把新单价写入 state.v12.pricing（草稿态）");
    clearToasts();
    click('[data-act="v12-pricing-save"]');
    expect(toastText().includes("定价已保存：更新 18 个模型"), "保存定价应 toast 定价已保存：更新 18 个模型：" + toastText());
    // 还原草稿，避免影响后续 A10 断言
    const inInput2 = $('.v12-price-card[data-price-model="deepseek-chat"] [data-v12-price$="|input"]');
    inInput2.value = "0.27";
    inInput2.dispatchEvent(new w.Event("input", { bubbles: true }));
    expect(w.eval("state.v12.pricing[0].input") === 0.27, "草稿应还原回 0.27");
    v9CloseDrawer();
    expect(!$(".drawer") && S().drawer === null, "关闭 模型定价管理 抽屉");
    w.eval("handleAction('v9-open-settings')");
    expect(S().drawer && S().drawer.type === "v9-pricing" && txt(".drawer").includes("模型定价管理"), "旧的 用量设置 动作在 v12 归一为 模型定价管理 抽屉");
    v9CloseDrawer();
    expect(!$(".drawer"), "关闭抽屉");
    return "pricing entry · editable draft → save toast → 还原 · legacy v9-open-settings → pricing";
  });

  await check("v12 · A10：模型定价管理抽屉：18 个模型可编辑（模型 ID 只读 + 显示名称 / 输入 / 输出 / 缓存读 / 缓存写）· 底栏 共 18 个模型 + 关闭 + 保存定价", () => {
    v9Open();
    if (S().drawer) v9CloseDrawer();
    click('[data-role="v9-pricing-btn"]');
    expect(S().drawer.type === "v9-pricing" && !!$(".drawer.wide"), "定价抽屉应为 wide 宽抽屉");
    const cards = $$('[data-role="v9-price-list"] .v12-price-card');
    expect(cards.length === 18, "定价列表应为 18 个模型，实际 " + cards.length);
    expect(cards[0].getAttribute("data-price-model") === "deepseek-chat", "首行应为 deepseek-chat：" + cards[0].getAttribute("data-price-model"));
    const idInput = cards[0].querySelector('[data-role="v12-price-id"]');
    expect(!!idInput && idInput.readOnly === true && idInput.value === "deepseek-chat", "模型 ID 应为只读输入框");
    const fields = (card) => ["displayName", "input", "output", "cacheRead", "cacheWrite"].map((k) => card.querySelector('[data-v12-price$="|' + k + '"]'));
    expect(fields(cards[0]).every((el) => !!el && el.tagName === "INPUT" && el.readOnly === false), "每个模型应有 5 个可编辑输入（显示名称 / 输入 / 输出 / 缓存读 / 缓存写）");
    const vals = fields(cards[0]).map((el) => el.value);
    expect(vals[0] === "deepseek-chat" && Number(vals[1]) === 0.27 && Number(vals[2]) === 1.1 && Number(vals[3]) === 0.07, "首行 deepseek-chat 单价应为 0.27 / 1.1 / 0.07：" + vals.join(" / "));
    expect(txt('[data-role="v12-price-count"]') === "共 18 个模型", "底栏应显示 共 18 个模型：" + txt('[data-role="v12-price-count"]'));
    expect(!!$('[data-role="v12-pricing-save"]') && txt('[data-role="v12-pricing-save"]') === "保存定价" && $$('.drawer [data-act="close-drawer"]').length >= 1, "底栏应有 关闭 + 保存定价");
    expect(!$('[data-role="v9-price-table"]') && !$('.drawer [data-act="v9-back-settings"]'), "v12 去掉只读定价表与 返回用量设置");
    const origDn = w.eval("state.v12.pricing[1].displayName");
    const dn = cards[1].querySelector('[data-v12-price$="|displayName"]');
    dn.value = "DeepSeek R1";
    dn.dispatchEvent(new w.Event("input", { bubbles: true }));
    expect(w.eval("state.v12.pricing[1].displayName") === "DeepSeek R1", "改显示名称应写入草稿 state.v12.pricing[1]");
    const dn2 = $('.v12-price-card[data-price-model="' + w.eval("state.v12.pricing[1].modelId") + '"] [data-v12-price$="|displayName"]');
    dn2.value = origDn;
    dn2.dispatchEvent(new w.Event("input", { bubbles: true }));
    expect(w.eval("state.v12.pricing[1].displayName") === origDn, "草稿显示名称应还原");
    v9CloseDrawer();
    expect(!$(".drawer") && S().drawer === null, "关闭抽屉");
    return "pricing 18 models × (readonly id + 5 editable) · footer 共 18 个模型 / 关闭 / 保存定价";
  });

  await check("v12 · A11：同步会话日志：toast 汇总（新增 12 条 · 扫描 17 个文件 · 错误 0 个）+ 最近同步行更新为 14:32", () => {
    v9Open();
    v9ClearFilters();
    clearToasts();
    expect(txt('[data-role="v9-sync-label"]') === "同步会话日志", "前置：按钮文案 同步会话日志");
    click('[data-role="v9-sync"]');
    expect(toastText().includes("同步完成") && toastText().includes("新增 12 条") && toastText().includes("扫描 17 个文件") && toastText().includes("错误 0 个"), "同步应 toast 汇总：" + toastText());
    expect(txt('[data-role="v9-sync-label"]') === "同步会话日志", "同步完成后按钮文案仍为 同步会话日志：" + txt('[data-role="v9-sync-label"]'));
    expect(txt('[data-role="v9-sync-line"]') === "最近同步：2026-12-18 14:32", "同步后最近同步行应为 最近同步：2026-12-18 14:32：" + txt('[data-role="v9-sync-line"]'));
    expect(S().v9.lastSyncAt === w.eval("V9_NOW"), "lastSyncAt 应更新为 V9_NOW");
    return "sync toast + 最近同步 14:32";
  });

  await check("v10 · A12：统一 Agent 筛选联动：WorkBuddy 供应商收窄为该 Agent 账本用到的集合 · 豆包 / Loomy / 小浣熊给独立账本提示卡 + 跳回全部 · 回全部恢复 8 供应商", () => {
    v9Open();
    v9ResetRange("7d");
    click('[data-act="v10-agent|workbuddy"]');
    expect(!!$('[data-role="v9-usage"]'), "选 WorkBuddy 后用量总览应正常渲染");
    click('[data-act="v9-pm-toggle"]');
    const provs = $$('[data-role="v9-pm-providers"] [data-act^="v9-prov|"]').map((e) => e.getAttribute("data-act").split("|")[1]);
    const scopedWb = w.eval("v10ScopedProviders()");
    expect(JSON.stringify(provs) === JSON.stringify(["all"].concat(scopedWb)), "WorkBuddy 筛选下供应商菜单应只列该 Agent 用到过的供应商：" + provs.join(","));
    const wbOnlyProvs = w.eval("JSON.stringify([...new Set(v9Records().filter((r) => r.agent === 'workbuddy').map((r) => r.provider))].sort())");
    expect(JSON.stringify(scopedWb.slice().sort()) === wbOnlyProvs, "供应商集合应等于 WorkBuddy 账本记录里去重后的供应商：" + wbOnlyProvs);
    expect(provs.includes("wb-cn") && provs.includes("wb-global") && provs.includes("deepseek"), "WorkBuddy 供应商应含 wb-cn / wb-global / deepseek：" + provs.join(","));
    expect(w.eval("v9Query().every((r) => r.agent === 'workbuddy')") === true, "查询结果应只含 workbuddy 记录");
    const nWb = w.eval("v9Query().length");
    expect(nWb > 0 && nWb < 230, "WorkBuddy 近 7 天记录应少于全部 230：" + nWb);
    doc.dispatchEvent(new w.KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(!$('[data-role="v9-pm-menu"]'), "Esc 关闭供应商菜单");
    click('[data-act="v10-agent|doubao"]');
    expect(!$('[data-role="v9-usage"]') && !!$('[data-role="v10-usage-ext"]'), "选豆包应给独立账本提示卡而不是 Token 账本");
    expect(txt('[data-role="v10-usage-ext"]').includes("独立账本") && !!$('[data-role="v10-usage-ext"] [data-act="v10-agent|all"]'), "提示卡应说明看下方余额与用量卡 + 提供 看全部 Agent：" + v9Compact('[data-role="v10-usage-ext"]').slice(0, 80));
    expect(!!$('[data-role="agent-balance"]'), "选豆包时余额卡仍在（切换为单 Agent 视图）");
    click('[data-role="v10-usage-ext"] [data-act="v10-agent|all"]');
    expect(!!$('[data-role="v9-usage"]') && S().v9.agent === "all", "点 看全部 Agent 应回到全部 Agent 并恢复用量仪表盘");
    click('[data-act="v9-pm-toggle"]');
    const provs2 = $$('[data-role="v9-pm-providers"] [data-act^="v9-prov|"]').map((e) => e.getAttribute("data-act").split("|")[1]);
    expect(provs2.length === 9, "回到全部 Agent 供应商应恢复 8 + 全部，实际 " + provs2.length);
    doc.dispatchEvent(new w.KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    return "workbuddy → " + provs.length + " providers / " + nWb + " rows (" + scopedWb.length + ") · doubao → hint card · all → 8 providers";
  });

  await check("v10 · A13：与 Agent 插件开关联动：关 WorkBuddy → 供应商少 wb-cn / wb-global、记录减少 · 全关 → 用量空态 · 重开恢复 230", () => {
    v9Open();
    v9ResetRange("7d");
    click('[data-act="v10-agent|all"]');
    const base7 = w.eval("v9Query().length");
    const baseCost = w.eval("v9Stats(v9Query()).cost");
    expect(base7 === 230, "前置：近 7 天 230 条，实际 " + base7);
    v10GoPlugins();
    togglePid("workbuddy");
    expect(S().pluginEnabled.workbuddy === false, "关闭 WorkBuddy 插件");
    nav("quota");
    v9Open();
    expect(S().quotaTab === "overview", "回到额度页应仍在用量总览");
    expect(!$('[data-role="v10-agent-filter"] [data-agent-chip="workbuddy"]'), "关闭 WorkBuddy 后 Agent 筛选条不应再有 WorkBuddy chip");
    const after7 = w.eval("v9Query().length");
    expect(w.eval("v9Query().every((r) => r.agent !== 'workbuddy')") === true, "关闭 WorkBuddy 后查询结果不得含 workbuddy 记录");
    expect(after7 < base7 && after7 > 0, "关闭 WorkBuddy 后近 7 天记录应减少但仍保留网关 / Trae / Qoder：" + base7 + " → " + after7);
    click('[data-act="v9-pm-toggle"]');
    const provs = $$('[data-role="v9-pm-providers"] [data-act^="v9-prov|"]').map((e) => e.getAttribute("data-act").split("|")[1]);
    expect(!provs.includes("wb-cn") && !provs.includes("wb-global") && provs.includes("deepseek") && provs.includes("trae-cn") && provs.includes("qoder-cn"), "关闭 WorkBuddy 后供应商列不应含 wb-cn / wb-global：" + provs.join(","));
    doc.dispatchEvent(new w.KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    // 全部关闭
    v10GoPlugins();
    for (const pid of onPids()) togglePid(pid);
    expect(onPids().length === 0, "应可全部关闭");
    nav("quota");
    v9Open();
    expect(!!$('[data-role="v9-empty"]') && txt('[data-role="v9-empty"]').includes("当前范围暂无用量数据"), "全部 Agent 插件关闭后用量总览应显示空态");
    expect(w.eval("v10Query().length") === 0 && w.eval("JSON.stringify(v10ScopedProviders())") === "[]", "全关后用量查询应为 0 条、供应商为空");
    expect(!$('[data-role="agent-balance"]'), "全关后不应显示余额卡");
    // 重新打开全部 20 个
    v10GoPlugins();
    for (const pid of V10_ALL_IDS) togglePid(pid);
    expect(onPids().length === 20, "20 个 Agent 插件应全部重新打开");
    nav("quota");
    v9Open();
    expect(!$('[data-role="v9-empty"]') && w.eval("v9Query().length") === base7, "重新打开全部插件后应恢复近 7 天 " + base7 + " 条，实际 " + w.eval("v9Query().length"));
    expect(w.eval("v9Stats(v9Query()).cost") === baseCost, "成本应恢复原值");
    return "wb off → " + after7 + " rows · all-off → empty state · reopen → " + base7;
  });

  await check("v10 · A14：其它 3 个页签保持原样 · 页级 KPI 由账本派生（$3.82 / 较昨日 +6% / 63%）· 余额卡仍在", () => {
    nav("quota");
    click('[data-act="quota-tab|calendar"]');
    expect(txt("#view h1") === "额度" && $$(".tabs .tab").length === 4, "日历页签应保持原样（4 个 tab）");
    expect(!!$('[data-role="quota-kpi-strip"]'), "非总览页签应保留页级 KPI strip");
    const kpi = v9Compact('[data-role="quota-kpi-strip"]');
    expect(kpi.includes("$3.82") && kpi.includes("较昨日 +6%") && kpi.includes("63%"), "KPI 应由账本派生：今日 $3.82 · 较昨日 +6% · 近 7 天命中率 63%：" + kpi);
    expect(txt("#view").includes("耗尽预测 · 本月") && txt("#view").includes("今日处方"), "日历页签应保留耗尽预测与今日处方");
    expect(!!$('[data-role="agent-balance"]'), "默认聚合应显示余额与用量卡");
    expect(!!$('[data-role="v10-agent-filter"]'), "非总览页签顶部也应保留统一的 Agent 筛选条");
    click('[data-act="quota-tab|quality"]');
    expect(txt("#view").includes("结果感知质量账本") && !!$('[data-role="quota-kpi-strip"]'), "质量账本页签保持原样");
    click('[data-act="quota-tab|subs"]');
    expect(txt("#view").includes("订阅台账仅本地估算"), "订阅台账页签保持原样");
    click('[data-act="v10-agent|claude"]');
    expect(!!$('[data-role="v10-client-agent-empty"]') && !$('[data-role="quota-kpi-strip"]'), "仅接入 / 用量型 Agent（Claude Code）在非总览页签应给空态说明");
    expect(txt('[data-role="v10-client-agent-empty"]').includes("接入 / 用量型 Agent 插件") && !!$('[data-role="v10-client-agent-empty"] [data-act="v10-agent-usage"]'), "空态应说明该 Agent 是接入 / 用量型并带「查看用量」按钮：" + v9Compact('[data-role="v10-client-agent-empty"]').slice(0, 80));
    click('[data-role="v10-client-agent-empty"] [data-act="v10-agent-usage"]');
    expect(S().quotaTab === "overview" && S().v9.agent === "claude" && !!$('[data-role="v9-usage"]'), "点「查看 Claude Code 的用量」应切到总览并保留 Claude 筛选");
    click('[data-act="v10-agent|all"]');
    click('[data-act="quota-tab|overview"]');
    expect(!!$('[data-role="v9-usage"]') && !$('[data-role="quota-kpi-strip"]'), "回到用量总览：显示用量仪表盘、无页级 KPI");
    return "calendar / quality / subs intact · KPI $3.82 / +6% / 63% · client-only empty";
  });

  await check("v11 · L1：官方 logo 层就位 · 20 个 Agent 全部有内联 data URI logo（16 SVG + 4 PNG）· 无外链", () => {
    expect(w.eval("window.__v11.version") === "v11" && w.eval("window.__v11.logos.length") === 20, "window.__v11 应暴露 20 个 logo");
    const okAll = w.eval("Object.keys(V10_AGENTS).every((id) => V11_LOGOS[id] && /^data:image\\/(svg\\+xml|png);base64,[A-Za-z0-9+/=]+$/.test(V11_LOGOS[id]))");
    expect(okAll === true, "20 个 Agent 都应有内联的官方 logo data URI");
    const pngs = w.eval("Object.keys(V11_LOGOS).filter((k) => V11_LOGOS[k].indexOf('image/png') > 0).sort().join(',')");
    const svgs = w.eval("Object.keys(V11_LOGOS).filter((k) => V11_LOGOS[k].indexOf('svg+xml') > 0).length");
    expect(pngs === "loomy,omp,raccoon,zcode" && svgs === 16, "16 个矢量 SVG + 4 个位图（Loomy / 小浣熊 / ZCode / Oh My Pi）：" + pngs + " / svg " + svgs);
    return "20 logos · 16 svg + 4 png · inline data URI";
  });

  await check("v11 · L2：扩展页 6 张大卡 + 14 张紧凑卡全部换成官方 logo 瓦片 · 关插件后 logo 仍在（置灰）· 无 glyph 残留", () => {
    nav("plugins");
    if (S().pluginPageTab !== "platform") click('[data-act="plugin-page-tab|platform"]');
    const big = $$('[data-role="platform-plugin-group"] [data-plugin-group]');
    const cli = $$('[data-role="agent-client-group"] [data-plugin-group]');
    expect(big.length === 6 && cli.length === 14, "扩展页应仍为 6 大卡 + 14 紧凑卡");
    expect($$('#view .v9-glyph, #view .v8-plat-mark').length === 0, "扩展页不应再残留字母 monogram");
    for (const c of big) {
      const id = c.getAttribute("data-plugin-group");
      expect(!!c.querySelector(".v11-logo.v11-logo-lg img"), id + " 大卡应显示 38px 官方 logo 瓦片");
    }
    for (const c of cli) {
      const id = c.getAttribute("data-plugin-group");
      expect(!!c.querySelector(".v11-logo.v11-logo-md img"), id + " 紧凑卡应显示 30px 官方 logo 瓦片");
    }
    const logoSrcs = $$('#view .v11-logo img').map((i) => i.getAttribute("src"));
    expect(logoSrcs.length === 20 && new Set(logoSrcs).size === 20 && logoSrcs.every((x) => /^data:image\//.test(x)), "扩展页 20 个 logo 应互不相同且均为 data URI：" + logoSrcs.length);
    click('[data-plugin-toggle="trae"]');
    expect(!!$('[data-plugin-group="trae"].off .v11-logo img') && $('[data-plugin-group="trae"]').querySelector('.v11-logo').getAttribute('data-logo') === 'trae', "关闭 Trae 后 logo 应保留（CSS 置灰）");
    click('[data-plugin-toggle="trae"]');
    return "6 lg + 14 md logo tiles · off keeps logo · 0 glyph";
  });

  await check("v11 · L3：额度页 Agent 筛选条 logo-only（全部 + 20 logo + 2 分隔）· 日志行 / 独立账本提示卡 / 接入型空态均用官方 logo", () => {
    nav("quota");
    v9Open();
    click('[data-act="v10-agent|all"]');
    v9ResetRange("today");
    const chips = $$('[data-role="v10-agent-filter"] .v10-agchip-logo');
    expect(chips.length === 20 && chips.every((c) => c.textContent.trim() === "" && !!c.querySelector(".v11-logo-chip img")), "20 个 logo chip 应无文字且都带 22px 官方 logo");
    expect($$('[data-role="v10-agent-filter"] .v11-agbar-sep').length === 2, "筛选条应有 2 个分隔（全部后 / 两种类型之间）");
    expect($$('[data-role="v10-agent-filter"] .v11-agbar-grp').length === 2 && $$('[data-role="v10-agent-filter"] .v11-agbar-grp')[0].children.length === 6 && $$('[data-role="v10-agent-filter"] .v11-agbar-grp')[1].children.length === 14, "两组 logo 应为 6（账号型）+ 14（接入 / 用量型）");
    expect($$('[data-role="v9-logs-table"] tbody tr.v9-log-row .v11-logo-sm img').length === 20, "请求日志 20 行应各带 17px 官方 logo");
    expect($$('#view .v9-glyph, #view .v8-plat-mark').length === 0, "额度页总览不应残留字母 monogram");
    click('[data-act="v10-agent|doubao"]');
    expect(!!$('[data-role="v10-usage-ext"] .v11-logo-lg img') && $$('#view .v9-glyph, #view .v8-plat-mark').length === 0, "选豆包：独立账本提示卡应显示 38px 官方 logo，无 glyph 残留");
    click('[data-act="v10-agent|claude"]');
    click('[data-act="quota-tab|calendar"]');
    expect(!!$('[data-role="v10-client-agent-empty"] .v11-logo-xl img') && $$('#view .v9-glyph, #view .v8-plat-mark').length === 0, "选 Claude 后其它页签空态应显示 48px 官方 logo，无 glyph 残留");
    click('[data-act="quota-tab|overview"]');
    click('[data-act="v10-agent|all"]');
    return "21 controls (全部 + 20 logos) · 2 separators · 20 log rows · ext note + empty state logos";
  });

  await check("v10 · T：术语扫描 · 11 个页面 + 10 篇页帮助 + 9 类抽屉 0 处「外部平台」「平台插件」残留", () => {
    const offenders = [];
    const scan = (where, text) => {
      if (text.includes("外部平台")) offenders.push(where + " → 外部平台");
      if (text.includes("平台插件")) offenders.push(where + " → 平台插件");
    };
    for (const d of ["overview", "accounts", "quota", "sessions", "gateway", "routing", "config", "automation", "plugins", "trust", "settings"]) {
      nav(d);
      scan(d, $("#view").textContent || "");
      const help = $('[data-act="open-page-help"]');
      if (help) { help.click(); scan(d + " · 本页说明", $(".drawer").textContent || ""); v9CloseDrawer(); }
    }
    const drText = (js) => w.eval("(() => { " + js + "; render(); const v = document.querySelector('#view').textContent || ''; const d = document.querySelector('.drawer'); return v + '\\n' + (d ? d.textContent : ''); })()");
    nav("accounts");
    const cases = [
      ["回收站", "handleAction('open-recycle')"],
      ["添加账号", "handleAction('open-add-account')"],
      ["批量签到", "handleAction('account-platform', 'all'); handleAction('checkin-all')"],
      ["豆包详情", "handleAction('ext-detail', 'doubao-main')"],
      ["Loomy 详情", "handleAction('ext-detail', 'loomy-main')"],
      ["小浣熊详情", "handleAction('ext-detail', 'raccoon-legacy')"],
      ["Loomy 导出", "handleAction('ext-export-open', 'loomy')"],
      ["豆包导入", "handleAction('ext-import-open', 'doubao')"],
      ["豆包登录", "handleAction('ext-login', 'doubao')"],
      ["Loomy 登录", "handleAction('ext-login', 'loomy')"],
      ["账号详情", "handleAction('open-account', 'wb-cn-1')"]
    ];
    for (const [name, js] of cases) scan("抽屉 · " + name, drText("state.dest='accounts'; " + js));
    nav("quota");
    click('[data-act="quota-tab|overview"]');
    scan("额度页 · 用量总览", $("#view").textContent || "");
    click('[data-act="v10-agent|loomy"]');
    scan("额度页 · 选 Loomy", $("#view").textContent || "");
    click('[data-act="v10-agent|all"]');
    click('[data-act="quota-tab|calendar"]');
    scan("额度页 · 日历", $("#view").textContent || "");
    const settingDr = drText("state.dest='quota'; state.quotaTab='overview'; handleAction('v9-open-settings')");
    scan("抽屉 · 模型定价管理（旧 v9-open-settings 归一）", settingDr);
    click('[data-act="close-drawer"]');
    nav("gateway");
    click('[data-act="gw-sub|logs"]');
    scan("网关 · 日志", $("#view").textContent || "");
    gwSub("u-models");
    scan("网关 · 模型目录", $("#view").textContent || "");
    w.eval("state.drawer = null; render();");
    expect(offenders.length === 0, "仍有术语残留：" + offenders.join("；"));
    return "0 处「外部平台」「平台插件」残留（11 页 + 10 帮助 + 14 抽屉 / 视图）";
  });

  /* ======================================================================
       v12 新增：会话页两 tab + 四 tab 与真实 v4 口径对齐
       ====================================================================== */
  const v12ClearSearch = () => {
    const inp = $("#v12-as-search");
    if (inp) { inp.focus(); inp.value = ""; inp.dispatchEvent(new w.Event("input", { bubbles: true })); }
  };

  await check("v12 · S1：会话页两 tab「平台会话 | Agent 会话」· 默认平台会话（5 张卡不变）· 切到 Agent 会话为左列表 + 右阅读器双栏", () => {
    nav("sessions");
    const tabs = $$('[data-role="v12-session-tabs"] .tab');
    expect(tabs.length === 2, "会话页应有 2 个页内 tab，实际 " + tabs.length);
    expect(tabs[0].textContent.includes("平台会话") && tabs[1].textContent.includes("Agent 会话"), "tab 文案应为 平台会话 / Agent 会话：" + tabs.map((t) => t.textContent.trim()).join(" | "));
    expect(tabs[0].classList.contains("on") && tabs[0].getAttribute("aria-selected") === "true" && tabs[1].getAttribute("aria-selected") === "false", "默认应选中 平台会话");
    expect(tabs[0].querySelector(".tab-count").textContent === "5" && tabs[1].querySelector(".tab-count").textContent === "5", "tab 计数应为 平台 5 / Agent 5：" + tabs.map((t) => t.querySelector(".tab-count").textContent).join(","));
    expect($$(".session-card").length === 5, "平台会话应保留 5 张会话卡（v11 原视图）");
    expect(!$('[data-role="v12-as-grid"]'), "平台会话 tab 不应渲染 Agent 会话双栏");
    expect(txt('[data-role="v12-session-tabs"]').includes("只读"), "tab 条应说明 Agent 会话只读扫描本机 JSONL");
    click('[data-role="v12-session-tab-agent"]');
    expect(w.eval("window.__v12.getTab()") === "agent" && $('[data-role="v12-session-tab-agent"]').classList.contains("on") && $('[data-role="v12-session-tab-agent"]').getAttribute("aria-selected") === "true", "点 Agent 会话应切到 agent tab");
    expect(!!$('[data-role="v12-as-grid"]') && !!$('[data-role="v12-as-list"]') && !!$('[data-role="v12-as-reader"]'), "Agent 会话应为 左列表 + 右阅读器 双栏");
    expect(!$(".session-card"), "Agent 会话 tab 不应残留平台会话卡");
    expect(txt("#view h1") === "会话", "Agent 会话 tab 仍应有页头 会话");
    expect($('[data-role="v12-session-tab-platform"] .tab-count').textContent === "5" && $('[data-role="v12-session-tab-agent"] .tab-count').textContent === "5", "Agent 会话 tab 下 tab 条计数应保持 5 / 5");
    click('[data-role="v12-session-tab-platform"]');
    expect(w.eval("window.__v12.getTab()") === "platform" && $$(".session-card").length === 5 && !$('[data-role="v12-as-grid"]'), "切回 平台会话 应恢复 5 张会话卡");
    return "2 tabs (5 / 5) · platform intact · agent = list + reader";
  });

  await check("v12 · S2：Agent 会话 · 列表（5 条 · 分组 Claude Code 3 / Codex 2）· 搜索保焦点 · provider 过滤 · 无匹配空态 · 刷新", () => {
    nav("sessions");
    if (w.eval("window.__v12.getTab()") !== "agent") click('[data-role="v12-session-tab-agent"]');
    const items = $$(".v12-as-item");
    expect(items.length === 5, "Agent 会话列表应为 5 条，实际 " + items.length);
    const groups = $$(".v12-as-group").map((g) => g.textContent.trim());
    expect(groups.length === 2 && groups[0] === "Claude Code · 3" && groups[1] === "Codex · 2", "应按 provider 分组 Claude Code · 3 / Codex · 2：" + groups.join(" | "));
    expect(items.filter((i) => i.getAttribute("data-provider") === "claude").length === 3 && items.filter((i) => i.getAttribute("data-provider") === "codex").length === 2, "列表项 provider 分布应为 3 claude + 2 codex");
    const first = items[0];
    expect(first.classList.contains("on") && first.getAttribute("data-session") === "3f9a2c1e-7b64-4d0a-9f31-51c7e0a9b2d4", "默认应选中第 1 条 claude 会话");
    const ft = first.textContent.replace(/\s+/g, " ").trim();
    expect(ft.includes("重构网关路由中间件并补齐单测") && ft.includes("workbuddy-switch") && ft.includes("5 条消息") && ft.includes("分钟前"), "列表项应含 标题 / 项目 basename / 消息数 / 相对时间：" + ft);
    expect(first.querySelectorAll("b").length === 1 && !!first.querySelector(".v12-as-proj"), "列表项应含 标题 + 项目 basename");
    const chips = $$('[data-role="v12-as-providers"] [data-act^="v12-as-provider|"]');
    expect(chips.length === 3 && chips.map((c) => c.getAttribute("data-act")).join(",") === "v12-as-provider|all,v12-as-provider|claude,v12-as-provider|codex", "provider 过滤应有 全部 / Claude Code / Codex：" + chips.map((c) => c.textContent.trim()).join(" | "));
    expect(chips[0].getAttribute("aria-pressed") === "true" && chips[0].textContent.includes("5") && chips[1].textContent.includes("3") && chips[2].textContent.includes("2"), "chip 计数应为 全部 5 / claude 3 / codex 2：" + chips.map((c) => c.textContent.trim()).join(" | "));
    // 搜索（保焦点）
    let inp = $("#v12-as-search");
    inp.focus();
    inp.value = "sqlite";
    inp.dispatchEvent(new w.Event("input", { bubbles: true }));
    expect($$(".v12-as-item").length === 1 && $(".v12-as-item").textContent.includes("SQLite"), "搜索 sqlite 应命中 1 条：" + $$(".v12-as-item").length);
    expect($("#v12-as-search").value === "sqlite" && doc.activeElement === $("#v12-as-search"), "搜索重渲染后应保留输入值与焦点");
    inp = $("#v12-as-search");
    inp.value = "zzz-不存在的会话";
    inp.dispatchEvent(new w.Event("input", { bubbles: true }));
    expect($$(".v12-as-item").length === 0 && !!$('[data-role="v12-as-nomatch"]') && txt('[data-role="v12-as-nomatch"]').includes("没有匹配的会话"), "无匹配应给 没有匹配的会话 空态");
    v12ClearSearch();
    expect($$(".v12-as-item").length === 5 && $("#v12-as-search").value === "", "清空搜索应恢复 5 条");
    // provider 过滤
    click('[data-role="v12-as-provider-codex"]');
    expect($$(".v12-as-item").length === 2 && $$(".v12-as-item").every((i) => i.getAttribute("data-provider") === "codex"), "选 Codex 应只剩 2 条 codex 会话");
    expect($$(".v12-as-group").length === 0, "只剩 1 个 provider 时不再渲染分组小标题");
    expect($('[data-role="v12-as-provider-codex"]').getAttribute("aria-pressed") === "true" && $('[data-role="v12-as-provider-all"]').getAttribute("aria-pressed") === "false", "Codex chip 应为选中态");
    click('[data-role="v12-as-provider-claude"]');
    expect($$(".v12-as-item").length === 3 && $$(".v12-as-item").every((i) => i.getAttribute("data-provider") === "claude"), "选 Claude Code 应只剩 3 条");
    click('[data-role="v12-as-provider-all"]');
    expect($$(".v12-as-item").length === 5, "切回 全部 应恢复 5 条");
    // 刷新
    clearToasts();
    click('[data-role="v12-as-refresh"]');
    expect(toastText().includes("已重新扫描本机会话：Claude Code 3 个 / Codex 2 个"), "刷新应 toast 扫描结果：" + toastText());
    expect($$(".v12-as-item").length === 5, "刷新后仍为 5 条");
    return "5 items · 2 groups (3 / 2) · search keeps focus · provider filter 2/3/5 · nomatch · refresh toast";
  });

  await check("v12 · S3：Agent 会话 · 阅读器（元信息 / 路径 / 消息块 4 类）· 复制续跑命令 · 删除二次确认（Claude 附属目录 / 取消 / 确认删除 → 4 条）", () => {
    nav("sessions");
    if (w.eval("window.__v12.getTab()") !== "agent") click('[data-role="v12-session-tab-agent"]');
    const claudeId = "3f9a2c1e-7b64-4d0a-9f31-51c7e0a9b2d4";
    click('.v12-as-item[data-session="' + claudeId + '"]');
    expect(txt('[data-role="v12-as-reader-title"]') === "重构网关路由中间件并补齐单测", "阅读器标题应跟随选中项：" + txt('[data-role="v12-as-reader-title"]'));
    expect(txt('[data-role="v12-as-provider-chip"]') === "Claude Code", "元信息应有 provider chip Claude Code");
    const rTxt = txt('[data-role="v12-as-reader"]');
    expect(rTxt.includes("5 条消息") && rTxt.includes("47.1 KB") && rTxt.includes("claude-sonnet-4-5"), "元信息应含 消息数 / 大小 / 模型：" + rTxt.slice(0, 120));
    expect(txt('[data-role="v12-as-path"]').includes(claudeId + ".jsonl"), "应显示会话源文件路径：" + txt('[data-role="v12-as-path"]'));
    const msgs = $$('[data-role="v12-as-msg"]');
    expect(msgs.length === 5, "claude 会话应显示 5 条消息，实际 " + msgs.length);
    expect(msgs[0].getAttribute("data-role-name") === "user" && $$('[data-role-name="user"]').length === 2 && $$('[data-role-name="assistant"]').length === 3, "消息角色应为 2 用户 + 3 助手");
    expect(txt('.v12-as-msg[data-role-name="user"]').includes("用户") && txt('.v12-as-msg[data-role-name="assistant"]').includes("助手"), "消息角色 chip 应为 用户 / 助手");
    const folds = $$(".v12-as-fold");
    expect(folds.length === 5, "消息块应含 5 个可折叠块（思考 / 工具调用 / 工具结果），实际 " + folds.length);
    const kinds = folds.map((f) => f.getAttribute("data-block"));
    expect(kinds.filter((k) => k === "thinking").length === 1 && kinds.filter((k) => k === "tool_call").length === 2 && kinds.filter((k) => k === "tool_result").length === 2, "折叠块分布应为 1 thinking + 2 tool_call + 2 tool_result：" + kinds.join(","));
    const think = $('.v12-as-fold[data-block="thinking"]');
    expect(think.querySelector("summary").textContent.includes("思考过程") && think.querySelector("summary").textContent.includes("先看 crates/buddy-switch-core") && think.querySelector("pre").textContent.length > 20, "思考过程折叠块应带摘要与正文");
    const tc = $('.v12-as-fold[data-block="tool_call"]');
    expect(tc.querySelector("summary").textContent.includes("工具调用 · Read") && tc.getAttribute("data-tool") === "Read" && tc.querySelector("pre").textContent.includes("routing_middleware.rs"), "工具调用应显示 工具调用 · Read + 入参");
    expect($$('.v12-as-fold[data-block="tool_result"]').every((f) => f.querySelector("summary").textContent.includes("工具结果")), "工具结果折叠块应有 工具结果 标题");
    // 复制续跑命令
    clearToasts();
    click('[data-role="v12-as-copy"]');
    expect(toastText().includes("已复制续跑命令：claude --resume " + claudeId), "复制应 toast claude --resume <id>：" + toastText());
    // 删除二次确认（Claude：附属目录说明）
    click('[data-role="v12-as-delete"]');
    const cf = $('[data-role="v12-as-delete-confirm"]');
    expect(!!cf && cf.textContent.includes("确认删除这个会话") && cf.textContent.includes(claudeId + ".jsonl"), "删除应给二次确认并列出源文件：" + (cf && cf.textContent.replace(/\s+/g, " ").slice(0, 80)));
    expect(cf.textContent.includes("附属目录") && cf.textContent.includes("<sessionId>/"), "Claude 会话删除确认应说明一并清理 <sessionId>/ 附属目录");
    click('[data-role="v12-as-delete-cancel"]');
    expect(!$('[data-role="v12-as-delete-confirm"]') && $$(".v12-as-item").length === 5 && w.eval("window.__v12.sessions.length") === 5, "取消删除不应删除会话");
    // 选 Codex 会话：确认文案不带附属目录（Claude 专属）
    const codexId = "0197c2d4-5a6b-7c8d-9e0f-1a2b3c4d5e6f";
    click('.v12-as-item[data-session="' + codexId + '"]');
    expect(txt('[data-role="v12-as-provider-chip"]') === "Codex" && txt('[data-role="v12-as-reader-title"]') === "排查 OpenCode 会话用量扫描漏记问题", "选 Codex 会话应更新阅读器");
    expect($$('[data-role="v12-as-msg"]').length === 3, "Codex 会话应显示 3 条消息");
    expect(w.eval("window.__v12.resumeCommand(window.__v12.sessions.find((s) => s.sessionId === '" + codexId + "'))") === "codex resume " + codexId, "Codex 续跑命令应为 codex resume <id>");
    click('[data-role="v12-as-delete"]');
    expect(!!$('[data-role="v12-as-delete-confirm"]') && !txt('[data-role="v12-as-delete-confirm"]').includes("附属目录"), "Codex 会话删除确认不应提附属目录");
    click('[data-role="v12-as-delete-cancel"]');
    // 删除第 5 条 claude 会话（README，2 条消息）→ 列表 4 条
    const fifthId = "7d4c9e8b-2a10-4f63-9b7e-3c5d1a8f2e6c";
    click('.v12-as-item[data-session="' + fifthId + '"]');
    click('[data-role="v12-as-delete"]');
    clearToasts();
    click('[data-role="v12-as-delete-confirm-btn"]');
    expect($$(".v12-as-item").length === 4 && w.eval("window.__v12.sessions.length") === 4, "确认删除后列表应为 4 条");
    expect(!w.eval("window.__v12.sessions.some((s) => s.sessionId === '" + fifthId + "')"), "被删会话应从 __v12.sessions 移除");
    expect(w.eval("window.__v12.messages['" + fifthId + "'] === undefined"), "被删会话的消息也应清理");
    expect(toastText().includes("已删除会话：整理 README 与部署文档"), "删除后应 toast 已删除会话：" + toastText());
    expect($('[data-role="v12-session-tab-agent"] .tab-count').textContent === "4", "Agent 会话 tab 计数应变为 4");
    expect(!!$('[data-role="v12-as-reader-title"]') && $('.v12-as-item.on').getAttribute("data-session") === w.eval("state.v12.asSelected"), "删除后阅读器应自动选中下一条会话");
    expect($$('.v12-as-group').map((g) => g.textContent.trim()).join(" | ") === "Claude Code · 2 | Codex · 2", "删除后分组应变为 Claude Code · 2 / Codex · 2：" + $$('.v12-as-group').map((g) => g.textContent.trim()).join(" | "));
    return "reader (5 msgs · 1 thinking + 2 tool_call + 2 tool_result) · copy resume · delete confirm (claude sidecar) · cancel · confirm → 4 items (claude 2 / codex 2)";
  });

  await check("v12 · Q1：用量总览口径总检：5 档范围（无 24h）· 5 张只读 KPI · 趋势 4 指标 · 固定 9 列 · 第 X / Y 页 · 无热力图 / 无设置齿轮 / 无更多指标 / 无币种与图表样式切换", () => {
    nav("quota");
    v9Open();
    v9ClearFilters();
    v9ResetRange("today");
    click('[data-act="v10-agent|all"]');
    expect(w.eval("JSON.stringify(window.__v12.ranges.map((r) => r.label))") === JSON.stringify(["今日", "近 7 天", "近 14 天", "近 30 天", "全部"]), "范围应为 5 档 今日 / 近 7 天 / 近 14 天 / 近 30 天 / 全部");
    expect(txt('[data-role="v9-range-label"]') === "今日", "默认范围标签应为 今日：" + txt('[data-role="v9-range-label"]'));
    expect($$('[data-role="v9-hero"] .v12-kpi').length === 5 && $$('[data-role="v9-hero"] button').length === 0, "应有 5 张只读 KPI 卡");
    expect($$('[data-role="v9-trend-metrics"] [data-trend-metric]').length === 4, "趋势卡头部应有 4 个指标按钮");
    expect($$('[data-role="v9-logs-table"] thead th').length === 9, "请求日志应固定 9 列");
    expect(txt('[data-role="v9-page-info"]') === "第 1 / 3 页", "分页文案应为 第 X / Y 页：" + txt('[data-role="v9-page-info"]'));
    ["v9-heatmap", "v9-heat-grid", "v9-settings-btn", "v9-submetrics"].forEach((r) => expect(!$('[data-role="' + r + '"]'), "v12 不应再有 " + r));
    expect(!$('[data-act="v9-more-metrics"]') && !$('[data-act="v9-settings-btn"]') && !$('[data-act="v9-range|24h"]'), "v12 不应再有 更多指标 / 设置 / 近 24 小时 入口");
    expect(!$('[data-role="v9-usage"] [data-v9-set="currency"]') && !$('[data-role="v9-usage"] [data-v9-set="chart"]') && !$('[data-role="v9-usage"] [data-v9-col]'), "不应再有 币种 / 图表样式 / 列勾选 设置控件");
    expect(txt('[data-role="v9-sync-line"]').startsWith("最近同步：") && txt('[data-role="v9-sync"]').includes("同步会话日志"), "工具栏应保留 最近同步 行 + 同步会话日志");
    expect(!!$('[data-role="v9-pricing-btn"]') && txt('[data-role="v9-pricing-btn"]') === "模型定价", "工具栏应保留 模型定价 入口");
    return "5 ranges / 5 KPI / 4 trend metrics / 9 cols / 第 X / Y 页 / no heatmap·settings·more-metrics·currency";
  });

  await check("v12 · G1：统一网关 › Agent 绑定：说明改为真实写入口径（apiFormat 归一化 · wire_api）+ 校验全部 toast", () => {
    nav("gateway");
    click('[data-act="nav|agent-binding"]');
    expect($$('[data-role="ag-row"]').length === 4, "Agent 绑定应仍为 4 行");
    const notice = $('[data-role="v12-ag-notice"]');
    expect(!!notice, "应有 v12 写入口径说明");
    const nt = notice.textContent.replace(/\s+/g, " ");
    expect(nt.includes("apiFormat") && nt.includes("anthropic") && nt.includes("openai-chat") && nt.includes("openai-responses") && nt.includes("wire_api"), "写入口径说明应覆盖 apiFormat / anthropic / openai-chat / openai-responses / wire_api：" + nt.slice(0, 80));
    expect(nt.includes("不补 /v1") && nt.includes("裸主机才补 /v1") && nt.includes("responses，其余 → chat"), "说明应写清 anthropic 不补 /v1 / 裸主机才补 /v1 / responses 其余 chat");
    expect(nt.includes("ANTHROPIC_BASE_URL") && nt.includes("ANTHROPIC_AUTH_TOKEN") && nt.includes("ANTHROPIC_MODEL") && nt.includes("baseURL / model") && nt.includes("base_url / api_key / model"), "说明应列出各 Agent 写入字段");
    expect(!nt.includes("Agent 专用 Key"), "旧说明（自动创建 Agent 专用 Key）应已下线");
    const vbtn = $('[data-role="v12-ag-verify"]');
    expect(!!vbtn && vbtn.textContent.includes("校验全部"), "应有 校验全部 按钮");
    expect($$('[data-role="ag-list"] > [data-role="v12-ag-verify"]').length === 1, "校验全部 应位于 Agent 绑定卡片内");
    const arr = JSON.parse(w.eval("JSON.stringify(AGENT_TARGETS.map((t) => agentState(t.id)))"));
    const bound = arr.filter((s) => s === "bound").length;
    const drift = arr.filter((s) => s === "drifted" || s === "drift").length;
    const unbound = arr.length - bound - drift;
    expect(arr.length === 4 && bound + drift + unbound === 4, "4 个 Agent 校验状态应可汇总：" + arr.join(","));
    clearToasts();
    click('[data-role="v12-ag-verify"]');
    expect(toastText().includes("校验完成：" + bound + " 个已生效 · " + drift + " 个漂移 · " + unbound + " 个未绑定"), "校验全部应 toast 汇总 已生效 / 漂移 / 未绑定：" + toastText());
    expect($$('[data-role="ag-row"]').length === 4 && txt('#view').includes("已绑定"), "校验后 Agent 绑定 4 行应保持渲染");
    return "notice apiFormat 口径（anthropic / openai-chat / openai-responses → wire_api）· verify all → " + bound + " 已生效 / " + drift + " 漂移 / " + unbound + " 未绑定";
  });

  await check("v12 · G2：统一网关 › 供应商：原型仍保留 76 条预设展示数据（真实后端 75 条顶层预设，见 spec）· 卡片 / 添加抽屉入口不变", () => {
    nav("gateway");
    click('[data-act="nav|providers"]');
    expect(w.eval("PROVIDER_PRESETS.length") === 76, "原型 PROVIDER_PRESETS 应保持 76 条展示数据（真实后端 providers_presets.rs 落 75 条顶层预设）");
    expect($$(".pv-card").length >= 1 && !!$('[data-act="pv-add"]'), "供应商视图应保留卡片与 添加供应商 入口");
    click('[data-act="pv-add"]');
    expect($$(".pv-preset").length === 78 && txt(".drawer").includes("厂商 44 / 聚合 25 / 本机 6 / 远程 1") && txt(".drawer").includes("76 条"), "添加供应商抽屉仍应为 76 预设 + 2 自定义 = 78 项");
    v9CloseDrawer();
    return "PROVIDER_PRESETS 76（原型展示数据）· 添加抽屉 78 项不变";
  });

  await check("v12 · X1：window.__v12 调试句柄（版本 · 会话 4 条 · 2 provider · 5 档范围 · 续跑命令 · 同步行）", () => {
    expect(w.eval("window.__v12.version") === "v12", "__v12.version 应为 v12");
    expect(w.eval("window.__v12.sessions.length") === 4, "S3 删除 1 条后 __v12.sessions 应为 4（实际 " + w.eval("window.__v12.sessions.length") + "）");
    expect(w.eval("window.__v12.providers.map((p) => p.providerId).join(',')") === "claude,codex", "__v12.providers 应为 claude / codex");
    expect(w.eval("window.__v12.ranges.map((r) => r.id).join(',')") === "today,7d,14d,30d,all", "__v12.ranges 应为 5 档");
    expect(w.eval("window.__v12.resumeCommand({ providerId: 'claude', sessionId: 'abc' })") === "claude --resume abc" && w.eval("window.__v12.resumeCommand({ providerId: 'codex', sessionId: 'abc' })") === "codex resume abc", "resumeCommand 应为 claude --resume / codex resume");
    expect(w.eval("window.__v12.syncLine()") === "最近同步：2026-12-18 14:32", "__v12.syncLine() 应为 最近同步：2026-12-18 14:32：" + w.eval("window.__v12.syncLine()"));
    expect(w.eval("window.__v12.syncTimeText()") === "2026-12-18 14:32", "__v12.syncTimeText() 应为 2026-12-18 14:32");
    return "__v12: 4 sessions · 2 providers · 5 ranges · resume cmds · sync line";
  });

  /* ======================================================================
       v13 新增：供应商 / Agent 绑定 迁入左侧功能栏（连接分组）+ 网关子导航 6 项
       ====================================================================== */
  await check("v13 · N1：侧栏「连接」分组 = 网关 / 供应商 / Agent 绑定 / 路由 · 两个独立页（页头 / 高亮 / 徽标 / 内容沿用）", () => {
    const conn = w.eval("JSON.stringify(window.__v13.connections())");
    expect(conn === JSON.stringify(["gateway", "providers", "agent-binding", "routing"]), "连接分组应为 网关 / 供应商 / Agent 绑定 / 路由：" + conn);
    const navs = $$("#sidebar .nav-item").map((e) => e.getAttribute("data-act"));
    expect(navs.includes("nav|providers") && navs.includes("nav|agent-binding") && navs.includes("nav|gateway") && navs.includes("nav|routing"), "侧栏应有 网关 / 供应商 / Agent 绑定 / 路由 四项：" + navs.join(","));
    const labels = $$("#sidebar .nav-item").map((e) => e.textContent.replace(/\s+/g, " ").trim());
    const iGw = labels.findIndex((t) => t.startsWith("网关")), iProv = labels.findIndex((t) => t.startsWith("供应商")), iAg = labels.findIndex((t) => t.startsWith("Agent 绑定")), iRt = labels.findIndex((t) => t.startsWith("路由"));
    expect(iGw >= 0 && iProv === iGw + 1 && iAg === iProv + 1 && iRt === iAg + 1, "侧栏顺序应为 网关 → 供应商 → Agent 绑定 → 路由：" + labels.join(" | "));
    // 供应商独立页
    click('[data-act="nav|providers"]');
    expect(txt("#view h1") === "供应商" && w.eval("window.__v13.getDest()") === "providers", "侧栏 供应商 应进入独立页（h1=供应商）");
    expect(!!$('[data-role="pv-summary"]') && $$("[data-provider]").length >= 1 && $$("[data-platform-provider]").length >= 1 && !!$('[data-role="pv-my"]') && !!$('[data-role="pv-platforms"]'), "供应商独立页应保留统计条 / 供应商卡 / 平台只读投影");
    expect(txt("#view .page-head .eyebrow").includes("连接") && !!$('#view .page-head [data-act="open-page-help"]') && txt("#view .page-head h1") === "供应商", "供应商页应有页头（连接 · 供应商）与 本页说明 入口");
    const pActive = $("#sidebar .nav-item.active");
    expect(!!pActive && pActive.getAttribute("data-act") === "nav|providers" && pActive.getAttribute("aria-current") === "page", "侧栏高亮应落在 供应商");
    const offNow = w.eval("state.providers.filter((p) => !p.enabled).length");
    const pBadge = $('#sidebar [data-act="nav|providers"] .nav-badge');
    expect((offNow === 0 && !pBadge) || (offNow > 0 && !!pBadge && pBadge.textContent.includes(offNow + " 停用")), "供应商侧栏徽标应显示停用数 " + offNow + "：" + (pBadge && pBadge.textContent));
    // Agent 绑定独立页
    click('[data-act="nav|agent-binding"]');
    expect(txt("#view h1") === "Agent 绑定" && w.eval("window.__v13.getDest()") === "agent-binding", "侧栏 Agent 绑定 应进入独立页（h1=Agent 绑定）");
    expect($$('[data-role="ag-row"]').length === 4 && !!$('[data-role="ag-list"]') && !!$('[data-role="v12-ag-verify"]') && !!$('[data-role="v12-ag-notice"]'), "Agent 绑定独立页应保留 4 行 / 校验全部 / v12 写入口径说明");
    expect(txt("#view .page-head .eyebrow").includes("连接") && !!$('#view .page-head [data-act="open-page-help"]') && txt("#view .page-head h1") === "Agent 绑定", "Agent 绑定页应有页头（连接 · Agent 绑定）与 本页说明 入口");
    const aActive = $("#sidebar .nav-item.active");
    expect(!!aActive && aActive.getAttribute("data-act") === "nav|agent-binding" && aActive.getAttribute("aria-current") === "page", "侧栏高亮应落在 Agent 绑定");
    const driftNow = w.eval("AGENT_TARGETS.filter((t) => { const s = agentState(t.id); return s === 'drifted' || s === 'drift'; }).length");
    const aBadge = $('#sidebar [data-act="nav|agent-binding"] .nav-badge');
    expect((driftNow === 0 && !aBadge) || (driftNow > 0 && !!aBadge && aBadge.textContent.includes(driftNow + " 漂移")), "Agent 绑定侧栏徽标应显示漂移数 " + driftNow + "：" + (aBadge && aBadge.textContent));
    expect(!$('[data-act^="gw-sub|u-prov"]') && !$('[data-act^="gw-sub|u-agents"]'), "页面上不应再有旧网关子导航入口");
    return "连接 4 项 · providers / agent-binding 独立页 · active + badges（" + offNow + " 停用 / " + driftNow + " 漂移）";
  });

  await check("v13 · N2：网关子导航 6 项（无 供应商 / Agent 绑定）· V7_GW_SECS 6 项 · 旧 gwSub 归一 · 旧动作跳独立页 · 快捷卡 / 脚注走侧栏", () => {
    click('[data-act="nav|gateway"]');
    const tabs = $$("#view .v7-gw-tabs .tab").map((e) => e.textContent.trim());
    expect(JSON.stringify(tabs) === JSON.stringify(["概览", "命名空间", "密钥", "模型目录", "账号池", "请求日志"]), "网关子导航应为 6 项：" + tabs.join(" / "));
    expect(w.eval("V7_GW_SECS.length") === 6 && w.eval("window.__v13.gatewayTabs().length") === 6, "V7_GW_SECS 应为 6 项");
    expect(!$('[data-act="gw-sub|u-prov"]') && !$('[data-act="gw-sub|u-agents"]'), "网关页不应再有 供应商 / Agent 绑定 子导航按钮");
    expect($$("#view .v7-gw-tabs .tab").every((b) => /gw-sub\|(u-ov|u-ns|u-keys|u-models|u-pool|logs)/.test(b.getAttribute("data-act") || "")), "剩余子导航应全部为 6 项合法 gw-sub");
    // 旧 gwSub 归一：直接设 state.gwSub = 'u-prov' / 'u-agents' 再渲染 → 回落到 概览
    w.eval("state.gwSub='u-prov'; render();");
    expect(w.eval("state.gwSub") === "u-ov" && txt("#view .v7-gw-tabs .tab.on") === "概览", "旧 gwSub=u-prov 应归一到 概览：" + w.eval("state.gwSub"));
    w.eval("state.gwSub='u-agents'; render();");
    expect(w.eval("state.gwSub") === "u-ov", "旧 gwSub=u-agents 应归一到 概览");
    // 兼容旧 data-act：handleAction('gw-sub','u-prov' / 'u-agents') → 进独立页
    w.eval("handleAction('gw-sub','u-prov')");
    expect(w.eval("state.dest") === "providers" && txt("#view h1") === "供应商", "旧动作 gw-sub|u-prov 应跳到供应商独立页");
    w.eval("handleAction('gw-sub','u-agents')");
    expect(w.eval("state.dest") === "agent-binding" && txt("#view h1") === "Agent 绑定", "旧动作 gw-sub|u-agents 应跳到 Agent 绑定独立页");
    // 网关概览供给侧快捷卡
    click('[data-act="nav|gateway"]');
    expect(!!$('[data-role="gw-quick-pv"]'), "网关概览应有供给侧快捷卡");
    const qacts = $$('[data-role="gw-quick-pv"] [data-act]').map((e) => e.getAttribute("data-act"));
    expect(JSON.stringify(qacts) === JSON.stringify(["nav|providers", "nav|agent-binding"]), "快捷卡两个入口应改为 nav|providers / nav|agent-binding：" + qacts.join(" / "));
    click('[data-role="gw-quick-pv"] [data-act="nav|agent-binding"]');
    expect(txt("#view h1") === "Agent 绑定" && $$('[data-role="ag-row"]').length === 4, "点快捷卡 Agent 绑定 应进入独立页");
    click('[data-act="nav|gateway"]');
    click('[data-role="gw-quick-pv"] [data-act="nav|providers"]');
    expect(txt("#view h1") === "供应商" && $$("[data-provider]").length >= 1, "点快捷卡 供应商 应进入独立页");
    // 供应商页脚注「去 Agent 绑定 →」同样走侧栏
    const foot = $$("#view [data-role='pv-platforms'] [data-act]").map((e) => e.getAttribute("data-act"));
    expect(foot.includes("nav|agent-binding") && !foot.some((a) => a.startsWith("gw-sub|")), "平台只读投影的「去 Agent 绑定 →」应改走 nav|agent-binding：" + foot.join(","));
    return "6 gateway tabs · legacy gwSub normalized · quick-card / footnote → sidebar";
  });

  await check("v13 · N3：命令面板：跳转到供应商 / 跳转到Agent 绑定（来自 NAV）+ 供应商 / Agent 绑定动作跳独立页", () => {
    click('[data-act="open-palette"]');
    typeInto("#palette-input", "供应商");
    const list = txt("#palette-list");
    expect(list.includes("跳转到供应商") && list.includes("添加供应商…") && list.includes("打开供应商列表"), "命令面板应有 跳转到供应商 / 添加供应商… / 打开供应商列表：" + list.slice(0, 120));
    expect(list.includes("供应商 · 供给端") && !list.includes("统一网关 · 供给端"), "供应商动作副标题应改为 供应商 · 供给端：" + list.slice(0, 200));
    click('[data-act="pal-run|0"]');
    expect(w.eval("state.dest") === "providers" && txt("#view h1") === "供应商" && !$(".drawer"), "「跳转到供应商」应进入供应商独立页");
    click('[data-act="open-palette"]');
    typeInto("#palette-input", "供应商");
    const items = $$("#palette-list .pal-item");
    const addIdx = items.findIndex((e) => e.textContent.includes("添加供应商…"));
    expect(addIdx >= 0, "应能找到 添加供应商…");
    items[addIdx].click();
    expect(w.eval("state.dest") === "providers" && txt("#view h1") === "供应商" && !!$(".drawer") && txt(".drawer .drawer-title") === "添加供应商 · 选择预设", "运行 添加供应商… 应停在供应商独立页并打开抽屉");
    click('[data-act="close-drawer"]');
    click('[data-act="open-palette"]');
    typeInto("#palette-input", "Agent 绑定");
    const agList = txt("#palette-list");
    expect(agList.includes("跳转到Agent 绑定") && agList.includes("打开 Agent 绑定") && agList.includes("Agent 绑定 · 需求端") && !agList.includes("统一网关 · 需求端"), "命令面板应有 跳转到Agent 绑定 / 打开 Agent 绑定（Agent 绑定 · 需求端）：" + agList.slice(0, 200));
    click('[data-act="pal-run|0"]');
    expect(w.eval("state.dest") === "agent-binding" && txt("#view h1") === "Agent 绑定", "「跳转到Agent 绑定」应进入 Agent 绑定独立页");
    click('[data-act="open-palette"]');
    typeInto("#palette-input", "Agent 绑定");
    const items2 = $$("#palette-list .pal-item");
    const openIdx = items2.findIndex((e) => e.textContent.includes("打开 Agent 绑定"));
    expect(openIdx >= 0, "应能找到 打开 Agent 绑定");
    items2[openIdx].click();
    expect(w.eval("state.dest") === "agent-binding" && txt("#view h1") === "Agent 绑定" && $$('[data-role="ag-row"]').length === 4, "运行 打开 Agent 绑定 应进入独立页");
    return "palette: NAV jump entries + action entries → independent pages";
  });

  await check("v13 · N4：本页说明：providers / agent-binding 各有「?」说明；gateway 说明改为 6 项并写明已迁侧栏；设计说明条目 26（置顶）", () => {
    click('[data-act="nav|providers"]');
    click('#view [data-act="open-page-help"]');
    const hp = txt(".drawer");
    expect(txt(".drawer .drawer-title").includes("本页说明") && txt(".drawer .drawer-title").includes("供应商"), "供应商页「?」应打开 本页说明 · 供应商：" + txt(".drawer .drawer-title"));
    expect(hp.includes("76 条") && hp.includes("平台账号池") && hp.includes("凭据存储"), "供应商本页说明应覆盖 预设 / 平台账号池 / 凭据：" + hp.slice(0, 80));
    click('[data-act="close-drawer"]');
    click('[data-act="nav|agent-binding"]');
    click('#view [data-act="open-page-help"]');
    const ha = txt(".drawer");
    expect(txt(".drawer .drawer-title").includes("本页说明") && txt(".drawer .drawer-title").includes("Agent 绑定"), "Agent 绑定页「?」应打开 本页说明 · Agent 绑定：" + txt(".drawer .drawer-title"));
    expect(ha.includes("Claude Code") && ha.includes("专用 Key") && ha.includes("漂移"), "Agent 绑定本页说明应覆盖 四个受管 Agent / 专用 Key / 漂移：" + ha.slice(0, 100));
    click('[data-act="close-drawer"]');
    click('[data-act="nav|gateway"]');
    click('#view [data-act="open-page-help"]');
    const hg = txt(".drawer");
    expect(hg.includes("6 项子视图") && hg.includes("左侧「连接」分组") && hg.includes("供应商") && hg.includes("Agent 绑定"), "网关本页说明应改为 6 项并写明 供应商 / Agent 绑定 迁到左侧「连接」：" + hg.slice(0, 120));
    click('[data-act="close-drawer"]');
    click('[data-act="open-design-notes"]');
    const d = txt(".drawer");
    expect(d.includes("26 · v13 供应商 / Agent 绑定迁入左侧功能栏") && d.includes("6 项") && d.includes("nav|providers") && d.includes("1 停用"), "设计说明应含 v13 条目 26：" + d.slice(0, 100));
    expect(d.includes("25 · v12 四 tab 真实口径 + Agent 会话"), "设计说明应保留 v12 条目 25");
    const dTxt = w.eval("document.querySelector('.drawer').textContent");
    expect(dTxt.indexOf("26 · v13 供应商") < dTxt.indexOf("25 · v12 四 tab 真实口径"), "条目 26 应置顶于 25 之前");
    click('[data-act="close-drawer"]');
    return "page help × 3 + design notes 26（置顶）· 25 保留";
  });

  await check("v13 · X：window.__v13 调试句柄（version / nav / gatewayTabs / getDest / rewriteActs）", () => {
    expect(w.eval("window.__v13.version") === "v13", "__v13.version 应为 v13");
    expect(JSON.stringify(w.eval("window.__v13.gatewayTabs().map((t) => t.label)")) === JSON.stringify(["概览", "命名空间", "密钥", "模型目录", "账号池", "请求日志"]), "__v13.gatewayTabs() 应为 6 项");
    const navGroups = JSON.parse(w.eval("JSON.stringify(window.__v13.nav())"));
    expect(navGroups.length === 4 && navGroups[0].label === "工作台" && navGroups[1].label === "连接", "nav() 应返回 4 组");
    expect(navGroups[1].items.map((i) => i.id).join(",") === "gateway,providers,agent-binding,routing", "连接 分组 items 应为 gateway,providers,agent-binding,routing");
    const rw = w.eval("window.__v13.rewriteActs('<button data-act=\"gw-sub|u-prov\"></button><button data-act=\"gw-sub|u-agents\"></button><button data-act=\"gw-sub|u-keys\"></button>')");
    expect(rw.includes('data-act="nav|providers"') && rw.includes('data-act="nav|agent-binding"') && rw.includes('data-act="gw-sub|u-keys"'), "rewriteActs 应只改写 u-prov / u-agents：" + rw);
    expect(typeof w.eval("window.__v13.getDest") === "function", "getDest 应为函数");
    return "__v13: 4 groups · 连接 4 items · 6 gateway tabs · rewriteActs";
  });

  /* ===================== v14 新增：C / G / P / A / U / S / X ===================== */
  await check("v14 · C1–C5：命令面板底部信息条 / 空态清空 / Esc 先清输入 / 焦点还原 / 添加供应商语义 / 本页说明抽屉 / 折叠侧栏 a11y / 版本行", () => {
    // C5 版本行（运行时）
    expect(txt("#sidebar .ver-row").includes("v15") && txt("#sidebar .ver-row").includes("交互深化"), "侧栏版本行应为 v15 · 交互深化：" + txt("#sidebar .ver-row"));
    expect(txt("#sidebar .brand").includes("v15"), "侧栏 brand 应显示 v15");

    // C1 打开面板：底部信息条 + 结果数 + 键盘提示
    click('[data-act="open-palette"]');
    expect(!$("#palette").hidden, "命令面板应打开");
    const foot = $('[data-role="palette-foot"]');
    expect(foot, "命令面板底部信息条 palette-foot 应存在");
    const pc = $('[data-role="palette-count"]');
    expect(pc && /^\d+ 项结果$/.test(pc.textContent.trim()), "结果数应为 N 项结果：" + (pc && pc.textContent));
    expect(foot.textContent.includes("↑↓") && foot.textContent.includes("Enter") && foot.textContent.includes("Esc"), "底部应含键盘提示");

    // C1 无结果空态 + 清空按钮（真实输入）
    typeInto("#palette-input", "zzz-no-match-v14-xyz");
    expect($('[data-role="palette-count"]').textContent.trim() === "0 项结果", "无结果时计数应为 0 项结果");
    const clearBtn = $('[data-role="palette-clear"]');
    expect(clearBtn, "无结果空态应出现 清空搜索 按钮");
    click('[data-role="palette-clear"]');
    expect($("#palette-input").value === "", "清空搜索应清空输入框");
    expect($('[data-role="palette-count"]').textContent.trim() !== "0 项结果", "清空后应恢复结果计数");
    expect(doc.activeElement === $("#palette-input"), "清空后焦点应回到输入框");

    // C1 Esc：有输入先清空、面板仍开；再按一次才关闭
    typeInto("#palette-input", "deepseek");
    expect($("#palette-input").value === "deepseek", "应已输入 deepseek");
    $("#palette-input").dispatchEvent(new w.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    expect($("#palette-input").value === "" && !$("#palette").hidden, "首次 Esc 应只清空输入且保持面板打开");
    $("#palette-input").dispatchEvent(new w.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    expect($("#palette").hidden === true, "输入为空时再按 Esc 应关闭面板");

    // C1 关闭后焦点还原到打开前元素
    const opener = $('#topbar [data-act="open-palette"]');
    opener.focus();
    click('[data-act="open-palette"]');
    expect(!$("#palette").hidden, "再次打开面板");
    $("#palette-input").dispatchEvent(new w.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    expect($("#palette").hidden === true && doc.activeElement === opener, "关闭后焦点应还原到打开前的按钮");

    // C2 「添加供应商…」保持 v13 N3 语义：跳供应商独立页并打开预设抽屉
    click('[data-act="open-palette"]');
    typeInto("#palette-input", "添加供应商");
    const addEntry = $$("#palette-list .pal-item").find((e) => e.textContent.includes("添加供应商"));
    expect(addEntry, "命令面板应能找到 添加供应商… 条目");
    addEntry.click();
    expect(w.eval("state.dest") === "providers" && txt("#view h1") === "供应商", "添加供应商应跳到供应商独立页");
    expect(!!$(".drawer") && txt(".drawer .drawer-title").includes("添加供应商"), "应打开添加供应商抽屉：" + txt(".drawer .drawer-title"));
    click('[data-act="close-drawer"]');

    // C3 本页说明抽屉：role=dialog / aria-modal / data-role
    nav("providers");
    click('#view [data-act="open-page-help"]');
    const helpDrawer = $(".drawer");
    expect(helpDrawer.getAttribute("role") === "dialog" && helpDrawer.getAttribute("aria-modal") === "true", "本页说明抽屉应有 role=dialog aria-modal=true");
    expect($('[data-role="page-help-drawer"]'), "本页说明抽屉应有 data-role=page-help-drawer");
    click('[data-act="close-drawer"]');

    // C4 折叠侧栏：toggle aria-expanded/label；nav-item title/aria-label 含徽标计数
    nav("gateway");
    click('[data-act="toggle-sidebar"]');
    let tgl = $('[data-act="toggle-sidebar"]');
    expect(tgl.getAttribute("aria-expanded") === "false" && tgl.getAttribute("aria-label").includes("展开"), "折叠后按钮应为 aria-expanded=false / 展开侧栏：" + tgl.getAttribute("aria-label"));
    const agNav = $('#sidebar .nav-item[data-act="nav|agent-binding"]');
    expect(agNav && agNav.getAttribute("title") && agNav.getAttribute("aria-label").includes("Agent 绑定"), "折叠态 Agent 绑定导航项应有 title/aria-label");
    if (agNav.querySelector(".nav-badge")) {
      expect(agNav.getAttribute("aria-label").includes("（") && agNav.getAttribute("aria-label").includes("漂移"), "含徽标时 aria-label 应带计数：" + agNav.getAttribute("aria-label"));
    }
    click('[data-act="toggle-sidebar"]');
    tgl = $('[data-act="toggle-sidebar"]');
    expect(tgl.getAttribute("aria-expanded") === "true" && tgl.getAttribute("aria-label").includes("折叠"), "展开后按钮应为 aria-expanded=true / 折叠侧栏");
    return "palette foot/clear/Esc/focus · add-provider semantics · page-help dialog · collapsed nav a11y · v14 version";
  });

  await check("v14 · G1–G2：网关账号池筛选条 / 搜索 / 状态 / 计数 / 清除 / 空态 / 滑动提示 / 首列粘性", () => {
    nav("gateway");
    gwSub("u-pool");
    const card = $('[data-role="pool-card"]');
    expect(card, "账号池卡片应存在");
    const bar = $('[data-role="v14-pool-filter"]');
    const input = $('[data-role="v14-pool-filter-input"]');
    const status = $('[data-role="v14-pool-filter-status"]');
    const count = $('[data-role="v14-pool-filter-count"]');
    const clear = $('[data-role="v14-pool-filter-clear"]');
    const hint = $('[data-role="v14-pool-scroll-hint"]');
    expect(bar && input && status && count && clear && hint, "筛选条 / 搜索 / 状态 / 计数 / 清除 / 滑动提示应齐全");
    expect(hint.textContent.includes("左右滑动"), "滑动提示文案应为 ← 左右滑动查看全部列 →");
    const total = $$("[data-pool]", card).length;
    expect(total > 0, "账号池应有账号行");
    expect(count.textContent.trim() === "显示 " + total + " / " + total + " 个账号", "初始计数应显示全部：" + count.textContent);

    // G1 搜索（真实 input）：用第一行账号 id 过滤，期望数按页面真实谓词（name/id 大小写不敏感）复算
    const firstId = $$("[data-pool]", card)[0].getAttribute("data-pool");
    typeInto('[data-role="v14-pool-filter-input"]', firstId);
    const expectedSearch = w.eval("(function(q){return Array.from(document.querySelectorAll('[data-role=\"pool-card\"] [data-pool]')).filter(function(r){var id=r.getAttribute('data-pool');var a=accts().find(function(x){return x.id===id;});var hay=((a&&a.name)||id+' '+id).toLowerCase();return hay.indexOf(q.toLowerCase())>=0;}).length;})(" + JSON.stringify(firstId) + ")");
    let vis = $$("[data-pool]", card).filter((r) => r.style.display !== "none").length;
    expect(expectedSearch >= 1 && vis === expectedSearch, "按账号 id 搜索可见行数应等于真实谓词期望 " + expectedSearch + "，实际 " + vis);
    expect(count.textContent.trim() === "显示 " + expectedSearch + " / " + total + " 个账号", "搜索计数应为 显示 " + expectedSearch + " / " + total + "：" + count.textContent);
    click('[data-role="v14-pool-filter-clear"]');
    expect(input.value === "" && status.value === "all", "清除应复位搜索框与状态下拉");
    vis = $$("[data-pool]", card).filter((r) => r.style.display !== "none").length;
    expect(vis === total && count.textContent.trim() === "显示 " + total + " / " + total + " 个账号", "清除后应恢复全部账号");

    // G1 状态筛选（真实 change）：可选用（必有行）+ 已排除（可为 0，逐行校验谓词）
    const visibleRows = () => $$("[data-pool]", card).filter((r) => r.style.display !== "none");
    setSelect('[data-role="v14-pool-filter-status"]', "available");
    let visRows = visibleRows();
    expect(visRows.length > 0, "可选用状态应有匹配行");
    expect(count.textContent.trim().startsWith("显示 " + visRows.length + " / "), "可选用计数应同步：" + count.textContent);
    setSelect('[data-role="v14-pool-filter-status"]', "excluded");
    visRows = visibleRows();
    expect(visRows.every((r) => w.eval("state.poolExcluded.has('" + r.getAttribute("data-pool") + "')")), "已排除筛选应只显示 poolExcluded 中的账号（可为 0 行）");
    expect(count.textContent.trim().startsWith("显示 " + visRows.length + " / "), "已排除计数应同步：" + count.textContent);
    setSelect('[data-role="v14-pool-filter-status"]', "all");

    // G2 0 结果空态 + 清除
    typeInto('[data-role="v14-pool-filter-input"]', "zzz-no-such-account-v14");
    const empty = $('[data-role="v14-pool-filter-empty"]');
    expect(empty && !empty.hidden, "0 结果应显示 v14-pool-filter-empty");
    expect(count.textContent.trim() === "显示 0 / " + total + " 个账号", "0 结果计数应为 显示 0 / " + total);
    click('[data-role="v14-pool-filter-clear"]');
    expect(!$('[data-role="v14-pool-filter-empty"]') || $('[data-role="v14-pool-filter-empty"]').hidden, "清除后空态应隐藏");

    // 池头保留、行数不删；sticky 首列 CSS 存在
    expect(!!card.querySelector("thead") && $$("[data-pool]", card).length === total, "筛选不应删除池头或池行");
    expect(dom.__source.includes(".v14-pool-card .tbl th:first-child") && dom.__source.includes("position:sticky"), "v14 样式应含账号池首列 sticky 规则");
    return "pool search/status/count/clear/empty · scroll hint · sticky first col · rows preserved";
  });

  await check("v14 · P1–P2：供应商预设计数 / 0 结果改自定义 / 表单必填进度与 aria-disabled", () => {
    nav("providers");
    click('[data-act="pv-add"]');
    expect(!!$(".drawer") && txt(".drawer .drawer-title").includes("选择预设"), "应打开添加供应商预设抽屉");
    const pc = $('[data-role="v14-pv-preset-count"]');
    expect(pc && /匹配 76 \/ 76 条预设/.test(pc.textContent.trim()), "默认应 匹配 76 / 76 条预设：" + (pc && pc.textContent));

    // P1 搜索实时计数
    typeInto("#pv-preset-search", "deepseek");
    const pc2 = $('[data-role="v14-pv-preset-count"]');
    expect(/匹配 \d+ \/ 76 条预设/.test(pc2.textContent.trim()) && !/匹配 76 \/ 76/.test(pc2.textContent.trim()), "搜索后匹配数应变化：" + pc2.textContent);

    // P1 0 结果空态 + 改为自定义供应商
    typeInto("#pv-preset-search", "zzz-no-preset-v14");
    const customBtn = $('[data-role="v14-pv-preset-custom"]');
    expect(customBtn, "0 结果应出现 改为自定义供应商 按钮");
    click('[data-role="v14-pv-preset-custom"]');
    expect(!!$('[data-pv-field="name"]'), "点击后应进入自定义供应商表单");

    // P2 初始表单：进度 / 缺失原因 / 保存 aria-disabled
    const prog = $('[data-role="v14-pv-form-progress"]');
    const block = $('[data-role="v14-pv-form-block-reason"]');
    const save = $('.drawer [data-act="pv-save"]');
    expect(prog && /必填项 \d+ \/ 3 已填完/.test(prog.textContent.trim()), "初始自定义表单进度应为 X / 3：" + (prog && prog.textContent));
    expect(block && block.textContent.includes("显示名"), "阻断原因应列出缺失字段：" + (block && block.textContent));
    expect(save.getAttribute("aria-disabled") === "true", "未填完时保存按钮应 aria-disabled=true");

    // P2 真实输入填完 → 进度 3/3、aria-disabled=false
    typeInto('[data-pv-field="name"]', "V14 测试供应商");
    typeInto('[data-pv-field="id"]', "v14-test-provider");
    typeInto('[data-pv-field="chatBaseUrl"]', "https://api.example.com/v1");
    const prog2 = $('[data-role="v14-pv-form-progress"]');
    const save2 = $('.drawer [data-act="pv-save"]');
    expect(/必填项 3 \/ 3 已填完/.test(prog2.textContent.trim()), "填完后进度应为 3 / 3：" + prog2.textContent);
    expect(save2.getAttribute("aria-disabled") === "false", "填完后保存按钮应 aria-disabled=false");
    expect($('[data-role="v14-pv-form-block-reason"]').textContent.includes("可保存"), "完成后阻断原因应变为可保存");
    click('[data-act="close-drawer"]');
    return "preset count 76 denominator · empty→custom · form progress 3/3 · aria-disabled";
  });

  await check("v14 · A1–A2：Agent 绑定空态三步 + 目标预览 + 行内表单 aria-required/缺失/阻断/aria-disabled", () => {
    nav("agent-binding");
    expect($$('[data-role="ag-row"]').length === 4, "默认应有 4 行 Agent 绑定");

    // A1 临时空态
    w.eval("window.__v14.previewBindingsEmpty(true)");
    expect($('[data-role="v14-ag-empty-steps"]'), "空态三步容器应存在");
    expect($$('[data-role="v14-ag-empty-steps"] li').length === 3, "空态应有 3 个步骤");
    expect($('[data-role="v14-ag-empty-add-btn"]'), "空态应有主按钮 添加 Agent 绑定");
    const tg = $('[data-role="v14-ag-target-preview-toggle"]');
    const preview = $('[data-role="v14-ag-target-preview"]');
    expect(tg && preview && preview.hidden === true, "目标预览默认应折叠");
    click('[data-role="v14-ag-target-preview-toggle"]');
    expect(preview.hidden === false && tg.getAttribute("aria-expanded") === "true", "点击预览开关应展开目标预览");
    click('[data-role="v14-ag-empty-add-btn"]');
    expect($$('[data-role="ag-row"]').length === 4 && !$('[data-role="v14-ag-empty-steps"]'), "主按钮应恢复 4 行真实列表");
    w.eval("window.__v14.previewBindingsEmpty(false)");

    // A2 行内绑定表单（取一个已绑定行，清空供应商制造缺失，再恢复）
    // 选「供应商 + 模型」均已选的行：部分供应商（如 ollama-2）无模型列表，恢复后仍合法缺模型，不适合做清空/恢复闭环
    const boundRow = $$('[data-role="ag-row"]').find((r) => {
      const p = r.querySelector("[data-agent-provider]");
      const m = r.querySelector("[data-agent-model]");
      return p && p.value && m && m.value;
    });
    expect(boundRow, "应至少有一个供应商+模型均已选的绑定行用于 A2 操作");
    const aid = boundRow.getAttribute("data-agent");
    const prov = boundRow.querySelector("[data-agent-provider]");
    const orig = prov.value;
    expect(prov.getAttribute("aria-required") === "true" && boundRow.querySelector("[data-agent-model]").getAttribute("aria-required") === "true", "供应商 / 模型下拉应 aria-required=true");
    expect(boundRow.querySelector('[data-role="v14-ag-form-target"]'), "应有目标 Agent 标记");
    setSelect('[data-role="ag-row"][data-agent="' + aid + '"] [data-agent-provider]', "");
    let r2 = $('[data-role="ag-row"][data-agent="' + aid + '"]');
    expect(r2.querySelector('[data-role="v14-ag-form-missing"]').textContent.includes("供应商"), "清空供应商后缺失列表应含 供应商：" + r2.querySelector('[data-role="v14-ag-form-missing"]').textContent);
    const apply = r2.querySelector('[data-act^="ag-apply"]');
    expect(apply.getAttribute("aria-disabled") === "true" || apply.disabled === true, "缺供应商时应用按钮应禁用（aria-disabled 或原生 disabled）");
    expect(r2.querySelector('[data-role="v14-ag-form-block-reason"]').textContent.length > 0, "底部阻断原因应可见");
    setSelect('[data-role="ag-row"][data-agent="' + aid + '"] [data-agent-provider]', orig);
    r2 = $('[data-role="ag-row"][data-agent="' + aid + '"]');
    expect(r2.querySelector('[data-role="v14-ag-form-missing"]').hidden === true, "恢复供应商后缺失提示应清空");
    return "empty 3 steps + target preview + add restore · inline aria-required/missing/block/aria-disabled";
  });

  await check("v14 · U1–U2：用量日志筛选汇总 / 清除 / 空态清除状态筛选 / 日志行 Enter 详情", () => {
    nav("quota");
    if (!$('[data-role="v9-logs-table"]')) click('[data-act="v9-dtab|logs"]');
    expect(!$('[data-role="v14-usage-log-filter-summary"]') || $('[data-role="v14-usage-log-filter-summary"]').hidden, "无筛选时不应显示汇总条");

    // U1 状态筛选 → 汇总 + 清除
    setSelect('[data-role="v9-status-filter"]', "err");
    let sum = $('[data-role="v14-usage-log-filter-summary"]');
    expect(sum && !sum.hidden && sum.textContent.includes("状态"), "状态筛选激活时应显示汇总条：" + (sum && sum.textContent));
    click('[data-role="v14-usage-log-clear-filter"]');
    expect(!$('[data-role="v14-usage-log-filter-summary"]') || $('[data-role="v14-usage-log-filter-summary"]').hidden, "清除全部筛选后汇总应消失");
    expect($('[data-role="v9-status-filter"]').value === "all", "状态下拉应复位为 all");

    // U1 空态：遍历 状态 × 应用 chip 构造 0 行组合，出现「清除状态筛选」
    let foundEmpty = false;
    const chipActs = () => $$('[data-act^="v10-agent|"]').map((c) => c.getAttribute("data-act"));
    outer:
    for (const st of ["err", "ok"]) {
      setSelect('[data-role="v9-status-filter"]', st);
      for (const act of chipActs()) {
        click('[data-act="' + act + '"]');
        if ($('[data-role="v14-usage-log-clear-status"]')) { foundEmpty = true; break outer; }
      }
    }
    expect(foundEmpty, "应能构造状态筛选空态并出现清除状态筛选按钮");
    click('[data-role="v14-usage-log-clear-status"]');
    expect($('[data-role="v9-status-filter"]').value === "all", "空态清除应复位状态筛选");
    click('[data-act="v10-agent|all"]');

    // U2 日志行 tabindex + Enter 打开详情
    const row = $(".v9-log-row");
    expect(row && row.getAttribute("tabindex") === "0", "日志行应可聚焦 tabindex=0");
    row.dispatchEvent(new w.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    expect(w.eval("state.drawer && state.drawer.type") === "v9-req", "Enter 应打开请求详情抽屉");
    click('[data-act="close-drawer"]');
    return "filter summary + clear · empty status clear · row Enter → v9-req drawer";
  });

  await check("v14 · S1–S2：Agent 会话结果计数 / 搜索清除 / Esc 清空 / 空态清除", () => {
    nav("sessions");
    if (w.eval("window.__v12.getTab()") !== "agent") click('[data-role="v12-session-tab-agent"]');
    const total = w.eval("window.__v14.sessionsCount().total");
    const cnt = $('[data-role="v14-sessions-result-count"]');
    expect(cnt && new RegExp("^\\d+ / " + total + " 条会话$").test(cnt.textContent.trim()), "计数应为 N / " + total + " 条会话：" + (cnt && cnt.textContent));

    // S1 搜索 → 清除按钮 → 点击清空
    typeInto("#v12-as-search", "workbuddy");
    expect($('[data-role="v14-sessions-search-clear"]'), "有搜索词时应显示清除按钮");
    click('[data-role="v14-sessions-search-clear"]');
    expect($("#v12-as-search").value === "" && !$('[data-role="v14-sessions-search-clear"]'), "点击清除应清空输入并移除按钮");

    // S1 Esc 清空
    typeInto("#v12-as-search", "codex");
    $("#v12-as-search").dispatchEvent(new w.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    expect($("#v12-as-search").value === "", "Esc 应清空会话搜索");

    // S2 空态清除搜索与筛选
    typeInto("#v12-as-search", "zzz-no-session-v14");
    const emptyClear = $('[data-role="v14-sessions-empty-clear"]');
    expect(emptyClear, "无匹配空态应显示 清除搜索与筛选");
    click('[data-role="v14-sessions-empty-clear"]');
    expect($("#v12-as-search").value === "" && $$(".v12-as-item").length === total, "空态清除后应恢复 " + total + " 条会话");
    return "result count N/M · search clear + Esc · empty clear";
  });

  await check("v14 · X：window.__v14 句柄（version / previewBindingsEmpty / poolFilter / pvProgress / usageFilters / sessionsCount）", () => {
    nav("agent-binding");
    expect(w.eval("window.__v14.version") === "v14", "__v14.version 应为 v14");
    expect(typeof w.eval("window.__v14.previewBindingsEmpty") === "function", "previewBindingsEmpty 应为函数");
    expect(w.eval("window.__v14.previewBindingsEmpty(true)") === true, "可临时切到绑定空态");
    expect(!!$('[data-role="v14-ag-empty-steps"]'), "空态下应渲染三步引导");
    expect(w.eval("window.__v14.previewBindingsEmpty(false)") === false, "可复原为默认列表");
    expect($$('[data-role="ag-row"]').length === 4, "复原后仍为 4 行绑定（不破坏 v13 断言）");
    const pf = JSON.parse(w.eval("JSON.stringify(window.__v14.poolFilter())"));
    expect("q" in pf && "status" in pf, "poolFilter 应返回 q/status");
    const uf = JSON.parse(w.eval("JSON.stringify(window.__v14.usageFilters())"));
    expect("status" in uf && "agent" in uf && "provider" in uf && "model" in uf, "usageFilters 应返回四类筛选");
    const sc = JSON.parse(w.eval("JSON.stringify(window.__v14.sessionsCount())"));
    expect(typeof sc.filtered === "number" && typeof sc.total === "number", "sessionsCount 应返回 filtered/total");
    expect(typeof w.eval("window.__v14.pvProgress") === "function", "pvProgress 应为函数");
    return "__v14 version + preview toggle + filter/count helpers";
  });

  /* ===================== v15 新增：V15-01 … V15-14（v20 交互深化） ===================== */
  const v15Key = (target, k, opts) => target.dispatchEvent(new w.KeyboardEvent("keydown", Object.assign({ key: k, bubbles: true, cancelable: true }, opts || {})));
  const v15Sleep = (ms) => sleep(ms);

  await check("V15-01 · 句柄 / 样式层 / skip link / main 锚点 / toast aria-live", () => {
    w.eval("window.__v15.reset()");
    expect(w.eval("window.__v15.version") === "v15", "__v15.version 应为 v15");
    expect(w.eval("window.__v15.agTargetCount()") === 14, "Combobox 目标应为 14 个：" + w.eval("window.__v15.agTargetCount()"));
    expect(dom.__source.includes('<style id="v15-style">') && dom.__source.includes('<script id="v15-layer">'), "v15 style/layer 应内联");
    expect(dom.__source.includes("V15_DESIGN_ENTRY") && dom.__source.includes("28 · v15"), "设计说明条目 28 应存在");
    const skip = $(".v15-skip-link");
    expect(skip && skip.getAttribute("href") === "#main-content" && skip.textContent.includes("跳到主内容"), "skip link 应指向 #main-content");
    expect($("#main-content") && $("#main-content").getAttribute("tabindex") === "-1", "main 应带 id=main-content 与 tabindex=-1");
    expect($("#toasts").getAttribute("aria-live") === "polite" && $("#toasts").getAttribute("role") === "status", "toast 容器应 aria-live=polite + role=status");
    return "version/14 targets/skip/main/toast";
  });

  await check("V15-02 · 模态打开时禁 ⌘K 叠开 + 背景滚动锁 + 干净抽屉可关", () => {
    if (!$("#palette").hidden) click('[data-act="close-palette"]');
    nav("agent-binding");
    w.eval("window.__v15.openAgBinding()");
    expect(!!$(".drawer") && w.eval("window.__v15.modalOpen()") === true, "绑定抽屉应打开且模态栈非空");
    expect(w.eval("window.__v15.topLayerKind()") === "drawer", "栈顶应为 drawer");
    expect(doc.body.classList.contains("v15-modal-open"), "抽屉打开时 body 应加滚动锁 class");
    v15Key(doc, "k", { metaKey: true });
    expect($("#palette").hidden === true, "模态打开时 ⌘K 不得叠开命令面板");
    click('.drawer [data-act="close-drawer"]');
    expect(!$(".drawer"), "干净草稿抽屉应可正常关闭");
    expect(!doc.body.classList.contains("v15-modal-open"), "关闭后滚动锁应解除");
    return "⌘K blocked · scroll lock · clean close";
  });

  await check("V15-03 · 统一焦点陷阱 / Esc 关闭 / 关闭还焦", () => {
    nav("agent-binding");
    const agNewBtn = $('[data-role="v15-ag-new-btn"]');
    agNewBtn.focus();
    click('[data-role="v15-ag-new-btn"]');
    expect(!!$(".drawer"), "应通过页面按钮打开绑定抽屉");
    const first = $(".drawer .drawer-head .icon-btn");
    first.focus();
    v15Key(first, "Tab", { shiftKey: true });
    expect(doc.activeElement === $('[data-role="v15-ag-save"]'), "Shift+Tab 从首项应环到末项（保存按钮）");
    v15Key(doc.activeElement, "Tab");
    expect(doc.activeElement === first, "Tab 从末项应环回首项（关闭按钮）");
    v15Key(doc.activeElement, "Escape");
    expect(!$(".drawer"), "Esc 应关闭干净抽屉");
    expect(doc.activeElement === $('[data-role="v15-ag-new-btn"]'), "关闭后焦点应归还触发按钮");
    return "Tab wrap · Esc close · focus restore";
  });

  await check("V15-04 · 未保存改动离开确认（绑定草稿 + 供应商表单）", () => {
    // ag 草稿 dirty
    nav("agent-binding");
    click('[data-role="v15-ag-new-btn"]');
    typeInto("#v15-ag-note", "保留的备注");
    click('.drawer [data-act="close-drawer"]');
    expect(!!$('[data-v15-overlay="discard"]') && w.eval("window.__v15.discardOpen()") === true, "dirty 绑定草稿关闭应弹放弃确认");
    expect($('[data-v15-overlay="discard"]').getAttribute("role") === "alertdialog", "未保存离开确认应使用 role=alertdialog（对齐应用 DiscardConfirm；v20 验收 B8）");
    expect($('[data-v15-overlay="discard"]').textContent.includes("绑定草稿"), "确认文案应说明绑定草稿");
    click('[data-role="v15-discard-keep"]');
    expect(!$('[data-v15-overlay="discard"]') && !!$(".drawer"), "继续编辑应关闭确认并保留抽屉");
    expect(w.eval("window.__v15.agDraft().note") === "保留的备注", "继续编辑不得丢失草稿");
    click('.drawer [data-act="close-drawer"]');
    click('[data-role="v15-discard-discard"]');
    expect(!$(".drawer") && w.eval("window.__v15.agDraft().target") === "", "放弃修改应关抽屉并清空草稿");

    // pv 供应商表单 dirty
    nav("providers");
    click('[data-act="pv-add"]');
    expect(!!$(".drawer") && txt(".drawer .drawer-title").includes("选择预设"), "应打开供应商预设步");
    typeInto("#pv-preset-search", "zzz-no-preset-v15");
    expect(!!$('[data-role="v14-pv-preset-custom"]'), "预设搜索无结果时应出现自定义入口");
    click('[data-role="v14-pv-preset-custom"]');
    expect(!!$('[data-pv-field="name"]'), "应进入自定义表单步");
    typeInto('[data-pv-field="name"]', "V15 未保存供应商");
    typeInto('[data-pv-field="id"]', "v15-dirty-provider");
    typeInto('[data-pv-field="chatBaseUrl"]', "https://api.example.com/v1");
    click('.drawer [data-act="close-drawer"]');
    expect(!!$('[data-v15-overlay="discard"]') && $('[data-v15-overlay="discard"]').textContent.includes("供应商修改"), "dirty 供应商表单关闭应弹确认");
    click('[data-role="v15-discard-discard"]');
    expect(!$(".drawer") && w.eval("state.pv === null"), "放弃后应关闭抽屉并清空 state.pv");
    return "ag + pv dirty guard · keep/discard";
  });

  await check("V15-05 · 账号池 loading/error/forbidden 三态 + 禁用账号确认抽屉", async () => {
    nav("gateway");
    gwSub("u-pool");
    let card = $('[data-role="pool-card"]');
    expect(!!card && !!$('[data-role="v15-pool-state-bar"]', card), "账号池卡应注入演示状态条");
    const readyCount = () => $$('[data-role="v15-pool-disable-btn"]').length;
    expect(readyCount() >= 1, "正常态每行应出现禁用按钮");

    click('[data-role="v15-pool-state-btn"][data-state="loading"]');
    card = $('[data-role="pool-card"]');
    expect(!!$('[data-role="v15-pool-loading"]') && $('[data-role="v15-pool-loading"]').getAttribute("aria-busy") === "true", "加载态应有 aria-busy 骨架");
    expect(card.querySelector(".tbl-wrap").hidden === true, "加载态应隐藏表格");

    click('[data-role="v15-pool-state-btn"][data-state="error"]');
    const errPanel = $('[data-role="v15-pool-error"]');
    expect(!!errPanel && errPanel.getAttribute("role") === "alert", "失败态应有 role=alert 面板");
    click('[data-role="v15-pool-retry"]');
    expect(!!$('[data-role="v15-pool-loading"]'), "点重试应先进入 loading");
    await v15Sleep(650);
    expect(!$('[data-role="v15-pool-state-panel"]') && readyCount() >= 1, "重试成功应回到正常态并恢复禁用按钮");

    click('[data-role="v15-pool-state-btn"][data-state="forbidden"]');
    const fb = $('[data-role="v15-pool-forbidden"]');
    expect(!!fb && fb.textContent.includes("无权限"), "无权限态应给文字说明");
    expect(!$('[data-role="v15-pool-state-panel"] [data-act^="v15-pool-disable"]'), "无权限态不得提供写操作按钮");
    click('[data-role="v15-pool-state-btn"][data-state="ready"]');

    // 禁用抽屉：取消不记账
    const firstBtn = $('[data-role="v15-pool-disable-btn"]');
    const firstId = firstBtn.getAttribute("data-act").split("|")[1];
    firstBtn.click();
    expect(!!$('[data-v15-drawer="pool-disable"]') && txt('[data-v15-drawer="pool-disable"] .drawer-title').includes("禁用账号"), "应打开禁用确认抽屉");
    click('.drawer-foot [data-act="close-drawer"]');
    expect(!$(".drawer") && w.eval("window.__v15.poolDisableCalls().length") === 0, "取消禁用不得记录调用");

    // 确认才写 poolExcluded
    $('[data-role="v15-pool-disable-btn"]').click();
    click('[data-role="v15-pool-disable-confirm-btn"]');
    expect(w.eval("window.__v15.poolDisableCalls().length") === 1, "确认后应记录一次禁用调用");
    expect(w.eval("window.__v15.poolDisableCalls()[0]") === firstId, "记录的账号 id 应正确");
    expect(toastText().includes("移出账号池"), "确认后应 toast 说明移出账号池");
    expect(w.eval("state.poolExcluded.has('" + firstId + "')") === true, "确认后应加入 poolExcluded");
    w.eval("state.poolExcluded.delete('" + firstId + "')");
    return "loading/error/forbidden · disable drawer cancel/confirm";
  });

  await check("V15-06 · Agent 绑定目标可搜索 Combobox（14 目标 / 键盘 / 过滤 / 空态 / 禁用）", () => {
    nav("agent-binding");
    click('[data-role="v15-ag-new-btn"]');
    const freshInput = () => $("#v15-ag-target-input");
    let input = freshInput();
    input.focus();
    input = freshInput();
    expect($$("#v15-ag-target-listbox [role=option]").length === 14, "应列出 14 个目标");
    expect($$("#v15-ag-target-listbox [aria-disabled='true']").length === 10, "10 个仅用量目标应 aria-disabled");
    expect(input.getAttribute("role") === "combobox" && input.getAttribute("aria-expanded") === "true" && input.getAttribute("aria-controls") === "v15-ag-target-listbox", "combobox ARIA 契约应完整");

    typeInto("#v15-ag-target-input", "code");
    input = freshInput();
    const filtered = $$("#v15-ag-target-listbox [role=option]");
    expect(filtered.length >= 1 && filtered.length <= 14 && !$('[data-role="v15-ag-target-empty"]'), "过滤应收敛结果且无空态");
    click('[data-act="v15-ag-target-clear"]');
    input = freshInput();
    expect($$("#v15-ag-target-listbox [role=option]").length === 14, "清除搜索应恢复 14 项");

    input.focus();
    input = freshInput();
    v15Key(input, "ArrowDown");
    input = freshInput();
    expect(!!input.getAttribute("aria-activedescendant"), "ArrowDown 应设置 aria-activedescendant");
    v15Key(input, "Enter");
    input = freshInput();
    expect(!!w.eval("window.__v15.agDraft().target") && w.eval("window.__v15.comboboxOpen()") === false, "Enter 应选中并收起列表");

    click('[data-act="v15-ag-target-clear"]');
    input = freshInput();
    input.focus();
    input = freshInput();
    const disabledOpt = $('[data-v15-opt="kimi"]');
    expect(disabledOpt.getAttribute("aria-disabled") === "true", "kimi 应为不可选目标");
    disabledOpt.click();
    expect(w.eval("window.__v15.agDraft().target") === "", "点击不可选目标不得写入草稿");
    v15Key(input, "Escape");
    expect(w.eval("window.__v15.comboboxOpen()") === false, "Esc 应收起 Combobox 列表");
    w.eval("window.__v15.reset()");
    return "14 targets · 10 disabled · filter/clear · keyboard · empty";
  });

  await check("V15-07 · 绑定内原地嵌套添加供应商不丢表单", () => {
    nav("agent-binding");
    w.eval("window.__v15.openAgBinding()");
    w.eval("window.__v15.selectTarget('claude')");
    w.eval("window.__v15.setAgDraft({note:'嵌套保留备注'})");
    w.eval("(function(){const p=state.providers[0]; window.__v15.setAgDraft({providerId:p.id});})()");
    click('[data-role="v15-ag-add-provider-btn"]');
    expect(!!$('[data-v15-overlay="nested-pv"]'), "应打开嵌套供应商浮层");
    fill("#v15-np-name", "V15 嵌套供应商");
    fill("#v15-np-id", "v15-np-demo");
    fill("#v15-np-url", "https://nested.example.com/v1");
    click('[data-act="v15-np-save"]');
    expect(!$('[data-v15-overlay="nested-pv"]'), "保存后嵌套浮层应关闭");
    expect(w.eval("state.providers.some(p=>p.id==='v15-np-demo')") === true, "新供应商应写入供应商列表");
    const draft = w.eval("JSON.stringify(window.__v15.agDraft())");
    expect(draft.includes("claude") && draft.includes("嵌套保留备注") && draft.includes("v15-np-demo"), "绑定草稿目标/备注/新供应商应全部保留：" + draft);

    // 校验失败内联错误 + 取消
    click('[data-role="v15-ag-add-provider-btn"]');
    click('[data-act="v15-np-save"]');
    expect(!!$('[data-role="v15-np-error"]'), "空表单保存应显示嵌套错误摘要");
    click('[data-act="v15-np-cancel"]');
    expect(!$('[data-v15-overlay="nested-pv"]'), "取消应关闭嵌套浮层");
    w.eval("window.__v15.reset()");
    return "nested add preserves draft · validation · cancel";
  });

  await check("V15-08 · 请求明细失败重试（loading → 成功，不丢明细）", async () => {
    w.eval("window.__v15.setReqFail(true)");
    const rid = w.eval("window.__v15.openFailedReq()");
    expect(!!rid, "应能打开一条失败请求明细");
    const box = $('[data-role="v15-req-retry-box"]');
    expect(!!box && box.getAttribute("data-req") === rid, "失败抽屉应注入重试条");
    click('[data-role="v15-req-retry"]');
    const busyBtn = $('[data-role="v15-req-retry-box"] button[aria-busy="true"]');
    expect(!!busyBtn && busyBtn.disabled === true, "重试中按钮应 disabled + aria-busy");
    await v15Sleep(650);
    expect(w.eval("window.__v15.reqRetryState('" + rid + "')") === "ok", "重试完成状态应为 ok");
    expect($('[data-role="v15-req-retry-state"]').textContent.includes("成功"), "应显示成功状态文字");
    expect(!!$('[data-role="v9-req-error"]'), "重试后原始错误明细仍保留");
    click('.drawer [data-act="close-drawer"]');
    w.eval("window.__v15.setReqFail(false)");
    w.eval("window.__v15.reset()");
    return "retry loading → ok · error preserved";
  });

  await check("V15-09 · Agent 会话删除确认抽屉（取消不删 / 确认才删）", () => {
    nav("sessions");
    if (w.eval("window.__v12.getTab()") !== "agent") click('[data-role="v12-session-tab-agent"]');
    const before = w.eval("window.__v12.sessions.length");
    w.eval("state.v12.asSelected = V12_AS_SESSIONS[0].sessionId; render();");
    expect(!!$('[data-role="v15-as-delete-drawer-btn"]'), "阅读器应注入抽屉式删除入口");
    click('[data-role="v15-as-delete-drawer-btn"]');
    expect(!!$('[data-v15-drawer="session-delete"]') && txt('[data-v15-drawer="session-delete"] .drawer-title').includes("删除会话"), "应打开会话删除确认抽屉");
    expect($('[data-v15-drawer="session-delete"]').textContent.includes("不可恢复"), "应说明不可恢复后果");
    click('.drawer-foot [data-act="close-drawer"]');
    expect(!$(".drawer") && w.eval("window.__v12.sessions.length") === before, "取消不得删除会话");

    click('[data-role="v15-as-delete-drawer-btn"]');
    click('[data-role="v15-as-delete-confirm-btn"]');
    expect(!$(".drawer") && w.eval("window.__v12.sessions.length") === before - 1, "确认后应删除一条会话");
    expect(toastText().includes("已删除会话"), "确认删除应 toast");
    w.eval("window.__v15.reset()");
    return "session delete drawer cancel/confirm";
  });

  await check("V15-10 · 错误摘要可聚焦 + aria-describedby + 提交失败聚焦首错", async () => {
    nav("agent-binding");
    w.eval("window.__v15.openAgBinding()");
    click('[data-role="v15-ag-save"]');
    await v15Sleep(30);
    const summary = $('[data-role="v15-ag-error-summary"]');
    expect(!!summary && summary.getAttribute("role") === "alert" && summary.getAttribute("tabindex") === "-1", "错误摘要应为可聚焦 role=alert");
    expect(doc.activeElement === summary, "提交失败应聚焦错误摘要");
    const target = $("#v15-ag-target-input");
    expect(target.getAttribute("aria-invalid") === "true" && target.getAttribute("aria-describedby").includes("v15-ag-err-target"), "目标字段应 aria-invalid + aria-describedby");
    click('[data-v15-error-link="target"]');
    const targetAfter = $("#v15-ag-target-input");
    expect(doc.activeElement === targetAfter, "点摘要链接应聚焦对应字段");

    w.eval("window.__v15.selectTarget('claude')");
    click('[data-role="v15-ag-save"]');
    await v15Sleep(30);
    expect(!!$('[data-role="v15-ag-error-summary"]') && $('[data-role="v15-ag-error-summary"]').textContent.includes("供应商"), "缺供应商/模型时摘要应列出");
    expect(doc.activeElement === $('[data-role="v15-ag-error-summary"]'), "再次失败仍应聚焦摘要");
    w.eval("window.__v15.reset()");
    return "focusable summary · aria · first-error focus";
  });

  await check("V15-11 · 绑定保存按钮不预禁用（仅 submitting 禁用 + aria-busy）", async () => {
    nav("agent-binding");
    w.eval("window.__v15.openAgBinding()");
    const save = $('[data-role="v15-ag-save"]');
    expect(save.disabled === false && save.getAttribute("aria-disabled") !== "true", "初始保存按钮不得预禁用");
    w.eval("window.__v15.selectTarget('claude')");
    w.eval("(function(){const p=state.providers.find(x=>x.models&&x.models.length)||state.providers[0]; window.__v15.setAgDraft({providerId:p.id, model:(p.models&&p.models[0])||'demo-model'});})()");
    click('[data-role="v15-ag-save"]');
    const saveBusy = $('[data-role="v15-ag-save"]');
    expect(!!saveBusy && saveBusy.disabled === true && saveBusy.getAttribute("aria-busy") === "true", "提交中才禁用并 aria-busy");
    await v15Sleep(600);
    expect(!$(".drawer") && toastText().includes("已保存"), "提交完成应关抽屉并 toast");
    w.eval("window.__v15.reset()");
    return "no pre-disable · submitting only";
  });

  await check("V15-12 · 全局无障碍地基：skip / focus-visible / z-index 表 / tabular / 换行 / 28px / reduced-motion", () => {
    const src = dom.__source;
    expect(src.includes(".v15-skip-link") && src.includes(":focus-visible"), "应有 skip link 与全局 focus-visible");
    ["--v15-z-sticky: 5", "--v15-z-topbar: 30", "--v15-z-popover: 50", "--v15-z-drawer: 60", "--v15-z-drawer-nested: 80", "--v15-z-toast: 90", "--v15-z-skip: 200"].forEach((tok) => {
      expect(src.includes(tok), "z-index 层级表缺少 " + tok);
    });
    expect(src.includes("tabular-nums"), "数字列应使用 tabular-nums");
    expect(src.includes("overflow-wrap: anywhere"), "长 token 应允许换行");
    expect(src.includes("min-height: 28px"), "桌面热区应取 28px");
    expect(src.includes("prefers-reduced-motion"), "应支持 reduced-motion");
    expect(src.includes("body.v15-modal-open") && src.includes("overflow: hidden"), "滚动锁应有 CSS 实现");
    expect($("#main-content") && $(".v15-skip-link"), "运行时 skip/main 应就位");
    return "a11y foundation markers";
  });

  await check("V15-13 · toast aria-live 不抢焦点", () => {
    const before = doc.activeElement;
    w.eval("toast('V15 验收 toast','ok')");
    expect($("#toasts").textContent.includes("V15 验收 toast"), "toast 应渲染");
    expect(doc.activeElement === before && doc.activeElement !== $("#toasts"), "toast 出现不得抢夺焦点");
    expect($("#toasts").getAttribute("aria-live") === "polite", "toast 容器应为 polite 播报");
    clearToasts();
    return "aria-live polite · focus retained";
  });

  await check("V15-14 · hover+focus 等价反馈 + 状态文字化（非颜色唯一）", () => {
    const src = dom.__source;
    expect(src.includes(".v15-hover-focus:hover") && src.includes(".v15-hover-focus:focus-visible"), "交互行 hover 与 focus-visible 应等价反馈");
    nav("gateway");
    gwSub("u-pool");
    w.eval("window.__v15.poolState('forbidden')");
    const fb = $('[data-role="v15-pool-forbidden"]');
    expect(fb.getAttribute("role") === "status" && fb.textContent.includes("无权限") && fb.textContent.includes("联系管理员"), "无权限状态应有文字说明而非仅颜色");
    w.eval("window.__v15.poolState('loading')");
    const ld = $('[data-role="v15-pool-loading"]');
    expect(ld.getAttribute("aria-busy") === "true" && ld.textContent.includes("加载"), "加载态应有 aria-busy 与文字");
    w.eval("window.__v15.poolState('ready')");
    expect($('[data-role="v15-pool-state-text"]').textContent.trim() === "正常", "正常态状态文字应可见");
    return "hover/focus parity · textual status";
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