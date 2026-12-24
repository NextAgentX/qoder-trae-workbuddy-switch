/* ===== v16 层：额度页按 3 个页签（额度 / 用量 / 成本）重做信息架构 =====
 *
 * 设计依据：docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md（F1–F12 / D1–D15 / 五本账 L1–L5 / §3 信息架构 / §7 P2）。
 * 与发货实现同构（src/v4/features/usage/*、src/v4/pages/QuotaPage.tsx）：
 *   1) 3 个 tab：额度（还剩多少 / 何时到期 / 先用谁）· 用量（用在哪 / 多少钱）· 成本（订阅多少钱 / 单价对不对）；
 *      默认落在「额度」；旧 tab 值归一：calendar→quota、overview/quality→usage、subs→cost。
 *   2) 账本覆盖条（data-role="quota-coverage-bar"）：5 本账（credit / token / session / gateway / independent）各一个 chip，
 *      只列当前 Agent 命中的；点 chip 看数据源 / 覆盖 / 口径 / 单位；未命中任何账本给去向提示，不拿别本账凑数。
 *   3) tab 头 KPI（data-role="quota-tab-kpis"）：每张卡带账本小签 + 单位 + 截至；页级 KPI 条退役。
 *   4) 额度 tab：WB 积分账本（4 KPI + 14 天柱图 + 今日处方 + 到期日历 + 余额对账折叠 + 全部时独立账本汇总）/
 *      Trae·Qoder（账号池 4 KPI + 账号余额表 + 今日处方）/ 独立账本（单账本卡 + 余额趋势 + 最近请求）/
 *      接入型空态（去用量）/ 无 appType 空态。
 *   5) 用量 tab：全部·接入型 = 既有用量总览（v10UsageOverview）+ 账期与成本预估卡 + 「全部」底部折叠的网关流水账本；
 *      网关型（WorkBuddy / Trae / Qoder）= 说明卡 + 近 14 天网关流水账本（4 KPI + 逐日落库日 + 缺日=未记录）；
 *      独立账本型 = 提示 + 去额度看独立账本余额；无 appType = 空态。
 *   6) 成本 tab：不随顶部 Agent 变化；3 KPI（月订阅支出 / 本月会话成本 / 最近续费）+ 订阅台账 + 模型定价唯一入口
 *      （复用既有 v9-open-pricing 抽屉）。
 * 实现约定：仅重写 VIEWS.quota 并包装 handleAction / render；不改 v14 / v15 已有层代码（构建脚本只做版本锚点与
 *   4 处 quotaTab 值的迁移，见 build-iteration-2026-12-v16.cjs）。末尾 render() 并暴露 window.__v16。
 */
(function () {
  "use strict";

  /* ======================================================================
     0. 状态
     ====================================================================== */
  if (!state.v16) {
    state.v16 = {
      ledgerDetail: null,     // 覆盖条当前展开的账本 id
      reconcileOpen: false,   // 余额对账折叠
      periodOpen: false,      // 账期设置展开
      gatewayFoldOpen: false, // 「全部」用量 tab 底部网关流水账本
      rxExpanded: false       // 今日处方展开全部
    };
  }
  const V = state.v16;

  /* ======================================================================
     1. 账本模型（逐字对齐 src/v4/features/usage/quota-ledger.ts）
     ====================================================================== */
  const V16_LEDGERS = {
    credit: {
      id: "credit", name: "WB 积分账本", tag: "WB 积分", unit: "积分",
      source: "get_credit_statistics（本地观察 + 官方用量）",
      covers: "WorkBuddy 账号池（国内 + 海外）",
      note: "只统计 WorkBuddy 账号池的积分；本地观察与官方用量是同一本账的两种口径，二选一显示来源，不相加。"
    },
    token: {
      id: "token", name: "统一 Token 账本", tag: "统一 Token", unit: "Token",
      source: "get_token_statistics（近 7 天）",
      covers: "WorkBuddy / Trae（+ CodeBuddy CLI / IDE）",
      note: "按请求上报的 Token 汇总，仅参考；不与会话用量账本（USD）换算或比较。"
    },
    session: {
      id: "session", name: "会话用量账本", tag: "会话用量", unit: "USD",
      source: "usage_stats_*（扫描本机 CLI 会话日志）",
      covers: "Claude Code / Codex / OpenCode / Gemini 本机 CLI",
      note: "按模型定价把 Token 折算成 USD；只覆盖本机会话日志，不含网关流水，也不含积分。"
    },
    gateway: {
      id: "gateway", name: "网关流水账本", tag: "网关流水", unit: "Token / 积分",
      source: "gateway_usage/<日期>.jsonl",
      covers: "WorkBuddy / Trae / Qoder 统一网关请求",
      note: "统一网关记下的请求流水；近 14 天逐日落库在「用量」tab 只读展示，不并入会话用量账本的成本。"
    },
    independent: {
      id: "independent", name: "独立账本", tag: "独立账本", unit: "额度 / 积分",
      source: "账号 raw.remaining 最新采样",
      covers: "豆包 / Loomy / 小浣熊",
      note: "各平台自己的余额，不进统一 Token 账本，也不进会话用量账本。"
    }
  };
  const V16_LEDGER_ORDER = ["credit", "token", "session", "gateway", "independent"];
  const V16_SESSION_IDS = ["claude", "codex", "opencode", "gemini"];

  function v16Kind(agent) {
    if (!agent || agent === "all") return "all";
    if (agent === "workbuddy") return "credit";
    if (agent === "trae" || agent === "qoder") return "gateway";
    if (V10_EXT_IDS.indexOf(agent) >= 0) return "independent";
    if (V16_SESSION_IDS.indexOf(agent) >= 0) return "session";
    return "session-unmapped";
  }
  function v16LedgersFor(agent) {
    switch (v16Kind(agent)) {
      case "all": return V16_LEDGER_ORDER.slice();
      case "credit": return ["credit", "token", "gateway"];
      case "gateway": return agent === "trae" ? ["token", "gateway"] : ["gateway"];
      case "independent": return ["independent"];
      case "session": return ["session"];
      default: return [];
    }
  }
  function v16CoverageNote(agent) {
    switch (v16Kind(agent)) {
      case "all": return "各账本由不同数据源产生，不相加";
      case "credit": return "WorkBuddy 的积分 / Token / 网关流水分属三本账，不相加";
      case "gateway": return "网关流量记在网关流水账本，不进入会话用量账本";
      case "independent": return "独立账本只记录该平台自己的余额，不进统一账本";
      case "session": return "会话用量账本只统计本机会话日志（USD）";
      default: return "该 Agent 暂未接入用量账本映射";
    }
  }
  function v16UnmappedNote(name) {
    return name + " 暂未接入用量账本映射：它的请求可在网关请求日志里按 Agent 查看。";
  }
  function v16GatewayUsageNotice(name) {
    return name + " 是网关平台 Agent：它的模型请求记在网关流水账本，不进入会话用量账本（本机会话日志）。";
  }
  function v16NormalizeTab(tab) {
    if (tab === "quota" || tab === "calendar") return "quota";
    if (tab === "usage" || tab === "overview" || tab === "quality") return "usage";
    if (tab === "cost" || tab === "subs") return "cost";
    return "quota";
  }

  /* ======================================================================
     2. 静态样例数据（原型演示稿；口径与真实实现一致）
     ====================================================================== */
  /* 近 14 天 WB 积分消耗：null = 未记录（不补 0） */
  const V16_CREDIT_DAILY = [
    ["12-12", 168], ["12-13", 214], ["12-14", null], ["12-15", 305], ["12-16", 280], ["12-17", 120], ["12-18", 96],
    ["12-19", 188], ["12-20", 242], ["12-21", null], ["12-22", 260], ["12-23", 310], ["12-24", 205], ["12-25", 320]
  ];
  /* 网关流水账本（近 14 天，只含落库日）：[日期, Token, 请求, 上游积分, 失败, 当日被裁(下界)] */
  const V16_GW = {
    workbuddy: {
      retentionDays: 30,
      days: [
        ["2026-12-17", 2140, 5, 3.25, 0, false],
        ["2026-12-18", 5100, 12, 7.5, 1, false],
        ["2026-12-20", 980, 2, 1.25, 0, false],
        ["2026-12-22", 3620, 8, 5.0, 0, true],
        ["2026-12-24", 6900, 15, 9.75, 1, false],
        ["2026-12-25", 2840, 6, 4.25, 0, false]
      ]
    },
    trae: {
      retentionDays: 30,
      days: [
        ["2026-12-19", 4200, 9, 6.0, 0, false],
        ["2026-12-21", 1800, 4, 2.5, 1, false],
        ["2026-12-24", 2600, 5, 3.75, 0, false],
        ["2026-12-25", 1500, 3, 2.25, 0, false]
      ]
    },
    qoder: { retentionDays: 30, days: [] }
  };
  /* 订阅台账（账号级，全局） */
  const V16_SUBS = [
    { id: "wb", name: "WorkBuddy 国内版 · 月付", agent: "WorkBuddy", g: "WB", c: "#22b8d9", price: "¥39 / 月", renew: "12-28", days: "3 天后", util: 72, tone: "ok" },
    { id: "trae", name: "Trae 国内版 · 月付", agent: "Trae", g: "TR", c: "#ee6a6a", price: "¥30 / 月", renew: "12-28", days: "3 天后", util: 41, tone: "warn" },
    { id: "qoder", name: "Qoder Pro · 月付", agent: "Qoder", g: "QD", c: "#d977f0", price: "¥61 / 月", renew: "12-28", days: "3 天后", util: 55, tone: "ok" },
    { id: "claude", name: "Claude Max · 月付", agent: "Claude Code", g: "CC", c: "#e0815c", price: "¥144 / 月（$20）", renew: "12-30", days: "5 天后", util: 88, tone: "ok" }
  ];
  const V16_PERIOD = { startDay: 1, text: "12-01 → 12-31", total: 31, elapsed: 25, left: 6, monthToDate: 48.6 };

  /* ======================================================================
     3. 小工具
     ====================================================================== */
  function v16Int(n) { return Math.round(Number(n) || 0).toLocaleString("en-US"); }
  function v16Tok(n) {
    const v = Number(n) || 0;
    if (v >= 1e9) return (v / 1e9).toFixed(2) + "B";
    if (v >= 1e6) return (v / 1e6).toFixed(2) + "M";
    if (v >= 1e4) return (v / 1e3).toFixed(1) + "K";
    return String(Math.round(v));
  }
  function v16Usd(n) { return "$" + (Math.round((Number(n) || 0) * 100) / 100).toFixed(2); }
  function v16Credit(n) {
    const v = Number(n) || 0;
    if (Number.isInteger(v)) return v16Int(v);
    return v.toLocaleString("en-US", { minimumFractionDigits: 1, maximumFractionDigits: 3 });
  }
  function v16ParseInt(s) {
    const m = String(s == null ? "" : s).replace(/,/g, "").match(/-?\d+(\.\d+)?/);
    return m ? Number(m[0]) : 0;
  }
  function v16BarPct(value, max) {
    if (!(value > 0) || !(max > 0)) return 0;
    return Math.max(2, Math.min(100, Math.round((value / max) * 100)));
  }

  /* ======================================================================
     4. 账本覆盖条（QuotaCoverageBar）
     ====================================================================== */
  function v16CoverageBar(agent) {
    const kind = v16Kind(agent);
    const hit = v16LedgersFor(agent);
    const who = v10AgentLabel(agent);
    const chips = V16_LEDGER_ORDER.map(function (id) {
      const meta = V16_LEDGERS[id];
      const on = hit.indexOf(id) >= 0;
      const open = on && V.ledgerDetail === id;
      return '<button type="button" class="qcov-chip ' + (on ? "on" : "off") + '" data-role="quota-ledger-chip" data-ledger="' + id + '" data-on="' + on + '" aria-expanded="' + open + '" title="' + esc(meta.name) + '：点击看数据源 / 覆盖 / 口径" data-act="v16-ledger-chip|' + id + '">' + (on ? "✓ " : "○ ") + esc(meta.name) + (id === "token" && on ? "（仅参考）" : "") + "</button>";
    }).join("");
    const detailMeta = V.ledgerDetail && hit.indexOf(V.ledgerDetail) >= 0 ? V16_LEDGERS[V.ledgerDetail] : null;
    const detail = detailMeta
      ? '<div class="qcov-detail" data-role="quota-ledger-detail" data-ledger="' + detailMeta.id + '"><b>' + esc(detailMeta.name) + '</b><span class="qcov-detail-note">数据源：' + esc(detailMeta.source) + '</span><span class="qcov-detail-note">覆盖：' + esc(detailMeta.covers) + '</span><span class="qcov-detail-note">口径：' + esc(detailMeta.note) + '</span><span class="qcov-detail-note">单位：' + esc(detailMeta.unit) + "</span></div>"
      : "";
    const none = hit.length === 0 ? '<div class="qcov-none" data-role="quota-ledger-none">' + esc(v16UnmappedNote(who)) + "</div>" : "";
    const asof = kind === "credit" || kind === "all" ? '<span class="qcov-asof" data-role="quota-coverage-asof">数据截至 14:32</span>' : "";
    return '<section class="card qcov" data-role="quota-coverage-bar" data-agent="' + esc(agent) + '">' +
      '<div class="qcov-row"><span class="qcov-who">账本覆盖 · 当前：<b>' + esc(who) + '</b></span><span class="qcov-label">命中 ' + hit.length + ' / 5 本</span><span class="qcov-chips">' + chips + '</span><span class="grow"></span>' + asof + "</div>" +
      '<div class="qcov-note" data-role="quota-coverage-note" style="margin-top:6px">' + esc(v16CoverageNote(agent)) + "</div>" + none + detail +
      "</section>";
  }

  /* ======================================================================
     5. tab 头 KPI（QuotaTabKpis）
     ====================================================================== */
  function v16TabKpis(items, scope) {
    return '<div class="kpi-strip qkpi-strip qkpi-' + items.length + '" data-role="quota-tab-kpis" data-scope="' + esc(scope) + '">' +
      items.map(function (it) {
        return '<div class="kpi" data-role="quota-tab-kpi" data-kpi="' + esc(it.key) + '">' +
          '<span><span class="qkpi-label"><span class="qkpi-ledger" data-ledger="' + esc(it.ledgerId || "") + '">' + esc(it.ledger) + "</span>" + esc(it.label) + "</span></span>" +
          '<b><span class="qkpi-value">' + esc(it.value) + (it.unit ? '<span class="qkpi-unit">' + esc(it.unit) + "</span>" : "") + "</span></b>" +
          '<small><span class="qkpi-sub">' + esc(it.sub) + (it.asOf ? '<span class="qkpi-asof"> · ' + esc(it.asOf) + "</span>" : "") + "</span></small>" +
          "</div>";
      }).join("") + "</div>";
  }

  /* ======================================================================
     6. Tab ① 额度
     ====================================================================== */
  function v16CreditKpis(quotaAccounts) {
    const expiring = quotaAccounts.filter(function (a) { return a.soon === "临期"; });
    const expiringTotal = expiring.reduce(function (s, a) { return s + v16ParseInt(a.credits); }, 0);
    return v16TabKpis([
      { key: "credit-remaining", ledger: "WB 积分", ledgerId: "credit", label: "可用积分", value: "2,480", unit: "积分", sub: "上游资源接口快照 · 全部账号合计", asOf: "截至 14:32" },
      { key: "credit-month", ledger: "WB 积分", ledgerId: "credit", label: "本周期已用", value: "1,250", unit: "积分", sub: "自然月累计 · 本地观察口径", asOf: "截至 14:32" },
      { key: "credit-expiring", ledger: "WB 积分", ledgerId: "credit", label: "临期积分", value: v16Int(expiringTotal || 880), unit: "积分", sub: expiring.length ? expiring.length + " 个账号 · 7 天内到期" : "7 天内无到期积分包" },
      { key: "credit-next-expiry", ledger: "WB 积分", ledgerId: "credit", label: "下次到期", value: "12-28", sub: "最早到期的积分包" }
    ], "quota");
  }
  function v16AccountKpis(quotaAccounts) {
    const total = quotaAccounts.length;
    const bad = quotaAccounts.filter(function (a) { return a.cooling || a.needsRelogin; }).length;
    const expiring = quotaAccounts.filter(function (a) { return a.soon === "临期"; });
    const expiringTotal = expiring.reduce(function (s, a) { return s + v16ParseInt(a.credits); }, 0);
    return v16TabKpis([
      { key: "account-count", ledger: "账号池", ledgerId: "", label: "账号数", value: v16Int(total), unit: "个", sub: "当前筛选下的账号" },
      { key: "account-usable", ledger: "账号池", ledgerId: "", label: "可用账号", value: v16Int(total - bad), unit: "个", sub: bad ? bad + " 个冷却 / 需重新登录" : "全部可用" },
      { key: "account-expiring", ledger: "账号池", ledgerId: "", label: "临期积分", value: v16Int(expiringTotal), unit: "积分", sub: expiring.length ? expiring.length + " 个账号 · 7 天内到期" : "无临期积分" },
      { key: "account-next-expiry", ledger: "账号池", ledgerId: "", label: "下次到期", value: expiring.length ? "12-28" : "—", sub: expiring.length ? "最早到期的积分包" : "7 天内无到期积分包" }
    ], "quota");
  }

  function v16CreditChartCard() {
    const max = Math.max.apply(null, V16_CREDIT_DAILY.map(function (d) { return d[1] || 0; }).concat([1]));
    const bars = V16_CREDIT_DAILY.map(function (d, i) {
      const missing = d[1] == null;
      const today = i === V16_CREDIT_DAILY.length - 1;
      const h = missing ? 0 : Math.max(4, Math.round((d[1] / max) * 100));
      const title = d[0] + " · " + (missing ? "未记录" : d[1] + " 积分");
      return '<div class="q16-bar-col" title="' + esc(title) + '"><div class="q16-bar' + (missing ? " missing" : "") + (today ? " today" : "") + '" style="height:' + h + '%"></div><span class="q16-bar-lbl">' + esc(d[0]) + "</span></div>";
    }).join("");
    return '<section class="card" data-role="quota-credit-ledger">' +
      '<div class="card-head"><h3>近 14 天积分消耗 · WB 积分账本</h3><span class="card-sub">get_credit_statistics · 缺日 = 未记录</span><span class="grow"></span><span class="chip outline">全部区域</span></div>' +
      '<div class="q16-chart">' + bars + "</div>" +
      '<div class="q16-legend"><span><i class="today"></i>今日</span><span><i></i>已记录</span><span><i class="missing"></i>未记录（不补零）</span></div>' +
      '<div class="q16-metrics"><div class="q16-metric"><span class="tiny">近 7 天消耗</span><b>430 <span class="qkpi-unit">积分</span></b><small>本地观察口径</small></div>' +
      '<div class="q16-metric"><span class="tiny">本月已用</span><b>1,250 <span class="qkpi-unit">积分</span></b><small>12-01 → 12-25 · 本地观察</small></div>' +
      '<div class="q16-metric"><span class="tiny">官方用量（本月）</span><b>1,190 <span class="qkpi-unit">积分</span></b><small>官方结算口径 · 与本地观察分列</small></div></div>' +
      "</section>";
  }

  function v16IndependentSummary() {
    const rows = V10_EXT_IDS.filter(v10AgentOn).map(function (ep) {
      const meta = V6_EXT_META[ep];
      const u = v6ExtUsageOf(ep);
      const list = v6ExtAccountsOf(ep);
      return '<div class="q16-ext-row"><span class="q16-ext-tile" style="background:' + esc(V10_AGENTS[ep].c) + '">' + esc(V10_AGENTS[ep].g) + "</span><b>" + esc(meta.name) + '</b><span class="mono tiny">2API :' + V10_EXT_PORT[ep] + '</span><span class="grow"></span><span>' + esc(meta.currency) + Number(u.balance).toFixed(2) + ' <span class="qkpi-unit">可用余额</span></span><span class="tiny">' + list.length + " 个只读账号</span></div>";
    }).join("");
    return '<section class="card" data-role="independent-ledger-card" data-agent="all">' +
      '<div class="card-head"><h3>独立账本</h3><span class="card-sub">豆包 / Loomy / 小浣熊 · 各自平台余额，不进入统一 Token 账本</span><span class="grow"></span><span class="chip warn">只读汇总</span></div>' +
      (rows || '<div class="empty"><p>独立账本插件都已停用。</p></div>') +
      '<div class="tiny" style="margin-top:8px">在顶部 Agent 筛选条选中具体平台可查看单本账的余额趋势与最近请求。</div>' +
      "</section>";
  }

  function v16RxCard(quotaAccounts, whoLabel) {
    const expiring = quotaAccounts.filter(function (a) { return a.soon === "临期"; });
    const normal = quotaAccounts.filter(function (a) { return a.soon !== "临期" && !a.cooling && !a.needsRelogin && a.credits && a.credits !== "—"; });
    const cooling = quotaAccounts.filter(function (a) { return a.cooling; });
    const all = expiring.concat(normal, cooling);
    const shown = V.rxExpanded ? all : all.slice(0, 2);
    const items = shown.map(function (a, idx) {
      const isExp = a.soon === "临期";
      const isCool = !!a.cooling;
      return '<div class="q16-rx-item" data-role="quota-rx-item" data-account="' + esc(a.name) + '">' +
        '<span class="q16-rx-ico ' + (isExp ? "" : "ok") + '">' + (isExp ? "临" : isCool ? "冷" : "✓") + "</span>" +
        '<div class="q16-rx-main"><div class="q16-rx-title">' + esc(a.name.split("@")[0]) + " · " + (isExp ? "临期积分 " + esc(a.credits) : isCool ? "冷却中" : "可用 " + esc(a.credits)) + " " + accountPlatformBadge(a) + (isExp ? ' <span class="chip warn">即将过期</span>' : isCool ? ' <span class="chip outline">冷却中</span>' : "") + "</div>" +
        '<div class="q16-rx-desc">' + esc(a.note || "—") + "；" + (isExp ? "建议现在优先用完，避免积分到期浪费。" : isCool ? "冷却结束后自动回到候选；当前建议避开高频任务。" : "当前账户健康，可按计划承接任务。") + "</div>" +
        (isExp && idx === 0 ? '<div style="margin-top:7px"><button type="button" class="btn sm ' + (state.qPriority ? "" : "primary") + '" data-write data-act="q-priority">' + (state.qPriority ? "✓ 已加入今日优先 · 点击取消" : "设为今日优先") + "</button></div>" : "") +
        "</div></div>";
    }).join("");
    const body = all.length === 0
      ? '<div class="empty" style="padding:18px"><p>' + esc(whoLabel) + " 当前没有可用的积分处方。</p></div>"
      : items + (all.length > 2 ? '<div class="q16-rx-more"><button type="button" class="btn sm ghost" data-role="quota-rx-toggle" data-act="v16-rx-toggle">' + (V.rxExpanded ? "收起" : "展开全部 " + all.length + " 条") + "</button></div>" : "");
    return '<section class="card" data-role="quota-prescription"><div class="card-head"><h3>今日处方</h3><span class="card-sub">按最近到期排序 · 先用快到期的 · 当前筛选：' + esc(whoLabel) + "</span></div>" + body + "</section>";
  }

  function v16CalendarCard() {
    const start = [
      ["12-25", "今天 周五", ["800 积分到期 · 06:00", "qa-bot · 临期"]],
      ["12-26", "周六", []],
      ["12-27", "周日", []],
      ["12-28", "周一", ["续费日 · WorkBuddy / Trae / Qoder"]],
      ["12-29", "周二", []],
      ["12-30", "周三", ["续费日 · Claude Max"]],
      ["12-31", "周四", ["月额度重置"]]
    ];
    const cells = start.map(function (d, i) {
      const evs = d[2].length
        ? d[2].map(function (e) { return '<span class="q16-cal-ev">' + esc(e) + "</span>"; }).join("")
        : '<span class="q16-cal-ev none">无到期事件</span>';
      return '<div class="q16-cal-day' + (i === 0 ? " today" : "") + '"><div class="d"><b>' + esc(d[0]) + "</b><span>" + esc(d[1]) + "</span></div>" + evs + "</div>";
    }).join("");
    return '<section class="card" style="margin-top:12px" data-role="quota-expiry-calendar"><div class="card-head"><h3>到期日历 · 未来 7 天</h3><span class="card-sub">积分包到期 / 续费日 / 月额度重置</span><span class="grow"></span><span class="anno">X1 · WP-C6</span></div><div class="q16-cal-grid">' + cells + "</div></section>";
  }

  function v16ReconcileFold() {
    const body = V.reconcileOpen
      ? '<div data-role="quota-reconcile-body" style="margin-top:8px">' +
        '<div class="q16-kv"><span>上游余额（当前）</span><b>2,480 积分</b></div>' +
        '<div class="q16-kv"><span>本地观察（本月）</span><b>1,250 积分</b></div>' +
        '<div class="q16-kv"><span>官方用量（本月）</span><b>1,190 积分</b></div>' +
        '<div class="q16-kv"><span>偏差（本地 − 官方）</span><b>+60 积分 · 4.8%</b></div>' +
        '<div class="bar-note tiny" style="margin-top:8px">本地观察是快照差，官方是结算口径 —— 两者分列，不相加、不互相覆盖。偏差 &gt; 5% 时提示重新同步。</div></div>'
      : "";
    return '<section class="card" style="margin-top:12px" data-role="quota-reconcile-fold"><div class="card-head"><h3>余额对账</h3><span class="card-sub">上游余额 vs 本地观察 vs 官方用量 · 只在本账本内对</span><span class="grow"></span><button type="button" class="btn sm ghost" data-role="quota-reconcile-toggle" aria-expanded="' + V.reconcileOpen + '" data-act="v16-reconcile-toggle">' + (V.reconcileOpen ? "收起对账明细" : "展开对账明细") + "</button></div>" + body + "</section>";
  }

  function v16GatewayAccountsCard(quotaAccounts) {
    const rows = quotaAccounts.map(function (a) {
      const soon = a.soon === "临期";
      const tone = a.needsRelogin ? "bad" : a.cooling ? "warn" : "ok";
      const stateTxt = a.needsRelogin ? "需重新登录" : a.cooling ? "冷却中" : (a.state || "正常");
      return '<tr><td>' + esc(a.name.split("@")[0]) + "</td><td>" + accountPlatformBadge(a) + "</td><td>" + esc(a.credits || "—") + '</td><td class="r">' + (soon ? esc(a.credits || "—") : "—") + "</td><td>" + (soon ? "12-28" : "—") + '</td><td><span class="chip ' + tone + '">' + esc(stateTxt) + "</span></td></tr>";
    }).join("");
    const table = quotaAccounts.length === 0
      ? '<div class="empty" style="padding:18px"><p>当前筛选下没有账号。</p></div>'
      : '<div class="tbl-wrap"><table class="tbl" data-role="quota-gateway-accounts-table"><thead><tr><th>账号</th><th>平台</th><th>可用余额</th><th class="r">临期积分</th><th>到期日</th><th>状态</th></tr></thead><tbody>' + rows + "</tbody></table></div>";
    return '<section class="card" data-role="quota-gateway-accounts"><div class="card-head"><h3>账号余额</h3><span class="card-sub">账号池自己的余额 / 积分（各自平台口径，不进 WB 积分账本，也不折算 USD）</span><span class="grow"></span><span class="chip outline">账号池</span></div>' + table +
      '<div class="tiny" style="margin-top:8px">网关请求的 Token / 积分流水记在网关流水账本（近 14 天逐日在「用量」tab 只读展示）。</div></section>';
  }

  function v16ExtTile(id) {
    const a = V10_AGENTS[id];
    return '<span class="q16-ext-tile" style="background:' + esc(a.c) + '">' + esc(a.g) + "</span>";
  }

  function v16IndependentCard(ep) {
    const a = V10_AGENTS[ep];
    const meta = V6_EXT_META[ep];
    const u = v6ExtUsageOf(ep);
    const list = v6ExtAccountsOf(ep);
    const samples = (u.samples || []).map(Number).filter(function (v) { return Number.isFinite(v); });
    const first = samples.length ? samples[0] : null;
    const last = samples.length ? samples[samples.length - 1] : null;
    const delta = first != null && last != null ? Math.round((last - first) * 100) / 100 : null;
    const pct = first > 0 && delta != null ? (delta / first * 100).toFixed(1) : null;
    const trend = samples.length >= 2
      ? '<div class="qext-spark" data-role="quota-independent-spark" role="img" aria-label="余额趋势折线">' + v6SparkSvg(samples) + "</div>" +
        '<div class="qext-trend-meta" data-role="quota-independent-trend-meta"><span>最早 <b>' + esc(meta.currency) + first.toFixed(2) + '</b></span><span>最新 <b>' + esc(meta.currency) + last.toFixed(2) + '</b></span><span class="' + (delta < 0 ? "qext-down" : "qext-up") + '" data-role="quota-independent-trend-delta">' + (delta > 0 ? "+" : "") + delta.toFixed(2) + (pct != null ? "（" + pct + "%）" : "") + "</span></div>" +
        '<div class="tiny">' + samples.length + " 个本地采样点 · 已观测余额，不代表平台口径消耗 · 最近采样 " + esc(u.lastSample || "—") + "</div>"
      : '<div class="tiny" data-role="quota-independent-trend-empty">余额采样不足（' + samples.length + "/2）—— 每次在额度页刷新余额会自动记录一条采样，下次刷新后这里会出现趋势。</div>";
    const reqs = (u.requests || []).slice(0, 5);
    const reqRows = reqs.map(function (r) {
      const ok = String(r.status) === "200";
      return '<tr data-role="quota-independent-request-row"><td class="mono">' + esc(r.time) + "</td><td>" + esc(r.model) + "</td><td>" + esc(r.proto) + '</td><td><span class="chip ' + (ok ? "ok" : "warn") + '">' + esc(r.status) + '</span></td><td class="r">' + esc(r.tokens) + "</td></tr>";
    }).join("");
    const reqTable = reqs.length
      ? '<div class="tbl-wrap"><table class="tbl qext-tbl" data-role="quota-independent-requests-table"><thead><tr><th>时间</th><th>模型</th><th>协议</th><th>状态</th><th class="r">Token</th></tr></thead><tbody>' + reqRows + "</tbody></table></div>"
      : '<div class="tiny" data-role="quota-independent-requests-empty">该独立账本还没有经网关转发的请求记录。</div>';
    const failed = (u.requests || []).filter(function (r) { return String(r.status) !== "200"; }).length;
    return '<section class="card" data-role="independent-ledger-card" data-agent="' + ep + '">' +
      '<div class="card-head"><h3>' + esc(a.name) + ' · 余额与用量</h3><span class="card-sub">独立账本 · 2API 只读账号 · 接口返回的实时余额</span><span class="grow"></span><span class="chip outline mono">127.0.0.1:' + V10_EXT_PORT[ep] + '</span><span class="chip warn">只读汇总</span></div>' +
      '<div class="kv"><span class="k">可用余额</span><span class="v"><b>' + esc(meta.currency) + Number(u.balance).toFixed(2) + "</b> · " + list.length + " 个只读账号 · 接口返回的实时余额 · 未知显示 —</span></div>" +
      '<div class="tiny" style="margin-top:6px">' + esc(a.note || "") + "</div>" +
      '<div class="qext-details" data-role="quota-independent-details" data-provider="' + ep + '">' +
      '<section class="qext-card" data-role="quota-independent-trend"><div class="qext-head"><h4>余额趋势</h4><span class="tiny">本地采样 ' + samples.length + " 个点 · 已观测余额，不代表平台口径消耗</span></div>" + trend + "</section>" +
      '<section class="qext-card" data-role="quota-independent-requests"><div class="qext-head"><h4>最近请求</h4><span class="tiny">经网关转发的请求明细 · 共 ' + (u.requests || []).length + " 条" + (failed ? " · 失败 " + failed : "") + "</span></div>" + reqTable + "</section>" +
      "</div></section>";
  }

  function v16QuotaTab(agent) {
    const kind = v16Kind(agent);
    const info = agent === "all" ? null : v10Agent(agent);
    const name = info ? info.name : "该 Agent";
    const quotaAccounts = v10QuotaAccounts(agent);
    const whoLabel = agent === "all" ? "全部 Agent" : name;

    if (kind === "session") {
      return '<div data-role="quota-ledger-tab" data-kind="session"><section class="card" data-role="quota-client-agent-empty"><div class="empty"><span class="v9-glyph v10-empty-glyph" style="--gc:' + info.c + '">' + info.g + "</span><h3>" + esc(name) + " 是接入 / 用量型 Agent 插件</h3><p>它没有账号池、积分台账与订阅记录；它产生的请求记在会话用量账本（USD）。</p><div class=\"toolbar\" style=\"justify-content:center;margin-top:10px\"><button type=\"button\" class=\"btn primary\" data-role=\"quota-go-usage\" data-act=\"v16-go-usage\">查看 " + esc(name) + ' 的用量</button><button type="button" class="btn" data-act="v10-agent|all">看全部 Agent</button></div></div></section></div>';
    }
    if (kind === "session-unmapped") {
      return '<div data-role="quota-ledger-empty" data-kind="session-unmapped"><section class="card"><div class="card-head"><h3>' + esc(name) + ' · 额度</h3><span class="card-sub">暂无会话用量账本映射</span></div><div class="notice">' + esc(name) + ' 没有本机会话扫描器：会话用量账本里没有它的数据（不是 0，是未接入）。它的请求可在「网关 › 请求日志」按 Agent 查看。</div><div class="row" style="margin-top:10px;gap:8px"><button type="button" class="btn sm" data-role="quota-goto-gateway-logs" data-act="v16-goto-gateway-logs">去网关请求日志</button><button type="button" class="btn sm ghost" data-act="v10-agent|all">看全部 Agent</button></div></section></div>';
    }
    if (kind === "independent") {
      return '<div data-role="quota-ledger-tab" data-kind="independent"><div data-role="quota-ledger-independent">' + v16IndependentCard(agent) + "</div></div>";
    }
    if (kind === "gateway") {
      return '<div data-role="quota-ledger-tab" data-kind="gateway">' + v16AccountKpis(quotaAccounts) +
        '<div class="q16-banner"><span>ℹ️</span><div><b>' + esc(name) + ' 没有 WB 积分账本</b> —— 额度取自账号余额（账号池数据），不进入 14 天积分图，也不与 WB 积分相加。</div></div>' +
        '<div class="q16-2col"><div class="q16-stack">' + v16GatewayAccountsCard(quotaAccounts) + '</div><div class="q16-stack">' + v16RxCard(quotaAccounts, whoLabel) + "</div></div>" + v16CalendarCard() + "</div>";
    }
    /* all / credit → WB 积分账本 */
    return '<div data-role="quota-ledger-tab" data-kind="' + kind + '">' + v16CreditKpis(quotaAccounts) +
      '<div class="q16-2col"><div class="q16-stack">' + v16CreditChartCard() + (kind === "all" ? v16IndependentSummary() : "") + '</div><div class="q16-stack">' + v16RxCard(quotaAccounts, whoLabel) + "</div></div>" +
      v16CalendarCard() + v16ReconcileFold() + "</div>";
  }

  /* ======================================================================
     7. Tab ② 用量
     ====================================================================== */
  function v16PeriodCard() {
    const p = V16_PERIOD;
    const forecast = p.elapsed > 0 ? (p.monthToDate / p.elapsed) * p.total : p.monthToDate;
    const settings = V.periodOpen
      ? '<div class="q16-period-settings" data-role="quota-period-settings"><label>账期起始日<select data-role="quota-forecast-cycle-select" aria-label="账期起始日"><option selected>每月 ' + p.startDay + " 日</option><option>每月 15 日</option></select></label>" +
        '<label>跟随订阅<select data-role="quota-forecast-follow-select" aria-label="跟随订阅"><option selected>不跟随（自然月）</option><option>Claude Max · 续费日 30</option></select></label>' +
        '<span class="tiny" data-role="quota-forecast-anchor-source">锚点来源：自然月 · 起始日：每月 ' + p.startDay + " 日</span></div>"
      : "";
    return '<section class="card" style="margin-top:12px" data-role="quota-period-card">' +
      '<div class="card-head"><h3>账期与成本预估</h3><span class="card-sub">会话用量账本 · USD · 不是预算：不画进度条、不做节奏判断</span><span class="grow"></span><span class="chip outline" data-role="quota-forecast-anchor-source">锚点来源：自然月</span>' +
      '<button type="button" class="btn sm ghost" data-role="quota-period-toggle" aria-expanded="' + V.periodOpen + '" data-act="v16-period-toggle">' + (V.periodOpen ? "收起账期设置" : "账期设置") + "</button></div>" +
      '<div class="q16-period-metrics"><div class="q16-metric"><span class="tiny">账期</span><b>' + esc(p.text) + ' <span class="qkpi-unit">共 ' + p.total + ' 天</span></b><small>起始日：每月 ' + p.startDay + " 日</small></div>" +
      '<div class="q16-metric"><span class="tiny">本期已用</span><b>' + v16Usd(p.monthToDate) + ' <span class="qkpi-unit">USD</span></b><small>已过 ' + p.elapsed + " 天 · 剩余 " + p.left + " 天</small></div>" +
      '<div class="q16-metric"><span class="tiny">本月预估成本</span><b data-role="quota-period-forecast">' + v16Usd(forecast) + ' <span class="qkpi-unit">USD</span></b><small>= 本期已用 ÷ 已过天数 × 总天数（线性外推，不做「月度节奏」判断）</small></div></div>' +
      settings + "</section>";
  }

  function v16GatewayPanel(platform) {
    const name = V10_AGENTS[platform] ? V10_AGENTS[platform].name : platform;
    const data = V16_GW[platform] || { retentionDays: 30, days: [] };
    const days = data.days;
    let head = '<div class="card-head"><h3>网关流水账本 · ' + esc(name) + '</h3><span class="card-sub">只统计经网关转发的请求 · 近 14 天</span><span class="grow"></span><span class="qgw-badge" data-role="quota-gateway-ledger-badge">只读 · 不进会话用量账本</span></div>';
    if (days.length === 0) {
      return '<section class="card qgw" data-role="quota-gateway-ledger-source" data-platform="' + platform + '">' + head +
        '<div class="notice" data-role="quota-gateway-ledger-empty">近 14 天没有落库的网关流水（缺日 = 未记录，不是 0）。到「网关 › 请求日志」确认网关是否转发过请求。</div></section>';
    }
    let requests = 0, total = 0, credit = 0, failed = 0, truncatedDays = 0;
    days.forEach(function (d) {
      requests += d[2]; total += d[1]; credit += d[3]; failed += d[4];
      if (d[5]) truncatedDays += 1;
    });
    const max = Math.max.apply(null, days.map(function (d) { return d[1]; }).concat([1]));
    const okRate = requests > 0 ? ((requests - failed) / requests * 100).toFixed(1) + "%" : "—";
    const kpis = '<div class="kpi-strip qgw-strip" data-role="quota-gateway-ledger-kpis">' +
      '<div class="kpi" data-kpi="gateway-requests"><span>请求数</span><b>' + v16Int(requests) + "</b><small>覆盖 " + days.length + "/14 天</small></div>" +
      '<div class="kpi" data-kpi="gateway-tokens"><span>网关 Token</span><b>' + v16Tok(total) + "</b><small>输入 / 输出按落库口径</small></div>" +
      '<div class="kpi" data-kpi="gateway-credit"><span>上游积分</span><b>' + esc(v16Credit(credit)) + "</b><small>网关账本口径 · 不折 USD</small></div>" +
      '<div class="kpi" data-kpi="gateway-failed"><span>失败请求</span><b>' + v16Int(failed) + "</b><small>成功率 " + okRate + "</small></div></div>";
    const rows = days.map(function (d) {
      return '<div class="qgw-day" data-day="' + d[0] + '"><span class="qgw-day-key">' + d[0].slice(5) + '</span><span class="qgw-bar" aria-hidden="true"><i style="width:' + v16BarPct(d[1], max) + '%"></i></span><span class="qgw-day-val">' + (d[5] ? "≥" : "") + v16Tok(d[1]) + '</span><span class="qgw-day-req">' + v16Int(d[2]) + " 次" + (d[4] ? " · 失败 " + d[4] : "") + "</span></div>";
    }).join("");
    const lastDay = days[days.length - 1][0];
    const foot = '<div class="tiny qgw-foot" data-role="quota-gateway-ledger-foot">最近落库 ' + lastDay + " · 账本保留 " + data.retentionDays + " 天 · 缺日 = 未记录，不是 0" + (truncatedDays ? " · " + truncatedDays + " 天日志被裁（≥ 为下界）" : "") + "</div>";
    return '<section class="card qgw" data-role="quota-gateway-ledger-source" data-platform="' + platform + '">' + head + kpis +
      '<div class="qgw-days" data-role="quota-gateway-ledger-days">' + rows + "</div>" + foot + "</section>";
  }

  function v16GatewayFold() {
    const body = V.gatewayFoldOpen
      ? '<div class="qgw-list" data-role="quota-gateway-ledger" data-agent="all">' + ["workbuddy", "trae", "qoder"].map(v16GatewayPanel).join("") + "</div>"
      : "";
    return '<section class="card qgw-fold" data-role="quota-gateway-ledger-fold"><div class="card-head"><h3>网关流水账本</h3><span class="card-sub">WorkBuddy / Trae / Qoder · 只统计经网关转发的请求 · 与会话用量账本不相加</span><span class="grow"></span><button type="button" class="btn sm ghost" data-role="quota-gateway-ledger-toggle" aria-expanded="' + V.gatewayFoldOpen + '" data-act="v16-gateway-toggle">' + (V.gatewayFoldOpen ? "收起网关流水账本" : "查看网关流水账本") + "</button></div>" + body + "</section>";
  }

  function v16UsageTab(agent) {
    const kind = v16Kind(agent);
    const info = agent === "all" ? null : v10Agent(agent);
    const name = info ? info.name : "该 Agent";

    if (kind === "credit" || kind === "gateway") {
      return '<div data-role="quota-usage-gateway-notice"><section class="card"><div class="card-head"><h3>' + esc(name) + ' · 用量</h3><span class="card-sub">网关平台 Agent · 不走本机会话日志</span></div>' +
        '<div class="notice" data-role="quota-gateway-notice-text">ℹ️ ' + esc(v16GatewayUsageNotice(name)) + " 会话用量账本（USD）只统计 Claude Code / Codex / OpenCode / Gemini 本机 CLI 的会话日志。</div>" +
        '<div class="row" style="margin-top:10px;gap:8px;flex-wrap:wrap"><button type="button" class="btn sm primary" data-role="quota-goto-gateway-logs" data-act="v16-goto-gateway-logs">去「网关 › 请求日志」按 Agent 查看</button>' +
        '<button type="button" class="btn sm ghost" data-role="quota-usage-view-all" data-act="v16-view-all-usage">查看全部 Agent 的会话用量</button></div>' +
        '<div class="tiny" style="margin-top:8px">网关流水的 Token / 积分 / 成功率记在网关流水账本（下方近 14 天逐日）；它的质量口径在全部 Agent 的「用量 › 明细 › 质量」里按账号分列展示。</div></section>' +
        '<div class="qgw-list" data-role="quota-gateway-ledger" data-agent="' + esc(agent) + '" style="margin-top:12px">' + v16GatewayPanel(agent) + "</div></div>";
    }
    if (kind === "independent") {
      const meta = V6_EXT_META[agent];
      return '<div data-role="quota-usage-independent"><section class="card"><div class="card-head"><h3>' + esc(name) + ' · 用量</h3><span class="card-sub">独立账本 · 2API 端口 <span class="mono">127.0.0.1:' + V10_EXT_PORT[agent] + "</span></span></div>" +
        '<div class="notice">' + esc(name) + ' 的余额与消耗记在<b>独立账本</b>（' + esc(meta.currency) + "）：不进入会话用量账本，也不进入网关流水账本。</div>" +
        '<div style="margin-top:10px"><button type="button" class="btn sm" data-role="quota-goto-ledger-tab" data-act="quota-tab|quota">去「额度」看独立账本余额</button></div></section></div>';
    }
    if (kind === "session-unmapped") {
      return '<div data-role="quota-usage-unmapped"><section class="card"><div class="card-head"><h3>' + esc(name) + ' · 用量</h3><span class="card-sub">暂无会话用量账本映射</span></div>' +
        '<div class="notice">' + esc(name) + ' 没有本机会话扫描器：会话用量账本里没有它的数据（不是 0，是未接入）。它的请求可在「网关 › 请求日志」按 Agent 查看。</div>' +
        '<div class="row" style="margin-top:10px;gap:8px"><button type="button" class="btn sm" data-role="quota-goto-gateway-logs" data-act="v16-goto-gateway-logs">去网关请求日志</button><button type="button" class="btn sm ghost" data-role="quota-usage-view-all" data-act="v16-view-all-usage">查看全部 Agent 的会话用量</button></div></section></div>';
    }
    /* all / session：既有用量总览 + 账期与成本预估卡（+ 全部时底部折叠的网关流水账本） */
    return '<div data-role="quota-usage-tab" data-kind="' + kind + '">' + v10UsageOverview(agent) + v16PeriodCard() + (kind === "all" ? v16GatewayFold() : "") + "</div>";
  }

  /* ======================================================================
     8. Tab ③ 成本（账号级台账，不随 Agent 筛选变化）
     ====================================================================== */
  function v16CostTab() {
    const p = V16_PERIOD;
    const kpis = v16TabKpis([
      { key: "cost-monthly", ledger: "订阅台账", ledgerId: "", label: "月订阅支出", value: "¥274.00", unit: "", sub: V16_SUBS.length + " 个订阅 · 基准币 CNY", asOf: "" },
      { key: "cost-month-session", ledger: "会话用量", ledgerId: "session", label: "本月会话成本", value: v16Usd(p.monthToDate), unit: "USD", sub: "本月累计 · 不含网关与积分", asOf: "截至 12-25" },
      { key: "cost-next-renew", ledger: "订阅台账", ledgerId: "", label: "最近续费", value: "3 天后", unit: "", sub: "WorkBuddy 国内版 · 续费日 还有 3 天", asOf: "" }
    ], "cost");
    const subs = V16_SUBS.map(function (s) {
      return '<div class="q16-sub-row" data-role="quota-sub-row" data-id="' + s.id + '"><span class="q16-sub-tile" style="background:' + s.c + '">' + s.g + '</span><div class="q16-sub-main"><div class="q16-sub-title">' + esc(s.name) + ' <span class="chip outline">' + esc(s.agent) + '</span></div><div class="q16-sub-desc">' + esc(s.price) + " · 利用率 " + s.util + '%</div><div class="q16-util"><i style="width:' + s.util + '%"></i></div></div>' +
        '<div class="q16-sub-right"><div style="font-weight:600">' + esc(s.renew) + ' 续费</div><div style="margin-top:3px"><span class="chip ' + (s.tone === "warn" ? "warn" : "ok") + '">' + esc(s.days) + "</span></div></div></div>";
    }).join("");
    return '<div data-role="quota-cost-tab">' +
      '<div class="notice" data-role="quota-cost-scope-note">ℹ️ 成本 tab 不随顶部 Agent 筛选变化：订阅台账、模型定价与汇率都是全局设置。</div>' +
      kpis +
      '<section class="card" style="margin-top:12px" data-role="quota-subs-list"><div class="card-head"><h3>订阅台账</h3><span class="card-sub">' + V16_SUBS.length + ' 个订阅 · 续费提醒 · 只本地估算，不接支付 / 自动续费 / 账单抓取</span><span class="grow"></span><button type="button" class="btn sm ghost" data-act="v16-sub-add">＋ 添加订阅</button></div>' + subs +
      '<div class="bar-note tiny" style="margin-top:8px">ROI 的「本月用量成本」引用<b>会话用量账本</b>当月 totalCost（USD），只覆盖本机会话，不含网关流水与积分账本。</div></section>' +
      '<section class="card" style="margin-top:12px" data-role="quota-pricing-entry"><div class="card-head"><h3>模型定价</h3><span class="card-sub">唯一入口 · 会话用量账本据此折算 USD</span><span class="grow"></span><button type="button" class="btn sm" data-role="quota-open-pricing" data-act="v9-open-pricing">编辑模型定价</button></div>' +
      '<div class="tiny">原界面这里有三张脸：旧 tab 的定价抽屉、cc「用量设置」里的定价、订阅台底部的覆盖价 —— 现在合并成一个抽屉。</div></section>' +
      '<section class="card" style="margin-top:12px" data-role="quota-fx-card"><div class="card-head"><h3>汇率与基准币</h3><span class="card-sub">只用于把订阅月费折算到同一币种显示</span></div><div class="q16-kv"><span>基准币</span><b>CNY</b></div><div class="q16-kv"><span>汇率</span><b>1 USD = 7.20 CNY</b></div></section>' +
      "</div>";
  }

  /* ======================================================================
     9. 视图入口（VIEWS.quota）
     ====================================================================== */
  function v16ViewQuota() {
    v10SanitizeFilters();
    const agent = state.v9.agent;
    const tab = v16NormalizeTab(state.quotaTab);
    state.quotaTab = tab;
    const head = pageHead({
      eyebrow: "工作台",
      anno: "X1 · X4 · X6",
      title: "额度",
      sub: "还剩多少、用在哪、值不值：3 个页签各看一本账，数字带单位与截至时间；各账本不相加。",
      actions: '<span class="chip outline">仅本地统计 · 不调用任何大模型</span>'
    });
    const bar = v10AgentBar();
    const tabs = tabsHtml([["quota", "额度"], ["usage", "用量"], ["cost", "成本"]], tab, "quota-tab");
    const cov = v16CoverageBar(agent);
    let body = "";
    if (tab === "quota") body = v16QuotaTab(agent);
    else if (tab === "usage") body = v16UsageTab(agent);
    else body = v16CostTab();
    return head + bar + '<div class="q16-tabs" data-role="quota-tabs">' + tabs + "</div>" + cov +
      '<div class="quota-body" data-role="quota-tab-body" data-tab="' + tab + '">' + body + "</div>";
  }

  /* ======================================================================
     10. 动作（包装 handleAction，返回 true = 已处理）
     ====================================================================== */
  function v16HandleAction(act, arg) {
    if (act === "quota-tab") {
      state.quotaTab = v16NormalizeTab(arg);
      render();
      return true;
    }
    if (act === "v16-ledger-chip") {
      V.ledgerDetail = V.ledgerDetail === arg ? null : arg;
      render();
      return true;
    }
    if (act === "v16-reconcile-toggle") { V.reconcileOpen = !V.reconcileOpen; render(); return true; }
    if (act === "v16-rx-toggle") { V.rxExpanded = !V.rxExpanded; render(); return true; }
    if (act === "v16-period-toggle") { V.periodOpen = !V.periodOpen; render(); return true; }
    if (act === "v16-gateway-toggle") { V.gatewayFoldOpen = !V.gatewayFoldOpen; render(); return true; }
    if (act === "v16-go-usage") {
      /* 接入型空态 → 用量 tab（保留当前 Agent 筛选；用量总览按 Agent 出数） */
      state.quotaTab = "usage";
      render();
      return true;
    }
    if (act === "v16-view-all-usage") {
      state.v9.agent = "all";
      state.quotaTab = "usage";
      render();
      return true;
    }
    if (act === "v16-goto-gateway-logs") {
      state.dest = "gateway";
      state.gwSub = "logs";
      render();
      return true;
    }
    if (act === "v16-sub-add") {
      toast("订阅台账：原型演示稿不新增订阅（真实实现在「成本 › 订阅台账」里编辑）", "warn");
      return true;
    }
    return false;
  }

  /* ======================================================================
     11. 安装（VIEWS.quota / handleAction / 调试句柄）
     ====================================================================== */
  VIEWS.quota = v16ViewQuota;

  const __v16PrevHandleAction = handleAction;
  handleAction = function (act, arg) {
    if (v16HandleAction(act, arg)) return;
    return __v16PrevHandleAction.apply(this, arguments);
  };

  window.__v16 = {
    version: "v16",
    normalizeTab: v16NormalizeTab,
    kind: v16Kind,
    ledgersFor: v16LedgersFor,
    ledgerMeta: V16_LEDGERS,
    state: function () { return JSON.parse(JSON.stringify(V)); },
    reset: function () {
      V.ledgerDetail = null; V.reconcileOpen = false; V.periodOpen = false; V.gatewayFoldOpen = false; V.rxExpanded = false;
      state.v9.agent = "all"; state.quotaTab = "quota"; state.dest = "quota";
      render();
      return true;
    },
    goTab: function (tab) { state.quotaTab = v16NormalizeTab(tab); render(); return state.quotaTab; },
    pickAgent: function (id) { state.v9.agent = id; state.quotaTab = "quota"; render(); return state.v9.agent; }
  };

  /* ---------- 首屏重渲染 ---------- */
  render();
})();