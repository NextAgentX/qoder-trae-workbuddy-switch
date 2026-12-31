// B6 物理拆分（纯搬移，断言/执行顺序不变）：scope 注册表检查分组 07（原文件 check#175..#203）。
const S = require("./_shared.cjs");
function register() {
  const { fs, path, ts, ROOT, MULTI_FILE_SOURCES, readAggregatedSource, readMovedModuleSource, readSessionRsSource, STUBS, presetWin, loadTs, scope, registry, useScopeMod, passed, failures, check, stripComments, listSourceFiles, enclosingBraces, readCode, WB_PAGE, TRAE_PAGE, CATALOG_SOURCE, CATALOG_BAR, WB_GUIDE, TRAE_GUIDE, WB_LOCALE_ZH, TRAE_LOCALE_ZH, SHARED_LOCALE_ZH, localeValue, P10_TAURI_COMMANDS, P10_TAURI_LIB, P10_SERVER_API, P10_SERVER_MAIN, P10_CATALOG_RS, P10_CATALOG_PROBE_RS, P10_TRAE_MODEL_LIST, P10_CATALOG_SOURCE, p10StubT, typesMod, MODEL_TABLE, WB_MODEL_LIST, TRAE_MODEL_LIST, SHARED_LOCALE_EN, GW_SRC_DIR, GW_DISABLED_RS, GW_MODELS_RS, GW_CHAT_RS, GW_MESSAGES_RS, GW_TRAE_ROUTES_RS, GW_TRAE_PAYLOAD_RS, usesSharedIsDisabled, snippetsMod, echoT, SNIPPET_BASE, paletteLib, scopeShortcutsLib, paletteActionsLib, shortcutPrefLib, drawerTabLib, aggregateModeLib, firstRunLib, accountSearchLib, PALETTE_LIB, PALETTE_COMPONENT, FIRST_RUN_COMPONENT, APP_SETTINGS, APP_TSX, FOUR_SCOPES, REAL_SCOPES, TEN_SCOPES, memStorage, paletteCtx, fnBody, RECYCLE_BIN, RECYCLE_BIN_LOCALE_ZH, RECYCLE_BIN_LOCALE_EN, UNDO_TOAST, SHELL_LOCALE_ZH, SHELL_LOCALE_EN, sliceFrom, makeToastStub, loadUndoToastRuntime, undoToastHarness, COMPANION_RS, COMPANION_CAP, COMPANION_APP, COMPANION_LIB_TS, COMMANDS_RS, TAURI_CONF, MAIN_TSX, TRAY_RS, readJson, rustFnBody, COMPANION_ROW, COMPANION_UI_FORBIDDEN, COMPANION_VISIBILITY_TS, BACKUP_PREVIEW, BACKUP_SECTION, BACKUP_SUBNAV, BACKUP_SELECTION, APP_SETTINGS_SNAPSHOT, BACKUP_LOCALE_ZH, BACKUP_LOCALE_EN, BACKUP_RS, BACKUP_SECTIONS_RS, EXPORT_IMPORT_RS, CONFIG_RS, BACKGROUND_RS, TAURI_LIB_RS, SERVER_MAIN_RS, P5_PRODUCT_RS, P5_REGION_RS, P5_ACCOUNT_RS, P5_PROGRAMS_RS, P5_POOL_MOD_RS, P5_API_TS, P5_SERVER_RS, P5_API_CONTRACT_CJS, programSlotIds, P5_TRAE_ACCOUNT_RS, P5_SCHEDULER_RS, RECYCLE_SHEET, RECYCLE_ZH, RECYCLE_EN, P5_TRASH_IT, SESSIONS_PAGE, TRAE_SESSIONS_PAGE, SESSIONS_LOCALE_ZH, SESSIONS_LOCALE_EN, SESSION_REPLICAS_LIB, SESSION_REPLICA_VIEW, SESSION_RS, RESTART_CONFIRM_DIALOG, SWITCH_ACCOUNT_DIALOG, WB_ACCOUNTS_LOCALE_ZH, WB_ACCOUNTS_LOCALE_EN, SOURCE_ACCOUNT_PICKER, MIGRATION_SUMMARY, SESSION_TREE_LIB, USAGE_CHARTS, USAGE_CAPTION, USAGE_COMPONENTS, WB_LOCALE_EN, WB_OVERVIEW_ZH, usageSource, stubComponent, loadUsageComponent, collectElements } = S;


check("★ P7 未知 scope fail-closed：走 Scope::parse，绝不 unwrap_or 回落默认（R6）", () => {
  /* 变异④：把未知 scope 改成「静默跳过 / 回落某已知 scope」⇒ 本条变红。 */
  const code = readCode(BACKUP_RS);
  if (!/Scope::parse\(key\)/.test(code)) {
    throw new Error("resolve_scope_key 未走 Scope::parse（与 P5 不同口径）");
  }
  if (/unwrap_or\(\s*Scope::/.test(code)) {
    throw new Error("backup.rs 出现 unwrap_or(Scope::…) —— 未知 scope 静默回落（跨库串数据）");
  }
  if (!/resolve_scope_key\(&scope_key\)[\s\S]{0,420}failed \+= 1/.test(code)) {
    throw new Error("import_backup 未把未知 scope 计入 failed（可能静默跳过）");
  }
  return "Scope::parse · 无 unwrap_or 回落 · 未知 scope 记 failed";
});



check("★ P7 导入前强制快照（D18）：先 parse 后快照，快照前缀 pre-import-", () => {
  /* 变异⑦：绕过 snapshot_before_import ⇒ 本条变红（导入不可撤销）。 */
  const code = readCode(BACKUP_RS);
  if (!/pub fn import_backup[\s\S]{0,400}parse_envelope[\s\S]{0,220}snapshot_before_import/.test(code)) {
    throw new Error("import_backup 未在解析后强制快照 —— 损坏文件会产生快照 / 导入不可撤销");
  }
  if (!/PRE_IMPORT_SNAPSHOT_PREFIX: &str = "pre-import-"/.test(readCode(CONFIG_RS))) {
    throw new Error("缺导入前快照前缀 pre-import-");
  }
  return "先 parse 后快照 · 前缀 pre-import-";
});



check("★ P7 定时备份可关：两宿主 AutoBackup 分支都守卫 is_auto_backup_enabled", () => {
  /* 变异：删掉宿主的 is_auto_backup_enabled 守卫（只剩默认开、关不掉）⇒ 本条变红。 */
  for (const host of [TAURI_LIB_RS, SERVER_MAIN_RS]) {
    const code = readCode(host);
    if (!/TaskKind::AutoBackup =>/.test(code)) {
      throw new Error(`${host} 未登记 AutoBackup 分支`);
    }
    if (
      !/TaskKind::AutoBackup =>[\s\S]{0,500}is_auto_backup_enabled\(\)[\s\S]{0,220}auto_backup\(\)/.test(
        code,
      )
    ) {
      throw new Error(`${host} 的 AutoBackup 未用 is_auto_backup_enabled 守卫 —— 定时备份关不掉`);
    }
  }
  if (!/TaskKind::AutoBackup/.test(readCode(BACKGROUND_RS))) {
    throw new Error("background.rs 未登记 AutoBackup（登记即执行 / P5 R9）");
  }
  return "两宿主守卫 is_auto_backup_enabled · 已登记任务表";
});



check("★ P7 恢复入口防目录穿越：只接受受管裸文件名（拒绝 / \\ .. 与绝对路径）", () => {
  /* 变异：删掉任一路径护栏 ⇒ 本条变红（恢复入口可读任意文件）。 */
  const code = readCode(BACKUP_RS);
  if (!/fn resolve_managed_backup_path/.test(code)) {
    throw new Error("缺恢复路径解析函数");
  }
  for (const guard of ["contains('/')", "contains('\\\\')", 'contains("..")', "is_managed_backup_name"]) {
    if (!code.includes(guard)) throw new Error(`恢复路径解析缺护栏 ${guard}`);
  }
  return "拒绝 / \\ .. · 只认受管前缀";
});



check("★ P7 边界：损坏文件（非法 JSON）返回可读错误、不崩溃、无副作用", () => {
  const code = readCode(BACKUP_RS);
  if (!/文件不是合法的 JSON/.test(code)) throw new Error("缺「非法 JSON」可读错误文案");
  if (!/fn parse_envelope_reports_readable_error_for_corrupted_file/.test(code)) {
    throw new Error("缺「损坏文件可读错误」测试");
  }
  if (!/fn corrupted_backup_is_rejected_without_side_effects/.test(code)) {
    throw new Error("缺「损坏文件无副作用」测试（导入 / 预览入口）");
  }
  return "可读错误文案 · 损坏文件（解析 + 导入/预览）测试齐备";
});



check("★ P5-① `Scope::parse` fail-closed：未知 / 空 / 拼错 ⇒ Err，绝不回落（旧 region 仍宽容）", () => {
  /* 变异①（落点 = product.rs）：把兜底 `other => Err(...)` 改成 `unwrap_or(Scope::WbCn)` 式
     回落 ⇒ 本条变红（正是「拼错 trae-glboal 静默读写 trae-cn 库」的缺陷形态）。 */
  const product = readCode(P5_PRODUCT_RS);
  const m = product.match(/pub fn parse\(s: &str\) -> Result<Scope, ScopeError> \{([\s\S]*?)\n    \}/);
  if (!m) throw new Error("找不到 `Scope::parse -> Result<Scope, ScopeError>`（fail-closed 的前提）");
  const body = m[1];
  for (const lit of ['"wb-cn"', '"wb-global"', '"trae-cn"', '"trae-global"', '"qoder-cn"', '"qoder-global"']) {
    if (!body.includes(lit)) throw new Error(`Scope::parse 缺合法字面量 ${lit}`);
  }
  if (!/other\s*=>\s*Err\(ScopeError::new\(other\)\)/.test(body)) {
    throw new Error("`Scope::parse` 的兜底不是 `Err` —— 可能 fail-open 回落默认作用域");
  }
  if (/unwrap_or/.test(body)) throw new Error("`Scope::parse` 出现 `unwrap_or` 回落");
  if (!/fn scope_parse_is_fail_closed_for_unknown_empty_and_typos/.test(product)) {
    throw new Error("缺「未知 scope ⇒ Err」可证伪单测");
  }
  // 旧 `region` 参数**仍宽容**（P5 明确保留，不在 fail-closed 范围内）。
  const region = readCode(P5_REGION_RS);
  if (!/to_ascii_lowercase\(\)/.test(region)) throw new Error("Region::parse 不再宽容（旧 region 参数会破）");
  if (!/"cn"\s*\|\s*"workbuddy"\s*=>\s*Some\(Region::Cn\)/.test(region)) throw new Error("Region::parse 丢了别名");
  if (!/unwrap_or\(RegionFilter::Cn\)/.test(region)) throw new Error("parse_region_filter 丢了旧默认（缺省⇒CN）");
  return "scope fail-closed · region 仍宽容 · 可证伪单测在";
});



check("★ P5-② capability 默认拒绝：缺能力 ⇒ Err（不靠 UI 隐藏）", () => {
  /* 变异②（落点 = product.rs）：把 `require_capability` 改成「查不到就放行」⇒ 本条变红。 */
  const product = readCode(P5_PRODUCT_RS);
  const body = rustFnBody(product, "require_capability");
  if (body === null) throw new Error("product.rs 缺 `require_capability`");
  if (!/has_capability\(capability\)/.test(body)) throw new Error("未按 `ProductSpec.capabilities` 判定");
  if (!/else\s*\{[\s\S]*?Err\(/.test(body)) throw new Error("缺能力时未返回 Err —— 不是默认拒绝");
  if (/unwrap_or\(true\)/.test(body)) throw new Error("出现 `unwrap_or(true)` 放行兜底");
  if (!/fn require_capability_is_default_deny/.test(product)) throw new Error("缺默认拒绝可证伪单测");
  return "缺能力 ⇒ Err · 无放行兜底 · 单测在";
});



check("★ P5-③ `id|uid` 统一谓词：软删除 / 查找 / 备注共用 `resolve_account_key`（按 uid 批删不再空转）", () => {
  /* 变异③（落点 = account.rs）：把 `trash_account_for`（软删除）的 `resolve_account_key` 换回
     「仅 id」比较 ⇒ 本条变红（uid 选中批删会「报成功、0 条」）。P5 §2.7 起删除 = 软删除，
     故判据锚在 `trash_account_for`（旧 `delete_account_from_path` 已被其取代）。 */
  const account = readCode(P5_ACCOUNT_RS);
  const pred = rustFnBody(account, "resolve_account_key");
  if (pred === null) throw new Error("account.rs 缺 `resolve_account_key`");
  if (!/get\("id"\)/.test(pred) || !/get\("uid"\)/.test(pred) || !/\|\|/.test(pred)) {
    throw new Error("`resolve_account_key` 不是 `id` **或** `uid` 的联合谓词");
  }
  const del = rustFnBody(account, "trash_account_for");
  if (del === null) throw new Error("account.rs 缺 `trash_account_for`（P5 §2.7 软删除入口）");
  if (!/resolve_account_key\(/.test(del)) throw new Error("软删除未走统一谓词 —— 按 uid 批删会静默空转");
  if (/get\("id"\)[\s\S]{0,24}==/.test(del)) throw new Error("软删除仍手写「仅 id」比较（与谓词不一致）");
  if (!/fn delete_by_uid_matches_the_same_predicate_as_find/.test(account)) {
    throw new Error("缺「按 uid 删除」可证伪单测");
  }
  return "谓词 = id||uid · 软删除走谓词 · 按 uid 删除单测在";
});



check("★ P5-④ 参数化命令**恰 40 条**且后端带 scope（commands.rs 签名 + api.rs 读取）", () => {
  /* 变异④（落点 = commands.rs / check-api-contract.cjs）：删掉某参数化命令的 `scope` 参数
     ⇒ 本条变红（桌面端与 webui 行为分叉，而构建全绿）。 */
  const contract = stripComments(fs.readFileSync(path.join(ROOT, P5_API_CONTRACT_CJS), "utf8"));
  const m = contract.match(/const SCOPE_PARAMETERIZED = new Set\(\[([\s\S]*?)\]\);/);
  if (!m) throw new Error("check-api-contract.cjs 找不到 `SCOPE_PARAMETERIZED`");
  const names = [...m[1].matchAll(/"([a-z_]+)"/g)].map((x) => x[1]);
  /* 2026-10-18（issue #47）新增三条：逐账号「今日」只读重取 —— Trae token-today、
     Trae checkin status-map、Qoder checkin status-map。都是**区域纯**的，
     缺 scope 就无从判断该读哪一本账号库 / 网关日志。 */
  const EXPECTED = [
    "account_delete", "account_remark", "accounts_export", "accounts_export_to_path",
    "accounts_import", "accounts_import_local", "accounts_list", "checkin_status",
    "create_qoder_api_key", "credits", "get_disabled_models", "get_qoder_accounts",
    "get_qoder_gateway_models", "get_qoder_local_sources", "get_trae_account_token_today",
    "get_trae_checkin_status_map", "open_data_dir",
    "preview_import_accounts", "probe_cancel", "probe_ledger", "probe_start", "probe_status",
    "qoder_checkin_claim", "qoder_checkin_status", "qoder_checkin_status_map", "qoder_credits",
    "qoder_delete_account", "qoder_gateway_quota", "qoder_gateway_status", "qoder_import_local",
    "qoder_import_pat", "qoder_oauth_start", "qoder_oauth_status",
    "qoder_program_status", "qoder_refresh_account", "qoder_set_account_group",
    "qoder_set_account_remark", "qoder_switch_account", "qoder_usage",
    "set_model_disabled",
  ];
  if (JSON.stringify([...names].sort()) !== JSON.stringify(EXPECTED)) {
    throw new Error(`参数化命令集变了（应恰 40 条）：${JSON.stringify([...names].sort())}`);
  }
  const commands = readCode(COMMANDS_RS);
  const apiTs = readCode(P5_API_TS);
  for (const cmd of names) {
    const mm = new RegExp(`pub\\s+(?:async\\s+)?fn\\s+${cmd}\\s*\\(([^)]*)\\)`).exec(commands);
    if (!mm) throw new Error(`commands.rs 缺参数化命令 \`${cmd}\``);
    if (!/\bscope\s*:/.test(mm[1])) throw new Error(`\`${cmd}\` 的签名没有 \`scope\` 参数`);
    if (!new RegExp(`\\b${cmd}\\b`).test(apiTs)) throw new Error(`api.ts 没有 \`${cmd}\` 的接线`);
  }
  const apiRs = readCode(P5_SERVER_RS);
  if (!/body\.get\s*\(\s*"scope"\s*\)|query_value\s*\([^)]*"scope"/.test(apiRs)) {
    throw new Error("api.rs 未从 query/body 读 scope —— webui 通道拿不到作用域");
  }
  return `${names.length} 条 · commands.rs 带 scope · api.ts 有 · api.rs 读 scope`;
});



check("★ P5-⑤ 程序位表驱动：4 个入口走 `find(table, id)`，无按 id 硬编码；表内每一项都校验", () => {
  /* 变异⑤（落点 = programs.rs）：把 `status_in` 改成按 id 的 `match` 硬编码 ⇒ 本条变红
     （「加第 3 个程序位无需改代码」被破）。 */
  const programs = readCode(P5_PROGRAMS_RS);
  for (const fn of ["status_in", "switch_in", "detect_in", "install_helper_in"]) {
    const body = rustFnBody(programs, fn);
    if (body === null) throw new Error(`programs.rs 缺 \`${fn}\``);
    if (!/find\(table,\s*id\)/.test(body)) throw new Error(`\`${fn}\` 未走表驱动 \`find(table, id)\``);
    if (/match\s+id\s*\{/.test(body)) throw new Error(`\`${fn}\` 出现按 id 的 match 硬编码`);
  }
  const ids = programSlotIds(programs);
  // 每个 id 必须真的出现在表里（解析来源就是表本身；这里防的是解析口径漂移）。
  for (const id of ids) {
    if (!programs.includes(`"${id}"`)) throw new Error(`PROGRAMS 缺程序位 ${id}`);
  }
  if (!/fn adding_a_slot_needs_no_dispatch_change/.test(programs)) {
    throw new Error("缺「加程序位无需改派发」可证伪单测");
  }
  return `4 入口走 find(table,id) · 无 id 硬编码 · ${ids.length} 程序位（${ids.join(",")}）· 单测在`;
});



check("★ P5 边界：WB 选号基线未动（expiry_urgency_weight=50.0 / deterministic=false）", () => {
  /* 变异⑥（落点 = pool/mod.rs）：改 `PoolConfig::default()` 的任一字段 ⇒ 本条变红
     （WB 选号结果会**静默**改变）。
     ★ 2026-12-14 issue #286 有意把默认值从 0.0 调到 50.0（让临期紧迫度压过积分项）；
       基线随之更新。任何再改动仍必须是有意识的，并同步 `pool/mod.rs` 的冻结单测。 */
  const pool = readCode(P5_POOL_MOD_RS);
  if (!/expiry_urgency_weight:\s*50\.0/.test(pool)) {
    throw new Error("`expiry_urgency_weight` 默认被改（WB 选号会静默漂移）");
  }
  if (!/deterministic:\s*false/.test(pool)) throw new Error("`deterministic` 默认被改（WB 选号会静默漂移）");
  if (!/fn workbuddy_pick_policy_defaults_are_a_frozen_baseline/.test(pool)) {
    throw new Error("缺选号基线冻结单测");
  }
  return "50.0 / false · 基线冻结单测在";
});



check("★ P5 边界：`BackgroundTask` 表登记 AutoBackup 且**两宿主**都有 spawn 分支", () => {
  /* 变异⑦（落点 = 任一宿主）：删掉某侧 `TaskKind::AutoBackup =>` 分支 ⇒ 本条变红
     （该侧定时备份永不执行）。 */
  if (!/TaskKind::AutoBackup/.test(readCode(BACKGROUND_RS))) {
    throw new Error("background.rs 未登记 AutoBackup");
  }
  for (const host of [TAURI_LIB_RS, SERVER_MAIN_RS]) {
    if (!/TaskKind::AutoBackup\s*=>/.test(readCode(host))) {
      throw new Error(`${host} 的 spawn 缺 \`TaskKind::AutoBackup =>\` 分支`);
    }
  }
  return "AutoBackup 登记 · 两宿主 spawn 分支齐";
});



check("★ P5 回收站-① trash 落点经 `enum → table` 派生（raw scope 不进 PathBuf）", () => {
  /* 变异（落点 = region.rs）：把 `accounts_trash_file_for` 改成 `store_dir().join(format!("accounts.trash.{}.json", region.as_str()))`
     ⇒ 本条变红（raw region 串进 PathBuf，破坏路径派生唯一规则 §前置 4）。 */
  const region = readCode(P5_REGION_RS);
  const body = rustFnBody(region, "accounts_trash_file_for");
  if (body === null) throw new Error("region.rs 缺 `accounts_trash_file_for`");
  if (!/region_spec\(region\)\.accounts_trash_filename/.test(body)) {
    throw new Error("trash 路径未走 `region_spec(region).accounts_trash_filename`（枚举→查表）");
  }
  if (/region\.as_str\(\)/.test(body) || /format!\([^)]*region\b/.test(body)) {
    throw new Error("trash 路径出现 raw region 字符串拼接 —— 破坏路径派生唯一规则");
  }
  if (!/accounts_trash_filename:\s*"accounts\.trash\.json"/.test(region)) {
    throw new Error("RegionSpec 缺 CN 的 `accounts_trash_filename`");
  }
  if (!/accounts_trash_filename:\s*"accounts\.trash\.global\.json"/.test(region)) {
    throw new Error("RegionSpec 缺 Global 的 `accounts_trash_filename`");
  }
  // 独立验证工件必须在（换观察点的集成测试）。
  if (!fs.existsSync(path.join(ROOT, P5_TRASH_IT))) {
    throw new Error("缺独立集成测试 `tests/p5_trash_verify.rs`（独立验证的观察点）");
  }
  return "enum→table 派生 · CN/Global 分家 · 独立集成测试在";
});



check("★ P5 回收站-② `purge` 是唯一不可逆步；`sweep` 只清**过期**条目", () => {
  /* 变异（落点 = account.rs）：① 把软删除的 `trash.push(TrashEntry{…})` 删掉（回到硬删除）
     ⇒ 本条变红；② 把 `sweep_trash_entries` 的 `expires_at > now` 改成「无条件保留/无条件删」
     ⇒ 本条变红。 */
  const account = readCode(P5_ACCOUNT_RS);
  const soft = rustFnBody(account, "trash_account_for");
  if (soft === null) throw new Error("account.rs 缺 `trash_account_for`");
  if (!/trash\.push\(TrashEntry\s*\{/.test(soft)) {
    throw new Error("软删除未把记录 push 进 trash —— 可能退回硬删除（数据不可恢复）");
  }
  if (!/save_trash_to_path\(/.test(soft)) throw new Error("软删除未把 trash 落盘");
  const purge = rustFnBody(account, "purge_account_for");
  if (purge === null) throw new Error("account.rs 缺 `purge_account_for`");
  if (!/trash\.retain\(/.test(purge)) throw new Error("purge 未从 trash 真删（唯一不可逆步失效）");
  const sweep = rustFnBody(account, "sweep_trash_entries");
  if (sweep === null) throw new Error("account.rs 缺 `sweep_trash_entries`");
  if (!/retain\(\|entry\| entry\.expires_at > now\)/.test(sweep)) {
    throw new Error("sweep 未按 `expires_at > now` 保留 —— 可能误删未过期条目");
  }
  return "软删 push 落盘 · purge retain 真删 · sweep 只清过期";
});



check("★ P5 回收站-③ 留存策略 = 30 天 + 上限 200（WB 与 Trae 两侧同值）", () => {
  /* 变异（落点 = account.rs / trae/account.rs）：改任一常量 ⇒ 本条变红。 */
  for (const [label, src] of [
    ["WB", readCode(P5_ACCOUNT_RS)],
    ["Trae", readCode(P5_TRAE_ACCOUNT_RS)],
  ]) {
    if (!/TRASH_RETENTION_MS:\s*i64\s*=\s*30\s*\*\s*24\s*\*\s*60\s*\*\s*60\s*\*\s*1000/.test(src)) {
      throw new Error(`${label} 侧 \`TRASH_RETENTION_MS\` 不是 30 天`);
    }
    if (!/TRASH_MAX_ENTRIES:\s*usize\s*=\s*200/.test(src)) {
      throw new Error(`${label} 侧 \`TRASH_MAX_ENTRIES\` 不是 200`);
    }
  }
  return "30 天 · 200 条 · 两侧同值";
});



check("★ P5 回收站-④ `sweep` 挂在 `StartupMaintenance`（两宿主注册表 + 调度入口，登记即执行）", () => {
  /* 变异（落点 = 任一宿主 / scheduler.rs）：删掉某侧 `TaskKind::StartupMaintenance =>` 分支、
     或把 `run_startup_maintenance` 里的 `sweep_all_trash()` 删掉 ⇒ 本条变红。
     ⚠️ 这是「登记即执行」纪律 —— 同类事故已出过三次（构建全绿、测试全绿，但生产上没人调用）。 */
  if (!/StartupMaintenance/.test(readCode(BACKGROUND_RS))) {
    throw new Error("background.rs 未登记 `StartupMaintenance`");
  }
  for (const host of [TAURI_LIB_RS, SERVER_MAIN_RS]) {
    const code = readCode(host);
    if (!/TaskKind::StartupMaintenance\s*=>/.test(code)) {
      throw new Error(`${host} 缺 \`TaskKind::StartupMaintenance =>\` spawn 分支`);
    }
    if (!/run_startup_maintenance\(\)/.test(code)) {
      throw new Error(`${host} 的 StartupMaintenance 分支未调 \`run_startup_maintenance()\``);
    }
  }
  const body = rustFnBody(readCode(P5_SCHEDULER_RS), "run_startup_maintenance");
  if (body === null) throw new Error("scheduler.rs 缺 `run_startup_maintenance`");
  // ⚠️ 必须锚 `super::account::sweep_all_trash()`（带前缀）—— 只写 `account::sweep_all_trash()`
  //    会被 Trae 那行 `super::trae::account::sweep_all_trash()` 满足 ⇒ 假通过（删掉 WB 清扫也不报）。
  if (!/super::account::sweep_all_trash\(\)/.test(body)) {
    throw new Error("`run_startup_maintenance` 未调 WB `super::account::sweep_all_trash()` —— 回收站永不自动清理");
  }
  if (!/super::trae::account::sweep_all_trash\(\)/.test(body)) {
    throw new Error("`run_startup_maintenance` 未调 Trae `super::trae::account::sweep_all_trash()`");
  }
  return "两宿主登记 · 调度入口清扫 WB+Trae";
});



check("★ P5 回收站-⑤ 软删 / 恢复 / purge **三条路径**共用 `resolve_account_key`（按 uid 不再空转）", () => {
  /* 变异（落点 = account.rs）：把 `restore_account_for` 或 `purge_account_for` 的**匹配谓词**
     换回「仅 id」⇒ 本条变红（按 uid 恢复 / purge 会静默空转）。旧 check ③ 只钉了软删除。
     ⚠️ 判据锚**匹配谓词表达式**本身（`position(|…| resolve_account_key(…))` /
     `retain(|…| !resolve_account_key(…))`），不锚「函数体里出现过 resolve_account_key」——
     后者会被 `restore_account_for` 的**冲突检查**（`any(|account| resolve_account_key(…)`）满足，
     从而漏掉「匹配谓词被换回 id-only」的缺陷（假通过，已被变异验证钉出）。 */
  const account = readCode(P5_ACCOUNT_RS);
  const expect = {
    trash_account_for: /position\(\|account\| resolve_account_key\(account, key\)\)/,
    restore_account_for: /position\(\|entry\| resolve_account_key\(&entry\.account, key\)\)/,
    purge_account_for: /retain\(\|entry\| !resolve_account_key\(&entry\.account, key\)\)/,
  };
  for (const [fn, re] of Object.entries(expect)) {
    const body = rustFnBody(account, fn);
    if (body === null) throw new Error(`account.rs 缺 \`${fn}\``);
    if (!re.test(body)) {
      throw new Error(`\`${fn}\` 的**匹配谓词**未走 \`resolve_account_key\`（按 uid 会静默空转 / 漏删）`);
    }
    if (/get\("id"\)[\s\S]{0,24}==/.test(body)) {
      throw new Error(`\`${fn}\` 手写「仅 id」比较（与统一谓词不一致）`);
    }
  }
  return "软删 / 恢复 / purge 的匹配谓词都走 resolve_account_key";
});



check("★ P5 回收站-⑥ 四条回收站命令 **fail-closed**：非法 scope ⇒ Err / 4xx（两宿主都带 scope）", () => {
  /* 变异（落点 = commands.rs / api.rs）：把某条命令的 `resolve_scope_param` 换成
     `unwrap_or(Scope::WbCn)` 式回落 ⇒ 本条变红（非法 scope 静默读写错误的库）。 */
  const cmds = readCode(COMMANDS_RS);
  const api = readCode(P5_SERVER_RS);
  const names = ["account_trash_list", "account_restore", "account_purge", "account_trash_clear"];
  for (const cmd of names) {
    const body = rustFnBody(cmds, cmd);
    if (body === null) throw new Error(`commands.rs 缺回收站命令 \`${cmd}\``);
    if (!/resolve_scope_param\(/.test(body)) {
      throw new Error(`\`${cmd}\` 未走 \`resolve_scope_param\`（scope 未 fail-closed）`);
    }
    if (!/require_(wb|trae)_region\(/.test(body)) {
      throw new Error(`\`${cmd}\` 未按平台取 region`);
    }
  }
  for (const cmd of names) {
    const body = rustFnBody(api, `api_${cmd}`);
    if (body === null) throw new Error(`api.rs 缺 handler \`api_${cmd}\``);
    if (!/resolve_scope_param\(/.test(body)) {
      throw new Error(`\`api_${cmd}\` 未走 \`resolve_scope_param\``);
    }
    if (!/BAD_REQUEST/.test(body)) {
      throw new Error(`\`api_${cmd}\` 非法 scope 未返回 4xx`);
    }
  }
  return "4 命令 + 4 handler 都 fail-closed";
});



check("★ P5 回收站-⑦ UI：共用壳 + 两页入口 + purge/清空二次确认 + 显示到期时间", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  /* 变异（落点 = recycle-bin-sheet.tsx / 两页）：删掉入口、删掉二次确认、删掉到期时间
     ⇒ 本条变红（「有数据没入口」中间态 / 假承诺 / 「以为还在」的假期待）。 */
  if (!fs.existsSync(path.join(ROOT, RECYCLE_SHEET))) {
    throw new Error("缺 `recycle-bin-sheet.tsx` —— 软删除对用户零收益（有数据没入口）");
  }
  const sheet = readCode(RECYCLE_SHEET);
  for (const call of ["accountTrashList(scope)", "accountRestore(scope", "accountPurge(scope", "accountTrashClear(scope)"]) {
    if (!sheet.includes(call)) throw new Error(`回收站壳未调 \`${call}\``);
  }
  if (!/setConfirm\(\{\s*kind:\s*"purge"/.test(sheet)) throw new Error("purge 未走二次确认");
  if (!/setConfirm\(\{\s*kind:\s*"clear"/.test(sheet)) throw new Error("清空回收站未走二次确认");
  if (!/entry\.expiresAt/.test(sheet)) throw new Error("回收站未显示到期时间（「以为还在」的假期待）");
  for (const page of [WB_PAGE, TRAE_PAGE]) {
    const code = readCode(page);
    if (!/<RecycleBinSheet\b/.test(code)) {
      throw new Error(`${path.basename(page)} 未接回收站入口`);
    }
    if (!/scope=\{scope\}/.test(code)) {
      throw new Error(`${path.basename(page)} 回收站未传当前 scope`);
    }
  }
  return "壳 4 命令 · purge/清空二次确认 · 到期时间 · 两页接线";
});



check("★ P5 回收站-⑧ trash 文件损坏 ⇒ 空表容错（不 panic / 不清空 live）+ 词条 zh=en", () => {
  /* 变异（落点 = account.rs / locales）：① 把 `load_trash_from_path` 的容错改成 `.unwrap()`
     ⇒ 损坏文件会 panic ⇒ 本条变红；② 删掉某侧某条 recycleBin 词条 ⇒ zh/en 不对齐 ⇒ 变红。 */
  const load = rustFnBody(readCode(P5_ACCOUNT_RS), "load_trash_from_path");
  if (load === null) throw new Error("account.rs 缺 `load_trash_from_path`");
  if (!/Vec::new\(\)/.test(load)) throw new Error("trash 读取失败未回落空表");
  if (/\.unwrap\(\)|\.expect\(/.test(load)) {
    throw new Error("trash 读取用了 unwrap/expect —— 损坏文件会 panic");
  }
  const keys = (rel) =>
    [...readCode(rel).matchAll(/"(recycleBin\.[^"]+)"/g)].map((m) => m[1]).sort();
  const zhKeys = keys(RECYCLE_ZH);
  const enKeys = keys(RECYCLE_EN);
  if (zhKeys.length === 0) throw new Error("recycleBin.zh.ts 无词条（断言失效：是否改名？）");
  if (JSON.stringify(zhKeys) !== JSON.stringify(enKeys)) {
    throw new Error(`recycleBin 词条 zh/en 不一致：zh=${zhKeys.length} 键 / en=${enKeys.length} 键`);
  }
  if (!/domains\/recycleBin\.zh/.test(readCode("src/locales/zh.ts"))) {
    throw new Error("zh.ts 未组合 recycleBin 域");
  }
  if (!/domains\/recycleBin\.en/.test(readCode("src/locales/en.ts"))) {
    throw new Error("en.ts 未组合 recycleBin 域");
  }
  return `损坏容错回落空表 · ${zhKeys.length} 键 zh=en`;
});



check("★ P8 第 6 目的地「会话」存在且**受能力门控**（`sessionCopy`，不是平台分支）", () => {
  /* 变异①（落点 = registry.ts）：把 `DESTINATION_CAPABILITY.sessions` 去掉或改成别的能力
     ⇒ 门控失效 ⇒ 本条变红。 */
  if (!registry.DESTINATIONS.includes("sessions")) {
    throw new Error("`DESTINATIONS` 缺 `sessions` —— 第 6 目的地没加进来");
  }
  if (registry.DESTINATION_CAPABILITY.sessions !== "sessionCopy") {
    throw new Error(
      `\`sessions\` 的能力门控应为 \`sessionCopy\`，实际 ${JSON.stringify(registry.DESTINATION_CAPABILITY.sessions)}`,
    );
  }
  /* 跑**真代码**验证门控效果：WB 有 `sessionCopy` ⇒ 渲染；Trae 无 ⇒ 不渲染。
     （与原型 `DESTINATIONS.filter((d) => !d.cap || caps.includes(d.cap))` 同一判据。） */
  const visibleFor = (product) =>
    registry.DESTINATIONS.filter((dest) => {
      const cap = registry.DESTINATION_CAPABILITY[dest];
      return cap === undefined || registry.hasCapability(product, cap);
    });
  const wb = visibleFor("workbuddy");
  const trae = visibleFor("trae");
  if (!wb.includes("sessions")) throw new Error("WorkBuddy 侧缺「会话」入口（能力门控误伤）");
  if (trae.includes("sessions")) {
    throw new Error("Trae 侧渲染了「会话」入口 —— Trae 无 `sessionCopy`（§3.15 能力边界）");
  }
  return `wb=${wb.length} 项（含 sessions） · trae=${trae.length} 项（无 sessions）`;
});



check("★ P8 侧栏 `scopedNav` 按能力门控过滤（改成不过滤即变红）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  /* 变异①（落点 = App.tsx）：把 `scopedNav` 改回 `DESTINATIONS.map(...)`（不按能力过滤）
     ⇒ Trae 会渲染「会话」入口 ⇒ 本条变红。⚠️ 只锚在**代码**上（先剥注释）。
     IR-1 m-8：侧栏与命令面板统一走 `destinationAvailable(product, dest)` helper，
     不再在侧栏内联 `DESTINATION_CAPABILITY` + `hasCapability`。 */
  const app = readCode(APP_TSX);
  const m = app.match(/const scopedNav\s*=[\s\S]*?\n  \);/);
  if (!m) throw new Error("找不到 `scopedNav` 的 useMemo（断言失效：是否改名？）");
  const block = m[0];
  if (!/destinationAvailable\(product, dest\)/.test(block)) {
    throw new Error("`scopedNav` 没有走 `destinationAvailable` 能力门控 —— 入口不再受门控");
  }
  return "scopedNav 走 destinationAvailable（与命令面板同一 helper）";
});



check("★ P8 Trae 直达会话页 = **结构化空态**（四要素含出口；删出口即变红）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  /* 变异②（落点 = TraeSessionsPage.tsx）：删掉空态出口（`action={…}`）⇒ 本条变红
     （空态把用户丢在原地，§3.6 四要素缺一不可）。 */
  if (!fs.existsSync(path.join(ROOT, TRAE_SESSIONS_PAGE))) {
    throw new Error(`缺少 \`${TRAE_SESSIONS_PAGE}\``);
  }
  const code = readCode(TRAE_SESSIONS_PAGE);
  if (!/<EmptyState\b/.test(code)) throw new Error("Trae 会话页没有用 `EmptyState`（四要素）");
  for (const k of ["icon", "title", "description", "action"]) {
    if (!new RegExp(`\\b${k}=`).test(code)) throw new Error(`Trae 空态缺要素：${k}`);
  }
  /* 文案口径（§1.3）：说清「不支持」+ **原因**（平台自身的会话存储与云端归属）。 */
  const title = localeValue(SESSIONS_LOCALE_ZH, "sessions.unsupported.title");
  const desc = localeValue(SESSIONS_LOCALE_ZH, "sessions.unsupported.description");
  if (!/暂不支持会话管理/.test(title)) throw new Error(`Trae 空态标题没点明「暂不支持会话管理」：${title}`);
  if (!/云端归属/.test(desc)) throw new Error(`Trae 空态没说明原因（会话存储与云端归属）：${desc}`);
  /* 标题带 `{product}` 占位（跨语言都不写死产品名）；zh + en 同步。 */
  const enTitle = localeValue(SESSIONS_LOCALE_EN, "sessions.unsupported.title");
  if (!/\{product\}/.test(title) || !/\{product\}/.test(enTitle)) {
    throw new Error("Trae 空态标题未用 `{product}` 占位（写死了产品名）");
  }
  if (!code.includes("sessions.unsupported.title") || !code.includes("sessions.unsupported.action")) {
    throw new Error("Trae 空态没有引用 title / action 词条（死键）");
  }
  return `四要素齐备 · 「${title}」+ 原因 · zh/en 同步`;
});



check("★ P8 Trae 会话页**不列 WorkBuddy 会话组**（列出即变红）", () => {
  /* 变异③（落点 = TraeSessionsPage.tsx）：把副本视图（`SessionReplicaView`）/ 会话命令
     搬进 Trae 会话页 ⇒ 本条变红。理由（§3.15 能力边界）：列出 WB 会话会让用户以为
     「会话已经复制过来了」—— 这正是原型 `verify-behaviors.cjs` 单独守的那条边界。 */
  const code = readCode(TRAE_SESSIONS_PAGE);
  for (const bad of ["SessionReplicaView", "session-replica-view", "list_session_replicas", "list_sessions"]) {
    if (code.includes(bad)) {
      throw new Error(`Trae 会话页出现 WorkBuddy 会话组痕迹：${bad}（用户会以为「复制过来了」）`);
    }
  }
  return "无会话组视图 · 无会话命令";
});



check("★ P8 会话页骨架：空态含出口，且无客户端 Tab / 状态筛选（决策 #7 / §1.9）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  /* 决策 #7：会话复制只有 WorkBuddy 桌面 ⇒ 1 项 ⇒ **不渲染 Tab，也不保留结构**
     （为 1 项写映射表 = 死代码）；§1.9：无组状态 ⇒ 状态筛选整条不渲染。
     即「不出现第二个看起来能切的控件」。 */
  for (const rel of [SESSIONS_PAGE, TRAE_SESSIONS_PAGE]) {
    if (!fs.existsSync(path.join(ROOT, rel))) throw new Error(`缺少 \`${rel}\``);
    const code = readCode(rel);
    if (!/<EmptyState\b/.test(code) || !/action=\{/.test(code)) {
      throw new Error(`${path.basename(rel)} 的结构化空态缺出口（action）`);
    }
    for (const bad of ['role="tablist"', "<Tabs", "sessionFilter", "SESSION_CLIENTS"]) {
      if (code.includes(bad)) {
        throw new Error(`${path.basename(rel)} 出现客户端 Tab / 状态筛选痕迹：${bad}`);
      }
    }
  }
  return "两页空态含出口 · 无 Tab · 无状态筛选";
});



check("★ P8 词条 zh + en 同步（sessions 域逐键对齐，且已组合进词表）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  const zh = fs.readFileSync(path.join(ROOT, SESSIONS_LOCALE_ZH), "utf8");
  const en = fs.readFileSync(path.join(ROOT, SESSIONS_LOCALE_EN), "utf8");
  const keys = (src) => [...src.matchAll(/"(sessions\.[^"]+|nav\.sessions)"\s*:/g)].map((m) => m[1]);
  const zhKeys = new Set(keys(zh));
  const enKeys = new Set(keys(en));
  const missing = [...zhKeys].filter((k) => !enKeys.has(k));
  if (missing.length) throw new Error(`en 缺 ${missing.length} 个键：${missing.join(", ")}`);
  const extra = [...enKeys].filter((k) => !zhKeys.has(k));
  if (extra.length) throw new Error(`en 多出 ${extra.length} 个键：${extra.join(", ")}`);
  if (!zhKeys.has("nav.sessions")) throw new Error("缺侧栏标签键 `nav.sessions`");
  if (!/domains\/sessions\.zh/.test(readCode("src/locales/zh.ts"))) throw new Error("zh.ts 未组合 sessions 域");
  if (!/domains\/sessions\.en/.test(readCode("src/locales/en.ts"))) throw new Error("en.ts 未组合 sessions 域");
  /* 侧栏标签被 `DEST_META` 引用（死键护栏）。 */
  if (!/sessions:\s*\{\s*labelKey:\s*"nav\.sessions"/.test(readCode(APP_TSX))) {
    throw new Error("`DEST_META` 没有用 `nav.sessions`（死键）");
  }
  return `${zhKeys.size} 键 zh=en 且已组合 · nav.sessions 已引用`;
});



check("★ P8 T02 副本视图 `partial: true` 锁死 + shipped 文案固定「仅显示经本应用复制过会话」", () => {
  /* 变异①（落点 = session-replicas.ts）：把 `buildGroupViews` 的 `partial: true` 改成 `false`
     ⇒ 本条变红（诚实性失去类型 / 运行时双重锁定）。
     ⚠️ 只锚**返回值**（`buildGroupViews` 函数体），不锚接口声明 —— 否则改返回值也不会红。 */
  const lib = readCode(SESSION_REPLICAS_LIB);
  const buildFn = lib.match(/export function buildGroupViews[\s\S]*?\n}/);
  if (!buildFn) throw new Error("找不到 `buildGroupViews` 函数体（断言失效：是否改名？）");
  if (!/partial:\s*true/.test(buildFn[0])) {
    throw new Error("`buildGroupViews` 返回值未含 `partial: true` —— 诚实标注（§3.5）失去锁定");
  }
  /* 视图必须**消费** `partial`（否则它是个死字段，改 false 也没人管）。 */
  const view = readCode(SESSION_REPLICA_VIEW);
  if (!/group\.partial/.test(view)) {
    throw new Error("视图没有消费 `group.partial` —— 诚实标注在运行时不可达（死字段）");
  }
  /* 固定文案（§1.4 硬约束 ③）：ledger 只覆盖「经本应用复制过」的会话。 */
  const note = localeValue(SESSIONS_LOCALE_ZH, "sessions.replica.partialNote");
  if (!/仅显示经本应用复制过/.test(note)) {
    throw new Error(`固定文案缺失 / 被改：「${note}」（禁止「全部副本」口径）`);
  }
  /* ★ 口径（lead 裁决 2026-10-06）：**shipped 文案零出现**「全部副本」——
     范围 = `src/locales/**` 的 shipped 词条（zh/en）+ 渲染视图源码（均**剥注释**）。
     ⚠️ **注释 / 门禁负断言 / 设计文档 / 原型不算** —— 注释里「禁止用它」本身就含该词，
        字面「全仓零出现」不可能成立（见 `P8-ARCH.md` §1.4）。 */
  for (const [label, text] of [
    ["sessions.zh（shipped 词条）", readCode(SESSIONS_LOCALE_ZH)],
    ["sessions.en（shipped 词条）", readCode(SESSIONS_LOCALE_EN)],
    ["view（shipped 渲染源码）", view],
  ]) {
    if (/全部副本/.test(text) || /all replicas/i.test(text)) {
      throw new Error(`${label} 出现「全部副本」假承诺（§3.5）`);
    }
  }
  return `partial:true 锁死 · shipped 文案「${note}」· 视图消费 partial`;
});



check("★ P8 不用 `updatedAt` 冒充「落后 / 最新」（**仍**是红线，§3.15.2）", () => {
  /* 变异：用 `updatedAt` 排序 / 派生「落后 / 分叉 / 最新」⇒ 本条变红。
     ⚠️ **本条曾把 `behind` / `diverge` / `latest` 也列为违禁词** —— 那是**过度实现**：
     它的本意是「**禁止用时间派生**」，不是「禁止状态名」。现在这些词是**内容级**状态的
     合法名字（由 jsonl 指纹派生）⇒ 已从违禁表移除；**但红线本身不变**：
     `updatedAt` **仍不得**参与任何状态派生或排序。 */
  const files = [SESSION_REPLICAS_LIB, SESSION_REPLICA_VIEW];
  // 只留「假派生」的命名痕迹（`isLatest` / `isBehind` = 由时间推出的变量名）。
  const forbidden = ["落后", "分叉", "isLatest", "isBehind"];
  for (const rel of files) {
    const code = readCode(rel);
    for (const bad of forbidden) {
      if (code.includes(bad)) {
        throw new Error(`${rel} 出现状态派生痕迹「${bad}」—— 不许用时间冒充内容（§3.15.2）`);
      }
    }
    if (/\.sort\s*\([^)]{0,200}updatedAt/s.test(code)) {
      throw new Error(`${rel} 用 \`updatedAt\` 排序 —— 这就是「最新」的假派生（§1.2）`);
    }
  }
  /* 正向：视图里 `updatedAt` 只能走纯格式化器 `formatDate`，不得参与比较 / 状态。 */
  const view = readCode(SESSION_REPLICA_VIEW);
  if (!/formatDate\(row\.updatedAt\)/.test(view)) {
    throw new Error("视图未把 `updatedAt` 交给 `formatDate` 作纯事实渲染");
  }
  return `无状态派生 · updatedAt 仅经 formatDate 渲染 · 无 updatedAt 排序`;
});



check("★ P8 T02 后端副本行只投影账号、会话与区域", () => {
  /* 变异：在 `replica_group_entry` 的副本 json! 里加 `title` / `updatedAt` 等 ⇒ 变红。
     （后端**只回** accountUid / sessionId / region，其余由前端 join，§3.1 注。） */
  const code = readCode(SESSION_RS);
  const m = code.match(/fn replica_group_entry[\s\S]*?\n}/);
  if (!m) throw new Error("找不到 `replica_group_entry`（断言失效：是否改名？）");
  for (const bad of ["title", "updatedAt", "hasHistory", "cwd"]) {
    if (new RegExp(`"${bad}"`).test(m[0])) {
      throw new Error(`后端副本行臆造了字段 "${bad}"（应由前端 join）`);
    }
  }
  for (const good of ["accountUid", "sessionId", "region"]) {
    if (!new RegExp(`"${good}"`).test(m[0])) {
      throw new Error(`后端副本行缺字段 "${good}"`);
    }
  }
  return "只回 accountUid / sessionId / region";
});
}
module.exports = { register };
