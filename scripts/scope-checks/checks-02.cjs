// B6 物理拆分（纯搬移，断言/执行顺序不变）：scope 注册表检查分组 02（原文件 check#30..#58）。
const S = require("./_shared.cjs");
function register() {
  const { fs, path, ts, ROOT, MULTI_FILE_SOURCES, readAggregatedSource, readMovedModuleSource, readSessionRsSource, STUBS, presetWin, loadTs, scope, registry, useScopeMod, passed, failures, check, stripComments, listSourceFiles, enclosingBraces, readCode, WB_PAGE, TRAE_PAGE, CATALOG_SOURCE, CATALOG_BAR, WB_GUIDE, TRAE_GUIDE, WB_LOCALE_ZH, TRAE_LOCALE_ZH, SHARED_LOCALE_ZH, localeValue, P10_TAURI_COMMANDS, P10_TAURI_LIB, P10_SERVER_API, P10_SERVER_MAIN, P10_CATALOG_RS, P10_CATALOG_PROBE_RS, P10_TRAE_MODEL_LIST, P10_CATALOG_SOURCE, p10StubT, typesMod, MODEL_TABLE, WB_MODEL_LIST, TRAE_MODEL_LIST, SHARED_LOCALE_EN, GW_SRC_DIR, GW_DISABLED_RS, GW_MODELS_RS, GW_CHAT_RS, GW_MESSAGES_RS, GW_TRAE_ROUTES_RS, GW_TRAE_PAYLOAD_RS, usesSharedIsDisabled, snippetsMod, echoT, SNIPPET_BASE, paletteLib, scopeShortcutsLib, paletteActionsLib, shortcutPrefLib, drawerTabLib, aggregateModeLib, firstRunLib, accountSearchLib, PALETTE_LIB, PALETTE_COMPONENT, FIRST_RUN_COMPONENT, APP_SETTINGS, APP_TSX, FOUR_SCOPES, REAL_SCOPES, TEN_SCOPES, memStorage, paletteCtx, fnBody, RECYCLE_BIN, RECYCLE_BIN_LOCALE_ZH, RECYCLE_BIN_LOCALE_EN, UNDO_TOAST, SHELL_LOCALE_ZH, SHELL_LOCALE_EN, sliceFrom, makeToastStub, loadUndoToastRuntime, undoToastHarness, COMPANION_RS, COMPANION_CAP, COMPANION_APP, COMPANION_LIB_TS, COMMANDS_RS, TAURI_CONF, MAIN_TSX, TRAY_RS, readJson, rustFnBody, COMPANION_ROW, COMPANION_UI_FORBIDDEN, COMPANION_VISIBILITY_TS, BACKUP_PREVIEW, BACKUP_SECTION, BACKUP_SUBNAV, BACKUP_SELECTION, APP_SETTINGS_SNAPSHOT, BACKUP_LOCALE_ZH, BACKUP_LOCALE_EN, BACKUP_RS, BACKUP_SECTIONS_RS, EXPORT_IMPORT_RS, CONFIG_RS, BACKGROUND_RS, TAURI_LIB_RS, SERVER_MAIN_RS, P5_PRODUCT_RS, P5_REGION_RS, P5_ACCOUNT_RS, P5_PROGRAMS_RS, P5_POOL_MOD_RS, P5_API_TS, P5_SERVER_RS, P5_API_CONTRACT_CJS, programSlotIds, P5_TRAE_ACCOUNT_RS, P5_SCHEDULER_RS, RECYCLE_SHEET, RECYCLE_ZH, RECYCLE_EN, P5_TRASH_IT, SESSIONS_PAGE, TRAE_SESSIONS_PAGE, SESSIONS_LOCALE_ZH, SESSIONS_LOCALE_EN, SESSION_REPLICAS_LIB, SESSION_REPLICA_VIEW, SESSION_RS, RESTART_CONFIRM_DIALOG, SWITCH_ACCOUNT_DIALOG, WB_ACCOUNTS_LOCALE_ZH, WB_ACCOUNTS_LOCALE_EN, SOURCE_ACCOUNT_PICKER, MIGRATION_SUMMARY, SESSION_TREE_LIB, USAGE_CHARTS, USAGE_CAPTION, USAGE_COMPONENTS, WB_LOCALE_EN, WB_OVERVIEW_ZH, usageSource, stubComponent, loadUsageComponent, collectElements } = S;


check("★ P3 用量页三平台共用同一组件（同概览页的模式；Qoder 于 2026-10-18 接回）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  const app = stripComments(fs.readFileSync(path.join(ROOT, "src/App.tsx"), "utf8"));
  const block = app.match(/const SCOPED_ROUTES[\s\S]*?\n\};/);
  if (!block) throw new Error("找不到 SCOPED_ROUTES");

  /* 三个平台（workbuddy / trae / qoder）都把 `usage` 指到同一个 `UsagePage`。
     ★ 2026-10-18：Qoder 由 `QoderPendingPage` 改为 `UsagePage`（issue #46 的 C 项）——
       后端 `qoder_usage` 命令、`USAGE_PAGES.qoder`、`QoderUsagePage` 早已就位，
       入口停在占位页 = 有真实数据却显示「尚未接入」。期望值随之 2 → 3。 */
  const n = (block[0].match(/\busage: UsagePage,/g) || []).length;
  if (n !== 3) {
    throw new Error(`\`usage: UsagePage\` 在 SCOPED_ROUTES 里出现 ${n} 次，期望 3（三平台共用）`);
  }
  /* 反向钉住「不要退回占位页」：Qoder 的 usage 入口一旦改回 `QoderPendingPage` 立即红。 */
  if (!/qoder:\s*\{[\s\S]*?usage: UsagePage,/.test(block[0])) {
    throw new Error("qoder 的 usage 入口没有指向 UsagePage —— 不该退回占位页");
  }

  const page = stripComments(fs.readFileSync(path.join(ROOT, "src/pages/UsagePage.tsx"), "utf8"));
  if (!/platformOfPath\(/.test(page)) throw new Error("用量页没有从路由推平台");
  if (!/USAGE_PAGES/.test(page)) throw new Error("用量页没有按平台映射子页面");

  /* 六个页面都要 **lazy**：都静态引入会让「用量」首次加载同时拉多页。 */
  for (const c of [
    "TokenStatsPage",
    "CreditStatsPage",
    "TraeTokenStatsPage",
    "TraeCreditsPage",
    "QoderUsagePage",
    "QoderCreditsPage",
  ]) {
    if (!new RegExp(`lazy\\(\\(\\) => import\\("@/pages/${c}"\\)\\)`).test(page)) {
      throw new Error(`用量页没有 lazy 加载 \`${c}\``);
    }
  }
  /* ★ 2026-10-21：Qoder 四个视图齐了（原先只有趋势）。
     守三件事：① 四个子 Tab 都在；② `tokenViews: true`（否则趋势/模型/会话传不进 `view`）；
     ③ credits 指向**独立**的余额页（指回 QoderUsagePage 就退回「积分页显示趋势图」那个错）。 */
  if (!/qoder:\s*\[[^\]]*"trend"[^\]]*"models"[^\]]*"sessions"[^\]]*"credits"/.test(page)) {
    throw new Error("`PLATFORM_TABS.qoder` 没有四个视图（趋势 / 模型 / 会话 / 积分）");
  }
  if (!/qoder:\s*\{[^}]*tokenViews: true/.test(page)) {
    throw new Error("`USAGE_PAGES.qoder` 没开 token 视图 —— 趋势/模型/会话三视图传不进 `view`");
  }
  if (!/qoder:\s*\{[^}]*credits: QoderCreditsPage/.test(page)) {
    throw new Error("`USAGE_PAGES.qoder.credits` 没有指向 `QoderCreditsPage`（余额是另一个口径）");
  }
  return "三平台共用 · 从路由推平台 · 6 个子页面均 lazy · Qoder 四视图（余额独立成页）";
});



check("★ P2 顶栏作用域选择器：存在 ScopeSelector · 由 TopBar 渲染 · 覆盖全部作用域 · 不在页面内", () => {
  const scopeSelector = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/shell/scope-selector.tsx"), "utf8"),
  );
  const topBar = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/shell/top-bar.tsx"), "utf8"),
  );
  const app = stripComments(fs.readFileSync(path.join(ROOT, "src/App.tsx"), "utf8"));

  /* ① 组件存在且导出（L1 作用域的唯一控件）。 */
  if (!/export function ScopeSelector\(/.test(scopeSelector)) {
    throw new Error("没有 `ScopeSelector` 组件（`src/components/shell/scope-selector.tsx`）");
  }

  /* ② 覆盖**全部**作用域：必须遍历注册表常量 `SCOPES`（可带过滤）——
     写死会在新增平台/区域时静默漏项（正是本门禁要防的那类漂移）。
     P17：白名单模式允许使用 `SCOPES.filter((s) => visibleScopes.includes(s)).map(...)` */
  if (!/SCOPES\.filter[\s\S]*?visibleScopes[\s\S]*?\.map\s*\(|SCOPES\.map\s*\(/.test(scopeSelector)) {
    throw new Error("`ScopeSelector` 没有遍历 `SCOPES` —— 作用域菜单会漏项");
  }

  /* ③ 渲染在**顶栏**（L1 位置固定、不随产品/页面换血，§3.1）。 */
  if (!/<ScopeSelector\b/.test(topBar)) {
    throw new Error("`ScopeSelector` 没有被 `TopBar` 渲染");
  }
  if (!/<TopBar\b/.test(app)) {
    throw new Error("`TopBar` 没有被 `Layout` 渲染");
  }

  /* ④ 旧形态必须**彻底删除**：侧栏的产品 Tab / 区域 Tab 不得复活 ——
     两个位置各放一个「看起来能切」的控件，用户就不知道哪个生效（§1.5 纪律）。 */
  if (/ProductSwitch|ScopeSwitch/.test(app)) {
    throw new Error("App.tsx 仍残留 `ProductSwitch` / `ScopeSwitch` —— 作用域只应在顶栏一处");
  }

  /* ⑤ 页面内不得出现作用域选择器（同上：避免第二处「看起来能切」）。 */
  const pagesDir = path.join(ROOT, "src/pages");
  for (const file of fs.readdirSync(pagesDir)) {
    if (!file.endsWith(".tsx")) continue;
    const page = stripComments(fs.readFileSync(path.join(pagesDir, file), "utf8"));
    if (/ScopeSelector/.test(page)) {
      throw new Error(`页面 ${file} 内出现 \`ScopeSelector\` —— 作用域切换只应在顶栏`);
    }
  }

  return "顶栏渲染 · 覆盖 SCOPES · 旧侧栏切换器已删 · 页面内无";
});



check("★ P1 接线：三个区域页面都走 `useScope`（不许退回各页自持状态）", () => {
  const files = [
    "src/pages/AccountsPage.tsx",
    "src/pages/TokenStatsPage.tsx",
    "src/pages/CreditStatsPage.tsx",
  ];
  const code = new Map(
    files.map((f) => [f, stripComments(fs.readFileSync(path.join(ROOT, f), "utf8"))]),
  );

  const missing = files.filter((f) => !/useScope\(/.test(code.get(f)));
  if (missing.length) throw new Error(`未接入 useScope：${missing.join(", ")}`);

  // 反例：账号页不该再有「组件自持区域」——那正是 P1 要消除的缺陷
  if (/useState<Region>\(\s*"cn"\s*\)/.test(code.get(files[0]))) {
    throw new Error('账号页又出现 useState<Region>("cn") —— 那是 P1 之前的自持状态');
  }
  return `${files.length} 个页面已接入`;
});



check("★ 统计页不再回写旧的「各页独立」偏好键（P1 起由 useScope 统一记忆）", () => {
  for (const f of ["src/pages/TokenStatsPage.tsx", "src/pages/CreditStatsPage.tsx"]) {
    const code = stripComments(fs.readFileSync(path.join(ROOT, f), "utf8"));
    if (/persistPreferredRegion\s*\(/.test(code)) {
      throw new Error(`${f} 仍在回写旧键 —— 作用域记忆已统一到 useScope`);
    }
  }
  return "两个统计页都不再回写旧键";
});



check("★ P4 卡片常规可点区 ≤4：程序位行算 1 组（勾选框 / 程序位行 / 更多菜单 = 3）", () => {
  /* §1.3：卡片瘦身把「备注编辑」「资源包展开」移进抽屉，常规可点区收敛到 3。
     口径：**程序位行算 1 组**（不是 3 枚按钮）—— 它是单一定义、页脚引用一次。
     所以静态计数**不数 `<Button>`**（那会把 3 枚程序位按钮数成 3 组），而数**可点组**：
     勾选框(1) + 程序位行(1) + 更多菜单(1) = 3 ≤ 4。 */
  /* ★ 2026-10-10：两张卡的程序位行**改用同一个名字** `programRow`（Trae 侧原为 `programControls`）。
     本次重构的目标是「用原型统一两个平台的交互」，同一结构在两处叫两个名字只会让人以为它们不同。
     名字一致之后，下面的计数断言对两张卡是**同一套判据** —— 顺带把「两卡同构」钉住。 */
  const cards = [
    { file: "src/components/account-card.tsx", row: "programRow" },
    { file: "src/components/trae-account-card.tsx", row: "programRow" },
  ];
  const summary = [];
  for (const { file, row } of cards) {
    const base = path.basename(file);
    const code = stripComments(fs.readFileSync(path.join(ROOT, file), "utf8"));

    /* 防回退①：备注编辑 / 资源包展开的可点区已迁入抽屉（§1.3 移出项），卡片里不得再有。
       这两个符号是那两类交互的入口；重新出现 = 可点区又膨胀、且卡片与抽屉出现两个入口。 */
    for (const gone of ["beginRemarkEdit", "setResourcesOpen"]) {
      if (code.includes(gone)) {
        throw new Error(`${base} 又出现 \`${gone}\` —— 该可点区已迁入抽屉（§1.3），不应留在卡片`);
      }
    }

    /* 防回退②：程序位行必须**单一定义 + 一处引用**（页脚）。
       拆成多处定义会被静态计数当成多组，且两套渲染迟早漂移（§1.3 收敛动因）。 */
    const defs = (code.match(new RegExp(`const\\s+${row}\\s*=`, "g")) || []).length;
    if (defs !== 1) {
      throw new Error(`${base} 的程序位行 \`${row}\` 定义了 ${defs} 处，应为 1 处（单一定义）`);
    }
    const refs = (code.match(new RegExp(`\\{${row}\\}`, "g")) || []).length;
    if (refs !== 1) {
      throw new Error(`${base} 的程序位行 \`${row}\` 被引用 ${refs} 次，应为 1 次（页脚）`);
    }

    // 可点组计数：勾选框 + 程序位行 + 更多菜单（菜单以其触发器 `DropdownMenuTrigger` 代表存在）。
    const checkboxDefs = (code.match(/const\s+checkbox\s*=/g) || []).length;
    if (checkboxDefs !== 1) throw new Error(`${base} 的勾选框定义了 ${checkboxDefs} 处，应为 1 处`);
    const groups = checkboxDefs + defs + (/DropdownMenuTrigger/.test(code) ? 1 : 0);
    if (groups > 4) throw new Error(`${base} 常规可点区 ${groups} 组，超过 4（§1.3）`);
    summary.push(`${base}=${groups}`);
  }
  return summary.join(" / ");
});



check("★ P4 TraeProgram.region 在所有构造点都被赋值（跨区域消歧的前提）", () => {
  /* §1.4 第 1 步：`TraeProgram` 新增 `region`（来源区域）。任何构造它的地方都必须填 ——
     漏填会让 `region` 变成 undefined：卡片无法给同名程序位消歧、抽屉徽标 key 变成
     `"undefined:…"`。判据用**对象字面量签名**识别构造点：同一对象同时有 `variant:` 与
     `hasDataDir:`。`DetailProgramBadge` 只有 `hasDataDir`、没有 `variant`，不会误伤。 */
  const sites = [];
  const missing = [];
  for (const abs of listSourceFiles()) {
    const rel = path.relative(ROOT, abs);
    const code = stripComments(fs.readFileSync(abs, "utf8"));
    const re = /\bhasDataDir\s*:/g;
    let m;
    while ((m = re.exec(code))) {
      const obj = enclosingBraces(code, m.index);
      if (!obj) continue;
      if (!/\bvariant\s*:/.test(obj)) continue; // 不是 TraeProgram 形状
      sites.push(rel);
      if (!/\bregion\s*:/.test(obj)) missing.push(rel);
    }
  }
  if (sites.length === 0) {
    throw new Error("找不到任何 TraeProgram 构造点 —— 断言失效（`hasDataDir` / `variant` 是否改名？）");
  }
  if (missing.length) {
    throw new Error(
      `TraeProgram 构造点缺 region：${[...new Set(missing)].join(", ")}（跨区域同名程序位无法消歧）`,
    );
  }
  return `${sites.length} 处 TraeProgram 形状均带 region`;
});



check("★ P4 programsFor 不许按 program 去重（TraeProgramId 不含区域）", () => {
  /* §1.4 第 2 步：`TraeProgramId` 只有 2 个取值（`trae_work` / `trae_code`）且**不含区域**，
     按 `program` 去重会把 `(cn, trae_work)` 与 `(global, trae_work)` 合并成一条、
     丢掉「该写哪个客户端」。
     ⚠️ 2026-10-12：原判据是「函数体内出现 `.program` 即报警」—— 那是**代理信号**，
     而卡片按钮的可见短名（`Work` / `Code`）**必须**从 `program` 取
     （`variant` / `label` 在 `variant.rs` 里语义不唯一，会把 Code 判成 Work）
     ⇒ 代理信号产生**误报**，逼人改用不可靠的猜法。收紧为**真正的去重构造**：
     任何去重都必然建 `Set`/`Map` 或 `filter`/`some` 并读 `.program`。 */
  const code = stripComments(
    fs.readFileSync(path.join(ROOT, "src/pages/TraeAccountsPage.tsx"), "utf8"),
  );
  const start = code.indexOf("function programsFor(");
  if (start < 0) throw new Error("找不到 `programsFor` —— 断言失效（函数是否改名？）");
  const body = enclosingBraces(code, code.indexOf("{", start));
  if (!body) throw new Error("无法解析 `programsFor` 的函数体");
  if (/new\s+(Set|Map)\s*\([^)]*\.program\b|\.(filter|some|find|findIndex)\s*\([^)]*\.program\b/.test(body)) {
    throw new Error(
      "`programsFor` 里出现按 `program` 去重/去查的构造 —— 只能按 `variant` 去重（`program` 不含区域，去重会丢客户端）",
    );
  }
  return "programsFor 未按 program 去重";
});



check("★ 账号页只渲染**本区域**的程序位（国内版不得出现国际版的，用户 2026-10-10 要求）", () => {
  /* ★ 决策反转（2026-10-10）：原 §5 是「跨区域常显 + 显示层加区域标识消歧」，
     于是国内版页面上一直挂着「TraeWork AI 国际版 / Trae AI 国际版」两枚**点了不能直接切**的按钮。
     用户明确要求「国内版不要显示国外版的」⇒ 改为 `programsFor` **按当前区域过滤**，
     卡片里的跨区域分支（`crossRegion` / `regionLabelOf` / `regionHint`）随之删除。

     三条判据，证伪能力都在：
       ① `programsFor` 必须按 `variant` 过滤（删掉 `.filter(... status.variant === variant)` ⇒ 变红）；
       ② 卡片里**不得**再出现跨区域分支（`crossRegion` / `onSwitchRegion` 复活 ⇒ 变红）；
       ③ 切换目标仍必须是**区域限定**的 `program.variant`（改成 `program.program` 会丢客户端 ⇒ 变红）。 */
  /* ⚠️ 用字面路径而不是 `TRAE_PAGE` 常量：本断言的位置在常量声明**之前**（TDZ）。
     ★ 2026-10-21：实现已抽到 `lib/trae-programs.ts`（与聚合页共用同一份判定），
       所以这里读**新文件**，并额外断言账号页**确实调用它**——
       否则「页面改回内联实现、两处各写一份」会静默发生，判定又开始漂。 */
  const impl = readCode("src/lib/trae-programs.ts");
  const fn = /export function traeProgramsFor\([\s\S]*?\n\}/.exec(impl);
  if (!fn) throw new Error("找不到 `traeProgramsFor` —— 断言失效（是否改名？）");
  if (!/\.filter\(\(status\) => status\.variant === variant\)/.test(fn[0])) {
    throw new Error("`traeProgramsFor` 未按当前区域过滤 —— 国内版会显示国际版的程序位");
  }
  const page = readCode("src/pages/TraeAccountsPage.tsx");
  if (!/traeProgramsFor\(account, variant, variantStatuses, logins\)/.test(page)) {
    throw new Error("TraeAccountsPage 没有调用 `traeProgramsFor` —— 页面与聚合页会各写一份判定");
  }
  /* 绝不能按 `program` 去重（它不含区域，去重会丢掉「该写哪个客户端」）。 */
  if (/new Set\([^)]*\.map\(\(?[a-z]+\)? => [a-z]+\.program\)/.test(fn[0])) {
    throw new Error("`traeProgramsFor` 出现了按 `program` 去重/去查的构造 —— 只能按 `variant` 去重");
  }
  const card = readCode("src/components/trae-account-card.tsx");
  for (const gone of ["crossRegion", "onSwitchRegion", "regionLabelOf", "switch.regionHint"]) {
    if (card.includes(gone)) {
      throw new Error(
        `trae-account-card 又出现 \`${gone}\` —— 跨区域程序位已改为「不渲染」，这条支路是死代码`,
      );
    }
  }
  /* ⚠️ 2026-10-13（issue #20）：切换回调**多了一个 `label` 参数**
     （`onSwitchTo?.(account, program.variant, label)`）—— 展示名必须由调用方从
     后端下发的 `program.label` 传进去，**不能**在页面里用变体反推
     （合并版与遗留 TraeCode 的候选名逐字相同，反推会把 Trae 说成 TraeCode）。
     因此下面这条判据从「逐字匹配整条调用」放宽成「**第二个实参必须是 `program.variant`**」——
     判据的**性质没变**（切换目标仍必须是区域限定的变体，用 `program.program` 会丢客户端），
     只是不再把「后面还有没有参数」也当成契约。 */
  if (!/onSwitchTo\?\.\(\s*account,\s*program\.variant\b/.test(card)) {
    throw new Error("切换目标不是区域限定的 `program.variant`（用 `program.program` 会丢客户端）");
  }
  return "programsFor 按区域过滤 · 卡片无跨区域分支 · 切换目标 = program.variant";
});



check("★ Trae 每区域恰好一个程序位，展示名与后端真值逐字一致（issue #28 收敛）", () => {
  /* 官方已把 TraeWork 与 TraeCode 合并成**一个**客户端（CN `Trae CN` / 国际 `Trae`），
     老客户端被卸载。本仓因此收敛为**每区域一个程序位** —— 继续渲染三条会让用户点到
     已退役的客户端，得到「未检测到 TraeWork CN」这类死路（issue #28 报障原文）。

     三条判据：
       ① **恰好 2 条**（2 区域 × 1）：兜底表里多一条就是有人把退役程序位塞回来了；
       ② **与后端逐字一致**（跨语言）：兜底表与 `region.rs` 的 `ProgramSpec.display_name`
          必须同值 —— 漂了会让「演示站」与「真机」显示不同的名字，只在截图里看得出来；
       ③ **两个名字互不相同**（`Trae CN` vs `Trae`）：撞名时用户在下拉里分不清。
     Rust 侧 `region::tests::每区域恰好一个程序位且是合并版` 钉的是另一侧（后端真值）。 */
  const fallback = readCode("src/lib/trae-variant-status.ts");
  const labels = [...fallback.matchAll(/programStub\("[a-z_]+",\s*"([^"]+)"/g)].map((m) => m[1]);
  if (labels.length !== 2) {
    throw new Error(`应解析出 2 个程序位展示名（每区域一个），实际 ${labels.length} —— 判据失效（改动程序位表了？）`);
  }
  const dup = labels.find((label, i) => labels.indexOf(label) !== i);
  if (dup) {
    throw new Error(`展示名 \`${dup}\` 被两个程序位共用 —— 用户分不清选的是哪条程序位`);
  }

  const region = readCode("crates/buddy-switch-core/src/modules/trae/region.rs");
  const backend = [
    ...region.matchAll(/const [A-Z_]+: ProgramSpec = ProgramSpec \{[\s\S]*?display_name: "([^"]+)"/g),
  ].map((m) => m[1]);
  if (backend.length !== 2) {
    throw new Error(`应解析出 2 条 ProgramSpec 的 display_name，实际 ${backend.length} —— 判据失效`);
  }
  const sorted = (list) => [...list].sort();
  if (sorted(labels).join("|") !== sorted(backend).join("|")) {
    throw new Error(
      `兜底表与后端展示名不一致：兜底 ${sorted(labels).join(" / ")} · 后端 ${sorted(backend).join(" / ")}`,
    );
  }
  return `${sorted(labels).join(" / ")}（每区域一个 · 与后端一致）`;
});



check("★ Trae 区域名在前端词条 / 后端 display_name / 兜底表三处逐字一致", () => {
  /* 区域名 = **客户端自己的产品名**（`Trae CN` / `Trae`，用户 2026-10-13 定）。
     它被登记在**三处**：后端 `TraeRegion::display_name`（文案真值）、
     前端 `trae.region.*`（Trae 侧单独说区域名）、兜底表两条 `variantLabel`
     （演示站/截图用它）。漂了会让真机与演示站文案不同 —— 只在截图里看得出来。

     ⚠️ 与 `shared.region.version.*`（`国内版` / `国际版`）**不是一回事**，别合并：
     后者是**跨平台**的区域**词**，用于**组合**标签（作用域芯片 = 平台 + 区域词，
     `scope-chip.tsx` ⇒「Trae 国内版」），WorkBuddy 也读它
     ⇒ 改成 Trae 产品名会得到「Trae Trae CN」与「WorkBuddy Trae CN」。

     反例（改坏会红）：改后端 `display_name` 而忘了前端词条（或反之）⇒ 立刻红。 */
  const zh = readCode("src/locales/domains/traeComponents.zh.ts");
  const frontend = Object.fromEntries(
    [...zh.matchAll(/"trae\.region\.(cn|global)":\s*"([^"]+)"/g)].map((m) => [m[1], m[2]]),
  );
  if (!frontend.cn || !frontend.global) {
    throw new Error(`应解析出 trae.region.cn / trae.region.global，实际 ${JSON.stringify(frontend)}`);
  }
  const region = readCode("crates/buddy-switch-core/src/modules/trae/region.rs");
  const fn = /pub fn display_name\(self\) -> &'static str \{[\s\S]*?\n    \}/.exec(region);
  if (!fn) throw new Error("找不到 `TraeRegion::display_name` —— 判据失效（改名了？）");
  const backend = Object.fromEntries(
    [...fn[0].matchAll(/TraeRegion::(Cn|Global) => "([^"]+)"/g)].map((m) => [
      m[1] === "Cn" ? "cn" : "global",
      m[2],
    ]),
  );
  for (const key of ["cn", "global"]) {
    if (frontend[key] !== backend[key]) {
      throw new Error(
        `区域名不一致（${key}）：前端词条 \`${frontend[key]}\` · 后端 display_name \`${backend[key]}\``,
      );
    }
  }
  const status = readCode("src/lib/trae-variant-status.ts");
  for (const key of ["cn", "global"]) {
    if (!status.includes(`t("trae.region.${key}")`)) {
      throw new Error(`兜底表区域 ${key} 没走 \`trae.region.${key}\` —— 演示站会与真机文案不同`);
    }
  }
  return `${frontend.cn} / ${frontend.global}（词条 · display_name · 兜底表 三处一致）`;
});




/* ── P4 收口：后端展示字段必须过 `displayText` 出口（防「白屏」回归）────────────
 *
 * 根因（issue #2：Win11 打开一片白）：`packageName` / `packageCode` / `program.label`
 * 在 `types.ts` / `trae-types.ts` 里声明为 `string | null`，**但后端可能吐对象**
 * （AI 展示名带 emoji 等）。对象被当 **React 子节点**渲染会抛
 * `Objects are not valid as a React child` ⇒ React **卸载整棵树** ⇒ 白屏。
 * `lib/display-text.ts` 的 `displayText` 是唯一的归一出口（`lib/api.ts` 只归一了
 * **账号字段**，没归一 credit 的这两个 ⇒ `tsc` 抓不到，运行时才炸）。
 *
 * 下面 2 条锁住这类「漏过 displayText」的回归。两条都**只锚在代码上**（先剥注释），
 * 且当前零误报 —— 不做「全仓零容忍」的模糊扫描，避免让人习惯性忽略门禁。
 */

check("★ 积分包名回落链必须过 `displayText`（对象当 React 子节点 ⇒ 白屏）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  /* 复发点：`const name = res.packageName || res.packageCode || t("…")`。
     判据：**同一行同时出现 `packageName` 与 `packageCode` 两个字段、且用 `||` 拼成
     回落链** = 展示值 ⇒ 必须出现 `displayText(`。这两个字段在本仓只用于「积分包名」
     这一处展示，故该判据精确、无误报。
     ⚠️ React `key=` 里的同类链**豁免**：key 由 React 字符串化（`String(key)`）、
     **从不渲染**，不可能白屏；既有约定也不归一 key（`AccountsPage` / `TraeAccountsPage`
     的同类 key 同样保留原字段）—— 不豁免才会误报。 */
  const hits = [];
  const bad = [];
  for (const abs of listSourceFiles()) {
    const rel = path.relative(ROOT, abs);
    for (const line of stripComments(fs.readFileSync(abs, "utf8")).split("\n")) {
      if (!/\.packageName\b/.test(line) || !/\.packageCode\b/.test(line) || !/\|\|/.test(line)) continue;
      if (/\bkey\s*[=:]/.test(line)) continue; // key 不渲染，豁免
      hits.push(rel);
      if (!/displayText\(/.test(line)) bad.push(`${rel} → ${line.trim()}`);
    }
  }
  if (hits.length === 0) {
    throw new Error("找不到任何积分包名回落链 —— 断言失效（`packageName`/`packageCode` 是否改名？）");
  }
  if (bad.length) {
    throw new Error(`积分包名回落链未过 \`displayText\`（对象会白屏）：\n      ${bad.join("\n      ")}`);
  }
  return `${hits.length} 处回落链均过 displayText`;
});



check("★ TraeProgram.label 不得作为裸 React 子节点（必须经 displayText 归一）", () => {
  /* `TraeProgram.label` 来自后端 `TraeProgramStatus.label`，同样可能被吐成对象 ——
     当 **React 子节点**渲染会白屏。归一后的写法是先用
     `displayText(program.label) || program.variant` 落成**局部变量**再渲染该变量，
     因此**渲染位不应再出现裸 `program.label`**。
     判据：JSX 子节点表达式 `>{ … program.label … }`（`>` 后紧跟的 `{…}` 内出现
     `program.label` 且未包 `displayText(`）⇒ 红。
     - `(?<!=)` 排除箭头函数体（`() => { … }`）—— 那不是 JSX 子节点；
     - ⚠️ **只扫引用 `TraeProgram` 的文件**：`program` 这个变量名在别处也用
       （`account-detail-drawer` 的 `DetailProgramBadge`、`trae-api-key-table` 的本地
       `PROGRAMS` 常量）—— 那些 label 是前端常量 / 上游已归一，扫进去就是误报。
       `TraeProgram` 这一类型名才唯一标识「后端 label 的宿主」，故以它界定范围；
     - 属性位（`aria-label=` / `title=`）与中间层对象属性（`label: program.label`，
       见 `programsFor`）不在判据内：前者只产出 `[object Object]` 文本（非崩溃），
       后者是待卡片再归一的结构字段。
     ⚠️ 已知边界：只锚**单行**形态（回归时逐字改回的那一行）；跨行子节点不覆盖。 */
  const re = /(?<!=)>\s*\{[^{}]*\bprogram\.label\b[^{}]*\}/g;
  let seen = 0;
  const offenders = [];
  for (const abs of listSourceFiles()) {
    if (!abs.endsWith(".tsx")) continue;
    const code = stripComments(fs.readFileSync(abs, "utf8"));
    if (!/\bTraeProgram\b/.test(code)) continue; // 只扫「后端 label 的宿主」文件
    seen += (code.match(/\bprogram\.label\b/g) || []).length;
    re.lastIndex = 0;
    let m;
    while ((m = re.exec(code))) {
      if (/displayText\(/.test(m[0])) continue;
      offenders.push(path.relative(ROOT, abs));
    }
  }
  if (seen === 0) {
    throw new Error("找不到任何 `TraeProgram` 宿主的 `program.label` —— 断言失效（字段是否改名？）");
  }
  if (offenders.length) {
    throw new Error(
      `\`program.label\` 被当 React 子节点渲染（对象会白屏）：${[...new Set(offenders)].join(", ")}`,
    );
  }
  return `${seen} 处 program.label 均非裸子节点`;
});



check("★ P4 工具栏接线：两平台都用共用壳（AccountWorkbench → AccountToolbar + AccountTable），且壳内无平台判断", () => {
  /* ★ 2026-10-10 变更：`<AccountToolbar>` / `<AccountTable>` 的**调用点**从两个页面
     移进了共享容器 `AccountWorkbench`（本次「用原型统一两平台」的收敛动作）。
     断言因此分两层，证伪能力不变：
       ① 两个页面都**必须**用 `AccountWorkbench`（页面不再自己摆工具栏/列表）；
       ② 容器里**必须**同时调用 `AccountToolbar` 与 `AccountTable`（否则页面等于没有工具栏/表格）。
     变异：任一侧页面改回手写工具栏 ⇒ ① 变红；容器里删掉 `<AccountTable>` ⇒ ② 变红。 */
  const WORKBENCH = "src/components/account-workbench.tsx";
  for (const rel of [WB_PAGE, TRAE_PAGE]) {
    if (!/<AccountWorkbench\b/.test(readCode(rel))) {
      throw new Error(`${path.basename(rel)} 没有用 \`AccountWorkbench\`（工具栏/列表不该由页面自己摆）`);
    }
  }
  const shell = readCode(WORKBENCH);
  for (const [tag, why] of [
    ["<AccountToolbar\\b", "工具栏"],
    ["<AccountTable\\b", "表格视图"],
  ]) {
    if (!new RegExp(tag).test(shell)) {
      throw new Error(`AccountWorkbench 没有调用 ${why} —— 共用容器必须自己渲染工具栏与表格`);
    }
  }
  /* 共用壳里**禁止**出现 `platform === ...` —— 平台差异一律走 `AccountListConfig`（数据）/
     `columns`（数据）/ `children`（插槽）。出现平台分支 = 合并过度，应退回「两份 + 抽片段」。 */
  for (const rel of [
    "src/components/account-toolbar.tsx",
    "src/components/account-table.tsx",
    WORKBENCH,
  ]) {
    const code = readCode(rel);
    if (/\bplatform\s*===|\bplatform\s*:/.test(code)) {
      throw new Error(`${path.basename(rel)} 出现平台判断 —— 差异应走数据 / 插槽`);
    }
  }
  return "2 页接线 AccountWorkbench · 容器含工具栏+表格 · 3 壳无平台分支";
});



check("★ 两平台工具栏**控件集一致**（Trae 不得再有 WB / 原型都没有的「分组筛选」下拉）", () => {
  /* ★ 2026-10-10 用户要求「需要和 workbuddy 一样的交互」（圈了整个工具栏）。
     实测两个工具栏的**唯一控件集差异** = Trae 独有的「分组**筛选**」下拉
     （`全部账号（N）` / 未分组 / 各分组）—— 它把工具栏挤成两行，且 WB 与原型都没有这个控件。
     ⇒ 删除（连同 `groupFilter` / `groupFiltered` / `UNGROUPED` 三个状态与四条文案）。
     分组信息未丢：卡片上仍有分组标签，`group = "group"` 仍能按分组**分桶**。
     变异：把那个下拉加回来（重新引入 `groupFilter`）⇒ 本条变红。

     ⚠️★ 2026-10-12 二次修订：工具栏**不再有任何平台专属插槽** —— `toolbarExtra` /
     `secondaryActions` 连同「⋯」溢出菜单一起删除（用户要求「合并到添加账号的右侧弹出栏内，
     外面那枚菜单不用存在了」）⇒ 本条改成钉「两页都**没有**插槽 + 两页都用**同一个**抽屉」。
     变异：给某一页加回 `toolbarExtra` ⇒ 本条变红。 */
  const trae = readCode(TRAE_PAGE);
  for (const gone of ["groupFilter", "groupFiltered", "UNGROUPED"]) {
    if (trae.includes(gone)) {
      throw new Error(
        `Trae 页又出现 \`${gone}\` —— 工具栏多出 WorkBuddy / 原型都没有的控件（两平台工具栏必须一致）`,
      );
    }
  }
  for (const rel of [WB_PAGE, TRAE_PAGE]) {
    const code = readCode(rel);
    for (const gone of ["toolbarExtra", "secondaryActions"]) {
      if (code.includes(gone)) {
        throw new Error(
          `${path.basename(rel)} 又给工具栏传了 \`${gone}\` —— 工具栏已无平台插槽，入口应进「添加账号」抽屉`,
        );
      }
    }
    /* 两平台必须渲染**同一个**抽屉（同一组件、同一套槽位），差异只走数据。 */
    if (!/<AddAccountDrawer/.test(code)) {
      throw new Error(`${path.basename(rel)} 没有渲染「添加账号」抽屉`);
    }
    for (const slot of ["moreTools={", "labels={{"]) {
      if (!code.includes(slot)) {
        throw new Error(`${path.basename(rel)} 的「添加账号」抽屉缺 \`${slot}\``);
      }
    }
  }
  /* ★ 2026-10-12（用户「回收站放出来」）：常驻控件必须**两页都注入** ——
     只给一页加就会出现「同一个控件在一个平台有、另一个没有」。 */
  for (const rel of [WB_PAGE, TRAE_PAGE]) {
    const code = readCode(rel);
    if (!code.includes("onOpenRecycleBin={")) {
      throw new Error(`${path.basename(rel)} 没有注入常驻控件 \`onOpenRecycleBin={\``);
    }
  }
  return "Trae 已无分组筛选下拉 · 两页无平台插槽 · 两页同抽屉 + 同常驻控件";
});



check("★ 账号页工具栏 = 原型一行 + 一枚常驻控件（搜索/排序/分组/视图/回收站/全选/主操作，**无「⋯」**）", () => {
  /* ★ 2026-10-12 用户要求「1:1 还原」原型账号页。原型 `viewAccounts`
     （`buddy-switch-prototype.html:2406-2429`）的工具栏在 1440px 下是**一行 56px**，控件只有：
       搜索(`label.field.search`) · 排序(`label.field` + 「排序」前缀) · 分组(同) ·
       视图 `.seg`(**纯图标**) · `[grow]` · 全选(`btn ghost sm` **文字按钮**) · `+ 添加账号`(`btn primary`)
     ⚠️★ 2026-10-12 二次修订：本仓原先把多出来的 8 个入口收在一枚「⋯」溢出菜单里；
     用户要求「合并到添加账号的右侧弹出栏内，外面那枚菜单不用存在了」⇒ 「⋯」**整块删除**，
     内容改由 `AddAccountDrawer` 承载（见下一条门禁）。本条因此**反向**钉住：
     工具栏里**不得**再有溢出菜单，也**不得**再有平台专属插槽 —— 那是它当初存在的唯一理由。
     变异：把「⋯」加回来 / 给工具栏加回 `children` 插槽 ⇒ 本条变红。 */
  const tb = readCode("src/components/account-toolbar.tsx");
  // ① 搜索框 = 原型 `label.field`：图标与输入在**同一个字段**里（不是「图标绝对定位 + `pl-8`」）。
  if (!/<label[^>]*flex h-8[^>]*>\s*<Search/.test(tb)) {
    throw new Error("搜索框不是原型 `label.field` 结构（图标应在字段内，而非绝对定位）");
  }
  if (!/border-0 bg-transparent p-0/.test(tb)) {
    throw new Error("字段内的 input 不是无边框 / 透明（原型 `.field input` 自身无边框）");
  }
  // ② 排序 / 分组：字段里**先写前缀文字**再跟下拉（原型 `label.field` 是「排序 <select>」）。
  for (const k of ["shared.toolbar.sort", "shared.toolbar.group"]) {
    if (!tb.includes(`t("${k}")`)) throw new Error(`排序 / 分组字段缺少前缀文字「${k}」`);
  }
  // ③ 视图切换 = **纯图标**（原型 `.seg button` 里只有 `ICON.grid` / `ICON.list`）。
  if (/<LayoutGrid className="size-4" \/>\s*\{t\("shared\.toolbar\.viewCard"\)\}/.test(tb)) {
    throw new Error("视图切换按钮又带上了文字 —— 原型 `.seg button` 里只有图标");
  }
  if (!/aria-label=\{t\("shared\.toolbar\.viewCard"\)\}/.test(tb)) {
    throw new Error("视图切换按钮丢了无障碍名（文字拿掉后必须靠 aria-label / title 承担）");
  }
  // ④ 全选 = `btn ghost sm` **文字按钮**，不是「勾选框 + 文字」。
  if (/<Checkbox/.test(tb)) {
    throw new Error("工具栏又用回勾选框 —— 原型是 `btn ghost sm` 文字按钮");
  }
  if (!/aria-pressed=\{selection\.allSelected\}/.test(tb)) {
    throw new Error("全选按钮没有 `aria-pressed`（勾选态现在由它承担）");
  }
  // ⑤ ★ 工具栏里**不得**再有溢出菜单 / ReactNode 平台插槽（入口已搬进「添加账号」抽屉）。
  for (const gone of ["Ellipsis", "DropdownMenu", "shared.toolbar.moreAria", "children", "secondaryActions"]) {
    if (tb.includes(gone)) {
      throw new Error(`工具栏又出现 \`${gone}\` —— 溢出菜单已删除，入口应进「添加账号」抽屉`);
    }
  }
  // ⑥ ★ 一枚**常驻**控件必须存在（用户要求「回收站放出来」），且必须是
  //    **结构化 prop**（不是 ReactNode 插槽 —— 那种槽位正是上一轮删掉的东西）。
  if (!tb.includes("onOpenRecycleBin?:")) {
    throw new Error("工具栏缺常驻控件的结构化 prop `onOpenRecycleBin?:`");
  }
  //    回收站按 prop 有无条件渲染（不传就不画，避免出现点不动的死按钮）。
  if (!/\{onOpenRecycleBin \? \(/.test(tb)) throw new Error("回收站按钮不是按 `onOpenRecycleBin` 条件渲染");
  //    ⚠️ 图标钮必须 **34px**：`size-9`（36px）会成为行内最高子件 ⇒ 工具栏 `58` 而不是原型的 `56`
  //    （实测 36 + 20 padding + 2 border = 58；34 + 20 + 2 = 56）。
  if (tb.includes("size-9")) {
    throw new Error("工具栏里的常驻图标钮用了 `size-9`（36px）—— 会把工具栏顶到 58，原型是 56");
  }
  // ⑦ 顺序 = 「视图 → 回收站 → grow → 全选 → 主操作」（原型右侧只有后两者）。
  const iGrow = tb.indexOf('className="grow"');
  const iAll = tb.indexOf("selection.allSelected");
  const iAdd = tb.indexOf("addAction ? (");
  const iRecycle = tb.indexOf("{onOpenRecycleBin ?");
  if (!(iRecycle > 0 && iRecycle < iGrow && iGrow < iAll && iAll < iAdd)) {
    throw new Error("工具栏顺序不是「回收站 → grow → 全选 → 主操作」");
  }
  // ⑧ 主操作 = 原型 `.btn`（内边距 13px；`Button` 对带图标者默认收到 11px，必须补回来）。
  if (!/has-\[>svg\]:px-\[13px\]/.test(tb)) {
    throw new Error("主操作内边距不是原型 `.btn` 的 13px");
  }
  return "搜索=label.field · 排序/分组带前缀 · 视图纯图标 · 回收站常驻 · 全选=ghost 按钮 · 无溢出菜单 · 主操作 13px";
});



check("★「添加账号」抽屉 = 原工具栏「⋯」内容的唯一落点（已有的不重复搬 · 放出来的不再留）", () => {
  /* ★ 2026-10-12 用户要求「合并到添加账号的右侧弹出栏内…外面的菜单不用存在了，
     workbuddy 和 traework 的交互保持一致」。原「⋯」菜单里的入口现在必须**全部有落点**，
     且**已经存在的功能不重复搬**：
       - 从本机导入 / 导入备份 → 抽屉**基础三张卡**里本来就有（不重复）；
       - 自动签到 / 第二枚开关 / 导出备份 / 刷新 → `moreTools` **四行**；
       - 回收站 → **已被用户点名「放出来」**（回工具栏的 `onOpenRecycleBin`）
         ⇒ 抽屉里**不得**再留一份（同一个开关出现在两处必然打架）。
     两平台的 `moreTools` **行数与顺序一致**（先两枚开关，再两枚动作），只有数据不同；
     文案走 `shared.addDrawer.*`（同一个组件 ⇒ 不许再写回平台自己的域，否则两边会漂移）。
     变异：删掉某一页的 `moreTools`（入口变死路）/ 改键序 / 把文案写回平台域 ⇒ 本条变红。 */
  const WB_TOOL_KEYS = ["auto-checkin", "auto-travel", "export", "refresh"];
  const TRAE_TOOL_KEYS = ["auto-checkin", "skip-checked", "export", "checkin-refresh"];
  const drawer = readCode("src/components/add-account-drawer.tsx");
  if (!/\{moreTools\?\.length \?/.test(drawer)) throw new Error("抽屉没有渲染 moreTools 分区");
  if (!/\{moreTools\.map\(/.test(drawer)) throw new Error("抽屉没有把 moreTools 逐行渲染出来");
  if (!/\{extraOptions\?\.map\(/.test(drawer)) throw new Error("抽屉没有渲染平台专属的 extraOptions");
  for (const [rel, keys] of [[WB_PAGE, WB_TOOL_KEYS], [TRAE_PAGE, TRAE_TOOL_KEYS]]) {
    const code = readCode(rel);
    const i = code.indexOf("moreTools={");
    if (i < 0) throw new Error(`${path.basename(rel)} 没给抽屉传 \`moreTools\``);
    const seg = code.slice(i, code.indexOf("labels={{", i));
    const found = [...seg.matchAll(/key:\s*"([^"]+)"/g)].map((m) => m[1]);
    if (found.join(",") !== keys.join(",")) {
      throw new Error(
        `${path.basename(rel)} 的 moreTools 键序列为 [${found.join(",")}]，应为 [${keys.join(",")}]`,
      );
    }
    if (!/moreTools:\s*t\("shared\.addDrawer\.moreTools"\)/.test(code)) {
      throw new Error(`${path.basename(rel)} 的抽屉没有「更多操作」分区标题`);
    }
    if (/t\("(wbAccounts|trae)\.(addDrawer|page\.accounts\.addDrawer)/.test(code)) {
      throw new Error(`${path.basename(rel)} 的抽屉文案又写回平台自己的域 —— 两平台必须逐字一致（shared.addDrawer.*）`);
    }
    /* ★ 抽屉里**不得**再出现「回收站」—— 它已放回工具栏，两处都放会打架。 */
    if (/shared\.addDrawer\.compactMode|key:\s*"recycle"/.test(code)) {
      throw new Error(`${path.basename(rel)} 的抽屉里仍有「回收站」—— 它已放回工具栏`);
    }
  }
  return "两页抽屉各 4 行 · 键序一致 · 分区有标题 · 文案同源 · 无「已放出来」的重复项";
});



check("★ Qoder 账号页 = 原型工作台同构（工具栏一行 + 卡开抽屉 + 备注在抽屉 · 第三平台不另起炉灶）", () => {
  /* 原型的账号页是**平台无关**的（`viewAccounts` / `accountCard` / `drawerAccount`：
     工具栏一行 + 卡点击开详情 + 备注在抽屉里编辑），三个平台的差异只在数据。
     Qoder 必须复用共享壳，而不是再写一版自建卡片。
     变异：把 Qoder 页退回「自建卡片 / 无工具栏 / 备注内联在卡上」⇒ 本条变红。 */
  const page = readCode("src/pages/QoderAccountsPage.tsx");
  // ① 复用共享工作台，且原型 `viewAccounts` :2406-2429 的控件全部接线
  const wi = page.indexOf("<AccountWorkbench");
  if (wi < 0) throw new Error("Qoder 账号页没有复用 AccountWorkbench");
  for (const anchor of [
    "query={",
    "sortOptions={",
    "groupOptions={",
    "onViewChange={",
    "addAction={{",
    "selection={{",
    "buckets={",
    "columns={",
    "renderCard={",
    "onOpenRow={",
    "onToggleSelect={",
  ]) {
    if (!page.slice(wi).includes(anchor)) {
      throw new Error(`Qoder 工作台缺 \`${anchor}\`（原型工具栏 / 列表不全）`);
    }
  }
  // ② 卡点击 → 共享详情抽屉；备注编辑在抽屉里接线（卡上不得再出现就地编辑）
  if (!/AccountDetailDrawer/.test(page)) throw new Error("Qoder 没有共用详情抽屉");
  if (!/onSaveRemark=/.test(page) || !/autoEditRemark=/.test(page)) {
    throw new Error("抽屉没有备注编辑接线（原型：编辑备注 → 抽屉内就地编辑）");
  }
  const card = readCode("src/components/qoder/qoder-account-card.tsx");
  if (/RemarkField|<Input/.test(card)) {
    throw new Error("Qoder 卡又出现就地备注编辑 —— 备注归抽屉（原型：「点账号卡打开抽屉即可操作」）");
  }
  if (!/onOpenDetail/.test(card)) throw new Error("Qoder 卡没有整卡点击开详情");
  // ③ 添加抽屉 = 原型方式卡机制下的**能力子集**。
  //   ★ 2026-10-15：OAuth 设备授权与导入备份已落地（后端 + 命令 + 弹层全在）⇒ 基础三张卡
  //   **全部**渲染。这条断言因此从「只许 local」反转为「三条都要在」—— 它编码的是
  //   「渲染的方式必须真的能用」，实现补齐后必须同步，否则护栏会反过来锁住功能。
  if (!/ways=\{\["oauth", "local", "backup"\]\}/.test(page)) {
    throw new Error("Qoder 添加抽屉没有渲染全部三种基础方式（OAuth / 本机导入 / 导入备份均已落地）");
  }
  if (!/paste-pat/.test(page)) throw new Error("Qoder 添加抽屉缺「粘贴 PAT」的 extraOption");
  if (!/QoderOAuthDialog/.test(page)) throw new Error("Qoder 添加抽屉的 OAuth 卡没有接线到弹层（假控件）");
  // ④ 批量条出**已实现**的动作：删除 + 签到 + 刷新 + 导出（后端命令齐备）。
  for (const anchor of ["onDelete:", "onCheckin:", "onRefresh:", "onExport:"]) {
    if (!page.includes(anchor)) {
      throw new Error(`Qoder 批量条缺 \`${anchor}\` 接线（对应后端命令已存在）`);
    }
  }
  // ⑤ 删除是**软删除**：单删 + 批删都必须走确认弹层；且文案必须如实说「可恢复」，
  //   并给回收站入口（有恢复路径却没入口 = 假承诺）。
  if (!/pendingDelete/.test(page) || !/batchDeleteOpen/.test(page)) {
    throw new Error("Qoder 删除没有确认弹层（软删除也必须先确认）");
  }
  if (!/RecycleBinSheet/.test(page) || !/onOpenRecycleBin=/.test(page)) {
    throw new Error("Qoder 有回收站却没有入口（onOpenRecycleBin / RecycleBinSheet 缺一）");
  }
  const zh = stripComments(fs.readFileSync(path.join(ROOT, "src/locales/domains/qoderPages.zh.ts"), "utf8"));
  if (/永久删除，没有回收站/.test(zh)) {
    throw new Error("Qoder 删除文案仍写「永久删除，没有回收站」—— 已是软删除，文案在谎报");
  }
  if (!/回收站/.test(zh)) {
    throw new Error("Qoder 删除文案没有提到回收站（软删除必须告知可恢复）");
  }
  return "工作台同构 · 备注在抽屉 · 添加方式三张全在 · 批量四动作 · 软删除 + 回收站入口";
});



check("★ Qoder 程序位 id 必须与**凭据来源 id 同源**（一事实一 id）", () => {
  /* 真机实测踩到的缺陷（2026-10-15）：`switch.rs` 里 `QoderProgram::Desktop.as_str()`
     返回 `"desktop"`，而 `profile.rs` 的 `KIND_DESKTOP` 是 `"desktop-app"`。
     两套 id 让 `program_status_for` 按 `"desktop"` 去查来源表**永远落空** ——
     真机表现是「桌面版明明登着，界面却显示未检测到」。单测测不到：两边各自都自洽。

     ⇒ 这条护栏扫的是**是否引用了同一个常量**，而不是「值对不对」：
     写死字符串字面量就红（哪怕这次值恰好对），因为下次改一处就会再次分叉。

     变异：把 `as_str` 的 `super::profile::KIND_DESKTOP` 换回 `"desktop-app"` 字面量 ⇒ 本条变红。 */
  const sw = readCode("crates/buddy-switch-core/src/modules/qoder/switch.rs");
  const prof = readCode("crates/buddy-switch-core/src/modules/qoder/profile.rs");
  const m = /pub fn as_str\(self\) -> &'static str \{([\s\S]*?)\n    \}/.exec(sw);
  if (!m) throw new Error("找不到 `QoderProgram::as_str`");
  if (!/profile::KIND_DESKTOP/.test(m[1]) || !/profile::KIND_CLI/.test(m[1])) {
    throw new Error("`QoderProgram::as_str` 没有引用 `profile::KIND_*` —— 又出现了两套 id");
  }
  if (/=>\s*"desktop"|=>\s*"cli"/.test(m[1])) {
    throw new Error("`QoderProgram::as_str` 里写死了字面量 —— 必须与 `profile::KIND_*` 同源");
  }
  if (!/pub const KIND_DESKTOP/.test(prof) || !/pub const KIND_CLI/.test(prof)) {
    throw new Error("`profile::KIND_DESKTOP` / `KIND_CLI` 不再是 pub —— 同源关系断了");
  }
  return "程序位 id = 凭据来源 id（引用同一常量）· 无字面量分叉";
});



check("★ Qoder 签到结果**三档**：「通道未开放」既不算成功、也不进重试桶（issue #46 的 D 项）", () => {
  const page = stripComments(fs.readFileSync(path.join(ROOT, "src/pages/QoderAccountsPage.tsx"), "utf8"));
  if (!/else if \(res\.disabled\)/.test(page)) {
    throw new Error("`runCheckin` 没有把 `disabled` 单独成档 —— 未开放会被混进成功或失败");
  }
  if (!/res\.disabled\) disabled\.push\(item\)/.test(page)) {
    throw new Error("`disabled` 必须进第三个桶（`disabled.push`），不能进 `failed`");
  }
  if (!/skippedNames: checkinResult\.disabled\.map/.test(page)) {
    throw new Error("第三档没有透传给结果条（`skippedNames`）");
  }
  /* 后端那一侧：`Disabled` 必须回 `ok:false`（上游 409 不携带幂等语义）。 */
  const core = readCode("crates/buddy-switch-core/src/modules/qoder/checkin.rs");
  if (!/fn disabled_claim_response/.test(core)) {
    throw new Error("core 没有 `disabled_claim_response`（未开放那一档的纯函数）");
  }
  const response = core.match(/pub fn disabled_claim_response[\s\S]*?\n}/);
  if (!response || !/"ok":\s*false/.test(response[0])) {
    throw new Error("`disabled_claim_response` 必须回 `ok:false` —— 回 `ok:true` 就是谎报成功");
  }
  /* 反向也钉住：「今日已签」是**真成功**，不能跟着一起被改成 false。 */
  const already = core.match(/pub fn already_claim_response[\s\S]*?\n}/);
  if (!already || !/"ok":\s*true/.test(already[0])) {
    throw new Error("`already_claim_response` 必须回 `ok:true` —— 「今日已签」是真成功");
  }
  return "三档分流 · 未开放回 ok:false · 已签回 ok:true · 透传 skippedNames";
});



check("★ 签到结果条：不传 `skippedNames` ⇒ 渲染与加这个 prop 之前**逐字一致**（WB / Trae 复用方零影响）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  const React = require("react");
  const { renderToStaticMarkup } = require("react-dom/server");
  /* `useT` 直接回 key（不查词表）⇒ 断言只认「走了哪一档」，不依赖任何文案。 */
  const stubs = {
    react: React,
    "lucide-react": new Proxy({}, { get: (_t, name) => stubComponent(String(name)) }),
    "@/components/account-card": {
      AVATAR_TEXT_CLASS: "",
      accountInitials: (name) => String(name).slice(0, 1),
      avatarTone: () => "",
    },
    "@/components/ui/badge": { Badge: stubComponent("Badge") },
    "@/components/ui/button": { Button: stubComponent("Button") },
    "@/components/ui/skeleton": { Skeleton: stubComponent("Skeleton") },
    "@/lib/i18n": { useT: () => (key, vars) => (vars ? `${key}:${JSON.stringify(vars)}` : key) },
    "@/lib/use-refresh-action": { useRefreshAction: () => ({ busy: false, run: (fn) => fn() }) },
    "@/lib/utils": { cn: (...parts) => parts.filter(Boolean).join(" ") },
  };
  const { CheckinResultBar } = loadUsageComponent("src/components/account-list-parts.tsx", stubs);
  const base = { okCount: 2, failedNames: ["账号A"], onRetry: () => {}, onDismiss: () => {} };

  // ① 旧用法（不传第三档）：仍是「成功/失败」两档，且**不出现**第三档词条。
  const legacyFail = renderToStaticMarkup(React.createElement(CheckinResultBar, base));
  const legacyOk = renderToStaticMarkup(
    React.createElement(CheckinResultBar, { ...base, failedNames: [] }),
  );
  if (legacyFail.includes("shared.checkinResult.summary4")) {
    throw new Error("不传 skippedNames 却走了三档词条 —— WB / Trae 的界面会被改写");
  }
  if (legacyFail.includes("shared.checkinResult.skippedNames")) {
    throw new Error("不传 skippedNames 却渲染了「通道未开放」说明");
  }
  if (legacyOk.includes("shared.checkinResult.summary4")) {
    throw new Error("全成功时不该用三档词条");
  }
  // ② 传第三档：走 `summary4` + `skippedNames`，且**没有**重试出口（重试永远无效）。
  const threeTier = renderToStaticMarkup(
    React.createElement(CheckinResultBar, {
      ...base,
      failedNames: [],
      skippedNames: ["账号B"],
      onRetry: undefined,
    }),
  );
  if (!threeTier.includes("shared.checkinResult.summary4")) {
    throw new Error("传了 skippedNames 却没用三档汇总词条");
  }
  if (!threeTier.includes("shared.checkinResult.skippedNames")) {
    throw new Error("传了 skippedNames 却没有「未开放」账号说明");
  }
  if (threeTier.includes("shared.checkinResult.retryFailed")) {
    throw new Error("「未开放」不该给出「重试失败项」出口（重试永远不会成功）");
  }
  return "两档路径逐字不变 · 三档路径用 summary4/skippedNames · 未开放不给重试出口";
});



check("★ Qoder 删除端点必须走**软删除**（core 有对的函数 ≠ 命令面接对了）", () => {
  /* 真机实测踩到的缺陷（2026-10-15）：`qoder/trash.rs` 写得好好的、单测全绿，
     但两个宿主的 `/accounts/delete` handler 仍调 `account::remove_account_for`（硬删）
     ⇒ 删除返回 `{ok:true}`、账号离开 live、**回收站里一条都没有** ⇒ 账号凭空消失、不可恢复。
     单测测的是 `trash_account_for` 本体，**测不到命令面接错了哪个函数** —— 所以这条护栏
     扫的是**调用点**，不是实现。

     变异：把任一宿主的删除 handler 改回硬删函数 ⇒ 本条变红。 */
  const server = readCode("crates/buddy-switch-server/src/api.rs");
  const commands = readCode("src-tauri/src/commands.rs");
  const accountRs = readCode("crates/buddy-switch-core/src/modules/qoder/account.rs");
  for (const [name, source] of [["server/api.rs", server], ["commands.rs", commands]]) {
    if (!/qoder::trash::trash_account_for/.test(source)) {
      throw new Error(`${name} 的 Qoder 删除没有走 \`qoder::trash::trash_account_for\`（软删除）`);
    }
    if (/qoder::account::remove_account_for/.test(source)) {
      throw new Error(`${name} 仍在调 Qoder 硬删除（回收站会静默丢数据）`);
    }
  }
  // 硬删函数必须**不存在**（留着它就留了一条「再次接错」的路）。
  if (/fn remove_account_for/.test(accountRs)) {
    throw new Error("qoder/account.rs 又出现了硬删除函数 —— 软删除是唯一删除路径");
  }
  return "两宿主删除端点 = trash_account_for · 硬删函数已删 · 唯一不可逆步 = purge";
});



check("★ 卡片栅格不得用 `items-start`（同行卡片必须等高，原型 `.grid` 默认 stretch）", () => {
  /* 原型 `.grid { display:grid; gap:12px }`（`buddy-switch-prototype.html:242`）**没有**
     `align-items` ⇒ 默认 `stretch` ⇒ 同一行卡片**等高**，页脚自然落在底部对齐。
     实测加 `items-start` 时同行卡片高度 406/381/361（差 45px），用户直接看出「卡片有些大有些小」。
     变异：给栅格加回 `items-start` ⇒ 本条变红。 */
  const shell = readCode("src/components/account-workbench.tsx");
  const grid = /className="grid[^"]*"/.exec(shell);
  if (!grid) throw new Error("AccountWorkbench 找不到卡片栅格");
  if (/\bitems-start\b/.test(grid[0])) {
    throw new Error(`卡片栅格带了 \`items-start\`（${grid[0]}）—— 同行卡片会不等高（原型默认 stretch）`);
  }
  if (!/min-\[1101px\]:grid-cols-3/.test(grid[0])) {
    throw new Error("卡片栅格不是原型 `.g3` 的三列断点（min-[1101px]:grid-cols-3）");
  }
  return "栅格 stretch（同行等高）· 三列断点与原型一致";
});



check("★ 徽章图标必须用**后代**选择器 `[&_svg]`（用 `[&>svg]` 会失配并堆叠成两行）", () => {
  /* `Badge` 为了「长文本出省略号」把 children 包进了内层 `truncate` span
     ⇒ 图标**不再**是 `Badge` 的直接子级。若用 `[&>svg]:size-[11px]`：
       ① 选择器失配 ⇒ 图标回到 lucide 默认 16px；
       ② Tailwind preflight 给 `svg` 设了 `display:block`，内层 span 又是 block
          ⇒ 图标与文字**上下堆叠成两行**（实测内层 33px），塞进 `h-5`（内容区 18px）
          被 `overflow-hidden` **硬裁 13px** —— 用户看到「徽章里的图标/文字被切掉」。
     ⇒ 必须同时有 `[&_svg]:size-…` 与 `[&_svg]:inline`（抵消 preflight 的 block）。
     变异：把 `[&_svg]` 改回 `[&>svg]` ⇒ 本条变红（实测 scrollHeight 25 > clientHeight 18）。 */
  const badge = readCode("src/components/ui/badge.tsx");
  if (/\[&>svg\]/.test(badge)) {
    throw new Error("Badge 用了 `[&>svg]` —— 图标在内层 truncate span 里，选择器会失配（图标变 16px 且堆叠被裁）");
  }
  if (!/\[&_svg\]:size-\[11px\]/.test(badge)) {
    throw new Error("Badge 缺少 `[&_svg]:size-[11px]` —— 原型 `.badge` 的图标是 11px");
  }
  if (!/\[&_svg\]:inline/.test(badge)) {
    throw new Error("Badge 缺少 `[&_svg]:inline` —— preflight 的 `svg{display:block}` 会让图标与文字堆叠成两行");
  }
  return "后代选择器 + 11px + inline（不堆叠、不被裁）";
});



check("★ Trae「当前登录」必须**逐程序位**判定（用区域去查 logins 会永远查不到）", () => {
  /* ★ 2026-10-10 修的真实缺陷：`logins` 的键是**程序位标识**
     （`trae_work` / `trae_cn` / `global` / `global_trae_code`），而 `variant` 是**区域**
     （`cn` / `global`）。原实现写 `logins[variant]` ⇒ 只有「区域名恰好等于某个程序位标识」
     时才能查到 —— 国际版有个程序位就叫 `global`，那边**碰巧**正常；
     **国内版两个程序位叫 `trae_work` / `trae_cn`，永远查不到**
     ⇒ 国内版作用域下没有任何一张卡会亮「当前登录」（实测复现）。
     正解：`programsFor(account).some(p => p.current)`，与 WorkBuddy 卡片同一口径。
     变异：把判定改回 `logins[variant]` ⇒ 本条变红。 */
  const code = readCode(TRAE_PAGE);
  if (/logins\[\s*variant\s*\]/.test(code)) {
    throw new Error(
      "Trae 页用 `logins[variant]`（区域）查登录态 —— 键是程序位标识，国内版永远查不到「当前登录」",
    );
  }
  if (!/function isCurrentAccount\(/.test(code)) {
    throw new Error("缺少 `isCurrentAccount` —— 卡片 / 表格 / 抽屉的「当前登录」必须共用同一判定");
  }
  const uses = (code.match(/isCurrentAccount\(/g) || []).length;
  if (uses < 4) {
    throw new Error(`\`isCurrentAccount\` 只被用了 ${uses} 次 —— 卡片 / 表格行 / 抽屉 / 定义处应≥4`);
  }
  return "逐程序位判定 · 卡片/表格/抽屉共用";
});



check("★ P4 排序选项按平台数据：WB 有 recent（有 lastUsedAt），Trae 无 recent（无「最近使用」字段）", () => {
  /* 原规则（决策 #3）：某排序键在当前平台无数据支撑就不渲染该选项。
     ★ 2026-10-10 变更：后端为 `AccountMeta` 记录了 `lastUsedAt`（epoch 毫秒）—— 原判据
     「WB 无该字段」已不成立 ⇒ 「最近使用」不再是假选项，WB 的 availableSorts **必须**含 recent。
     Trae 的 `TraeAccount` 仍无「最近使用」口径（`trae-types.ts` 的 `lastUsedAt` 属
     `TraeApiKeyRecord`，不是账号字段）⇒ 仍然**不得**出现该选项。
     变异：删掉 WB 的 recent（或给 Trae 塞 recent）⇒ 本条变红。 */
  const wb = readCode(WB_PAGE).match(/availableSorts:\s*\[[^\]]*\]/);
  const trae = readCode(TRAE_PAGE).match(/availableSorts:\s*\[[^\]]*\]/);
  if (!wb || !trae) throw new Error("找不到 availableSorts");
  if (!/["']recent["']/.test(wb[0])) {
    throw new Error("WB 的 availableSorts 缺 recent —— 后端已记录 lastUsedAt，该选项有数据支撑");
  }
  if (/["']recent["']/.test(trae[0])) {
    throw new Error("Trae 的 availableSorts 含 recent —— Trae 账号无「最近使用」字段");
  }
  return `WB ${wb[0].replace(/availableSorts:\s*/, "= ")} · Trae ${trae[0].replace(/availableSorts:\s*/, "= ")}`;
});



check("★ P4 分组选项按平台数据：两页都有 group（WB 有 groupName，Trae 有 groupId）", () => {
  /* 原规则：WB 的 `AccountMeta` 无分组字段 ⇒ availableGroups 不含 group。
     ★ 2026-10-10 变更：后端为 `AccountMeta` 记录了 `groupName`（自由文本，缺省 = 未分组）
     ⇒ WB 也可「按自定义组」分组，故 availableGroups **必须**含 group。Trae 原本就有 groupId。
     变异：删掉任一侧的 group ⇒ 本条变红。 */
  const wb = readCode(WB_PAGE).match(/availableGroups:\s*\[[^\]]*\]/);
  const trae = readCode(TRAE_PAGE).match(/availableGroups:\s*\[[^\]]*\]/);
  if (!wb || !trae) throw new Error("找不到 availableGroups");
  if (!/["']group["']/.test(wb[0])) {
    throw new Error("WB 的 availableGroups 缺 group —— 后端已记录 groupName（§1.5 更新）");
  }
  if (!/["']group["']/.test(trae[0])) {
    throw new Error("Trae 的 availableGroups 缺 group —— Trae 有 groupId（§1.6）");
  }
  return `WB ${wb[0].replace(/availableGroups:\s*/, "= ")} · Trae ${trae[0].replace(/availableGroups:\s*/, "= ")}`;
});



check("★ 「今日 Token」诚实边界：卡片指标行三项齐备，—/≥ 由唯一实现承担", () => {
  /* 参见 `AccountTokenTodayResponse` 的三条红线：缺席 ⇒ 「—」（**非 0**）；被裁剪 ⇒ 下界 `≥N`；
     真实 0 照常渲染。卡片与表格**必须**共用同一份实现，否则两处口径会漂移。
     变异：删掉任一项 / 去掉 `≥` 或「—」分支 / 换掉共享 `formatDate` ⇒ 本条变红。 */
  const card = readCode("src/components/account-card.tsx");
  for (const key of [
    "wbAccounts.card.metric.credits",
    "wbAccounts.card.metric.todayTokens",
    "wbAccounts.card.metric.lastUsedTip",
  ]) {
    if (!card.includes(key)) throw new Error(`账号卡片指标行缺少「${key}」`);
  }
  if (!/export function formatTodayTokens\(/.test(card)) {
    throw new Error("缺少 `formatTodayTokens` —— 卡片/表格的诚实口径必须共用一份实现");
  }
  const body = fnBody(card, "formatTodayTokens");
  if (!/"—"/.test(body)) throw new Error("`formatTodayTokens` 未把「缺席」渲染成「—」（会误显示成 0）");
  if (!/metric\.atLeast/.test(body)) throw new Error("`formatTodayTokens` 未把「网关被裁剪」渲染成下界「≥」");
  // ★ 双桶重叠披露（2026-10-15）：客户端与网关是**两条独立记录**，某个被统计的客户端
  // 被指向本网关时，同一请求会两处各记一次 ⇒ 合计**可能重复计数**。后端无 join 键、
  // 不做启发式去重，披露只能落在明细里：两侧都非零时必须带上说明。
  // 变异：删掉 `todayTokensOverlap` 分支（或换成不渲染）⇒ 本条变红。
  const breakdown = fnBody(card, "todayTokensBreakdown");
  if (!/metric\.todayTokensOverlap/.test(breakdown)) {
    throw new Error("`todayTokensBreakdown` 未披露双桶重叠 —— 两侧非零时同一请求可能被重复计数，只给数字就是误导");
  }
  if (!/export function todayTokensBreakdown\(/.test(card)) {
    throw new Error("缺少 `todayTokensBreakdown` —— 明细（客户端 / 网关分开）必须与 headline 同源");
  }
  if (!/account\.lastUsedAt/.test(card)) throw new Error("账号卡片未读取 `AccountMeta.lastUsedAt`");
  /* 第三格：原型是**相对时间**（`2 分钟前`），且复用共享 `formatRelativeTime`
     （`lib/catalog-source.ts`）—— 不许在本组件里另写一份相对时间格式化。 */
  if (!/formatRelativeTime\(lastUsedAt, t\)/.test(card)) {
    throw new Error("「最后使用」未经共享 `formatRelativeTime` 渲染（另写一份会与网关口径漂移）");
  }
  return "三项齐备 · 缺席「—」/ 裁剪「≥」由 formatTodayTokens 统一承担 · 双桶重叠由 todayTokensBreakdown 披露 · lastUsedAt 走 formatRelativeTime";
});



check("★ 「今日 Token」命令两端接线：路由 + 调用 + 命令名 + 结果类型", () => {
  /* 新增的只读命令必须在**四处**对齐（否则 webui / 桌面端任一端会静默失效）：
     ROUTES 路由、`call()` 真实调用点、导出的调用函数名、返回类型定义。
     变异：删任一处（或改命令名）⇒ 本条变红。 */
  const api = readCode("src/lib/api.ts");
  if (!/get_account_token_today:\s*\{\s*method:\s*"GET"/.test(api)) {
    throw new Error("ROUTES 缺 `get_account_token_today`（webui 路由）");
  }
  if (!/call<AccountTokenTodayResponse>\(\s*"get_account_token_today"/.test(api)) {
    throw new Error('未用 `call<AccountTokenTodayResponse>("get_account_token_today")` 发起调用');
  }
  if (!/export function getAccountTokenToday\(/.test(api)) {
    throw new Error("缺少导出的 `getAccountTokenToday()` 调用函数");
  }
  if (!/interface AccountTokenTodayResponse/.test(readCode("src/lib/types.ts"))) {
    throw new Error("types.ts 缺 `AccountTokenTodayResponse` 结果类型");
  }
  return "route + call + 命令名 + 结果类型 四端齐备";
});



check("★ 「今日 Token」表格列：WB 账号表新增该列，且复用同一诚实实现", () => {
  /* 表格壳 `account-table.tsx` 是**通用壳**，列由页面以 `columns`（数据）注入
     ⇒ 新列必须落在 `AccountsPage.tsx`，且复用卡片的 `formatTodayTokens`。
     变异：删列 / 删列头文案 / 不复用共享实现 ⇒ 本条变红。 */
  const page = readCode(WB_PAGE);
  if (!/key:\s*"todayTokens"/.test(page)) {
    throw new Error("WB 账号表未新增「今日 Token」列（`key: \"todayTokens\"`）");
  }
  if (!page.includes("wbAccounts.table.todayTokens")) {
    throw new Error("「今日 Token」列头文案缺失（`wbAccounts.table.todayTokens`）");
  }
  if (!/formatTodayTokens\(entry,/.test(page)) {
    throw new Error("表格列未复用 `formatTodayTokens` —— 诚实口径会与卡片漂移");
  }
  return "列新增 · 复用 formatTodayTokens · 壳保持通用（列由页面注入）";
});
}
module.exports = { register };
