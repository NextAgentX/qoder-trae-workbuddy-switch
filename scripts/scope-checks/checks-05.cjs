// B6 物理拆分（纯搬移，断言/执行顺序不变）：scope 注册表检查分组 05（原文件 check#117..#145）。
const S = require("./_shared.cjs");
function register() {
  const { fs, path, ts, ROOT, MULTI_FILE_SOURCES, readAggregatedSource, readMovedModuleSource, readSessionRsSource, STUBS, presetWin, loadTs, scope, registry, useScopeMod, passed, failures, check, stripComments, listSourceFiles, enclosingBraces, readCode, WB_PAGE, TRAE_PAGE, CATALOG_SOURCE, CATALOG_BAR, WB_GUIDE, TRAE_GUIDE, WB_LOCALE_ZH, TRAE_LOCALE_ZH, SHARED_LOCALE_ZH, localeValue, P10_TAURI_COMMANDS, P10_TAURI_LIB, P10_SERVER_API, P10_SERVER_MAIN, P10_CATALOG_RS, P10_CATALOG_PROBE_RS, P10_TRAE_MODEL_LIST, P10_CATALOG_SOURCE, p10StubT, typesMod, MODEL_TABLE, WB_MODEL_LIST, TRAE_MODEL_LIST, SHARED_LOCALE_EN, GW_SRC_DIR, GW_DISABLED_RS, GW_MODELS_RS, GW_CHAT_RS, GW_MESSAGES_RS, GW_TRAE_ROUTES_RS, GW_TRAE_PAYLOAD_RS, usesSharedIsDisabled, snippetsMod, echoT, SNIPPET_BASE, paletteLib, scopeShortcutsLib, paletteActionsLib, shortcutPrefLib, drawerTabLib, aggregateModeLib, firstRunLib, accountSearchLib, PALETTE_LIB, PALETTE_COMPONENT, FIRST_RUN_COMPONENT, APP_SETTINGS, APP_TSX, FOUR_SCOPES, REAL_SCOPES, TEN_SCOPES, memStorage, paletteCtx, fnBody, RECYCLE_BIN, RECYCLE_BIN_LOCALE_ZH, RECYCLE_BIN_LOCALE_EN, UNDO_TOAST, SHELL_LOCALE_ZH, SHELL_LOCALE_EN, sliceFrom, makeToastStub, loadUndoToastRuntime, undoToastHarness, COMPANION_RS, COMPANION_CAP, COMPANION_APP, COMPANION_LIB_TS, COMMANDS_RS, TAURI_CONF, MAIN_TSX, TRAY_RS, readJson, rustFnBody, COMPANION_ROW, COMPANION_UI_FORBIDDEN, COMPANION_VISIBILITY_TS, BACKUP_PREVIEW, BACKUP_SECTION, BACKUP_SUBNAV, BACKUP_SELECTION, APP_SETTINGS_SNAPSHOT, BACKUP_LOCALE_ZH, BACKUP_LOCALE_EN, BACKUP_RS, BACKUP_SECTIONS_RS, EXPORT_IMPORT_RS, CONFIG_RS, BACKGROUND_RS, TAURI_LIB_RS, SERVER_MAIN_RS, P5_PRODUCT_RS, P5_REGION_RS, P5_ACCOUNT_RS, P5_PROGRAMS_RS, P5_POOL_MOD_RS, P5_API_TS, P5_SERVER_RS, P5_API_CONTRACT_CJS, programSlotIds, P5_TRAE_ACCOUNT_RS, P5_SCHEDULER_RS, RECYCLE_SHEET, RECYCLE_ZH, RECYCLE_EN, P5_TRASH_IT, SESSIONS_PAGE, TRAE_SESSIONS_PAGE, SESSIONS_LOCALE_ZH, SESSIONS_LOCALE_EN, SESSION_REPLICAS_LIB, SESSION_REPLICA_VIEW, SESSION_RS, RESTART_CONFIRM_DIALOG, SWITCH_ACCOUNT_DIALOG, WB_ACCOUNTS_LOCALE_ZH, WB_ACCOUNTS_LOCALE_EN, SOURCE_ACCOUNT_PICKER, MIGRATION_SUMMARY, SESSION_TREE_LIB, USAGE_CHARTS, USAGE_CAPTION, USAGE_COMPONENTS, WB_LOCALE_EN, WB_OVERVIEW_ZH, usageSource, stubComponent, loadUsageComponent, collectElements } = S;


check("★ P6 T04 撤销失败**不静默** + 连续删多个各自独立（创建时不传固定 id）", () => {
  /* 变异：撤销失败吞掉异常（不 `toast.error`）/ 创建时传**固定** id（多条互相覆盖）⇒ 变红。 */
  const code = readCode(UNDO_TOAST);
  if (!/toast\.error\(/.test(code)) throw new Error("撤销失败未走 `toast.error`（静默失败）");
  if (!/catch\b/.test(code)) throw new Error("`showUndoToast` 未捕获 `undo` 的异常");
  /* 创建 toast 时**不得**带**字符串字面量** id（那会让第二次删除覆盖第一条的撤销）。
     就地更新用的是捕获到的变量 `id`（`{ id }`），不是字面量 ⇒ 不触发。 */
  if (/\bid\s*:\s*["'`]/.test(code)) {
    throw new Error("创建撤销 toast 时传了**固定 id** —— 连续删多个会互相覆盖（撤销丢失）");
  }
  return "失败 toast.error · 创建不带固定 id";
});



check("★ P6 T04 假承诺红线：文案写「可撤销」且**不得**出现「已永久删除」（那是 purge 语义）", () => {
  /* 变异②：把撤销标题改成「已永久删除」⇒ 本条变红。
     依据（§1.4 / 任务硬约束 2）：走 `account_restore` 就写「已删除，可撤销」；「永久删除」
     是 `recycleBin.purge` 的语义，写在这里 = 与实际能力不符的假承诺。 */
  const zh = localeValue(SHELL_LOCALE_ZH, "undo.deletedTitle");
  const en = localeValue(SHELL_LOCALE_EN, "undo.deletedTitle");
  if (!/撤销/.test(zh)) throw new Error(`撤销标题未写「可撤销」：${zh}`);
  if (!/undo/i.test(en)) throw new Error(`撤销 en 标题未写 undo：${en}`);
  return `zh「${zh}」/ en「${en}」`;
});



check("★ P6 T04 不许「让用户以为没救了」：撤销文案**不得**暗示「过期即永久删除」", () => {
  /* 变异③：让文案暗示「过期即永久删除」⇒ 变红。
     依据（§1.4 / 任务硬约束 4）：超时后账号**仍在回收站**（不是「窗口过了就永久删除」）；
     把「还有救」说成「没救了」是与假承诺同类的误导。 */
  const FORBIDDEN = [
    "永久删除",
    "永久",
    "不可恢复",
    "无法恢复",
    "没救了",
    "过期即",
    "过期后",
    "permanently",
    "cannot be undone",
    "cannot be restored",
    "expired",
  ];
  const keys = ["undo.deletedTitle", "undo.batchTitle", "undo.action", "undo.undone", "undo.failedTitle"];
  for (const rel of [SHELL_LOCALE_ZH, SHELL_LOCALE_EN]) {
    for (const key of keys) {
      const value = localeValue(rel, key);
      for (const bad of FORBIDDEN) {
        if (value.includes(bad)) {
          throw new Error(
            `${path.basename(rel)} ${key} 含「${bad}」—— 暗示「过期即永久删除」，会让用户以为没救了：${value}`,
          );
        }
      }
    }
  }
  return `${keys.length} 键 × 2 语言无「永久 / 不可恢复 / 过期」措辞`;
});



check("★ P6 T04 撤销词条 zh + en 同步（逐键对齐，含 5 个 undo.* 键）", () => {
  const keysOf = (rel) =>
    new Set([...fs.readFileSync(path.join(ROOT, rel), "utf8").matchAll(/"([^"]+)"\s*:/g)].map((m) => m[1]));
  const zk = keysOf(SHELL_LOCALE_ZH);
  const ek = keysOf(SHELL_LOCALE_EN);
  for (const k of zk) if (!ek.has(k)) throw new Error(`en 缺键 ${k}`);
  for (const k of ek) if (!zk.has(k)) throw new Error(`zh 缺键 ${k}`);
  const want = ["undo.deletedTitle", "undo.batchTitle", "undo.action", "undo.undone", "undo.failedTitle"];
  for (const key of want) {
    if (!zk.has(key)) throw new Error(`zh 缺键 ${key}`);
    if (!ek.has(key)) throw new Error(`en 缺键 ${key}`);
  }
  return `shell zh=en（${zk.size} 键，含 undo.* ${want.length} 键）`;
});



check("★ P6 T04 独立①（运行时）：点「撤销」真的调用 `undo`（不是只关 toast）", () => {
  /* 变异①：把 `onClick` 里的 `await input.undo()` 删掉（只 `event.preventDefault()`）⇒ 本条红。
     依据：静态断言只能看到 `accountRestore(` 的**文本**，看不到「点了会不会跑」。 */
  const { mod, calls } = undoToastHarness();
  let restored = 0;
  mod.showUndoToast({
    title: "已删除，可撤销",
    undoLabel: "撤销",
    undoneTitle: "已恢复",
    undo: () => {
      // 同步副作用：`onClick` 里 `input.undo()` 在首个 `await` 前被**同步**调用 ⇒ 可同步断言。
      restored += 1;
      return Promise.resolve();
    },
  });
  const created = calls.find((c) => c.fn === "success");
  if (!created) throw new Error("`showUndoToast` 未调用 `toast.success`");
  if (created.options.duration !== mod.UNDO_TOAST_DURATION_MS) {
    throw new Error(`撤销 toast 的 duration ≠ UNDO_TOAST_DURATION_MS（实为 ${created.options.duration}）`);
  }
  const action = created.options.action;
  if (!action || typeof action.onClick !== "function") {
    throw new Error("撤销 toast 未挂 `action.onClick`（没有可点的撤销）");
  }
  if (action.label !== "撤销") throw new Error(`撤销按钮文案未用 undoLabel：${action.label}`);
  action.onClick({ preventDefault() {} });
  if (restored !== 1) {
    throw new Error(`点「撤销」后 undo 调用次数 = ${restored}（应 1）—— 只关 toast 不恢复 = 假撤销`);
  }
  return "运行时：onClick ⇒ undo 被调用 1 次";
});



check("★ P6 T04 独立②（运行时）：连删 3 条 ⇒ 3 条独立 toast（创建不带固定 id，互不覆盖）", () => {
  /* 变异②：`showUndoToast` 里给 `toast.success` 传固定 `id: "undo"` ⇒ 第 2 次覆盖第 1 条 ⇒ 本条红。 */
  const { mod, calls } = undoToastHarness();
  const hits = [0, 0, 0];
  for (let i = 0; i < 3; i += 1) {
    mod.showUndoToast({
      title: `已删除 ${i}`,
      undoLabel: "撤销",
      undoneTitle: "已恢复",
      undo: () => {
        hits[i] += 1;
        return Promise.resolve();
      },
    });
  }
  const created = calls.filter((c) => c.fn === "success");
  if (created.length !== 3) throw new Error(`3 次删除应产生 3 条 toast，实际 ${created.length}`);
  for (const c of created) {
    if (c.options && Object.prototype.hasOwnProperty.call(c.options, "id")) {
      throw new Error("创建撤销 toast 时带固定 id —— 连续删多个会互相覆盖（撤销丢失）");
    }
  }
  created[1].options.action.onClick({ preventDefault() {} });
  if (hits[0] !== 0 || hits[1] !== 1 || hits[2] !== 0) {
    throw new Error(`点第 2 条撤销影响了其它条：hits = ${hits.join(",")}`);
  }
  return "3 条 toast · 无固定 id · 点第 2 条只触发第 2 条";
});



check("★ P6 T04 独立③（运行时）：撤销失败 ⇒ `toast.error` + 复用同一 toast id（不静默）", () => {
  /* 变异③：把 `catch` 里的 `toast.error(...)` 删掉（吞异常）⇒ 本条红。 */
  const { mod, calls } = undoToastHarness();
  mod.showUndoToast({
    title: "已删除",
    undoLabel: "撤销",
    undoneTitle: "已恢复",
    // 同步抛：与生产里 `await input.undo()` 的 rejection 走**同一个 catch 分支**。
    undo: () => {
      throw new Error("回收站中没有该账号");
    },
  });
  const created = calls.find((c) => c.fn === "success");
  if (!created) throw new Error("`showUndoToast` 未调用 `toast.success`");
  created.options.action.onClick({ preventDefault() {} });
  const failed = calls.find((c) => c.fn === "error");
  if (!failed) throw new Error("撤销失败未走 `toast.error` —— 静默失败，用户会以为恢复了");
  if (failed.options.id !== created.id) {
    throw new Error("失败反馈未就地复用同一 toast id（应把原 toast 变成 error）");
  }
  return "失败 ⇒ toast.error（复用 id，不静默）";
});



check("★ P6 T04 独立④：键一致性（WB）—— 删除键 `a.id` == 撤销键，scope 由同一 `region` 派生", () => {
  /* 变异④：把撤销键改成 `a.uid`（或删除键改成别的）⇒ 本条红。
     依据：删除与恢复必须传**同一个 key**，否则「点了撤销恢复不了」（真 bug）。 */
  const wb = readCode(WB_PAGE);
  if (!/deleteAccountStore\(a\.id,\s*region\)/.test(wb)) {
    throw new Error("WB 单删未用 `a.id` + `region`（键或库与撤销可能不一致）");
  }
  if (!/offerUndo\(\[a\.id\]/.test(wb)) {
    throw new Error("WB 单删的撤销键不是 `a.id` —— 与删除键不一致 ⇒ 恢复不了");
  }
  if (!/const scope = scopeOf\("workbuddy",\s*region\)/.test(wb)) {
    throw new Error("WB 的 `scope` 未由**同一个** `region` 派生 ⇒ 删 / 恢可能落不同库");
  }
  const block = sliceFrom(wb, "function offerUndo", 900);
  if (!/api\.accountRestore\(scope,\s*key\)/.test(block)) {
    throw new Error("WB 撤销未调 `api.accountRestore(scope, key)`");
  }
  /* 后端谓词：软删除 / 恢复**共用** `resolve_account_key`（`id || uid`）⇒ 传 `id` 两边都命中。 */
  const core = readCode("crates/buddy-switch-core/src/modules/account.rs");
  if (!/fn trash_account_for[\s\S]{0,500}resolve_account_key\(account,\s*key\)/.test(core)) {
    throw new Error("后端软删除未用 `resolve_account_key`（与恢复谓词可能不一致）");
  }
  if (!/fn restore_account_for[\s\S]{0,600}resolve_account_key\(&entry\.account,\s*key\)/.test(core)) {
    throw new Error("后端恢复未用 `resolve_account_key`（与软删除谓词可能不一致）");
  }
  return "WB：删 a.id / 恢 a.id · 同一 region · 后端共用 resolve_account_key";
});



check("★ P6 T04 独立⑤：键一致性（Trae）—— 删除键 `target.userId` == 撤销键，region 同源", () => {
  /* 变异④：把撤销键改成 `target.id`（Trae 账号**没有** id）⇒ 本条红。 */
  const trae = readCode(TRAE_PAGE);
  if (!/api\.traeDeleteAccount\(target\.userId,\s*false,\s*variant\)/.test(trae)) {
    throw new Error("Trae 单删未用 `target.userId` + `variant`");
  }
  if (!/offerUndo\(\[target\.userId\]/.test(trae)) {
    throw new Error("Trae 单删的撤销键不是 `target.userId` —— 与删除键不一致 ⇒ 恢复不了");
  }
  if (!/const scope = scopeOf\("trae",\s*variant\)/.test(trae)) {
    throw new Error("Trae 的 `scope` 未由**同一个** `variant` 派生 ⇒ 删 / 恢可能落不同区域");
  }
  const block = sliceFrom(trae, "function offerUndo", 900);
  if (!/api\.accountRestore\(scope,\s*key\)/.test(block)) {
    throw new Error("Trae 撤销未调 `api.accountRestore(scope, key)`");
  }
  /* 后端谓词：软删除 / 恢复**共用** `resolve_user_id`（Trae 的稳定键 = userId）。 */
  const core = readCode("crates/buddy-switch-core/src/modules/trae/account.rs");
  if (!/fn trash_for_region[\s\S]{0,500}resolve_user_id\(account\)\s*==\s*user_id/.test(core)) {
    throw new Error("Trae 软删除未用 `resolve_user_id == user_id`（与恢复谓词可能不一致）");
  }
  if (!/fn restore_for_region[\s\S]{0,500}resolve_user_id\(&entry\.account\)\s*==\s*user_id/.test(core)) {
    throw new Error("Trae 恢复未用 `resolve_user_id == user_id`（与软删除谓词可能不一致）");
  }
  /* 区域同源：删除把变体折叠成 `variant.region()`，恢复把 scope 解析成 region —— 两者必须同 region。 */
  const handlers = readCode("crates/buddy-switch-core/src/modules/trae/handlers.rs");
  if (!/fn delete_account_for[\s\S]{0,500}account::delete_for\(variant,\s*user_id,\s*delete_profile\)/.test(handlers)) {
    throw new Error("Trae 删除未走 `delete_for(variant, …)`（区域来源不明）");
  }
  if (!/fn delete_for[\s\S]{0,200}trash_for_region\(variant\.region\(\),\s*user_id\)/.test(core)) {
    throw new Error("Trae 删除未把变体折叠成 `variant.region()` —— 区域可能与恢复不一致");
  }
  return "Trae：删 userId / 恢 userId · 同一 variant→region · 后端共用 resolve_user_id";
});



check("★ P6 T04 独立⑥：批量删后撤销恢复**全部**（两页都遍历全部 keys，不是只恢复第一个）", () => {
  /* 变异⑤：把 `for (const key of keys)` 改成 `keys[0]`（只恢复第一个）⇒ 本条红。 */
  const wb = readCode(WB_PAGE);
  const trae = readCode(TRAE_PAGE);
  if (!/offerUndo\(\s*deleted\.map\(\(a\)\s*=>\s*a\.id\)/.test(wb)) {
    throw new Error("WB 批删未把所有被删账号的 `id` 交给 offerUndo");
  }
  if (!/offerUndo\(\s*deleted\.map\(\(account\)\s*=>\s*account\.userId\)/.test(trae)) {
    throw new Error("Trae 批删未把所有被删账号的 `userId` 交给 offerUndo");
  }
  for (const rel of [WB_PAGE, TRAE_PAGE]) {
    const block = sliceFrom(readCode(rel), "function offerUndo", 900);
    if (!/for \(const key of keys\)/.test(block)) {
      throw new Error(`${path.basename(rel)} 撤销未遍历全部 keys（批删只恢复第一个 = 假承诺）`);
    }
  }
  return "两页批删撤销都遍历全部 keys（恢复全部）";
});



check("★ P6 T04 独立⑦：超时后账号**仍在回收站**（toast 时长 ≪ 30 天留存；撤销逻辑不触发任何删除）", () => {
  /* 变异⑥：让 `undo-toast.ts` 引用 `purge` / `trash_clear`（超时即永久删除）⇒ 本条红。
     依据（§1.4）：toast 的 `duration` 只决定**停留多久**，与「账号会不会被永久删除」无关 ——
     超时后账号**仍在回收站**（后端 30 天留存），可随时恢复。 */
  const { mod, calls } = undoToastHarness();
  mod.showUndoToast({ title: "T", undoLabel: "U", undoneTitle: "D", undo: () => Promise.resolve() });
  const created = calls.find((c) => c.fn === "success");
  const duration = created.options.duration;
  if (duration !== mod.UNDO_TOAST_DURATION_MS) {
    throw new Error(`toast duration ≠ UNDO_TOAST_DURATION_MS（${duration}）`);
  }
  // ① 撤销路径**不得**含删除 / 永久删除 / 清空回收站（超时只让 toast 消失，不删账号）。
  const undoCode = readCode(UNDO_TOAST);
  for (const bad of ["accountPurge", "account_purge", "purge", "trashClear", "trash_clear", "removeAccount"]) {
    if (new RegExp(`\\b${bad}\\b`).test(undoCode)) {
      throw new Error(`\`undo-toast.ts\` 出现「${bad}」—— 撤销路径不应含删除 / 永久删除`);
    }
  }
  // ② 后端留存窗口 = 30 天；toast 时长（8s）远小于它 ⇒ 超时后账号仍在。
  const RETENTION_MS = 30 * 24 * 60 * 60 * 1000;
  if (!(duration < RETENTION_MS)) {
    throw new Error(`toast 时长（${duration}ms）不小于后端留存（${RETENTION_MS}ms）—— 超时可能已过期`);
  }
  for (const rel of [
    "crates/buddy-switch-core/src/modules/account.rs",
    "crates/buddy-switch-core/src/modules/trae/account.rs",
  ]) {
    const core = readCode(rel);
    if (!/TRASH_RETENTION_MS:\s*i64\s*=\s*30\s*\*\s*24\s*\*\s*60\s*\*\s*60\s*\*\s*1000/.test(core)) {
      throw new Error(`${rel} 的 TRASH_RETENTION_MS 不是 30 天`);
    }
    if (!/entries\.retain\(\|entry\| entry\.expires_at > now\)/.test(core)) {
      throw new Error(`${rel} 的留存清理条件不是「expires_at > now」（过期才清）`);
    }
  }
  return `toast ${duration}ms ≪ 留存 30 天 · 撤销路径无 purge · 过期才清`;
});



check("★ P6 T04 独立⑧（运行时）：连点「撤销」两次 ⇒ 恢复只跑一次（防重入，不重复打后端）", () => {
  /* 变异：删掉 `if (running) return;` 重入护栏 ⇒ 连点两次会把后端打两次 ⇒ 本条红。
     为什么重要：后端 `restore_account_for` 第二次会 `Err`（回收站已没有该账号）⇒ 若重入，
     用户会先看到「已恢复」再看到「撤销失败」，自相矛盾。 */
  const { mod, calls } = undoToastHarness();
  let restored = 0;
  mod.showUndoToast({
    title: "已删除",
    undoLabel: "撤销",
    undoneTitle: "已恢复",
    undo: () => {
      restored += 1;
      return Promise.resolve();
    },
  });
  const created = calls.find((c) => c.fn === "success");
  const onClick = created.options.action.onClick;
  onClick({ preventDefault() {} });
  onClick({ preventDefault() {} }); // 连点第二次（仍在同一次同步执行内 ⇒ finally 尚未复位 running）
  if (restored !== 1) {
    throw new Error(`连点两次「撤销」后 undo 调用次数 = ${restored}（应 1）—— 重入会重复打后端`);
  }
  return "连点两次 ⇒ undo 只跑一次";
});



check("★ P6 动作扩展点：collectPaletteActions 含基础动作；重复注册按 id 去重（★ P7 接口）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  const ids = paletteActionsLib.collectPaletteActions().map((a) => a.id);
  for (const want of ["refresh-scope", "add-account", "open-data-dir"]) {
    if (!ids.includes(want)) throw new Error(`基础动作缺 ${want}`);
  }
  paletteActionsLib.registerPaletteActions([
    { id: "refresh-scope", titleKey: "palette.action.refresh", run: () => {} },
  ]);
  if (paletteActionsLib.collectPaletteActions().filter((a) => a.id === "refresh-scope").length !== 1) {
    throw new Error("重复注册未按 id 去重");
  }
  paletteActionsLib.registerPaletteActions([
    { id: "p7-export", titleKey: "palette.action.refresh", run: () => {} },
  ]);
  if (!paletteActionsLib.collectPaletteActions().some((a) => a.id === "p7-export")) {
    throw new Error("注册新动作失败 —— P7 的扩展点不通");
  }
  if (!/collectPaletteActions\(/.test(readCode(PALETTE_COMPONENT))) {
    throw new Error("面板没有合并 `collectPaletteActions()` —— P7 的动作进不来");
  }
  return `${ids.length} 个基础动作 · 去重 · 新动作可注册 · 面板已合并`;
});



check("★ P6 快捷键偏好：默认开、写关读关、写开读开（storage 不可用也不崩）", () => {
  if (shortcutPrefLib.readShortcutsEnabled(undefined) !== true) throw new Error("缺失存储应默认开启");
  const mem = memStorage();
  shortcutPrefLib.writeShortcutsEnabled(mem, false);
  if (shortcutPrefLib.readShortcutsEnabled(mem) !== false) throw new Error("写关后读回应为 false");
  shortcutPrefLib.writeShortcutsEnabled(mem, true);
  if (shortcutPrefLib.readShortcutsEnabled(mem) !== true) throw new Error("写开后读回应为 true");
  const boom = {
    getItem: () => {
      throw new Error("disabled");
    },
    setItem: () => {
      throw new Error("disabled");
    },
  };
  if (shortcutPrefLib.readShortcutsEnabled(boom) !== true) throw new Error("存储抛异常应吞掉并默认开");
  shortcutPrefLib.writeShortcutsEnabled(boom, false); // 不应抛
  return "默认开 / 写关读关 / 写开读开 / 异常安全";
});



check("★ issue #49 抽屉页签记忆：每账号一键 · 记住的不可用则回落第一枚 · 回落不写盘", () => {
  /* 需求 R1–R5（`src/lib/drawer-tab-preference.ts`）：关闭抽屉再打开同一账号要回到上次的页签。
     可证伪点：
     ① 键里**必须带作用域**（同一 uid 在国内版 / 国际版是两个账号）⇒ 两个账号各记各的；
     ② 记住的页签当前不可用（如没有资源包）⇒ 回落**渲染顺序第一枚**；
     ③ 回落**不改写**记忆（资源包回来后仍应回到「积分」）；
     ④ 存储不可用 / 值非法 ⇒ 当没记住（不崩、不假装）。 */
  const mem = memStorage();
  if (drawerTabLib.readDrawerTab(mem, "wb-cn:1") !== null) {
    throw new Error("没写过的账号应读到 null（不假装记住）");
  }
  drawerTabLib.writeDrawerTab(mem, "wb-cn:1", "credits");
  drawerTabLib.writeDrawerTab(mem, "wb-cn:2", "checkin");
  if (drawerTabLib.readDrawerTab(mem, "wb-cn:1") !== "credits") throw new Error("账号 1 应记住 credits");
  if (drawerTabLib.readDrawerTab(mem, "wb-cn:2") !== "checkin") throw new Error("账号 2 应记住 checkin");
  // 键形态：前缀 + `${scope}:${id}`（版本化前缀，语义若变可换键）
  if (mem.getItem("buddy-switch:v1:drawer-tab:wb-cn:1") !== "credits") {
    throw new Error("键必须是 `buddy-switch:v1:drawer-tab:<scope>:<id>`");
  }
  // 非法值 / 空账号键 ⇒ null
  mem.setItem(drawerTabLib.drawerTabKey("wb-cn:9"), "bogus");
  if (drawerTabLib.readDrawerTab(mem, "wb-cn:9") !== null) throw new Error("非法值应读到 null");
  if (drawerTabLib.readDrawerTab(mem, "") !== null) throw new Error("空账号键应读到 null");
  // R3：记住的可用 ⇒ 用它；不可用 ⇒ 第一枚可用
  if (drawerTabLib.resolveDrawerTab("credits", ["overview", "credits"]) !== "credits") {
    throw new Error("记住的页签可用时应原样使用");
  }
  if (drawerTabLib.resolveDrawerTab("credits", ["overview", "checkin"]) !== "overview") {
    throw new Error("记住的页签不可用时应回落渲染顺序第一枚");
  }
  if (drawerTabLib.resolveDrawerTab(null, ["overview", "checkin"]) !== "overview") {
    throw new Error("没有记忆时应落到第一枚可用页签");
  }
  if (drawerTabLib.resolveDrawerTab("snapshot", []) !== drawerTabLib.DEFAULT_DRAWER_TAB) {
    throw new Error("没有可用页签时应落默认值");
  }
  // R4：回落**不擦除**记忆
  const before = mem.getItem(drawerTabLib.drawerTabKey("wb-cn:1"));
  drawerTabLib.resolveDrawerTab("credits", ["overview"]);
  if (mem.getItem(drawerTabLib.drawerTabKey("wb-cn:1")) !== before) {
    throw new Error("回落只决定「这次显示哪一枚」，不得改写记忆");
  }
  // 存储抛异常：读 ⇒ null，写 ⇒ 不抛
  const boom = {
    getItem: () => {
      throw new Error("disabled");
    },
    setItem: () => {
      throw new Error("disabled");
    },
  };
  if (drawerTabLib.readDrawerTab(boom, "wb-cn:1") !== null) throw new Error("存储异常应读成 null");
  drawerTabLib.writeDrawerTab(boom, "wb-cn:1", "credits");
  // 三个调用点都必须传身份键（漏传在 tsc 阶段也会红 —— 属性是必填的）
  for (const page of ["AccountsPage.tsx", "TraeAccountsPage.tsx", "QoderAccountsPage.tsx"]) {
    const code = readCode(`src/pages/${page}`);
    if (!/accountKey=\{detail \?/.test(code)) {
      throw new Error(`${page} 没给抽屉传 \`accountKey\` —— 页签记忆会退化成「不记忆」`);
    }
  }
  return "每账号一键 · 可用则用 / 不可用回落 · 回落不写盘 · 异常安全 · 三处调用点已传键";
});



check("★ 聚合视图模式（分组 / 平铺）记住选择：默认 group · 非法值回落 · 页面走 hook", () => {
  /* 可证伪点：
     ① 缺失键 ⇒ group（不是空白 / 未定义）；
     ② 写 flat 后读回 flat，且键名逐字 `buddy-switch:v1:aggregate-view-mode`（换键即静默失联）；
     ③ 非法值（手改 / 旧版本残留）⇒ 回落 group，不崩；
     ④ 页面**必须**用 `useAggregateMode()`，且不得再本地声明 `type AggregateMode`
        —— 两处定义会漂移：lib 加了新模式、页面还按旧的两值判断。 */
  const mem = memStorage();
  if (aggregateModeLib.readAggregateMode(mem) !== "group") throw new Error("缺失键应默认 group");
  aggregateModeLib.writeAggregateMode(mem, "flat");
  if (aggregateModeLib.readAggregateMode(mem) !== "flat") throw new Error("写入 flat 后应读回 flat");
  if (mem.getItem("buddy-switch:v1:aggregate-view-mode") !== "flat") {
    throw new Error("键必须是 `buddy-switch:v1:aggregate-view-mode`");
  }
  mem.setItem("buddy-switch:v1:aggregate-view-mode", "sideways");
  if (aggregateModeLib.readAggregateMode(mem) !== "group") throw new Error("非法值应回落 group");
  const boom = {
    getItem: () => {
      throw new Error("disabled");
    },
    setItem: () => {
      throw new Error("disabled");
    },
  };
  if (aggregateModeLib.readAggregateMode(boom) !== "group") throw new Error("存储异常应读成 group");
  aggregateModeLib.writeAggregateMode(boom, "flat"); // 不应抛
  const page = readCode("src/pages/AggregateAccountsPage.tsx");
  if (!/useAggregateMode\(\)/.test(page)) {
    throw new Error("聚合页没有用 `useAggregateMode()` —— 分组/平铺的选择不会被记住");
  }
  if (/type AggregateMode\s*=/.test(page)) {
    throw new Error("聚合页又本地声明了 `AggregateMode` —— 与 lib 两处定义会漂移");
  }
  if (!/subscribeAggregateModeStorage\(\)/.test(page)) {
    throw new Error(
      "聚合页没有订阅 `subscribeAggregateModeStorage()` —— 跨标签不同步，且 tsc 抓不到（import 可一并删掉）",
    );
  }
  return "默认 group · 写读一致 · 非法值/异常回落 · 页面走 hook + 订阅且无本地类型";
});



check("★ 聚合视图模式：注册订阅的两个方向（存储不可用保留内存 / 可用时同步外部值）", () => {
  /* 可证伪点（两个方向都必须成立，否则修一头坏一头）：
     A. 存储抛异常时**无条件**清缓存 ⇒ `readAggregateMode` 回落 `group` ⇒ 把用户刚选的
        `flat` 悄悄重置（P9 回归）。用假 `window` 跑真代码：写盘失败 → 注册订阅 → 仍须 flat。
     B. 反过来，若怕 A 而**永不清缓存** ⇒ 别的标签写的值永远读不到，跨标签同步失效。
        所以还要验：盘上是 flat、内存是 group 时，注册订阅后快照须变成 flat。 */
  /* ── A：存储不可用 ⇒ 保留内存值 ── */
  global.window = {
    localStorage: {
      getItem() {
        throw new Error("storage disabled");
      },
      setItem() {
        throw new Error("storage disabled");
      },
    },
    addEventListener() {},
    removeEventListener() {},
  };
  try {
    aggregateModeLib.setAggregateMode("flat"); // 写盘失败，但内存应为 flat
    const off = aggregateModeLib.subscribeAggregateModeStorage();
    const [mode] = aggregateModeLib.useAggregateMode(); // STUB 的 useSyncExternalStore 直接取快照
    off();
    if (mode !== "flat") {
      throw new Error(`A: 存储不可用时注册订阅把内存值重置成了 ${mode} —— 用户的平铺选择被吞`);
    }
  } finally {
    delete global.window;
  }
  /* ── B：存储可用 ⇒ 读到别的标签写的值 ── */
  const disk = new Map([["buddy-switch:v1:aggregate-view-mode", "group"]]);
  global.window = {
    localStorage: {
      getItem: (key) => (disk.has(key) ? disk.get(key) : null),
      setItem: (key, value) => {
        disk.set(key, value);
      },
    },
    addEventListener() {},
    removeEventListener() {},
  };
  try {
    aggregateModeLib.setAggregateMode("group"); // 内存与盘都是 group
    disk.set("buddy-switch:v1:aggregate-view-mode", "flat"); // 模拟别的标签写入（绕过本进程缓存）
    const off = aggregateModeLib.subscribeAggregateModeStorage();
    const [mode] = aggregateModeLib.useAggregateMode();
    off();
    if (mode !== "flat") {
      throw new Error(`B: 存储可用时未同步到别的标签的值（读到 ${mode}）—— 跨标签同步失效`);
    }
  } finally {
    delete global.window;
    aggregateModeLib.setAggregateMode("group"); // 恢复默认，避免污染后续断言
  }
  return "不可用 ⇒ 保留内存值 · 可用 ⇒ 读到外部值";
});



check("★ P6 首次引导：默认显示、关闭后持久化不再显示", () => {
  const mem = memStorage();
  if (firstRunLib.shouldShowFirstRunHint(mem) !== true) throw new Error("首次应显示");
  firstRunLib.dismissFirstRunHint(mem);
  if (firstRunLib.shouldShowFirstRunHint(mem) !== false) throw new Error("关闭后不应再显示");
  if (firstRunLib.shouldShowFirstRunHint(undefined) !== true) throw new Error("无存储时应显示（宁可多显示一次）");
  return "首启显示 / 关闭持久化 / 无存储显示";
});



check("★ P6 引导内容由真实绑定派生（降级项不写进引导，防「引导里有、按了没反应」）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  const code = readCode(FIRST_RUN_COMPONENT);
  if (!/planScopeShortcuts\(/.test(code)) throw new Error("引导没有用 `planScopeShortcuts` 派生内容");
  if (!/bindings\.size\s*>\s*0/.test(code)) {
    throw new Error("引导没有按 `bindings.size > 0` 决定是否列出 ⌘1..N");
  }
  if (!/shouldShowFirstRunHint|dismissFirstRunHint/.test(code)) throw new Error("引导没有接持久化");
  return "引导走 planScopeShortcuts + bindings.size 判据 + 持久化";
});



check("★ P6 设置项：reason=too-many 时不显示快捷键开关（无可开启之物，防假控件）", () => {
  const code = readCode(APP_SETTINGS);
  if (!/planScopeShortcuts\(/.test(code)) throw new Error("设置项没有用 `planScopeShortcuts`");
  if (!/too-many/.test(code)) throw new Error("设置项没有按 `too-many` 降级");
  if (!/useShortcutsEnabled\(/.test(code)) throw new Error("设置项没有接 `useShortcutsEnabled`");
  return "设置项按 planScopeShortcuts 的 too-many 降级";
});



check("★ P6 `?q=` 一次性种子：两账号页读一次并 replace 清参（视图参数留页内）", () => {
  for (const rel of [WB_PAGE, TRAE_PAGE]) {
    const code = readCode(rel);
    if (!/useSearchParams\(/.test(code)) throw new Error(`${path.basename(rel)} 没有读 URL 查询参数`);
    if (!/get\("q"\)/.test(code)) throw new Error(`${path.basename(rel)} 没有读 ?q=`);
    if (!/delete\("q"\)/.test(code)) throw new Error(`${path.basename(rel)} 没有清掉 ?q=（一次性种子）`);
    if (!/replace:\s*true/.test(code)) throw new Error(`${path.basename(rel)} 清参没有用 replace`);
    if (!/seedAppliedRef/.test(code)) throw new Error(`${path.basename(rel)} 没有「只读一次」的护栏`);
  }
  return "两页都读一次 ?q= 并 replace 清参";
});



check("★ P6 面板接线：App 挂载面板 + 首次引导条 + 侧栏入口按钮 + ⌘K/⌘1..N（入口是按钮不是切换器）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  const app = readCode(APP_TSX);
  if (!/<CommandPalette\b/.test(app)) throw new Error("没有挂载 <CommandPalette>");
  if (!/<FirstRunHint\b/.test(app)) throw new Error("没有挂载 <FirstRunHint>");
  if (!/palette\.entry/.test(app)) throw new Error("侧栏没有「搜索或跳转」入口按钮");
  if (!/event\.key\.toLowerCase\(\)\s*!==\s*"k"/.test(app)) throw new Error("没有 ⌘K 全局键");
  if (!/\/\^\[1-9\]\$\//.test(app)) throw new Error("没有 ⌘1..N 全局键");
  if (!/scopeShortcutTarget\(/.test(app)) throw new Error("⌘1..N 没有用 `scopeShortcutTarget`");
  if (!/planScopeShortcuts\(/.test(app)) throw new Error("App 没有用 `planScopeShortcuts` 规划快捷键");
  return "挂载面板 + 引导 + 入口 + ⌘K + ⌘1..N";
});



/* ── P6 接线级验证（T05 独立验证补强）──────────────────────────────────────────
 *
 * 上面的 P6 断言多数锚在**纯函数**（`planScopeShortcuts` / `buildPaletteItems`）上；
 * 但「降级真的降级」「输入框真的豁免」「空态真的四要素」都是**接线**行为 ——
 * 纯函数对、接线漏了照样是缺陷。下面几条锚在**接线**上。
 */

check("★ P6 降级接线：App 的 ⌘1..N 在未绑定（降级）时**不导航**（wiring，非仅纯函数）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  /* 变异：删掉 `if (!target) return;`（降级仍 navigate）⇒ 本条变红。
     现有断言只测纯函数「>5 ⇒ 空绑定」，但**接线**若不检查 target 仍会导航 = 假控件。 */
  const app = readCode(APP_TSX);
  if (!/if \(!target\) return;[\s\S]{0,240}navigate\(scopeShortcutTarget\(/.test(app)) {
    throw new Error("⌘1..N 未在 target 缺失时提前 return —— 降级仍可能导航（假控件）");
  }
  if (!/for \(const \[scope, bound\] of shortcutPlan\.bindings\)/.test(app)) {
    throw new Error("⌘1..N 未从 `shortcutPlan.bindings` 取绑定 —— 可能与降级判据脱钩");
  }
  return "未绑定 ⇒ return（不 navigate）· 绑定取自 plan.bindings";
});



check("★ P6 输入框豁免：每个全局键（⌘B / ⌘K / ⌘1..N / Ctrl+`）在输入态都不触发（§1.10）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  /* 变异：任一全局键漏掉 `isTypingTarget` 豁免 ⇒ 打字时被劫持（如按数字跳走）⇒ 变红。
     ★ 不写死数量：断言「keydown 监听数 == 豁免数」，将来加键自动纳入。 */
  const app = readCode(APP_TSX);
  const listeners = (app.match(/window\.addEventListener\("keydown"/g) || []).length;
  const hits = (app.match(/isTypingTarget\(event\.target\)/g) || []).length;
  if (listeners < 2) {
    throw new Error(`只注册了 ${listeners} 个全局 keydown —— 基线已丢，断言失去意义`);
  }
  if (listeners !== hits) {
    throw new Error(`注册了 ${listeners} 个全局 keydown，但只有 ${hits} 处输入框豁免 —— 有键会劫持打字`);
  }
  if (!/tag === "INPUT" \|\| tag === "TEXTAREA" \|\| el\?\.isContentEditable === true/.test(app)) {
    throw new Error("输入框判据不完整（应含 INPUT / TEXTAREA / isContentEditable）");
  }
  return `${listeners} 键 / ${hits} 处豁免一一对应 · 判据含 INPUT/TEXTAREA/isContentEditable`;
});



check("★ 聚合页签快捷键：提示与实现同源（App.tsx 读常量，不硬编码物理键）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  /* 可证伪点：
     ① 物理键在 lib 里钉死为 `Backquote`（数字 1 左边那枚）；
     ② 提示文案钉死为 `Ctrl+`` —— macOS 的 `Cmd+`` 会被系统截获，写 `⌘` 是假提示；
     ③ `App.tsx` 的判据读 `AGGREGATE_SHORTCUT_CODE`，且**不出现**该字面量 ——
        硬编码会让改键位时提示与实现静默漂移；
     ④ 作用域菜单确实渲染了提示（否则是「有键无提示」）。 */
  if (scopeShortcutsLib.AGGREGATE_SHORTCUT_CODE !== "Backquote") {
    throw new Error("物理键必须是 Backquote（数字 1 左边那枚）");
  }
  if (scopeShortcutsLib.AGGREGATE_SHORTCUT_HINT !== "Ctrl+`") {
    throw new Error(`提示文案应为 \`Ctrl+\` + 反引号（macOS 的 ⌘\` 会被系统截获），实际 ${JSON.stringify(scopeShortcutsLib.AGGREGATE_SHORTCUT_HINT)}`);
  }
  const app = readCode(APP_TSX);
  if (!/AGGREGATE_SHORTCUT_CODE/.test(app)) {
    throw new Error("App.tsx 未使用 `AGGREGATE_SHORTCUT_CODE` —— 键位与提示会漂移");
  }
  /* 只拦**字符串字面量**（`"Backquote"` / `'Backquote'`）：注释里写裸词不算违规。 */
  if (/["']Backquote["']/.test(app)) {
    throw new Error("App.tsx 硬编码了物理键字面量 —— 必须走 `AGGREGATE_SHORTCUT_CODE`");
  }
  const selector = readCode("src/components/shell/scope-selector.tsx");
  if (!/\{AGGREGATE_SHORTCUT_HINT\}/.test(selector)) {
    throw new Error("作用域菜单没有渲染 `AGGREGATE_SHORTCUT_HINT` —— 有键无提示");
  }
  return "物理键/文案各有单一来源 · App.tsx 无字面量 · 菜单已渲染提示";
});



check("★ P6 面板禁用 cmdk 自带过滤（shouldFilter=false）—— 否则被另一套算法二次过滤", () => {
  /* 变异：去掉 `shouldFilter={false}` ⇒ cmdk 用自己的匹配再过滤一遍 ⇒ 与列表搜索两套行为。 */
  const code = readCode(PALETTE_COMPONENT);
  if (!/shouldFilter=\{false\}/.test(code)) {
    throw new Error("面板未关掉 cmdk 自带过滤 —— 会与 account-search 形成两套匹配");
  }
  if (!/filterPaletteItems\(/.test(code)) throw new Error("面板没有用 `filterPaletteItems`");
  return "shouldFilter={false} + filterPaletteItems";
});



check("★ P6 边界：空账号列表 ⇒ buildPaletteItems 不产账号条目、不崩溃（空组不渲染）", () => {
  /* 变异：buildPaletteItems 对空 accounts 抛错 / 产空账号组 ⇒ 变红。 */
  const items = paletteLib.buildPaletteItems(paletteCtx({ accounts: [] }));
  const accountItems = items.filter((i) => i.group === "account");
  if (accountItems.length !== 0) {
    throw new Error(`空账号应 0 条账号条目，实际 ${accountItems.length}`);
  }
  // 其余组仍在（面板不是整块空 —— 仍可导航 / 执行动作）
  if (items.filter((i) => i.group === "scope").length !== REAL_SCOPES.length) {
    throw new Error("空账号不应影响作用域组");
  }
  if (!/if \(groupItems\.length === 0\) return null;/.test(readCode(PALETTE_COMPONENT))) {
    throw new Error("面板未跳过空组（会渲染一个空标题组）");
  }
  return "空账号 ⇒ 0 账号条目 · 其余组保留 · 空组不渲染";
});



check("★ P6 边界：无匹配 ⇒ 结构化空态（四要素含出口，非一行虚线框）", () => {
  /* 变异：把 <EmptyState> 换成一行文字 / 去掉 action（出口）⇒ 变红（§3.6 状态语言）。 */
  const code = readCode(PALETTE_COMPONENT);
  if (!/filtered\.length === 0/.test(code)) throw new Error("缺「无结果」判据");
  const at = code.indexOf("<EmptyState");
  if (at < 0) throw new Error("面板无结果时缺 <EmptyState>");
  const block = code.slice(at, at + 600);
  for (const attr of ["icon=", "title=", "description=", "action="]) {
    if (!block.includes(attr)) throw new Error(`<EmptyState> 缺四要素之一：${attr}`);
  }
  return "EmptyState 含 icon/title/description/action（有出口）";
});



check("★ P9 悬浮窗**懒创建**：不进 `tauri.conf.json` 的 `windows[]`（写进去即变红）", () => {
  /* 设计决策（P9 §1.2）：写进 `windows[]` 会在**启动时无条件创建**，与「默认是否显示由
     用户偏好决定」冲突；且 transparent / always_on_top / skip_taskbar 是悬浮窗专属属性，
     对主窗口不适用。故 companion **必须**在 `companion.rs` 的 `ensure()` 里懒创建。
     变异②：把 companion 加进 `tauri.conf.json` 的 `windows[]` ⇒ 本条变红。 */
  const conf = readJson(TAURI_CONF);
  const labels = (conf.app?.windows ?? []).map((w) => w.label);
  if (!labels.includes("main")) {
    throw new Error(`tauri.conf.json 的 windows[] 缺少 main（实际 [${labels.join(",")}]）—— 断言失效`);
  }
  if (labels.includes("companion")) {
    throw new Error(
      "companion 被写进 `tauri.conf.json` 的 `windows[]` —— 会在启动时无条件创建（应懒创建）",
    );
  }
  const rs = readCode(COMPANION_RS);
  if (!/WebviewWindowBuilder::new\(/.test(rs)) {
    throw new Error("companion.rs 没有用 `WebviewWindowBuilder::new` 懒创建");
  }
  if (!/pub fn ensure\b/.test(rs)) throw new Error("companion.rs 缺少 `ensure()`（懒创建入口）");
  return `windows[]=[${labels.join(",")}] · 懒创建走 ensure()`;
});
}
module.exports = { register };
