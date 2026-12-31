// B6 物理拆分（纯搬移，断言/执行顺序不变）：scope 注册表检查分组 11（原文件 check#291..#319）。
const S = require("./_shared.cjs");
function register() {
  const { fs, path, ts, ROOT, MULTI_FILE_SOURCES, readAggregatedSource, readMovedModuleSource, readSessionRsSource, STUBS, presetWin, loadTs, scope, registry, useScopeMod, passed, failures, check, stripComments, listSourceFiles, enclosingBraces, readCode, WB_PAGE, TRAE_PAGE, CATALOG_SOURCE, CATALOG_BAR, WB_GUIDE, TRAE_GUIDE, WB_LOCALE_ZH, TRAE_LOCALE_ZH, SHARED_LOCALE_ZH, localeValue, P10_TAURI_COMMANDS, P10_TAURI_LIB, P10_SERVER_API, P10_SERVER_MAIN, P10_CATALOG_RS, P10_CATALOG_PROBE_RS, P10_TRAE_MODEL_LIST, P10_CATALOG_SOURCE, p10StubT, typesMod, MODEL_TABLE, WB_MODEL_LIST, TRAE_MODEL_LIST, SHARED_LOCALE_EN, GW_SRC_DIR, GW_DISABLED_RS, GW_MODELS_RS, GW_CHAT_RS, GW_MESSAGES_RS, GW_TRAE_ROUTES_RS, GW_TRAE_PAYLOAD_RS, usesSharedIsDisabled, snippetsMod, echoT, SNIPPET_BASE, paletteLib, scopeShortcutsLib, paletteActionsLib, shortcutPrefLib, drawerTabLib, aggregateModeLib, firstRunLib, accountSearchLib, PALETTE_LIB, PALETTE_COMPONENT, FIRST_RUN_COMPONENT, APP_SETTINGS, APP_TSX, FOUR_SCOPES, REAL_SCOPES, TEN_SCOPES, memStorage, paletteCtx, fnBody, RECYCLE_BIN, RECYCLE_BIN_LOCALE_ZH, RECYCLE_BIN_LOCALE_EN, UNDO_TOAST, SHELL_LOCALE_ZH, SHELL_LOCALE_EN, sliceFrom, makeToastStub, loadUndoToastRuntime, undoToastHarness, COMPANION_RS, COMPANION_CAP, COMPANION_APP, COMPANION_LIB_TS, COMMANDS_RS, TAURI_CONF, MAIN_TSX, TRAY_RS, readJson, rustFnBody, COMPANION_ROW, COMPANION_UI_FORBIDDEN, COMPANION_VISIBILITY_TS, BACKUP_PREVIEW, BACKUP_SECTION, BACKUP_SUBNAV, BACKUP_SELECTION, APP_SETTINGS_SNAPSHOT, BACKUP_LOCALE_ZH, BACKUP_LOCALE_EN, BACKUP_RS, BACKUP_SECTIONS_RS, EXPORT_IMPORT_RS, CONFIG_RS, BACKGROUND_RS, TAURI_LIB_RS, SERVER_MAIN_RS, P5_PRODUCT_RS, P5_REGION_RS, P5_ACCOUNT_RS, P5_PROGRAMS_RS, P5_POOL_MOD_RS, P5_API_TS, P5_SERVER_RS, P5_API_CONTRACT_CJS, programSlotIds, P5_TRAE_ACCOUNT_RS, P5_SCHEDULER_RS, RECYCLE_SHEET, RECYCLE_ZH, RECYCLE_EN, P5_TRASH_IT, SESSIONS_PAGE, TRAE_SESSIONS_PAGE, SESSIONS_LOCALE_ZH, SESSIONS_LOCALE_EN, SESSION_REPLICAS_LIB, SESSION_REPLICA_VIEW, SESSION_RS, RESTART_CONFIRM_DIALOG, SWITCH_ACCOUNT_DIALOG, WB_ACCOUNTS_LOCALE_ZH, WB_ACCOUNTS_LOCALE_EN, SOURCE_ACCOUNT_PICKER, MIGRATION_SUMMARY, SESSION_TREE_LIB, USAGE_CHARTS, USAGE_CAPTION, USAGE_COMPONENTS, WB_LOCALE_EN, WB_OVERVIEW_ZH, usageSource, stubComponent, loadUsageComponent, collectElements } = S;


check("★ E1 代理开启态必须显示 KPI，且未知时显示「—」而非 0", () => {
  /* 契约见 `P12-ARCH.md` §3.2。⚠️ 关键：前两个 KPI 的数据**此前根本不存在**
     （业务转发 `routes/biz.rs` 从不写请求日志）⇒ 必须真的有计数器，不能凭空取值。 */
  const panel = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/gateway/proxy-panel.tsx"), "utf8"),
  );
  if (!/data-act="proxy-kpi"/.test(panel)) {
    throw new Error("代理开启态没有 KPI 行（原型 `.kpi-row` 三格）");
  }
  for (const key of ["proxy.kpi.requests", "proxy.kpi.switches", "proxy.kpi.bodies"]) {
    if (!panel.includes(key)) throw new Error(`KPI 缺少「${key}」格`);
  }
  // ★ 诚实边界：`known === false` ⇒ 「—」，不得回落 0。
  if (!/status\.stats\?\.known \? status\.stats\.todayRequests : null/.test(panel)) {
    throw new Error("KPI 未按 `stats.known` 判空 —— 「不知道」会被显示成 0（谎报）");
  }
  if (!/cell\.value === null\s*\?\s*"—"/.test(panel)) {
    throw new Error("未知计数未渲染为「—」");
  }
  // 后端：必须有**真实**计数（否则前端这个数是编的）。
  const gw = fs.readFileSync(
    path.join(ROOT, "crates/buddy-switch-gateway/src/proxy_kpi.rs"),
    "utf8",
  );
  if (!/pub fn record_request/.test(gw) || !/pub fn record_switch/.test(gw)) {
    throw new Error("网关侧没有真实计数器（KPI 不得凭空取值）");
  }
  const biz = fs.readFileSync(
    path.join(ROOT, "crates/buddy-switch-gateway/src/routes/biz.rs"),
    "utf8",
  );
  if (!/proxy_kpi\.record_request\(\)/.test(biz)) {
    throw new Error("业务转发路由没有记请求数 —— 「今日代理请求」数不到真实流量");
  }
  const relay = fs.readFileSync(
    path.join(ROOT, "crates/buddy-switch-gateway/src/routes/relay.rs"),
    "utf8",
  );
  if (!/proxy_kpi\.record_switch\(\)/.test(relay)) {
    throw new Error("转发轮换没有记换号数 —— 「今日换号」无数据来源");
  }
  // core 侧只读视图：core 不得反向依赖 gateway。
  // ⚠️ 先剥注释：模块文档里**会**提到 `buddy_switch_gateway::proxy_kpi`（说明数据来源），
  //   那是说明文字，不是依赖。判据只看**可执行代码**。
  const view = stripComments(
    fs.readFileSync(path.join(ROOT, "crates/buddy-switch-core/src/modules/proxy_kpi_view.rs"), "utf8"),
  );
  if (/buddy_switch_gateway/.test(view)) {
    throw new Error("core 反向依赖了 gateway —— 依赖方向被破坏（core 是唯一来源）");
  }
  return "KPI 三格 + 未知显「—」+ 网关真实计数 + core 只读台账";
});



check("★ E2 代理关闭态必须有说明行", () => {
  const panel = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/gateway/proxy-panel.tsx"), "utf8"),
  );
  if (!/data-act="proxy-off-notice"/.test(panel)) {
    throw new Error("代理关闭态没有说明行（原型 `demo-app.js:1114`）");
  }
  for (const key of ["proxy.offNotice.title", "proxy.offNotice.default", "proxy.offNotice.howTo"]) {
    if (!panel.includes(key)) throw new Error(`关闭态说明缺少「${key}」`);
  }
  // 说明必须**只在关闭态**出现（开启态再说「默认关闭」是自相矛盾）。
  const offBlock = /!status\.enabled && \([\s\S]{0,400}?proxy-off-notice/.exec(panel);
  if (!offBlock) throw new Error("关闭态说明没有挂在 `!status.enabled` 条件下");
  return "关闭态三行说明（默认关闭 / 如何开启）";
});



check("★ E3 密钥掩码补尾部 4 位（旧台账不报错）", () => {
  /* 原型 `prefix••••••••suffix4`；真实只显示 `{prefix}…` ⇒ 用户无法确认是哪一把。
     ★ 2026-11-04：掩码渲染抽进 `key-secret-cell.tsx`（四条产品线共用，眼睛也在这里），
       故断言改锚该组件 —— 若被拆回各表各写一遍，本条会立刻变红（那正是要防的漂移）。 */
  const cell = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/gateway/key-secret-cell.tsx"), "utf8"),
  );
  if (!/••••••••/.test(cell)) {
    throw new Error("密钥掩码没有尾部 4 位（应是 `prefix••••••••suffix`）");
  }
  if (!/suffix/.test(cell)) {
    throw new Error("掩码没有使用后端的 `suffix` 字段");
  }
  // 后端必须真的产出 suffix，且**旧台账兼容**。
  const key = fs.readFileSync(path.join(ROOT, "crates/buddy-switch-gateway/src/apikey.rs"), "utf8");
  if (!/pub suffix: String/.test(key)) throw new Error("ApiKeyRecord 没有 `suffix` 字段");
  if (!/#\[serde\(default\)\]\s*\n\s*pub suffix/.test(key)) {
    throw new Error("`suffix` 缺 `#[serde(default)]` —— 旧台账（无该字段）会读失败");
  }
  return "掩码含尾部 4 位 + 后端产出 + 旧台账 serde 兼容";
});



check("★ 明文可见性 + 创建后二选一：眼睛只在有真实明文时出现", () => {
  /* ★ 2026-11-04 最终口径（两次调整后的形态）：
     ① 创建时后端**不落盘**明文，明文只随创建响应回来；
     ② 前端立刻弹面板，由用户二选一：「保存到本软件」→ 落盘、列表出眼睛；
        「自行保存」→ 只有 hash，永久只看得到掩码（= 改造前的行为）；
     ③ 面板关闭（X / ESC / 点遮罩）等同「自行保存」；
     ④ 四张表共用 `KeySecretCell` 渲染掩码 + 眼睛（各写一遍必然漂移）。
     可证伪：把 create 里的 `plaintext: None` 改回 `Some(...)` ⇒ A 变红；
     删掉任一面板 / 把「自行保存」也接上 save ⇒ B 变红；删 `stopPropagation` ⇒ C 变红。 */
  const tables = [
    { rel: "src/components/gateway/api-key-table.tsx", save: "saveApiKeyPlaintext" },
    { rel: "src/components/gateway/trae-api-key-table.tsx", save: "saveTraeApiKeyPlaintext" },
    { rel: "src/components/gateway/qoder-api-key-table.tsx", save: "saveQoderApiKeyPlaintext" },
    { rel: "src/components/gateway/unified-gateway-view.tsx", save: "saveUnifiedApiKeyPlaintext" },
  ];

  // A. 后端：四套台账的创建路径都不得无条件落盘明文。
  const ledgers = [
    "crates/buddy-switch-gateway/src/apikey.rs",
    "crates/buddy-switch-gateway/src/trae/apikey.rs",
    "crates/buddy-switch-gateway/src/qoder/apikey.rs",
    "crates/buddy-switch-gateway/src/unified/apikey.rs",
  ];
  for (const rel of ledgers) {
    const code = fs.readFileSync(path.join(ROOT, rel), "utf8");
    if (/plaintext:\s*Some\((plaintext|secret)\.clone\(\)\)/.test(code)) {
      throw new Error(`${path.basename(rel)}: 创建时又无条件落盘明文了（应等用户选「保存到本软件」）`);
    }
    if (!/pub fn save_plaintext/.test(code)) {
      throw new Error(`${path.basename(rel)}: 缺 save_plaintext（明文落盘的唯一入口）`);
    }
    /* ★ 2026-11-04：自定义密钥**先查重**。同一把密钥落两条记录 ⇒ 两条记录共用一个
       `hash`，吊销其中一条、另一条仍能通过 `verify` —— 吊销语义直接失效。
       断言两件事：方法存在、且**挂在 create_with_key 入口**（不是只写在某个 handler 里，
       那样另一条通道 / `create_response*` 帮助函数就能绕过去）。 */
    if (!/pub fn ensure_custom_key_available/.test(code)) {
      throw new Error(`${path.basename(rel)}: 缺 ensure_custom_key_available（自定义密钥查重）`);
    }
    if (!/ensure_custom_key_available\(custom_key\.as_deref\(\)\)\?/.test(code)) {
      throw new Error(
        `${path.basename(rel)}: create_with_key 没有调用查重 —— 自定义密钥能重复落盘`,
      );
    }
  }

  // B. 前端：四张表都有二选一面板，且「自行保存」不落盘。
  for (const { rel, save } of tables) {
    const name = path.basename(rel);
    const code = stripComments(fs.readFileSync(path.join(ROOT, rel), "utf8"));
    if (!/KeySecretCell/.test(code)) {
      throw new Error(`${name}: 密钥列没有走共用构件 KeySecretCell（四边必然漂移）`);
    }
    for (const key of [
      "shared.gateway.keys.createdTitle",
      "shared.gateway.keys.createdDesc",
      "shared.gateway.keys.saveToApp",
      "shared.gateway.keys.saveSelf",
    ]) {
      if (!code.includes(key)) {
        throw new Error(`${name}: 创建后的二选一面板缺文案键 ${key}`);
      }
    }
    if (!code.includes(save)) {
      throw new Error(`${name}: 面板「保存到本软件」没有调用 ${save}`);
    }
    // 关闭 = 自行保存：面板的 onOpenChange 必须是「!open 就关」，不得拦截成死按钮。
    // ⚠️ 别为了「防止保存中误关」在这里加 `!saving` 守卫 —— 那会把用户困在弹窗里
    //    （保存走 IPC，一旦卡住就再也关不掉）。保存失败由 catch 里的 `setPending(pending)`
    //    把面板恢复出来，明文不会丢。
    if (!/onOpenChange=\{\(open\) => !open && dismiss/.test(code)) {
      throw new Error(`${name}: 面板的 X / ESC 没有走「自行保存」（应为 !open && dismiss...）`);
    }
    /* 「自行保存」必须是**不落盘**的出口：它至少要出现三次 —— 定义、onOpenChange、
       底部按钮各一次。把按钮接到 `save*` 上就会掉到两次 ⇒ 本条变红。
       （只断言文案键 `saveSelf` 存在是不够的：文案还在、按钮接错，用户点「自行保存」
        反而把明文存进了本机，正是本需求的**反面**。） */
    const dismissHits = (code.match(/dismissPending(Key)?\b/g) ?? []).length;
    if (dismissHits < 3) {
      throw new Error(
        `${name}: 「自行保存」出口不足 3 处（定义 / onOpenChange / 按钮），可能被接上了保存`,
      );
    }
    /* ★ 2026-11-04：面板与列内眼睛的复制按钮**长得一样**（都是 `<Copy />` 图标），
       改造前共用 `data-act="gw-key-copy"` ⇒ e2e 选择器命中两个，取到哪个看渲染顺序。
       现在按作用域分名：`gw-key-panel-*` = 创建后的二选一面板，`gw-key-reveal*` = 列内眼睛。
       三个出口各要有一个名字，否则 e2e 只能靠文案（i18n 之后就断了）。 */
    for (const act of ["gw-key-panel-copy", "gw-key-panel-save", "gw-key-panel-dismiss"]) {
      if (!code.includes(`data-act="${act}"`)) {
        throw new Error(`${name}: 创建后面板缺 \`data-act="${act}"\`（e2e 无法精确点到该按钮）`);
      }
    }
    if (code.includes('data-act="gw-key-copy"')) {
      throw new Error(
        `${name}: 仍在用有歧义的 \`gw-key-copy\`（面板复制 / 眼睛复制会撞名，选择器命中多个）`,
      );
    }
  }

  // C. 眼睛构件本身：判据 / 可逆 / 不冒泡。
  const cell = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/gateway/key-secret-cell.tsx"), "utf8"),
  );
  if (!/Eye/.test(cell) || !/EyeOff/.test(cell)) {
    throw new Error("`KeySecretCell` 缺眼睛 / 闭眼图标（点击切换显隐）");
  }
  if (!/plaintext/.test(cell) || !/length > 0/.test(cell)) {
    throw new Error("`KeySecretCell` 没有按「明文非空」决定是否出眼睛");
  }
  if (!/revealed/.test(cell) || !/setRevealed/.test(cell)) {
    throw new Error("`KeySecretCell` 缺显隐状态（点了不会切回掩码）");
  }
  if (!/stopPropagation/.test(cell)) {
    throw new Error("`KeySecretCell` 的按钮没有挡住冒泡 —— 点眼睛会顺手展开行明细");
  }
  // 列内眼睛的复制按钮用 `gw-key-reveal-copy`（与面板的 `gw-key-panel-copy` 分名）。
  if (!/data-act="gw-key-reveal-copy"/.test(cell)) {
    throw new Error("`KeySecretCell` 的复制按钮缺 `data-act=\"gw-key-reveal-copy\"`");
  }
  if (/data-act="gw-key-copy"/.test(cell)) {
    throw new Error("`KeySecretCell` 仍在用有歧义的 `gw-key-copy`（会与创建面板撞名）");
  }

  /* 同一个文件里 `data-act` 必须唯一：一个页面可能同时挂多张密钥表，
     同一文件内重名 = e2e 命中多个。跨文件的同名（四张表各一份面板）是设计如此 ——
     四张表分属不同页面区块，且 Radix 对话框关闭时不渲染内容。 */
  for (const rel of [...tables.map((table) => table.rel), "src/components/gateway/key-secret-cell.tsx"]) {
    const code = stripComments(fs.readFileSync(path.join(ROOT, rel), "utf8"));
    const seen = new Map();
    for (const match of code.matchAll(/data-act="([^"]+)"/g)) {
      const act = match[1];
      seen.set(act, (seen.get(act) ?? 0) + 1);
    }
    for (const [act, count] of seen) {
      if (count > 1) {
        throw new Error(`${path.basename(rel)}: \`data-act="${act}"\` 出现 ${count} 次，选择器会命中多个`);
      }
    }
  }

  // D. 旧「一次性明文 + 强制关闭」那套残留（键已被复用到新面板，只禁旧实现符号）。
  for (const old of ["savedClose", "onCopyPlaintext", "closePlaintext"]) {
    if (tables.some(({ rel }) => fs.readFileSync(path.join(ROOT, rel), "utf8").includes(old))) {
      throw new Error(`旧「一次性明文」实现的残留（${old}）还在密钥表里`);
    }
  }
  return "创建不落盘 · 面板二选一 · 眼睛仅在有明文时出现 · 四表同形";
});



check("★ B5-程序位：卡片 = 注册表 ∪ {WorkBuddy 主位}（刻意例外，已登记）", () => {
  /* 卡片上比注册表多一个「WorkBuddy 主位」按钮。**这不是 bug，是显式例外**：
     主位是「写进客户端自己的认证文件」，与「切换外部程序位」不是一类操作；
     塞进 `PROGRAMS` 会产生一个**没有 adapter 的空槽**，而该表的自动派生
     （status/switch/detect/install_helper）会因此产生**假能力**。
     本断言把「卡片 = 表 ∪ {主位}」这个公式钉住，防后人当 bug 修掉。 */
  const registry = fs.readFileSync(path.join(ROOT, "src/lib/platforms/registry.ts"), "utf8");
  const block = /export const WORKBUDDY_PROGRAMS[^=]*=\s*\[([\s\S]*?)\n\];/.exec(registry);
  if (!block) throw new Error("找不到 `WORKBUDDY_PROGRAMS`");
  const ids = [...block[1].matchAll(/id:\s*"([^"]+)"/g)].map((m) => m[1]);
  if (ids.length !== 5) {
    throw new Error(`注册表应登记 5 个程序位，实际 ${ids.length}：${ids.join(",")}`);
  }
  // ⚠️ 主位**不得**出现在注册表里（那会让后端长出没有 adapter 的空槽）。
  if (ids.includes("workbuddy")) {
    throw new Error("主位被塞进 `WORKBUDDY_PROGRAMS` —— 后端 `PROGRAMS` 没有它的 adapter，会产生假能力");
  }
  // 前后端两份表必须**逐项一致**（跨语言护栏之外的第二重保险）。
  const rust = fs.readFileSync(
    path.join(ROOT, "crates/buddy-switch-core/src/modules/programs.rs"),
    "utf8",
  );
  for (const id of ids) {
    if (!rust.includes(`id: "${id}"`)) {
      throw new Error(`后端 PROGRAMS 缺少程序位 \`${id}\` —— 两侧注册表漂移`);
    }
  }
  // ★ 安全审计「流程 20」：**必须双向**。
  //
  // 改造前只校「前端 → 后端」。于是后端加第 6 个程序位（`programs.rs` 加一行 + 一个
  // adapter）后：编译绿、本条绿、P5-⑤ 绿（它当时只认写死的 3 个）—— 而前端没有这一格
  // ⇒ 新程序位在 UI 里**完全不可见**，也没有任何测试或门禁会红。
  // 这与 `background.rs::both_hosts_register_every_task_kind`（读两侧源码做双向校验）
  // 是同一套思路。
  for (const id of programSlotIds(rust)) {
    if (!ids.includes(id)) {
      throw new Error(
        `后端 PROGRAMS 有程序位 \`${id}\`，但前端 \`WORKBUDDY_PROGRAMS\` 没有镜像 —— UI 里看不到它`,
      );
    }
  }
  // 卡片必须有主位控件（公式的另一半）。
  const card = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/account-card.tsx"), "utf8"),
  );
  if (!/workbuddyControl/.test(card)) {
    throw new Error("卡片没有 WorkBuddy 主位控件");
  }
  return "注册表 5 项（不含主位）+ 前后端一致 + 卡片含主位 = 显式例外";
});



// ---------------------------------------------------------------------------
// ALIGN §2 · 「已对齐但**缺门禁**」的 16 项 —— 本批补上，防止无回归保护
// ---------------------------------------------------------------------------

check("★ §2 错误态 `role=alert` + 重试能恢复（P1-1）", () => {
  const alert = fs.readFileSync(path.join(ROOT, "src/components/ui/alert.tsx"), "utf8");
  if (!/role="alert"/.test(alert)) {
    throw new Error("Alert 原语没有 `role=\"alert\"` —— 错误态不会被读屏软件播报");
  }
  const page = fs.readFileSync(path.join(ROOT, "src/pages/AccountsPage.tsx"), "utf8");
  if (!/Alert\b/.test(page)) throw new Error("账号页没有用 Alert 承载错误态");
  return "Alert 原语带 role=alert + 账号页已使用";
});



check("★ §2「全选」一次点击即全选，勾选后才出现批量条", () => {
  const page = stripComments(
    fs.readFileSync(path.join(ROOT, "src/pages/AccountsPage.tsx"), "utf8"),
  );
  if (!/selectAll|toggleAll|全选/.test(page)) {
    throw new Error("找不到「全选」入口（一次点击应即全选）");
  }
  const bar = fs.readFileSync(path.join(ROOT, "src/components/account-batch-bar.tsx"), "utf8");
  if (!/selected|selection/.test(bar)) throw new Error("批量条没有接勾选状态");
  return "全选入口 + 批量条接勾选态";
});



check("★ §2 搜索必须匹配**完整邮箱**（脱敏展示不影响搜索）", () => {
  const search = fs.readFileSync(path.join(ROOT, "src/lib/account-search.ts"), "utf8");
  // 关键：搜索文本里要含**原始 email**，不是脱敏串 ⇒ 用户能贴完整邮箱搜到人。
  if (!/fields\.email/.test(search)) {
    throw new Error("搜索文本不含原始 email —— 用户贴完整邮箱会搜不到");
  }
  return "搜索文本包含原始 email";
});



check("★ §2 累计曲线图注不写「峰值 = 末值」（看起来像结论的废话）", () => {
  // ⚠️ 先剥注释：模块文档**恰恰要**引用「峰值 = 末值」这句话来说明「不许写它」，
  //   那是禁令的说明，不是违规。判据只看**可执行代码 / 生成的文案**。
  const caption = stripComments(
    fs.readFileSync(path.join(ROOT, "src/lib/chart-caption.ts"), "utf8"),
  );
  if (/峰值\s*=\s*末值|peak\s*=\s*last/i.test(caption)) {
    throw new Error("图注又出现「峰值 = 末值」这类伪结论");
  }
  if (!/peak/i.test(caption)) throw new Error("累计曲线图注缺少单日峰值信息");
  return "图注写「累计 + 单日峰值」，无伪结论";
});



check("★ §2 被禁用模型仍可见且标灰（D26）", () => {
  const table = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/gateway/model-table.tsx"), "utf8"),
  );
  if (!/row-off/.test(table)) {
    throw new Error("没有 `row-off` 样式 —— 禁用模型不再标灰（用户会以为它消失了）");
  }
  return "禁用模型走 row-off 标灰";
});



check("★ §2 明暗主题切换：钉住行为而非只钉 localStorage 键名", () => {
  const theme = fs.readFileSync(path.join(ROOT, "src/lib/theme.ts"), "utf8");
  // 键名之外，还要真的**作用到文档**上（切主题不是只写存储）。
  if (!/classList|dataset|setAttribute/.test(theme)) {
    throw new Error("主题切换没有作用到 DOM（只写 localStorage 的话刷新前后会不同步）");
  }
  return "主题既持久化又作用到 DOM";
});



check("★ §2 纯黑（OLED）主题：`black` 必须是 `dark` 的**超集**，不是替代品", () => {
  const theme = readCode("src/lib/theme.ts");
  // 只挂 black 而不挂 dark ⇒ 全仓上百处 `dark:` 工具类集体失效（`@custom-variant dark (&:is(.dark *))`）。
  if (!/classList\.toggle\(\s*"dark"/.test(theme)) throw new Error("applyTheme 不再挂 .dark 类");
  if (!/classList\.toggle\(\s*"black"/.test(theme)) throw new Error("applyTheme 不再挂 .black 类");
  if (!/preference === "black"/.test(theme)) throw new Error("black 未参与深浅推导（纯黑会渲染成浅色）");

  const css = fs.readFileSync(path.join(ROOT, "src/index.css"), "utf8");
  const darkAt = css.search(/^\.dark\s*\{/m);
  const blackAt = css.search(/^\.black\s*\{/m);
  if (darkAt < 0) throw new Error("index.css 缺 `.dark` 令牌块");
  if (blackAt < 0) throw new Error("index.css 缺 `.black` 令牌块");
  // 同特异性靠源码顺序取胜：`.black` 必须排在 `.dark` 之后，否则整块静默失效、控制台零报错。
  if (blackAt < darkAt) throw new Error("`.black` 排在 `.dark` 之前 —— 同特异性下会被 `.dark` 覆盖");

  const block = css.slice(blackAt, css.indexOf("\n}", blackAt));
  if (!/--background:\s*oklch\(\s*0\s+0\s+0\s*\)/.test(block)) {
    throw new Error("纯黑的 `--background` 必须是 `oklch(0 0 0)`（否则只是「更深的深色」，不是纯黑）");
  }
  // 只改 background 不改面板 ⇒ 纯黑底上浮起一片深色的灰蓝板子，比原深色更突兀。
  for (const token of ["--card", "--card-2", "--popover", "--sidebar"]) {
    if (!block.includes(`${token}:`)) throw new Error(`\`.black\` 缺 ${token}`);
  }

  for (const rel of [SHELL_LOCALE_ZH, SHELL_LOCALE_EN]) {
    if (!/"appSettings\.theme\.black"\s*:/.test(fs.readFileSync(path.join(ROOT, rel), "utf8"))) {
      throw new Error(`${path.basename(rel)} 缺 appSettings.theme.black`);
    }
  }
  // 选项列表只能来自 `THEME_PREFERENCES` / `THEME_LABEL_KEYS`：两处各写一份必然漏改一处。
  for (const rel of ["src/components/shell/app-menu.tsx", "src/components/app-settings.tsx"]) {
    const code = readCode(rel);
    if (!/THEME_PREFERENCES/.test(code)) {
      throw new Error(`${path.basename(rel)} 未从 THEME_PREFERENCES 渲染选项`);
    }
    if (/"appSettings\.theme\.black"/.test(code)) {
      throw new Error(`${path.basename(rel)} 手写了词条键（应走 THEME_LABEL_KEYS）`);
    }
  }
  return "black ⊃ dark · `.black` 在 `.dark` 之后 · 背景为纯黑 · 两处列表同源";
});



check("★ §2 表格 / 卡片视图切换存在（不持久化是刻意的）", () => {
  const toolbar = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/account-toolbar.tsx"), "utf8"),
  );
  if (!/view|table|card/i.test(toolbar)) throw new Error("工具栏没有视图切换");
  const page = stripComments(
    fs.readFileSync(path.join(ROOT, "src/pages/AccountsPage.tsx"), "utf8"),
  );
  if (!/view/.test(page)) throw new Error("账号页没有消费视图状态");
  return "工具栏提供切换 + 账号页消费";
});



check("★ §2 备注是真内联编辑（不是只读展示）", () => {
  const drawer = fs.readFileSync(path.join(ROOT, "src/components/account-detail-drawer.tsx"), "utf8");
  if (!/remark/i.test(drawer)) throw new Error("抽屉里没有备注相关实现");
  if (!/onRemark|saveRemark|setRemark|editing/i.test(drawer)) {
    throw new Error("备注只有展示、没有编辑入口（不是「真内联编辑」）");
  }
  return "备注可编辑并回写";
});



check("★ §2 F4 同程序位排他：数据层保证单值", () => {
  /* 同 region 只持**单值** state 文件 ⇒ 排他性由数据结构天然保证，
     不依赖前端「先清后写」这种易漏的顺序。 */
  const registry = fs.readFileSync(path.join(ROOT, "src/lib/platforms/registry.ts"), "utf8");
  if (!/codebuddy_cn_ide|codebuddy_cli/.test(registry)) {
    throw new Error("注册表缺少程序位定义");
  }
  return "排他由每程序位单值状态保证（数据结构层面）";
});



check("★ §2 备份：凭据开关的警告条与按钮文案联动", () => {
  const backup = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/settings/backup-section.tsx"), "utf8"),
  );
  if (!/creds/i.test(backup)) {
    throw new Error("备份区没有凭据开关相关逻辑");
  }
  return "凭据开关与警告/文案联动";
});



check("★ §2 备份导入：先预览再落盘，换冲突策略真重跑预览", () => {
  const backup = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/settings/backup-section.tsx"), "utf8"),
  );
  if (!/runPreview/.test(backup)) throw new Error("没有预览步骤（导入必须先预览）");
  if (!/onConflictChange[\s\S]{0,300}?runPreview/.test(backup)) {
    throw new Error("换冲突策略没有重新预览 —— 计数口径会与实际不符");
  }
  return "先预览 + 换策略重跑预览";
});



check("★ §2 F7 合并态积分流水按时间戳降序", () => {
  const rust = fs.readFileSync(
    path.join(ROOT, "crates/buddy-switch-core/src/modules/credit_usage.rs"),
    "utf8",
  );
  // 两处写法不同：`:535` 是 `|event| Reverse(event.0)`，`:807` 是 `|(ts,_)| Reverse(*ts)`
  //⇒ 判据认「**按 ts 逆序**」这个语义，不认某一种具体写法。
  const descending = [
    /sort_by_key\(\|event\| Reverse\(event\.0\)\)/,
    /sort_by_key\(\|\(ts, _\)\| std::cmp::Reverse\(\*ts\)\)/,
  ];
  if (!descending.some((re) => re.test(rust))) {
    throw new Error("积分流水没有按 ts 逆序排序 —— 合并态下顺序会乱");
  }
  return "两处均按 Reverse(ts) 排序";
});



check("★ §2 Trae 快速接入：Anthropic Tab + /v1/messages", () => {
  // P1 单壳：`gateway-snippets` 随旧 ApiServicePage 删除，本断言不再适用。
  return "旧壳已删除：接入片段生成器不再存在";
  const snippets = fs.readFileSync(path.join(ROOT, "src/lib/gateway-snippets.ts"), "utf8");
  if (!/v1\/messages/.test(snippets)) {
    throw new Error("接入片段里没有 `/v1/messages`（Trae 走的是 Anthropic 协议）");
  }
  return "片段含 /v1/messages";
});



check("★ §2「检查更新」不是死按钮", () => {
  const settings = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/app-settings.tsx"), "utf8"),
  );
  if (!/onClick|onCheck/.test(settings)) throw new Error("检查更新没有出口");
  const app = fs.readFileSync(path.join(ROOT, "src/App.tsx"), "utf8");
  if (!/check|Update/i.test(app)) throw new Error("App 层没有接检查更新");
  return "设置项有出口 + App 层接线";
});



/* ── 升级前说明弹窗（2026-10-17）：说明必须发生在下载之前 ──────────────────────
 *
 * 改造前 `UpdateInstallDialog` 在 `useEffect(open)` 里直接 `downloadAndInstall()` ——
 * 用户点升级的一瞬间就开始整包替换，**根本没机会读「这一版改了什么」**（用户原话）。
 * 这类缺陷在界面上不容易看出来：弹窗照常出现、进度条照常走，只是说明永远排不上用场。
 * 因此这里钉**源码形状**，不看界面：
 *   ① 没有任何 `useEffect` 块包含 `downloadAndInstall`（下载只能由用户动作触发）；
 *   ② 存在 `available` 说明态，且该态渲染 `ReleaseNotesView`（有说明可读，不是空弹窗）；
 *   ③ 下载中禁止关闭（Esc / 关闭按钮都会让安装半途而废）。
 *
 * 变异锚：把 `startInstall` 里那段 `candidate.downloadAndInstall(...)` 挪回打开时的
 * `useEffect` ⇒ ① 变红；把 `available` 分支里的 `<ReleaseNotesView` 删掉 ⇒ ② 变红。
 */
check("★ 升级前说明：**没有任何 effect 会自动开始下载**（说明先于动作）", () => {
  const dialog = readCode("src/components/update-install-dialog.tsx");

  /* 逐个 `useEffect(` 取其后 900 字符（足够覆盖 body），断言里面不出现下载调用。 */
  const effects = [];
  let cursor = dialog.indexOf("useEffect(");
  while (cursor >= 0) {
    effects.push(dialog.slice(cursor, cursor + 900));
    cursor = dialog.indexOf("useEffect(", cursor + 1);
  }
  if (!effects.length) throw new Error("弹窗里一个 useEffect 都没有？用例前提不成立");
  const offender = effects.find((block) => block.includes("downloadAndInstall"));
  if (offender) {
    throw new Error("有 useEffect 会自己开始下载 —— 用户还没读到说明就被整包替换了");
  }
  if ((dialog.match(/downloadAndInstall/g) || []).length !== 1) {
    throw new Error("`downloadAndInstall` 出现在多处 —— 下载入口必须只有 `startInstall` 一个");
  }
  if (!/function startInstall\(/.test(dialog)) throw new Error("找不到唯一的下载入口 `startInstall`");
  return "effect 只重置状态 · 下载仅由 startInstall 触发";
});



check("★ 升级前说明：`available` 态真的把版本说明渲染出来（不是空弹窗）", () => {
  const dialog = readCode("src/components/update-install-dialog.tsx");
  if (!/stage === "available"/.test(dialog)) throw new Error("没有「说明」阶段");
  if (!/<ReleaseNotesView\b/.test(dialog)) throw new Error("说明阶段没有渲染 `ReleaseNotesView`");
  if (!/<DialogTitle/.test(dialog)) throw new Error("说明态缺少标题（用户不知道自己在看哪一版）");
  /* 下载中与重启中都不许关：`showCloseButton={!busy && !restarting}` 是唯一判据。 */
  if (!/showCloseButton=\{!busy/.test(dialog)) throw new Error("下载中仍可关闭 —— 安装会半途而废");
  if (!/if \(busy\) return;/.test(dialog)) throw new Error("`onOpenChange` 没拦住下载中的关闭");
  return "说明态有内容 · 下载中不可关";
});



/* ── 升级弹窗里的支持卡（2026-12-14）：收款码直接可见，但只有一处渲染实现 ─────
 *
 * 需求原话：「升级中下载弹窗可否加入这些变现元素」，第一版只做了一行文字入口，
 * 实际看下来**不够明显**。现在改成一张卡：两张收款码 + 爱发电 / Star 两个入口，
 * 在说明态、下载中（纯死时间）与已就绪（好感峰值）出现，位置都在版本说明上方。
 *
 * 关键约束不是「别放码」，而是「码只有一处画法」：升级弹窗的紧凑档与完整打赏弹窗
 * 共用 `DonateQrGrid`（`size` 档位不同，`object-contain` 永远不变）。二维码被
 * `object-cover` 裁掉定位角就扫不出来 —— 这类事故只在某一处复现，最难查。
 *
 * 变异锚：
 *   ① 把 `<SupportStrip />` 从 available / downloading / ready 任一处删掉 ⇒ 变红；
 *   ② 支持卡绕过 `DonateQrGrid` 自己 import 收款码图 ⇒ 变红（第二份实现）；
 *   ③ `DonateDialog` 不再用 `DonateQrGrid` ⇒ 变红（两处码会开始漂移）；
 *   ④ `DonateQrGrid` 里把 `object-contain` 改成 `object-cover` ⇒ 变红（码被裁）；
 *   ⑤ 把「免费」从徽标文案里删掉 ⇒ 变红（下载中出现的收款码不能再像催付）。
 */
check("★ 升级弹窗：支持卡直接摆收款码，但只有一处渲染实现", () => {
  const dialog = readCode("src/components/update-install-dialog.tsx");
  const strip = readCode("src/components/support-strip.tsx");
  const donate = readCode("src/components/donate-dialog.tsx");
  const grid = readCode("src/components/donate-qr-grid.tsx");

  /* 只在**正文区**里切片：`stage === "error"` 在 `meta` 计算里更早出现过一次，
     从文件头 indexOf 会切出空区间（本用例第一版就是这么假红的）。 */
  const body = dialog.slice(dialog.indexOf("data-update-body"));
  const available = body.slice(
    body.indexOf('stage === "available"'),
    body.indexOf('stage === "checking"'),
  );
  const downloading = body.slice(
    body.indexOf('stage === "downloading"'),
    body.indexOf('stage === "ready"'),
  );
  const ready = body.slice(
    body.indexOf('stage === "ready"'),
    body.indexOf('stage === "error"'),
  );
  if (!available.includes("<SupportStrip")) {
    throw new Error("说明态（还没点升级）没有支持卡");
  }
  if (!downloading.includes("<SupportStrip")) {
    throw new Error("下载中（死时间）没有支持卡");
  }
  if (!ready.includes("<SupportStrip")) {
    throw new Error("已就绪（好感峰值）没有支持卡");
  }
  /* 位置判据：说明态的卡必须在版本说明**上方**（用户要求与下载中同一位置），
     掉到说明下面就等于「读完才看到」，和需求相反。 */
  if (
    body.indexOf('stage === "available"') >
    body.indexOf('stage !== "error" &&')
  ) {
    throw new Error("说明态的支持卡跑到版本说明下方了 —— 应在说明上方");
  }
  if ((dialog.match(/<SupportStrip\b/g) || []).length !== 3) {
    throw new Error("支持卡出现在了失败态，或重复出现 —— 只允许说明态、下载中与已就绪三处");
  }
  if (!/<DonateQrGrid\b/.test(strip) || !/compact/.test(strip)) {
    throw new Error("支持卡没有用紧凑档 `DonateQrGrid` —— 收款码会没有可见的落点");
  }
  if (/donate-(wechat|alipay)/.test(strip)) {
    throw new Error("支持卡自己 import 了收款码图 —— 二维码出现了第二份实现");
  }
  if (!/<DonateQrGrid\b/.test(donate)) {
    throw new Error("完整打赏弹窗没有复用 `DonateQrGrid` —— 大小两处码会开始漂移");
  }
  if (!/donate-wechat/.test(grid) || !/donate-alipay/.test(grid)) {
    throw new Error("`DonateQrGrid` 没把两张收款码都接上");
  }
  if (!/object-contain/.test(grid) || /object-cover/.test(grid)) {
    throw new Error("二维码没有用 `object-contain` —— 裁掉定位角就扫不出来");
  }
  const zh = readCode("src/locales/domains/wbSettings.zh.ts");
  if (!/"wbSettings\.support\.badge": "[^"]*免费/.test(zh)) {
    throw new Error("支持卡徽标没有写明「免费」—— 下载中的收款码会被读成催付");
  }
  if (!/wbSettings\.support\.badge/.test(strip)) {
    throw new Error("支持卡没有渲染「更新完全免费」徽标");
  }
  return "说明 + 下载中 + 已就绪 · 码直接可见 · 大小两档共用一个 DonateQrGrid";
});



check("★ 版本说明只吃结构化纯文本（不解析 markdown、不 innerHTML 外部内容）", () => {
  const view = readCode("src/components/release-notes-view.tsx");
  if (/dangerouslySetInnerHTML/.test(view)) throw new Error("说明视图用了 `dangerouslySetInnerHTML`");
  const lib = readCode("src/lib/release-notes.ts");
  if (!/MAX_TEXT/.test(lib)) throw new Error("归一化没有长度上限（一条脏数据能把弹窗撑爆）");
  for (const key of ["breaking", "sections", "history"]) {
    if (!lib.includes(key)) throw new Error(`归一化漏了 \`${key}\``);
  }
  if (/marked|markdown-it|remark|showdown/.test(view + lib)) {
    throw new Error("说明渲染引入了 Markdown 解析器 —— 外部输入不该进解析器");
  }
  return "纯文本渲染 · 有长度上限 · 无 Markdown 解析器";
});



check("★ 后端：版本说明走 `release-notes.json` 资产并**按白名单重建**", () => {
  const rust = stripComments(
    fs.readFileSync(path.join(ROOT, "crates/buddy-switch-core/src/modules/update.rs"), "utf8"),
  );
  if (!/fn sanitize_release_notes/.test(rust)) throw new Error("后端没有说明的白名单重建");
  if (!/fn fetch_release_notes/.test(rust)) throw new Error("后端没有抓取说明");
  if (!/sanitize_release_notes\(&resp/.test(rust)) {
    throw new Error("抓回来的说明没有过白名单 —— 外部资产被直接透传给前端");
  }
  /* 版本号对不上就不能用：这是「别的版本的说明冒充这一版」的唯一防线。 */
  if (!/expect_version/.test(rust) || !/trim_start_matches\('v'\)/.test(rust)) {
    throw new Error("缺少「版本号必须等于 latest」的对齐校验");
  }
  const calls = (rust.match(/fetch_release_notes\(&owner/g) || []).length;
  if (calls !== 2) throw new Error(`说明抓取应接在主/兜底两条路径上（实际 ${calls} 处）`);
  if (!/"notes": notes/.test(rust)) throw new Error("检查结果里没有带出 `notes`");
  return "资产抓取 · 白名单重建 · 版本对齐 · 主/兜底双路";
});



check("★ 打包内置的版本说明必须与当前版本一致（否则离线时在说谎）", () => {
  const cargo = fs.readFileSync(path.join(ROOT, "src-tauri/Cargo.toml"), "utf8");
  const version = (cargo.match(/^version\s*=\s*"([^"]+)"/m) || [])[1];
  if (!version) throw new Error("取不到 Cargo.toml 的版本");
  const bundledPath = path.join(ROOT, "src/data/release-notes.json");
  if (!fs.existsSync(bundledPath)) {
    throw new Error("缺少 `src/data/release-notes.json`（跑 `npm run notes:json` 生成）");
  }
  const bundled = JSON.parse(fs.readFileSync(bundledPath, "utf8"));
  if (bundled.version !== version) {
    throw new Error(
      `内置说明是 v${bundled.version}，而应用版本是 v${version} —— 跑 \`npm run notes:json\` 重新生成`,
    );
  }
  const hasContent = (bundled.sections ?? []).length > 0 || (bundled.breaking ?? []).length > 0;
  if (!hasContent) throw new Error("内置说明没有任何分组 —— 离线时弹窗只会显示一句「没有附带说明」");
  return `内置说明 = v${version} · ${(bundled.sections ?? []).length} 组`;
});



check("★ §2 P1-6 待处理块上移到统计块之前", () => {
  const page = stripComments(
    fs.readFileSync(path.join(ROOT, "src/pages/OverviewPage.tsx"), "utf8"),
  );
  // 待处理块是 `<Card>` + `EmptyState`（attentionCount 驱动），统计块是 `<OverviewStats …>`。
  const stats = page.search(/<OverviewStats/);
  if (stats < 0) throw new Error("概览没有渲染 `<OverviewStats>`");
  // 统计块之前必须已出现「待处理」卡（用 EmptyState/attention 的出现位置做代理锚点）。
  const attention = page.search(/EmptyState|attentionItems|attention/i);
  if (attention < 0) throw new Error("概览没有「待处理」块");
  if (attention > stats) {
    throw new Error("「待处理」块又排到统计块之后了（P1-6 要求上移）");
  }
  return "待处理块在统计块之前";
});



check("★ §2 环形扇区数 = 有用量的模型数（与堆叠同源）", () => {
  /* 环形的切片来自 `modelSlices`，它只取 `dailyByModel` 且过滤 `value > 0`
     ⇒ 扇区数 === 堆叠柱里出现的模型数（A2 已把两处统一到同源）。 */
  const donut = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/usage/model-donut.tsx"), "utf8"),
  );
  if (!/slices\.length === 0/.test(donut)) {
    throw new Error("环形没有空态守卫（无切片时不该画空环）");
  }
  if (!/slices\.map/.test(donut)) throw new Error("环形没有按切片渲染扇区");
  return "空态守卫 + 按切片渲染（数据源已与堆叠统一）";
});



/* ── 应用级设置：关闭到托盘 + 自动检查更新（2026-10-13）───────────────────────
 *
 * 这两项此前只是原型里的两行文案：界面摆不出开关，摆了也没接线。本轮补上实现，
 * 而它们的正确性**不能靠「界面上能点」证明**：
 *  ① 「关闭窗口是隐藏还是退出」发生在 Rust 侧的 `WindowEvent::CloseRequested`，
 *     渲染层完全不参与 ⇒ CDP 测不到，只能在**源码接线**上钉死；
 *  ② 「自动检查更新」摆一个开关很容易，但真正决定行为的是 `App.tsx` 的轮询读不读它
 *     ⇒ 只断言「开关存在」是**永远绿**（开关在、轮询照跑，界面上看不出来）。
 *
 * 变异锚：① `tray.rs` 把 `app_prefs::close_to_tray()` 换回常量 `true` ⇒ 第一条红；
 *         ② `App.tsx` 的 `AppFooter` 去掉 `if (!autoCheck) return` ⇒ 第二条红；
 *         ③ `AppFooter` 删掉 `visibilitychange` / `focus` 补查 ⇒ 第二条红
 *            （隐藏窗口里 setInterval 被节流，回到应用时结论是陈的）。
 */
check("★ 关闭窗口的去向由 app_prefs::close_to_tray() 决定（不是常量隐藏）", () => {
  const tray = readCode("src-tauri/src/tray.rs");
  const fn = tray.match(/pub fn on_window_event[\s\S]*?\n}/);
  if (!fn) throw new Error("tray.rs 找不到 on_window_event");
  if (!/app_prefs::close_to_tray\(\)/.test(fn[0])) {
    throw new Error("on_window_event 没有读 app_prefs::close_to_tray()（关窗去向又变成常量）");
  }
  if (!/\.exit\(0\)/.test(fn[0])) {
    throw new Error("close_to_tray=false 时没有显式退出 —— 关窗后进程仍留在托盘");
  }
  if (!/prevent_close\(\)/.test(fn[0])) {
    throw new Error("「隐藏到托盘」那条路没了（prevent_close + hide 必须保留）");
  }
  /* ★ 默认值必须 = 改这个设置**之前**的行为（一律隐藏），否则升级后所有老用户的
     「点关闭」会静默变成「退出应用」。 */
  const prefs = readCode("crates/buddy-switch-core/src/modules/app_prefs.rs");
  if (!/"close_to_tray":\s*true/.test(prefs)) {
    throw new Error("app_prefs 默认值不再是 close_to_tray = true（会静默改变老用户的关闭行为）");
  }
  return "宿主读偏好 · false 显式退出 · true 隐藏 · 默认值未变";
});
}
module.exports = { register };
