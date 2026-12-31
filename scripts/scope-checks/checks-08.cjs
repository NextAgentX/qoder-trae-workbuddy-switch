// B6 物理拆分（纯搬移，断言/执行顺序不变）：scope 注册表检查分组 08（原文件 check#204..#232）。
const S = require("./_shared.cjs");
function register() {
  const { fs, path, ts, ROOT, MULTI_FILE_SOURCES, readAggregatedSource, readMovedModuleSource, readSessionRsSource, STUBS, presetWin, loadTs, scope, registry, useScopeMod, passed, failures, check, stripComments, listSourceFiles, enclosingBraces, readCode, WB_PAGE, TRAE_PAGE, CATALOG_SOURCE, CATALOG_BAR, WB_GUIDE, TRAE_GUIDE, WB_LOCALE_ZH, TRAE_LOCALE_ZH, SHARED_LOCALE_ZH, localeValue, P10_TAURI_COMMANDS, P10_TAURI_LIB, P10_SERVER_API, P10_SERVER_MAIN, P10_CATALOG_RS, P10_CATALOG_PROBE_RS, P10_TRAE_MODEL_LIST, P10_CATALOG_SOURCE, p10StubT, typesMod, MODEL_TABLE, WB_MODEL_LIST, TRAE_MODEL_LIST, SHARED_LOCALE_EN, GW_SRC_DIR, GW_DISABLED_RS, GW_MODELS_RS, GW_CHAT_RS, GW_MESSAGES_RS, GW_TRAE_ROUTES_RS, GW_TRAE_PAYLOAD_RS, usesSharedIsDisabled, snippetsMod, echoT, SNIPPET_BASE, paletteLib, scopeShortcutsLib, paletteActionsLib, shortcutPrefLib, drawerTabLib, aggregateModeLib, firstRunLib, accountSearchLib, PALETTE_LIB, PALETTE_COMPONENT, FIRST_RUN_COMPONENT, APP_SETTINGS, APP_TSX, FOUR_SCOPES, REAL_SCOPES, TEN_SCOPES, memStorage, paletteCtx, fnBody, RECYCLE_BIN, RECYCLE_BIN_LOCALE_ZH, RECYCLE_BIN_LOCALE_EN, UNDO_TOAST, SHELL_LOCALE_ZH, SHELL_LOCALE_EN, sliceFrom, makeToastStub, loadUndoToastRuntime, undoToastHarness, COMPANION_RS, COMPANION_CAP, COMPANION_APP, COMPANION_LIB_TS, COMMANDS_RS, TAURI_CONF, MAIN_TSX, TRAY_RS, readJson, rustFnBody, COMPANION_ROW, COMPANION_UI_FORBIDDEN, COMPANION_VISIBILITY_TS, BACKUP_PREVIEW, BACKUP_SECTION, BACKUP_SUBNAV, BACKUP_SELECTION, APP_SETTINGS_SNAPSHOT, BACKUP_LOCALE_ZH, BACKUP_LOCALE_EN, BACKUP_RS, BACKUP_SECTIONS_RS, EXPORT_IMPORT_RS, CONFIG_RS, BACKGROUND_RS, TAURI_LIB_RS, SERVER_MAIN_RS, P5_PRODUCT_RS, P5_REGION_RS, P5_ACCOUNT_RS, P5_PROGRAMS_RS, P5_POOL_MOD_RS, P5_API_TS, P5_SERVER_RS, P5_API_CONTRACT_CJS, programSlotIds, P5_TRAE_ACCOUNT_RS, P5_SCHEDULER_RS, RECYCLE_SHEET, RECYCLE_ZH, RECYCLE_EN, P5_TRASH_IT, SESSIONS_PAGE, TRAE_SESSIONS_PAGE, SESSIONS_LOCALE_ZH, SESSIONS_LOCALE_EN, SESSION_REPLICAS_LIB, SESSION_REPLICA_VIEW, SESSION_RS, RESTART_CONFIRM_DIALOG, SWITCH_ACCOUNT_DIALOG, WB_ACCOUNTS_LOCALE_ZH, WB_ACCOUNTS_LOCALE_EN, SOURCE_ACCOUNT_PICKER, MIGRATION_SUMMARY, SESSION_TREE_LIB, USAGE_CHARTS, USAGE_CAPTION, USAGE_COMPONENTS, WB_LOCALE_EN, WB_OVERVIEW_ZH, usageSource, stubComponent, loadUsageComponent, collectElements } = S;


check("★ P8 T02 两宿主同步：`list_session_replicas` 四处齐备（缺一即变红）", () => {
  /* 变异：任一侧漏改（桌面端命令 / server 路由 / invoke 登记 / 前端 ROUTES）⇒ 变红。 */
  const checks = [
    ["src-tauri/src/commands.rs", /pub\s+async\s+fn\s+list_session_replicas\s*\(/],
    ["crates/buddy-switch-server/src/api.rs", /async\s+fn\s+api_session_replicas\s*\(/],
    ["crates/buddy-switch-server/src/api.rs", /\.route\s*\(\s*"\/api\/sessions\/replicas"\s*,\s*get\s*\(\s*api_session_replicas\s*\)\s*\)/],
    ["src-tauri/src/lib.rs", /commands::list_session_replicas\b/],
    ["src/lib/api.ts", /list_session_replicas:\s*\{\s*method:\s*"GET",\s*path:\s*"\/api\/sessions\/replicas"\s*\}/],
    ["src/lib/api.ts", /call\s*\(\s*"list_session_replicas"/],
  ];
  for (const [rel, re] of checks) {
    if (!re.test(readCode(rel))) throw new Error(`${rel} 未接上 list_session_replicas（${re}）`);
  }
  return "commands.rs · api.rs（handler+route）· lib.rs · api.ts（ROUTES+call）";
});



check("★ P8 T02 未知账号仍列出（uid 前缀 + 「未知账号」标注，✅ #3）", () => {
  /* 变异⑥（落点 = session-replicas.ts）：uid 不在账号库时**不显示该副本**（吞行）⇒ 变红。
     理由：缺一行会让用户以为「这条副本没有来源」，而实际是「来源账号已删 / 未保存」——
     两者含义完全不同（§1.5）。 */
  const lib = readCode(SESSION_REPLICAS_LIB);
  if (!/sessions\.replica\.unknownAccount/.test(lib)) {
    throw new Error("未对「uid 不在账号库」做 uid 前缀 + 「未知账号」标注（会吞掉副本行）");
  }
  const fallback = localeValue(SESSIONS_LOCALE_ZH, "sessions.replica.unknownAccount");
  if (!/\{uid\}/.test(fallback) || !/未知账号/.test(fallback)) {
    throw new Error(`未知账号文案应含 \`{uid}\` 前缀 + 「未知账号」：${fallback}`);
  }
  /* 反向：不得因为 uid 未知就 `filter` 掉该行（行数恒等于 replicas 数）。 */
  if (/replicas\s*\.\s*filter\s*\(/.test(lib)) {
    throw new Error("`buildGroupViews` 对 replicas 做了 filter —— 未知账号会被吞掉");
  }
  return `标注「${fallback}」· 不 filter 副本行`;
});



check("★ P8 T02 函数头注释存在（**注释文本回归护栏**，删注释即变红）", () => {
  /* 变异③（落点 = session.rs）：删掉 `list_replica_groups_for` 的函数头注释 ⇒ 本条变红。
     理由：否则将来有人**优化去重**会**静默改变 P8 的行为**（最难查的一类缺陷，§1.4 硬约束 ⑤）。
     ⚠️ 这里读**原始文件**（不剥注释）—— 断言的对象就是注释本身。
     ⚠️ **本条不是行为覆盖** —— 注释不是行为：它只能防「注释被误删」，**不能**证明行为正确，
        且可被「随便写一句注释」满足。**真正的保证在代码评审**（见 `P8-ARCH.md` §4 T04）；
        本断言仅作**注释文本回归护栏**，如实描述其能力边界。 */
  const raw = readSessionRsSource();
  if (!/这是一个内部去重账本被提升为产品语义；改动去重逻辑前先看这里/.test(raw)) {
    throw new Error("`list_replica_groups_for` 缺「内部去重账本被提升为产品语义」函数头注释（✅ #1）");
  }
  return "函数头注释存在（注释文本回归护栏；非行为覆盖）";
});



check("★ P8 T03 CLI 例外**不写「自动重开」**，如实写「当前 CLI 会话会中断」（改文案即变红）", () => {
  /* 变异①（落点 = sessions.zh.ts / sessions.en.ts）：把任一 CLI 文案改成「自动重开」⇒ 本条变红。
     依据：CLI 切换**只更新认证配置、不重开客户端**（`programs.rs` 的 CLI 适配器忽略 `restart`）
     ⇒ 写「自动重开」是假承诺（§3.15.3 / §3.5）。 */
  const zhCli = [
    localeValue(SESSIONS_LOCALE_ZH, "sessions.restart.cliTitle"),
    localeValue(SESSIONS_LOCALE_ZH, "sessions.restart.cliDescription"),
    localeValue(SESSIONS_LOCALE_ZH, "sessions.restart.cliWarning"),
  ].join(" ");
  if (/自动重开/.test(zhCli)) {
    throw new Error(`CLI 文案出现「自动重开」假承诺：${zhCli}`);
  }
  if (!/中断/.test(zhCli)) {
    throw new Error(`CLI 文案未如实写「当前 CLI 会话会中断」：${zhCli}`);
  }
  const enCli = [
    localeValue(SESSIONS_LOCALE_EN, "sessions.restart.cliTitle"),
    localeValue(SESSIONS_LOCALE_EN, "sessions.restart.cliDescription"),
    localeValue(SESSIONS_LOCALE_EN, "sessions.restart.cliWarning"),
  ].join(" ");
  if (/auto[- ]?reopen/i.test(enCli)) throw new Error(`CLI en 文案出现自动重开假承诺：${enCli}`);
  if (!/interrupt/i.test(enCli)) throw new Error(`CLI en 文案未写「interrupt」：${enCli}`);
  /* 纯函数：CLI ⇒ **不渲染**「自动重开」勾选（`autoReopen: false`）；非 CLI ⇒ 默认开（`true`）。
     ⚠️ 只锚**返回值**（`restartConfirmCopy` 函数体），不锚接口声明。 */
  const dialog = readCode(RESTART_CONFIRM_DIALOG);
  const fn = dialog.match(/export function restartConfirmCopy[\s\S]*?\n}/);
  if (!fn) throw new Error("找不到 `restartConfirmCopy` 函数体（断言失效：是否改名？）");
  if (!/autoReopen:\s*false/.test(fn[0])) {
    throw new Error("`restartConfirmCopy` 的 CLI 分支未关掉「自动重开」（应 `autoReopen: false`）");
  }
  if (!/autoReopen:\s*true/.test(fn[0])) {
    throw new Error("`restartConfirmCopy` 的非 CLI 分支未默认「自动重开」（应 `autoReopen: true`）");
  }
  return `CLI 文案无「自动重开」且写「中断」· CLI autoReopen:false / 非 CLI autoReopen:true`;
});



check("★ P8 T03 重启确认默认勾选「自动重开」+ 显式「未保存文件可能丢失」提示（删即变红）", () => {
  const dialog = readCode(RESTART_CONFIRM_DIALOG);
  /* 默认勾选（§3.15.3）：`autoReopen` 初值必须为 `true`。 */
  if (!/const\s*\[\s*autoReopen\s*,\s*setAutoReopen\s*\]\s*=\s*useState\(true\)/.test(dialog)) {
    throw new Error("「自动重开」未默认勾选（应 `const [autoReopen, setAutoReopen] = useState(true)`）");
  }
  /* 必须**显式**提示未保存文件风险；且该提示必须被**引用**（否则是死键 / 提示消失）。 */
  const warn = localeValue(SESSIONS_LOCALE_ZH, "sessions.restart.unsavedWarning");
  if (!/未保存/.test(warn)) throw new Error(`未显式提示「未保存文件可能丢失」：${warn}`);
  if (!/sessions\.restart\.unsavedWarning/.test(dialog)) {
    throw new Error("重启确认框未引用「未保存文件」提示词条（死键 / 风险提示消失）");
  }
  return `默认勾选 useState(true) · 提示「${warn}」`;
});



check("★ P8 T03 所有客户端切换走**同一条**确认流程（WorkBuddy + IDE + CLI + Trae；去掉任一处即变红）", () => {
  /* 变异：把某个客户端的切换点直接调 API（不经确认）/ 删掉该页的 `<RestartConfirmDialog>`
     ⇒ 本条变红。理由：**同一功能在不同客户端行为不一致是缺陷** —— 用户会发现「为什么切 CLI
     会提醒、切 IDE 不提醒」，然后**不再相信这个提醒**（§3.15.3）。 */
  // ① WorkBuddy 桌面（SwitchAccountDialog）
  const sd = readCode(SWITCH_ACCOUNT_DIALOG);
  if (!/<RestartConfirmDialog\b/.test(sd)) throw new Error("WorkBuddy 切换未复用确认流程");
  if (!/isCli=\{/.test(sd)) throw new Error("switch-account-dialog 未传 `isCli`（CLI 例外不可达）");
  if (/自动重开/.test(sd)) {
    throw new Error("switch-account-dialog 自写「自动重开」—— 应复用统一确认流程（会漂移）");
  }
  // ② CodeBuddy IDE + CLI（AccountsPage，共用一个确认框）
  const ap = readCode(WB_PAGE);
  if (!/<RestartConfirmDialog\b/.test(ap)) {
    throw new Error("AccountsPage 未复用确认流程（IDE / CLI 切换未接）");
  }
  if (!/\bisCli\b/.test(ap)) {
    throw new Error("AccountsPage 未使用 `isCli` —— CLI 例外分支不可达（死代码）");
  }
  if (!/function onSwitchCodebuddyCnIde[\s\S]{0,200}setRestartConfirm\(/.test(ap)) {
    throw new Error("CodeBuddy IDE 切换未先打开确认框（直接切换 = 行为不一致）");
  }
  if (!/function onSwitchCodebuddyCli[\s\S]{0,200}setRestartConfirm\(/.test(ap)) {
    throw new Error("CodeBuddy CLI 切换未先打开确认框");
  }
  // ③ TraeWork / TraeCode（TraeAccountsPage）
  const tp = readCode(TRAE_PAGE);
  if (!/<RestartConfirmDialog\b/.test(tp)) {
    throw new Error("TraeAccountsPage 未复用确认流程（TraeWork / TraeCode 切换未接）");
  }
  /* ★ 2026-10-10：Trae 的切换点从**内联箭头**抽成具名函数 `requestSwitchTo`
     —— 因为「切换到此账号」现在**卡片与抽屉两处**都要用，两处各写一遍内联箭头
     正是「同一动作两种实现」的分叉来源（本仓在确认流程 / 保存登录态上都栽过）。
     断言因此拆成两条，证伪能力不变：
       ① 接线在（`onSwitchTo={requestSwitchTo}`）；
       ② 该函数**确实**先打开确认框（改成直接调 API ⇒ 变红）。 */
  if (!/onSwitchTo=\{requestSwitchTo\}/.test(tp)) {
    throw new Error("Trae 的 `onSwitchTo` 未接 `requestSwitchTo`（切换入口失联）");
  }
  if (!/function requestSwitchTo\([\s\S]{0,400}?setSwitchConfirm\(/.test(tp)) {
    throw new Error("Trae 的 `requestSwitchTo` 未先打开确认框（直接切换 = 行为不一致）");
  }
  return "SD(WorkBuddy) + AccountsPage(IDE/CLI) + TraeAccountsPage(Trae) 同一条流程";
});



check("★ P8 T03 重启确认**无客户端 Tab / 选择器**（客户端 1 项 ⇒ 加 Tab 即变红，决策 #7）", () => {
  /* 变异②（落点 = restart-confirm-dialog.tsx）：给确认框加客户端 Tab / 选择器 ⇒ 本条变红。
     依据（§3.15.1 / 决策 #7）：目标客户端由调用方给定（**单客户端**）⇒ 单选项的切换器是假控件；
     「不许出现第二个看起来能切的控件」。 */
  const dialog = readCode(RESTART_CONFIRM_DIALOG);
  for (const bad of ["<Tabs", 'role="tablist"', "TabsList", "TabsTrigger"]) {
    if (dialog.includes(bad)) {
      throw new Error(`重启确认框出现客户端 Tab / 切换器痕迹：${bad}（单选项的假控件）`);
    }
  }
  return "确认框无 Tab / 无客户端选择器";
});



check("★ P8 侧栏徽章：**只读已加载 store** + 三枚（账号/网关/会话）+ 各自 `>0` 才渲染", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  /* ⚠️ **本条曾断言「徽章恒不渲染」** —— 依据是「无组状态 ⇒ 徽章数据源恒空」。
     **那个前提已不成立**：现在有**内容级**组状态（jsonl 指纹派生）⇒ 徽章有真实数据源。
     ⇒ 断言改为守「**别做成假徽章**」这件事本身：
     ① 徽章出自纯函数 `navBadge`，覆盖原型 `renderNav` 的三枚（账号数 / 网关密钥数 / 会话待同步数）；
     ② **只读已加载的 store**（`App` 里不许主动 `load` —— 否则每次开应用都读一遍 jsonl /
        打一次密钥接口）；
     ③ **每个分支都 `> 0` 才给值**（不摆「0」，§3.4 规则 1），其余目的地恒 `null`。 */
  const app = readCode(APP_TSX);
  if (!/pendingSyncCount/.test(app)) throw new Error("侧栏没有待同步计数（behind + diverge）");
  if (!/data-badge=\{item\.dest === "sessions" \? "pending-sync"/.test(app)) {
    throw new Error("会话徽章没有可断言的落点");
  }
  for (const loader of [
    "useSessionsStore.getState().load",
    "useGatewayStore.getState().load",
  ]) {
    if (app.includes(loader)) {
      throw new Error(`\`App\` 里主动加载了数据（${loader}）—— 徽章应只读已加载的 store`);
    }
  }
  const nav = app.match(/const scopedNav\s*=[\s\S]*?\n  \);/);
  if (!nav) throw new Error("找不到 `scopedNav` 的 useMemo（断言失效：是否改名？）");
  if (!/badge:\s*navBadge\(dest\)/.test(nav[0])) {
    throw new Error("scopedNav 没调用 `navBadge` —— 徽章口径又散回各处");
  }
  // 三条数据源 + 三条 `> 0` 门控（缺一条就会出现「0」徽章或挂错条目）。
  const badge = app.match(/function navBadge\([\s\S]*?\n  \}/);
  if (!badge) throw new Error("找不到 `navBadge` 函数体（断言失效：是否改名？）");
  for (const need of ['dest === "accounts"', 'dest === "sessions"', 'dest === "gateway"']) {
    if (!badge[0].includes(need)) throw new Error(`navBadge 缺少分支 ${need}`);
  }
  const zeroGates = (badge[0].match(/> 0 \? \{ n[:,]/g) || []).length;
  if (zeroGates !== 3) {
    throw new Error(`navBadge 里 \`> 0\` 门控只有 ${zeroGates} 处，应 3 处（不摆「0」徽章）`);
  }
  if (!/return null;\s*\n  \}/.test(badge[0])) {
    throw new Error("navBadge 缺少兜底 `return null` —— 概览/用量/设置不该有徽章");
  }
  return "只读已加载 store + 三枚徽章 + 各自 >0 才渲染";
});



check("★ P4-MIGRATION 跨产品来源**不可点**（`aria-disabled` 的 `<div>`，不是 `<button>`）+ 原因如实", () => {
  /* 变异①（落点 = source-account-picker.tsx）：把「不支持会话复制」分支的 `<div>` 改成 `<button>`
     ⇒ 本条变红。理由：**让用户点一个做不到的入口** = 假承诺（§3.5 / 决策 #1）。
     依据：会话复制绑死 WorkBuddy 数据三件套，Trae 无等价物 ⇒ 跨产品来源后端不支持。 */
  const code = readCode(SOURCE_ACCOUNT_PICKER);
  const start = code.indexOf("if (!option.supportsSessionCopy)");
  const end = code.indexOf("const selected = option.scope === selectedScope;");
  if (start < 0 || end < 0 || end <= start) {
    throw new Error("找不到跨产品来源分支的边界（断言失效：是否改名？）");
  }
  const branch = code.slice(start, end);
  if (/<button\b/.test(branch)) {
    throw new Error("跨产品来源渲染成了 `<button>` —— 用户能点一个做不到的入口（假承诺）");
  }
  if (!/aria-disabled="true"/.test(branch)) {
    throw new Error("跨产品来源缺 `aria-disabled=\"true\"`（可交互性未声明）");
  }
  if (!/<Ban\b/.test(branch)) {
    throw new Error("跨产品来源缺 `Ban` 图标（原因不可见）");
  }
  /* 反向：支持会话复制的来源项**必须**是 button（否则来源无法选择）。 */
  if (!/<button\b/.test(code)) {
    throw new Error("支持会话复制的来源项不是 `<button>`（无法选择来源）");
  }
  /* 文案如实（zh + en 同步）。 */
  const zh = localeValue(WB_ACCOUNTS_LOCALE_ZH, "wbAccounts.wizard.sourceUnsupported");
  if (!/不支持会话复制/.test(zh)) throw new Error(`跨产品原因未如实写「不支持会话复制」：${zh}`);
  if (!/WorkBuddy/.test(zh)) throw new Error(`原因未点明依赖 WorkBuddy 的会话存储：${zh}`);
  const en = localeValue(WB_ACCOUNTS_LOCALE_EN, "wbAccounts.wizard.sourceUnsupported");
  if (!/doesn't support session copy/i.test(en)) throw new Error(`en 原因文案未如实：${en}`);
  return `div[aria-disabled] + Ban · zh「${zh}」`;
});



check("★ P4-MIGRATION 全仓无「已打通」假承诺（注释里的**禁令**不算 —— 那是「禁止写它」）", () => {
  /* 变异②（落点 = wbAccounts.zh.ts / .en.ts 或 source-account-picker.tsx 的**界面文案**）：
     写一句「已打通 WB→Trae」⇒ 本条变红。理由：§6 #1 文案红线（假承诺，§3.5）。
     ⚠️ 本断言只查**去掉注释后的代码 + 词表字面量**：注释里写「不许写已打通」是**护栏**，
        不是承诺 —— 把它算作违规会自相矛盾（见 source-account-picker 头注释）。 */
  const targets = [SOURCE_ACCOUNT_PICKER, WB_ACCOUNTS_LOCALE_ZH, WB_ACCOUNTS_LOCALE_EN];
  const bad = [];
  for (const rel of targets) {
    const code = readCode(rel); // 已剥注释 ⇒ 只留代码与字符串字面量
    if (/已打通|打通了|已经打通/.test(code)) bad.push(rel);
  }
  if (bad.length) throw new Error(`出现「已打通」类假承诺（WB→Trae 未打通）：${bad.join(", ")}`);
  return "代码 + 词表均无「已打通」（注释里的禁令不计）";
});



check("★ P4-MIGRATION 「已选 N / M」单一计数口径（`treeSelectionStats` 只调一次，树与确认页共用同一 `stats`）", () => {
  /* 变异③（落点 = switch-account-dialog.tsx）：让确认页**自己**再算一遍 stats（或另建一个
     `treeSelectionStats` 调用）⇒ 本条变红。理由：两处各算一次 ⇒ 全选/全不选时可能不一致
     （§1.5「确认页数字必须等于实际执行」）。 */
  const dialog = readCode(SWITCH_ACCOUNT_DIALOG);
  const calls = dialog.match(/treeSelectionStats\s*\(/g) || [];
  if (calls.length !== 1) {
    throw new Error(`\`treeSelectionStats\` 被调用 ${calls.length} 次（期望 1 —— 多处各算会漂移）`);
  }
  if (!/const stats\s*=\s*treeSelectionStats\(tree,\s*selected\)/.test(dialog)) {
    throw new Error("未把 `treeSelectionStats(tree, selected)` 赋给单一 `stats`");
  }
  const passCount = (dialog.match(/stats=\{stats\}/g) || []).length;
  if (passCount < 2) throw new Error(`\`stats\` 只传了 ${passCount} 处（期望 ≥2：会话树 + 确认页）`);
  if (!/<SessionTree[\s\S]{0,400}?stats=\{stats\}/.test(dialog)) {
    throw new Error("会话树（第 2 步）未收到共享 `stats`");
  }
  if (!/<MigrationSummary[\s\S]{0,400}?stats=\{stats\}/.test(dialog)) {
    throw new Error("确认页（第 3 步）未收到共享 `stats`");
  }
  /* 确认页**不得**自算（自算 = 第二个口径）。 */
  const summary = readCode(MIGRATION_SUMMARY);
  if (/treeSelectionStats\s*\(/.test(summary)) {
    throw new Error("确认页自己又算了一遍 stats（与第 2 步口径可能漂移）");
  }
  return `treeSelectionStats 1 次 · stats={stats} ${passCount} 处（树 + 确认页）`;
});



check("★ P4-MIGRATION `selectAll` 全不选⇒空集 / 全选⇒全部（**跑真代码**，计数归零/恢复）", () => {
  /* 变异④（落点 = src/lib/session-tree.ts 的 `selectAll`）：把 `if (!on) return new Set()`
     改成 `return new Set(treeSessionIds(tree))`（全不选仍全选）⇒ 本条变红。
     依据：原型 B1 断言 4「会话树可全不选 → 计数归零，再全选恢复」。 */
  const st = loadTs(path.join(ROOT, SESSION_TREE_LIB));
  const tr = (k) => k;
  const sessions = [
    { id: "a1", title: "A1", cwd: "/w/alpha", updatedAt: 1, hasHistory: true, isPlayground: true },
    { id: "b1", title: "B1", cwd: "/w/beta", updatedAt: 2, hasHistory: false, isPlayground: false },
    { id: "b2", title: "B2", cwd: "/w/beta", updatedAt: 3, hasHistory: true, isPlayground: false },
  ];
  const tree = st.buildSessionTree(sessions, tr);
  const none = st.selectAll(tree, false);
  const all = st.selectAll(tree, true);
  if (none.size !== 0) {
    throw new Error(`\`selectAll(tree, false)\` 返回 ${none.size} 个（期望 0 —— 必须归零，不是保留原样）`);
  }
  if (all.size !== 3) throw new Error(`\`selectAll(tree, true)\` 返回 ${all.size} 个（期望 3）`);
  const sNone = st.treeSelectionStats(tree, none);
  const sAll = st.treeSelectionStats(tree, all);
  if (sNone.selected !== 0) throw new Error(`全不选后 selected=${sNone.selected}（期望 0）`);
  if (sAll.selected !== sAll.total) {
    throw new Error(`全选后 selected=${sAll.selected} ≠ total=${sAll.total}（应恢复为满选）`);
  }
  return `selectAll(false)=∅ · selectAll(true)=全部(${all.size}) · 计数 0→${sAll.selected}/${sAll.total}`;
});



check("★ P4-MIGRATION 确认页如实汇总「已选 {n} 个会话 / {d} 个目录」（zh+en，数字取自同一 `stats`）", () => {
  /* 变异⑤（落点 = migration-summary.tsx）：把会话汇总写死成「已选 N 个会话」不随选择变
     ⇒ 本条变红。依据：原型 B1 断言 5 + §1.5「数字必须等于实际执行」。 */
  const zh = localeValue(WB_ACCOUNTS_LOCALE_ZH, "wbAccounts.wizard.confirmSessions");
  if (!/已选/.test(zh) || !/\{n\}/.test(zh) || !/个会话/.test(zh) || !/\{d\}/.test(zh) || !/个目录/.test(zh)) {
    throw new Error(`确认页会话汇总口径不符（应含「已选 {n} 个会话 / {d} 个目录」）：${zh}`);
  }
  const en = localeValue(WB_ACCOUNTS_LOCALE_EN, "wbAccounts.wizard.confirmSessions");
  if (!/\{n\}/.test(en) || !/\{d\}/.test(en) || !/sessions/i.test(en) || !/folders/i.test(en)) {
    throw new Error(`en 确认页会话汇总口径不符：${en}`);
  }
  const summary = readCode(MIGRATION_SUMMARY);
  if (!/stats\.selected/.test(summary) || !/stats\.dirsSelected/.test(summary)) {
    throw new Error("确认页数字未取自 `stats.selected` / `stats.dirsSelected`（可能写死）");
  }
  if (!/confirmSessions/.test(summary)) throw new Error("确认页未引用 `confirmSessions` 词条");
  /* 「影响」行（断言 5 要求含「影响」）+ 决策 #4 不可逆提示。 */
  const impact = localeValue(WB_ACCOUNTS_LOCALE_ZH, "wbAccounts.wizard.impactText");
  if (!/重启/.test(impact)) throw new Error(`影响文案未写「重启」：${impact}`);
  if (!/wbAccounts\.wizard\.impactText/.test(summary)) throw new Error("确认页未引用影响文案（impactText）");
  if (!/wbAccounts\.wizard\.irreversible/.test(summary)) throw new Error("确认页缺决策 #4 的「不可逆」提示");
  return `zh「${zh}」· 数字取 stats.selected/dirsSelected · 含影响 + 不可逆`;
});



check("★ P4-MIGRATION 既有行为未因向导化丢失（doSwitch / 重启确认 / 权限自愈 / 进度双通道）", () => {
  /* 变异⑥（落点 = switch-account-dialog.tsx）：删掉 `<RestartConfirmDialog>` / `isCli={false}` /
     权限自愈轮询 / 进度监听 中任一处 ⇒ 本条变红。理由：**向导化的最大风险是把既有行为弄丢**。 */
  const d = readCode(SWITCH_ACCOUNT_DIALOG);
  const iMig = d.indexOf("migrateAccountData");
  const iSwitch = d.indexOf("switchAccount(");
  if (iMig < 0) throw new Error("`doSwitch` 丢了 `migrateAccountData`（记忆 / 连接器迁移）");
  if (iSwitch < 0) throw new Error("`doSwitch` 丢了 `switchAccount`（切换 / 会话复制）");
  if (!(iMig < iSwitch)) throw new Error("`migrateAccountData` 未在 `switchAccount` 之前（执行顺序变了）");
  if (!/copySessionIds:\s*copySessions\s*\?\s*\[\.\.\.selected\]\s*:\s*undefined/.test(d)) {
    throw new Error("`switchAccount` 未按 `copySessions` 传 `copySessionIds`（会话选择未接线）");
  }
  if (!/<RestartConfirmDialog\b/.test(d)) throw new Error("丢了 `<RestartConfirmDialog>`（统一重启确认）");
  if (!/isCli=\{false\}/.test(d)) {
    throw new Error("`RestartConfirmDialog` 未传 `isCli={false}`（WorkBuddy 桌面是「需重启」客户端）");
  }
  if (/自动重开/.test(d)) throw new Error("向导自写「自动重开」（应复用统一确认流程，会漂移）");
  if (!/permissionDenied\s*\(/.test(d)) throw new Error("丢了权限自愈判定 `permissionDenied`");
  if (!/permission\.denied/.test(d)) throw new Error("丢了结构化错误码 `permission.denied`");
  if (!/setTimeout\(check,\s*2000\)/.test(d)) throw new Error("丢了权限自愈轮询（每 2s）");
  if (!/switch-progress/.test(d)) throw new Error("丢了 Tauri 进度事件 `switch-progress`");
  if (!/switchProgress\(\)/.test(d)) throw new Error("丢了 webui 进度轮询 `switchProgress()`");
  return "doSwitch(migrate→switch) · isCli=false · permission.denied 自愈 · 进度双通道";
});



check("★ P4-MIGRATION 来源账号只限「各 scope 当前账号」（决策 #2，不许任选账号）", () => {
  /* 变异⑦（落点 = switch-account-dialog.tsx）：为来源选择去调 `api.getAccounts()` 让用户任选
     ⇒ 本条变红。理由：后端 `switchAccount` 只收 `sourceRegion`（无 `sourceAccountId`）
     ⇒ 会话来自源 region 的当前账号；允许任选会误导（决策 #2）。 */
  const d = readCode(SWITCH_ACCOUNT_DIALOG);
  if (!/api\.getStatus\(/.test(d)) throw new Error("来源账号未读 `getStatus`（当前登录账号）");
  /* ⚠️ 判据从 `status.current?.(nickname|email|uid)` 放宽为「**从 `status.current` 取名**」：
     B2 把这条裸回落改成了 `identityDisplayName(status.current)` —— 那是**修好了泄露**
     （原写法 nickname 为空时会显示完整邮箱）。本条要守的是「来源 = 当前账号」这个**语义**，
     不是某几个字段名的字面拼写。 */
  if (!/status\.current/.test(d)) {
    throw new Error("未从 `status.current` 取当前账号名（来源 ≠ 当前账号）");
  }
  // 仍须守住：取名必须走脱敏收口，不得回退到裸 email。
  if (/status\.current\?\.(nickname|email|uid)\s*\|\|/.test(d)) {
    throw new Error("来源账号名又退回 `status.current?.nickname || …email` 裸回落（会泄露完整邮箱）");
  }
  if (/api\.getAccounts\(/.test(d)) {
    throw new Error("来源选择调了 `getAccounts` —— 会让用户以为可任选账号（决策 #2 禁止）");
  }
  const picker = readCode(SOURCE_ACCOUNT_PICKER);
  if (/getAccounts|accountId|account-list/i.test(picker)) {
    throw new Error("来源选择器引入了账号库 / `accountId`（越界：来源只限当前账号）");
  }
  return "来源 = getStatus().current；无 getAccounts / accountId 选择";
});



check("★ P4-MIGRATION 迁入 `Sheet`（Radix Dialog ⇒ 焦点陷阱 / aria-modal / Esc / 焦点归还），不手写", () => {
  /* ⚠️ 本条只锚**结构**：Sheet 基于 `@radix-ui/react-dialog`（焦点陷阱为默认能力）。
     **不证明**运行时焦点行为 —— 见 T05 报告的人工步骤。 */
  const d = readCode(SWITCH_ACCOUNT_DIALOG);
  if (!/<Sheet\b/.test(d) || !/<SheetContent\b/.test(d)) throw new Error("向导未用 `Sheet`（抽屉）");
  if (!/from\s*"@\/components\/ui\/sheet"/.test(d)) throw new Error("`Sheet` 不是来自 `ui/sheet` 原语");
  if (/role="dialog"|aria-modal/.test(d)) throw new Error("向导手写了 dialog 语义（应与 `ui/sheet` 漂移）");
  const sheet = fs.readFileSync(path.join(ROOT, "src/components/ui/sheet.tsx"), "utf8");
  if (!/@radix-ui\/react-dialog/.test(sheet)) {
    throw new Error("`ui/sheet` 未基于 `@radix-ui/react-dialog`（无焦点陷阱保证）");
  }
  return "Sheet ← @radix-ui/react-dialog（结构锚；运行时焦点行为需人工验证）";
});



check("★ P4-MIGRATION 三步向导结构（step 1/2/3 + 步骤条 + next/back/run/cross）", () => {
  /* 变异⑧：删掉任一步的条件渲染 / 步骤条 / 前进后退按钮 ⇒ 本条变红。 */
  const d = readCode(SWITCH_ACCOUNT_DIALOG);
  if (!/const \[step,\s*setStep\]\s*=\s*useState<WizardStep>\(1\)/.test(d)) {
    throw new Error("无 `step` 状态（初值应为 1）");
  }
  if (!/<WizardSteps\b/.test(d)) throw new Error("未渲染步骤条 `<WizardSteps>`");
  for (const s of ["step === 1", "step === 2", "step === 3"]) {
    if (!d.includes(s)) throw new Error(`缺 ${s} 的条件渲染`);
  }
  for (const act of ["wiz-next", "wiz-back", "wiz-run"]) {
    if (!new RegExp(`data-act="${act}"`).test(d)) throw new Error(`缺 \`data-act="${act}"\``);
  }
  if (!/data-act="wiz-cross"/.test(readCode(SOURCE_ACCOUNT_PICKER))) {
    throw new Error("缺跨作用域入口 `wiz-cross`（原型 B1 断言 2）");
  }
  return "step 1/2/3 + WizardSteps + next/back/run/cross";
});



check("★ P4-MIGRATION 三层会话树（类型 → 目录 → 会话，**跑真代码**）", () => {
  /* 变异⑨（落点 = src/lib/session-tree.ts 的 `buildSessionTree`）：去掉目录层（`dirs: []`）
     ⇒ 本条变红。依据：原型 B1 断言 3「三层会话树」。 */
  const st = loadTs(path.join(ROOT, SESSION_TREE_LIB));
  const sessions = [
    { id: "a1", title: "A1", cwd: "/w/alpha", updatedAt: 1, hasHistory: true, isPlayground: true },
    { id: "b1", title: "B1", cwd: "/w/beta", updatedAt: 2, hasHistory: false, isPlayground: false },
  ];
  const tree = st.buildSessionTree(sessions, (k) => k);
  if (tree.length !== 2) throw new Error(`类型层应有 2 个节点（对话 / 工作区），实得 ${tree.length}`);
  for (const type of tree) {
    if (!Array.isArray(type.dirs) || type.dirs.length === 0) {
      throw new Error(`类型「${type.label}」缺目录层（退化为两层）`);
    }
    for (const dir of type.dirs) {
      if (!Array.isArray(dir.sessions) || dir.sessions.length === 0) {
        throw new Error(`目录「${dir.label}」缺会话层（退化为两层）`);
      }
    }
  }
  return `类型 ${tree.length} → 目录 ${tree.reduce((n, ty) => n + ty.dirs.length, 0)} → 会话 ${sessions.length}`;
});



check("★ P3(独立) 适配层①：堆叠柱每列分段之和 === 当日总量（末段吃余数，跑真代码）", () => {
  /* 变异：`dailyModelSeries` 末段不吃余数（删 `remainder` 那段）⇒ 本条变红（P3-ARCH 契约 3）。 */
  const uc = loadTs(path.join(ROOT, USAGE_CHARTS));
  const today = new Date();
  const pad = (n) => String(n).padStart(2, "0");
  const key = (offset) => {
    const d = new Date(today.getTime() - offset * 86400000);
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  };
  const src = usageSource({
    // ★ A1：日期取**真实日历日**（今天 / 昨天）。
    //   旧断言写死 "2026-10-01" 并期望 `cols.length === 2` —— 那等于把
    //   「`slice(-range)` 切稀疏数组」的**缺陷**钉成了契约：A1 修好后
    //   窗口恒为 30 天、缺日补 0，列数**必须**是 30 而不是 2。
    //   本条要验的是「分段和 === 总量（含余数）」，与列数无关，故改成只查有数据的两天。
    daily: [
      { key: key(1), total: 30, records: 1 },
      { key: key(0), total: 69.9, records: 2 }, // 分段和 30+39.4=69.4 ≠ 69.9 ⇒ 必须有 0.5 余数
    ],
    dailyByModel: {
      "m-a": [{ key: key(1), total: 10, records: 1 }, { key: key(0), total: 30, records: 1 }],
      "m-b": [{ key: key(1), total: 20, records: 1 }, { key: key(0), total: 39.4, records: 1 }],
    },
  });
  const cols = uc.dailyModelSeries(src, presetWin(30));
  // ★ A1：列数 === 天数窗口（原原型断言 `cols.length === 30`），缺日补 0。
  if (cols.length !== 30) {
    throw new Error(`窗口 30 天应得 30 列（缺日补 0），实得 ${cols.length}`);
  }
  const withData = cols.filter((c) => c.total > 0);
  if (withData.length !== 2) {
    throw new Error(`应有 2 天有数据，实得 ${withData.length}`);
  }
  for (const c of withData) {
    const sum = c.segments.reduce((a, s) => a + s.value, 0);
    if (Math.abs(sum - c.total) > 1e-9) throw new Error(`${c.day} 分段和 ${sum} ≠ 总量 ${c.total}（末段没吃余数）`);
  }
  // 补出来的 0 天：总量 0、分段和也必须是 0（不得凭空冒出分段）。
  for (const c of cols.filter((x) => x.total === 0)) {
    const sum = c.segments.reduce((a, s) => a + s.value, 0);
    if (sum !== 0) throw new Error(`${c.day} 是补出来的 0 天，分段和却为 ${sum}`);
  }
  return `30 列（缺日补 0），有数据的 2 天分段和均 === 总量（含 69.9 的 0.5 余数）`;
});



check("★ P3(独立) 适配层②：热力图 7 行 × 24 列，缺失补 0，非法 key 忽略（跑真代码）", () => {
  /* 变异：`heatmapMatrix` 只出 24 桶（丢掉 weekday 维）⇒ 维度不再是 7×24 ⇒ 本条变红。 */
  const uc = loadTs(path.join(ROOT, USAGE_CHARTS));
  /* `heatmapMatrix` 现在只吃**槽位数组**（两个数据源共用同一份实现）—— 见该函数注释。 */
  const hm = uc.heatmapMatrix([
    { key: "0-9", total: 5 }, // 周一 09 点
    { key: "0-9", total: 1 }, // 同格累加 ⇒ 6
    { key: "6-23", total: 7 }, // 周日 23 点
    { key: "7-3", total: 99 }, // weekday=7 非法 ⇒ 忽略
    { key: "2-24", total: 99 }, // hour=24 非法 ⇒ 忽略
    { key: "oops", total: 99 }, // 非法 key ⇒ 忽略
    { total: 99 }, // 缺 key ⇒ 忽略
  ]);
  if (hm.rows !== 7 || hm.cols !== 24) throw new Error(`维度 ${hm.rows}×${hm.cols}，期望 7×24`);
  if (hm.cells.length !== 7 || hm.cells.some((r) => r.length !== 24)) throw new Error("cells 不是 7×24 矩阵");
  if (hm.cells[0][9] !== 6) throw new Error(`周一 09 点应为 6（5+1），实得 ${hm.cells[0][9]}`);
  if (hm.cells[6][23] !== 7) throw new Error(`周日 23 点应为 7，实得 ${hm.cells[6][23]}`);
  const total = hm.cells.flat().reduce((a, b) => a + b, 0);
  if (total !== 13) throw new Error(`非法 key 未被忽略（总和 ${total} ≠ 13）`);
  return "7×24 · 同格累加 · 非法 key 忽略";
});



check("★ P3(独立) 适配层③：会话散点 x = records（不是 msgs，跑真代码）", () => {
  /* 变异：`sessionPoints` 的 `x` 改成读别的字段（如 0）⇒ 本条变红（§1.4 字段归属）。
     ⚠️ 2026-10-15：`sessionPoints` 增了**必填**的窗口参数 —— 本夹具的会话没有
     `daily`（= 旧后端形态）⇒ 走全时回落路径，x/y 判据不变；窗口口径的行为断言见
     下面「会话统计必须随窗口变化」那一条。 */
  const uc = loadTs(path.join(ROOT, USAGE_CHARTS));
  const src = usageSource({ sessions: [{ key: "s1", title: "会话甲", total: 100, records: 7 }] });
  const pts = uc.sessionPoints(src, presetWin(30));
  if (pts.length !== 1) throw new Error(`应得 1 个点，实得 ${pts.length}`);
  if (pts[0].x !== 7) throw new Error(`x 应取 records=7，实得 ${pts[0].x}`);
  if (pts[0].y !== 100) throw new Error(`y 应取 total=100，实得 ${pts[0].y}`);
  const types = readAggregatedSource("src/lib/types.ts");
  if (/\bmsgs\b/.test(stripComments(types))) throw new Error("types.ts 出现了 `msgs` —— 真实后端没有该字段");
  return "x=records · y=total · types.ts 无 msgs";
});



check("★ P3(独立) 适配层⑤：网关逐日柱同窗对齐，未记录日**不画段**（跑真代码）", () => {
  /* 2026-10-15 新增网关小图（TokenStatsPage）。三条契约：
     ① 列数 = 窗口天数（与主堆叠柱同轴，两天可比）；
     ② **缺日不画段** —— 缺日 = 未记录（App 没在跑），**不是 0**；画 0 段视觉相同，
        故口径必须靠 `gatewayCoverage` + 图注披露（变异：给缺日填 0 段 ⇒ 本条变红）；
     ③ `mergeGatewayTrends` 的求和口径（`region: "all"` 时前端合两区）。
     变异：覆盖率漏算 truncated / 合并 truncated 不取或 ⇒ 本条变红。 */
  const uc = loadTs(path.join(ROOT, USAGE_CHARTS));
  const today = new Date();
  const pad = (n) => String(n).padStart(2, "0");
  const key = (offset) => {
    const d = new Date(today.getTime() - offset * 86400000);
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  };
  const trend = {
    date: key(0),
    retentionDays: 90,
    total: 100,
    days: [
      { key: key(2), input: 90, output: 10, total: 100, truncated: true },
      // 昨天**缺**（未记录）；今天是**真实 0**（记录器跑过、网关没流量）。
      { key: key(0), input: 0, output: 0, total: 0, truncated: false },
    ],
  };
  const cols = uc.gatewayDailyColumns(trend, presetWin(7));
  if (cols.length !== 7) throw new Error(`窗口 7 天应得 7 列，实得 ${cols.length}`);
  const byDay = new Map(cols.map((c) => [c.day, c]));
  const twoDaysAgo = byDay.get(key(2));
  if (twoDaysAgo.segments.length !== 1 || twoDaysAgo.segments[0].value !== 100) {
    throw new Error(`前天应有 1 段 100，实得 ${JSON.stringify(twoDaysAgo.segments)}`);
  }
  if (twoDaysAgo.segments[0].name !== uc.GATEWAY_SEGMENT) {
    throw new Error("网关段名必须走哨兵 `GATEWAY_SEGMENT`（渲染层翻译，数据不带语言）");
  }
  if (byDay.get(key(1)).segments.length !== 0) throw new Error("未记录日不得画段（它不是 0）");
  if (byDay.get(key(0)).segments.length !== 0) throw new Error("真实 0 也不画段（没有可画的值）");
  const cov = uc.gatewayCoverage(trend, presetWin(7));
  if (cov.recorded !== 2 || cov.total !== 7 || cov.truncated !== 1) {
    throw new Error(`覆盖率应 recorded=2/total=7/truncated=1，实得 ${JSON.stringify(cov)}`);
  }
  const merged = uc.mergeGatewayTrends([
    trend,
    {
      date: key(0),
      retentionDays: 90,
      total: 60,
      days: [
        { key: key(2), input: 40, output: 10, total: 50, truncated: false },
        { key: key(1), input: 5, output: 5, total: 10, truncated: false },
      ],
    },
  ]);
  if (merged.days.length !== 3) throw new Error(`合并后应 3 天（100 天 / 补一天 / 0 天），实得 ${merged.days.length}`);
  if (merged.days[0].key !== key(2) || merged.days[0].total !== 150) {
    throw new Error(`同一天应求和 100+50=150，实得 ${merged.days[0].total}`);
  }
  if (merged.days[0].truncated !== true) throw new Error("任一侧是下界 ⇒ 合并后仍是下界");
  if (merged.total !== 160) throw new Error(`合计应 150+10+0=160，实得 ${merged.total}`);
  if (uc.mergeGatewayTrends([null, null]) !== null) throw new Error("全空合并应为 null（调用方据此不出图）");
  return "7 列同窗 · 缺日/真实 0 不画段 · recorded=2 truncated=1 · 合并求和 160";
});



check("★ P3(独立) 适配层④：余额曲线回推（末值 === currentRemaining）+ 基线非 0（跑真代码）", () => {
  /* 变异①：`baseline` 改成 0 ⇒ 本条「基线非 0」变红；变异②：不按净额回推 ⇒ 末值 ≠ currentRemaining。 */
  const uc = loadTs(path.join(ROOT, USAGE_CHARTS));
  const bars = [
    { label: "10/01", inAmt: 0, outAmt: 10 },
    { label: "10/02", inAmt: 0, outAmt: 20 },
    { label: "10/03", inAmt: 0, outAmt: 30 },
  ];
  const pts = uc.balanceCurve(bars, 1000);
  if (pts.length !== 3) throw new Error(`应得 3 个点，实得 ${pts.length}`);
  if (pts[pts.length - 1].value !== 1000) {
    throw new Error(`末值应回推到 currentRemaining=1000，实得 ${pts[pts.length - 1].value}`);
  }
  if (!(pts[0].baseline > 0)) throw new Error(`基线应非 0（高位波动不被压平），实得 ${pts[0].baseline}`);
  if (pts[0].value === pts[pts.length - 1].value) throw new Error("回推序列退化成直线（没按净额回推）");
  if (uc.balanceCurve([], 1000).length !== 0) throw new Error("无逐日点时应返回空（无数据不渲染）");
  if (uc.balanceCurve([{ label: "x", inAmt: 0, outAmt: 0 }], 0).length !== 0) {
    throw new Error("全 0 时应返回空（不画 0 基线假图）");
  }
  return `末值=${pts[pts.length - 1].value} · 基线=${pts[0].baseline}（>0）`;
});



check("★ P3(独立) 适配层⑤：到期分布完整 30 天轴（无到期补 0，已过期剔除，跑真代码）", () => {
  /* 变异：`expiryBuckets` 只出「有到期」的天（跳格）⇒ 长度 ≠ 30 ⇒ 本条变红（契约 5）。 */
  const uc = loadTs(path.join(ROOT, USAGE_CHARTS));
  const now = 1_700_000_000_000;
  const DAY = 86_400_000;
  const expiry = {
    ok: true,
    resources: [
      { remaining: 50, expireAt: now + 3 * DAY, expired: false },
      { remaining: 5, expireAt: now - 1000, expired: true },     // 已过期 ⇒ 剔除
      { remaining: 9, expireAt: now + 40 * DAY, expired: false }, // 超 30 天 ⇒ 剔除
      { remaining: 2, expireAt: null, expired: false },           // 无到期 ⇒ 剔除
    ],
  };
  const buckets = uc.expiryBuckets(expiry, now);
  if (buckets.length !== 30) throw new Error(`轴应有 30 格，实得 ${buckets.length}（跳格了）`);
  if (buckets[0].day !== 1 || buckets[29].day !== 30) throw new Error("轴不是 D+1..D+30");
  if (buckets[2].value !== 50) throw new Error(`D+3 应为 50，实得 ${buckets[2].value}`);
  const sum = buckets.reduce((a, b) => a + b.value, 0);
  if (sum !== 50) throw new Error(`过期 / 超期 / 无到期应被剔除（总和 ${sum} ≠ 50）`);
  return "30 格完整轴 · D+3=50 · 过期与超期剔除";
});



check("★ P3(独立) 适配层⑥：mergeSources 聚合**图表数据**（models/dailyByModel/hours 都变多，跑真代码）", () => {
  /* 变异：合并态只换 days、不聚合 ext ⇒ models 仍是 1 ⇒ 本条变红（契约 12）。 */
  const uc = loadTs(path.join(ROOT, USAGE_CHARTS));
  const s1 = usageSource({
    models: [{ key: "m-a", total: 10, records: 1 }],
    dailyByModel: { "m-a": [{ key: "2026-10-01", total: 10, records: 1 }] },
    hours: [{ key: "0-9", total: 3 }],
  });
  const s2 = usageSource({
    models: [{ key: "m-b", total: 20, records: 1 }],
    dailyByModel: { "m-b": [{ key: "2026-10-01", total: 20, records: 1 }] },
    hours: [{ key: "0-9", total: 4 }],
  });
  const merged = uc.mergeSources([s1, s2]);
  if (merged.models.length !== 2) throw new Error(`合并后模型数应 2，实得 ${merged.models.length}（只换了 days）`);
  if (Object.keys(merged.dailyByModel).length !== 2) throw new Error("dailyByModel 没被聚合");
  if (merged.hours[0].total !== 7) throw new Error(`hours 没被聚合（${merged.hours[0].total} ≠ 7）`);
  return "models 2 · dailyByModel 2 · hours 3+4=7";
});



check("★ P3(独立) 决策#1：CreditDivergingBar 单向柱**数据驱动**（跑真组件：inAmt>0 ⇒ 双向）", () => {
  /* 变异：把 `showInflow` 写死（`= false` / `= true`）⇒ 本条任一分支变红。
     这正防「看起来对但实际错」—— 单向柱必须是**看数据**得出的，不是硬编码。 */
  const stubs = {
    recharts: {
      Bar: stubComponent("Bar"), BarChart: stubComponent("BarChart"),
      CartesianGrid: stubComponent("CartesianGrid"), ReferenceLine: stubComponent("ReferenceLine"),
      XAxis: stubComponent("XAxis"), YAxis: stubComponent("YAxis"),
    },
    "@/components/ui/chart": { ChartContainer: stubComponent("ChartContainer"), ChartTooltip: stubComponent("ChartTooltip") },
    "@/lib/i18n": { useT: () => (key) => key },
    "./format": { formatCredits: (v) => String(v) },
  };
  const mod = loadUsageComponent(`${USAGE_COMPONENTS}/credit-diverging-bar.tsx`, stubs);
  const barKeys = (bars) => {
    const el = mod.CreditDivergingBar({ bars });
    if (!el) return null;
    return collectElements(el).filter((e) => e.type && e.type.displayName === "Bar").map((e) => e.props.dataKey);
  };
  const twoWay = barKeys([{ label: "d1", inAmt: 50, outAmt: 10 }, { label: "d2", inAmt: 0, outAmt: 20 }]);
  if (!twoWay || !twoWay.includes("up")) throw new Error(`入账>0 却没画入账侧（dataKeys=${twoWay}）—— 硬编码单向`);
  const oneWay = barKeys([{ label: "d1", inAmt: 0, outAmt: 10 }, { label: "d2", inAmt: 0, outAmt: 20 }]);
  if (!oneWay || oneWay.includes("up")) throw new Error(`入账全 0 却仍画入账侧（dataKeys=${oneWay}）`);
  if (barKeys([]) !== null) throw new Error("空数据仍渲染（无数据不渲染）");
  return "inAmt>0 ⇒ up+down；全 0 ⇒ 仅 down；空 ⇒ null";
});



check("★ P3(独立) 决策#1：单向柱图注如实写「入账明细不可得」（zh+en，经统一出口）", () => {
  const zh = localeValue(WB_LOCALE_ZH, "wbStats.usage.caption.singleSide");
  const en = localeValue(WB_LOCALE_EN, "wbStats.usage.caption.singleSide");
  if (!/入账/.test(zh) || !/不可得/.test(zh)) throw new Error(`zh 图注没说明入账不可得：${zh}`);
  if (!/unavailable/i.test(en)) throw new Error(`en 图注没说明入账不可得：${en}`);
  if (!/singleSideCaption\(/.test(readCode("src/pages/CreditStatsPage.tsx"))) {
    throw new Error("CreditStatsPage 没走 `singleSideCaption`（图注可能被手写 ⇒ 会漂移）");
  }
  const cap = loadTs(path.join(ROOT, USAGE_CAPTION));
  if (cap.singleSideCaption((k) => k) !== "wbStats.usage.caption.singleSide") {
    throw new Error("singleSideCaption 没走统一图注键");
  }
  return `zh=${zh} · en=${en}`;
});



check("★ P3(独立) 散点图注**不含「消息数」**（zh+en）+ x 轴语义 = 记录数", () => {
  /* ★ 这是「图不能撒谎」的字段归属红线：真实后端**没有 msgs** ⇒ 图注不许出现「消息数」。
     变异：把 caption 改回「横轴 = 消息数」⇒ 本条变红。 */
  const zh = localeValue(WB_LOCALE_ZH, "wbStats.usage.caption.scatterAxis");
  const en = localeValue(WB_LOCALE_EN, "wbStats.usage.caption.scatterAxis");
  if (/消息数/.test(zh)) throw new Error(`zh 图注出现了「消息数」：${zh}`);
  if (/messages/i.test(en)) throw new Error(`en 图注出现了 messages：${en}`);
  if (!/记录数/.test(zh)) throw new Error(`zh 图注没写「记录数」：${zh}`);
  if (!/records/i.test(en)) throw new Error(`en 图注没写 records：${en}`);
  return `zh=${zh} · en=${en}`;
});



check("★ P3(独立) 决策#2/#3/#4：四项「不渲染」真的没渲染（不是画个空的）", () => {
  /* ① credit-donuts.tsx 文件不存在（决策 #2/#3：两个环形都不画）。 */
  if (fs.existsSync(path.join(ROOT, `${USAGE_COMPONENTS}/credit-donuts.tsx`))) {
    throw new Error("credit-donuts.tsx 仍存在 —— 决策 #2/#3 要求不渲染两个环形");
  }
  /* ② 全仓无「账号 Token 占比」数据源（`accountShare`）。 */
  const shareOffenders = listSourceFiles()
    .filter((abs) => /\baccountShare\b/.test(stripComments(fs.readFileSync(abs, "utf8"))))
    .map((abs) => path.relative(ROOT, abs));
  if (shareOffenders.length) throw new Error(`出现 accountShare（账号占比环形数据源）：${shareOffenders.join(", ")}`);
  /* ③ 用量组件里无「网关状态码分布」环形（用量页不持有该数据源）。 */
  for (const f of fs.readdirSync(path.join(ROOT, USAGE_COMPONENTS)).filter((n) => n.endsWith(".tsx"))) {
    if (/statusCodes?|状态码/.test(stripComments(fs.readFileSync(path.join(ROOT, USAGE_COMPONENTS, f), "utf8")))) {
      throw new Error(`${f} 渲染了状态码分布 —— 决策 #3 要求不渲染`);
    }
  }
  /* ④ 「活跃账号」tile：WB 趋势视图用「模型数」替代（决策 #4）。 */
  const page = readCode("src/pages/TokenStatsPage.tsx");
  if (!/wbStats\.usage\.trend\.models/.test(page)) throw new Error("趋势视图没有「模型数」tile（替代活跃账号）");
  if (/activeAccounts/.test(page)) throw new Error("趋势视图又出现「活跃账号」tile");
  return "credit-donuts 不存在 · 无 accountShare · 无状态码环 · 无活跃账号 tile";
});
}
module.exports = { register };
