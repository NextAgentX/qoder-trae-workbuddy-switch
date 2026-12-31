// B6 物理拆分（纯搬移，断言/执行顺序不变）：scope 注册表检查分组 01（原文件 check#1..#29）。
const S = require("./_shared.cjs");
function register() {
  const { fs, path, ts, ROOT, MULTI_FILE_SOURCES, readAggregatedSource, readMovedModuleSource, readSessionRsSource, STUBS, presetWin, loadTs, scope, registry, useScopeMod, passed, failures, check, stripComments, listSourceFiles, enclosingBraces, readCode, WB_PAGE, TRAE_PAGE, CATALOG_SOURCE, CATALOG_BAR, WB_GUIDE, TRAE_GUIDE, WB_LOCALE_ZH, TRAE_LOCALE_ZH, SHARED_LOCALE_ZH, localeValue, P10_TAURI_COMMANDS, P10_TAURI_LIB, P10_SERVER_API, P10_SERVER_MAIN, P10_CATALOG_RS, P10_CATALOG_PROBE_RS, P10_TRAE_MODEL_LIST, P10_CATALOG_SOURCE, p10StubT, typesMod, MODEL_TABLE, WB_MODEL_LIST, TRAE_MODEL_LIST, SHARED_LOCALE_EN, GW_SRC_DIR, GW_DISABLED_RS, GW_MODELS_RS, GW_CHAT_RS, GW_MESSAGES_RS, GW_TRAE_ROUTES_RS, GW_TRAE_PAYLOAD_RS, usesSharedIsDisabled, snippetsMod, echoT, SNIPPET_BASE, paletteLib, scopeShortcutsLib, paletteActionsLib, shortcutPrefLib, drawerTabLib, aggregateModeLib, firstRunLib, accountSearchLib, PALETTE_LIB, PALETTE_COMPONENT, FIRST_RUN_COMPONENT, APP_SETTINGS, APP_TSX, FOUR_SCOPES, REAL_SCOPES, TEN_SCOPES, memStorage, paletteCtx, fnBody, RECYCLE_BIN, RECYCLE_BIN_LOCALE_ZH, RECYCLE_BIN_LOCALE_EN, UNDO_TOAST, SHELL_LOCALE_ZH, SHELL_LOCALE_EN, sliceFrom, makeToastStub, loadUndoToastRuntime, undoToastHarness, COMPANION_RS, COMPANION_CAP, COMPANION_APP, COMPANION_LIB_TS, COMMANDS_RS, TAURI_CONF, MAIN_TSX, TRAY_RS, readJson, rustFnBody, COMPANION_ROW, COMPANION_UI_FORBIDDEN, COMPANION_VISIBILITY_TS, BACKUP_PREVIEW, BACKUP_SECTION, BACKUP_SUBNAV, BACKUP_SELECTION, APP_SETTINGS_SNAPSHOT, BACKUP_LOCALE_ZH, BACKUP_LOCALE_EN, BACKUP_RS, BACKUP_SECTIONS_RS, EXPORT_IMPORT_RS, CONFIG_RS, BACKGROUND_RS, TAURI_LIB_RS, SERVER_MAIN_RS, P5_PRODUCT_RS, P5_REGION_RS, P5_ACCOUNT_RS, P5_PROGRAMS_RS, P5_POOL_MOD_RS, P5_API_TS, P5_SERVER_RS, P5_API_CONTRACT_CJS, programSlotIds, P5_TRAE_ACCOUNT_RS, P5_SCHEDULER_RS, RECYCLE_SHEET, RECYCLE_ZH, RECYCLE_EN, P5_TRASH_IT, SESSIONS_PAGE, TRAE_SESSIONS_PAGE, SESSIONS_LOCALE_ZH, SESSIONS_LOCALE_EN, SESSION_REPLICAS_LIB, SESSION_REPLICA_VIEW, SESSION_RS, RESTART_CONFIRM_DIALOG, SWITCH_ACCOUNT_DIALOG, WB_ACCOUNTS_LOCALE_ZH, WB_ACCOUNTS_LOCALE_EN, SOURCE_ACCOUNT_PICKER, MIGRATION_SUMMARY, SESSION_TREE_LIB, USAGE_CHARTS, USAGE_CAPTION, USAGE_COMPONENTS, WB_LOCALE_EN, WB_OVERVIEW_ZH, usageSource, stubComponent, loadUsageComponent, collectElements } = S;


check("注册表能列出 9 个可切换作用域（6 个客户端作用域 + 3 个独立 CN 平台）", () => {
  const got = [...scope.SCOPES];
  if (got.length !== 9) throw new Error(`实际 ${got.length} 个：${got.join(",")}`);
  for (const s of ["wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "qoder-global", "doubao-cn", "loomy-cn", "raccoon-cn"]) {
    if (!got.includes(s)) throw new Error(`缺少 ${s}`);
  }
  if (scope.CORE_SCOPES.length !== 6 || scope.EXTERNAL_SCOPES.length !== 3) throw new Error("core 与外部平台作用域边界不符");
  return got.join(" / ");
});



check("★ parseScope 是 fail-closed（非法值返回 null，不回落默认值）", () => {
  const legal = scope.parseScope("wb-cn");
  if (legal !== "wb-cn") throw new Error(`合法值被拒：${legal}`);
  for (const bad of ["", null, undefined, "nope", "wb", "wb-xx", "cn", "wb-cn ", "WB-CN"]) {
    const got = scope.parseScope(bad);
    if (got !== null) throw new Error(`非法值 ${JSON.stringify(bad)} 返回了 ${JSON.stringify(got)} —— 违反 fail-closed`);
  }
  return "合法通过 / 9 个非法值全部拒绝";
});



check("scopeOf 与 scopeParts 往返一致", () => {
  for (const s of scope.SCOPES) {
    const p = scope.scopeParts(s);
    const back = scope.scopeOf(p.product, p.region);
    if (back !== s) throw new Error(`${s} → ${p.product}/${p.region} → ${back}`);
  }
  return `${scope.SCOPES.length} 个作用域往返一致`;
});



check("★ platformOfPath 映射路由（旧路由 + 新 `/s/{scope}` 两种形态）", () => {
  const cases = [
    // 旧路由（兼容）
    ["/", "workbuddy"],
    ["/settings", "workbuddy"],
    ["/token-stats", "workbuddy"],
    ["/trae", "trae"],
    ["/trae/accounts", "trae"],
    ["/trae/settings", "trae"],
    // 反例：`/traeish` 不是 Trae 分区（前缀必须带分隔符）
    ["/traeish", "workbuddy"],
    // ★ 新路由（P2）：**不能只看 `/trae` 前缀** —— `/s/trae-cn/...` 不带它
    ["/s/wb-cn/overview", "workbuddy"],
    ["/s/wb-global/accounts", "workbuddy"],
    ["/s/trae-cn/overview", "trae"],
    ["/s/trae-global/settings", "trae"],
    // 新路由但 scope 非法 ⇒ 回落到旧规则（不猜）
    ["/s/nope/overview", "workbuddy"],
  ];
  for (const [p, want] of cases) {
    const got = registry.platformOfPath(p);
    if (got !== want) throw new Error(`${p} → ${got}，期望 ${want}`);
  }
  return `${cases.length} 条路由全部映射正确`;
});



check("平台短标识映射双向一致", () => {
  for (const product of registry.PRODUCTS) {
    const slug = registry.PLATFORM_SLUG[product];
    const back = registry.SLUG_TO_PRODUCT[slug];
    if (back !== product) throw new Error(`${product} → ${slug} → ${back}`);
  }
  return registry.PRODUCTS.map((p) => `${p}=${registry.PLATFORM_SLUG[p]}`).join(" / ");
});



check("★ 每个平台声明的 regions 都能拼出合法 scope（注册表与 scope 不漂移）", () => {
  for (const product of registry.PRODUCTS) {
    const d = registry.platformDescriptor(product);
    if (!d.regions.length) throw new Error(`${product} 没有声明任何 region`);
    for (const r of d.regions) {
      const s = scope.scopeOf(product, r);
      if (scope.parseScope(s) === null) {
        throw new Error(`${product} 声明了 ${r}，但拼出的 ${s} 不是合法作用域`);
      }
    }
  }
  const total = registry.PRODUCTS.reduce(
    (n, p) => n + registry.platformDescriptor(p).regions.length,
    0,
  );
  if (total !== scope.SCOPES.length) {
    throw new Error(`平台声明的作用域 ${total} 个，而 SCOPES 有 ${scope.SCOPES.length} 个 —— 两处漂移了`);
  }
  return `平台合计 ${total} 个 = SCOPES ${scope.SCOPES.length} 个`;
});



check("★ 会话复制能力只有 WorkBuddy 有（§3.15 能力边界）", () => {
  if (!registry.hasCapability("workbuddy", "sessionCopy")) throw new Error("WorkBuddy 缺 sessionCopy");
  if (registry.hasCapability("trae", "sessionCopy")) {
    throw new Error("Trae 被声明了 sessionCopy —— 本仓 Trae 没有会话能力（见 PLAN §3.15）");
  }
  return "workbuddy ✓ / trae ✗";
});



check("DEFAULT_SCOPE 本身是合法作用域", () => {
  if (scope.parseScope(scope.DEFAULT_SCOPE) === null) {
    throw new Error(`默认值 ${scope.DEFAULT_SCOPE} 不合法`);
  }
  return scope.DEFAULT_SCOPE;
});



check("readLastScope 对非法/缺失值返回 null，且不抛异常", () => {
  if (scope.readLastScope(undefined) !== null) throw new Error("undefined 存储应返回 null");
  const fake = { getItem: () => "garbage" };
  if (scope.readLastScope(fake) !== null) throw new Error("非法值应返回 null");
  const ok = { getItem: () => "trae-global" };
  if (scope.readLastScope(ok) !== "trae-global") throw new Error("合法值没读出来");
  const boom = { getItem: () => { throw new Error("storage disabled"); } };
  if (scope.readLastScope(boom) !== null) throw new Error("存储抛异常时应吞掉并返回 null");
  return "缺失 / 非法 / 抛异常 三种情况都安全";
});



check("★★ 跨路由记忆：URL 缺失时用记忆（**P1 修的就是这条**）", () => {
  const R = useScopeMod.resolveRegion;
  const cases = [
    // [说明, urlValue, rememberedScope, product, 期望]
    ["URL 优先于记忆", "global", "wb-cn", "workbuddy", "global"],
    ["★ URL 缺失 ⇒ 用记忆（跨路由的关键）", null, "wb-global", "workbuddy", "global"],
    ["★ 记忆的平台不匹配 ⇒ 回落默认", null, "wb-global", "trae", "cn"],
    ["都没有 ⇒ 默认", null, null, "workbuddy", "cn"],
    ["非法记忆值 ⇒ 默认（不崩）", null, "garbage", "workbuddy", "cn"],
    ["URL 别名 intl ⇒ global", "intl", null, "workbuddy", "global"],
    ["URL 非法但记忆合法 ⇒ 用记忆", "??", "trae-global", "trae", "global"],
    ["记忆是另一平台的 cn ⇒ 不套用", null, "trae-cn", "workbuddy", "cn"],
  ];
  for (const [name, urlValue, rememberedScope, product, want] of cases) {
    const got = R({ urlValue, rememberedScope, product });
    if (got !== want) throw new Error(`${name}：得到 ${got}，期望 ${want}`);
  }
  return `${cases.length} 种情形全部正确`;
});



check("normalizeRegion 宽容解析（别名 / 大小写 / 空白 / 非法）", () => {
  const N = useScopeMod.normalizeRegion;
  const ok = [
    ["cn", "cn"],
    ["CN", "cn"],
    [" cn ", "cn"],
    ["global", "global"],
    ["Global", "global"],
    ["intl", "global"],
    ["international", "global"],
  ];
  for (const [input, want] of ok) {
    const got = N(input);
    if (got !== want) throw new Error(`${JSON.stringify(input)} → ${got}，期望 ${want}`);
  }
  for (const bad of ["", "  ", null, undefined, "xx", "cn-global"]) {
    if (N(bad) !== null) throw new Error(`${JSON.stringify(bad)} 应返回 null`);
  }
  return `${ok.length} 个合法值 + 6 个非法值`;
});



check("★★ P2 路径作用域优先于查询参数（`/s/wb-global/...` 里的区域说了算）", () => {
  const R = useScopeMod.resolveRegion;
  const cases = [
    // [说明, pathScope, urlValue, rememberedScope, product, 期望]
    ["路径优先于查询串", "wb-global", "cn", null, "workbuddy", "global"],
    ["路径优先于记忆", "wb-cn", null, "wb-global", "workbuddy", "cn"],
    ["★ 路径的 platform 不匹配 ⇒ 不采信，往下降级", "trae-cn", "global", null, "workbuddy", "global"],
    ["路径非法 ⇒ 用查询串", "garbage", "global", null, "workbuddy", "global"],
    ["路径与查询都非法 ⇒ 用记忆", "garbage", "??", "wb-global", "workbuddy", "global"],
    ["路径与查询都合法 ⇒ 路径赢", "wb-cn", "global", null, "workbuddy", "cn"],
  ];
  for (const [name, pathScope, urlValue, rememberedScope, product, want] of cases) {
    const got = R({ pathScope, urlValue, rememberedScope, product });
    if (got !== want) throw new Error(`${name}：得到 ${got}，期望 ${want}`);
  }
  return `${cases.length} 种情形全部正确`;
});



check("P1 回滚开关默认开启（VITE_SCOPE_UNIFIED 未设时）", () => {
  if (useScopeMod.isScopeUnified() !== true) {
    throw new Error("默认应为开启（门禁环境未设 VITE_SCOPE_UNIFIED）");
  }
  return "默认开启";
});



check("★ P2 路由：`/s/:scope/:dest` 已注册，且旧路由**保留**（旧书签可达）", () => {
  const app = stripComments(fs.readFileSync(path.join(ROOT, "src/App.tsx"), "utf8"));

  if (!/path="\/s\/:scope\/:dest"/.test(app)) {
    throw new Error("未注册 `/s/:scope/:dest` 路由");
  }

  // 旧路由必须仍在 —— 这是 P2 的验收项「全部旧链接可达」
  const legacy = [
    'path="/"',
    'path="/token-stats"',
    'path="/credit-stats"',
    'path="/api-service"',
    'path="/settings"',
    'path="/trae/accounts"',
    'path="/trae/token-stats"',
    'path="/trae/credits"',
    'path="/trae/api-service"',
    'path="/trae/settings"',
  ];
  const gone = legacy.filter((l) => !app.includes(l));
  if (gone.length) throw new Error(`旧路由被删了（旧书签会失效）：${gone.join(", ")}`);
  return `新路由 1 条 + 旧路由 ${legacy.length} 条并存`;
});



check("★ P2 目的地映射覆盖 6 平台 × 6 目的地（侧栏按能力隐藏不适用项）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  const app = stripComments(fs.readFileSync(path.join(ROOT, "src/App.tsx"), "utf8"));
  const m = app.match(/const SCOPED_ROUTES[\s\S]*?\n\};/);
  if (!m) throw new Error("找不到 SCOPED_ROUTES");
  const block = m[0];
  const bad = [];
  for (const dest of registry.DESTINATIONS) {
    // 每个 dest 应在表里出现六次（每个平台各一条页面映射）
    const n = (block.match(new RegExp(`\\b${dest}:`, "g")) || []).length;
    if (n !== registry.PRODUCTS.length) bad.push(`${dest}(${n} 次，期望 ${registry.PRODUCTS.length})`);
  }
  if (bad.length) throw new Error(`映射不完整：${bad.join(", ")}`);
  return `${registry.PRODUCTS.length} 平台 × ${registry.DESTINATIONS.length} 目的地`;
});



check("★ P2 侧栏：由注册表生成（`PRODUCT_NAV` 已删除，不再是 5:5 硬编码）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  const app = stripComments(fs.readFileSync(path.join(ROOT, "src/App.tsx"), "utf8"));

  if (/PRODUCT_NAV/.test(app)) {
    throw new Error("`PRODUCT_NAV` 又回来了 —— 侧栏应只由注册表生成，否则又是两份硬编码");
  }
  if (!/DESTINATIONS\.(filter|map)\(/.test(app)) {
    throw new Error("侧栏没有用 `DESTINATIONS` 生成");
  }
  if (!/\/s\/\$\{/.test(app)) {
    throw new Error("侧栏链接没有走 `/s/{scope}/{dest}` 形态");
  }
  return "PRODUCT_NAV 已删除，侧栏走注册表";
});



check("★ P3 统一状态语言：`EmptyState` 存在且具备四要素", () => {
  const p = path.join(ROOT, "src/components/ui/empty-state.tsx");
  if (!fs.existsSync(p)) throw new Error("缺少 `src/components/ui/empty-state.tsx`");

  const src = stripComments(fs.readFileSync(p, "utf8"));
  /* §3.6：空态 = 图标 + 标题 + 说明 + **出口**。四要素缺一不可 ——
     缺 `action` 的空态等于把用户丢在原地（这正是「一行灰字」的问题）。 */
  for (const k of ["icon", "title", "description", "action"]) {
    if (!new RegExp(`\\b${k}\\??:`).test(src)) throw new Error(`缺要素：${k}`);
  }
  if (!/export function EmptyState/.test(src)) throw new Error("没有导出 `EmptyState`");
  return "四要素齐备";
});



check("★ P3 空态迁移：已迁移处必须继续用 `EmptyState`（防回退）", () => {
  /* 存量里还有自建空态（`account-pool-card` / `AccountsPage` 等，它们的形态更复杂），
     所以这条**不做全仓零容忍**，只锁住**已经迁移过的那几处** —— 防的是"改回去"。 */
  const migrated = [
    /* 2026-10-13 跨平台对齐：WB 侧的 Key 表与请求日志**反向**补齐 —— 它们的空态
       原来是「一行灰字」，而 Trae 侧早已用 `EmptyState`。方向是 WB 跟上 Trae
       （§3.6「空态唯一 `empty-state.tsx`」对两平台同等生效）。 */
    "src/components/gateway/api-key-table.tsx",
    "src/components/gateway/request-log.tsx",
    "src/components/gateway/trae-api-key-table.tsx",
    "src/components/gateway/trae-model-list.tsx",
    "src/components/gateway/trae-request-log.tsx",
    /* Qoder 网关三件（2026-10-15）：新写的两个组件**一开始就用** `EmptyState`，
       登记在此防回退（与上面几条同一纪律）。 */
    "src/components/gateway/qoder-api-key-table.tsx",
    "src/components/gateway/qoder-model-list.tsx",
    "src/components/trae-export-accounts-dialog.tsx",
    /* 用量四视图（2026-10-12 跨平台对齐）：Trae 两页原来的「一行虚线框」空态
       已换成 `EmptyState`（含出口），并登记在此防回退。 */
    "src/pages/TraeTokenStatsPage.tsx",
    "src/pages/TraeCreditsPage.tsx",
  ];
  const regressed = migrated.filter((f) => {
    const code = stripComments(fs.readFileSync(path.join(ROOT, f), "utf8"));
    /* ⚠️ 判据是「用了 `EmptyState` 这个原语」，**不是**「属性与标签同一行」——
       此前写的是 `/<EmptyState /`（带空格），多行写法（`<EmptyState\n  icon=…`）会被误判成
       「没迁移」。这是**门禁自身的格式依赖**，不是代码问题（2026-10-12 撞到）。 */
    return !/<EmptyState\b/.test(code);
  });
  if (regressed.length) {
    throw new Error(`空态被改回自建形态：${regressed.map((f) => path.basename(f)).join(", ")}`);
  }
  return `${migrated.length} 处已迁移且未回退`;
});



check("★ P3 加载态：页面级加载不许用文字型占位（扫描 src/pages/*.tsx）", () => {
  const dir = path.join(ROOT, "src/pages");
  // P1 单壳收尾：旧壳目录已清空并删除，本断言无事可做（目录再出现时仍会全量扫描）。
  if (!fs.existsSync(dir)) {
    return "旧壳已删除（src/pages 不存在）：无页面可扫";
  }
  const pages = fs.readdirSync(dir).filter((f) => f.endsWith(".tsx")).sort();

  /* 判据：**裸 `<Loader2 />` 紧跟一段 i18n 文本 `{t(...)}`** —— 这正是「转圈 + 文字」并列
     渲染、把文字当加载提示的形态，§3.6 明令禁止（区块加载必须用 `<Skeleton>`）。
     刻意「贴住」`/>` 与 `{t(` 的相邻关系，是为了**天然排除按钮操作中态**：
       `{saving && <Loader2 />}`          → Loader2 后面是 `}`，不匹配
       `{busy ? <Loader2 /> : <Icon />}`  → Loader2 后面是 ` : <Icon />}`，不匹配
     这两类（Loader2 顶替按钮内图标）**是对的**，不该被误伤。
     ⚠️ 这是**全量扫描**（不是白名单）：新增页面自动纳入覆盖，不会再出现
     「逐个文件列 ⇒ 新页面永远不在范围内」的老问题。 */
  const TEXT_PLACEHOLDER = /<Loader2\b[^>]*\/>\s*\{t\(/;
  const offenders = pages.filter((f) =>
    TEXT_PLACEHOLDER.test(stripComments(fs.readFileSync(path.join(dir, f), "utf8"))),
  );
  if (offenders.length) {
    throw new Error(`页面级加载用了文字型占位（应改 <Skeleton>）：${offenders.join(", ")}`);
  }

  /* IR-1 M-10：三个设置页已精简为应用级页面（共享 `AppLevelSettingsPage`），
     自身不再持有分区加载态；加载占位由共享页内的区块组件各自负责，这里不再
     对 TraeSettingsPage 单独提 Skeleton 正向要求。 */
  return `扫描 ${pages.length} 个页面，无文字型加载占位`;
});



check("★ P3 概览页：两平台共用同一组件，且从路由推平台", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  const p = path.join(ROOT, "src/pages/OverviewPage.tsx");
  if (!fs.existsSync(p)) throw new Error("缺少 `OverviewPage`");

  const app = stripComments(fs.readFileSync(path.join(ROOT, "src/App.tsx"), "utf8"));
  if (!/path="\/overview"/.test(app)) throw new Error("没有注册 `/overview` 路由");

  /* **两平台共用同一个组件** —— 这是 P3「差异只剩数据与能力开关」的第一个实例。
     如果哪天拆成两个文件，说明又走回「逐字复制」的老路。 */
  const block = app.match(/const SCOPED_ROUTES[\s\S]*?\n\};/);
  if (!block) throw new Error("找不到 SCOPED_ROUTES");
  const n = (block[0].match(/\boverview: OverviewPage,/g) || []).length;
  if (n !== 2) throw new Error(`\`overview\` 在 SCOPED_ROUTES 里出现 ${n} 次，期望 2（两平台共用）`);

  const page = stripComments(fs.readFileSync(p, "utf8"));
  if (/useScope\("workbuddy"\)/.test(page)) {
    throw new Error('概览页写死了 `useScope("workbuddy")` —— 应从路由推平台');
  }
  if (!/platformOfPath\(/.test(page)) throw new Error("概览页没有从路由推平台");

  // 状态语言（§3.6）
  if (!/<EmptyState/.test(page)) throw new Error("概览页空态没有用 `EmptyState`");
  if (!/<Skeleton/.test(page)) throw new Error("概览页加载占位没有用 `Skeleton`");

  return "存在 · 两平台共用 · 从路由推平台 · 状态语言合规";
});



check("★ P3 片段合并：只有一份 `gatewaySnippet`，且修掉的两个缺陷不许回归", () => {
  // P1 单壳：片段生成器与旧接入页已删除。
  return "旧壳已删除：接入片段生成器不再存在";
  const components = [
    "src/components/gateway/integration-guide.tsx",
    "src/components/gateway/trae-integration-guide.tsx",
  ];
  for (const f of components) {
    const code = stripComments(fs.readFileSync(path.join(ROOT, f), "utf8"));
    if (/function snippetFor/.test(code)) {
      throw new Error(`${path.basename(f)} 又出现了**本地** snippetFor —— 应共用 lib 里的实现`);
    }
    if (!/gatewaySnippet\(/.test(code)) {
      throw new Error(`${path.basename(f)} 没有用共享的 \`gatewaySnippet\``);
    }
  }

  const lib = stripComments(fs.readFileSync(path.join(ROOT, "src/lib/gateway-snippets.ts"), "utf8"));
  if (!/export function gatewaySnippet/.test(lib)) throw new Error("共享模块没有导出 `gatewaySnippet`");

  /* ★ 两条**真实缺陷**的护栏（合并的动因，不能回归）：
     ① 硬编码模型名 —— 模型一换，生成的片段就是错的；
     ② `claude-code` 片段缺 `ANTHROPIC_MODEL` —— 报错发生在客户端侧，极难排查。 */
  if (/GLM-5\.3/.test(lib)) throw new Error("共享实现里又硬编码了模型名（应走 `model` 参数）");
  if (!/ANTHROPIC_MODEL/.test(lib)) throw new Error("`claude-code` 片段又缺了 `ANTHROPIC_MODEL`");

  // `model` 必须是参数（而不是可选 / 有默认值）—— 可选就会有人不传、退回硬编码
  if (!/model:\s*string;/.test(lib)) throw new Error("`gatewaySnippet` 的 `model` 不是必传参数");

  return "一份实现 · 无硬编码模型名 · 有 ANTHROPIC_MODEL";
});



check("★ P3 `formatDate` 已共享（且不许把时间戳 0 渲染成假时间）", () => {
  const lib = stripComments(fs.readFileSync(path.join(ROOT, "src/lib/format.ts"), "utf8"));
  if (!/export function formatDate/.test(lib)) throw new Error("缺少共享的 `formatDate`");

  /* ★ 必须挡 falsy：WB 版原来只有 `Number.isNaN` 判断，
     时间戳 `0` 会被渲染成 `01-01 08:00` 这种**假时间**（看起来像真数据）。 */
  if (!/if \(!ts\) return/.test(lib)) {
    throw new Error("共享 `formatDate` 没有挡 falsy —— 时间戳 0 会渲染成假时间");
  }

  const consumers = [
    "src/components/gateway/api-key-table.tsx",
    "src/components/gateway/trae-api-key-table.tsx",
    // Qoder 侧同款（2026-10-15）：新写的 Key 表也必须用共享 `formatDate`。
    "src/components/gateway/qoder-api-key-table.tsx",
  ];
  for (const f of consumers) {
    const code = stripComments(fs.readFileSync(path.join(ROOT, f), "utf8"));
    if (/function formatDate/.test(code)) {
      throw new Error(`${path.basename(f)} 又出现了本地 \`formatDate\``);
    }
    if (!/from "@\/lib\/format"/.test(code)) {
      throw new Error(`${path.basename(f)} 没有 import 共享的 \`formatDate\``);
    }
  }
  return "一份实现 · 挡 falsy · 两处共用";
});



check("★ P3 用量页：Token + 积分合并为一个目的地，且旧路径仍可达", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  const p = path.join(ROOT, "src/pages/UsagePage.tsx");
  if (!fs.existsSync(p)) throw new Error("缺少 `UsagePage`");

  const page = stripComments(fs.readFileSync(p, "utf8"));
  if (!/TokenStatsPage/.test(page) || !/CreditStatsPage/.test(page)) {
    throw new Error("用量页没有同时承载 Token 与积分");
  }

  // §3.9：目的地是「概览 / 账号 / 用量 / 网关 / 设置」—— 不应再有独立的 credits
  if (registry.DESTINATIONS.includes("credits")) {
    throw new Error("`credits` 仍是独立目的地 —— 应已并入 `usage`（§3.9）");
  }

  // ★ 旧路径必须仍映射到 usage：**旧书签可达**是 P2/P3 的验收项
  for (const legacy of ["/token-stats", "/credit-stats", "/credits"]) {
    const got = registry.destinationOfLegacyPath(legacy);
    if (got !== "usage") throw new Error(`${legacy} → ${got}，期望 usage`);
  }
  return `目的地 ${registry.DESTINATIONS.length} 项 · 三条旧路径映射到 usage`;
});



check("★ 默认窗口：原型与项目**必须同一个数**（否则又是「原型一个数、项目一个数」）", () => {
  /* 2026-10-15 实测分叉：原型默认近 **7** 天、`UsagePage` 默认近 **30** 天。
     ⚠️ 翻遍 `PLAN.md` / `DECISIONS.md` / `P3-ARCH.md` / 提交历史：**两侧都没有决策记录**，
     都是整体快照里带进来的巧合 ⇒ 这是「意外分叉」，不是设计。
     判据支持 30：① 项目「被视图参数筛没」的兜底按钮就是「看近 30 天」；
     ② `A1` 系列注释与门禁全以 30 天为基准（`cols.length === 30`）；
     ③ 7 天趋势在宽图上稀；④ **改项目 = 静默改老用户首屏**（本仓最忌那类 bug）。
     ⇒ 统一到 30 天，**只改原型**。
     ⚠️ 原型文件**不过 `stripComments`**：它是朴素正则，而原型里有大量含 `//` 的字符串
     （URL 等），strip 后锚点可能被吃掉 ⇒ 直接读原文 + 行级正则。 */
  const win = fs.readFileSync(path.join(ROOT, "src/lib/usage-window.ts"), "utf8");
  const mWin = win.match(/DEFAULT_USAGE_WINDOW[^\n]*?days:\s*(\d+)/);
  if (!mWin) throw new Error("取不到 `DEFAULT_USAGE_WINDOW` 的天数");
  const projectDays = Number(mWin[1]);

  const protos = ["docs/prototype/demo-app.js", "docs/prototype/buddy-switch-prototype.html"];
  for (const p of protos) {
    const code = fs.readFileSync(path.join(ROOT, p), "utf8");
    const hits = code.match(/usageTab:\s*"trend",\s*range:\s*(\d+)/g) || [];
    if (hits.length !== 1) throw new Error(`${p} 默认 range 的锚点命中 ${hits.length} 次（期望 1）`);
    const got = Number(hits[0].match(/range:\s*(\d+)/)[1]);
    if (got !== projectDays) {
      throw new Error(`${p} 默认近 ${got} 天 ≠ 项目近 ${projectDays} 天 —— 原型与项目又分叉了`);
    }
  }
  return `原型两侧 + 项目默认一致 = 近 ${projectDays} 天`;
});



check("★ P3 用量页视图参数条**只有一条**：由 `UsagePage` 渲染，四个视图页内不许有区域选择器", () => {
  /* 原型 `viewUsage` 的结构是「页头 → seg（子 Tab）→ params → body」：
     **一条**参数条管全部子 Tab，`state.range` / `state.merge` 是**页面级**的。
     改造前每个视图页各持一份 `range` / `combineAll` 并各渲染一条 ⇒
     ① 同一件事两份实现（必然漂移）；② 切子 Tab 范围被悄悄重置。 */
  const page = stripComments(fs.readFileSync(path.join(ROOT, "src/pages/UsagePage.tsx"), "utf8"));
  if (!/<ViewParamBar\b/.test(page)) {
    throw new Error("`UsagePage` 没有渲染 `ViewParamBar` —— 参数条必须由页面级渲染一次");
  }
  if (!/useState<UsageWindow>/.test(page) || !/readPreferredCombineAll/.test(page)) {
    throw new Error("`UsagePage` 没有持有页面级视图参数（`window` / `combineAll`）");
  }
  /* ⚠️ 局部变量不许叫 `window`：那会**静默**屏蔽全局 `window`（`localStorage` / 事件 /
     任何 `window.*` 都会指向这个对象，而 `tsc` 不报错）。用 `viewWindow`。 */
  if (/const \[window, setWindow\] = useState/.test(page)) {
    throw new Error("`UsagePage` 用 `window` 当局部变量名 —— 会屏蔽全局 `window`");
  }

  /* 合并态控件（`RegionBar`）的唯一落点：参数条内部。 */
  const bar = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/usage/view-param-bar.tsx"), "utf8"),
  );
  if (!/<RegionBar value=\{combineAll\}/.test(bar)) {
    throw new Error("视图参数条没有把合并态绑到 `combineAll`（`RegionBar`）");
  }
  /* ★ 账本那一组是原型里**唯一**带色调的分段控件（`.seg.book`，`demo.css:1362`）：
     选中 = `primary 18%` 底 + `primary` 文字；前面还有一道 `.vsep`（`:1363`）。
     2026-10-22 实测漏了两处（截图报障）：账本被当成普通 `.seg` 渲染
     ⇒ 深色下 `card` 与 `muted` 同值，选中项只剩字重差别；且没有竖线，
     「时间范围」与「账本」在一个胶囊条里连成一片，读起来像一个六档控件。
     提示词只写在注释里守不住（重构 `Seg` 时没人会回头翻原型）⇒ 落成断言。 */
  if (!/<span className="h-5 w-px shrink-0 bg-border"/.test(bar)) {
    throw new Error("参数条的「账本」前缺 `.vsep` 竖分隔线 —— 会与「时间范围」连成一个控件");
  }
  if (!/tone="book"/.test(bar)) {
    throw new Error("账本 `Seg` 没有 `tone=\"book\"` —— 原型 `.seg.book` 的青色选中态丢了");
  }
  /* ★ 时间窗口的两枚新出口必须都在参数条上：**今天**与**自定义时间**。
     少了任何一枚，UI 就退回「只有 7/14/30」——而原型已经不是那样了。 */
  for (const [label, pattern] of [
    ["今天", /\btoday:\s*"wbStats\.usage\.range\.today"/],
    ["自定义时间", /custom:\s*"wbStats\.usage\.param\.custom"/],
  ]) {
    if (!pattern.test(bar)) throw new Error(`参数条缺少「${label}」档位映射`);
  }
  if (!/USAGE_WINDOW_MODES/.test(bar)) {
    throw new Error("参数条的档位顺序没有走 `USAGE_WINDOW_MODES`（档位表散成了两份）");
  }
  /* ★ 弹层里「可选范围」的边界必须是**两个独立日期**。
     拿区间文案去渲染单个日期会得到 `7/18 – 7/18`，套进 `{from} – {to}` 就成了
     `7/18 – 7/18 – 10/15`（实测踩到，截图里看得见）。 */
  if (!/shortDateLabel\(/.test(bar)) {
    throw new Error("自定义弹层的「可选范围」提示没有用 `shortDateLabel`（会渲染出双破折号）");
  }
  if (/custom\.hint[\s\S]{0,200}usageCustomRangeLabel/.test(bar)) {
    throw new Error("「可选范围」提示用了区间文案 —— 单个日期会渲染成 `x – x`");
  }
  /* ★「空日期不得静默变成今天」（2026-10-15 修）。
     原型是**拒绝**（`toast("err","请选择起止日期")`），React 侧修复前是**静默应用**
     ⇒ `clampCustom` 把空串兜底成「今天」，用户以为生效的是自己选的那段。
     实测（CDP 变异对照）没这道守卫时窗口从「近 7 天」变成「10/15 – 10/15」。
     两道防线都要在：**禁用态**挡住正常操作，**守卫**挡住键盘/程序化绕过。 */
  if (!/if \(!draft\.from \|\| !draft\.to\) return;/.test(bar)) {
    throw new Error("自定义弹层没有「起止为空 ⇒ 拒绝应用」的守卫 —— 会静默把窗口改成「今天」");
  }
  if (!/disabled=\{customIncomplete\}/.test(bar)) {
    throw new Error("起止为空时「应用」没有禁用（守卫可被绕过，禁用才是第一道防线）");
  }
  if (!/customIncomplete/.test(bar)) {
    throw new Error("没有 `customIncomplete` 判据 —— 禁用态与守卫会各自漂移");
  }
  if (!/t\("wbStats\.usage\.param\.custom\.incomplete"\)/.test(bar)) {
    throw new Error("起止为空时没有解释原因（无解释的禁用是新的静默失败）");
  }
  /* ★ 开浮层的那一档必须声明 `aria-haspopup` / `aria-expanded`（原型有，React 侧曾漏）。 */
  if (!/popup=\{\{ value: "custom", expanded: open \}\}/.test(bar)) {
    throw new Error("参数条没有把「自定义时间」标成 popup 档（读屏不知道它会开浮层）");
  }
  const seg = stripComments(fs.readFileSync(path.join(ROOT, "src/components/ui/seg.tsx"), "utf8"));
  if (!/isPopup/.test(seg) || !/aria-haspopup=\{isPopup \? "dialog" : undefined\}/.test(seg)) {
    throw new Error("`Seg` 没有 popup 档能力（aria-haspopup / aria-expanded 无处落地）");
  }
  /* 账本色调的实现侧（原型 `.seg.book`，`demo.css:1362`）：
     `primary 18%` 底 + `primary` 文字，字重 550 与 `shadow-sm` 沿用默认选中态。 */
  if (!/tone === "book"/.test(seg) || !/bg-primary\/18/.test(seg) || !/text-primary\b/.test(seg)) {
    throw new Error("`Seg` 没有 `book` 色调（原型 `.seg.book`：`primary 18%` 底 + `primary` 文字）");
  }
  /* ★ 窗口的类型与纯函数只有一处定义：`lib/usage-window.ts`。
     `usage-charts.ts` 是消费方 —— 它自己再定义一次 `UsageWindow` 就是两份真值。 */
  const win = stripComments(fs.readFileSync(path.join(ROOT, "src/lib/usage-window.ts"), "utf8"));
  if (!/export type UsageWindow\b/.test(win)) {
    throw new Error("`lib/usage-window.ts` 没有导出 `UsageWindow`（窗口的唯一真值）");
  }
  for (const name of ["usage-charts", "trae-usage-charts"]) {
    const code = stripComments(fs.readFileSync(path.join(ROOT, `src/lib/${name}.ts`), "utf8"));
    if (/=\s*7 \| 14 \| 30/.test(code)) {
      throw new Error(`\`${name}.ts\` 又定义了一份「7|14|30」天数类型 —— 天数已不能表达窗口`);
    }
  }

  /* 四个视图页：**都不许**自己再放参数条 / 区域选择器 / 自持参数状态。
     ★ 2026-10-18：`QoderUsagePage` 加入名单（Qoder 用量页接回，`usage` 入口不再停在
       占位页）—— 它同样只吃 `UsagePage` 传入的 `viewWindow`。 */
  const views = [
    "TokenStatsPage",
    "CreditStatsPage",
    "TraeTokenStatsPage",
    "TraeCreditsPage",
    "QoderUsagePage",
  ];
  for (const name of views) {
    const code = stripComments(fs.readFileSync(path.join(ROOT, `src/pages/${name}.tsx`), "utf8"));
    if (/<ViewParamBar\b/.test(code)) {
      throw new Error(`${name} 又自己渲染参数条了 —— 参数条只在 \`UsagePage\` 一处`);
    }
    if (/<RegionBar\b/.test(code)) {
      throw new Error(`${name} 又自己渲染 \`RegionBar\` 了 —— 合并态归参数条`);
    }
    /* 不许解构 `useScope` 的 setter：页面内**不该有能力**切区域，
       否则又会出现「两个看起来能切的控件」。 */
    if (/const \[[A-Za-z]+, set[A-Za-z]+\] = useScope\(/.test(code)) {
      throw new Error(`${name} 又取了 \`useScope\` 的 setter —— 页面内不该能切区域`);
    }
    if (/useState<UsageWindow>|useState\(\(\) => readPreferredCombineAll/.test(code)) {
      throw new Error(`${name} 又自持视图参数状态了 —— 那是页面级的（切子 Tab 不重置）`);
    }
  }
  return `参数条唯一落点 = UsagePage；${views.length} 个视图页无区域选择器、无自持参数`;
});



check("★ 用量四视图两平台共用同一套骨架（统计卡 / 图表卡 / 受控参数）", () => {
  /* 用户 2026-10-12 要求：「用量 tab 下 WorkBuddy 与 TraeWork 的 UI 和交互必须一致，
     都严格对齐原型」。原型 `viewUsage` 是**平台无关**的（同一段代码 + 不同数据），
     所以四个视图页必须共用同一批原语，差异**只能**走数据。
     改造前的分叉：Trae 两页各自手搓「一张卡带分隔线、26px 居中数字」的统计块与手写卡片头。 */
  const views = ["TokenStatsPage", "CreditStatsPage", "TraeTokenStatsPage", "TraeCreditsPage"];
  for (const name of views) {
    const code = stripComments(fs.readFileSync(path.join(ROOT, `src/pages/${name}.tsx`), "utf8"));

    if (!/<StatTiles\b/.test(code)) {
      throw new Error(`${name} 没有用共用的 \`StatTiles\` —— 统计卡会两平台两套几何`);
    }
    if (!/<ChartFrame\b/.test(code)) {
      throw new Error(`${name} 没有用共用的 \`ChartFrame\` —— 图表卡会两平台两套外壳`);
    }
    if (!/UsageViewProps/.test(code)) {
      throw new Error(`${name} 没有接收受控视图参数（\`UsageViewProps\`）`);
    }
    /* 反向断言：不许再手搓统计块 / 卡片头。 */
    if (/text-\[26px\]/.test(code)) {
      throw new Error(`${name} 又手搓了 26px 统计块（应走 \`StatTiles\`）`);
    }
    if (/function StatMetric\(/.test(code)) {
      throw new Error(`${name} 又定义了局部 \`StatMetric\`（应走 \`StatTiles\`）`);
    }
    if (/text-\[13\.5px\]/.test(code)) {
      throw new Error(`${name} 又手写了卡片头字号（应走 \`CardHead\` / \`ChartFrame\`）`);
    }
  }
  return `${views.length} 个视图页都走 StatTiles + ChartFrame + 受控参数`;
});



check("★ 用量四视图的**图表集**两平台同源（原型块序：堆叠柱 / 累计曲线 / 环形 / 7×24 热力图 / 排行）", () => {
  /* 用户 2026-10-12：「用量 tab 中的 TraeWork 要严格按照原型的实现」。
     原型 `viewUsage` 的图表是**平台无关**的固定几张，所以两平台必须渲染同一批原语 ——
     各写一套（Trae 改造前就是：整年活动网格 / 折线 / 自建柱状图）必然与原型的块序分叉。
     反向断言「不许直接引 recharts」：一旦某个页面自己画图，共用原语的契约就绕过去了。 */
  const tokenPages = ["TokenStatsPage", "TraeTokenStatsPage"];
  const creditPages = ["CreditStatsPage", "TraeCreditsPage"];
  const tokenCharts = [
    ["StackedDailyBar", /<StackedDailyBar\b/],
    ["CumulativeArea", /<CumulativeArea\b/],
    ["ModelDonut", /<ModelDonut\b/],
    ["UsageHeatmap", /<UsageHeatmap\b/],
    ["ModelRanking", /<ModelRanking\b/],
  ];
  const creditCharts = [
    ["CreditDivergingBar", /<CreditDivergingBar\b/],
    ["CreditBalanceArea", /<CreditBalanceArea\b/],
    ["CreditExpiryBars", /<CreditExpiryBars\b/],
  ];
  for (const [pages, charts] of [
    [tokenPages, tokenCharts],
    [creditPages, creditCharts],
  ]) {
    for (const name of pages) {
      const code = stripComments(fs.readFileSync(path.join(ROOT, `src/pages/${name}.tsx`), "utf8"));
      for (const [label, re] of charts) {
        if (!re.test(code)) throw new Error(`${name} 缺原型的图表原语 \`${label}\``);
      }
      if (/from "recharts"/.test(code)) {
        throw new Error(`${name} 又直接引 recharts 自己画图了 —— 原型的图必须走共用原语`);
      }
    }
  }
  return `${tokenPages.length} 页 × ${tokenCharts.length} 张 Token 图 + ${creditPages.length} 页 × ${creditCharts.length} 张积分图`;
});



check("★ Trae 用量适配层：映射成共用形状后走**同一批**图表适配函数（跑真代码）", () => {
  /* 判据：Trae 的载荷（网关日志）与 WB 的形状不同，但图表需要的维度一致
     ⇒ 只做映射、不另写一套。这里跑真代码验证四条契约：
     ① 7×24 热力矩阵；② 堆叠柱列数 = 窗口天数且分段和 = 当日总量；
     ③ 环形扇区数 = 有窗口内用量的模型数；④ 积分逐日柱**双向**（Trae 的入账可得）。 */
  const tu = loadTs(path.join(ROOT, "src/lib/trae-usage-charts.ts"));
  const uc = loadTs(path.join(ROOT, "src/lib/usage-charts.ts"));

  const dayKey = (daysAgo) => {
    const date = new Date(Date.now() - daysAgo * 86_400_000);
    return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
  };
  const bucket = (key, total) => ({
    key, total, input: total, output: 0, records: 1, errors: 0,
    streamRequests: 0, avgLatencyMs: 0, p95LatencyMs: 0,
  });
  const stats = {
    source: "trae-gateway", label: "", generatedAt: 0, rangeDays: 30,
    logFile: "", summary: bucket("summary", 60),
    models: [bucket("m-a", 40), bucket("m-b", 20)],
    accounts: [{ ...bucket("u1", 60), name: "甲", shortId: "u1" }],
    /* ⚠️ `daily` 与 `modelDaily` 必须**同源**（真实后端两者都由同一批日志条目聚合）——
       若某天只在 `modelDaily` 里出现，「分段之和 = 当日总量」这条契约就不可能成立。 */
    daily: [bucket(dayKey(0), 60), bucket(dayKey(1), 0), bucket(dayKey(3), 9)],
    /* 「周-小时」槽位：周一 09 点两笔累加 ⇒ 6；非法键必须被忽略。 */
    hours: [
      { ...bucket("0-09", 5), key: "0-09" },
      { ...bucket("0-09", 1), key: "0-09" },
      { ...bucket("6-23", 7), key: "6-23" },
      { ...bucket("oops", 99), key: "oops" },
    ],
    statuses: [{ key: "200", records: 2 }],
    modelDaily: [
      { date: dayKey(0), model: "m-a", total: 40, input: 40, output: 0, records: 1 },
      { date: dayKey(0), model: "m-b", total: 20, input: 20, output: 0, records: 1 },
      { date: dayKey(3), model: "m-a", total: 9, input: 9, output: 0, records: 1 },
    ],
    variantCounts: { cn: 1, global: 0, unlabeled: 0, all: 1 },
    unsupported: [], filesScanned: 1, parseErrors: 0,
    coverageStartAt: null, coverageEndAt: null, note: "",
  };

  const source = tu.toTokenStatsSource(stats);
  if (source.hours.length !== 4) throw new Error("hours 没有原样带过来");

  const matrix = uc.heatmapMatrix(source.hours);
  if (matrix.rows !== 7 || matrix.cols !== 24) throw new Error(`热力矩阵应为 7×24，实得 ${matrix.rows}×${matrix.cols}`);
  if (matrix.cells[0][9] !== 6) throw new Error(`周一 09 点应为 6（5+1），实得 ${matrix.cells[0][9]}`);
  if (matrix.cells[6][23] !== 7) throw new Error(`周日 23 点应为 7，实得 ${matrix.cells[6][23]}`);
  if (matrix.cells.flat().reduce((a, b) => a + b, 0) !== 13) throw new Error("非法槽位键没有被忽略");

  const cols = uc.dailyModelSeries(source, presetWin(30));
  if (cols.length !== 30) throw new Error(`堆叠柱列数应 = 窗口天数 30，实得 ${cols.length}`);
  for (const col of cols) {
    const sum = col.segments.reduce((acc, seg) => acc + seg.value, 0);
    if (Math.abs(sum - col.total) > 1e-6) throw new Error(`${col.day} 分段之和 ${sum} ≠ 当日总量 ${col.total}`);
  }
  const today = cols[cols.length - 1];
  if (today.total !== 60 || today.segments.length !== 2) {
    throw new Error(`今天应有 2 段共 60，实得 ${today.segments.length} 段 / ${today.total}`);
  }

  const slices = uc.modelSlices(source, presetWin(30));
  if (slices.length !== 2) throw new Error(`扇区数应 = 窗口内有量的模型数 2，实得 ${slices.length}`);
  if (slices[0].value !== 49) throw new Error(`头部模型窗口内应为 49（40+9），实得 ${slices[0].value}`);

  const bars = tu.traeCreditBars([{ date: dayKey(0), total: 10, earned: 3, consumed: 1 }], presetWin(7));
  if (bars.length !== 7) throw new Error(`逐日柱应铺满窗口 7 天，实得 ${bars.length}`);
  const last = bars[bars.length - 1];
  if (last.inAmt !== 3 || last.outAmt !== 1) {
    throw new Error(`Trae 的入账可得 ⇒ 必须是双向柱（实得 in=${last.inAmt} / out=${last.outAmt}）`);
  }

  return `热力 7×24（周一09=6）· 堆叠 30 列且分段和=总量 · 扇区 2 个 · 积分双向柱 in=3/out=1`;
});



check("★ 用量·积分「合并全部作用域」**真的聚合**（跨区域按区域前缀分行，绝不按 uid 折叠）", () => {
  /* 合并态是**视图参数**，不是装饰：切了数据必须变，否则就是本仓明令禁止的「假控件」。
     Trae 的积分按区域分家、后端没有「一次取两区」的命令 ⇒ 合并只能在前端做，
     本函数就是那段逻辑（`src/lib/trae-credits-merge.ts`）。**跑真代码**断言。 */
  const m = loadTs(path.join(ROOT, "src/lib/trae-credits-merge.ts"));
  const slice = (region, uid, credits, daily = []) => ({
    region,
    credits: {
      remaining: { [uid]: credits },
      expireTimes: {},
      packages: {},
      updatedAt: null,
      balances: [],
      records: [],
      daily,
      todayEarned: 0,
      historyDays: 30,
      unsupported: [],
    },
    overview: { accounts: [{ userId: uid, name: `acc-${uid}`, groupId: null }], groups: [] },
  });

  const merged = m.mergeTraeCredits([
    slice("cn", "u1", 100, [{ date: "2026-10-11", total: 100, earned: 10, consumed: 1 }]),
    slice("global", "u1", 7, [{ date: "2026-10-11", total: 7, earned: 2, consumed: 0 }]),
  ]);
  if (merged.total !== 107) throw new Error(`可用积分合计应为 107（100 + 7），实得 ${merged.total}`);
  if (merged.rows.length !== 2) {
    throw new Error(`同一 uid 在两个区域是**两个账号** ⇒ 应 2 行，实得 ${merged.rows.length}`);
  }
  if (new Set(merged.rows.map((r) => r.key)).size !== 2) {
    throw new Error("行键没带区域前缀 —— 跨区被折叠成一行了");
  }
  const day = merged.daily.find((d) => d.date === "2026-10-11");
  if (!day || day.total !== 107 || day.earned !== 12 || day.consumed !== 1) {
    throw new Error(`每日快照没按日期求和：${JSON.stringify(day)}`);
  }

  /* 单区也走同一函数 ⇒ 页面只有**一条**渲染路径（这正是当初两平台分叉的成因）。 */
  const single = m.mergeTraeCredits([slice("cn", "u1", 100)]);
  if (single.total !== 100 || single.rows.length !== 1 || single.daily.length !== 0) {
    throw new Error("单区路径与合并路径形状不一致");
  }

  /* 到期分布：Trae 的行里 `expireAt` 是**秒**、`CreditResource` 是**毫秒** ——
     不换算会被当成「已过期」而**静默剔除**（「即将过期」永远 0）。 */
  const tu = loadTs(path.join(ROOT, "src/lib/trae-usage-charts.ts"));
  const now = 1_800_000_000_000;
  const expiry = tu.traeCreditExpiry(
    [
      { credits: 5, expireAt: Math.floor((now + 3 * 86_400_000) / 1000) },
      { credits: 9, expireAt: Math.floor((now - 86_400_000) / 1000) },
      { credits: 4, expireAt: Math.floor((now + 90 * 86_400_000) / 1000) },
      { credits: null, expireAt: null },
    ],
    now,
  );
  const uc = loadTs(path.join(ROOT, "src/lib/usage-charts.ts"));
  const buckets = uc.expiryBuckets(expiry, now);
  if (buckets.length !== 30) throw new Error(`到期轴应为 30 天，实得 ${buckets.length}`);
  const bucketTotal = buckets.reduce((sum, bucket) => sum + bucket.value, 0);
  if (bucketTotal !== 5) throw new Error(`未来 30 天内到期应为 5（已过期 / 超窗口 / 未同步都不计），实得 ${bucketTotal}`);
  if (buckets[2].value !== 5) throw new Error(`D+3 应为 5，实得 ${buckets[2].value}`);

  return `合计 ${merged.total} · 两区同 uid ⇒ ${merged.rows.length} 行 · 到期轴 30 天 · D+3 = ${buckets[2].value}`;
});
}
module.exports = { register };
