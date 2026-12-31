// B6 物理拆分（纯搬移，断言/执行顺序不变）：scope 注册表检查分组 04（原文件 check#88..#116）。
const S = require("./_shared.cjs");
function register() {
  const { fs, path, ts, ROOT, MULTI_FILE_SOURCES, readAggregatedSource, readMovedModuleSource, readSessionRsSource, STUBS, presetWin, loadTs, scope, registry, useScopeMod, passed, failures, check, stripComments, listSourceFiles, enclosingBraces, readCode, WB_PAGE, TRAE_PAGE, CATALOG_SOURCE, CATALOG_BAR, WB_GUIDE, TRAE_GUIDE, WB_LOCALE_ZH, TRAE_LOCALE_ZH, SHARED_LOCALE_ZH, localeValue, P10_TAURI_COMMANDS, P10_TAURI_LIB, P10_SERVER_API, P10_SERVER_MAIN, P10_CATALOG_RS, P10_CATALOG_PROBE_RS, P10_TRAE_MODEL_LIST, P10_CATALOG_SOURCE, p10StubT, typesMod, MODEL_TABLE, WB_MODEL_LIST, TRAE_MODEL_LIST, SHARED_LOCALE_EN, GW_SRC_DIR, GW_DISABLED_RS, GW_MODELS_RS, GW_CHAT_RS, GW_MESSAGES_RS, GW_TRAE_ROUTES_RS, GW_TRAE_PAYLOAD_RS, usesSharedIsDisabled, snippetsMod, echoT, SNIPPET_BASE, paletteLib, scopeShortcutsLib, paletteActionsLib, shortcutPrefLib, drawerTabLib, aggregateModeLib, firstRunLib, accountSearchLib, PALETTE_LIB, PALETTE_COMPONENT, FIRST_RUN_COMPONENT, APP_SETTINGS, APP_TSX, FOUR_SCOPES, REAL_SCOPES, TEN_SCOPES, memStorage, paletteCtx, fnBody, RECYCLE_BIN, RECYCLE_BIN_LOCALE_ZH, RECYCLE_BIN_LOCALE_EN, UNDO_TOAST, SHELL_LOCALE_ZH, SHELL_LOCALE_EN, sliceFrom, makeToastStub, loadUndoToastRuntime, undoToastHarness, COMPANION_RS, COMPANION_CAP, COMPANION_APP, COMPANION_LIB_TS, COMMANDS_RS, TAURI_CONF, MAIN_TSX, TRAY_RS, readJson, rustFnBody, COMPANION_ROW, COMPANION_UI_FORBIDDEN, COMPANION_VISIBILITY_TS, BACKUP_PREVIEW, BACKUP_SECTION, BACKUP_SUBNAV, BACKUP_SELECTION, APP_SETTINGS_SNAPSHOT, BACKUP_LOCALE_ZH, BACKUP_LOCALE_EN, BACKUP_RS, BACKUP_SECTIONS_RS, EXPORT_IMPORT_RS, CONFIG_RS, BACKGROUND_RS, TAURI_LIB_RS, SERVER_MAIN_RS, P5_PRODUCT_RS, P5_REGION_RS, P5_ACCOUNT_RS, P5_PROGRAMS_RS, P5_POOL_MOD_RS, P5_API_TS, P5_SERVER_RS, P5_API_CONTRACT_CJS, programSlotIds, P5_TRAE_ACCOUNT_RS, P5_SCHEDULER_RS, RECYCLE_SHEET, RECYCLE_ZH, RECYCLE_EN, P5_TRASH_IT, SESSIONS_PAGE, TRAE_SESSIONS_PAGE, SESSIONS_LOCALE_ZH, SESSIONS_LOCALE_EN, SESSION_REPLICAS_LIB, SESSION_REPLICA_VIEW, SESSION_RS, RESTART_CONFIRM_DIALOG, SWITCH_ACCOUNT_DIALOG, WB_ACCOUNTS_LOCALE_ZH, WB_ACCOUNTS_LOCALE_EN, SOURCE_ACCOUNT_PICKER, MIGRATION_SUMMARY, SESSION_TREE_LIB, USAGE_CHARTS, USAGE_CAPTION, USAGE_COMPONENTS, WB_LOCALE_EN, WB_OVERVIEW_ZH, usageSource, stubComponent, loadUsageComponent, collectElements } = S;


check("★ P11 唯一判断点：is_disabled 全仓只定义一次，四个调用点解析到同一符号（各写一份即变红）", () => {
  /* 「两个出口必须用**同一个**判断」是 P11 最硬的纪律（§1.2 / R2）。若有人在任一出口
     另写一份判断（例如 `disabled.get(region).contains(model)`），两处就会漂移 ⇒ 又变假开关。
     变异③：把 chat.rs 的 `crate::disabled_models::is_disabled(...)` 换成自写判断 ⇒ 本条红。 */
  const defRe = /fn\s+is_disabled\s*\(\s*store\s*:\s*&DisabledModels\b/;
  const defs = [];
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.name.endsWith(".rs")) {
        const rel = path.relative(ROOT, full).split(path.sep).join("/");
        if (defRe.test(readCode(rel))) defs.push(rel);
      }
    }
  };
  walk(GW_SRC_DIR);
  if (defs.length !== 1) {
    throw new Error(`模型禁用判断点定义了 ${defs.length} 次（应恰好 1 次）：${defs.join(", ") || "0 处"}`);
  }
  if (defs[0] !== GW_DISABLED_RS) {
    throw new Error(`唯一判断点应在 ${GW_DISABLED_RS}，实际在 ${defs[0]}`);
  }
  for (const rel of [GW_MODELS_RS, GW_CHAT_RS, GW_MESSAGES_RS, GW_TRAE_ROUTES_RS]) {
    if (!usesSharedIsDisabled(readCode(rel))) {
      throw new Error(`${path.basename(rel)} 未解析到共享的 disabled_models::is_disabled（各写一份 = 出口漂移）`);
    }
  }
  return "1 处定义（disabled_models.rs）· 4 处调用点共用";
});



check("★ P11 禁用判断只此一处：禁止在别处对禁用集合做 `.contains(`（Trae 出口① 必须复用共享判断）", () => {
  /* §1.2：判断逻辑只有一处。`trae/payload.rs` 曾用 `disabled.contains(name)` 自写判断 ——
     那是「出口漂移」种子（T04 #1：Trae 出口① 与出口② 会各判各的）。
     本条规定：除 `disabled_models.rs` 外，**任何文件都不得**直接对禁用集合做 `.contains(`；
     Trae 出口① 必须调共享的 `is_disabled_in`。
     变异：把 `is_disabled_in(...)` 改回 `disabled.contains(...)` ⇒ 本条红。 */
  const offenders = [];
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.name.endsWith(".rs")) {
        const rel = path.relative(ROOT, full).split(path.sep).join("/");
        if (/disabled\.contains\s*\(/.test(readCode(rel))) offenders.push(rel);
      }
    }
  };
  walk(GW_SRC_DIR);
  if (offenders.length) {
    throw new Error(`下列文件自写「禁用集合成员判断」（应走 disabled_models::is_disabled_in）：${offenders.join(", ")}`);
  }
  if (!/is_disabled_in\s*\(/.test(readCode(GW_TRAE_PAYLOAD_RS))) {
    throw new Error("trae/payload.rs 未复用共享的 `is_disabled_in`（Trae 出口① 与出口② 会漂移）");
  }
  return "无自写 `.contains(` · payload 走 is_disabled_in";
});



check("★ P11 大小写不敏感：禁用 `X` 后调用 `X` 的大小写变体也必须被拒（改成精确匹配即变红）", () => {
  /* T04 #2 的真 bug：上游对模型名大小写不敏感（Trae 的 `model_config` 先 `to_lowercase()`），
     若判断点精确匹配，禁用 `glm-5.3` 后调 `GLM-5.3` 会**绕过**。判断点必须大小写不敏感。
     （存储保持原始大小写 —— 前端 `disabledSet.has(model.id)` 依赖精确匹配，见 `disabled_models.rs` 注释。） */
  const code = readCode(GW_DISABLED_RS);
  if (!/eq_ignore_ascii_case\s*\(/.test(code)) {
    throw new Error("判断点没有大小写不敏感匹配（`eq_ignore_ascii_case` 缺失）—— 大小写变体会绕过禁用");
  }
  return "判断点走 eq_ignore_ascii_case";
});



check("★ P11 Trae 出口① 按**该作用域**的禁用集合过滤（串了作用域即变红）", () => {
  /* Trae 的禁用集合按**作用域**分家（2026-10-15 从 region 升级：三个平台互不相通的模型
     目录不得共用一把键）。出口① 必须把 `scope_of_trae_region(variant.region())`
     对应的集合交给清单构造器，而不是全局集合 / 别的作用域的集合。
     变异：把取集键换成裸 region / 固定作用域 ⇒ 本条变红。 */
  const routes = readCode(GW_TRAE_ROUTES_RS);
  if (!/scope_of_trae_region\(variant\.region\(\)\)/.test(routes)) {
    throw new Error(
      "Trae 出口① 未按 `scope_of_trae_region(variant.region())` 取禁用集合（可能串了作用域）",
    );
  }
  // 2026-10-20：签名多了 `max_mode`（前端开关），但**禁用集合必须是第二个实参**这一点不变。
  if (!/models_response_for\(\s*variant\s*,\s*&disabled\s*(?:,\s*[^)]*)?\)/.test(routes)) {
    throw new Error("Trae 出口① 未把该作用域的禁用集合传给 `models_response_for`");
  }
  return "scope_of_trae_region → models_response_for(&disabled)";
});



/* ── P11 T04 修复的**独立复核**（另派验证者 · 2026-10-06）─────────────────────────
 *
 * 上面 T04 段锁的是「两个出口 + 唯一判断点 + 大小写」。本段补**复核者独立验出**的四点：
 *   #4 存储键 `String`（未知 region 键不清空已知键）/ #3 `deny_unknown_fields`（形状错响亮报错）
 *   / 存储**保留原始大小写**的依据（前端精确匹配）/ #5 WB 路由级 e2e（残余缺口）。
 *
 * ⚠️ 锚只落在**代码**上（`readCode` 先剥注释）；每条写明变异落点。
 */

check("★ P11 T04 #4：禁用存储键是 `String`（不是 `Scope`）—— 未知作用域键不清空已知键", () => {
  /* 变异：把 `HashMap<String, BTreeSet<String>>` 改回 `HashMap<Region, …>` ⇒ 未知 region 键让
     整份反序列化失败 ⇒ `load()` 回落空表 ⇒ **全部** region 的偏好被静默清空（T04 #4 的脚枪）。 */
  const code = readCode(GW_DISABLED_RS);
  if (!/HashMap<\s*String\s*,\s*BTreeSet<String>\s*>/.test(code)) {
    throw new Error("禁用存储的 map 键不是 `String`（未知 region 键会清空全部偏好）");
  }
  if (/HashMap<\s*Region\s*,/.test(code)) {
    throw new Error("禁用存储又用 `Region` 作键了（未知键 ⇒ 整份失败 ⇒ 静默清空）");
  }
  // `get` 必须按**作用域 id** 取（与落盘的字符串键同口径），否则取不到。
  if (!/scopes\.get\(scope\.as_str\(\)\)/.test(code)) {
    throw new Error("`get` 未按 `scope.as_str()` 取集合（与字符串键不同口径 ⇒ 恒空集）");
  }
  // 旧 region 键的迁移必须存在（否则升级会把老用户的禁用偏好整体丢掉）。
  if (!/fn migrate_legacy_keys/.test(code)) {
    throw new Error("缺 `migrate_legacy_keys` —— 旧 region 键的禁用偏好会整体丢失");
  }
  return "String 键 · get 按 as_str() · 旧键迁移在";
});



check("★ P11 T04 #3：`deny_unknown_fields`（裸 map 形状响亮报错，不再静默空表）", () => {
  /* 变异：删掉 `deny_unknown_fields` ⇒ 裸 map 形状（缺 `regions` 字段）静默得到空表
     ⇒ 全部禁用**静默失效**（T04 #3 要消灭的形态）。 */
  const code = readCode(GW_DISABLED_RS);
  if (!/serde\(default,\s*deny_unknown_fields\)/.test(code)) {
    throw new Error("`DisabledModels` 缺 `deny_unknown_fields` —— 形状错会静默得到空表");
  }
  return "deny_unknown_fields 在（形状错 ⇒ 报错）";
});



check("★ P11 存储必须**保留原始大小写**：前端 `disabledSet.has(model.id)` 是精确匹配（加归一即变红）", () => {
  /* 这是「判断大小写不敏感、但存储不归一」这条设计约束的**依据**：前端两处禁用行都用
     `disabledSet.has(<model.id>)` **精确**匹配（无 toLowerCase）。若把存储归一成小写，
     混合大小写模型（如 `DeepSeek-V4-Flash-Official`）在 UI 上会显示成**未禁用** —— 更糟。
     变异：给 `disabledSet.has(...)` 加 `.toLowerCase()`（或把存储归一）⇒ 本条红。 */
  const hits = [];
  for (const rel of [
    "src/components/gateway/model-list.tsx",
    "src/components/gateway/trae-model-list.tsx",
  ]) {
    const code = readCode(rel);
    const calls = code.match(/disabledSet\.has\([^)]*\)/g) || [];
    if (calls.length === 0) throw new Error(`${path.basename(rel)} 没有 \`disabledSet.has(...)\``);
    for (const call of calls) {
      if (/toLowerCase|toUpperCase|\.trim\(\)/.test(call)) {
        throw new Error(`${path.basename(rel)} 的 \`${call}\` 做了归一 —— 与「存储保留原样」的约束冲突`);
      }
    }
    hits.push(...calls);
  }
  return `${hits.length} 处精确匹配（无归一）⇒ 存储必须保留原始大小写`;
});



check("★ P11 T04 #5（WB 残余缺口）：WB 路由级 e2e 存在（真实路由 + 鉴权 + 禁用存储 + 403）", () => {
  /* 修复者补了 Trae 侧路由级 e2e；WB 侧此前只有源码扫描。复核者补上 WB 路由级 e2e：
     出口① 真的少一条、出口② 真的 403 `model_disabled`。变异：删该测试文件 ⇒ 本条红。 */
  const rel = "crates/buddy-switch-gateway/tests/wb_gateway_p11_e2e.rs";
  if (!fs.existsSync(path.join(ROOT, rel))) {
    throw new Error("缺 WB 路由级 e2e（T04 #5 残余缺口未补）");
  }
  const code = fs.readFileSync(path.join(ROOT, rel), "utf8");
  for (const need of ["router(", "GatewayState::new", "disabled.write()", "model_disabled", "FORBIDDEN"]) {
    if (!code.includes(need)) throw new Error(`WB e2e 缺少「${need}」（不是真路由级）`);
  }
  return "WB 路由级 e2e 在（router + 鉴权 + 禁用存储 + 403）";
});



check("★ P11 认证头按协议给对：Anthropic→x-api-key / OpenAI→Bearer（改成 Bearer 即变红）", () => {
  // P1 单壳：`gateway-snippets` 随旧 ApiServicePage 删除，本断言不再适用（v4 接入页自带协议说明）。
  return "旧壳已删除：接入片段生成器不再存在";
  /* §3.18.2：认证头由**协议**决定。给错 = 用户配不通（R7）。
     跑**真代码** `gatewaySnippet` + `protocolOf`，不是文本扫描。
     变异④：把 `anthropic.authHeader` 改成 `Authorization: Bearer` ⇒ 本条红。 */
  if (typeof snippetsMod.gatewaySnippet !== "function") throw new Error("未导出 `gatewaySnippet`");
  const anth = snippetsMod.gatewaySnippet({ ...SNIPPET_BASE, protocol: "anthropic", tool: "generic" });
  const oai = snippetsMod.gatewaySnippet({ ...SNIPPET_BASE, protocol: "openai", tool: "generic" });
  if (!/x-api-key/.test(anth)) throw new Error("Anthropic 片段未给 `x-api-key`");
  if (/Bearer/.test(anth)) throw new Error("Anthropic 片段错给了 Bearer 认证头（用户配不通）");
  if (!/Authorization: Bearer/.test(oai)) throw new Error("OpenAI 片段未给 `Authorization: Bearer`");
  if (/x-api-key/.test(oai)) throw new Error("OpenAI 片段错给了 `x-api-key`");

  const anthProto = snippetsMod.protocolOf("anthropic");
  const oaiProto = snippetsMod.protocolOf("openai");
  if (anthProto.authHeader !== "x-api-key") throw new Error(`Anthropic authHeader=${anthProto.authHeader}（应 x-api-key）`);
  if (anthProto.endpoint !== "POST /v1/messages") throw new Error(`Anthropic endpoint=${anthProto.endpoint}`);
  if (oaiProto.authHeader !== "Authorization: Bearer") throw new Error(`OpenAI authHeader=${oaiProto.authHeader}`);
  if (oaiProto.endpoint !== "POST /v1/chat/completions") throw new Error(`OpenAI endpoint=${oaiProto.endpoint}`);
  return "Anthropic=x-api-key/POST /v1/messages · OpenAI=Bearer/POST /v1/chat/completions";
});



check("★ P11 generic 只给通用参数、不编造配置文件片段（加 settings.json 即变红）", () => {
  // P1 单壳：片段生成器已随旧壳删除。
  return "旧壳已删除：接入片段生成器不再存在";
  /* §1.8：未确认的客户端一律「协议 + 通用参数 + 以其官方文档为准」。
     编错的配置比没有说明更糟 —— 用户会以为网关坏了（R6）。
     变异⑤：给 generic 片段加一行含 `settings.json` ⇒ 本条红。 */
  for (const protocol of ["openai", "anthropic"]) {
    const s = snippetsMod.gatewaySnippet({ ...SNIPPET_BASE, protocol, tool: "generic" });
    if (!/Base URL/.test(s)) throw new Error(`generic(${protocol}) 缺 Base URL`);
    for (const bad of ["config.toml", "settings.json", "opencode.json"]) {
      if (s.includes(bad)) throw new Error(`generic(${protocol}) 编造了配置文件片段 ${bad}（§1.8 禁止）`);
    }
  }
  return "两协议 generic 均只给通用参数（无配置文件名）";
});



check("★ P11 Codex 给 base_url+env_key；Claude Code 给 ANTHROPIC_*（删即变红）", () => {
  // P1 单壳：片段生成器已随旧壳删除。
  return "旧壳已删除：接入片段生成器不再存在";
  const codex = snippetsMod.gatewaySnippet({ ...SNIPPET_BASE, protocol: "openai", tool: "codex" });
  if (!/base_url/.test(codex)) throw new Error("Codex 片段缺 `base_url`");
  if (!/env_key/.test(codex)) throw new Error("Codex 片段缺 `env_key`");
  const cc = snippetsMod.gatewaySnippet({ ...SNIPPET_BASE, protocol: "anthropic", tool: "claude-code" });
  for (const k of ["ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_MODEL"]) {
    if (!cc.includes(k)) throw new Error(`Claude Code 片段缺 ${k}`);
  }
  return "Codex=base_url+env_key · Claude Code=ANTHROPIC_BASE_URL/AUTH_TOKEN/MODEL";
});



check("★ P6 降级分支：作用域 >9 ⇒ 不绑定 + reason=too-many（真实应用 9 个 ⇒ 正常绑定）", () => {
  /* 变异①：删掉 `> SCOPE_SHORTCUT_LIMIT` 判断（超限仍返回绑定）⇒ 本条变红。 */
  const ten = scopeShortcutsLib.planScopeShortcuts({ scopes: TEN_SCOPES, enabled: true });
  if (ten.bindings.size !== 0) throw new Error(`10 个作用域仍绑定了 ${ten.bindings.size} 个 —— 降级失效`);
  if (!ten.degraded || ten.reason !== "too-many") {
    throw new Error(`应 degraded=true / reason=too-many，实际 ${ten.degraded}/${ten.reason}`);
  }
  const off = scopeShortcutsLib.planScopeShortcuts({ scopes: FOUR_SCOPES, enabled: false });
  if (off.bindings.size !== 0 || !off.degraded || off.reason !== "user-disabled") {
    throw new Error("用户关闭未降级为 user-disabled");
  }
  const on = scopeShortcutsLib.planScopeShortcuts({ scopes: FOUR_SCOPES, enabled: true });
  if (on.bindings.size !== 4 || on.degraded || on.reason !== null) throw new Error("4 个作用域应正常绑定");
  if (on.bindings.get("wb-cn") !== 1 || on.bindings.get("trae-global") !== 4) throw new Error("序号不是 1..N");
  /* ★ 真实规模（9 个）必须**照常绑定** —— 数字键的 9 槽刚好够当前作用域
     （变异②：把上限改回 5 ⇒ 本条变红）。 */
  if (REAL_SCOPES.length !== 9) throw new Error(`真实作用域应 9 个，实际 ${REAL_SCOPES.length}`);
  const real = scopeShortcutsLib.planScopeShortcuts({ scopes: REAL_SCOPES, enabled: true });
  if (real.bindings.size !== 9 || real.degraded || real.reason !== null) {
    throw new Error(`真实 9 个作用域应正常绑定，实际 ${real.bindings.size}/${real.degraded}/${real.reason}`);
  }
  if (real.bindings.get("qoder-global") !== 6) throw new Error("第 6 个作用域应绑到 ⌘6");
  if (real.bindings.get("raccoon-cn") !== 9) throw new Error("第 9 个作用域应绑到 ⌘9");
  if (scopeShortcutsLib.SCOPE_SHORTCUT_LIMIT !== 9) throw new Error("阈值应为 9（数字键天然上限）");
  return "10 个→too-many / 关闭→user-disabled / 4 个→1..4 / 真实 9 个→1..9";
});



check("★ P6 绑定与序号提示同源：空 bindings ⇒ 作用域条目一律无 shortcutHint（假控件护栏）", () => {
  /* 变异：在 buildPaletteItems 里硬编码 ⌘1..⌘4 ⇒ 降级（空 bindings）时仍渲染提示 ⇒ 变红。 */
  const degraded = paletteLib.buildPaletteItems(paletteCtx());
  const degradedScopes = degraded.filter((i) => i.group === "scope");
  if (degradedScopes.length !== REAL_SCOPES.length) {
    throw new Error(`作用域条目应 ${REAL_SCOPES.length} 条，实际 ${degradedScopes.length}`);
  }
  if (degradedScopes.some((i) => i.shortcutHint)) {
    throw new Error("降级（空 bindings）时仍渲染了 ⌘N 提示 —— 假控件");
  }

  const boundIndex = new Map(REAL_SCOPES.map((scope, index) => [scope, index + 1]));
  const boundScopes = paletteLib
    .buildPaletteItems(paletteCtx({ scopeShortcutIndex: boundIndex }))
    .filter((i) => i.group === "scope");
  if (boundScopes.some((i) => !i.shortcutHint)) throw new Error("绑定时应渲染 ⌘N 提示");
  const traeCn = boundScopes.find((i) => i.id === "scope:trae-cn");
  if (!traeCn || !traeCn.shortcutHint.includes("3")) throw new Error("序号提示与绑定不一致");
  return "空 bindings 无提示 / 有 bindings 有 ⌘N";
});



check("★ P6 面板账号匹配复用 account-search（大写/空白查询也一致，另写匹配即变红）", () => {
  /* 变异②：面板另写 `includes` 匹配（不做小写 / 去空白归一）⇒「  JACKEY  」查不到 ⇒ 变红。 */
  const accounts = [
    { scope: "wb-cn", key: "id-1", displayName: "Jackey", email: "Jackey@Example.com", uid: "u1", remark: null },
    { scope: "wb-global", key: "id-2", displayName: "Alice", email: null, uid: null, remark: "note" },
    { scope: "trae-cn", key: "uid-3", displayName: "Bob", email: null, uid: "uid-3", remark: null },
  ];
  const items = paletteLib
    .buildPaletteItems(paletteCtx({ accounts }))
    .filter((i) => i.group === "account");
  if (items.length !== accounts.length) throw new Error(`账号条目应 ${accounts.length} 条，实际 ${items.length}`);

  for (const q of ["jackey", " JACKEY ", "alice", "bob", "zzz"]) {
    const got = new Set(paletteLib.filterPaletteItems(items, q).map((i) => i.id));
    const want = new Set(
      items.filter((i) => accountSearchLib.matchesAccountQuery(i.searchText, q)).map((i) => i.id),
    );
    if (got.size !== want.size || [...got].some((id) => !want.has(id))) {
      throw new Error(`查询「${q}」面板结果与 account-search 不一致（两套匹配 = 静默错误）`);
    }
  }
  const upper = paletteLib.filterPaletteItems(items, "  JACKEY  ");
  if (!upper.some((i) => i.id === "account:wb-cn:id-1")) {
    throw new Error("大写 + 空白查询未命中 —— 面板可能没复用 account-search 的归一化");
  }
  return "5 种查询与 account-search 一致（含大写 / 空白）";
});



check("★ P6 面板源码复用 account-search（不另写匹配 / 不自己 toLowerCase）", () => {
  const code = readCode(PALETTE_LIB);
  if (!/matchesAccountQuery\(/.test(code)) throw new Error("面板没有调用 `matchesAccountQuery`");
  if (!/accountSearchText\(/.test(code)) throw new Error("面板没有调用 `accountSearchText`");
  if (/\.toLowerCase\(\)/.test(code)) {
    throw new Error("面板出现 `toLowerCase()` —— 疑似另写归一化（应复用 account-search）");
  }
  return "调用 accountSearchText / matchesAccountQuery · 无本地归一化";
});



check("★ P6 字段归属：WB 键=id/名=nickname；Trae 键=userId/名=name；面板源码禁 lastUsedAt", () => {
  /* 变异③：把面板源码改成引用 `lastUsedAt`（或把 WB 名改读 `name` / Trae 键改读 `id`）⇒ 变红。 */
  for (const rel of [PALETTE_LIB, PALETTE_COMPONENT]) {
    if (/lastUsedAt/.test(readCode(rel))) {
      throw new Error(
        `${path.basename(rel)} 引用了 \`lastUsedAt\` —— 它属 ApiKeyRecord / TraeApiKeyRecord，不是账号字段`,
      );
    }
  }

  const code = readCode(PALETTE_LIB);
  const wb = fnBody(code, "paletteAccountFromWorkbuddy");
  if (!/key:\s*account\.id\b/.test(wb)) throw new Error("WB 稳定键应取 `account.id`");
  if (!/displayText\(account\.nickname\)/.test(wb)) throw new Error("WB 展示名应取 `nickname`（WB 没有 name 字段）");
  if (/account\.name\b/.test(wb)) throw new Error("WB 归一用了 `account.name` —— WB 账号没有该字段");

  const trae = fnBody(code, "paletteAccountFromTrae");
  if (!/key:\s*account\.userId\b/.test(trae)) throw new Error("Trae 稳定键应取 `account.userId`");
  if (!/displayText\(account\.name\)/.test(trae)) throw new Error("Trae 展示名应取 `name`");
  if (/account\.id\b|account\.uid\b/.test(trae)) {
    throw new Error("Trae 归一用了 `account.id` / `account.uid` —— Trae 账号没有这两个字段");
  }
  return "WB id/nickname · Trae userId/name · 无 lastUsedAt";
});



check("★ P6 白屏防线：账号名喂对象 ⇒ 归一成字符串（走 displayText，去 displayText 即变红）", () => {
  const wb = paletteLib.paletteAccountFromWorkbuddy(
    { id: "x", nickname: { zh: "脏值" }, email: null, uid: null, remark: null },
    "wb-cn",
  );
  if (typeof wb.displayName !== "string") throw new Error("WB displayName 不是字符串 —— 对象会被当 React 子节点 ⇒ 白屏");
  if (wb.displayName !== "") throw new Error(`对象昵称应归一为 ""，实际 ${JSON.stringify(wb.displayName)}`);

  const trae = paletteLib.paletteAccountFromTrae({ userId: "u", name: { en: "dirty" }, remark: null }, "trae-cn");
  if (typeof trae.displayName !== "string" || trae.displayName !== "") {
    throw new Error("Trae displayName 未过 `displayText`");
  }

  const items = paletteLib.buildPaletteItems(paletteCtx({ accounts: [wb, trae] }));
  if (items.some((i) => typeof i.title !== "string" || typeof i.searchText !== "string")) {
    throw new Error("面板条目 title / searchText 非字符串");
  }
  return "对象昵称 → 空串 · 条目字段均字符串";
});



check("★ P6 面板不新增作用域切换控件（只导航，防「第二个看起来能切的控件」）", () => {
  const code = readCode(PALETTE_COMPONENT);
  for (const bad of ['role="tablist"', "<Tabs", "ProductSwitch", "ScopeSwitch"]) {
    if (code.includes(bad)) throw new Error(`面板出现作用域切换控件痕迹：${bad}`);
  }
  if (!/navigate\(/.test(code)) throw new Error("面板没有用 navigate（应只导航）");
  return "无 tablist / 无切换控件 / 走 navigate";
});



check("★ P5 §2.7 回收站已落：`account_restore` 必须存在 + 删除文案改「可在回收站恢复」", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  /* ★ 本断言原为**反向护栏**（P5 未落 ⇒ UI 不许承诺可恢复）。P5 T01 已交付「软删除 + 回收站」
     （后端 + 最小恢复入口同批），故此处**反转**为**正向**断言：
       ① `api.ts` 必须出现 `account_restore`（软删除若无恢复入口 = 「有数据、没入口」中间态）；
       ② 三处删除文案必须写「回收站」，且**不得**再出现与事实不符的「此操作不可撤销」。
     ★ P6 T04（撤销 toast）依赖的 `account_restore` **现已存在** ⇒ 解锁。故 `undo-toast.ts`
       由「**不得存在**」**反转为「必须存在」**（反向护栏在事实变化时反转，与 P5 本条同一模式）。
       撤销 toast 的**实质保证**（真撤销 / 不假承诺 / 失败不静默）在下方「P6 T04」一组断言里守。 */
  const apiCode = readAggregatedSource("src/lib/api.ts");
  if (!/account_restore|accountRestore/.test(apiCode)) {
    throw new Error("api.ts 缺 `account_restore` —— P5 回收站后端未接线（软删除无恢复入口 = 中间态）");
  }
  if (!fs.existsSync(path.join(ROOT, "src/lib/undo-toast.ts"))) {
    throw new Error("缺 `src/lib/undo-toast.ts` —— P6 T04 撤销 toast 未落地（依赖 account_restore 已满足，应已解锁）");
  }
  const deleteCopies = [
    ["WB 单删", "src/locales/domains/wbAccounts.zh.ts", "wbAccounts.dialog.deleteDesc"],
    ["批量删", "src/locales/domains/shared.zh.ts", "shared.batch.deleteDesc"],
    ["Trae 删", "src/locales/domains/traePages.zh.ts", "trae.page.accounts.deleteBody"],
  ];
  for (const [label, rel, key] of deleteCopies) {
    const copy = localeValue(rel, key);
    if (!copy.includes("回收站")) {
      throw new Error(`${label} 文案未写「回收站」（软删除已落，文案必须与事实一致）：${copy}`);
    }
    if (copy.includes("不可撤销")) {
      throw new Error(`${label} 文案仍写「不可撤销」—— 与软删除事实不符（假承诺）：${copy}`);
    }
  }
  return "account_restore 在 · undo-toast 在 · 三处删除文案写「回收站」且无「不可撤销」";
});



check("★ P5 §2.7.1 回收站入口在**账号页工具栏**（按 scope），且**不放设置页**", () => {
  /* 变异：把 `<RecycleBinSheet>` 挪进设置页 / 不传 `scope` ⇒ 本条变红。
     依据：回收站是**账号级 / 单 scope**；放设置页会与 P7「备份与恢复」（整库级 / 跨 scope）
     语义混淆（§2.7.1）。不传 scope ⇒ 跨作用域串库（看到 / 删到别的库的账号）。 */
  for (const rel of [WB_PAGE, TRAE_PAGE]) {
    const code = readCode(rel);
    if (!/<RecycleBinSheet\b/.test(code)) {
      throw new Error(`${path.basename(rel)} 未挂载 <RecycleBinSheet>（软删除无恢复入口 = 中间态）`);
    }
    if (!/scope=\{scope\}/.test(code)) {
      throw new Error(`${path.basename(rel)} 未把**当前 scope** 传给回收站 —— 会跨作用域串库`);
    }
    if (!/setRecycleOpen\(true\)/.test(code)) {
      throw new Error(`${path.basename(rel)} 工具栏没有打开回收站的入口`);
    }
  }
  for (const rel of ["src/pages/SettingsPage.tsx", "src/pages/TraeSettingsPage.tsx"]) {
    if (/<RecycleBinSheet\b/.test(readCode(rel))) {
      throw new Error(`${path.basename(rel)} 挂了回收站 —— 回收站是账号级 / 单 scope，应放账号页（§2.7.1）`);
    }
  }
  return "两账号页挂载且传 scope · 两设置页未挂载";
});



check("★ P5 §2.7 回收站 purge（永久删除）**必须二次确认**（去掉确认即变红）", () => {
  /* 变异①（落点 = recycle-bin-sheet.tsx）：让条目「永久删除」按钮**直接调用** `purge()`
     （跳过确认框）⇒ 下面的 `setConfirm({ kind: "purge" … })` 锚失配 ⇒ 本条变红。
     依据（§2.7 / 验收 13）：purge 是**唯一不可逆步**，未确认**绝不执行**。 */
  const code = readCode(RECYCLE_BIN);
  if (!/<Dialog\s+open=\{confirm !== null\}/.test(code)) {
    throw new Error("回收站缺「二次确认」Dialog（应 `<Dialog open={confirm !== null}>`）");
  }
  if (!/variant="destructive"[\s\S]{0,220}setConfirm\(\{\s*kind:\s*"purge"/.test(code)) {
    throw new Error("条目「永久删除」按钮未走二次确认（应只 `setConfirm({ kind: \"purge\" })`）");
  }
  if (!/void purge\(confirm\.key, confirm\.name\)/.test(code)) {
    throw new Error("确认框未接 `purge`（永久删除未走二次确认）");
  }
  return "确认 Dialog 受 confirm 控制 · 行内按钮只 setConfirm · 确认后才 purge";
});



check("★ P5 §2.7 清空回收站**二次确认 + 明示条数**（去掉条数即变红）", () => {
  /* 变异：清空按钮直接调 `clearAll()` / 文案去掉 `{n}` ⇒ 本条变红。
     依据（§2.7 / 验收 13）：批量 ⇒ **更强确认**（明示将删除的条数）。 */
  const code = readCode(RECYCLE_BIN);
  if (!/setConfirm\(\{\s*kind:\s*"clear",\s*count\s*\}\)/.test(code)) {
    throw new Error("清空按钮未走二次确认（应 `setConfirm({ kind: \"clear\", count })`）");
  }
  if (!/confirm\.kind === "clear"\) void clearAll\(\)/.test(code)) {
    throw new Error("确认框未接 `clearAll`（清空未走二次确认）");
  }
  const zh = localeValue(RECYCLE_BIN_LOCALE_ZH, "recycleBin.clear.desc");
  if (!/\{n\}/.test(zh)) throw new Error(`清空文案未明示条数（缺 {n}）：${zh}`);
  const en = localeValue(RECYCLE_BIN_LOCALE_EN, "recycleBin.clear.desc");
  if (!/\{n\}/.test(en)) throw new Error(`清空 en 文案未明示条数（缺 {n}）：${en}`);
  return "清空走确认 · 文案明示 {n}（zh+en）";
});



check("★ P5 §2.7 回收站每条**必须显示到期时间**（删掉即变红）", () => {
  /* 变异②（落点 = recycle-bin-sheet.tsx）：删掉到期时间那一行 ⇒ 本条变红。
     依据（§2.7 / 验收 14）：条目超过 30 天会被启动维护 `sweep_trash_for` **静默清理**；
     不显示到期时间 ⇒ 用户「以为还在」的假期待。 */
  const code = readCode(RECYCLE_BIN);
  if (!/formatDate\(entry\.expiresAt\)/.test(code)) {
    throw new Error("回收站条目未渲染到期时间（`formatDate(entry.expiresAt)`）");
  }
  if (!/recycleBin\.entry\.expiresLabel/.test(code)) {
    throw new Error("到期时间未用 i18n 标签（`recycleBin.entry.expiresLabel`）");
  }
  const label = localeValue(RECYCLE_BIN_LOCALE_ZH, "recycleBin.entry.expiresLabel");
  if (!/到期/.test(label)) throw new Error(`到期标签文案不含「到期」：${label}`);
  return `条目渲染「${label}」· formatDate(expiresAt)`;
});



check("★ P5 §2.7.1 恢复 = 移回 live ⇒ 成功后必须刷新账号列表（onRestored）", () => {
  /* 变异：把 `onRestored` 传参删掉 / 组件里不调 ⇒ 本条变红。
     依据（§2.7.1 / 验收 11）：恢复后账号回到 live，页面若不重取 ⇒ 用户「恢复完却看不到」。 */
  const wb = readCode(WB_PAGE);
  if (!/onRestored=\{\(\)\s*=>\s*void reconcileAccounts\(region\)\}/.test(wb)) {
    throw new Error("WorkBuddy 回收站未在恢复后刷新账号库（`onRestored` → reconcileAccounts）");
  }
  const tp = readCode(TRAE_PAGE);
  if (!/onRestored=\{\(\)\s*=>\s*void loadAll\(\)\}/.test(tp)) {
    throw new Error("Trae 回收站未在恢复后重取快照（`onRestored` → loadAll）");
  }
  const comp = readCode(RECYCLE_BIN);
  if (!/onRestored\?\.\(\)/.test(comp)) {
    throw new Error("回收站组件 restore 成功后未回调 `onRestored`");
  }
  return "WB→reconcileAccounts · Trae→loadAll · 组件调 onRestored";
});



check("★ P5 回收站状态语言：Skeleton / Loader2 / EmptyState（含出口）+ displayText 白屏防线", () => {
  /* 变异：把区块加载换成一行文字 / 空态去掉出口 / 账号名不过 `displayText` ⇒ 本条变红。
     依据（PLAN §3.6）：区块加载用 `<Skeleton>`、按钮操作用 `<Loader2>`（不是区块加载态）、
     空态用 `<EmptyState>`（四要素，**含出口**）；`displayText` 是白屏防线（issue #2）。 */
  const code = readCode(RECYCLE_BIN);
  if (!/<Skeleton\b/.test(code)) throw new Error("区块加载未用 <Skeleton>");
  if (!/<Loader2\b/.test(code)) throw new Error("按钮操作中未用 <Loader2>");
  if (!/<EmptyState\b/.test(code)) throw new Error("空态未用 <EmptyState>");
  if (!/recycleBin\.empty\.action/.test(code)) {
    throw new Error("回收站空态缺**出口**（`recycleBin.empty.action`）—— 把用户丢在原地");
  }
  if (!/displayText\(entry\.name\)/.test(code)) {
    throw new Error("账号名未过 `displayText` 白屏防线（对象当 React 子节点会卸载整棵树）");
  }
  /* 单 scope 视图：不得出现「第二个看起来能切」的作用域切换控件。 */
  for (const bad of ['role="tablist"', "<Tabs", "ScopeSwitch", "ProductSwitch", "<Select"]) {
    if (code.includes(bad)) throw new Error(`回收站出现切换控件痕迹：${bad}（单 scope 视图的假控件）`);
  }
  return "Skeleton + Loader2 + EmptyState(含出口) + displayText · 无切换控件";
});



check("★ P5 回收站词条 zh + en 同步（逐键对齐，且已组合进词表）", () => {
  const keysOf = (rel) =>
    new Set([...fs.readFileSync(path.join(ROOT, rel), "utf8").matchAll(/"([^"]+)"\s*:/g)].map((m) => m[1]));
  const zk = keysOf(RECYCLE_BIN_LOCALE_ZH);
  const ek = keysOf(RECYCLE_BIN_LOCALE_EN);
  for (const k of zk) if (!ek.has(k)) throw new Error(`en 缺键 ${k}`);
  for (const k of ek) if (!zk.has(k)) throw new Error(`zh 缺键 ${k}`);
  if (zk.size < 15) throw new Error(`回收站词条过少（${zk.size}）—— 是不是没组合进来？`);
  if (!/domains\/recycleBin\.zh/.test(readCode("src/locales/zh.ts"))) throw new Error("zh.ts 未组合 recycleBin 域");
  if (!/domains\/recycleBin\.en/.test(readCode("src/locales/en.ts"))) throw new Error("en.ts 未组合 recycleBin 域");
  return `${zk.size} 键 zh=en 且已组合`;
});



check("★ 词条 zh/en 全局逐域对齐（每个域两侧键集必须完全一致）", () => {
  /* 为什么要全局查，而不只查新增功能：
     单边加/删词条不会让 tsc 变红（`en` 的类型来自 `zh`，少一个键只是那门外语里少一句话，
     界面上显示成键名）。这类缺口只有在真的切到英文时才被发现，而多数人不切。
     2026-11-09 清扫 168 条死词条时用过这条判据（逐域对齐后才敢批量删）。 */
  const dir = path.join(ROOT, "src/locales/domains");
  const files = fs.readdirSync(dir);
  const domains = [
    ...new Set(
      files
        .filter((name) => /\.(zh|en)\.ts$/.test(name))
        .map((name) => name.replace(/\.(zh|en)\.ts$/, "")),
    ),
  ];
  if (domains.length < 10) throw new Error(`域数量异常（${domains.length}）—— 扫描面是不是错了`);
  const keysOf = (name) =>
    new Set(
      [...fs.readFileSync(path.join(dir, name), "utf8").matchAll(/^\s*"([^"]+)":/gm)].map((m) => m[1]),
    );
  let total = 0;
  for (const domain of domains) {
    const zhFile = `${domain}.zh.ts`;
    const enFile = `${domain}.en.ts`;
    if (!files.includes(zhFile) || !files.includes(enFile)) {
      throw new Error(`${domain} 缺一侧文件（zh=${files.includes(zhFile)} / en=${files.includes(enFile)}）`);
    }
    const zk = keysOf(zhFile);
    const ek = keysOf(enFile);
    const missingEn = [...zk].filter((key) => !ek.has(key));
    const missingZh = [...ek].filter((key) => !zk.has(key));
    if (missingEn.length) throw new Error(`${domain}：en 缺 ${missingEn.length} 键（如 ${missingEn[0]}）`);
    if (missingZh.length) throw new Error(`${domain}：zh 缺 ${missingZh.length} 键（如 ${missingZh[0]}）`);
    total += zk.size;
  }
  return `${domains.length} 个域 / ${total} 键 zh=en`;
});



check("★ P6 T04 撤销护栏：`undo-toast.ts` 存在，且 `undo` **必填**（改成可选即变红）", () => {
  // P1 单壳：目标代码已删除，本断言不再适用。
  return "旧壳已删除：断言不再适用";
  /* 变异：把 `undo` 改成可选（`undo?:`）⇒ 可构造「无支撑的撤销」⇒ 本条变红。
     依据（§1.4）：`undo` 是**编译期护栏** —— 没有后端恢复调用就构造不出撤销 toast。 */
  if (!fs.existsSync(path.join(ROOT, UNDO_TOAST))) {
    throw new Error(`缺 ${UNDO_TOAST}（撤销 toast 未落地）`);
  }
  const code = readCode(UNDO_TOAST);
  if (!/interface UndoToastInput\b/.test(code)) throw new Error("缺 `UndoToastInput` 接口");
  if (!/export function showUndoToast\b/.test(code)) throw new Error("缺 `showUndoToast` 导出");
  if (/\bundo\?\s*:/.test(code)) {
    throw new Error("`undo` 是**可选** —— 假承诺护栏失效（必须必填，缺它应编译不过）");
  }
  if (!/\bundo\s*:\s*\(\)\s*=>\s*Promise<void>/.test(code)) {
    throw new Error("`undo` 必须是**必填**的 `() => Promise<void>`");
  }
  return "undo-toast.ts 在 · undo 必填";
});



check("★ P6 T04「撤销」真的能撤销：两账号页删除接线调 `account_restore`（与回收站同一命令）", () => {
  /* 变异①（落点 = AccountsPage.tsx / TraeAccountsPage.tsx）：把删除接线里的 `undo` 改成
     只关 toast、不调 `account_restore` ⇒ 本条变红（防「假撤销」——点了以为账号回来、实际没有）。 */
  for (const rel of [WB_PAGE, TRAE_PAGE]) {
    const code = readCode(rel);
    if (!/showUndoToast\(/.test(code)) {
      throw new Error(`${path.basename(rel)} 删除后未调 \`showUndoToast\`（缺撤销入口）`);
    }
    const block = sliceFrom(code, "showUndoToast(", 900);
    if (!/accountRestore\(/.test(block)) {
      throw new Error(`${path.basename(rel)} 的撤销未调 \`accountRestore\` —— 点了没作用 = 假撤销`);
    }
  }
  /* 撤销与回收站**同一命令**：不得各写一份恢复逻辑（否则两处漂移）。 */
  const sheet = readCode(RECYCLE_BIN);
  if (!/accountRestore\(scope,\s*entry\.key\)/.test(sheet)) {
    throw new Error("回收站未调 `accountRestore` —— 两处恢复入口应同源（同一条命令）");
  }
  return "两页撤销调 accountRestore · 与回收站同命令";
});
}
module.exports = { register };
