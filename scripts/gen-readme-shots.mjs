// ---------------------------------------------------------------------------
// README 截图生成（v4 · 13 个目的地 × 浅 / 深两套）
//
// 从**演示构建**截图，账号 / 积分 / 请求记录均为虚构数据 —— 不要对真实构建
// （VITE_DEMO_MODE 未开启）跑本脚本，否则会把本机真实账号与用量写进 docs/。
//
// 用法（三步）：
//   1) node scripts/run-with-env.mjs VITE_DEMO_MODE=1 -- npx vite build --outDir dist-demo --emptyOutDir
//   2) node scripts/preview-dist.mjs dist-demo 4174        # 另开一个终端保持运行
//   3) node scripts/gen-readme-shots.mjs
//
// 输出：docs/images/v4/<name>-<light|dark>.png（1280×820 @2x，与旧版 README 同规格）。
//
// 可选环境变量：
//   SHOT_BASE          演示站地址，默认 http://127.0.0.1:4174
//   SHOT_OUT           输出目录，默认 docs/images/v4
//   SHOT_THEMES        主题列表，默认 light,dark
//   PLAYWRIGHT_MODULE  playwright 模块路径，默认 .tmp-pcli/node_modules/playwright
//   PLAYWRIGHT_CHANNEL 浏览器通道（如 chrome）。不设则用 playwright 自带的 chromium
// ---------------------------------------------------------------------------
import { createRequire } from "node:module";
import { mkdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const require = createRequire(import.meta.url);
const playwrightPath = process.env.PLAYWRIGHT_MODULE ?? resolve(ROOT, ".tmp-pcli/node_modules/playwright");
const { chromium } = require(playwrightPath);

const BASE = process.env.SHOT_BASE ?? "http://127.0.0.1:4174";
const OUT = resolve(ROOT, process.env.SHOT_OUT ?? "docs/images/v4");
const THEMES = (process.env.SHOT_THEMES ?? "light,dark").split(",").map((s) => s.trim()).filter(Boolean);

const SHOTS = [
  { dest: "overview", name: "overview" },
  { dest: "accounts", name: "accounts" },
  { dest: "quota", name: "quota" },
  { dest: "sessions", name: "sessions" },
  { dest: "gateway", name: "gateway" },
  { dest: "providers", name: "providers" },
  { dest: "agent-binding", name: "agent-binding" },
  { dest: "routing", name: "routing" },
  { dest: "config", name: "config" },
  { dest: "automation", name: "automation" },
  { dest: "plugins", name: "plugins" },
  { dest: "trust", name: "trust" },
  { dest: "settings", name: "settings" },
];

const settle = (ms) => new Promise((r) => setTimeout(r, ms));
mkdirSync(OUT, { recursive: true });

const browser = await chromium.launch(process.env.PLAYWRIGHT_CHANNEL ? { channel: process.env.PLAYWRIGHT_CHANNEL } : {});
let failed = 0;

for (const theme of THEMES) {
  const context = await browser.newContext({
    viewport: { width: 1280, height: 820 },
    deviceScaleFactor: 2,
    colorScheme: theme,
    reducedMotion: "reduce",
    locale: "zh-CN",
    timezoneId: "Asia/Shanghai",
  });
  await context.addInitScript((value) => {
    // v4 壳层的主题存在自己的 persist 键里（buddy-switch:v4:control-plane），
    // 老键 buddy-switch.theme 也一起写，避免首帧闪回旧主题。
    localStorage.setItem("buddy-switch.theme", value);
    localStorage.setItem(
      "buddy-switch:v4:control-plane",
      JSON.stringify({ state: { theme: value }, version: 1 }),
    );
  }, theme);

  for (const shot of SHOTS) {
    const page = await context.newPage();
    const errors = [];
    page.on("pageerror", (e) => errors.push(String(e)));
    try {
      await page.goto(`${BASE}/v4/${shot.dest}`, { waitUntil: "load", timeout: 30000 });
      await page.waitForFunction(
        () => {
          const root = document.querySelector("#root");
          return root !== null && root.textContent.trim().length > 80;
        },
        { timeout: 20000 },
      );
      await settle(900);
      const file = resolve(OUT, `${shot.name}-${theme}.png`);
      await page.screenshot({ path: file, animations: "disabled" });
      console.log(`✓ ${theme.padEnd(5)} ${shot.name.padEnd(14)} → ${file}`);
      if (errors.length) {
        failed += 1;
        console.error(`  ⚠ ${errors.join(" | ")}`);
      }
    } catch (e) {
      failed += 1;
      console.error(`✗ ${theme} ${shot.name}: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      await page.close();
    }
  }
  await context.close();
}

await browser.close();
console.log(failed ? `\n${failed} 张失败` : `\n已生成 ${SHOTS.length * THEMES.length} 张截图 → ${OUT}`);
if (failed) process.exitCode = 1;