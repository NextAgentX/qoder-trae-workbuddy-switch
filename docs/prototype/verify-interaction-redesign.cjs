#!/usr/bin/env node
/* 原型验收：交互重设计 v3（2026-12-18）· 三轴清晰的账号控制台
 *
 * 验的是「新交互模型」真的可点、可解释、可约束，而不是文案自述：
 *   ① 壳层：4 组 10 目的地 + 设置、账号空间（数据）+ 工作区（配置，自动跟随）
 *   ② 三轴模型：账号空间 / 工作区 / 扩展，什么不是插件
 *   ③ 行动收件箱 / 额度 Copilot / 质量账本 / 订阅台账
 *   ④ 路由：规则草稿 → 中间件开关 → What-if 开关 → 应用到规则 → 审计
 *   ⑤ 请求解释抽屉（规则 / 中间件 / 选号 / 换行）→「用此请求做 What-if 回放」
 *   ⑥ 配置与接入：继承链 / 差异抽屉 / 客户端接入应用
 *   ⑦ 扩展：用途分组 → 能力授权（仅本次 / 始终 / 拒绝）→ 台账 → 撤销 → 审计；技术信息收详情
 *   ⑧ 隐私与安全：遮罩前后对照 / 脱敏诊断包 / 只读模式写操作拦截
 *   ⑨ 命令面板、规格标注、自动化新规则
 *   ⑩ v3 重新设计：视觉壳层 / 设计说明抽屉；Wave 10 能力：X2 终端续跑（fail-closed）、
 *      WS-28 企业 CA 上游 TLS（校验 / 回退 / 重定向限制）、WS-2 切号存活确认
 *
 * 运行：node docs/prototype/verify-interaction-redesign.cjs
 * 退出码：0 全过 / 1 有 FAIL。
 */
const path = require("node:path");
const fs = require("node:fs");
const { JSDOM, VirtualConsole } = require("jsdom");

const FILE = "interaction-redesign-2026-12.html";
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
  await sleep(40);
  dom.__errors = errors;
  dom.__source = html;
  return dom;
}

(async () => {
  console.log("\n交互重设计原型（2026-12）· 行为验收\n");
  const dom = await boot();
  const w = dom.window;
  const doc = w.document;
  const txt = (sel) => (sel ? doc.querySelector(sel) : doc.body).textContent.replace(/\s+/g, " ").trim();
  const click = (sel) => {
    const el = doc.querySelector(sel);
    if (!el) throw new Error("找不到元素：" + sel);
    el.click();
    return el;
  };
  const setInput = (sel, val) => {
    const el = doc.querySelector(sel);
    if (!el) throw new Error("找不到输入框：" + sel);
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
  const $ = (sel) => doc.querySelector(sel);
  const $$ = (sel) => Array.from(doc.querySelectorAll(sel));

  check("脚本零异常加载", () => {
    expect(dom.__errors.length === 0, dom.__errors.slice(0, 2).join(" | ") || "jsdom error");
    return "no jsdom errors";
  });

  check("壳层：四组导航 + 10 目的地 + 设置（共 11 个 nav-item）", () => {
    expect($$(".nav-item").length === 11, "nav-item 数量=" + $$(".nav-item").length);
    const groups = $$(".nav-group-label").map((g) => g.textContent.trim());
    expect(groups.join("/") === "工作台/连接/配置/安全与扩展", "分组=" + groups.join("/"));
    const t = txt("#topbar");
    expect(t.includes("账号空间") && t.includes("WorkBuddy 国内版"), "顶栏缺账号空间");
    expect(t.includes("工作区") && t.includes("workbuddy-switch") && t.includes("自动跟随"), "顶栏缺工作区自动 chip");
    return groups.length + " groups";
  });

  check("全部目的地可到达且标题正确", () => {
    const map = { overview: "概览", accounts: "账号", quota: "额度", sessions: "会话", gateway: "网关", routing: "路由", config: "配置与接入", automation: "自动化", plugins: "扩展", trust: "隐私与安全", settings: "全局设置" };
    Object.keys(map).forEach((id) => {
      click(`[data-act="nav|${id}"]`);
      const h1 = txt("#view h1");
      expect(h1 === map[id], `nav|${id} → 期望「${map[id]}」，实际「${h1}」`);
    });
    click('[data-act="nav|overview"]');
    return "11 views";
  });

  check("上下文切换：账号空间 3 项 + 工作区自动 chip / 全局与配置空态", () => {
    click('[data-act="popover|scope"]');
    expect($$('[data-act^="pick-scope|"]').length === 3, "账号空间菜单应 3 项");
    expect(txt(".ctx-menu").includes("账号空间（数据分区）") && txt(".ctx-menu").includes("只切数据"), "账号空间菜单缺数据分区说明");
    click('[data-act="pick-scope|wb-global"]');
    expect(txt("#topbar").includes("WorkBuddy 国际版"), "账号空间未切换");
    click('[data-act="popover|scope"]');
    click('[data-act="pick-scope|wb-cn"]');
    click('[data-act="popover|project"]');
    expect($$('[data-act^="pick-project|"]').length === 2, "工作区菜单应 2 项（全局 + 自动跟随工作区）");
    expect(txt(".ctx-menu").includes("运行时按请求 cwdPrefix / overlay 解析") && txt(".ctx-menu").includes("不改账号数据"), "工作区菜单缺自动跟随 / 不改数据说明");
    click('[data-act="pick-project|none"]');
    expect(txt("#topbar").includes("全局（不绑定工作区）"), "顶栏未显示全局工作区");
    click('[data-act="nav|config"]');
    expect(txt("#view").includes("未绑定工作区"), "配置与接入缺工作区空态");
    click('[data-act="pick-project|workbuddy-switch"]');
    expect(txt("#view").includes("生效配置与继承链"), "选工作区后未显示继承链");
    expect($$(".inherit-row").length === 5, "继承链行数=" + $$(".inherit-row").length);
    click('[data-act="nav|overview"]');
    return "account-space + workspace ok";
  });

  check("三轴模型：账号空间菜单 → 说明抽屉（数据 / 配置 / 能力 + 非插件边界）", () => {
    click('[data-act="popover|scope"]');
    click('[data-act="open-axes"]');
    expect($$("#drawer-root .axis-card").length === 3, "三轴说明卡应为 3 张");
    const d = txt("#drawer-root");
    ["账号空间", "工作区", "扩展", "不是插件", "才是插件", "不改配置与路由", "cwdPrefix / overlay"].forEach((k) => expect(d.includes(k), "三轴抽屉缺：" + k));
    expect(d.includes("账号库与凭据永不交给插件"), "三轴抽屉缺内核/插件边界");
    click('[data-act="close-drawer"]');
    expect(!$("#drawer-root .drawer"), "关闭后抽屉未消失");
    expect($('[data-act="open-axes"]'), "概览页缺三轴说明入口");
    return "axes drawer ok";
  });

  check("概览：行动收件箱 5 项 + 一键进入仿真", () => {
    expect($$(".inbox-item").length === 5, "inbox-item=" + $$(".inbox-item").length);
    const t = txt("#view");
    ["额度处方", "账号健康", "配置漂移", "路由建议", "插件授权"].forEach((k) => expect(t.includes(k), "缺行动项：" + k));
    click('[data-act="overview-sim"]');
    expect(txt("#view h1") === "路由", "overview-sim 应跳到路由");
    expect($('[data-act="route-tab|sim"]').classList.contains("on"), "应处于 What-if 仿真 tab");
    return "5 inbox items";
  });

  check("额度：额度日历与预测 / 今日处方 / 质量账本 / 订阅台账", () => {
    click('[data-act="nav|quota"]');
    expect(txt("#view").includes("耗尽预测"), "缺耗尽预测");
    expect(txt("#view").includes("今日处方") && txt("#view").includes("qa-bot"), "缺今日处方 / qa-bot");
    click('[data-act="q-priority"]');
    expect(txt("#view").includes("已加入今日优先"), "处方按钮未切换为已加入");
    click('[data-act="quota-tab|quality"]');
    expect(txt("#view").includes("结果感知质量账本") && txt("#view").includes("每完成任务成本"), "质量账本未渲染");
    click('[data-act="row-isolate|reasoner"]');
    expect($('[data-act="row-isolate|reasoner"]').getAttribute("aria-checked") === "true", "自动隔离开关未生效");
    click('[data-act="quota-tab|subs"]');
    expect(txt("#view").includes("订阅台账") || txt("#view").includes("仅本地估算"), "订阅台账未渲染");
    expect(txt("#view").includes("仅本地估算"), "缺本地估算口径说明");
    return "quota ok";
  });

  check("路由：规则草稿 → 中间件开关 → 仿真开关 → 应用 → 规则启用", () => {
    click('[data-act="nav|routing"]');
    click('[data-act="route-tab|rules"]');
    expect($$(".rule-card").length === 4, "rule-card 数量=" + $$(".rule-card").length);
    expect(txt('[data-rule="night-cheap"]').includes("草稿"), "night-cheap 初始应为草稿");
    click('[data-act="route-tab|mw"]');
    expect($$(".mw-row").length === 8, "中间件数量=" + $$(".mw-row").length);
    const pm = $('[data-mw="mw-privacy-mask"] .switch');
    expect(pm && pm.getAttribute("aria-checked") === "true", "隐私遮罩中间件默认应开");
    click('[data-mw="mw-model-map"] .switch');
    expect($('[data-mw="mw-model-map"] .switch').getAttribute("aria-checked") === "true", "中间件开关未生效");
    click('[data-act="route-tab|sim"]');
    expect($('[data-act="sim-apply"]').disabled === true, "未开仿真时应用按钮应禁用");
    expect(txt("#view").includes("$12.40"), "缺当前成本 $12.40");
    click('[data-act="sim-toggle"]');
    expect(txt("#view").includes("$10.14"), "仿真后应显示 $10.14");
    expect(txt("#view").includes("−18.2%"), "缺节省幅度 −18.2%");
    expect(txt("#view").includes("86 / 428"), "缺受影响请求 86 / 428");
    expect($('[data-act="sim-apply"]').disabled === false, "开启仿真后应用按钮应可用");
    click('[data-act="sim-apply"]');
    expect(txt("#view").includes("已应用"), "应用后按钮应显示已应用");
    expect($('[data-act="sim-apply"]').disabled === true, "应用后按钮应禁用");
    click('[data-act="route-tab|rules"]');
    expect(txt('[data-rule="night-cheap"]').includes("已启用"), "night-cheap 应用后应显示已启用");
    return "sim applied";
  });

  check("请求日志 → 解释抽屉（决策时间线）→ 用此请求做 What-if 回放", () => {
    click('[data-act="nav|gateway"]');
    click('[data-act="gw-sub|logs"]');
    expect($$('[data-act^="open-trace|"]').length === 5, "请求日志应为 5 行");
    click('[data-act="open-trace|0"]');
    const d = txt("#drawer-root");
    expect(d.includes("req_01HQ8Z"), "抽屉缺请求 id");
    ["入口与协议解析", "规则匹配", "中间件", "选号", "上游响应", "结果记账"].forEach((k) => expect(d.includes(k), "时间线缺：" + k));
    click('[data-act="trace-to-sim"]');
    expect(!$("#drawer-root .drawer"), "回放后抽屉应关闭");
    expect(txt("#view h1") === "路由", "回放应回到路由");
    expect(txt("#view").includes("req_01HQ8Z") && txt("#view").includes("已载入单条请求"), "未显示已载入回放样本");
    return "trace→sim ok";
  });

  check("审计：规则应用与遮罩初始记录可见", () => {
    click('[data-act="nav|trust"]');
    click('[data-act="trust-tab|audit"]');
    const t = txt('[data-role="audit-table"]');
    expect(t.includes("应用规则 night-cheap"), "审计缺规则应用记录");
    expect(t.includes("mw-privacy-mask"), "审计缺遮罩初始记录");
    return "audit ok";
  });

  check("配置与接入：继承链 / 差异抽屉 / 客户端接入应用（Wiring 2.0）", () => {
    click('[data-act="nav|config"]');
    click('[data-act="config-tab|project"]');
    expect(txt("#view h1") === "配置与接入" && txt("#view").includes("工作区覆盖 · 生效"), "配置与接入页头或继承层标签错误");
    expect(txt("#view").includes("生效配置与继承链"), "缺继承链标题");
    click('[data-act="open-diff"]');
    expect(txt("#drawer-root").includes("配置差异") && txt("#drawer-root").includes("重新应用"), "缺差异抽屉");
    click('[data-act="apply-codex"]');
    expect(txt("#view h1") === "配置与接入" && txt("#view").includes("客户端接入"), "应用差异后应进入接入 tab");
    expect($$("[data-client-row]").length === 4, "客户端接入应为 4 行");
    expect(txt('[data-client-row="codex"] [data-role="client-status"]').includes("已接入 · 无漂移"), "codex 漂移未修复");
    click('[data-act="config-tab|library"]');
    expect(txt("#view").includes("MCP 服务器") && txt("#view").includes("提示词 / 规则"), "内容库未渲染");
    click('[data-act="config-tab|presets"]');
    expect(txt("#view").includes("不做插件市场"), "预设包缺边界说明");
    return "config ok";
  });

  check("扩展：审阅授权（仅本次）→ 台账 → 审计 → 撤销 → 用途筛选", () => {
    click('[data-act="nav|plugins"]');
    expect(txt("#view h1") === "扩展", "扩展页标题错误");
    expect(txt('[data-plugin="feishu-bridge"]').includes("待授权"), "外部扩展初始应待授权");
    click('[data-plugin="feishu-bridge"] [data-act="open-consent"]');
    const d = txt("#drawer-root");
    ["notify:send", "config:read", "仅本次允许", "始终允许", "拒绝"].forEach((k) => expect(d.includes(k), "授权抽屉缺：" + k));
    click('[data-act="consent|once"]');
    expect(!$("#drawer-root .drawer"), "授权后抽屉应关闭");
    expect(txt('[data-role="plugin-status"]').includes("已授权（仅本次）"), "插件状态未更新");
    click('[data-act="plugin-tab|permissions"]');
    expect(txt("#view").includes("feishu-bridge") && $('[data-act="revoke-plugin"]'), "台账缺授权记录 / 撤销按钮");
    click('[data-act="nav|trust"]');
    click('[data-act="trust-tab|audit"]');
    expect(txt('[data-role="audit-table"]').includes("feishu-bridge 仅本次允许"), "审计缺插件授权记录");
    click('[data-act="nav|plugins"]');
    click('[data-act="plugin-tab|permissions"]');
    click('[data-act="revoke-plugin"]');
    expect(txt("#view").includes("未加载 · 待授权"), "撤销后未回到待授权");
    click('[data-act="plugin-tab|installed"]');
    click('[data-act="plugin-filter|connect"]');
    expect($$(".plugin-card").length === 6, "接入与协议筛选应为 6 张卡，实际 " + $$(".plugin-card").length);
    return "extensions ok";
  });

  check("扩展：按用途分组（5 组）+ 技术信息收进详情抽屉", () => {
    click('[data-act="nav|plugins"]');
    click('[data-act="plugin-tab|installed"]');
    click('[data-act="plugin-filter|all"]');
    const filters = $$('[data-act^="plugin-filter|"]');
    expect(filters.length === 5, "用途分组筛选应为 5 项，实际 " + filters.length);
    const labels = filters.map((b) => b.textContent.replace(/\s+/g, " ").trim()).join("/");
    ["全部", "账号与平台", "接入与协议", "路由与隐私", "工具与导出"].forEach((k) => expect(labels.includes(k), "缺用途分组：" + k));
    expect(!labels.includes("protocol") && !labels.includes("middleware"), "主界面不应暴露 kind 术语");
    click('[data-act="plugin-filter|accounts"]');
    expect($$(".plugin-card").length === 1 && txt(".plugin-card").includes("WorkBuddy 平台"), "账号与平台分组应只含平台适配");
    click('[data-act="plugin-filter|routing"]');
    expect($$(".plugin-card").length === 2, "路由与隐私分组应为 2 张卡");
    click('[data-act="plugin-filter|all"]');
    click('[data-plugin="platform-workbuddy"] [data-act^="plugin-detail|"]');
    const d = txt("#drawer-root");
    ["扩展 id", "技术信息", "kind", "runtime", "platform", "builtin", "平台适配"].forEach((k) => expect(d.includes(k), "扩展详情缺：" + k));
    click('[data-act="close-drawer"]');
    return "use-case groups + tech info ok";
  });

  check("隐私与安全：遮罩前后对照 / 脱敏诊断包 / 只读模式拦截写操作", () => {
    click('[data-act="nav|trust"]');
    click('[data-act="trust-tab|mask"]');
    expect($$(".mask-panel").length === 2, "遮罩对照面板应 2 个");
    const maskedPanel = () => txt(".mask-panel.masked");
    expect(maskedPanel().includes("{{KEY_7K2M9QXR}}"), "遮罩后缺占位符");
    expect(!maskedPanel().includes("sk-live-7f3a9c2e"), "遮罩后面板不应出现原值");
    click('[data-act="mask-toggle"]');
    expect(maskedPanel().includes("sk-live-7f3a9c2e"), "关闭遮罩后应显示原文");
    click('[data-act="mask-toggle"]');
    click('[data-act="trust-tab|diag"]');
    expect(!$('[data-role="diag-result"]'), "初始不应有诊断结果");
    click('[data-act="gen-diag"]');
    const r = txt('[data-role="diag-result"]');
    expect(r.includes("原值 0 命中") && r.includes("184 KB"), "诊断结果缺关键信息");
    click('[data-act="trust-tab|sync"]');
    click('[data-act="toggle-readonly"]');
    expect($("#readonly-bar").hidden === false && txt("#readonly-bar").includes("只读模式"), "只读带未出现");
    expect(doc.body.classList.contains("readonly"), "body 缺 readonly 类");
    click('[data-act="export-backup"]');
    expect(txt("#toasts").includes("只读模式：写操作已禁用"), "只读下写操作未被拦截提示");
    click('#readonly-bar [data-act="toggle-readonly"]');
    expect($("#readonly-bar").hidden === true && !doc.body.classList.contains("readonly"), "退出只读失败");
    return "trust ok";
  });

  check("命令面板：打开 → 输入过滤「路由」→ 回车/点击跳转", () => {
    click('[data-act="open-palette"]');
    expect($("#palette").hidden === false, "命令面板未打开");
    const input = $("#palette-input");
    input.value = "路由";
    input.dispatchEvent(new w.Event("input", { bubbles: true }));
    const items = $$("#palette-list .pal-item");
    expect(items.length >= 1, "无过滤结果");
    expect(items[0].textContent.includes("路由"), "首项应匹配路由");
    items[0].click();
    expect($("#palette").hidden === true, "执行后命令面板应关闭");
    expect(txt("#view h1") === "路由", "命令面板未跳到路由");
    return items.length + " matches";
  });

  check("自动化：新建规则（内置安全动作）→ 保存 → 开关", () => {
    click('[data-act="nav|automation"]');
    click('[data-act="open-auto-new"]');
    expect(txt("#drawer-root").includes("内置安全动作") && txt("#drawer-root").includes("不允许任意脚本"), "新建规则抽屉缺动作边界");
    click('[data-act="save-auto"]');
    expect(!$("#drawer-root .drawer"), "保存后抽屉应关闭");
    expect(txt("#view").includes("配置漂移提醒（新）"), "新规则未出现在列表");
    click('[data-act="auto-toggle|new-rule"]');
    expect($('[data-auto="new-rule"] .switch').getAttribute("aria-checked") === "true", "新规则开关未生效");
    return "automation ok";
  });

  check("会话 / 账号：换号影响抽屉与账号健康时间线", () => {
    click('[data-act="nav|sessions"]');
    expect(txt("#view").includes("换到 qa-bot 会怎样"), "缺换号影响入口");
    click('[data-act="open-impact"]');
    expect(txt("#drawer-root").includes("预计缓存") && txt("#drawer-root").includes("+34%"), "换号影响抽屉缺指标");
    click('[data-act="close-drawer"]');
    click('[data-act="nav|accounts"]');
    click('[data-act="open-account|team-shared"]');
    expect(txt("#drawer-root").includes("429") && txt("#drawer-root").includes("冷却"), "账号抽屉缺健康时间线");
    click('[data-act="close-drawer"]');
    return "sessions+accounts ok";
  });

  check("规格标注开关 & 自包含（无外链脚本 / 样式 / 图片）", () => {
    click('[data-act="toggle-anno"]');
    expect(doc.body.classList.contains("anno-on"), "标注模式未开启");
    click('[data-act="toggle-anno"]');
    expect(!doc.body.classList.contains("anno-on"), "标注模式未关闭");
    const src = dom.__source;
    expect(!/<script[^>]+src=/i.test(src), "不应有外链脚本");
    expect(!/<link[^>]+stylesheet/i.test(src), "不应有外链样式");
    expect(!/<img[^>]+src=/i.test(src), "不应依赖外部图片");
    return "self-contained";
  });

  check("补齐：壳层折叠 / 悬浮窗 / 紧凑 / 设置开关 / 主题", () => {
    click('[data-act="nav|settings"]');
    click('#topbar [data-act="toggle-sidebar"]');
    expect($(".sidebar").classList.contains("collapsed"), "侧栏未折叠");
    click('#topbar [data-act="toggle-sidebar"]');
    expect(!$(".sidebar").classList.contains("collapsed"), "侧栏未展开");
    click('#topbar [data-act="toggle-companion"]');
    expect($("#companion-root .companion"), "悬浮窗未显示");
    expect(txt("#companion-root").includes("当前账号空间") && txt("#companion-root").includes("工作区"), "悬浮窗缺账号空间 / 工作区上下文");
    click('#companion-root [data-act="toggle-companion"]');
    expect(!$("#companion-root .companion"), "悬浮窗未关闭");
    click('[data-act="toggle-companion"]');
    expect($("#companion-root .companion"), "设置页开关未打开悬浮窗");
    click('[data-act="pref-toggle|compact"]');
    expect(doc.body.classList.contains("compact"), "紧凑模式未生效");
    click('[data-act="pref-toggle|compact"]');
    expect(!doc.body.classList.contains("compact"), "紧凑模式未关闭");
    click('[data-act="pref-toggle|autoStart"]');
    expect($('[data-act="pref-toggle|autoStart"]').getAttribute("aria-checked") === "false", "开机自启开关未切换");
    click('[data-act="pref-toggle|autoStart"]');
    click('[data-act="toggle-theme"]');
    expect(!doc.documentElement.classList.contains("dark"), "主题未切到浅色");
    click('[data-act="toggle-theme"]');
    expect(doc.documentElement.classList.contains("dark"), "主题未切回深色");
    return "shell+settings ok";
  });

  check("补齐：账号搜索筛选 / 添加测通 / 设为当前 / 签到 / 重登", () => {
    click('[data-act="nav|accounts"]');
    click('[data-act="account-filter|bad"]');
    expect($$(".acct-card").length === 2, "异常筛选应为 2 张卡");
    click('[data-act="account-filter|all"]');
    setInput("#account-search", "qa-bot");
    expect($$(".acct-card").length === 1, "账号搜索应为 1 张卡");
    click('[data-act="account-clear"]');
    expect($$(".acct-card").length === 4, "清空后应回到 4 张卡");
    click('[data-act="open-add-account"]');
    fill("#acc-email", "new@example.com");
    fill("#acc-note", "冒烟测试号");
    click('[data-act="acc-test"]');
    expect(txt("#acc-test-result").includes("200 OK"), "测通结果未显示");
    click('[data-act="acc-save"]');
    expect($$(".acct-card").length === 5 && txt("#view").includes("new@example.com"), "新账号未出现在列表");
    let card = $$(".acct-card").find((c) => c.textContent.includes("new@example.com"));
    card.querySelector('[data-act^="account-use|"]').click();
    card = $$(".acct-card").find((c) => c.textContent.includes("new@example.com"));
    expect(card.classList.contains("current") && txt("#view").includes("当前账号：new@example.com"), "设为当前账号未生效");
    card.querySelector('[data-act^="account-checkin|"]').click();
    card = $$(".acct-card").find((c) => c.textContent.includes("new@example.com"));
    expect(card.textContent.includes("10"), "签到后积分未增加");
    click('[data-act="open-account|old-acc"]');
    click('[data-act="account-relogin|old-acc"]');
    click('[data-act="close-drawer"]');
    expect(!txt('[data-account="old-acc"]').includes("需重新登录"), "重登后状态未刷新");
    click('[data-act="account-use|jackey"]');
    return "accounts full ok";
  });

  check("补齐：会话项目树 / 筛选 / 搜索 / 续跑 / 导出 / 换绑", () => {
    click('[data-act="nav|sessions"]');
    click('[data-act="session-view|tree"]');
    expect($$("[data-session-group]").length === 2, "项目树应分 2 组");
    click('[data-act="session-view|list"]');
    click('[data-act="session-filter|cold"]');
    expect($$(".session-card").length === 2, "缓存冷筛选应为 2 条");
    click('[data-act="session-filter|all"]');
    setInput("#session-search", "网关");
    expect($$(".session-card").length === 1, "会话搜索应为 1 条");
    click('[data-act="session-clear"]');
    click('[data-act="resume-session|s1"]');
    expect(txt('[data-session="s1"]').includes("续跑中"), "续跑标记未出现");
    click('[data-act="export-all"]');
    expect(txt("#view").includes("已导出 5 / 5"), "批量导出计数未更新");
    click('[data-act="open-impact|s1"]');
    expect(txt("#drawer-root").includes("换绑到 qa-bot"), "影响抽屉缺换绑按钮");
    click('[data-act="session-rebind|s1"]');
    expect(txt('[data-session="s1"]').includes("绑定 qa-bot@example.com"), "换绑后账号未更新");
    return "sessions full ok";
  });

  check("补齐：网关密钥 / 模型 / 池 / 日志 / 启停 / 统一网关命名空间", () => {
    click('[data-act="nav|gateway"]');
    click('[data-act="gw-sub|keys"]');
    click('[data-act="open-key-new"]');
    fill("#key-name", "smoke-key");
    fill("#key-budget", "$5 / 月");
    click('[data-act="save-key"]');
    expect($$("[data-key]").length === 3 && txt("#view").includes("smoke-key"), "新建密钥未出现");
    expect(txt('[data-key="k3"] [data-role="key-token"]').includes("••••"), "新 Key 默认应脱敏");
    click('[data-act="key-reveal|k3"]');
    expect(!txt('[data-key="k3"] [data-role="key-token"]').includes("••••"), "显示 Key 未生效");
    click('[data-act="key-reveal|k3"]');
    click('[data-act="key-toggle|k3"]');
    expect(txt('[data-key="k3"]').includes("已停用"), "Key 停用未生效");
    click('[data-act="gw-sub|models"]');
    click('[data-act="sync-prices"]');
    expect(txt('[data-role="price-sync"]').includes("已同步"), "价格同步状态未更新");
    click('[data-act="model-toggle|wb-cn/glm-4v-plus"]');
    expect($('[data-model="wb-cn/glm-4v-plus"] .switch').getAttribute("aria-checked") === "true", "模型启用开关未生效");
    click('[data-act="gw-sub|pool"]');
    click('[data-act="pool-toggle|qa-bot"]');
    expect(txt('[data-pool="qa-bot"]').includes("已排除"), "账号池排除未生效");
    click('[data-act="pool-toggle|qa-bot"]');
    expect(txt('[data-pool="qa-bot"]').includes("在池"), "账号池恢复未生效");
    click('[data-act="pool-setting|failover"]');
    expect($('[data-act="pool-setting|failover"]').classList.contains("primary"), "池自动换号设置未切换");
    click('[data-act="gw-sub|logs"]');
    click('[data-act="log-filter|switched"]');
    expect($$('[data-act^="open-trace|"]').length === 2, "换号日志筛选应为 2 条");
    setInput("#log-search", "qwen");
    expect($$('[data-act^="open-trace|"]').length === 1, "日志搜索应为 1 条");
    click('[data-act="log-clear"]');
    expect($$('[data-act^="open-trace|"]').length === 5, "日志清空后应回到 5 条");
    click('[data-act="gw-sub|overview"]');
    click('[data-act="gw-toggle"]');
    expect(txt("#view").includes("已停止"), "网关停止状态未显示");
    click('[data-act="gw-toggle"]');
    click('[data-act="gw-failover"]');
    expect($('[data-act="gw-failover"]').getAttribute("aria-checked") === "true", "自动切换开关未生效");
    click('[data-act="gw-type|unified"]');
    click('[data-act="gw-sub|u-ns"]');
    click('[data-act="ns-toggle|wb-global"]');
    expect(txt('[data-ns="wb-global"]').includes("已停用"), "命名空间开关未生效");
    click('[data-act="gw-type|independent"]');
    return "gateway full ok";
  });

  check("补齐：规则新建编辑删除 / 中间件排序超时 / 路由组 / 仿真回滚", () => {
    click('[data-act="nav|routing"]');
    click('[data-act="route-tab|rules"]');
    click('[data-act="rule-toggle|expiring-first"]');
    expect(txt('[data-rule="expiring-first"]').includes("已停用"), "规则停用未生效");
    click('[data-act="rule-toggle|expiring-first"]');
    click('[data-act="open-rule|night-cheap"]');
    fill("#rule-name", "非高峰低成本（改）");
    click('[data-act="save-rule"]');
    expect(txt('[data-rule="night-cheap"]').includes("非高峰低成本（改）") && txt('[data-rule="night-cheap"]').includes("草稿"), "规则编辑保存失败");
    click('[data-act="open-rule|new"]');
    fill("#rule-id", "smoke-rule");
    fill("#rule-name", "冒烟规则");
    fill("#rule-order", "60");
    fill("#rule-when", "client = codex");
    fill("#rule-then", "prefer 低成本组");
    click('[data-act="save-rule"]');
    expect($$(".rule-card").length === 5 && txt('[data-rule="smoke-rule"]').includes("草稿"), "新建草稿未出现");
    click('[data-act="rule-delete|smoke-rule"]');
    expect($$(".rule-card").length === 4, "删除草稿未生效");
    click('[data-act="route-tab|mw"]');
    click('[data-act="mw-up|mw-history-trim"]');
    expect($$(".mw-row")[3].getAttribute("data-mw") === "mw-history-trim", "中间件上移未生效");
    click('[data-act="open-mw-config|mw-history-trim"]');
    fill("#mw-timeout-input", "120");
    click('[data-act="save-mw-config"]');
    expect(txt('[data-mw="mw-history-trim"]').includes("timeoutMs 120"), "中间件超时配置未生效");
    click('[data-act="mw-reset-order"]');
    expect($$(".mw-row")[4].getAttribute("data-mw") === "mw-history-trim", "中间件顺序未恢复");
    click('[data-act="route-tab|groups"]');
    expect($$("[data-group]").length === 3, "路由组初始应 3 个");
    click('[data-act="group-toggle|batch"]');
    expect(txt('[data-group="batch"]').includes("已启用"), "路由组开关未生效");
    click('[data-act="open-group-new"]');
    fill("#group-id", "smoke");
    fill("#group-name", "冒烟组");
    fill("#group-members", "wb-cn/deepseek-chat");
    click('[data-act="save-group"]');
    expect($('[data-group="smoke"]'), "新建路由组未出现");
    click('[data-act="group-delete|smoke"]');
    expect(!$('[data-group="smoke"]'), "路由组删除未生效");
    click('[data-act="route-tab|sim"]');
    click('[data-act="sim-toggle"]');
    click('[data-act="sim-apply"]');
    expect(txt("#view").includes("已应用"), "候选规则应用失败");
    click('[data-act="sim-revert"]');
    expect(txt("#toasts").includes("已撤回应用到草稿"), "回滚提示未出现");
    click('[data-act="route-tab|rules"]');
    expect(txt('[data-rule="night-cheap"]').includes("草稿"), "回滚后应回到草稿");
    return "routing full ok";
  });

  check("补齐：配置与接入 Profile / 覆写层 / Wiring 预检 / MCP / 提示词 / 技能 / 预设包", () => {
    click('[data-act="nav|config"]');
    click('[data-act="config-tab|project"]');
    click('[data-act="open-profile"]');
    fill("#profile-json", "{bad");
    click('[data-act="save-profile"]');
    expect(txt("#profile-error").includes("校验失败"), "非法 JSON 应显示错误");
    fill("#profile-json", JSON.stringify({ schemaVersion: 1, project: "workbuddy-switch", model: "wb-cn/deepseek-chat", mcpServers: ["filesystem"], rules: ["code-review-style"], routeRules: ["night-cheap"], middleware: { "history-trim": { enabled: true } } }, null, 2));
    click('[data-act="save-profile"]');
    expect(!$("#drawer-root .drawer") && txt("#view").includes("wb-cn/deepseek-chat"), "Profile 保存未生效");
    click('[data-act="open-profile-local"]');
    fill("#profile-local-json", '{"model":"wb-cn/deepseek-chat","middleware":{"history-trim":{"enabled":true}}}');
    click('[data-act="save-profile-local"]');
    expect(txt("#view").includes("profile.local.json") && txt("#view").includes("已创建"), "个人覆写层未创建");
    click('[data-act="profile-local-delete"]');
    expect(txt("#view").includes("未创建"), "个人覆写层未删除");
    click('[data-act="config-tab|wiring"]');
    click('[data-act="client-plan|opencode"]');
    expect(txt("#drawer-root").includes("预检计划"), "Wiring 预检抽屉未打开");
    click('[data-act="client-apply|opencode"]');
    expect(!$("#drawer-root .drawer"), "预检应用后抽屉未关闭");
    click('[data-act="client-restore|opencode"]');
    expect(txt('[data-client-row="opencode"] [data-role="client-status"]').includes("未接入"), "Wiring 还原未生效");
    click('[data-act="client-apply|opencode"]');
    expect(txt('[data-client-row="opencode"] [data-role="client-status"]').includes("无漂移"), "Wiring 重新应用未生效");
    click('[data-act="config-tab|library"]');
    click('[data-act="open-mcp-add"]');
    fill("#mcp-name", "memory");
    fill("#mcp-target", "npx -y @modelcontextprotocol/server-memory");
    click('[data-act="save-mcp"]');
    expect(txt('[data-mcp="memory"]').includes("not-wired"), "MCP 添加未出现");
    click('[data-act="mcp-sync|memory"]');
    expect(txt('[data-mcp="memory"]').includes("wired"), "MCP 同步未生效");
    click('[data-act="mcp-test|memory"]');
    click('[data-act="mcp-sync|github"]');
    expect(txt('[data-mcp="github"]').includes("wired"), "github 漂移未修复");
    click('[data-act="open-prompt-add"]');
    fill("#prompt-name", "冒烟提示词");
    fill("#prompt-desc", "测试描述");
    click('[data-act="save-prompt"]');
    expect($$("[data-prompt]").length === 4 && txt("#view").includes("冒烟提示词"), "提示词添加未生效");
    click('[data-act="prompt-toggle|code-review-style"]');
    expect(txt('[data-prompt="code-review-style"]').includes("未安装"), "提示词开关未生效");
    click('[data-act="prompt-toggle|code-review-style"]');
    click('[data-act="skill-toggle|ui-audit"]');
    expect(txt('[data-skill="ui-audit"]').includes("已安装"), "技能开关未生效");
    click('[data-act="config-tab|presets"]');
    click('[data-act="preset-preview|cn-daily"]');
    expect(txt("#drawer-root").includes("导入预设包"), "预设包预览抽屉缺导入按钮");
    click('[data-act="preset-import|cn-daily"]');
    expect(txt('[data-preset="cn-daily"]').includes("已导入"), "预设包导入状态未更新");
    click('[data-preset="privacy-first"] [data-act="preset-import|privacy-first"]');
    click('[data-act="nav|trust"]');
    click('[data-act="trust-tab|mask"]');
    expect(txt(".mask-panel.masked").includes("err.privacy.blocked"), "隐私优先预设未切到 block");
    click('[data-act="mask-mode|mask"]');
    click('[data-act="nav|config"]');
    click('[data-act="config-tab|presets"]');
    click('[data-preset="night-batch"] [data-act="preset-import|night-batch"]');
    expect(txt('[data-preset="night-batch"]').includes("已导入"), "夜间批处理预设未导入");
    return "config full ok";
  });

  check("补齐：自动化编辑 / 立即运行 / 通知渠道配置与测试", () => {
    click('[data-act="nav|automation"]');
    click('[data-act="open-auto-edit|quota-expire"]');
    fill("#auto-name", "额度临期提醒 v2");
    click('[data-act="save-auto"]');
    expect(txt('[data-auto="quota-expire"]').includes("额度临期提醒 v2"), "自动化规则编辑未生效");
    click('[data-act="auto-run|quota-expire"]');
    expect(txt("#view").includes("已发送 · 飞书"), "立即运行未写入运行历史");
    click('[data-act="notify-toggle|wecom"]');
    expect(txt('[data-notify="wecom"]').includes("已启用"), "通知渠道启用未生效");
    click('[data-act="open-notify-config|wecom"]');
    fill("#notify-url", "https://qyapi.example.com/hook/abc");
    click('[data-act="save-notify"]');
    expect(txt('[data-notify="wecom"]').includes("qyapi.example.com"), "通知配置 URL 未保存");
    click('[data-act="notify-test|wecom"]');
    expect(txt('[data-notify="wecom"]').includes("测试发送成功"), "通知测试状态未更新");
    return "automation full ok";
  });

  check("补齐：扩展详情抽屉 / 运行时热重载", () => {
    click('[data-act="nav|plugins"]');
    click('[data-act="plugin-tab|installed"]');
    click('[data-act="plugin-filter|all"]');
    click('[data-plugin="platform-workbuddy"] [data-act^="plugin-detail|"]');
    expect(txt("#drawer-root").includes("platform-workbuddy") && txt("#drawer-root").includes("扩展 id") && txt('[data-role="plugin-tech"]').includes("runtime"), "扩展详情抽屉缺信息");
    click('[data-act="close-drawer"]');
    click('[data-act="plugin-tab|runtime"]');
    expect(txt('[data-role="plugin-snapshot"]').includes("快照 v4"), "初始快照版本错误");
    click('[data-act="plugin-reload"]');
    expect(txt('[data-role="plugin-snapshot"]').includes("快照 v5"), "热重载未提升快照版本");
    return "plugins extras ok";
  });

  check("补齐：遮罩三态 / 自定义规则 / 审计筛选 / 诊断选项 / 出站 / 同步 / 备份", () => {
    click('[data-act="nav|trust"]');
    click('[data-act="trust-tab|mask"]');
    click('[data-act="mask-mode|warn"]');
    expect(txt("#view").includes("warn · 仅警示") && txt(".mask-panel.masked").includes("sk-live-7f3a9c2e"), "warn 模式应显示原文与警示");
    click('[data-act="mask-mode|block"]');
    expect(txt(".mask-panel.masked").includes("err.privacy.blocked") && !txt(".mask-panel.masked").includes("sk-live-7f3a9c2e"), "block 模式应阻断且不出现原文");
    click('[data-act="open-mask-rule"]');
    fill("#mask-label", "内部代号");
    fill("#mask-pattern", "Project-X");
    click('[data-act="save-mask-rule"]');
    expect(txt("#view").includes("自定义 1 条") && txt('[data-mask-rule="0"]').includes("Project-X"), "自定义遮罩规则未添加");
    click('[data-act="mask-rule-del|0"]');
    expect(txt("#view").includes("自定义 0 条"), "自定义遮罩规则未删除");
    click('[data-act="mask-mode|mask"]');
    expect(txt(".mask-panel.masked").includes("{{KEY_7K2M9QXR}}"), "切回 mask 模式失败");
    click('[data-act="trust-tab|audit"]');
    setInput("#audit-search", "Project-X");
    expect(txt('[data-role="audit-table"]').includes("Project-X"), "审计搜索未过滤到自定义遮罩记录");
    click('[data-act="audit-clear"]');
    click('[data-act="trust-tab|diag"]');
    const perf = $('[data-diag-opt="perf"]');
    perf.checked = true;
    perf.dispatchEvent(new w.Event("change", { bubbles: true }));
    expect(txt('[data-act="gen-diag"]').includes("202 KB"), "诊断选项未影响体积");
    click('[data-act="gen-diag"]');
    expect(txt('[data-role="diag-result"]').includes("202 KB") && txt('[data-role="diag-result"]').includes("原值 0 命中"), "诊断包结果未反映选项");
    click('[data-act="trust-tab|egress"]');
    click('[data-act="egress-toggle|unknown"]');
    expect(txt('[data-egress="unknown"]').includes("异常外联") && txt("#view").includes("建议立即阻止"), "异常外联允许后未告警");
    click('[data-act="egress-toggle|unknown"]');
    expect(txt('[data-egress="unknown"]').includes("已阻止"), "外联阻止未生效");
    click('[data-act="egress-refresh"]');
    click('[data-act="trust-tab|sync"]');
    click('[data-act="open-sync-config"]');
    fill("#sync-endpoint", "https://dav.example.com/buddy");
    click('[data-act="save-sync"]');
    expect(txt("#view").includes("已配置 · WebDAV") && txt("#view").includes("dav.example.com"), "同步配置未保存");
    click('[data-act="sync-now"]');
    expect(txt("#view").includes("已同步（加密）"), "立即同步未更新状态");
    click('[data-act="remote-pairing"]');
    expect(/^\d{6}$/.test(txt('[data-role="pairing-code"]').trim()), "配对码应为 6 位数字");
    click('[data-act="close-drawer"]');
    expect(txt("#view").includes("当前配对码"), "配对码未回显到卡片");
    click('[data-act="export-backup"]');
    expect(txt("#view").includes("已导出"), "备份导出状态未更新");
    click('[data-act="open-backup-import"]');
    expect(txt("#drawer-root").includes("事务导入"), "备份导入抽屉缺事务说明");
    click('[data-act="backup-import"]');
    expect(!$("#drawer-root .drawer"), "备份导入后抽屉未关闭");
    return "trust full ok";
  });

  check("v3 重新设计：版本标识 / 壳层品牌 / 设计说明抽屉 / 自包含样式层", () => {
    expect(doc.body.getAttribute("data-prototype-version") === "v3", "缺少 data-prototype-version=v3");
    expect(txt("#sidebar .brand").includes("Buddy Switch") && txt("#sidebar .brand").includes("v3"), "侧栏品牌未更新为 v3");
    expect($(".brand-mark") && $(".brand-mark").textContent.trim() === "BS", "缺少品牌标记");
    expect($(".side-status") && txt(".side-status").includes("网关"), "侧栏缺网关状态卡");
    click('[data-act="open-design-notes"]');
    const notes = txt("#drawer-root");
    expect(notes.includes("v3 重新设计说明") && notes.includes("X2 终端续跑") && notes.includes("企业 CA") && notes.includes("WS-2"), "设计说明抽屉缺 v3 / Wave 10 覆盖");
    click('[data-act="close-drawer"]');
    expect(!$("#drawer-root .drawer"), "设计说明抽屉未关闭");
    const src = dom.__source;
    expect(src.includes("v3 重新设计层") && src.includes("--axis-data") && src.includes(".resume-pop") && src.includes(".tls-grid") && src.includes(".v3-hero"), "缺少 v3 样式层或新增组件样式");
    expect(!/<script[^>]+src=|<link[^>]+stylesheet|<img[^>]+src=/i.test(src), "v3 不得引入外链资源");
    return "v3 shell + notes ok";
  });

  check("Wave 10 · X2 终端续跑：已知客户端可复制命令，未知客户端 fail-closed 隐藏", () => {
    click('[data-act="nav|sessions"]');
    click('[data-act="session-view|list"]');
    if ($('[data-act="session-clear"]')) click('[data-act="session-clear"]');
    const s1 = $('[data-session="s1"]');
    const s3 = $('[data-session="s3"]');
    const s4 = $('[data-session="s4"]');
    const s5 = $('[data-session="s5"]');
    expect(s1.getAttribute("data-resume-client") === "claude-code" && s3.getAttribute("data-resume-client") === "codex", "已知客户端标记错误");
    expect(s4.getAttribute("data-resume-client") === "unknown" && s5.getAttribute("data-resume-client") === "unknown", "未知客户端应标为 unknown");
    expect(!!s1.querySelector(".resume-btn") && !!s3.querySelector(".resume-btn"), "Claude Code / Codex 会话应显示终端续跑");
    expect(!s4.querySelector(".resume-btn") && !s5.querySelector(".resume-btn"), "未知客户端不得渲染终端续跑入口（fail-closed）");
    expect(txt("#view").includes("fail-closed") && txt('[data-role="resume-rule"]').includes("claude-code") && txt('[data-role="resume-rule"]').includes("codex"), "连续性提示缺 X2 fail-closed 说明");
    s1.querySelector(".resume-btn").click();
    expect(!!$('[data-role="resume-pop"]'), "点击终端续跑未展开命令菜单");
    expect(txt('[data-role="resume-cmd"]').trim() === "claude --resume a7f3c2d1-9b4e-4c6a-8f21-0d5e6b7c8a91", "Claude 续跑命令不正确：" + txt('[data-role="resume-cmd"]'));
    click('[data-act="copy-resume|s1"]');
    let ts = $$(".toast");
    expect(ts.length && ts[ts.length - 1].textContent.includes("已复制终端续跑命令：claude --resume a7f3c2d1-9b4e-4c6a-8f21-0d5e6b7c8a91"), "复制 Claude 续跑命令 toast 缺失");
    $('[data-session="s3"] .resume-btn').click();
    expect(txt('[data-role="resume-cmd"]').trim() === "codex resume c9d1e3f5-7a2b-4c6d-8e0f-1a3b5c7d9e21", "Codex 续跑命令不正确：" + txt('[data-role="resume-cmd"]'));
    click('[data-act="copy-resume|s3"]');
    ts = $$(".toast");
    expect(ts.length && ts[ts.length - 1].textContent.includes("codex resume c9d1e3f5-7a2b-4c6d-8e0f-1a3b5c7d9e21"), "复制 Codex 续跑命令 toast 缺失");
    click('[data-act="resume-menu|s3"]');
    expect(!$('[data-role="resume-pop"]'), "终端续跑菜单未收起");
    click('[data-act="session-view|tree"]');
    expect(!!$('[data-session="s1"] .resume-btn') && !$('[data-session="s4"] .resume-btn'), "项目树视图未沿用 fail-closed 终端续跑入口");
    click('[data-act="session-view|list"]');
    return "claude + codex resume / unknown hidden";
  });

  check("Wave 10 · WS-28 企业 CA：带路径校验 / 失败保留旧值 / 清除回系统根 / 保留重定向限制", () => {
    click('[data-act="nav|gateway"]');
    click('[data-act="gw-type|independent"]');
    click('[data-act="gw-sub|overview"]');
    const cardSel = '[data-role="tls-card"]';
    let t = txt(cardSel);
    expect(t.includes("上游 TLS 与企业 CA") && t.includes("使用系统根证书") && t.includes("未配置"), "网关概览缺 TLS / 企业 CA 卡或初始态错误");
    expect(t.includes("仅同主机") && t.includes("最多 3 跳"), "TLS 卡缺 WS-4 重定向限制说明");
    click('[data-act="open-tls"]');
    expect(txt("#drawer-root").includes("upstream_ca_path") && txt("#drawer-root").includes("danger_accept_invalid_certs"), "企业 CA 抽屉缺配置字段或安全边界说明");
    click('[data-act="tls-fill|good"]');
    expect($("#tls-ca-input").value.endsWith("ca-bundle.pem"), "示例路径未填入");
    click('[data-act="save-tls"]');
    expect(!$("#drawer-root .drawer"), "保存企业 CA 后抽屉未关闭");
    t = txt(cardSel);
    expect(t.includes("企业 CA 已加载 · 2 张") && t.includes("ca-bundle.pem"), "企业 CA 保存后状态未更新：" + t.slice(0, 120));
    expect(t.includes("仅同主机") && t.includes("最多 3 跳") && t.includes("保留同一 TLS 客户端策略"), "保存企业 CA 后重定向限制说明丢失");
    click('[data-act="nav|trust"]');
    click('[data-act="trust-tab|audit"]');
    expect(txt('[data-role="audit-table"]').includes("upstream_ca_path = C:\\ProgramData\\Corp\\ca-bundle.pem"), "企业 CA 保存未写入审计");
    click('[data-act="nav|gateway"]');
    click('[data-act="gw-sub|overview"]');
    click('[data-act="open-tls"]');
    fill("#tls-ca-input", "C:\\ProgramData\\Corp\\broken-ca.pem");
    click('[data-act="save-tls"]');
    expect(!!$("#drawer-root .drawer") && txt('[data-role="tls-error"]').includes("C:\\ProgramData\\Corp\\broken-ca.pem"), "损坏 PEM 应留在抽屉并带完整路径报错");
    expect(txt('[data-role="tls-error"]').includes("已保留上一次有效配置"), "校验失败未说明保留旧配置");
    expect(txt(cardSel).includes("企业 CA 已加载 · 2 张") && txt(cardSel).includes("ca-bundle.pem"), "校验失败后旧的有效配置被破坏");
    fill("#tls-ca-input", "C:\\ProgramData\\Corp\\missing.pem");
    click('[data-act="save-tls"]');
    expect(txt('[data-role="tls-error"]').includes("文件不存在") && txt('[data-role="tls-error"]').includes("missing.pem"), "缺文件错误应带路径");
    click('[data-act="tls-fill|bad"]');
    expect($("#tls-ca-input").value.endsWith("broken-ca.pem"), "故障示例路径未填入");
    click('[data-act="clear-tls"]');
    expect(!$("#drawer-root .drawer"), "清除企业 CA 后抽屉未关闭");
    t = txt(cardSel);
    expect(t.includes("使用系统根证书") && t.includes("未配置") && !$('[data-role="tls-last-error"]'), "清除企业 CA 后未回到系统根证书");
    click('[data-act="nav|overview"]');
    expect(txt("#view").includes("上游 TLS") && txt("#view").includes("系统根证书"), "概览运行状态未同步 TLS 状态");
    return "custom CA / bad PEM / missing / clear ok";
  });

  check("Wave 10 · WS-2 切号存活确认：设为当前 → 存活 + 登录态生效 + 详情与审计", () => {
    click('[data-act="nav|accounts"]');
    const before = $('[data-role="switch-survival"]');
    expect(!!before && before.textContent.includes("存活"), "账号页缺切号存活确认状态");
    const targetCard = $$(".acct-card").find((c) => !c.classList.contains("current") && c.querySelector('[data-act^="account-use|"]'));
    expect(!!targetCard, "找不到可切换的非当前账号");
    const email = targetCard.querySelector(".acct-name").textContent.trim().split(/\s+/)[0];
    const id = targetCard.getAttribute("data-account");
    targetCard.querySelector('[data-act^="account-use|"]').click();
    const afterCard = $(`[data-account="${id}"]`);
    expect(afterCard.classList.contains("current") && afterCard.textContent.includes("切号已确认"), "切号后未标记已确认");
    expect(txt('[data-role="switch-survival"]').includes("存活 / 登录态已确认"), "切号确认状态 chip 未更新");
    const ts = $$(".toast");
    expect(ts.length && ts[ts.length - 1].textContent.includes("存活确认通过") && ts[ts.length - 1].textContent.includes("登录态已生效"), "切号 toast 未包含存活 / 登录态确认");
    afterCard.querySelector('[data-act^="open-account|"]').click();
    const d = txt("#drawer-root");
    expect(d.includes("切号存活确认（WS-2）") && d.includes("上游 200 存活探测") && d.includes("登录态生效") && d.includes("最近切号"), "账号详情抽屉缺切号存活确认链");
    click('[data-act="close-drawer"]');
    click('[data-act="nav|trust"]');
    click('[data-act="trust-tab|audit"]');
    expect(txt('[data-role="audit-table"]').includes("存活确认通过") && txt('[data-role="audit-table"]').includes(email), "切号确认未写入审计");
    return "switch survival confirmed";
  });

  dom.window.close();
  const failed = results.filter((r) => !r.ok);
  console.log(`\n${results.length - failed.length} passed / ${failed.length} failed`);
  process.exit(failed.length ? 1 : 0);
})().catch((error) => {
  console.error(error);
  process.exit(1);
});