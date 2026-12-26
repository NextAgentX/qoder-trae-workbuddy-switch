// B6 物理拆分（纯搬移，断言/执行顺序不变）：scope 注册表检查分组 03（原文件 check#59..#87）。
const S = require("./_shared.cjs");
function register() {
  const { fs, path, ts, ROOT, MULTI_FILE_SOURCES, readAggregatedSource, readMovedModuleSource, readSessionRsSource, STUBS, presetWin, loadTs, scope, registry, useScopeMod, passed, failures, check, stripComments, listSourceFiles, enclosingBraces, readCode, WB_PAGE, TRAE_PAGE, CATALOG_SOURCE, CATALOG_BAR, WB_GUIDE, TRAE_GUIDE, WB_LOCALE_ZH, TRAE_LOCALE_ZH, SHARED_LOCALE_ZH, localeValue, P10_TAURI_COMMANDS, P10_TAURI_LIB, P10_SERVER_API, P10_SERVER_MAIN, P10_CATALOG_RS, P10_CATALOG_PROBE_RS, P10_TRAE_MODEL_LIST, P10_CATALOG_SOURCE, p10StubT, typesMod, MODEL_TABLE, WB_MODEL_LIST, TRAE_MODEL_LIST, SHARED_LOCALE_EN, GW_SRC_DIR, GW_DISABLED_RS, GW_MODELS_RS, GW_CHAT_RS, GW_MESSAGES_RS, GW_TRAE_ROUTES_RS, GW_TRAE_PAYLOAD_RS, usesSharedIsDisabled, snippetsMod, echoT, SNIPPET_BASE, paletteLib, scopeShortcutsLib, paletteActionsLib, shortcutPrefLib, drawerTabLib, aggregateModeLib, firstRunLib, accountSearchLib, PALETTE_LIB, PALETTE_COMPONENT, FIRST_RUN_COMPONENT, APP_SETTINGS, APP_TSX, FOUR_SCOPES, REAL_SCOPES, TEN_SCOPES, memStorage, paletteCtx, fnBody, RECYCLE_BIN, RECYCLE_BIN_LOCALE_ZH, RECYCLE_BIN_LOCALE_EN, UNDO_TOAST, SHELL_LOCALE_ZH, SHELL_LOCALE_EN, sliceFrom, makeToastStub, loadUndoToastRuntime, undoToastHarness, COMPANION_RS, COMPANION_CAP, COMPANION_APP, COMPANION_LIB_TS, COMMANDS_RS, TAURI_CONF, MAIN_TSX, TRAY_RS, readJson, rustFnBody, COMPANION_ROW, COMPANION_UI_FORBIDDEN, COMPANION_VISIBILITY_TS, BACKUP_PREVIEW, BACKUP_SECTION, BACKUP_SUBNAV, BACKUP_SELECTION, APP_SETTINGS_SNAPSHOT, BACKUP_LOCALE_ZH, BACKUP_LOCALE_EN, BACKUP_RS, BACKUP_SECTIONS_RS, EXPORT_IMPORT_RS, CONFIG_RS, BACKGROUND_RS, TAURI_LIB_RS, SERVER_MAIN_RS, P5_PRODUCT_RS, P5_REGION_RS, P5_ACCOUNT_RS, P5_PROGRAMS_RS, P5_POOL_MOD_RS, P5_API_TS, P5_SERVER_RS, P5_API_CONTRACT_CJS, programSlotIds, P5_TRAE_ACCOUNT_RS, P5_SCHEDULER_RS, RECYCLE_SHEET, RECYCLE_ZH, RECYCLE_EN, P5_TRASH_IT, SESSIONS_PAGE, TRAE_SESSIONS_PAGE, SESSIONS_LOCALE_ZH, SESSIONS_LOCALE_EN, SESSION_REPLICAS_LIB, SESSION_REPLICA_VIEW, SESSION_RS, RESTART_CONFIRM_DIALOG, SWITCH_ACCOUNT_DIALOG, WB_ACCOUNTS_LOCALE_ZH, WB_ACCOUNTS_LOCALE_EN, SOURCE_ACCOUNT_PICKER, MIGRATION_SUMMARY, SESSION_TREE_LIB, USAGE_CHARTS, USAGE_CAPTION, USAGE_COMPONENTS, WB_LOCALE_EN, WB_OVERVIEW_ZH, usageSource, stubComponent, loadUsageComponent, collectElements } = S;


check("★ P4 两种空态不混用：被筛没必须给「清除筛选」出口（删出口即变红）", () => {
  /* §1.9：真没有数据 → 「还没有 X」+ 添加出口；被筛没 → 「没有符合条件的 X」+ **清除筛选出口**。
     变异②：删掉「清除筛选」出口（按钮 / 文案 / 复位函数任一）⇒ 本条变红。 */
  /* ★ 2026-10-10 变更：分桶与两种空态的**判据**已收进 `AccountWorkbench`
     （页面只传 `totalCount` / `visibleCount` / 两份文案）。断言因此分两层：
       ① 容器里「总数 0」与「可见 0」是**两个独立分支**（混用即变红）；
       ② 每个页面都**必须**为「被筛没」提供带「清除筛选」出口的文案 + 复位函数。
     变异：把容器里两个分支合成一个 ⇒ ① 变红；删掉任一侧的 `clearListFilters` / 文案 ⇒ ② 变红。 */
  const WORKBENCH = "src/components/account-workbench.tsx";
  const shell = readCode(WORKBENCH);
  if (!/totalCount === 0/.test(shell)) {
    throw new Error("AccountWorkbench 缺少「真没有」判据（totalCount === 0）");
  }
  if (!/visibleCount === 0/.test(shell)) {
    throw new Error("AccountWorkbench 缺少「被筛没」判据（visibleCount === 0）");
  }
  for (const rel of [WB_PAGE, TRAE_PAGE]) {
    const code = readCode(rel);
    if (!/function clearListFilters\(/.test(code)) {
      throw new Error(`${path.basename(rel)} 缺少 \`clearListFilters\` 复位函数`);
    }
    if (!/shared\.list\.empty\.clearFilters/.test(code)) {
      throw new Error(`${path.basename(rel)} 的「清除筛选」按钮文案缺失 —— 空态被丢在原地`);
    }
    if (!/emptyFiltered=\{/.test(code)) {
      throw new Error(`${path.basename(rel)} 没有把「被筛没」文案交给容器（emptyFiltered）`);
    }
  }
  // Trae 的「真没有账号」由外层 `EmptyTraeCard` 承担（与「被筛没」是两套不同文案）。
  if (!/<EmptyTraeCard/.test(readCode(TRAE_PAGE))) {
    throw new Error("Trae 页缺少「真没有账号」空态（EmptyTraeCard）—— 两种空态会混用");
  }
  return "容器内「真没有 / 被筛没」两分支 · 两页均含清除筛选出口";
});



check("★ P4 搜索框常驻（IME 约束）：工具栏不被「结果为空」换掉，<Input> 无条件渲染", () => {
  /* §1.4：受控 <Input> 不得因 `query` 变化 / 结果为空而 unmount，否则中文输入法连续组词丢字。
     变异①：把工具栏（含搜索框）挪进「被筛没」分支（`sorted.length === 0 ? … : <AccountToolbar/>`）
     ⇒ 工具栏出现在 `sorted.length === 0` **之后** ⇒ 本条变红。 */
  /* ★ 2026-10-10 变更：工具栏的**调用点**已从两个页面移进 `AccountWorkbench`
     ⇒ 断言改在容器里做（判据不变：工具栏必须排在「可见数为 0」的分支**之前**）。
     变异：把 `<AccountToolbar>` 挪进 `visibleCount === 0` 分支 ⇒ 本条变红。 */
  {
    const shell = readCode("src/components/account-workbench.tsx");
    const iToolbar = shell.indexOf("<AccountToolbar");
    const iEmpty = shell.indexOf("visibleCount === 0");
    if (iToolbar < 0) throw new Error("AccountWorkbench 找不到 <AccountToolbar>");
    if (iEmpty < 0) throw new Error("AccountWorkbench 找不到 visibleCount === 0");
    if (iToolbar > iEmpty) {
      throw new Error(
        "AccountWorkbench 的工具栏出现在「被筛没」分支之后 —— 结果为空时搜索框会被 unmount（IME 丢字）",
      );
    }
  }
  // 工具栏壳内：`return (` 到 `<Input` 之间不得有条件分支（`?` / `&&` / `.map(`）—— 否则会被条件性 unmount。
  const code = readCode("src/components/account-toolbar.tsx");
  const ret = code.slice(code.indexOf("return ("));
  const inputIdx = ret.indexOf("<Input");
  if (inputIdx < 0) throw new Error("工具栏壳里找不到 <Input>");
  if (/\?|&&|\.map\(/.test(ret.slice(0, inputIdx))) {
    throw new Error("搜索框 <Input> 处在条件分支里 —— 会被条件性 unmount（IME 丢字）");
  }
  return "工具栏在列表之外 · <Input> 无条件渲染";
});



check("★ P4 表格行可点区 ≤2 且程序位列只读（给程序位列加 onClick 即变红）", () => {
  /* §1.8 / §1.10：每行只有 2 个可点区 —— 勾选框（1）+ 行本身（1）；程序位列是**只读徽标**。
     变异③：给页里「程序位列」的 render 加 `onClick` ⇒ 列定义出现 onClick ⇒ 本条变红。 */
  const shell = readCode("src/components/account-table.tsx");
  const shellClicks = (shell.match(/onClick=/g) || []).length;
  if (shellClicks !== 2) {
    throw new Error(`表格壳有 ${shellClicks} 处 onClick，应为 2（勾选单元格 + 行本身）`);
  }
  for (const rel of [WB_PAGE, TRAE_PAGE]) {
    const code = readCode(rel);
    const i = code.indexOf('key: "programs"');
    if (i < 0) throw new Error(`${path.basename(rel)} 找不到程序位列（key: "programs"）`);
    const obj = enclosingBraces(code, i);
    if (!obj) throw new Error(`${path.basename(rel)} 无法解析程序位列对象`);
    if (/onClick/.test(obj)) {
      throw new Error(`${path.basename(rel)} 的程序位列带 onClick —— 表格行超出 2 个可点区（应只读）`);
    }
    if (/<Button/.test(obj)) {
      throw new Error(`${path.basename(rel)} 的程序位列用了 <Button> —— 应只读徽标（§1.10）`);
    }
  }
  return "壳 2 处 onClick · 两页程序位列只读";
});



check("★ P10 来源条契约存在：describeCatalogSource 归一快照，view 带 reason", () => {
  const code = readCode(CATALOG_SOURCE);
  for (const fn of ["describeCatalogSource", "formatRelativeTime", "formatAbsoluteTime"]) {
    if (!new RegExp(`export function ${fn}\\b`).test(code)) throw new Error(`缺导出函数 ${fn}`);
  }
  if (!/reason\s*:\s*string\s*\|\s*null/.test(code)) {
    throw new Error("`CatalogSourceView` 缺 `reason` 字段（原因无法成为契约）");
  }
  return "契约三函数 + view.reason 齐备";
});



check("★ P10 非实时必有原因（kind !== live ⇒ reason 恒非空，有 i18n 兜底）", () => {
  const code = readCode(CATALOG_SOURCE);
  if (!/reasonCached/.test(code)) throw new Error("缺 cached 的兜底原因键");
  if (!/reasonBuiltin/.test(code)) throw new Error("缺 builtin 的兜底原因键");
  /* 后端 `refresh()` 失败且无缓存时走 `builtin_snapshot(region, Some(DEGRADE_NOTE))`
     ⇒ 内置快照**可能带 note**，且那条 note 不含「尚未成功识别过」。故「从未识别成功」
     这一支必须**显式**拼兜底措辞，不能只靠「note 缺失才兜底」。 */
  if (!/neverIdentified/.test(code)) throw new Error("未显式处理「从未识别成功」分支");
  /* 兜底必须**真的接在 reason 上**：删掉 `?? t(REASON_KEY[kind])` ⇒ 非实时可能无原因 ⇒ 变红。 */
  if (!/\?\?\s*t\(REASON_KEY\[kind\]\)/.test(code)) {
    throw new Error("非实时原因没有 i18n 兜底（`?? t(REASON_KEY[kind])` 缺失）");
  }
  const builtin = localeValue(WB_LOCALE_ZH, "wbStats.gateway.reasonBuiltin");
  if (!/尚未成功识别过/.test(builtin)) {
    throw new Error(`reasonBuiltin 不含「尚未成功识别过」：${builtin}`);
  }
  return `兜底原因齐备 · reasonBuiltin=「${builtin}」`;
});



check("★ P10 三级来源显式标注（不许把「内置」伪装成「实时」）", () => {
  const code = readCode(CATALOG_SOURCE);
  /* 三级**逐字映射**：把 builtin 指向 sourceLive 即「伪装成实时」⇒ 本条变红。 */
  for (const [kind, key] of [
    ["live", "sourceLive"],
    ["cached", "sourceCached"],
    ["builtin", "sourceBuiltin"],
  ]) {
    if (!new RegExp(`${kind}\\s*:\\s*"wbStats\\.gateway\\.${key}"`).test(code)) {
      throw new Error(`徽标映射缺 ${kind} → ${key}（来源被伪装 / 漏标）`);
    }
  }
  if (!/VARIANT\[kind\]/.test(code)) throw new Error("徽标语义色未由 kind 驱动（可能写死）");
  const bar = readCode(CATALOG_BAR);
  if (!/view\.badgeLabel/.test(bar) || !/view\.badgeVariant/.test(bar)) {
    throw new Error("来源条没有按 view 渲染徽标文案 / 语义色");
  }
  return "三级逐字映射 + kind 驱动语义色 + 壳按 view 渲染";
});



check("★ P10「识别中」是按钮操作中态（Loader2），不是区块加载态（禁 Skeleton）", () => {
  const bar = readCode(CATALOG_BAR);
  if (!/<Loader2\b/.test(bar)) throw new Error("「识别中」没用 <Loader2>（§3.6 按钮操作中）");
  if (/<Skeleton\b/.test(bar)) {
    throw new Error("来源条里出现 <Skeleton> —— 「识别中」不是区块加载态（§3.6 明确禁止）");
  }
  if (!/disabled=\{scanning\}/.test(bar)) throw new Error("识别中按钮未 disabled（可重复点击）");
  const scanning = localeValue(WB_LOCALE_ZH, "wbStats.gateway.scanning");
  if (!/识别中/.test(scanning)) throw new Error(`识别中文案不含「识别中」：${scanning}`);
  return `Loader2 · disabled · 文案「${scanning}」`;
});



check("★ P10 计数只说「已识别」，禁止「N 个模型可用」（HTTP 200 ≠ 可用）", () => {
  const count = localeValue(SHARED_LOCALE_ZH, "shared.gateway.sourceBar.count");
  if (!/已识别/.test(count)) throw new Error(`计数文案不含「已识别」：${count}`);
  if (/可用/.test(count)) throw new Error(`计数文案承诺了「可用」：${count}`);
  /* 全仓反例扫描：把「已识别」与「可用」等同的措辞（§3.17.3 陷阱 3 / D24）。 */
  const bad = [];
  for (const abs of listSourceFiles()) {
    if (/\d+\s*个模型可用/.test(stripComments(fs.readFileSync(abs, "utf8")))) {
      bad.push(path.relative(ROOT, abs));
    }
  }
  if (bad.length) throw new Error(`出现「N 个模型可用」措辞：${[...new Set(bad)].join(", ")}`);
  return `计数=「${count}」· 无「可用」承诺`;
});



check("★ P10 白屏防线 + 共用壳内无平台/来源分支", () => {
  const code = readCode(CATALOG_SOURCE);
  /* `snapshot.note` 运行时可能是对象 —— 当 React 子节点渲染会卸载整棵树 ⇒ 白屏（issue #2）。 */
  if (!/displayText\(/.test(code)) throw new Error("`note` 未过 `displayText`（对象会白屏）");
  const bar = readCode(CATALOG_BAR);
  if (/\bplatform\s*===|\bplatform\s*:/.test(bar)) {
    throw new Error("共用壳内出现平台判断 —— 差异应走数据（§1.2 反向约束）");
  }
  if (/client-cache|source\s*===\s*"/.test(bar)) {
    throw new Error("共用壳内出现来源分支 —— 词汇应由调用方注入");
  }
  return "displayText 归一 · 壳内无平台/来源分支";
});



check("★ P10 接入指引说明客户端自动发现模型（/v1/models + 不需要手填模型名）", () => {
  for (const rel of [WB_GUIDE, TRAE_GUIDE]) {
    if (!/autoDiscover/.test(readCode(rel))) {
      throw new Error(`${path.basename(rel)} 未引用「自动发现」说明`);
    }
  }
  for (const [rel, key] of [
    [WB_LOCALE_ZH, "wbStats.gateway.autoDiscover"],
    [TRAE_LOCALE_ZH, "trae.gateway.guide.autoDiscover"],
  ]) {
    const text = localeValue(rel, key);
    if (!/\/v1\/models/.test(text)) throw new Error(`${key} 没提 /v1/models`);
    if (!/不需要手填模型名/.test(text)) throw new Error(`${key} 没说明「不需要手填模型名」`);
  }
  return "两平台接入指引均含自动发现说明";
});



check("★ P10（独立验证）运行时：非实时必有原因（live 恒 null）", () => {
  const { describeCatalogSource } = P10_CATALOG_SOURCE;
  for (const [label, snap] of [
    ["cached 无 note", { region: "cn", source: "cached", fetched_at: 1, models: [], note: null }],
    ["builtin 无 note", { region: "cn", source: "builtin", fetched_at: null, models: [], note: null }],
    ["null 快照", null],
  ]) {
    const v = describeCatalogSource(snap, p10StubT);
    if (!v.reason) throw new Error(`${label} ⇒ reason 为空（非实时必有原因契约被破坏）`);
  }
  const live = describeCatalogSource(
    { region: "cn", source: "live", fetched_at: 1, models: [], note: "x" },
    p10StubT,
  );
  if (live.reason !== null) throw new Error(`live ⇒ reason 应为 null，实际 ${JSON.stringify(live.reason)}`);
  return "非实时 reason 非空 · live reason=null";
});



check("★ P10（独立验证）运行时：从未识别成功（builtin + note=DEGRADE_NOTE）仍含兜底措辞（?? 回归陷阱）", () => {
  const { describeCatalogSource } = P10_CATALOG_SOURCE;
  /* 模拟 `catalog.rs` 的降级路径：内置快照**带一条不含「尚未成功识别过」的 note**。
     若实现退回 `backendReason ?? fallback`，兜底措辞会被 note「顶掉」⇒ 本条变红。 */
  const DEGRADE = "上游接口可能已变更，当前展示的是上次成功或内置兜底目录";
  const v = describeCatalogSource(
    { region: "cn", source: "builtin", fetched_at: null, models: [], note: DEGRADE },
    p10StubT,
  );
  if (!v.reason || !v.reason.includes("reasonBuiltin")) {
    throw new Error(
      `builtin 且 note 非空时丢了兜底措辞（退回 \`??\` 即此形态）：${JSON.stringify(v.reason)}`,
    );
  }
  if (!v.reason.includes(DEGRADE)) throw new Error("兜底措辞未叠加后端 note（应「兜底 · note」）");
  return "reason=「兜底 · note」（?? 回归陷阱被守住）";
});



check("★ P10（独立验证）运行时：三级来源徽标可区分（builtin 不伪装 live）", () => {
  const { describeCatalogSource } = P10_CATALOG_SOURCE;
  const mk = (source) =>
    describeCatalogSource({ region: "cn", source, fetched_at: 1, models: [], note: null }, p10StubT);
  const live = mk("live");
  const cached = mk("cached");
  const builtin = mk("builtin");
  if (builtin.badgeLabel === live.badgeLabel) throw new Error("builtin 徽标 == live 徽标（伪装成实时）");
  if (new Set([live.badgeLabel, cached.badgeLabel, builtin.badgeLabel]).size !== 3) {
    throw new Error(`三级徽标文案有重复：${[live.badgeLabel, cached.badgeLabel, builtin.badgeLabel]}`);
  }
  if (new Set([live.badgeVariant, cached.badgeVariant, builtin.badgeVariant]).size !== 3) {
    throw new Error("三级语义色未区分");
  }
  return "三级徽标 + 语义色互不相同";
});



check("★ P10（独立验证）运行时：白屏防线（note 为对象 ⇒ reason 仍是字符串）", () => {
  const { describeCatalogSource } = P10_CATALOG_SOURCE;
  const v = describeCatalogSource(
    { region: "cn", source: "cached", fetched_at: 1, models: [], note: { zh: "坏值" } },
    p10StubT,
  );
  if (typeof v.reason !== "string") {
    throw new Error(`note 为对象时 reason 非字符串（React 子节点 ⇒ 白屏）：${typeof v.reason}`);
  }
  return "脏对象 note 收敛为兜底字符串";
});



check("★ P10（独立验证）接入即识别：create_api_key 先落 Key 再 fire-and-forget 探测（失败不阻断）", () => {
  const code = readCode(P10_TAURI_COMMANDS);
  const start = code.indexOf("pub async fn create_api_key");
  if (start < 0) throw new Error("commands.rs 找不到 `create_api_key`（是否改名？）");
  const end = code.indexOf("pub fn revoke_api_key", start);
  const body = end < 0 ? code.slice(start) : code.slice(start, end);
  /* ★ 2026-11-04：`create` 保留两参签名、新增 `create_with_key`（第三行「自定义密钥」）。
     这里两种落 Key 出口都认 —— 断言的是**顺序与出口**，不是方法名。 */
  const createIdx =
    ["keys.create(", ".create_with_key("]
      .map((needle) => body.indexOf(needle))
      .find((index) => index >= 0) ?? -1;
  const spawnIdx = body.indexOf("tauri::async_runtime::spawn");
  if (createIdx < 0) {
    throw new Error("create_api_key 未落 Key（找不到 `keys.create(` / `create_with_key(`）");
  }
  if (spawnIdx < 0) {
    throw new Error("create_api_key 缺 fire-and-forget `spawn`（探测被改成阻塞？会阻断接入）");
  }
  if (createIdx > spawnIdx) throw new Error("先探测后落 Key —— 探测失败会阻断接入（顺序被颠倒）");
  if (!body.includes("probe_catalog(region)")) {
    throw new Error("create_api_key 的 spawn 未调 `probe_catalog(region)`（探测出口空转）");
  }
  /* `probe_catalog` 自己负责丢弃探测结果（`let _ = …probe_region`）—— 失败静默、不传播。 */
  if (!/let _ = [\s\S]{0,200}probe_region/.test(code)) {
    throw new Error("探测结果未被丢弃（缺 `let _ = …probe_region`）⇒ 失败会传播，可能阻断接入");
  }
  if (!/json!\(\{\s*"ok"\s*:\s*true/.test(body)) {
    throw new Error("create_api_key 未无条件返回 `ok:true`（返回值可能依赖探测结果）");
  }
  return "先落 Key · spawn 探测 · 结果丢弃 · 无条件返回 ok";
});



check("★ P10（独立验证）接入即识别：两宿主 create_key 都触发探测（缺一即变红）", () => {
  for (const [rel, marker] of [
    [P10_TAURI_COMMANDS, "probe_catalog(region)"],
    [P10_SERVER_API, "catalog_probe::probe_region(&state, region)"],
  ]) {
    if (!readCode(rel).includes(marker)) {
      throw new Error(`${rel} 缺少探测出口 \`${marker}\`（创建 Key 后不会自动识别）`);
    }
  }
  return "桌面端 + 服务端 create_key 均触发探测";
});



check("★ P10（独立验证）网关启动补识别：两宿主都登记并派发 GatewayCatalogProbe（登记即执行）", () => {
  for (const rel of [P10_TAURI_LIB, P10_SERVER_MAIN]) {
    const code = readCode(rel);
    if (!code.includes("TaskKind::GatewayCatalogProbe =>")) {
      throw new Error(`${rel} 的 spawn 派发缺 ` + "`TaskKind::GatewayCatalogProbe =>`" + `（登记即执行）`);
    }
    if (!code.includes("probe_stale_regions(&state)")) {
      throw new Error(`${rel} 缺 \`probe_stale_regions(&state)\` 调用（启动补识别出口空转）`);
    }
  }
  return "两宿主登记 + 派发 GatewayCatalogProbe";
});



check("★ P10（独立验证）探测频率：24h 阈值（stale_regions 走 is_stale），不每次启动全量探测", () => {
  const code = readCode(P10_CATALOG_RS);
  if (!/STALE_AFTER_MS\s*:\s*i64\s*=\s*24\s*\*\s*60\s*\*\s*60\s*\*\s*1000/.test(code)) {
    throw new Error("catalog.rs 的过期阈值不是 24*60*60*1000（探测频率判据被改）");
  }
  if (!/fn is_stale\b/.test(code)) throw new Error("catalog.rs 缺 `is_stale`（启动补识别的判据）");
  if (!/is_stale\(/.test(readCode(P10_CATALOG_PROBE_RS))) {
    throw new Error("catalog_probe.rs 未用 `is_stale` 判定待确认 region（会退化成全量探测）");
  }
  return "STALE_AFTER_MS=24h · stale_regions 走 is_stale";
});



check("★ P10（独立验证）Trae 来源词汇未被统一为三级（决策 #3：不撒谎）", () => {
  const code = readCode(P10_TRAE_MODEL_LIST);
  for (const key of ["trae.gateway.models.sourceCache", "trae.gateway.models.sourceMissing"]) {
    if (!code.includes(key)) throw new Error(`Trae 来源徽标未用「客户端缓存 / 未读取」词汇（缺 ${key}）`);
  }
  for (const banned of [
    "wbStats.gateway.sourceLive",
    "wbStats.gateway.sourceCached",
    "wbStats.gateway.sourceBuiltin",
  ]) {
    if (code.includes(banned)) {
      throw new Error(`Trae 侧出现 WB 三级词汇 ${banned}（硬统一 = UI 撒谎，决策 #3）`);
    }
  }
  if (!code.includes("trae.gateway.models.refresh")) {
    throw new Error("Trae 按钮名未保留「重新读取」（rescanLabel 缺失）");
  }
  return "Trae 词汇=客户端缓存/未读取 · 按钮=重新读取";
});



check("★ P11 计数口径 = `available && !disabled`，且与出口 ①（/v1/models）同源", () => {
  /* 跑**真代码**：`servedCount` 是唯一实现，两个模型页都调它 —— 页面里各写一份
     `filter(...).length` 就是「计数与出口 ① 会漂移」的种子。
     变异②：把它改成只看 `available`（漏掉 `!disabled`）⇒ served 由 1 变 2 ⇒ 本条变红。 */
  if (typeof typesMod.servedCount !== "function") {
    throw new Error("`src/lib/types.ts` 未导出 `servedCount`（计数口径的唯一定义）");
  }
  const rows = [
    { id: "a", name: "a", scope: "wb-cn", available: true, disabled: false }, // 可用·启用 → 计
    { id: "b", name: "b", scope: "wb-cn", available: true, disabled: true }, // 可用·禁用 → 不计
    { id: "c", name: "c", scope: "wb-cn", available: false, disabled: false }, // 不可用·启用 → 不计
    { id: "d", name: "d", scope: "wb-cn", available: false, disabled: true }, // 不可用·禁用 → 不计
  ];
  const got = typesMod.servedCount(rows);
  if (got.served !== 1) {
    throw new Error(`served 应为 1（四组合里只有「可用·启用」计），实际 ${got.served}`);
  }
  if (got.total !== 4) throw new Error(`total 应为 4（行数），实际 ${got.total}`);

  // 两页都必须**共用**这个实现（而不是各算各的）。
  for (const rel of [WB_MODEL_LIST, TRAE_MODEL_LIST]) {
    if (!/servedCount\(/.test(readCode(rel))) {
      throw new Error(`${path.basename(rel)} 没有用共享的 \`servedCount\` —— 计数会与出口 ① 漂移`);
    }
  }
  return `served=${got.served} / total=${got.total}（四组合只计 1）· 两页共用`;
});



check("★ P11 四组合可区分：上游状态列只看 available、网关暴露列只看 disabled（压成一个字段即变红）", () => {
  /* 两个维度正交（§1.3）：上游状态列只看 `available`，网关暴露列只看 `disabled`。
     变异①：把网关暴露列改成 `row.available ? labels.disabled : labels.exposed`
     ⇒ 下面第二条正则失配 ⇒ 本条变红（四组合塌陷成两种）。 */
  const code = readCode(MODEL_TABLE);

  if (!/row\.available\s*\?\s*labels\.upstreamAvailable\s*:\s*labels\.upstreamUnavailable/.test(code)) {
    throw new Error("上游状态列不是由 `row.available` 驱动（四组合会塌陷）");
  }
  if (!/row\.disabled\s*\?\s*labels\.disabled\s*:\s*labels\.exposed/.test(code)) {
    throw new Error("网关暴露列不是由 `row.disabled` 驱动（四组合会塌陷）");
  }
  // 三种文本必须都在：「已暴露」「已禁用」「不可用」—— 少一个就有组合无法表达。
  for (const k of ["labels.upstreamAvailable", "labels.upstreamUnavailable", "labels.exposed", "labels.disabled"]) {
    if (!code.includes(k)) throw new Error(`缺文本 \`${k}\`（四组合无法全部表达）`);
  }
  // 上游列由 `showUpstream` 开关（WB 恒可用 ⇒ 不渲染该列）。
  if (!/showUpstream/.test(code)) {
    throw new Error("上游状态列没有 `showUpstream` 开关 —— WB 会渲染一列恒为「可用」的噪音");
  }
  /* 每行**两个**可点区：**复制模型 ID** + 禁用 / 启用。**无行点击、无勾选**。
     ★ 2026-10-13：由 1 → 2（新增「复制模型 ID」—— Codex / Trae 自定义模型 / dsh
       自定义 provider 都要求手填模型 id，此前只能手抄）。
     这不是放宽：「恰好 2 处」+ 下面两条**分别**钉住「无行点击」「无勾选」，
     所以任何第三种行级交互都仍会变红。 */
  const clicks = (code.match(/onClick=/g) || []).length;
  if (clicks !== 2) {
    throw new Error(
      `模型表格有 ${clicks} 处 onClick，应为 2（复制模型 ID + 禁用/启用；无行点击、无勾选）`,
    );
  }
  // 无行点击：`<tr>` 上不得挂 onClick（否则整行可点会与「复制」「切换」抢事件）。
  if (/<tr[^>]*\sonClick=/.test(code)) {
    throw new Error("模型表格出现了行级 onClick —— 整行可点会与「复制 ID」「禁用/启用」抢事件");
  }
  // 无勾选：本表刻意不做多选。
  if (/type="checkbox"|role="checkbox"/.test(code)) {
    throw new Error("模型表格出现了勾选 —— 本表刻意不做多选（行级操作只有复制 + 切换）");
  }
  // 复制按钮必须**真的复制**（只有按钮没有 copyText = 假控件）。
  if (!/data-act="gw-model-copy"/.test(code)) {
    throw new Error("模型表格缺「复制模型 ID」按钮（用户要靠它把 id 粘进客户端配置）");
  }
  if (!/copyText\(/.test(code)) {
    throw new Error("模型表格的复制按钮没有调用 `copyText` —— 按钮是假的");
  }
  // 白屏防线：展示字段（name / id）必须过 `displayText`。
  if (!/displayText\(/.test(code)) {
    throw new Error("模型名 / id 未过 `displayText`（对象当 React 子节点会白屏，issue #2）");
  }
  return "上游=available · 暴露=disabled · 两列独立 · 每行 1 可点区 · 过 displayText";
});



check("★ P11 WB 与 Trae 均不渲染「上游状态」列（只展示网关可服务模型）", () => {
  const wb = readCode(WB_MODEL_LIST);
  const trae = readCode(TRAE_MODEL_LIST);
  if (!/showUpstream=\{false\}/.test(wb)) {
    throw new Error("WB 未关闭「上游状态」列 —— 它恒为「可用」，是纯噪音（§3.4 规则 1 / 决策 #3）");
  }
  if (!/showUpstream=\{false\}/.test(trae)) {
    throw new Error("Trae 未关闭「上游状态」列 —— 仅展示网关可服务模型时该列恒为「可用」，应隐藏");
  }
  return "WB showUpstream=false · Trae showUpstream=false";
});



check("★ P11「两个出口同时生效」说明必须出现（否则禁用是假开关，删说明即变红）", () => {
  /* §3.18.1：禁用**必须**两个出口都改 —— 只说「已从清单移除」会让用户以为调用还能过。
     文案必须把「不会出现在 /v1/models」与「直接调用也会被拒绝」一并说清。
     变异③：把两页里的 `shared.gateway.models.twoExits` 渲染删掉 ⇒ 本条变红。 */
  const text = localeValue(SHARED_LOCALE_ZH, "shared.gateway.models.twoExits");
  if (!/\/v1\/models/.test(text)) throw new Error(`两个出口说明没提 \`/v1/models\`：${text}`);
  if (!/调用/.test(text)) throw new Error(`两个出口说明没提「直接调用也会被拒绝」：${text}`);
  if (!/两个出口/.test(text)) throw new Error(`两个出口说明没点明「两个出口同时生效」：${text}`);
  // zh + en 同步（en 缺键会回落中文，但显式加了才算同步）。
  const en = localeValue(SHARED_LOCALE_EN, "shared.gateway.models.twoExits");
  if (!/\/v1\/models/.test(en)) throw new Error(`英文两个出口说明没提 /v1/models：${en}`);
  // 两页都必须渲染该说明。
  for (const rel of [WB_MODEL_LIST, TRAE_MODEL_LIST]) {
    if (!/shared\.gateway\.models\.twoExits/.test(readCode(rel))) {
      throw new Error(`${path.basename(rel)} 没有渲染「两个出口」说明 —— 禁用会变成假开关`);
    }
  }
  return `zh/en 同步 · 两平台均渲染（「${text.slice(0, 18)}…」）`;
});



check("★ issue #65 模型表「思考档位 / 积分倍率」三平台同构、渲染唯一、纯展示", () => {
  /* 需求（issue #65）：模型池里每个模型要能看出「支持哪些思考档位」和「积分倍率」。
     三平台的档位来自**三个不同数据源**（WB 目录 `reasoning` / Trae 客户端
     `reasoning_effort_config` / Qoder 官方 `thinking_efforts`），最容易出的错是
     「各写一份渲染」——那就是同一件事三种写法（P10 §1.2 早就收敛掉的分叉）。

     可证伪：
     ① 共用壳必须有两个**可选**列槽（不传 ⇒ 整列不渲染，避免「全 — 」的噪音列）；
     ② 三个平台页**都**要传（少传一个 ⇒ 该平台看不到这两项，需求只做了一半）；
     ③ 单元格渲染只允许来自 `model-ability.tsx`（页面自己 `join(" / ")` 就变红）；
     ④ 那个文件里**不得**有 onClick（模型表每行恰好 2 处可点区，门禁在上一块）。
     变异：删 `<EffortCell` 的调用 ⇒ ③ 红；给 `model-ability.tsx` 加 `onClick` ⇒ ④ 红。 */
  const shell = readCode(MODEL_TABLE);
  for (const prop of ["effortColumn", "creditsColumn"]) {
    if (!new RegExp(`${prop}\\?:\\s*\\{`).test(shell)) {
      throw new Error(`模型表格壳缺可选列槽 \`${prop}\`（不传就该整列不渲染）`);
    }
    // 表头 + 单元格各渲染一次才算「真的有这一列」。
    const uses = (shell.match(new RegExp(`\\{${prop} &&`, "g")) || []).length;
    if (uses !== 2) {
      throw new Error(`\`${prop}\` 在壳里出现 ${uses} 次，应表头 + 单元格各一次`);
    }
  }

  const ability = readCode("src/components/gateway/model-ability.tsx");
  if ((ability.match(/onClick=/g) || []).length !== 0) {
    throw new Error("model-ability.tsx 出现了 onClick —— 模型表每行只能有 2 处可点区");
  }
  // 「空档位」三种成因的文案必须都在：把 unknown 写成 unsupported 就是撒谎（TraeWork 侧
  // 实测 22 条只有 1 条带档位，整列「—」不代表「都不支持」）。
  for (const key of [
    "shared.gateway.models.effortNoneUnknown",
    "shared.gateway.models.effortNoneUnsupported",
    "shared.gateway.models.effortNoneUndeclared",
  ]) {
    if (!ability.includes(key)) {
      throw new Error(`model-ability.tsx 缺「${key}」的成因文案`);
    }
  }

  const pages = { WB: WB_MODEL_LIST, Trae: TRAE_MODEL_LIST, Qoder: "src/components/gateway/qoder-model-list.tsx" };
  for (const [label, rel] of Object.entries(pages)) {
    const code = readCode(rel);
    for (const prop of ["effortColumn", "creditsColumn"]) {
      if (!new RegExp(`${prop}=\\{\\{`).test(code)) {
        throw new Error(`${label} 没传 \`${prop}\` —— 该平台看不到这两项（issue #65 要求三平台一起加）`);
      }
    }
    if (!/from "@\/components\/gateway\/model-ability"/.test(code)) {
      throw new Error(`${label} 没有复用 model-ability 的单元格渲染（自己拼一份 = 又一处分叉）`);
    }
    if (!/\bEffortCell\b/.test(code)) {
      throw new Error(`${label} 未使用 <EffortCell>（档位渲染必须走共用组件）`);
    }
  }
  return "壳两个列槽 · 三平台都传 · 渲染只在 model-ability · 无 onClick";
});



check("★ issue #101 图片输入列：三平台都传、渲染唯一、未声明不得画成不支持", () => {
  /* 需求（issue #101）：客户端连本网关时，图片被它自己的模型配置挡掉（请求根本没到网关）。
     网关能做的是在 `/v1/models` 声明能力，并在管理面让用户能纠正 —— 两件事都得在。

     可证伪：
     ① 共用壳必须有 `imageColumn` 可选列槽，且表头 + 单元格各渲染一次；
     ② 三个平台页**都**要传（少传一个 ⇒ 该平台看不到、也改不了，需求只做了一半）；
     ③ 单元格渲染只允许来自 `model-image-cell.tsx`（页面自己拼就变红）；
     ④ **三态文案必须都在**：把 `未声明` 写成 `不支持` 就是把「不知道」说成事实；
     ⑤ 判据只允许在 `lib/model-image.ts`（页面里出现 `?? false` 即变红）。 */
  const shell = readCode(MODEL_TABLE);
  if (!/imageColumn\?:\s*\{/.test(shell)) {
    throw new Error("模型表格壳缺可选列槽 `imageColumn`（不传就该整列不渲染）");
  }
  const uses = (shell.match(/\{imageColumn &&/g) || []).length;
  if (uses !== 2) {
    throw new Error(`\`imageColumn\` 在壳里出现 ${uses} 次，应表头 + 单元格各一次`);
  }

  const cell = readCode("src/components/gateway/model-image-cell.tsx");
  for (const key of [
    "shared.gateway.models.imageYes",
    "shared.gateway.models.imageNo",
    "shared.gateway.models.imageUndeclared",
  ]) {
    if (!cell.includes(key)) throw new Error(`model-image-cell.tsx 缺「${key}」—— 三态无法表达`);
  }
  if (!/data-act="gw-model-image-toggle"/.test(cell)) {
    throw new Error("model-image-cell.tsx 缺覆盖切换按钮（只有徽标 = 只能看不能改）");
  }

  const judge = readCode("src/lib/model-image.ts");
  if (!judge.includes("supports: null")) {
    throw new Error("lib/model-image.ts 没有「未声明」这一档（supports: null）—— 三态塌成布尔");
  }
  if (/\?\?\s*false/.test(judge)) {
    throw new Error("lib/model-image.ts 出现 `?? false` —— 把「未声明」压成「不支持」就是撒谎");
  }

  const pages = {
    WB: WB_MODEL_LIST,
    Trae: TRAE_MODEL_LIST,
    Qoder: "src/components/gateway/qoder-model-list.tsx",
  };
  for (const [label, rel] of Object.entries(pages)) {
    const code = readCode(rel);
    if (!/imageColumn=\{imageColumn\}/.test(code)) {
      throw new Error(`${label} 没传 \`imageColumn\` —— 该平台看不到也改不了图片能力`);
    }
    if (!/useImageCapColumn/.test(code)) {
      throw new Error(`${label} 没有复用共用装配器（自己拼一份 = 又一处分叉）`);
    }
    if (code.includes("supports ?? false") || code.includes("supports_images ?? false")) {
      throw new Error(`${label} 出现 \`?? false\` —— 「未声明」被写成了「不支持」`);
    }
  }

  // zh / en 同步（en 缺键会回落中文，但显式加了才算同步）。
  for (const file of [SHARED_LOCALE_ZH, SHARED_LOCALE_EN]) {
    const text = readCode(file);
    for (const key of [
      "colImages",
      "imageYes",
      "imageNo",
      "imageUndeclared",
      "imageUndeclaredHint",
      "imageMarkYes",
      "imageReset",
    ]) {
      if (!text.includes(`shared.gateway.models.${key}`)) {
        throw new Error(`${path.basename(file)} 缺 \`${key}\` 词条`);
      }
    }
  }
  return "壳有列槽 · 三平台都传 · 渲染唯一 · 三态文案齐 · 无 ?? false";
});



check("★ P11 禁用错误可展示（后端 403 model_disabled 的文案经 api.asError 透出）", () => {
  /* T01 对硬调用返回 403 / `type_name="model_disabled"` / 文案说明「被禁用」。
     前端要**能展示它**：切换失败路径必须把错误经 `api.asError` 本地化后透出
     （而不是吞掉 / 换成笼统「操作失败」）—— 否则用户不知道「为什么这个模型调不动」。 */
  for (const rel of [WB_MODEL_LIST, TRAE_MODEL_LIST]) {
    const code = readCode(rel);
    if (!/shared\.gateway\.models\.toggleFail/.test(code)) {
      throw new Error(`${path.basename(rel)} 切换失败没有提示`);
    }
    if (!/api\.asError\(/.test(code)) {
      throw new Error(`${path.basename(rel)} 切换失败未用 \`api.asError\` 透出后端原因（403 model_disabled）`);
    }
  }
  return "两页均以 api.asError 透出禁用错误";
});



check("★ P11 出口①（GET /v1/models）按禁用过滤，且走唯一判断点 is_disabled（删过滤即变红）", () => {
  const code = readCode(GW_MODELS_RS);
  if (!/\.filter\(/.test(code)) {
    throw new Error("出口① 没有 `.filter(` —— 被禁模型仍会出现在 /v1/models（假开关）");
  }
  if (!/is_disabled\s*\(/.test(code)) {
    throw new Error("出口① 没有调用 `is_disabled` —— 过滤口径与出口② 会漂移");
  }
  if (!usesSharedIsDisabled(code)) {
    throw new Error("出口① 的 `is_disabled` 不是来自 `disabled_models`（自写判断 = 出口漂移种子）");
  }
  return "models.rs 过滤 + 共享 is_disabled";
});



check("★ P11 出口②（调用）按禁用拒绝，且走唯一判断点 is_disabled（删拒绝即变红）", () => {
  for (const rel of [GW_CHAT_RS, GW_MESSAGES_RS]) {
    const code = readCode(rel);
    if (!/is_disabled\s*\(/.test(code)) {
      throw new Error(`${path.basename(rel)} 调用路径没有 is_disabled 拒绝 —— 被禁模型仍可硬调用（假开关）`);
    }
    if (!usesSharedIsDisabled(code)) {
      throw new Error(`${path.basename(rel)} 的 is_disabled 不是来自 disabled_models`);
    }
    if (!/GatewayError::ModelDisabled\b/.test(code)) {
      throw new Error(`${path.basename(rel)} 命中禁用未返回 GatewayError::ModelDisabled`);
    }
  }
  return "chat.rs + messages.rs 拒绝 + 共享 is_disabled";
});



check("★ P11 Trae 出口②（调用）两条协议都按禁用拒绝（删一条即变红）", () => {
  const code = readCode(GW_TRAE_ROUTES_RS);
  const calls = (code.match(/disabled_models::is_disabled\s*\(/g) || []).length;
  if (calls < 2) {
    throw new Error(`Trae 调用出口只有 ${calls} 处 is_disabled，应 ≥2（/v1/chat/completions + /v1/messages）`);
  }
  if (!/model_disabled/.test(code)) throw new Error("Trae 命中禁用未返回 model_disabled");
  return `trae/routes.rs ${calls} 处拒绝`;
});
}
module.exports = { register };
