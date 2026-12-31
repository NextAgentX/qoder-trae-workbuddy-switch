#!/usr/bin/env node
/**
 * 门禁：作用域与平台注册表（P0 产出）的自洽性。
 *
 * ## 为什么需要它
 *
 * P0 新增了 `src/lib/scope.ts` + `src/lib/platforms/registry.ts`，它们是**唯一事实来源**：
 * 作用域解析、平台能力、旧路由映射都从这里读。
 *
 * 前端已有 vitest 单测框架（`npm run test:unit`，配置见 `vitest.config.ts`），
 * 但本脚本作为 `npm run build` 链路上的契约门禁，仍保持 `node` 直接执行
 * （仅依赖已有的 `typescript` 转译，不依赖测试运行器）。`check-store-selectors.cjs`
 * 只能做**文本扫描**；本脚本要守的是**运行时行为**（尤其 fail-closed），
 * 所以改用「TypeScript 转译 → 加载 → 断言」的方式，直接跑真代码。
 *
 * ## 判据
 *
 * 1. 注册表能列出 **6 个作用域**（3 平台 × 2 区域，P0 验收项）；
 * 2. `parseScope` **fail-closed**：非法值返回 `null`，**绝不回落默认值**（§2.5）；
 * 3. `scopeOf` / `scopeParts` **往返一致**；
 * 4. `platformOfPath` 能映射旧路由（**兼容旧版本的关键**，D4）；
 * 5. 平台短标识映射**双向一致**；
 * 6. 每个平台声明的 `regions` 都能拼出**合法 scope**（注册表与 scope 不漂移）。
 *
 * 用法：`node scripts/check-scope-registry.cjs`
 */

const fs = require("node:fs");


const path = require("node:path");


const ts = require("typescript");



const ROOT = path.resolve(__dirname, "..", ".."); // B6: 本文件位于 scripts/scope-checks/，需再上一层到仓库根



/**
 * WS-6：api.ts / types.ts / trae-types.ts 按域拆分后，实现位于同名目录
 * （src/lib/api/*.ts、src/lib/types/*.ts、src/lib/trae-types/*.ts），原文件保留为
 * barrel。门禁的文本断言必须看到「barrel 本体 + 全部域模块」的完整逻辑源码，
 * 因此对这三个逻辑文件做聚合读取：本体在前，同名目录下 .ts 按文件名排序后拼接。
 * 拆分前目录不存在 ⇒ 只返回本体，行为与单文件读取完全一致。
 *
 * 注意：本 helper 只服务**文本扫描**；运行时加载（loadTs）走模块解析，不经此函数。
 * 拼接处补换行，避免上一文件末尾与下一文件首行被粘成同一行注释。
 * 必须定义在文件顶部：`check()` 注册时会立即执行 fn，早于后文的 readCode 定义点。
 */
const MULTI_FILE_SOURCES = {
  "src/lib/api.ts": "src/lib/api",
  "src/lib/types.ts": "src/lib/types",
  "src/lib/trae-types.ts": "src/lib/trae-types",
};


function readAggregatedSource(rel) {
  const norm = rel.replace(/\\/g, "/");
  const baseAbs = path.join(ROOT, norm);
  let text;
  const extRs = path.extname(baseAbs);
  const rsDir = extRs === ".rs" ? baseAbs.slice(0, baseAbs.length - extRs.length) : null;
  // B2 目录拆分：.rs 同名目录存在时显式递归扫描 **/*.rs（commands/**、api/**、session/**）。
  if (rsDir && fs.existsSync(rsDir) && fs.statSync(rsDir).isDirectory()) {
    const rsFiles = [];
    const walkRs = (d) => {
      for (const entry of fs.readdirSync(d, { withFileTypes: true })) {
        const full = path.join(d, entry.name);
        if (entry.isDirectory()) walkRs(full);
        else if (entry.isFile() && entry.name.endsWith(".rs")) rsFiles.push(full);
      }
    };
    walkRs(rsDir);
    rsFiles.sort();
    text = rsFiles.map((f) => fs.readFileSync(f, "utf8")).join("\n");
  } else if (fs.existsSync(baseAbs)) {
    text = fs.readFileSync(baseAbs, "utf8");
  } else {
    // A3-15b 前置兼容：源文件被拆成同名目录（如 session.rs → session/、commands.rs → commands/）。
    // 仅在「旧单文件缺失」时启用：把同名目录下同后缀文件递归聚合，断言看到的仍是完整模块源码，
    // 不改变任何断言强度；旧单文件存在时本分支完全不触发。
    const ext = path.extname(baseAbs);
    const dirAbs = baseAbs.slice(0, baseAbs.length - ext.length);
    if (fs.existsSync(dirAbs) && fs.statSync(dirAbs).isDirectory()) {
      const files = [];
      const walk = (d) => {
        for (const entry of fs.readdirSync(d, { withFileTypes: true })) {
          const full = path.join(d, entry.name);
          if (entry.isDirectory()) walk(full);
          else if (entry.isFile() && (!ext || entry.name.endsWith(ext))) files.push(full);
        }
      };
      walk(dirAbs);
      files.sort();
      text = files.map((f) => fs.readFileSync(f, "utf8")).join("\n");
    } else {
      // 附带 `code` / `path`：旧壳删除后的检查据此统一按「不适用」跳过（见 check 的 isLegacyGone）。
      const error = new Error(`ENOENT: no such file or directory, open '${baseAbs}'`);
      error.code = "ENOENT";
      error.path = baseAbs;
      throw error;
    }
  }
  const dirRel = MULTI_FILE_SOURCES[norm];
  if (dirRel) {
    const dirAbs = path.join(ROOT, dirRel);
    if (fs.existsSync(dirAbs) && fs.statSync(dirAbs).isDirectory()) {
      const parts = [text];
      for (const name of fs.readdirSync(dirAbs).filter((n) => n.endsWith(".ts")).sort()) {
        parts.push(fs.readFileSync(path.join(dirAbs, name), "utf8"));
      }
      text = parts.join("\n");
    }
  }
  return text;
}



/**
 * A3-15b 前置兼容（raw 版）：源文件被拆成同名目录（session.rs → session/、
 * commands.rs → commands/）时，旧单文件存在就读本体；否则把同名目录下同后缀文件
 * 递归聚合（**保留注释**，供「注释文本护栏」类断言使用）。只做文本聚合，不弱化断言。
 * 必须定义在文件顶部：`check()` 注册时立即执行 fn，早于后文调用点。
 * 注：readCode() 走 readAggregatedSource() 的同款回退并额外 stripComments；
 * 本函数用于必须保留注释 / 原始文本的直读点。
 */
function readMovedModuleSource(rel) {
  const norm = rel.replace(/\\/g, "/");
  const baseAbs = path.join(ROOT, norm);
  if (fs.existsSync(baseAbs)) return fs.readFileSync(baseAbs, "utf8");
  const ext = path.extname(baseAbs);
  const dirAbs = baseAbs.slice(0, baseAbs.length - ext.length);
  if (fs.existsSync(dirAbs) && fs.statSync(dirAbs).isDirectory()) {
    const files = [];
    const walk = (d) => {
      for (const entry of fs.readdirSync(d, { withFileTypes: true })) {
        const full = path.join(d, entry.name);
        if (entry.isDirectory()) walk(full);
        else if (entry.isFile() && (!ext || entry.name.endsWith(ext))) files.push(full);
      }
    };
    walk(dirAbs);
    files.sort();
    return files.map((f) => fs.readFileSync(f, "utf8")).join("\n");
  }
  throw new Error(`ENOENT: no such file or directory, open '${baseAbs}'`);
}


/** session.rs / session/ 聚合（P8 断言专用，raw 保留注释）。 */
function readSessionRsSource() {
  return readMovedModuleSource("crates/buddy-switch-core/src/modules/session.rs");
}



/**
 * 只被 hook 用到的包 —— 给**空桩**，避免为了测一个纯函数拉起整个 React 运行时。
 *
 * ⚠️ 必须做桩而不是让它去 `require` 真包：顶层 `import` 在转译成 CJS 后会**立即执行**，
 * 而 `react-router-dom` 是 ESM-only，在 CJS 里 `require` 会抛。
 */
const STUBS = {
  react: {
    useCallback: (fn) => fn,
    useMemo: (fn) => fn(),
    useState: (init) => [typeof init === "function" ? init() : init, () => {}],
    /* 门禁不渲染组件：只要 import 能取到函数即可（`aggregate-*-pref` 的 hook 若在
       门禁里被调用，缺这个会 `undefined is not a function`）。直接取一次快照。 */
    useSyncExternalStore: (_subscribe, getSnapshot) => getSnapshot(),
  },
  "react-router-dom": {
    useSearchParams: () => [new URLSearchParams(), () => {}],
  },
};



/**
 * 把 TS 源码转成 CJS 并求值，返回其导出。
 *
 * ⚠️ 需要**自定义 require**：源码里用的是无扩展名导入（`./platforms/registry`），
 * 而 Node 的 ESM 解析器要求扩展名 ⇒ 不能直接 `import`，只能自己解析。
 * 这也顺带绕开了路径别名（本项目源码内部用相对路径，别名只在 tsconfig 里）。
 */
/** 预设窗口构造器：参数条上就是「近 N 天」那一档。 */
const presetWin = (days) => ({ kind: "preset", days });



function loadTs(file, seen = new Map()) {
  const abs = path.resolve(file);
  if (seen.has(abs)) return seen.get(abs);

  const source = fs
    .readFileSync(abs, "utf8")
    // ⚠️ `import.meta.env` 在 CJS 里是**语法错误**（不是运行时 undefined）。
    // 门禁不跑 Vite，所以转译前把它换成注入的普通对象 —— **只改转译输入，不动源码**。
    .replace(/import\.meta\.env/g, "__SCOPE_ENV__");

  const js = ts.transpileModule(source, {
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2022,
      esModuleInterop: true,
    },
  }).outputText;

  const mod = { exports: {} };
  seen.set(abs, mod.exports); // 先登记再求值：允许环形依赖

  const req = (spec) => {
    // 路径别名 `@/` → `src/`（tsconfig 的 paths）。门禁不走 Vite，得自己解析 ——
    // 本项目里两种导入都存在：`scope.ts` 用相对路径，`use-scope.ts` 用别名。
    const aliased = spec.startsWith("@/") ? path.join(ROOT, "src", spec.slice(2)) : spec;
    const isLocal = spec.startsWith(".") || path.isAbsolute(aliased);

    if (!isLocal) {
      if (Object.prototype.hasOwnProperty.call(STUBS, spec)) return STUBS[spec];
      return require(spec);
    }

    const base = path.isAbsolute(aliased) ? aliased : path.resolve(path.dirname(abs), aliased);
    for (const cand of [base, `${base}.ts`, `${base}.tsx`, `${base}.json`, path.join(base, "index.ts")]) {
      if (fs.existsSync(cand)) {
        if (cand.endsWith(".json")) return JSON.parse(fs.readFileSync(cand, "utf8"));
        return loadTs(cand, seen);
      }
    }
    throw new Error(`找不到模块 ${spec}（来自 ${path.relative(ROOT, abs)}）`);
  };

  // 门禁环境：不设 `VITE_SCOPE_UNIFIED` ⇒ 走默认（统一开启）
  new Function("module", "exports", "require", "__SCOPE_ENV__", js)(
    mod,
    mod.exports,
    req,
    {},
  );
  return mod.exports;
}



const scope = loadTs(path.join(ROOT, "src/lib/scope.ts"));


const registry = loadTs(path.join(ROOT, "src/lib/platforms/registry.ts"));


const useScopeMod = loadTs(path.join(ROOT, "src/lib/use-scope.ts"));



let passed = 0;

/** 旧壳删除后目标文件不存在的检查：明确跳过（不计失败，也不静默当作通过）。 */
let skipped = 0;

const skippedNames = [];

/**
 * 已随 P1 单壳删除的旧代码路径（`src/pages/**` 与旧壳组件 / 旧 helper）。
 * 检查读不到这些文件时按「不适用」跳过；新代码（v4）的断言仍必须真实通过。
 */
const LEGACY_GONE_PATTERNS = [
  /^src\/pages\//,
  /^src\/components\/shell\//,
  /^src\/components\/command-palette\//,
  /^src\/components\/aggregate\//,
  /^src\/components\/overview\//,
  /^src\/components\/sessions\//,
  /^src\/components\/switch-account\//,
  /^src\/components\/usage\//,
  /^src\/components\/gateway\//,
  /^src\/components\/settings\/(backup-section|backup-import-preview|app-level-settings|settings-subnav|encrypted-backup-panel)\.tsx$/,
  /^src\/components\/(app-settings|account-workbench|add-account-drawer|account-table|account-toolbar|restart-confirm-dialog|client-settings|client-limits-card|skill-manager|switch-account-dialog|import-accounts-dialog|oauth-login-dialog|paste-credential-dialog|recycle-bin-sheet|external-credit-sources|external-usage-views|external-account-detail-dialog|external-recycle-bin-sheet|trae-import-accounts-dialog|trae-oauth-login-dialog)\.tsx$/,
  /^src\/lib\/(gateway-snippets|command-palette|first-run|sidebar|use-scope-status|use-workbuddy-status-refresh|account-search|app-settings-snapshot|aggregate-detail|aggregate-view-mode-pref|aggregate-visibility-pref|chart-caption|checkin-history|credit-priority|key-usage|model-image|platform|session-replicas|session-tree|shortcut-preference|trae-credits-merge|undo-toast|usage-params|credit-refresh-pref|use-auto-refresh|use-companion-visibility|use-credit-auto-refresh)\.ts$/,
];

function isLegacyGone(error) {
  if (!error || error.code !== "ENOENT" || !error.path) return false;
  const rel = path.relative(ROOT, error.path).split(path.sep).join("/");
  return LEGACY_GONE_PATTERNS.some((pattern) => pattern.test(rel));
}

const failures = [];

let registeredCount = 0; // B6 自检：实际注册的 check 数

function check(name, fn) {
  registeredCount += 1;
  try {
    const detail = fn();
    passed += 1;
    console.log(`  ok   ${name}${detail ? "  → " + detail : ""}`);
  } catch (e) {
    if (isLegacyGone(e)) {
      skipped += 1;
      skippedNames.push(name);
      console.log(` skip  ${name}  → 旧壳已删除（目标文件不存在）`);
      return;
    }
    failures.push(`${name}  → ${e.message}`);
    console.log(` FAIL  ${name}  → ${e.message}`);
  }
}



/* ── 接线检查（**文本扫描**，与上面几条不同：这里要断言的就是"用了哪个 API"） ── */

/**
 * 剥离注释后再扫描。
 *
 * ⚠️ **必须剥**：本文件建立的当天就踩过一次 —— 注释里写着「原实现是 `useState<Region>("cn")`」，
 * 结果反例断言**匹配到注释**而误报。**锚必须只落在代码上**。
 * （简单正则对字符串里的 `//` 会误伤，但本断言只找 `useState` / 函数调用，风险可接受。）
 */
function stripComments(source) {
  // ⚠️ 顺序：**先剥行注释再剥块注释**。反过来的话，行注释里出现块注释起始标记
  //（本仓真实存在：`// … /api/oauth/…` 后跟一个星号）会被当成块注释起点，
  // 一路吃到下一个结束标记，把成百上千行源码吞掉 ⇒ 后面所有“handler 是否存在”
  // 的断言都变成假红（`check-api-contract.cjs` 踩过同一个坑）。
  return source.replace(/\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, "");
}



/* ── P4 账号工作台（详情抽屉 + 卡片瘦身 + 程序位常显）─────────────────────────
 *
 * 上面 28 条覆盖 P0–P3；P4 此前**一条都没有** ⇒「门禁全绿」只证明 P0–P3 没回退，
 * 证明不了 P4 正确（上一个工程师的两条变异打的就是 P3 的断言）。
 * 下面 3 条锁住 P4 最容易回退的三个判据：卡片可点区口径、TraeProgram.region、programsFor 去重口径。
 */

/**
 * 列出 `src/` 下全部 `.ts` / `.tsx`（绝对路径）。
 *
 * 为什么全仓扫：`TraeProgram` 的构造点**可能新增**，而 §1.4 要求「所有构造点都带 region」——
 * 只锁一个文件挡不住未来的第二个构造点。
 */
function listSourceFiles(dir = path.join(ROOT, "src")) {
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...listSourceFiles(full));
    else if (/\.(ts|tsx)$/.test(entry.name)) out.push(full);
  }
  return out;
}



/**
 * 取 `index`（指向某个键 / 某个 `{`）所在的**最近一层** `{ … }` 文本。
 *
 * 为什么用括号配对而不是正则：构造点里嵌着模板串 `${…}`（`key: \`${region}:${variant}\``），
 * 正则划不出「这个对象到哪结束」，配对可以。
 */
function enclosingBraces(code, index) {
  let depth = 0;
  let start = -1;
  for (let i = index; i >= 0; i -= 1) {
    if (code[i] === "}") depth += 1;
    else if (code[i] === "{") {
      if (depth === 0) {
        start = i;
        break;
      }
      depth -= 1;
    }
  }
  if (start < 0) return null;
  let d = 0;
  for (let j = start; j < code.length; j += 1) {
    if (code[j] === "{") d += 1;
    else if (code[j] === "}") {
      d -= 1;
      if (d === 0) return code.slice(start, j + 1);
    }
  }
  return null;
}



/* ── P4 工具栏（搜索 / 排序 / 分组 / 卡片·表格视图）────────────────────────────
 *
 * 上面 33 条覆盖 P0–P4（账号工作台）。本段锁住 P4 工具栏最易回退的判据：
 * 共用壳接线（且壳内无平台判断）、排序/分组选项**按平台数据**（WB 有 `lastUsedAt`/`groupName`
 * ⇒ 含 `recent`/`group`；Trae 无「最近使用」⇒ 不含 `recent`）、两种空态不混用（被筛没必须有
 * 「清除筛选」出口）、搜索框常驻（IME 约束）、表格行可点区 ≤2 且程序位列只读；外加
 * 「今日 Token」的三条新增判据（诚实边界 / 命令两端接线 / 表格列）。
 *
 * ⚠️ 每条的「可证伪」写法见各自注释 —— T05 变异验证会逐条把它打红（见设计 §4 T05）。
 */

/** 读源码并**剥注释**（锚必须只落在代码上，避免匹配到注释里的反例）。 */
function readCode(rel) {
  return stripComments(readAggregatedSource(rel));
}



const WB_PAGE = "src/pages/AccountsPage.tsx";


const TRAE_PAGE = "src/pages/TraeAccountsPage.tsx";



/* ── P10 网关接入与模型自动识别（来源条契约 + 接入指引自动发现）───────────────
 *
 * 上面 39 条覆盖 P0–P4；P10 此前**一条都没有** ⇒「门禁全绿」证明不了来源条契约
 * （上一个工程师的变异打的是 P3 的断言）。下面 7 条锁住 P10 最易回退的判据：
 * 来源条契约存在 / 非实时必有原因 / 不伪装来源 / 识别中是按钮操作中态（Loader2 而非 Skeleton）/
 * 不承诺「可用」/ 白屏防线 + 壳内无平台分支 / 接入指引自动发现。
 *
 * ⚠️ 每条都**只锚在代码上**（`readCode` 先剥注释）；T04 变异验证会逐条把它打红 ——
 * 锚在注释上的断言会被「注释里写着反例」骗过去（本文件建立当天就踩过）。
 */

const CATALOG_SOURCE = "src/lib/catalog-source.ts";


const CATALOG_BAR = "src/components/gateway/catalog-source-bar.tsx";


const WB_GUIDE = "src/components/gateway/integration-guide.tsx";


const TRAE_GUIDE = "src/components/gateway/trae-integration-guide.tsx";


const WB_LOCALE_ZH = "src/locales/domains/wbStats.zh.ts";


const TRAE_LOCALE_ZH = "src/locales/domains/traeGateway.zh.ts";


const SHARED_LOCALE_ZH = "src/locales/domains/shared.zh.ts";



/** 从域文件里取一个键的**字面量值**（用于断言「文案口径」，而不只是「键存在」）。 */
function localeValue(rel, key) {
  const code = fs.readFileSync(path.join(ROOT, rel), "utf8");
  const escaped = key.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const m = code.match(new RegExp(`"${escaped}"\\s*:\\s*"([^"]*)"`));
  if (!m) throw new Error(`找不到键 ${key}（${rel}）`);
  return m[1];
}



/* ── P10 独立验证增补（p10-verify · 2026-10-06）───────────────────────────────
 *
 * 上面 7 条是**文本扫描**（锚在代码上）。本段补两类更强的判据：
 *
 * 1. **运行时**：真加载 `src/lib/catalog-source.ts` 调 `describeCatalogSource`，构造快照
 *    断言契约（「非实时必有原因」「从未识别成功必含兜底措辞」「三级可区分」「白屏防线」）。
 *    —— 文本扫描证明「代码里写着 `neverIdentified`」，运行时证明「它真的按预期拼措辞」。
 * 2. **跨宿主接线**：`create_api_key` 先落 Key 再 fire-and-forget 探测（失败不阻断）+
 *    两宿主登记 / 派发 `GatewayCatalogProbe`（「登记即执行」纪律）。
 *
 * ⚠️ 纪律同 P10 段：断言只锚在代码上（`readCode` 先剥注释）。
 */

const P10_TAURI_COMMANDS = "src-tauri/src/commands.rs";


const P10_TAURI_LIB = "src-tauri/src/lib.rs";


const P10_SERVER_API = "crates/buddy-switch-server/src/api.rs";


const P10_SERVER_MAIN = "crates/buddy-switch-server/src/main.rs";


const P10_CATALOG_RS = "crates/buddy-switch-core/src/modules/catalog.rs";


const P10_CATALOG_PROBE_RS = "crates/buddy-switch-gateway/src/catalog_probe.rs";


const P10_TRAE_MODEL_LIST = "src/components/gateway/trae-model-list.tsx";



/** 真加载 `catalog-source.ts`（`loadTs` 会解析 `@/` 别名与无扩展名导入）。 */
const P10_CATALOG_SOURCE = loadTs(path.join(ROOT, "src/lib/catalog-source.ts"));



/** 桩 `t`：回显键名（+参数），用于断言「哪条措辞被用了」——不依赖真实词表。 */
const p10StubT = (key, params) =>
  params ? `${key}(${JSON.stringify(params)})` : key;



/* ── P11 模型禁用（四组合 + 两个出口同源 + 计数 + 两出口说明）────────────────────
 *
 * 上面 46 条覆盖 P0–P10；P11 此前**一条都没有** ⇒「门禁全绿」证明不了禁用真的成立
 * （上一个工程师的变异打的是 P10 的断言）。下面 5 条锁住 P11 最易回退的判据：
 * 计数与出口 ① 同源 / 四组合可区分 / WB 不渲染上游列而 Trae 渲染 / 两个出口说明 /
 * 每行一个可点区 + 白屏防线 + 禁用错误可展示。
 *
 * ⚠️ 两条纪律（与 P10 段一致）：
 *   ① 断言**只锚在代码上**（`readCode` 先剥注释）—— 锚在注释上会被「注释里写着反例」骗过去；
 *   ② 能跑真代码的就跑真代码（`servedCount` 从 `src/lib/types.ts` 转译后直接调用），
 *      比文本扫描更硬 —— 变异②（计数口径）正是打在这份**被门禁读取的实现文件**上。
 *
 * ⚠️ **两套验收，各验各的对象**（P11 §1.10.1）：本文件验**真实应用**（`src/`）；
 *    原型套件 `docs/prototype/verify-behaviors.cjs` 验**原型**，**不动**。
 */

const typesMod = loadTs(path.join(ROOT, "src/lib/types.ts"));


const MODEL_TABLE = "src/components/gateway/model-table.tsx";


const WB_MODEL_LIST = "src/components/gateway/model-list.tsx";


const TRAE_MODEL_LIST = "src/components/gateway/trae-model-list.tsx";


const SHARED_LOCALE_EN = "src/locales/domains/shared.en.ts";



/* ── P11 T04 后端「两个出口」+ 接入说明验证（独立验证 · 真实应用）────────────────
 *
 * ⚠️ 上面 5 条 P11 断言全部落在**前端**（`src/`）—— 它们证明不了「禁用真的生效」。
 *    禁用成立的条件是**后端两个出口同时生效**（§1.2 / §3.18.1）：出口① `GET /v1/models`
 *    过滤 + 出口② `POST /v1/chat/completions` / `/v1/messages` 拒绝。只改一个 = **假开关**
 *    （用户以为禁用了、实际还能调）。故下面把**后端**也钉住。
 *
 * ⚠️ 锚只落在**代码**上（`readCode` 先剥注释）；`is_disabled` 的定义唯一性用**精确签名**
 *    匹配（仓里另有 `pool` 侧的账号级 `fn is_disabled(&self)`，与模型禁用无关，不得误伤）。
 *
 * ⚠️ 变异验证（T04）：① 删出口① 的 `.filter(is_disabled)` ⇒ 本条①红；
 *    ② 删出口② 的 `ModelDisabled` 分支 ⇒ 本条②红；③ 把任一调用点换成自写判断 ⇒ 本条③红；
 *    ④ 把 Anthropic 的 `authHeader` 改成 Bearer ⇒ 本条⑤红；⑤ 给 generic 加 `settings.json` ⇒ 本条⑥红。
 */

const GW_SRC_DIR = path.join(ROOT, "crates/buddy-switch-gateway/src");


const GW_DISABLED_RS = "crates/buddy-switch-gateway/src/disabled_models.rs";


const GW_MODELS_RS = "crates/buddy-switch-gateway/src/routes/models.rs";


const GW_CHAT_RS = "crates/buddy-switch-gateway/src/routes/chat.rs";


const GW_MESSAGES_RS = "crates/buddy-switch-gateway/src/routes/messages.rs";


const GW_TRAE_ROUTES_RS = "crates/buddy-switch-gateway/src/trae/routes.rs";


const GW_TRAE_PAYLOAD_RS = "crates/buddy-switch-gateway/src/trae/payload.rs";



/** 该源码是否把**模型禁用**判断解析到共享符号 `disabled_models::is_disabled`。 */
function usesSharedIsDisabled(code) {
  return (
    /disabled_models::is_disabled\s*\(/.test(code) ||
    (/use\s+crate::disabled_models::is_disabled\b/.test(code) && /\bis_disabled\s*\(/.test(code))
  );
}



const snippetsMod = null; // 旧壳删除：`src/lib/gateway-snippets.ts` 已移除，相关 check 退化为不适用。


/** 片段生成器只要一个能回显键名的 `t`（断言只关心**英文契约**，不关心自然语言）。 */
const echoT = (key, options) => (options && options.url ? `${key} ${options.url}` : key);


const SNIPPET_BASE = {
  t: echoT,
  baseUrl: "http://127.0.0.1:8080/v1",
  rootUrl: "http://127.0.0.1:8080",
  key: "sk-test",
  model: "glm-5.3",
};



/* ── P6 加速器（命令面板 ⌘K / 动态作用域快捷键 / 首次引导）──────────────────────
 *
 * 上面 51 条覆盖 P0–P11；P6 此前**一条都没有** ⇒「门禁全绿」证明不了面板复用同一搜索索引、
 * 快捷键降级、字段归属。下面这些条锁住 P6 最易回退的判据。
 *
 * ⚠️ 三条纪律（与 P10/P11 段一致）：
 *   ① 断言**只锚在代码上**（`readCode` 先剥注释）；
 *   ② 能跑真代码就跑真代码（`planScopeShortcuts` / `buildPaletteItems` / 归一函数直接调用）；
 *   ③ **降级分支必须有断言模拟 >9 个作用域**：真实应用 6 个（3 平台 × 2 区域）⇒ 降级分支
 *      **仍走不到**，而「永不执行」和「正确」在测试里长得一样 —— 不模拟就是死代码。
 *
 * ⚠️ **两套验收，各验各的对象**：本文件验**真实应用**（`src/`）；
 *    原型套件 `docs/prototype/verify-behaviors.cjs` / `verify-demo.cjs` 验**原型**，**不动**。
 */

/**
 * 旧壳删除后不存在的模块：任何属性访问都抛出带 `ENOENT` 的错误，
 * 由 `check()` 统一按「旧壳已删除 → 不适用」跳过（而不是伪装成通过）。
 */
function legacyGoneModule(rel) {
  const abs = path.join(ROOT, rel);
  const fail = () => {
    const error = new Error(`旧壳已删除：${rel} 不存在`);
    error.code = "ENOENT";
    error.path = abs;
    throw error;
  };
  return new Proxy({}, { get: fail, has: fail });
}

const paletteLib = legacyGoneModule("src/lib/command-palette.ts");


const scopeShortcutsLib = loadTs(path.join(ROOT, "src/lib/scope-shortcuts.ts"));


const paletteActionsLib = legacyGoneModule("src/lib/palette-actions.ts");


const shortcutPrefLib = legacyGoneModule("src/lib/shortcut-preference.ts");


const drawerTabLib = loadTs(path.join(ROOT, "src/lib/drawer-tab-preference.ts"));


const aggregateModeLib = legacyGoneModule("src/lib/aggregate-view-mode-pref.ts");


const firstRunLib = legacyGoneModule("src/lib/first-run.ts");


const accountSearchLib = legacyGoneModule("src/lib/account-search.ts");



const PALETTE_LIB = "src/lib/command-palette.ts";


const PALETTE_COMPONENT = "src/components/command-palette/command-palette.tsx";


const FIRST_RUN_COMPONENT = "src/components/first-run-hint.tsx";


const APP_SETTINGS = "src/components/app-settings.tsx";


const APP_TSX = "src/App.tsx";



const FOUR_SCOPES = ["wb-cn", "wb-global", "trae-cn", "trae-global"];


/** 真实注册表的作用域（6 个：3 平台 × 2 区域）—— 从 `scope.ts` 现取，不写死。 */
const REAL_SCOPES = [...scope.SCOPES];


/** ★ 模拟「超过上限（9）」的规模，逼出降级分支（真实 6 个 ≤ 9 ⇒ 走不到）。 */
const TEN_SCOPES = [
  ...FOUR_SCOPES,
  "future-cn",
  "future-global",
  "future3-cn",
  "future3-global",
  "future4-cn",
  "future4-global",
];



/** 内存版 storage（门禁不跑浏览器）。 */
function memStorage() {
  const store = {};
  return {
    getItem: (key) => (Object.prototype.hasOwnProperty.call(store, key) ? store[key] : null),
    setItem: (key, value) => {
      store[key] = value;
    },
  };
}



/** 构造一个最小 `PaletteContext`（纯数据，够 buildPaletteItems 跑起来）。 */
function paletteCtx(overrides = {}) {
  return {
    t: (key) => key,
    product: "workbuddy",
    currentScope: "wb-cn",
    scopes: REAL_SCOPES,
    scopeShortcutIndex: new Map(),
    accounts: [],
    destinations: registry.DESTINATIONS,
    navigate: () => {},
    actions: [],
    services: { refreshScope() {}, addAccount() {}, openDataDir() {} },
    ...overrides,
  };
}



/** 取某个具名函数的函数体（用于逐字段核对字段归属）。 */
function fnBody(code, name) {
  const at = code.indexOf(`function ${name}(`);
  if (at < 0) throw new Error(`找不到函数 ${name}`);
  const body = enclosingBraces(code, code.indexOf("{", at));
  if (!body) throw new Error(`无法解析 ${name} 的函数体`);
  return body;
}



/* ──────────────────────────────────────────────────────────────────────────
 * P5 §2.7.1 · 回收站 UI（最小恢复入口）
 *
 * 后端软删除 + 回收站命令已落（上一条断言）。这一组守**入口本身**：
 *   ① 入口在**账号页工具栏**（按当前 scope），**不放设置页**（避免与 P7「备份与恢复」的
 *      整库级语义混淆）；
 *   ② ★ `purge`（永久删除）与「清空」是**唯一不可逆步** ⇒ **必须二次确认**，清空**明示条数**；
 *   ③ ★ 每条**必须显示到期时间**（否则「以为还在」的假期待）；
 *   ④ 恢复 = 移回 live ⇒ 成功后**必须刷新账号列表**（`onRestored`）；
 *   ⑤ 状态语言（Skeleton / Loader2 / EmptyState 含出口）+ `displayText` 白屏防线。
 *
 * 每条都写明**变异落点**（去掉该保证即变红）。
 * ────────────────────────────────────────────────────────────────────────── */

const RECYCLE_BIN = "src/components/recycle-bin-sheet.tsx";


const RECYCLE_BIN_LOCALE_ZH = "src/locales/domains/recycleBin.zh.ts";


const RECYCLE_BIN_LOCALE_EN = "src/locales/domains/recycleBin.en.ts";



/* ──────────────────────────────────────────────────────────────────────────
 * P6 T04 · 撤销 toast（★ 假承诺护栏 —— 本期最硬的一条）
 *
 * 依赖已满足（`account_restore` 存在，P5 §2.7）⇒ 解锁。这一组守**实质保证**：
 *   ① ★「撤销」真的能撤销 —— 两账号页删除接线里的 `undo` 必须调 `account_restore`
 *      （与回收站**同一命令**，不另写恢复逻辑）；
 *   ② ★ 不许做假承诺 —— 文案写「已删除，可撤销」，**不得**出现「已永久删除」
 *      （那是 `recycleBin.purge` 的语义）；
 *   ③ ★ 不许「让用户以为没救了」—— 文案**不得**暗示「过期即永久删除」
 *      （超时只是 toast 消失，账号**仍在回收站**，可随时恢复）；
 *   ④ 连续删多个 ⇒ 每条 toast **独立**（创建时不传固定 id，不互相覆盖）；
 *   ⑤ 撤销失败**不静默**（`toast.error` + 后端原因）。
 *
 * 变异落点（打在同一份 `src/` 实现文件上，见 T04 报告）：
 *   ① 把删除接线里的 `undo` 改成只关 toast、不调 `account_restore` ⇒ 本条变红（防「假撤销」）；
 *   ② 把撤销标题改成「已永久删除」⇒ 本条变红（防假承诺）；
 *   ③ 让文案暗示「过期即永久删除」⇒ 本条变红（防「让用户以为没救了」）。
 * ────────────────────────────────────────────────────────────────────────── */

const UNDO_TOAST = "src/lib/undo-toast.ts";


const SHELL_LOCALE_ZH = "src/locales/domains/shell.zh.ts";


const SHELL_LOCALE_EN = "src/locales/domains/shell.en.ts";



/** 从源码里截取某个调用起点之后的片段（把断言锚在**同一个调用**里，而非全文存在性）。 */
function sliceFrom(code, anchor, span) {
  const at = code.indexOf(anchor);
  if (at < 0) return "";
  return code.slice(at, at + span);
}



/* ──────────────────────────────────────────────────────────────────────────
 * P6 T04 · **独立验证**（运行时 + 键一致性）—— 另派验证者补（2026-10-06）
 *
 * 上面 T04 一组是**静态**断言（`showUndoToast(` 后 900 字符内含 `accountRestore(`）。
 * 静态断言只能证明「代码里写了」，**不能**证明「点了撤销真的调用」。本段补**运行时**证据：
 *   ① 真把 `showUndoToast` 跑起来（桩掉 `sonner`），取出 `action.onClick`，**真点一下**，
 *      断言 `undo` 回调被调用 —— 证明「点撤销 ≠ 只关 toast」；
 *   ② 连删 3 条 ⇒ 3 条独立 toast，创建时**不带固定 id**，点第 2 条不影响第 1 / 3 条；
 *   ③ 撤销失败（同步抛）⇒ `toast.error` + 复用同一 toast id（**不静默**）。
 *
 * 并补**键一致性**（用户「点了撤销却恢复不了」的根因）：删除用的 key 必须与恢复用的 key 一致 ——
 *   WB：删除 `a.id` / 恢复 `a.id`（后端 `resolve_account_key` = `id || uid`）；
 *   Trae：删除 `target.userId` / 恢复 `target.userId`（后端 `resolve_user_id`）；
 *   且两页的 `scope` 都由**同一个** `region` / `variant` 派生 ⇒ 删 / 恢落同一库。
 *
 * 变异（打在同一份实现文件上，逐条见 T04 独立验证报告）：
 *   ① `onClick` 不调 `input.undo()` ⇒ 独立①红；② 创建时传固定 id ⇒ 独立②红；
 *   ③ 失败吞异常 ⇒ 独立③红；④ 恢复键改成 `a.uid` / `account.id` ⇒ 独立④ / ⑤红；
 *   ⑤ 批删只恢复第一个（`keys[0]`）⇒ 独立⑥红；⑥ 撤销路径混入 purge ⇒ 独立⑦红。
 * ────────────────────────────────────────────────────────────────────────── */

/** 桩 sonner：记录每次 `toast.success / error` 的入参与返回 id（供运行时断言）。 */
function makeToastStub() {
  const calls = [];
  const nextId = () => `toast-${calls.length + 1}`;
  const toast = Object.assign(
    (...args) => {
      const id = nextId();
      calls.push({ fn: "default", args, id });
      return id;
    },
    {
      success: (title, options) => {
        const id = nextId();
        calls.push({ fn: "success", title, options, id });
        return id;
      },
      error: (title, options) => {
        const id = nextId();
        calls.push({ fn: "error", title, options, id });
        return id;
      },
    },
  );
  return { toast, calls };
}



/**
 * 用**自定义桩**加载 `undo-toast.ts`（只桩掉它那 3 个非本地导入）。
 *
 * 与文件顶部的 `loadTs` 分开：那里 `STUBS` 是**全局共享**的（给别的模块用），
 * 这里要注入**只属于本测试**的 sonner / api / i18n 桩，避免污染其它检查。
 */
function loadUndoToastRuntime(stubs) {
  const abs = path.join(ROOT, "src/lib/undo-toast.ts");
  const source = fs.readFileSync(abs, "utf8").replace(/import\.meta\.env/g, "__SCOPE_ENV__");
  const js = ts.transpileModule(source, {
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2022,
      esModuleInterop: true,
    },
  }).outputText;
  const mod = { exports: {} };
  const req = (spec) => {
    if (Object.prototype.hasOwnProperty.call(stubs, spec)) return stubs[spec];
    if (spec.startsWith("@/")) {
      const p = path.join(ROOT, "src", spec.slice(2));
      for (const cand of [`${p}.ts`, `${p}.tsx`]) if (fs.existsSync(cand)) return loadTs(cand);
    }
    return require(spec);
  };
  new Function("module", "exports", "require", "__SCOPE_ENV__", js)(mod, mod.exports, req, {});
  return mod.exports;
}



/** 每次测试都拿一份**全新**的桩 + 模块（避免跨用例串味）。 */
function undoToastHarness() {
  const { toast, calls } = makeToastStub();
  const mod = loadUndoToastRuntime({
    sonner: { toast },
    "@/lib/api": { asError: (e) => (e && e.message) || String(e) },
    "@/lib/i18n": { t: (k) => k },
  });
  return { mod, calls };
}



/* ── P9 桌面悬浮窗（独立窗口 + capability + 托盘入口 + 懒创建）────────────────────
 *
 * 上面 66 条覆盖 P0–P11 + P6；P9 此前**一条都没有** ⇒「门禁全绿」证明不了悬浮窗是
 * **独立窗口且懒创建**、capability 登记了 label、位置做了**落屏校验**。下面 7 条锁住
 * P9 T01 最易回退的判据：懒创建（**不进 `tauri.conf.json` 的 `windows[]`**）/ capability
 * 登记 label + 拖拽权限 / 位置记忆 + 落屏校验 / URL 入口分流 / 托盘 CheckMenuItem /
 * 词条 zh+en 同步 / 只读红线 + 不新增后台循环。
 *
 * ⚠️ 三条纪律（与上面各段一致）：
 *   ① 断言**只锚在代码上**（`readCode` 先剥注释）—— 锚在注释上会被「注释里写着反例」骗过去；
 *   ② JSON 配置用 `JSON.parse` 读（**不能剥注释**：`http://` 会被 `//` 规则误伤）；
 *   ③ 「懒创建」是**设计决策**，不固化就会被改回「写进 `windows[]`」⇒ 第 1 条专门守它。
 *
 * ⚠️ **两套验收，各验各的对象**：本文件验**真实应用**（`src/` + `src-tauri/`）；
 *    原型套件 `docs/prototype/verify-behaviors.cjs` 验**原型**，**不动**。
 */

const COMPANION_RS = "src-tauri/src/companion.rs";


const COMPANION_CAP = "src-tauri/capabilities/companion.json";


const COMPANION_APP = "src/components/companion/companion-app.tsx";


const COMPANION_LIB_TS = "src/lib/companion.ts";


const COMMANDS_RS = "src-tauri/src/commands.rs";


const TAURI_CONF = "src-tauri/tauri.conf.json";


const MAIN_TSX = "src/main.tsx";


const TRAY_RS = "src-tauri/src/tray.rs";



/** 读 JSON 配置（**不剥注释** —— `http://` 会被 `//` 规则误伤）。 */
function readJson(rel) {
  return JSON.parse(fs.readFileSync(path.join(ROOT, rel), "utf8"));
}



/**
 * 从（已剥注释的）Rust 源码里取某个 `fn` 的**函数体**（大括号配对）。
 *
 * ## 为什么需要它（只读红线必须**收窄**到 companion 命令体）
 *
 * `commands.rs` 里**合法**地存在 `switch_account` 等写命令 —— 若拿整份文件去扫
 * 「有没有写操作」，立刻假红；而一条会假红的护栏迟早被绕过（比没有护栏更坏）。
 * 因此把扫描锚在 **companion 命令体**上：只有「给 companion 命令塞写操作」才变红
 * （T05 变异①正是这种注入）。返回 `null` 表示找不到该 fn —— 由调用方**报错**，
 * 而不是静默跳过（静默跳过会让护栏失效）。
 */
function rustFnBody(source, fnName) {
  const re = new RegExp(`(?:pub\\s+)?(?:async\\s+)?fn\\s+${fnName}\\s*(?:<[^>]*>)?\\s*\\(`);
  const m = re.exec(source);
  if (!m) return null;
  // 跳过形参表（小括号配对）。
  let depth = 0;
  let i = m.index + m[0].length - 1;
  for (; i < source.length; i += 1) {
    if (source[i] === "(") depth += 1;
    else if (source[i] === ")") {
      depth -= 1;
      if (depth === 0) break;
    }
  }
  const braceOpen = source.indexOf("{", i);
  if (braceOpen < 0) return null;
  depth = 0;
  for (let j = braceOpen; j < source.length; j += 1) {
    if (source[j] === "{") depth += 1;
    else if (source[j] === "}") {
      depth -= 1;
      if (depth === 0) return source.slice(braceOpen + 1, j);
    }
  }
  return null;
}



/* ─────────────────────────── P9 · T03 悬浮窗 UI ───────────────────────────
 *
 * 上面 7 条锁 P9 T01/T02；下面 4 条锁 T03 最易回退的判据：
 *   ★ 数据防线（完整标题**默认不进 DOM**）/ 四态可区分 / 只读（UI 层无写操作）/
 *     状态语言（Skeleton + EmptyState 含出口）。
 *
 * 变异验证锚（每条都必须能因**同一份 `src/` 实现文件**的改动而变红）：
 *   ① 标题改成「未悬停也直接渲染完整标题」            ⇒ 「数据防线」条变红；
 *   ② 四态里任一态不可区分（如 `failed` 与 `done` 用同一 class）⇒ 「四态可区分」条变红；
 *   ③ 给 UI 加一个写操作（如点击直接切账号）          ⇒ 「只读」条变红。
 */

const COMPANION_ROW = "src/components/companion/companion-row.tsx";



/** 悬浮窗 UI 层**禁出现**的写操作痕迹（前后端两种命名都收 —— UI 里通常是 camelCase）。 */
const COMPANION_UI_FORBIDDEN = [
  "switch_account",
  "switchAccount",
  "account_delete",
  "deleteAccount",
  "batch-delete",
  "batchDelete",
  "batch_checkin",
  "batchCheckin",
  "set_model_disabled",
  "setModelDisabled",
  "export_backup",
  "exportBackup",
  "toggle_pin",
  "togglePin",
];



/* ─────────────────────────── P9 · T04 宿主侧入口 ───────────────────────────
 *
 * 上面 11 条锁 P9 T01/T02/T03；下面 5 条锁 T04 最易回退的判据：
 *   ★ 侧栏左下角入口存在且是**开关**（不是第二个「看起来能切」的控件）/
 *     可见性偏好落在 L0 localStorage（默认显示）+ 与托盘 / 关闭按钮经事件同步 /
 *     入口**不是一次性的**（关闭 = 隐藏、可重开）+ 托盘勾选态随可见性事件刷新 /
 *     入口词条 zh + en 同步。
 *
 * 变异验证锚（每条都必须能因**同一份 `src/` 实现文件**的改动而变红）：
 *   ① 删掉侧栏入口（只剩托盘）             ⇒ 「入口存在」条变红（防「入口是一次性的」）；
 *   ② 侧栏图标改成「下拉选择」表达可见性     ⇒ 「不是第二个能切的控件」条变红。
 *
 * ⚠️ 只锚在**代码**上（`readCode` 先剥注释）—— 锚在注释上会被「注释里写着反例」骗过去。
 */

const COMPANION_VISIBILITY_TS = "src/lib/use-companion-visibility.ts";



/* ─────────────────────────── P7 全局备份与恢复 ───────────────────────────
 *
 * 变异验证锚（每条断言都必须能因**同一批实现文件**的改动而变红）：
 *   ① 导入预览不显示「会改什么」          ⇒ `backup-import-preview.tsx`
 *   ② 文案改成「备份完整」                ⇒ `backup.zh.ts` / `backup.en.ts`
 *   ③ 定时备份开关删掉（只能默认开不能关） ⇒ `backup-section.tsx`
 */

const BACKUP_PREVIEW = "src/components/settings/backup-import-preview.tsx";


const BACKUP_SECTION = "src/components/settings/backup-section.tsx";


const BACKUP_SUBNAV = "src/components/settings/settings-subnav.tsx";


const BACKUP_SELECTION = "src/lib/backup-selection.ts";


const APP_SETTINGS_SNAPSHOT = "src/lib/app-settings-snapshot.ts";


const BACKUP_LOCALE_ZH = "src/locales/domains/backup.zh.ts";


const BACKUP_LOCALE_EN = "src/locales/domains/backup.en.ts";



/* ── P7 后端行为锚（T04 独立验证）───────────────────────────────────────────────
 *
 * 上面几条守的是**前端**（子导航 / 预览 / 词条 / 开关 UI）；下面几条守**后端行为**——
 * 它们都是「看起来是绿的假断言」的高危区（本仓真实踩过：安全断言恒真）。
 * 每条都给**变异锚**：改动同一批实现文件里的对应点，本条必须变红。
 *
 * 路径相对仓库根（`readCode` 已剥注释；Rust 的行注释与块注释语法与 JS 同构，可复用）。
 */

const BACKUP_RS = "crates/buddy-switch-core/src/modules/backup.rs";


const BACKUP_SECTIONS_RS = "crates/buddy-switch-core/src/modules/backup_sections.rs";


const EXPORT_IMPORT_RS = "crates/buddy-switch-core/src/modules/export_import.rs";


const CONFIG_RS = "crates/buddy-switch-core/src/modules/config.rs";


const BACKGROUND_RS = "crates/buddy-switch-core/src/modules/background.rs";


const TAURI_LIB_RS = "src-tauri/src/lib.rs";


const SERVER_MAIN_RS = "crates/buddy-switch-server/src/main.rs";



/* ── P5 命令面参数化 / 作用域安全边界（独立验证补强 · 2026-10-06）──────────────────
 *
 * P5 的 5 条安全边界此前只在 Rust 单测 / `check-api-contract.cjs` 里各验一半；本段把
 * 「fail-closed / capability 默认拒绝 / `id|uid` 统一谓词 / 10 条两宿主同步 / 程序位表驱动」
 * 的**判据**也钉进本门禁，任一侧回退即红。Rust 单测给**行为**证据，本段给**源码接线**回归。
 *
 * ⚠️ 判据只锚**代码**（`readCode` 先剥注释）—— 锚在注释上会被「注释里写着反例」骗过去。
 * ⚠️ 第 ④ 条的 api.rs 一侧是**文件级**「读到了 scope」（与 `check-api-contract.cjs` 第 8 条
 *    同款粗粒度）；逐命令的四处同步由 `check:api` 兜住，本段只锁「恰 40 条 + 后端带 scope」
 *    （2026-10-15：模型禁用两条从 region 升级为 scope、Qoder 账号运维四件 ——
 *     刷新 / 签到状态 / 签到领取 / 额度 —— 一并并入）。
 */

const P5_PRODUCT_RS = "crates/buddy-switch-core/src/modules/product.rs";


const P5_REGION_RS = "crates/buddy-switch-core/src/modules/region.rs";


const P5_ACCOUNT_RS = "crates/buddy-switch-core/src/modules/account.rs";


const P5_PROGRAMS_RS = "crates/buddy-switch-core/src/modules/programs.rs";


const P5_POOL_MOD_RS = "crates/buddy-switch-gateway/src/pool/mod.rs";


const P5_API_TS = "src/lib/api.ts";


const P5_SERVER_RS = "crates/buddy-switch-server/src/api.rs";


const P5_API_CONTRACT_CJS = "scripts/check-api-contract.cjs";



/// 从 `programs.rs` 的 `PROGRAMS` 表里解析**有序 id 列表**。
///
/// ★ 安全审计「流程 20」：此前这里（以及 B5）把 id 写死成 3 项，而表里实际有 5 项
/// （`vscode_codebuddy_plugin` / `jetbrains_codebuddy_plugin` 从来没被校验过）——
/// 标题还写着「表 3 项」。写死清单的门禁会**自己过期而没人发现**，所以改成从表里解析。
function programSlotIds(rustSource) {
  const start = rustSource.indexOf("PROGRAMS");
  if (start < 0) throw new Error("programs.rs 里找不到 `PROGRAMS`");
  const end = rustSource.indexOf("];", start);
  if (end < 0) throw new Error("`PROGRAMS` 表没有闭合的 `];`");
  const block = rustSource.slice(start, end);
  const ids = [...block.matchAll(/id:\s*"([a-z0-9_]+)"/g)].map((m) => m[1]);
  if (ids.length === 0) throw new Error("`PROGRAMS` 表里解析不到任何 `id:`");
  return ids;
}



/* ── P5 §2.7 软删除 + 回收站（**独立验证补强** · 2026-10-06）────────────────────────
 *
 * P5 的软删除 / 回收站是本轮**最晚交付**的一块，此前只有内联单测（与被测函数同文件）。
 * 本段把「软删往返无损 / purge 唯一不可逆 / 留存 30 天+200 / sweep 挂 StartupMaintenance /
 * id|uid 三路径统一 / 四条命令 fail-closed / UI 入口+二次确认 / 损坏容错」的**源码接线**
 * 钉进门禁：任一处回退即红。
 *
 * ⚠️ 判据只锚**代码**（`readCode` 先剥注释）—— 锚注释会被「注释里写着反例」骗过去。
 * ⚠️ 行为证据由**独立集成测试** `crates/buddy-switch-core/tests/p5_trash_verify.rs` 给
 *    （换一个观察点：只走 public API）；本段只锁「接线没被改回去」。
 * ⚠️ 变异落点逐条写在注释里（收尾时逐条打红，见派单「变异纪律」）。
 */

const P5_TRAE_ACCOUNT_RS = "crates/buddy-switch-core/src/modules/trae/account.rs";


const P5_SCHEDULER_RS = "crates/buddy-switch-core/src/modules/scheduler.rs";


const RECYCLE_SHEET = "src/components/recycle-bin-sheet.tsx";


const RECYCLE_ZH = "src/locales/domains/recycleBin.zh.ts";


const RECYCLE_EN = "src/locales/domains/recycleBin.en.ts";


const P5_TRASH_IT = "crates/buddy-switch-core/tests/p5_trash_verify.rs";



/* ── P8 会话工作台（第 6 目的地 + 能力门控 + Trae 结构化空态）────────────────────
 *
 * 上面 83 条覆盖 P0–P11 + P6 + P9 + P7；P8 此前**一条都没有** ⇒「门禁全绿」证明不了
 * 「会话」入口真的受**能力门控**、Trae 直达会话页真的给**含出口**的结构化空态、
 * 且**不**列出 WorkBuddy 的会话组（否则用户会以为「会话已经复制过来了」）。下面锁住它们。
 *
 * ⚠️ 三条纪律（与上面各段一致）：
 *   ① 断言**只锚在代码上**（`readCode` 先剥注释）—— 锚在注释上会被「注释里写着反例」骗过去；
 *   ② 能跑真代码的就跑真代码（`DESTINATION_CAPABILITY` / `hasCapability` 从 `registry.ts`
 *      转译后直接调用）—— 比文本扫描更硬；
 *   ③ 每条都写明**变异落点**，T01 收尾时逐条打红（见各条注释的「变异①/②/③」）。
 *
 * ⚠️ **两套验收，各验各的对象**（P11 口径）：本文件验**真实应用**（`src/`）；
 *    原型套件 `docs/prototype/verify-behaviors.cjs` 验**原型**，**不动**。
 */

const SESSIONS_PAGE = "src/pages/SessionsPage.tsx";


const TRAE_SESSIONS_PAGE = "src/pages/TraeSessionsPage.tsx";


const SESSIONS_LOCALE_ZH = "src/locales/domains/sessions.zh.ts";


const SESSIONS_LOCALE_EN = "src/locales/domains/sessions.en.ts";



/* ──────────────────────────────────────────────────────────────────────────
 * P8 T02 · 副本只读视图（copy ledger → 连通成组）
 *
 * 数据源是**内部去重账本被提升为产品语义**（`session.rs`）⇒ 下面几条把「诚实标注 /
 * 不用时间冒充内容 / 两宿主同步 / 未知账号不吞 / 函数头注释」钉死。
 * 每条都写明**变异落点**，收尾时逐条打红。
 * ────────────────────────────────────────────────────────────────────────── */

const SESSION_REPLICAS_LIB = "src/lib/session-replicas.ts";


const SESSION_REPLICA_VIEW = "src/components/sessions/session-replica-view.tsx";


const SESSION_RS = "crates/buddy-switch-core/src/modules/session.rs";



/* ──────────────────────────────────────────────────────────────────────────
 * P8 T03 · 统一重启确认流程（§3.15.3）
 *
 * 一条流程**跨程序位复用**；**CLI 例外**：CLI 切换**不重开**客户端，但**当前 CLI 会话会中断**
 * ⇒ 文案**禁止**写「自动重开」（写即假承诺，§3.5 红线）。下面把这条钉死，并锁住
 * 「默认勾选 + 未保存提示 + 只有一条流程 + 不出现第二个假控件」。
 * 每条都写明**变异落点**。
 * ────────────────────────────────────────────────────────────────────────── */

const RESTART_CONFIRM_DIALOG = "src/components/restart-confirm-dialog.tsx";


const SWITCH_ACCOUNT_DIALOG = "src/components/switch-account-dialog.tsx";



/* ──────────────────────────────────────────────────────────────────────────
 * P4 跨作用域迁移向导（T05 独立验证新增 · 2026-10-07）
 *
 * 依据：`docs/specs/P4-MIGRATION-ARCH.md` §1.3（能力边界）/ §1.5（如实汇总）/
 * §4 T05 / §6 决策记录（#1 收窄为 WB 内跨 region · #2 来源只限当前账号 · #4 不可逆提示 · #5 抽屉）。
 *
 * 这些断言锁住向导**最容易回退**的判据（每条都写明变异落点）：
 *   ① 跨产品来源不可点（`aria-disabled` 的 div，不是 button）+ 原因如实；
 *   ② 「已选 N / M」单一计数口径（`treeSelectionStats` 只调一次，树与确认页共用 `stats`）；
 *   ③ `selectAll` 全不选⇒空集 / 全选⇒全部（跑真代码，计数归零/恢复）；
 *   ④ 确认页如实汇总（zh+en 文案 + 数字取自同一 `stats`）；
 *   ⑤ 既有行为未因向导化丢失（doSwitch / 重启确认 / 权限自愈 / 进度双通道）；
 *   ⑥ 来源账号只限「各 scope 当前账号」（决策 #2，不许任选账号）；
 *   ⑦ 迁入 `Sheet`（Radix Dialog ⇒ 焦点陷阱/aria-modal/Esc/焦点归还），不手写；
 *   ⑧ 三步向导结构（step 1/2/3 + 步骤条 + next/back/run/cross）。
 *
 * ⚠️ ⑦ 只锚**结构**（Sheet ← @radix-ui/react-dialog）—— **不证明**运行时的焦点陷阱 /
 * 焦点归还行为（那需要真实浏览器，见 T05 报告的人工步骤）。**本条如实描述其能力边界**。
 * ────────────────────────────────────────────────────────────────────────── */

const WB_ACCOUNTS_LOCALE_ZH = "src/locales/domains/wbAccounts.zh.ts";


const WB_ACCOUNTS_LOCALE_EN = "src/locales/domains/wbAccounts.en.ts";


const SOURCE_ACCOUNT_PICKER = "src/components/switch-account/source-account-picker.tsx";


const MIGRATION_SUMMARY = "src/components/switch-account/migration-summary.tsx";


const SESSION_TREE_LIB = "src/lib/session-tree.ts";



/* ── P3 用量四视图 + 概览今日摘要（**独立验证 · T05**）──────────────────────────
 *
 * 上游：`docs/specs/P3-ARCH.md`（§1.4 适配层契约 / §1.5 图注统一出口 / §1.6 空态 / §6 决策 #1–#6）。
 *
 * 与上面的「文本扫描」不同，本段**跑真代码**：
 *   - 纯函数（`usage-charts.ts` / `chart-caption.ts`）经 `loadTs` 求值；
 *   - React 组件经 `loadUsageComponent`（JSX → classic CJS + 桩）**直接调用**并读元素树。
 * 因此「分段和 === 总量」「单向柱是否数据驱动」「昨日=0 不给百分比」是**行为断言**，
 * 不是「文件里有没有某个字符串」。
 *
 * ⚠️ 变异纪律：把缺陷塞回源码 ⇒ 对应用例必须变红（落点见每条注释）。
 */

const USAGE_CHARTS = "src/lib/usage-charts.ts";


const USAGE_CAPTION = "src/lib/chart-caption.ts";


const USAGE_COMPONENTS = "src/components/usage";


const WB_LOCALE_EN = "src/locales/domains/wbStats.en.ts";


const WB_OVERVIEW_ZH = "src/locales/domains/wbOverview.zh.ts";



/** 造一份最小可用的 `TokenStatsSource`（只填被断言用到的字段）。 */
function usageSource(overrides = {}) {
  return {
    source: "workbuddy",
    summary: { total: 0, input: 0, output: 0, cacheRead: 0, cacheWrite: 0, uncachedInput: 0, records: 0, cacheHitRate: null },
    models: [], projects: [], sessions: [], daily: [], dailyByModel: {}, hours: [],
    filesScanned: 0, parseErrors: 0,
    ...overrides,
  };
}



/** 桩组件（保留 displayName ⇒ 可在元素树里定位）。 */
function stubComponent(name) {
  const React = require("react");
  const f = (props) => React.createElement(name, props, props && props.children);
  f.displayName = name;
  return f;
}



/**
 * 把 `.tsx` 组件转成 CJS（**classic JSX**）后求值，喂桩并返回其导出。
 * 与 `loadTs` 的区别：多一个 `jsx` 编译选项 + 一个注入的 `React`（classic 工厂需要它）。
 */
function loadUsageComponent(rel, stubs) {
  const abs = path.join(ROOT, rel);
  const source = fs.readFileSync(abs, "utf8").replace(/import\.meta\.env/g, "__SCOPE_ENV__");
  const js = ts.transpileModule(source, {
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2022,
      esModuleInterop: true,
      jsx: ts.JsxEmit.React,
      jsxFactory: "React.createElement",
    },
  }).outputText;
  const React = require("react");
  const mod = { exports: {} };
  const req = (spec) => {
    if (Object.prototype.hasOwnProperty.call(stubs, spec)) return stubs[spec];
    if (spec === "react") return React;
    throw new Error(`未打桩的模块 ${spec}（${rel}）`);
  };
  new Function("module", "exports", "require", "__SCOPE_ENV__", "React", js)(mod, mod.exports, req, {}, React);
  return mod.exports;
}



/** 递归收集 React 元素树（含 children / 数组）。 */
function collectElements(element, out = []) {
  if (!element) return out;
  if (Array.isArray(element)) { for (const e of element) collectElements(e, out); return out; }
  if (typeof element !== "object" || !element.type) return out;
  out.push(element);
  const children = element.props && element.props.children;
  if (Array.isArray(children)) for (const c of children) collectElements(c, out);
  else if (children) collectElements(children, out);
  return out;
}

// B6 汇总读取器：主脚本在全部 register() 完成后读取实时状态。
function getSummary() {
  return { passed, skipped, skippedNames, failures, registeredCount };
}

module.exports = { fs, path, ts, ROOT, MULTI_FILE_SOURCES, readAggregatedSource, readMovedModuleSource, readSessionRsSource, STUBS, presetWin, loadTs, scope, registry, useScopeMod, passed, failures, check, stripComments, listSourceFiles, enclosingBraces, readCode, WB_PAGE, TRAE_PAGE, CATALOG_SOURCE, CATALOG_BAR, WB_GUIDE, TRAE_GUIDE, WB_LOCALE_ZH, TRAE_LOCALE_ZH, SHARED_LOCALE_ZH, localeValue, P10_TAURI_COMMANDS, P10_TAURI_LIB, P10_SERVER_API, P10_SERVER_MAIN, P10_CATALOG_RS, P10_CATALOG_PROBE_RS, P10_TRAE_MODEL_LIST, P10_CATALOG_SOURCE, p10StubT, typesMod, MODEL_TABLE, WB_MODEL_LIST, TRAE_MODEL_LIST, SHARED_LOCALE_EN, GW_SRC_DIR, GW_DISABLED_RS, GW_MODELS_RS, GW_CHAT_RS, GW_MESSAGES_RS, GW_TRAE_ROUTES_RS, GW_TRAE_PAYLOAD_RS, usesSharedIsDisabled, snippetsMod, echoT, SNIPPET_BASE, paletteLib, scopeShortcutsLib, paletteActionsLib, shortcutPrefLib, drawerTabLib, aggregateModeLib, firstRunLib, accountSearchLib, PALETTE_LIB, PALETTE_COMPONENT, FIRST_RUN_COMPONENT, APP_SETTINGS, APP_TSX, FOUR_SCOPES, REAL_SCOPES, TEN_SCOPES, memStorage, paletteCtx, fnBody, RECYCLE_BIN, RECYCLE_BIN_LOCALE_ZH, RECYCLE_BIN_LOCALE_EN, UNDO_TOAST, SHELL_LOCALE_ZH, SHELL_LOCALE_EN, sliceFrom, makeToastStub, loadUndoToastRuntime, undoToastHarness, COMPANION_RS, COMPANION_CAP, COMPANION_APP, COMPANION_LIB_TS, COMMANDS_RS, TAURI_CONF, MAIN_TSX, TRAY_RS, readJson, rustFnBody, COMPANION_ROW, COMPANION_UI_FORBIDDEN, COMPANION_VISIBILITY_TS, BACKUP_PREVIEW, BACKUP_SECTION, BACKUP_SUBNAV, BACKUP_SELECTION, APP_SETTINGS_SNAPSHOT, BACKUP_LOCALE_ZH, BACKUP_LOCALE_EN, BACKUP_RS, BACKUP_SECTIONS_RS, EXPORT_IMPORT_RS, CONFIG_RS, BACKGROUND_RS, TAURI_LIB_RS, SERVER_MAIN_RS, P5_PRODUCT_RS, P5_REGION_RS, P5_ACCOUNT_RS, P5_PROGRAMS_RS, P5_POOL_MOD_RS, P5_API_TS, P5_SERVER_RS, P5_API_CONTRACT_CJS, programSlotIds, P5_TRAE_ACCOUNT_RS, P5_SCHEDULER_RS, RECYCLE_SHEET, RECYCLE_ZH, RECYCLE_EN, P5_TRASH_IT, SESSIONS_PAGE, TRAE_SESSIONS_PAGE, SESSIONS_LOCALE_ZH, SESSIONS_LOCALE_EN, SESSION_REPLICAS_LIB, SESSION_REPLICA_VIEW, SESSION_RS, RESTART_CONFIRM_DIALOG, SWITCH_ACCOUNT_DIALOG, WB_ACCOUNTS_LOCALE_ZH, WB_ACCOUNTS_LOCALE_EN, SOURCE_ACCOUNT_PICKER, MIGRATION_SUMMARY, SESSION_TREE_LIB, USAGE_CHARTS, USAGE_CAPTION, USAGE_COMPONENTS, WB_LOCALE_EN, WB_OVERVIEW_ZH, usageSource, stubComponent, loadUsageComponent, collectElements, getSummary };
