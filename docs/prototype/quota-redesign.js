/* 额度页重新设计 · 交互原型脚本（2026-12-25）
 * 对应 docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md：
 *   3 个 tab（额度 / 用量 / 成本）+ 账本覆盖条 + 各 tab 头部 KPI（同账本 / 带单位 / 带截至时间）
 *   演示数据全部是本地常量（不联网），只用来验证信息架构与口径表达。
 */

/* ====================== 小工具 ====================== */
const $ = (sel, root) => (root || document).querySelector(sel);
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const icon = (name, cls, style) => `<svg class="${cls || "ico"}"${style ? ` style="${style}"` : ""}><use href="#i-${name}"/></svg>`;
const fmtInt = (n) => Math.round(n).toLocaleString("en-US");
const fmtUsd = (n) => "$" + (Math.round(n * 100) / 100).toFixed(2);
const fmtTokens = (n) => (n >= 1e6 ? (n / 1e6).toFixed(2) + "M" : n >= 1e3 ? (n / 1e3).toFixed(1) + "k" : String(Math.round(n)));

/* ====================== 静态数据（演示） ====================== */
const AGENT_ORDER = ["all", "wb", "trae", "qoder", "doubao", "claude", "codex", "kimi"];

const AGENTS = {
  all: { name: "全部 Agent", tile: null, kind: "all" },
  wb: { name: "WorkBuddy", tile: "t-wb", letter: "W", kind: "credit" },
  trae: { name: "Trae", tile: "t-trae", letter: "T", kind: "account" },
  qoder: { name: "Qoder", tile: "t-qoder", letter: "Q", kind: "account" },
  doubao: { name: "豆包", tile: "t-doubao", letter: "豆", kind: "ext" },
  claude: { name: "Claude Code", tile: "t-claude", letter: "C", kind: "client", appType: "claude-code" },
  codex: { name: "Codex", tile: "t-codex", letter: "X", kind: "client", appType: "codex" },
  kimi: { name: "Kimi", tile: "t-kimi", letter: "K", kind: "client", appType: null },
};

const LEDGER_ORDER = ["credit", "token", "session", "gateway", "ext"];
const LEDGERS = {
  credit: { name: "WB 积分账本", unit: "积分", src: "get_credit_statistics（region = all）", cover: "WorkBuddy 账号池（CN + Global）", rule: "本地观察（快照差）与官方用量分列，不相加；不与其他账本相加。", updated: "2 分钟前" },
  token: { name: "统一 Token 账本", unit: "tokens", src: "get_token_statistics(7)", cover: "WorkBuddy + Trae + CodeBuddy", rule: "Token 口径，仅在账号 / 网关页使用；本页不据此出指标（避免与缓存命中率口径混用）。", updated: "5 分钟前", reference: true },
  session: { name: "会话用量账本", unit: "USD", src: "usage_stats（本机会话扫描）", cover: "claude-code / codex / gemini / opencode", rule: "按模型定价折算 USD；不含网关流水，也不含独立账本。", updated: "41 分钟前" },
  gateway: { name: "网关流水", unit: "tokens · credit", src: "gateway_usage/<date>.jsonl", cover: "WorkBuddy / Trae / Qoder 网关请求", rule: "网关侧请求流水；与会话账本可能有重叠，不直接相加。", updated: "实时" },
  ext: { name: "独立账本", unit: "额度 / 积分", src: "账号 raw.remaining 最新采样", cover: "豆包 / Loomy / 小浣熊", rule: "只读余额；不进积分账本，也不与 USD 成本换算。", updated: "2 分钟前" },
};

const AGENT_LEDGERS = {
  all: ["credit", "token", "session", "gateway", "ext"],
  wb: ["credit", "token", "gateway"],
  trae: ["token", "gateway"],
  qoder: ["gateway"],
  doubao: ["ext"],
  claude: ["session"],
  codex: ["session"],
  kimi: [],
};

/* 额度 tab：WB 积分账本（近 14 天，缺日 = null） */
const QUOTA_DAILY = [
  ["12-12", 140], ["12-13", null], ["12-14", 80], ["12-15", 60], ["12-16", 120], ["12-17", 90], ["12-18", null],
  ["12-19", 150], ["12-20", 110], ["12-21", 70], ["12-22", 130], ["12-23", 95], ["12-24", 105], ["12-25", 100],
];

/* 今日处方：账期到期顺序（expiringAt 升序） */
const RX_ALL = [
  { id: "qa", account: "qa-bot@wb.cn", short: "qa-bot", credits: 120, date: "12-26", days: "1 天后到期", avail: 360, owner: "WorkBuddy", reason: "最先到期，先把批量任务给它", level: "high" },
  { id: "jackey", account: "jackey@wb.cn", short: "jackey", credits: 320, date: "12-27", days: "2 天后到期", avail: 940, owner: "WorkBuddy", reason: "到期日次近，优先于长期账号", level: "high" },
  { id: "trae-main", account: "trae-main@trae.cn", short: "trae-main", credits: 80, date: "12-28", days: "3 天后到期", avail: 900, owner: "Trae", reason: "Trae 账号临期，先把 Trae 请求切过来", level: "mid" },
  { id: "ops", account: "ops@wb.cn", short: "ops", credits: 440, date: "12-30", days: "5 天后到期", avail: 1180, owner: "WorkBuddy", reason: "金额最大，安排非紧急批量任务", level: "mid" },
];

/* 账号余额（非 WB 平台，不走积分账本） */
const ACCOUNT_QUOTA = {
  trae: {
    name: "Trae", unit: "积分", total: 1180, week: 210, expiring: 80, reset: "01-01",
    accounts: [{ name: "trae-main", credits: 900, exp: 80, expDate: "12-28" }, { name: "trae-dev", credits: 280, exp: 0 }],
  },
  qoder: {
    name: "Qoder", unit: "积分", total: 260, week: 90, expiring: 0, reset: "01-15",
    accounts: [{ name: "qoder-main", credits: 260, exp: 0 }],
  },
};

/* 独立账本（豆包） */
const EXT_QUOTA = {
  doubao: { name: "豆包", balance: "86.40", unit: "额度", today: 3.2, week: 18.6, accounts: 2, ports: "v1 57912 · v2 57913", updated: "2 分钟前" },
};

/* 会话用量账本（USD，按定价折算） */
const USAGE = {
  "claude-code": {
    provider: "Anthropic",
    today: { cost: 1.06, req: 18, tokens: 128000, cache: 87.5, perTask: 0.42 },
    "7d": { cost: 6.2, req: 142, tokens: 980000, cache: 86.2, perTask: 0.41 },
    "30d": { cost: 16.4, req: 520, tokens: 3820000, cache: 84.9, perTask: 0.44 },
  },
  codex: {
    provider: "OpenAI",
    today: { cost: 0.38, req: 6, tokens: 42000, cache: 71.2, perTask: 0.31 },
    "7d": { cost: 2.1, req: 47, tokens: 310000, cache: 70.4, perTask: 0.33 },
    "30d": { cost: 5.6, req: 160, tokens: 1050000, cache: 69.8, perTask: 0.35 },
  },
  gemini: {
    provider: "Google",
    today: { cost: 0, req: 0, tokens: 0, cache: 0, perTask: 0 },
    "7d": { cost: 0.3, req: 9, tokens: 220000, cache: 62.0, perTask: 0.15 },
    "30d": { cost: 1.1, req: 38, tokens: 620000, cache: 61.2, perTask: 0.16 },
  },
  opencode: {
    provider: "DeepSeek / OpenRouter",
    today: { cost: 0.05, req: 2, tokens: 9600, cache: 55.0, perTask: 0.12 },
    "7d": { cost: 0.28, req: 11, tokens: 38000, cache: 54.1, perTask: 0.14 },
    "30d": { cost: 0.9, req: 42, tokens: 180000, cache: 53.6, perTask: 0.15 },
  },
};
const APP_META = {
  "claude-code": { name: "Claude Code", tile: "t-claude", letter: "C" },
  codex: { name: "Codex", tile: "t-codex", letter: "X" },
  gemini: { name: "Gemini CLI", tile: "t-plain", letter: "G" },
  opencode: { name: "OpenCode", tile: "t-plain", letter: "O" },
};
const MODEL_SHARE = {
  "claude-code": [["claude-sonnet-4-5", "Anthropic", 0.68], ["claude-opus-4-1", "Anthropic", 0.32]],
  codex: [["gpt-5-codex", "OpenAI", 0.76], ["gpt-5-mini", "OpenAI", 0.24]],
  gemini: [["gemini-2.5-pro", "Google", 0.82], ["gemini-2.5-flash", "Google", 0.18]],
  opencode: [["deepseek-v3.2", "DeepSeek", 0.6], ["qwen3-coder", "OpenRouter", 0.4]],
};

/* 会话请求日志（最近 12 条，够跨 今日 / 7 天 / 30 天） */
const LOG_ROWS = [
  { minAgo: 3, app: "claude-code", model: "claude-sonnet-4-5", provider: "Anthropic", tokens: 8600, cost: 0.062, cache: 88, status: 200 },
  { minAgo: 9, app: "codex", model: "gpt-5-codex", provider: "OpenAI", tokens: 7200, cost: 0.071, cache: 70, status: 200 },
  { minAgo: 21, app: "claude-code", model: "claude-sonnet-4-5", provider: "Anthropic", tokens: 12800, cost: 0.094, cache: 86, status: 200 },
  { minAgo: 44, app: "opencode", model: "deepseek-v3.2", provider: "DeepSeek", tokens: 3100, cost: 0.022, cache: 55, status: 200 },
  { minAgo: 75, app: "claude-code", model: "claude-opus-4-1", provider: "Anthropic", tokens: 15600, cost: 0.21, cache: 90, status: 200 },
  { minAgo: 130, app: "codex", model: "gpt-5-codex", provider: "OpenAI", tokens: 9200, cost: 0.088, cache: 68, status: 429 },
  { minAgo: 1500, app: "gemini", model: "gemini-2.5-pro", provider: "Google", tokens: 18000, cost: 0.045, cache: 60, status: 200 },
  { minAgo: 2600, app: "claude-code", model: "claude-sonnet-4-5", provider: "Anthropic", tokens: 22000, cost: 0.16, cache: 84, status: 200 },
  { minAgo: 5000, app: "codex", model: "gpt-5-mini", provider: "OpenAI", tokens: 8400, cost: 0.03, cache: 65, status: 200 },
  { minAgo: 15000, app: "claude-code", model: "claude-sonnet-4-5", provider: "Anthropic", tokens: 31000, cost: 0.22, cache: 85, status: 200 },
  { minAgo: 26000, app: "opencode", model: "qwen3-coder", provider: "OpenRouter", tokens: 12000, cost: 0.04, cache: 50, status: 200 },
  { minAgo: 38000, app: "gemini", model: "gemini-2.5-flash", provider: "Google", tokens: 9000, cost: 0.015, cache: 58, status: 500 },
];

/* 网关流水（质量账本第二本账；与会话账本不合并、不相加） */
const GATEWAY_QUALITY = {
  all: { today: { req: 210, ok: 200, credit: 1070 }, "7d": { req: 1420, ok: 1352, credit: 7300 }, "30d": { req: 5980, ok: 5690, credit: 31200 } },
  wb: { today: { req: 196, ok: 187, credit: 1010 }, "7d": { req: 1320, ok: 1258, credit: 6900 }, "30d": { req: 5560, ok: 5290, credit: 29400 } },
  trae: { today: { req: 14, ok: 13, credit: 60 }, "7d": { req: 100, ok: 94, credit: 400 }, "30d": { req: 420, ok: 400, credit: 1800 } },
  qoder: { today: { req: 0, ok: 0, credit: 0 }, "7d": { req: 0, ok: 0, credit: 0 }, "30d": { req: 0, ok: 0, credit: 0 } },
};

const SUBS = [
  { id: "wb-pro", name: "WorkBuddy Pro", tile: "t-wb", letter: "W", agent: "WorkBuddy", plan: "月付 · 自动续费", price: "¥99 / 月", renew: "12-31", days: "6 天后", util: 72, cond: "ok" },
  { id: "qoder-pro", name: "Qoder Pro", tile: "t-qoder", letter: "Q", agent: "Qoder", plan: "月付", price: "¥140 / 月", renew: "12-28", days: "3 天后", util: 58, cond: "expiring" },
  { id: "trae-pro", name: "Trae Pro", tile: "t-trae", letter: "T", agent: "Trae", plan: "月付", price: "¥35 / 月", renew: "01-09", days: "15 天后", util: 41, cond: "ok" },
];

const TREND_W = {
  today: [1, 0, 2, 1, 3, 2, 4, 3, 2, 1, 2, 1],
  "7d": [4, 2, 5, 3, 1, 6, 3],
  "30d": [2, 1, 3, 4, 2, 1, 5, 3, 2, 4, 1, 2, 3, 5, 2, 1, 4, 3, 2, 5, 1, 3, 4, 2, 1, 3, 2, 4, 1, 2],
};
const RANGE_LABEL = { today: "今日", "7d": "近 7 天", "30d": "近 30 天" };
const RANGE_MIN = { today: 1440, "7d": 10080, "30d": 43200 };
const WEEKDAY = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];

/* ====================== 状态 ====================== */
const state = {
  agent: "all",
  tab: "quota",
  range: "today",
  subtab: "logs",
  provider: "all",
  model: "all",
  rxExpanded: false,
  reconcileOpen: false,
  priority: null,
  periodPreset: "自然月",
  periodStartDay: "1",
  theme: "dark",
  collapsed: false,
  syncing: false,
  syncedLabel: null,
  baseCurrency: "CNY",
  fxRate: 7.1,
  pricing: [
    { model: "claude-sonnet-4-5", inP: 3.0, outP: 15.0, source: "手动覆盖" },
    { model: "claude-opus-4-1", inP: 15.0, outP: 75.0, source: "models.dev" },
    { model: "gpt-5-codex", inP: 1.25, outP: 10.0, source: "models.dev" },
    { model: "gemini-2.5-pro", inP: 1.25, outP: 10.0, source: "models.dev" },
  ],
};

/* ====================== 取数（确定性派生） ====================== */
function agentLedgers() { return AGENT_LEDGERS[state.agent] || []; }
function hasSessionLedger() { return agentLedgers().includes("session"); }

function aggFor(agentKey, range) {
  const a = AGENTS[agentKey];
  const keys = agentKey === "all" ? Object.keys(USAGE) : a.appType ? [a.appType] : [];
  let cost = 0, req = 0, tokens = 0, cacheW = 0, perTaskW = 0;
  keys.forEach((k) => {
    const d = USAGE[k][range];
    cost += d.cost; req += d.req; tokens += d.tokens; cacheW += d.cache * d.tokens; perTaskW += d.perTask * d.req;
  });
  return { cost, req, tokens, cache: tokens > 0 ? cacheW / tokens : null, perTask: req > 0 ? perTaskW / req : null, apps: keys };
}

function modelRows(agentKey, range) {
  const a = aggFor(agentKey, range);
  const rows = [];
  a.apps.forEach((k) => {
    MODEL_SHARE[k].forEach(([model, provider, share]) => {
      rows.push({ model, provider, cost: a.cost * share, req: Math.round(a.req * share), tokens: Math.round(a.tokens * share) });
    });
  });
  return rows.sort((x, y) => y.cost - x.cost);
}

function filteredModelRows() {
  return modelRows(state.agent, state.range)
    .filter((r) => state.provider === "all" || r.provider === state.provider)
    .filter((r) => state.model === "all" || r.model === state.model);
}

function dateLabels(n) {
  const out = [];
  const end = Date.UTC(2026, 11, 25);
  for (let i = n - 1; i >= 0; i--) {
    const d = new Date(end - i * 86400000);
    out.push(String(d.getUTCMonth() + 1).padStart(2, "0") + "-" + String(d.getUTCDate()).padStart(2, "0"));
  }
  return out;
}

function trendSeries(agentKey, range) {
  const a = aggFor(agentKey, range);
  const w = TREND_W[range];
  const sum = w.reduce((s, x) => s + x, 0) || 1;
  const labels = range === "today"
    ? Array.from({ length: 12 }, (_, i) => String(i * 2).padStart(2, "0") + ":00")
    : dateLabels(range === "7d" ? 7 : 30);
  return w.map((x, i) => ({ label: labels[i], value: a.cost * x / sum }));
}

function rangeLabel(r) { return RANGE_LABEL[r] || r; }

function periodText() {
  const d = Number(state.periodStartDay);
  if (d === 1) return { text: "12-01 → 12-31", total: 31, elapsed: 25, left: 6 };
  const endMonth = 1;
  const endDay = d - 1;
  return {
    text: `12-${String(d).padStart(2, "0")} → 0${endMonth}-${String(endDay).padStart(2, "0")}`,
    total: 31, elapsed: Math.max(1, 26 - d), left: Math.max(0, 26 - d - 1),
  };
}

function coverageNote() {
  const map = {
    all: "命中 4 本账（WB 积分 / 会话用量 / 网关流水 / 独立账本）；统一 Token 账本仅参考、本页不据此出指标。各账本来源不同、口径不同，本页不做跨账本相加。",
    wb: "WorkBuddy：WB 积分账本 + 网关流水。网关流量不进入会话用量账本（usage_stats 只扫本机 CLI 会话）。",
    trae: "Trae：没有 WB 积分账本 —— 额度取自账号余额；网关流量记在网关流水。",
    qoder: "Qoder：只有网关流水；没有积分账本，也没有会话用量。",
    doubao: "豆包：独立账本（只读余额），不进入积分 / 会话 / 网关账本。",
    claude: "Claude Code：只有会话用量账本（USD，按模型定价折算）；没有额度账本。",
    codex: "Codex：只有会话用量账本（USD，按模型定价折算）；没有额度账本。",
    kimi: "Kimi：未接入用量 / 额度采集（无 appType 映射），没有可展示的账本。",
  };
  return map[state.agent] || "";
}

function quotaKpis() {
  const k = state.agent;
  if (k === "trae" || k === "qoder") {
    const q = ACCOUNT_QUOTA[k];
    return [
      { label: "可用余额", value: fmtInt(q.total), unit: q.unit, lchip: "账号余额", hint: `${q.accounts.length} 个账号` },
      { label: "近 7 天已用", value: fmtInt(q.week), unit: q.unit, lchip: "账号余额", hint: "账号侧统计" },
      { label: "临期积分", value: fmtInt(q.expiring), unit: q.unit, lchip: "账号余额", hint: q.expiring ? "1 个账号 · 7 天内" : "无临期账号", warn: q.expiring > 0 },
      { label: "下次重置", value: q.reset, unit: "", lchip: "账号余额", hint: "账号周期重置日" },
    ];
  }
  if (k === "doubao") {
    const e = EXT_QUOTA.doubao;
    return [
      { label: "可用余额", value: e.balance, unit: e.unit, lchip: "独立账本", hint: `${e.accounts} 个只读账号` },
      { label: "今日消耗", value: e.today.toFixed(2), unit: e.unit, lchip: "独立账本", hint: "按最新采样差" },
      { label: "近 7 天消耗", value: e.week.toFixed(2), unit: e.unit, lchip: "独立账本", hint: "按最新采样差" },
      { label: "最近采样", value: e.updated, unit: "", lchip: "独立账本", hint: "只读" },
    ];
  }
  /* credit / all → WB 积分账本 */
  return [
    { label: "可用积分", value: "2,480", unit: "积分", lchip: "WB 积分账本", hint: "WorkBuddy 账号池 · 3 个账号" },
    { label: "本期已用", value: "1,250", unit: "积分", lchip: "WB 积分账本", hint: "12-01 → 12-25 · 本地观察" },
    { label: "临期积分", value: "880", unit: "积分", lchip: "WB 积分账本", hint: "3 个账号 · 7 天内到期", warn: true },
    { label: "下次重置", value: "12-31", unit: "", lchip: "WB 积分账本", hint: "重置后 01-01 起新周期" },
  ];
}

/* ====================== 渲染 · 页头 ====================== */
function pageHeadHtml() {
  return `<div class="page-head">
    <div>
      <div class="eyebrow">工作台 · 额度页重设计验稿 · 2026-12-25</div>
      <h1>额度</h1>
      <p>还剩多少、用在哪、值不值。每个数字只属于一本账，带单位与数据截至时间；Agent 筛选对三个页签生效或写明不适用。</p>
    </div>
    <div class="page-actions">
      <span class="chip neutral">${icon("lock", "ico", "width:11px;height:11px")}本地统计 · 不调用模型</span>
      <button class="btn sm" data-act="open-notes">${icon("book")}设计说明</button>
      <button class="btn sm primary" data-act="sync" data-role="sync-btn">${icon("refresh", state.syncing ? "ico sync-spin" : "ico")}${state.syncing ? "同步中…" : "同步"}</button>
    </div>
  </div>`;
}

function agentBarHtml() {
  const chips = AGENT_ORDER.map((k) => {
    const a = AGENTS[k];
    return `<button class="agent-chip ${state.agent === k ? "active" : ""}" data-act="agent" data-agent="${k}">${a.tile ? `<span class="tile ${a.tile}" style="width:18px;height:18px;border-radius:5px;font-size:9px">${a.letter}</span>` : ""}<span>${esc(a.name)}</span></button>`;
  }).join("");
  return `<div class="toolbar" style="flex-direction:row;align-items:center;margin-bottom:12px" data-role="agent-bar">
    <div class="agent-strip" style="flex:1">${chips}</div>
    <span class="card-sub">额度 / 用量按它过滤 · 成本是账号级台账，不随它变</span>
  </div>`;
}

function coverageBarHtml() {
  const a = AGENTS[state.agent];
  const hit = agentLedgers();
  const chips = LEDGER_ORDER.map((k) => {
    const l = LEDGERS[k];
    const on = hit.includes(k);
    return `<button class="ledger-chip ${on ? "on" : "off"}" data-act="ledger-info" data-ledger="${k}" data-on="${on ? "1" : "0"}" title="点击看口径说明">${on ? `<span class="l-mark">${icon("check", "ico", "width:9px;height:9px")}</span>` : `<i class="dot"></i>`}${esc(l.name)}${l.reference ? `<span class="ref">仅参考</span>` : ""}</button>`;
  }).join("");
  return `<section class="card cov" data-role="coverage-bar" data-agent="${state.agent}">
    <div class="cov-main">
      <span class="cov-title">账本覆盖</span>
      <span class="chip neutral">当前：${esc(a.name)}</span>
      <span class="cov-chips">${chips}</span>
      <span class="grow"></span>
      <span class="card-sub" data-role="synced-at">数据截至 ${esc(state.syncedLabel || "12-25 14:32")}</span>
    </div>
    <div class="cov-note" data-role="coverage-note">${esc(coverageNote())}</div>
  </section>`;
}

function tabsHtml() {
  const tabs = [
    ["quota", "额度", "还剩多少 · 何时到期 · 先用谁"],
    ["usage", "用量", "用了多少 · 花在哪 · 质量如何"],
    ["cost", "成本", "订阅多少钱 · 值不值 · 单价对不对"],
  ];
  return `<div class="tabs" role="tablist" data-role="tabs">${tabs.map(([k, label, title]) =>
    `<button class="tab ${state.tab === k ? "active" : ""}" role="tab" aria-selected="${state.tab === k}" data-act="tab" data-tab="${k}" title="${esc(title)}">${label}</button>`).join("")}</div>`;
}

function kpiStripHtml(items, extraClass, role) {
  return `<div class="kpi-strip ${extraClass || ""}" data-role="${role || "kpi"}">${items.map((it) => `<div class="kpi">
    <div class="kpi-label">${esc(it.label)}${it.lchip ? `<span class="lchip">${esc(it.lchip)}</span>` : ""}</div>
    <div class="kpi-value">${esc(it.value)}${it.unit ? `<span class="kpi-unit">${esc(it.unit)}</span>` : ""}</div>
    <div class="kpi-hint">${it.warn ? `<span class="chip warning"><span class="dot"></span>${esc(it.hint)}</span>` : `<span>${esc(it.hint)}</span>`}</div>
  </div>`).join("")}</div>`;
}

/* ====================== 渲染 · Tab ① 额度 ====================== */
function barsHtml(points, opts) {
  const maxV = Math.max(...points.map((p) => p.value || 0), 0.0001);
  return points.map((p, i) => {
    const missing = p.value == null;
    const h = missing ? 0 : Math.max(3, Math.round((p.value / maxV) * 100));
    const isToday = i === points.length - 1;
    const title = (opts && opts.title) ? opts.title(p, missing) : `${p.label} · ${missing ? "未记录" : p.value}`;
    return `<div class="bar-col${missing ? " muted" : ""}${isToday ? " today-col" : ""}" title="${esc(title)}"><div class="bar${missing ? " missing" : ""}${isToday ? " today" : ""}" style="height:${h}%"></div><span class="bar-lbl">${esc(p.label)}</span></div>`;
  }).join("");
}

function quotaChartCardHtml() {
  const points = QUOTA_DAILY.map(([d, v]) => ({ label: d, value: v }));
  return `<section class="card" data-role="credit-chart">
    <div class="card-head">
      <h3>近 14 天积分消耗 · WB 积分账本</h3>
      <span class="card-sub">get_credit_statistics · 缺日 = 未记录</span>
      <span class="grow"></span>
      <span class="chip outline">全部区域</span>
    </div>
    <div class="chart">${barsHtml(points, { title: (p, m) => `${p.label} · ${m ? "未记录" : p.value + " 积分"}` })}</div>
    <div class="chart-legend"><span><i class="today"></i>今日</span><span><i></i>已记录</span><span><i class="missing"></i>未记录（不补零）</span></div>
    <div class="metric-grid" style="margin-top:8px">
      <div class="metric-cell"><span class="tiny">近 7 天消耗</span><div style="font-weight:680;font-size:14px">430 <span class="kpi-unit">积分</span></div><span class="tiny">本地观察口径</span></div>
      <div class="metric-cell"><span class="tiny">本月已用</span><div style="font-weight:680;font-size:14px">1,250 <span class="kpi-unit">积分</span></div><span class="tiny">12-01 → 12-25 · 本地观察</span></div>
      <div class="metric-cell"><span class="tiny">官方用量（本月）</span><div style="font-weight:680;font-size:14px">1,190 <span class="kpi-unit">积分</span></div><span class="tiny">官方结算口径 · 与本地观察分列</span></div>
    </div>
  </section>`;
}

function otherPlatformsCardHtml() {
  return `<section class="card" data-role="other-platforms">
    <div class="card-head"><h3>账号余额 · 其他平台</h3><span class="card-sub">不走 WB 积分账本 · 来自账号数据</span></div>
    <div class="dash-list">
      <div class="dash-row"><span class="tile t-trae" style="width:20px;height:20px;border-radius:6px;font-size:9.5px">T</span><b>Trae</b><span class="grow"></span><span>1,180 <span class="kpi-unit">积分</span></span><span class="chip warning"><span class="dot"></span>80 临期</span></div>
      <div class="dash-row"><span class="tile t-qoder" style="width:20px;height:20px;border-radius:6px;font-size:9.5px">Q</span><b>Qoder</b><span class="grow"></span><span>260 <span class="kpi-unit">积分</span></span><span class="chip neutral"><span class="dot"></span>无临期</span></div>
    </div>
  </section>`;
}

function extSummaryCardHtml() {
  return `<section class="card" data-role="ext-summary">
    <div class="card-head"><h3>独立账本 · 只读余额</h3><span class="card-sub">豆包 / Loomy / 小浣熊 · 不进积分账本</span></div>
    <div class="dash-list">
      <div class="dash-row"><span class="tile t-doubao" style="width:20px;height:20px;border-radius:6px;font-size:9.5px">豆</span><b>豆包</b><span class="grow"></span><span>¥86.40 <span class="kpi-unit">额度</span></span><span class="tiny">2 个只读账号</span></div>
      <div class="dash-row"><span class="tile t-loomy" style="width:20px;height:20px;border-radius:6px;font-size:9.5px">L</span><b>Loomy</b><span class="grow"></span><span>2,100 <span class="kpi-unit">积分</span></span><span class="tiny">只读</span></div>
      <div class="dash-row"><span class="tile t-raccoon" style="width:20px;height:20px;border-radius:6px;font-size:9.5px">浣</span><b>小浣熊</b><span class="grow"></span><span>15 <span class="kpi-unit">次</span></span><span class="tiny">只读</span></div>
    </div>
  </section>`;
}

function rxHtml() {
  const list = RX_ALL.filter((p) => state.agent === "all" || (state.agent === "wb" && p.owner === "WorkBuddy") || (state.agent === "trae" && p.owner === "Trae") || (state.agent === "qoder" && p.owner === "Qoder"));
  if (list.length === 0) return `<div class="empty-mini">当前筛选下没有 7 天内到期的账号</div>`;
  const shown = state.rxExpanded ? list : list.slice(0, 2);
  const items = shown.map((p) => `<div class="rx-item" data-rx="${p.id}">
    <span class="rx-badge${p.level === "mid" ? " mid" : ""}">${icon("clock", "ico", "width:14px;height:14px")}</span>
    <div style="flex:1;min-width:0">
      <div class="inbox-title" style="font-size:12.4px">${esc(p.account)} · 临期积分 ${p.credits} <span class="chip ${p.level === "high" ? "warning" : "info"}"><span class="dot"></span>${esc(p.days)}</span>${state.priority === p.id ? `<span class="chip success" data-role="priority-chip"><span class="dot"></span>今日优先</span>` : ""}</div>
      <div class="inbox-desc">${esc(p.date)} 到期 · 当前可用 ${p.avail} · ${esc(p.owner)} · ${esc(p.reason)}</div>
      <div style="margin-top:7px"><button class="btn xs ${state.priority === p.id ? "ghost" : ""}" data-act="priority" data-id="${p.id}">${state.priority === p.id ? "已设为今日优先" : "设为今日优先"}</button></div>
    </div>
  </div>`).join("");
  const more = list.length > 2 ? `<div class="rx-more"><button class="btn xs ghost" data-act="expand-rx">${state.rxExpanded ? "收起" : `展开全部 ${list.length} 条`}</button></div>` : "";
  return `<div data-role="rx-list">${items}${more}</div>`;
}

function rxCardHtml() {
  return `<section class="card" data-role="rx-card">
    <div class="card-head"><h3>今日处方</h3><span class="card-sub">按最近到期排序 · 该用谁 · 为什么</span><span class="grow"></span><span class="card-sub">${esc(AGENTS[state.agent].name)}</span></div>
    ${rxHtml()}
  </section>`;
}

function calendarHtml() {
  const days = ["12-25", "12-26", "12-27", "12-28", "12-29", "12-30", "12-31"];
  const wd = ["周五", "周六", "周日", "周一", "周二", "周三", "周四"];
  const events = RX_ALL.filter((p) => state.agent === "all" || (state.agent === "wb" && p.owner === "WorkBuddy") || (state.agent === "trae" && p.owner === "Trae") || (state.agent === "qoder" && p.owner === "Qoder"));
  const cells = days.map((d, i) => {
    const evs = events.filter((e) => e.date === d);
    const evHtml = evs.length
      ? evs.map((e) => `<span class="cal-ev warn">${esc(e.short)} · ${e.credits} 积分到期</span>`).join("")
      : `<span class="cal-ev none">无到期事件</span>`;
    return `<div class="cal-day${i === 0 ? " today" : ""}"><div class="d"><b>${d}</b><span>${i === 0 ? "今天" : wd[i]}</span></div>${evHtml}</div>`;
  }).join("");
  return `<section class="card" style="margin-top:14px" data-role="cal-grid">
    <div class="card-head"><h3>到期日历 · 未来 7 天</h3><span class="card-sub">积分包到期 / 提醒 · 不进入独立账本</span></div>
    <div class="cal-grid">${cells}</div>
  </section>`;
}

function reconcileHtml() {
  return `<section class="card" style="margin-top:14px" data-role="reconcile">
    <div class="card-head">
      <h3>余额对账</h3><span class="card-sub">上游余额 vs 本地观察 vs 官方用量 · 只在本账本内对</span>
      <span class="grow"></span>
      <button class="btn sm ghost" data-act="toggle-reconcile">${state.reconcileOpen ? "收起" : "展开"}</button>
    </div>
    ${state.reconcileOpen ? `<div data-role="reconcile-body">
      <div class="kv"><span>上游余额（当前）</span><b>2,480 积分</b></div>
      <div class="kv"><span>本地观察（本月）</span><b>1,250 积分</b></div>
      <div class="kv"><span>官方用量（本月）</span><b>1,190 积分</b></div>
      <div class="kv"><span>偏差（本地 − 官方）</span><b>+60 积分 · 4.8%</b></div>
      <div class="bar-note" style="margin-top:8px">本地观察是快照差，官方是结算口径 —— 两者分列，不相加、不互相覆盖。偏差 &gt; 5% 时提示重新同步。</div>
    </div>` : ""}
  </section>`;
}

function creditQuotaHtml() {
  const isAll = state.agent === "all";
  return `${kpiStripHtml(quotaKpis(), "four", "quota-kpi")}
  <div class="grid-2">
    <div class="stack">
      ${quotaChartCardHtml()}
      ${isAll ? otherPlatformsCardHtml() : ""}
      ${isAll ? extSummaryCardHtml() : ""}
    </div>
    <div class="stack">${rxCardHtml()}</div>
  </div>
  ${calendarHtml()}
  ${reconcileHtml()}`;
}

function accountQuotaHtml() {
  const q = ACCOUNT_QUOTA[state.agent];
  const rows = q.accounts.map((a) => `<div class="dash-row">
    <span class="tile t-plain" style="width:20px;height:20px;border-radius:6px;font-size:9.5px">${a.name.slice(0, 1).toUpperCase()}</span>
    <b class="mono">${esc(a.name)}</b><span class="grow"></span>
    <span>${fmtInt(a.credits)} <span class="kpi-unit">${esc(q.unit)}</span></span>
    ${a.exp > 0 ? `<span class="chip warning"><span class="dot"></span>${a.exp} 临期 · ${a.expDate}</span>` : `<span class="chip neutral"><span class="dot"></span>正常</span>`}
  </div>`).join("");
  return `<div class="info-banner" data-role="account-note">${icon("info")}<div class="ib-body"><b>${esc(q.name)} 没有 WB 积分账本</b> —— 这里的额度来自账号余额（本地账号数据），不进入 14 天积分图，也不与 WB 积分相加。</div></div>
  ${kpiStripHtml(quotaKpis(), "four", "quota-kpi")}
  <div class="grid-2">
    <div class="stack">
      <section class="card" data-role="account-balances"><div class="card-head"><h3>账号余额 · ${esc(q.name)}</h3><span class="card-sub">账号数据 · ${q.accounts.length} 个账号</span></div><div class="dash-list">${rows}</div></section>
    </div>
    <div class="stack">${rxCardHtml()}</div>
  </div>
  ${calendarHtml()}`;
}

function extQuotaHtml() {
  const e = EXT_QUOTA[state.agent];
  return `${kpiStripHtml(quotaKpis(), "four", "quota-kpi")}
  <section class="card" data-role="ext-card">
    <div class="card-head"><h3>${esc(e.name)} · 独立账本</h3><span class="card-sub">不进入统一积分日历 · 只读汇总</span><span class="grow"></span><span class="chip outline">只读</span></div>
    <div class="kv"><span>可用余额</span><b>¥${esc(e.balance)} ${esc(e.unit)}</b></div>
    <div class="kv"><span>只读账号</span><b>${e.accounts} 个</b></div>
    <div class="kv"><span>2API 端口</span><b>${esc(e.ports)}</b></div>
    <div class="kv"><span>余额来源</span><b>账号 raw.remaining 最新采样</b></div>
    <div class="kv"><span>最近采样</span><b>${esc(e.updated)}</b></div>
    <div class="bar-note" style="margin-top:10px">独立账本只读汇总：不进积分账本，也不与 USD 成本换算。豆包 2API 的流量不进入会话用量账本。</div>
  </section>`;
}

function quotaEmptyHtml() {
  const a = AGENTS[state.agent];
  if (state.agent === "kimi") {
    return `<section class="card" data-role="quota-empty"><div class="empty-state">${icon("info", "ico", "width:24px;height:24px")}
      <h3>Kimi 暂无额度账本</h3>
      <p>Kimi 尚未接入用量 / 额度采集（无 appType 映射）。这里不拿别的账本的数字来凑。</p>
      <button class="btn sm" data-act="goto-gateway">去网关请求日志</button>
    </div></section>`;
  }
  return `<section class="card" data-role="quota-empty"><div class="empty-state">${icon("info", "ico", "width:24px;height:24px")}
    <h3>${esc(a.name)} 没有额度账本</h3>
    <p>它的用量记在<b>会话用量账本</b>（USD，按模型定价折算）。额度数字不适用于它 —— 不拿别的账本的数字来凑。</p>
    <button class="btn primary sm" data-act="goto-usage">查看 ${esc(a.name)} 的用量</button>
  </div></section>`;
}

function quotaTabHtml() {
  const kind = AGENTS[state.agent].kind;
  if (kind === "ext") return extQuotaHtml();
  if (kind === "client") return quotaEmptyHtml();
  if (kind === "account") return accountQuotaHtml();
  return creditQuotaHtml();
}

/* ====================== 渲染 · Tab ② 用量 ====================== */
function usageNoticeHtml() {
  const k = state.agent;
  const a = AGENTS[k];
  let body = "", action = "";
  if (k === "doubao") {
    body = "豆包是独立账本：余额与消耗在「额度」页的独立账本卡里，2API 流量不进入会话用量账本。";
    action = `<button class="btn sm" data-act="tab" data-tab="quota">回额度看独立账本</button>`;
  } else if (k === "kimi") {
    body = "Kimi 尚未接入用量采集（无 appType 映射），没有会话用量可展示。";
    action = `<button class="btn sm" data-act="goto-gateway">去网关请求日志</button>`;
  } else {
    body = `${a.name} 的流量记在网关流水账本，不进入会话用量账本（usage_stats 只扫本机 4 个 CLI 会话）。`;
    action = `<button class="btn sm" data-act="goto-gateway">查看网关请求日志</button>`;
  }
  return `<div class="info-banner" data-role="usage-notice">${icon("info")}<div class="ib-body"><b>${esc(a.name)} 没有会话用量账本</b><br>${esc(body)}</div>${action}</div>
  <section class="card"><div class="empty-state">${icon("info", "ico", "width:24px;height:24px")}<h3>本账本不适用</h3><p>没有拿全量数据冒充：需要看 ${esc(a.name)} 的消耗，请走上面的去向。</p></div></section>`;
}

function usageKpisHtml(a) {
  const items = [
    { label: "总成本", value: fmtUsd(a.cost), unit: "USD", lchip: "会话用量账本", hint: `${rangeLabel(state.range)} · 按模型定价折算` },
    { label: "请求数", value: fmtInt(a.req), unit: "次", lchip: "会话用量账本", hint: "会话里已记录的请求" },
    { label: "真实 Tokens", value: fmtTokens(a.tokens), unit: "tokens", lchip: "会话用量账本", hint: "含缓存读 / 写" },
    { label: "缓存命中率", value: a.cache == null ? "—" : a.cache.toFixed(1) + "%", unit: "", lchip: "会话用量账本", hint: a.cache == null ? "本时间窗没有 tokens" : "同一 overview 口径 · 不与 Token 账本混用" },
    { label: "平均每完成任务成本", value: a.perTask == null ? "—" : fmtUsd(a.perTask), unit: "", lchip: "会话用量账本", hint: a.req === 0 ? "本时间窗没有请求" : "总成本 ÷ 完成任务数" },
  ];
  return kpiStripHtml(items, "five", "usage-kpi");
}

function usageToolbarHtml() {
  const k = state.agent;
  const a = AGENTS[k];
  const rows = modelRows(k, state.range);
  const provs = [...new Set(rows.map((r) => r.provider))];
  const mods = [...new Set(rows.map((r) => r.model))];
  const appLabel = k === "all" ? "全部（受 Agent 条约束）" : a.name;
  const rangeBtns = ["today", "7d", "30d"].map((r) => `<button class="seg-btn ${state.range === r ? "active" : ""}" data-act="range" data-range="${r}">${RANGE_LABEL[r]}</button>`).join("");
  return `<div class="toolbar" data-role="usage-toolbar">
    <div class="toolbar-row">
      <div class="segmented" data-role="range" aria-label="时间范围">${rangeBtns}</div>
      <span class="chip neutral">应用：${esc(appLabel)}</span>
      <select class="select" data-field="provider" aria-label="供应商">
        <option value="all">全部供应商</option>${provs.map((p) => `<option value="${esc(p)}" ${state.provider === p ? "selected" : ""}>${esc(p)}</option>`).join("")}
      </select>
      <select class="select" data-field="model" aria-label="模型">
        <option value="all">全部模型</option>${mods.map((m) => `<option value="${esc(m)}" ${state.model === m ? "selected" : ""}>${esc(m)}</option>`).join("")}
      </select>
      <span class="grow"></span>
      <button class="btn sm ghost" data-act="open-usage-settings">${icon("sliders")}用量设置</button>
    </div>
  </div>`;
}

function usageTrendCardHtml() {
  const series = trendSeries(state.agent, state.range);
  const total = series.reduce((s, p) => s + p.value, 0);
  const maxIdx = series.reduce((bi, p, i, arr) => (p.value > arr[bi].value ? i : bi), 0);
  const points = series.map((p) => ({ label: p.label, value: p.value }));
  return `<section class="card" data-role="usage-trend">
    <div class="card-head"><h3>用量趋势</h3><span class="card-sub">会话用量账本 · USD · ${esc(rangeLabel(state.range))}</span><span class="grow"></span><span class="card-sub">合计 ${fmtUsd(total)} · 峰值 ${series[maxIdx] ? series[maxIdx].label : "—"}</span></div>
    <div class="chart">${barsHtml(points, { title: (p) => `${p.label} · ${fmtUsd(p.value)}` })}</div>
  </section>`;
}

function logsTableHtml() {
  const k = state.agent;
  const appKeys = k === "all" ? Object.keys(USAGE) : AGENTS[k].appType ? [AGENTS[k].appType] : [];
  const rows = LOG_ROWS
    .filter((r) => appKeys.includes(r.app))
    .filter((r) => r.minAgo <= RANGE_MIN[state.range])
    .filter((r) => state.provider === "all" || r.provider === state.provider)
    .filter((r) => state.model === "all" || r.model === state.model)
    .slice(0, 8);
  const a = aggFor(k, state.range);
  if (rows.length === 0) return `<div class="empty-mini">该时间窗 / 筛选下没有会话请求</div>`;
  const statusChip = (s) => s === 200 ? `<span class="chip success"><span class="dot"></span>200</span>` : s === 429 ? `<span class="chip warning"><span class="dot"></span>429</span>` : `<span class="chip danger"><span class="dot"></span>${s}</span>`;
  const timeLabel = (m) => (m < 60 ? `${m} 分钟前` : m < 1440 ? `${Math.round(m / 60)} 小时前` : `${Math.round(m / 1440)} 天前`);
  return `<div class="matrix-scroll"><table class="data-table" style="min-width:720px">
    <thead><tr><th>时间</th><th>应用</th><th>供应商</th><th>模型</th><th class="num">Tokens</th><th class="num">成本</th><th class="num">缓存</th><th>状态</th></tr></thead>
    <tbody>${rows.map((r) => `<tr>
      <td class="mono">${timeLabel(r.minAgo)}</td>
      <td>${esc(APP_META[r.app].name)}</td>
      <td>${esc(r.provider)}</td>
      <td class="mono">${esc(r.model)}</td>
      <td class="num">${fmtInt(r.tokens)}</td>
      <td class="num">${fmtUsd(r.cost)}</td>
      <td class="num">${r.cache}%</td>
      <td>${statusChip(r.status)}</td>
    </tr>`).join("")}</tbody>
  </table></div>
  <div class="table-note">共 ${fmtInt(a.req)} 条会话请求 · 显示最近 ${rows.length} 条（演示稿只放 12 条明细）。网关流水不在本账本里 → 网关 › 请求日志。</div>`;
}

function groupTableHtml(kind) {
  const rows = filteredModelRows();
  const a = aggFor(state.agent, state.range);
  if (rows.length === 0) return `<div class="empty-mini">该筛选下没有数据</div>`;
  const groups = {};
  rows.forEach((r) => {
    const key = kind === "provider" ? r.provider : r.model;
    if (!groups[key]) groups[key] = { key, cost: 0, req: 0, tokens: 0 };
    groups[key].cost += r.cost; groups[key].req += r.req; groups[key].tokens += r.tokens;
  });
  const list = Object.values(groups).sort((x, y) => y.cost - x.cost);
  const totalCost = rows.reduce((s, r) => s + r.cost, 0) || 1;
  return `<div class="matrix-scroll"><table class="data-table" style="min-width:640px">
    <thead><tr><th>${kind === "provider" ? "供应商" : "模型"}</th><th class="num">请求</th><th class="num">Tokens</th><th class="num">成本</th><th style="width:26%">成本占比</th></tr></thead>
    <tbody>${list.map((g) => {
      const pct = Math.round(g.cost / totalCost * 100);
      return `<tr>
        <td class="${kind === "model" ? "mono" : ""}"><b>${esc(g.key)}</b></td>
        <td class="num">${fmtInt(g.req)}</td>
        <td class="num">${fmtTokens(g.tokens)}</td>
        <td class="num">${fmtUsd(g.cost)}</td>
        <td><div class="tiny">${pct}%</div><div class="stat-bar"><i style="width:${pct}%"></i></div></td>
      </tr>`;
    }).join("")}</tbody>
  </table></div>
  <div class="table-note">会话用量账本 · ${esc(rangeLabel(state.range))} · 共 ${fmtUsd(totalCost)}${state.provider !== "all" || state.model !== "all" ? "（已按当前筛选）" : ""}。</div>`;
}

function qualityTableHtml() {
  const s = aggFor(state.agent, state.range);
  const hasSession = hasSessionLedger();
  const gw = (GATEWAY_QUALITY[state.agent] || {})[state.range] || { req: 0, ok: 0, credit: 0 };
  const sessionReq = hasSession ? s.req : 0;
  const sRate = sessionReq > 0 ? "94.1%" : "—";
  const gRate = gw.req > 0 ? ((gw.ok / gw.req) * 100).toFixed(1) + "%" : "—";
  const both = sessionReq > 0 && gw.req > 0;
  const onlyOne = (sessionReq > 0) !== (gw.req > 0);
  const rows = [];
  rows.push(`<tr data-src="session">
    <td><b>会话用量账本</b></td><td class="num">${fmtInt(sessionReq)}</td><td class="num">${sRate}</td><td class="num">${sessionReq > 0 ? "2.4s" : "—"}</td><td class="num">${sessionReq > 0 ? fmtUsd(s.cost) : "—"}</td>
    <td class="muted">${sessionReq > 0 ? "仅 status 有值的计入成功率 / 延迟；美元成本来自会话账本" : "当前 Agent 不命中会话账本"}</td></tr>`);
  rows.push(`<tr data-src="gateway">
    <td><b>网关流水</b></td><td class="num">${fmtInt(gw.req)}</td><td class="num">${gRate}</td><td class="num">—</td><td class="num">—（${fmtInt(gw.credit)} credit）</td>
    <td class="muted">${gw.req > 0 ? "网关侧没有延迟 / 美元成本 —— 不填 0，填 —" : "当前 Agent 没有网关请求"}</td></tr>`);
  if (both) {
    rows.push(`<tr data-src="combined">
      <td><b>合计（区间）</b></td><td class="num"><b>${fmtInt(sessionReq)} – ${fmtInt(sessionReq + gw.req)}</b></td><td class="num">不合并</td><td class="num">—</td><td class="num">—</td>
      <td class="muted">两源无共享请求 id，不直接相加；区间 = max(N, M) ≤ 真值 ≤ N + M</td></tr>`);
  } else if (onlyOne) {
    const single = sessionReq > 0 ? sessionReq : gw.req;
    rows.push(`<tr data-src="combined">
      <td><b>合计（单源）</b></td><td class="num"><b>${fmtInt(single)}</b></td><td class="num">${sessionReq > 0 ? sRate : gRate}</td><td class="num">—</td><td class="num">—</td>
      <td class="muted">只有一本账有数据，合计 = 该源</td></tr>`);
  }
  return `<div class="matrix-scroll"><table class="data-table" style="min-width:760px" data-role="quality-table">
    <thead><tr><th>来源</th><th class="num">请求数</th><th class="num">成功率</th><th class="num">平均延迟</th><th class="num">折算成本</th><th style="width:32%">口径</th></tr></thead>
    <tbody>${rows.join("")}</tbody>
  </table></div>
  <div class="table-note">「质量账本」现在是「用量 › 明细 › 质量」子页签：同一批请求按来源分列，<b>不做两源相加</b>；成功率 / 延迟 / 成本只按单源计算（原实现把 usage_records 与 gateway_usage 直接相加，可能重复计一次）。</div>`;
}

function cycleCardHtml() {
  const a30 = aggFor(state.agent, "30d");
  const p = periodText();
  const monthToDate = a30.cost * 25 / 30;
  const forecast = p.elapsed > 0 ? monthToDate / p.elapsed * p.total : monthToDate;
  return `<section class="card" style="margin-top:14px" data-role="cycle-card">
    <div class="card-head">
      <h3>账期与成本预估</h3><span class="card-sub">会话用量账本 · USD · 不是预算：不画进度条、不做节奏判断</span>
      <span class="grow"></span>
      <span class="chip neutral">${esc(state.periodPreset)}</span>
      <button class="btn sm ghost" data-act="open-period">账期设置</button>
    </div>
    <div class="metric-grid">
      <div class="metric-cell"><span class="tiny">账期</span><div style="font-weight:680;font-size:13.5px">${esc(p.text)} <span class="kpi-unit">共 ${p.total} 天</span></div><span class="tiny">起始日：每月 ${esc(state.periodStartDay)} 日</span></div>
      <div class="metric-cell"><span class="tiny">本期已用</span><div style="font-weight:680;font-size:14px">${fmtUsd(monthToDate)} <span class="kpi-unit">USD</span></div><span class="tiny">已过 ${p.elapsed} 天 · 剩余 ${p.left} 天</span></div>
      <div class="metric-cell"><span class="tiny">按当前日均月底预估</span><div style="font-weight:680;font-size:14px">${fmtUsd(forecast)} <span class="kpi-unit">USD</span></div><span class="tiny">= 本期已用 ÷ 已过天数 × 总天数（线性外推，不做「节奏」判断）</span></div>
    </div>
  </section>`;
}

function usageTabHtml() {
  const k = state.agent;
  if (k !== "all" && !AGENTS[k].appType) return usageNoticeHtml();
  const a = aggFor(k, state.range);
  const subTabs = [["logs", "请求日志"], ["providers", "供应商"], ["models", "模型"], ["quality", "质量"]];
  const subNav = `<div class="subtabs" role="tablist" data-role="detail-subtabs">${subTabs.map(([key, label]) => `<button class="seg-btn ${state.subtab === key ? "active" : ""}" role="tab" aria-selected="${state.subtab === key}" data-act="subtab" data-subtab="${key}">${label}</button>`).join("")}</div>`;
  let detail = "";
  if (state.subtab === "logs") detail = logsTableHtml();
  else if (state.subtab === "providers") detail = groupTableHtml("provider");
  else if (state.subtab === "models") detail = groupTableHtml("model");
  else detail = qualityTableHtml();
  return `${usageToolbarHtml()}
  ${usageKpisHtml(a)}
  ${usageTrendCardHtml()}
  <section class="card" style="margin-top:14px" data-role="usage-detail">
    ${subNav}
    <div data-role="detail-body" data-subtab="${state.subtab}">${detail}</div>
  </section>
  ${cycleCardHtml()}`;
}

/* ====================== 渲染 · Tab ③ 成本 ====================== */
function costTabHtml() {
  const a = AGENTS[state.agent];
  const monthCost = aggFor("all", "30d").cost * 25 / 30;
  const kpis = [
    { label: "月订阅支出", value: "¥274.00", unit: "", lchip: "订阅台账", hint: `3 个订阅 · 基准币 ${state.baseCurrency}` },
    { label: "本月会话成本", value: fmtUsd(monthCost), unit: "USD", lchip: "会话用量账本", hint: "12-01 至今 · 不含网关与积分" },
    { label: "最近续费", value: "3 天后", unit: "", lchip: "订阅台账", hint: "Qoder Pro · 12-28" },
  ];
  const subs = SUBS.map((s) => `<div class="sub-row" data-role="sub-row" data-id="${s.id}">
    <span class="tile ${s.tile}" style="width:30px;height:30px;border-radius:9px;font-size:11.5px">${s.letter}</span>
    <div class="sub-main">
      <div class="sub-title">${esc(s.name)} <span class="prov-pill">${esc(s.agent)}</span></div>
      <div class="sub-desc">${esc(s.plan)} · ${esc(s.price)} · 利用率 ${s.util}%</div>
      <div class="util-bar"><i style="width:${s.util}%"></i></div>
    </div>
    <div style="text-align:right;flex-shrink:0"><div style="font-size:11.6px;font-weight:600">${esc(s.renew)} 续费</div><div style="margin-top:3px"><span class="chip ${s.cond === "expiring" ? "warning" : "neutral"}"><span class="dot"></span>${esc(s.days)}</span></div></div>
    <button class="btn sm ghost" data-act="soon" data-title="编辑订阅">编辑</button>
  </div>`).join("");
  const priceRows = state.pricing.map((p) => `<tr>
    <td class="mono">${esc(p.model)}</td>
    <td class="num">$${Number(p.inP).toFixed(2)}</td>
    <td class="num">$${Number(p.outP).toFixed(2)}</td>
    <td><span class="chip neutral"><span class="dot"></span>${esc(p.source)}</span></td>
  </tr>`).join("");
  return `<div class="info-banner" data-role="cost-notice">${icon("info")}<div class="ib-body"><b>成本是账号级台账，不随上方 Agent 筛选变化</b>（当前选中：${esc(a.name)}，数字不变）。想按 Agent 看消耗 → <button class="link-btn" data-act="tab" data-tab="usage">去用量</button>。</div></div>
  ${kpiStripHtml(kpis, "", "cost-kpi")}
  <section class="card" data-role="subs-list">
    <div class="card-head"><h3>订阅台账</h3><span class="card-sub">3 个订阅 · 2 个 7 天内到期 · 续费提醒</span><span class="grow"></span><button class="btn sm ghost" data-act="soon" data-title="添加订阅">${icon("plus")}添加订阅</button></div>
    <div>${subs}</div>
    <div class="bar-note" style="margin-top:10px">ROI 的「本月用量成本」引用<b>会话用量账本</b>当月 totalCost（USD），只覆盖本机会话，不含网关流水与积分账本。</div>
  </section>
  <section class="card" style="margin-top:14px" data-role="pricing-card">
    <div class="card-head"><h3>模型定价</h3><span class="card-sub">唯一入口 · 会话用量账本据此折算 USD</span><span class="grow"></span><button class="btn sm" data-act="open-pricing">${icon("edit")}编辑定价</button></div>
    <div class="matrix-scroll"><table class="data-table" style="min-width:560px">
      <thead><tr><th>模型</th><th class="num">输入 $/1M</th><th class="num">输出 $/1M</th><th>来源</th></tr></thead>
      <tbody>${priceRows}</tbody>
    </table></div>
    <div class="table-note">原界面这里有三张脸：旧 tab 的定价抽屉、cc「用量设置」里的定价、订阅台底部的覆盖价 —— 现在合并成一个抽屉。</div>
  </section>
  <section class="card" style="margin-top:14px" data-role="fx-card">
    <div class="card-head"><h3>汇率与基准币</h3><span class="card-sub">只用于把订阅月费折算到同一币种显示</span><span class="grow"></span><button class="btn sm ghost" data-act="fx-refresh">${icon("refresh")}在线刷新</button></div>
    <div class="kv"><span>基准币</span><b>${esc(state.baseCurrency)}</b></div>
    <div class="kv"><span>汇率</span><b>1 USD = ${state.fxRate.toFixed(2)} CNY</b></div>
  </section>`;
}

/* ====================== 渲染入口 ====================== */
function render() {
  const view = $("#view");
  if (!view) return;
  const bodyRight = state.tab === "quota" ? quotaTabHtml() : state.tab === "usage" ? usageTabHtml() : costTabHtml();
  view.innerHTML = `${pageHeadHtml()}${agentBarHtml()}${coverageBarHtml()}${tabsHtml()}<div data-role="tab-body" data-tab="${state.tab}">${bodyRight}</div>`;
  document.body.dataset.theme = state.theme;
  document.body.dataset.tab = state.tab;
  document.body.dataset.agent = state.agent;
  document.body.classList.toggle("compact", !!state.compact);
  const themeIcon = $("#themeIcon");
  if (themeIcon) themeIcon.innerHTML = `<use href="#i-${state.theme === "dark" ? "moon" : "sun"}"/>`;
  $("#app").classList.toggle("collapsed", !!state.collapsed);
  document.querySelectorAll(".sidebar [data-nav]").forEach((el) => el.classList.toggle("active", el.dataset.nav === "quota"));
}

/* ====================== 抽屉 / 弹窗 / 提示 ====================== */
function openDrawer(html) {
  const d = $("#drawer");
  d.innerHTML = html;
  $("#overlay").classList.add("open");
}
function closeDrawer() {
  const o = $("#overlay");
  if (o) o.classList.remove("open");
  const d = $("#drawer");
  if (d) d.innerHTML = "";
}
function openModal(html) {
  $("#modal").innerHTML = html;
  $("#modalWrap").classList.add("open");
}
function closeModal() {
  const w = $("#modalWrap");
  if (w) w.classList.remove("open");
}
let toastSeq = 0;
function toast(msg) {
  const wrap = $("#toasts");
  if (!wrap) return;
  const el = document.createElement("div");
  el.className = "toast";
  el.dataset.toastId = String(++toastSeq);
  el.innerHTML = icon("check") + "<span>" + esc(msg) + "</span>";
  wrap.appendChild(el);
  setTimeout(() => { if (el.parentNode) el.parentNode.removeChild(el); }, 3200);
}
function drawerHtml(title, sub, body) {
  return `<div class="drawer-head"><div class="grow"><div class="drawer-title">${esc(title)}</div>${sub ? `<div class="drawer-sub">${esc(sub)}</div>` : ""}</div><button class="icon-btn" data-act="close-drawer" aria-label="关闭">${icon("x")}</button></div><div class="drawer-body">${body}</div>`;
}

/* ====================== 抽屉内容 ====================== */
function openLedgerDrawer(key) {
  const l = LEDGERS[key];
  if (!l) return;
  const on = agentLedgers().includes(key);
  const body = `
    <div><div class="kv"><span>来源接口</span><b>${esc(l.src)}</b></div>
    <div class="kv"><span>覆盖</span><b>${esc(l.cover)}</b></div>
    <div class="kv"><span>单位</span><b>${esc(l.unit)}</b></div>
    <div class="kv"><span>口径</span><b>${esc(l.rule)}</b></div>
    <div class="kv"><span>最近更新</span><b>${esc(l.updated)}</b></div></div>
    <div class="bar-note">${on ? "当前 Agent 命中这本账；每个数字的旁边都会标这本账的名字。" : "当前 Agent 不命中这本账；页面不会拿它的数字来填。"}</div>`;
  openDrawer(drawerHtml(l.name, "账本口径说明", body));
}

function openNotesDrawer() {
  const items = [
    "<b>3 个 tab：额度 / 用量 / 成本</b>（原 4 个 tab 不同轴）—— 额度回答「还剩多少、何时到期」；用量回答「用了多少、花在哪、质量」；成本回答「订阅、定价、汇率」。",
    "<b>删掉「用量总览」里的双层仪表盘</b>：cc 新版 / 旧版·余额对账的切换没了，只留一版；余额对账挪进「额度」的折叠区。",
    "<b>页级 KPI 条 / 账期节奏 / 页底余额卡全部拆掉</b>，分到真正属于它们的 tab；每张 KPI 带账本小签 + 单位 + 数据截至时间。",
    "<b>新增「账本覆盖条」</b>：当前 Agent 命中 5 本账里的哪几本、不命中的写清楚，不适用给去向。",
    "<b>Agent 筛选说真话</b>：额度按账号池；用量按 appType（claude-code 等）过滤；成本是账号级台账，写明不随它变。选 WorkBuddy / Trae 时用量 tab 不再用 \"all\" 冒充。",
    "<b>质量账本降为「用量 › 明细 › 质量」</b>：会话记录与网关流水分列，合计只给区间（两源无共享请求 id，不相加）；混合组不显示单一延迟 / 美元成本。",
    "<b>「本月预估」改名「账期与成本预估」</b>：删掉「预计耗尽 / 节奏」——线性外推下 usedPct 恒等于时间进度，那个指示器永远是「正常」。",
    "<b>模型定价三处合一</b>：成本 tab 一个「模型定价」抽屉；「同步」只剩页头一个入口。",
    "<b>空值 ≠ 0</b>：接口没数据是「—」+ 原因，真实零消耗是「0」；缺日不补零。",
    "<b>额度 tab 按 Agent 类型分支</b>：WB 积分账本 / 其他平台账号余额 / 独立账本 / 无额度账本空态（不拿别的账本的数字来凑）。",
  ].map((t) => `<li>${t}</li>`).join("");
  openDrawer(drawerHtml("本稿相对现状改了什么", "对应 docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md · 2026-12-25",
    `<ul class="notes-list">${items}</ul>
     <div class="bar-note">演示数据是本地常量：切 Agent / 切 tab / 切时间范围 / 点账本 chip / 同步 / 账期设置 / 模型定价 都可以点。</div>`));
}

function openPeriodModal() {
  openModal(`<div data-role="period-modal">
    <h4>账期设置</h4>
    <p>只用于「账期与成本预估」的账期窗口，不改供应商侧账单。没有配置预算 → 不画进度条、不判断「会不会用完」。</p>
    <div class="form-grid" style="margin-top:12px">
      <label class="field"><span class="field-label">账期周期</span><select id="period-preset">${["自然月", "跟随订阅", "自定义"].map((x) => `<option ${state.periodPreset === x ? "selected" : ""}>${x}</option>`).join("")}</select></label>
      <label class="field"><span class="field-label">账期起始日</span><select id="period-start">${[1, 5, 15, 20].map((d) => `<option value="${d}" ${state.periodStartDay === String(d) ? "selected" : ""}>每月 ${d} 日</option>`).join("")}</select></label>
    </div>
    <div class="modal-actions"><button class="btn ghost" data-act="close-modal">取消</button><button class="btn primary" data-act="save-period">保存</button></div>
  </div>`);
}

function savePeriod() {
  const presetEl = $("#period-preset");
  const startEl = $("#period-start");
  if (!presetEl || !startEl) return;
  const preset = presetEl.value;
  state.periodPreset = preset;
  state.periodStartDay = preset === "自然月" ? "1" : startEl.value;
  closeModal();
  render();
  toast(`账期已更新：${state.periodPreset} · 每月 ${state.periodStartDay} 日起`);
}

function openPricingDrawer() {
  const rows = state.pricing.map((p) => `<div class="price-row" data-price-row="${esc(p.model)}">
    <div class="pr-main"><b class="mono">${esc(p.model)}</b><div class="tiny">${esc(p.source)}</div></div>
    <label class="field"><span class="field-label">输入 $/1M</span><input class="price-input" type="number" step="0.01" data-price-in value="${p.inP}"></label>
    <label class="field"><span class="field-label">输出 $/1M</span><input class="price-input" type="number" step="0.01" data-price-out value="${p.outP}"></label>
  </div>`).join("");
  openDrawer(drawerHtml("模型定价", "唯一入口 · 会话用量账本据此折算 USD", `<div data-role="pricing-drawer">${rows}
    <div class="bar-note">这里改的是一份 pricing 表：用量指标、请求日志成本、订阅 ROI 都读它。原界面在旧 tab / cc 用量设置 / 订阅底部三处入口，现合并到「成本」页这一个抽屉。</div>
    <div style="display:flex;gap:8px;flex-wrap:wrap"><button class="btn sm" data-act="pricing-sync">${icon("refresh")}从 models.dev 同步</button><button class="btn sm primary" data-act="pricing-save">保存</button></div>
  </div>`));
}

function savePricing() {
  document.querySelectorAll("#drawer [data-price-row]").forEach((row) => {
    const model = row.dataset.priceRow;
    const p = state.pricing.find((x) => x.model === model);
    if (!p) return;
    const inEl = row.querySelector("[data-price-in]");
    const outEl = row.querySelector("[data-price-out]");
    if (inEl && !Number.isNaN(Number(inEl.value))) p.inP = Number(inEl.value);
    if (outEl && !Number.isNaN(Number(outEl.value))) p.outP = Number(outEl.value);
    p.source = "手动覆盖";
  });
  closeDrawer();
  render();
  toast("已保存 4 个模型定价 · 会话用量账本已按新价重算");
}

function openUsageSettingsDrawer() {
  openDrawer(drawerHtml("用量设置", "只留显示偏好与刷新间隔", `
    <div data-role="usage-settings">
      <div class="kv"><span>刷新间隔</span><b>60 秒</b></div>
      <div class="kv"><span>默认时间范围</span><b>${esc(rangeLabel(state.range))}</b></div>
      <div class="kv"><span>显示币种</span><b>USD（会话用量账本）</b></div>
      <div class="bar-note">设置只留「显示偏好 / 刷新间隔 / 自动同步」。定价去「成本 › 模型定价」，账期去「用量」页底部的「账期与成本预估」卡片。</div>
      <div class="modal-actions"><button class="btn sm primary" data-act="close-drawer">完成</button></div>
    </div>`));
}

function doSync() {
  if (state.syncing) return;
  state.syncing = true;
  render();
  setTimeout(() => {
    state.syncing = false;
    state.syncedLabel = "刚刚";
    render();
    toast("已同步会话用量 · 41 条请求更新");
  }, 420);
}

/* ====================== 行为 ====================== */
function resetPerAgent() {
  state.rxExpanded = false;
  state.priority = null;
  state.provider = "all";
  state.model = "all";
}

function handleAct(act, el) {
  switch (act) {
    case "agent":
      state.agent = el.dataset.agent;
      resetPerAgent();
      render();
      break;
    case "tab":
      state.tab = el.dataset.tab;
      render();
      break;
    case "range":
      state.range = el.dataset.range;
      state.provider = "all";
      state.model = "all";
      render();
      break;
    case "subtab":
      state.subtab = el.dataset.subtab;
      render();
      break;
    case "expand-rx":
      state.rxExpanded = !state.rxExpanded;
      render();
      break;
    case "toggle-reconcile":
      state.reconcileOpen = !state.reconcileOpen;
      render();
      break;
    case "priority": {
      const id = el.dataset.id;
      state.priority = state.priority === id ? null : id;
      render();
      toast(state.priority ? "已标记为今日优先（本地标记）" : "已取消今日优先");
      break;
    }
    case "ledger-info":
      openLedgerDrawer(el.dataset.ledger);
      break;
    case "goto-usage":
      state.tab = "usage";
      render();
      break;
    case "goto-gateway":
      toast("网关请求日志在「网关 › 请求日志」（本原型只演示额度页）");
      break;
    case "open-notes":
      openNotesDrawer();
      break;
    case "sync":
      doSync();
      break;
    case "open-period":
      openPeriodModal();
      break;
    case "save-period":
      savePeriod();
      break;
    case "open-pricing":
      openPricingDrawer();
      break;
    case "pricing-sync":
      toast("已从 models.dev 同步 4 个模型价格（演示）");
      break;
    case "pricing-save":
      savePricing();
      break;
    case "fx-refresh":
      state.fxRate = Math.round((state.fxRate + 0.02) * 100) / 100;
      render();
      toast(`汇率已刷新：1 USD = ${state.fxRate.toFixed(2)} CNY`);
      break;
    case "open-usage-settings":
      openUsageSettingsDrawer();
      break;
    case "close-drawer":
      closeDrawer();
      break;
    case "close-modal":
      closeModal();
      break;
    case "toggle-theme":
      state.theme = state.theme === "dark" ? "light" : "dark";
      render();
      break;
    case "collapse-sidebar":
      state.collapsed = !state.collapsed;
      render();
      break;
    case "soon":
      toast(`${el.dataset.title || "该动作"}（本原型不演示）`);
      break;
    default:
      break;
  }
}

/* ====================== 事件委托 ====================== */
document.addEventListener("click", (e) => {
  const actEl = e.target.closest("[data-act]");
  if (actEl) { handleAct(actEl.dataset.act, actEl); return; }
  const navEl = e.target.closest("[data-nav]");
  if (navEl) {
    if (navEl.dataset.nav !== "quota") toast("本原型只演示「额度」页");
    return;
  }
  if (e.target && e.target.id === "overlay") closeDrawer();
  if (e.target && e.target.id === "modalWrap") closeModal();
});

document.addEventListener("change", (e) => {
  const el = e.target;
  if (!el || !el.dataset) return;
  if (el.dataset.field === "provider" || el.dataset.field === "model") {
    state[el.dataset.field] = el.value;
    if (el.dataset.field === "provider") state.model = "all";
    render();
  }
});

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") { closeDrawer(); closeModal(); }
});

/* ====================== 启动 ====================== */
/* 支持深链：#tab=usage&agent=claude&range=7d&subtab=quality */
(function bootFromHash() {
  try {
    const h = new URLSearchParams((window.location.hash || "").replace(/^#/, ""));
    const a = h.get("agent"), t = h.get("tab"), r = h.get("range"), s = h.get("subtab");
    if (a && AGENTS[a]) state.agent = a;
    if (t && ["quota", "usage", "cost"].includes(t)) state.tab = t;
    if (r && RANGE_LABEL[r]) state.range = r;
    if (s && ["logs", "providers", "models", "quality"].includes(s)) state.subtab = s;
  } catch (_e) { /* 忽略非法 hash */ }
})();
render();
window.__quotaState = state;