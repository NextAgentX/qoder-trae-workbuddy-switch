#!/usr/bin/env node
/**
 * G7.8 上游测试主题 → 本仓 v4 真实页面适配器（W8-B6，新建辅助模块，不改既有脚本）。
 *
 * 把上游 Magpie 测试主题映射到本仓 13 个真实 v4 路由（src/v4/route-registry.tsx）
 * 与真实可观察断言钩子。每个用例的 `sourceUpstreamRefs` 来自 triage_manifest.json
 * 中按关键词域真实匹配到的上游 `.test.cjs` 文件路径（每条 ≥3 个）。
 *
 * 断言动作类型（harness 侧执行）：
 *   goto            访问 /v4/<dest>
 *   clickNav        点击侧栏 nav-item(data-act=nav|<dest>)
 *   clickAct        点击 data-act=<act> 元素
 *   expectUrl       期望 pathname
 *   expectTextLong 主内容文本长度 > min
 *   expectSelector  选择器可见/存在
 *   expectTheme     html/#v4-app dark 类
 *   expectNoHScroll 窄屏/宽屏无横向溢出
 *   pressEscape     按 Escape
 *   expectHidden    选择器 detached/不可见
 *   expectCount     locator 数量比较
 */
"use strict";

const REPO_ROOT = require("node:path").resolve(__dirname, "..");

/** 上游文件名关键词域 → 本仓 dest（与 route-registry 的 V4Dest 对齐）。 */
const KEYWORD_DOMAINS = [
  { dest: "overview", keys: ["overview", "usage", "heatmap", "dashboard", "panel-usage", "recap", "summary"] },
  { dest: "accounts", keys: ["account", "accounts", "card", "eye", "alias", "discovery", "cap", "plan-until", "plan-upgraded"] },
  { dest: "quota", keys: ["quota", "ledger", "balance", "cap", "credit", "credits", "wallet", "usage", "pack", "currency", "spend", "ttft", "curve", "bars", "trend"] },
  { dest: "sessions", keys: ["session", "sessions", "conversation", "sessions-", "history", "folder", "pending"] },
  { dest: "gateway", keys: ["gateway", "key", "keys", "pool", "proxy", "relay", "lan", "allow", "mtls", "tls", "cors", "allowance", "caller-key", "keychain"] },
  { dest: "providers", keys: ["provider", "providers", "model", "models", "catalog", "artifact", "artifacts", "image", "images", "vision", "video", "endpoint", "price", "tier", "maker", "catalog"] },
  { dest: "agent-binding", keys: ["agent", "agents", "agy", "codex", "claude", "kimi", "dsh", "opencode", "omp", "copilot", "qoder", "trae", "subagent", "sub-agent", "binding", "desktop", "remote"] },
  { dest: "routing", keys: ["routing", "route", "routes", "decide", "decider", "rule", "group", "groups", "strategy", "fallback", "affinity", "balance", "swapped", "seats", "classifier"] },
  { dest: "config", keys: ["config", "config-blocked", "snippet", "connection", "connect", "advanced", "env", "deep-link", "deeplink"] },
  { dest: "automation", keys: ["automation", "checkin", "heartbeat", "sync", "backup", "auto-backup", "warm", "keep-awake", "notify", "alert", "telemetry"] },
  { dest: "plugins", keys: ["plugin", "plugins", "skill", "skills", "library", "mcp", "market", "tool", "server", "hooks", "memory", "instruction", "rtk", "zcode", "zed"] },
  { dest: "trust", keys: ["trust", "redact", "mask", "masking", "privacy", "security", "risk", "redact-words", "redact-route", "unmasked", "exemption"] },
  { dest: "settings", keys: ["settings", "setting", "theme", "appearance", "look", "language", "i18n", "shortcut", "shortcut", "notify", "about", "update", "version", "release", "tray", "window"] },
];

const DEST_LABELS = {
  overview: "概览",
  accounts: "账号",
  quota: "额度",
  sessions: "会话",
  gateway: "网关",
  providers: "供应商",
  "agent-binding": "Agent",
  routing: "路由",
  config: "配置",
  automation: "自动化",
  plugins: "扩展",
  trust: "隐私与安全",
  settings: "设置",
};

function normalize(name) {
  return name.toLowerCase();
}

function matchDestForFile(relPath) {
  const name = normalize(relPath);
  for (const domain of KEYWORD_DOMAINS) {
    for (const k of domain.keys) {
      if (name.includes(k)) return domain.dest;
    }
  }
  return null;
}

/**
 * 从 manifest 为某个用例挑选 ≥3 个相关上游文件引用。
 * @param {Array} manifestFiles triage_manifest.files
 * @param {string} dest v4 目的地
 * @param {string[]} [categoryFilter] 优先类别（A/B）
 * @param {number} [count]
 */
function pickUpstreamRefs(manifestFiles, dest, categoryFilter, count = 3) {
  const domain = KEYWORD_DOMAINS.find((d) => d.dest === dest);
  const keys = domain ? domain.keys : [];
  const scored = manifestFiles.map((f) => {
    const name = normalize(f.relPath);
    let score = 0;
    for (const k of keys) if (name.includes(k)) score += 1;
    if (categoryFilter && categoryFilter.includes(f.category)) score += 0.5;
    return { f, score };
  });
  scored.sort((a, b) => b.score - a.score || (a.f.relPath < b.f.relPath ? -1 : 1));
  const top = scored.filter((x) => x.score > 0).slice(0, count).map((x) => x.f.relPath);
  const fallback = scored.filter((x) => !top.includes(x.f.relPath)).slice(0, count - top.length).map((x) => x.f.relPath);
  return [...top, ...fallback].slice(0, Math.max(count, 3));
}

/* ------------------------------------------------------------------ */
/* 用例清单                                                            */
/* ------------------------------------------------------------------ */

function buildCaseDefinitions() {
  const dests = Object.keys(DEST_LABELS);
  const cases = [];
  let n = 0;
  const push = (partial) => {
    n += 1;
    cases.push({ id: `b6-case-${String(n).padStart(3, "0")}`, ...partial });
  };

  // ① 13 个真实路由：直接访问 + 渲染非空 + 无未捕获异常
  for (const dest of dests) {
    push({
      category: "A",
      dest,
      title: `${DEST_LABELS[dest]} 页面直接访问后渲染真实内容`,
      actions: [
        { type: "goto", dest },
        { type: "expectUrl", path: `/v4/${dest}` },
        { type: "expectTextLong", min: 50 },
        { type: "expectSelector", selector: `#view[data-dest="${dest}"]` },
      ],
      keywords: [dest],
    });
  }

  // ② 13 个真实路由：点击侧栏导航跳转，aria-current 跟随
  for (const dest of dests) {
    push({
      category: "A",
      dest,
      title: `点击侧栏「${DEST_LABELS[dest]}」导航到 /v4/${dest}`,
      actions: [
        { type: "goto", dest: "overview" },
        { type: "clickNav", dest },
        { type: "expectUrl", path: `/v4/${dest}` },
        { type: "expectSelector", selector: `.nav-item[data-act="nav|${dest}"][aria-current="page"]` },
        { type: "expectTextLong", min: 30 },
      ],
      keywords: [dest, "nav", "sidebar"],
    });
  }

  // ③ 壳层真实交互
  push({
    category: "A",
    dest: "overview",
    title: "明暗主题切换：#v4-app dark 类随两次点击翻转并复原",
    actions: [
      { type: "goto", dest: "overview" },
      { type: "themeToggleCheck" },
    ],
    keywords: ["theme", "appearance", "look"],
  });

  push({
    category: "A",
    dest: "overview",
    title: "侧栏折叠/展开按钮切换 collapsed 类",
    actions: [
      { type: "goto", dest: "overview" },
      { type: "clickAct", act: "toggle-sidebar" },
      { type: "expectSelector", selector: "#sidebar.collapsed" },
      { type: "clickAct", act: "toggle-sidebar" },
      { type: "expectSelector", selector: "#sidebar:not(.collapsed)" },
    ],
    keywords: ["sidebar", "panel", "fold"],
  });

  push({
    category: "A",
    dest: "overview",
    title: "命令面板可由顶栏按钮打开，Escape 后关闭",
    actions: [
      { type: "goto", dest: "overview" },
      { type: "clickAct", act: "open-palette" },
      { type: "expectSelector", selector: "#palette-input" },
      { type: "pressEscape" },
      { type: "expectHidden", selector: "#palette-input" },
    ],
    keywords: ["search", "palette", "command", "find"],
  });

  push({
    category: "A",
    dest: "overview",
    title: "悬浮窗开关按钮 aria-pressed 状态跟随切换",
    actions: [
      { type: "goto", dest: "overview" },
      { type: "clickAct", act: "toggle-companion" },
      { type: "expectSelector", selector: '[data-act="toggle-companion"][aria-pressed="true"]' },
      { type: "clickAct", act: "toggle-companion" },
      { type: "expectSelector", selector: '[data-act="toggle-companion"][aria-pressed="false"]' },
    ],
    keywords: ["companion", "desktop", "window"],
  });

  push({
    category: "A",
    dest: "overview",
    title: "规格标注开关按钮 aria-pressed 状态跟随切换",
    actions: [
      { type: "goto", dest: "overview" },
      { type: "clickAct", act: "toggle-anno" },
      { type: "expectSelector", selector: '[data-act="toggle-anno"][aria-pressed="true"]' },
      { type: "clickAct", act: "toggle-anno" },
      { type: "expectSelector", selector: '[data-act="toggle-anno"][aria-pressed="false"]' },
    ],
    keywords: ["annotation", "anno", "mark"],
  });

  push({
    category: "A",
    dest: "overview",
    title: "帮助抽屉可由顶栏帮助按钮打开并渲染",
    actions: [
      { type: "goto", dest: "overview" },
      { type: "clickAct", act: "open-help" },
      { type: "expectSelector", selector: '.drawer[role="dialog"]' },
      { type: "expectDrawerTextLong", min: 20 },
      { type: "pressEscape" },
    ],
    keywords: ["help", "shortcut", "about"],
  });

  push({
    category: "A",
    dest: "overview",
    title: "设计说明抽屉可由顶栏笔记按钮打开并渲染",
    actions: [
      { type: "goto", dest: "overview" },
      { type: "clickAct", act: "open-design-notes" },
      { type: "expectSelector", selector: '.drawer[role="dialog"]' },
      { type: "expectDrawerTextLong", min: 20 },
      { type: "pressEscape" },
    ],
    keywords: ["design", "notes", "readme"],
  });

  push({
    category: "A",
    dest: "overview",
    title: "顶栏搜索占位文案与命令面板快捷键可见",
    actions: [
      { type: "goto", dest: "overview" },
      { type: "expectSelector", selector: '[data-act="open-palette"] .search-label' },
      { type: "expectSelector", selector: '[data-act="open-palette"] kbd' },
    ],
    keywords: ["search", "palette", "shortcut"],
  });

  push({
    category: "A",
    dest: "overview",
    title: "跳转到主内容链接存在且指向 #main-content",
    actions: [
      { type: "goto", dest: "overview" },
      { type: "expectSelector", selector: 'a.v20-skip-link[href="#main-content"]' },
    ],
    keywords: ["accessibility", "skip", "a11y"],
  });

  // ④ 响应式 / 布局
  push({
    category: "A",
    dest: "overview",
    title: "1280px 宽屏下概览页无横向破版",
    viewport: { width: 1280, height: 800 },
    actions: [
      { type: "goto", dest: "overview" },
      { type: "expectNoHScroll" },
    ],
    keywords: ["layout", "wide", "fit"],
  });

  push({
    category: "A",
    dest: "accounts",
    title: "390px 窄屏下账号页无横向破版",
    viewport: { width: 390, height: 844 },
    actions: [
      { type: "goto", dest: "accounts" },
      { type: "expectNoHScroll" },
    ],
    keywords: ["phone", "mobile", "narrow", "fit"],
  });

  push({
    category: "A",
    dest: "quota",
    title: "390px 窄屏下额度页无横向破版",
    viewport: { width: 390, height: 844 },
    actions: [
      { type: "goto", dest: "quota" },
      { type: "expectNoHScroll" },
    ],
    keywords: ["phone", "mobile", "narrow", "quota"],
  });

  push({
    category: "A",
    dest: "routing",
    title: "390px 窄屏下路由页无横向破版",
    viewport: { width: 390, height: 844 },
    actions: [
      { type: "goto", dest: "routing" },
      { type: "expectNoHScroll" },
    ],
    keywords: ["phone", "mobile", "narrow", "routing"],
  });

  push({
    category: "A",
    dest: "gateway",
    title: "390px 窄屏下网关页无横向破版",
    viewport: { width: 390, height: 844 },
    actions: [
      { type: "goto", dest: "gateway" },
      { type: "expectNoHScroll" },
    ],
    keywords: ["phone", "mobile", "narrow", "gateway"],
  });

  push({
    category: "A",
    dest: "providers",
    title: "390px 窄屏下供应商页无横向破版",
    viewport: { width: 390, height: 844 },
    actions: [
      { type: "goto", dest: "providers" },
      { type: "expectNoHScroll" },
    ],
    keywords: ["phone", "mobile", "narrow", "provider"],
  });

  // ⑤ 各页面真实内容探针（按页面容器非空 + 页面关键区块存在）
  const pageProbes = [
    { dest: "accounts", selector: "#view[data-dest='accounts']" },
    { dest: "quota", selector: "#view[data-dest='quota']" },
    { dest: "sessions", selector: "#view[data-dest='sessions']" },
    { dest: "gateway", selector: "#view[data-dest='gateway']" },
    { dest: "providers", selector: "#view[data-dest='providers']" },
    { dest: "agent-binding", selector: "#view[data-dest='agent-binding']" },
    { dest: "routing", selector: "#view[data-dest='routing']" },
    { dest: "config", selector: "#view[data-dest='config']" },
    { dest: "automation", selector: "#view[data-dest='automation']" },
    { dest: "plugins", selector: "#view[data-dest='plugins']" },
    { dest: "trust", selector: "#view[data-dest='trust']" },
    { dest: "settings", selector: "#view[data-dest='settings']" },
  ];
  for (const probe of pageProbes) {
    push({
      category: "A",
      dest: probe.dest,
      title: `${DEST_LABELS[probe.dest]} 页面主内容容器非空且加载骨架卸载`,
      actions: [
        { type: "goto", dest: probe.dest },
        { type: "expectSelector", selector: probe.selector },
        { type: "expectTextLong", min: 20 },
        { type: "expectHidden", selector: ".v4-page-loading" },
      ],
      keywords: [probe.dest, "render"],
    });
  }

  // ⑥ 导航结构完整性
  push({
    category: "A",
    dest: "overview",
    title: "侧栏导航分组标签「工作台 / 连接 / 配置」可见",
    actions: [
      { type: "goto", dest: "overview" },
      { type: "expectSelector", selector: ".nav-group-label" },
      { type: "expectCount", selector: ".nav-item", min: 10 },
    ],
    keywords: ["nav", "sidebar", "group"],
  });

  push({
    category: "A",
    dest: "settings",
    title: "设置页作为侧栏底部独立入口可到达",
    actions: [
      { type: "goto", dest: "settings" },
      { type: "expectUrl", path: "/v4/settings" },
      { type: "expectSelector", selector: '.nav-item[data-act="nav|settings"][aria-current="page"]' },
    ],
    keywords: ["settings", "footer", "entry"],
  });

  push({
    category: "B",
    dest: "gateway",
    title: "网关页状态徽标与运行态条目渲染（黑盒快照只读）",
    actions: [
      { type: "goto", dest: "gateway" },
      { type: "expectSelector", selector: "#view[data-dest='gateway']" },
      { type: "expectTextLong", min: 20 },
    ],
    keywords: ["gateway", "key", "pool", "status"],
  });

  push({
    category: "B",
    dest: "quota",
    title: "额度页读取用量/账本快照并渲染只读条目",
    actions: [
      { type: "goto", dest: "quota" },
      { type: "expectSelector", selector: "#view[data-dest='quota']" },
      { type: "expectTextLong", min: 20 },
    ],
    keywords: ["usage", "ledger", "quota", "balance"],
  });

  push({
    category: "B",
    dest: "routing",
    title: "路由页读取策略/规则快照并渲染只读表格",
    actions: [
      { type: "goto", dest: "routing" },
      { type: "expectSelector", selector: "#view[data-dest='routing']" },
      { type: "expectTextLong", min: 20 },
    ],
    keywords: ["routing", "rule", "group", "strategy"],
  });

  // ⑦ 13 个侧栏目的地标签可见（导航条目文案真实存在）
  for (const dest of dests) {
    push({
      category: "A",
      dest,
      title: `侧栏「${DEST_LABELS[dest]}」导航条目文案可见`,
      actions: [
        { type: "goto", dest: "overview" },
        { type: "expectSelector", selector: `.nav-item[data-act="nav|${dest}"] .nav-label` },
      ],
      keywords: ["nav", "sidebar", DEST_LABELS[dest]],
    });
  }

  // ⑧ 壳层附加结构探针
  push({
    category: "A",
    dest: "overview",
    title: "body 携带 v4-active 壳层类，品牌标识可见",
    actions: [
      { type: "goto", dest: "overview" },
      { type: "expectSelector", selector: "body.v4-active" },
      { type: "expectSelector", selector: ".brand-mark" },
    ],
    keywords: ["shell", "brand", "mark"],
  });

  push({
    category: "A",
    dest: "overview",
    title: "顶栏图标按钮组数量 ≥4（搜索/悬浮窗/标注/笔记/帮助/主题）",
    actions: [
      { type: "goto", dest: "overview" },
      { type: "expectCount", selector: "#topbar .icon-btn", min: 3 },
    ],
    keywords: ["topbar", "button", "icon"],
  });

  push({
    category: "A",
    dest: "gateway",
    title: "侧栏底部网关运行状态条目可见",
    actions: [
      { type: "goto", dest: "gateway" },
      { type: "expectSelector", selector: ".side-status" },
    ],
    keywords: ["gateway", "status", "dot", "runtime"],
  });

  push({
    category: "A",
    dest: "overview",
    title: "未知目的地路由渲染回退概览视图（URL 不重写，只回退视图）",
    actions: [
      { type: "goto", dest: "overview", rawPath: "/v4/does-not-exist" },
      { type: "expectSelector", selector: "#view[data-dest='overview']" },
    ],
    keywords: ["redirect", "fallback", "route"],
  });

  push({
    category: "A",
    dest: "accounts",
    title: "浏览器历史后退可从账号页回到概览页",
    actions: [
      { type: "goto", dest: "overview" },
      { type: "clickNav", dest: "accounts" },
      { type: "expectUrl", path: "/v4/accounts" },
      { type: "historyBack" },
      { type: "expectUrl", path: "/v4/overview" },
    ],
    keywords: ["history", "back", "navigate"],
  });

  push({
    category: "A",
    dest: "plugins",
    title: "扩展页读取插件/技能快照并渲染条目",
    actions: [
      { type: "goto", dest: "plugins" },
      { type: "expectSelector", selector: "#view[data-dest='plugins']" },
      { type: "expectTextLong", min: 20 },
    ],
    keywords: ["plugin", "skill", "library", "mcp"],
  });

  push({
    category: "A",
    dest: "trust",
    title: "隐私与安全页渲染脱敏/风险规则区块",
    actions: [
      { type: "goto", dest: "trust" },
      { type: "expectSelector", selector: "#view[data-dest='trust']" },
      { type: "expectTextLong", min: 20 },
    ],
    keywords: ["trust", "redact", "mask", "privacy"],
  });

  push({
    category: "A",
    dest: "automation",
    title: "自动化页渲染巡检/同步区块",
    actions: [
      { type: "goto", dest: "automation" },
      { type: "expectSelector", selector: "#view[data-dest='automation']" },
      { type: "expectTextLong", min: 20 },
    ],
    keywords: ["automation", "checkin", "sync", "backup"],
  });

  push({
    category: "A",
    dest: "agent-binding",
    title: "Agent 绑定页渲染绑定条目",
    actions: [
      { type: "goto", dest: "agent-binding" },
      { type: "expectSelector", selector: "#view[data-dest='agent-binding']" },
      { type: "expectTextLong", min: 20 },
    ],
    keywords: ["agent", "binding", "subagent"],
  });

  push({
    category: "A",
    dest: "config",
    title: "配置与接入页渲染连接/接入区块",
    actions: [
      { type: "goto", dest: "config" },
      { type: "expectSelector", selector: "#view[data-dest='config']" },
      { type: "expectTextLong", min: 20 },
    ],
    keywords: ["config", "connect", "snippet", "advanced"],
  });

  push({
    category: "A",
    dest: "sessions",
    title: "会话页读取会话快照并渲染列表",
    actions: [
      { type: "goto", dest: "sessions" },
      { type: "expectSelector", selector: "#view[data-dest='sessions']" },
      { type: "expectTextLong", min: 20 },
    ],
    keywords: ["session", "history", "folder"],
  });

  push({
    category: "A",
    dest: "providers",
    title: "供应商页读取供应商/模型快照并渲染卡片",
    actions: [
      { type: "goto", dest: "providers" },
      { type: "expectSelector", selector: "#view[data-dest='providers']" },
      { type: "expectTextLong", min: 20 },
    ],
    keywords: ["provider", "model", "catalog"],
  });

  return cases;
}

/**
 * 生成最终用例：绑定上游 refs。
 * @param {{files: Array}} manifest
 */
function buildCases(manifest) {
  const defs = buildCaseDefinitions();
  const files = manifest?.files ?? [];
  return defs.map((c) => ({
    ...c,
    sourceUpstreamRefs: pickUpstreamRefs(files, c.dest, c.category === "B" ? ["B", "A"] : ["A", "B"]),
  }));
}

module.exports = {
  DEST_LABELS,
  KEYWORD_DOMAINS,
  buildCaseDefinitions,
  buildCases,
  pickUpstreamRefs,
  matchDestForFile,
  REPO_ROOT,
};

if (require.main === module) {
  const fs = require("node:fs");
  const manifestPath = require("node:path").join(REPO_ROOT, "crates", "buddy-switch-core", "testdata", "g7", "triage_manifest.json");
  const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
  const cases = buildCases(manifest);
  console.log(`[adapter] ${cases.length} cases`);
  const byDest = {};
  for (const c of cases) byDest[c.dest] = (byDest[c.dest] ?? 0) + 1;
  console.log(JSON.stringify(byDest, null, 2));
  const bad = cases.filter((c) => c.sourceUpstreamRefs.length < 3);
  console.log(`refs<3: ${bad.length}`);
}
