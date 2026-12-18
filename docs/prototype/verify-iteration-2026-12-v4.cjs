#!/usr/bin/env node
/* 原型验收：迭代功能逻辑与交互原型 v4（2026-12-18）
 *
 * 除 v3 已有的工作台 / 连接 / 配置 / 治理行为外，重点验收 v4 新增与重构：
 *   ① 壳层与平台上下文：4 组 10 目的地 + 设置；顶栏只保留账号空间，无工作区 chip / 自动跟随开关；
 *      5 个账号空间按平台分组，插件功能数可见
 *   ② 平台功能插件贡献：WorkBuddy 17 / Trae 10 / Qoder 6 项 ready；
 *      配置与接入 / 自动化 / 隐私与安全 的目的地双层导航（平台功能 + 通用能力）
 *   ③ WorkBuddy 插件分区：账号与登录 / 客户端 / CodeBuddy CLI；计划任务 5 类 / 签到与积分 / 通知中心；
 *      权限与诊断 / 日志 / 存储与缓存；插件管理
 *   ④ Trae / Qoder 插件分区：快照 / 路径 / 网络 / 签到 / JWT 续期 / 能力矩阵 / 设备重置；Qoder 本地来源 / 出站代理 / 令牌保活
 *   ⑤ 外部平台（豆包）：五个目的地诚实占位，不伪造入口
 *   ⑥ 通用能力未回归：项目配置在配置与接入页内管理（绑定 / 解绑 / 继承链）、边界说明、自动化规则新建、
 *      隐私遮罩 / 脱敏诊断 / 只读拦截、路由 What-if、请求解释、网关、账号存活确认、会话连续性、扩展授权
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
  console.log("\n迭代功能逻辑与交互原型 v4（2026-12）· 行为验收\n");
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
  const nav = (dest) => click(`[data-act="nav|${dest}"]`);
  const pickScope = (scope) => {
    click('[data-act="popover|scope"]');
    const item = doc.querySelector(`[data-act="pick-scope|${scope}"]`);
    if (!item) throw new Error("找不到账号空间：" + scope);
    item.click();
  };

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

  check("壳层：四组导航 + 10 目的地 + 设置（11 个 nav-item）与上下文", () => {
    expect($$(".nav-item").length === 11, "nav-item 数量=" + $$(".nav-item").length);
    const groups = $$(".nav-group-label").map((g) => g.textContent.trim());
    expect(groups.join("/") === "工作台/连接/配置/安全与扩展", "分组=" + groups.join("/"));
    const t = txt("#topbar");
    expect(t.includes("账号空间") && t.includes("WorkBuddy 国内版"), "顶栏缺账号空间");
    expect(!$('[data-act="popover|project"]') && !t.includes("工作区") && !t.includes("自动跟随"), "顶栏不应再有工作区控件 / 全局·自动跟随开关");
    expect(txt('[data-role="overview-plugin"]').includes("WorkBuddy 平台插件") && txt('[data-role="overview-plugin"]').includes("17 项 ready"), "概览缺平台插件状态");
    click('#topbar [data-act="toggle-companion"]');
    const comp = txt("#companion-root");
    expect(comp.includes("今日请求") && !comp.includes("工作区"), "悬浮窗不应显示工作区");
    click('#companion-root [data-act="toggle-companion"]');
    return "shell ok";
  });

  check("账号空间菜单：5 个空间按平台分组，插件功能数与外部占位说明可见", () => {
    click('[data-act="popover|scope"]');
    const items = $$('[data-act^="pick-scope|"]');
    expect(items.length === 5, "账号空间菜单应为 5 项，实际 " + items.length);
    const menu = txt(".ctx-menu");
    ["WorkBuddy 国内版", "WorkBuddy 国际版", "Trae 国内版", "Qoder 国内版", "豆包（外部平台）"].forEach((k) => expect(menu.includes(k), "缺空间：" + k));
    expect(menu.includes("17 项插件功能") && menu.includes("10 项插件功能") && menu.includes("6 项插件功能"), "菜单未显示平台插件功能数");
    expect(menu.includes("5 目的地占位回落") && menu.includes("UI 壳层始终归内核"), "菜单缺外部占位或边界说明");
    click('.ctx-menu [data-act="open-axes"]');
    const axes = txt("#drawer-root");
    expect(axes.includes("边界说明") && axes.includes("项目 Profile") && axes.includes("不是顶栏开关") && axes.includes("不是插件"), "边界说明抽屉内容不符");
    click('[data-act="close-drawer"]');
    expect(!$("#drawer-root .drawer"), "边界说明抽屉未关闭");
    return "5 scopes grouped + axes help ok";
  });

  check("WorkBuddy 配置与接入：插件贡献 3 分区 + 通用能力 4 分区切换", () => {
    nav("config");
    expect(txt("#view h1") === "配置与接入", "标题错误");
    const hero = txt('[data-role="plugin-contrib"]');
    expect(hero.includes("WorkBuddy 平台插件") && hero.includes("已注册") && hero.includes("17 项 ready"), "缺 WorkBuddy 插件贡献条");
    expect($$('[data-role="nav-group-plugin"] .v4-subtab').map((x) => x.textContent.trim()).join("/") === "账号与登录/客户端/CodeBuddy CLI", "平台功能分区不符");
    expect($$('[data-role="nav-group-generic"] .v4-subtab').length === 4, "通用能力应为 4 个 tab");
    expect(txt('[data-role="platform-section"]').includes("账号库与切换"), "默认应落账号与登录分区");
    click('[data-act="v4-tab|config:client"]');
    expect(txt('[data-role="platform-section"]').includes("外部 Agent 会话监听"), "客户端分区未渲染");
    click('[data-act="v4-toggle|wbAgentWatch"]');
    expect($('[data-setting="wbAgentWatch"] .switch').getAttribute("aria-checked") === "false", "Agent 监听开关未切换");
    click('[data-act="v4-tab|config:cli"]');
    expect(txt('[data-role="platform-section"]').includes("CodeBuddy CLI 接入方式"), "CLI 分区未渲染");
    click('[data-act="v4-cli-mode|file"]');
    expect($('[data-act="v4-cli-mode|file"]').getAttribute("aria-pressed") === "true", "配置文件模式未选中");
    click('[data-act="v4-tab|config:gen:project"]');
    expect(txt("#view").includes("当前项目：workbuddy-switch") && txt("#view").includes("生效配置与继承链") && $$(".inherit-row").length === 5, "项目配置未渲染 / 继承链错误");
    expect(txt('[data-role="plugin-contrib"]').includes("WorkBuddy 平台插件"), "切通用能力后插件来源应一直可见");
    click('[data-act="pick-project|none"]');
    expect(txt("#view").includes("未绑定项目") && txt("#view").includes("全局 / 账号空间默认配置"), "解除项目绑定后未回到全局 / 账号空间默认空态");
    expect(!$(".inherit-row") && !$('[data-role="plugin-contrib"] .chip.info'), "未绑定项目不应显示项目覆盖继承链");
    click('[data-act="pick-project|workbuddy-switch"]');
    expect(txt("#view").includes("生效配置与继承链") && $$(".inherit-row").length === 5, "在配置页重新打开项目后继承链未恢复");
    return "WB config ok";
  });

  check("WorkBuddy 自动化：计划任务 5 类 / 签到与积分 / 通知中心 + 通用规则", () => {
    nav("automation");
    expect(txt('[data-role="plugin-contrib"]').includes("WorkBuddy 平台插件"), "缺插件贡献条");
    expect($$(".v4-task-row").length === 5, "定时任务应为 5 类，实际 " + $$(".v4-task-row").length);
    click('[data-act="v4-toggle|wbTaskRotate"]');
    expect($('[data-setting="wbTaskRotate"] .switch') || $('[data-act="v4-toggle|wbTaskRotate"]'), "任务开关未渲染");
    click('[data-act="v4-run|schedule"]');
    expect(txt("#view").includes("刚刚 · 成功"), "立即运行未更新最近运行");
    click('[data-act="v4-tab|automation:checkin"]');
    const ck = txt('[data-role="platform-section"]');
    expect(ck.includes("自动旅行") && ck.includes("自动轮换") && ck.includes("自动签到"), "签到与积分分区缺配置卡");
    click('[data-act="v4-tab|automation:notifications"]');
    expect($$("[data-notify]").length === 6, "通知渠道应为 6 行");
    click('[data-act="v4-tab|automation:gen:rules"]');
    expect($$("[data-auto]").length === 3, "通用自动化规则应为 3 条");
    click('[data-act="gen-auto-new"]');
    expect(txt("#drawer-root").includes("内置安全动作") && txt("#drawer-root").includes("不允许任意脚本"), "新建规则抽屉缺动作边界");
    click('[data-act="save-auto"]');
    expect(!$("#drawer-root .drawer"), "保存后抽屉应关闭");
    expect(txt("#view").includes("配置漂移提醒（新）"), "新规则未出现在列表");
    click('[data-act="auto-toggle|new-rule"]');
    expect($('[data-auto="new-rule"] .switch').getAttribute("aria-checked") === "true", "新规则开关未生效");
    click('[data-act="v4-tab|automation:gen:runs"]');
    expect(txt("#view").includes("运行历史") && txt("#view").includes("通知渠道"), "通用运行历史未渲染");
    return "WB automation ok";
  });

  check("WorkBuddy 隐私与安全：权限与诊断 / 日志 / 存储与缓存 + 通用隐私能力", () => {
    nav("trust");
    expect(txt('[data-role="plugin-contrib"]').includes("WorkBuddy 平台插件"), "缺插件贡献条");
    expect($$('[data-role="nav-group-plugin"] .v4-subtab').map((x) => x.textContent.trim()).join("/") === "权限与诊断/日志/存储与缓存", "隐私平台分区不符");
    expect(txt('[data-role="platform-section"]').includes("3 / 3 通过"), "权限自检未渲染");
    click('[data-act="v4-action|doctor"]');
    expect(txt("#view").includes("已生成"), "体检报告状态未更新");
    click('[data-act="v4-action|diag"]');
    expect(txt("#view").includes("诊断包已生成到本地"), "诊断包未生成");
    click('[data-act="v4-tab|trust:logs"]');
    expect(txt('[data-role="platform-section"]').includes("凭据健康") && txt("#view").includes("本工具运行日志"), "日志分区未渲染");
    click('[data-act="v4-tab|trust:storage"]');
    expect(txt('[data-role="platform-section"]').includes("缓存与存储"), "存储分区未渲染");
    click('[data-act="v4-action|cache"]');
    expect(txt("#view").includes("已清理"), "缓存清理状态未更新");
    click('[data-act="v4-tab|trust:gen:mask"]');
    expect($$(".mask-panel").length === 2, "通用隐私遮罩未渲染");
    click('[data-act="v4-tab|trust:gen:diag"]');
    click('[data-act="gen-diag"]');
    expect(txt('[data-role="diag-result"]').includes("原值 0 命中"), "通用脱敏诊断包未生成");
    click('[data-act="v4-tab|trust:gen:sync"]');
    click('[data-act="toggle-readonly"]');
    expect($("#readonly-bar").hidden === false && txt("#readonly-bar").includes("只读模式"), "只读带未出现");
    click('[data-act="export-backup"]');
    expect(txt("#toasts").includes("只读模式：写操作已禁用"), "只读下写操作未被拦截");
    click('#readonly-bar [data-act="toggle-readonly"]');
    expect($("#readonly-bar").hidden === true, "退出只读失败");
    return "WB trust + generic privacy ok";
  });

  check("WorkBuddy 扩展：插件管理贡献条 + 既有扩展授权 / 台账 / 撤销", () => {
    nav("plugins");
    expect(txt('[data-role="plugin-contrib"]').includes("WorkBuddy 平台插件") && txt('[data-role="plugin-contrib"]').includes("插件管理"), "扩展页缺插件贡献条");
    expect(txt('[data-plugin="feishu-bridge"]').includes("待授权"), "外部扩展初始应待授权");
    click('[data-plugin="feishu-bridge"] [data-act="open-consent"]');
    click('[data-act="consent|once"]');
    expect(txt('[data-role="plugin-status"]').includes("已授权（仅本次）"), "插件状态未更新");
    click('[data-act="plugin-tab|permissions"]');
    expect(txt("#view").includes("feishu-bridge") && $('[data-act="revoke-plugin"]'), "台账缺授权记录");
    click('[data-act="revoke-plugin"]');
    expect(txt("#view").includes("未加载 · 待授权"), "撤销后未回到待授权");
    click('[data-act="plugin-tab|installed"]');
    return "plugins ok";
  });

  check("Trae 平台插件：配置 / 自动化 / 隐私分区与能力动作", () => {
    pickScope("trae-cn");
    expect(txt("#topbar").includes("Trae 国内版"), "账号空间未切到 Trae");
    nav("config");
    expect(txt('[data-role="plugin-contrib"]').includes("Trae 平台插件") && txt('[data-role="plugin-contrib"]').includes("10 项 ready"), "缺 Trae 插件贡献条");
    expect(txt('[data-role="platform-section"]').includes("登录态快照"), "默认应落 Profiles 快照");
    click('[data-act="v4-tab|config:client"]');
    expect($('[data-v4-input="traePath"]'), "客户端路径输入框缺失");
    fill('[data-v4-input="traePath"]', "D:\\Trae\\Trae.exe");
    click('[data-act="v4-save|traePath"]');
    expect(txt("#toasts").includes("已保存：traePath"), "路径保存未提示");
    click('[data-act="v4-tab|config:network"]');
    expect(txt('[data-role="platform-section"]').includes("代理端口") && txt('[data-role="platform-section"]').includes("代理域名"), "端口与网络分区缺字段");
    nav("automation");
    expect(txt('[data-role="platform-section"]').includes("自动签到排程") && txt('[data-role="platform-section"]').includes("JWT 自动续期排程"), "Trae 自动化默认分区不符");
    click('[data-act="v4-tab|automation:checkin"]');
    expect(txt('[data-role="platform-section"]').includes("跳过今日已签到"), "Trae 签到策略未渲染");
    nav("trust");
    expect(txt('[data-role="platform-section"]').includes("设备标识") && txt('[data-role="platform-section"]').includes("平台能力矩阵"), "Trae 诊断分区未渲染");
    click('[data-act="v4-action|reset"]');
    expect(txt("#view").includes("已重置"), "设备重置状态未更新");
    click('[data-act="v4-tab|trust:logs"]');
    expect($('[data-v4-input="traeLogRetention"]') && txt('[data-role="platform-section"]').includes("日志保留"), "Trae 日志分区未渲染");
    nav("plugins");
    expect(txt('[data-role="plugin-contrib"]').includes("Trae 平台插件"), "Trae 扩展页缺贡献条");
    return "Trae plugin ok";
  });

  check("Qoder 平台插件：三配置分区 / 保活排程 / 无 privacy 分区时回落通用", () => {
    pickScope("qoder-cn");
    expect(txt("#topbar").includes("Qoder 国内版"), "账号空间未切到 Qoder");
    nav("config");
    expect(txt('[data-role="plugin-contrib"]').includes("Qoder 平台插件") && txt('[data-role="plugin-contrib"]').includes("6 项 ready"), "缺 Qoder 插件贡献条");
    expect(txt('[data-role="platform-section"]').includes("入口卡片") && txt('[data-role="platform-section"]').includes("去账号页"), "Qoder 账号入口卡片未渲染");
    click('[data-act="v4-tab|config:client"]');
    expect(txt('[data-role="platform-section"]').includes("本地来源检测"), "Qoder 本地来源检测未渲染");
    click('[data-act="v4-tab|config:network"]');
    expect(txt('[data-role="platform-section"]').includes("国内版出站代理") && txt('[data-role="platform-section"]').includes("国际版出站代理"), "Qoder 出站代理未渲染");
    nav("automation");
    expect(txt('[data-role="platform-section"]').includes("自动签到排程") && txt('[data-role="platform-section"]').includes("令牌保活排程"), "Qoder 排程分区未渲染");
    nav("trust");
    expect(!$('[data-role="nav-group-plugin"]'), "Qoder 不应有隐私平台分区");
    expect(txt('[data-role="nav-group-generic"]').includes("本平台暂无插件分区"), "缺无插件分区说明");
    expect($$(".mask-panel").length === 2, "Qoder 隐私应回落通用遮罩能力");
    nav("plugins");
    expect(txt('[data-role="plugin-contrib"]').includes("Qoder 平台插件"), "Qoder 扩展页缺贡献条");
    return "Qoder plugin ok";
  });

  check("外部平台（豆包）：五个目的地诚实占位，不伪造入口", () => {
    pickScope("doubao");
    expect(txt("#topbar").includes("豆包（外部平台）"), "账号空间未切到豆包");
    const map = { routing: "路由", config: "配置与接入", automation: "自动化", plugins: "扩展", trust: "隐私与安全" };
    Object.keys(map).forEach((dest) => {
      nav(dest);
      expect(txt("#view h1") === map[dest], `外部平台 ${dest} 标题错误`);
      expect($('[data-role="platform-placeholder"]'), `外部平台 ${dest} 缺诚实占位`);
      expect(!$('[data-role="plugin-contrib"]'), `外部平台 ${dest} 不应有插件贡献条`);
      expect(txt("#view").includes("该平台暂未提供"), `外部平台 ${dest} 缺空态说明`);
    });
    nav("overview");
    expect(txt('[data-role="overview-plugin"]').includes("未注册") && txt('[data-role="overview-plugin"]').includes("五个目的地诚实占位"), "外部平台概览插件状态错误");
    nav("settings");
    expect(txt('[data-role="settings-plugins"]').includes("豆包（外部平台）") && txt('[data-role="settings-plugins"]').includes("未注册"), "设置页缺外部平台清单");
    expect(txt('[data-role="settings-plugins"]').includes("17 项") && txt('[data-role="settings-plugins"]').includes("10 项") && txt('[data-role="settings-plugins"]').includes("6 项"), "设置页缺三平台功能数");
    return "external placeholder ok";
  });

  check("切回 WorkBuddy：账号 / 额度 / 会话 / 网关 / 路由 / 设置通用能力不回归", () => {
    pickScope("wb-cn");
    const pages = { overview: "概览", accounts: "账号", quota: "额度", sessions: "会话", gateway: "网关", routing: "路由", settings: "全局设置" };
    Object.keys(pages).forEach((dest) => {
      nav(dest);
      expect(txt("#view h1") === pages[dest], `${dest} 标题错误`);
    });
    nav("accounts");
    expect($$(".acct-card").length === 4, "账号卡应为 4 张");
    click('[data-act="account-use|qa-bot"]');
    expect(txt('[data-role="switch-survival"]').includes("存活"), "切号存活确认未生效");
    click('[data-act="open-account|team-shared"]');
    expect(txt("#drawer-root").includes("429") && txt("#drawer-root").includes("冷却"), "账号详情抽屉缺健康时间线");
    click('[data-act="close-drawer"]');
    nav("quota");
    expect(txt("#view").includes("耗尽预测") || txt("#view").includes("耗尽预测"), "额度页缺耗尽预测");
    click('[data-act="quota-tab|quality"]');
    expect(txt("#view").includes("质量") || txt("#view").includes("账本"), "额度质量账本未渲染");
    nav("sessions");
    expect(txt("#view").includes("连续性"), "会话页缺连续性区域");
    return "core pages ok";
  });

  check("路由 What-if 与请求解释抽屉（v4 兼容）", () => {
    nav("routing");
    click('[data-act="route-tab|rules"]');
    expect($$(".rule-card").length === 4, "rule-card 数量=" + $$(".rule-card").length);
    click('[data-act="route-tab|sim"]');
    expect($('[data-act="sim-apply"]').disabled === true, "未开仿真时应用按钮应禁用");
    click('[data-act="sim-toggle"]');
    expect(txt("#view").includes("$10.14") && txt("#view").includes("−18.2%"), "仿真结果未显示");
    click('[data-act="sim-apply"]');
    expect(txt("#view").includes("已应用"), "应用后未显示已应用");
    nav("gateway");
    click('[data-act="gw-sub|logs"]');
    if ($('[data-act^="open-trace|"]')) {
      click('[data-act="open-trace|0"]');
      expect(txt("#drawer-root").includes("req_01HQ8Z") && txt("#drawer-root").includes("入口与协议解析"), "解释抽屉缺决策时间线");
      click('[data-act="trace-to-sim"]');
      expect(!$("#drawer-root .drawer") && txt("#view h1") === "路由", "回放未回到路由");
    }
    return "routing/gateway ok";
  });

  check("命令面板与 v4 设计说明（含平台插件边界）", () => {
    click('[data-act="open-palette"]');
    expect($("#palette").hidden === false, "命令面板未打开");
    const input = $("#palette-input");
    input.value = "路由";
    input.dispatchEvent(new w.Event("input", { bubbles: true }));
    const items = $$("#palette-list .pal-item");
    expect(items.length >= 1 && items[0].textContent.includes("路由"), "命令面板过滤失败");
    items[0].click();
    expect(txt("#view h1") === "路由", "命令面板未跳转");
    click('[data-act="open-palette"]');
    const input2 = $("#palette-input");
    input2.value = "工作区";
    input2.dispatchEvent(new w.Event("input", { bubbles: true }));
    expect($$("#palette-list .pal-item").length === 0 && txt("#palette-list").includes("没有匹配"), "命令面板不应再有工作区切换动作");
    click("#palette .palette-backdrop");
    click('[data-act="open-design-notes"]');
    const d = txt("#drawer-root");
    expect(d.includes("迭代功能逻辑与交互原型 v4") && d.includes("平台功能插件模型") && d.includes("WorkBuddy（17 项）") && d.includes("诚实占位") && d.includes("账号空间是唯一顶栏上下文"), "设计说明缺 v4 / 顶栏收敛 / 平台插件覆盖");
    click('[data-act="close-drawer"]');
    expect(!$("#drawer-root .drawer"), "设计说明未关闭");
    return "palette + notes ok";
  });

  check("主题 / 标注 / 侧栏折叠 / 规格标注开关", () => {
    click('[data-act="toggle-theme"]');
    expect(!doc.documentElement.classList.contains("dark"), "主题未切到浅色");
    click('[data-act="toggle-theme"]');
    expect(doc.documentElement.classList.contains("dark"), "主题未切回深色");
    click('[data-act="toggle-anno"]');
    expect(doc.body.classList.contains("anno-on"), "标注未开启");
    click('[data-act="toggle-anno"]');
    click('#topbar [data-act="toggle-sidebar"]');
    expect($(".sidebar").classList.contains("collapsed"), "侧栏未折叠");
    click('#topbar [data-act="toggle-sidebar"]');
    return "shell controls ok";
  });

  check("全程无运行时异常", () => {
    expect(dom.__errors.length === 0, "运行时异常：" + dom.__errors.slice(0, 2).join(" | "));
    return "no errors";
  });

  const failed = results.filter((r) => !r.ok);
  console.log(`\n结果：${results.length - failed.length} / ${results.length} 通过`);
  if (failed.length) {
    console.log("失败项：\n" + failed.map((f) => ` - ${f.name}: ${f.error}`).join("\n"));
    process.exit(1);
  }
})();