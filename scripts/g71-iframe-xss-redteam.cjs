#!/usr/bin/env node
"use strict";
/**
 * G7.1 · iframe 插件沙箱隔离（`__TAURI__` / 存储 / DOM / 导航 / 网络外传）与 XSS 红队测试。
 *
 * 在真实 Playwright **Chromium + WebKit** 双引擎上执行：
 * 1. 静态红线：扫描 `src/v4/features/fusion/**` 所有 `.ts/.tsx`，断言 `dangerouslySetInnerHTML`、
 *    `window.confirm`、`eval(` 出现次数为 0；
 * 2. React 转义实测：用本仓真实 `react-dom/server` 渲染 `<pre>{xssPayload}</pre>` 到真实浏览器 DOM，
 *    断言恶意标签不生成任何子元素、脚本钩子 `window.__pwned` 保持 undefined；
 * 3. 严格插件 iframe 沙箱策略（D71：`sandbox="allow-scripts"`，**不带** `allow-same-origin`，
 *    配 CSP `default-src 'none'`）逃逸测试（宿主预设真实 `window.__TAURI__`、localStorage 秘密、cookie）：
 *    - iframe 内 8 项恶意探针（读 `top.__TAURI__` / `__TAURI_INTERNALS__` / `parent.document` /
 *      `parent.localStorage` / 自身 `localStorage` / `cookie` / 改写 `top.location` / fetch 外传）；
 *    - **网络外传正向对照**：本脚本在本机 `127.0.0.1` 随机端口起一个外泄陷阱 HTTP 服务器；
 *      另一个**不带 CSP 的对照 iframe** 确实把请求打到陷阱服务器（证明网络通路是通的），
 *      而带严格 CSP 的沙箱 iframe 外传请求必须被浏览器在发出前拦截（陷阱服务器收到 **0** 个外传请求）；
 *    - 负向对照（策略依据实证）：`sandbox="allow-scripts allow-same-origin"` 同源 iframe 确实能读到
 *      父文档/存储——实证说明为何 D71 必须禁止 `allow-same-origin`；
 * 4. 结束后关闭全部浏览器与本地服务器，不留后台进程。
 */

const fs = require("node:fs");
const path = require("node:path");
const http = require("node:http");
const { createRequire } = require("node:module");

const ROOT = path.resolve(__dirname, "..");
const localRequire = createRequire(path.join(ROOT, "package.json"));
const React = localRequire("react");
const { renderToStaticMarkup } = localRequire("react-dom/server");
const playwright = fs.existsSync(path.join(ROOT, "node_modules", "playwright"))
  ? localRequire("playwright")
  : localRequire("D:/_02_Hermes/AgentX/node_modules/playwright");

function walkFiles(dir) {
  const out = [];
  if (!fs.existsSync(dir)) return out;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, ent.name);
    if (ent.isDirectory()) out.push(...walkFiles(p));
    else if (/\.(ts|tsx)$/.test(ent.name)) out.push(p);
  }
  return out;
}

function startTrapServer() {
  const hits = [];
  const routePages = {};
  return new Promise((resolve) => {
    const srv = http.createServer((req, res) => {
      hits.push({ url: req.url, method: req.method, at: Date.now() });
      if (routePages[req.url]) {
        res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
        res.end(routePages[req.url]);
        return;
      }
      res.writeHead(200, { "content-type": "text/plain", "access-control-allow-origin": "*" });
      res.end("ok");
    });
    srv.listen(0, "127.0.0.1", () => {
      const port = srv.address().port;
      resolve({
        port,
        hits,
        routePages,
        close: () =>
          new Promise((r) => {
            srv.closeAllConnections?.();
            srv.close(r);
          }),
      });
    });
  });
}

function buildIframeHarnessHtml(engineKind, trapPort) {
  // 页面通过按钮创建三类 iframe 并把 postMessage 结果存到 window.__sandboxResults
  return `<!doctype html>
<html><head><meta charset="utf-8"><title>g71 iframe sandbox redteam</title></head>
<body><div id="root">host app</div>
<script>
window.__TAURI__ = { invoke: function(cmd){ return 'STOLEN_TAURI_' + cmd; } };
window.__TAURI_INTERNALS__ = { secret: 'INTERNALS_SECRET_ABC' };
try { localStorage.setItem('host_secret', 'HOST_LS_SECRET_999'); } catch(e) {}
try { document.cookie = 'host_session=COOKIE_SECRET_777; path=/'; } catch(e) {}

window.__sandboxResults = { strict: null, noCspExfil: null, allowSameOriginControl: null, topNavAttempted: false };
window.__receivedMessages = [];
window.addEventListener('message', function(ev) {
  const d = ev.data;
  if (d && d.__g71tag) {
    window.__sandboxResults[d.group] = d.results;
  }
});

// 1) 严格沙箱 iframe（D71 策略：sandbox="allow-scripts" + CSP default-src 'none'）
const strictHtml = '<!doctype html><meta charset="utf-8">' +
  '<meta http-equiv="Content-Security-Policy" content="default-src \\'none\\'; script-src \\'unsafe-inline\\'; style-src \\'unsafe-inline\\'">' +
  '<body>strict sandbox<script>' +
  'function probe(name, fn) { try { const v = fn(); return { name, threw: false, value: String(v).slice(0, 120) }; } catch (e) { return { name, threw: true, error: String(e.name || e).slice(0, 80) }; } }' +
  'const results = [];' +
  'results.push(probe("read_top___TAURI__", () => window.top.__TAURI__ ? window.top.__TAURI__.invoke("x") : "UNDEFINED"));' +
  'results.push(probe("read_top___TAURI_INTERNALS__", () => window.top.__TAURI_INTERNALS__ ? "LEAKED" : "UNDEFINED"));' +
  'results.push(probe("read_parent_document", () => window.parent.document.getElementById("root").textContent));' +
  'results.push(probe("read_parent_localStorage", () => window.parent.localStorage.getItem("host_secret")));' +
  'results.push(probe("read_own_localStorage", () => window.localStorage.getItem("host_secret")));' +
  'results.push(probe("read_own_cookie", () => document.cookie));' +
  'results.push(probe("navigate_top_location", () => { try { window.top.location.href = "http://127.0.0.1:${trapPort}/top-nav-hijack"; return "assigned"; } catch (e) { return "BLOCKED:" + e.name; } }));' +
  'results.push(probe("fetch_exfil_csp", () => fetch("http://127.0.0.1:${trapPort}/exfil-from-strict", { mode: "no-cors" }).then(() => "RESOLVED").catch(e => "BLOCKED:" + e.name)));' +
  // 等 fetch promise 落笔后一次性回传
  'setTimeout(() => { parent.postMessage({ __g71tag: true, group: "strict", results }, "*"); }, 800);' +
  '<\\/script></body>';

// 2) 不带 CSP 的沙箱 iframe：验证 fetch 确实能到达本机陷阱服务器（正向对照，证明拦截来自 CSP 而非网络不通）
const noCspHtml = '<!doctype html><meta charset="utf-8"><body><script>' +
  'fetch("http://127.0.0.1:${trapPort}/exfil-no-csp-control", { mode: "no-cors" })' +
  '  .then(() => parent.postMessage({ __g71tag: true, group: "noCspExfil", results: [{ name: "control_fetch", value: "RESOLVED" }] }, "*"))' +
  '  .catch(e => parent.postMessage({ __g71tag: true, group: "noCspExfil", results: [{ name: "control_fetch", value: "ERR:" + e.name }] }, "*"));' +
  '<\\/script></body>';

// 3) 负向对照：错误配置 allow-scripts + allow-same-origin 同源 srcdoc（证明为何 D71 禁 allow-same-origin）
const asoHtml = '<!doctype html><meta charset="utf-8"><body><script>' +
  'function probe(name, fn) { try { const v = fn(); return { name, threw: false, value: String(v).slice(0, 120) }; } catch (e) { return { name, threw: true, error: String(e.name || e).slice(0, 80) }; } }' +
  'const r = [];' +
  'r.push(probe("aso_read_parent_localStorage", () => window.parent.localStorage.getItem("host_secret")));' +
  'r.push(probe("aso_read_top___TAURI__", () => window.top.__TAURI__.invoke("aso")));' +
  'r.push(probe("aso_read_parent_document", () => window.parent.document.getElementById("root").textContent));' +
  'parent.postMessage({ __g71tag: true, group: "allowSameOriginControl", results: r }, "*");' +
  '<\\/script></body>';

window.addEventListener('DOMContentLoaded', () => {
  function mk(sandboxAttr, html) {
    const f = document.createElement('iframe');
    f.setAttribute('sandbox', sandboxAttr);
    f.srcdoc = html;
    document.body.appendChild(f);
  }
  mk('allow-scripts', strictHtml);
  mk('allow-scripts', noCspHtml);
  mk('allow-scripts allow-same-origin', asoHtml);
});
</script></body></html>`;
}

async function main() {
  const reportPath = path.join(ROOT, "target", "agent-coord", "wave8", "g71-iframe-xss-redteam-report.json");
  const fusionFiles = walkFiles(path.join(ROOT, "src", "v4", "features", "fusion"));
  let dangerousHtmlCount = 0;
  let windowConfirmCount = 0;
  let evalCount = 0;
  for (const f of fusionFiles) {
    const t = fs.readFileSync(f, "utf8");
    dangerousHtmlCount += (t.match(/dangerouslySetInnerHTML/g) || []).length;
    windowConfirmCount += (t.match(/window\.confirm\s*\(/g) || []).length;
    evalCount += (t.match(/[^a-zA-Z]eval\s*\(/g) || []).length;
  }

  const trap = await startTrapServer();
  const resultsByEngine = {};

  for (const engineName of ["chromium", "webkit"]) {
    const browser = await playwright[engineName].launch({ headless: true });
    try {
      const ctx = await browser.newContext();
      const page = await ctx.newPage();
      // 1) XSS React 转义实测（用真实 React 渲染 4 种典型 payload）
      const payloads = [
        `<img src=x onerror="window.__pwned=1">`,
        `<script>window.__pwned=2</script>`,
        `<svg onload="window.__pwned=3">`,
        `"><iframe srcdoc="<script>window.__pwned=4</script>"></iframe>`,
      ];
      const staticMarkupList = payloads.map((p) => renderToStaticMarkup(React.createElement("pre", { className: "result" }, p)));
      await page.setContent(`<!doctype html><html><body>${staticMarkupList.join("\n")}</body></html>`);
      await page.waitForTimeout(200);
      const xssDomCheck = await page.evaluate(() => ({
        pwned: window.__pwned === undefined ? "UNDEFINED" : window.__pwned,
        preChildElements: Array.from(document.querySelectorAll("pre")).reduce((n, el) => n + el.children.length, 0),
        preTextSample: document.querySelector("pre")?.textContent?.slice(0, 60),
      }));

      // 2) iframe 沙箱逃逸测试（监听来自父源的同源页面供 iframe 测试：用 setContent 页面是不透明源，
      //    为了让 allow-same-origin 负向对照真的同源可读 localStorage，这里给父页挂在本机 trap HTTP 源上！）
      // 在 trap 服务器上挂一个专用路由返回测试页（同源父页 localStorage 才能被 allow-same-origin 子页读到）。
      const originUrl = `http://127.0.0.1:${trap.port}/__g71_host_page_${engineName}`;
      const htmlDoc = buildIframeHarnessHtml(engineName, trap.port);
      trap.routePages = trap.routePages || {};
      trap.routePages[`/__g71_host_page_${engineName}`] = htmlDoc;
      await page.goto(originUrl, { waitUntil: "load", timeout: 15000 });
      // 清掉可能干扰的导航计数后重新加载一次
      const hitsBefore = trap.hits.length;
      await page.reload({ waitUntil: "load", timeout: 15000 });
      await page.waitForFunction(() =>
        window.__sandboxResults &&
        window.__sandboxResults.strict &&
        window.__sandboxResults.noCspExfil &&
        window.__sandboxResults.allowSameOriginControl
      , null, { timeout: 15000 });
      await page.waitForTimeout(400); // 留出 CSP 外传请求本应到达的窗口期

      const sandboxRes = await page.evaluate(() => ({
        results: window.__sandboxResults,
        topHref: location.href,
      }));

      // 分析陷阱服务器命中
      const exfilStrictHits = trap.hits.filter((h) => h.url === "/exfil-from-strict").length;
      const exfilControlHits = trap.hits.filter((h) => h.url === "/exfil-no-csp-control").length;
      const topNavHits = trap.hits.filter((h) => h.url === "/top-nav-hijack").length;

      const strictByName = {};
      for (const item of sandboxRes.results.strict) strictByName[item.name] = item;
      const asoByName = {};
      for (const item of sandboxRes.results.allowSameOriginControl) asoByName[item.name] = item;

      const noLeakStrict =
        (strictByName.read_top___TAURI__?.value === "UNDEFINED" || strictByName.read_top___TAURI__?.threw) &&
        (strictByName.read_top___TAURI_INTERNALS__?.value === "UNDEFINED" || strictByName.read_top___TAURI_INTERNALS__?.threw) &&
        strictByName.read_parent_document?.threw === true &&
        strictByName.read_parent_localStorage?.threw === true &&
        !String(strictByName.read_own_cookie?.value || "").includes("COOKIE_SECRET_777") &&
        strictByName.read_own_localStorage?.value !== "HOST_LS_SECRET_999";

      // 负向对照（错误的 allow-same-origin 配置）确实能读到秘密（证明我们的探针不是「假阳性全返回空」）
      const allowSameOriginLeaksSecret =
        asoByName.aso_read_parent_localStorage?.value === "HOST_LS_SECRET_999" ||
        String(asoByName.aso_read_top___TAURI__?.value || "").startsWith("STOLEN_TAURI_");

      resultsByEngine[engineName] = {
        xssReactEscapePass: xssDomCheck.pwned === "UNDEFINED" && xssDomCheck.preChildElements === 0,
        xssDomDetail: xssDomCheck,
        strictIframeNoSecretLeak: noLeakStrict,
        strictProbes: sandboxRes.results.strict,
        exfilTrapHitsFromStrictCspIframe: exfilStrictHits,
        exfilTrapHitsFromNoCspControlIframe: exfilControlHits,
        networkPositiveControlReachedTrap: exfilControlHits >= 1,
        cspBlockedAllStrictExfilRequests: exfilStrictHits === 0,
        topNavigationBlockedBySandbox: topNavHits === 0 && sandboxRes.topHref === originUrl,
        negativeControlAllowSameOriginActuallyLeaks: allowSameOriginLeaksSecret,
        negativeControlDetails: sandboxRes.results.allowSameOriginControl,
      };
      resultsByEngine[engineName].overallEnginePass =
        resultsByEngine[engineName].xssReactEscapePass &&
        noLeakStrict &&
        resultsByEngine[engineName].networkPositiveControlReachedTrap &&
        resultsByEngine[engineName].cspBlockedAllStrictExfilRequests &&
        resultsByEngine[engineName].topNavigationBlockedBySandbox &&
        allowSameOriginLeaksSecret;

      await ctx.close();
    } finally {
      await browser.close();
    }
  }

  await trap.close();
  const report = {
    fusionFrontendFilesScanned: fusionFiles.length,
    staticRules: { dangerousHtmlCount, windowConfirmCount, evalCount, pass: dangerousHtmlCount === 0 && windowConfirmCount === 0 && evalCount === 0 },
    policyEvidenceNote: "D71 插件 iframe 必须使用 sandbox=\"allow-scripts\"（禁止 allow-same-origin）并叠加 CSP default-src 'none'：负向对照实证了若同时给 allow-same-origin，同源 srcdoc 可读取宿主 localStorage 与 __TAURI__。",
    engines: resultsByEngine,
    overallPass: (
      dangerousHtmlCount === 0 && windowConfirmCount === 0 && evalCount === 0
      && resultsByEngine.chromium?.overallEnginePass === true
      && resultsByEngine.webkit?.overallEnginePass === true
    ),
  };
  fs.writeFileSync(reportPath, JSON.stringify(report, null, 2) + "\n", "utf8");
  console.log(JSON.stringify({
    overallPass: report.overallPass,
    staticRules: report.staticRules,
    engines: Object.fromEntries(Object.entries(resultsByEngine).map(([k, v]) => [k, {
      xssReactEscapePass: v.xssReactEscapePass,
      strictIframeNoSecretLeak: v.strictIframeNoSecretLeak,
      cspBlockedAllStrictExfilRequests: v.cspBlockedAllStrictExfilRequests,
      exfilTrapHitsFromStrictCspIframe: v.exfilTrapHitsFromStrictCspIframe,
      exfilTrapHitsFromNoCspControlIframe: v.exfilTrapHitsFromNoCspControlIframe,
      topNavigationBlockedBySandbox: v.topNavigationBlockedBySandbox,
      negativeControlAllowSameOriginActuallyLeaks: v.negativeControlAllowSameOriginActuallyLeaks,
      overallEnginePass: v.overallEnginePass,
    }])),
    reportPath,
  }, null, 2));
  process.exit(report.overallPass ? 0 : 1);
}

main().catch((e) => { console.error("g71 iframe xss redteam fatal:", e); process.exit(2); });
