// B6 物理拆分（纯搬移，断言/执行顺序不变）：scope 注册表检查分组 09（原文件 check#233..#261）。
const S = require("./_shared.cjs");
function register() {
  const { fs, path, ts, ROOT, MULTI_FILE_SOURCES, readAggregatedSource, readMovedModuleSource, readSessionRsSource, STUBS, presetWin, loadTs, scope, registry, useScopeMod, passed, failures, check, stripComments, listSourceFiles, enclosingBraces, readCode, WB_PAGE, TRAE_PAGE, CATALOG_SOURCE, CATALOG_BAR, WB_GUIDE, TRAE_GUIDE, WB_LOCALE_ZH, TRAE_LOCALE_ZH, SHARED_LOCALE_ZH, localeValue, P10_TAURI_COMMANDS, P10_TAURI_LIB, P10_SERVER_API, P10_SERVER_MAIN, P10_CATALOG_RS, P10_CATALOG_PROBE_RS, P10_TRAE_MODEL_LIST, P10_CATALOG_SOURCE, p10StubT, typesMod, MODEL_TABLE, WB_MODEL_LIST, TRAE_MODEL_LIST, SHARED_LOCALE_EN, GW_SRC_DIR, GW_DISABLED_RS, GW_MODELS_RS, GW_CHAT_RS, GW_MESSAGES_RS, GW_TRAE_ROUTES_RS, GW_TRAE_PAYLOAD_RS, usesSharedIsDisabled, snippetsMod, echoT, SNIPPET_BASE, paletteLib, scopeShortcutsLib, paletteActionsLib, shortcutPrefLib, drawerTabLib, aggregateModeLib, firstRunLib, accountSearchLib, PALETTE_LIB, PALETTE_COMPONENT, FIRST_RUN_COMPONENT, APP_SETTINGS, APP_TSX, FOUR_SCOPES, REAL_SCOPES, TEN_SCOPES, memStorage, paletteCtx, fnBody, RECYCLE_BIN, RECYCLE_BIN_LOCALE_ZH, RECYCLE_BIN_LOCALE_EN, UNDO_TOAST, SHELL_LOCALE_ZH, SHELL_LOCALE_EN, sliceFrom, makeToastStub, loadUndoToastRuntime, undoToastHarness, COMPANION_RS, COMPANION_CAP, COMPANION_APP, COMPANION_LIB_TS, COMMANDS_RS, TAURI_CONF, MAIN_TSX, TRAY_RS, readJson, rustFnBody, COMPANION_ROW, COMPANION_UI_FORBIDDEN, COMPANION_VISIBILITY_TS, BACKUP_PREVIEW, BACKUP_SECTION, BACKUP_SUBNAV, BACKUP_SELECTION, APP_SETTINGS_SNAPSHOT, BACKUP_LOCALE_ZH, BACKUP_LOCALE_EN, BACKUP_RS, BACKUP_SECTIONS_RS, EXPORT_IMPORT_RS, CONFIG_RS, BACKGROUND_RS, TAURI_LIB_RS, SERVER_MAIN_RS, P5_PRODUCT_RS, P5_REGION_RS, P5_ACCOUNT_RS, P5_PROGRAMS_RS, P5_POOL_MOD_RS, P5_API_TS, P5_SERVER_RS, P5_API_CONTRACT_CJS, programSlotIds, P5_TRAE_ACCOUNT_RS, P5_SCHEDULER_RS, RECYCLE_SHEET, RECYCLE_ZH, RECYCLE_EN, P5_TRASH_IT, SESSIONS_PAGE, TRAE_SESSIONS_PAGE, SESSIONS_LOCALE_ZH, SESSIONS_LOCALE_EN, SESSION_REPLICAS_LIB, SESSION_REPLICA_VIEW, SESSION_RS, RESTART_CONFIRM_DIALOG, SWITCH_ACCOUNT_DIALOG, WB_ACCOUNTS_LOCALE_ZH, WB_ACCOUNTS_LOCALE_EN, SOURCE_ACCOUNT_PICKER, MIGRATION_SUMMARY, SESSION_TREE_LIB, USAGE_CHARTS, USAGE_CAPTION, USAGE_COMPONENTS, WB_LOCALE_EN, WB_OVERVIEW_ZH, usageSource, stubComponent, loadUsageComponent, collectElements } = S;


check("★ P3(独立) 概览「对比昨日」不编造（跑真组件：昨日=0 ⇒ 「昨日无数据」，无 Infinity/NaN）", () => {
  /* 变异：去掉 `yesterdayTotal <= 0` 守卫（直接除）⇒ 昨日=0 会算出 Infinity/NaN ⇒ 本条变红。
     硬编码 `+12%`（P0-2 禁止）也会被源码扫描抓到。 */
  const src0 = readCode("src/components/overview/overview-stats.tsx");
  if (/\+\s*12\s*%|Infinity|NaN/.test(src0)) throw new Error("源码出现硬编码 +12% / Infinity / NaN");

  const pad = (v) => String(v).padStart(2, "0");
  const dateKey = (d) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  const dict = {
    "wbOverview.today.up": localeValue(WB_OVERVIEW_ZH, "wbOverview.today.up"),
    "wbOverview.today.down": localeValue(WB_OVERVIEW_ZH, "wbOverview.today.down"),
    "wbOverview.today.flat": localeValue(WB_OVERVIEW_ZH, "wbOverview.today.flat"),
    "wbOverview.today.noBaseline": localeValue(WB_OVERVIEW_ZH, "wbOverview.today.noBaseline"),
  };
  const t = (key, params) => {
    let out = Object.prototype.hasOwnProperty.call(dict, key) ? dict[key] : `[${key}]`;
    if (params) for (const [k, v] of Object.entries(params)) out = out.replace("{" + k + "}", String(v));
    return out;
  };
  const React = require("react");
  const run = (todayTotal, yesterdayTotal) => {
    const today = dateKey(new Date());
    const yesterday = dateKey(new Date(Date.now() - 86_400_000));
    /* 统计行直吃 `useOverviewMetrics` 归一后的 `OverviewMetrics`（与页面同形状）。 */
    const metrics = {
      loading: false,
      token: {
        days: [
          { key: yesterday, total: yesterdayTotal, records: 1 },
          { key: today, total: todayTotal, records: 1 },
        ],
        today: todayTotal,
        yesterday: yesterdayTotal,
      },
      credits: null,
      gateway: null,
    };
    const stubs = {
      react: {
        ...React,
        useState: (init) => [typeof init === "function" ? init() : init, () => {}],
        useMemo: (fn) => fn(),
        useEffect: () => {},
      },
      "lucide-react": new Proxy({}, { get: () => stubComponent("Icon") }),
      "@/components/usage/stat-tiles": { StatTiles: stubComponent("StatTiles") },
      "@/components/usage/format": { exactTokens: (v) => String(v), compactTokens: (v) => String(v), formatCredits: (v) => String(v) },
      "@/lib/format": loadTs(path.join(ROOT, "src/lib/format.ts")),
      "@/lib/i18n": { useT: () => t },
    };
    const mod = loadUsageComponent("src/components/overview/overview-stats.tsx", stubs);
    const tree = mod.OverviewStats({ metrics, accountCount: 1, attentionCount: 0, accountsLoading: false });
    const el = collectElements(tree).find((e) => e.type && e.type.displayName === "StatTiles");
    if (!el) throw new Error("Token 有量却没渲染 StatTiles（渲染出错）");
    /* 「对比昨日」现挂在「今日 Token」tile 的 `hint`（tile 顺序：账号 / Token / 积分 / 网关）。 */
    return el.props.tiles.map((x) => x.hint);
  };
  const zero = run(100, 0)[1];
  if (/Infinity|NaN|%/.test(zero)) throw new Error(`昨日=0 却给了百分比 / 非有限值：${zero}`);
  if (zero !== dict["wbOverview.today.noBaseline"]) throw new Error(`昨日=0 应显示「${dict["wbOverview.today.noBaseline"]}」，实得 ${zero}`);
  const up = run(112, 100)[1];
  if (!/\+12/.test(up)) throw new Error(`112 vs 100 应算出 +12，实得 ${up}`);
  const down = run(50, 100)[1];
  if (!/-50/.test(down)) throw new Error(`50 vs 100 应算出 -50，实得 ${down}`);
  return `昨日=0 ⇒ ${zero}；112/100 ⇒ ${up}；50/100 ⇒ ${down}`;
});



check("★ P3(独立) 空数据不渲染：每个 recharts 组件空数组 ⇒ 返回 null（不是画空图）", () => {
  /* 变异：删掉某组件的 `length === 0 ⇒ return null` 守卫 ⇒ 本条变红（§3.4 规则 1）。 */
  const files = [
    "stacked-daily-bar", "cumulative-area", "model-donut", "model-ranking",
    "session-scatter", "session-ranking", "credit-diverging-bar", "credit-balance-area", "credit-expiry-bars",
  ];
  for (const f of files) {
    if (!/length === 0\s*\)\s*return null/.test(readCode(`${USAGE_COMPONENTS}/${f}.tsx`))) {
      throw new Error(`${f} 缺「空数组 ⇒ return null」守卫（可能画空图）`);
    }
  }
  /* 热力图是自绘网格（无 length 守卫），由**调用方**按「有数据才渲染」兜底。 */
  if (!/heatmapHasData\s*\?/.test(readCode("src/pages/TokenStatsPage.tsx"))) {
    throw new Error("热力图没有「有数据才渲染」兜底（会画空网格）");
  }
  return `${files.length} 个组件空即 null · 热力图由调用方兜底`;
});



check("★ P3(独立) 两种空态文案不同：真没有 vs 被筛没（zh+en，混用即变红）", () => {
  const noDataZh = localeValue(WB_LOCALE_ZH, "wbStats.usage.empty.noData");
  const filteredZh = localeValue(WB_LOCALE_ZH, "wbStats.usage.empty.filtered");
  const noDataEn = localeValue(WB_LOCALE_EN, "wbStats.usage.empty.noData");
  const filteredEn = localeValue(WB_LOCALE_EN, "wbStats.usage.empty.filtered");
  if (!noDataZh || !filteredZh || noDataZh === filteredZh) throw new Error(`zh 两种空态文案相同：${noDataZh}`);
  if (!noDataEn || !filteredEn || noDataEn === filteredEn) throw new Error(`en 两种空态文案相同：${noDataEn}`);
  const page = readCode("src/pages/TokenStatsPage.tsx");
  if (!/empty\.filtered/.test(page) || !/empty\.viewAll/.test(page)) {
    throw new Error("「被筛没」空态缺「看近 30 天」出口");
  }
  return `zh: 「${noDataZh}」≠「${filteredZh}」`;
});



check("★ P3(独立) 区块级空态**四要素含出口**（整视图空也必须给出口）", () => {
  /* §1.6：一个视图全部图都空 ⇒ 区块级 EmptyState（icon+title+description+**出口**）。
     变异：删掉任一 `<EmptyState>` 的 `action=` ⇒ 本条变红。 */
  const page = readCode("src/pages/TokenStatsPage.tsx");
  const opens = (page.match(/<EmptyState\b/g) || []).length;
  const actions = (page.match(/\baction=/g) || []).length;
  if (opens < 4) throw new Error(`TokenStatsPage 的 <EmptyState> 只有 ${opens} 个（断言失效？）`);
  if (opens !== actions) throw new Error(`<EmptyState> ${opens} 个，但 action= 只有 ${actions} 个 —— 有空态缺出口`);
  return `${opens} 个空态均含出口`;
});



check("★ P3(独立) 趋势视图 ≥4 张图，每张经 `ChartFrame`（role=img + 中文 aria-label 兜底）", () => {
  /* 变异：给趋势视图删一张图 / 去掉 ChartFrame 的 role=img ⇒ 本条变红（契约 1）。 */
  const page = readCode("src/pages/TokenStatsPage.tsx");
  const trend = page.slice(page.indexOf("function TrendView"), page.indexOf("function ModelsView"));
  if (trend.length === 0) throw new Error("找不到 TrendView（断言失效：是否改名？）");
  const frames = (trend.match(/<ChartFrame\b/g) || []).length;
  if (frames < 4) throw new Error(`趋势视图只有 ${frames} 张图（契约 1 要求 ≥4）`);
  const ariaLabels = (trend.match(/ariaLabel=/g) || []).length;
  if (ariaLabels < frames) throw new Error(`有图缺 ariaLabel（${ariaLabels}/${frames}）`);
  const frame = readCode(`${USAGE_COMPONENTS}/chart-frame.tsx`);
  if (!/role="img"/.test(frame)) throw new Error('ChartFrame 没给 role="img"');
  if (!/aria-label=\{ariaLabel\}/.test(frame)) throw new Error("ChartFrame 没把 ariaLabel 落到 role=img 容器上");
  return `趋势 ${frames} 张图 · ChartFrame role=img + aria-label`;
});



check("★ P3(独立) 余额曲线图注注明「回推」+「非 0」（zh+en，经统一出口；基线=0 时不撒谎）", () => {
  /* 契约 11：余额曲线基线不锚 0 ⇒ 图注**必须**写明「非 0」（否则高位波动被读成没变）。
     但 baseline 真的落在 0 时不许硬写「非 0」（那是撒谎）⇒ 走不含该措辞的变体。 */
  const zh = localeValue(WB_LOCALE_ZH, "wbStats.usage.caption.balance");
  const en = localeValue(WB_LOCALE_EN, "wbStats.usage.caption.balance");
  if (!/回推/.test(zh)) throw new Error(`zh 余额图注没注明「回推」：${zh}`);
  if (!/非 0/.test(zh)) throw new Error(`zh 余额图注没注明「非 0」：${zh}`);
  if (!/back-derived/i.test(en)) throw new Error(`en 余额图注没注明 back-derived：${en}`);
  if (!/not zero/i.test(en)) throw new Error(`en 余额图注没注明 not zero：${en}`);
  const cap = loadTs(path.join(ROOT, USAGE_CAPTION));
  const t = (k) => k;
  if (cap.balanceCaption(t, 1, 2, 10) !== "wbStats.usage.caption.balance") {
    throw new Error("baseline>0 时没走含「非 0」的变体");
  }
  if (cap.balanceCaption(t, 1, 2, 0) !== "wbStats.usage.caption.balanceZero") {
    throw new Error("baseline=0 时仍声称「非 0」（撒谎）");
  }
  return `zh=${zh}`;
});



check("★ F5 过期 / 需重登账号不给「手动签到」（卡片菜单与批量签到同口径）", () => {
  /* 原型 F5（`verify-behaviors.cjs:665-670`）：过期账号不给「手动签到」入口。
     ⚠️ 曾经的漏洞：**抽屉**里本就没有该入口（原型断言因此**空转通过**），而**卡片菜单**仍给
     ⇒ 卡片给入口、批量签到却把这类账号算「结构性失败」⇒ **两处口径自相矛盾**。
     本断言锚**卡片菜单的渲染条件**，防它退化回「只看 todayCheckedIn」。 */
  /* ⚠️ 2026-10-18：菜单按原型改成**三态**（已签到 / 凭据失效 / 可点），并且结构抽到了
     `account-more-menu.tsx`（卡片与表格共用同一份）。断言因此改为守住三态的**顺序与门控**：
       已签到 ⇒ 禁用状态行；凭据失效 ⇒ 禁用状态行「需先登录」；其余才给可点的「手动签到」。
     守的是**行为**，不是某段字面量 —— 组件搬家 / 写法调整不该让守门变摆设。 */
  const sources = ["src/components/account-more-menu.tsx", "src/components/account-card.tsx"]
    .map((file) => stripComments(fs.readFileSync(path.join(ROOT, file), "utf8")))
    .join("\n");
  if (!/Boolean\(expired\) \|\| Boolean\(needsRelogin\)/.test(sources)) {
    throw new Error("凭据失效判定丢了 expired / needsRelogin 任一项（F5 违反）");
  }
  const deadBranch = sources.indexOf("credentialDead ? (");
  const checkedBranch = sources.indexOf("todayCheckedIn === true ? (");
  const liveBranch = sources.indexOf("todayCheckedIn === false ? (");
  if (checkedBranch < 0 || deadBranch < 0 || liveBranch < 0) {
    throw new Error("签到三态的分支不完整（可能已重构，请更新本断言）");
  }
  if (!(checkedBranch < deadBranch && deadBranch < liveBranch)) {
    throw new Error("签到三态顺序不对 —— 必须先判「已签到」，再判「凭据失效」，最后才给可点入口");
  }
  const deadSlice = sources.slice(deadBranch, liveBranch);
  if (!/MenuStateItem/.test(deadSlice)) {
    throw new Error("凭据失效分支渲染的是可点入口而不是禁用状态行（F5 违反）");
  }
  if (!/needLogin/.test(deadSlice)) {
    throw new Error("凭据失效分支缺少「需先登录」说明 —— 用户看不出为什么点不了");
  }
  return "expired + needsRelogin 双门控 · 三态顺序正确";
});



check("★ F5（Qoder）：卡片/表格**同一个菜单**，签到三态齐全，且「未知」时仍留入口", () => {
  /* 2026-10-21 实测缺陷：Qoder 的卡片菜单里**没有签到项**（只有「刷新签到状态」），
     用户只能先勾选账号走批量条、或打开抽屉才签得了。原型 `acctMenuInner` 一直是有的 ——
     实现漏了，而没有任何门禁守它。
     本断言守三件事（都是**行为**，不是字面量）：
       ① 三态顺序：已签到 → 凭据不可用 → 可点（与 WB 同口径）；
       ② **未知也必须留入口**：Qoder 的签到态常为「未知」，照搬 WB 的「未知不渲染」
          会让入口时有时无 —— 所以要求有专门的未知态说明；
       ③ 页面与表格**真的接上**了 `onCheckin` / `renderActions`（否则菜单项恒 disabled = 死入口）。 */
  const menu = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/qoder/qoder-account-card.tsx"), "utf8"),
  );
  const page = stripComments(
    fs.readFileSync(path.join(ROOT, "src/pages/QoderAccountsPage.tsx"), "utf8"),
  );
  const checked = menu.indexOf("checkinToday === true ? (");
  const dead = menu.indexOf("credentialDead ? (");
  const live = menu.indexOf("onCheckin?.(account)", dead);
  if (checked < 0 || dead < 0 || live < 0) {
    throw new Error("Qoder 签到三态分支不完整（可能已重构，请更新本断言）");
  }
  if (!(checked < dead && dead < live)) {
    throw new Error("Qoder 签到三态顺序不对 —— 先判已签到，再判凭据不可用，最后才给可点入口");
  }
  const deadSlice = menu.slice(dead, live);
  if (!/MenuStateItem/.test(deadSlice) || !/needLogin/.test(deadSlice)) {
    throw new Error("凭据不可用时要渲染「需先登录」状态行，而不是可点入口");
  }
  if (!/checkinUnknownHint/.test(menu)) {
    throw new Error("签到态未知时没有说明 —— 照搬 WB「未知不渲染」会让入口时有时无");
  }
  if (!/onCheckin=\{\(account\) => void runCheckin\(\[account\]\)\}/.test(page)) {
    throw new Error("Qoder 账号页没把 onCheckin 接给卡片 —— 菜单项会恒 disabled（死入口）");
  }
  if (!/renderActions=\{\(account\) => \(\s*<QoderAccountMenu/.test(page)) {
    throw new Error("表格视图没有接同一个菜单（renderActions）—— 卡片有、表格没有 = 两形态分叉");
  }
  return "三态顺序 · 未知留入口 · 卡片与表格同源";
});



check("★ P1-5 账号卡可键盘聚焦（tabIndex + 语义 role + Enter/Space 有用途）", () => {
  /* 原型 P1-5（`verify-behaviors.cjs:452-457`）：卡片根元素须 `tabindex="0"` 且有 `role`。
     ⚠️ 只加 tabIndex 不加键盘处理 = 「**可聚焦但无操作**」（WCAG 2.4.3 反模式）⇒
     本断言**同时**要求 onKeyDown 接 onOpenDetail，防止"为过断言而只贴一个 tabIndex"。 */
  const src = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/account-card.tsx"), "utf8"),
  );
  if (!/<article[\s\S]{0,500}?tabIndex=\{0\}/.test(src)) {
    throw new Error("账号卡根元素缺 tabIndex={0} —— 卡片不可 Tab 聚焦（P1-5 违反）");
  }
  if (!/<article[\s\S]{0,500}?role="article"/.test(src)) {
    throw new Error("账号卡根元素缺显式 role（P1-5 违反）");
  }
  if (!/onKeyDown=\{[\s\S]{0,400}?onOpenDetail/.test(src)) {
    throw new Error("卡片可聚焦但无键盘处理 —— 「可聚焦无操作」无障碍反模式");
  }
  return "tabIndex + role + Enter/Space 打开详情";
});



check("★★ 整卡/整行打开详情必须走共用守卫（Portal 菜单项不是 button）", () => {
  /* 2026-10-22 用户报障：「账号卡片的更多操作中，每次点击上面的任何一个操作，侧拉抽屉都被打开」。
     根因不是漏写守卫，而是**守卫判据选错了维度**：
       · Radix `DropdownMenuContent` 经 Portal 挂到 `<body>` ⇒ DOM 上不在卡片内，
         但 React 树里仍在卡片内 ⇒ 冒泡照样回到 `<article onClick>`；
       · 菜单项是 `Primitive.div[role="menuitem"]`，**不是 `<button>`**（`@radix-ui/react-menu`）
         ⇒ 旧的 `closest("button, a, input, …")` 一条也命中不了。
     顺着旧判据打补丁（往选择器里塞 `[role='menuitem']`）治不了根：`select` / `popover` /
     `dialog` 都是同一套 Portal 手法，每加一个控件要再补一次，且**漏了不报错**、只静默开抽屉。
     ⇒ 本断言钉住两件事：
       ① 四处「点整块开详情」都用共用判据 `shouldOpenAccountDetail`；
       ② 不许再手写 `closest("button, …")` 那种判据（它已经错过一次）。 */
  const targets = [
    "src/components/account-card.tsx",
    "src/components/trae-account-card.tsx",
    "src/components/qoder/qoder-account-card.tsx",
    "src/components/account-table.tsx",
  ];
  for (const rel of targets) {
    const src = stripComments(fs.readFileSync(path.join(ROOT, rel), "utf8"));
    if (!/shouldOpenAccountDetail\(/.test(src)) {
      throw new Error(
        `${rel} 打开详情前没过共用判据 \`shouldOpenAccountDetail\` —— Portal 里的菜单项（div[role=menuitem]）会被当成点整卡`,
      );
    }
    if (/closest\(\s*["'`]button,/.test(src)) {
      throw new Error(
        `${rel} 又手写了 \`closest("button, …")\` 判据 —— 该判据拦不住 Portal 菜单项（2026-10-22 报障根因），请用 \`shouldOpenAccountDetail\``,
      );
    }
  }
  const guard = stripComments(
    fs.readFileSync(path.join(ROOT, "src/lib/account-open-guard.ts"), "utf8"),
  );
  if (!/currentTarget\.contains\(target\)/.test(guard)) {
    throw new Error(
      "account-open-guard 缺 `currentTarget.contains(target)` —— 这是拦 Portal 内容的唯一稳定判据",
    );
  }
  for (const role of ["menuitem", "button"]) {
    if (!new RegExp(`role='${role}'`).test(guard)) {
      throw new Error(
        `account-open-guard 的豁免选择器缺 \`[role='${role}']\` —— ${role} 不是 <button> 标签，只列标签名会漏`,
      );
    }
  }
  return "四处同源 · 拦 Portal 弹层 + 非 button 控件";
});



check("★ P3 会话散点：四侧留边 + ZAxis range 存在（防气泡溢出绘图区）", () => {
  /* 审计 #12：原型要求「气泡不溢出绘图区」，真实由 recharts 布局保证 —— **此前无断言**。
     ⚠️ 本断言只锚**静态配置**（四侧 margin + ZAxis range 存在）；
     **「视觉上真的不溢出」仍需人工看图**（无头环境验不了）。
     ⚠️ 另注：`h-[220px]` 配 `range=[60,420]` 的**像素半径**上限偏大，**已在 §G 标注待视觉复核**。 */
  const src = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/usage/session-scatter.tsx"), "utf8"),
  );
  const m = src.match(/margin=\{\{([^}]*)\}\}/);
  if (!m) throw new Error("会话散点没有 margin 留边 —— 气泡会贴边 / 溢出");
  for (const side of ["top", "right", "bottom", "left"]) {
    if (!new RegExp(`${side}\\s*:`).test(m[1])) {
      throw new Error(`会话散点 margin 缺 ${side} —— 该侧无留边`);
    }
  }
  if (!/ZAxis[\s\S]{0,200}?range=\{\[/.test(src)) {
    throw new Error("会话散点缺 ZAxis range —— 气泡半径不可控（可能溢出）");
  }
  return "四侧留边 + ZAxis range 存在（视觉仍需人工）";
});



check("★ 会话视图必须**截断渲染**（会话可达 1.5 万，全量渲染要等数秒）", () => {
  /* ## 为什么必须有这条
     会话 = 一个 jsonl 一条，实测重用户 1.5 万条。原型契约 8（「排行条数 = 气泡数 =
     会话数」）按**几十**量级写的，全量渲染 = 2×N 个 DOM 节点 + N 个散点
     （实测 1.5 万行纯 innerHTML + 强制布局 0.69s，React 重建 + recharts 还要翻数倍）。
     ⇒ 有意偏离契约 8：只渲染前 `SESSION_RENDER_LIMIT` 个，并**显式说明共多少个**。
     没有这条门禁，下一个人读到 P3-ARCH 契约 8 会「顺手改回去」，性能问题静默回归。

     变异：① 删掉 `points.slice(0, SESSION_RENDER_LIMIT)` ⇒ 变红；
           ② 把某个图改回吃全量 `points`（两图不同源）⇒ 变红；
           ③ 把「会话数」tile 改成吃切片 ⇒ 变红（数字会随渲染上限漂移）。 */
  const uc = loadTs(path.join(ROOT, USAGE_CHARTS));
  const limit = uc.SESSION_RENDER_LIMIT;
  if (!Number.isInteger(limit) || limit <= 0 || limit > 500) {
    throw new Error(`SESSION_RENDER_LIMIT 非法（${JSON.stringify(limit)}）—— 必须是 ≤500 的正整数`);
  }
  const page = readCode("src/pages/TokenStatsPage.tsx");
  if (!/points\.slice\(0,\s*SESSION_RENDER_LIMIT\)/.test(page)) {
    throw new Error("SessionsView 没有按 SESSION_RENDER_LIMIT 切片 —— 又会全量渲染 1.5 万条");
  }
  for (const chart of ["SessionRanking", "SessionScatter"]) {
    if (!new RegExp(`<${chart}\\s+points=\\{visible\\}`).test(page)) {
      throw new Error(`${chart} 没吃切片后的 \`visible\`（排行与散点可能不同源）`);
    }
  }
  /* 统计 tile 必须仍按**全量**算 —— 否则「会话数 / 总 Token / 均值」会随渲染上限漂移。 */
  if (!/exactTokens\(points\.length\)/.test(page)) {
    throw new Error("「会话数」tile 不是按全量 points 算的（数字会随渲染上限漂移）");
  }
  return `limit=${limit} · 两图同源切片 · tile 仍按全量`;
});



check("★ 会话统计必须随窗口变化（2026-10-15 用户报障「切时间不变」，跑真代码）", () => {
  /* ## 报障与根因
     用户：「会话的统计数据切换时间没有变化」。根因是 SessionsView 不消费 `viewWindow`，
     `sessionPoints` 只吃全时合计 —— 而趋势 / 模型两视图早已按窗口切片，
     「同一参数条只有会话不动」既是谎报也是口径分裂。
     修法：后端下发 `sessions[].daily`（逐日拆分，与文件级 daily 同判据）+
     `sessionPoints(source, window)` 按窗口键求和。

     ## 变异对照（任一都会变红）
     ① `sessionPoints` 忽略窗口 / 忽略 daily ⇒ 前四条行为断言红；
     ② 把「无 daily ⇒ 回落全时」改成「无 daily ⇒ 计 0」⇒ 回落断言红（旧后端会整屏消失）；
     ③ SessionsView 不把 `viewWindow` 传进 `sessionPoints` ⇒ 末尾静态断言红。 */
  const uc = loadTs(path.join(ROOT, USAGE_CHARTS));
  const today = new Date();
  const pad = (n) => String(n).padStart(2, "0");
  const key = (offset) => {
    const d = new Date(today.getTime() - offset * 86400000);
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  };
  const src = usageSource({
    sessions: [
      {
        key: "s-today",
        title: "今天的会话",
        // 全时总量 = 逐日之和（与真实数据同构）；窗口切片的正确性由 daily 决定。
        total: 100,
        records: 5,
        daily: [
          { key: key(0), total: 40, records: 2 },
          { key: key(10), total: 60, records: 3 },
        ],
      },
      {
        key: "s-old",
        title: "十天前的会话",
        total: 5,
        records: 1,
        daily: [{ key: key(10), total: 5, records: 1 }],
      },
    ],
  });

  // 今天：只有 s-today 在窗口内，且只算今天那一段。
  const todayPts = uc.sessionPoints(src, { kind: "today" });
  if (todayPts.length !== 1 || todayPts[0].id !== "s-today" || todayPts[0].y !== 40 || todayPts[0].x !== 2) {
    throw new Error(`「今天」窗口应得仅 s-today（40 / 2 条），实得 ${JSON.stringify(todayPts)}`);
  }
  // 近 7 天：s-old（10 天前）仍在窗口外 ⇒ 集合不变、数值不变（该会话今天以外的贡献不计）。
  const weekPts = uc.sessionPoints(src, presetWin(7));
  if (weekPts.length !== 1 || weekPts[0].id !== "s-today" || weekPts[0].y !== 40) {
    throw new Error(`「近 7 天」应得仅 s-today（40），实得 ${JSON.stringify(weekPts)}`);
  }
  // 近 30 天：两个会话都进窗，s-today 变为窗口内合计（40+60 / 2+3）。
  const monthPts = uc.sessionPoints(src, presetWin(30));
  const sToday = monthPts.find((point) => point.id === "s-today");
  if (monthPts.length !== 2 || !sToday || sToday.y !== 100 || sToday.x !== 5) {
    throw new Error(`「近 30 天」应得 2 个会话、s-today=100/5，实得 ${JSON.stringify(monthPts)}`);
  }
  // 旧后端回落：没有 daily ⇒ 全时口径（不编 0、也不炸）。
  const legacy = usageSource({
    sessions: [{ key: "s-legacy", title: "旧后端", total: 77, records: 4 }],
  });
  const legacyPts = uc.sessionPoints(legacy, { kind: "today" });
  if (legacyPts.length !== 1 || legacyPts[0].y !== 77 || legacyPts[0].x !== 4) {
    throw new Error(`无 daily 必须回落全时口径，实得 ${JSON.stringify(legacyPts)}`);
  }
  // 静态：组件必须真的把窗口喂进去（缺了它，上面修好的纯函数永远不被窗口驱动）。
  const page = readCode("src/pages/TokenStatsPage.tsx");
  if (!/sessionPoints\(source,\s*viewWindow\)/.test(page)) {
    throw new Error("SessionsView 的 sessionPoints 没吃 viewWindow —— 会话统计又会不随窗口变化");
  }
  if (!/<SessionsView[\s\S]{0,300}?viewWindow=\{viewWindow\}/.test(page)) {
    throw new Error("SessionsView 没收到 viewWindow prop —— 组件内无从消费");
  }
  return "今天/近7天/近30天 集合与数值正确 · 旧后端回落 · 组件吃到窗口";
});



check("★ P3 权限自愈：授权恢复后**自动重试**上次切换（且只重试一次）", () => {
  /* 原型 P3 要求「恢复即自动重试切换」。此前实现只 `setError("")` 清错误、**不重试**
     ⇒ 用户仍要手动再点一次（而文件头注释却写着「并自动恢复」—— **注释描述了不存在的行为**）。
     ⚠️ 本断言**同时**锁「只重试一次」：缺了它，重试再失败 ⇒ 又进轮询 ⇒ **无限循环**。 */
  const src = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/switch-account-dialog.tsx"), "utf8"),
  );
  if (!/permissionRetriedRef/.test(src)) {
    throw new Error("权限自愈缺「只重试一次」的护栏 —— 可能无限循环");
  }
  if (!/lastRestartRef\.current = restart/.test(src)) {
    throw new Error("没记住用户上次选的 restart —— 自动重试无从发起");
  }
  const m = src.match(/if \(res\.ok\)[\s\S]{0,700}?\n\s{8}\}/);
  if (!m) throw new Error("找不到授权成功的分支（可能已重构，请更新本断言）");
  if (!/doSwitch\(/.test(m[0])) {
    throw new Error("授权恢复后没有自动重试切换 —— 用户仍要手动再点一次（P3 违反）");
  }
  return "恢复即自动重试 + 只一次护栏";
});



check("★ P0-4a 未检测程序位：旧 `?section=diagnostics` 深链重定向到信任目的地（IDP-4）", () => {
  /* 原型 P0-4a：点「去设置」后须能到「权限与诊断」。IR-1 M-10 起旧设置分区不再在
     设置页渲染，旧深链按 `settings-relocation.ts` 映射到新目的地（diagnostics → trust）；
     本断言同时要求共享页从 URL 读 section 并走映射表，否则带了参数也不生效。 */
  const acct = stripComments(
    fs.readFileSync(path.join(ROOT, "src/pages/AccountsPage.tsx"), "utf8"),
  );
  if (!/settings\?section=diagnostics/.test(acct)) {
    throw new Error("「去设置」未带子项锚点 —— 只到设置页首页（P0-4a 违反）");
  }
  const shared = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/settings/app-level-settings.tsx"), "utf8"),
  );
  if (!/useSearchParams/.test(shared) || !/searchParams\.get\("section"\)/.test(shared)) {
    throw new Error("共享设置页没从 URL 读 section —— 带了 ?section= 也不生效");
  }
  if (!/relocateLegacySection\(/.test(shared)) {
    throw new Error("共享设置页未走旧 section 映射表 —— 非法值可能被塞进路由");
  }
  const relocation = stripComments(
    fs.readFileSync(path.join(ROOT, "src/lib/settings-relocation.ts"), "utf8"),
  );
  for (const [legacy, dest] of [
    ["account", "accounts"],
    ["checkin", "overview"],
    ["schedule", "automation"],
    ["client", "config"],
    ["cli", "config"],
    ["network", "gateway"],
    ["diagnostics", "trust"],
    ["logs", "trust"],
    ["plugins", "plugins"],
  ]) {
    if (!new RegExp(`${legacy}: *"${dest}"`).test(relocation)) {
      throw new Error(`旧分区 ${legacy} 未映射到 ${dest}`);
    }
  }
  if (!/RELOCATION_STAY_SECTIONS[^=]*=\s*\["backup"\]/.test(relocation)) {
    throw new Error("备份与恢复未留在设置页（应用级能力被迁走）");
  }
  if (!/LEGACY_SECTION_RELOCATION\[raw\] \?\? null/.test(relocation)) {
    throw new Error("未知 section 未 fail-closed 回落设置页（非法值被塞进路由）");
  }
  return "带锚点 + 从 URL 读 + 映射表重定向 + 未知 fail-closed";
});



check("★ 设置页三平台同构：共用共享应用级页面 + 16px 主区间距（PLAN §3.9 / D12）", () => {
  /* IR-1 M-10：WB / Trae / Qoder 三个设置页都是薄壳，只传 product/region，
     UI 全部收敛到 `AppLevelSettingsPage`；变异①：某页自建一份分区 UI ⇒ 变红；
     变异②：某页残留旧子导航选中态 / split 布局 ⇒ 变红。 */
  for (const page of [
    "src/pages/SettingsPage.tsx",
    "src/pages/TraeSettingsPage.tsx",
    "src/pages/QoderSettingsPage.tsx",
  ]) {
    const code = stripComments(fs.readFileSync(path.join(ROOT, page), "utf8"));
    if (!/AppLevelSettingsPage/.test(code)) throw new Error(`${page} 未共用共享设置页`);
    if (/useState<SettingsSubnavId>/.test(code)) throw new Error(`${page} 残留旧子导航选中态`);
    if (/data-split-layout/.test(code)) throw new Error(`${page} 残留旧 split 布局`);
  }
  const shared = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/settings/app-level-settings.tsx"), "utf8"),
  );
  /* 主区间距 = 原型 `.split-main { gap:16px }`；写 `space-y-10/12` 是改造前的长滚动间距。 */
  if (!/space-y-4\b/.test(shared)) throw new Error("共享设置页主区间距不是原型的 16px");
  /* 子导航版式逐值对齐原型 `.subnav`：宽度/断点在 CSS，按钮内只有文字（原型无图标）。 */
  const subnav = stripComments(fs.readFileSync(path.join(ROOT, "src/components/shell/side-subnav.tsx"), "utf8"));
  if (/icon/.test(subnav)) throw new Error("SideSubnav 带了图标 —— 原型 `.subnav` 只有文字");
  if (!/data-side-subnav/.test(subnav)) throw new Error("SideSubnav 缺 data-side-subnav（断点规则的宿主）");
  const css = fs.readFileSync(path.join(ROOT, "src/index.css"), "utf8");
  if (!/\[data-side-subnav\]/.test(css)) throw new Error("index.css 缺 [data-side-subnav] 规则（假宿主）");
  if (!/\[data-side-subnav\] \{[^}]*width:\s*186px/.test(css)) {
    throw new Error("[data-side-subnav] 宽度不是原型的 186px");
  }
  return "三页共用共享页 · 16px 间距 · 186px 无图标子导航";
});



check("★ 设置页只放应用级 4 组：不重复网关 / 旧产品分区，抽屉仍为偏好入口（§4.11 / IDP-4）", () => {
  /* IR-1 M-10 后的口径：设置页保留应用级 4 组（外观 / 启动与更新 / 去向说明 / 备份与关于），
     经共享页 `AppLevelSettingsPage` 渲染 `AppSettingsGroups`；旧的 general / gateway 分区
     以及 account / checkin / schedule / client / network / cli / diagnostics / logs /
     plugins 产品设置分区不再在设置页渲染，分别迁往对应新目的地。
     ① 三个设置页薄壳不得内联 general / gateway / 旧产品分区分支；
     ② 顶栏 ⚙ 抽屉仍渲染应用级设置（偏好双入口由设计保留，不构成重复副本）；
     ③ 请求风控必须落在网关页（原来在设置页「通用」）。 */
  for (const page of [
    "src/pages/SettingsPage.tsx",
    "src/pages/TraeSettingsPage.tsx",
    "src/pages/QoderSettingsPage.tsx",
  ]) {
    const code = stripComments(fs.readFileSync(path.join(ROOT, page), "utf8"));
    if (/section === "(general|gateway|account|checkin|schedule|client|network|cli|diagnostics|logs|plugins)"/.test(code)) {
      throw new Error(`${page} 仍内联旧设置分区分支 —— 应迁往新目的地，不在设置页渲染`);
    }
  }
  const shared = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/settings/app-level-settings.tsx"), "utf8"),
  );
  if (!/AppSettingsGroups/.test(shared)) {
    throw new Error("共享设置页没有渲染应用级偏好组（外观 / 启动与更新等）");
  }
  const drawer = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/shell/app-settings-drawer.tsx"), "utf8"),
  );
  if (!/AppSettingsGroups/.test(drawer)) {
    throw new Error("顶栏 ⚙ 抽屉没有渲染应用级设置 —— 偏好入口丢失");
  }
  for (const page of [
    "src/pages/ApiServicePage.tsx",
    "src/pages/TraeApiServicePage.tsx",
    "src/pages/QoderApiServicePage.tsx",
  ]) {
    const gatewayPage = stripComments(fs.readFileSync(path.join(ROOT, page), "utf8"));
    if (!/RiskControlsCard/.test(gatewayPage)) {
      throw new Error(`${page}: 请求风控没有落在该平台网关概览`);
    }
  }

  /* 旧子导航表 / 产品白名单仅作为深链映射与兼容类型保留（UI 不再渲染）。 */
  const nav = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/settings/settings-subnav.tsx"), "utf8"),
  );
  for (const name of ["WB_SETTINGS_SECTIONS", "TRAE_SETTINGS_SECTIONS", "QODER_SETTINGS_SECTIONS"]) {
    if (!new RegExp(`export const ${name}`).test(nav)) {
      throw new Error(`缺旧产品分区白名单 ${name}（深链映射兼容保留）`);
    }
  }
  return "设置页仅应用级 4 组 · 无旧分区副本 · 抽屉偏好入口保留 · 网关风控可达";
});



check("★ P1-2 批量签到部分失败：toast 给「只重试失败项」出口", () => {
  /* 原型 P1-2：部分失败态不能只给一句 toast —— 要能**只重试失败项**。
     此前 `batchCheckin` 只统计 `failed` 计数、**丢掉失败 id** ⇒ 用户只能把成功的一起重跑。
     ⚠️ 本断言**同时**锁「共用同一条签到路径」（`runCheckinFor`）——
     否则重试会另写一份逻辑，两处口径迟早漂移。 */
  const src = stripComments(
    fs.readFileSync(path.join(ROOT, "src/pages/AccountsPage.tsx"), "utf8"),
  );
  if (!/failedIds\.push\(/.test(src)) {
    throw new Error("批量签到没保留失败 id —— 无从「只重试失败项」");
  }
  if (!/checkinRetryFailed/.test(src)) {
    throw new Error("toast 没有「只重试失败项」出口（P1-2 违反）");
  }
  if (!/async function runCheckinFor/.test(src)) {
    throw new Error("没有抽出共用的签到路径 —— 重试会另写一份（口径漂移风险）");
  }
  if (!/batchCheckin\(failedIds\)/.test(src)) {
    throw new Error("「只重试失败项」没把失败 id 传回去 —— 实际仍会重跑全部");
  }
  return "失败 id 保留 + toast 出口 + 共用路径";
});



check("★ P12 请求代理：默认关（D29）+ 一键还原不留残留", () => {
  /* 原型断言 1 / 5（`verify-behaviors.cjs:1312-1322, 1351-1357`）。
     真实应用的「默认关」由 core 的 `is_enabled()` **fail-closed** 保证（读不到 = 关）；
     「一键还原」= `set_enabled(false)` **删文件**（不留残留）—— 两者都有 Rust 单测覆盖。 */
  const src = stripComments(
    fs.readFileSync(path.join(ROOT, "crates/buddy-switch-core/src/modules/proxy.rs"), "utf8"),
  );
  if (!/fn read_enabled_at[\s\S]{0,300}?return false/.test(src)) {
    throw new Error("proxy.rs 的读取不是 fail-closed —— 读不到状态时必须视为**关闭**");
  }
  if (!/fn write_enabled_at[\s\S]{0,500}?remove_file/.test(src)) {
    throw new Error("一键还原没删文件 —— 会留残留（违反「无残留」）");
  }
  return "fail-closed + 删文件";
});



check("★ P12 面板：风险 2 条 + 不劫持 4 条**逐条**出现（不能压缩成一句）", () => {
  /* 原型断言 2（`verify-behaviors.cjs:1324-1332`）—— 四条「不劫持」必须**逐条列出**。
     ⚠️ 本断言防的是「把四条压成一句『我们不劫持』」—— 那就不满足"逐条声明"。 */
  const zh = fs.readFileSync(path.join(ROOT, "src/locales/domains/proxy.zh.ts"), "utf8");
  for (const key of [
    "proxy.risk.traffic",
    "proxy.risk.noBody",
    "proxy.noHijack.never",
    "proxy.noHijack.hosts",
    "proxy.noHijack.dns",
    "proxy.noHijack.transparent",
  ]) {
    if (!zh.includes(key)) throw new Error(`词条缺 ${key} —— 风险 / 不劫持声明不全`);
  }
  const panel = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/gateway/proxy-panel.tsx"), "utf8"),
  );
  for (const key of [
    "proxy.noHijack.never",
    "proxy.noHijack.hosts",
    "proxy.noHijack.dns",
    "proxy.noHijack.transparent",
  ]) {
    if (!panel.includes(key)) throw new Error(`面板没渲染 ${key} —— 不劫持四条必须逐条列出`);
  }
  return "风险 2 + 不劫持 4 逐条";
});



check("★ P12 面板：拦截方式 + 白名单表 + 兜底行「直连」", () => {
  /* 原型断言 3 / 4（`verify-behaviors.cjs:1334-1349`）——
     兜底行必须是「其它全部域名 → **直连**」（**不是「也代理」**）。 */
  const zh = fs.readFileSync(path.join(ROOT, "src/locales/domains/proxy.zh.ts"), "utf8");
  if (!zh.includes("proxy.domains.fallback") || !zh.includes("proxy.domains.actionDirect")) {
    throw new Error("词条缺兜底行 / 直连 —— 白名单外必须**直连**");
  }
  const panel = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/gateway/proxy-panel.tsx"), "utf8"),
  );
  if (!/data-act="proxy-fallback"/.test(panel)) {
    throw new Error("面板没有兜底行（data-act=proxy-fallback）");
  }
  if (!/proxy\.mode\.cRedirect/.test(panel)) {
    throw new Error("面板没显示「拦截方式」—— C 路要看得见");
  }
  return "拦截方式 + 白名单 + 兜底直连";
});



check("★ P12 诚实红线：`verified` 恒 false + 文案不许说「运行中」", () => {
  /* ⚠️ **本断言守的是「不许夸大」**：应用**无法校验**代理是否生效
     （env 是**启动期**读取的，跨进程读环境不可靠），所以文案必须是
     「**已按引导设置**（**应用不校验**）」，**不许**写「运行中」或任何
     暗示「已验证生效」的措辞（`P12-ARCH.md` T04 补充 §①）。 */
  const rs = stripComments(
    fs.readFileSync(path.join(ROOT, "crates/buddy-switch-core/src/modules/proxy.rs"), "utf8"),
  );
  if (!/"verified":\s*false/.test(rs)) {
    throw new Error("proxy.rs 没把 verified 固定为 false —— 会暗示「已验证」");
  }
  const zh = stripComments(fs.readFileSync(path.join(ROOT, "src/locales/domains/proxy.zh.ts"), "utf8"));
  if (!/已按引导设置/.test(zh)) throw new Error("状态文案没用「已按引导设置」");
  if (!/应用不校验/.test(zh)) throw new Error("没说明「应用不校验」—— 不许让人以为验证过");
  // ⚠️ 必须**剥注释**后再查「运行中」——本文件注释里就有「而非『运行中』」这句
  //    （正是"注释骗过扫描"的老问题；首版断言没剥，被自己的注释判红）。
  if (/运行中/.test(zh)) throw new Error("出现「运行中」—— 暗示已验证生效（假承诺）");
  return "verified=false + 已按引导设置 + 应用不校验";
});



check("★ P0 程序位注册表：5 个程序位全部 available + 显示名两两不同（planned 机制保留、当前为空）", () => {
  /* 原型断言 `verify-behaviors.cjs:1297-1302` 的两条口径**仍然有效**，只是对象变了：
     ① 「注册表声明了 planned ⇒ 卡片必须有对应样式」（机制不许删）；
     ② 「planned 的说明必须是『尚未支持』、不许用『未检测到客户端』」。
     ★ 2026-10-09：`PLAN.md` §3.3 B 表的两条「待新增」（VS Code / JetBrains 内 CodeBuddy 插件）
     已落地 ⇒ `planned` 列表**清空**。此时**不许**为了凑断言硬造一条 planned（那会编造出
     不存在的「计划」）⇒ 断言改为钉住「已无 planned 条目」+「机制仍在」+「两条新程序位可用」。 */
  const reg = stripComments(
    fs.readFileSync(path.join(ROOT, "src/lib/platforms/registry.ts"), "utf8"),
  );
  // ① 机制保留：`planned` 是「尚未支持」的唯一表达方式，代码与列表都要在。
  if (!/PLANNED_PROGRAMS/.test(reg)) throw new Error("registry.ts 丢了 planned 机制（PLANNED_PROGRAMS）");
  if (!/status:\s*"available"\s*\|\s*"planned"/.test(reg)) {
    throw new Error("registry.ts 的 ProgramSpec 丢了 `planned` 取值（机制不许删）");
  }
  // ② 当前**不应**再有 planned 条目（两条目标均已落地为 available）。
  if (/status:\s*"planned"/.test(reg)) {
    throw new Error("registry.ts 仍有 status=planned 条目 —— 两条目标已落地，应为 available");
  }
  // ③ 两个新程序位必须以 `available` 出现，且 label_key 与后端 `programs.rs` 逐字一致。
  for (const [id, key] of [
    ["vscode_codebuddy_plugin", "wbAccounts.program.vscodeCodebuddyPlugin"],
    ["jetbrains_codebuddy_plugin", "wbAccounts.program.jetbrainsCodebuddyPlugin"],
  ]) {
    const entry = reg.match(new RegExp(`\\{[^}]*id:\\s*"${id}"[^}]*\\}`));
    if (!entry) throw new Error(`registry.ts 缺少程序位 ${id}`);
    if (!entry[0].includes(key)) {
      throw new Error(`${id} 的 labelKey 不是 ${key}（与后端 label_key 漂了）`);
    }
    if (!/status:\s*"available"/.test(entry[0])) {
      throw new Error(`${id} 未标为 available —— 后端已实现 status/switch/detect`);
    }
  }

  // ④ 卡片仍渲染 planned 机制（列表为空 ⇒ 实际不出按钮，但代码不许删）。
  const card = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/account-card.tsx"), "utf8"),
  );
  if (!/PLANNED_PROGRAMS\.map/.test(card)) {
    throw new Error("卡片没渲染 planned 程序位（原型 :1297-1299：机制不许删）");
  }
  // ⚠️ **只查 `.map` 不够** —— 首版就栽在这：删掉「使用处 `{plannedControls}`」后断言仍绿。
  const row = card.match(/const programRow = \([\s\S]{0,900}?\);/);
  if (!row || !/plannedControls/.test(row[0])) {
    throw new Error("programRow 没渲染 plannedControls —— 机制声明了但卡片上没有对应样式");
  }
  /* ⚠️ 实测缺陷回归门禁：程序位到 5 个后，4 个「当前账号」胶囊 + 1 个按钮**不换行就溢出卡片**，
     最后一个槽位（JetBrains）被挤出可视区。⇒ 程序位行必须允许换行。 */
  if (!/flex w-full flex-wrap items-center/.test(row[0])) {
    throw new Error("programRow 缺 `w-full` + `flex-wrap` —— 5 个程序位会溢出卡片、末尾槽位被裁掉");
  }

  // ⑤ 措辞红线仍在（机制里的 planned 说明只能叫「尚未支持」）。
  const zh = stripComments(
    fs.readFileSync(path.join(ROOT, "src/locales/domains/wbAccounts.zh.ts"), "utf8"),
  );
  if (!/尚未支持/.test(zh)) throw new Error("planned 的说明没说「尚未支持」");
  for (const line of zh.split("\n").filter((l) => l.includes("program.planned"))) {
    if (/未检测到客户端/.test(line)) {
      throw new Error("planned 误用了「未检测到客户端」—— 会引导用户去装（原型 :1302 反向禁止）");
    }
  }

  // ⑥ ★ 显示名两两不同：`vscode_cn_inject`（只读槽）与 `vscode_codebuddy_plugin`（可切换槽）
  //    都含 VS Code，名字若相同用户分不清点哪个（这正是落地前存在过的冲突）。
  const nameOf = (file, key) => {
    const src = stripComments(fs.readFileSync(path.join(ROOT, file), "utf8"));
    const m = src.match(new RegExp(`"${key.replace(/\./g, "\\.")}":\\s*"([^"]*)"`));
    if (!m) throw new Error(`${file} 缺少词条 ${key}`);
    return m[1];
  };
  for (const file of [
    "src/locales/domains/wbAccounts.zh.ts",
    "src/locales/domains/wbAccounts.en.ts",
  ]) {
    const names = [
      "wbAccounts.program.codebuddyCnIde",
      "wbAccounts.program.codebuddyCli",
      "wbAccounts.program.vscodeCnInject",
      "wbAccounts.program.vscodeCodebuddyPlugin",
      "wbAccounts.program.jetbrainsCodebuddyPlugin",
    ].map((k) => nameOf(file, k));
    if (new Set(names).size !== names.length) {
      throw new Error(`${path.basename(file)} 程序位显示名有重复：${names.join(" / ")}`);
    }
  }
  return "5 个程序位全 available · 无 planned 条目 · 机制保留 · 显示名各异";
});



check("★ 概览待处理：新原型三项（凭据已过期 / 今日未签到 / 积分即将过期）+ 行内可执行动作", () => {
  /* 依据 `docs/prototype/buddy-switch-prototype.html` 的 `viewOverview`（:2058-2069 / :2092-2098）：
     ① 待处理要覆盖「凭据已过期」「今日未签到」「积分即将过期」三类（旧实现只有登录态到期）；
     ② 「今日未签到」的行内动作是**可执行**的（`run: "batch-checkin"`）—— 不是一律跳转，
        否则「概览答得出有事、却要用户自己去列表页找」； */
  const page = readCode("src/pages/OverviewPage.tsx");
  for (const key of ['key: "expired"', 'key: "notChecked"', 'key: "expiringCredits"']) {
    if (!page.includes(key)) throw new Error(`概览待处理缺 ${key}（原型 :2065-2067）`);
  }
  if (!/wbOverview\.pending\.action\.checkin/.test(page)) {
    throw new Error("「今日未签到」缺一键签到出口（原型 `run: batch-checkin`）");
  }
  if (!/function runOneClickCheckin/.test(page)) {
    throw new Error("找不到 `runOneClickCheckin` —— 行内动作没有实现");
  }
  // ★ 行内动作必须**两种形态都在**（跳转 + 就地执行），且就地执行有可断言落点。
  if (!/data-pending-run=/.test(page)) throw new Error("就地执行按钮没有可断言的落点");
  if (!/item\.action\.to \?/.test(page) || !/item\.action\.run/.test(page)) {
    throw new Error("行内动作只实现了跳转或只有就地执行（原型 `.srow` 两种形态都要）");
  }
  // 部分失败必须给「只重试失败项」出口（与账号页批量签到同一纪律）。
  if (!/wbOverview\.toast\.checkinRetryFailed/.test(page)) {
    throw new Error("一键签到的部分失败态没给「只重试失败项」出口");
  }
  for (const file of ["zh", "en"]) {
    const loc = readCode(`src/locales/domains/wbOverview.${file}.ts`);
    for (const key of [
      "wbOverview.pending.expired",
      "wbOverview.pending.notChecked",
      "wbOverview.pending.expiringCredits",
      "wbOverview.pending.action.checkin",
      "wbOverview.toast.checkinSummary",
    ]) {
      if (!loc.includes(`"${key}"`)) throw new Error(`wbOverview.${file}.ts 缺词条 ${key}`);
    }
  }
  return "三类新待处理 + 一键签成就地执行 + 部分失败可重试（zh/en 齐）";
});



check("★ B5 签到积分：抽屉里能看到「+N」+ 连签 + 日期（数据来自上游**实测**字段）", () => {
  /* 原型断言 B5（`verify-behaviors.cjs:561-572`）要求抽屉里出现 `+100`（WB）/ `+50`（Trae）。
     ⚠️ 这条**曾被我误判为「卡后端」**：依据是「代码里没有金额字段」，
     但**没去看上游实际返回什么**。实测 `checkin-activity-status` 的 `data` **本来就有**
     `daily_credit` / `today_credit` / `total_credits` / `streak_days` / `checkin_dates`，
     而 `checkin.rs` 早就透传了 `raw` ⇒ 缺的是「**显式提取 + 前端展示**」，**不是数据源**。 */
  const rs = stripComments(
    fs.readFileSync(path.join(ROOT, "crates/buddy-switch-core/src/modules/checkin.rs"), "utf8"),
  );
  for (const f of ["dailyCredit", "todayCredit", "totalCredits", "streakDays", "checkinDates"]) {
    if (!rs.includes(`"${f}"`)) throw new Error(`checkin.rs 没提取 ${f} —— 前端无从展示「+N」`);
  }
  const drawer = stripComments(
    fs.readFileSync(path.join(ROOT, "src/components/account-detail-drawer.tsx"), "utf8"),
  );
  if (!/checkin\.todayCredit/.test(drawer)) {
    throw new Error("抽屉没渲染「+N」—— 原型 B5 要求抽屉里出现 +100 / +50");
  }
  const zh = stripComments(
    fs.readFileSync(path.join(ROOT, "src/locales/domains/shared.zh.ts"), "utf8"),
  );
  for (const k of [
    "shared.drawer.checkin.title",
    "shared.drawer.checkin.today",
    "shared.drawer.checkin.streak",
  ]) {
    if (!zh.includes(k)) throw new Error(`词条缺 ${k}`);
  }
  return "提取 5 字段 + 抽屉渲染 +N + 词条";
});



check("★ B5 逐条「+N」：签到流水每条显示金额（取不到则「—」，不猜）", () => {
  /* 覆盖度报告曾把这条记为「⛔ 卡后端：CheckinEvent 无金额字段 ⇒ 推不出」。
     实际数据源**已在**：提交前的 `checkin-activity-status` 返回 `daily_credit` / `today_credit`
     （与 Trae 侧「预检返回的 credits 就是本次签到可得的额度」同源，见 `trae/checkin.rs`）。
     ⇒ 缺的只是**把额度落进签到日志**并**逐条透传到 events**；本断言锁死这条接线。
     ★ 反向：额度取不到时必须显示「—」而非「+0」（不猜、不撒谎）。 */
  const rs = stripComments(
    fs.readFileSync(path.join(ROOT, "crates/buddy-switch-core/src/modules/checkin.rs"), "utf8"),
  );
  if (!/fn checkin_reward_from_status/.test(rs)) throw new Error("checkin.rs 缺额度提取器");
  // ★ 断言要钉的是**「额度真的被写进日志条目」**这件事，不是某个变量名。
  //   #246（`9d1cbe1e`）把 `entry_map["amount"]` 重命名成 `entry["amount"]`，
  //   断言却还在找旧名字 ⇒ 功能没坏、门禁先红。这里放宽到两条都认，
  //   同时保留「必须真的 push 进日志」这一层（`add_checkin_log`）。
  if (!/entry(?:_map)?\["amount"\]/.test(rs)) {
    throw new Error("签到成功没把额度写进日志（amount）");
  }
  if (!/add_checkin_log\(&entry\)/.test(rs)) {
    throw new Error("签到日志条目没被 add_checkin_log 落盘（amount 只进了内存对象）");
  }

  const usage = stripComments(
    fs.readFileSync(path.join(ROOT, "crates/buddy-switch-core/src/modules/credit_usage.rs"), "utf8"),
  );
  if (!/amount: Option<f64>/.test(usage)) throw new Error("CheckinEvent 没有 amount 字段");
  if (!/"amount": event\.amount/.test(usage)) throw new Error("events 没透传签到 amount");

  const types = stripComments(readAggregatedSource("src/lib/types.ts"));
  if (!/CreditStatsCheckinEvent[\s\S]{0,400}?amount\?: number \| null/.test(types)) {
    throw new Error("types.ts 的 CreditStatsCheckinEvent 缺 amount");
  }
  const page = stripComments(
    fs.readFileSync(path.join(ROOT, "src/pages/CreditStatsPage.tsx"), "utf8"),
  );
  if (!/formatCredits\(reward\)/.test(page)) throw new Error("积分流水没渲染逐条「+N」");
  if (!/reward === null \? "—"/.test(page)) throw new Error("额度缺失时没回落「—」");
  return "额度落日志 + events 透传 + 类型 + 逐条渲染 + 缺失回落「—」";
});



check("★ P8 组状态：**内容级**派生（四态）+ 禁止用 updatedAt 冒充落后/最新", () => {
  /* 原型要求「组状态由成员派生（有分叉→有分歧；有落后→待同步；否则已一致）」。
     ⚠️ 数据源曾被标为「❌ 无」（`P8-ARCH.md` §1.2）—— 但那**只看 copy ledger**，
     **漏了本地会话 jsonl**（`~/.workbuddy/projects/<ws>/<cid>.jsonl`，每行一条消息）。
     ⇒ 现在用**内容指纹**（行数 + 逐行 hash）的公共前缀派生。

     ★ 判据在 **core**（`derive_content_status`），不在前端：前端要自己算就得把
     **每个副本**的前 512 行逐行 hash 拿过来（真机 25,487 个副本 ≈ 200 MB JSON），
     再在 JS 里逐对比较 ⇒ 会话页永远转圈。本断言同时守这条边界：
     ① core 有判据 + 四态；② 判据体内**不许**出现 updatedAt；③ 前端**不许**自己再派生。

     ★ **反向断言**：`updatedAt` 只能表达「谁最近被改过」，**不能**表达「谁落后 N 条」
     （§1.2「时间新 ≠ 内容新」）⇒ 派生函数里**不许**出现 `updated_at`。 */
  const core = stripComments(readSessionRsSource());
  for (const f of [
    "derive_content_status",
    "fingerprint_of_text",
    "common_prefix_len",
    "line_count",
    "prefix_hashes",
  ]) {
    if (!core.includes(f)) throw new Error(`session.rs 缺 ${f} —— 内容指纹 / 组状态未实现`);
  }
  for (const s of ["latest", "behind", "diverge", "unknown"]) {
    if (!core.includes(`STATUS_${s.toUpperCase()}: &str = "${s}"`)) {
      throw new Error(`derive_content_status 缺状态 ${s}`);
    }
  }
  // ★ 反向：判据函数体内**不许**出现 updated_at（用时间冒充内容 = 撒谎）。
  // A3-15b 前置兼容：session.rs 拆目录后函数间出现 `pub fn` 前缀，旧的
  // `split("\nfn ")[0]` 边界会把后续函数体吞进来，导致 updatedAt 误报；
  // 改用 rustFnBody 括号配对精确取 derive_content_status 函数体（断言强度不变）。
  const body = rustFnBody(core, "derive_content_status") ?? "";
  if (body === "") {
    throw new Error("找不到 derive_content_status 函数体（结构已变，请更新本断言）");
  }
  if (/updated_at|updatedAt/.test(body)) {
    throw new Error("derive_content_status 里出现 updatedAt —— 用时间冒充内容（§1.2 红线）");
  }
  // ★ 前端**不许**自己重算（重算 = 逐行 hash 又得过 IPC，正是本次修掉的东西）。
  const rep = stripComments(
    fs.readFileSync(path.join(ROOT, "src/lib/session-replicas.ts"), "utf8"),
  );
  if (/deriveGroupStatus/.test(rep)) {
    throw new Error("前端又自己派生组状态了 —— 判据属于 core（derive_content_status）");
  }
  if (!/group\.content/.test(rep)) {
    throw new Error("前端没有消费后端 content —— 组状态会全落 unknown");
  }
  return "core 内容指纹 + 四态 + 判据体无 updatedAt + 前端只消费结论";
});



check("★ P8 面板：筛选按需出现 + 失效回落 + 徽章只读已加载 store", () => {
  const page = stripComments(
    fs.readFileSync(path.join(ROOT, "src/pages/SessionsPage.tsx"), "utf8"),
  );
  if (!/availableStatuses\.length >= 2/.test(page)) {
    throw new Error("状态筛选没做「至少 2 个才渲染」—— 单选项的切换器是假控件（§3.15.1）");
  }
  if (!/statusCounts\.has/.test(page)) {
    throw new Error("筛选态失效没回落 —— 会留下「空屏 + 假筛选」");
  }
  const app = stripComments(fs.readFileSync(path.join(ROOT, "src/App.tsx"), "utf8"));
  if (
    !/pendingSyncCount/.test(app) ||
    !/data-badge=\{item\.dest === "sessions" \? "pending-sync"/.test(app)
  ) {
    throw new Error("侧栏没有待同步徽章（behind + diverge）");
  }
  // ★ 徽章**只读已加载的 store** —— `App` 里不许主动加载（否则每次开应用都读一遍 jsonl）。
  if (/useSessionsStore\.getState\(\)\.load/.test(app)) {
    throw new Error("App 里主动加载了会话数据 —— 徽章应只读已加载的 store");
  }
  return "按需筛选 + 失效回落 + 徽章只读";
});



check("★ P8 同步出口：只在「真有可同步内容」时出现（behind + 有增量）", () => {
  const rep = readCode("src/lib/session-replicas.ts");
  const body = rep.split("export function buildSyncItems")[1]?.split("\nexport ")[0] ?? "";
  if (body === "") throw new Error("找不到 buildSyncItems 函数体（结构已变，请更新本断言）");
  // ① 非 behind 一律不出项：`latest` 无事可做；`diverge` **必须先人工决定保留哪一份**
  //    （D20 后置，硬同步会丢内容）；`unknown` 缺指纹 ⇒ 不臆造。
  if (!/!== "behind"/.test(body)) {
    throw new Error("buildSyncItems 没有排除非 behind 状态 —— 分歧/未知组不该给同步出口");
  }
  // ② 没有增量时不出项（否则是「按了没反应」的假控件，§3.4 规则 1）。
  if (!/maxDelta <= 0/.test(body)) throw new Error("buildSyncItems 缺「无增量不出项」护栏");
  // ③ 视图侧：无项就**不渲染**按钮。
  const view = readCode("src/components/sessions/session-replica-view.tsx");
  if (!/items\.length === 0/.test(view)) {
    throw new Error("副本视图没有「无项不渲染按钮」的护栏");
  }
  // ④ 页头批量按钮同样按需出现（不摆假控件）。
  const page = readCode("src/pages/SessionsPage.tsx");
  if (!/allSyncable\.length > 0/.test(page)) throw new Error("页头批量按钮没有按需出现");
  return "behind + 有增量才出项 · 视图与页头按需渲染";
});
}
module.exports = { register };
