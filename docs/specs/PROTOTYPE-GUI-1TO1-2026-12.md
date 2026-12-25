# 当前 GUI 1:1 交互原型（2026-12）· 真实前端单文件构建

> 状态：已实施 · 2026-12-25 · 现行（取代手写模板原型 v4 → v17；`PROTOTYPE-V17-2026-12.md` 标记为已废止）
> 范围：`src/`（真实前端：`src/v4` 整个 shell + 页面）→ `docs/prototype/gui-prototype-2026-12.html`

## 1. 结论

**原型不再照着手写，直接构建 `src/v4` 这份真实前端。**

v4 → v17 的迭代原型都是「看着界面，用独立 HTML/CSS/JS 再写一份」：v17 虽然按当前 GUI 重写了 7 个 `VIEWS` 的内容，但外壳、配色、品牌字、图标、卡片与控件仍是原型的旧风格（例如 v17 是浅色外壳 + 绿色主按钮 + 自绘侧栏；当前 GUI 是近黑底 + 灰度主按钮 + 真 `BrandMark` / lucide 图标 / `v15 · 交互深化` 版本文案）。对着真 GUI 一眼看过去就是「完全没对齐」。

因此改为：用 Vite 把 `src/`（React 19 + Tailwind v4 + Radix/shadcn）在 **demo 模式**下打成一包，全部 JS / CSS / 图片内联进一个 `.html`。产物就是当前 GUI 本身 —— 结构、样式、文案、数据、交互由同一份源码生成，**1:1 不是对比出来的，是同一份代码**。

## 2. 构建方法

脚本：`docs/prototype/build-gui-prototype-2026-12.cjs`（`node docs/prototype/build-gui-prototype-2026-12.cjs`）

| 项 | 取值 | 作用 |
|:--|:--|:--|
| `VITE_DEMO_MODE=1` | 真实前端的 demo 夹具 | 不连 Rust 后端，页面有 29 账号 / 20 Agent 插件等 demo 数据 |
| `VITE_PAGES_DEMO=1` | `App.tsx` 选 `HashRouter` | `file://` 下也能走 `#/v4/<dest>`（不需要服务端 rewrite） |
| `base: "./"` | 相对 base | 资源不依赖站点根 |
| `inlineDynamicImports: true` | 单 JS chunk（`assets/app.js`） | 懒加载页面全部收进一个包，`file://` 下无跨文件加载 |
| `assetsInlineLimit: 1e8` | 图片全部 data URI | 图标 / 截图等不落外部文件 |
| `cssCodeSplit: false` | 单 CSS | Tailwind 全量进一个 `<style>` |
| 后处理 | `<script type="module" src>` → 内联 `<script type="module">`；`<link rel=stylesheet>` → 内联 `<style>`；favicon → data URI | 单文件自包含 |
| 自检 | 内联后 HTML 骨架里不得再有 `src=` / `href=` 外链（data:/# 除外）；必须有 `#root` 与内联 module script | 不通过直接 `exit 1` |

产物：`docs/prototype/gui-prototype-2026-12.html` —— **5,930,668 B（约 5.8 MB）/ 383 行**（JS 5,194,955 B + CSS 377,595 B 内联 + favicon 1 个），SHA-256 `4EA4818EBB8C489E688176F4EDAB214377C27916975248755DFBC52018888036`；**两次构建 SHA 一致**。发布打包后 zip 约 1.98 MB。

## 3. 1:1 证据（2026-12-25，Chrome 无头 1440×1000）

对照对象：`http://127.0.0.1:1420/v4/<dest>`（`VITE_DEMO_MODE=1` vite dev = 当前 GUI） vs 单文件 `file:///…/gui-prototype-2026-12.html#/v4/<dest>`。

### 3.1 13 个路由的页面文本逐字相等

取 `#view` 的归一化 `innerText`，13/13 完全相同、零 pageerror / console error：

| 路由 | 文本长度 | 路由 | 文本长度 |
|:--|--:|:--|--:|
| overview | 1510 | providers | 2805 |
| accounts | 3127 | agent-binding | 699 |
| quota | 1226 | routing | 887 |
| sessions | 647 | config | 491 |
| gateway | 3053 | automation | 575 |
| plugins | 2714 | trust | 532 |
| settings | 1149 | | |

### 3.2 截图逐像素比对

13 张整页（1440×1000）截图用 pngjs 逐像素比较：**7 张 0 差异**（gateway / providers / agent-binding / routing / automation / plugins / settings）；其余 6 张差异极小 —— overview 2 px、quota 4 px、config 4 px、sessions 10 px、trust 8 px、accounts 121 px（最大 0.0084% 像素，最大通道差 53），集中在文字抗锯齿边缘与「截至时间」等时序文字上（dev 与 prod 渲染时序差），非结构 / 样式差异。

### 3.3 交互走查（单文件 `file://` 14/14 通过）

侧栏 13 项导航齐全 · 点「账号」→ `#/v4/accounts` · 账号筛选「异常」生效（3127 → 450 字）· 额度 3 tab（额度 / 用量 / 695→527）· 配置与接入 4 tab（MCP 服务器 / Skills / 插件 / 通用能力）· 扩展「功能插件」tab + 用途筛「页面」· Agent 绑定「可绑定目标」展开（699 → 899 字）· 供应商「SSE 流检查」可点 · `Ctrl+K` 命令面板开 / `Esc` 关 · 深链 `#/v4/settings` 直达 · 全程零报错。

## 4. 与 v17 的关系

- `iteration-2026-12-v17.html`（手写对齐层）+ `v17-layer.js` 保留为历史，但**不再作为「对齐当前 GUI」的验收对象**。
- 后续评审、对齐、提需求一律以 `gui-prototype-2026-12.html` 为准：它 = 当前 GUI 的 demo 构建。
- v17 的文档 §2 差异清单（F-01…F-08）仍有参考价值（记录了 v16 手写原型与当前 GUI 的差别）。

## 5. 已知边界

- **demo 数据**：产物是 demo 模式的当前 GUI（夹具 + 内存态），写操作不落盘、不连网关；与 dev server 的 demo 行为一致。
- **路由形式**：`#/v4/<dest>`（HashRouter）；直接双击文件即可（`file://`），不需要本地服务器。
- **体积**：5.8 MB 单文件；再发布 / 传输时 zip 约 2 MB。
- **构建依赖**：仓库 `node_modules` 需已 `npm ci`；源码改动后重跑构建脚本即可刷新原型（同一份代码，天然跟 GUI 同步）。