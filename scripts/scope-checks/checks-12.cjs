// B6 物理拆分（纯搬移，断言/执行顺序不变）：scope 注册表检查分组 12（原文件 check#320..#340）。
const S = require("./_shared.cjs");
function register() {
  const { fs, path, ts, ROOT, MULTI_FILE_SOURCES, readAggregatedSource, readMovedModuleSource, readSessionRsSource, STUBS, presetWin, loadTs, scope, registry, useScopeMod, passed, failures, check, stripComments, listSourceFiles, enclosingBraces, readCode, WB_PAGE, TRAE_PAGE, CATALOG_SOURCE, CATALOG_BAR, WB_GUIDE, TRAE_GUIDE, WB_LOCALE_ZH, TRAE_LOCALE_ZH, SHARED_LOCALE_ZH, localeValue, P10_TAURI_COMMANDS, P10_TAURI_LIB, P10_SERVER_API, P10_SERVER_MAIN, P10_CATALOG_RS, P10_CATALOG_PROBE_RS, P10_TRAE_MODEL_LIST, P10_CATALOG_SOURCE, p10StubT, typesMod, MODEL_TABLE, WB_MODEL_LIST, TRAE_MODEL_LIST, SHARED_LOCALE_EN, GW_SRC_DIR, GW_DISABLED_RS, GW_MODELS_RS, GW_CHAT_RS, GW_MESSAGES_RS, GW_TRAE_ROUTES_RS, GW_TRAE_PAYLOAD_RS, usesSharedIsDisabled, snippetsMod, echoT, SNIPPET_BASE, paletteLib, scopeShortcutsLib, paletteActionsLib, shortcutPrefLib, drawerTabLib, aggregateModeLib, firstRunLib, accountSearchLib, PALETTE_LIB, PALETTE_COMPONENT, FIRST_RUN_COMPONENT, APP_SETTINGS, APP_TSX, FOUR_SCOPES, REAL_SCOPES, TEN_SCOPES, memStorage, paletteCtx, fnBody, RECYCLE_BIN, RECYCLE_BIN_LOCALE_ZH, RECYCLE_BIN_LOCALE_EN, UNDO_TOAST, SHELL_LOCALE_ZH, SHELL_LOCALE_EN, sliceFrom, makeToastStub, loadUndoToastRuntime, undoToastHarness, COMPANION_RS, COMPANION_CAP, COMPANION_APP, COMPANION_LIB_TS, COMMANDS_RS, TAURI_CONF, MAIN_TSX, TRAY_RS, readJson, rustFnBody, COMPANION_ROW, COMPANION_UI_FORBIDDEN, COMPANION_VISIBILITY_TS, BACKUP_PREVIEW, BACKUP_SECTION, BACKUP_SUBNAV, BACKUP_SELECTION, APP_SETTINGS_SNAPSHOT, BACKUP_LOCALE_ZH, BACKUP_LOCALE_EN, BACKUP_RS, BACKUP_SECTIONS_RS, EXPORT_IMPORT_RS, CONFIG_RS, BACKGROUND_RS, TAURI_LIB_RS, SERVER_MAIN_RS, P5_PRODUCT_RS, P5_REGION_RS, P5_ACCOUNT_RS, P5_PROGRAMS_RS, P5_POOL_MOD_RS, P5_API_TS, P5_SERVER_RS, P5_API_CONTRACT_CJS, programSlotIds, P5_TRAE_ACCOUNT_RS, P5_SCHEDULER_RS, RECYCLE_SHEET, RECYCLE_ZH, RECYCLE_EN, P5_TRASH_IT, SESSIONS_PAGE, TRAE_SESSIONS_PAGE, SESSIONS_LOCALE_ZH, SESSIONS_LOCALE_EN, SESSION_REPLICAS_LIB, SESSION_REPLICA_VIEW, SESSION_RS, RESTART_CONFIRM_DIALOG, SWITCH_ACCOUNT_DIALOG, WB_ACCOUNTS_LOCALE_ZH, WB_ACCOUNTS_LOCALE_EN, SOURCE_ACCOUNT_PICKER, MIGRATION_SUMMARY, SESSION_TREE_LIB, USAGE_CHARTS, USAGE_CAPTION, USAGE_COMPONENTS, WB_LOCALE_EN, WB_OVERVIEW_ZH, usageSource, stubComponent, loadUsageComponent, collectElements } = S;


check("★ 自动检查更新：开关必须接到轮询（摆了开关不等于接了）", () => {
  const settings = readCode("src/components/app-settings.tsx");
  if (!/useAutoCheckUpdate\(\)/.test(settings)) {
    throw new Error("应用设置里没有「自动检查更新」开关");
  }
  const app = readCode("src/App.tsx");
  if (!/useAutoCheckUpdate\(\)/.test(app)) {
    throw new Error("App.tsx 没有读自动检查更新偏好 —— 开关拨了轮询照跑");
  }
  if (!/AUTO_CHECK_UPDATE_INTERVAL_MS/.test(app)) {
    throw new Error("App.tsx 的轮询没用 AUTO_CHECK_UPDATE_INTERVAL_MS（间隔会与设置说明漂移）");
  }
  if (!/if \(!autoCheck\)/.test(app)) {
    throw new Error("App.tsx 没有在偏好为 false 时短路 —— 关掉后仍在自动查");
  }
  /* ★ 隐藏窗口里 `setInterval` 会被 WebView 节流（最小化 / 收托盘 / 被盖住），
     用户回到应用时看到的可能还是几十分钟前的结论。所以「重新可见」必须补一次。
     变异：删掉这两个监听 ⇒ 本条红；把它们挪到 `if (!autoCheck) return` 之前
     ⇒ 「关掉后仍在自动查」那条红。 */
  if (!/document\.addEventListener\("visibilitychange"/.test(app)) {
    throw new Error("没有监听 visibilitychange —— 最小化 / 托盘恢复后要干等下一个 30 分钟");
  }
  if (!/window\.addEventListener\("focus"/.test(app)) {
    throw new Error("没有监听 focus —— 窗口一直可见但用户刚切回来时不会补查");
  }
  if (!/removeEventListener\("visibilitychange"/.test(app)) {
    throw new Error("visibilitychange 监听没有在 cleanup 里移除（effect 重跑会累积监听）");
  }
  if (!/document\.visibilityState === "visible"/.test(app)) {
    throw new Error("visibilitychange 没有判 visibilityState —— 切走（hidden）时也会发请求");
  }
  /* 补查**不得**传 force：焦点切换是高频事件，强制刷新会变成 GitHub 请求风暴。
     节流交给后端缓存（`update.rs::CACHE_TTL_SECS`，5 分钟）。 */
  if (/checkUpdate\([^)]*true/.test(app)) {
    throw new Error("App.tsx 的自动检查传了 force —— 每次 alt-tab 都会真发请求");
  }
  const pref = readCode("src/lib/update-preference.ts");
  if (!/AUTO_CHECK_UPDATE_INTERVAL_MS\s*=\s*30 \* 60 \* 1000/.test(pref)) {
    throw new Error("间隔常量不是 30 分钟 —— 与开关说明「每 30 分钟检查一次」不符");
  }
  return "开关 ↔ 轮询同源 · 关掉即短路 · 间隔 30 分钟 · 可见/聚焦补查（不传 force）";
});



/* ══════════════════════ 聚合账号面板（issue #50）══════════════════════
 *
 * 聚合页横跨 6 个作用域，是**唯一**一处「同一屏出现多个 scope」的界面。
 * 下面锁住它最容易做歪的五件事：
 *   ① 「聚合」不是第 7 个作用域（`Scope` 是封闭字面量，塞进去三处门禁一起红）；
 *   ② 它**没有侧栏**（那 6 个目的地全是单作用域概念）；
 *   ③ 卡片是**同一张三张卡**（不新建第四种，卡内不加控件）；
 *   ④ 账号键**必须带作用域**（裸主键跨区域会串号）；
 *   ⑤ 筛选偏好是**纯函数 + 规范化**（选满 ⇒ 删键，否则新增账号永远看不见）。
 */

check("★ 聚合不是作用域：SCOPES 含 9 个平台作用域、不含 aggregate", () => {
  const scopeSrc = readCode("src/lib/scope.ts");
  const items = scope.SCOPES;
  if (items.length !== 9) throw new Error(`SCOPES 是 ${items.length} 项，期望 9 项`);
  if (items.includes("aggregate")) {
    throw new Error("aggregate 被塞进了 SCOPES —— 会同时破坏类型、注册表一致性与快捷键序号");
  }
  /* 外部平台限定 cn，不把它们扩成不存在的 global 作用域。 */
  if (!/"doubao-cn" \| "loomy-cn" \| "raccoon-cn"/.test(scopeSrc)) {
    throw new Error("外部平台作用域必须保持 CN-only");
  }
  return "9 个平台作用域 · 无 aggregate · 外部平台 CN-only";
});



check("★ 聚合走独立路由 /aggregate，且**不在** SCOPED_ROUTES 里", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  const app = readCode("src/App.tsx");
  if (!/path="\/aggregate"/.test(app)) throw new Error("App.tsx 里没有 /aggregate 路由");
  const block = app.match(/const SCOPED_ROUTES[\s\S]*?\n\};/);
  if (!block) throw new Error("找不到 SCOPED_ROUTES");
  if (/Aggregate/i.test(block[0])) {
    throw new Error("聚合被塞进了 SCOPED_ROUTES —— 它不是 dest（dest 是单作用域内的页面）");
  }
  return "/aggregate 独立路由 · SCOPED_ROUTES 未受污染";
});



check("★ 聚合页没有左侧导航栏：Layout 在裸壳路由下**不渲染** aside", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  const app = readCode("src/App.tsx");
  if (!/useMatch\("\/aggregate"\)/.test(app)) throw new Error("Layout 没有识别裸壳路由");
  if (!/\{bareShell \? null : \(\s*<aside/.test(app)) {
    throw new Error("aside 没有按裸壳路由条件渲染 —— 聚合页会带着 6 个单作用域入口");
  }
  return "bareShell ⇒ 无 aside";
});



check("★★ 聚合页复用三张卡，**不新建第四种**（卡内也不加控件）", () => {
  const page = readCode("src/pages/AggregateAccountsPage.tsx");
  for (const card of ["AccountCard", "TraeAccountCard", "QoderAccountCard"]) {
    if (!new RegExp(`\\b${card}\\b`).test(page)) throw new Error(`聚合页没有用 ${card}`);
  }
  /* 自己定义一个 `function XxxCard(` 就是「第四种卡」——那会让三处卡片的样式与动作开始分叉。 */
  if (/function \w*Card\s*\(/.test(page)) {
    throw new Error("聚合页自己定义了卡片组件 —— 卡片必须复用账号页那三张");
  }
  /* 页面内不得出现作用域选择器：切作用域的**唯一**入口是顶栏（与 `:991` 同一条纪律）。 */
  if (/ScopeSelector/.test(page)) {
    throw new Error("聚合页里出现了 ScopeSelector —— 页面内不得有第二个作用域入口");
  }
  return "三张卡按平台分派 · 无自建卡 · 无 ScopeSelector";
});



check("★★ 账号键带作用域（裸主键在 6 个作用域共存时必然串号）", () => {
  const lib = readCode("src/lib/aggregate-accounts.ts");
  if (!/export function aggregateRef\(scope: Scope, key: string\)/.test(lib)) {
    throw new Error("aggregate-accounts.ts 没有 aggregateRef(scope, key)");
  }
  if (!/return `\$\{scope\}:\$\{key\}`/.test(lib)) {
    throw new Error("aggregateRef 没有拼出 `${scope}:${key}` —— 键里必须带作用域");
  }
  if (!/export function parseAggregateRef/.test(lib)) throw new Error("没有 parseAggregateRef");
  /* 解析必须 fail-closed：来路不明的 scope 不能冒充合法作用域。 */
  if (!/SCOPES as readonly string\[\]\)\.includes\(scope\)/.test(lib)) {
    throw new Error("parseAggregateRef 没有校验 scope 在 SCOPES 里（不是 fail-closed）");
  }
  return "`${scope}:${key}` · 解析 fail-closed";
});



check("★★ 筛选偏好：读写纯函数接收 storage + 选满规范化为「无筛选」", () => {
  const pref = readCode("src/lib/aggregate-visibility-pref.ts");
  if (!/readAggregateVisible\(\s*storage: Pick<Storage, "getItem">/.test(pref)) {
    throw new Error("readAggregateVisible 没有接收 storage 入参（纯函数才能被门禁跑）");
  }
  if (!/writeAggregateVisible\(\s*storage: Pick<Storage, "setItem" \| "removeItem">/.test(pref)) {
    throw new Error("writeAggregateVisible 没有接收 storage 入参");
  }
  /* 读失败一律回退 `null`（= 无筛选）：偏好坏了是小事，白屏是大事。 */
  if (!/catch \{\s*return null;/.test(pref)) {
    throw new Error("读取没有 try/catch 回退 null —— 损坏的 JSON 会让聚合页打不开");
  }
  /* ★ 规范化：选满 == 无筛选。少了这条，第 N+1 个账号入库后**永远看不见**，
     而界面还写着「显示全部」。 */
  const lib = readCode("src/lib/aggregate-accounts.ts");
  if (!/kept\.size === live\.size\) return null/.test(lib)) {
    throw new Error("pruneVisibleKeys 没有把「选满」规范化成 null");
  }
  if (!/visible\.size >= universe\.length\) return null/.test(lib)) {
    throw new Error("visibleKeysToStore 没有把「选满」规范化成 null（写盘侧缺一半）");
  }
  return "纯函数 · 异常回退 null · 选满即删键（读写两侧各一条）";
});



check("★ 聚合页的「需处理」按平台分开判（一个字段套三处必有一处错）", () => {
  const lib = readCode("src/lib/aggregate-accounts.ts");
  if (!/a\.needsRelogin/.test(lib)) throw new Error("WorkBuddy 的需处理没看 needsRelogin");
  if (!/jwtStatus/.test(lib)) throw new Error("Trae 的需处理没看 jwtStatus");
  if (!/hasCredential/.test(lib)) throw new Error("Qoder 的需处理没看 hasCredential");
  return "WB needsRelogin · Trae jwtStatus · Qoder hasCredential";
});



check("★ 「需重新登录」语义跨平台只有一个装配点", () => {
  const lib = readCode("src/lib/aggregate-accounts.ts");
  if (!/export function credentialNeedsRelogin/.test(lib)) {
    throw new Error("缺跨平台的凭据判定函数 credentialNeedsRelogin");
  }
  if (!/aggregateNeedsAttention[\s\S]*?credentialNeedsRelogin\(account\)/.test(lib)) {
    throw new Error("需处理判定没有复用 credentialNeedsRelogin");
  }
  for (const marker of ["needsRelogin", "jwtStatus", "hasCredential", "credential.unrecognized"]) {
    if (!lib.includes(marker)) throw new Error(`凭据判定缺平台字段：${marker}`);
  }
  return "WB needsRelogin · Trae jwtStatus+cooldownType · Qoder hasCredential+unrecognized";
});



check("★ issue #171：暂时性刷新失败不误标 + 轮询补账号列表", () => {
  const rust = readCode("crates/buddy-switch-core/src/modules/refresh.rs");
  for (const marker of ["is_transient_refresh_failure", "apply_refresh_failure", "refresh_result_status", "refresh_transient_error"]) {
    if (!rust.includes(marker)) throw new Error(`后端缺分流判据：${marker}`);
  }
  if (!rust.includes("code < 0") || !rust.includes("500..=599")) {
    throw new Error("暂时性判据不是「网络 -1 / HTTP 5xx」");
  }
  const hook = readCode("src/lib/use-workbuddy-status-refresh.ts");
  if (!hook.includes("reconcileAllAccounts()")) throw new Error("60s 轮询没补账号列表");
  const store = readCode("src/stores/accounts.ts");
  if (!store.includes("reconcileAllAccounts()")) throw new Error("store 缺两 region 合体入口");
  const page = readCode("src/pages/AccountsPage.tsx");
  if (!/toast\.warning\(t\("wbAccounts\.toast\.tokenRefreshRetry"\)/.test(page)) {
    throw new Error("手动刷新暂时性失败没给 warning");
  }
  for (const rel of ["src/locales/domains/wbAccounts.zh.ts", "src/locales/domains/wbAccounts.en.ts"]) {
    if (!readCode(rel).includes("wbAccounts.toast.tokenRefreshRetry")) throw new Error(`${rel} 缺词条`);
  }
  return "后端三态分流 · 轮询 reconcileAllAccounts · warning toast · zh/en 词条";
});



check("★ 聚合详情抽屉的装配按平台分开（一个字段套三处必有一处错）", () => {
  const detail = readCode("src/lib/aggregate-detail.ts");
  for (const marker of ['account.platform === "workbuddy"', 'account.platform === "trae"', "} else {"]) {
    if (!detail.includes(marker)) throw new Error(`详情装配缺平台分支：${marker}`);
  }
  /* 三个平台的凭据字段**不同名**：WB `needsRelogin`、Trae `jwtStatus`、Qoder `hasCredential`。 */
  if (!/jwtStatus/.test(detail)) throw new Error("Trae 的凭据区块没看 jwtStatus");
  if (!/hasCredential/.test(detail)) throw new Error("Qoder 的凭据区块没看 hasCredential");
  /* 「需处理」必须复用同一个判定，不许在抽屉里另写一套（否则卡片说需重登、抽屉说正常）。 */
  if (!/aggregateNeedsAttention\(account\)/.test(detail)) {
    throw new Error("详情抽屉没有复用 aggregateNeedsAttention —— 两处口径会分叉");
  }  /* 程序位徽标：只能给**能判的那一条**（WorkBuddy 主位），其余不许画「未绑定」的假徽标。 */
  const programs = detail.match(/export function aggregateDetailPrograms[\s\S]*?\n\}/);
  if (!programs) throw new Error("找不到 aggregateDetailPrograms");
  /* ★ 2026-10-26（issue #89 · 4.4）：原先这里硬要求「只给 WorkBuddy」。
     那条断言在当时是对的（聚合页确实没取 Trae / Qoder 的程序位），但信号层后来取了
     ⇒ 断言把**过期的取舍**钉成了永久契约，代码于是永远画不出 Trae / Qoder 的徽标。
     现在改为「必须按平台分派」：三个平台都要有自己的分支，不许一刀切 return []。 */
  if (/account\.platform !== "workbuddy"\) return \[\];/.test(programs[0])) {
    throw new Error(
      "aggregateDetailPrograms 又退回「只给 WorkBuddy」—— 信号层已有 Trae / Qoder 的程序位",
    );
  }
  for (const marker of ['account.platform === "trae"', 'account.platform === "qoder"']) {
    if (!programs[0].includes(marker)) {
      throw new Error(`aggregateDetailPrograms 缺平台分支：${marker}`);
    }
  }
  if (!/current: Boolean\(ctx\.currentProgram\)/.test(programs[0])) {
    throw new Error("aggregateDetailPrograms 没有用 currentProgram 判 WorkBuddy 的「当前登录」");
  }
  /* 页面必须真的把信号层的程序位传进去，否则函数改好了也画不出来（这正是 4.4 的成因）。 */
  const page = readCode("src/pages/AggregateAccountsPage.tsx");
  for (const field of ["traePrograms:", "qoderPrograms:"]) {
    if (!page.includes(field)) {
      throw new Error(`聚合页没有把 ${field} 传给详情上下文 —— 抽屉里那两个平台没有程序位徽标`);
    }
  }
  return "三平台分开 · 复用同一判定 · 程序位按平台分派且页面已接线";
});



check("★★ 顶栏「聚合」入口的账号数与聚合页**同源**（两个数据源必然对不上）", () => {
  /* 曾出现过「顶栏 13 个 / 聚合页 29 个」：顶栏数的是 `useScopeStatus`（WB 侧只读 store
     的**当前区域切片**，没进过国际版账号页时国际版是 0），聚合页数的是自己拉的 6 个作用域。
     ⇒ 顶栏必须改读**同一份快照**（`useAggregateAccountTotal`）。 */
  const selector = readCode("src/components/shell/scope-selector.tsx");
  if (!/useAggregateAccountTotal\(/.test(selector)) {
    throw new Error("顶栏没有用 useAggregateAccountTotal —— 聚合计数与聚合页不同源");
  }
  if (/statuses\[item\]\?\.accountCount/.test(selector)) {
    throw new Error("顶栏又改回用 statuses 求和 —— 与聚合页的数字必然对不上");
  }
  const hook = readCode("src/lib/use-aggregate-accounts.ts");
  if (!/export function useAggregateAccountTotal/.test(hook)) {
    throw new Error("找不到 useAggregateAccountTotal");
  }
  /* 同一个资源键 ⇒ 同一份快照、同一个 in-flight 请求。 */
  if (!/AGGREGATE_RESOURCE_KEY/.test(hook)) {
    throw new Error("useAggregateAccountTotal 没有用聚合的资源键 —— 读的不是同一份快照");
  }
  return "顶栏与聚合页读同一份快照";
});



check("★★ 聚合页的写动作必须落到**真实命令**（不许摆假按钮）", () => {
  const page = readCode("src/pages/AggregateAccountsPage.tsx");
  /* 四项刷新：积分 / 今日 Token / 签到 / 凭据 —— 三平台各有各的命令。 */
  for (const cmd of [
    "getAccountTokenToday",
    "getCheckinStatusMap",
    "traeRefreshCredits",
    "getTraeAccountTokenToday",
    "getTraeCheckinStatusMap",
    "qoderCredits",
    "qoderCheckinStatusMap",
  ]) {
    if (!page.includes(cmd)) throw new Error(`聚合页没有调用 ${cmd} —— 那四项刷新/签到是假按钮`);
  }
  /* 批量动作：签到与删除。 */
  if (!/batchCheckin/.test(page)) throw new Error("聚合页没有批量签到");
  if (!/batchDelete/.test(page)) throw new Error("聚合页没有批量删除");
  /* 批量删除必须带撤销（后端有 `account_restore` ⇒ 不给撤销就是「假承诺」）。 */
  if (!/showUndoToast\(/.test(page)) throw new Error("批量删除没有撤销 —— 后端支持恢复却不给撤销");
  if (!/accountRestore\(/.test(page)) throw new Error("批量删除的撤销没有调用 account_restore");
  /* 切换：三个平台各一条。
     ★ 命令可能落在**共享层**（`components/aggregate/aggregate-*-switcher.tsx`）——
     「确认框 + busy + 成功/失败反馈」必须收在一处，否则就是 issue #89 第五节
     指出的成因 2（内联箭头 ⇒ 每个调用点各写一遍）。因此把页面与两个切换器
     合并成一份源码再查：命令不许凭空消失，但也不强求写在页面里。 */
  const writePath = [
    page,
    readCode("src/components/aggregate/aggregate-trae-switcher.tsx"),
    readCode("src/components/aggregate/aggregate-qoder-switcher.tsx"),
  ].join("\n");
  for (const cmd of ["traeSwitchAccount", "qoderSwitchAccount"]) {
    if (!writePath.includes(cmd)) throw new Error(`聚合页（含共享切换器）没有接 ${cmd}`);
  }
  /* ★ 收进共享层的代价是「确认框可能被顺手删掉而没人发现」⇒ 这里钉住它：
     Trae 必须走 `RestartConfirmDialog`（要关客户端），Qoder 必须是确认 Dialog。
     两者都必须由切换器的 `confirmProps` 驱动，否则就是「有框但不生效」。 */
  if (!/RestartConfirmDialog \{\.\.\.traeSwitch\.confirmProps\}/.test(page)) {
    throw new Error("聚合页的 Trae 切换没有渲染重启确认框 —— 点一下就会静默重启客户端");
  }
  if (!/open=\{qoderSwitch\.confirmProps\.open\}/.test(page)) {
    throw new Error("聚合页的 Qoder 切换没有渲染确认框 —— 点一下就直接改写客户端登录态");
  }
  /* 删除必须先确认（单个与批量共用同一个框）。 */
  if (!/open=\{confirmDelete !== null\}/.test(page)) {
    throw new Error("聚合页的删除没有确认框 —— 与三个渠道页的交互契约相反");
  }
  return "四项刷新 · 批量签到/删除（带撤销）· 三平台切换（确认框已钉住）";
});



check("★★ 聚合页与渠道页必须传同一组卡片 props（少传只会静默降级）", () => {
  /* issue #89 的成因 1：「复用组件」被当成了「行为一致」的证明。
     三张卡都是「缺回调 ⇒ 控件禁用或整块消失」的设计 ⇒ **每一个 prop 都是一处
     独立的一致性风险**，而此前没有任何断言覆盖「调用点传齐了没有」。

     这份清单只收**两侧都必须有**的项（渠道页有、聚合页漏过，且漏了会静默降级）。
     「可选但降级」的项（如 `onExtSessions`）刻意不收 —— 把它们钉死会让合理的
     取舍无法表达。

     ⚠️ 检查方式是「文件里出现了 `prop=` 这个 JSX 属性」：够用且稳定。
     抽屉 `actions={{ onDelete: … }}` 用的是冒号，不会误判成卡片属性。 */
  const aggregate = readCode("src/pages/AggregateAccountsPage.tsx");
  const REQUIRED = {
    AccountCard: [
      "onDelete",
      "onSwitch",
      "onCheckin",
      "onExport",
      "onGuideToSetting",
      "onGuidePlugin",
      "onAddPlaintextAccount",
      "onRefreshPart",
      "refreshingKinds",
      "travelStatus",
      "creditPriority",
      "workbuddyActive",
      "todayCheckedIn",
    ],
    TraeAccountCard: [
      "onDelete",
      "programs",
      "current",
      "busy",
      "switchBusy",
      "onSwitchTo",
      "onCheckin",
      "onRefreshCredits",
      "onRefreshPart",
      "refreshingKinds",
      "checkedTodayOverride",
    ],
    QoderAccountCard: [
      "onDelete",
      "programs",
      "onSwitch",
      "switchBusy",
      "onCheckin",
      "onExport",
      "onRefreshPart",
      "refreshingKinds",
      "refreshKinds",
    ],
  };
  const missing = [];
  for (const [card, props] of Object.entries(REQUIRED)) {
    for (const prop of props) {
      /* `prop={` 或 `prop="` 都算传了；`prop={` 覆盖绝大多数（回调 / 布尔表达式）。 */
      if (!aggregate.includes(`${prop}=`)) missing.push(`${card}.${prop}`);
    }
  }
  if (missing.length > 0) {
    throw new Error(
      `聚合页漏传这些卡片 props（会静默降级成灰按钮 / 整块消失）：${missing.join(" · ")}`,
    );
  }
  /* 抽屉同理：`actions` 一个都不传时「操作」区整块消失（4.3 的原症状）。 */
  for (const prop of [
    "actions",
    "checkin",
    "checkinHistory",
    "switchTargets",
    "groups",
    "loading",
    "current",
    "onRefreshPart",
    /* ★ issue #144 复核 §4.5：Qoder 的逐包为空时，缺这一项就等于「一片空白」——
       用户分不清「没登录」与「真的没有包」，也没有任何按钮。渠道页一直有，聚合页曾漏。 */
    "packsNotice",
  ]) {
    if (!aggregate.includes(`${prop}=`)) {
      throw new Error(`聚合页的详情抽屉漏传 ${prop} —— 抽屉只能看不能操作`);
    }
  }
  return `三张卡 ${Object.values(REQUIRED).flat().length} 项 + 抽屉 9 项均已接线`;
});



check("★ 新增账号提示：筛选生效期间新出现的账号**要能一键加入**", () => {
  const lib = readCode("src/lib/aggregate-accounts.ts");
  if (!/export function newcomerAccounts/.test(lib)) throw new Error("缺少 newcomerAccounts");
  /* 「加入筛选」是**并入**可见集，不是「清除整个筛选」—— 用户说「加入筛选」
     不是「我不要之前的筛选」。 */
  const page = readCode("src/pages/AggregateAccountsPage.tsx");
  if (!/new Set\(visible \?\? universe\)/.test(page)) {
    throw new Error("「加入筛选」没有并入现有可见集 —— 它把用户的筛选整个换了");
  }
  return "新人可一键并入筛选（保留原有筛选）";
});



check("★ 聚合页的账本与回执**：取数与写动作都不得静默", () => {
  const signals = readCode("src/lib/use-aggregate-signals.ts");
  /* 缺席 ≠ 0：Map 的 get 返回 undefined 即「未知」⇒ 卡片不渲染那一格。 */
  if (!/todayTokens: new Map\(\)/.test(signals)) {
    throw new Error("信号层没有用 Map 表达「缺席」");
  }
  /* Qoder 签到的第三档（通道未开放）必须归入「未知」，不能算成功或失败。 */
  if (!/entry\.active === false/.test(signals)) {
    throw new Error("信号层没有处理 Qoder 的「活动未开放」档");
  }
  const page = readCode("src/pages/AggregateAccountsPage.tsx");
  /* 取数失败要有出口（单组重试），不能整页白屏。 */
  if (!/aggregate\.fail\.retry/.test(page)) throw new Error("聚合页没有「单组重试」出口");
  return "缺席 ≠ 0 · 三档签到 · 失败可单组重试";
});



check("★ 聚合词条 zh/en 键位一一对应，且两个汇总文件都组合了该域", () => {
  const keys = (rel) =>
    [...readCode(rel).matchAll(/"(aggregate\.[^"]+)"/g)].map((m) => m[1]).sort();
  const zhKeys = keys("src/locales/domains/aggregate.zh.ts");
  const enKeys = keys("src/locales/domains/aggregate.en.ts");
  if (zhKeys.length === 0) throw new Error("aggregate.zh.ts 无词条（断言失效：是否改名？）");
  if (JSON.stringify(zhKeys) !== JSON.stringify(enKeys)) {
    const missing = zhKeys.filter((k) => !enKeys.includes(k));
    const extra = enKeys.filter((k) => !zhKeys.includes(k));
    throw new Error(`aggregate 词条 zh/en 不一致：缺 en=${missing.join(",") || "无"} / 多 en=${extra.join(",") || "无"}`);
  }
  if (!/domains\/aggregate\.zh/.test(readCode("src/locales/zh.ts"))) {
    throw new Error("zh.ts 未组合 aggregate 域");
  }
  if (!/domains\/aggregate\.en/.test(readCode("src/locales/en.ts"))) {
    throw new Error("en.ts 未组合 aggregate 域");
  }
  return `${zhKeys.length} 键 zh=en · 两个汇总文件均已组合`;
});



check("★ 限流探测状态：后端枚举 / 前端类型 / zh·en 词条三方**逐字一致**", () => {
  /* 三处必须同步（2026-10-22 踩过：后端加了一档 `upstream_queued`，
     前端类型没加 ⇒ 前端整列落「未知」；词条没加 ⇒ 显示成原始 id）。 */
  const rs = readCode("crates/buddy-switch-gateway/src/model_probe.rs");
  const enumBlock = rs.match(/pub enum ProbeState \{([\s\S]*?)\n\}/);
  if (!enumBlock) throw new Error("找不到 `ProbeState` 枚举（断言失效：是否改名/挪位置？）");
  const backend = [...enumBlock[1].matchAll(/^\s{4}([A-Z][A-Za-z]*),/gm)]
    .map((m) => m[1])
    /* wire 名 = serde `rename_all = "snake_case"`（见 `ProbeState` 的 derive）*/
    .map((name) => name.replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase());
  if (backend.length === 0) throw new Error("ProbeState 枚举解析出 0 项（断言失效）");

  const ts = readCode("src/lib/types.ts");
  const typeBlock = ts.match(/export type ModelProbeState =([\s\S]*?);/);
  if (!typeBlock) throw new Error("找不到 `ModelProbeState`（前端类型）");
  const frontend = [...typeBlock[1].matchAll(/"([a-z_]+)"/g)].map((m) => m[1]);
  if (frontend.length === 0) throw new Error("ModelProbeState 解析出 0 项（断言失效）");

  const missingInFrontend = backend.filter((s) => !frontend.includes(s));
  const extraInFrontend = frontend.filter((s) => !backend.includes(s));
  if (missingInFrontend.length || extraInFrontend.length) {
    throw new Error(
      `后端与前端状态集不一致：前端缺=${missingInFrontend.join(",") || "无"} / 前端多=${extraInFrontend.join(",") || "无"}`,
    );
  }

  /* 词条：每个状态都要有 zh + en 的 label 与 reason（缺一个就显示成原始 id）。 */
  const localeKeys = (rel) =>
    new Set([...readCode(rel).matchAll(/"(shared\.gateway\.probe\.(?:state|reason)\.[^"]+)"/g)].map((m) => m[1]));
  const zh = localeKeys("src/locales/domains/shared.zh.ts");
  const en = localeKeys("src/locales/domains/shared.en.ts");
  for (const state of backend) {
    for (const kind of ["state", "reason"]) {
      const key = `shared.gateway.probe.${kind}.${state}`;
      if (!zh.has(key)) throw new Error(`shared.zh.ts 缺词条 ${key}`);
      if (!en.has(key)) throw new Error(`shared.en.ts 缺词条 ${key}`);
    }
  }
  return `${backend.length} 档 · 后端=前端=zh=en`;
});



check("★ 客户端限流 × 限流探测：两侧读**同一份**实测结论（不是各拼一份）", () => {
  /* 需求（2026-10-22）：「账号里的客户端限流要和网关里的模型限流探测关联起来，数据要同步；
     账号里的客户端限流也可以加入限流探测的入口。」
     判据：两处都读 store 的跨作业累积索引 `useProbeCells(scope)`，且账号页的入口恒 `adopt: false`。
     变异（任一即红）：把任一侧改回读 `probe.cells` 自己拼（单格重测会把矩阵打塌 / 探第二行冲掉第一行）。 */
  const ledger = readCode("src/components/client-limits-card.tsx");
  for (const [marker, why] of [
    ["useProbeCells(", "台账卡没有读共享的实测索引 ⇒ 看不到实测结论，也不跟网关同步"],
    ["probeTargets(", "台账卡没有算实测目标（卡头入口空转）"],
    ["probeOnlyLimits(", "台账卡没有「实测独有」的分流 ⇒ 实测结果无处落脚"],
    ["limitConflict(", "台账卡没有做「台账 vs 实测」一致性判定"],
    ["adopt: false", "★ 账号页的实测必须是「查证」而不是「治理」：不能回填池冷却"],
  ]) {
    if (!ledger.includes(marker)) throw new Error(`client-limits-card.tsx 缺 \`${marker}\`（${why}）`);
  }

  const probeCard = readCode("src/components/gateway/model-probe-card.tsx");
  if (!probeCard.includes("useProbeCells(")) {
    throw new Error("model-probe-card.tsx 没有读共享的实测索引 ⇒ 账号页的实测在这看不到");
  }
  if (/for \(const cell of probe\?\.cells/.test(probeCard)) {
    throw new Error("model-probe-card.tsx 又在自己拼 `probe.cells` ⇒ 单格重测会把整张矩阵打塌");
  }

  /* 第三处消费者：模型表「限流（探测）」列（同一个坑：自己拼 `probe.cells` ⇒ 单格重测后该列只剩 1 格）。 */
  const modelList = readCode("src/components/gateway/model-list.tsx");
  if (!modelList.includes("useProbeCells(")) {
    throw new Error("model-list.tsx 的「限流（探测）」列没有读共享实测索引 ⇒ 与卡片/台账不同源");
  }
  if (/probe\?\.cells/.test(modelList)) {
    throw new Error("model-list.tsx 又在自己拼 `probe.cells` ⇒ 单格重测会让该列突然只剩 1 格");
  }

  const store = readCode("src/stores/gateway.ts");
  for (const [marker, why] of [
    ["mergeProbeCells(", "store 没有合并作业快照 ⇒ 逐行实测的结论会被下一次作业冲掉"],
    ["raw.scope === scope", "★ `probe_status` 不按作用域过滤 ⇒ 不判 scope 会把别的平台的格画到本平台矩阵上"],
  ]) {
    if (!store.includes(marker)) throw new Error(`stores/gateway.ts 缺 \`${marker}\`（${why}）`);
  }

  /* 跨重启：两处都要读**落盘台账**（`probe_ledger`），否则重启后实测结论全丢，
     「数据同步」只剩本次会话。 */
  const limitsCard2 = ledger; // 复用上面的读取（避免重复 IO）
  const cards = {
    "src/components/client-limits-card.tsx": limitsCard2,
    "src/components/gateway/model-probe-card.tsx": probeCard,
  };
  for (const [rel, text] of Object.entries(cards)) {
    if (!text.includes("loadProbeLedger(")) {
      throw new Error(`${rel} 没有读落盘实测台账（重启后看不到上次实测结论）`);
    }
  }
  if (!store.includes("api.probeLedger(")) {
    throw new Error("stores/gateway.ts 的 `loadProbeLedger` 没有调 `api.probeLedger`（台账入口空转）");
  }
  const api = readCode("src/lib/api.ts");
  if (!api.includes("cells: params.cells")) {
    throw new Error("api.ts 的 `probeStart` 没有把 `cells`（显式格清单）发出去 ⇒ 账号页会退化成笛卡尔积");
  }
  if (!api.includes('probe_ledger: { method: "GET"')) {
    throw new Error("api.ts 的 ROUTES 缺 `probe_ledger`（webui 通道 404）");
  }

  const lib = readCode("src/lib/limit-link.ts");
  const limitStates = lib.match(/export const LIMIT_STATES[\s\S]*?\];/);
  if (!limitStates) throw new Error("limit-link.ts 找不到 `LIMIT_STATES`（断言失效：是否改名？）");
  if (/no_credits|auth_dead/.test(limitStates[0])) {
    throw new Error("★ `LIMIT_STATES` 里混进了 `no_credits` / `auth_dead` ⇒ 402 会被当成限流（用户去傻等解锁）");
  }
  return "台账卡/网关卡同源（useProbeCells）· 入口 adopt:false · store 按 scope 收窄并合并 · 三档限流";
});



check("★★ Qoder / Trae 账号页的限流卡必须 `ledger={false}`（否则把 WorkBuddy 的台账串台）", () => {
  /* 三平台共用 `ClientLimitsCard`，差异只有一个开关。
     `client_limits` 扫的是 **WorkBuddy 客户端**落盘的会话 jsonl —— 在 Qoder / Trae 页传同样的
     region **不会报错**，只会把 WB 的限流记录画到别的平台上（串台比空表坏得多，而且肉眼像真数据）。
     变异：删掉 `ledger={false}` ⇒ 本断言红。 */
  for (const [rel, page] of [
    ["src/pages/QoderAccountsPage.tsx", "Qoder"],
    ["src/pages/TraeAccountsPage.tsx", "Trae"],
  ]) {
    const src = readCode(rel);
    const start = src.indexOf("<ClientLimitsCard");
    if (start < 0) throw new Error(`${page} 账号页没有挂限流卡（与 WB 不一致）`);
    const rest = src.slice(start);
    const tag = rest.slice(0, rest.indexOf("/>"));
    if (!tag.includes("ledger={false}")) {
      throw new Error(`${page} 账号页的限流卡缺 \`ledger={false}\` ⇒ 会显示 WorkBuddy 的客户端限流台账`);
    }
  }
  if (/ledger=\{false\}/.test(readCode("src/pages/AccountsPage.tsx"))) {
    throw new Error("WorkBuddy 账号页必须走台账模式（`ledger` 默认 true），不能关掉");
  }
  return "Qoder/Trae ledger=false · WB 保持台账模式";
});



check("★ 查看探测矩阵沿用账号页的作用域", () => {
  const card = readCode("src/components/client-limits-card.tsx");
  if (!card.includes('const probePath = `/s/${scope}/gateway?type=independent&sub=models`')) {
    throw new Error("查看探测矩阵必须使用当前作用域的网关模型页");
  }
  if ((card.match(/\bto=\{probePath\}/g) ?? []).length !== 2) {
    throw new Error("限流卡标题区和空态的探测矩阵入口必须共用作用域深链");
  }
  return "标题区和空态均打开同作用域的独立网关模型页";
});
}
module.exports = { register };
