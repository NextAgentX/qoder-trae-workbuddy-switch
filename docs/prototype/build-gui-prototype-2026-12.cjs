#!/usr/bin/env node
/**
 * 生成「当前 GUI 1:1」交互原型：`docs/prototype/gui-prototype-2026-12.html`
 *
 * ## 为什么不再手写模板
 *
 * 前几版迭代原型（v4 → v17）都是「照着界面再手写一份 HTML/JS」，跟 `src/v4` 真实前端
 * 越走越远（组件、样式、数据与交互都不是同一份）。这里改成**直接构建真实前端**：
 *
 *   - 前端源码：`src/`（就是 `src/v4` 那份真实 GUI，含 V4 外壳 / 侧栏 / 页面 / 抽屉）
 *   - 运行模式：`VITE_DEMO_MODE=1`（demo 夹具数据，不连 Rust 后端）
 *               + `VITE_PAGES_DEMO=1`（`App.tsx` 选 `HashRouter`，`file://` 下也能路由）
 *   - 单文件：`inlineDynamicImports` 打成单 JS + 单 CSS，`assetsInlineLimit` 把图片全部
 *             内联成 data URI，最后把 `<script src>` / `<link rel=stylesheet>` 内联进 HTML。
 *
 * 产物打不开 / 有外链时脚本直接失败（见文末自检），不做静默降级。
 *
 * 用法：`node docs/prototype/build-gui-prototype-2026-12.cjs`
 * 前置：仓库已 `npm ci`（vite / @vitejs/plugin-react / @tailwindcss/vite 可解析）。
 */
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const crypto = require("node:crypto");
const { pathToFileURL } = require("node:url");

const repoRoot = path.resolve(__dirname, "..", "..");
const outFile = path.join(__dirname, "gui-prototype-2026-12.html");
/** 构建中间产物放系统临时目录，不落仓库（docs/prototype 下的文件都是交付物）。 */
const buildDir = path.join(os.tmpdir(), "buddy-switch-gui-prototype-build");

function escapeInlineScript(js) {
  return js.replace(/<\/script/gi, "<\\/script").replace(/<!--/g, "<\\!--");
}

function escapeInlineStyle(css) {
  return css.replace(/<\/style/gi, "<\\/style");
}

function dataUri(file) {
  const buf = fs.readFileSync(file);
  const ext = path.extname(file).toLowerCase();
  const mime =
    ext === ".png" ? "image/png" : ext === ".jpg" || ext === ".jpeg" ? "image/jpeg" : ext === ".svg" ? "image/svg+xml" : "application/octet-stream";
  return `data:${mime};base64,${buf.toString("base64")}`;
}

async function main() {
  // 真实前端的 demo 模式：夹具数据 + HashRouter（路由不依赖服务端 rewrite，file:// 可用）。
  process.env.VITE_DEMO_MODE = "1";
  process.env.VITE_PAGES_DEMO = "1";
  delete process.env.VITE_BASE;
  delete process.env.VITE_SCREENSHOT_DEMO;

  const { build } = await import("vite");
  const react = (await import("@vitejs/plugin-react")).default;
  const tailwindcss = (await import("@tailwindcss/vite")).default;

  fs.rmSync(buildDir, { recursive: true, force: true });

  await build({
    configFile: false,
    root: repoRoot,
    base: "./",
    logLevel: "warn",
    plugins: [react(), tailwindcss()],
    resolve: { alias: { "@": path.join(repoRoot, "src") } },
    optimizeDeps: { entries: ["index.html"] },
    build: {
      outDir: buildDir,
      emptyOutDir: true,
      assetsInlineLimit: 100_000_000,
      cssCodeSplit: false,
      modulePreload: false,
      reportCompressedSize: false,
      rollupOptions: {
        output: {
          inlineDynamicImports: true,
          entryFileNames: "assets/app.js",
          chunkFileNames: "assets/[name].js",
          assetFileNames: "assets/[name][extname]",
        },
      },
    },
  });

  let html = fs.readFileSync(path.join(buildDir, "index.html"), "utf8");
  const stats = { js: 0, css: 0, inlinedAssets: 0 };

  // 1) <script type="module" ... src="./assets/app.js"></script> → 内联 <script type="module">
  html = html.replace(/<script\b([^>]*?)\bsrc="([^"]+)"([^>]*)><\/script>/gi, (m, a, src, b) => {
    if (!/type="module"/.test(a + b)) throw new Error(`出现非 module 外链脚本：${m.slice(0, 120)}`);
    const file = path.join(buildDir, src.replace(/^\.\//, ""));
    const js = fs.readFileSync(file, "utf8");
    stats.js += js.length;
    return `<script type="module">\n${escapeInlineScript(js)}\n</script>`;
  });

  // 2) <link rel="stylesheet" ... href="./assets/app.css"> → 内联 <style>
  html = html.replace(/<link\b[^>]*rel="stylesheet"[^>]*>/gi, (m) => {
    const href = /href="([^"]+)"/.exec(m)?.[1];
    if (!href) throw new Error(`stylesheet link 没有 href：${m}`);
    const file = path.join(buildDir, href.replace(/^\.\//, ""));
    const css = fs.readFileSync(file, "utf8");
    stats.css += css.length;
    return `<style>\n${escapeInlineStyle(css)}\n</style>`;
  });

  // 3) favicon：public/icon.png → data URI（否则相对路径找不到）
  html = html.replace(/<link\b[^>]*rel="icon"[^>]*>/gi, () => {
    stats.inlinedAssets += 1;
    return `<link rel="icon" type="image/png" href="${dataUri(path.join(repoRoot, "public", "icon.png"))}" />`;
  });

  // 4) 去掉多余 preload / 任何还指向 ./assets 的标签
  html = html.replace(/<link\b[^>]*rel="modulepreload"[^>]*>\s*/gi, "");

  // 自检：不得残留外链资源引用（只看页面 HTML 骨架；内联 JS 里出现 `href="…"` 字面量是模板代码，不算外链）
  const skeleton = html
    .replace(/<script\b[^>]*>[\s\S]*?<\/script>/gi, "")
    .replace(/<style\b[^>]*>[\s\S]*?<\/style>/gi, "");
  const leftovers = skeleton.match(/(?:src|href)="(?!data:|#)[^"]+"/g) || [];
  if (leftovers.length) {
    throw new Error(`单文件里仍有外链引用：\n  ${leftovers.slice(0, 10).join("\n  ")}`);
  }
  if (!/<div id="root">/.test(html)) throw new Error("index.html 里找不到 #root 挂载点");
  if (!/<script type="module">/.test(html)) throw new Error("没有内联进 JS");

  fs.writeFileSync(outFile, html, "utf8");
  const sha = crypto.createHash("sha256").update(html).digest("hex").toUpperCase();
  const kb = Math.round(Buffer.byteLength(html, "utf8") / 1024);
  console.log(`已生成 ${path.relative(repoRoot, outFile)}：${html.split("\n").length} 行 / ${kb} KB（JS ${stats.js} B + CSS ${stats.css} B 内联，favicon ${stats.inlinedAssets} 个）`);
  console.log(`SHA-256 ${sha}`);
  console.log(`打开：${pathToFileURL(outFile).href}`);
}

main().catch((err) => {
  console.error(err && err.stack ? err.stack : err);
  process.exit(1);
});