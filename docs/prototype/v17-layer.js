/* ===== v17 层：迭代原型「对齐当前 GUI」（2026-12-25） =====
 *
 * 背景：v16 原型是 v4→v16 一路设计叠加的结果，与 src/v4 的「当前 GUI」（V4 demo 模式
 * 2026-12-25 抓取：13 个目的地 + 各页 tab）在功能结构上已明显分叉。v17 不动 v16 的额度页
 * （v16 已按 QUOTA-PAGE-REDESIGN-2026-12 对齐），只把分叉的页面按当前 GUI 重写：
 *   - 概览（快捷操作 / 4 tile / 8 条行动收件箱 / 运行状态块）
 *   - 账号（29 账号 · 6 个 scope 分组 · 今日消耗 Token / 今日签到 / 客户端 chip · 风险标签）
 *   - 会话（会话管理列表：全部应用 / 搜索 / 按时间·按项目 / 索引状态 / 分组行）
 *   - 配置与接入（4 tab：MCP 服务器 / Skills / 插件 / 通用能力 —— cc-switch 三中心移植后的形态）
 *   - 扩展（Agent 插件 20 张卡 + 功能插件 11 条）
 *   - Agent 绑定（已绑定 0 / 14 空态 · 添加绑定三步 · 可绑定目标 14 · 真实写入口径说明）
 *   - 供应商（5/6 启用 · API Key 6 · OAuth 0 · 账号池只读 4 命名空间 · SSE 流检查）
 *   - 侧栏：Agent 绑定 → Agent；徽标与当前 GUI 一致（账号 2 异常 / 供应商 1 停用 / 路由 1 草稿 / 扩展 1 待授权）
 * 差异清单与逐页对照见 docs/specs/PROTOTYPE-V17-2026-12.md。
 */
(function () {
  "use strict";

  const V17_DEFAULT = {
    configTab: "mcp",       // mcp | skills | plugins | generic
    skillsSub: "installed", // installed | discover | skills.sh | storage
    pluginsSub: "agents",   // agents | functions
    fnUse: "all",           // all | page | connect | routing | tools
    sessionsTab: "time",    // time | project
    bindTargets: false,     // 查看可绑定目标 (14) 展开
    accState: "all",        // all | ok | bad | expiring
    accScope: "all"         // all | wb-cn | ...
  };
  if (!state.v17) state.v17 = Object.assign({}, V17_DEFAULT);
  const V = state.v17;
  const q = (s) => esc(String(s == null ? "" : s));

  /* ---------- 0. 侧栏：标签与徽标对齐当前 GUI ---------- */
  (function v17PatchNav() {
    const conn = NAV.find((g) => g.label === "连接");
    if (conn) {
      const it = conn.items.find((x) => x.id === "agent-binding");
      if (it) it.label = "Agent";
    }
    // 「工作台」第一项仍是概览，其余顺序与当前 GUI 一致；不再有额外徽标
  })();
  badgeFor = function (id) {
    if (id === "accounts") return '<span class="nav-badge warn" title="异常或需处理">2 异常</span>';
    if (id === "providers") return '<span class="nav-badge info" title="已停用">1 停用</span>';
    if (id === "routing") return '<span class="nav-badge info" title="草稿规则">1 草稿</span>';
    if (id === "plugins") return '<span class="nav-badge warn" title="外部插件待授权">1 待授权</span>';
    return "";
  };

  /* ======================================================================
     1. 概览（对齐当前 GUI：快捷操作 / 4 tile / 8 条收件箱 / 运行状态）
     ====================================================================== */
  function v17Overview() {
    const inbox = [
      { tone: "warn", icon: ICON.clock, title: '临期积分：4 个账号共 880 积分将在 7 天内到期 <span class="chip warn">高</span>',
        desc: "jackey 320（12/28 到期）；qa-bot 120（12/27 到期）；jackey 320（12/28 到期） 等 4 个账号。建议优先把批量任务安排给临期账号。",
        act: '<button class="btn sm" data-act="nav|quota">查看额度 ' + ICON.arrow + "</button>" },
      { tone: "bad", icon: ICON.alert, title: '账号健康：spare-global、spare-global 需要处理 <span class="chip bad">高</span>',
        desc: "2 个账号需重新登录 / 凭证失效；其余账号可正常参与选号。",
        act: '<button class="btn sm" data-act="nav|accounts">看账号</button>' },
      { tone: "warn", icon: ICON.clock, title: '今日签到：6 个账号尚未签到 <span class="chip outline">已签 21/29</span> <span class="chip warn">中</span>',
        desc: "未签到账号：qa-bot、design-lab、qa-bot、design-lab 等。可到账号页逐个签到。",
        act: '<button class="btn sm" data-act="nav|accounts">去签到</button>' },
      { tone: "ok", icon: ICON.check, title: '本地网关：运行中 <span class="chip outline mono">127.0.0.1:57892</span> <span class="chip ok">已处理</span>',
        desc: "今日日志记录 6 条，成功率 66.7%（三产品聚合缓冲最近 6 条）。",
        act: '<button class="btn sm" data-act="goto-gw-logs">请求日志</button>' },
      { tone: "ok", icon: ICON.plugins, title: '插件目录：1 个内置 · 1 个外部（0 个已启用） <span class="chip ok">已读取</span>',
        desc: "扩展的启停与权限入口在「扩展」页；外部插件默认不启用。",
        act: '<button class="btn sm" data-act="nav|plugins">查看扩展</button>' },
      { tone: "info", icon: ICON.config, title: '配置漂移：Codex 的 MCP 配置被外部修改 <span class="chip outline">项目配置 · 外部修改</span> <span class="chip warn">中</span>',
        desc: "项目 profile 期望 3 个 MCP 服务器，Codex 当前只有 2 个（<span class=\"code-inline\">github</span> 托管块缺失）。点击前往「配置与接入 › 客户端接入」查看漂移并预检 / 应用。",
        act: '<button class="btn sm" data-act="nav|config">查看差异并处理</button>' },
      { tone: "info", icon: ICON.routing, title: '路由建议：草稿规则 非高峰优先低成本 <span class="chip outline">全局路由</span> <span class="chip info">中</span>',
        desc: "「night-cheap」回放 428 条样本：预计成本 $12.40 → $10.14，缓存击穿 +2.1%，fixture 12 / 12 通过。",
        act: '<button class="btn sm" data-act="overview-sim">去仿真</button>' },
      { tone: "warn", icon: ICON.plugins, title: '插件授权：feishu-bridge 申请 2 项能力 <span class="chip outline">全局扩展</span> <span class="chip warn">待拍板</span>',
        desc: "外部插件 <span class=\"code-inline\">feishu-bridge 0.3.1</span>（sidecar）申请 <span class=\"code-inline\">notify:send</span>、<span class=\"code-inline\">config:read</span>；默认不加载，可仅本次允许或始终允许。",
        act: '<button class="btn sm" data-act="open-consent">审阅权限</button>' }
    ];
    const pending = 6;
    const quicks = [
      ["每日签到", "checkin-all", ICON.check],
      ["路由仿真", "overview-sim", ICON.play],
      ["诊断包", "nav|trust", ICON.ca],
      ["自动化规则", "nav|automation", ICON.clock],
      ["命令面板", "open-palette", ICON.search]
    ];
    const requests = [
      ["11:24:08", "wb-cn/deepseek-chat", "200"],
      ["11:23:41", "coding（路由组）", "200"],
      ["11:23:02", "wb-cn/deepseek-reasoner", "200"]
    ];
    return `${pageHead({
      eyebrow: "工作台 · 2026-12-25 周五",
      title: "概览",
      sub: "查看今日运行状态、待处理事项与快捷入口。",
      actions: `<button class="btn" data-act="open-palette">${ICON.search} 命令面板</button>
        <button class="btn primary" data-act="overview-sim">${ICON.play} 运行路由仿真</button>`
    })}
    <section class="card" data-role="v17-quick-actions" style="margin-bottom:12px">
      <div class="card-head"><h3>快捷操作</h3><span class="card-sub">高频动作直达对应页面 · 不在概览页伪造执行结果</span><span class="grow"></span><span class="chip outline">签到 · 路由仿真 · 诊断包</span></div>
      <div class="toolbar" style="margin:0">
        ${quicks.map((it) => `<button class="btn sm" data-act="${it[1]}">${it[2]} ${it[0]}</button>`).join("")}
      </div>
    </section>
    <div class="kpi-strip" data-role="v17-overview-tiles">
      <div class="kpi"><span>今日网关请求</span><b>${state.gwRunning ? "1,284" : "0"}</b><small>WorkBuddy 812 · Trae 334 · Qoder 138</small></div>
      <div class="kpi"><span>临期额度</span><b>880 <small style="display:inline;font-size:11px;color:var(--muted-fg)">积分</small></b><small>4 个账号 · WorkBuddy · 最早 12/28 到期</small></div>
      <div class="kpi"><span>行动收件箱</span><b>${pending}</b><small>共 ${inbox.length} 项 · ${pending} 待处理 · ${inbox.length - pending} 已处理</small></div>
      <div class="kpi"><span>扩展与安全</span><b>1 内置 · 1 外部</b><small>外部插件待授权 · 遮罩 命中 42 处</small></div>
    </div>
    <div class="grid split-2">
      <section class="card" data-role="v17-inbox">
        <div class="card-head"><h3>行动收件箱</h3><span class="card-sub">按影响 × 紧急度排序 · 每项带 Agent 徽标并直达对应页面</span><span class="grow"></span><span class="chip outline">${inbox.length} 项 · ${pending} 待处理</span></div>
        ${inbox.map((it) => `<div class="inbox-item ${it.tone === "ok" ? "muted-block" : ""}" data-role="v17-inbox-item">
          <div class="inbox-ico ${it.tone}">${it.icon}</div>
          <div class="inbox-main">
            <div class="inbox-title">${it.title}</div>
            <div class="inbox-desc">${it.desc}</div>
          </div>
          <div class="inbox-act">${it.act}</div>
        </div>`).join("")}
      </section>
      <div class="stack">
        <section class="card" data-role="v17-run-status">
          <div class="card-head"><h3>运行状态</h3><span class="card-sub">各 Agent 与内核状态</span><span class="grow"></span><button class="btn sm ghost" data-act="open-companion">悬浮窗预览</button></div>
          <div class="kv"><span class="k">Agent</span><span class="v">20 / 20 已打开 <span class="chip ok">全部可用</span> <button class="btn sm ghost" data-act="nav|plugins">管理</button></span></div>
          <div class="kv"><span class="k">数据分区</span><span class="v">6 个 Agent 提供 · 6 个分区 <span class="chip ok">运行中</span></span></div>
          <div class="kv"><span class="k">Agent 分区</span><span class="v">进入功能页内按 Agent 查看</span></div>
          <div class="kv"><span class="k">网关请求（今日）</span><span class="v">${state.gwRunning ? "1,284 · 成功率 98.7%" : "0"}</span></div>
          <div class="kv"><span class="k">路由</span><span class="v">2 启用 · 1 草稿</span></div>
          <div class="kv"><span class="k">隐私遮罩</span><span class="v">${state.maskOn ? "mask · 命中 42 处" : "关闭"} <span class="chip ok">原值 0 落盘</span></span></div>
          <div class="kv"><span class="k">扩展</span><span class="v">1 内置 · 1 外部（0 启用）</span></div>
          <div class="kv"><span class="k">上游 TLS</span><span class="v">${state.tls.mode === "custom" ? "企业 CA · " + state.tls.loaded + " 张根证书" : "系统根证书 · 零配置"}<span class="chip">${state.tls.mode === "custom" ? "自定义 CA" : "默认"}</span></span></div>
          <div class="kv"><span class="k">外联</span><span class="v">1 条可疑外联 <span class="chip warn">需查看</span></span></div>
        </section>
        <section class="card">
          <div class="card-head"><h3>最近请求</h3><span class="grow"></span><button class="btn sm ghost" data-act="goto-gw-logs">请求日志 ${ICON.arrow}</button></div>
          ${requests.map((r, i) => `<div class="kv">
            <span class="k mono" style="font-size:10.8px">${r[0]}</span>
            <span class="mono" style="font-size:11px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;max-width:160px">${q(r[1])}</span>
            <span class="v"><span class="chip ok">${r[2]}</span><button class="btn sm ghost" data-act="open-trace|${i}">解释</button></span>
          </div>`).join("")}
          <div class="tiny" style="margin-top:8px">点「解释」→ 右侧决策时间线：规则、中间件、选号、换号一屏看清。</div>
        </section>
      </div>
    </div>`;
  }

  /* ======================================================================
     2. 账号（对齐当前 GUI：29 账号 · 6 个 scope 分组 · 今日消耗 Token / 今日签到 / 客户端 / 风险标签）
     ====================================================================== */
  // [name, sub(email|note), state, credits, todayTok, checkin, risk, clients, activeClients, current]
  const V17_WB_ACCTS = [
    ["jackey", "主号·长期", "临期", "1,240", "42.1K", "已签到", "中", ["WB", "IDE", "CLI", "VSC", "JB"], ["WB", "IDE"], true],
    ["team-shared", "shared@example.com", "正常", "860", "28.4K", "已签到", "低", ["WB", "IDE", "CLI", "VSC", "JB"], ["VSC"], false],
    ["backup-01", "backup01@example.com", "正常", "1,580", "0", "已签到", "低", ["WB", "IDE", "CLI", "VSC", "JB"], [], false],
    ["qa-bot", "qa@example.com", "临期", "120", "31.2K", "未签到", "中", ["WB", "IDE", "CLI", "VSC", "JB"], [], false],
    ["design-lab", "design@example.com", "需处理", "430", "0", "未签到", "中", ["WB", "IDE", "CLI", "VSC", "JB"], [], false],
    ["ops-02", "ops02@example.com", "正常", "990", "8,700", "已签到", "低", ["WB", "IDE", "CLI", "VSC", "JB"], ["CLI"], false],
    ["spare-global", "spare@example.com", "需重新登录", "2,050", "0", "已签到", "高", ["WB", "IDE", "CLI", "VSC", "JB"], [], false],
    ["demo", "demo@example.com", "正常", "640", "18.3K", "已签到", "低", ["WB", "IDE", "CLI", "VSC", "JB"], [], false]
  ];
  const V17_TRAE_ACCTS = [
    ["jackey", "TraeWork 主号", "正常", "880", "37.0K", "已签到", "低", [], [], true],
    ["code-lab", "code@example.com", "正常", "1,320", "8,000", "未签到", "低", [], [], false],
    ["solo-test", "solo@example.com", "需处理", "90", "—", "—", "中", [], [], false],
    ["idle-01", "idle@example.com", "需处理", "480", "—", "已签到", "中", [], [], false],
    ["snap-acc", "snap@example.com", "需处理", "700", "—", "已签到", "中", [], [], false]
  ];
  const V17_QODER_ACCTS = [
    ["jackey", "主号·长期", "正常", "890", "—", "已签到", "低", [], [], true],
    ["team-qoder", "团队共用", "正常", "0", "—", "已签到", "低", [], [], false]
  ];
  const V17_QODER_GL_ACCTS = [
    ["jackey-global", "国际版主号", "正常", "300", "—", "已签到", "低", [], [], true]
  ];
  const V17_ACC_GROUPS = [
    { scope: "wb-cn", name: "WorkBuddy", region: "国内版", color: "#10b981", list: V17_WB_ACCTS },
    { scope: "wb-global", name: "WorkBuddy", region: "国际版", color: "#10b981", list: V17_WB_ACCTS },
    { scope: "trae-cn", name: "Trae", region: "国内版", color: "#22c55e", list: V17_TRAE_ACCTS },
    { scope: "trae-global", name: "Trae", region: "国际版", color: "#22c55e", list: V17_TRAE_ACCTS },
    { scope: "qoder-cn", name: "Qoder", region: "国内版", color: "#6366f1", list: V17_QODER_ACCTS },
    { scope: "qoder-global", name: "Qoder", region: "国际版", color: "#6366f1", list: V17_QODER_GL_ACCTS }
  ];
  const V17_ACC_TOTAL = V17_ACC_GROUPS.reduce((n, g) => n + g.list.length, 0); // 29

  function v17AccTone(stateText) {
    if (stateText === "正常") return "ok";
    if (stateText === "临期") return "warn";
    if (stateText === "需重新登录") return "bad";
    return "warn";
  }
  function v17AccCard(a, scope, idx) {
    const [name, sub, st, credits, tok, checked, risk, clients, active, current] = a;
    const id = scope + "-" + name;
    const tone = v17AccTone(st);
    const isBad = st === "需重新登录";
    const initials = name.replace(/[^a-zA-Z]/g, "").slice(0, 2).toUpperCase() || name.slice(0, 2);
    const checkChip = checked === "已签到" ? '<span class="chip ok">已签到</span>' : checked === "未签到" ? '<span class="chip warn">未签到</span>' : '<span class="chip">—</span>';
    const riskChip = risk === "高" ? '<span class="chip bad">高</span>' : risk === "中" ? '<span class="chip warn">中</span>' : risk === "低" ? '<span class="chip">低</span>' : '<span class="chip">—</span>';
    const clientHtml = clients.length
      ? '<div class="v17-clients">' + clients.map((c) => `<span class="v17-client ${active.includes(c) ? "on" : ""}">${active.includes(c) ? "✓" : ""}${c}</span>`).join("") + "</div>"
      : "";
    const actions = checked === "已签到"
      ? '<button class="btn sm ghost" disabled>今日已签到</button>'
      : st === "需重新登录"
        ? '<button class="btn sm" data-act="v17-noop">重新登录</button>'
        : '<button class="btn sm" data-act="v17-noop">签到</button>';
    return `<section class="acct-card v7 ${current ? "current" : ""}" data-role="v17-account-card" data-account="${q(id)}" data-state-text="${q(st)}">
      <div class="acct-top">
        <div class="avatar">${q(initials)}</div>
        <div style="flex:1;min-width:0">
          <div class="acct-name">${q(name)} ${current ? '<span class="chip ok">当前</span>' : ""}</div>
          <div class="acct-email"><span class="tiny">${q(sub)}</span></div>
        </div>
        <span class="chip ${tone}">${q(st)}</span>
      </div>
      <div class="acct-metrics v17-acc-metrics">
        <div class="acct-metric"><span>可用积分</span><b>${q(credits)}</b></div>
        <div class="acct-metric"><span>今日消耗 Token</span><b>${q(tok)}</b></div>
        <div class="acct-metric"><span>今日签到</span><b>${checkChip}</b></div>
        <div class="acct-metric"><span>风险标签</span><b>${riskChip}</b></div>
      </div>
      ${clientHtml}
      <div class="plugin-foot">
        <button class="btn sm" data-act="open-account|${q(id)}">账号详情</button>
        <button class="btn sm" data-act="v17-noop">删除</button>
        ${current ? '<span class="chip ok">使用中</span>' : `<button class="btn sm" data-act="v17-noop">设为当前</button>`}
        ${actions}
      </div>
    </section>`;
  }
  function v17Accounts() {
    const filter = V.accState || "all";
    const rows = [];
    V17_ACC_GROUPS.forEach((g) => {
      g.list.forEach((a) => rows.push({ a, g }));
    });
    const isBad = (a) => a[2] === "需重新登录";
    const isExp = (a) => a[2] === "临期";
    const counts = {
      all: V17_ACC_TOTAL,
      ok: rows.filter((r) => !isBad(r.a)).length,
      bad: rows.filter((r) => isBad(r.a)).length,
      expiring: rows.filter((r) => isExp(r.a)).length
    };
    const pass = (a) => filter === "all" ? true : filter === "ok" ? !isBad(a) : filter === "bad" ? isBad(a) : isExp(a);
    const groupsHtml = V17_ACC_GROUPS.map((g) => {
      const list = g.list.filter(pass);
      if (!list.length) return "";
      const currentName = (g.list.find((a) => a[9]) || [""])[0];
      return `<div class="v17-acc-group" data-role="v17-account-group" data-scope="${q(g.scope)}">
        <div class="v17-acc-group-head">
          <span class="v17-acc-logo" style="background:${g.color}">${q(g.name.slice(0, 2).toUpperCase())}</span>
          <span class="chip outline">${q(g.region)}</span>
          <span class="chip outline mono">${q(g.scope)}</span>
          <span class="tiny">${g.list.length} 个账号 · 当前 ${q(currentName)}</span>
        </div>
        <div class="grid cols-2">
          ${list.map((a) => v17AccCard(a, g.scope)).join("")}
        </div>
      </div>`;
    }).join("");
    return `${pageHead({
      eyebrow: "工作台 · 全部 Agent 聚合",
      title: "账号",
      sub: "管理各 Agent 插件提供的账号：切换当前账号并处理异常。",
      actions: `<button class="btn" data-act="checkin-all">${ICON.check} 批量签到</button>
        <button class="btn primary" data-act="open-add-account">登录</button>`
    })}
    <div class="toolbar" data-role="v17-acc-toolbar">
      <div class="seg">
        <button class="${filter === "all" ? "on" : ""}" data-act="v17-acc-state|all">全部 ${counts.all}</button>
        <button class="${filter === "ok" ? "on" : ""}" data-act="v17-acc-state|ok">正常 ${counts.ok}</button>
        <button class="${filter === "bad" ? "on" : ""}" data-act="v17-acc-state|bad">异常 ${counts.bad}</button>
        <button class="${filter === "expiring" ? "on" : ""}" data-act="v17-acc-state|expiring">临期 ${counts.expiring}</button>
      </div>
      <label class="search-input">${ICON.search}<input type="text" placeholder="搜索邮箱 / 备注 / 状态 / Agent" /></label>
      <span class="tiny">可见：<b>全部 Agent</b> · 显示 ${filter === "all" ? counts.all : filter === "ok" ? counts.ok : filter === "bad" ? counts.bad : counts.expiring} / ${counts.all}</span>
      <span class="grow"></span>
      <div class="seg"><button class="on">卡片</button><button>表格</button></div>
      <button class="btn sm">多选</button>
      <button class="btn sm">更多</button>
      <span class="chip outline">删除进回收站 · 保留 30 天</span>
    </div>
    <div class="toolbar" style="margin-top:-4px">
      <span class="chip outline">当前账号按 Agent 独立维护</span>
      <span class="chip outline">切号存活确认 · 开启</span>
    </div>
    ${groupsHtml}`;
  }

  /* ======================================================================
     3. 会话（对齐当前 GUI：会话管理列表 · 全部应用 / 搜索 / 按时间·按项目 / 索引状态）
     ====================================================================== */
  const V17_SESSIONS = [
    { logo: "WB", title: "给 buddy-switch 增加用量统计 tab 的迁移方案", last: "先对齐 cc-switch 的 usage_stats 口径，再决定扫描器注册表与定价覆盖怎么写。", time: "12-25 11:26", group: "今天" },
    { logo: "WB", title: "重构供应商台账与预设下拉", last: "把 providers.json 的读改写串行化，并给抽屉加预设快速填充。", time: "12-25 09:58", group: "今天" },
    { logo: "CX", title: "排查 pnpm build:demo 截图脚本超时", last: "先看 dev server 是否已预热，再决定要不要延长等待时间。", time: "18 小时前", group: "昨天" },
    { logo: "CC", title: "为 Agent 绑定补充 drift 校验", last: "复用 agent_wiring 的回读校验结果，映射到 applied / drift / missing / error 四种状态。", time: "1 天前", group: "本周" },
    { logo: "WB", title: "设计 v12 原型：会话管理双栏 + 四 tab 对齐", last: "在 v11 页面上加层实现，冻结 v11 不动，校验脚本继承 76 项再追加。", time: "3 天前", group: "本周" },
    { logo: "KM", title: "对齐 Kimi Code 会话扫描与分支续读", last: "按 wire.jsonl 事件流投影用户 / 助手 / 工具块，state.json 补工作目录与时间。", time: "4 天前", group: "本月" },
    { logo: "MC", title: "MCode 运行时会话清单与展示消息读取", last: "共享 runtime-state.sqlite 内按可见根会话过滤，展示行仅投影文本。", time: "5 天前", group: "本月" }
  ];
  function v17SessionRow(s) {
    return `<div class="v17-sess-row" data-role="v17-session-row">
      <span class="v17-sess-logo">${q(s.logo)}</span>
      <div class="v17-sess-main">
        <div class="v17-sess-title">${q(s.title)}</div>
        <div class="v17-sess-last">最后：${q(s.last)}</div>
      </div>
      <span class="v17-sess-time">${q(s.time)}</span>
    </div>`;
  }
  function v17Sessions() {
    const tab = V.sessionsTab === "project" ? "project" : "time";
    let body = "";
    if (tab === "time") {
      body = `<div class="card v17-sess-list" data-role="v17-session-list" data-view="time">
        ${["今天", "昨天", "本周", "本月"].map((g) => {
          const items = V17_SESSIONS.filter((s) => s.group === g);
          if (!items.length) return "";
          return `<div class="v17-sess-group"><div class="v17-sess-group-label">${g}</div>${items.map(v17SessionRow).join("")}</div>`;
        }).join("")}
      </div>`;
    } else {
      body = `<div class="card v17-sess-list" data-role="v17-session-list" data-view="project">
        <div class="v17-sess-group">
          <div class="v17-sess-group-label">workbuddy-switch <span class="chip outline">7</span></div>
          ${V17_SESSIONS.map((s) => `<div class="v17-sess-row" data-role="v17-session-row">
            <span class="v17-sess-logo">${q(s.logo)}</span>
            <div class="v17-sess-main">
              <div class="v17-sess-title">${q(s.title)}</div>
              <div class="v17-sess-last">workbuddy-switch · 最后：${q(s.last)}</div>
            </div>
            <span class="v17-sess-time">${q(s.time)}</span>
          </div>`).join("")}
        </div>
      </div>`;
    }
    return `${pageHead({
      eyebrow: "工作台 · 全部 Agent 聚合",
      title: "会话",
      sub: "查看本机各 Agent 的会话记录，搜索、阅读与续跑。"
    })}
    <div class="toolbar" data-role="v17-sessions-toolbar">
      <span class="chip outline">全部应用 7</span>
      <label class="search-input">${ICON.search}<input type="text" placeholder="搜索标题 / 项目 / 会话 ID…" /></label>
      <div class="seg">
        <button class="${tab === "time" ? "on" : ""}" data-act="v17-sess-tab|time">按时间</button>
        <button class="${tab === "project" ? "on" : ""}" data-act="v17-sess-tab|project">按项目</button>
      </div>
      <span class="chip">索引状态未知</span>
      <span class="chip outline">7 条</span>
      <span class="grow"></span>
      <button class="btn sm" data-act="v17-noop">刷新</button>
      <button class="btn sm" data-act="v17-noop">更多</button>
    </div>
    ${body}`;
  }

  /* ======================================================================
     4. 配置与接入（对齐当前 GUI：4 tab —— MCP 服务器 / Skills / 插件 / 通用能力）
     ====================================================================== */
  const V17_MCP = [
    ["Filesystem", "files", "local", "filesystem", "本地文件系统读写 MCP 服务器（演示夹具）", "npx -y @modelcontextprotocol/server-filesystem /demo/workspace", "2/3"],
    ["GitHub", "git", "remote", "github", "GitHub 远程 MCP（演示夹具）", "api.githubcopilot.com/mcp/", "1/3"],
    ["Context7", "docs", "local", "context7", "实时文档检索 MCP（演示夹具）", "npx -y @upstash/context7-mcp", "0/3"]
  ];
  const V17_SKILLS = [
    ["pdf", "GitHub", "anthropics:skills:pdf", "处理 PDF 文件的读写、拆分合并、表单填写与文本抽取。", "anthropics/skills@main · pdf", "2/2"],
    ["skill-creator", "GitHub", "anthropics:skills:skill-creator", "按规范创建、修改并校验新的 Agent Skill。", "anthropics/skills@main · skill-creator", "1/2"]
  ];
  function v17MatrixCell(v) {
    const n = parseInt(v, 10);
    return `<span class="v17-mx ${n > 0 ? "on" : ""}">${q(v)}</span>`;
  }
  function v17ConfigMcp() {
    return `<section class="card" data-role="v17-config-pane" data-pane="mcp">
      <div class="card-head"><h3>MCP 服务器</h3><span class="card-sub">一份中心库，按客户端矩阵写入各自的原生配置</span><span class="grow"></span>
        <button class="btn sm" data-act="v17-noop">重新同步</button><button class="btn sm primary" data-act="v17-noop">添加服务器</button></div>
      <div class="toolbar" style="margin:0 0 8px">
        <label class="search-input">${ICON.search}<input type="text" placeholder="搜索名称 / ID / 描述 / 标签 / 命令" /></label>
        <span class="chip outline">共 3 个服务器 · 17 个客户端</span>
        <span class="grow"></span><button class="btn sm" data-act="v17-noop">测试全部</button>
      </div>
      <div class="tbl-wrap"><table class="tbl v17-mx-tbl"><thead><tr><th>服务器</th><th>同步（17 客户端）</th><th>来源</th><th>操作</th></tr></thead><tbody>
        ${V17_MCP.map((m) => `<tr data-role="v17-mcp-row" data-mcp="${q(m[0])}">
          <td><b>${q(m[0])}</b> <span class="chip outline mono">${q(m[1])}</span> <span class="chip">${q(m[2])}</span><div class="tiny">${q(m[3])} · ${q(m[4])}</div><div class="tiny mono">${q(m[5])}</div></td>
          <td>${v17MatrixCell(m[6])}</td>
          <td class="tiny">${m[2] === "remote" ? "远程（URL）" : "本地（stdio）"}</td>
          <td class="nowrap"><button class="btn sm ghost" data-act="v17-noop">测试</button><button class="btn sm ghost" data-act="v17-noop">编辑</button></td>
        </tr>`).join("")}
      </tbody></table></div>
      <div class="tiny" style="margin-top:8px">各客户端配置位置（17） · 一份中心库，按客户端矩阵写入各自的原生配置；矩阵里每个格子是该服务器在各客户端的启用 / 同步状态。</div>
    </section>`;
  }
  function v17ConfigSkills() {
    const sub = ["installed", "discover", "skills.sh", "storage"].includes(V.skillsSub) ? V.skillsSub : "installed";
    const tabs = `<div class="seg v17-subseg">
      <button class="${sub === "installed" ? "on" : ""}" data-act="v17-skills-sub|installed">已安装 2</button>
      <button class="${sub === "discover" ? "on" : ""}" data-act="v17-skills-sub|discover">发现</button>
      <button class="${sub === "skills.sh" ? "on" : ""}" data-act="v17-skills-sub|skills.sh">skills.sh</button>
      <button class="${sub === "storage" ? "on" : ""}" data-act="v17-skills-sub|storage">备份与存储</button>
    </div>`;
    let inner = "";
    if (sub === "installed") {
      inner = `<div class="tbl-wrap"><table class="tbl v17-mx-tbl"><thead><tr><th>Skill</th><th>同步</th><th>操作</th></tr></thead><tbody>
        ${V17_SKILLS.map((s) => `<tr data-role="v17-skill-row">
          <td><b>${q(s[0])}</b> <span class="chip outline">${q(s[1])}</span><div class="tiny">${q(s[2])}</div><div class="tiny">${q(s[3])}</div><div class="tiny mono">${q(s[4])}</div></td>
          <td>${v17MatrixCell(s[5])}</td>
          <td class="nowrap"><button class="btn sm ghost" data-act="v17-noop">查看</button><button class="btn sm ghost" data-act="v17-noop">同步</button></td>
        </tr>`).join("")}
      </tbody></table></div>`;
    } else if (sub === "discover") {
      inner = `<div class="notice">发现 1 个未纳入管理的 Skill（位于各客户端 skills 目录）</div>
      <div class="tbl-wrap" style="margin-top:8px"><table class="tbl"><thead><tr><th>Skill</th><th>来源</th><th></th></tr></thead><tbody>
        <tr><td><b>my-local-skill</b><div class="tiny">Claude Code 导入</div></td><td class="tiny">各客户端 skills 目录</td><td><button class="btn sm primary" data-act="v17-noop">全部导入</button></td></tr>
      </tbody></table></div>`;
    } else if (sub === "skills.sh") {
      inner = `<div class="notice">skills.sh 远程目录：搜索并安装社区 Skill；安装后进入「已安装」并按客户端投影 / 链接。</div>
      <div class="toolbar" style="margin-top:8px"><label class="search-input">${ICON.search}<input type="text" placeholder="搜索 skills.sh 目录…" /></label><button class="btn sm" data-act="v17-noop">搜索</button></div>`;
    } else {
      inner = `<div class="kv"><span class="k">同步方式</span><span class="v"><span class="seg"><button class="on">复制</button><button>符号链接</button></span></span></div>
      <div class="kv"><span class="k">存储目录</span><span class="v mono">/demo/home/.buddy-switch/agent-skills/store</span></div>
      <div class="tiny">主副本存中心库，按客户端投影 / 链接；备份与存储同源。</div>`;
    }
    return `<section class="card" data-role="v17-config-pane" data-pane="skills">
      <div class="card-head"><h3>Skills</h3><span class="card-sub">主副本存中心库，按客户端投影 / 链接；支持 GitHub 仓库发现、skills.sh 与 ZIP 安装</span><span class="grow"></span>
        <button class="btn sm" data-act="v17-noop">从 ZIP 安装</button><button class="btn sm" data-act="v17-noop">检查更新</button><button class="btn sm" data-act="v17-noop">重新同步</button></div>
      ${tabs}
      <div style="margin-top:8px">${inner}</div>
    </section>`;
  }
  const V17_CLIENT_PLUGINS = ["Claude Code", "Codex", "Grok Build", "MiniMax Code", "OpenClaw", "Pi", "Antigravity"];
  const V17_CODEX_PLUGINS = [
    ["feature-dev", "v2.1.0", "claude-plugins-official", "端到端功能开发工作流：探索、设计、实现、审查。", "作者：Anthropic", "更新", ""],
    ["code-review", "v1.4.0", "claude-plugins-official", "对当前改动做多角度代码审查。", "作者：Anthropic", "更新", "已停用"]
  ];
  function v17ConfigPlugins() {
    return `<section class="card" data-role="v17-config-pane" data-pane="plugins">
      <div class="card-head"><h3>插件</h3><span class="card-sub">按客户端管理 Agent 插件：已安装、可安装目录与插件市场</span><span class="grow"></span><button class="btn sm" data-act="v17-noop">刷新</button></div>
      <div class="toolbar" style="margin:0 0 6px">
        ${V17_CLIENT_PLUGINS.map((c, i) => `<button class="chip ${i === 0 ? "info" : "outline"}" style="cursor:pointer" data-act="v17-noop">${q(c)}</button>`).join("")}
      </div>
      <div class="tiny" style="margin-bottom:6px">客户端：<b>Claude Code</b> · CLI 可用 · 支持插件市场 · 支持更新</div>
      <div class="seg v17-subseg"><button class="on">已安装 2</button><button>发现 2</button><button>市场 2</button></div>
      <div class="tbl-wrap" style="margin-top:8px"><table class="tbl"><thead><tr><th>插件</th><th>来源</th><th>状态</th><th></th></tr></thead><tbody>
        ${V17_CODEX_PLUGINS.map((p) => `<tr data-role="v17-cplugin-row">
          <td><b>${q(p[0])}</b> <span class="chip outline mono">${q(p[1])}</span><div class="tiny">${q(p[2])} · ${q(p[0])}@${q(p[2])}</div><div class="tiny">${q(p[3])}</div></td>
          <td class="tiny">${q(p[4])}</td>
          <td>${p[6] ? '<span class="chip">已停用</span>' : '<span class="chip ok">已启用</span>'}</td>
          <td class="nowrap"><button class="btn sm ghost" data-act="v17-noop">${q(p[5])}</button></td>
        </tr>`).join("")}
      </tbody></table></div>
    </section>`;
  }
  function v17ConfigGeneric() {
    return `<section class="card" data-role="v17-config-pane" data-pane="generic">
      <div class="card-head"><h3>通用能力</h3><span class="card-sub">对所有 Agent 生效</span></div>
      <div class="seg v17-subseg">
        <button class="on">项目配置</button><button>客户端接入</button><button>内容库</button><button>预设包</button>
      </div>
      <div class="notice" style="margin-top:10px">控制面持久化说明：本区域的项目绑定关系与 profile / 个人覆写文本保存在本机 <span class="code-inline">v4-policies.json</span> 的 config 段（应用数据目录），控制面副本本身不会自动写入项目目录；绑定项目后，可在项目配置区的「项目 .buddy/profile.local.json」区块经后端显式落盘到 &lt;项目根&gt;/.buddy/profile.local.json。</div>
      <div class="tiny" style="margin-top:6px">全局个人覆写层在「设置 › 个人覆写层」（store_dir/profile.local.json，不进入 Git）。后端只归一化存储文本、不解析业务语义；继承链与生效预览是前端确定性推导，不代表网关数据面已加载，运行时按 cwdPrefix 解析项目 profile 需后端接入（当前未接入）。</div>
      <div class="card" style="margin-top:10px" data-role="v17-project-empty">
        <div class="card-head"><h3>未绑定项目</h3><span class="card-sub">当前未绑定项目，控制面只保存全局默认配置</span><span class="grow"></span><button class="btn sm primary" data-act="v17-noop">新增并绑定项目</button></div>
        <div class="tiny">新增项目后可在本机 v4-policies.json 中维护 profile / 个人覆写文本；这些是控制面副本，不会写入项目目录的 .buddy 文件。</div>
      </div>
    </section>`;
  }
  function v17Config() {
    const tab = ["mcp", "skills", "plugins", "generic"].includes(V.configTab) ? V.configTab : "mcp";
    const tabs = `<div class="tabs" role="tablist" data-role="v17-config-tabs">
      <button class="tab ${tab === "mcp" ? "on" : ""}" role="tab" aria-selected="${tab === "mcp"}" data-act="v17-config-tab|mcp">MCP 服务器</button>
      <button class="tab ${tab === "skills" ? "on" : ""}" role="tab" aria-selected="${tab === "skills"}" data-act="v17-config-tab|skills">Skills</button>
      <button class="tab ${tab === "plugins" ? "on" : ""}" role="tab" aria-selected="${tab === "plugins"}" data-act="v17-config-tab|plugins">插件</button>
      <button class="tab ${tab === "generic" ? "on" : ""}" role="tab" aria-selected="${tab === "generic"}" data-act="v17-config-tab|generic">通用能力</button>
    </div>`;
    let pane = "";
    if (tab === "mcp") pane = v17ConfigMcp();
    else if (tab === "skills") pane = v17ConfigSkills();
    else if (tab === "plugins") pane = v17ConfigPlugins();
    else pane = v17ConfigGeneric();
    return `${pageHead({
      eyebrow: "Buddy Switch",
      title: "配置与接入",
      sub: "MCP 服务器、Skills、插件的本地目录管理与各客户端同步",
      actions: ""
    })}
    ${tabs}${pane}`;
  }

  /* ======================================================================
     5. 扩展（对齐当前 GUI：Agent 插件 20 张卡 · 功能插件 11 条）
     ====================================================================== */
  const V17_AGENT_PLUGINS = [
    { id: "workbuddy", name: "WorkBuddy", feats: ["2API", "签到", "额度", "配置", "自动化", "隐私", "用量"], stats: "16 个账号 · 3 个分区 · 1 个页面", desc: "账号与登录、客户端、CodeBuddy CLI、计划任务、签到与积分、权限与诊断、日志、存储与缓存；统一 Token 账本按 Agent 统计。", page: true },
    { id: "trae", name: "Trae", feats: ["2API", "签到", "额度", "配置", "自动化", "用量"], stats: "10 个账号 · 3 个分区 · 1 个页面", desc: "账号与登录、客户端、端口与网络、计划任务、签到与积分、权限与诊断、日志；统一 Token 账本按 Agent 统计。", page: true },
    { id: "qoder", name: "Qoder", feats: ["2API", "签到", "额度", "配置", "自动化", "用量"], stats: "3 个账号 · 2 个分区 · 1 个页面", desc: "账号与登录、客户端、端口与网络、计划任务（含自动签到）；统一 Token 账本按 Agent 统计。", page: true },
    { id: "doubao", name: "豆包", feats: ["2API", "签到", "额度", "自动化"], stats: "0 个账号 · 每日签到 · :57896 2API 端口", desc: "账号与登录（网页 Cookie / 应用内浏览器）、每日签到领积分、2API 端口 57896、余额与用量独立账本。", page: true },
    { id: "loomy", name: "Loomy", feats: ["2API", "额度"], stats: "0 个账号 · —无签到 · :57897 2API 端口", desc: "账号与登录（客户端导入 / 短信验证码）、2API 端口 57897、余额与用量独立账本。", page: true },
    { id: "xiaohuanxiong", name: "小浣熊", feats: ["2API", "额度"], stats: "0 个账号 · —无签到 · :57898 2API 端口", desc: "账号与登录（网页授权 / xhx_token）、2API 端口 57898、余额与用量独立账本。", page: true },
    { id: "claude-code", name: "Claude Code", feats: ["接入", "用量"], stats: "无 2API · 无签到", desc: "Anthropic 官方 CLI；经 2API 网关接入，用量与请求日志归入本 Agent。" },
    { id: "codex", name: "Codex", feats: ["接入", "用量"], stats: "无 2API · 无签到", desc: "OpenAI Codex CLI；经 2API 网关接入，用量与请求日志归入本 Agent。" },
    { id: "opencode", name: "OpenCode", feats: ["接入", "用量"], stats: "无 2API · 无签到", desc: "开源终端编码 Agent；经 2API 网关接入，用量与请求日志归入本 Agent。" },
    { id: "dsh", name: "DSH", feats: ["接入", "用量"], stats: "无 2API · 无签到", desc: "DeepSeek 终端 Agent；经 2API 网关接入，用量与请求日志归入本 Agent。" },
    { id: "kimi", name: "Kimi", feats: ["2API", "接入", "用量"], stats: "0 个账号 · 2API 已接通 · 签到待接线", desc: "月之暗面 Kimi Code；账号可手动导入本机 token / cookie，经 2API 网关作为上游，用量与请求日志归入本 Agent。" },
    { id: "zcode", name: "ZCode", feats: ["2API", "接入", "用量"], stats: "0 个账号 · 2API 已接通 · 签到待接线", desc: "智谱 ZCode；账号可从本机 CLI 配置导入或手动粘贴凭据，经 2API 网关按 Anthropic 协议作为上游（api.z.ai / bigmodel.cn）。" },
    { id: "codebuddy", name: "CodeBuddy", feats: ["2API（待接线）", "接入", "用量"], stats: "0 个账号 · 2API 待接线 · 签到待接线", desc: "腾讯 CodeBuddy；账号可经 CLI 登录或手动凭据导入，经 2API 网关作为上游，用量与请求日志归入本 Agent。" },
    { id: "gemini", name: "Gemini", feats: ["2API", "接入", "用量"], stats: "0 个账号 · 2API 已接通 · 签到待接线", desc: "Google Gemini CLI；Google OAuth 回调登录，经 2API 网关按 Gemini / OpenAI 兼容协议作为上游（generativelanguage.googleapis.com）。" },
    { id: "copilot", name: "GitHub Copilot", feats: ["2API", "接入", "用量"], stats: "0 个账号 · 2API 已接通 · 签到待接线", desc: "GitHub Copilot CLI；GitHub 设备码授权登录，Copilot token 经 2API 网关作为上游，用量与请求日志归入本 Agent。" },
    { id: "pi", name: "Pi", feats: ["2API", "接入", "用量"], stats: "0 个账号 · 2API 已接通 · 签到待接线", desc: "Inflection Pi 终端 Agent；OpenAI Codex OAuth 登录态（access/refresh JWT）导入，经 2API 网关按 OpenAI 协议作为上游。" },
    { id: "grokbuild", name: "Grok Build", feats: ["2API（待接线）", "接入", "用量"], stats: "0 个账号 · 2API 待接线 · 签到待接线", desc: "xAI Grok Build；CLI 本机登录，凭据经 2API 网关作为上游，用量与请求日志归入本 Agent。" },
    { id: "minimax", name: "MiniMax Code", feats: ["2API", "签到", "接入", "用量"], stats: "0 个账号 · 2API 已接通 · 每日签到", desc: "MiniMax Code；手动导入 access token，经 2API 网关作为上游；支持每日签到（/status → /claim，agent.minimax.cn / .io）。" },
    { id: "agy", name: "Antigravity", feats: ["2API（待接线）", "接入", "用量"], stats: "0 个账号 · 2API 待接线 · 签到待接线", desc: "Google Antigravity（Agy）；Google OAuth 登录态（antigravity-cli）导入，经 2API 网关作为上游，用量与请求日志归入本 Agent。" },
    { id: "omp", name: "Oh My Pi", feats: ["2API（待接线）", "接入", "用量"], stats: "0 个账号 · 2API 待接线 · 签到待接线", desc: "Oh My Pi 终端 Agent；当前仅支持手动导入凭据（上游协议待对接），可占位为 2API 上游，用量与请求日志归入本 Agent。" }
  ];
  const V17_FUNCTION_PLUGINS = [
    { id: "page-sessions", name: "会话页", use: "page", kind: "页面", status: "已打开", tone: "ok", desc: "侧栏「会话」入口（页面插件），控制会话管理页的显示。" },
    { id: "page-agent-binding", name: "Agent 绑定页", use: "page", kind: "页面", status: "已打开", tone: "ok", desc: "「连接 › Agent」入口（页面插件），控制 Agent 绑定页的显示。" },
    { id: "entry-claude-code", name: "Claude Code 客户端接入", use: "connect", kind: "客户端接入", status: "可用", tone: "ok", desc: "把 Claude Code 的 Base URL / Key / 模型指向网关的某个供应商命名空间。" },
    { id: "protocol-openai", name: "OpenAI 协议", use: "connect", kind: "协议", status: "可用", tone: "ok", desc: "OpenAI Chat / Responses 兼容入口（/v1/chat/completions、/v1/responses）。" },
    { id: "protocol-anthropic", name: "Anthropic 协议", use: "connect", kind: "协议", status: "可用", tone: "ok", desc: "Anthropic Messages 兼容入口（/anthropic/v1/messages）。" },
    { id: "proto-gemini", name: "Gemini 协议", use: "connect", kind: "协议", status: "即将支持", tone: "info", desc: "Gemini /v1beta generateContent 入口（S3 规划，当前未启用）。" },
    { id: "wiring-agent", name: "Agent 配置写入", use: "connect", kind: "Wiring", status: "可用", tone: "ok", desc: "按各 Agent 的写入口径保存 Base URL / Key / 模型，保存后回读校验（wired / drifted / not-wired）。" },
    { id: "feishu-bridge", name: "飞书桥接", use: "connect", kind: "客户端接入", status: "未加载 · 待授权", tone: "warn", ext: true, desc: "外部插件 · sidecar：申请 notify:send、config:read 两项能力；默认不加载，审阅权限后才启用。" },
    { id: "routing-rule-engine", name: "路由规则引擎", use: "routing", kind: "路由引擎", status: "仅控制面", tone: "info", desc: "按 order 首条命中的确定性规则求值；模型调用为零。" },
    { id: "middleware-privacy-mask", name: "隐私遮罩中间件", use: "routing", kind: "中间件", status: "仅控制面", tone: "info", desc: "出站前把 API Key / 邮箱 / 手机号 / 证件替换为稳定占位符。" },
    { id: "export-markdown", name: "会话导出 Markdown", use: "tools", kind: "导出", status: "可用", tone: "ok", desc: "把会话导出为 Markdown（含模型 / 时间 / 工具摘要），只写本地。" }
  ];
  const V17_FN_USES = [
    ["all", "全部", 11], ["page", "页面", 2], ["connect", "接入与协议", 6], ["routing", "路由与隐私", 2], ["tools", "工具与导出", 1]
  ];
  function v17FeatChip(f) {
    if (f === "2API" || f === "签到" || f === "接入") return `<span class="chip ok">${q(f)}</span>`;
    if (f === "额度") return `<span class="chip info">${q(f)}</span>`;
    if (f.indexOf("待接线") >= 0) return `<span class="chip warn">${q(f)}</span>`;
    return `<span class="chip">${q(f)}</span>`;
  }
  function v17AgentPluginsPane() {
    return `<div class="grid cols-3 v17-plugin-grid" data-role="v17-agent-plugins">
      ${V17_AGENT_PLUGINS.map((p) => `<div class="plugin-card" data-role="v17-agent-plugin" data-agent="${q(p.id)}">
        <div class="plugin-top"><span class="v17-plugin-logo">${q(p.name.slice(0, 2).toUpperCase())}</span><b>${q(p.name)}</b> <span class="chip ok">已打开</span><span class="grow"></span><button class="switch on" role="switch" aria-checked="true" data-act="v17-noop" aria-label="开关 ${q(p.name)}"></button></div>
        <div class="v17-feat-row">${p.feats.map(v17FeatChip).join("")}</div>
        <div class="tiny v17-plugin-stats">${q(p.stats)}</div>
        <div class="plugin-desc">${q(p.desc)}</div>
        <div class="plugin-foot">${p.page ? '<button class="btn sm ghost" data-act="nav|' + (p.id === "workbuddy" ? "accounts" : "gateway") + '">打开配置分区 ›</button>' : '<span class="tiny">接入与用量</span>'}</div>
      </div>`).join("")}
    </div>
    <div class="tiny" style="margin-top:8px">关闭只隐藏入口与数据，不删除账号、配置和历史；重新打开即恢复。额度页的 Agent 筛选、账号计数、用量账本与模型目录随开关联动。</div>`;
  }
  function v17FunctionPluginsPane() {
    const use = V17_FN_USES.some((u) => u[0] === V.fnUse) ? V.fnUse : "all";
    const list = use === "all" ? V17_FUNCTION_PLUGINS : V17_FUNCTION_PLUGINS.filter((p) => p.use === use);
    return `<div class="toolbar" data-role="v17-fn-use">
      <span class="tiny" style="font-weight:600">按用途</span>
      ${V17_FN_USES.map((u) => `<button class="chip ${use === u[0] ? "info" : "outline"}" style="cursor:pointer" data-act="v17-fn-use|${u[0]}">${q(u[1])}<span class="chip-count">${u[2]}</span></button>`).join("")}
      <span class="grow"></span><span class="tiny">共 11 个功能插件 · 技术类型收在详情里</span>
    </div>
    <div class="grid cols-3 v17-plugin-grid" data-role="v17-function-plugins">
      ${list.map((p) => `<div class="plugin-card ${p.ext ? "external" : ""}" data-role="v17-function-plugin" data-plugin="${q(p.id)}">
        <div class="plugin-top"><span class="kind">${q(p.kind)}</span>${p.ext ? '<span class="chip warn">外部 · sidecar</span>' : '<span class="chip">内置</span>'}<span class="grow"></span><span class="chip ${p.tone}">${q(p.status)}</span></div>
        <div><div class="plugin-name">${q(p.name)}</div><div class="tiny mono">${q(p.id)}</div></div>
        <div class="plugin-desc">${q(p.desc)}</div>
        <div class="plugin-foot">${p.ext ? '<button class="btn sm primary" data-act="open-consent">审阅权限</button>' : '<span class="tiny">' + q(p.kind) + '</span>'}<span class="grow"></span><button class="btn sm ghost" data-act="v17-noop">查看详情</button></div>
      </div>`).join("")}
    </div>`;
  }
  function v17Plugins() {
    const tab = V.pluginsSub === "functions" ? "functions" : "agents";
    return `${pageHead({
      eyebrow: "安全与扩展",
      title: "扩展",
      sub: "所有 Agent 都是插件，功能集不同；开关立即生效。",
      actions: `<span class="chip ok">Agent 插件 20 / 20 已打开</span><span class="chip outline">12 个提供 2API · 5 个支持签到</span>`
    })}
    <div class="tabs" role="tablist" data-role="v17-plugins-tabs">
      <button class="tab ${tab === "agents" ? "on" : ""}" role="tab" aria-selected="${tab === "agents"}" data-act="v17-plugins-tab|agents">Agent 插件 20 / 20</button>
      <button class="tab ${tab === "functions" ? "on" : ""}" role="tab" aria-selected="${tab === "functions"}" data-act="v17-plugins-tab|functions">功能插件 11</button>
    </div>
    ${tab === "agents" ? v17AgentPluginsPane() : v17FunctionPluginsPane()}`;
  }

  /* ======================================================================
     6. Agent 绑定（对齐当前 GUI：已绑定 0 / 14 空态 · 添加绑定三步 · 可绑定目标 14）
     ====================================================================== */
  const V17_BIND_TARGETS = ["Claude Code", "Codex", "OpenCode", "DSH", "Kimi", "ZCode", "CodeBuddy", "Gemini", "GitHub Copilot", "Pi", "Grok Build", "MiniMax Code", "Antigravity", "Oh My Pi"];
  function v17AgentBinding() {
    const open = !!V.bindTargets;
    return `${pageHead({
      eyebrow: "连接",
      title: "Agent 绑定",
      sub: "把本机 Agent 指向网关的供应商命名空间",
      actions: `<span class="chip outline">已绑定 0 / 14</span>`
    })}
    <section class="card" data-role="v17-binding-card">
      <div class="card-head"><h3>Agent 绑定</h3><span class="card-sub">消费端：把 Agent 的 Base URL / Key / 模型指向统一网关的某个供应商命名空间；状态来自配置文件（wired / drifted / not-wired）</span><span class="grow"></span>
        <button class="btn sm primary" data-act="v17-bind-add">${ICON.plus} 添加绑定</button>
        <span class="chip outline">已绑定 0 / 14</span>
        <button class="btn sm" data-act="v17-noop">${ICON.shield || ""} 校验全部</button>
        <button class="btn sm" data-act="v17-noop">刷新</button>
      </div>
      <div class="v17-bind-empty" data-role="v17-binding-empty">
        <div class="v17-bind-icon">${ICON["agent-binding"] || ""}</div>
        <h3>还没有 Agent 绑定</h3>
        <p>默认不预置任何绑定。点「添加绑定」选择目标 Agent、供应商 / Agent 与模型，显式保存后才会写入本机 Agent 配置；绑定记录会持久化，刷新页面后仍在。</p>
        <div class="v17-bind-cta"><button class="btn primary" data-act="v17-bind-add">${ICON.plus} 添加绑定</button></div>
        <ol class="v17-bind-steps">
          <li><b>1</b> 添加绑定</li>
          <li><b>2</b> 选择目标 Agent 与供应商 / 模型</li>
          <li><b>3</b> 保存写入本机配置</li>
        </ol>
        <button class="btn sm v17-bind-targets-btn" data-act="v17-bind-targets" aria-expanded="${open}">查看可绑定目标 (14) ${open ? "▴" : "▾"}</button>
        ${open ? `<div class="v17-bind-targets" data-role="v17-binding-targets">${V17_BIND_TARGETS.map((t) => `<span class="chip outline">${q(t)}</span>`).join("")}</div>` : ""}
      </div>
      <div class="notice" data-role="v17-binding-note">绑定时会发生什么（真实写入口径）：① 把所选供应商的 baseUrl 与 API Key 写入该 Agent 配置的托管块：baseUrl 按 apiFormat 归一化 —— anthropic 不补 /v1（rootUrl 直接写 ANTHROPIC_BASE_URL），openai-chat / openai-responses 已带版本路径原样保留、裸主机才补 /v1；② Codex 托管块的 wire_api 随供应商 apiFormat：openai-responses → responses，其余 → chat；③ 各客户端按其官方配置入口写入 baseUrl / Key / 模型（托管块格式见后端 agent_wiring 目标规格）；其余用户配置原样保留；④ 写入后下次新会话生效，漂移可「编辑重新保存」或「校验」。</div>
    </section>`;
  }

  /* ======================================================================
     7. 供应商（对齐当前 GUI：5/6 启用 · API Key 6 · 账号池只读 4 命名空间 · SSE 流检查）
     ====================================================================== */
  const V17_PROVIDERS = [
    { name: "DeepSeek", id: "prov_demo_deepseek", on: true, proto: "OpenAI Chat", ns: "prov_demo_deepseek/", url: "https://api.deepseek.com/v1", auth: "已保存 sk-d••••0000", models: ["deepseek-chat", "deepseek-reasoner"], test: "上次测试：2026-12-25 06:58", note: "演示数据：主力日常对话模型", letter: "D", color: "#4f46e5" },
    { name: "OpenAI", id: "prov_demo_openai", on: true, proto: "Responses", ns: "prov_demo_openai/", url: "https://api.openai.com/v1", auth: "已保存 sk-d••••0000", models: ["gpt-5", "gpt-4o", "o3"], test: "上次测试：2026-12-25 01:58", note: "演示数据：Responses API", letter: "O", color: "#0d9488" },
    { name: "Anthropic", id: "prov_demo_anthropic", on: true, proto: "Anthropic", ns: "prov_demo_anthropic/", url: "https://api.anthropic.com", auth: "已保存 sk-a••••0000", models: ["claude-sonnet-4-5", "claude-opus-4-6"], test: "上次测试：2026-12-25 07:58", note: "演示数据：Claude Code 直连", letter: "A", color: "#d97706" },
    { name: "SiliconFlow", id: "prov_demo_siliconflow", on: true, proto: "OpenAI Chat", ns: "prov_demo_siliconflow/", url: "https://api.siliconflow.cn/v1", auth: "已保存 sk-d••••0000", models: ["deepseek-ai/DeepSeek-V3.2", "Qwen/Qwen3-Coder-480B-A35B-Instruct"], test: "上次测试：2026-12-24 12:58", note: "演示数据：国内中转", letter: "SF", color: "#6366f1" },
    { name: "本机 Ollama", id: "prov_demo_local", on: false, proto: "OpenAI Chat", ns: "prov_demo_local/", url: "http://localhost:11434/v1", auth: "本机免鉴权", models: ["qwen3:32b", "llama3.3:70b"], test: "未测试", note: "演示数据：停用态（本机离线）", letter: "O", color: "#6b7280" },
    { name: "OpenRouter", id: "prov_demo_openrouter", on: true, proto: "OpenAI Chat", port: "独立端口 :57893 · 运行中", ns: "prov_demo_openrouter/", url: "https://openrouter.ai/api/v1", auth: "已保存 sk-d••••0000", models: ["openai/gpt-5", "anthropic/claude-sonnet-4"], test: "上次测试：2026-12-25 07:58", note: "演示数据：专用网关端口 57893（运行中）", letter: "OR", color: "#7c3aed" }
  ];
  const V17_POOL_NS = [
    { id: "wb-cn", name: "WorkBuddy · 国内版", accts: ["jackey", "team-shared", "backup-01"], stat: "3 个账号 · 可用 2 · 冷却中 1", login: "已登录 · 可用 2", note: "jackey、team-shared、backup-01 已登录；qb 冷却中。" },
    { id: "trae-cn", name: "Trae · 国内版", accts: ["qa-bot"], stat: "1 个账号 · 可用 1", login: "已登录 · 可用 1", note: "qa-bot 已登录。" },
    { id: "qoder-cn", name: "Qoder · 国内版", accts: ["design-lab"], stat: "1 个账号 · 可用 1", login: "已登录 · 可用 1", note: "design-lab 已登录。" },
    { id: "doubao", name: "豆包", accts: ["jackey@example.com"], stat: "1 个账号 · 可用 1", login: "已登录 · 可用 1", note: "jackey@example.com 已登录。" }
  ];
  function v17Providers() {
    return `${pageHead({
      eyebrow: "连接",
      title: "供应商",
      sub: "上游供给：API Key / OAuth / 本机模型"
    })}
    <div class="kpi-strip" data-role="v17-provider-tiles">
      <div class="kpi"><span>已启用供应商</span><b>5 / 6</b><small>API Key 6 · OAuth 0</small></div>
      <div class="kpi"><span>Agent 账号池（只读）</span><b>4 个命名空间</b><small>来自 Agent 账号，不在此编辑</small></div>
      <div class="kpi"><span>Agent 绑定</span><b>0 / 14</b><small>无配置漂移</small></div>
      <div class="kpi"><span>独立端口</span><b>1 个</b><small>1 个运行中 · 统一网关固定 :57892 · 可选独立端口投影</small></div>
    </div>
    <section class="card" data-role="v17-provider-list">
      <div class="card-head"><h3>我的供应商</h3><span class="card-sub">统一网关的上游供给：API Key / OAuth / 本地免鉴权；命名空间即模型 id 前缀</span><span class="grow"></span>
        <button class="btn sm" data-act="v17-noop">刷新</button><button class="btn sm primary" data-act="v17-noop">${ICON.plus} 添加供应商</button></div>
      <div class="toolbar" style="margin:0 0 8px">
        <label class="search-input">${ICON.search}<input type="text" placeholder="搜索名称 / 地址 / 协议 / 模型" /></label>
        <span class="grow"></span><span class="tiny">6/6 个供应商</span>
      </div>
      <div class="grid cols-3 v17-provider-grid">
        ${V17_PROVIDERS.map((p) => `<div class="card v17-provider-card ${p.on ? "" : "off"}" data-role="v17-provider-card" data-id="${q(p.id)}">
          <div class="card-head" style="margin-bottom:6px">
            <span class="v17-provider-logo" style="background:${p.color}">${q(p.letter)}</span>
            <h3>${q(p.name)}</h3>${p.on ? '<span class="chip ok">已启用</span>' : '<span class="chip">已停用</span>'}
            <span class="grow"></span><button class="switch ${p.on ? "on" : ""}" role="switch" aria-checked="${p.on}" data-act="v17-noop" aria-label="开关 ${q(p.name)}"></button>
          </div>
          <div class="tiny mono">${q(p.id)}${p.port ? " · " + q(p.port) : ""}</div>
          <div class="v17-feat-row" style="margin:6px 0"><span class="chip outline">${q(p.proto)}</span><span class="chip outline mono">${q(p.ns)}</span><span class="chip outline">API Key</span></div>
          <div class="kv"><span class="k">命名空间</span><span class="v">${q(p.ns)}（模型 id 前缀）</span></div>
          <div class="kv"><span class="k">Base URL</span><span class="v mono" style="font-size:11px">${q(p.url)}</span></div>
          <div class="kv"><span class="k">鉴权</span><span class="v">${q(p.auth)}</span></div>
          <div class="kv"><span class="k">模型</span><span class="v">${p.models.map((m) => `<span class="chip outline mono" style="margin:0 3px 3px 0">${q(m)}</span>`).join("")}</span></div>
          <div class="kv"><span class="k">连接测试</span><span class="v tiny">${q(p.test)}</span></div>
          <div class="kv"><span class="k">备注</span><span class="v tiny">${q(p.note)}</span></div>
          <div class="plugin-foot">
            <button class="btn sm" data-act="v17-noop">测试连接</button>
            <button class="btn sm" data-act="v17-noop">拉取模型</button>
            <button class="btn sm" data-act="v17-noop">SSE 流检查</button>
            <button class="btn sm ghost" data-act="v17-noop">编辑</button>
            <button class="btn sm ghost" data-act="v17-noop">删除</button>
          </div>
        </div>`).join("")}
      </div>
    </section>
    <section class="card" style="margin-top:12px" data-role="v17-pool-list">
      <div class="card-head"><h3>Agent 账号池 · 只读</h3><span class="card-sub">Agent 供应商由 Agent 插件 + 账号池派生，不在这里添加 / 编辑 / 删除</span><span class="grow"></span><span class="chip outline">4 个命名空间</span></div>
      <div class="tbl-wrap"><table class="tbl"><thead><tr><th>命名空间</th><th>账号</th><th>状态</th><th>模型</th><th>说明</th><th></th></tr></thead><tbody>
        ${V17_POOL_NS.map((n) => `<tr data-role="v17-pool-row" data-ns="${q(n.id)}">
          <td><b class="mono">${q(n.id)}</b><div class="tiny">${q(n.name)}</div></td>
          <td>${q(n.stat)}<div class="tiny">${q(n.accts.join("、"))}</div></td>
          <td><span class="chip ok">${q(n.login)}</span></td>
          <td class="tiny">暂无已导入模型</td>
          <td class="tiny">${q(n.note)}</td>
          <td class="nowrap"><button class="btn sm ghost" data-act="nav|agent-binding">去 Agent 绑定 →</button><button class="btn sm ghost" data-act="nav|accounts">管理账号</button></td>
        </tr>`).join("")}
      </tbody></table></div>
      <div class="tiny" style="margin-top:8px">Agent 命名空间与模型 id 前缀一一对应（如 wb-cn/deepseek-chat）。账号、额度在「账号」页维护；停用的 Agent 命名空间可在「命名空间」或「Agent 绑定」应用时自动启用。</div>
    </section>`;
  }

  /* ======================================================================
     8. 动作 / 安装 / 调试句柄
     ====================================================================== */
  function v17HandleAction(act, arg) {
    if (act === "v17-config-tab") { V.configTab = ["mcp", "skills", "plugins", "generic"].includes(arg) ? arg : "mcp"; render(); return true; }
    if (act === "v17-skills-sub") { V.skillsSub = arg; render(); return true; }
    if (act === "v17-plugins-tab") { V.pluginsSub = arg === "functions" ? "functions" : "agents"; render(); return true; }
    if (act === "v17-fn-use") { V.fnUse = arg; render(); return true; }
    if (act === "v17-sess-tab") { V.sessionsTab = arg === "project" ? "project" : "time"; render(); return true; }
    if (act === "v17-bind-targets") { V.bindTargets = !V.bindTargets; render(); return true; }
    if (act === "v17-bind-add") { toast("添加绑定：原型演示稿不写入本机配置（真实实现：选择目标 Agent 与供应商 / 模型 → 保存写入本机配置）", "warn"); return true; }
    if (act === "v17-acc-state") { V.accState = ["all", "ok", "bad", "expiring"].includes(arg) ? arg : "all"; render(); return true; }
    if (act === "v17-noop") return true;
    return false;
  }

  VIEWS.overview = v17Overview;
  VIEWS.accounts = v17Accounts;
  VIEWS.sessions = v17Sessions;
  VIEWS.config = v17Config;
  VIEWS.plugins = v17Plugins;
  VIEWS["agent-binding"] = v17AgentBinding;
  VIEWS.providers = v17Providers;

  const __v17PrevHandleAction = handleAction;
  handleAction = function (act, arg) {
    if (v17HandleAction(act, arg)) return;
    return __v17PrevHandleAction.apply(this, arguments);
  };

  window.__v17 = {
    version: "v17",
    state: function () { return JSON.parse(JSON.stringify(V)); },
    reset: function () { state.v17 = Object.assign({}, V17_DEFAULT); state.dest = "overview"; render(); return true; },
    set: function (k, v) { if (k in V17_DEFAULT) V[k] = v; render(); return V[k]; },
    plugins: { agents: V17_AGENT_PLUGINS.length, functions: V17_FUNCTION_PLUGINS.length },
    bindingTargets: V17_BIND_TARGETS.length,
    providers: V17_PROVIDERS.length,
    accounts: V17_ACC_TOTAL
  };

  /* ---------- 首屏重渲染 ---------- */
  render();
})();