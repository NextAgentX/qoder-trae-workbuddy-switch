// B6 物理拆分（纯搬移，断言/执行顺序不变）：scope 注册表检查分组 10（原文件 check#262..#290）。
const S = require("./_shared.cjs");
function register() {
  const { fs, path, ts, ROOT, MULTI_FILE_SOURCES, readAggregatedSource, readMovedModuleSource, readSessionRsSource, STUBS, presetWin, loadTs, scope, registry, useScopeMod, passed, failures, check, stripComments, listSourceFiles, enclosingBraces, readCode, WB_PAGE, TRAE_PAGE, CATALOG_SOURCE, CATALOG_BAR, WB_GUIDE, TRAE_GUIDE, WB_LOCALE_ZH, TRAE_LOCALE_ZH, SHARED_LOCALE_ZH, localeValue, P10_TAURI_COMMANDS, P10_TAURI_LIB, P10_SERVER_API, P10_SERVER_MAIN, P10_CATALOG_RS, P10_CATALOG_PROBE_RS, P10_TRAE_MODEL_LIST, P10_CATALOG_SOURCE, p10StubT, typesMod, MODEL_TABLE, WB_MODEL_LIST, TRAE_MODEL_LIST, SHARED_LOCALE_EN, GW_SRC_DIR, GW_DISABLED_RS, GW_MODELS_RS, GW_CHAT_RS, GW_MESSAGES_RS, GW_TRAE_ROUTES_RS, GW_TRAE_PAYLOAD_RS, usesSharedIsDisabled, snippetsMod, echoT, SNIPPET_BASE, paletteLib, scopeShortcutsLib, paletteActionsLib, shortcutPrefLib, drawerTabLib, aggregateModeLib, firstRunLib, accountSearchLib, PALETTE_LIB, PALETTE_COMPONENT, FIRST_RUN_COMPONENT, APP_SETTINGS, APP_TSX, FOUR_SCOPES, REAL_SCOPES, TEN_SCOPES, memStorage, paletteCtx, fnBody, RECYCLE_BIN, RECYCLE_BIN_LOCALE_ZH, RECYCLE_BIN_LOCALE_EN, UNDO_TOAST, SHELL_LOCALE_ZH, SHELL_LOCALE_EN, sliceFrom, makeToastStub, loadUndoToastRuntime, undoToastHarness, COMPANION_RS, COMPANION_CAP, COMPANION_APP, COMPANION_LIB_TS, COMMANDS_RS, TAURI_CONF, MAIN_TSX, TRAY_RS, readJson, rustFnBody, COMPANION_ROW, COMPANION_UI_FORBIDDEN, COMPANION_VISIBILITY_TS, BACKUP_PREVIEW, BACKUP_SECTION, BACKUP_SUBNAV, BACKUP_SELECTION, APP_SETTINGS_SNAPSHOT, BACKUP_LOCALE_ZH, BACKUP_LOCALE_EN, BACKUP_RS, BACKUP_SECTIONS_RS, EXPORT_IMPORT_RS, CONFIG_RS, BACKGROUND_RS, TAURI_LIB_RS, SERVER_MAIN_RS, P5_PRODUCT_RS, P5_REGION_RS, P5_ACCOUNT_RS, P5_PROGRAMS_RS, P5_POOL_MOD_RS, P5_API_TS, P5_SERVER_RS, P5_API_CONTRACT_CJS, programSlotIds, P5_TRAE_ACCOUNT_RS, P5_SCHEDULER_RS, RECYCLE_SHEET, RECYCLE_ZH, RECYCLE_EN, P5_TRASH_IT, SESSIONS_PAGE, TRAE_SESSIONS_PAGE, SESSIONS_LOCALE_ZH, SESSIONS_LOCALE_EN, SESSION_REPLICAS_LIB, SESSION_REPLICA_VIEW, SESSION_RS, RESTART_CONFIRM_DIALOG, SWITCH_ACCOUNT_DIALOG, WB_ACCOUNTS_LOCALE_ZH, WB_ACCOUNTS_LOCALE_EN, SOURCE_ACCOUNT_PICKER, MIGRATION_SUMMARY, SESSION_TREE_LIB, USAGE_CHARTS, USAGE_CAPTION, USAGE_COMPONENTS, WB_LOCALE_EN, WB_OVERVIEW_ZH, usageSource, stubComponent, loadUsageComponent, collectElements } = S;


check("★ P8 同步是加法：core 只 append、绝不截断；分歧 fail-closed 不落字节", () => {
  const src = readSessionRsSource();
  const body = rustFnBody(src, "append_delta_between_files");
  if (!body) throw new Error("找不到 append_delta_between_files（结构已变，请更新本断言）");
  // ① 只能以 append 方式打开目标 —— 截断重写会**删掉目标已有内容**（用户对「同步」最大的恐惧）。
  if (!/\.append\(true\)/.test(body)) throw new Error("没有以 append(true) 打开目标");
  for (const bad of [".write(true)", "truncate(true)", "set_len("]) {
    if (body.includes(bad)) throw new Error(`出现 ${bad} —— 违反「同步是加法」（§3.15.4）`);
  }
  // ② 分歧判据必须在，且 fail-closed（返回 Err ⇒ 一个字节都不写）。
  if (!/common < shorter/.test(body)) {
    throw new Error("缺「公共前缀 < 较短一方」的分歧判据（写成「< 目标行数」会把「目标更新」误判成分歧）");
  }
  if (!/return Err\(/.test(body)) throw new Error("分歧没有 fail-closed（没有返回 Err）");
  // ③ 逻辑行切分必须在 —— 否则「目标末行缺换行」会被误判成分歧。
  if (!/fn logical_lines/.test(src)) {
    throw new Error("缺 logical_lines（末行换行差异会被误判成分歧）");
  }
  // ④ id 归一化：副本每行都带各自的 sessionId，不归一化 ⇒ 永远分歧。
  if (!/SESSION_ID_PLACEHOLDER/.test(src)) {
    throw new Error("缺 SESSION_ID_PLACEHOLDER —— 指纹/行比较会把「各自的 sessionId」算进去");
  }
  return "append(true) + 分歧 fail-closed + 逻辑行切分 + id 归一化";
});



check("★ P8 同步批量：一条失败不中止整批 + 四处接线齐备", () => {
  const src = readSessionRsSource();
  const body = rustFnBody(src, "sync_session_replicas_for");
  if (!body) throw new Error("找不到 sync_session_replicas_for（结构已变，请更新本断言）");
  // ① 失败分支必须**逐条收集**，不得 `return` / `?` 把整批带走（部分失败是 §3.6 硬要求）。
  if (!/Err\(error\) => results\.push/.test(body)) {
    throw new Error("失败分支没有逐条收集 —— 一条失败会带走整批");
  }
  if (!/ok_count \+= 1/.test(body)) throw new Error("没有成功计数");
  if (!/failCount/.test(body)) throw new Error("返回里没有 failCount（汇总条要用）");
  // ② 四处接线：ROUTES + call() / 命令本体 / generate_handler! / server 路由 + 处理器。
  const api = readCode("src/lib/api.ts");
  if (!/sync_session_replicas: \{ method: "POST"/.test(api)) throw new Error("api.ts 缺 ROUTES 条目");
  if (!/call\("sync_session_replicas"/.test(api)) throw new Error("api.ts 缺 call() 出口");
  const commands = readCode("src-tauri/src/commands.rs");
  if (!/pub async fn sync_session_replicas/.test(commands)) {
    throw new Error("commands.rs 缺命令本体");
  }
  const lib = readCode("src-tauri/src/lib.rs");
  if (!/commands::sync_session_replicas/.test(lib)) {
    throw new Error("lib.rs 的 generate_handler! 未登记（构建全绿但没人调用）");
  }
  const server = readCode("crates/buddy-switch-server/src/api.rs");
  if (!/\.route\("\/api\/sessions\/sync"/.test(server)) throw new Error("server 缺 .route");
  if (!/async fn api_session_sync/.test(server)) throw new Error("server 缺处理器");
  return "逐条收集（部分失败）+ 四处接线齐备";
});



check("★ P8 分歧处理：覆盖前先备份（fail-closed）+ 四处接线 + 只在 diverge 给出口", () => {
  const src = readSessionRsSource();
  const body = rustFnBody(src, "unify_replica_between_files");
  if (!body) throw new Error("找不到 unify_replica_between_files（结构已变，请更新本断言）");
  // ① 这是**覆盖**，不是加法 —— 出现 append 就是把两种语义混了（分歧永远合不到一起）。
  if (/\.append\(true\)/.test(body)) {
    throw new Error("unify 里出现 append(true) —— 覆盖式统一被写成了追加（分歧无法合并）");
  }
  // ② 先备份、再覆盖：copy 必须早于 write，否则覆盖后无从恢复。
  const copyAt = body.indexOf("std::fs::copy");
  const writeAt = body.indexOf("std::fs::write(dst");
  if (copyAt < 0) throw new Error("缺备份（std::fs::copy）");
  if (writeAt < 0) throw new Error("缺覆盖写入（std::fs::write(dst)）");
  if (copyAt > writeAt) throw new Error("备份晚于覆盖 —— 顺序反了（覆盖后无从恢复）");
  // ③ 备份字节数要**复核**（只信 copy 的返回值不够），且失败即 fail-closed、一个字节都不覆盖。
  if (!/backed_up != original/.test(body)) {
    throw new Error("缺备份字节数复核（只信 std::fs::copy 的返回值不够）");
  }
  if (!/return Err\(/.test(body)) throw new Error("备份失败没有 fail-closed（没有 return Err）");
  // ④ 本来就一致 ⇒ 不写盘、不备份（no-op，`backup: None` 是这条分支的专属标记）。
  if (!/backup: None/.test(body)) throw new Error("缺「一致即 no-op」分支（backup: None）");
  // ⑤ 批量：一条失败不中止整批（§3.6）。
  const batch = rustFnBody(src, "unify_session_replicas_for");
  if (!batch) throw new Error("找不到 unify_session_replicas_for（结构已变，请更新本断言）");
  if (!/Err\(error\) => results\.push/.test(batch)) {
    throw new Error("失败分支没有逐条收集 —— 一条失败会带走整批");
  }
  if (!/ok_count \+= 1/.test(batch)) throw new Error("没有成功计数");
  if (!/failCount/.test(batch)) throw new Error("返回里没有 failCount（汇总条要用）");
  // ⑥ 四处接线：ROUTES + call() / 命令本体 / generate_handler! / server 路由 + 处理器。
  const api = readCode("src/lib/api.ts");
  if (!/unify_session_replicas: \{ method: "POST"/.test(api)) throw new Error("api.ts 缺 ROUTES 条目");
  if (!/call\("unify_session_replicas"/.test(api)) throw new Error("api.ts 缺 call() 出口");
  const commands = readCode("src-tauri/src/commands.rs");
  if (!/pub async fn unify_session_replicas/.test(commands)) {
    throw new Error("commands.rs 缺命令本体");
  }
  const lib = readCode("src-tauri/src/lib.rs");
  if (!/commands::unify_session_replicas/.test(lib)) {
    throw new Error("lib.rs 的 generate_handler! 未登记（构建全绿但没人调用）");
  }
  const server = readCode("crates/buddy-switch-server/src/api.rs");
  if (!/\.route\("\/api\/sessions\/unify"/.test(server)) throw new Error("server 缺 .route");
  if (!/async fn api_session_unify/.test(server)) throw new Error("server 缺处理器");
  // ⑦ 前端：只在 diverge 给出口、缺指纹不臆造数字、对话框已挂到页面。
  const replicas = readCode("src/lib/session-replicas.ts");
  if (!/group\.status !== "diverge"/.test(replicas)) {
    throw new Error("buildUnifyItems 没挡非 diverge —— 会让 latest/behind 也走覆盖");
  }
  if (!/delta === undefined \? null : delta/.test(replicas)) {
    throw new Error("lostLinesFor 缺「未知即 null」—— 会臆造一个编出来的丢失条数");
  }
  const view = readCode("src/components/sessions/session-replica-view.tsx");
  if (!/group\.status === "diverge"/.test(view)) {
    throw new Error("副本视图没有「只在分歧组给出口」的门控");
  }
  const page = readCode("src/pages/SessionsPage.tsx");
  if (!/UnifyReplicasDialog/.test(page)) throw new Error("SessionsPage 没挂载分歧处理对话框");
  const dialog = readCode("src/components/sessions/unify-replicas-dialog.tsx");
  if (!/previewSessionReplicas\(buildUnifyItems\(/.test(dialog)) {
    throw new Error("分歧对话框没有为选定副本请求服务端预览");
  }
  if (!/onConfirm\(keep, readyItems\)/.test(dialog) || !/runUnify\(items, keepSessionId\)/.test(page)) {
    throw new Error("分歧确认没有提交预览确认的任务");
  }
  return "覆盖前先备份（fail-closed）+ 部分失败 + 四处接线 + 只在 diverge 给出口";
});



check("★ 限流 S6：6020/6022 只标注保守词「排队中」，不臆造精确文案（R7）", () => {
  /* PRD R7 红线：`6020` / `6022` 的**精确语义文案待拍板前不得臆造**。
     取证（`.trellis/tasks/09-22-client-rate-limit-visibility/prd.md`「★ 6020/6022 取证」）表明
     客户端排队块文案是 `capacityQueueBlock.*`，但精确键仍在**上游**，映射**属推断**。
     ⇒ 本断言锁：① 卡片确实识别这两个码；② 只渲染保守词；③ **不许**把上游键
     或推断出的精确文案硬编码进展示层（那等于把「推断」当「事实」）。 */
  const card = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/client-limits-card.tsx"), "utf8"),
  );
  if (!/QUEUE_CODES\s*=\s*new Set\(\[6020,\s*6022\]\)/.test(card)) {
    throw new Error("限流卡片没有把 6020 / 6022 认作排队类 —— S6 展示未落地");
  }
  if (!/wbAccounts\.limits\.queued/.test(card)) {
    throw new Error("限流卡片没有渲染「排队中」标注");
  }
  // ★ 反向：展示层**不许**出现上游键 / 推断文案（把推断当事实 = 违反 R7）。
  for (const bad of ["capacityQueueBlock", "queue.waiting.title", "queue.userLimit.title"]) {
    if (card.includes(bad)) {
      throw new Error(`限流卡片出现 ${bad} —— 把「推断」的精确文案硬编码进展示层（违反 R7）`);
    }
  }
  // 双语键必须在（en 缺键会回落中文，但两套都要有才算登记）。
  for (const file of ["src/locales/domains/wbAccounts.zh.ts", "src/locales/domains/wbAccounts.en.ts"]) {
    const loc = fs.readFileSync(path.join(ROOT, file), "utf8");
    if (!loc.includes("wbAccounts.limits.queued")) throw new Error(`${file} 缺 wbAccounts.limits.queued`);
  }
  return "识别 6020/6022 + 保守词 + 展示层无臆造文案";
});



// ---------------------------------------------------------------------------
// 2026-10-10 对齐轮（ALIGN-2026-10-10 §4Q1–Q7 · 决策 D35–D41）
// ---------------------------------------------------------------------------

check("★ C1「重试失败项」是真重试，不是「重新选文件」（安全相关）", () => {
  /* 本批最典型的**假控件**：文案承诺「只重试失败项（增量）」，行为却是打开文件选择器
     整份重导（覆盖语义）—— 文案与行为相反。改法是复用同一份 `fileTextRef` 文本 +
     只把 `retryableScopes` 回传给后端。 */
  const src = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/settings/backup-section.tsx"), "utf8"),
  );
  // ① 真重试函数必须存在，且**必须**带 scope 名单参数。
  if (!/async function retryFailed\(/.test(src)) {
    throw new Error("备份导入没有 `retryFailed` —— 「重试失败项」仍是假控件");
  }
  if (!/importBackup\(text, conflict, buildSelectionState\(\), scopes\)/.test(src)) {
    throw new Error("`retryFailed` 没有把 `retryableScopes` 传给 `importBackup` —— 仍是整份重来");
  }
  // ② 重试按钮的 onClick 必须是 `retryFailed`，**不得**是 `chooseFile`。
  const button = /retryFailed[\s\S]{0,400}?<\/Button>/.exec(src);
  if (!button) throw new Error("找不到「重试失败项」按钮");
  if (/onClick=\{chooseFile\}/.test(button[0])) {
    throw new Error("「重试失败项」又接回了 `chooseFile`（打开文件选择器、整份重导）");
  }
  // ③ 前端只读 `retryableScopes` 决定是否显示（`retryable` 计数不足以定位到分区）。
  if (!/retryableScopes\?\.length/.test(src)) {
    throw new Error("重试按钮未按 `retryableScopes` 判定 —— 未知 scope 会被塞进重试名单");
  }
  return "retryFailed + scope 名单回传 + 不接 chooseFile";
});



check("★ C1 后端：重试只处理名单内 scope，且未知 scope 不可重试", () => {
  const code = fs.readFileSync(
    path.join(ROOT, "crates/buddy-switch-core/src/modules/backup.rs"),
    "utf8",
  );
  const fn = /pub fn import_backup\([\s\S]*?\n\}/.exec(code);
  if (!fn) throw new Error("找不到 `import_backup`");
  // ① 必须在**进循环前**按名单过滤（连读都不读）。
  if (!/only_scopes\.is_empty\(\) && !only_scopes\.iter\(\)\.any/.test(fn[0])) {
    throw new Error("`import_backup` 没有按 `only_scopes` 过滤 —— 重试会整份重来");
  }
  // ② 必须回传可重试名单，否则前端无从「只重试失败项」。
  if (!/"retryableScopes":\s*retryable_scopes/.test(fn[0])) {
    throw new Error("导入结果未回传 `retryableScopes` —— 前端无法只重试失败分区");
  }
  // ③ 未知 scope 必须 `retryable: false`（键名非法是结构性缺陷，重试必然再失败）。
  //    匹配整个 `import_backup` 函数体（而非只到函数首行）—— 分支里带注释，正则要够宽。
  const unknown = /Err\(error\) => \{[\s\S]{0,600}?"retryable":\s*false/.test(fn[0]);
  if (!unknown) {
    throw new Error("未知 scope 被标成可重试 ⇒ 前端会重试一个必然失败的分区（假出口）");
  }
  return "only_scopes 过滤 + retryableScopes 回传 + 未知 scope 不可重试";
});



check("★ C1 双通道形状一致：`import_backup` 的 only_scopes 两侧都接", () => {
  /* MEMORY §2 铁律：改一端必须核对另一端。少一端 ⇒ 一侧透传、另一端丢参数，
     而返回形状不变、编译器与单测都不报（曾致 `{copied:{copied:[…]}}`）。 */
  const tauri = readMovedModuleSource("src-tauri/src/commands.rs");
  const http = readMovedModuleSource("crates/buddy-switch-server/src/api.rs");
  for (const [label, src] of [
    ["commands.rs", tauri],
    ["api.rs", http],
  ]) {
    if (!/only_scopes: Option<Vec<String>>/.test(src) && !/onlyScopes/.test(src)) {
      throw new Error(`${label} 的 import_backup 没有接 only_scopes —— 双通道形状漂移`);
    }
  }
  const api = readAggregatedSource("src/lib/api.ts");
  if (!/onlyScopes:\s*\[\.\.\.onlyScopes\]/.test(api)) {
    throw new Error("`api.ts::importBackup` 没有把 onlyScopes 放进载荷");
  }
  return "commands.rs / api.rs / api.ts 三处一致";
});



check("★ Q1 WB 侧不出现「重置设备标识」假控件；诊断包 / 清日志随信任目的地迁出（IR-1 M-10）", () => {
  /* IR-1 M-10：旧「权限与诊断 / 日志」分区已迁出设置页（映射到 trust 目的地，IR-2 落地），
     设置页只保留应用级 4 组。本断言锁住两件事：
     ① WB 侧**不得**出现「重置设备标识」假控件（WorkBuddy 没有可重置的设备标识，
        本工具身份是 sha256 纯派生、不落盘；加了就是「重置空气」）；
     ② 诊断包导出 / 清空网关日志不得内联回设置页 —— 它们属于信任目的地的诊断动作。
     ⚠️ 必须先剥注释：解释「为什么不做」的注释里**会**出现这个词（那正是要保留的证据）。
     诊断包本身的凭据闸门（复用备份 CREDENTIAL_KEYS + 纯文本闸门）由 Rust 侧检查守住。 */
  const page = stripComments(
    fs.readFileSync(path.join(ROOT, "src/pages/SettingsPage.tsx"), "utf8"),
  );
  for (const bad of ["重置设备标识", "resetDeviceIdentity", "wb_reset_device"]) {
    if (page.includes(bad)) {
      throw new Error(`WB 设置页出现「${bad}」—— WorkBuddy 没有可重置的设备标识（假控件）`);
    }
  }
  if (/exportDiagnostic\(\)|clearGatewayLogs\(\)/.test(page)) {
    throw new Error("设置页仍内联诊断包导出 / 清空日志 —— 应迁往信任目的地（trust）");
  }
  return "无重置设备标识假控件 · 诊断动作不在设置页内联";
});



check("★ Q1 诊断包必须过凭据闸门（与备份共用同一判据）", () => {
  const core = fs.readFileSync(
    path.join(ROOT, "crates/buddy-switch-core/src/modules/diagnostics.rs"),
    "utf8",
  );
  // ① 必须复用备份的凭据键集与**同一个**搜索函数（判据不得另立一套 ⇒ 防漂移）。
  if (!/backup::\{contains_credential_key, CREDENTIAL_KEYS\}/.test(core)) {
    throw new Error("诊断包没有复用 backup 的 CREDENTIAL_KEYS / contains_credential_key");
  }
  // ② 产出后必须做纯文本闸门，命中即拒绝（fail-closed）。
  if (!/contains_credential_key\(&text\)/.test(core)) {
    throw new Error("诊断包产出后没有做纯文本凭据搜索 —— 可能把凭据发给别人");
  }
  // ③ 不得打包会话正文（`MEMORY-10` 红线：含用户真实项目路径）。
  if (/projects.*\.jsonl/.test(core.replace(/\/\/.*/g, ""))) {
    throw new Error("诊断包疑似读取会话正文 —— 含用户真实项目路径，不得外发");
  }
  return "复用 CREDENTIAL_KEYS + 纯文本闸门 + 不含会话正文";
});



check("★ Q3 概览与账号卡的 Token 口径必须显式区分（不得同名）", () => {
  /* WorkBuddy 概览卡片显示客户端用量，并通过标题和 tooltip 说明来源。 */
  const ovZh = fs.readFileSync(
    path.join(ROOT, "src/locales/domains/wbOverview.zh.ts"),
    "utf8",
  );
  if (!/"wbOverview\.stat\.tokens":\s*"客户端 Token（今日）"/.test(ovZh)) {
    throw new Error("概览 Token 未改名为「客户端 Token（今日）」—— 与账号卡同名会被当成同一个数");
  }
  if (!/tokensHintClientOnly/.test(ovZh)) {
    throw new Error("概览 Token 缺少口径说明词条 —— 用户仍会以为它含网关用量");
  }
  // tooltip 必须真的挂到 tile 上（词条存在 ≠ 渲染出来）。
  const stats = fs.readFileSync(
    path.join(ROOT, "src/components/overview/overview-stats.tsx"),
    "utf8",
  );
  if (!/title:[^\n]*t\("wbOverview\.stat\.tokensHintClientOnly"\)/.test(stats)) {
    throw new Error("口径说明没有挂到概览 Token tile 的 title 上");
  }
  return "概览改名「客户端 Token」+ tooltip 说明口径";
});



check("★ Q5 全模型禁用时计数行仍须渲染（served=0 不是「无数据」）", () => {
  const src = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/gateway/model-list.tsx"), "utf8"),
  );
  if (/\{served > 0 && \(/.test(src)) {
    throw new Error("计数行又退回 `served > 0` 守卫 —— 全部禁用时整条信息消失");
  }
  if (!/\{total > 0 && \(/.test(src)) {
    throw new Error("计数行守卫应为 `total > 0`（有清单就显示，含 served=0）");
  }
  // 反向：不得新增「N 个模型可用」措辞（HTTP 200 ≠ 可用，D24）。
  if (/个模型可用/.test(src)) throw new Error("出现「N 个模型可用」措辞（违反 D24）");
  return "守卫为 total > 0 + 无「可用」措辞";
});



check("★ Q4 头像底色须「深底 + 白字」且自含（原型 avatarTone，AA ≥ 4.5:1）", () => {
  const src = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/account-card.tsx"), "utf8"),
  );
  /* 断言的是**意图**而非某套具体色值：
     ① 头像是 12.5px/640 的小字 ⇒ 必须与底色有足够对比度，且**不能依赖主题**
        （`--success`/`--warning` 的 `/15` 底实测仅 3.11:1 / 3.17:1，低于 AA 4.5:1）；
     ② 形态对齐原型 `avatarTone()`（`buddy-switch-prototype.html:1921-1928`）：
        6 个 `oklch(L ≤ 0.5)` **深底** + `oklch(0.99 0 0)` 近白字。
        ⚠️ 这六条压白字实测 5.46~7.00:1 **全部过 AA** —— 旧断言担心的
        「照原型会读不清」不成立，故取值改回原型。 */
  for (const bad of ["bg-success/15", "bg-warning/15"]) {
    if (src.includes(bad)) {
      throw new Error(`头像色板仍用 \`${bad}\`（实测 3.1:1，低于 AA 4.5:1）`);
    }
  }
  const tones = /const AVATAR_TONES = \[([\s\S]*?)\] as const;/.exec(src);
  if (!tones) throw new Error("找不到 AVATAR_TONES");
  const entries = tones[1]
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line.startsWith('"'));
  if (entries.length !== 6) throw new Error(`头像色板应有 6 条，实际 ${entries.length}`);
  /* 六条同构：写死的深色 oklch（L ≤ 0.5），不引用任何 CSS 变量 / 语义色。 */
  for (const entry of entries) {
    const tone = entry.replace(/,$/, "");
    const m = /^"\[background:oklch\(0\.(\d+)_[\d.]+_\d+\)\]"$/.exec(tone);
    if (!m) {
      throw new Error(`头像色板条目须为写死的深色 oklch（不依赖主题）：${tone}`);
    }
    /* ⚠️ 这里比较的是 `0.48` 的**小数部分** `48`（百分制），不是 `0.48`——
       直接比 `0.48 > 0.5` 会误判（写成 `48 > 5` 就把 0.48 判成超标）。
       故用 `Number("0." + m[1])`还原后再比。 */
    const L = Number(`0.${m[1]}`);
    if (L > 0.5) throw new Error(`头像底色亮度须 ≤ 0.5（白字才够对比度）：${tone} = L ${L}`);
  }
  /* 字色须为近白，且与色板同源定义（否则改色板会漏改字色）。 */
  if (!/const AVATAR_TEXT_CLASS = "text-\[oklch\(0\.99_0_0\)\]"/.test(src)) {
    throw new Error("缺少 AVATAR_TEXT_CLASS（近白字色，须与色板同源定义）");
  }
  if (!/AVATAR_TEXT_CLASS, avatarClass/.test(src)) {
    throw new Error("头像未同时应用字色与底色（AVATAR_TEXT_CLASS + avatarClass）");
  }
  return "6 条深底（oklch L≤0.5）+ 近白字，实测 5.46~7.00:1 全部过 AA";
});



check("★ Q2「指定」不得按账号状态禁用（偏好而非约束，D36）", () => {
  /* 后端 `pick_with_preference` 在指定账号不可用时**回落**自动择优、绝不拒绝服务
     ⇒ 前端若把它禁掉，用户就无法预设一个「正在冷却、等下恢复」的账号，
     而且与后端行为自相矛盾（按钮灰了但策略仍会生效）。 */
  const src = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/gateway/account-pool-card.tsx"), "utf8"),
  );
  // 从 `data-act="pool-pin"` 起取该 `<Button …>` 开始标签的其余部分。
  // ⚠️ 不用 `/>` 收尾：属性里含 `onClick={() => …}`，标签是以 `}` 换行 `>` 结束的。
  const pin = /data-act="pool-pin"[\s\S]{0,400}?>\s*\n\s*\{/.exec(src)
    || /data-act="pool-pin"[\s\S]{0,400}?>/.exec(src);
  if (!pin) throw new Error("找不到「指定」按钮");
  const disabled = /disabled=\{([^}]*)\}/.exec(pin[0]);
  if (!disabled) throw new Error("「指定」按钮没有 disabled 绑定");
  for (const forbidden of ["cooling", "disabled", "no_credits", "expired", "credits"]) {
    if (disabled[1].includes(forbidden)) {
      throw new Error(
        `「指定」按钮的 disabled 依赖 \`${forbidden}\` —— 指定是偏好而非约束，不该按状态禁用（D36）`,
      );
    }
  }
  /* 反向（2026-10-17 更新）：`excluded` 已**成为真实数据模型**（账号池排除功能），
     因此这里改为钉住「它是唯一允许禁用指定按钮的状态」：
     排除是硬约束（后端选号 / 兜底 / 粘性 / 指定全跳过），放行 = 假按钮；
     而冷却 / 禁用 / 零积分是**临时状态**，用户有权预先指定（D36）。 */
  const types = readAggregatedSource("src/lib/types.ts");
  const poolBlock = /export interface GatewayPoolAccount \{[\s\S]*?\n\}/.exec(types);
  if (!poolBlock || !/excluded\?:/.test(poolBlock[0])) {
    throw new Error("GatewayPoolAccount 缺 `excluded` —— 排除功能已落地，字段必须存在");
  }
  if (!disabled[1].includes("excluded")) {
    throw new Error("「指定」按钮必须在 `account.excluded` 时禁用（排除是硬约束，放行即假按钮）");
  }
  return "指定按钮只受 saving / excluded 控制（冷却等临时状态不禁用）";
});



check("★★ 三条产品线的账号池归一化都必须保留 `excluded`（否则排除后再也取消不掉）", () => {
  /* 症状（2026-10-22 用户报障）：账号池里点了「排除」，按钮就再也变不回来 ——
     文案恒为「排除」、点下去恒传 `excluded=true`（幂等）⇒ 账号被永久挡在选号外。
     根因**不在按钮逻辑**，而在「字段看不见」：三条产品线各有各的归一化函数，
     任何一处用白名单重建时漏掉 `excluded`，前端就永远看不到它。
     —— PR #77 只补了 WorkBuddy 一侧（它当时以为「三平台共用同一个归一化」），
     Trae / Qoder 侧照旧坏着 ⇒ 这条断言存在就是为了不让下一次再漏。 */
  const wb = loadTs(path.join(ROOT, "src/lib/gateway.ts"));
  const trae = loadTs(path.join(ROOT, "src/lib/trae-gateway.ts"));
  const qoder = loadTs(path.join(ROOT, "src/lib/qoder-gateway.ts"));

  /* 归一化后的账号：`excluded` 必须是**布尔真值**（漏字段 ⇒ undefined ⇒ 恒假）。 */
  const row = { uid: "u1", name: "n1", status: "excluded", excluded: true, excludedNote: "手动" };
  const wbOut = wb.normalizeGatewayPoolAccounts([row])[0];
  const traeOut = trae.normalizeTraeGatewayStatus({ accounts: [row] }).accounts[0];
  const qoderOut = qoder.normalizeQoderGatewayStatus({ accounts: [row] }).accounts[0];
  for (const [name, account] of [
    ["WorkBuddy", wbOut],
    ["Trae", traeOut],
    ["Qoder", qoderOut],
  ]) {
    if (!account) throw new Error(`${name} 侧归一化丢了整行账号`);
    if (account.excluded !== true) {
      throw new Error(
        `${name} 侧归一化丢了 \`excluded\`（得到 ${JSON.stringify(account.excluded)}）`
          + " —— 排除按钮会恒显示「排除」、恒传 true ⇒ 排除后再也取消不掉",
      );
    }
    if (account.excludedNote !== "手动") {
      throw new Error(`${name} 侧归一化丢了 \`excludedNote\`（得到 ${JSON.stringify(account.excludedNote)}）`);
    }
    /* ★ `status` 也必须保住 `"excluded"` —— 归一化若把它落回 `"available"`，
       界面会显示「可用」而实际选号永远不选它（另一种形式的数字与事实不符）。
       这一条是独立于 `excluded` 字段的：**字段在、状态被吞** 同样会误导人。 */
    if (account.status !== "excluded") {
      throw new Error(
        `${name} 侧归一化把 status "excluded" 落成了 ${JSON.stringify(account.status)}`
          + " —— 界面会显示「可用」，而实际选号永远不选它",
      );
    }
  }

  /* 「已排除」是**互斥第六态**：后端已把它从 `available` 里扣掉并单独计数，
     卡片必须有这一格，否则「3 可用」而实际只有 2 个能被选中（数字与事实不符）。 */
  const pool = { total: 3, available: 2, cooling: 0, disabled: 0, expired: 0, zeroCredits: 0, excluded: 1 };
  if (wb.normalizeGatewayPoolSummary(pool).excluded !== 1) {
    throw new Error("WorkBuddy 侧池摘要归一化丢了 `excluded` 计数");
  }
  const traePool = trae.normalizeTraeGatewayStatus({ pool }).pool;
  if (traePool.excluded !== 1) {
    throw new Error("Trae 侧池摘要归一化丢了 `excluded` 计数");
  }
  const qoderPool = qoder.normalizeQoderGatewayStatus({ pool }).pool;
  if (qoderPool.excluded !== 1) {
    throw new Error("Qoder 侧池摘要归一化丢了 `excluded` 计数");
  }

  /* 卡片的三套计数格都必须含「已排除」（Trae 走默认六格、Qoder 走 QODER_POOL_TILES）。
     ⚠️ 这里用**文本扫描**而不是 `loadTs`：卡片是 `.tsx`，含 JSX ⇒ `loadTs` 的
     `transpileModule`（未开 jsx 选项）会抛 `Unexpected token '>'`。
     计数格是**字面量常量**，文本扫描足够硬 —— 真要防「有人把 excluded 从数组里删掉」，
     正则匹配到的那段数组文本里就必须有它。 */
  const cardSrc = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/gateway/account-pool-card.tsx"), "utf8"),
  );
  for (const [name, constName] of [
    ["Trae（默认格）", "DEFAULT_POOL_TILES"],
    ["Qoder", "QODER_POOL_TILES"],
    ["WorkBuddy", "WB_POOL_TILES"],
  ]) {
    const block = new RegExp(`export const ${constName}[^=]*=\\s*\\[([\\s\\S]*?)\\]`).exec(cardSrc);
    if (!block) throw new Error(`找不到 ${constName} 的计数格定义`);
    if (!/"excluded"/.test(block[1])) {
      throw new Error(`${name} 的计数格缺「已排除」—— 排除是互斥第六态，必须有自己的一格`);
    }
  }
  return "三平台归一化都带 excluded / excludedNote，摘要都有 excluded 计数，三套计数格都含「已排除」";
});



check("★ 策略哨兵值前后端逐字一致（否则下拉是假开关）", () => {
  /* 四个哨兵（`__auto__` / `__max_credits__` / `__random__` / `__sequential__`）在
     **前端常量**里定义一次、在**后端 `PREFERRED_*`** 里再定义一次。任何一处漂移的后果
     都不是报错，而是「用户选了『按积分择优』，后端把它当成一个不存在的 uid，静默回落加权」
     —— 假开关，且从界面上完全看不出来。故用契约检查把两份钉在一起。 */
  const card = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/gateway/account-pool-card.tsx"), "utf8"),
  );
  const pick = stripComments(
    fs.readFileSync(
      path.join(ROOT, "crates/buddy-switch-gateway/src/pool/pick.rs"),
      "utf8",
    ),
  );
  const pairs = [
    ["AUTO_OPTION", "PREFERRED_AUTO"],
    ["MAX_CREDITS_OPTION", "PREFERRED_MAX_CREDITS"],
    ["RANDOM_OPTION", "PREFERRED_RANDOM"],
    ["SEQUENTIAL_OPTION", "PREFERRED_SEQUENTIAL"],
  ];
  for (const [tsName, rsName] of pairs) {
    const ts = new RegExp(`export const ${tsName} = "([^"]+)"`).exec(card);
    const rs = new RegExp(`pub const ${rsName}: &str = "([^"]+)"`).exec(pick);
    if (!ts) throw new Error(`前端缺少常量 ${tsName}`);
    if (!rs) throw new Error(`后端缺少常量 ${rsName}`);
    if (ts[1] !== rs[1]) {
      throw new Error(
        `策略哨兵不一致：前端 ${tsName}="${ts[1]}"，后端 ${rsName}="${rs[1]}" —— 该选项会静默失效`,
      );
    }
  }
  return "4 个哨兵值前后端逐字一致";
});



check("★ 三个网关页的账号池策略档位必须一致（含「随机」「顺序」）", () => {
  /* 后端 `account_strategy::AccountStrategy` 是**三平台共用**的枚举（Current / Pinned /
     MaxCredits / Random / Sequential），但「策略选项」是每页各自传给池卡的 `autoOptions`。
     任一页少给一档，
     症状是**该平台静默失去那个策略**：界面上没有这一项，用户根本无从知道后端支持它，
     而合并另一页时又会被当成「本来就没有」—— 排查成本极高（2026-10-17 用户报「随机模式没有了」，
     真因就是 WorkBuddy 页只传了两档）。
     ⚠️ 这里刻意断言**页面文件**而不是池卡默认值：默认值只覆盖「没传」的情况，
     三页都传了自己的一份，改默认值救不了漏传。 */
  const pages = [
    ["src/pages/ApiServicePage.tsx", "strategy"],
    ["src/pages/TraeApiServicePage.tsx", "preferredUid"],
    ["src/pages/QoderApiServicePage.tsx", "preferredUid"],
  ];
  for (const [page, writeBack] of pages) {
    const source = stripComments(fs.readFileSync(path.join(ROOT, page), "utf8"));
    for (const option of [
      "AUTO_OPTION",
      "MAX_CREDITS_OPTION",
      "RANDOM_OPTION",
      "SEQUENTIAL_OPTION",
    ]) {
      if (!source.includes(option)) {
        throw new Error(`${page} 的账号池 autoOptions 缺 ${option} —— 三平台策略档位必须一致`);
      }
    }
    /* 选项有 ⇒ 写回路径也得有：`autoOptions` 里出现了哨兵却没落到持久化上，
       选了会被当成一个不存在的 uid 静默回落自动择优。
       ⚠️ 两平台写回形态不同：Trae / Qoder 直接存哨兵串（`preferredUid`，由后端
       `pool::parse_preferred` 解释），WorkBuddy 存 `AccountStrategy`，故后者的
       `random` / `sequential` 哨兵必须**显式**映射成 `persist({ kind: … })`。 */
    if (writeBack === "strategy") {
      if (!/persist\(\{\s*kind:\s*"random"\s*\}\)/.test(source)) {
        throw new Error(`${page} 没有把 RANDOM_OPTION 映射到 persist({ kind: "random" })`);
      }
      if (!/strategy\.kind === "random"/.test(source)) {
        throw new Error(`${page} 没有把 kind: "random" 读回成下拉值（保存后选项会弹回「不指定」）`);
      }
      if (!/persist\(\{\s*kind:\s*"sequential"\s*\}\)/.test(source)) {
        throw new Error(
          `${page} 没有把 SEQUENTIAL_OPTION 映射到 persist({ kind: "sequential" })`,
        );
      }
      if (!/strategy\.kind === "sequential"/.test(source)) {
        throw new Error(
          `${page} 没有把 kind: "sequential" 读回成下拉值（保存后选项会弹回「不指定」）`,
        );
      }
    } else if (!/persist\(\{\s*preferredUid/.test(source)) {
      throw new Error(`${page} 没有把哨兵值写回 preferredUid`);
    }
  }
  const types = stripComments(readAggregatedSource("src/lib/types.ts"));
  /* 终止符取**行尾的分号**：union 成员里自带分号（`{ kind: "pinned"; account_id: string }`），
     用 `([\s\S]*?);` 会在第一个成员内部就截断，后面几个变体根本进不了检查范围。 */
  const union = /export type AccountStrategy =([\s\S]*?);\s*(?:\n|$)/.exec(types);
  if (!union) throw new Error("src/lib/types.ts 找不到 AccountStrategy union");
  if (!/"random"/.test(union[1])) {
    throw new Error("AccountStrategy union 缺 `{ kind: \"random\" }` —— 后端枚举已有 Random");
  }
  if (!/"sequential"/.test(union[1])) {
    throw new Error(
      "AccountStrategy union 缺 `{ kind: \"sequential\" }` —— 后端枚举已有 Sequential（issue #102）",
    );
  }
  return "3 个网关页 × 4 档策略 + union 一致";
});



check("★ Q6「登录态快照」不得升为 Capability（D40）", () => {
  /* Capability 语义是「跨目的地复用的功能门控」，而登录态快照只归 TraeSettingsPage
     一个分组所有。升格会牵动 union + 后端枚举 + 两个数组 + 跨语言护栏，代价与收益不成比例。 */
  const registry = fs.readFileSync(path.join(ROOT, "src/lib/platforms/registry.ts"), "utf8");
  const union = /export type Capability =([\s\S]*?);/.exec(registry);
  if (!union) throw new Error("找不到前端 Capability union");
  if (/"snapshot"|\bsnapshot\b/.test(union[1])) {
    throw new Error("Capability union 出现 `snapshot` —— 快照是页面内分组，不该升格（D40）");
  }
  const rust = fs.readFileSync(
    path.join(ROOT, "crates/buddy-switch-core/src/modules/capability.rs"),
    "utf8",
  );
  if (/Snapshot/.test(rust)) {
    throw new Error("后端 Capability 枚举出现 `Snapshot` —— 与前端 union 将失去逐字对齐");
  }
  return "union 与后端枚举均无 snapshot（刻意分歧，已固化）";
});



check("★ Q7 资源包不得按名称去重（F2 是原型反例）", () => {
  /* 真实语义：「同名但到期时间不同」是**两种合法资源包**，必须分别显示。
     照搬原型去重会**静默丢失一条到期信息**。 */
  const bad = [];
  for (const abs of listSourceFiles()) {
    const code = stripComments(fs.readFileSync(abs, "utf8"));
    // 按 name 字段去重资源包列表的典型形状：Map/Set 仅以 name 为键。
    for (const re of [
      /new Map\([^)]*\.map\(\w+ => \[\s*\w+\.name\s*,/,
      /new Set\([^)]*\.map\(\w+ => \w+\.name\)/,
    ]) {
      if (re.test(code)) {
        bad.push(`${path.relative(ROOT, abs)}（疑似按 name 去重）`);
      }
    }
  }
  if (bad.length) {
    throw new Error(`资源包疑似按名称去重（原型 F2 反例，会丢到期信息）：${bad.join(", ")}`);
  }
  return "无按 name 去重的资源包折叠";
});



check("★ A1 堆叠柱：列数 === 天数窗口，缺日补 0（不再切稀疏数组）", () => {
  /* 根因：后端 `daily: HashMap<String, Totals>` 只在**有记录的日子**落条目
     ⇒ `.slice(-range)` 切的是「有数据的天」而不是「最近 N 个日历日」。
     实测：5 天数据 + range=30 ⇒ 只出 5 列；range=7 时首列落在 59 天前。 */
  const uc = loadTs(path.join(ROOT, USAGE_CHARTS));
  const today = new Date();
  const pad = (n) => String(n).padStart(2, "0");
  const key = (offset) => {
    const d = new Date(today.getTime() - offset * 86400000);
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  };
  // 故意只给 2 天数据，且**都在窗口内** —— 窗口仍必须是 30 列。
  const src = usageSource({
    daily: [{ key: key(0), total: 10, records: 1 }],
    dailyByModel: { "m-a": [{ key: key(0), total: 10, records: 1 }] },
  });
  /* 只跑**参数条上真实存在的**预设档 —— 90 天不是一档（它是自定义的封顶值）。 */
  for (const range of [7, 14, 30]) {
    const cols = uc.dailyModelSeries(src, presetWin(range));
    if (cols.length !== range) {
      throw new Error(`range=${range} 应得 ${range} 列，实得 ${cols.length}（仍在按稀疏数组切片？）`);
    }
    // 末列必须是今天（否则「近 N 天」标签与数据对不上）。
    if (cols[cols.length - 1].day !== key(0)) {
      throw new Error(`range=${range} 末列应是今天 ${key(0)}，实得 ${cols[cols.length - 1].day}`);
    }
  }
  // 窗口外的老数据**不得**被拽进来（这正是「range=7 却显示 59 天前数据」的成因）。
  const stale = usageSource({
    daily: [{ key: key(59), total: 999, records: 9 }],
    dailyByModel: { "m-a": [{ key: key(59), total: 999, records: 9 }] },
  });
  const cols7 = uc.dailyModelSeries(stale, presetWin(7));
  const sum7 = cols7.reduce((sum, c) => sum + c.total, 0);
  if (sum7 !== 0) throw new Error(`range=7 混入了窗口外的数据（和=${sum7}）—— 「近 7 天」图文不符`);
  return "7/30/90 窗口列数恒等于 range，窗口外数据不混入";
});



check("★ 窗口语义：今天 / 自定义**锚在日期上**（不是被天数拟合出来的）", () => {
  /* 加「自定义时间」后，窗口的真值是**一对日期键**，「近 N 天」只是生成它的一种方式。
     本用例钉住这条：自定义窗口的日期边界**逐字等于**用户选的那两天，
     且它 **不随「今天」漂移**（这是「用天数拟合」必然做不到的）。 */
  const w = loadTs(path.join(ROOT, "src/lib/usage-window.ts"));
  const pad = (n) => String(n).padStart(2, "0");
  const key = (offset) => {
    const d = new Date(Date.now() - offset * 86400000);
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  };

  /* ① 今天 = 1 天，且就是今天。 */
  const todayKeys = w.usageWindowKeys({ kind: "today" });
  if (todayKeys.length !== 1 || todayKeys[0] !== key(0)) {
    throw new Error(`「今天」应是 1 个键且等于今天，实得 ${JSON.stringify(todayKeys)}`);
  }

  /* ② 自定义：锚在**过去**的一段。取 4 天前 → 1 天前（不含今天）。 */
  const custom = { kind: "custom", from: key(4), to: key(1) };
  const customKeys = w.usageWindowKeys(custom);
  if (customKeys.length !== 4) {
    throw new Error(`自定义 ${key(4)}–${key(1)} 应是 4 天，实得 ${customKeys.length}`);
  }
  if (customKeys[0] !== key(4) || customKeys[customKeys.length - 1] !== key(1)) {
    throw new Error(
      `自定义边界必须逐字等于所选（期望 ${key(4)}..${key(1)}，实得 ${customKeys[0]}..${customKeys[customKeys.length - 1]}）`,
    );
  }
  /* ★ 关键：末列 **不是今天**。若窗口退化成「最后 N 天」，末列必然落到今天。 */
  if (customKeys[customKeys.length - 1] === key(0)) {
    throw new Error("自定义窗口的末列落到了今天 —— 它已经退化成「最后 N 天」");
  }

  /* ③ 倒序输入被交换（不静默产出空窗口）。 */
  const swapped = w.usageWindowBounds({ kind: "custom", from: key(1), to: key(4) });
  if (swapped.from !== key(4) || swapped.to !== key(1)) {
    throw new Error(`倒序日期应被交换，实得 ${swapped.from}..${swapped.to}`);
  }

  /* ④ 越界被夹到边界（fail-closed，不猜）。最早可选 = 今天 - 89 天。 */
  const clamped = w.usageWindowBounds({ kind: "custom", from: "1999-01-01", to: "2999-01-01" });
  if (clamped.from !== w.usageWindowEarliestKey() || clamped.to !== key(0)) {
    throw new Error(`越界日期应夹到 [最早, 今天]，实得 ${clamped.from}..${clamped.to}`);
  }
  /* 非法日期键 ⇒ 退回今天（不产生 NaN 键）。 */
  const bad = w.usageWindowBounds({ kind: "custom", from: "不是日期", to: "" });
  if (bad.from !== key(0) || bad.to !== key(0)) {
    throw new Error(`非法日期应退回今天，实得 ${bad.from}..${bad.to}`);
  }

  /* ⑤ 取数跨度：自定义必须是「从今天回到 from」，而不是窗口自己的天数 ——
     否则锚在过去的那段历史**根本不在返回里**（图表会静默全 0）。 */
  const span = w.usageWindowSpanDays(custom);
  if (span !== 5) throw new Error(`自定义 ${key(4)}–${key(1)} 的取数跨度应是 5，实得 ${span}`);
  if (w.usageWindowSpanDays({ kind: "preset", days: 7 }) !== 7) throw new Error("预设 7 天的跨度应是 7");
  if (w.usageWindowSpanDays({ kind: "today" }) !== 1) throw new Error("今天的跨度应是 1");

  /* ⑥ 天数上限：窗口不会超过后端承认的最宽档。 */
  if (w.usageWindowDays({ kind: "custom", from: "1999-01-01", to: key(0) }) !== w.USAGE_WINDOW_MAX_DAYS) {
    throw new Error(`窗口天数应封顶在 ${w.USAGE_WINDOW_MAX_DAYS}`);
  }

  return `今天=1 · 自定义 ${key(4)}..${key(1)} 末列非今天 · 倒序交换 · 越界夹取 · 跨度 5`;
});



check("★ A1-3 日均的分母是窗口天数，不是「有数据的天数」", () => {
  /* 旧实现 `total / columns.length`，而 columns 补 0 前 = 有数据的天数
     ⇒ 实测 1500 Token / 5 天显示「日均 300」，真实 30 天日均是 50，
     与 `wbStats.zh.ts` 的「按自然日平均」说明互相矛盾。 */
  const page = stripComments(
    fs.readFileSync(path.join(ROOT, "src/pages/TokenStatsPage.tsx"), "utf8"),
  );
  if (/total\s*\/\s*columns\.length/.test(page)) {
    throw new Error("日均又退回除以 `columns.length`（有数据的天数）—— 与「按自然日平均」矛盾");
  }
  if (!/total\s*\/\s*usageWindowDays\(/.test(page)) {
    throw new Error("日均应除以窗口天数（`usageWindowDays(viewWindow)`）");
  }
  // 窗口判定也不得再用 `slice(-n)`（稀疏数组会把窗口外的天算进来）。
  if (/sort\([\s\S]{0,120}localeCompare[\s\S]{0,120}\)\.slice\(-/.test(page)) {
    throw new Error("窗口内记录数仍用 `slice(-n)` 统计 —— 会把窗口外的天算进来");
  }
  if (!/calendarWindowKeys\(viewWindow\)/.test(page)) {
    throw new Error("窗口内记录数未改用 `calendarWindowKeys(viewWindow)`（日历窗口）");
  }
  return "日均除以 range + 窗口内记录数用日历窗口";
});



check("★ A2 环形与堆叠同源：只取 dailyByModel，不回落 model.total", () => {
  /* 回落 `model.total` 有两个病：① 它是**全时段累计**，与其他模型的「窗口内」
     值混在一张占比图里（时间口径不一致）；② 环形遍历 `source.models` 而堆叠只取
     `dailyByModel` 的 key ⇒ 扇区数 ≠ 堆叠分段数（原型断言两处都等于模型数）。 */
  const uc = loadTs(path.join(ROOT, USAGE_CHARTS));
  const today = new Date();
  const pad = (n) => String(n).padStart(2, "0");
  const key = (offset) => {
    const d = new Date(today.getTime() - offset * 86400000);
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  };
  // m-a 有明细；m-orphan 只在 `models` 里（全时段累计 99）⇒ 不该产扇区。
  const src = usageSource({
    daily: [{ key: key(0), total: 10, records: 1 }],
    models: [
      { key: "m-a", total: 10 },
      { key: "m-orphan", total: 99 },
    ],
    dailyByModel: { "m-a": [{ key: key(0), total: 10, records: 1 }] },
  });
  const slices = uc.modelSlices(src, presetWin(30));
  if (slices.length !== 1 || slices[0].name !== "m-a") {
    throw new Error(
      `环形只应有 1 个扇区（m-a），实得 ${slices.map((s) => s.name).join(",")} —— 无明细的模型不得回落 model.total`,
    );
  }
  /* ★ 可证伪的关键一例：`m-idle` **在 `dailyByModel` 里**（有逐日明细），
     但明细**全在窗口外**（59 天前）⇒ 窗口内它确实**没用过**。
     回落 `model.total` 会给它一个「全时段累计 99」的扇区 ⇒ **时间口径不一致**。
     （只测「不在 dailyByModel 里」那类是弱断言：回落与否都可能凑巧对。） */
  const idle = usageSource({
    daily: [{ key: key(0), total: 10, records: 1 }],
    models: [
      { key: "m-a", total: 10 },
      { key: "m-idle", total: 99 },
    ],
    dailyByModel: {
      "m-a": [{ key: key(0), total: 10, records: 1 }],
      "m-idle": [{ key: key(59), total: 99, records: 9 }], // 窗口外
    },
  });
  const idleSlices = uc.modelSlices(idle, presetWin(30));
  if (idleSlices.some((s) => s.name === "m-idle")) {
    throw new Error(
      `m-idle 在 30 天窗口内**没有用量**，却因回落 model.total 而产出扇区（和=${idleSlices
        .find((s) => s.name === "m-idle")
        .value}）—— 全时段累计混进了窗口占比图`,
    );
  }
  const cols = uc.dailyModelSeries(src, presetWin(30));
  const withSegments = cols.filter((c) => c.segments.length > 0);
  if (withSegments.length > 0) {
    const distinct = new Set(withSegments.flatMap((c) => c.segments.map((s) => s.name)));
    const sliced = new Set(slices.map((s) => s.name));
    if (distinct.size !== sliced.size) {
      throw new Error(`堆叠出现的模型 ${[...distinct]} 与环形 ${[...sliced]} 不同源`);
    }
  }
  // 反向：`modelSlices` 里不得再出现 `model.total` 回落。
  const code = stripComments(
    fs.readFileSync(path.join(ROOT, "src/lib/usage-charts.ts"), "utf8"),
  );
  const fn = /export function modelSlices\([\s\S]*?\n\}/.exec(code);
  if (fn && /model\.total/.test(fn[0])) {
    throw new Error("`modelSlices` 仍回落 `model.total`（全时段累计 ⇒ 时间口径不一致）");
  }
  return "扇区只取 dailyByModel，与堆叠同源";
});



check("★ B1 账号卡「使用中 N 个工具」与 isCurrentAccount 同源（覆盖全部程序位）", () => {
  /* 旧实现写死 3 个信号（workbuddy / cli / ide），漏了下方 programRow 已接入的
     vscodePluginActive / jetbrainsPluginActive ⇒ 「只绑插件」的账号显示「使用中 0 个」，
     可它徽章、竖条、底色全亮着。同一文件两个口径对同一问题给出不同答案。 */
  const card = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/account-card.tsx"), "utf8"),
  );
  // ① 必须有一张统一的程序位表，且两个判定都从它派生。
  if (!/const programSlots = \[/.test(card)) {
    throw new Error("没有统一的 `programSlots` 表 —— 计数与徽标仍靠两处手工同步");
  }
  for (const key of ["workbuddy", "codebuddy-cli", "codebuddy-cn-ide", "vscode-plugin", "jetbrains-plugin"]) {
    if (!card.includes(`"${key}"`)) {
      throw new Error(`programSlots 缺少程序位 \`${key}\` —— 「使用中 N 个」会少数`);
    }
  }
  if (!/const activeProductCount = programSlots\.filter/.test(card)) {
    throw new Error("`activeProductCount` 未从 `programSlots` 派生");
  }
  if (!/const isCurrentAccount = programSlots\.some/.test(card)) {
    throw new Error("`isCurrentAccount` 未从 `programSlots` 派生 —— 两个口径仍可能分叉");
  }
  // ★ 反向：不得回退到写死 3 个的数组字面量。
  if (/\[workbuddyActive,\s*codebuddyCliActive,\s*codebuddyCnIdeActive\]\s*\.filter/.test(card)) {
    throw new Error("`activeProductCount` 又退回写死 3 个程序位");
  }
  return "programSlots 5 项统一派生，计数与徽标不可能分叉";
});



check("★ B2 账号页任何位置不得出现完整邮箱（回落链也不许）", () => {
  /* 安全相关：展示层已脱敏（`accountIdentity`），但**回落链绕过**了它 ——
     `nickname || email || uid` 在 nickname 为空时（新导入账号很常见）泄露完整邮箱，
     且切号向导标题 / 确认页 / toast 都会中招。 */
  const offenders = [];
  for (const abs of listSourceFiles()) {
    const code = stripComments(fs.readFileSync(abs, "utf8"));
    // 形如 `x.nickname || x.email || …` 的裸回落（同一个表达式里出现 email）。
    const re = /([A-Za-z_$][\w$.?]*)\.nickname\s*\|\|\s*[^;\n]{0,40}?\.email\s*\|\|/g;
    let m;
    while ((m = re.exec(code)) !== null) {
      offenders.push(`${path.relative(ROOT, abs)}: ${m[0].trim()}`);
    }
  }
  if (offenders.length) {
    throw new Error(
      `发现绕过脱敏的裸回落（nickname 空时会泄露完整邮箱）：\n    - ${offenders.join("\n    - ")}\n  ⇒ 一律改走 accountDisplayName / identityDisplayName`,
    );
  }
  // 两个收口函数必须都在（否则下一个人又会去写裸回落）。
  const card = fs.readFileSync(path.join(ROOT, "src/components/account-card.tsx"), "utf8");
  for (const fn of ["accountDisplayName", "identityDisplayName"]) {
    if (!new RegExp(`export function ${fn}\\(`).test(card)) {
      throw new Error(`缺少收口函数 \`${fn}\` —— 展示名与脱敏没有统一网关`);
    }
  }
  return "无裸回落 + 两个收口函数齐备";
});



check("★ 原型卡片四块结构：两平台卡片 = [可选竖条] → header → chips → metrics → actions", () => {
  /* 2026-10-12 用户要求「完全按照 `buddy-switch-prototype.html` 的账号卡片」。
     原型 `accountCard`（`:2496-2535`）+ `.acct`（`demo.css:294-343`）只有**四个块**：
       `.acct-top` → `.acct-chips` → `.acct-metrics` → `.acct-actions`（= `.progs` + 更多按钮）
     且 `.acct-top` **透明**（无底色、无水印），`.acct` 根上统一 `gap:10px; padding:13px 14px`。
     ⇒ 两平台**同一结构**（差异只允许是数据：WB 有今日 Token，Trae 用「到期」顶替）。
     变异：把任一卡的头部底色加回来 / 把 chips 塞回头部 / 把菜单搬回头部 ⇒ 本条变红。 */
  const cards = [
    ["src/components/account-card.tsx", "wbAccounts 卡片"],
    ["src/components/trae-account-card.tsx", "trae 卡片"],
  ];
  for (const [rel, label] of cards) {
    const code = stripComments(fs.readFileSync(path.join(ROOT, rel), "utf8"));
    // ① 卡片根：原型的内边距与块间距（`padding:13px 14px` / `gap:10px`）。
    if (!/px-3\.5 py-\[13px\]/.test(code)) {
      throw new Error(`${label} 卡片根缺少原型内边距 \`px-3.5 py-[13px]\``);
    }
    if (!/flex-col gap-2\.5/.test(code)) {
      throw new Error(`${label} 卡片根缺少原型块间距 \`gap-2.5\``);
    }
    // ② 头部透明（原型 `.acct-top` 没有底色，整张卡一个底色）。
    const header = /<header[\s\S]{0,300}?>/.exec(code);
    if (!header) throw new Error(`${label} 找不到 \`<header>\``);
    if (/bg-(primary|muted|card)\b/.test(header[0])) {
      throw new Error(`${label} 头部又出现了底色档位 —— 原型 \`.acct-top\` 是透明的`);
    }
    // ③ `.acct-chips` 是**独立块**（不是塞在头像右侧的第三行）。
    if (
      !/<div className="flex min-w-0 flex-wrap items-center gap-\[5px\]">\{statusChips\}<\/div>/.test(
        code,
      )
    ) {
      throw new Error(`${label} 缺少独立的 \`.acct-chips\` 块（状态标签被塞回头部？）`);
    }
    // ④ `.acct-actions` = 程序位行 + 更多菜单（菜单在**页脚**，不是头部）。
    if (
      !/<footer className="flex items-center gap-1\.5 border-t border-border pt-2\.5">[\s\S]{0,120}?\{programRow\}[\s\S]{0,60}?\{menu\}/.test(
        code,
      )
    ) {
      throw new Error(`${label} 页脚不是「程序位 + 更多菜单」—— 原型把菜单放在 \`.acct-actions\``);
    }
    // ⑤ 原型**没有**「大数字行 + 近期到期逐包列表」⇒ 不得回归。
    if (/expiringSoonTitle|section\.expiring|creditPacks/.test(code)) {
      throw new Error(`${label} 又出现了「大数字行 / 近期到期」块 —— 原型卡片只有四个块`);
    }
  }
  return "2 卡：透明头部 + 独立 chips 块 + 页脚 progs+menu";
});



check("★ B3 当前账号信号：竖条 + 徽章同读 isCurrentAccount，且头部**无**底色（原型 .acct-top 透明）", () => {
  /* 这条门禁原本断言「头部底色用 `isCurrentAccount`」—— 那是「底色/竖条/徽章三者同条件」。
     2026-10-12 按原型重排卡片后，**头部底色整块被删**（原型 `.acct-top` 是透明的，
     底色带把它变成了一条「页眉」，还把卡片切成两半）⇒ 原断言的前提消失。
     新判据钉住**仍在的信号**（竖条 + 徽章同读 `isCurrentAccount`）**并禁止底色回归** ——
     证伪能力不减：把竖条/徽章改回 `codebuddyCliActive` 会红，把底色档位加回来也会红。 */
  const card = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/account-card.tsx"), "utf8"),
  );
  // ① 左侧竖条：由 `isCurrentAccount` 门控（与徽章同信号）。
  if (!/\{isCurrentAccount \? \([\s\S]{0,200}?data-current-bar="true"/.test(card)) {
    throw new Error("左侧竖条不再由 `isCurrentAccount` 门控 —— 与徽章口径会分叉（B3）");
  }
  // ② 「当前登录」徽章：同一条件。
  if (!/const currentLoginBadge = isCurrentAccount \? \(/.test(card)) {
    throw new Error("「当前登录」徽章不再由 `isCurrentAccount` 门控（B3）");
  }
  // ③ 头部**不得**再出现底色档位：原型 `.acct-top` 透明，整张卡只有一个底色。
  const header = /<header[\s\S]{0,400}?>/.exec(card);
  if (!header) throw new Error("找不到账号卡 header");
  if (/bg-(primary|muted|card)\b/.test(header[0])) {
    throw new Error("头部又出现了底色档位 —— 原型 `.acct-top` 是透明的（B3）");
  }
  if (/codebuddyCliActive/.test(header[0])) {
    throw new Error("头部仍按 `codebuddyCliActive` 分档 —— 与竖条/徽章口径矛盾（B3）");
  }
  return "竖条/徽章同读 isCurrentAccount · 头部无底色";
});



check("★ B4 Trae 批量签到：部分失败要能「只重试失败项」", () => {
  /* 原型 P1-2：部分失败态必须给出「只重试失败项」的出口。
     WB 侧早有（`AccountsPage::batchCheckin(ids?)` 返回 `failedIds`），
     Trae 侧原先只汇总 `result.failed` **计数**、不留 id ⇒ 用户只能把成功的一起重跑。 */
  const src = stripComments(
    fs.readFileSync(path.join(ROOT, "src/pages/TraeAccountsPage.tsx"), "utf8"),
  );
  const fn = /async function batchCheckin\([\s\S]*?\n  \}/.exec(src);
  if (!fn) throw new Error("找不到 Trae 的 `batchCheckin`");
  // ① 必须能接收一批 id（重试路径）。
  if (!/async function batchCheckin\(userIds\?: string\[\]\)/.test(fn[0])) {
    throw new Error("`batchCheckin` 不接受 id 列表 —— 无法「只重试失败项」");
  }
  // ② 必须从逐条结果里**挑出失败 id**（不能只有计数）。
  if (!/results[\s\S]{0,160}?\.filter\(\(row\) => !row\.ok/.test(fn[0])) {
    throw new Error("未从 `results` 里过滤失败项（`failed` 只是计数，定位不到要重试谁）");
  }
  // ③ 必须把失败名单接回递归调用。
  if (!/batchCheckin\(failedIds\)/.test(fn[0])) {
    throw new Error("重试 action 没有回传 `failedIds`");
  }
  // ④ 两处 toast 都要带 action（全失败 / 部分失败）。
  const withAction = (fn[0].match(/action: retryAction/g) || []).length;
  if (withAction < 2) {
    throw new Error(`只有 ${withAction} 处 toast 带了重试出口（全失败与部分失败都该给）`);
  }
  return "可传 id + 从 results 过滤失败 + 两处 toast 都带出口";
});



check("★ D1 分叉组必须有**常驻**分歧提示（不只靠 hover 的 title）", () => {
  /* 原型 `demo-app.js:1377` 的 `.bk-warn role=alert` 是常驻的；
     真实实现只挂在按钮 `title=` ⇒ 没人会为了读一句话去 hover 每个按钮。 */
  const src = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/sessions/session-replica-view.tsx"), "utf8"),
  );
  if (!/group\.status === "diverge"[\s\S]{0,400}?<Alert role="alert"/.test(src)) {
    throw new Error("分叉组没有常驻的 `role=\"alert\"` 提示（D1：hover 才可见等于没有）");
  }
  if (!/sessions\.unify\.hint/.test(src)) {
    throw new Error("常驻提示没有承载 `sessions.unify.hint` 文案");
  }
  // title 保留（键盘/读屏用户），但不能是唯一载体。
  if (!/title=\{t\("sessions\.unify\.hint"\)\}/.test(src)) {
    throw new Error("按钮的 `title` 提示被删了（应与常驻提示并存）");
  }
  return "Alert role=alert 常驻 + title 并存";
});



check("★ D2 未分叉组必须常驻写明「同步是加法」", () => {
  /* 用户对「同步」最大的恐惧是**被覆盖**；只挂在 title= 上等于没说。
     判据含**文案必须含「加法」**——这是原型的要求，不是措辞偏好。 */
  const src = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/sessions/session-replica-view.tsx"), "utf8"),
  );
  if (!/data-sync-additive-note/.test(src)) {
    throw new Error("未分叉组没有常驻的加法说明（D2）");
  }
  if (!/sessions\.sync\.additiveNote/.test(src)) {
    throw new Error("常驻说明未使用 `sessions.sync.additiveNote` 词条");
  }
  for (const [file, needle] of [
    ["src/locales/domains/sessions.zh.ts", "加法"],
    ["src/locales/domains/sessions.en.ts", "additive"],
  ]) {
    const loc = stripComments(fs.readFileSync(path.join(ROOT, file), "utf8"));
    const entry = /"sessions\.sync\.additiveNote":\s*"([^"]*)"/.exec(loc);
    if (!entry) throw new Error(`${file} 缺 sessions.sync.additiveNote`);
    if (!entry[1].includes(needle)) {
      throw new Error(`${file} 的 additiveNote 文案不含「${needle}」—— 原型要求显式说「加法」`);
    }
  }
  return "常驻说明 + 中英文案均含「加法/additive」";
});
}
module.exports = { register };
