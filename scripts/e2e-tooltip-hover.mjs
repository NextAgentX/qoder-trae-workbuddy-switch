#!/usr/bin/env node
/**
 * WS-18 Qoder 临期徽章 Tooltip 真实浏览器回归。
 *
 * ## 为什么是独立脚本而不是 vitest
 * jsdom 无布局：Radix hoverable Tooltip 的 grace-area 多边形（getBoundingClientRect +
 * document pointermove 命中判定）与真实指针移动无法在 jsdom 里完整闭合。jsdom 侧已用
 * 「桩矩形 + 合成原生事件」覆盖接线（见
 * src/components/qoder/__tests__/qoder-account-card-more-menu.test.tsx 的
 * 「hover 移出：桩布局后按 Radix grace-area 序列…」用例）。本脚本用**真实 Chromium +
 * 真实鼠标事件**验证用户可感知行为：
 *
 *   1. 真实鼠标悬浮临期徽章 → tooltip 出现且可见文本含「按到期时间分批」；
 *   2. 真实鼠标移到远处（远离 trigger 与 tooltip）→ tooltip 关闭并从 DOM 卸载
 *      （走 Radix 真实 grace-area 逻辑）；
 *   3. tooltip 位于徽章上方（boundingBox 断言，允许 8px 容差，sideOffset=4）；
 *   4. tooltip 带进入动画类（animate-in / data-[side=top]:slide-in-from-bottom-2）
 *      且 data-state 为打开态。
 *
 * ## 怎么跑
 *
 * ```bash
 * node scripts/e2e-tooltip-hover.mjs
 * ```
 *
 * 可选环境变量：
 * - `PLAYWRIGHT_MODULE`：playwright 模块路径。默认自动探测：
 *   本机 `%LOCALAPPDATA%\npm-cache\_npx\*\node_modules\playwright` →
 *   仓库 `.tmp-pcli/node_modules/playwright` → 裸 `require("playwright")`。
 * - `PLAYWRIGHT_CHROMIUM_EXECUTABLE`：浏览器可执行文件路径。默认按平台自动探测
 *   Playwright 缓存（Windows `%LOCALAPPDATA%\ms-playwright\chromium-<rev>\chrome-win64\chrome.exe`、
 *   Linux `~/.cache/ms-playwright/chromium-<rev>/chrome-linux/chrome`（尊重 `XDG_CACHE_HOME`）、
 *   macOS `~/Library/Caches/ms-playwright/chromium-<rev>/chrome-mac/.../Chromium`），
 *   Windows 另探测本机 Microsoft Edge；都没有则交给 playwright 自带 registry
 *   （可能需要 `npx playwright install chromium`）。
 * - `E2E_PORT`：harness HTTP 端口，默认 0（系统分配空闲端口）。
 * - `E2E_HEADED=1`：有头模式（调试用，默认无头）。
 *
 * 依赖策略（与 scripts/gen-readme-shots.mjs 一致）：**不**把 playwright 写进
 * package.json 的 dependencies/devDependencies，复用本机已有缓存模块。缺失 playwright
 * 或浏览器时打印明确错误并以 exit code 2 退出，不静默跳过。
 *
 * ## harness 与清理
 *
 * 用 Vite `createServer({ server: { middlewareMode: true }, appType: "custom" })` +
 * 内存虚拟入口 `/__e2e__/main.ts`（挂载真实 `QoderAccountCard` + `TooltipProvider`，
 * 数据为内联夹具；入口用 createElement 避免虚拟模块 JSX 转换问题），**不落盘任何
 * harness 文件**；结束后关闭 HTTP server、Vite dev server 与浏览器进程。
 */

import { createRequire } from "node:module";
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import os from "node:os";

const require = createRequire(import.meta.url);

const REPO_ROOT = process.cwd();
const HARNESS_PATH = "/__e2e__/";
const ENTRY_URL = "/__e2e__/main.ts";
// 虚拟入口用 .ts 后缀且源码不写 JSX（React.createElement），规避虚拟 id 不被
// @vitejs/plugin-react 转换的问题；它 import 的真实 .tsx 组件仍由 Vite 正常转换。
const VIRTUAL_ID = "\0__e2e__/main.ts";

/* ------------------------------------------------------------------ */
/* 依赖探测：playwright 模块                                            */
/* ------------------------------------------------------------------ */

function loadPlaywrightModule(specifier) {
  const playwright = require(specifier);
  let version = "unknown";
  try {
    // require.resolve 拿到入口文件，package.json 与其同目录（包根）。
    const resolvedMain = require.resolve(specifier);
    version = require(path.join(path.dirname(resolvedMain), "package.json")).version;
  } catch {
    /* 版本仅用于日志，失败不影响运行 */
  }
  return { playwright, version };
}

function resolvePlaywright() {
  if (process.env.PLAYWRIGHT_MODULE) {
    const p = process.env.PLAYWRIGHT_MODULE;
    if (!fs.existsSync(p)) {
      throw new Error(`PLAYWRIGHT_MODULE 指向的路径不存在：${p}`);
    }
    try {
      return loadPlaywrightModule(p);
    } catch (err) {
      throw new Error(`加载 PLAYWRIGHT_MODULE=${p} 失败：${err.message}`);
    }
  }

  const candidates = [];
  const npxRoot = path.join(os.homedir(), "AppData", "Local", "npm-cache", "_npx");
  try {
    for (const dir of fs.readdirSync(npxRoot)) {
      candidates.push(path.join(npxRoot, dir, "node_modules", "playwright"));
    }
  } catch {
    /* npx 缓存目录不存在时忽略 */
  }
  candidates.push(path.join(REPO_ROOT, ".tmp-pcli", "node_modules", "playwright"));

  for (const candidate of candidates) {
    if (fs.existsSync(path.join(candidate, "package.json"))) {
      try {
        return loadPlaywrightModule(candidate);
      } catch (err) {
        console.warn(`⚠️  加载 playwright 失败：${candidate} —— ${err.message.split("\n")[0]}`);
      }
    }
  }

  try {
    return loadPlaywrightModule("playwright");
  } catch {
    /* 落到明确报错 */
  }

  throw new Error(
    [
      "未找到 playwright 模块（本脚本不把 playwright 写入 package.json）。",
      "请任选一种方式：",
      "  1) 设置 PLAYWRIGHT_MODULE 指向本机缓存，例如：",
      "     $env:PLAYWRIGHT_MODULE=\"C:\\Users\\Jackey\\AppData\\Local\\npm-cache\\_npx\\e41f203b7505f1fb\\node_modules\\playwright\"",
      "  2) 临时安装（不污染 package.json）：",
      "     npm install --no-save --prefix .tmp-pcli playwright",
      "  3) CI / Linux：仓库根目录 `npm install --no-save playwright` 后裸 require(\"playwright\")",
      "     即可从 scripts/ 向上解析到 node_modules；浏览器用 `npx playwright install --with-deps chromium`。",
    ].join("\n"),
  );
}

/* ------------------------------------------------------------------ */
/* 依赖探测：浏览器可执行文件                                            */
/* ------------------------------------------------------------------ */

/** Playwright 浏览器缓存根目录（按平台；与 `npx playwright install` 默认位置一致）。 */
function playwrightCacheRoots() {
  if (process.platform === "win32") {
    return [path.join(os.homedir(), "AppData", "Local", "ms-playwright")];
  }
  if (process.platform === "darwin") {
    return [path.join(os.homedir(), "Library", "Caches", "ms-playwright")];
  }
  // Linux：尊重 XDG_CACHE_HOME，缺省 ~/.cache（CI ubuntu runner 即此布局）。
  return [
    process.env.XDG_CACHE_HOME
      ? path.join(process.env.XDG_CACHE_HOME, "ms-playwright")
      : path.join(os.homedir(), ".cache", "ms-playwright"),
  ];
}

/** 各平台 chromium-<rev> 目录内的可执行文件相对路径（兼容新旧目录布局）。 */
function chromiumRelativeExes() {
  if (process.platform === "win32") {
    return [path.join("chrome-win64", "chrome.exe"), path.join("chrome-win", "chrome.exe")];
  }
  if (process.platform === "darwin") {
    return [path.join("chrome-mac", "Chromium.app", "Contents", "MacOS", "Chromium")];
  }
  return [path.join("chrome-linux", "chrome")];
}

function resolveExecutable() {
  if (process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE) {
    const p = process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE;
    if (!fs.existsSync(p)) {
      throw new Error(`PLAYWRIGHT_CHROMIUM_EXECUTABLE 指向的文件不存在：${p}`);
    }
    return p;
  }

  // 优先 chromium-<rev>/<平台可执行文件>（目录名排序取版本最高）。
  const relExes = chromiumRelativeExes();
  const chromiumExes = playwrightCacheRoots()
    .flatMap((root) => {
      let entries = [];
      try {
        entries = fs.readdirSync(root);
      } catch {
        return []; // 无缓存目录
      }
      return entries
        .filter((name) => /^chromium-\d+$/.test(name))
        .sort()
        .reverse()
        .flatMap((name) => relExes.map((rel) => path.join(root, name, rel)));
    })
    .filter((p) => fs.existsSync(p));
  if (chromiumExes[0]) return chromiumExes[0];

  // 本机 Edge（仅 Windows；Chromium 内核，playwright 可直接以 executablePath 驱动）。
  if (process.platform === "win32") {
    const edgeCandidates = [
      "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
      "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe",
    ];
    for (const p of edgeCandidates) {
      if (fs.existsSync(p)) return p;
    }
  }

  // 交给 playwright 自带 registry（可能需要 npx playwright install chromium）。
  return undefined;
}

async function launchBrowser(playwright, executablePath) {
  const headless = process.env.E2E_HEADED !== "1";
  const attempts = [];
  if (executablePath) attempts.push({ headless, executablePath });
  attempts.push({ headless }); // playwright 默认 registry

  let lastError;
  for (const opts of attempts) {
    try {
      const browser = await playwright.chromium.launch(opts);
      return { browser, launchedWith: opts.executablePath ?? "playwright-default" };
    } catch (err) {
      lastError = err;
      console.warn(`⚠️  浏览器启动失败（${opts.executablePath ?? "playwright 默认"}）：${String(err.message).split("\n")[0]}`);
    }
  }

  // 最后兜底：playwright 内置 channel=msedge（若本机装了 Edge）。
  try {
    const browser = await playwright.chromium.launch({ headless, channel: "msedge" });
    return { browser, launchedWith: "channel=msedge" };
  } catch (err) {
    lastError = err;
  }

  throw new Error(
    [
      "所有浏览器启动方式均失败。",
      "请执行 `npx playwright install chromium` 安装浏览器，或设置 PLAYWRIGHT_CHROMIUM_EXECUTABLE",
      "指向本机 chrome.exe / msedge.exe。最后错误：" + String(lastError?.message ?? lastError).split("\n")[0],
    ].join("\n"),
  );
}

/* ------------------------------------------------------------------ */
/* 虚拟 harness：内存 HTML + TSX 入口（不落盘）                          */
/* ------------------------------------------------------------------ */

const HARNESS_HTML = `<!doctype html>
<html lang="zh-CN">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>WS-18 Qoder Tooltip Harness</title>
  </head>
  <body style="margin:0;background:#ffffff;">
    <div id="root"></div>
    <script type="module" src="${ENTRY_URL}"></script>
  </body>
</html>
`;

// 挂载真实 QoderAccountCard（含真实 Tooltip 接线），数据为内联夹具；
// 不经过正式入口 / 不改生产代码。源码刻意不写 JSX（虚拟模块不走 react 插件转换）。
const ENTRY_SOURCE = `import React from "react";
import { createRoot } from "react-dom/client";
import "@/index.css";
import { TooltipProvider } from "@/components/ui/tooltip";
import { QoderAccountCard } from "@/components/qoder/qoder-account-card";

const h = React.createElement;

const account = {
  uid: "q-1",
  name: "qoder-user",
  nickname: null,
  domain: "qoder.com",
  region: "cn",
  source: "pat",
  remark: null,
  group: null,
  expiresAt: null,
  hasAccessToken: true,
  hasRefreshToken: true,
  hasPersonalToken: false,
  accessTokenMasked: "tok****1234",
  credential: { access: "a", refresh: "r", pat: true, unrecognized: false },
  credentialSummary: "PAT 凭据",
  hasCredential: true,
  domainMismatch: false,
  addedAt: null,
  updatedAt: null,
};

const packs = {
  available: true,
  packs: [
    {
      group: "g-1",
      source: "PLAN",
      limit: 100,
      used: 10,
      remaining: 90,
      usagePercentage: 90,
      isActive: true,
      expiresAtMs: Date.now() + 3 * 24 * 60 * 60 * 1000,
    },
  ],
};

function Harness() {
  return h(
    "div",
    { style: { padding: "160px 120px" } },
    h(
      TooltipProvider,
      { delayDuration: 0 },
      h(QoderAccountCard, { account: account, packs: packs }),
    ),
  );
}

createRoot(document.getElementById("root")).render(h(Harness));
`;

async function startHarnessServer() {
  const { createServer } = await import("vite");
  const vite = await createServer({
    root: REPO_ROOT,
    appType: "custom",
    logLevel: "warn",
    server: { middlewareMode: true },
    plugins: [
      {
        name: "ws18-e2e-tooltip-virtual-entry",
        resolveId(id) {
          if (id === ENTRY_URL) return VIRTUAL_ID;
          return null;
        },
        load(id) {
          if (id === VIRTUAL_ID) return ENTRY_SOURCE;
          return null;
        },
      },
    ],
  });

  let base;
  const server = http.createServer(async (req, res) => {
    const pathname = (req.url || "/").split("?")[0];
    if (pathname === HARNESS_PATH || pathname === "/__e2e__/index.html") {
      try {
        // 走 Vite 的 HTML 转换，让 @vitejs/plugin-react 注入 react-refresh preamble，
        // 否则虚拟入口 / 真实 tsx 模块会报 "can't detect preamble"。
        const html = await vite.transformIndexHtml(`${base}${HARNESS_PATH}`, HARNESS_HTML);
        res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
        res.end(html);
      } catch (err) {
        res.writeHead(500, { "content-type": "text/plain; charset=utf-8" });
        res.end(`harness HTML transform failed: ${err.message}`);
      }
      return;
    }
    vite.middlewares(req, res);
  });

  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(Number(process.env.E2E_PORT || 0), "127.0.0.1", resolve);
  });

  const address = server.address();
  base = `http://127.0.0.1:${address.port}`;
  return { server, vite, base };
}

/* ------------------------------------------------------------------ */
/* 主流程                                                               */
/* ------------------------------------------------------------------ */

async function main() {
  const { playwright, version: pwVersion } = resolvePlaywright();
  const executablePath = resolveExecutable();

  const { browser, launchedWith } = await launchBrowser(playwright, executablePath);
  const { server, vite, base } = await startHarnessServer();

  const results = [];
  const pageErrors = [];
  const check = (name, ok, detail) => {
    results.push({ name, ok: Boolean(ok), detail: detail ?? "" });
    console.log(`${ok ? "PASS" : "FAIL"}  ${name}${detail ? ` — ${detail}` : ""}`);
  };

  let context;
  try {
    console.log(`[WS-18] playwright ${pwVersion} | 浏览器: ${launchedWith}`);
    console.log(`[WS-18] harness: ${base}${HARNESS_PATH}`);

    context = await browser.newContext({
      viewport: { width: 1280, height: 800 },
      locale: "zh-CN",
      colorScheme: "light",
    });
    const page = await context.newPage();
    page.on("pageerror", (err) => pageErrors.push(String(err)));

    await page.goto(`${base}${HARNESS_PATH}`, { waitUntil: "load", timeout: 30_000 });

    // 临期徽章（非聚焦元素，Radix TooltipTrigger asChild 合并到 Badge 根节点）。
    const badge = page.getByText(/最近到期/).first();
    await badge.waitFor({ state: "visible", timeout: 15_000 });
    const badgeBox = await badge.boundingBox();
    check("临期徽章已渲染且有布局尺寸", Boolean(badgeBox && badgeBox.width > 0 && badgeBox.height > 0),
      badgeBox ? `box=${Math.round(badgeBox.x)},${Math.round(badgeBox.y)} ${Math.round(badgeBox.width)}x${Math.round(badgeBox.height)}` : "null");

    /* ① 真实鼠标悬浮 → tooltip 出现 */
    await badge.hover({ timeout: 5_000 });
    const tooltip = page.getByRole("tooltip").first();
    await tooltip.waitFor({ state: "visible", timeout: 5_000 });
    const tipText = (await tooltip.innerText()).replace(/\s+/g, " ").trim();
    check("悬浮后 tooltip 可见且含「按到期时间分批」", /按到期时间分批/.test(tipText), tipText.slice(0, 100));

    const openState = await tooltip.getAttribute("data-state");
    check("tooltip data-state 为打开态（instant/delayed-open）",
      ["instant-open", "delayed-open"].includes(openState), `data-state=${openState}`);

    /* ③ tooltip 位于徽章上方 */
    const tipBox = await tooltip.boundingBox();
    check("tooltip 与徽章均有 boundingBox", Boolean(tipBox && badgeBox),
      tipBox ? `tip=${Math.round(tipBox.x)},${Math.round(tipBox.y)} ${Math.round(tipBox.width)}x${Math.round(tipBox.height)}` : "tooltip box=null");
    if (tipBox && badgeBox) {
      const gap = badgeBox.y - (tipBox.y + tipBox.height);
      check("tooltip 位于徽章上方（底边 ≤ 徽章顶边 + 8px 容差）",
        tipBox.y + tipBox.height <= badgeBox.y + 8,
        `tipBottom=${Math.round(tipBox.y + tipBox.height)} badgeTop=${Math.round(badgeBox.y)} gap=${gap.toFixed(1)}px`);
    }

    /* ④ 进入动画 / 过渡类 */
    const tipClass = (await tooltip.getAttribute("class")) || "";
    check("tooltip 含进入动画类 animate-in", /animate-in/.test(tipClass), "class 含 animate-in");
    check("tooltip 含 top 方向滑入类 slide-in-from-bottom-2",
      /slide-in-from-bottom-2/.test(tipClass), "data-[side=top] 滑入类存在");
    const side = await tooltip.getAttribute("data-side");
    check("tooltip data-side=top", side === "top", `data-side=${side}`);
    const animationName = await tooltip.evaluate((el) => getComputedStyle(el).animationName);
    console.log(`[WS-18] computed animation-name = ${animationName}`);

    /* ② 真实鼠标移到远处 → grace-area 判定移出 → 关闭卸载 */
    await page.mouse.move(8, 790, { steps: 14 });
    await page.waitForSelector('[role="tooltip"]', { state: "detached", timeout: 6_000 });
    const remaining = await page.locator('[role="tooltip"]').count();
    check("鼠标移到远处后 tooltip 关闭并从 DOM 卸载（真实 grace-area 逻辑）", remaining === 0,
      `剩余 tooltip 节点数=${remaining}`);

    // 关闭后徽章仍在（未被误卸载）。
    check("关闭后临期徽章仍在页面上", await badge.isVisible());
  } catch (err) {
    check(`E2E 执行异常：${err.message.split("\n")[0]}`, false);
  } finally {
    if (context) await context.close().catch(() => {});
    await browser.close().catch(() => {});
    await vite.close().catch(() => {});
    await new Promise((resolve) => server.close(resolve));
  }

  const failed = results.filter((r) => !r.ok);
  if (pageErrors.length > 0) {
    console.log(`\n⚠️  页面未捕获异常（pageerror）：\n  - ${pageErrors.join("\n  - ")}`);
  }
  console.log(`\n[WS-18] ${results.length - failed.length}/${results.length} 条断言通过`);

  if (failed.length > 0 || pageErrors.length > 0) {
    process.exitCode = 1;
  } else {
    console.log("[WS-18] 全部通过：hover 打开 / 移远关闭 / 上方定位 / 动画类均符合预期。");
  }
}

main().catch((err) => {
  console.error(`\n[WS-18] 运行失败（exit 2）：${err.message}`);
  process.exit(2);
});
