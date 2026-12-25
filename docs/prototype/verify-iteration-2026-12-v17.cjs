#!/usr/bin/env node
/* 原型验收：迭代功能逻辑与交互原型 v17（2026-12-25）· 对齐当前 GUI
 *
 * 基线：v16（15939 行；v16 的 17 项验收见 verify-iteration-2026-12-v16.cjs，测的是 v16 HTML）。
 * v17 = v16 全文 + 版本锚点迁移 + 追加 v17-style.css / v17-layer.js（按 src/v4 当前 GUI 抓取基准重写 7 个分叉页面）。
 * 本脚本只验 v17 delta + 回归 smoke：
 *   V17-A 版本与自包含：零 jsdom 异常 · data-prototype-version=v17 · 版本行 · v17 style+layer · __v16 / __v17 句柄 · 无外链
 *   V17-B 侧栏对齐：Agent 绑定 → Agent · 徽标 账号 2 异常 / 供应商 1 停用 / 路由 1 草稿 / 扩展 1 待授权
 *   V17-C 概览：快捷操作 5 按钮 · 4 tile（1,284 / 880 / 6 / 1 内置 · 1 外部）· 收件箱 8 项 · 运行状态 20/20 · 6 个 Agent 提供
 *   V17-D 账号：29 卡 · 6 个 scope 分组 · 4 指标（今日消耗 Token / 今日签到 / 风险标签）· 客户端 chip · 筛选 正常 27 / 异常 2 / 临期 4
 *   V17-E 会话：全部应用 7 · 按时间（4 组 7 行）/ 按项目 切换 · 行标题与「最后：」
 *   V17-F 配置与接入：4 tab（MCP 服务器 / Skills / 插件 / 通用能力）· MCP 3 服务器 · Skills 2 行 + 4 子 tab · 插件 7 客户端 · 通用能力 4 子 tab + 未绑定项目
 *   V17-G 扩展：Agent 插件 20 卡 · 功能插件 11 · 用途 2/6/2/1 · 点「页面」→ 2 条
 *   V17-H Agent 绑定：0 / 14 空态 · 三步 · 可绑定目标 14 · 添加绑定 toast
 *   V17-I 供应商：4 tile · 6 卡（5 启用 1 停用）· SSE 流检查 6 个 · 账号池只读 4 命名空间
 *   V17-J 回归 smoke：v16 额度页 3 tab 仍可用（__v16.goTab）· 其余页（网关 / 路由 / 自动化 / 隐私 / 设置）仍渲染 · 重置回概览
 *
 * 运行：node docs/prototype/verify-iteration-2026-12-v17.cjs
 * 退出码：0 全过 / 1 有 FAIL。
 */
const path = require("node:path");
const fs = require("node:fs");
const { JSDOM, VirtualConsole } = require("jsdom");

const FILE = "iteration-2026-12-v17.html";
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
  await sleep(80);
  dom.__errors = errors;
  dom.__source = html;
  return dom;
}

(async () => {
  console.log("\n迭代功能逻辑与交互原型 v17（2026-12）· 对齐当前 GUI 验收（v17 delta + 回归 smoke）\n");
  const dom = await boot();
  const w = dom.window;
  const doc = w.document;
  const txt = (sel) => (sel ? doc.querySelector(sel) : doc.body).textContent.replace(/\s+/g, " ").trim();
  const $ = (sel) => doc.querySelector(sel);
  const $$ = (sel) => Array.from(doc.querySelectorAll(sel));
  const nav = (dest) => { w.eval(`void handleAction("nav","${dest}")`); };
  const act = (a, arg) => { w.eval(`void handleAction(${JSON.stringify(a)}, ${JSON.stringify(arg == null ? "" : arg)})`); };

  /* ===================== V17-A ===================== */
  await check("V17-A 版本与自包含：零 jsdom 异常 · v17 版本锚点 · v17 style/layer · __v16 / __v17 句柄", () => {
    expect(dom.__errors.length === 0, dom.__errors.slice(0, 2).join(" | ") || "jsdom error");
    expect(doc.body.getAttribute("data-prototype-version") === "v17", "data-prototype-version 应为 v17");
    expect(doc.title.includes("v17") && doc.title.includes("对齐当前 GUI") && !doc.title.includes("v16"), "title 未迁移到 v17：" + doc.title);
    expect(txt("#sidebar .ver-row").includes("v17") && txt("#sidebar .ver-row").includes("对齐当前 GUI") && !txt("#sidebar .ver-row").includes("v16"), "侧栏版本行应只显示 v17 · 对齐当前 GUI：" + txt("#sidebar .ver-row"));
    expect(txt("#sidebar").includes("v17 原型"), "侧栏隐藏版本标识应为 v17 原型");
    expect(dom.__source.includes("v2026.12.25 · v17"), "设置页版本行应迁移到 v2026.12.25 · v17");
    expect(dom.__source.includes('role="menuitem">设计说明 <small>v17</small>'), "命令面板设计说明版本应迁移到 v17");
    expect(dom.__source.includes('<style id="v17-style">') && dom.__source.includes('<script id="v17-layer">') && dom.__source.includes("window.__v17"), "缺少 v17 层（style / layer / __v17）");
    expect(dom.__source.includes("/* ===== v17 层：迭代原型「对齐当前 GUI」"), "缺少 v17 层注释头");
    expect(w.__v16 && w.__v16.version === "v16" && w.__v17 && w.__v17.version === "v17", "应同时保留 __v16 与 __v17 句柄");
    const markupOnly = dom.__source.replace(/<script[\s\S]*?<\/script>/gi, "");
    expect(!/<script[^>]+src=|<link[^>]+stylesheet|<img[^>]+src=/i.test(markupOnly), "不得引入外链资源");
    return `${dom.__source.split("\n").length} 行`;
  });

  /* ===================== V17-B ===================== */
  await check("V17-B 侧栏对齐：Agent 绑定 → Agent · 徽标 2 异常 / 1 停用 / 1 草稿 / 1 待授权", () => {
    const item = $('#sidebar [data-act="nav|agent-binding"]');
    expect(item, "侧栏缺少 agent-binding 项");
    expect(txt('#sidebar [data-act="nav|agent-binding"] .nav-label') === "Agent", "侧栏标签应为 Agent：" + txt('#sidebar [data-act="nav|agent-binding"] .nav-label'));
    expect(txt('#sidebar [data-act="nav|accounts"]').includes("2 异常"), "账号徽标应为 2 异常");
    expect(txt('#sidebar [data-act="nav|providers"]').includes("1 停用"), "供应商徽标应为 1 停用");
    expect(txt('#sidebar [data-act="nav|routing"]').includes("1 草稿"), "路由徽标应为 1 草稿");
    expect(txt('#sidebar [data-act="nav|plugins"]').includes("1 待授权"), "扩展徽标应为 1 待授权");
    expect(!txt('#sidebar [data-act="nav|agent-binding"]').includes("漂移"), "Agent 绑定不应再有漂移徽标");
    expect(!txt('#sidebar [data-act="nav|accounts"]').includes("3 异常"), "不应保留旧的 3 异常");
  });

  /* ===================== V17-C ===================== */
  await check("V17-C 概览：快捷操作 5 按钮 · 4 tile · 8 条收件箱 · 运行状态（20/20 · 6 个 Agent 提供）", () => {
    nav("overview");
    const quick = $$('[data-role="v17-quick-actions"] button').map((b) => b.textContent.replace(/\s+/g, " ").trim());
    expect(quick.length === 5, "快捷操作应有 5 个按钮，实际 " + quick.length + "：" + quick.join(" / "));
    for (const k of ["每日签到", "路由仿真", "诊断包", "自动化规则", "命令面板"]) expect(quick.join(" ").includes(k), "快捷操作缺少 " + k);
    const tiles = $$('[data-role="v17-overview-tiles"] .kpi').map((e) => e.textContent.replace(/\s+/g, " ").trim());
    expect(tiles.length === 4, "概览应有 4 个 tile");
    expect(tiles[0].includes("1,284") && tiles[1].includes("880") && tiles[1].includes("4 个账号") && tiles[2].includes("6") && tiles[2].includes("共 8 项"), "tile 数值不对：" + tiles.join(" || "));
    expect(tiles[3].includes("1 内置 · 1 外部"), "扩展与安全 tile 应为 1 内置 · 1 外部：" + tiles[3]);
    const items = $$('[data-role="v17-inbox-item"]');
    expect(items.length === 8, "行动收件箱应为 8 项，实际 " + items.length);
    const inboxText = txt('[data-role="v17-inbox"]');
    for (const k of ["临期积分", "账号健康", "今日签到", "本地网关", "插件目录", "配置漂移", "路由建议", "插件授权"]) expect(inboxText.includes(k), "收件箱缺少条目：" + k);
    const rs = txt('[data-role="v17-run-status"]');
    expect(rs.includes("20 / 20 已打开"), "运行状态应显示 20 / 20 已打开");
    expect(rs.includes("6 个 Agent 提供 · 6 个分区"), "运行状态应显示 6 个 Agent 提供 · 6 个分区");
    expect(rs.includes("1 内置 · 1 外部（0 启用）"), "运行状态应显示 1 内置 · 1 外部（0 启用）");
    return "8 项收件箱 / 4 tile";
  });

  /* ===================== V17-D ===================== */
  await check("V17-D 账号：29 卡 · 6 个 scope 分组 · 4 指标 + 客户端 chip · 筛选 27 / 2 / 4", () => {
    nav("accounts");
    const cards = $$('[data-role="v17-account-card"]');
    expect(cards.length === 29, "账号卡应为 29，实际 " + cards.length);
    const groups = $$('[data-role="v17-account-group"]');
    expect(groups.length === 6, "账号分组应为 6，实际 " + groups.length);
    expect(groups.map((g) => g.getAttribute("data-scope")).join(",") === "wb-cn,wb-global,trae-cn,trae-global,qoder-cn,qoder-global", "scope 分组顺序不对");
    expect(txt('[data-role="v17-account-group"][data-scope="wb-cn"]').includes("8 个账号 · 当前 jackey"), "wb-cn 分组头应显示 8 个账号 · 当前 jackey");
    const first = txt('[data-role="v17-account-card"][data-account="wb-cn-jackey"]');
    for (const k of ["可用积分", "1,240", "今日消耗 Token", "42.1K", "今日签到", "已签到", "风险标签", "当前", "使用中"]) expect(first.includes(k), "账号卡缺少字段：" + k);
    expect($$('[data-role="v17-account-card"][data-account="wb-cn-jackey"] .v17-client').length === 5, "账号卡应有 5 个客户端 chip");
    const seg = txt('[data-role="v17-acc-toolbar"]');
    expect(seg.includes("全部 29") && seg.includes("正常 27") && seg.includes("异常 2") && seg.includes("临期 4"), "账号筛选计数不对：" + seg.slice(0, 120));
    act("v17-acc-state", "bad");
    expect($$('[data-role="v17-account-card"]').length === 2, "筛选 异常 应显示 2 张卡");
    act("v17-acc-state", "expiring");
    expect($$('[data-role="v17-account-card"]').length === 4, "筛选 临期 应显示 4 张卡");
    act("v17-acc-state", "all");
    expect($$('[data-role="v17-account-card"]').length === 29, "筛选 全部 应恢复 29 张卡");
    return "29 卡 / 6 组";
  });

  /* ===================== V17-E ===================== */
  await check("V17-E 会话：全部应用 7 · 按时间 4 组 7 行 · 切按项目 · 行标题/最后", () => {
    nav("sessions");
    const bar = txt('[data-role="v17-sessions-toolbar"]');
    expect(bar.includes("全部应用 7") && bar.includes("按时间") && bar.includes("按项目") && bar.includes("索引状态未知"), "会话工具条不对：" + bar);
    expect($(".v17-sess-list").getAttribute("data-view") === "time", "默认应按时间");
    expect($$('[data-role="v17-session-row"]').length === 7, "按时间应 7 行");
    const labels = $$(".v17-sess-group-label").map((e) => e.textContent.replace(/\s+/g, " ").trim());
    expect(labels.join(",") === "今天,昨天,本周,本月", "时间分组应为 今天,昨天,本周,本月：" + labels.join(","));
    expect(txt(".v17-sess-list").includes("给 buddy-switch 增加用量统计 tab 的迁移方案"), "缺少会话标题");
    expect(txt(".v17-sess-list").includes("最后："), "行应带「最后：」摘要");
    act("v17-sess-tab", "project");
    expect($(".v17-sess-list").getAttribute("data-view") === "project", "切按项目后应 data-view=project");
    expect(txt(".v17-sess-list").includes("workbuddy-switch"), "按项目分组应含项目名 workbuddy-switch");
    expect($$('[data-role="v17-session-row"]').length === 7, "按项目也应有 7 行");
    act("v17-sess-tab", "time");
    return "7 行 / 4 组";
  });

  /* ===================== V17-F ===================== */
  await check("V17-F 配置与接入：4 tab（MCP / Skills / 插件 / 通用能力）逐 tab 结构", () => {
    nav("config");
    const tabs = $$('[data-role="v17-config-tabs"] .tab').map((b) => b.textContent.trim());
    expect(tabs.join(",") === "MCP 服务器,Skills,插件,通用能力", "配置 tab 应为 4 个：" + tabs.join(","));
    expect($('[data-role="v17-config-pane"]').getAttribute("data-pane") === "mcp", "默认应为 MCP 服务器");
    expect($$('[data-role="v17-mcp-row"]').length === 3, "MCP 应有 3 个服务器");
    expect(txt('[data-role="v17-config-pane"]').includes("17 个客户端"), "应显示 17 个客户端");
    act("v17-config-tab", "skills");
    expect($('[data-role="v17-config-pane"]').getAttribute("data-pane") === "skills", "应切到 skills");
    expect($$('[data-role="v17-skill-row"]').length === 2, "Skills 已安装应有 2 行");
    for (const k of ["已安装 2", "发现", "skills.sh", "备份与存储"]) expect(txt('[data-role="v17-config-pane"]').includes(k), "Skills 缺少子 tab：" + k);
    act("v17-skills-sub", "discover");
    expect(txt('[data-role="v17-config-pane"]').includes("my-local-skill"), "发现子 tab 应列 my-local-skill");
    act("v17-config-tab", "plugins");
    expect($('[data-role="v17-config-pane"]').getAttribute("data-pane") === "plugins", "应切到 plugins");
    expect(txt('[data-role="v17-config-pane"]').includes("Claude Code") && txt('[data-role="v17-config-pane"]').includes("Antigravity"), "插件 tab 应列 7 客户端");
    expect($$('[data-role="v17-cplugin-row"]').length === 2, "插件已安装应有 2 行");
    act("v17-config-tab", "generic");
    expect($('[data-role="v17-config-pane"]').getAttribute("data-pane") === "generic", "应切到 generic");
    for (const k of ["项目配置", "客户端接入", "内容库", "预设包", "未绑定项目", "控制面持久化说明"]) expect(txt('[data-role="v17-config-pane"]').includes(k), "通用能力缺少：" + k);
    act("v17-config-tab", "mcp");
    return "4 tab 全通";
  });

  /* ===================== V17-G ===================== */
  await check("V17-G 扩展：Agent 插件 20 卡 · 功能插件 11 · 用途 2/6/2/1 · 页面 → 2 条", () => {
    nav("plugins");
    expect($$('[data-role="v17-agent-plugin"]').length === 20, "Agent 插件应为 20 卡");
    const head = txt("#view .page-head");
    expect(head.includes("Agent 插件 20 / 20 已打开") && head.includes("12 个提供 2API · 5 个支持签到"), "页头 chips 不对：" + head);
    const cards = txt('[data-role="v17-agent-plugins"]');
    for (const k of ["WorkBuddy", "Trae", "Qoder", "豆包", "Loomy", "小浣熊", "Kimi", "ZCode", "CodeBuddy", "Gemini", "GitHub Copilot", "Pi", "Grok Build", "MiniMax Code", "Antigravity", "Oh My Pi", "16 个账号 · 3 个分区 · 1 个页面"]) expect(cards.includes(k), "Agent 插件卡缺少：" + k);
    act("v17-plugins-tab", "functions");
    expect($$('[data-role="v17-function-plugin"]').length === 11, "功能插件应为 11 条");
    const uses = $$('[data-role="v17-fn-use"] button').map((b) => b.textContent.replace(/\s+/g, " ").trim());
    expect(uses.length === 5, "用途筛选应为 5 个，实际 " + uses.length);
    expect(uses[0].includes("全部") && uses[0].includes("11") && uses[1].includes("页面") && uses[1].includes("2") && uses[2].includes("接入与协议") && uses[2].includes("6"), "用途计数不对：" + uses.join(" | "));
    act("v17-fn-use", "page");
    expect($$('[data-role="v17-function-plugin"]').length === 2, "页面用途应为 2 条");
    act("v17-fn-use", "connect");
    expect($$('[data-role="v17-function-plugin"]').length === 6, "接入与协议应为 6 条");
    act("v17-fn-use", "all");
    act("v17-plugins-tab", "agents");
    return "20 + 11";
  });

  /* ===================== V17-H ===================== */
  await check("V17-H Agent 绑定：0 / 14 空态 · 三步 · 可绑定目标 14 · 添加绑定 toast", () => {
    nav("agent-binding");
    expect(txt("#view .page-head").includes("已绑定 0 / 14"), "页头应显示 已绑定 0 / 14");
    expect(txt('[data-role="v17-binding-empty"]').includes("还没有 Agent 绑定"), "空态标题缺失");
    const steps = $$(".v17-bind-steps li").map((e) => e.textContent.replace(/\s+/g, " ").trim());
    expect(steps.length === 3 && steps[0].includes("添加绑定") && steps[1].includes("选择目标 Agent 与供应商 / 模型") && steps[2].includes("保存写入本机配置"), "三步不对：" + steps.join(" | "));
    expect($('[data-role="v17-binding-targets"]') === null, "默认不应展开可绑定目标");
    act("v17-bind-targets", "");
    expect($$('[data-role="v17-binding-targets"] .chip').length === 14, "可绑定目标应为 14");
    const targets = txt('[data-role="v17-binding-targets"]');
    expect(targets.includes("Claude Code") && targets.includes("Oh My Pi"), "目标列表缺名字");
    expect(txt('[data-role="v17-binding-note"]').includes("真实写入口径"), "缺少真实写入口径说明");
    let threw = false;
    try { act("v17-bind-add", ""); } catch (e) { threw = true; }
    expect(!threw, "添加绑定 toast 不应抛错");
    act("v17-bind-targets", "");
    return "14 目标";
  });

  /* ===================== V17-I ===================== */
  await check("V17-I 供应商：4 tile · 6 卡（5 启用 1 停用）· SSE 流检查 6 · 账号池只读 4 命名空间", () => {
    nav("providers");
    const tiles = $$('[data-role="v17-provider-tiles"] .kpi').map((e) => e.textContent.replace(/\s+/g, " ").trim());
    expect(tiles.length === 4, "供应商 tile 应为 4");
    expect(tiles[0].includes("5 / 6") && tiles[0].includes("API Key 6 · OAuth 0") && tiles[1].includes("4 个命名空间") && tiles[2].includes("0 / 14") && tiles[3].includes("1 个"), "供应商 tile 内容不对：" + tiles.join(" || "));
    const cards = $$('[data-role="v17-provider-card"]');
    expect(cards.length === 6, "供应商卡应为 6");
    const txtAll = txt('[data-role="v17-provider-list"]');
    expect(txtAll.includes("已启用") && txtAll.includes("已停用"), "应有启用/停用两态");
    expect(txtAll.includes("本机 Ollama") && txtAll.includes("SiliconFlow") && txtAll.includes("OpenRouter"), "供应商名字缺失");
    const sse = cards.filter((c) => c.textContent.includes("SSE 流检查")).length;
    expect(sse === 6, "每张供应商卡都应有 SSE 流检查，实际 " + sse);
    const pool = $$('[data-role="v17-pool-row"]').map((r) => r.getAttribute("data-ns"));
    expect(pool.join(",") === "wb-cn,trae-cn,qoder-cn,doubao", "账号池只读命名空间不对：" + pool.join(","));
    expect(txt('[data-role="v17-pool-list"]').includes("只读"), "账号池应标只读");
    return "6 卡 / 4 命名空间";
  });

  /* ===================== V17-J ===================== */
  await check("V17-J 回归 smoke：v16 额度页 3 tab 仍可用 · 其余页仍渲染 · __v17.reset 回概览", () => {
    nav("quota");
    expect($('[data-role="quota-tabs"]') !== null && $$('[data-role="quota-tabs"] .tab').length === 3, "额度页 3 tab 应仍存在");
    w.__v16.goTab("usage");
    expect($('[data-role="quota-tab-body"]').getAttribute("data-tab") === "usage", "v16 额度页 usage tab 应可切换");
    w.__v16.goTab("quota");
    for (const dest of ["gateway", "routing", "automation", "trust", "settings"]) {
      nav(dest);
      expect(txt("#view").length > 100, dest + " 页应仍渲染");
    }
    nav("providers"); w.__v17.reset();
    expect($("#view h1").textContent.trim() === "概览", "__v17.reset 应回概览");
    expect($('[data-role="v17-overview-tiles"]') !== null, "概览应渲染 v17 tiles");
    return "quota / gateway / routing / automation / trust / settings ok";
  });

  /* ===================== 汇总 ===================== */
  const failed = results.filter((r) => !r.ok);
  console.log(`\n${results.length - failed.length}/${results.length} 通过\n`);
  if (failed.length) process.exit(1);
  process.exit(0);
})();