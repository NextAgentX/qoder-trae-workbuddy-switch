// B6 物理拆分（纯搬移，断言/执行顺序不变）：scope 注册表检查分组 06（原文件 check#146..#174）。
const S = require("./_shared.cjs");
function register() {
  const { fs, path, ts, ROOT, MULTI_FILE_SOURCES, readAggregatedSource, readMovedModuleSource, readSessionRsSource, STUBS, presetWin, loadTs, scope, registry, useScopeMod, passed, failures, check, stripComments, listSourceFiles, enclosingBraces, readCode, WB_PAGE, TRAE_PAGE, CATALOG_SOURCE, CATALOG_BAR, WB_GUIDE, TRAE_GUIDE, WB_LOCALE_ZH, TRAE_LOCALE_ZH, SHARED_LOCALE_ZH, localeValue, P10_TAURI_COMMANDS, P10_TAURI_LIB, P10_SERVER_API, P10_SERVER_MAIN, P10_CATALOG_RS, P10_CATALOG_PROBE_RS, P10_TRAE_MODEL_LIST, P10_CATALOG_SOURCE, p10StubT, typesMod, MODEL_TABLE, WB_MODEL_LIST, TRAE_MODEL_LIST, SHARED_LOCALE_EN, GW_SRC_DIR, GW_DISABLED_RS, GW_MODELS_RS, GW_CHAT_RS, GW_MESSAGES_RS, GW_TRAE_ROUTES_RS, GW_TRAE_PAYLOAD_RS, usesSharedIsDisabled, snippetsMod, echoT, SNIPPET_BASE, paletteLib, scopeShortcutsLib, paletteActionsLib, shortcutPrefLib, drawerTabLib, aggregateModeLib, firstRunLib, accountSearchLib, PALETTE_LIB, PALETTE_COMPONENT, FIRST_RUN_COMPONENT, APP_SETTINGS, APP_TSX, FOUR_SCOPES, REAL_SCOPES, TEN_SCOPES, memStorage, paletteCtx, fnBody, RECYCLE_BIN, RECYCLE_BIN_LOCALE_ZH, RECYCLE_BIN_LOCALE_EN, UNDO_TOAST, SHELL_LOCALE_ZH, SHELL_LOCALE_EN, sliceFrom, makeToastStub, loadUndoToastRuntime, undoToastHarness, COMPANION_RS, COMPANION_CAP, COMPANION_APP, COMPANION_LIB_TS, COMMANDS_RS, TAURI_CONF, MAIN_TSX, TRAY_RS, readJson, rustFnBody, COMPANION_ROW, COMPANION_UI_FORBIDDEN, COMPANION_VISIBILITY_TS, BACKUP_PREVIEW, BACKUP_SECTION, BACKUP_SUBNAV, BACKUP_SELECTION, APP_SETTINGS_SNAPSHOT, BACKUP_LOCALE_ZH, BACKUP_LOCALE_EN, BACKUP_RS, BACKUP_SECTIONS_RS, EXPORT_IMPORT_RS, CONFIG_RS, BACKGROUND_RS, TAURI_LIB_RS, SERVER_MAIN_RS, P5_PRODUCT_RS, P5_REGION_RS, P5_ACCOUNT_RS, P5_PROGRAMS_RS, P5_POOL_MOD_RS, P5_API_TS, P5_SERVER_RS, P5_API_CONTRACT_CJS, programSlotIds, P5_TRAE_ACCOUNT_RS, P5_SCHEDULER_RS, RECYCLE_SHEET, RECYCLE_ZH, RECYCLE_EN, P5_TRASH_IT, SESSIONS_PAGE, TRAE_SESSIONS_PAGE, SESSIONS_LOCALE_ZH, SESSIONS_LOCALE_EN, SESSION_REPLICAS_LIB, SESSION_REPLICA_VIEW, SESSION_RS, RESTART_CONFIRM_DIALOG, SWITCH_ACCOUNT_DIALOG, WB_ACCOUNTS_LOCALE_ZH, WB_ACCOUNTS_LOCALE_EN, SOURCE_ACCOUNT_PICKER, MIGRATION_SUMMARY, SESSION_TREE_LIB, USAGE_CHARTS, USAGE_CAPTION, USAGE_COMPONENTS, WB_LOCALE_EN, WB_OVERVIEW_ZH, usageSource, stubComponent, loadUsageComponent, collectElements } = S;


check("★ P9 capability 登记 companion label + 拖拽权限（删 label ⇒ 权限静默失败）", () => {
  /* P9 设计 R2：新窗口若没有对应 capability，拖拽 / 事件监听会**静默失败**（不报错，只是不生效）。 */
  const cap = readJson(COMPANION_CAP);
  if (cap.identifier !== "companion") {
    throw new Error(`identifier 应为 companion，实际 ${cap.identifier}`);
  }
  if (!(cap.windows ?? []).includes("companion")) {
    throw new Error("capability 的 windows 未登记 companion —— 新窗口没有 core 权限，拖拽 / 事件监听会静默失败");
  }
  if (!(cap.permissions ?? []).includes("core:window:allow-start-dragging")) {
    throw new Error("capability 未授权 core:window:allow-start-dragging —— data-tauri-drag-region 拖不动");
  }
  if (!/COMPANION_LABEL: &str = "companion"/.test(readCode(COMPANION_RS))) {
    throw new Error("companion.rs 的 COMPANION_LABEL 与 capability 登记的 label 不一致");
  }
  return "identifier/windows/start-dragging/label 一致";
});



check("★ P9 位置记忆 + **落屏校验**（越界回落右下角；删校验即变红）", () => {
  /* P9 设计 R4：拔掉外接屏后记忆坐标可能落在屏幕外 ⇒ 必须落屏校验、越界回落默认右下角。
     变异①：删掉落屏校验（无条件用记忆位置）⇒ 本条变红（Rust 侧同名单测也会变红）。 */
  const rs = readCode(COMPANION_RS);
  if (!/WindowEvent::Moved/.test(rs)) throw new Error("companion.rs 没有监听 `WindowEvent::Moved`（位置记忆）");
  if (!/available_monitors\(/.test(rs)) throw new Error("companion.rs 没有读显示器列表（落屏校验需要）");
  if (!/primary_monitor\(/.test(rs)) throw new Error("companion.rs 没有读主显示器（默认右下角的基准）");
  if (!/\.any\(\|monitor\| monitor\.contains\(/.test(rs)) {
    throw new Error(
      "companion.rs 缺少落屏校验（`monitors.iter().any(|m| m.contains(x, y))`）—— 拔屏后窗口会落在屏幕外",
    );
  }
  if (!/bottom_right_anchor\(/.test(rs)) throw new Error("companion.rs 缺少右下角回落（默认位置）");
  return "Moved 记忆 · available/primary_monitor · any(contains) 落屏校验 · 右下角回落";
});



check("★ P9 入口分流：`main.tsx` 按 `?window=companion` 渲染 CompanionApp（webui 安全）", () => {
  /* ⚠️ 不能用 `getCurrentWindow().label` 分流：`main.tsx` 在 webui 也执行，那里没有 Tauri
     窗口 API ⇒ 引入 `@tauri-apps/api` 会让 webui 崩。URL 查询两端都安全。 */
  const code = readCode(MAIN_TSX);
  if (!/get\("window"\)\s*===\s*"companion"/.test(code)) {
    throw new Error("main.tsx 没有按 `?window=companion` 分流");
  }
  if (!/<CompanionApp\b/.test(code)) throw new Error("main.tsx 没有渲染 `<CompanionApp />`");
  if (!/new URLSearchParams\(window\.location\.search\)/.test(code)) {
    throw new Error("main.tsx 没有用 URLSearchParams 读查询串");
  }
  if (/getCurrentWindow/.test(code)) {
    throw new Error("main.tsx 用了 `getCurrentWindow` —— webui 无窗口 API，会崩");
  }
  return "?window=companion → CompanionApp · 无 getCurrentWindow";
});



check("★ P9 托盘入口：`CheckMenuItem` + `toggle-companion` 分支（勾选态读真实可见性）", () => {
  const tray = readCode(TRAY_RS);
  if (!/"toggle-companion"/.test(tray)) throw new Error("tray.rs 没有 `toggle-companion` 菜单 id");
  if (!/CheckMenuItem::with_id\([\s\S]{0,200}?"toggle-companion"/.test(tray)) {
    throw new Error("托盘项不是 CheckMenuItem（勾选态 = 可见性，与 lightweight-mode 同款）");
  }
  if (!/companion::toggle\(/.test(tray)) throw new Error("tray.rs 没有调 `companion::toggle`");
  if (!/companion::is_visible\(/.test(tray)) {
    throw new Error("托盘勾选态没有读 `companion::is_visible`（会与真实状态漂移）");
  }
  return "CheckMenuItem · toggle-companion · 读 is_visible";
});



check("★ P9 词条 zh + en 同步（`shared.companion.title`，且骨架真的引用）", () => {
  const zh = localeValue(SHARED_LOCALE_ZH, "shared.companion.title");
  const en = localeValue(SHARED_LOCALE_EN, "shared.companion.title");
  if (!zh || !en) throw new Error("shared.companion.title 在 zh / en 至少一侧为空");
  if (!/会话/.test(zh)) throw new Error(`中文标题不含「会话」：${zh}`);
  if (!/Session/i.test(en)) throw new Error(`英文标题不含 Session：${en}`);
  if (!/shared\.companion\.title/.test(readCode(COMPANION_APP))) {
    throw new Error("companion-app.tsx 没有引用 `shared.companion.title`（死键）");
  }
  return `zh=「${zh}」· en=「${en}」· 骨架已引用`;
});



check("★ P9 只读红线 + 不新增后台循环（companion 命令面无写操作 / 无 spawn；刷新在前端）", () => {
  /* §3.16「不做的」：悬浮窗只读 —— 命令面只有读 / 显隐 / 聚焦。
     ① companion 源码 **+ T02 命令面**（`commands.rs` 的 `companion_*`）都不许出现写操作入口
        （切换账号 / 删除 / 批量 / 禁用模型 / 导出 / 置顶）—— 变异①（给 `companion_jump` 真切账号）
        打在这里 ⇒ 变红；
     ② **不新增 Rust 后台循环**（刷新走前端 webview 轮询 + 既有事件）—— 出现 `spawn(` 即越界，
        否则会触发「登记即执行」硬约束（漏登记 ⇒ 任务永不执行）；
     ③ **正向**：`src/lib/companion.ts` 必须**在前端**轮询（`setInterval`）+ 订阅既有事件 ——
        把 20s 轮询改成 Rust 后台循环（变异②）会让 ② 与 ③ 同时红。 */
  const FORBIDDEN = [
    "switch_account",
    "account_delete",
    "batch-delete",
    "batch_checkin",
    "set_model_disabled",
    "export_backup",
    "toggle_pin",
  ];
  // `spawn_blocking` 是**一次性**任务，不是后台循环 —— 故要求 `spawn` 后紧跟 `(`。
  const BACKGROUND_LOOP =
    /tauri::async_runtime::spawn\s*\(|tokio::spawn\s*\(|std::thread::spawn\s*\(/;

  const rs = readCode(COMPANION_RS);
  const app = readCode(COMPANION_APP);
  const commands = readCode(COMMANDS_RS);
  const lib = readCode(COMPANION_LIB_TS);

  for (const [name, code] of [
    ["companion.rs", rs],
    ["companion-app.tsx", app],
  ]) {
    for (const bad of FORBIDDEN) {
      if (code.includes(bad)) throw new Error(`${name} 出现写操作痕迹：${bad}（悬浮窗只读）`);
    }
  }
  if (BACKGROUND_LOOP.test(rs)) {
    throw new Error(
      "companion.rs 起了后台循环 —— 刷新应走前端轮询 + 既有事件（不碰 BackgroundTask 注册表）",
    );
  }

  // ★ T02：命令面（`commands.rs` 的 companion 命令 + provider）也必须只读、不得起后台循环。
  //    扫描**收窄到函数体** —— 整份 `commands.rs` 里合法的 `switch_account` 会立刻假红。
  const COMMAND_FNS = [
    "companion_status",
    "companion_set_visible",
    "companion_toggle",
    "companion_jump",
    "companion_snapshot",
  ];
  for (const fn of COMMAND_FNS) {
    const body = rustFnBody(commands, fn);
    if (body === null) {
      throw new Error(`commands.rs 找不到 \`${fn}\` —— T02 命令面缺失（只读红线无从校验）`);
    }
    for (const bad of FORBIDDEN) {
      if (body.includes(bad)) {
        throw new Error(`commands.rs 的 \`${fn}\` 出现写操作：${bad}（悬浮窗只读）`);
      }
    }
    if (BACKGROUND_LOOP.test(body)) {
      throw new Error(
        `commands.rs 的 \`${fn}\` 起了后台循环 —— 刷新应在前端 webview（不碰 BackgroundTask 注册表）`,
      );
    }
  }

  // ★ 正向：刷新必须**在前端 webview**。
  if (!/setInterval\s*\(/.test(lib)) {
    throw new Error(
      "src/lib/companion.ts 没有 `setInterval` —— 刷新应在前端 webview 轮询（不新增 Rust 后台循环）",
    );
  }
  if (!/COMPANION_POLL_INTERVAL_MS\s*=\s*20_000/.test(lib)) {
    throw new Error("companion.ts 缺 20s 轮询间隔常量（`COMPANION_POLL_INTERVAL_MS = 20_000`）");
  }
  for (const event of ["switch-progress", "checkin-progress", "trae-checkin-progress"]) {
    if (!lib.includes(event)) {
      throw new Error(`companion.ts 没有订阅既有事件 \`${event}\`（事件驱动刷新缺失）`);
    }
  }

  return "命令面只读 · 无后台循环 · 前端 setInterval 轮询 + 既有事件";
});



check("★ P9 T03 数据防线：未悬停 / 未聚焦渲染占位符，完整标题**不进 DOM**（改回直渲即变红）", () => {
  /* ★ 决策 #3：完整标题**根本不进 DOM**（不是只做视觉 blur）。变异①把标题改回
     「无条件渲染完整标题」⇒ 本条变红。 */
  const row = readCode(COMPANION_ROW);
  // 占位符常量必须存在且是「遮罩」形态（空串等于没占位）。
  if (!/COMPANION_TITLE_PLACEHOLDER\s*=\s*"[^"]+"/.test(row)) {
    throw new Error("companion-row.tsx 缺少标题占位符常量 —— 完整标题会直接进 DOM");
  }
  // ★ 完整标题**只能**出现在 `revealed ?` 三元里：未展开时求值的是占位符。
  if (!/revealed\s*\?\s*displayText\(item\.title\)/.test(row)) {
    throw new Error(
      "完整标题没有挂在 `revealed ? displayText(item.title)` 上 —— 未悬停 / 未聚焦时会泄露明文",
    );
  }
  // 反向：不得存在第二条把 `item.title` 交给 `displayText` 的路径（除三元那一处）。
  const titleRefs = row.match(/displayText\(item\.title\)/g) || [];
  if (titleRefs.length !== 1) {
    throw new Error(`displayText(item.title) 出现 ${titleRefs.length} 次（应恰好 1 次且在三元里）`);
  }
  // 触发条件：悬停 + `:focus-visible`（键盘）**都要有**，否则标题要么永远不可见、要么永远可见。
  if (!/onMouseEnter/.test(row) || !/":focus-visible"/.test(row)) {
    throw new Error("缺少悬停 / `:focus-visible` 展开触发（标题将永远不可见或永远可见）");
  }
  // ★ 无障碍描述**脱敏**：aria-label 走 i18n 的 row.aria（只含 source/state/hint）。
  if (!/aria-label=\{ariaLabel\}/.test(row)) {
    throw new Error("行缺少 aria-label —— 占位符下读屏拿不到任何描述");
  }
  if (!/shared\.companion\.row\.aria/.test(row)) {
    throw new Error("aria-label 未走脱敏描述键 `shared.companion.row.aria`");
  }
  // ★ 不得因为无障碍就把明文塞回去：ariaLabel 的**定义**里不能出现 `item.title`。
  const ariaDef = row.match(/const ariaLabel\s*=\s*([\s\S]*?);/);
  if (!ariaDef) throw new Error("找不到 `const ariaLabel = …` 定义");
  if (/item\.title/.test(ariaDef[1])) {
    throw new Error("aria-label 里出现了完整标题 —— 不能因为无障碍就把明文塞回去");
  }
  return "占位符常量 + revealed 三元 + hover/focus-visible + 脱敏 aria-label（不含标题）";
});



check("★ P9 T03 四态可区分：run/wait/done/fail 四态各有分支且样式两两不同（改重即变红）", () => {
  /* 变异②：把任一态改成与另一态相同的 class（如 failed=done）⇒ 本条变红。 */
  const row = readCode(COMPANION_ROW);
  const m = row.match(/COMPANION_STATE_DOT_CLASS[\s\S]*?=\s*\{([\s\S]*?)\};/);
  if (!m) throw new Error("找不到 `COMPANION_STATE_DOT_CLASS` 表");
  const block = m[1];
  const classes = {};
  for (const state of ["running", "waiting", "done", "failed"]) {
    const cm = block.match(new RegExp(`\\b${state}\\s*:\\s*"([^"]+)"`));
    if (!cm) throw new Error(`四态缺 \`${state}\` 渲染分支`);
    classes[state] = cm[1];
  }
  if (new Set(Object.values(classes)).size !== 4) {
    throw new Error(`四态样式未两两区分：${JSON.stringify(classes)}`);
  }
  // 四态文案键也都要有（否则某态无文案、读屏念不出状态）。
  for (const state of ["running", "waiting", "done", "failed"]) {
    if (!row.includes(`shared.companion.state.${state}`)) {
      throw new Error(`缺 \`${state}\` 状态文案键`);
    }
  }
  return `4 态样式两两不同 · 4 态文案齐备`;
});



check("★ P9 T03 只读：行点击只走 `companion_jump`（聚焦来源），UI 层无任何写操作", () => {
  /* 变异③：给 UI 加一个写操作（如点击直接切账号）⇒ 本条变红。 */
  const row = readCode(COMPANION_ROW);
  const app = readCode(COMPANION_APP);
  for (const [name, code] of [
    ["companion-row.tsx", row],
    ["companion-app.tsx", app],
  ]) {
    for (const bad of COMPANION_UI_FORBIDDEN) {
      if (code.includes(bad)) throw new Error(`${name} 出现写操作痕迹：${bad}（悬浮窗只读）`);
    }
  }
  // 正向：行点击 → onJump；App 把 onJump 接到 companion_jump（聚焦来源，不切账号）。
  if (!/onClick=\{\(\)\s*=>\s*onJump\(item\.id\)\}/.test(row)) {
    throw new Error("行点击没有接到 `onJump(item.id)`");
  }
  if (!/companionJump\(/.test(app)) {
    throw new Error("companion-app.tsx 没有调用 `companionJump`（点击无动作）");
  }
  // 明确反馈（不静默失败）：成功 / 失败都要有文案。
  if (!/shared\.companion\.jump\.ok/.test(app) || !/shared\.companion\.jump\.failed/.test(app)) {
    throw new Error("`companion_jump` 的成功 / 失败反馈文案缺失（会静默失败）");
  }
  return "无写操作 · onClick→onJump→companion_jump · 成功/失败均有反馈";
});



check("★ P9 T03 状态语言：首帧 `<Skeleton>`、空态 `<EmptyState>`（含出口）", () => {
  const app = readCode(COMPANION_APP);
  if (!/<Skeleton\b/.test(app)) throw new Error("首帧加载没有用 `<Skeleton>`（§3.6 状态语言）");
  if (!/<EmptyState\b/.test(app)) throw new Error("空态没有用 `<EmptyState>`");
  // 空态四要素里的「出口」：`action` 必须真的给了（不能只渲染 icon/title/description）。
  if (!/action=\{/.test(app)) throw new Error("空态缺少出口（`action`）—— 用户会被丢在原地");
  // 只读脚注（点击语义 / 标题悬停说明）。
  if (!/shared\.companion\.footnote/.test(app)) {
    throw new Error("缺少只读脚注（点击回到原会话 / 标题悬停显示）");
  }
  return "Skeleton · EmptyState(含 action 出口) · 只读脚注";
});



check("★ P9 T04 侧栏左下角入口存在：`CompanionToggle` 走 `useCompanionVisibility`（删入口即变红）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  /* 变异①（落点 = App.tsx）：删掉侧栏的 `<CompanionToggle />`（或整个组件）⇒ 本条变红。
     理由（P9 B4「入口不是一次性的」）：关掉悬浮窗后必须能从**侧栏左下角**重开 ——
     只剩托盘不满足原型验收（`verify-behaviors.cjs:1204-1212` 点的是侧栏 `cp-toggle`）。 */
  const app = readCode(APP_TSX);
  const body = fnBody(app, "CompanionToggle"); // 组件被删 ⇒ 抛「找不到函数」⇒ 变红
  if (!/useCompanionVisibility\(/.test(body)) {
    throw new Error("`CompanionToggle` 没有用 `useCompanionVisibility`（与托盘 / 关闭按钮不同源）");
  }
  if (!/setVisible\(!visible\)/.test(body)) {
    throw new Error("侧栏入口不是「翻转可见性」的开关（`setVisible(!visible)` 缺失）");
  }
  if (!/<CompanionToggle\b/.test(app)) {
    throw new Error("App.tsx 没有渲染 `<CompanionToggle />` —— 侧栏左下角入口缺失（入口变成一次性的）");
  }
  return "CompanionToggle · useCompanionVisibility · setVisible(!visible) · 已渲染";
});



check("★ P9 T04 不是第二个「看起来能切」的控件：侧栏入口内无 Select / Tabs（改成下拉即变红）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  /* 变异②（落点 = App.tsx 的 `CompanionToggle`）：把图标按钮改成「下拉选择」表达可见性
     ⇒ 本条变红。理由（P9 §1.5 / R8）：可见性**只有**「侧栏 + 托盘 + 窗口内关闭」三面，
     都是同一状态、经 `companion_set_visible` 收敛；再摆下拉 / Tab = 第二个能切的控件。 */
  const body = fnBody(readCode(APP_TSX), "CompanionToggle");
  for (const bad of ["<Select", "SelectTrigger", "<Tabs", 'role="tablist"', "<DropdownMenu"]) {
    if (body.includes(bad)) {
      throw new Error(`侧栏入口出现第二个「看起来能切」的控件：${bad}（可见性只有开关三面）`);
    }
  }
  // 正向：入口就是一个 `<button>` 开关（`aria-pressed` 表明它是 toggle，而非跳转 / 下拉）。
  if (!/aria-pressed=\{visible\}/.test(body)) {
    throw new Error("侧栏入口没有 `aria-pressed={visible}` —— 无法表达「开 / 关」");
  }
  return "无 Select / Tabs / DropdownMenu · aria-pressed 开关";
});



check("★ P9 T04 可见性偏好 hook：L0 localStorage（默认显示）+ listen 同步（缺同步即变红）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  /* 载体必须是 L0 localStorage（§2.1 / §1.5），默认**显示**（§3.16）；且必须 `listen`
     可见性事件与托盘 / 关闭按钮同步（否则三面会各说各话 = 多个能切的控件）。 */
  if (!fs.existsSync(path.join(ROOT, COMPANION_VISIBILITY_TS))) {
    throw new Error(`缺少 ${COMPANION_VISIBILITY_TS}`);
  }
  const lib = readCode(COMPANION_VISIBILITY_TS);
  if (!/buddy-switch\.companion-visible/.test(lib)) {
    throw new Error("可见性偏好没有落到 L0 localStorage（键 `buddy-switch.companion-visible`）");
  }
  if (!/listen<boolean>\(\s*COMPANION_VISIBILITY_EVENT/.test(lib)) {
    throw new Error('hook 没有 `listen("companion-visibility")` —— 与托盘 / 关闭按钮不同步');
  }
  if (!/"companion-visibility"/.test(lib)) {
    throw new Error("hook 的事件名与 companion.rs 的 `VISIBILITY_EVENT` 不一致");
  }
  if (!/raw === null \? true/.test(lib)) {
    throw new Error("偏好默认值不是「显示」（未设置时应返回 true，§3.16「默认显示」）");
  }
  return "localStorage(默认显示) · listen(companion-visibility) · 与托盘/关闭按钮同源";
});



check("★ P9 T04 入口不是一次性的 + 勾选态同步（关闭=隐藏可重开；托盘随事件刷新）", () => {
  /* 两件事：
     ① 「关闭 = 隐藏（不销毁）」在 Rust 侧钉死（`companion.rs` 的 `CloseRequested`）——
        否则「从侧栏重开」会变成「重新创建窗口」，位置记忆 / 状态全丢；
     ② 勾选态同步：侧栏 / 关闭按钮改可见性时托盘勾选态要跟随（`tray.rs` 监听可见性事件）。 */
  const rs = readCode(COMPANION_RS);
  if (!/CloseRequested\s*\{[\s\S]{0,120}?api\.prevent_close\(\)/.test(rs)) {
    throw new Error("companion.rs 的 `CloseRequested` 没有 `prevent_close()` —— 关闭会**销毁**窗口");
  }
  if (!/CloseRequested\s*\{[\s\S]{0,400}?window\.hide\(\)/.test(rs)) {
    throw new Error("companion.rs 的关闭没有 `hide()`（应「隐藏而非销毁」，才能从侧栏 / 托盘重开）");
  }
  const tray = readCode(TRAY_RS);
  if (!/listen\(\s*crate::companion::VISIBILITY_EVENT/.test(tray)) {
    throw new Error("tray.rs 没有监听 `companion-visibility` —— 从侧栏 / 关闭按钮改可见性时勾选态会漂移");
  }
  return "关闭=隐藏（不销毁）· 托盘监听可见性事件刷新勾选态";
});



check("★ P9 T04 词条 zh + en 同步（`shared.companion.entry`，且入口真的引用）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  const zh = localeValue(SHARED_LOCALE_ZH, "shared.companion.entry");
  const en = localeValue(SHARED_LOCALE_EN, "shared.companion.entry");
  if (!zh || !en) throw new Error("shared.companion.entry 在 zh / en 至少一侧为空");
  if (!/会话/.test(zh)) throw new Error(`中文入口文案不含「会话」：${zh}`);
  if (!/Session/i.test(en)) throw new Error(`英文入口文案不含 Session：${en}`);
  if (!/shared\.companion\.entry/.test(readCode(APP_TSX))) {
    throw new Error("App.tsx 没有引用 `shared.companion.entry`（死键）");
  }
  return `zh=「${zh}」· en=「${en}」· 入口已引用`;
});



/* ─────────────────────── P9 · T05 键盘可达性（独立窗口，自管焦点）───────────────────────
 *
 * A8 / P9-ARCH §1.7：`decorations(false)` 的**独立窗口没有系统标题栏**，主窗口的焦点管理
 * **一条都不适用**，也**不能依赖 OS 默认聚焦** ⇒ 这几条必须由**代码**钉死，否则「通过」是空转。
 * ⚠️ 复用主窗口的键盘测试 = 空转（A8 原话）。
 *
 * 变异验证锚（每条都必须能因**同一批实现文件**的改动而变红）：
 *   ① 删掉首次聚焦（`focusEntry` 的调用）     ⇒ 「焦点入口」段变红；
 *   ② 删掉 Esc 分支                          ⇒ 「Esc」段变红；
 *   ③ 把行从原生 `<button>` 改成 `<div onClick>` ⇒ 「行可聚焦」段变红。
 */

check("★ P9 T05 键盘可达性：焦点入口（首次 + 重开）/ Esc / 行原生 button / 拖动不抢焦点", () => {
  const app = readCode(COMPANION_APP);
  const row = readCode(COMPANION_ROW);

  // ① 焦点入口：内容就绪后把焦点落到**第一个可聚焦元素**（行 `<button>` / 空态「刷新」），
  //    取不到再退关闭按钮 —— `decorations(false)` ⇒ 不能依赖 OS 默认聚焦。
  if (!/contentRef\.current\?\.querySelector<HTMLElement>\("button"\)/.test(app)) {
    throw new Error("companion-app.tsx 缺少「取内容区第一个可聚焦元素」的焦点入口（§1.7 焦点入口）");
  }
  if (!/\(first \?\? closeRef\.current\)\?\.focus\(\)/.test(app)) {
    throw new Error("焦点入口没有 `focus()` 调用（焦点落不到任何元素）");
  }
  // 只做**一次**首次聚焦：否则每次刷新都会把焦点从用户手里抢回第一行。
  if (!/didInitialFocusRef/.test(app)) {
    throw new Error("缺少「首次聚焦只做一次」护栏（刷新会反复抢焦点）");
  }
  // 重新可见 ⇒ 送回焦点（隐藏 = 不销毁，重新 show 时 webview 内 DOM 焦点已丢）。
  if (!/listen<boolean>\(\s*"companion-visibility"/.test(app)) {
    throw new Error("没有监听 `companion-visibility` 把焦点送回入口（从侧栏 / 托盘重开后键盘不可达）");
  }

  // ② Esc = 隐藏窗口（独立窗口无系统标题栏，键盘必须能关）。
  if (!/addEventListener\(\s*"keydown"/.test(app) || !/event\.key\s*===\s*"Escape"/.test(app)) {
    throw new Error("缺少 Esc 隐藏窗口的键盘处理（§1.7）");
  }
  if (!/event\.key\s*===\s*"Escape"[\s\S]{0,60}?companionSetVisible\(false\)/.test(app)) {
    throw new Error("Esc 没有接到 `companionSetVisible(false)`（按键无效果）");
  }

  // ③ 行必须是**原生 `<button>`**（Tab / Enter / Space 原生可用），且点击走 `onJump`。
  if (!/<button\b/.test(row)) {
    throw new Error("companion-row.tsx 的行不是原生 `<button>`（键盘 Tab / Enter 失效）");
  }
  if (!/onClick=\{\(\)\s*=>\s*onJump\(item\.id\)\}/.test(row)) {
    throw new Error("行点击没有接到 `onJump(item.id)`");
  }
  if (!/:focus-visible/.test(row)) {
    throw new Error("行缺少 `:focus-visible`（键盘聚焦时看不到焦点 / 标题不展开）");
  }

  // ④ 拖动不抢焦点：拖拽手柄走 `data-tauri-drag-region`（原生拖动，**不产生可聚焦元素**）。
  if (!/data-tauri-drag-region/.test(app)) {
    throw new Error("拖动区缺少 `data-tauri-drag-region` —— 拖动会变成可聚焦元素 / 抢焦点（§1.7）");
  }

  // ⑤ 关闭按钮可聚焦 + 有可读标签（`shared.companion.close` = 「隐藏悬浮窗」）。
  if (!/aria-label=\{t\("shared\.companion\.close"\)\}/.test(app)) {
    throw new Error("关闭按钮缺少可读标签（`shared.companion.close`）—— 读屏 / 键盘用户不知其用途");
  }

  // ⑥ 减弱动效：running 的持续脉冲须尊重 `prefers-reduced-motion`（PLAN §3.6 无障碍基线）。
  if (!/motion-reduce:animate-none/.test(row)) {
    throw new Error("running 脉冲未尊重 `prefers-reduced-motion`（无障碍基线）");
  }

  return "焦点入口(首次+重开) · Esc 隐藏 · 行原生 button · drag-region 不抢焦点 · 关闭按钮可读 · motion-reduce";
});



check("★ P7 设置 10 项子导航：10 项齐备，最后一项是「备份与恢复」，且含 CodeBuddy CLI", () => {
  const code = readCode(BACKUP_SUBNAV);
  const m = code.match(/SETTINGS_SUBNAV[\s\S]*?=\s*\[([\s\S]*?)\];/);
  if (!m) throw new Error("找不到 `SETTINGS_SUBNAV` 表");
  const ids = [...m[1].matchAll(/id:\s*"([a-z]+)"/g)].map((x) => x[1]);
  /* ★ 项数**故意写死**：子导航是设置页唯一导航，多一项少一项都要有意识。
     issue #109 加「CodeBuddy CLI」（`cli`）、issue #111 加「网络」（`network`）都靠这条提醒。
     2026-11-17 去重：删掉 `general`（应用级设置归顶栏 ⚙ 抽屉）与 `gateway`
     （网关配置归网关工作台）后从 11 项收敛为 9 项；R4 加「插件管理」（`plugins`）收敛为 10 项。
     ⚠️ `cli` 是 WorkBuddy 侧独有、`network` 目前只有 Qoder 侧有内容 ——
     各设置页用产品白名单（`WB_/TRAE_/QODER_SETTINGS_SECTIONS`）收窄，所以「表里有 10 项」
     不等于「每个平台都显示 10 项」。 */
  if (ids.length !== 10) throw new Error(`子导航应 10 项，实际 ${ids.length}：${ids.join(",")}`);
  if (ids.includes("general")) throw new Error("设置页不该再有 general —— 应用级设置在顶栏 ⚙ 抽屉");
  if (ids.includes("gateway")) throw new Error("设置页不该再有 gateway —— 网关配置在网关工作台");
  if (!ids.includes("cli")) throw new Error("缺 cli（CodeBuddy CLI 接入方式，issue #109）");
  if (!ids.includes("network")) throw new Error("缺 network（逐包出站代理，issue #111）");
  if (!ids.includes("plugins")) throw new Error("缺 plugins（R4 插件管理目录）");
  if (ids[ids.length - 1] !== "backup") {
    throw new Error(`最后一项应为 backup（备份与恢复），实际 ${ids[ids.length - 1]}`);
  }
  if (!/settings\.subnav\.backup/.test(code)) throw new Error("缺「备份与恢复」标签键");
  return ids.join(" / ");
});



check("★ P7 导入预览是安全阀：逐作用域展示「会改什么」（删计数即变红）", () => {
  /* 变异①：预览不显示新增 / 覆盖 / 跳过 ⇒ 本条必须变红。 */
  const code = readCode(BACKUP_PREVIEW);
  if (!/export function BackupImportPreview/.test(code)) throw new Error("缺导入预览组件");
  // 三个计数必须**逐行绑定**（`row.added` …），删掉那一段渲染即失配
  for (const field of ["added", "overwritten", "skipped"]) {
    if (!new RegExp(`row\\.${field}\\b`).test(code)) {
      throw new Error(`预览未按行渲染「${field}」—— 用户看不到这次导入会改什么`);
    }
  }
  if (!/backup\.import\.preview\.counts/.test(code)) {
    throw new Error("缺计数文案键 `backup.import.preview.counts`");
  }
  if (!/backup\.import\.preview\.relogin/.test(code)) {
    throw new Error("不含凭据时未提示「需重新登录」");
  }
  const zh = localeValue(BACKUP_LOCALE_ZH, "backup.import.preview.counts");
  if (!/新增/.test(zh) || !/覆盖/.test(zh) || !/跳过/.test(zh)) {
    throw new Error(`计数文案不含 新增/覆盖/跳过：${zh}`);
  }
  return "逐行计数（added/overwritten/skipped）+ 需重新登录提示";
});



check("★ P7 文案红线：不得写「备份完整」，必须写「凭据不含在内，导入后需重新登录」", () => {
  /* 变异②：把 `backup.credentials.notice` 改成「备份完整」⇒ 本条必须变红。 */
  const zh = localeValue(BACKUP_LOCALE_ZH, "backup.credentials.notice");
  const en = localeValue(BACKUP_LOCALE_EN, "backup.credentials.notice");
  if (!/凭据不含在内/.test(zh) || !/重新登录/.test(zh)) {
    throw new Error(`zh 未如实说明「凭据不含在内，导入后需重新登录」：${zh}`);
  }
  if (!/Credentials are not included/i.test(en) || !/sign in again/i.test(en)) {
    throw new Error(`en 未如实说明凭据不含在内：${en}`);
  }
  /* ⚠️ 必须**剥注释**再搜：本仓注释里就写着「不得写『备份完整』」——不剥会把注释当文案。 */
  for (const rel of [BACKUP_LOCALE_ZH, BACKUP_LOCALE_EN]) {
    const raw = stripComments(fs.readFileSync(path.join(ROOT, rel), "utf8"));
    if (/备份完整|backup complete/i.test(raw)) {
      throw new Error(`${path.basename(rel)} 出现假承诺「备份完整 / backup complete」`);
    }
  }
  if (!/backup\.credentials\.notice/.test(readCode(BACKUP_SECTION))) {
    throw new Error("`backup.credentials.notice` 没有被渲染（死键）");
  }
  return `zh=「${zh}」· en=「${en}」· 已引用`;
});



check("★ P7 定时备份开关：默认开、且**必须能关**（删开关即变红）", () => {
  /* 变异③：删掉「启用定时自动备份」开关（只剩默认开、不能关）⇒ 本条必须变红。 */
  const code = readCode(BACKUP_SECTION);
  if (!/id="backup-auto-enabled"/.test(code)) {
    throw new Error("缺定时备份开关（`id=\"backup-auto-enabled\"`）—— 用户无法关闭定时备份");
  }
  if (!/autoConfig\?\.enabled/.test(code)) throw new Error("开关未绑定 `autoConfig?.enabled`");
  if (!/toggleAuto/.test(code) || !/api\.saveAutoBackupConfig/.test(code)) {
    throw new Error("开关未接到 `saveAutoBackupConfig`（改了不落盘 = 假开关）");
  }
  if (!/backup\.auto\.enableDesc/.test(code)) throw new Error("缺开关说明（关闭后不再产生新备份）");
  const zh = localeValue(BACKUP_LOCALE_ZH, "backup.auto.enableDesc");
  if (!/关闭/.test(zh) || !/保留/.test(zh)) {
    throw new Error(`说明未讲清「关闭后不再产生、已产生的保留」：${zh}`);
  }
  return "绑定 autoConfig.enabled · 接 saveAutoBackupConfig · 说明含关闭语义";
});



check("★ P7 预估由实际勾选推导（全不勾 ⇒ 无可导出；勾选变 ⇒ 预估变）", () => {
  const lib = loadTs(path.join(ROOT, BACKUP_SELECTION));
  const stats = {
    "wb-cn": { accounts: 3, config: 4, gateway: 2 },
    "wb-global": { accounts: 2, config: 4, gateway: 1 },
    "trae-cn": { accounts: 5, config: 4, gateway: 0 },
    "trae-global": { accounts: 1, config: 4, gateway: 0 },
    "qoder-cn": { accounts: 2, config: 4, gateway: 2 },
    "qoder-global": { accounts: 1, config: 4, gateway: 1 },
  };
  const all = lib.defaultBackupSelection();
  if (lib.selectedScopeCount(all) !== 6) throw new Error("默认应全选 6 个作用域（3 平台 × 2 区域，D14）");
  if (!lib.hasAnySelection(all)) throw new Error("默认应可导出");

  const none = { ...all };
  for (const scope of ["wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "qoder-global"]) {
    none[scope] = { accounts: false, config: false, gateway: false };
  }
  if (lib.hasAnySelection(none)) throw new Error("全不勾仍判为可导出 —— R10（空备份）");
  const estNone = lib.estimateBackup(none, false, stats);
  if (estNone.scopes !== 0 || estNone.parts !== 0 || estNone.accounts !== 0) {
    throw new Error("全不勾时预估应全 0");
  }

  const estAll = lib.estimateBackup(all, false, stats);
  if (estAll.scopes !== 6 || estAll.parts !== 18) {
    throw new Error(`全选应 6 作用域 × 3 分区，实际 ${estAll.scopes}/${estAll.parts}`);
  }
  if (estAll.accounts !== 14) throw new Error(`账号合计应 14，实际 ${estAll.accounts}`);

  // 关掉 trae-cn 的「账号」分区 ⇒ 账号数 / 分区数必须变（写死数字即不通过）
  const tweaked = lib.toggleScopePart(all, "trae-cn", "accounts");
  const estTweak = lib.estimateBackup(tweaked, false, stats);
  if (estTweak.accounts !== 9) throw new Error(`关掉 trae-cn 账号后应 9，实际 ${estTweak.accounts}`);
  if (estTweak.parts !== 17) throw new Error(`分区数应 17，实际 ${estTweak.parts}`);
  if (lib.scopeCheckState(tweaked, "trae-cn") !== "mixed") throw new Error("半选应为 mixed");
  if (lib.scopeCheckState(all, "trae-cn") !== "all") throw new Error("全选应为 all");
  if (!(lib.estimateBackup(all, true, stats).bytes > estAll.bytes)) {
    throw new Error("含凭据的预估体积应更大");
  }
  return "默认 6×3 · 全不勾=0 · 勾选变则预估变 · 半选=mixed";
});



check("★ P7 设置页接线：共享应用级页面 + 备份分区 + 全不勾禁用导出", () => {
  /* IR-1 M-10：三平台设置页共用 `AppLevelSettingsPage`；旧 10 分区子导航不再渲染。
     备份导出 / 导入 / 自动备份是应用级能力，必须仍在共享页内可用。 */
  const shared = readCode("src/components/settings/app-level-settings.tsx");
  if (!/<BackupSection\b/.test(shared)) throw new Error("共享设置页没有渲染备份分区");
  if (!/RELOCATION_ENTRIES/.test(shared)) throw new Error("共享设置页没有去向说明条目");
  if (!/relocateLegacySection/.test(shared)) {
    throw new Error("共享设置页未按旧 section 映射重定向");
  }
  for (const page of [
    "src/pages/SettingsPage.tsx",
    "src/pages/TraeSettingsPage.tsx",
    "src/pages/QoderSettingsPage.tsx",
  ]) {
    const code = readCode(page);
    if (!/AppLevelSettingsPage/.test(code)) throw new Error(`${page} 未接入共享应用级设置页`);
    if (/<SettingsSubnav\b/.test(code)) throw new Error(`${page} 仍渲染旧子导航`);
  }
  const section = readCode(BACKUP_SECTION);
  if (!/hasAnySelection/.test(section)) throw new Error("导出按钮未按「全不勾」判定");
  if (!/disabled=\{pending \|\| !canExport\}/.test(section)) {
    throw new Error("导出按钮未禁用 —— 全不勾仍可导出空备份（R10）");
  }
  return "共享页接线 · 备份分区 · 全不勾禁用导出";
});



check("★ 网关页两个轴：类型表 + 分区表按类型分家 + 三页接线（2026-10-15 起，替代原「7 项子导航」）", () => {
  /* 为什么改：统一网关**跨全部作用域**，而独立网关的 6 个分区**都随作用域过滤** ——
     两个正交的轴挤在同一层是结构错位。现在拆成「类型 × 分区」，类型切换在左栏顶部。
     变异①：把类型表删掉 / 退回单表 ⇒ 下面任一断言变红。 */
  const nav = readCode("src/components/gateway/gateway-subnav.tsx");
  const idsOf = (re, what) => {
    const m = nav.match(re);
    if (!m) throw new Error("找不到表：" + what);
    return [...m[1].matchAll(/id:\s*"([a-z-]+)"/g)].map((x) => x[1]);
  };
  const types = idsOf(/GW_TYPES[\s\S]*?=\s*\[([\s\S]*?)\];/, "GW_TYPES");
  if (types.join(",") !== "independent,unified") {
    throw new Error(`类型应为 independent / unified，实际 ${types.join(" / ")}`);
  }
  const indep = idsOf(/GW_INDEPENDENT_SECTIONS[\s\S]*?=\s*\[([\s\S]*?)\];/, "GW_INDEPENDENT_SECTIONS");
  const wantIndep = ["overview", "keys", "models", "pool", "proxy", "logs"];
  if (indep.join(",") !== wantIndep.join(",")) {
    throw new Error(`独立网关分区应为 ${wantIndep.join(" / ")}，实际 ${indep.join(" / ")}`);
  }
  const uni = idsOf(/GW_UNIFIED_SECTIONS[\s\S]*?=\s*\[([\s\S]*?)\];/, "GW_UNIFIED_SECTIONS");
  /* ⚠️ 统一网关侧的分区 id **必须带 \`u-\` 前缀**：两个类型的分区 id 集合必须**不相交**，
     否则切类型会停在另一个类型的同名分区上（渲染成空）。 */
  for (const id of uni) {
    if (!id.startsWith("u-")) throw new Error(`统一网关分区 id 必须带 u- 前缀：${id}`);
  }
  if (indep.some((id) => uni.includes(id))) throw new Error("两个类型的分区 id 不得相交");
  /* 分区必须**按类型 fail-closed**（\`gatewaySection\`），不能整表查找。 */
  if (!/export function gatewaySection\(type: GatewayType/.test(nav)) {
    throw new Error("缺按类型 fail-closed 的 `gatewaySection`");
  }
  if (!/export function parseGatewayDeepLink\(/.test(nav)) {
    throw new Error("缺 `parseGatewayDeepLink`（两代旧深链兼容）");
  }
  /* ★ 表里的每一项都必须在页面上**真的接线** —— 摆了入口没接实现比不摆更糟
     （本项目已出过同类事故）。统一网关的分区走同一个 \`<UnifiedGatewayView section=…>\`。 */
  for (const page of ["src/pages/ApiServicePage.tsx", "src/pages/TraeApiServicePage.tsx", "src/pages/QoderApiServicePage.tsx"]) {
    const code = readCode(page);
    if (!/<GatewayShell\b/.test(code)) throw new Error(`${page} 没有接网关外壳`);
    if (!/parseGatewayDeepLink/.test(code)) throw new Error(`${page} 未接线两个轴的深链解析`);
    if (!/function goType\(/.test(code)) throw new Error(`${page} 切类型未接线（缺 goType）`);
    if (!/function goSub\(/.test(code)) throw new Error(`${page} 切换分区未写 URL（缺 goSub）`);
    if (!/<UnifiedGatewayView\b/.test(code)) throw new Error(`${page} 未渲染 <UnifiedGatewayView>`);
    for (const id of uni) {
      if (!code.includes(`section="${id.replace(/^u-/, "")}"`)) {
        throw new Error(`${page} 未渲染统一网关分区 ${id}（表里有、页面上没接线）`);
      }
    }
  }
  /* 外壳自带 \`data-split-layout\`（900px 转纵向）与左栏容器 —— 三页共用一份。 */
  const shell = readCode("src/components/gateway/gateway-shell.tsx");
  if (!/data-split-layout/.test(shell)) throw new Error("GatewayShell 缺 data-split-layout（900px 以下不转纵向）");
  if (!/data-gateway-sidebar/.test(shell)) throw new Error("GatewayShell 缺 data-gateway-sidebar（左栏容器）");
  /* 变异②：Trae / Qoder 若把「请求代理」也渲染出来（P12 的 C 路只覆盖 WorkBuddy 网关端口）⇒ 变红。 */
  for (const page of ["src/pages/TraeApiServicePage.tsx", "src/pages/QoderApiServicePage.tsx"]) {
    if (!/GW_INDEPENDENT_SECTIONS_NO_PROXY/.test(readCode(page))) {
      throw new Error(`${page} 未去掉「请求代理」（该能力只覆盖 WorkBuddy）`);
    }
  }
  return `类型 ${types.join("/")} · 独立 ${indep.length} 项 · 统一 ${uni.join("/")} · 三页接线 · Trae/Qoder 去 proxy`;
});



check("★ P7 冲突策略只有三种（不渲染「逐条询问」，§7 #5）", () => {
  const code = readCode(BACKUP_PREVIEW);
  for (const policy of ["keepLocal", "overwrite", "keepBoth"]) {
    if (!code.includes(policy)) throw new Error(`缺冲突策略 ${policy}`);
  }
  if (/\bask\b/i.test(code) || /逐条询问/.test(code)) {
    throw new Error("渲染了「逐条询问」（Ask）—— 本期 UI 裁剪，有入口即假承诺");
  }
  const zh = localeValue(BACKUP_LOCALE_ZH, "backup.import.conflict.keepLocal");
  if (!/保留本地/.test(zh)) throw new Error(`默认策略文案应为「保留本地」：${zh}`);
  return "keepLocal / overwrite / keepBoth 三种 · 无 Ask";
});



check("★ P7 appSettings localStorage 段：键名与各来源模块逐字一致（漂移即变红）", () => {
  const code = readCode(APP_SETTINGS_SNAPSHOT);
  const pairs = [
    ["buddy-switch.language", "src/lib/i18n.ts"],
    ["buddy-switch.theme", "src/lib/theme.ts"],
    ["buddy-switch:v1:last-scope", "src/lib/scope.ts"],
  ];
  for (const [key, source] of pairs) {
    if (!code.includes(`"${key}"`)) {
      throw new Error(`${path.basename(APP_SETTINGS_SNAPSHOT)} 缺键 ${key}`);
    }
    if (!readCode(source).includes(`"${key}"`)) {
      throw new Error(`${path.basename(source)} 不再声明 ${key}（键漂移）`);
    }
  }
  if (!/readAppSettingsSnapshot/.test(code) || !/applyAppSettingsSnapshot/.test(code)) {
    throw new Error("缺读 / 回写函数");
  }
  if (!/containsCredential/.test(code)) throw new Error("缺凭据护栏（代理 URL 可能含 user:pass@）");
  return "3 键与来源逐字一致 · 读/写/凭据护栏齐备";
});



check("★ P7 词条 zh + en 同步（备份域逐键对齐，且已组合进词表）", () => {
  const zh = fs.readFileSync(path.join(ROOT, BACKUP_LOCALE_ZH), "utf8");
  const en = fs.readFileSync(path.join(ROOT, BACKUP_LOCALE_EN), "utf8");
  const keys = (src) => [...src.matchAll(/"(backup\.[^"]+)"\s*:/g)].map((m) => m[1]);
  const zhKeys = new Set(keys(zh));
  const enKeys = new Set(keys(en));
  const missing = [...zhKeys].filter((k) => !enKeys.has(k));
  if (missing.length) throw new Error(`en 缺 ${missing.length} 个键：${missing.slice(0, 5).join(", ")}`);
  const extra = [...enKeys].filter((k) => !zhKeys.has(k));
  if (extra.length) throw new Error(`en 多出 ${extra.length} 个键：${extra.slice(0, 5).join(", ")}`);
  if (zhKeys.size < 20) throw new Error(`备份词条过少（${zhKeys.size}）—— 是不是没组合进来？`);
  if (!/domains\/backup\.zh/.test(readCode("src/locales/zh.ts"))) throw new Error("zh.ts 未组合 backup 域");
  if (!/domains\/backup\.en/.test(readCode("src/locales/en.ts"))) throw new Error("en.ts 未组合 backup 域");
  return `${zhKeys.size} 键 zh=en 且已组合`;
});



check("★ P7 白屏防线 + 状态语言：displayText / Skeleton / Loader2 / EmptyState(含出口)", () => {
  for (const rel of [BACKUP_PREVIEW, BACKUP_SECTION]) {
    if (!/displayText/.test(readCode(rel))) {
      throw new Error(`${path.basename(rel)} 未用 displayText（对象当 React 子节点 ⇒ 白屏）`);
    }
  }
  if (!/displayText\(scope\)/.test(readCode(BACKUP_PREVIEW))) {
    throw new Error("作用域标签未过 displayText");
  }
  const section = readCode(BACKUP_SECTION);
  if (!/<Skeleton\b/.test(section)) throw new Error("区块首次加载缺 <Skeleton>");
  if (!/<Loader2\b/.test(section)) throw new Error("操作中缺 <Loader2>（按钮内，不是加载态）");
  if (!/<EmptyState\b/.test(section)) throw new Error("缺 <EmptyState>");
  if (!/action=\{/.test(section)) throw new Error("<EmptyState> 缺出口（action）");
  return "displayText · Skeleton · Loader2 · EmptyState(含出口)";
});



check("★ P7 凭据红线（可证伪）：CREDENTIAL_KEYS 用真实键、剥离与搜索共用同一常量、测试真种入凭据", () => {
  /* 变异①：删掉 `export_backup` 里的 `strip_credentials(...)` ⇒ 本条变红。
     变异②：把搜索键改成只有 camelCase（丢掉 snake_case）⇒ 本条变红（旧判据的假阴性）。 */
  const code = readCode(BACKUP_RS);
  // 键集必须含**真实** snake_case 键（用 camelCase 会让断言恒真）。
  for (const key of ["access_token", "refresh_token", "accessToken", "refreshToken", "$wbEncrypted", "jwt"]) {
    if (!code.includes(`"${key}"`)) {
      throw new Error(`CREDENTIAL_KEYS 缺真实键 ${key}（缺它则断言漏检）`);
    }
  }
  // 实现层：export_backup 必须真的调用剥离。
  if (!/pub fn export_backup[\s\S]{0,500}strip_credentials\(/.test(code)) {
    throw new Error("export_backup 未调用 strip_credentials —— 导出可能带凭据");
  }
  // 验收层与实现层共用同一常量（杜绝判据漂移）。
  if (!/contains_credential_key[\s\S]{0,220}CREDENTIAL_KEYS/.test(code)) {
    throw new Error("contains_credential_key 未复用 CREDENTIAL_KEYS（判据漂移）");
  }
  // ★ 端到端测试必须**真种入带凭据的账号**，否则「0 命中」恒真（假阴性）。
  if (!/save_accounts_for[\s\S]{0,1500}contains_credential_key/.test(code)) {
    throw new Error("导出测试未种入凭据 —— 「搜不到凭据键」会恒真（假断言）");
  }
  return "6 真实键 · 剥离/搜索共用常量 · 导出测试真种入凭据";
});



check("★ P7 导入幂等：默认保留本地（KeepLocal）· 账号级仍 (Overwrite, Require)", () => {
  /* 变异③：把默认策略改成 KeepBoth（每次增行）⇒ 幂等断言变红（此条锚住默认值）。 */
  const code = readCode(EXPORT_IMPORT_RS);
  if (!/"" => Ok\(ConflictPolicy::KeepLocal\)/.test(code)) {
    throw new Error("空策略未回落保留本地（D16 安全默认）—— 幂等前提被破");
  }
  if (!/ConflictPolicy::KeepLocal \| ConflictPolicy::Ask => MergeOutcome::KeptLocal/.test(code)) {
    throw new Error("KeepLocal 命中 uid 未返回 KeptLocal（不覆盖、不增行）—— 幂等被破");
  }
  if (!/merge_import_record\(\s*accounts,\s*item,\s*ConflictPolicy::Overwrite,\s*TokenPolicy::Require/.test(code)) {
    throw new Error("账号级导入未用 (Overwrite, Require) —— P0-1「CN 行为零变化」被改");
  }
  if (!/TokenPolicy::Allow/.test(readCode(BACKUP_SECTIONS_RS))) {
    throw new Error("全局备份未用 TokenPolicy::Allow —— 不含凭据的备份会一条都导不进");
  }
  return "默认 KeepLocal · 命中 uid=KeptLocal · 账号级(Overwrite,Require) · 全局 Allow";
});
}
module.exports = { register };
