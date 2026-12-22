/* ===== v13 层：供应商 / Agent 绑定 从网关子导航迁入左侧功能栏（连接分组）=====
 *
 * v13 = v12（四 tab 真实口径 + Agent 会话）之上追加的一层，不改 v12 及更早层已有代码：
 *   1) 左侧导航「连接」分组：网关 / 供应商 / Agent 绑定 / 路由（新增两项 id：providers、agent-binding）；
 *      VIEWS.providers / VIEWS["agent-binding"] 成为独立页面（pageHead + 原 v5 视图内容），
 *      pageHead 的「?」本页说明走 V7_PAGE_HELP.providers / V7_PAGE_HELP["agent-binding"]。
 *   2) 网关页子导航 8 → 6 项：概览 / 命名空间 / 密钥 / 模型目录 / 账号池 / 请求日志
 *      （从 V7_GW_SECS 里移除 u-prov / u-agents；viewGateway 的 body 分支已不可达）。
 *   3) 联动：
 *      · 所有视图输出里的 data-act="gw-sub|u-prov" → data-act="nav|providers"，
 *        data-act="gw-sub|u-agents" → data-act="nav|agent-binding"（网关概览供给侧快捷卡、
 *        供应商页的平台只读投影脚注等静态入口全部改走侧栏导航）；
 *      · handleAction：旧 gw-sub|u-prov / u-agents 归一到 nav；若某动作把 dest 设成
 *        gateway + gwSub u-prov/u-agents（如 pv-add、从 Agent 行添加供应商后的回跳），
 *        统一改写到 providers / agent-binding 并重新渲染；
 *      · 命令面板：NAV 新增两项后自动出现「跳转到供应商 / 跳转到Agent 绑定」；
 *        动作「添加供应商…」「打开供应商列表」「打开 Agent 绑定」改为跳转独立页；
 *      · 侧栏徽标：Agent 绑定显示漂移数（如「1 漂移」），供应商显示已停用数（如「1 停用」）；
 *      · 设计说明新增条目 26（置顶于 25 之前）。
 */

/* ---------- 0. 图标（供应商 = 包裹盒；Agent 绑定 = 插头） ---------- */
if (!ICON.providers) ICON.providers = sv('<path d="M4 8.2 12 4l8 4.2v7.6L12 20l-8-4.2z"/><path d="M4 8.2 12 12.4l8-4.2M12 12.4V20"/>');
if (!ICON["agent-binding"]) ICON["agent-binding"] = sv('<path d="M9 2.5v5M15 2.5v5"/><path d="M6.5 7.5h11v4.2a5.5 5.5 0 0 1-11 0z"/><path d="M12 17.2V21.5"/>');

/* ---------- 1. 左侧导航「连接」分组：网关 / 供应商 / Agent 绑定 / 路由 ---------- */
(function v13PatchNav() {
  const conn = NAV.find((g) => g.label === "连接");
  if (!conn) return;
  if (!conn.items.some((it) => it.id === "providers")) {
    const gi = conn.items.findIndex((it) => it.id === "gateway");
    conn.items.splice(gi + 1, 0, { id: "providers", label: "供应商", icon: "providers" });
  }
  if (!conn.items.some((it) => it.id === "agent-binding")) {
    const pi = conn.items.findIndex((it) => it.id === "providers");
    conn.items.splice(pi + 1, 0, { id: "agent-binding", label: "Agent 绑定", icon: "agent-binding" });
  }
})();

/* ---------- 2. 网关子导航 8 → 6 项 ---------- */
for (let i = V7_GW_SECS.length - 1; i >= 0; i--) {
  if (V7_GW_SECS[i][0] === "u-prov" || V7_GW_SECS[i][0] === "u-agents") V7_GW_SECS.splice(i, 1);
}

/* ---------- 3. 本页说明（V7_PAGE_HELP） ---------- */
V7_PAGE_HELP.providers = {
  title: "供应商",
  what: "网关的上游供给：API Key / OAuth / 本机模型，以及平台账号池的只读视图。",
  how: [
    "「添加供应商」从 76 条内置预设挑一个，或自定义 OpenAI / Anthropic 兼容端点；保存后生成命名空间 <id>/。",
    "每张卡片可测试连接、拉取模型、启停命名空间、编辑或删除；删除前会列出受影响的 Agent 绑定与 Key。",
    "「平台账号池 · 只读」由 Agent 插件与账号池派生，账号与额度在「账号」页维护。"
  ],
  edge: ["Key 只保存在本机凭据存储，不回显原值。", "停用的供应商不参与路由与 Agent 绑定；绑定时会自动启用命名空间。"]
};
V7_PAGE_HELP["agent-binding"] = {
  title: "Agent 绑定",
  what: "网关的需求端：把本机 Agent 的 Base URL / Key / 模型指向统一网关的某个供应商命名空间。",
  how: [
    "四个受管 Agent：Claude Code / Codex / OpenCode / DSH；行为 已生效 / 已漂移 / 未绑定 来自配置文件。",
    "选供应商与模型后点「应用绑定」：写入托管块并生成一把 Agent 专用 Key（可在「密钥」页查看 / 吊销）。",
    "配置被外部改动会显示漂移差异，可「重新应用」；「校验全部」重新汇总四个 Agent 的状态。"
  ],
  edge: ["写入后下次新会话生效；其它用户配置原样保留。", "统一网关已停止时不能应用绑定需先启动网关。"]
};
Object.assign(V7_PAGE_HELP.gateway, {
  what: "本地网关的统一入口：服务、命名空间、密钥、模型目录、账号池与请求日志（6 项子视图）。",
  how: [
    "「概览」查看运行状态与接入说明；「命名空间」「密钥」「模型目录」「账号池」「请求日志」管理模型、凭据与流量。",
    "「供应商」与「Agent 绑定」已迁到左侧「连接」分组，作为独立入口管理供给与需求两端。",
    "「模型目录」按平台切换 WorkBuddy / Trae / Qoder：每个平台有自己的模型表与降级链，WorkBuddy 还有限流探测矩阵。",
    "「请求日志」记录每条请求的事实，点「解释」看决策时间线。"
  ]
});

/* ---------- 4. 视图输出里的旧网关子导航入口改走侧栏 ---------- */
function v13RewriteActs(html) {
  if (typeof html !== "string" || html.indexOf("gw-sub|u-") < 0) return html;
  return html
    .split('data-act="gw-sub|u-prov"').join('data-act="nav|providers"')
    .split('data-act="gw-sub|u-agents"').join('data-act="nav|agent-binding"');
}
Object.keys(VIEWS).forEach((k) => {
  const orig = VIEWS[k];
  VIEWS[k] = function () { return v13RewriteActs(orig.apply(this, arguments)); };
});

/* ---------- 5. 独立页面：供应商 / Agent 绑定 ---------- */
VIEWS.providers = function () {
  return pageHead({
    eyebrow: "连接",
    title: "供应商",
    sub: "上游供给：API Key / OAuth / 本机模型",
    actions: `<button class="btn primary" data-write data-act="pv-add">${ICON.plus} 添加供应商</button>`
  }) + v13RewriteActs(viewProviders());
};
VIEWS["agent-binding"] = function () {
  const bound = AGENT_TARGETS.filter((t) => agentState(t.id) !== "unbound").length;
  const drift = AGENT_TARGETS.filter((t) => agentState(t.id) === "drifted" || agentState(t.id) === "drift").length;
  return pageHead({
    eyebrow: "连接",
    title: "Agent 绑定",
    sub: "把本机 Agent 指向网关的供应商命名空间",
    actions: `<span class="chip outline" data-role="v13-ag-page-count">已绑定 ${bound} / ${AGENT_TARGETS.length}${drift ? ` · 漂移 ${drift}` : ""}</span>`
  }) + v13RewriteActs(viewAgentBindings());
};

/* ---------- 6. 侧栏徽标：Agent 绑定漂移数 / 供应商停用数 ---------- */
const __v13PrevBadgeFor = badgeFor;
badgeFor = function (id) {
  if (id === "agent-binding") {
    const drift = AGENT_TARGETS.filter((t) => { const s = agentState(t.id); return s === "drifted" || s === "drift"; }).length;
    return drift ? '<span class="nav-badge warn" title="有漂移待重新应用">' + drift + " 漂移</span>" : "";
  }
  if (id === "providers") {
    const list = state.providers || [];
    const off = list.filter((p) => !p.enabled).length;
    return off ? '<span class="nav-badge info" title="已停用的供应商">' + off + " 停用</span>" : "";
  }
  return __v13PrevBadgeFor(id);
};

/* ---------- 7. 动作包装 ---------- */
const __v13PrevPvSaveProvider = pvSaveProvider;
pvSaveProvider = function () {
  const pv = state.pv;
  const wasAfter = !!(pv && pv.afterTarget && pv.mode !== "edit");
  const r = __v13PrevPvSaveProvider.apply(this, arguments);
  /* 从 Agent 行「＋ 添加供应商…」保存后：原实现回跳 gateway + gwSub u-agents，
     v13 改为回到「Agent 绑定」独立页（gwSub 已被 viewGateway 归一，这里用 afterTarget 判定）。 */
  if (wasAfter && state.dest === "gateway") {
    state.dest = "agent-binding";
    state.gwSub = "u-ov";
    render();
  }
  return r;
};

const __v13PrevHandleAction = handleAction;
handleAction = function (act, arg) {
  /* 旧 data-act（若有残留）：gw-sub|u-prov / u-agents 归一到侧栏导航 */
  if (act === "gw-sub" && (arg === "u-prov" || arg === "u-agents")) {
    state.dest = arg === "u-prov" ? "providers" : "agent-binding";
    state.drawer = null;
    render();
    return;
  }
  /* 添加供应商（抽屉）：原实现切到 gateway + gwSub u-prov，v13 直接停在 供应商 独立页 */
  if (act === "pv-add") {
    state.dest = "providers";
    state.gwType = "unified";
    state.gwSub = "u-ov";
    openPvAdd(null);
    render();
    return;
  }
  const r = __v13PrevHandleAction.apply(this, arguments);
  /* 凡把 dest 设成 gateway + gwSub = u-prov / u-agents 的动作（pv-add、从 Agent 行添加供应商回跳…）
     统一改写到独立页，再渲染一次。 */
  if (state.dest === "gateway" && (state.gwSub === "u-prov" || state.gwSub === "u-agents")) {
    state.dest = state.gwSub === "u-prov" ? "providers" : "agent-binding";
    state.gwSub = "u-ov";
    render();
  }
  return r;
};

/* ---------- 8. 命令面板 ---------- */
const __v13PrevPaletteEntries = paletteEntries;
paletteEntries = function () {
  const list = __v13PrevPaletteEntries.apply(this, arguments);
  list.forEach((e) => {
    if (e.title === "添加供应商…") {
      const origRun = e.run;
      e.sub = "供应商 · 供给端";
      e.run = () => { origRun(); state.dest = "providers"; state.gwSub = "u-ov"; };
    } else if (e.title === "打开供应商列表") {
      e.sub = "供应商 · 供给端";
      e.run = () => { state.dest = "providers"; state.gwSub = "u-ov"; state.drawer = null; };
    } else if (e.title === "打开 Agent 绑定") {
      e.sub = "Agent 绑定 · 需求端";
      e.run = () => { state.dest = "agent-binding"; state.drawer = null; };
    }
  });
  return list;
};

/* ---------- 9. 设计说明：新增条目 26（置顶于 25 之前） ---------- */
const V13_DESIGN_ENTRY = `<div class="v3-item"><b>26 · v13 供应商 / Agent 绑定迁入左侧功能栏（2026-12-19）</b><small><b>信息架构调整</b> 左侧「连接」分组变为 4 项：网关 / 供应商 / Agent 绑定 / 路由。统一网关子导航由 8 项收为 6 项：概览 / 命名空间 / 密钥 / 模型目录 / 账号池 / 请求日志；「供应商」「Agent 绑定」不再挂在网关页签下，改为左侧功能栏的独立页面（各自带页头 + 「?」本页说明）。联动：网关概览「供给侧 · 供应商与 Agent 绑定」快捷卡、供应商页脚注「去 Agent 绑定 →」改走侧栏导航（nav|providers / nav|agent-binding）；命令面板新增「跳转到供应商 / 跳转到Agent 绑定」，原动作「添加供应商… / 打开供应商列表 / 打开 Agent 绑定」跳独立页；侧栏徽标：Agent 绑定显示漂移数（如 1 漂移），供应商显示停用数（如 1 停用）；从 Agent 行添加供应商后回到「Agent 绑定」独立页。原网关子导航里的供应商 / Agent 绑定功能（统计条 · 我的供应商卡片 · 平台只读投影 · 添加 / 编辑 / 测试 / 拉取 / 启停 / 删除 · 四行绑定 / 漂移重新应用 / 解绑 / 校验全部）全部保留不变。</small></div>`;
const __v13PrevDrawerHtml = drawerHtml;
drawerHtml = function () {
  let html = __v13PrevDrawerHtml.apply(this, arguments);
  const d = state.drawer;
  if (d && d.type === "design-notes") {
    const anchor = '<div class="v3-item"><b>25 · v12 四 tab 真实口径 + Agent 会话（2026-12-19）</b>';
    if (html.indexOf(anchor) >= 0 && html.indexOf("26 · v13 供应商 / Agent 绑定迁入左侧功能栏") < 0) {
      html = html.replace(anchor, V13_DESIGN_ENTRY + anchor);
    }
  }
  return html;
};

/* ---------- 10. 首屏重渲染（层加载前已用旧 NAV 渲染过侧栏） ---------- */
render();

/* ---------- 11. 调试 / 校验句柄 ---------- */
window.__v13 = {
  version: "v13",
  nav: () => NAV.map((g) => ({ label: g.label, items: g.items.map((it) => ({ id: it.id, label: it.label })) })),
  gatewayTabs: () => V7_GW_SECS.map((s) => ({ id: s[0], label: s[1] })),
  connections: () => { const g = NAV.find((x) => x.label === "连接"); return g ? g.items.map((it) => it.id) : []; },
  getDest: () => state.dest,
  rewriteActs: v13RewriteActs
};