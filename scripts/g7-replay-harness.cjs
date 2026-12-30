#!/usr/bin/env node
/**
 * G7.8 真实 Chromium + WebKit 双引擎回放 Harness（W8-B6，新建脚本，不改既有脚本/package.json）。
 *
 * 模式：
 *   node scripts/g7-replay-harness.cjs                  # 启双引擎实跑 + 生成等价映射
 *   node scripts/g7-replay-harness.cjs --verify-map-only # 不启浏览器，只核验 equivalence_map.json
 *   node scripts/g7-replay-harness.cjs --cases 10       # 调试：只跑前 N 条用例
 *
 * 真实浏览器：复用本机已缓存 Chromium / WebKit（不新增 npm 依赖）。
 * Vite 以 middlewareMode 进程内起服务，VITE_DEMO_MODE=1 走内置只读演示快照；
 * 结束后关闭 browser / context / vite / http server，不留孤儿进程。
 *
 * 产物（target/agent-coord/w8-g7/）：
 *   replay_results_chromium.json / replay_results_webkit.json / replay_summary.json
 * 产物（crates/buddy-switch-core/testdata/g7/）：
 *   equivalence_map.json / equivalence_summary.json
 */
"use strict";

const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const http = require("node:http");
const crypto = require("node:crypto");

const REPO_ROOT = path.resolve(__dirname, "..");
const OUT_DIR = path.join(REPO_ROOT, "target", "agent-coord", "w8-g7");
const SCREEN_DIR = path.join(OUT_DIR, "screenshots");
const LOG_DIR = path.join(OUT_DIR, "logs");
const G7_DIR = path.join(REPO_ROOT, "crates", "buddy-switch-core", "testdata", "g7");

const { buildCases } = require("./g7-page-adapter.cjs");

/* ------------------------------------------------------------------ */
/* Playwright 模块探测（不写 package.json）                              */
/* ------------------------------------------------------------------ */

function loadPlaywrightModule(specifier) {
  const playwright = require(specifier);
  let version = "unknown";
  try {
    const resolvedMain = require.resolve(specifier);
    version = require(path.join(path.dirname(resolvedMain), "package.json")).version;
  } catch {
    /* 版本仅用于日志 */
  }
  return { playwright, version };
}

function resolvePlaywright() {
  const candidates = [];
  if (process.env.PLAYWRIGHT_MODULE) candidates.push(process.env.PLAYWRIGHT_MODULE);
  candidates.push("D:/_02_Hermes/AgentX/node_modules/playwright");
  candidates.push("D:/_02_Hermes/AgentX/node_modules/playwright-core");
  const npxRoot = path.join(os.homedir(), "AppData", "Local", "npm-cache", "_npx");
  try {
    for (const dir of fs.readdirSync(npxRoot)) {
      candidates.push(path.join(npxRoot, dir, "node_modules", "playwright"));
    }
  } catch {
    /* 无 npx 缓存目录 */
  }
  candidates.push(path.join(REPO_ROOT, ".tmp-pcli", "node_modules", "playwright"));

  for (const c of candidates) {
    if (!c) continue;
    try {
      if (fs.existsSync(path.join(c, "package.json")) || c === "playwright" || c === "playwright-core") {
        return loadPlaywrightModule(c);
      }
    } catch {
      /* 试下一个 */
    }
  }
  try {
    return loadPlaywrightModule("playwright");
  } catch {
    throw new Error("未找到 playwright 模块（可用 PLAYWRIGHT_MODULE 指定本机缓存路径）。");
  }
}

/* ------------------------------------------------------------------ */
/* Vite middleware 进程内服务                                           */
/* ------------------------------------------------------------------ */

async function startViteServer() {
  process.env.VITE_DEMO_MODE = "1";
  const { createServer } = await import("vite");
  const vite = await createServer({
    root: REPO_ROOT,
    mode: "test",
    appType: "spa",
    logLevel: "warn",
    define: { "import.meta.env.VITE_DEMO_MODE": JSON.stringify("1") },
    server: { middlewareMode: true, host: "127.0.0.1" },
  });

  const server = http.createServer((req, res) => vite.middlewares(req, res));
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const address = server.address();
  const base = `http://127.0.0.1:${address.port}`;
  return { vite, server, base };
}

/* ------------------------------------------------------------------ */
/* 用例执行引擎                                                         */
/* ------------------------------------------------------------------ */

const DEFAULT_VIEWPORT = { width: 1280, height: 800 };

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

async function waitForSelector(page, selector, timeout = 10000) {
  await page.waitForSelector(selector, { state: "visible", timeout });
}

/** 轮询等待主内容文本达到 min 长度（lazy chunk 加载完成），最长 timeout ms。 */
async function waitForTextLong(page, min, timeout = 10_000) {
  const deadline = Date.now() + timeout;
  let last = 0;
  while (Date.now() < deadline) {
    last = await page.evaluate(() => (document.querySelector("#view")?.innerText || "").trim().length);
    if (last >= min) return last;
    await sleep(120);
  }
  return last;
}

async function executeActions(page, actions, base) {
  for (const action of actions) {
    switch (action.type) {
      case "goto": {
        const url = action.rawPath ? `${base}${action.rawPath}` : `${base}/v4/${action.dest}`;
        await page.goto(url, { waitUntil: "load", timeout: 30_000 });
        await waitForSelector(page, "#v4-app", 20_000);
        if (action.dest) {
          await page.waitForSelector(`#view[data-dest="${action.dest}"]`, { state: "visible", timeout: 10_000 });
          await page.locator(".v4-page-loading").waitFor({ state: "detached", timeout: 8_000 }).catch(() => {});
        }
        break;
      }
      case "clickNav": {
        const sel = `.nav-item[data-act="nav|${action.dest}"]`;
        await waitForSelector(page, sel);
        await page.click(sel);
        await page.waitForSelector(`#view[data-dest="${action.dest}"]`, { state: "visible", timeout: 10_000 });
        await page.locator(".v4-page-loading").waitFor({ state: "detached", timeout: 8_000 }).catch(() => {});
        break;
      }
      case "clickAct": {
        const sel = `[data-act="${action.act}"]`;
        await waitForSelector(page, sel);
        await page.click(sel);
        await sleep(150);
        break;
      }
      case "expectUrl": {
        const pathname = await page.evaluate(() => location.pathname);
        if (pathname !== action.path) {
          throw new Error(`URL pathname 期望 ${action.path}，实际 ${pathname}`);
        }
        break;
      }
      case "expectTextLong": {
        const len = await waitForTextLong(page, action.min, 10_000);
        if (len < action.min) {
          throw new Error(`主内容文本长度 ${len} < ${action.min}`);
        }
        break;
      }
      case "expectSelector": {
        await waitForSelector(page, action.selector, 10_000);
        break;
      }
      case "expectHidden": {
        const count = await page.locator(action.selector).count();
        if (count > 0) {
          const visible = await page.locator(action.selector).first().isVisible().catch(() => false);
          if (visible) throw new Error(`期望隐藏/卸载的元素仍可见：${action.selector}`);
        }
        break;
      }
      case "themeToggleCheck": {
        const readDark = () =>
          page.evaluate(() => /\bdark\b/.test(document.getElementById("v4-app")?.className || ""));
        const initial = await readDark();
        await page.click('[data-act="toggle-theme"]');
        await sleep(150);
        const flipped = await readDark();
        if (flipped === initial) throw new Error(`主题未翻转：initial=${initial} flipped=${flipped}`);
        await page.click('[data-act="toggle-theme"]');
        await sleep(150);
        const restored = await readDark();
        if (restored !== initial) throw new Error(`主题未复原：restored=${restored} initial=${initial}`);
        break;
      }
      case "expectTheme": {
        const cls = await page.evaluate(() => document.getElementById("v4-app")?.className || "");
        const hasDark = /\bdark\b/.test(cls);
        if (hasDark !== action.dark) {
          throw new Error(`主题期望 dark=${action.dark}，实际 class="${cls}"`);
        }
        break;
      }
      case "expectNoHScroll": {
        const overflow = await page.evaluate(() => {
          const doc = document.documentElement;
          return { scrollWidth: doc.scrollWidth, clientWidth: doc.clientWidth };
        });
        if (overflow.scrollWidth > overflow.clientWidth + 8) {
          throw new Error(`横向破版：scrollWidth=${overflow.scrollWidth} clientWidth=${overflow.clientWidth}`);
        }
        break;
      }
      case "pressEscape": {
        await page.keyboard.press("Escape");
        await sleep(150);
        break;
      }
      case "expectDrawerTextLong": {
        const len = await page.evaluate(() => {
          const d = document.querySelector(".drawer-body") || document.querySelector(".drawer");
          return (d?.innerText || "").trim().length;
        });
        if (len < action.min) throw new Error(`抽屉文本长度 ${len} < ${action.min}`);
        break;
      }
      case "expectCount": {
        const count = await page.locator(action.selector).count();
        if (count < action.min) {
          throw new Error(`选择器 ${action.selector} 数量 ${count} < ${action.min}`);
        }
        break;
      }
      case "historyBack": {
        await page.goBack({ waitUntil: "load", timeout: 15_000 });
        break;
      }
      default:
        throw new Error(`未知动作类型：${action.type}`);
    }
  }
}

async function runEngine(playwright, engine, cases, base, options) {
  const launcher = engine === "webkit" ? playwright.webkit : playwright.chromium;
  const browser = await launcher.launch({ headless: true });
  const engineVersion = browser.version();
  const context = await browser.newContext({
    viewport: DEFAULT_VIEWPORT,
    locale: "zh-CN",
    colorScheme: "light",
  });
  const page = await context.newPage();
  const pageErrors = [];
  page.on("pageerror", (err) => pageErrors.push(String(err && err.message ? err.message : err)));
  // 演示模式（VITE_DEMO_MODE=1）走内置只读演示快照，不发后端请求；不挂任何路由拦截，
  // 避免 Playwright 路由匹配误伤 Vite 模块脚本。

  // 预热：让 Vite 冷编译 / lazy chunk 完成，避免首用例被冷启动编译耗时误判为失败。
  await page.goto(`${base}/v4/overview`, { waitUntil: "load", timeout: 30_000 });
  await page.waitForSelector("#v4-app", { timeout: 20_000 });
  await page.locator("#view").waitFor({ state: "attached", timeout: 10_000 }).catch(() => {});

  const results = [];
  for (const c of cases) {
    const started = Date.now();
    const record = {
      id: c.id,
      engine,
      category: c.category,
      dest: c.dest,
      title: c.title,
      sourceUpstreamRefs: c.sourceUpstreamRefs,
      status: "passed",
      durationMs: 0,
      error: null,
      screenshot: null,
      viewport: c.viewport || DEFAULT_VIEWPORT,
    };
    try {
      if (c.viewport) await page.setViewportSize(c.viewport);
      else await page.setViewportSize(DEFAULT_VIEWPORT);
      await executeActions(page, c.actions, base);
      record.pageErrors = pageErrors.slice();
    } catch (err) {
      record.status = "failed";
      record.error = String(err && err.message ? err.message : err).split("\n")[0];
      try {
        const shot = path.join(SCREEN_DIR, `${engine}-${c.id}.png`);
        await page.screenshot({ path: shot, fullPage: true });
        record.screenshot = path.relative(REPO_ROOT, shot);
      } catch (shotErr) {
        record.error = `${record.error}（截图失败：${shotErr.message}）`;
      }
    } finally {
      record.durationMs = Date.now() - started;
    }
    results.push(record);
    console.log(`[${engine}] ${record.status === "passed" ? "PASS" : "FAIL"} ${c.id} ${c.title}${record.error ? ` — ${record.error}` : ""}`);
  }

  await context.close().catch(() => {});
  await browser.close().catch(() => {});

  const passed = results.filter((r) => r.status === "passed").length;
  const failed = results.length - passed;
  return {
    engine,
    engineVersion,
    launchedWith: "playwright-default-cache",
    total: results.length,
    passed,
    failed,
    passRate: results.length ? Number((passed / results.length).toFixed(4)) : 0,
    results,
  };
}

/* ------------------------------------------------------------------ */
/* 等价测试链接映射                                                      */
/* ------------------------------------------------------------------ */

const RUST_ROOTS = [
  path.join(REPO_ROOT, "crates", "buddy-switch-core", "src", "modules"),
  path.join(REPO_ROOT, "crates", "buddy-switch-gateway", "src"),
  path.join(REPO_ROOT, "crates", "buddy-switch-server", "src"),
];
const TS_ROOT = path.join(REPO_ROOT, "src");

/** 上游关键词域 → 仓内 Rust 模块目录名 / TS 测试文件名前缀规则表。 */
const DOMAIN_RULES = [
  {
    domain: "skills_library",
    keys: ["skill", "skills", "library", "mcp", "hook", "hooks", "rtk", "instruction", "memory", "market", "tool"],
    rustModules: ["fusion_skills_pull", "fusion_agent_pluginrt", "fusion_memory", "fusion_library_sec_data", "plugins", "plugin_host", "plugins"],
    tsPrefix: ["skill", "library", "mcp", "plugin", "memory", "instruction"],
  },
  {
    domain: "usage_ledger",
    keys: ["usage", "quota", "ledger", "balance", "cap", "credit", "credits", "wallet", "pack", "ttft", "curve", "trend", "heatmap", "recap"],
    rustModules: ["fusion_ledger_honesty", "fusion_aggregate_catalog", "fusion_mode_stack", "fusion_ledger_api"],
    tsPrefix: ["usage", "quota", "ledger", "credit", "trae-usage", "trae-usage-charts"],
  },
  {
    domain: "gateway_keys",
    keys: ["gateway", "key", "keys", "pool", "proxy", "relay", "mtls", "tls", "cors", "allow", "caller", "keychain", "outbound"],
    rustModules: ["fusion_proxy_hardening", "fusion_routing_netproxy", "fusion_supply_auth", "fusion_security_closeout", "sources", "pool", "outbound", "middleware", "fusion_key_portal", "fusion_ledger_api"],
    tsPrefix: ["gateway", "proxy", "key", "pool", "remote"],
  },
  {
    domain: "routing_rules",
    keys: ["routing", "route", "routes", "decide", "decider", "rule", "group", "groups", "strategy", "fallback", "affinity", "seats", "classifier"],
    rustModules: ["fusion_route_events", "fusion_mode_stack", "routes", "model_route", "routing_rules", "model_fallback"],
    tsPrefix: ["routing", "route", "rule", "group", "strategy"],
  },
  {
    domain: "provider_models",
    keys: ["provider", "providers", "model", "models", "catalog", "artifact", "artifacts", "image", "images", "vision", "video", "endpoint", "price", "tier", "maker", "schema"],
    rustModules: ["fusion_provider_schema", "fusion_aggregate_catalog", "model_capability", "model_binding", "model_probe", "provider_policy"],
    tsPrefix: ["provider", "model", "catalog", "price", "artifact", "image"],
  },
  {
    domain: "accounts",
    keys: ["account", "accounts", "card", "eye", "alias", "discovery", "plan", "token", "signin"],
    rustModules: ["auth_center", "qoder", "trae", "session"],
    tsPrefix: ["account", "qoder-account", "trae-account", "account-card"],
  },
  {
    domain: "sessions",
    keys: ["session", "sessions", "conversation", "history", "folder"],
    rustModules: ["session", "fusion_txn_recovery"],
    tsPrefix: ["session", "conversation"],
  },
  {
    domain: "sync_backup",
    keys: ["sync", "backup", "checkin", "automation", "notify", "alert", "telemetry", "warm", "keep-awake"],
    rustModules: ["fusion_cloud_sync", "fusion_backup_restore", "fusion_backup_sec_data", "fusion_observability"],
    tsPrefix: ["sync", "backup", "checkin", "alert", "telemetry"],
  },
  {
    domain: "trust_privacy",
    keys: ["trust", "redact", "mask", "masking", "privacy", "security", "risk", "exemption", "unmasked"],
    rustModules: ["fusion_security_closeout", "fusion_library_sec_data", "fusion_scope_gate", "privacy_mask"],
    tsPrefix: ["mask", "redact", "privacy", "risk", "trust"],
  },
  {
    domain: "config_settings",
    keys: ["config", "settings", "setting", "env", "advanced", "snippet", "connection", "connect", "deep-link", "deeplink"],
    rustModules: ["fusion_cfg_env", "fusion_config_io", "fusion_cfg_txn", "fusion_deeplink_data"],
    tsPrefix: ["config", "setting", "env", "preference", "scope"],
  },
  {
    domain: "i18n_appshell",
    keys: ["theme", "appearance", "look", "language", "i18n", "shortcut", "about", "update", "version", "tray", "window", "shell"],
    rustModules: ["fusion_i18n_data", "fusion_desktop_shell", "fusion_release_crypto"],
    tsPrefix: ["theme", "i18n", "appearance", "setting", "version", "update"],
  },
  {
    domain: "agent_binding",
    keys: ["agent", "agents", "agy", "codex", "claude", "kimi", "dsh", "opencode", "omp", "copilot", "qoder", "trae", "subagent", "binding", "desktop", "remote"],
    rustModules: ["agent_wiring", "fusion_profiles", "plugin_host"],
    tsPrefix: ["agent", "wiring", "binding", "trae", "qoder"],
  },
  {
    domain: "wire_proto",
    keys: ["compress", "wire", "telemetry", "observability", "delta", "proto", "translate", "protocol", "dsh", "infinitary"],
    rustModules: ["fusion_wire_compression", "fusion_observability", "fusion_delta_patch", "fusion_proto_translate"],
    tsPrefix: ["proto", "compress", "observ", "translate"],
  },
];

function walkFiles(root, extFilter) {
  const out = [];
  if (!fs.existsSync(root)) return out;
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const abs = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(abs);
      else if (extFilter(entry.name)) out.push(abs);
    }
  };
  walk(root);
  return out;
}

function buildRustIndex() {
  const index = []; // { file, testName, module, dir }
  const re = /#\[(?:tokio::)?test\][\s\S]{0,200}?\bfn\s+([a-zA-Z0-9_]+)\s*\(/g;
  for (const root of RUST_ROOTS) {
    const rsFiles = walkFiles(root, (n) => n.endsWith(".rs"));
    for (const file of rsFiles) {
      const text = fs.readFileSync(file, "utf8");
      const rel = path.relative(REPO_ROOT, file).replace(/\\/g, "/");
      const segs = rel.split("/");
      const module = segs.filter((s) => s.startsWith("fusion_") || ["qoder", "trae", "session", "auth_center", "plugins", "plugin_host"].includes(s))[0] || "";
      const dir = segs[segs.length - 2] || "";
      let m;
      while ((m = re.exec(text)) !== null) {
        index.push({ file: rel, testName: m[1], module, dir });
      }
    }
  }
  return index;
}

function buildTsIndex() {
  const index = [];
  const files = walkFiles(TS_ROOT, (n) => n.endsWith(".test.ts") || n.endsWith(".test.tsx"));
  const re = /(?:it|test)\(\s*["'`]([^"'`]{1,120})["'`]/g;
  for (const file of files) {
    const text = fs.readFileSync(file, "utf8");
    let m;
    while ((m = re.exec(text)) !== null) {
      index.push({ file: path.relative(REPO_ROOT, file).replace(/\\/g, "/"), testName: m[1] });
    }
  }
  return index;
}

const STOP_TOKENS = new Set([
  "test", "cjs", "the", "and", "for", "with", "one", "own", "new", "that", "this",
  "from", "into", "without", "about", "per", "via", "may", "can", "all", "any",
  "not", "none", "more", "most", "set", "get", "use", "used", "using", "page",
  "pages", "gui", "top", "off", "out", "old", "latest", "own", "own", "line",
]);

function tokensOf(text) {
  return String(text || "")
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter((t) => t.length >= 3 && !STOP_TOKENS.has(t));
}

function domainForFile(relPath, titles) {
  const tokens = new Set(tokensOf([relPath, ...(titles || [])].join(" ")));
  for (const rule of DOMAIN_RULES) {
    const hitKeys = rule.keys.filter((k) => tokens.has(k));
    if (hitKeys.length > 0) return { rule, hitKeys };
  }
  return null;
}

function scoreCandidate(upstreamTokens, candidateName, candidateFile) {
  const nameTokens = new Set(tokensOf(candidateName));
  const fileTokens = new Set(tokensOf(candidateFile));
  let score = 0;
  for (const t of upstreamTokens) {
    if (nameTokens.has(t)) score += 2;
    if (fileTokens.has(t)) score += 1;
  }
  return score;
}

function verifyRustLink(file, testName) {
  const abs = path.join(REPO_ROOT, file);
  if (!fs.existsSync(abs)) return false;
  const text = fs.readFileSync(abs, "utf8");
  return text.includes(`fn ${testName}(`);
}

function verifyTsLink(file, testName) {
  const abs = path.join(REPO_ROOT, file);
  if (!fs.existsSync(abs)) return false;
  const text = fs.readFileSync(abs, "utf8");
  return text.includes(`"${testName}"`) || text.includes(`'${testName}'`);
}

function buildEquivalenceMap(manifest, replayResults) {
  const rustIndex = buildRustIndex();
  const tsIndex = buildTsIndex();

  // 回放用例索引（按上游 refs 关联）
  const caseByRef = new Map();
  for (const engineResults of replayResults) {
    for (const r of engineResults.results) {
      for (const ref of r.sourceUpstreamRefs) {
        if (!caseByRef.has(ref)) caseByRef.set(ref, {});
        caseByRef.get(ref)[engineResults.engine] = r.status;
      }
    }
  }

  const map = [];
  for (const f of manifest.files) {
    if (f.category === "C") continue; // 内部耦合测试不做等价直连，需在本仓重写
    const upstreamTokens = tokensOf([f.relPath, ...(f.testTitles || [])].join(" "));
    const hit = domainForFile(f.relPath, f.testTitles || []);
    const rule = hit ? hit.rule : null;
    const links = [];
    const matchedKeywords = new Set();

    if (rule) {
      // Rust：同域内按测试函数名/路径与上游 token 重叠打分，要求 ≥1 个真实共享 token。
      const rustScored = rustIndex
        .filter((r) => rule.rustModules.includes(r.module) || rule.rustModules.includes(r.dir))
        .map((r) => ({ r, score: scoreCandidate(upstreamTokens, r.testName, r.file) }))
        .filter((x) => x.score >= 1)
        .sort((a, b) => b.score - a.score)
        .slice(0, 2);
      for (const { r } of rustScored) {
        if (verifyRustLink(r.file, r.testName)) {
          links.push({ kind: "existing_rust_test", path: r.file, testName: r.testName });
          for (const t of tokensOf(r.testName)) if (upstreamTokens.includes(t)) matchedKeywords.add(t);
        }
      }
      // TS：文件名前缀域内按标题 token 重叠打分。
      const tsScored = tsIndex
        .filter((t) => rule.tsPrefix.some((p) => path.basename(t.file).toLowerCase().includes(p)))
        .map((t) => ({ t, score: scoreCandidate(upstreamTokens, t.testName, t.file) }))
        .filter((x) => x.score >= 1)
        .sort((a, b) => b.score - a.score)
        .slice(0, 1);
      for (const { t } of tsScored) {
        if (verifyTsLink(t.file, t.testName)) {
          links.push({ kind: "existing_ts_test", path: t.file, testName: t.testName });
        }
      }
    }

    // 回放用例链接（真实跑出来的 case）
    const replay = caseByRef.get(f.relPath);
    if (replay) {
      const caseEntry = replayResults.flatMap((e) => e.results).find((r) => r.sourceUpstreamRefs.includes(f.relPath));
      if (caseEntry) {
        const bothPass = replay.chromium === "passed" && replay.webkit === "passed";
        const link = {
          kind: "playwright_case",
          caseId: caseEntry.id,
          engines: ["chromium", "webkit"],
          statusChromium: replay.chromium ?? "unknown",
          statusWebkit: replay.webkit ?? "unknown",
        };
        if (bothPass) link.mechanism = "browser_replay_case";
        links.push(link);
      }
    }

    if (links.length > 0) {
      map.push({
        upstreamFile: f.relPath,
        category: f.category,
        mechanism: links.some((l) => l.kind === "playwright_case") ? "browser_replay_case" : links[0].kind,
        links,
        matchKeywords: [...matchedKeywords].slice(0, 6),
        note: rule ? `关键词域：${rule.domain}` : "无强关键词域，仅关联回放用例",
      });
    }
  }

  const verifiedLinkCount = map.reduce((acc, e) => acc + e.links.length, 0);
  const byMechanism = {};
  for (const e of map) {
    byMechanism[e.mechanism] = (byMechanism[e.mechanism] ?? 0) + 1;
  }
  const summary = {
    upstreamSha: "1161d7fa77716470b9113980abd2404f0cfa0b2b",
    totalFiles: manifest.files.length,
    mappedCount: map.length,
    unmappedCount: manifest.files.length - map.length,
    verifiedLinkCount,
    byMechanism,
    note: "existing_rust_test / existing_ts_test 链接均经磁盘存在性 + 函数/标题字符串核验；playwright_case 链接来自本次双引擎实跑结果。",
  };
  return { map, summary };
}

function verifyMapOnDisk(mapPath) {
  if (!fs.existsSync(mapPath)) return [`equivalence_map.json 不存在：${mapPath}`];
  const doc = JSON.parse(fs.readFileSync(mapPath, "utf8"));
  const problems = [];
  for (const entry of doc.equivalence || doc.map || []) {
    for (const link of entry.links || []) {
      if (link.kind === "existing_rust_test") {
        if (!fs.existsSync(path.join(REPO_ROOT, link.path))) {
          problems.push(`Rust 文件不存在：${link.path}`);
          continue;
        }
        const text = fs.readFileSync(path.join(REPO_ROOT, link.path), "utf8");
        if (!text.includes(`fn ${link.testName}(`)) problems.push(`Rust 测试函数缺失：${link.path} :: ${link.testName}`);
      } else if (link.kind === "existing_ts_test") {
        if (!fs.existsSync(path.join(REPO_ROOT, link.path))) {
          problems.push(`TS 文件不存在：${link.path}`);
          continue;
        }
        const text = fs.readFileSync(path.join(REPO_ROOT, link.path), "utf8");
        if (!text.includes(`"${link.testName}"`) && !text.includes(`'${link.testName}'`)) {
          problems.push(`TS 测试标题缺失：${link.path} :: ${link.testName}`);
        }
      }
    }
  }
  return problems;
}

/* ------------------------------------------------------------------ */
/* 主流程                                                              */
/* ------------------------------------------------------------------ */

function readManifest() {
  const p = path.join(G7_DIR, "triage_manifest.json");
  return JSON.parse(fs.readFileSync(p, "utf8"));
}

async function main() {
  const args = process.argv.slice(2);
  const verifyOnly = args.includes("--verify-map-only");
  const casesCap = args.includes("--cases") ? Number(args[args.indexOf("--cases") + 1]) : Infinity;

  fs.mkdirSync(OUT_DIR, { recursive: true });
  fs.mkdirSync(SCREEN_DIR, { recursive: true });
  fs.mkdirSync(LOG_DIR, { recursive: true });

  const mapPath = path.join(G7_DIR, "equivalence_map.json");
  if (verifyOnly) {
    const problems = verifyMapOnDisk(mapPath);
    if (problems.length > 0) {
      console.error(`[G7.8] 映射核验失败，${problems.length} 处：`);
      for (const p of problems.slice(0, 20)) console.error(`  - ${p}`);
      process.exit(1);
    }
    console.log("OK equivalence map verified（磁盘存在性 + 测试函数/标题均核验通过）");
    process.exit(0);
  }

  const manifest = readManifest();
  let cases = buildCases(manifest);
  if (Number.isFinite(casesCap)) cases = cases.slice(0, casesCap);

  const { playwright, version: pwVersion } = resolvePlaywright();
  console.log(`[G7.8] playwright ${pwVersion}，用例数 ${cases.length}（×2 引擎）`);

  const { vite, server, base } = await startViteServer();
  console.log(`[G7.8] Vite middleware：${base}`);

  const replayResults = [];
  try {
    for (const engine of ["chromium", "webkit"]) {
      const res = await runEngine(playwright, engine, cases, base, {});
      replayResults.push(res);
      const outPath = path.join(OUT_DIR, `replay_results_${engine}.json`);
      fs.writeFileSync(outPath, JSON.stringify(res, null, 2) + "\n", "utf8");
      console.log(`[G7.8] ${engine}: ${res.passed}/${res.total} passed（fail=${res.failed}）version=${res.engineVersion}`);
    }
  } finally {
    await vite.close().catch(() => {});
    await new Promise((r) => server.close(r));
  }

  const summary = {
    upstreamSha: "1161d7fa77716470b9113980abd2404f0cfa0b2b",
    playwrightVersion: pwVersion,
    engines: replayResults.map((r) => ({
      engine: r.engine,
      engineVersion: r.engineVersion,
      total: r.total,
      passed: r.passed,
      failed: r.failed,
      passRate: r.passRate,
    })),
    totalExecutions: replayResults.reduce((a, r) => a + r.total, 0),
    totalPassed: replayResults.reduce((a, r) => a + r.passed, 0),
    totalFailed: replayResults.reduce((a, r) => a + r.failed, 0),
  };
  fs.writeFileSync(path.join(OUT_DIR, "replay_summary.json"), JSON.stringify(summary, null, 2) + "\n", "utf8");

  // 等价映射
  const { map, summary: mapSummary } = buildEquivalenceMap(manifest, replayResults);
  fs.writeFileSync(path.join(G7_DIR, "equivalence_map.json"), JSON.stringify({ equivalence: map }, null, 2) + "\n", "utf8");
  fs.writeFileSync(path.join(G7_DIR, "equivalence_summary.json"), JSON.stringify(mapSummary, null, 2) + "\n", "utf8");
  console.log(`[G7.8] 等价映射：${mapSummary.mappedCount} 上游文件，${mapSummary.verifiedLinkCount} 条核验链接`);

  const anyFailed = summary.totalFailed > 0;
  process.exit(anyFailed ? 1 : 0);
}

main().catch((err) => {
  console.error(`[G7.8] 运行失败：${err && err.stack ? err.stack : err}`);
  process.exit(2);
});
