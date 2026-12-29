/* ==========================================================================
   Buddy Switch 原型 — 状态、渲染与交互
   刻意用「一个 state 对象 + 数据驱动的 render」结构，对照真实实现里的
   useScope() + 工作台组件，方便你判断这套模型落到 React 后的形态。
   ========================================================================== */

/* ─────────── 状态 ─────────── */
const state = {
  scope: "wb-cn",
  dest: "overview",
  theme: "dark",
  /* ★ 侧栏折叠（只显示图标）—— 2026-10-22 加。
     侧栏固定 240px，1440 宽的窗口上占到 17%；内容区才是被看的对象，侧栏是导航。
     真机同形：`src/App.tsx` 的 `sidebarCollapsed`（localStorage 持久化 + ⌘/Ctrl+B）。 */
  sideCollapsed: false,
  /* ★ 聚合视图（issue #50）：`true` 时**没有侧栏**、内容区直接铺 6 个作用域的全部账号卡。
     它不是第 7 个作用域（`Scope` 是封闭字面量 `${平台}-${区域}`，塞进去会破坏类型与快捷键序号），
     而是一个与「看某个作用域」并列的**视图模式** —— 所以用独立布尔量，不动 `state.scope`。 */
  agg: false,
  aggQ: "",
  aggMode: "group",        // group = 按作用域分组（默认）/ flat = 按紧迫度混排
  /* 可见性筛选集：存**账号键** `${scope}:${id}`；`null` = 无筛选（全量）。
     ⚠️ 与 `selected`（批量动作对象）是两个互不写入的集合 —— 混成一个必然做歪。 */
  aggVisible: null,
  /* 筛选面板草稿（**应用后**才写进 aggVisible）：面板盖住了列表，live 改动用户看不见。 */
  aggDraft: null,
  aggExpanded: new Set(),
  aggFilterOpen: false,
  /* 取数失败的作用域（演示开关，验证「一组挂了其余照常」的形态）。 */
  aggFailed: new Set(),
  /* 演示：筛选生效期间新增了账号（验证 Q3 方案 C 的提示条）。 */
  aggNewcomer: false,
  /* 账号工作台 */
  q: "", sort: "priority", group: "none", view: "card",
  selected: new Set(),
  /* 卡片「更多」菜单：打开中的账号键（`null` = 关着）。
     账号页存裸 id；聚合页存 `${scope}:${id}`（跨作用域时裸 id 会串号）。 */
  acctMenu: null,
  /* 授权弹窗（issue #62）：`null` = 关着；打开后由 `openAuth()` 填。
     step ∈ waiting / expired / done —— 超时不自动重试，旧 state 已作废，必须重新生成。 */
  auth: null,
  /* 正在刷新的**单项数据**：key = `${id}:${kind}`，kind ∈ credits / tokens / checkin / credential。
     用集合而不是一个布尔：四类数据各自独立，同时刷两项时互不吞掉对方的进行中态。 */
  refreshing: new Set(),
  /* 刚刷完、还在显示「已更新」的项（900ms 后自动清掉，避免永久挂着一个完成态）。 */
  refreshDone: new Set(),
  /* 正在「新建分组」的账号 id（下拉里选「＋ 新建分组…」后就地变成输入框）。 */
  groupNew: null,
  /* 用量工作台 */
  usageTab: "trend", range: 30, rangeMode: "preset", customFrom: "", customTo: "", rangeOpen: false, merge: false, usageBook: "all",
  /* 子导航
     ★ 网关页有**两个类型**（`independent` 独立网关 / `unified` 统一网关）：
     `gwType` 是类型轴（左栏顶部的分段控件），`gwSub` 是该类型下的**分区**轴。
     两个轴各归其位 —— 挤在同一层会让「统一网关跨全部作用域」这件事必须靠一行说明去圆。 */
  gwType: "independent",
  gwSub: "overview",
  gwApi: "openai",      // 快速接入的协议 Tab：openai / anthropic
  gwScanning: false,    // 模型清单「识别中」（§3.17）
  /* 模型降级链（P13）：`fbDraft` = 抽屉里正在编辑的草稿；`fbEvents` = 流水是否展开；
     `fbOpen` = 卡片是否展开（默认收起，与「限流探测」卡同形态）。
     ★ 草稿与已存配置**分开**：抽屉里改了没保存就关掉，不能污染配置。
     ★ 重开抽屉时必须**保留**已有草稿（切触发条件 / 换备选都要重开刷新），
       从配置重建会把用户刚做的改动冲掉 —— 见 `openFbDrawer` 的 `same` 判断。 */
  fbDraft: null,
  fbEvents: false,
  fbOpen: false,
  /* Trae 上下文策略（Max Mode）：always = 支持表内模型始终注入 is_max_mode；off = 回到上游默认窗口。
     Max Mode 是**请求级开关**，不是模型 —— 所以清单里一个模型只有一条记录，没有 `-max` 影子 id。 */
  maxMode: "always",
  /* WB / Qoder：默认使用**上限**窗口（关 ⇒ 默认档）。 */
  maxContext: true,
  gwTool: "codex",      // 接入说明里选中的客户端（§3.18.3）
  setSub: "general",
  /* ★ CodeBuddy CLI 的**接入方式**（issue #109）—— 全局一次性配置，与「按账号切 CLI 默认账号」
     是两个层次。两条路互斥（都写 `~/.codebuddy/settings.json`），所以用单一 mode 表达。
       `foreignGateway` 是**仅原型**的演示开关：模拟「settings 已被外部改成网关地址」，
       用来看冲突态（护栏把「直连上游」按钮禁掉）长什么样。 */
  cli: {
    mode: "direct",
    model: "",
    rotate: true,
    /* 高级区折叠态：默认模型 / Key 是低频项，默认收起（不占主视线）。 */
    advanced: false,
    /* 切换后 env 不会热重载 ⇒ 状态条要能说「待重启」，否则用户以为没生效。 */
    pendingRestart: false,
    /* **仅原型**的演示开关：模拟「settings 已被外部改成网关地址」，用来看冲突态。 */
    foreignGateway: false,
  },
  /* 会话工作台（v2.3）：客户端 Tab + 状态筛选 + 排序 */
  sessionClient: "workbuddy",
  sessionFilter: "all",
  sessionSort: "recent",
  /* ★ P14 S4a · 插件侧「复制会话」抽屉的状态。
     `extVariant` 只是**原型的演示变体**（ok / empty / missing 三种真实返回形状），
     真实实现里它由 `list_vscode_sessions` 的返回决定（`dataRoot` 是否为 null）。 */
  extVariant: "ok",
  extTarget: null,
  extPicked: new Set(),
  /* 账号池「显式指定」：每个作用域最多一个（排他）。{ [scope]: accountName }
     只在 `gwMode === "pinned"` 时有意义 —— 策略是**一个枚举**，不是一个开关集合。 */
  pins: {},
  /* 选号策略（与后端 `AccountStrategy` 一一对应）：auto / max_credits / random / pinned。
     ★ 四档**互斥**：它们是同一个枚举的四个取值，同时成立会让「指定」和「随机」互相打架。
     ★ `max_credits` 是真实存在的策略，但**当前后端只在「池给不出账号」的兜底路径**里用它
       （池非空时聊天选号走不到，见 `routes/relay.rs` 的 `select_account`）——
       原型按「它应该有的样子」实现，偏差写进方案 D6 / 决策 10。
     ★ `random` 用于「把额度平均分摊到多个号」：均匀抽签、不看权重。 */
  gwMode: {},
  /* 随机模式的抽签种子：每次「模拟请求」自增 ⇒ 同一 seed 同结果（可复现、可断言）。{ [scope]: int } */
  gwRoll: {},
  /* 「模拟请求」产出的换号链路（步骤数组）。任何池状态变更都会清空它，避免陈旧的假链路。{ [scope]: step[] } */
  gwChain: {},
  /* 「免费号不可用时允许用收费号」：**默认关**（与「不偷偷花积分」的安全默认同源）。{ [scope]: bool }
     ★ issue #129：`gwAutoFailover` 按**产品线**存（`wb` / `trae` / `qoder`），不是按 scope ——
     真实实现就是三份配置各一个同名布尔，WB 的两个版本 Tab 共用同一个值。
     演示里也按产品线取，否则「切到国际版发现开关自己变了」会演成一个不存在的 bug。 */
  gwPayFallback: {},
  /* 「账号故障时自动切换」（issue #129）：**默认关**（改变对外报错语义 = 行为变更）。{ [platform]: bool } */
  gwAutoFailover: {},
  /* 密钥表「行内展开」：当前展开了哪把密钥的明细（null = 都收起）。
     ★ 一次只展开一行 —— 展开区是「低头看详情」，同时展开三行就把一览表毁掉了。
     纯本地状态，不发请求；点同一行再点一次即收起。 */
  keyExpand: null,
  /* 抽屉 */
  drawer: null,        // { kind, id, step, ... }
  /* 命令面板 */
  palette: { open: false, q: "", cursor: 0 },
  loading: false,
  /* 错误态：键为场景（gateway / usage），为 true 时对应页面渲染行内错误态。
     用可寻址状态驱动，才能用 ?err=gateway 深链复现。 */
  errors: {},
  /* 桌面悬浮窗是否显示（§3.16 / D21）：入口在侧栏左下角 + 托盘。 */
  companionOpen: true,
  /* 请求代理开关（§3.19 / P12）：**默认关**（D29 拍板）。 */
  proxyOn: false,
  /* 最近一次批量签到的结果：{ ok, failIds }。null 表示没有可展示的汇总。 */
  checkinResult: null,
  /* 随机抖动（issue #27 的「另一支」）：**默认关** —— 打开才改变触发时刻，
     默认值不动任何既有行为。幅度三档见 `JITTER_STEPS`。 */
  jitter: { on: false, minutes: 15 },
  /* 全局备份（§3.14）：parts 懒初始化为「全部作用域 × 全部内容」。
     creds 默认 false —— 安全默认，与 §2.5「默认拒绝」同源。 */
  backup: {
    parts: {},
    creds: false,
    conflict: "keep-local",
    preview: false,
    result: null,
  },
  /* 升级前说明弹窗（版本内容）：stage = available / downloading / ready / error。
     `seenVersion` 记住关掉时看过的版本，供「自动检查不重复打扰」判断。 */
  update: { open: false, stage: "available", progress: 0, olderOpen: false, seenVersion: null },
};

/* ─────────── 工具 ─────────── */
const $ = (s) => document.querySelector(s);
const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
/* 邮箱脱敏（§3.3 / D22 已拍板）：本地段只留首字符。
   这是**展示层的隐私默认**，不是安全边界 —— 真实值仍在本地库，
   防的是截图 / 投屏 / 求助时泄露完整邮箱（本项目的用户经常贴截图报障）。
   ⚠️ 搜索用**原值**，展示用**脱敏值**：两者不能混。 */
const maskEmail = (email) => {
  const s = String(email || "");
  const at = s.indexOf("@");
  if (at <= 0) return s;
  const local = s.slice(0, at);
  return local.slice(0, 1) + "*".repeat(Math.max(3, local.length - 1)) + s.slice(at);
};

const fmt = (n) => Number(n || 0).toLocaleString("zh-CN");
/* 资源包数量：最多两位小数、去掉多余的 0（1000 → 1,000；30.86 → 30.86；6 → 6）。 */
const fmtQty = (n) => Number(Number(n || 0).toFixed(2)).toLocaleString("zh-CN", { maximumFractionDigits: 2 });
/* 到期时刻：YYYY-MM-DD HH:mm —— 与产品 `lib/catalog-source.ts::formatAbsoluteTime` 同形状。
   ★ 此前原型只到「MM-DD」（理由是「资源包最多几十天到期，再带年份是噪声」），
     而产品用的是全日期 + 「到期 {when}」前缀（`aggregate.detail.packExpiresAt`）。
     同一个到期时刻在原型与产品里两个格式 ⇒ 下一个人照原型实现就回退成短格式，
     跨年时更会看成今年。原型是设计真值 ⇒ 跟产品。 */
function fmtDateTime(ts) {
  const d = new Date(ts);
  if (!Number.isFinite(ts) || Number.isNaN(d.getTime())) return "";
  const p = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}
const fmtTok = (n) => (n >= 1e6 ? (n / 1e6).toFixed(1) + "M" : n >= 1e3 ? (n / 1e3).toFixed(1) + "K" : String(n || 0));

/* ── 剩余时长的展示粒度（与产品 `lib/credit-expiry.ts::remainingSpan` 同规则）──
 *
 * < 1 小时说分钟（向下取整）：最后一小时里「1 小时」会停滞，看不出还剩多少；
 *   1 分钟以内向下取整到 0 分钟（刻意不设秒档 —— 0 分钟就是「马上到期」）；
 * ≤ 48 小时说小时（向下取整）：25 小时与 47 小时都能各自说准；
 * > 48 小时才折算成天（向上取整 —— 49 小时算「3 天」，宁可说晚不说早）。
 * ⚠️ 别在调用点另写边界：产品侧就因为「徽章改了、表格没改」出过
 *   「2 小时 / 1 天」同屏两句话（#189 后的回归，2026-11-09 修）。 */
const expirySpan = (ms) => {
  const MINUTE = 60000;
  const HOUR = 3600000;
  const DAY = 86400000;
  if (ms < HOUR) return { value: Math.max(0, Math.floor(ms / MINUTE)), unit: "minutes" };
  return ms <= 48 * HOUR
    ? { value: Math.max(1, Math.floor(ms / HOUR)), unit: "hours" }
    : { value: Math.max(1, Math.ceil(ms / DAY)), unit: "days" };
};
const spanUnitText = (unit) =>
  unit === "minutes" ? "分钟" : unit === "hours" ? "小时" : "天";

/** 卡片徽章：「最近到期 {N分钟|N小时|N天} · {金额} 积分」—— 数值与金额同批（`soonestExpire`）。 */
function expiringChipText(a) {
  if (!a.soonestExpire) return "";
  const span = expirySpan(a.soonestExpire.ms - Date.now());
  return `最近到期 ${span.value}${spanUnitText(span.unit)} · ${fmtQty(a.soonestExpire.amount)} 积分`;
}

/** 表格「积分到期」列：只给粒度 + 数值，没有最快到期批次时返回 null（调用方渲染「—」）。 */
function accountExpiryCell(a) {
  if (!a.soonestExpire) return null;
  const span = expirySpan(a.soonestExpire.ms - Date.now());
  return `${span.value} ${spanUnitText(span.unit)}`;
}

const curScope = () => SCOPES[state.scope];
const curPlatform = () => PLATFORMS[curScope().platform];
/* 展示名的拼装**只有一处实现**（`demo-data.js` 的 `scopeDisplayName`）——
   这里只是取个短名字，方便页面代码继续读作 `scopeLabel(...)`。 */
const scopeLabel = (id) => scopeDisplayName(id);
const currentAccount = (id) => {
  const s = SCOPES[id];
  const p = PLATFORMS[s.platform];
  return s.accounts.find((a) => a.programs[p.programs[0].id]) || null;
};
const expiredCount = (s) => s.accounts.filter((a) => a.expired || a.needsRelogin).length;

/* ─────────── 账号键（`${scope}:${id}`）───────────
   聚合页一张卡一个账号，6 个作用域共存 ⇒ **裸 id 会串号**（同一 `userId` 在国内 / 国际
   是两个不同账号）。所有「指向某个账号」的引用统一走这套 ref：
     · 账号页生成裸 id（`a1`）—— 既有 DOM 断言与行为完全不变；
     · 聚合页生成 `${scope}:${a1}`。
   `refScope()` 对裸 id 回落到 `state.scope`，因此两边共用同一套事件分支。 */
const refOf = (scope, id) => `${scope}:${id}`;
const refScope = (ref) => (String(ref).includes(":") ? String(ref).slice(0, String(ref).indexOf(":")) : state.scope);
const refId = (ref) => (String(ref).includes(":") ? String(ref).slice(String(ref).indexOf(":") + 1) : String(ref));
const aggScope = (id) => SCOPES[id] || AGGREGATE_EXTERNAL_SCOPES[id] || null;
const aggScopeIds = () => [...Object.keys(SCOPES), ...Object.keys(AGGREGATE_EXTERNAL_SCOPES)];
const aggPlatformForScope = (id) => {
  const s = aggScope(id);
  return s ? (s.external ? AGGREGATE_EXTERNAL_PLATFORMS[s.platform] : PLATFORMS[s.platform]) : null;
};
const refAccount = (ref) => { const s = aggScope(refScope(ref)); return s ? s.accounts.find((x) => x.id === refId(ref)) || null : null; };
const refPlatform = (ref) => aggPlatformForScope(refScope(ref));

/* 聚合页的账号全集：核心作用域在前，独立外部来源在后；SCOPES 本身不变。 */
const aggAll = () => aggScopeIds().flatMap((sid) => aggScope(sid).accounts.map((a) => ({ scope: sid, a, ref: refOf(sid, a.id) })));
const aggAllRefs = () => new Set(aggAll().map((x) => x.ref));
/* 「需处理」= 过期 / 需重登 / 未签到。与账号页 `expiredCount` 的口径**不同**：
   后者只数凭据问题（侧栏徽章说的是「凭据待处理」），聚合页顶部说的是「今天有事要做」。 */
const aggNeedsAttention = (a) => Boolean(a.expired || a.needsRelogin || !a.checkedIn);
/* 紧迫度：平铺视图的排序依据。若平铺只是「打散分组、顺序仍按作用域」，它没有任何新信息。 */
const aggUrgency = (a) => (a.expired ? 0 : a.needsRelogin ? 1 : !a.checkedIn ? 2 : a.expiring ? 3 : 4);

function avatarTone(name) {
  /* 亮度压到 L ≤ 0.5，压在上面的白字（oklch .99）才能过 AA 4.5:1。
     色相保持不变，只降亮度。 */
  const tones = ["oklch(0.5 0.13 163)", "oklch(0.48 0.14 265)", "oklch(0.5 0.13 300)", "oklch(0.5 0.14 60)", "oklch(0.48 0.13 20)", "oklch(0.5 0.12 220)"];
  let h = 0;
  for (const ch of name) h = (h * 31 + ch.charCodeAt(0)) % 997;
  return tones[h % tones.length];
}
const initials = (name) => (name || "?").replace(/[^a-zA-Z0-9\u4e00-\u9fa5]/g, "").slice(0, 2).toUpperCase();

/* ─────────── toast ─────────── */
let toastSeq = 0;
/* note：写给评审看的「原型说明」，与面向用户的产品文案视觉分离（.proto-note）。 */
function toast(kind, title, desc, action, note) {
  const id = "t" + ++toastSeq;
  const ico = kind === "err" ? ICON.warn : ICON.check;
  const node = document.createElement("div");
  node.className = "toast " + (kind === "err" ? "err" : "ok");
  node.id = id;
  node.innerHTML = `<span class="ico">${ico}</span><span class="t"><b>${esc(title)}</b>${desc ? `<span>${esc(desc)}</span>` : ""}${note ? `<span class="proto-note">${esc(note)}</span>` : ""}</span>` +
    (action ? `<button class="btn xs" data-act="toast-action|${id}">${esc(action.label)}</button>` : "");
  $("#toasts").appendChild(node);
  if (action) pendingActions[id] = action.run;
  setTimeout(() => { node.style.transition = "opacity .2s, transform .2s"; node.style.opacity = "0"; node.style.transform = "translateY(6px)"; setTimeout(() => node.remove(), 220); }, action ? 6000 : 2800);
}
const pendingActions = {};

/* ─────────── 骨架渲染 ─────────── */
function renderTopbar() {
  /* ★ 聚合态：顶栏是**唯一保留的公共外壳**。
     因为「聚合」的入口就在这枚作用域菜单里（D1），聚合页若没有顶栏，用户进去就出不来。 */
  if (state.agg) {
    const all = aggAll();
    const attention = all.filter((x) => aggNeedsAttention(x.a)).length;
    /* 有作用域取数失败 ⇒ 不显示「需处理」合计：拿未知冒充 0 是撒谎。 */
    const unknown = state.aggFailed.size > 0;
    $("#scope-mark").innerHTML = ICON.grid;
    $("#scope-mark").style.background = "color-mix(in oklab, var(--primary) 20%, transparent)";
    $("#scope-mark").style.color = "var(--primary)";
    $("#scope-name").textContent = "聚合 · 全部账号";
    $("#scope-sub").textContent = `${all.length} 个账号` + (!unknown && attention ? ` · ${attention} 个需处理` : "");
    /* 运行态胶囊在聚合态下**不表达任何单一客户端**（6 个作用域各有一套），
       所以只说「网关在跑」，不说「运行中」——后者会被读成「当前客户端在跑」。 */
    const pill = $("#run-pill");
    pill.className = "run-pill";
    pill.innerHTML = `<i class="dot"></i><span>${Object.keys(SCOPES).filter((id) => SCOPES[id].running).length} 个作用域运行中</span>`;
    $("#foot-dot").style.color = "var(--success)";
    return;
  }
  const s = curScope(), p = curPlatform();
  $("#scope-mark").innerHTML = p.mark;
  $("#scope-mark").style.background = `color-mix(in oklab, ${p.accent} 20%, transparent)`;
  $("#scope-mark").style.color = p.accent;
  $("#scope-name").textContent = scopeLabel(state.scope);
  const cur = currentAccount(state.scope);
  $("#scope-sub").textContent = (cur ? cur.name + (cur.email ? " · " : "") : "") + `${s.accounts.length} 个账号`;
  const pill = $("#run-pill");
  pill.className = "run-pill" + (s.running ? "" : " off");
  /* 没装客户端时不能写「未检测到」——应用本身在跑，读起来像故障。这里说的是**客户端**状态。 */
  pill.innerHTML = `<i class="dot"></i><span>${s.running ? "运行中" : s.installed ? "未运行" : "无客户端"}</span>`;
  $("#foot-dot").style.color = s.running ? "var(--success)" : "var(--muted-fg)";
}

function renderNav() {
  const s = curScope(), p = curPlatform();
  const badges = {
    accounts: { n: s.accounts.length, warn: expiredCount(s) > 0 },
    gateway: { n: s.gatewayKeys, warn: false },
    /* 待同步会话数：含「落后」与「分叉」，让用户知道有事要处理 */
    sessions: sessionPendingCount() ? { n: sessionPendingCount(), warn: true } : null,
  };
  /* 目的地按**平台能力**过滤（§2.7 的平台固有维度）：缺能力就不渲染入口。
     ⚠️ 只是「不渲染入口」—— **URL 直达仍然可用**，由页面自己给空态（§3.2 规则 2）。 */
  const dests = DESTINATIONS.filter((d) => !d.cap || p.capabilities.includes(d.cap));
  $("#nav").innerHTML = dests.map((d) => {
    const b = badges[d.id];
    /* 徽章 HTML 两种位置共用（行尾 / 图标角标）—— 同一份 data-badge 供测试按属性找，
       不靠「第几个 span」。 */
    const badge = b && b.n ? `<span class="nav-badge${b.warn ? " warn" : ""}" data-badge="${d.id}">${b.n}</span>` : "";
    /* ★ 折叠态：图标包一层 `nav-icon-wrap`（角标的定位锚）+ 右侧 tooltip；
       文字干脆不渲染（与真机一致 —— CSS `display:none` 会让 innerHTML 断言读不到）。 */
    if (state.sideCollapsed) {
      return `<button class="nav-item${state.dest === d.id ? " active" : ""}" data-act="nav|${d.id}"
        title="${d.label}" aria-label="${d.label}">
        <span class="nav-icon-wrap">${d.icon}${badge}</span>
        <span class="nav-tip" role="tooltip">${d.label}</span>
      </button>`;
    }
    return `<button class="nav-item${state.dest === d.id ? " active" : ""}" data-act="nav|${d.id}">
      ${d.icon}<span class="nav-label">${d.label}</span>
      ${badge}
    </button>`;
  }).join("");
}

/* 侧栏折叠：只切 class + 重渲染导航（徽章位置随形态变），不动内容区。 */
function renderSidebar() {
  const side = $(".sidebar");
  if (!side) return;
  side.classList.toggle("collapsed", state.sideCollapsed);
  const toggle = $("#side-toggle");
  if (toggle) {
    toggle.setAttribute("aria-expanded", String(!state.sideCollapsed));
    const label = toggle.querySelector(".nav-label");
    if (label) label.textContent = state.sideCollapsed ? "展开侧栏" : "收起侧栏";
  }
  renderNav();
}

function renderContent() {
  if (state.loading) { $("#content").innerHTML = skeleton(); return; }
  /* ★ 聚合是**独立界面**：没有左侧导航栏，顶栏下方直接就是卡片区。
     侧栏由 `body.agg-mode` 隐藏（CSS），`state.dest` 保持原值 —— 退出聚合时回到原页面。 */
  if (state.agg) {
    $("#content").innerHTML = viewAggregate();
    $("#content").scrollTop = 0;
    return;
  }
  const map = { overview: viewOverview, accounts: viewAccounts, usage: viewUsage, sessions: viewSessions, gateway: viewGateway, settings: viewSettings };
  $("#content").innerHTML = map[state.dest]();
  $("#content").scrollTop = 0;
  /* D1：账号页渲染后立刻再同步一次列表区。工具栏里的「全选」按钮与列表区
     必须出自同一个 allSel 计算——否则视图里硬编码的初始值会造成
     「首屏按钮语义错误、要点两次才生效」。以后改列表逻辑不会再漏同步按钮。 */
  if (state.dest === "accounts") renderAccountList();
}

function skeleton() {
  return `<div class="page">
    <div class="sk" style="height:26px;width:220px;margin-bottom:10px"></div>
    <div class="sk" style="height:14px;width:340px;margin-bottom:24px"></div>
    <div class="grid g4" style="margin-bottom:20px">
      ${Array.from({ length: 4 }, () => `<div class="card stat"><div class="sk" style="height:12px;width:60%"></div><div class="sk" style="height:24px;width:40%;margin-top:10px"></div></div>`).join("")}
    </div>
    <div class="grid g3">
      ${Array.from({ length: 6 }, () => `<div class="card card-pad"><div class="sk" style="height:34px;width:34px;border-radius:10px"></div><div class="sk" style="height:14px;width:70%;margin-top:12px"></div><div class="sk" style="height:12px;width:50%;margin-top:8px"></div><div class="sk" style="height:28px;width:100%;margin-top:14px"></div></div>`).join("")}
    </div>
  </div>`;
}

function renderAll() {
  /* 聚合态没有侧栏：整块 `<aside>` 用 class 隐藏（而不是 `innerHTML = ""`）——
     侧栏 DOM 保持存在，退出聚合时不必重建，`#foot-ver` 等一次性回填也不会丢。 */
  document.body.classList.toggle("agg-mode", state.agg);
  renderTopbar(); renderNav(); renderContent(); renderCompanion();
}

/* ══════════════════════ 桌面悬浮窗（§3.16 / D21 已拍板） ══════════════════════
   独立浮层，**只读** —— 不承载任何写操作（§3.16 明确「不做的」）。
   ⚠️ 它是**独立窗口** ⇒ 键盘可达性必须**单独验证**，不能假定主窗口的焦点管理适用。 */
const COMPANION_STATE = {
  running: { label: "运行中", cls: "run" },
  waiting: { label: "待确认", cls: "wait" },
  done: { label: "已完成", cls: "done" },
  failed: { label: "失败", cls: "fail" },
};

function renderCompanion() {
  const slot = $("#companion-slot");
  if (!slot) return;
  /* 聚合视图下不显示会话悬浮窗：它列的是**当前作用域**的会话（单作用域概念），
     摆在聚合页上既不对应任何作用域，又会盖住右下角的卡片。 */
  if (state.agg || !state.companionOpen) { slot.innerHTML = ""; return; }
  const rows = COMPANION_SOURCES.map((c) => {
    const m = COMPANION_STATE[c.state] || COMPANION_STATE.done;
    /* 标题默认模糊（防截图 / 投屏泄露），悬停才看清 —— 与 §3.3 的邮箱脱敏同一原则。 */
    return `<button class="cp-row" data-act="cp-jump|${c.id}" title="${esc(c.title)}">
      <i class="cp-dot ${m.cls}"></i>
      <span class="cp-text"><b>${esc(c.source)}</b><span class="cp-title">${esc(c.title)}</span></span>
      <span class="cp-hint">${esc(c.hint)}</span>
    </button>`;
  }).join("");
  const waiting = COMPANION_SOURCES.filter((c) => c.state === "waiting").length;
  slot.innerHTML = `<aside class="companion" role="complementary" aria-label="会话状态悬浮窗（只读）">
    <header class="cp-head">
      <i class="cp-live"></i><b>会话状态</b>
      ${waiting ? `<span class="badge warn">${waiting} 待确认</span>` : ""}
      <span class="grow"></span>
      <button class="cp-x" data-act="cp-close" title="隐藏悬浮窗" aria-label="隐藏悬浮窗">×</button>
    </header>
    <div class="cp-body">${rows}</div>
    <footer class="cp-foot">只读 · 点击回到原会话 · 标题悬停显示</footer>
  </aside>`;
}

/* ══════════════════════ 概览 ══════════════════════ */
function viewOverview() {
  const s = curScope(), p = curPlatform();
  const cur = currentAccount(state.scope);
  /* 概览永远看「当前作用域」，不受用量页的合并开关影响。 */
  const u = USAGE[state.scope];
  const today = u.days[u.days.length - 1];
  const prev = u.days[u.days.length - 2] || today;
  /* 「对比昨日」用 days 的最后两天真实计算，不再硬编码 +12%。 */
  const delta = prev.value ? Math.round(((today.value - prev.value) / prev.value) * 100) : 0;
  const deltaTone = delta >= 0 ? "up" : "down";
  const deltaText = `对比昨日 ${delta >= 0 ? "+" : ""}${delta}%`;

  /* 待处理项：这才是「概览」存在的意义——回答「有什么要我处理」 */
  const todos = [];
  const expired = s.accounts.filter((a) => a.expired);
  const relogin = s.accounts.filter((a) => a.needsRelogin);
  const notChecked = s.accounts.filter((a) => !a.checkedIn && !a.expired);
  /* 窗口 = 7 天：与后端 `EXPIRING_SOON_DAYS` / 前端 `TRAE_EXPIRING_SOON_MS` 同值。
     此前这里写 5 天，于是概览说「5 天内过期」、账号页徽章按 7 天标黄 —— 同一件事两个窗口。 */
  const expiring = s.accounts.filter((a) => a.expiring > 0 && a.expireInDays <= 7);
  if (relogin.length) todos.push({ tone: "bad", title: `${relogin.length} 个账号需要重新登录`, desc: relogin.map((a) => a.name).join("、"), act: "去处理", dest: "accounts" });
  if (expired.length) todos.push({ tone: "bad", title: `${expired.length} 个账号凭据已过期`, desc: expired.map((a) => a.name).join("、"), act: "去处理", dest: "accounts" });
  if (notChecked.length) todos.push({ tone: "warn", title: `${notChecked.length} 个账号今日未签到`, desc: notChecked.map((a) => a.name).join("、"), act: "一键签到", run: "batch-checkin" });
  if (expiring.length) todos.push({ tone: "warn", title: `${expiring.length} 个账号的积分将在 7 天内过期`, desc: `共 ${fmt(expiring.reduce((x, a) => x + a.expiring, 0))} 积分`, act: "查看", dest: "accounts" });
  if (!s.running) todos.push({ tone: "info", title: "客户端当前未运行", desc: "账号切换需要客户端在运行状态", act: "去设置", dest: "settings" });
  if (!s.accounts.length) todos.push({ tone: "info", title: "这个作用域还没有账号", desc: "先添加一个账号才能使用", act: "添加账号", run: "add-account" });

  const otherScopes = Object.keys(SCOPES).filter((id) => id !== state.scope);

  return `<div class="page">
    <div class="page-head">
      <div>
        <h1>概览</h1>
        <p>${scopeLabel(state.scope)} · 客户端版本 ${s.version} · ${cur ? `当前登录 <b>${esc(cur.name)}</b>` : "<b>未登录</b>"}</p>
      </div>
      <div class="grow"></div>
      <button class="btn" data-act="refresh">${ICON.refresh}刷新</button>
    </div>

    ${checkinResultHtml()}

    <!-- 待处理优先：概览先回答「有什么要我处理」，统计块退到其后 -->
    <section class="card" style="margin-bottom:20px">
      <div class="card-head">
        <h3>待处理</h3>
        <div class="grow"></div>
        <span class="sub">${todos.length} 项</span>
      </div>
      ${todos.length ? todos.map((t) => `
        <div class="srow">
          <span class="badge ${t.tone}">${ICON.warn}</span>
          <div class="lab"><b>${esc(t.title)}</b><span>${esc(t.desc)}</span></div>
          ${t.run ? `<button class="btn sm" data-act="${t.run}">${esc(t.act)}</button>`
                  : `<button class="btn sm" data-act="nav|${t.dest}">${esc(t.act)}</button>`}
        </div>`).join("")
      : `<div class="empty" style="padding:40px 20px">
           <div class="ico">${ICON.check}</div>
           <b>一切正常</b><p>没有需要你处理的事项。</p>
         </div>`}
    </section>

    <div class="grid g4" style="margin-bottom:20px">
      ${statTile("账号总数", String(s.accounts.length), `${expiredCount(s)} 个需处理`, expiredCount(s) ? "down" : "")}
      ${statTile("今日 Token", fmtTok(today.value), deltaText, deltaTone)}
      ${statTile("今日积分消耗", String(s.todayCredits), `剩余合计 ${fmt(s.accounts.reduce((x, a) => x + a.credits, 0))}`)}
      ${statTile("网关请求（今日）", fmt(s.gatewayRequests), `${s.gatewayKeys} 个密钥 · 累计见网关页`)}
    </div>

    <div class="split">
      <div class="split-main">
        <section class="card">
          <div class="card-head">
            <h3>近 14 天 Token 用量</h3>
            <div class="grow"></div>
            <button class="btn ghost sm" data-act="nav|usage">查看详情 ${ICON.arrowRight}</button>
          </div>
          <div class="card-pad">${barChart(u.days.slice(-14), 120)}</div>
        </section>
      </div>

      <div style="width:290px;flex-shrink:0;display:flex;flex-direction:column;gap:16px" class="ov-side">
        <section class="card">
          <div class="card-head"><h3>其他作用域</h3></div>
          <div style="padding:8px">
            ${otherScopes.map((id) => {
              const os = SCOPES[id], op = PLATFORMS[os.platform];
              const oc = currentAccount(id);
              return `<button class="scope-item" data-act="scope|${id}" style="width:100%">
                <span class="scope-mark" style="background:color-mix(in oklab, ${op.accent} 18%, transparent);color:${op.accent}">${op.mark}</span>
                <span class="t"><b>${scopeLabel(id)}</b><span>${oc ? "已登录 " + esc(oc.name) : os.installed ? "未登录" : "未装客户端"} · ${os.accounts.length} 个账号</span></span>
                <span class="run-pill${os.running ? "" : " off"}" style="height:18px;padding:0 7px"><i class="dot"></i></span>
              </button>`;
            }).join("")}
          </div>
        </section>

        <section class="card">
          <div class="card-head"><h3>能力</h3></div>
          <div class="card-pad row wrap" style="gap:6px">
            ${p.capabilities.map((c) => `<span class="badge info">${capLabel(c)}</span>`).join("")}
          </div>
        </section>
      </div>
    </div>
  </div>`;
}

function statTile(k, v, d, tone) {
  return `<div class="card stat"><div class="k">${k}</div><div class="v">${v}</div>${d ? `<div class="d ${tone || ""}">${d}</div>` : ""}</div>`;
}
function capLabel(c) {
  return { checkin: "自动签到", travel: "自动旅行", credits: "积分统计", oauth: "OAuth 登录", snapshot: "登录态快照", group: "账号分组", gateway: "API 网关", autoRotate: "自动轮换" }[c] || c;
}
/** 坐标轴短标签：`10/1` 取 `1`；没有斜杠的（如 `D+3`）原样返回。 */
const shortLabel = (l) => (String(l).includes("/") ? String(l).split("/")[1] : String(l));

function barChart(days, h, step) {
  const max = Math.max(1, ...days.map((d) => d.value));
  const st = step || 1;   // 项数多时每隔 st 个才标一次，避免标签糊成一片
  return `<div class="bars" style="height:${h}px">${days.map((d, i) => `
    <div class="bar"><div class="tip">${d.label} · ${fmt(d.value)}</div>
      <i style="height:${Math.max(2, (d.value / max) * (h - 22))}px"></i>
      <em>${i % st ? "" : shortLabel(d.label)}</em></div>`).join("")}</div>`;
}

/* ══════════════════════ 图表原语 ══════════════════════
   全部纯内联 SVG / CSS：零依赖、零外链，离线可开。
   约定（三条，改图时必须守住）：
     1. 每张图都带 `role="img"` + 中文 `aria-label`；
     2. 每个数据点都给 `<title>`/`title`，让看不了图的人拿到同样的数字；
     3. 不在图里写死数字——一律从传入的数据算，避免「图与表打架」。 */
const SERIES_VAR = (k) => `var(--s${(k % 8) + 1})`;

/** 通用图例。 */
function legend(items, colors) {
  return `<div class="legend">${items.map((it, k) =>
    `<span><i style="background:${(colors && colors[k]) || SERIES_VAR(k)}"></i>${esc(it.name)}</span>`).join("")}</div>`;
}

/** 堆叠柱：各分段之和**精确等于**当日总量（由数据层保证，见 demo-data.js 的 buildUsageExtras）。 */
function stackedBar(days, series, h, label, colors) {
  const max = Math.max(1, ...days.map((d) => d.value));
  const step = days.length > 14 ? 5 : 1;   // 天数多时隔几个才标一次日期，避免糊成一片
  return `<div class="chart cbar" style="height:${h}px" role="img" aria-label="${esc(label)}">
    ${days.map((d, i) => {
      let acc = 0;
      const segs = series.map((s, k) => {
        const v = s.values[i] || 0;
        const pct = (v / max) * 100, bottom = (acc / max) * 100;
        acc += v;
        return `<i style="height:${pct.toFixed(3)}%;bottom:${bottom.toFixed(3)}%;background:${(colors && colors[k]) || SERIES_VAR(k)}"></i>`;
      }).join("");
      const tip = `${d.label} · 合计 ${fmt(d.value)} ｜ ` + series.map((s) => `${s.name} ${fmt(s.values[i] || 0)}`).join(" / ");
      return `<span class="ccol" title="${esc(tip)}">${segs}<em class="${i % step ? "hide" : ""}">${shortLabel(d.label)}</em></span>`;
    }).join("")}</div>`;
}

/** 累计/余额面积图。
 *  ★ `anchorZero:false` 是给「高位小幅波动」的序列（如积分余额）用的：
 *    若一律从 0 起画，6406→7910 的波动会被压成一条直线，**视觉上等于在撒谎说「没变」**。
 *    改从最小值附近取基线，并在图注里写明基线，避免读者误以为轴从 0 开始。 */
let _areaSeq = 0;
function areaChart(points, h, label, opts) {
  const o = opts || {};
  const vals = points.map((p) => p.value);
  const max = Math.max(1, ...vals);
  const min = Math.min(...vals);
  const lo = o.anchorZero === false ? Math.max(0, min - (max - min) * 0.35) : 0;
  const span = max - lo || 1;
  const n = points.length;
  const xy = points.map((p, i) => [n === 1 ? 50 : (i / (n - 1)) * 100, 100 - ((p.value - lo) / span) * 96]);
  const line = xy.map((p, i) => `${i ? "L" : "M"}${p[0].toFixed(2)} ${p[1].toFixed(2)}`).join(" ");
  const id = "ag" + (++_areaSeq);   // 同页多个面积图时 id 不能撞
  const cap = o.caption || (o.anchorZero === false
    ? `${fmt(vals[0])} → ${fmt(vals[n - 1])}　（基线 ${fmt(Math.round(lo))}，非 0）`
    : `累计至 ${fmt(vals[n - 1])} · 单日峰值 ${fmt(Math.max(...points.map((p, i) => (i ? p.value - points[i - 1].value : p.value))))}`);
  return `<div class="chart carea" style="height:${h}px" role="img" aria-label="${esc(label)}">
    <svg viewBox="0 0 100 100" preserveAspectRatio="none">
      <defs><linearGradient id="${id}" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0%" stop-color="var(--primary)" stop-opacity=".38"/>
        <stop offset="100%" stop-color="var(--primary)" stop-opacity="0"/>
      </linearGradient></defs>
      <path d="${line} L100 100 L0 100 Z" fill="url(#${id})"/>
      <path d="${line}" fill="none" stroke="var(--primary)" stroke-width="1.6" vector-effect="non-scaling-stroke"/>
    </svg>
    <figcaption>${cap}</figcaption>
  </div>`;
}

/** 环形图 + 图例。 */
function donut(items, size, label, unit) {
  const total = items.reduce((s, i) => s + i.value, 0) || 1;
  const R = 42, C = 2 * Math.PI * R;
  let acc = 0;
  const arcs = items.map((it, k) => {
    const frac = it.value / total, dash = frac * C, off = acc * C;
    acc += frac;
    return `<circle r="${R}" cx="50" cy="50" fill="none" stroke="${SERIES_VAR(k)}" stroke-width="13"
      stroke-dasharray="${dash.toFixed(3)} ${(C - dash).toFixed(3)}" stroke-dashoffset="${(-off).toFixed(3)}"
      transform="rotate(-90 50 50)"><title>${esc(it.name)} · ${fmt(it.value)}${unit || ""}（${Math.round(frac * 100)}%）</title></circle>`;
  }).join("");
  return `<div class="cdonut-wrap">
    <div class="cdonut" style="width:${size}px;height:${size}px" role="img" aria-label="${esc(label)}">
      <svg viewBox="0 0 100 100">${arcs}
        <text x="50" y="48" text-anchor="middle" class="ct-total">${fmtTok(total)}</text>
        <text x="50" y="60" text-anchor="middle" class="ct-sub">合计</text></svg>
    </div>
    <div class="grow" style="min-width:180px">${legend(items)}</div>
  </div>`;
}

/** 时段热力图：行 = 星期，列 = 小时。取**相对强度**，刻意不声称是绝对 Token。 */
function heatmap(matrix, rowLabels, label) {
  const max = Math.max(1, ...matrix.flat());
  return `<div class="chart cheat" role="img" aria-label="${esc(label)}">
    <div class="cheat-rows">${matrix.map((row, ri) =>
      `<div class="cheat-row"><span class="rl">${esc(rowLabels[ri])}</span><span class="cells">${
        row.map((v, ci) => `<i style="opacity:${(0.08 + (v / max) * 0.92).toFixed(2)}"
          title="${esc(rowLabels[ri])} ${String(ci).padStart(2, "0")}:00 · 相对强度 ${Math.round((v / max) * 100)}%"></i>`).join("")
      }</span></div>`).join("")}</div>
    <div class="cheat-x">${[0, 6, 12, 18, 23].map((hh) => `<span style="left:${(hh / 23) * 100}%">${hh}:00</span>`).join("")}</div>
  </div>`;
}

/** 双向柱：上=入账、下=出账，零线居中。 */
function divergingBars(items, h, label, inName, outName) {
  const max = Math.max(1, ...items.flatMap((i) => [i.inAmt, i.outAmt]));
  const step = items.length > 14 ? 5 : 1;
  return `<div class="chart cdiv" style="height:${h}px" role="img" aria-label="${esc(label)}">
    <span class="zero"></span>
    ${items.map((it, i) => `<span class="dcol" title="${esc(it.label)} ｜ ${inName} +${fmt(it.inAmt)} ｜ ${outName} -${fmt(it.outAmt)}">
      <i class="up" style="height:${((it.inAmt / max) * 48).toFixed(3)}%"></i>
      <i class="dn" style="height:${((it.outAmt / max) * 48).toFixed(3)}%"></i>
      <em class="${i % step ? "hide" : ""}">${shortLabel(it.label)}</em></span>`).join("")}</div>`;
}

/** 气泡散点：x = 消息数，y = Token，气泡大小随 Token。
 *  ★ 坐标要按**气泡半径**留边（半径最大 26px，绘图区高约 180px ⇒ 竖向占 14%），
 *    否则最大的那个气泡会溢出绘图区边框。 */
function scatterChart(points, h, label, xName, yName) {
  const maxX = Math.max(1, ...points.map((p) => p.x));
  const maxY = Math.max(1, ...points.map((p) => p.y));
  return `<div class="chart cscatter" style="height:${h}px" role="img" aria-label="${esc(label)}">
    <span class="ax y">${esc(yName)} ↑</span>
    <span class="ax x">${esc(xName)} →</span>
    <span class="plot">${points.map((p) => {
      const r = Math.round(9 + (p.y / maxY) * 17);
      return `<i class="bub" style="left:${((p.x / maxX) * 84 + 8).toFixed(2)}%;bottom:${((p.y / maxY) * 70 + 15).toFixed(2)}%;width:${r}px;height:${r}px"
        title="${esc(p.label)} · ${p.x} ${xName} · ${fmt(p.y)} ${yName}"></i>`;
    }).join("")}</span></div>`;
}

/** 迷你趋势线（列表/表格内联用）。 */
function sparkline(values, w, h) {
  if (!values || values.length < 2) return "";
  const max = Math.max(...values), min = Math.min(...values), span = max - min || 1;
  const pts = values.map((v, i) => `${((i / (values.length - 1)) * 100).toFixed(1)},${(100 - ((v - min) / span) * 100).toFixed(1)}`).join(" ");
  return `<svg class="cspark" viewBox="0 0 100 100" preserveAspectRatio="none" style="width:${w || 62}px;height:${h || 18}px" aria-hidden="true">
    <polyline points="${pts}" fill="none" stroke="var(--primary)" stroke-width="1.8" vector-effect="non-scaling-stroke"/></svg>`;
}

/** 横向排行条（可带迷你趋势线）。 */
function hbarList(items, opts) {
  const o = opts || {};
  const max = Math.max(1, ...items.map((i) => i.value));
  return items.map((it, k) => `<div class="hbar">
    <span class="nm" title="${esc(it.name)}">${esc(it.name)}</span>
    ${o.spark ? sparkline(it.spark, o.sparkW, o.sparkH) : ""}
    <span class="tr"><i style="width:${((it.value / max) * 100).toFixed(1)}%;background:${o.color || SERIES_VAR(k)}"></i></span>
    <span class="vv">${o.fmt ? o.fmt(it) : fmtTok(it.value)}</span></div>`).join("");
}

/* 统一错误态：行内 Alert（role=alert，--destructive 描边）+ 明确的恢复动作。
   全站五态（加载 / 空 / 错误 / 部分失败 / 正常）里，错误态此前只有 toast。 */
function errorState(o) {
  o = o || {};
  return `<div class="errstate" role="alert">
    <span class="ico">${ICON.warn}</span>
    <div class="lab"><b>${esc(o.title || "出错了")}</b>${o.desc ? `<span>${esc(o.desc)}</span>` : ""}</div>
    <div class="grow"></div>
    ${o.action ? `<button class="btn sm" data-act="${esc(o.action.act)}">${ICON.refresh}${esc(o.action.label || "重试")}</button>` : ""}
  </div>`;
}

/* 积分页顶部：一个可点入口，用于复现「刷新失败 → 错误态 → 重试」的闭环。 */
function creditsHeadBar() {
  return `<div class="row" style="margin-bottom:12px">
    <span class="tiny muted">积分余额来自上游，可手动刷新</span>
    <div class="grow"></div>
    <button class="btn sm" data-act="usage-refresh-credits">${ICON.refresh}刷新积分</button>
  </div>`;
}

/* 批量签到的结果汇总条：成功 N / 失败 M + 失败账号名 + 重试入口。
   批量操作必然部分失败，不能让「一键签到」看起来永远 100% 成功。 */
function checkinResultHtml() {
  const r = state.checkinResult;
  if (!r) return "";
  const fails = (r.failIds || []).map((id) => {
    const a = curScope().accounts.find((x) => x.id === id);
    return a ? a.name : id;
  });
  const ok = r.ok || 0;
  return `<div class="result-bar${fails.length ? " has-fail" : " all-ok"}" role="status" style="margin-bottom:16px">
    <span class="badge ${fails.length ? "warn" : "ok"}">${fails.length ? ICON.warn : ICON.check}成功 ${ok} · 失败 ${fails.length}</span>
    ${fails.length ? `<span class="tiny muted">失败账号：${fails.map(esc).join("、")}</span>` : `<span class="tiny muted">全部账号已签到</span>`}
    <div class="grow"></div>
    ${fails.length ? `<button class="btn sm" data-act="retry-checkin">${ICON.refresh}重试失败项</button>` : ""}
    <button class="btn ghost sm" data-act="dismiss-result">知道了</button>
  </div>`;
}

/* ══════════════════════ 账号 ══════════════════════ */
function filteredAccounts() {
  const s = curScope();
  let list = s.accounts.slice();
  const q = state.q.trim().toLowerCase();
  if (q) list = list.filter((a) => [a.name, a.email, a.remark, a.group].some((x) => (x || "").toLowerCase().includes(q)));
  const sorters = {
    priority: (a, b) => (b.priority - a.priority) || (b.credits - a.credits),
    name: (a, b) => a.name.localeCompare(b.name),
    /* 没有可用资源包时 `expireInDays` 为 null ⇒ 排到最后，别参与减法（NaN 会让排序乱掉）。 */
    expiry: (a, b) => (a.expireInDays == null ? Infinity : a.expireInDays) - (b.expireInDays == null ? Infinity : b.expireInDays),
    recent: (a, b) => b.lastUsedTs - a.lastUsedTs,
  };
  list.sort(sorters[state.sort] || sorters.priority);
  return list;
}

function groupAccounts(list) {
  const p = curPlatform();
  if (state.group === "none") return [{ key: null, items: list }];
  const buckets = new Map();
  const push = (k, a) => { if (!buckets.has(k)) buckets.set(k, []); buckets.get(k).push(a); };
  if (state.group === "program") {
    list.forEach((a) => {
      const act = p.programs.filter((pg) => a.programs[pg.id]).map((pg) => pg.label);
      push(act.length ? act.join(" + ") : "未绑定程序位", a);
    });
  } else if (state.group === "status") {
    list.forEach((a) => push(a.expired ? "凭据已过期" : a.needsRelogin ? "需重新登录" : !a.checkedIn ? "今日未签到" : "正常", a));
  } else {
    list.forEach((a) => push(a.group || "默认", a));
  }
  return [...buckets.entries()].map(([key, items]) => ({ key, items }));
}

function accountStatus(a) {
  if (a.expired) return { tone: "bad", text: "凭据已过期" };
  if (a.needsRelogin) return { tone: "bad", text: "需重新登录" };
  if (!a.checkedIn) return { tone: "warn", text: "今日未签到" };
  return null;
}

/**
 * 账号工作台分两层渲染：
 *   工具栏（静态，含搜索框）+ 列表区（`#acct-list` / `#batch-slot`，动态）。
 * 搜索/排序/分组/勾选只重绘列表区——**工具栏不重绘**。
 * 这不是优化，是必须：重绘输入框会打断中文输入法组词、并丢失光标位置。
 */
function viewAccounts() {
  const s = curScope(), p = curPlatform();

  const toolbar = `<div class="toolbar">
    <label class="field search">${ICON.search}
      <input id="acct-q" type="text" placeholder="搜索账号名、邮箱、备注…（按 / 聚焦）" value="${esc(state.q)}" autocomplete="off" />
    </label>
    <label class="field">排序
      <select data-input="sort">
        ${[["priority", "积分优先级"], ["name", "名称"], ["expiry", "到期时间"], ["recent", "最近使用"]]
          .map(([v, l]) => `<option value="${v}"${state.sort === v ? " selected" : ""}>${l}</option>`).join("")}
      </select>
    </label>
    <label class="field">分组
      <select data-input="group">
        ${[["none", "不分组"], ["program", "按程序位"], ["status", "按状态"], ["group", "按自定义组"]]
          .map(([v, l]) => `<option value="${v}"${state.group === v ? " selected" : ""}>${l}</option>`).join("")}
      </select>
    </label>
    <div class="seg">
      <button class="${state.view === "card" ? "on" : ""}" data-act="view|card" title="卡片视图">${ICON.grid}</button>
      <button class="${state.view === "table" ? "on" : ""}" data-act="view|table" title="表格视图">${ICON.list}</button>
    </div>
    <div class="grow"></div>
    <button class="btn ghost sm" id="select-all-btn" data-act="select-all|0">全选</button>
    <button class="btn primary" data-act="add-account">${ICON.plus}添加账号</button>
  </div>`;

  return `<div class="page">
    <div class="page-head">
      <div>
        <h1>账号</h1>
        <p>${scopeLabel(state.scope)} · ${s.accounts.length} 个账号${expiredCount(s) ? ` · <b style="color:var(--warning)">${expiredCount(s)} 个需处理</b>` : ""}</p>
      </div>
      <div class="grow"></div>
      <span class="scope-chip">${p.mark}${scopeLabel(state.scope)}</span>
    </div>
    ${toolbar}
    <div id="srv-slot">${srvSlotHtml()}</div>
    <div id="batch-slot">${checkinResultHtml()}${batchBarHtml()}</div>
    <div id="acct-list">${accountListHtml()}</div>
  </div>`;
}

function batchBarHtml() {
  if (!state.selected.size) return "";
  return `<div class="batch-bar">
    <span class="badge info">已选 ${state.selected.size} 个</span>
    <div class="grow"></div>
    <button class="btn sm" data-act="batch-refresh">${ICON.refresh}批量刷新 Token</button>
    <button class="btn sm" data-act="batch-checkin">${ICON.spark}批量签到</button>
    <button class="btn sm" data-act="batch-export">${ICON.download}导出</button>
    <button class="btn sm danger" data-act="batch-delete">${ICON.trash}删除</button>
    <button class="btn ghost sm" data-act="batch-clear">取消</button>
  </div>`;
}

function accountListHtml() {
  const s = curScope();
  const list = filteredAccounts();
  if (!s.accounts.length) {
    /* 无客户端 + 0 个账号 ⇒ 走「三条可用路径 + 能力矩阵」的引导卡。
       旧的「这个作用域还没有账号」在这里是**误导**：它暗示「先去装客户端」。 */
    if (isClientless(s)) return clientlessEmptyHtml();
    return emptyBlock(ICON.accounts, "这个作用域还没有账号", `添加第一个账号，开始管理 ${scopeLabel(state.scope)} 的凭据与积分。`,
      `<button class="btn primary" data-act="add-account">${ICON.plus}添加账号</button>`);
  }
  if (!list.length) {
    return emptyBlock(ICON.search, "没有匹配的账号", `没有找到与「${esc(state.q)}」相关的账号。`,
      `<button class="btn" data-act="clear-q">清除搜索</button>`);
  }
  return groupAccounts(list).map((g) => `
    ${g.key ? `<div class="row" style="margin:18px 0 10px"><span class="badge">${esc(g.key)}</span><span class="tiny muted">${g.items.length} 个</span></div>` : ""}
    ${state.view === "card"
      ? `<div class="grid g3">${g.items.map((a) => accountCard(a)).join("")}</div>`
      : tableView(g.items)}
  `).join("");
}

/** 只重绘列表区 + 批量条 + 全选按钮文案，不动工具栏。 */
function renderAccountList() {
  const list = filteredAccounts();
  const allSel = list.length > 0 && list.every((a) => state.selected.has(a.id));
  const btn = $("#select-all-btn");
  if (btn) { btn.textContent = allSel ? "取消全选" : "全选"; btn.dataset.act = "select-all|" + (allSel ? "0" : "1"); }
  const srv = $("#srv-slot");
  if (srv) srv.innerHTML = srvSlotHtml();
  const slot = $("#batch-slot");
  const box = $("#acct-list");
  if (slot) slot.innerHTML = checkinResultHtml() + batchBarHtml();
  if (box) box.innerHTML = accountListHtml();
}

/**
 * 一张账号卡 —— **账号页与聚合页共用这一份**（issue #50 R2「同一个组件、同一套 props」）。
 *
 * @param a    账号
 * @param opts 仅两个可选键，都有默认值 ⇒ 账号页调用方式（`accountCard(a)`）一字未变：
 *   · `scope`      账号所属作用域。给了就生成 `${scope}:${id}` 形式的 **ref** —— 聚合页
 *                  6 个作用域共存，裸 id 会串号（同一 userId 在国内 / 国际是两个账号）。
 *   · `scopeLine`  卡片顶部加一行「归属说明」。只给**平铺视图**用：分组视图里组标题
 *                  已经回答了「这是哪个渠道」，卡上再挂一枚 chip 会挤掉「当前登录」徽章。
 *
 * ⚠️ 卡片内**不新增任何控件**：聚合页与账号页的可点区必须逐项一致，
 *    否则「一致」就只是口号（`check-scope-registry.cjs` 也钉了「卡片可点区 ≤ 4 组」）。
 */
function accountCard(a, opts) {
  const o = opts || {};
  const scopeId = o.scope || state.scope;
  const p = aggPlatformForScope(scopeId);
  const isExternal = a.externalProvider === "raccoon";
  const ref = o.scope ? refOf(o.scope, a.id) : a.id;
  const sel = state.selected.has(ref);
  const menuOpen = state.acctMenu === ref;
  /* 一个账号可绑 0..N 个程序位 ⇒ 「当前登录」= 绑定了任一程序位（不只是第一个）。 */
  const activeN = p.programs.filter((pg) => a.programs[pg.id]).length;
  const isCur = activeN > 0;
  const st = accountStatus(a);
  return `<div class="acct${isCur ? " is-current" : ""}${sel ? " is-selected" : ""}" data-act="acct-open|${ref}" tabindex="0" role="button" aria-label="打开 ${esc(a.name)} 的详情">
    <div class="acct-top">
      <button class="check${sel ? " on" : ""}" data-act="acct-select|${ref}" aria-label="选择">${sel ? ICON.check : ""}</button>
      <span class="avatar" style="background:${avatarTone(a.name)}">${initials(a.name)}</span>
      <span class="acct-id"><b>${esc(a.name)}</b><span>${esc(maskEmail(a.email) || a.remark || "—")}</span></span>
      ${isCur ? `<span class="badge info">当前登录</span>` : ""}
    </div>
    ${o.scopeLine ? `<div class="acct-scope-line"><span class="scope-mark" style="background:color-mix(in oklab, ${p.accent} 18%, transparent);color:${p.accent}">${p.mark}</span>${scopeLabel(scopeId)}</div>` : ""}
    <div class="acct-chips">
      ${activeN >= 2 ? `<span class="badge info">${ICON.check}使用中 ${activeN} 个工具</span>` : ""}
      ${st ? `<span class="badge ${st.tone}">${st.text}</span>` : `<span class="badge ok">${ICON.check}已签到</span>`}
      ${a.soonestExpire ? `<span class="badge warn">${expiringChipText(a)}</span>` : ""}
      ${a.priority ? `<span class="badge info">优先</span>` : ""}
    </div>
    <div class="acct-metrics">
      ${isExternal
        ? `<span>余额 <b>${fmt(a.credits)}</b></span><span>今日消耗 <b>${fmt(a.dailyConsumed)}</b></span><span class="muted">${esc(a.lastUsed)}</span>`
        : `<span>积分 <b>${fmt(a.credits)}</b></span><span>今日 <b>${fmtTok(a.todayTokens)}</b></span><span class="muted">${esc(a.lastUsed)}</span>`}
    </div>
    <div class="acct-actions">
      <div class="progs">
        ${isExternal ? `<button class="prog" data-act="act|checkin|${ref}" title="签到">签到</button>` : ""}
        ${p.programs.map((pg) => {
          const on = Boolean(a.programs[pg.id]);
          /* 未检测到的程序位**不禁用**：禁用按钮既不给 tooltip 也不给解释，
             用户只会看到「点不动」。改为可点 + 明确报错，见 §3.3。
             ⚠️ `planned`（本仓尚未支持）与 `installed: false`（本机没装）**必须分开措辞**：
             前者引导用户去装客户端是没用的，只能说明「计划新增」。 */
          const title = pg.planned
            ? pg.label + "：本应用尚未支持，计划新增（不是「你没装」）"
            : pg.installed
              ? (on ? a.name + " 已是 " + pg.label + " 的当前账号" : "把 " + pg.label + " 切到 " + a.name)
              : pg.label + " 未检测到客户端，点击查看如何接入";
          return `<button class="prog${on ? " on" : ""}${pg.installed ? "" : " off"}${pg.planned ? " planned" : ""}"
            title="${title}"
            data-act="acct-prog|${ref}|${pg.id}">${on ? ICON.check : ""}${esc(pg.short)}</button>`;
        }).join("")}
      </div>
      <button class="btn ghost sm${menuOpen ? " is-open" : ""}" data-act="acct-more|${ref}"
        title="更多操作：单项刷新 / 详情 / 删除" aria-haspopup="menu" aria-expanded="${menuOpen}">${ICON.more}</button>
    </div>
  </div>`;
}

function tableView(list) {
  const p = curPlatform();
  return `<div class="tbl-wrap"><table class="tbl">
    <thead><tr>
      <th style="width:34px"></th><th>账号</th><th>状态</th><th>积分</th><th>今日 Token</th><th>到期</th><th>程序位</th><th style="width:40px"></th>
    </tr></thead>
    <tbody>${list.map((a) => {
      const sel = state.selected.has(a.id);
      const st = accountStatus(a);
      const activeN = p.programs.filter((pg) => a.programs[pg.id]).length;
      const isCur = activeN > 0;
      return `<tr class="${isCur ? "is-current" : ""}" data-act="acct-open|${a.id}" tabindex="0" role="row" aria-label="打开 ${esc(a.name)} 的详情">
        <td><button class="check${sel ? " on" : ""}" data-act="acct-select|${a.id}">${sel ? ICON.check : ""}</button></td>
        <td><div class="row"><span class="avatar" style="width:26px;height:26px;border-radius:8px;font-size:11px;background:${avatarTone(a.name)}">${initials(a.name)}</span>
          <span><b>${esc(a.name)}</b>${isCur ? ` <span class="badge info">当前</span>` : ""}${activeN >= 2 ? ` <span class="badge info">使用中 ${activeN} 个工具</span>` : ""}<br><span class="tiny muted">${esc(maskEmail(a.email) || "")}</span></span></div></td>
        <td>${st ? `<span class="badge ${st.tone}">${st.text}</span>` : `<span class="badge ok">正常</span>`}</td>
        <td class="num">${fmt(a.credits)}</td>
        <td class="num">${fmtTok(a.todayTokens)}</td>
        <td class="num">${(() => {
          const cell = accountExpiryCell(a);
          return cell === null ? `<span class="muted tiny">—</span>` : cell;
        })()}</td>
        <td>${p.programs.map((pg) => a.programs[pg.id] ? `<span class="badge info" style="margin-right:3px">${esc(pg.label)}</span>` : "").join("") || `<span class="muted tiny">未绑定</span>`}</td>
        <!-- ★ 表格行也必须有「更多」：与卡片同一个菜单（App 的 renderActions 同形）。
             此前表格没有行尾动作 ⇒ 用户在表格里除了点行就没别的出口 = 同一能力两种形态的分叉。 -->
        <td><button class="btn ghost sm${state.acctMenu === a.id ? " is-open" : ""}" data-act="acct-more|${a.id}"
          title="更多操作：单项刷新 / 签到 / 导出 / 删除" aria-haspopup="menu" aria-expanded="${state.acctMenu === a.id}">${ICON.more}</button></td>
      </tr>`;
    }).join("")}</tbody>
  </table></div>`;
}

function emptyBlock(icon, title, desc, action) {
  return `<div class="card"><div class="empty">
    <div class="ico">${icon}</div><b>${esc(title)}</b><p>${desc}</p>${action || ""}
  </div></div>`;
}

/* ══════════════════════ 聚合账号面板（issue #50）══════════════════════
   一句话目标：**把 6 个作用域的全部账号铺在一屏，看状态和做操作都不必先切作用域。**
   它不是第 7 个作用域（`Scope` 是封闭字面量），而是一个与「看某个作用域」并列的视图模式：
     · 没有左侧导航栏（侧栏那 6 个目的地全是单作用域概念，留着只会点了落回某个作用域）；
     · 顶栏保留 —— 作用域菜单是进出的**唯一**通道，没有它用户进去就出不来；
     · 卡片就是账号页那张卡（`accountCard`），**不新增任何卡内控件**。

   ## 两个选择集，互不写入
   `aggVisible`（可见性筛选）决定**渲染哪些**，`selected`（批量选择）决定**动作作用于谁**。
   两者共用 `${scope}:${id}` 键制，但永远不互相读写 —— 合成一个必然做歪。

   ## 三种「空」必须彼此可辨
   加载失败（组内整行虚线卡 + 重试）/ 未安装或无账号（一行虚线，不渲染组标题）/
   被筛没（整页空态 + 显示全部）。三者混用会让用户以为账号被删了。 */

const AGG_PREF_KEY = "buddy-switch:v1:aggregate-visible";

/**
 * 读可见性筛选。**只读纯函数 + 一律回退全量**：读取失败 / JSON 损坏 / 存储被禁用
 * 都不能白屏（偏好坏了是小事，页面打不开是大事）。
 *
 * 规范化：**选满 == 无筛选**（直接删键）。否则会出现「存了 32 个键，新增第 33 个账号
 * 之后看不见」的诡异态 —— 这也是 Q3 的一半答案。
 */
function readAggVisible() {
  try {
    const raw = localStorage.getItem(AGG_PREF_KEY);
    if (!raw) return null;
    const arr = JSON.parse(raw);
    if (!Array.isArray(arr)) return null;
    const all = aggAllRefs();
    /* 失效键（账号已删 / 作用域不存在 / 格式不符）一律丢弃，否则会存下一堆幽灵键。 */
    const keys = arr.filter((k) => typeof k === "string" && k.includes(":") && all.has(k));
    if (!keys.length) return null;                 /* 全失效 ⇒ 回退全量（不显示空白页） */
    if (keys.length === all.size) return null;     /* 选满 ⇒ 等于没筛 */
    return new Set(keys);
  } catch {
    return null;
  }
}
function writeAggVisible(set) {
  try {
    const all = aggAllRefs();
    if (!set || !set.size || set.size === all.size) localStorage.removeItem(AGG_PREF_KEY);
    else localStorage.setItem(AGG_PREF_KEY, JSON.stringify([...set].sort()));
  } catch {
    /* 写入失败静默：本次会话内仍按内存状态工作 */
  }
}

/** 当前该渲染的账号（已叠加筛选 + 搜索，未排序）。 */
function aggShown() {
  const q = state.aggQ.trim().toLowerCase();
  return aggAll().filter((x) => {
    if (state.aggVisible !== null && !state.aggVisible.has(x.ref)) return false;
    if (!q) return true;
    return [x.a.name, x.a.email, x.a.remark, x.a.group, scopeLabel(x.scope)].some((v) => (v || "").toLowerCase().includes(q));
  });
}
const aggFiltering = () => state.aggVisible !== null || Boolean(state.aggQ.trim());

function viewAggregate() {
  return `<div class="agg-page">
    <div class="agg-bar">
      <label class="field search agg-search">${ICON.search}
        <input id="agg-q" type="text" placeholder="筛选账号（昵称 / 备注 / 邮箱）" value="${esc(state.aggQ)}" autocomplete="off" />
      </label>
      <div class="agg-filter-wrap">
        <button class="btn${state.aggVisible ? " on-filter" : ""}" id="agg-filter-btn" data-act="agg-filter-toggle"
          aria-haspopup="dialog" aria-expanded="${state.aggFilterOpen}">
          ${ICON.list}<span>${state.aggVisible ? `筛选 · ${state.aggVisible.size}` : "筛选"}</span>
        </button>
        <div class="filter-pop" id="agg-filter-pop"${state.aggFilterOpen ? "" : " hidden"} role="dialog" aria-label="筛选显示范围">
          ${state.aggFilterOpen ? aggFilterPanelHtml() : ""}
        </div>
      </div>
      <div class="seg">
        <button class="${state.aggMode === "group" ? "on" : ""}" data-act="agg-mode|group" title="按作用域分组：找某个渠道的号">按作用域分组</button>
        <button class="${state.aggMode === "flat" ? "on" : ""}" data-act="agg-mode|flat" title="按紧迫度混排：扫全场的待处理项">平铺</button>
      </div>
      <div class="grow"></div>
      <span class="agg-count${aggFiltering() ? " filtered" : ""}" id="agg-count">${aggCountInner()}</span>
    </div>
    <div id="agg-batch-slot">${aggNewcomerHtml()}${aggBatchHtml()}</div>
    <div id="agg-list">${aggListHtml()}</div>
  </div>`;
}

function aggCountInner() {
  const total = aggAll().length;
  if (!aggFiltering()) {
    return `<b>${total}</b> 个账号 · ${state.aggMode === "flat" ? "按紧迫度排序" : `${aggScopeIds().length} 个作用域`}`;
  }
  return `筛选中 · 显示 <b>${aggShown().length}</b> / ${total}
    <button class="btn ghost xs" data-act="agg-clear-filter">显示全部</button>`;
}

/**
 * 组标题壳。`count === 0` 时**不渲染标题** —— 说明行里已经带了 scope-chip，
 * 两处都写名字就是重复（未安装那组曾经在一屏里出现两次作用域名）。
 */
function aggGroupShell(sid, count, inner, att, failed) {
  if (!count) return inner;
  const p = aggPlatformForScope(sid);
  /* ⚠️ 取数失败时**不能**写「N 个账号」：那 N 个账号的数据根本没拿到，写数量等于拿旧值撒谎。 */
  const meta = failed
    ? `<span style="color:var(--destructive)">加载失败</span>`
    : `<b>${count}</b> 个账号${att ? ` · <span style="color:var(--warning)">${att} 个需处理</span>` : ""}`;
  return `<section class="agg-group">
    <div class="agg-group-head">
      <span class="scope-chip"><span class="scope-mark" style="background:color-mix(in oklab, ${p.accent} 18%, transparent);color:${p.accent}">${p.mark}</span>${scopeLabel(sid)}</span>
      <span class="agg-gh-meta">${meta}</span>
      <div class="grow"></div>
      ${!failed && count > 1 ? `<button class="btn ghost xs agg-gh-btn" data-act="agg-group-sel|${sid}">全选本组</button>` : ""}
    </div>
    ${inner}
  </section>`;
}

function aggNoteHtml(sid) {
  const s = aggScope(sid), p = aggPlatformForScope(sid);
  const text = s.installed ? "该作用域还没有账号" : `这台机器没有检测到 ${esc(p.label)} 客户端，因此这里没有可管理的账号`;
  return `<div class="agg-note">
    <span class="scope-chip"><span class="scope-mark" style="background:color-mix(in oklab, ${p.accent} 18%, transparent);color:${p.accent}">${p.mark}</span>${scopeLabel(sid)}</span>
    <span>${text}</span>
  </div>`;
}

function aggFailHtml(sid) {
  return `<div class="agg-grid"><div class="agg-fail">
    <span class="ico">${ICON.warn}</span>
    <span class="t"><b>账号列表加载失败</b><span>请求超时 · 其余作用域不受影响，可单独重试</span></span>
    <button class="btn xs" data-act="agg-retry|${sid}">重试</button>
  </div></div>`;
}

function aggEmptyHtml() {
  const noneAtAll = aggShown().length === 0 && (state.aggVisible !== null || state.aggQ.trim());
  if (noneAtAll) {
    return `<div class="empty" style="margin-top:36px">
      <div class="ico">${ICON.grid}</div>
      <b>当前筛选下没有任何账号</b>
      <p>筛选条件把 ${aggAll().length} 个账号全部排除了。清空筛选即可恢复全量。</p>
      <button class="btn primary" data-act="agg-clear-filter">显示全部账号</button>
    </div>`;
  }
  return emptyBlock(ICON.accounts, "还没有任何账号", "先在某个作用域里添加账号，聚合视图会把它们自动汇总到这里。",
    `<button class="btn" data-act="scope-open">打开作用域菜单</button>`);
}

function aggListHtml() {
  const shown = aggShown();
  if (!shown.length) return aggEmptyHtml();

  if (state.aggMode === "flat") {
    /* ★ 平铺**不是**「打散分组」：顺序仍按作用域的话它没有任何新信息。
       改为按紧迫度混排（过期 → 需重登 → 未签到 → 临期 → 其余），
       于是两个模式各有明确用途：分组 = 找某个渠道；平铺 = 扫全场的待处理项。 */
    const sorted = shown.slice().sort((x, y) => aggUrgency(x.a) - aggUrgency(y.a)
      || (x.a.expireInDays == null ? 99 : x.a.expireInDays) - (y.a.expireInDays == null ? 99 : y.a.expireInDays));
    return `<div class="agg-grid" style="margin-top:14px">${sorted.map((x) => accountCard(x.a, { scope: x.scope, scopeLine: true })).join("")}</div>`;
  }

  return aggScopeIds().map((sid) => {
    const scope = aggScope(sid);
    const items = shown.filter((x) => x.scope === sid);
    if (!items.length) {
      /* 筛选 / 搜索生效时空组整组不出现：用户是在「已有账号」里缩小范围，
         一个从未有过账号的作用域不属于这次筛选的范围，摆出来只会被误读成「被筛空了」。 */
      if (!scope.accounts.length && !aggFiltering()) return aggNoteHtml(sid);
      return "";
    }
    if (state.aggFailed.has(sid)) return aggGroupShell(sid, scope.accounts.length, aggFailHtml(sid), 0, true);
    const att = items.filter((x) => aggNeedsAttention(x.a)).length;
    return aggGroupShell(sid, items.length, `<div class="agg-grid">${items.map((x) => accountCard(x.a, { scope: sid })).join("")}</div>`, att, false);
  }).join("");
}

/**
 * Q3 方案 C：筛选生效期间新增的账号**不自动并入**（并入会静默改写用户的筛选集，
 * 「上次的筛选」就不再可复现），但必须告知 —— 否则用户会以为账号丢了。
 * 一条可关闭的细条 + 一个「加入筛选」出口，成本最低、语义不损。
 */
function aggNewcomerHtml() {
  if (!state.aggNewcomer || state.aggVisible === null) return "";
  return `<div class="agg-note agg-newcomer">
    ${ICON.warn}
    <span><b>2 个账号不在当前筛选中</b>（本次新增）</span>
    <div class="grow"></div>
    <button class="btn xs" data-act="agg-newcomer-add">加入筛选</button>
    <button class="btn ghost xs" data-act="agg-newcomer-ignore">忽略</button>
  </div>`;
}

function aggBatchHtml() {
  if (!state.selected.size) return "";
  const scopes = new Set([...state.selected].map((r) => refScope(r)));
  /* 「跨 N 个作用域」不是装饰：批量删除会动到几个渠道，用户必须看得见。 */
  return `<div class="batch-bar" style="margin-top:12px">
    <span class="badge info">已选 ${state.selected.size} 个</span>
    <span class="badge" title="批量动作会作用到这些作用域">跨 ${scopes.size} 个作用域</span>
    <div class="grow"></div>
    <button class="btn sm" data-act="agg-batch-refresh">${ICON.refresh}刷新</button>
    <button class="btn sm" data-act="agg-batch-checkin">${ICON.spark}签到</button>
    <button class="btn sm" data-act="agg-batch-export">${ICON.download}导出</button>
    <button class="btn sm danger" data-act="agg-batch-delete">${ICON.trash}删除</button>
    <button class="btn ghost sm" data-act="batch-clear">取消</button>
  </div>`;
}

/** 只重绘聚合页的动态区（列表 / 批量条 / 计数 / 筛选按钮），不动搜索框（IME 约束）。 */
function renderAggList() {
  const list = $("#agg-list");
  if (!list) return;
  list.innerHTML = aggListHtml();
  const slot = $("#agg-batch-slot");
  if (slot) slot.innerHTML = aggNewcomerHtml() + aggBatchHtml();
  const c = $("#agg-count");
  if (c) { c.className = "agg-count" + (aggFiltering() ? " filtered" : ""); c.innerHTML = aggCountInner(); }
  const btn = $("#agg-filter-btn");
  if (btn) {
    btn.classList.toggle("on-filter", state.aggVisible !== null);
    const lab = btn.querySelector("span");
    if (lab) lab.textContent = state.aggVisible ? `筛选 · ${state.aggVisible.size}` : "筛选";
  }
}

/* ── 筛选面板 ──
   三条硬规则：
     ① **应用后生效**（不是 live）：面板盖住了列表，live 改动用户根本看不见；
     ② 作用域行的**勾选区与展开区必须是两个命中区** —— 点整行就切换全选，会让
        「想展开看看有哪些号」这个纯浏览动作顺手清空整组选择；
     ③ 只有一种表示（账号键）：勾作用域 = 勾它名下全部账号键。 */
function aggFilterPanelHtml() {
  const draft = state.aggDraft || new Set();
  const all = aggAllRefs();
  const rows = aggScopeIds().map((sid) => {
    const s = aggScope(sid), p = aggPlatformForScope(sid);
    const refs = s.accounts.map((a) => refOf(sid, a.id));
    const on = refs.filter((r) => draft.has(r)).length;
    const st = !refs.length || !on ? "" : on === refs.length ? "on" : "part";
    const open = state.aggExpanded.has(sid);
    const head = `<div class="fp-row" data-act="agg-fp-expand|${sid}">
      <span class="fcheck ${st}" data-act="agg-fp-toggle|${sid}">${st === "on" ? ICON.check : st === "part" ? ICON.minus : ""}</span>
      <span class="scope-mark" style="background:color-mix(in oklab, ${p.accent} 18%, transparent);color:${p.accent}">${p.mark}</span>
      <span class="t"><b>${scopeLabel(sid)}</b><span>${refs.length ? `${on} / ${refs.length} 已选` : s.installed ? "没有账号" : "未安装客户端"}</span></span>
      ${refs.length ? `<span class="n">${open ? "收起" : "展开"}</span>` : ""}
    </div>`;
    if (!open || !refs.length) return head;
    return head + s.accounts.map((a) => {
      const ref = refOf(sid, a.id);
      const c = draft.has(ref);
      return `<div class="fp-row fp-acc" data-act="agg-fp-acc|${ref}">
        <span class="fcheck ${c ? "on" : ""}">${c ? ICON.check : ""}</span>
        <span class="av" style="background:${avatarTone(a.name)}">${initials(a.name)}</span>
        <span class="t"><b>${esc(a.name)}</b><span>${esc(maskEmail(a.email) || a.remark || "—")}</span></span>
      </div>`;
    }).join("");
  }).join("");

  const allOn = draft.size === all.size;
  const part = draft.size > 0 && !allOn;
  return `<div class="fp-head"><b>筛选显示范围</b><span>只改变这一屏显示哪些卡片，不删除、不修改任何账号。选满即等于「显示全部」。</span></div>
    <div class="fp-list">
      <div class="fp-row" data-act="agg-fp-all">
        <span class="fcheck ${allOn ? "on" : part ? "part" : ""}">${allOn ? ICON.check : part ? ICON.minus : ""}</span>
        <span class="t"><b>全部账号</b><span>${draft.size} / ${all.size} 已选</span></span>
      </div>
      <div class="fp-sep"></div>
      ${rows}
    </div>
    <div class="fp-foot">
      <span class="sum">已选 <b>${draft.size}</b> / ${all.size}${allOn ? " · 等于显示全部" : ""}</span>
      <button class="btn sm ghost" data-act="agg-fp-cancel">取消</button>
      <button class="btn sm primary" data-act="agg-fp-apply">应用</button>
    </div>`;
}

/** 只重绘筛选面板本身：勾选 / 展开是面板内的动作，不该连带整页重绘（会丢滚动位置）。 */
function renderAggFilterPop() {
  const pop = $("#agg-filter-pop");
  if (pop) pop.innerHTML = aggFilterPanelHtml();
}

function openAggFilter() {  state.aggDraft = new Set(state.aggVisible === null ? aggAllRefs() : state.aggVisible);
  state.aggExpanded = new Set();
  state.aggFilterOpen = true;
  renderContent();
}
function closeAggFilter() {
  state.aggFilterOpen = false;
  state.aggDraft = null;
  renderContent();
}

/* ══════════════════════ 用量 ══════════════════════ */
/* 用量数据源：merge 关闭时只看当前作用域；打开时跨全部作用域真实聚合。
   注意：只有 viewUsage 用它；概览永远看当前作用域。 */
function usageFor() {
  if (!state.merge) return USAGE[state.scope];
  const ids = Object.keys(SCOPES);
  const days = USAGE[ids[0]].days.map((d, i) => ({
    label: d.label,
    value: ids.reduce((sum, id) => sum + (USAGE[id].days[i] ? USAGE[id].days[i].value : 0), 0),
  }));
  const modelMap = new Map();
  ids.forEach((id) => USAGE[id].models.forEach((m) => modelMap.set(m.name, (modelMap.get(m.name) || 0) + m.tokens)));
  const totalTok = [...modelMap.values()].reduce((a, b) => a + b, 0) || 1;
  const models = [...modelMap.entries()]
    .map(([name, tokens]) => ({ name, tokens, pct: Math.round((tokens / totalTok) * 100) }))
    .sort((a, b) => b.tokens - a.tokens);
  const sessions = ids.flatMap((id) => USAGE[id].sessions).sort((a, b) => b.tokens - a.tokens).slice(0, 5);
  /* 按真实时间戳 ts 排序，而不是中文字符串 when（「昨天/今天」按字典序是乱的）。 */
  const credits = ids.flatMap((id) => USAGE[id].credits).sort((a, b) => (b.ts || 0) - (a.ts || 0));
  return { days, models, sessions, credits, ext: mergeExt(ids) };
}

/** 合并态下的账本：逐项求和，再按求和后的总量重算派生值（与 mergeExt 同哲学）。 */
function mergeLedger(list) {
  const src = (list || []).filter(Boolean);
  if (!src.length) return null;
  if (src.length === 1) return src[0];
  const sum = (f) => src.reduce((a, x) => a + f(x), 0);
  const named = (pick, key) => {
    const m = new Map();
    src.forEach((x) => (pick(x) || []).forEach((it) => {
      const cur = m.get(it.name) || { name: it.name, [key]: 0, req: 0 };
      cur[key] += it[key] || 0;
      cur.req += it.req || 0;
      m.set(it.name, cur);
    }));
    return [...m.values()].sort((a, b) => b[key] - a[key]);
  };
  const addDays = (pick) => (pick(src[0]) || []).map((_, i) => sum((x) => (pick(x) || [])[i] || 0));
  const proxied = src.filter((x) => x.proxied).length;
  const verdict = proxied === src.length ? "subset" : proxied === 0 ? "independent" : "mixed";
  const clientRows = sum((x) => x.recon.clientRows);
  const matched = sum((x) => x.recon.matched);
  const clientTokens = sum((x) => x.client.tokens);
  const gatewayTokens = sum((x) => x.gateway.tokens);
  const byRequest = +(sum((x) => x.credits.byRequest)).toFixed(1);
  return {
    proxied: proxied > 0, verdict,
    client: { tokens: clientTokens, requests: clientRows, days: addDays((x) => x.client.days) },
    gateway: {
      tokens: gatewayTokens,
      requests: sum((x) => x.gateway.requests),
      failed: sum((x) => x.gateway.failed),
      days: addDays((x) => x.gateway.days),
      models: named((x) => x.gateway.models, "tokens"),
      accounts: named((x) => x.gateway.accounts, "tokens"),
      endpoints: named((x) => x.gateway.endpoints, "req"),
      coverage: src[0].gateway.coverage,
    },
    recon: {
      clientRows, matched,
      gatewayRows: sum((x) => x.recon.gatewayRows),
      matchedTokens: sum((x) => x.recon.matchedTokens),
      ratio: clientRows ? matched / clientRows : 0,
    },
    credits: {
      client: +(sum((x) => x.credits.client)).toFixed(1),
      gateway: +(sum((x) => x.credits.gateway)).toFixed(1),
      overlap: +(sum((x) => x.credits.overlap)).toFixed(1),
      byRequest,
      consumed: +(sum((x) => x.credits.consumed)).toFixed(1),
      gap: +(sum((x) => x.credits.gap)).toFixed(1),
      clientModels: named((x) => x.credits.clientModels, "v"),
      gatewayModels: named((x) => x.credits.gatewayModels, "v"),
      dailyClient: addDays((x) => x.credits.dailyClient),
      dailyGateway: addDays((x) => x.credits.dailyGateway),
    },
  };
}

/** 合并态下的派生数据。**必须一起聚合**——否则「合并」只影响 days，
    而堆叠柱/环形/热力图仍显示单作用域，是典型的「切了开关只有一处变」的谎报。 */
function mergeExt(ids) {
  const list = ids.map((id) => USAGE[id].ext);
  const n = list[0].modelDays[0].values.length;
  const sum = (a) => a.reduce((s, v) => s + v, 0);
  const byName = new Map();
  list.forEach((x) => x.modelDays.forEach((m) => {
    if (!byName.has(m.name)) byName.set(m.name, new Array(n).fill(0));
    const arr = byName.get(m.name);
    m.values.forEach((v, i) => { arr[i] += v; });
  }));
  const modelDays = [...byName.entries()]
    .map(([name, values]) => ({ name, values }))
    .sort((a, b) => sum(b.values) - sum(a.values));
  const hourly = Array.from({ length: 7 }, (_, r) =>
    Array.from({ length: 24 }, (_, c) => list.reduce((s, x) => s + x.hourly[r][c], 0)));
  const creditDaily = list[0].creditDaily.map((d, i) => ({
    label: d.label,
    inAmt: list.reduce((s, x) => s + x.creditDaily[i].inAmt, 0),
    outAmt: list.reduce((s, x) => s + x.creditDaily[i].outAmt, 0),
  }));
  const expiry = list[0].expiry.map((d, i) => ({ day: d.day, value: list.reduce((s, x) => s + x.expiry[i].value, 0) }));
  const accountShare = list.flatMap((x) => x.accountShare).sort((a, b) => b.value - a.value).slice(0, 8);
  const sm = new Map();
  list.forEach((x) => x.statusCodes.forEach((s) => sm.set(s.name, (sm.get(s.name) || 0) + s.value)));
  const statusCodes = [...sm.entries()].map(([name, value]) => ({ name, value }));
  const scatter = list.flatMap((x) => x.scatter);
  const curTotal = list.reduce((s, x) => s + x.curTotal, 0);
  /* 余额曲线：以合并后的 curTotal 为终值回推，保证末值 = 合计。 */
  const net = creditDaily.map((c) => c.inAmt - c.outAmt);
  let bal = curTotal - sum(net);
  const balance = net.map((v, i) => { bal += v; return { label: creditDaily[i].label, value: Math.max(0, bal) }; });
  return { modelDays, hourly, creditDaily, balance, expiry, accountShare, statusCodes, scatter, curTotal, ledger: mergeLedger(list.map((x) => x.ledger)) };
}

const WEEKDAYS = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];

/* ── 用量视图参数：区间 = 今天 / 近 N 天 / 自定义时间 ──
   数据窗口是「最近 30 天」，标签形如 M/D（见 demo-data.js 的 series）。
   自定义区间**按标签对齐到真实那一天**，不退化成「最后 N 天」——
   否则用户选了 9/20–9/22 却看到 9/28–9/30 的柱子，是能被一眼看穿的谎报。 */
const DAY_LABELS = USAGE[Object.keys(USAGE)[0]].days.map((d) => d.label);
const dayIndexOf = (label) => DAY_LABELS.indexOf(label);
function isoOfLabel(label) {
  const i = dayIndexOf(label);
  if (i < 0) return "";
  const d = new Date();
  d.setHours(0, 0, 0, 0);
  d.setDate(d.getDate() - (DAY_LABELS.length - 1 - i));
  const p = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}
const mdOfIso = (iso) => {
  if (!iso) return "";
  const d = new Date(`${iso}T00:00:00`);
  return `${d.getMonth() + 1}/${d.getDate()}`;
};
/** 当前视图参数 → 取 days 的哪一段（闭区间下标）。 */
function rangeWindow(len) {
  if (state.rangeMode === "today") return { from: len - 1, to: len - 1 };
  if (state.rangeMode === "custom") {
    let i = dayIndexOf(mdOfIso(state.customFrom));
    let j = dayIndexOf(mdOfIso(state.customTo));
    if (i < 0) i = 0;
    if (j < 0) j = len - 1;
    if (j < i) { const t = i; i = j; j = t; }
    return { from: i, to: j };
  }
  return { from: Math.max(0, len - state.range), to: len - 1 };
}
function rangeLabel() {
  if (state.rangeMode === "today") return "今天";
  if (state.rangeMode === "custom") {
    const f = mdOfIso(state.customFrom), t = mdOfIso(state.customTo);
    return f && t ? `${f} – ${t}` : `近 ${state.range} 天`;
  }
  return `近 ${state.range} 天`;
}
/** 自定义时间弹层：原生 date 输入，范围锁在数据窗口（最近 30 天）内。 */
function rangePopover() {
  const first = DAY_LABELS[0], last = DAY_LABELS[DAY_LABELS.length - 1];
  const min = isoOfLabel(first), max = isoOfLabel(last);
  return `<div class="range-pop" role="dialog" aria-label="自定义时间区间">
    <div class="grp">自定义时间区间</div>
    <div class="rp-row">
      <label class="rp-field">起<input type="date" id="range-from" value="${state.customFrom || min}" min="${min}" max="${max}"></label>
      <span class="rp-sep">–</span>
      <label class="rp-field">止<input type="date" id="range-to" value="${state.customTo || max}" min="${min}" max="${max}"></label>
    </div>
    <div class="rp-hint tiny muted">可选范围 ${first} – ${last}（最近 30 天）</div>
    <div class="rp-actions">
      <button class="btn ghost sm" data-act="range-custom-cancel">取消</button>
      <button class="btn sm" data-act="range-custom-apply">应用</button>
    </div>
  </div>`;
}

/* ★ Qoder 的用量口径与另两个平台不同：客户端按 **credits** 计费，token 计数恒为 0
   （三处取证见实机 `QoderUsagePage` 文件头）。原型此前对 Qoder 也按 Token 画 —— 那是错的，
   评审很容易把 Token 当成 Qoder 的口径。这里加一行如实标注（不改整套图表：原型是设计稿，
   图表结构对三个平台是同一套）。
   「积分」视图同理：实机是**实时余额快照**（`qoder_credits`），Qoder 侧没有收支账本数据源。 */
function usageUnitNote() {
  if (curPlatform().id !== "qoder") return "";
  return `<p class="tiny muted" style="margin:-6px 2px 12px">Qoder 客户端按 <b>credits</b> 计费，token 计数恒为 0 —— 实机按 credits 出图；「积分」视图是<b>实时余额快照</b>（Qoder 侧没有收支账本数据源）。</p>`;
}

/* ══════════════════════ 账本（issue #63）══════════════════════
   设计依据：`docs/specs/USAGE-GATEWAY-UI-REDESIGN.md`。
   三条规则，改这里之前先读：
     ① **一个数字只属于一本账**：占比 / 排行 / 峰值一律在单本账内算，绝不跨账本混算；
     ② **跨账本合计只出现在「合计」卡**，且必须能展开成算式（点「对账」）；
     ③ **账本是页面级视图参数**，与「范围」同级，切 tab 不重置。
   为什么要有它：客户端与网关是两本独立记账的账，互相重叠、口径不同。
   当成一个数据源画，用户一定会自己去加，加完对不上就再也不信这一页了。 */
const LEDGER_CLIENT = "var(--s1)";
const LEDGER_GATEWAY = "var(--s3)";

function bookLabel(book) {
  return { all: "全部", client: "客户端", gateway: "网关" }[book] || "客户端";
}
/** 积分保留一位小数 + 千分位（`4280.5` → `4,280.5`）。 */
function fmtCredit(n) {
  return Number(n || 0).toLocaleString("zh-CN", { minimumFractionDigits: 1, maximumFractionDigits: 1 });
}

/** 请求日志「积分」单元格 —— **逐请求口径**，与上面 `fmtCredit` 的余额口径**刻意不同**。
 *
 * 三态不许合并（与真实实现的 `lib/gateway.ts::formatCredit` 同一条规则）：
 * - `null` / `undefined` ⇒ `—` —— 键不存在（升级前写入的老条目）或值读不出来；
 * - `0`                  ⇒ `0` —— 上游**确实没上报**（**不是免费**，表头带提示）；
 * - `0 < v < 0.001`      ⇒ `<0.001` —— 极小但非零，绝不能落成 `0`，否则与上一条撞语义。
 *
 * ★ 所以**不能**复用 `fmtCredit`：那支是 `n || 0` + 1 位小数，会把 `null` 抹成 `0.0`、
 * 把 `0.0005` 抹成 `0.0` —— 两种「没有」正好被它合成一个假数字。 */
function fmtLogCredit(v) {
  if (v === null || v === undefined || !Number.isFinite(v)) return "—";
  if (v === 0) return "0";
  if (v > 0 && v < 0.001) return "<0.001";
  return Number(v).toLocaleString("zh-CN", { maximumFractionDigits: 3 });
}
const sumArr = (arr) => (arr || []).reduce((a, b) => a + b, 0);

/** 当前视图的账本（只有 WorkBuddy 有；Trae / Qoder 各自的数据源形状不同，见 UsagePage 的平台映射）。 */
function ledgerOf() {
  const e = usageFor().ext;
  return e && e.ledger ? e.ledger : null;
}
function currentBook(L) {
  return L && state.usageBook ? state.usageBook : "client";
}

/** 窗口切片：与 `rangeWindow` 同口径（闭区间）。 */
function ledgerWindow(L, win, days) {
  const cut = (arr) => arr.slice(win.from, win.to + 1);
  return {
    labels: days.map((d) => d.label),
    client: cut(L.client.days),
    gateway: cut(L.gateway.days),
    /* ★ issue #154：命中量与输入量与 `gateway` 同窗口同长（缺字段的老数据给全 0）。 */
    cached: cut(L.gateway.cached || L.gateway.days.map(() => 0)),
    input: cut(L.gateway.input || L.gateway.days.map(() => 0)),
    creditsClient: cut(L.credits.dailyClient),
    creditsGateway: cut(L.credits.dailyGateway),
  };
}

/**
 * 合计的算式。**形态随拓扑变**：
 * 客户端走网关时（subset）写「网关 + 直连客户端」；否则写「相加再扣」。
 * 子集关系下若仍写相加再扣，式子会变成「扣掉客户端 95%」，读起来像哪里错了。
 */
function ledgerFormula(L, cT, gT, overlap) {
  if (L.verdict === "subset") {
    return `网关 ${fmtTok(gT)} + 直连客户端 ${fmtTok(Math.max(0, cT - overlap))}`;
  }
  return `客户端 ${fmtTok(cT)} + 网关 ${fmtTok(gT)} − 重叠 ${fmtTok(overlap)}`;
}
function ledgerEstimate(cT, gT, overlap) {
  return Math.max(0, cT + gT - overlap);
}
/** 窗口内的重叠量：按客户端在窗口内的占比缩放（对账本身只覆盖日志窗口，见设计文档 §4.5）。 */
function ledgerOverlap(L, cT) {
  const share = L.client.tokens ? cT / L.client.tokens : 0;
  return Math.round(L.recon.matchedTokens * share);
}

/** 覆盖条：数据现状（不随账本切换而变）。 */
function ledgerCoverage(L, win, days) {
  const w = ledgerWindow(L, win, days);
  const cT = sumArr(w.client), gT = sumArr(w.gateway);
  const ov = ledgerOverlap(L, cT);
  return `<div class="covstrip">
    <span class="cov"><i style="background:${LEDGER_CLIENT}"></i>客户端 <b>${fmtTok(cT)}</b> · ${fmt(L.recon.clientRows)} 请求</span>
    <span class="cov"><i style="background:${LEDGER_GATEWAY}"></i>网关 <b>${fmtTok(gT)}</b> · ${fmt(L.recon.gatewayRows)} 请求
      <span class="badge warn">失败 ${fmt(L.gateway.failed)}</span></span>
    <span class="cov">网关记录覆盖 <b>${L.gateway.coverage}</b> · 未记录日不算 0</span>
    <span class="cov">两本账重叠 <b>${fmt(L.recon.matched)} 条</b> · ${fmtTok(ov)}
      <a class="link" data-act="recon-open">看对账</a></span>
  </div>`;
}

/** 趋势视图的四张卡。合计卡带算式 + 对账入口。 */
function ledgerTiles(L, book, w, rangeName) {
  const cT = sumArr(w.client), gT = sumArr(w.gateway);
  const ov = ledgerOverlap(L, cT);
  const n = Math.max(1, w.labels.length);
  const peakC = Math.max(0, ...w.client), peakG = Math.max(0, ...w.gateway);
  const recon = `<a class="link" data-act="recon-open">对账</a>`;
  if (book === "client") {
    return [
      statTile("客户端 Token", fmtTok(cT), rangeName),
      statTile("日均", fmtTok(Math.round(cT / n)), "按自然日平均"),
      statTile("峰值", fmtTok(peakC), "区间内最高一天"),
      statTile("请求数", fmt(L.recon.clientRows), "会话日志条目"),
    ].join("");
  }
  if (book === "gateway") {
    /* ★ issue #154：网关账本多一张「缓存命中」卡 —— 命中只在网关侧可观测
       （客户端会话日志的命中量走另一套口径），所以不进「合计」那组。
       口径：`sum(cached) / sum(input)`，**只看有观测的窗口**；
       一句都没观测到时显示「—」而不是 0%（0% 会让人去查并不存在的缓存问题）。 */
    const cachedInWindow = w.cached.reduce((a, b) => a + b, 0);
    const inputInWindow = w.input.reduce((a, b) => a + b, 0);
    const hasCacheData = w.cached.some((v) => v > 0);
    /* 分母是**输入侧**，不是 `gT`（含输出）—— 见 `demo-data.js` 里同一处注释。 */
    const hitRate = hasCacheData && inputInWindow > 0
      ? `命中率 ${Math.round((cachedInWindow / inputInWindow) * 100)}%`
      : "未观测到";
    return [
      statTile("网关 Token", fmtTok(gT), rangeName),
      statTile("缓存命中", hasCacheData ? fmtTok(cachedInWindow) : "—", hitRate),
      statTile("日均", fmtTok(Math.round(gT / n)), "按自然日平均"),
      statTile("峰值", fmtTok(peakG), "区间内最高一天"),
      statTile("请求数", fmt(L.recon.gatewayRows), `含 ${fmt(L.gateway.failed)} 次失败`),
    ].join("");
  }
  return [
    `<div class="card stat"><div class="k">合计 Token<span class="grow"></span>${recon}</div>
      <div class="v"><span class="approx" title="两本账存在重叠：同一请求可能被两处各记一次。点「对账」看扣减明细">≈</span>${fmtTok(ledgerEstimate(cT, gT, ov))}</div>
      <div class="d">${rangeName}</div>
      <div class="d2">${ledgerFormula(L, cT, gT, ov)}</div></div>`,
    statTile("日均", fmtTok(Math.round(ledgerEstimate(cT, gT, ov) / n)), "按自然日平均"),
    statTile("峰值", fmtTok(peakC + peakG), "区间内最高一天"),
    statTile("请求数", fmt(L.recon.clientRows + L.recon.gatewayRows - L.recon.matched), `重叠已扣 ${fmt(L.recon.matched)} 条`),
  ].join("");
}

/** 趋势 · 双色堆叠（两本账各自的值，柱高**不做扣减** —— 重叠只在合计里扣）。 */
function ledgerStacked(w, book, h) {
  const showC = book !== "gateway", showG = book !== "client";
  const days = w.labels.map((label, i) => ({
    label,
    value: (showC ? w.client[i] : 0) + (showG ? w.gateway[i] : 0),
  }));
  const series = [];
  const colors = [];
  if (showC) { series.push({ name: "客户端", values: w.client }); colors.push(LEDGER_CLIENT); }
  if (showG) { series.push({ name: "网关", values: w.gateway }); colors.push(LEDGER_GATEWAY); }
  return stackedBar(days, series, h, `每日 Token，按账本分色堆叠，共 ${days.length} 天`, colors) + legend(series, colors);
}

/**
 * 模型 · **每日按模型**堆叠（原趋势图的按模型拆分能力，挪到这里）。
 *
 * 为什么挪：趋势图的堆叠维度改成**账本**了（客户端/网关两色），再按模型拆会变成
 * 两级堆叠 —— 深色小图里没人读得出来。拆成两处各答一个问题：
 * 趋势图答「哪天花了多少、其中网关占多少」，这里答「这一天的钱花在哪个模型」。
 */
function ledgerModelDaily(u, L, win, book) {
  const card = (title, sub, days, series, colors) => {
    const rows = days.map((d, i) => ({
      label: d.label,
      value: series.reduce((a, s) => a + (s.values[i] || 0), 0),
    }));
    return `<section class="card">
      <div class="card-head"><h3>${title}</h3><div class="grow"></div><span class="sub">${sub}</span></div>
      <div class="card-pad">${stackedBar(rows, series, 180, `${title}，${rows.length} 天，按模型堆叠`, colors)}${legend(series)}</div>
    </section>`;
  };
  const slice = (arr) => arr.map((m) => ({ name: m.name, values: m.values.slice(win.from, win.to + 1) }));
  const days = u.days.slice(win.from, win.to + 1);
  if (book === "gateway") {
    return `<div style="margin-bottom:16px">${card("每日 Token · 按模型", "网关账本", days, slice(L.gateway.modelDays || []), [LEDGER_GATEWAY, "var(--s4)", "var(--s2)", "var(--s5)"])}</div>`;
  }
  if (book === "client") {
    return `<div style="margin-bottom:16px">${card("每日 Token · 按模型", "客户端账本", days, slice(u.ext.modelDays || []), [LEDGER_CLIENT, "var(--s2)", "var(--s4)", "var(--s5)"])}</div>`;
  }
  return `<div class="grid g2" style="margin-bottom:16px;gap:16px">
      ${card("每日 Token · 按模型", "客户端账本", days, slice(u.ext.modelDays || []), [LEDGER_CLIENT, "var(--s2)", "var(--s4)", "var(--s5)"])}
      ${card("每日 Token · 按模型", "网关账本", days, slice(L.gateway.modelDays || []), [LEDGER_GATEWAY, "var(--s4)", "var(--s2)", "var(--s5)"])}
    </div>`;
}

/** 模型 · 单本账一张表（**不合并**：分母不同，任何合并占比都是假的）。 */
function ledgerModelTable(L, book, win) {
  const client = book === "client";
  const set = client ? L.client : L.gateway;
  /* 客户端模型用量取 `modelDays` 的**窗口内合计**（它与每日总量严格同源）；
     `models[].tokens` 是示意量，拿它算占比会得出「加起来只有 34%」。 */
  const models = client
    ? (usageFor().ext.modelDays || []).map((m) => {
        const tokens = sumArr(m.values.slice(win.from, win.to + 1));
        return { name: m.name, tokens, req: Math.max(1, Math.round(tokens / 42000)) };
      })
    : L.gateway.models;
  const total = client ? sumArr(models.map((m) => m.tokens)) : L.gateway.tokens;
  const max = Math.max(1, ...models.map((m) => m.tokens));
  const head = `<div class="card">
    <div class="card-head"><h3>${client ? "客户端账本" : "网关账本"}</h3><div class="grow"></div>
      <span class="sub">${client ? "扫本机会话日志 · 不含网关转发" : `网关记账 · 覆盖 ${L.gateway.coverage}`}</span></div>
    <div class="tbl-wrap"><table class="tbl">
      <thead><tr><th>模型</th><th>分布</th><th>Token</th><th>占比</th><th>请求</th>${client ? "" : "<th>失败</th>"}</tr></thead>
      <tbody>${models.map((m) => `<tr>
        <td><b>${esc(m.name)}</b></td>
        <td style="width:34%"><div class="lbar"><i style="width:${((m.tokens / max) * 100).toFixed(1)}%;background:${client ? LEDGER_CLIENT : LEDGER_GATEWAY}"></i></div></td>
        <td class="num">${fmtTok(m.tokens)}</td>
        <td class="num muted">${total ? Math.round((m.tokens / total) * 100) : 0}%</td>
        <td class="num muted">${fmt(m.req)}</td>
        ${client ? "" : `<td class="num" style="color:var(--warning)">${m.name === "auto" ? 0 : Math.round(L.gateway.failed * (m.tokens / (total || 1)))}</td>`}
      </tr>`).join("")}</tbody>
    </table></div>
    <div class="tiny muted" style="padding:0 16px 12px">${client
      ? "客户端账本不记请求失败 —— 会话日志只留成功落盘的条目；占比按客户端合计算"
      : `${fmt(L.gateway.failed)} 次失败已计入请求数；占比按网关合计算`}</div>
  </div>`;
  return head;
}

/** 会话 · 网关账本下换维度（网关没有 sessionId，但有账号与端点）。 */
function ledgerGatewaySources(L) {
  const maxAcc = Math.max(1, ...L.gateway.accounts.map((a) => a.tokens));
  return `<div class="note-strip">
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/></svg>
      <span>网关是<b>逐请求转发</b>，日志里没有会话 ID —— 所以这个视图在网关账本下换成<b>按账号 / 按端点</b>。</span>
    </div>
    <div class="grid g2">
      <section class="card">
        <div class="card-head"><h3>按账号</h3><div class="grow"></div><span class="sub">区间内</span></div>
        <div class="tbl-wrap"><table class="tbl">
          <thead><tr><th>账号</th><th>分布</th><th>Token</th><th>请求</th><th>占比</th></tr></thead>
          <tbody>${L.gateway.accounts.map((a) => `<tr>
            <td><b>${esc(a.name)}</b></td>
            <td style="width:32%"><div class="lbar"><i style="width:${((a.tokens / maxAcc) * 100).toFixed(1)}%;background:${LEDGER_GATEWAY}"></i></div></td>
            <td class="num">${fmtTok(a.tokens)}</td>
            <td class="num muted">${fmt(a.req)}</td>
            <td class="num muted">${L.gateway.tokens ? Math.round((a.tokens / L.gateway.tokens) * 100) : 0}%</td>
          </tr>`).join("")}</tbody>
        </table></div>
        <div class="tiny muted" style="padding:0 16px 12px">账号按日志里的精确 uid 归属，展示名仅作显示</div>
      </section>
      <section class="card">
        <div class="card-head"><h3>按端点</h3><div class="grow"></div><span class="sub">区间内</span></div>
        <div class="tbl-wrap"><table class="tbl">
          <thead><tr><th>端点</th><th>请求</th><th>占比</th></tr></thead>
          <tbody>${L.gateway.endpoints.map((e) => `<tr>
            <td><code>${esc(e.name)}</code></td>
            <td class="num">${fmt(e.req)}</td>
            <td class="num muted">${L.gateway.requests ? Math.round((e.req / L.gateway.requests) * 100) : 0}%</td>
          </tr>`).join("")}</tbody>
        </table></div>
        <div class="tiny muted" style="padding:0 16px 12px">同一份数据在「网关 → 请求日志」里逐条可查</div>
      </section>
    </div>`;
}

/** 积分 · 请求口径（可拆来源，会重复）。余额口径不在这里 —— 它拆不到来源。 */
function ledgerCreditBars(L, w, book) {
  const showC = book !== "gateway", showG = book !== "client";
  const days = w.labels.map((label, i) => ({
    label,
    value: (showC ? w.creditsClient[i] : 0) + (showG ? w.creditsGateway[i] : 0),
  }));
  const series = [];
  const colors = [];
  if (showC) { series.push({ name: "客户端", values: w.creditsClient }); colors.push(LEDGER_CLIENT); }
  if (showG) { series.push({ name: "网关", values: w.creditsGateway }); colors.push(LEDGER_GATEWAY); }
  return stackedBar(days, series, 180, `每日积分消耗，按账本分色堆叠，共 ${days.length} 天`, colors) + legend(series, colors);
}

function ledgerCreditTable(L, book) {
  const client = book === "client";
  const models = client ? L.credits.clientModels : L.credits.gatewayModels;
  const total = client ? L.credits.client : L.credits.gateway;
  const max = Math.max(0.01, ...models.map((m) => m.v));
  return `<section class="card">
    <div class="card-head"><h3>${client ? "客户端账本" : "网关账本"}</h3><div class="grow"></div>
      <span class="sub">按请求累加 · ${fmtCredit(total)}</span></div>
    <div class="tbl-wrap"><table class="tbl">
      <thead><tr><th>模型</th><th>分布</th><th>积分</th><th>占比</th><th>请求</th></tr></thead>
      <tbody>${models.map((m) => `<tr>
        <td><b>${esc(m.name)}</b></td>
        <td style="width:34%"><div class="lbar"><i style="width:${((m.v / max) * 100).toFixed(1)}%;background:${client ? LEDGER_CLIENT : LEDGER_GATEWAY}"></i></div></td>
        <td class="num">${fmtCredit(m.v)}</td>
        <td class="num muted">${total ? Math.round((m.v / total) * 100) : 0}%</td>
        <td class="num muted">${fmt(m.req)}</td>
      </tr>`).join("")}</tbody>
    </table></div>
  </section>`;
}

/** 积分 · 两个口径的关系（差额 = 未归因，绝不摊到任何来源）。 */
function ledgerCreditGap(L, consumed, gap) {
  return `<section class="card">
    <div class="card-head"><h3>两个口径的差额</h3></div>
    <div class="card-pad">
      <div class="gapbox">
        余额口径 <b>${fmtCredit(consumed)}</b> − 请求口径 <b>${fmtCredit(L.credits.byRequest)}</b>
        <span class="muted">（客户端 ${fmtCredit(L.credits.client)} + 网关 ${fmtCredit(L.credits.gateway)} − 重叠 ${fmtCredit(L.credits.overlap)}）</span>
        ＝ 差额 <b class="warn">${fmtCredit(gap)}</b>
      </div>
      <p class="tiny muted" style="margin:10px 0 0">差额 = 未归因消耗：别的设备 / 没落本地日志的请求。它<b>不会</b>被摊到任何来源上 —— 摊了就是编数据。</p>
    </div>
  </section>`;
}

/** 对账抽屉：结论 → 算式 → 匹配结果 → 规则 → 覆盖 → 未匹配样本。 */
function reconVerdict(L) {
  const r = L.recon;
  if (L.verdict === "subset") {
    return { cls: "", title: "客户端走的正是网关",
      body: `${fmt(r.clientRows)} 条客户端记录里有 <b>${fmt(r.matched)}</b> 条能在网关账本里对上（${Math.round(r.ratio * 100)}%）——
        客户端用量<b>已包含在网关账本内</b>。合计 ≈ 网关，只补没对上的那几条。` };
  }
  if (L.verdict === "mixed") {
    return { cls: "mixed", title: "两本账部分重叠",
      body: `只有 <b>${fmt(r.matched)}/${fmt(r.clientRows)}</b> 条客户端记录能对上 —— 可能中途才开网关，也可能只有部分客户端走网关。` };
  }
  return { cls: "", title: "两本账基本独立",
    body: `${fmt(r.clientRows)} 条客户端记录里只有 <b>${fmt(r.matched)}</b> 条能在网关账本里找到对应（${Math.round(r.ratio * 100)}%）——
      说明大部分客户端请求是<b>直连上游</b>的。合计 = 相加，再扣掉这 ${fmt(r.matched)} 条重叠。` };
}

function reconBody(L) {
  const r = L.recon;
  const cT = L.client.tokens, gT = L.gateway.tokens;
  const ov = r.matchedTokens;
  const est = ledgerEstimate(cT, gT, ov);
  const v = reconVerdict(L);
  const samples = [
    { ts: "18:04:12", model: "step-5-preview", tokens: 42100, why: "模型不在网关账本" },
    { ts: "18:07:31", model: "hy3", tokens: 28600, why: "最近网关记录相差 214s" },
    { ts: "18:09:02", model: "deepseek-v4.1-flash", tokens: 15400, why: "token 数不符" },
  ];
  return `<div class="recon-head">
      <h2>对账 · 客户端 ↔ 网关</h2>
      <button class="recon-x" data-act="recon-close" aria-label="关闭">×</button>
      <p class="tiny muted">把两本账里「同一个请求」找出来，从合计里扣掉</p>
    </div>
    <div class="verdict ${v.cls}"><h3>${v.title}</h3><p>${v.body}</p></div>
    <div class="dformula">
      <div class="big">≈ ${fmtTok(est)}</div>
      <div class="eq">${ledgerFormula(L, cT, gT, ov)}</div>
    </div>
    <h4 class="recon-h4">匹配结果</h4>
    <div class="drow"><span class="k">客户端记录</span><span class="v">${fmt(r.clientRows)} 条</span></div>
    <div class="drow"><span class="k">网关记录</span><span class="v">${fmt(r.gatewayRows)} 条</span></div>
    <div class="drow"><span class="k">一对一匹配（重叠）</span><span class="v">${fmt(r.matched)} 条 · ${fmtTok(ov)}</span></div>
    <div class="drow"><span class="k">客户端未匹配</span><span class="v">${fmt(r.clientRows - r.matched)} 条 · ${fmtTok(cT - ov)}</span></div>
    <h4 class="recon-h4">匹配规则</h4>
    <p class="tiny muted">同模型 · 时间差 ≤ 120 秒 · prompt 与 completion 相差 ≤ 1% · 一对一（一条网关记录最多抵一条客户端记录）。
      三条同时满足才算重叠 —— 宁可少扣，也不多扣。</p>
    <p class="tiny muted" style="margin-top:6px"><b>账号不参与匹配</b>：网关按请求选号（无缝切号），同一条请求在客户端账本里记的是登录账号、
      在网关账本里记的是被选中的账号 —— 拿账号当匹配键会把该对上的全漏掉。</p>
    <h4 class="recon-h4">这次覆盖了哪里</h4>
    <div class="drow"><span class="k">网关日志窗口</span><span class="v">${fmt(r.gatewayRows)} 条可对账</span></div>
    <p class="tiny muted">网关日志只留最近 N 条请求，更早的已滚出窗口，无法逐条对账。所以合计给的是区间
      <b>${fmtTok(Math.max(cT, gT))} – ${fmtTok(cT + gT)}</b>：下限 = 两本账取大（全部重叠），上限 = 直接相加（完全无重叠）。
      ${fmtTok(est)} 取「未匹配的客户端请求都是直连」这一侧。</p>
    <h4 class="recon-h4">未匹配样本（前 3 条）</h4>
    <div class="tbl-wrap"><table class="tbl">
      <thead><tr><th>时间</th><th>模型</th><th>Token</th><th>为什么没对上</th></tr></thead>
      <tbody>${samples.map((s) => `<tr><td class="muted">${s.ts}</td><td>${esc(s.model)}</td>
        <td class="num">${fmtTok(s.tokens)}</td><td class="tiny muted">${esc(s.why)}</td></tr>`).join("")}</tbody>
    </table></div>`;
}

function openRecon() {
  let layer = document.getElementById("recon-layer");
  if (!layer) {
    layer = document.createElement("div");
    layer.id = "recon-layer";
    layer.className = "recon-layer";
    layer.setAttribute("role", "dialog");
    layer.setAttribute("aria-label", "对账明细");
    document.body.appendChild(layer);
  }
  const L = ledgerOf();
  layer.innerHTML = L ? `<div class="recon-mask" data-act="recon-close"></div><aside class="recon-panel">${reconBody(L)}</aside>` : "";
  layer.classList.add("on");
}
function closeRecon() {
  const layer = document.getElementById("recon-layer");
  if (layer) { layer.classList.remove("on"); layer.innerHTML = ""; }
}

function viewUsage() {
  const u = usageFor();
  const e = u.ext;
  const win = rangeWindow(u.days.length);
  const days = u.days.slice(win.from, win.to + 1);
  const tab = state.usageTab;
  const tabs = [["trend", "趋势"], ["models", "模型"], ["sessions", "会话"], ["credits", "积分"]];
  const scopeName = state.merge ? "全部作用域" : scopeLabel(state.scope);
  const rangeName = rangeLabel();
  const L = ledgerOf();
  /* 账本只对 WorkBuddy 出现：Trae / Qoder 的数据源形状不同（见 UsagePage 的平台映射）。 */
  const isWb = curPlatform().id === "workbuddy";
  const book = isWb ? currentBook(L) : "client";

  const params = `<div class="toolbar">
    <span class="tiny muted">视图参数</span>
    <div class="seg">
      <button class="${state.rangeMode === "today" ? "on" : ""}" data-act="range|today">今天</button>
      ${[7, 14, 30].map((n) => `<button class="${state.rangeMode === "preset" && state.range === n ? "on" : ""}" data-act="range|${n}">近 ${n} 天</button>`).join("")}
      <button class="${state.rangeMode === "custom" ? "on" : ""}" data-act="range-custom-open" aria-haspopup="dialog" aria-expanded="${state.rangeOpen}">自定义时间</button>
    </div>
    ${L && isWb ? `<div class="vsep"></div><span class="tiny muted">账本</span>
    <div class="seg book">
      ${["all", "client", "gateway"].map((b) => `<button class="${book === b ? "on" : ""}" data-act="usage-book|${b}">${bookLabel(b)}</button>`).join("")}
    </div>` : ""}
    <div class="grow"></div>
    <div class="seg">
      <button class="${!state.merge ? "on" : ""}" data-act="merge|0">仅本作用域</button>
      <button class="${state.merge ? "on" : ""}" data-act="merge|1">合并全部作用域</button>
    </div>
    ${state.rangeOpen ? rangePopover() : ""}
  </div>`;

  let body = "";

  if (tab === "trend") {
    const w = ledgerWindow(L, win, days);
    const cT = sumArr(w.client), gT = sumArr(w.gateway);
    const total = book === "client" ? cT : book === "gateway" ? gT : ledgerEstimate(cT, gT, ledgerOverlap(L, cT));
    let run = 0;
    const cum = days.map((d) => ({ label: d.label, value: (run += d.value) }));
    /* 模型占比**按单本账画**：跨账本合并占比的分母是假的（两本账各记一次）。 */
    const clientSlices = u.models.map((m) => ({ name: m.name, value: m.tokens }));
    const gatewaySlices = L.gateway.models.map((m) => ({ name: m.name, value: m.tokens }));
    const donutCards = book === "all"
      ? `<div class="grid g2" style="gap:12px">
           <div><div class="tiny muted" style="margin-bottom:6px">客户端 ${fmtTok(sumArr(w.client))}</div>
             ${donut(clientSlices, 140, "客户端账本的模型 Token 占比环形图", " Token")}</div>
           <div><div class="tiny muted" style="margin-bottom:6px">网关 ${fmtTok(sumArr(w.gateway))}</div>
             ${donut(gatewaySlices, 140, "网关账本的模型 Token 占比环形图", " Token")}</div>
         </div>`
      : donut(book === "client" ? clientSlices : gatewaySlices, 150,
          `${bookLabel(book)}账本的模型 Token 占比环形图`, " Token");

    body = `<div class="grid g4" style="margin-bottom:16px">${ledgerTiles(L, book, w, rangeName)}</div>
      ${isWb ? ledgerCoverage(L, win, days) : ""}
      <section class="card" style="margin-bottom:16px">
        <div class="card-head"><h3>每日 Token</h3><div class="grow"></div>
          <span class="sub">${rangeName} · 悬停看当日各账本</span></div>
        <div class="card-pad">${ledgerStacked(w, book, 210)}</div>
        <div class="tiny muted" style="padding:0 16px 14px">柱高是两本账各自的值，<b>不做扣减</b> —— 重叠只在「合计」里扣（见对账）。</div>
      </section>
      <div class="grid g2" style="margin-bottom:16px">
        <section class="card">
          <div class="card-head"><h3>累计消耗曲线</h3><div class="grow"></div><span class="sub">区间内累计</span></div>
          <div class="card-pad">${areaChart(cum, 170, `累计 Token 曲线，${scopeName}，${rangeName}`)}</div>
        </section>
        <section class="card">
          <div class="card-head"><h3>模型占比</h3><div class="grow"></div><span class="sub">${bookLabel(book)}</span></div>
          <div class="card-pad">${donutCards}</div>
        </section>
      </div>
      ${book === "gateway"
        ? `<section class="card"><div class="card-head"><h3>使用时段分布</h3><div class="grow"></div><span class="badge warn">网关不记录</span></div>
             <div class="card-pad"><p class="tiny muted" style="margin:8px 0">网关日志只记时间戳与耗时：能算逐日，不能算「一周七天 × 24 小时」。要按小时看，请切到客户端账本。</p></div>
           </section>`
        : `<section class="card"><div class="card-head"><h3>使用时段分布</h3><div class="grow"></div><span class="badge">仅客户端</span></div>
             <div class="card-pad">${heatmap(e.hourly, WEEKDAYS, "一周七天 × 24 小时的使用强度热力图")}</div>
           </section>`}`;
  } else if (tab === "models") {
    body = ledgerModelDaily(u, L, win, book) + (book === "all"
      ? `<div class="note-strip"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/></svg>
          <span><b>两个账本各一张表，不相加。</b>同一请求可能客户端与网关各记一次 —— 所以这里没有「合并占比」，想对账请切到单一账本。</span></div>`
      : "")
      + (book === "gateway" ? "" : ledgerModelTable(L, "client", win))
      + (book === "client" ? "" : ledgerModelTable(L, "gateway", win));
  } else if (tab === "sessions") {
    if (book === "gateway") {
      body = ledgerGatewaySources(L);
    } else {
      const top = [...u.sessions].sort((a, b) => b.tokens - a.tokens);
      const pts = top.map((s) => ({ x: s.msgs, y: s.tokens, label: s.title }));
      const totalS = top.reduce((s, x) => s + x.tokens, 0) || 1;
      const notice = book === "all"
        ? `<div class="note-strip"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/></svg>
            <span>网关调用<b>没有会话 ID</b>，未计入本视图 · <a class="link" data-act="usage-book|gateway">按账号查看网关用量</a></span></div>`
        : "";
      body = notice + (top.length
        ? `<div class="grid g4" style="margin-bottom:16px">
            ${statTile("会话数", String(top.length), "区间内活跃")}
            ${statTile("会话总 Token", fmtTok(totalS), rangeName)}
            ${statTile("单会话均值", fmtTok(Math.round(totalS / top.length)), "按 Token")}
            ${statTile("最高消耗", fmtTok(top[0].tokens), top[0].title)}
          </div>
          <div class="grid g2" style="margin-bottom:16px">
            <section class="card"><div class="card-head"><h3>会话 Token 排行</h3></div>
              <div class="card-pad">${hbarList(top.map((s) => ({ name: s.title, value: s.tokens })), {
                fmt: (it) => `${fmtTok(it.value)} · ${Math.round((it.value / totalS) * 100)}%`,
              })}</div></section>
            <section class="card"><div class="card-head"><h3>消息数 × Token</h3><div class="grow"></div><span class="sub">气泡越大 = 单次消耗越高</span></div>
              <div class="card-pad">${scatterChart(pts, 200, "会话的消息数与 Token 散点图", "消息数", "Token")}</div></section>
          </div>`
        : emptyBlock(ICON.accounts, "暂无会话记录", "该作用域还没有产生会话。"));
    }
  } else {
    /* 积分：**两个口径**。余额口径权威、不重复、拆不到来源；请求口径可拆、会重复。 */
    const w = ledgerWindow(L, win, days);
    const statScopes = state.merge ? Object.keys(SCOPES) : [state.scope];
    const allAcc = statScopes.flatMap((id) => SCOPES[id].accounts);
    const daily = e.creditDaily.slice(win.from, win.to + 1);
    const bal = e.balance.slice(win.from, win.to + 1);
    const totalIn = daily.reduce((s, d) => s + d.inAmt, 0);
    const totalOut = daily.reduce((s, d) => s + d.outAmt, 0);
    const exp = e.expiry.filter((x) => x.value > 0);
    /* 语义是「窗口内到期的积分合计」（= 产品的 `expiringSoonRemaining`，窗口 7 天）。 */
    const expiringInWindow = allAcc.reduce((x, a) => x + a.expiring, 0);

    body = `${creditsHeadBar()}
      <div class="grid g4" style="margin-bottom:16px">
        ${statTile("可用积分合计", fmt(e.curTotal), `${allAcc.length} 个账号`)}
        ${statTile("区间消耗", fmtCredit(totalOut), "余额差值 · 权威口径")}
        ${statTile("区间入账", "+" + fmt(totalIn), "签到奖励")}
        ${statTile("即将过期", fmt(expiringInWindow), exp.length ? `最早 ${exp[0].day} 天后` : "7 天内无到期")}
      </div>
      <div class="note-strip"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/></svg>
        <span>上面四张是<b>余额口径</b>：账号余额快照的差值，<b>天然不重复</b>，但拆不到来源。下面按请求累加，能拆来源，<b>会重复</b>。</span></div>
      <section class="card" style="margin-bottom:16px">
        <div class="card-head"><h3>每日积分消耗</h3><div class="grow"></div><span class="sub">请求口径 · ${rangeName}</span></div>
        <div class="card-pad">${ledgerCreditBars(L, w, book)}</div>
        <div class="tiny muted" style="padding:0 16px 14px">每条请求自带的 credit 累加（客户端 jsonl / 网关 usage.credit）。两本账分色，柱高不做扣减。</div>
      </section>
      <div class="grid g2" style="margin-bottom:16px">
        ${book === "gateway" ? "" : ledgerCreditTable(L, "client")}
        ${book === "client" ? "" : ledgerCreditTable(L, "gateway")}
      </div>
      ${book === "all" ? ledgerCreditGap(L, totalOut, Math.max(0, totalOut - L.credits.byRequest)) : ""}
      <section class="card" style="margin-bottom:16px">
        <div class="card-head"><h3>每日积分收支</h3><div class="grow"></div><span class="sub">上 = 签到入账　下 = 对话消耗</span></div>
        <div class="card-pad">${divergingBars(daily, 180, `每日积分收支双向柱状图，${scopeName}，${rangeName}`, "入账", "消耗")}</div>
      </section>
      <div class="grid g2" style="margin-bottom:16px">
        <section class="card">
          <div class="card-head"><h3>积分余额变化</h3><div class="grow"></div><span class="sub">末值 = 当前合计</span></div>
          <div class="card-pad">${areaChart(bal, 170, `积分余额变化曲线，${scopeName}，${rangeName}`, { anchorZero: false })}</div>
        </section>
        <section class="card">
          <div class="card-head"><h3>积分到期分布</h3><div class="grow"></div><span class="sub">未来 30 天</span></div>
          <div class="card-pad">${exp.length
            ? barChart(e.expiry.map((x) => ({ label: "D+" + x.day, value: x.value })), 170, 5)
            : `<p class="tiny muted" style="margin:8px 0">未来 30 天内没有积分到期。</p>`}</div>
        </section>
      </div>
      ${u.credits.length ? `<div class="tbl-wrap"><table class="tbl">
      <thead><tr><th>时间</th><th>账号</th><th>变动</th><th>说明</th></tr></thead>
      <tbody>${u.credits.map((c) => `<tr>
        <td class="muted nowrap">${esc(c.when)}</td><td>${esc(c.account)}</td>
        <td class="num" style="color:${c.delta > 0 ? "var(--success)" : "var(--warning)"}">${c.delta > 0 ? "+" : ""}${c.delta}</td>
        <td>${esc(c.note)}</td></tr>`).join("")}</tbody></table></div>`
        : emptyBlock(ICON.spark, "暂无积分流水", "该作用域还没有积分变动记录。")}`;
  }

  return `<div class="page">
    <div class="page-head">
      <div><h1>用量</h1><p>${scopeLabel(state.scope)} · Token 与积分统计合并到一个工作台</p></div>
      <div class="grow"></div>
      <button class="btn" data-act="refresh">${ICON.refresh}刷新</button>
    </div>
    <div class="seg" style="margin-bottom:16px">${tabs.map(([v, l]) => `<button class="${tab === v ? "on" : ""}" data-act="usage-tab|${v}">${l}</button>`).join("")}</div>
    ${params}
    ${usageUnitNote()}
    ${body}
  </div>`;
}


/* 模型清单来源条（§3.17）：三级来源必须显式标注，非「实时」时给出原因 + 重试。
   绝不把「内置」伪装成「实时」—— 用户照着清单调用会扑空，是典型的静默错误。 */
const CATALOG_META = {
  live: { label: "实时", cls: "ok", hint: "本次从上游成功识别" },
  cached: { label: "已保存", cls: "warn", hint: "本次未拉到，使用上次成功的结果" },
  builtin: { label: "内置", cls: "bad", hint: "从未成功识别过，使用内置兜底清单" },
};

function catalogBar(cat) {
  const c = cat || { source: "builtin", fetchedAt: null, note: null };
  const m = CATALOG_META[c.source] || CATALOG_META.builtin;
  const scanning = state.gwScanning;
  return `<div class="cat-bar">
    <span class="badge ${m.cls}">${m.label}</span>
    <span class="tiny muted">${c.fetchedAt ? `上次识别：${esc(c.fetchedAt)}` : "尚未识别过"}</span>
    ${c.note ? `<span class="tiny cat-note">${esc(c.note)}</span>` : `<span class="tiny muted">${m.hint}</span>`}
    <div class="grow"></div>
    <span class="tiny muted">接入后自动识别，无需手填模型名</span>
    <button class="btn sm" data-act="gw-scan"${scanning ? " disabled" : ""}>${scanning ? "识别中…" : "重新识别"}</button>
  </div>`;
}

/* 接入说明（§3.18.3）：**协议 Tab × 工具 Tab**。
   只写能确认的客户端；未确认的一律给「通用参数 + 以其官方文档为准」——
   **不编造配置片段**（编错的配置比没有说明更糟，用户会以为网关坏了）。 */
const ACCESS_TOOLS = {
  openai: [["codex", "Codex"], ["opencode", "opencode"], ["generic", "其它 OpenAI 兼容工具"]],
  anthropic: [["claude-code", "Claude Code"], ["opencode", "opencode"], ["generic", "其它 Anthropic 兼容工具"]],
};

function accessSnippet(api, tool, g) {
  const base = g.baseUrl;
  if (tool === "claude-code") {
    return `# Claude Code（Anthropic 协议）
export ANTHROPIC_BASE_URL=${base}
export ANTHROPIC_AUTH_TOKEN=<你的 Key>
# 模型名不用填：会从 ${base}/v1/models 自动发现`;
  }
  if (tool === "codex") {
    return `# Codex（OpenAI 协议）—— 自定义 model_provider
base_url = "${base}/v1"
env_key  = "BUDDY_SWITCH_KEY"    # 环境变量名；值填你的 Key
# 其余字段以 Codex 官方文档为准`;
  }
  if (tool === "opencode") {
    return `# opencode —— provider 配置
baseURL = "${base}"
apiKey  = "<你的 Key>"
# 字段名以 opencode 官方文档为准`;
  }
  return api === "anthropic"
    ? `# 其它 Anthropic 兼容工具
Base URL : ${base}
API Key  : <你的 Key>        （认证头：x-api-key）
模型名    : 从 GET ${base}/v1/models 自动发现`
    : `# 其它 OpenAI 兼容工具
Base URL : ${base}
API Key  : <你的 Key>        （认证头：Authorization: Bearer）
模型名    : 从 GET ${base}/v1/models 自动发现`;
}

function quickAccessHtml(g) {
  const api = state.gwApi || "openai";
  const tools = ACCESS_TOOLS[api];
  const tool = tools.some(([id]) => id === state.gwTool) ? state.gwTool : tools[0][0];
  const snippet = accessSnippet(api, tool, g);
  /* 示例里用的模型从**已暴露**的模型里取 —— 别拿一个被禁用的模型当例子。 */
  const model = (g.models.find((m) => m.available && !m.disabled) || {}).name || "claude-sonnet-4.5";
  const curl = api === "anthropic"
    ? `curl ${g.baseUrl}/v1/messages \\
  -H "x-api-key: $BUDDY_SWITCH_KEY" \\
  -H "anthropic-version: 2023-06-01" \\
  -d '{"model":"${model}","max_tokens":256,"messages":[{"role":"user","content":"hi"}]}'`
    : `curl ${g.baseUrl}/v1/chat/completions \\
  -H "Authorization: Bearer $BUDDY_SWITCH_KEY" \\
  -d '{"model":"${model}","messages":[{"role":"user","content":"hi"}]}'`;
  return `<section class="card">
    <div class="card-head"><h3>接入说明</h3><div class="grow"></div>
      <div class="seg">
        <button class="${api === "openai" ? "on" : ""}" data-act="gw-api|openai">OpenAI 兼容</button>
        <button class="${api === "anthropic" ? "on" : ""}" data-act="gw-api|anthropic">Anthropic 兼容</button>
      </div>
    </div>
    <div class="card-pad">
      <div class="seg tool-seg">${tools.map(([id, label]) => `<button class="${tool === id ? "on" : ""}" data-act="gw-tool|${id}">${label}</button>`).join("")}</div>
      <pre class="mono" style="margin:12px 0 0;padding:12px;background:var(--card-2);border-radius:10px;overflow-x:auto">${esc(snippet)}</pre>
      <p class="tiny muted" style="margin:10px 2px 0">
        协议端点：<span class="mono">POST /v1/chat/completions</span>（OpenAI） ·
        <span class="mono">POST /v1/messages</span>（Anthropic）—— 两者<b>都已支持</b>，含流式。
      </p>
      <p class="tiny muted" style="margin:6px 2px 0">
        客户端会自动从 <span class="mono">${g.baseUrl}/v1/models</span> 读取模型清单，<b>不需要手填模型名</b>；
        若你的工具不支持自动发现，到「模型」页复制即可。
      </p>
      <p class="tiny muted" style="margin:12px 2px 6px">原始请求（调试用）：</p>
      <pre class="mono" style="margin:0;padding:12px;background:var(--card-2);border-radius:10px;overflow-x:auto">${esc(curl)}</pre>
    </div>
  </section>`;
}

/* ══════════════════════ 网关 ══════════════════════ */
/* ══════════════════════ 请求代理（§3.19 / P12）══════════════════════
   代理客户端自身的业务请求，由网关按请求选号 ⇒ **无缝切号**（不写文件、不重启客户端）。
   ⚠️ 两条已拍板的硬约束（D29）：**默认关** + **绝不劫持**。 */
function proxyPanelHtml() {
  if (!state.proxyOn) {
    return `<section class="card">
      <div class="card-head"><h3>请求代理</h3><div class="grow"></div><span class="badge">已关闭</span></div>
      <div class="card-pad">
        <p class="tiny muted" style="margin:0 0 4px">
          让客户端把请求交给本机网关，由网关<b>按请求选号</b> ⇒ 切换账号<b>无需重启客户端</b>。
          本仓现在的切换要改登录态文件 + 重开客户端，这正是它变「重」的根因。
        </p>
        <div class="srow">
          <div class="lab"><b>启用请求代理</b><span>默认关闭；开启后需在客户端配置代理或 base URL</span></div>
          <button class="switch" data-act="proxy-toggle" role="switch" aria-checked="false" aria-label="启用请求代理"></button>
        </div>
        <div class="note-warn">
          <b>开启后，被代理域名的流量会经过本机网关</b>（含账号身份）。
          网关<b>不落盘请求正文</b>，日志只记元数据；且只代理白名单域名。
        </div>
        <div class="note-ok">
          <b>绝不劫持</b>：不改 hosts、不做 DNS 劫持、不做透明代理 ——
          只接受客户端<b>主动</b>把请求交给网关。关掉即恢复，无残留。
        </div>
      </div>
    </section>`;
  }

  const rows = PROXY.domains.map((d) => `<tr>
    <td class="mono"><b>${esc(d.host)}</b></td><td>${esc(d.note)}</td><td><span class="badge ok">代理</span></td>
  </tr>`).join("");
  return `<section class="card">
    <div class="card-head"><h3>请求代理</h3><div class="grow"></div><span class="badge ok">运行中</span></div>
    <div class="card-pad">
      <div class="srow">
        <div class="lab"><b>启用请求代理</b><span>拦截方式：${esc(PROXY.modeLabel)} —— ${esc(PROXY.modeNote)}</span></div>
        <button class="switch on" data-act="proxy-toggle" role="switch" aria-checked="true" aria-label="关闭请求代理"></button>
      </div>
      <div class="kpi-row">
        <div><b>${PROXY.todayRequests}</b><span>今日代理请求</span></div>
        <div><b>${PROXY.switches}</b><span>今日换号</span></div>
        <div><b>0</b><span>落盘正文</span></div>
      </div>
      <h4 class="sub-h">代理范围（白名单）</h4>
      <div class="tbl-wrap"><table class="tbl">
        <thead><tr><th>域名</th><th>归属</th><th>处理</th></tr></thead>
        <tbody>${rows}
        <tr><td class="muted">其它全部域名</td><td class="muted">—</td><td><span class="badge">直连</span></td></tr>
        </tbody></table></div>
      <div class="note-ok"><b>绝不劫持</b>：不改 hosts、不做 DNS 劫持、不做透明代理。</div>
      <div class="row-end"><button class="btn ghost sm" data-act="proxy-restore">一键还原</button></div>
    </div>
  </section>`;
}

/* 当前作用域的网关配置。禁用/启用模型直接改这份数据（原型重启即恢复）。 */
function curGateway() { return GATEWAY[state.scope]; }

/* ─────────── Trae Max Mode（上下文上限）───────────
   上游没有「1M 模型」：Max Mode 是请求体里的布尔字段 `is_max_mode`。
   ★ 而且**上限不是统一的 1M**：每个模型在 Max Mode 下的上限不同（有的 1M，有的 256k，
   有的与默认相同）。所以清单必须**逐模型**声明上限，策略只负责「开/关」这一件事。 */
const maxModeOn = () => state.maxMode !== "off";

/* 把窗口数格式化成 200k / 1M；未知返回 null（调用方不要编造数字）。 */
function fmtWindow(value) {
  if (!value) return null;
  if (value >= 1_000_000) return `${Math.round(value / 100_000) / 10}M`;
  return `${Math.round(value / 1000)}k`;
}

/* 「上下文」单元格：开启时按目录里**这个模型自己的**上限声明；关闭时回到默认。
   上限不存在 / 与默认相同 / 模型不在目录里，都只显示默认值 —— 不虚报。 */
/* 能力两列（issue #65）：思考档位 / 积分倍率 —— 三平台同构，与 App 的
   `components/gateway/model-ability.tsx` 是同一套语义。

   ★ 档位按平台**原词表**显示，**不做归一映射**：WB 用 low/medium/high/xhigh/max，
   Trae 实测只有 light/high/extra_high，Qoder 是官方那套。把 xhigh 标成 extra_high
   会造出一个实际不存在的等价关系。
   ★ 空数组的成因三种，文案必须分开：
     - unknown（该程序位没下发）—— TraeWork 实测 22 条只有 1 条带档位，
       写成「都不支持思考」就是撒谎；
     - unsupported（明确不支持选档）；
     - undeclared（上游没声明、内置表也没有）。
   ★ 倍率是**倍数**不是金额：`×0.79` = 基准价的 0.79 倍；`0` 显示「免费」。 */
function effortCell(m) {
  const list = Array.isArray(m.efforts) ? m.efforts : [];
  if (!list.length) {
    const platform = curScope().platform;
    const why = platform === "trae"
      ? "该程序位的清单未下发思考档位信息"
      : platform === "qoder"
        ? "该模型不支持选档"
        : "上游未声明档位，内置档位表也没有对应条目";
    return `<span class="tiny muted" title="${esc(why)}">—</span>`;
  }
  return list
    .map((effort) => (effort === m.defaultEffort
      ? `<b class="mono" title="默认档：${esc(effort)}">${esc(effort)}</b>`
      : `<span class="mono muted">${esc(effort)}</span>`))
    .join(`<span class="tiny muted"> · </span>`);
}

function creditsCell(m) {
  const rate = typeof m.credits === "number" ? m.credits : null;
  if (rate === null) {
    return `<span class="tiny muted" title="上游未提供积分倍率">—</span>`;
  }
  if (rate === 0) return `<span class="badge ok">免费</span>`;
  return `<span class="mono muted" title="倍率：按基准价的多少倍计费，不是金额">×${rate}</span>`;
}

function contextCell(model) {
  const def = fmtWindow(model.context) ?? "未知";
  // WB / Qoder：按「上限 / 默认」开关选；Trae：按 Max Mode 开关选。
  if (curScope().platform !== "trae") {
    const chosen = state.maxContext ? (model.maxWindow ?? model.context) : model.context;
    if (!chosen) return `<span class="tiny muted">—</span>`;
    const note = chosen > (model.context ?? 0) ? ` <span class="tiny muted">默认 ${def}</span>` : "";
    return `<span class="badge ${chosen > (model.context ?? 0) ? "ok" : ""}">${fmtWindow(chosen)}</span>${note}`;
  }
  if (!maxModeOn()) return `<span class="tiny muted">${def}</span>`;

  const max = model.maxWindow;
  if (!max) return `<span class="tiny muted">${def}</span> <span class="tiny muted">无上限数据</span>`;
  if (max > (model.context ?? 0)) {
    return `<span class="badge ok">${fmtWindow(max)}</span> <span class="tiny muted">默认 ${def}</span>`;
  }
  return `<span class="badge">${fmtWindow(max)}</span> <span class="tiny muted">已是上限</span>`;
}

/* ══════════════════════ 模型降级链（P13）══════════════════════
   主模型在上游**明确失败**时，按序改用备选模型重发一次。

   ## 为什么它是「模型」分区里的一张卡，而不是第 7 个分区
   新增分区要同时改 `GW_SECTIONS`、三个网关页的接线、以及
   `scripts/check-scope-registry.cjs` 的断言 —— 四处联动、漏一处 build 就红。
   而「降级链」与「模型清单」本来就是同一组东西：清单说有哪些模型，
   降级链说它们挂了怎么办。放一起，用户能看着清单直接配。

   ## 状态点为什么是**派生**的，不是写死的
   `fbStateOf` 从 `modelGate` / `pool[].modelCool` / `disabled` / `available` 现算，
   与账号池那张表读同一份数据。写死的绿点会在闸门暂停时仍然亮着 ——
   那比不显示更糟：用户以为有保护，实际降级到一个同样不可用的模型。
   这也遵守原型的一条老纪律：**卡片里不手写任何数字或状态**。

   ## 三条不能破的边界
   ① `triggers` 是**白名单**：参数错 / 内容审核 / 402 / Key 配额 永不在表里；
   ② 已开始向客户端输出的流**不回退**（物理限制，不是策略）；
   ③ 备选只在本作用域内选 —— 跨作用域是统一网关命名空间的职责。 */

/** 可勾选的触发条件（顺序即展示顺序：先「默认开」后「需谨慎」）。 */
const FB_TRIGGERS = [
  ["gate", "模型闸门暂停", "该模型近期在多个账号上失败、已被网关整体暂停。零成本直接跳下一跳。"],
  ["rate", "模型级限流（6004）", "上游明确表示是这个模型被限，换号无用。"],
  ["blocked", "模型被封禁（11102）", "上游对该模型返回封禁；短时间不会恢复。"],
  ["server", "上游 5xx", "服务端故障。开启后故障期间流量会涌向备选，可能把备选也打挂。"],
  ["timeout", "请求超时", "超过 600s 未响应。开启后长任务可能被重复计费。"],
];

/** **固定不降级**的四类。放在抽屉里显式列出 —— 让用户看见「什么不会降级」比让他猜更重要。 */
const FB_NEVER = [
  ["参数错误 4xx", "换模型救不了，只会把同一个错误翻译成更陌生的模型名"],
  ["内容审核拒绝", "换模型等于换一套审核尺度 —— 效果上就是帮调用方绕过审核"],
  ["402 余额不足", "账号额度问题，换模型同样 402"],
  ["Key 配额用尽", "按 Key 计量，与模型无关"],
];

const FB_TRIGGER_LABEL = { gate: "闸门", rate: "6004", blocked: "11102", server: "5xx", timeout: "超时" };

/** 基线触发条件（默认全开）。卡片上**只标注超出基线的部分** ——
    把这三项也画成 tag，每行右侧会堆满同样的三个词，反而看不出「这条链额外开了 5xx」。 */
const FB_BASELINE = ["gate", "rate", "blocked"];

/** 模型在某作用域内的**实时**状态（派生，不存）。 */
function fbStateOf(g, name) {
  const m = (g.models || []).find((x) => x.name === name);
  if (!m) return { kind: "unknown", label: "不在清单里" };
  if (m.disabled) return { kind: "disabled", label: "已禁用" };
  if (!m.available) return { kind: "unavailable", label: "上游不可用" };
  const gate = g.modelGate;
  if (gate && gate.model === name && gate.phase === "paused")
    return { kind: "gated", label: `闸门暂停 · 剩 ${gate.remain}s`, remain: gate.remain, accounts: gate.accounts };
  const cool = (g.pool || []).flatMap((a) => a.modelCool || []).find((c) => c.model === name);
  if (cool) return { kind: "cooling", label: `账号冷却 · 剩 ${cool.remain}s` };
  return { kind: "ok", label: "可用" };
}

/** 状态 → 圆点档位。`gated`/`cooling` 是**黄**（暂时不可用），`disabled`/`unavailable` 是**灰**。 */
function fbDotCls(kind) {
  if (kind === "ok") return "ok";
  if (kind === "gated" || kind === "cooling") return "warn";
  return "off";
}

/** 目标模型**接不住**主模型请求的哪一项能力。返回 `null` = 无冲突。 */
function fbCapWarn(g, from, target) {
  const a = (g.models || []).find((x) => x.name === from);
  const b = (g.models || []).find((x) => x.name === target);
  if (!a || !b) return null;
  const CN = { tools: "工具调用", vision: "图片输入", json: "结构化输出" };
  const lost = (a.caps || []).filter((c) => !(b.caps || []).includes(c));
  return lost.length ? lost.map((c) => CN[c] || c).join(" / ") : null;
}

/** 一条链的诊断（可以有**多条**：闸门中 + 能力不匹配同时成立是常见情形）。 */
function fbDiags(g, chain) {
  const out = [];
  chain.targets.forEach((t, i) => {
    const st = fbStateOf(g, t);
    if (st.kind === "gated")
      /* 不写 `（${st.label}）`：label 本身已含「闸门暂停」，会变成「正在闸门暂停中（闸门暂停 · 剩 42s）」。 */
      out.push(["warn", `第 ${i + 1} 跳 <b>${esc(t)}</b> 正在闸门暂停中（${st.accounts} 个账号先后失败，剩 ${st.remain}s）。期间该链会直接跳到下一跳；若都不行，返回原始错误，不会无限等待。`]);
    else if (st.kind === "cooling")
      out.push(["warn", `第 ${i + 1} 跳 <b>${esc(t)}</b> 有账号在冷却（${st.label}），仍可能命中其它健康账号。`]);
    else if (st.kind === "disabled" || st.kind === "unavailable")
      out.push(["warn", `第 ${i + 1} 跳 <b>${esc(t)}</b> ${st.kind === "disabled" ? "已被禁用" : "上游不可用"}，该跳会被跳过。`]);
    const cap = fbCapWarn(g, chain.from, t);
    if (cap)
      out.push(["warn", `<b>${esc(t)}</b> 不支持${cap}，而主模型支持。带这类内容的请求<b>不会</b>降级到它 —— 网关会跳过这一跳继续下一个，而不是发出一个必然失败的请求。`]);
  });
  return out;
}

/** 降级链卡片（模型分区，位于上下文策略卡与清单来源条之间）。 */
function fallbackCard(g) {
  const fb = g.fallback || { enabled: false, chains: [], events: [] };
  const on = fb.enabled && fb.chains.some((c) => c.enabled);
  const active = fb.chains.filter((c) => c.enabled).length;

  const badge = !fb.chains.length ? `<span class="badge">未配置</span>`
    : fb.enabled ? `<span class="badge ok">已启用 · ${active} 条</span>`
    : `<span class="badge">已关闭</span>`;

  const head = `<div class="card-head">
    <h3>模型降级链</h3>${badge}
    <div class="grow"></div>
    <span class="tiny muted">同作用域 · 最多 2 跳</span>
    <button class="btn sm ghost" data-act="fb-events">${state.fbEvents ? "收起流水" : "降级流水"}</button>
    <button class="btn sm ghost" data-act="fb-toggle-open" aria-expanded="${state.fbOpen}">${state.fbOpen ? "收起" : "展开"}</button>
  </div>`;

  /* 恒定明示：这两句必须一直在，不能塞进 tooltip ——
     「会不会偷偷换模型」是这个功能最需要被回答的疑问。 */
  const notice = `<div style="padding:12px 16px 0">
    <p class="tiny muted" style="margin:0;line-height:1.7">
      仅在上游<b>明确失败</b>时触发。已开始向客户端输出的流<b>不会回退</b>，也不会把失败改写成成功 ——
      客户端可通过响应头 <span class="mono">X-Buddy-Fallback-To</span> 得知实际使用的模型。
    </p>
  </div>`;

  const bar = `<div class="row" style="gap:10px;padding:12px 16px;border-bottom:1px dashed var(--border)">
    <button class="switch${fb.enabled ? " on" : ""}" data-act="fb-toggle" aria-label="启用降级"></button>
    <div class="lab" style="flex:1;min-width:0">
      <b style="display:block;font-size:12.5px;font-weight:550">启用降级</b>
      <span class="tiny muted">关掉后配置保留，但一次都不触发</span>
    </div>
    <button class="btn sm" data-act="fb-new">${ICON.plus}新建降级链</button>
  </div>`;

  const rows = fb.chains.map((c) => {
    const src = fbStateOf(g, c.from);
    const targets = c.targets.map((t, i) => {
      const st = fbStateOf(g, t);
      return `${i ? `<span class="fb-sep">›</span>` : ""}
        <span class="fb-model" title="${esc(st.label)}"><i class="fb-dot ${fbDotCls(st.kind)}"></i><span class="nm">${esc(t)}</span></span>`;
    }).join("");
    const extra = c.triggers.filter((k) => !FB_BASELINE.includes(k));
    const tags = extra.map((k) => `<span class="fb-tag">+${FB_TRIGGER_LABEL[k] || esc(k)}</span>`).join("");
    const tagTitle = `触发条件：${c.triggers.map((k) => FB_TRIGGER_LABEL[k] || k).join(" / ")}`;
    const diags = fbDiags(g, c).map(([cls, text]) =>
      `<div class="fb-diag ${cls}">${ICON.warn}<span>${text}</span></div>`).join("");
    return `<div class="fb-chain${c.enabled ? "" : " is-off"}">
      <span class="fb-model src" title="${esc(src.label)}"><i class="fb-dot ${fbDotCls(src.kind)}"></i><span class="nm">${esc(c.from)}</span></span>
      <span class="fb-arrow">→</span>
      <div class="fb-targets">${targets}${c.targets.length < 2
        ? `<button class="fb-add" data-act="fb-edit|${esc(c.from)}">+ 备选</button>` : ""}</div>
      <div class="fb-side">
        ${c.enabled ? `<div class="fb-tags" title="${esc(tagTitle)}">${tags}</div>` : `<span class="badge">已停用</span>`}
        <button class="btn ghost xs" data-act="fb-chain-toggle|${esc(c.from)}" title="${c.enabled ? "停用这条链" : "启用这条链"}">
          ${c.enabled ? "停用" : "启用"}</button>
        <button class="btn ghost xs" data-act="fb-edit|${esc(c.from)}" title="编辑">${ICON.more}</button>
      </div>
      ${diags}
    </div>`;
  }).join("");

  const empty = `<div class="empty" style="padding:34px 20px 36px">
    <div class="ico">${ICON.arrowRight}</div>
    <b>还没有降级链</b>
    <p>当某个模型在上游明确失败（整体限流、被封禁、5xx）时，网关可以自动改用你指定的备用模型重发一次，
       而不是把错误直接抛给客户端。默认关闭，配置后才生效。</p>
    <button class="btn primary" data-act="fb-new">${ICON.plus}新建降级链</button>
  </div>`;

  const events = state.fbEvents ? fbEventsHtml(fb) : "";

  /* 折叠只收配置区：标题 / 徽标 / 恒定明示留在卡头 ——「会不会偷偷换模型」是这张卡的
     身份，不能随配置一起折掉（与「限流探测」卡同口径）。 */
  const body = state.fbOpen ? `${bar}
    ${fb.chains.length ? `<div class="fb-list">${rows}</div>
      <p class="tiny muted" style="margin:0;padding:10px 16px 12px;line-height:1.7">
        状态点读的是<b>实时</b>闸门与冷却（与账号池同源），不是配置快照。降级成功后主模型的闸门<b>不解除</b> ——
        它确实失败了；闸门到期后请求自然回到主模型，无需「回切」开关。
      </p>` : empty}
    ${events}` : "";

  return `<section class="card" style="margin-bottom:16px">
    ${head}${notice}${body}
  </section>`;
}

/** 降级流水（最近 N 条）。**不做任何比率** —— 请求日志是环形缓冲，按窗口聚合必错。 */
function fbEventsHtml(fb) {
  const rows = (fb.events || []).map((e) => {
    const path = e.path.length
      ? `<span class="muted">${esc(e.from)}</span> → <b>${e.path.map(esc).join("</b> → <b>")}</b>`
      : `<span class="muted">${esc(e.from)}</span> <span class="muted">→ —</span>`;
    const res = e.result === "degraded" ? `<span class="badge ok">已降级</span>`
      : e.result === "failed" ? `<span class="badge bad">备选也失败</span>`
      : `<span class="badge">按规则不降级</span>`;
    return `<tr>
      <td class="mono muted nowrap">${esc(e.time)}</td>
      <td class="mono">${path}</td>
      <td><span class="badge ${e.result === "blocked" ? "" : "warn"}">${esc(e.reasonText)}</span></td>
      <td class="tiny muted">${esc(e.account)}</td>
      <td class="num">${(e.ms / 1000).toFixed(1)}s</td>
      <td>${res}</td>
    </tr>`;
  }).join("");
  return `<div style="border-top:1px solid var(--border)">
    <div class="tbl-wrap"><table class="tbl">
      <thead><tr><th>时间</th><th>实际路径</th><th>触发原因</th><th>账号</th><th>耗时</th><th>结果</th></tr></thead>
      <tbody>${rows}</tbody></table></div>
    <p class="tiny muted" style="margin:0;padding:10px 16px 12px;line-height:1.7">
      只有最近 <b>${(fb.events || []).length}</b> 条，且<b>不参与任何统计口径</b>：请求日志是环形缓冲（默认 200 条），
      繁忙时只覆盖十几分钟。需要「近 7 天降级率」时必须从账本另开一个维度，不能拿这张表算。
    </p>
  </div>`;
}

/* ── 编辑抽屉 ──
   用抽屉而不是弹窗：原型里「改一份带多组的配置」一律走右侧抽屉（Key 权限、CLI 接入同款），
   弹窗只留给「确认一个动作」。这里要选模型、排顺序、勾条件、看预演，属前者。 */
function fbDrawerHtml(g) {
  const d = state.fbDraft;
  /* 按名字去重：同一模型在清单里可能有「国内版 / 国际版」两条记录（跨区目录），
     下拉里出现两个一模一样的选项会让人以为是两回事。 */
  const pool = [...new Map((g.models || [])
    .filter((m) => !m.disabled && m.available)
    .map((m) => [m.name, m])).values()];
  const opt = (sel, withEmpty) => `${withEmpty ? `<option value="">选择模型…</option>` : ""}${pool
    .map((m) => `<option value="${esc(m.name)}"${m.name === sel ? " selected" : ""}>${esc(m.name)}</option>`).join("")}`;

  const fromPart = `<div class="dsec">
    <h4>主模型</h4>
    ${d.isNew
      ? `<div class="fb-slot"><select class="inp" data-fb-from>${opt(d.from, true)}</select></div>
         <p class="tiny muted" style="margin:0">一条链只对应一个主模型；同一主模型不允许配置两条链。</p>`
      : `<div class="fb-slot"><select class="inp" disabled><option>${esc(d.from)}</option></select></div>
         <p class="tiny muted" style="margin:0">主模型不可改。要换主模型请删掉这条链重配 —— 改 from 等于换了一条链。</p>`}
  </div>`;

  const targetPart = `<div class="dsec">
    <h4>备选模型（按顺序尝试）</h4>
    ${[0, 1].map((i) => `<div class="fb-slot">
      <span class="i">${i + 1}</span>
      <select class="inp" data-fb-slot="${i}">${opt(d.targets[i] || "", true)}</select>
      <button class="btn xs" data-act="fb-move|${i}|up"${i === 0 ? " disabled" : ""} title="上移">↑</button>
      <button class="btn xs" data-act="fb-move|${i}|down"${i === 1 ? " disabled" : ""} title="下移">↓</button>
    </div>`).join("")}
    <p class="tiny muted" style="margin:0">最多 2 个（含主模型共 3 跳）。已禁用 / 上游不可用的模型不会出现在这里。</p>
  </div>`;

  const triggerPart = `<div class="dsec">
    <h4>触发条件</h4>
    ${FB_TRIGGERS.map(([k, title, desc]) => {
      const on = d.triggers.includes(k);
      return `<button class="opt${on ? " on" : ""}" data-act="fb-trigger|${k}">
        <span class="ico">${ICON.check}</span>
        <span class="t"><b>${title}</b><span>${desc}</span></span>
        <span class="badge ${on ? "ok" : ""}">${on ? "开" : "关"}</span>
      </button>`;
    }).join("")}
    <div class="opt is-off" style="cursor:default">
      <span class="ico">${ICON.shield}</span>
      <span class="t"><b>固定不降级</b><span>${FB_NEVER
        /* 用 <span> 而不是 <b>：`.opt .t b` 是 `display:block`，四项加粗会各占一行、竖排成列表。 */
        .map(([t, why]) => `<span style="color:var(--foreground)">${t}</span>：${why}`).join("；")}。</span></span>
    </div>
  </div>`;

  return fromPart + targetPart + triggerPart + fbSimHtml(g);
}

/** 模拟路径：**纵向时序**。560px 抽屉里横向箭头链必然折行，折完就看不出顺序了。 */
function fbSimHtml(g) {
  const d = state.fbDraft;
  if (!d.from) return `<div class="fb-sim"><div class="h">模拟路径</div>
    <p class="tiny muted" style="margin:6px 0 0">先选主模型。</p></div>`;
  const steps = [[d.from, "主模型", fbStateOf(g, d.from)]];
  d.targets.filter(Boolean).forEach((t, i) => steps.push([t, `备选 ${i + 1}`, fbStateOf(g, t)]));

  const html = steps.map(([name, role, st], i) => {
    /* 每一跳会怎么走：主模型本身不看状态（它总是先试），备选看状态决定「跳过 / 会用」。 */
    let cls = "", txt = "可用 → 会用";
    if (i > 0) {
      if (st.kind === "gated") { cls = "warn"; txt = "仍在暂停 → 跳过，不发请求"; }
      else if (st.kind === "cooling") { cls = "warn"; txt = "部分账号冷却 → 仍会试"; }
      else if (st.kind === "disabled" || st.kind === "unavailable") { cls = "warn"; txt = "不可用 → 跳过"; }
      else { cls = "ok"; txt = "可用 → 本次会用它"; }
    } else {
      cls = "warn"; txt = st.kind === "ok" ? "先试它" : `${st.label}`;
    }
    return `<div class="fb-step"><span class="n">${i + 1}</span><span class="m">${esc(name)}</span>
      <span class="r">${role}</span><span class="s ${cls}">${esc(txt)}</span></div>`;
  }).join("");

  const capWarn = d.targets.filter(Boolean)
    .map((t) => [t, fbCapWarn(g, d.from, t)]).filter(([, w]) => w);
  return `<div class="fb-sim">
    <div class="h">模拟路径 · 按当前闸门与冷却预演</div>
    ${html}
    <p class="tiny muted" style="margin:6px 0 0;line-height:1.6">
      ${capWarn.length
        ? `${capWarn.map(([t, w]) => `<b>${esc(t)}</b> 缺${w}`).join("、")}：带这类内容的请求会跳过该跳。`
        : "若所有跳都不可用，返回的是<b>原始错误</b>，不会无限等待，也不会把失败改写成成功。"}
    </p>
  </div>`;
}

/** 打开编辑抽屉。`from` 为空 = 新建。 */
function openFbDrawer(from) {
  const g = GATEWAY[state.scope];
  const fb = g.fallback || (g.fallback = { enabled: true, chains: [], events: [] });
  const exist = from ? fb.chains.find((c) => c.from === from) : null;
  /* ★ 已有草稿且编辑的是同一条链 ⇒ **保留草稿**。切触发条件 / 换备选都要重开抽屉来刷新
     画面（保存按钮可用态、模拟路径都由 draft 派生），若每次都从配置重建，
     用户刚勾上的条件会被立刻冲掉 —— 这是「点了没反应」的经典成因。 */
  const same = state.fbDraft && (state.fbDraft.isNew ? !from : state.fbDraft.from === from);
  if (!same) {
    state.fbDraft = exist
      ? { from: exist.from, targets: [...exist.targets], triggers: [...exist.triggers], isNew: false }
      : { from: "", targets: [], triggers: ["gate", "rate", "blocked"], isNew: true };
  }
  state.drawer = { kind: "fallback", from: from || null };
  const canSave = Boolean(state.fbDraft.from);
  openDrawer(fbDrawerHtml(g), exist ? `编辑降级链 · ${exist.from}` : "新建降级链",
    `<button class="btn ghost grow0" data-act="drawer-cancel">取消</button>
     <button class="btn primary grow0" data-act="fb-save"${canSave ? "" : " disabled"}>保存</button>`);
}

/* WorkBuddy / Qoder 的只读说明：没有请求级 Max Mode，清单直接按目录声明上限。 */
function contextFixedCard() {
  const on = state.maxContext;
  return `<section class="card">
    <div style="display:flex;align-items:center;gap:18px;padding:14px 16px">
      <div style="flex:1;min-width:0">
        <b style="display:block;font-size:12.5px;font-weight:550">上下文上限（默认使用上限）</b>
        <div class="tiny muted" style="margin-top:3px;line-height:1.55">
          上游给「默认档 / 上限档」两个窗口（如 300k 默认、1M 上限）。开启 ⇒ 清单声明<b>上限</b>；
          关闭 ⇒ 声明默认档。数字来自官方目录。
        </div>
      </div>
      <div class="seg" role="group" aria-label="上下文上限">
        <button class="${on ? "on" : ""}" data-act="max-context|1">上限</button>
        <button class="${on ? "" : "on"}" data-act="max-context|0">默认</button>
      </div>
    </div>
  </section>`;
}

/* Max Mode 策略条（只在 Trae 平台出现）：开关即时反映到下方清单的「上下文」列。 */
function maxModePolicyCard() {
  const on = maxModeOn();
  return `<section class="card">
    <div style="display:flex;align-items:center;gap:18px;padding:14px 16px">
      <div style="flex:1;min-width:0">
        <b style="display:block;font-size:12.5px;font-weight:550">Max Mode（按各模型上限）</b>
        <div class="tiny muted" style="margin-top:3px;line-height:1.55">
          开启后对支持 Max Mode 的模型注入 <span class="mono">is_max_mode</span>，清单按<b>每个模型自己的上限</b>声明
          —— 不是统一的 1M（例如 <span class="mono">glm-5.3</span> 1M、<span class="mono">mimo-v2.6-pro</span> 981504、
          <span class="mono">Doubao-Seed-2.1-Turbo</span> 与默认相同）。数字来自<b>官方模型目录</b>，不是写死的常量。
        </div>
      </div>
      <div style="display:flex;align-items:center;gap:10px;flex-shrink:0">
        <span class="badge ok" title="目录缓存 24h 后自动刷新">目录 · 实时</span>
        <div class="seg" role="group" aria-label="Trae Max Mode">
          <button class="${on ? "on" : ""}" data-act="max-mode|always">开启</button>
          <button class="${on ? "" : "on"}" data-act="max-mode|off">关闭</button>
        </div>
      </div>
    </div>
  </section>`;
}

/* ─────────── 限额护栏（Qoder 网关 · 账号池分区顶部）───────────
 * 与 App 的 `QoderQuotaGuard` 同一张卡：四个阈值输入 + 逐账号今日用量与拦截原因。
 *
 * 三条要在这个原型里**看得见**的产品纪律：
 *   1. `0` = 关闭该条（默认全关）—— 国际版作用域就是这一档，用来对照；
 *   2. 未知一律放行 —— 所以文案写「余额未知时不拦」，而不是「精确到 token」；
 *   3. 拦下必须给原因 —— 徽标 title 就是后端那句 `blockedReason`。
 *
 * `quota` 缺席（WorkBuddy / Trae）⇒ 卡片不渲染：这三个平台没有这套护栏，
 * 画一个空壳等于告诉用户「有这个功能但坏了」。
 */
const QUOTA_BLOCK_LABEL = {
  parked: "余额耗尽停放",
  reserve: "触到余额地板",
  daily_tokens: "当日 token 已满",
  daily_credits: "当日 credit 已满",
  model_tokens: "模型额度已满",
};

function quotaCardHtml(g) {
  const q = g.quota;
  if (!q) return "";
  const L = q.limits;
  const blocked = q.accounts.filter((a) => a.blocked).length;
  const field = (key, label, value, hint) => `<label class="quota-field">
      <span>${label}</span>
      <input class="inp" type="text" inputmode="numeric" data-quota="${key}" value="${esc(value)}" aria-label="${label}">
      <em>${hint}</em>
    </label>`;
  const rows = q.accounts.map((a) => {
    const models = a.perModel && a.perModel.length
      ? a.perModel.slice(0, 3).map((m) => `${esc(m.model)} ${fmt(m.tokens)}`).join(" · ")
      : "今日暂无网关用量";
    const tail = [
      a.credits ? `已用 ${fmtQty(a.credits)} credit` : "",
      a.creditsRemaining === null || a.creditsRemaining === undefined ? "" : `余额 ${fmt(a.creditsRemaining)}`,
    ].filter(Boolean).join(" · ");
    const badge = a.blocked
      ? `<span class="badge ${a.blocked === "parked" ? "bad" : "warn"}" title="${esc(a.blockedReason || "")}">${QUOTA_BLOCK_LABEL[a.blocked] || "已拦下"}</span>`
      : `<span class="badge ok">可用</span>`;
    return `<div class="quota-row">
        <div class="quota-who"><b>${esc(a.name)}</b><span>${models}${tail ? " · " + tail : ""}</span></div>
        <div class="quota-right"><span class="quota-num">${fmt(a.tokens)}<span>token</span></span>${badge}</div>
      </div>`;
  }).join("");
  return `<section class="card" data-quota-card style="margin-bottom:14px">
    <div class="card-head">
      <div><h3>限额护栏</h3><div class="sub">达到阈值即暂停使用该账号（0 = 关闭该条；未知一律放行）</div></div>
      <div class="grow"></div>
      <button class="btn sm" data-act="quota-refresh">刷新</button>
    </div>
    <div class="card-pad" style="padding-bottom:12px">
      <div class="quota-grid">
        ${field("reserve", "余额地板（credits）", L.reserveCredits, "剩余 ≤ 该值即停；余额未知时不拦")}
        ${field("daily", "当日 token 上限", L.dailyTokenLimit, "单账号今天经网关转发的 token 总量")}
        ${field("credit", "当日 credit 上限", L.dailyCreditLimit, "单账号今天消耗的 credits（可填小数）")}
        ${field("model", "单模型当日 token", L.modelDailyTokenLimit, "只限该模型，不连坐同账号的其它模型")}
      </div>
    </div>
    <div class="quota-foot">
      <p class="tiny muted">${L.reserveCredits || L.dailyTokenLimit || L.dailyCreditLimit || L.modelDailyTokenLimit
        ? "计数来自网关自己的记账；每天 10:00（UTC+8）重置"
        : "四条都是 0 ⇒ 护栏未启用，不会拦任何请求"}</p>
      <button class="btn sm" data-act="quota-save">保存</button>
    </div>
    <div class="quota-rows">
      <div class="quota-rows-head"><span>今日（${esc(q.date)}）· ${q.accounts.length} 个账号</span>
        <span>${blocked > 0 ? `${blocked} 个已被拦下` : "当前没有账号被拦"}</span></div>
      ${rows}
    </div>
  </section>`;
}

const UNI_NS = [
  { id: "wb-cn",           plat: "WorkBuddy", program: "桌面端",         client: "WorkBuddy",    fn: "—",              tier: "core" },
  { id: "wb-global",       plat: "WorkBuddy", program: "桌面端",         client: "WorkBuddy AI", fn: "—",              tier: "core" },
  { id: "trae-cn",         plat: "Trae",      program: "Trae（合并版）", client: "Trae CN",      fn: "chat_v3",        tier: "core" },
  { id: "trae-global",     plat: "Trae",      program: "Trae（合并版）", client: "Trae",         fn: "chat_v3",        tier: "core" },
  { id: "traework-cn",     plat: "Trae",      program: "TraeWork",       client: "TraeWork CN",  fn: "solo_work_lite", tier: "extra" },
  { id: "traework-global", plat: "Trae",      program: "TraeWork",       client: "TraeWork",     fn: "solo_work_lite", tier: "extra" },
  { id: "traecode-cn",     plat: "Trae",      program: "TraeCode",       client: "TraeCode CN",  fn: "chat_v3",        tier: "extra" },
  { id: "traecode-global", plat: "Trae",      program: "TraeCode",       client: "TraeCode",     fn: "chat_v3",        tier: "extra" },
  /* ★ Qoder 是**派生层**（平台 × 区域），不是扩展层 —— 真实实现里由 `Scope::all()`
     自动生成，所以「新增平台」只加声明、命名空间自动出现。 */
  { id: "qoder-cn",       plat: "Qoder",     program: "Qoder 桌面版",   client: "Qoder CN",     fn: "—",              tier: "core" },
  { id: "qoder-global",   plat: "Qoder",     program: "Qoder 桌面版",   client: "Qoder",        fn: "—",              tier: "core" },
];

/* 逐命名空间的清单来源。★ 非「实时」必须带原因 —— 一个总徽标糊过去不允许。 */
const UNI_CATALOG = {
  "wb-cn":           { source: "live",    fetchedAt: "刚刚",     count: 16, models: ["auto", "hy4-preview", "hy3", "hy3-x", "deepseek-v4.1-flash", "glm-5.3", "glm-5.3-flash", "glm-5.2"] },
  "wb-global":       { source: "cached",  fetchedAt: "3 小时前", count: 20, note: "展示的是上次成功识别的缓存目录（本次未能连上上游）", models: ["default-model", "fast-model", "balanced-model", "deepseek-v4.1-flash", "gpt-5.6-sol", "glm-5.3"] },
  "trae-cn":         { source: "live",    fetchedAt: "刚刚",     count: 19, models: ["deepseek-v4.1-flash", "Doubao-Seed-2.1-Pro", "glm-5.3", "glm-5.3-flash", "kimi-k3", "minimax-m3", "qwen3.8-max"] },
  "trae-global":     { source: "live",    fetchedAt: "刚刚",     count: 18, models: ["deepseek-v4.1-flash", "glm-5.3", "kimi-k3", "qwen3.8-flash"] },
  "traework-cn":     { source: "builtin", fetchedAt: null,       count: 26, note: "客户端未拉取过模型清单（Trae 需至少启动过一次），展示的是静态兜底清单", models: ["deepseek-v4.1-flash", "glm-5.3", "doubao-seed-2.1-pro"] },
  "traework-global": { source: "builtin", fetchedAt: null,       count: 26, note: "客户端未拉取过模型清单（Trae 需至少启动过一次），展示的是静态兜底清单", models: ["deepseek-v4.1-flash", "glm-5.3"] },
  "traecode-cn":     { source: "cached",  fetchedAt: "昨天",     count: 19, note: "展示的是上次成功识别的缓存目录（本次未能连上上游）", models: ["deepseek-v4.1-flash", "glm-5.3", "kimi-k3"] },
  "traecode-global": { source: "builtin", fetchedAt: null,       count: 18, note: "客户端未拉取过模型清单（Trae 需至少启动过一次），展示的是静态兜底清单", models: ["deepseek-v4.1-flash"] },
  "qoder-cn":       { source: "live",    fetchedAt: "刚刚",     count: 14, models: ["Qwen3.8-Max", "GLM-5.1", "Kimi-K3", "MiniMax-M3", "Qwen3.8-Flash"] },
  "qoder-global":   { source: "live",    fetchedAt: "刚刚",     count: 17, models: ["Qwen3.8-Max", "Ultimate", "DeepSeek-V4-Pro", "Performance", "Efficient"] },
};

/* ── 命名空间 → 上游账号池（★ 本次新增）──
   ★ 这是「不知道它的账号池」的直接修复：路由**本来就是按池分派的**
     （真实实现 = `gateway_namespace::relay_target_of`），但界面上一个池的数字都没有。
   ★ 计数**从 `GATEWAY[pool].pool` 逐条数出来**，绝不另写一套数字 ——
     「同一个量显示成两个数」就是图在撒谎（本仓演示数据红线）。
   四条扩展程序线（TraeWork / TraeCode）复用 Trae 的两个池。 */
const UNI_POOL_TARGET = {
  "wb-cn": "wb-cn", "wb-global": "wb-global",
  "trae-cn": "trae-cn", "trae-global": "trae-global",
  "traework-cn": "trae-cn", "traework-global": "trae-global",
  "traecode-cn": "trae-cn", "traecode-global": "trae-global",
  "qoder-cn": "qoder-cn", "qoder-global": "qoder-global",
};

/* 该命名空间背后的池健康。原型池条目：`state` = 互斥五态（可用 / 冷却 / 禁用 / 零积分 / 已排除），
   `modelCool` / `inFlight` = 正交标记（真实实现同形，见 `pool::status_list`）。
   ★ 「已排除」是**用户显式意图**，必须从「可用」里扣掉 —— 否则摘要条说「4 可用」，
     而实际只有 3 个能被选中，数字与事实不符（本仓演示数据红线）。 */
function uniPoolOf(nsId) {
  const target = UNI_POOL_TARGET[nsId] || nsId;
  const pool = (GATEWAY[target] || {}).pool || [];
  const excluded = pool.filter((x) => x.excluded).length;
  const count = (s) => pool.filter((x) => !x.excluded && x.state === s).length;
  return { target, total: pool.length, available: count("可用"), low: pool.filter((x) => x.low && !x.excluded).length, excluded };
}

/* 摘要条的池数字：按**已启用命名空间**聚合，同一个池被多条命名空间引用只算一次。 */
function uniPoolTotals() {
  const seen = new Set();
  let available = 0, total = 0;
  UNI_NS.filter((x) => UNI.namespaces.has(x.id)).forEach((x) => {
    const p = uniPoolOf(x.id);
    if (seen.has(p.target)) return;
    seen.add(p.target);
    available += p.available; total += p.total;
  });
  return { available, total };
}

/* ★ 四态可用性判据 —— 顺序即优先级：先看「启用没」，再看「池里有没有号」，最后才看清单。
   「已识别 ≠ 可用」必须落到一个**可判真假**的徽标上，否则用户只能靠猜。 */
function uniNsHealth(x) {
  if (!UNI.namespaces.has(x.id)) return { cls: "", label: "已停用", hint: "本网关未启用它，调用会返回 400" };
  const p = uniPoolOf(x.id);
  if (p.total === 0) return { cls: "bad", label: "无账号", hint: `上游池 ${p.target} 里一个账号都没有` };
  if (p.available === 0) return { cls: "bad", label: "无可用账号", hint: `池里有 ${p.total} 个账号，但此刻没有一个可用（已排除 / 冷却 / 禁用 / 零积分）` };
  const c = UNI_CATALOG[x.id] || { count: 0 };
  if (!c.count) return { cls: "warn", label: "未识别模型", hint: "还没识别到模型清单，客户端从 /v1/models 拿不到东西" };
  return { cls: "ok", label: "可调用", hint: `${p.available} 个账号可用 · ${c.count} 个模型已识别` };
}

/* 账号池格。★ 没有可用账号时给「0 可用」而不是留白 —— 留白会被读成「没这个功能」。 */
function uniPoolCellHtml(nsId) {
  const p = uniPoolOf(nsId);
  if (p.total === 0) {
    /* ★ 空池时**没有明细可展开**，但这正是最需要出口的时候 —— 直接给「去加账号」。 */
    return `<span class="badge bad">0 可用</span>
      <div class="uni-pool-foot">
        <span class="tiny muted">池 <span class="mono">${esc(p.target)}</span> 里没有账号</span>
        <button class="btn ghost xs" data-act="uni-pool-go|${esc(p.target)}">去加账号</button>
      </div>`;
  }
  const parts = [`<span class="badge ${p.available ? "ok" : "bad"}">${p.available} 可用</span>`];
  if (p.low) parts.push(`<span class="badge warn">${p.low} 余额偏低</span>`);
  if (p.excluded) parts.push(`<span class="badge bad">${p.excluded} 已排除</span>`);
  return `<div class="uni-pool">${parts.join("")}</div>
    <div class="uni-pool-foot">
      <span class="tiny muted">共 ${p.total} 个 · <span class="mono">${esc(p.target)}</span></span>
      <button class="btn ghost xs" data-act="uni-pool-toggle|${esc(nsId)}"
        aria-expanded="${UNI.poolOpen.has(nsId) ? "true" : "false"}"
        title="就地展开该池的账号明细（不离开本页）">${UNI.poolOpen.has(nsId) ? "收起池" : "看池"}</button>
    </div>`;
}

/* ★ 一句话结论（第二轮新增）。用户不该自己把「6 个命名空间 / 8 个可用账号 / 共 14」
   翻译成「现在到底能不能用」。判据顺序 = 启用 → 池 → 清单，与「可用性」列同源。 */
function uniVerdict() {
  if (!UNI.enabled) {
    return { cls: "", label: "未启用", hint: "统一网关已关闭，端口上没有监听。下面的配置会照常保存，启用后生效。" };
  }
  const on = UNI_NS.filter((x) => UNI.namespaces.has(x.id));
  if (!on.length) return { cls: "warn", label: "没有启用任何命名空间", hint: "至少勾一个，否则所有调用都会返回 400。" };
  const dead = on.filter((x) => uniPoolOf(x.id).available === 0);
  if (dead.length === on.length) return { cls: "bad", label: "全部不可用", hint: "已启用的命名空间背后都没有可用账号。" };
  if (dead.length) return { cls: "warn", label: `部分不可用 · ${dead.length} 段`, hint: `这些命名空间背后没有可用账号：${dead.map((x) => x.id).join("、")}` };
  return { cls: "ok", label: "可用", hint: `${on.length} 个命名空间背后都有可用账号。` };
}

/* 行内展开的池明细（★ 第二轮：从「跳走」改成「就地展开」）。
   为什么改：统一网关**唯一的价值就是跨平台视野** —— 一跳走就退化成普通网关卡，
   想对比两个命名空间的池得来回切作用域。
   ★ 深链（去该平台自己的页）保留为**次要出口**：选号 / 粘性 / 恢复等**操作**才需要走。 */
function uniPoolDetailHtml(nsId) {
  const p = uniPoolOf(nsId);
  const pool = (GATEWAY[p.target] || {}).pool || [];
  if (!pool.length) {
    return `<div class="uni-pool-detail">
      <span class="tiny muted">池 <span class="mono">${esc(p.target)}</span> 里一个账号都没有 —— 去该平台的账号页添加后才能调通。</span>
      <div style="margin-top:6px"><button class="btn ghost xs" data-act="uni-pool-go|${esc(p.target)}">去 ${esc(p.target)} 的网关页</button></div>
    </div>`;
  }
  return `<div class="uni-pool-detail">
    <table class="tbl uni-pool-tbl">
      <thead><tr><th scope="col">账号</th><th scope="col">积分</th><th scope="col">状态</th></tr></thead>
      <tbody>${pool.map((x) => `<tr${x.excluded ? ' class="row-off"' : ""}>
        <td>${esc(x.account)}${x.sticky ? ` <span class="badge info">粘性</span>` : ""}</td>
        <td class="num">${fmt(x.credits)}</td>
        <td>${poolStateBadge(x)}${(x.modelCool || []).length ? ` <span class="badge warn" title="${esc((x.modelCool || []).map((c) => `${c.model} 剩余 ${dur(c.remain)}`).join("；"))}">${(x.modelCool || []).length} 模型限流</span>` : ""}</td>
      </tr>`).join("")}</tbody></table>
    <div class="row" style="gap:8px;margin-top:6px;align-items:center;flex-wrap:wrap">
      <span class="tiny muted">只读摘要 —— 选号 / 粘性 / 恢复等<b>操作</b>在该平台自己的网关页</span>
      <div class="grow"></div>
      <button class="btn ghost xs" data-act="uni-pool-go|${esc(p.target)}">去 ${esc(p.target)} 的网关页</button>
    </div>
  </div>`;
}

/* 统一网关状态：**独立于 state** —— 它是跨作用域的，不能被切作用域重置。 */
const UNI = {
  enabled: true,
  bind: "127.0.0.1",
  port: 57892,
  scanning: false,
  showMore: false,
  expanded: new Set(),
  /* 就地展开的池（键 = 命名空间 id，不是池名 —— 四条扩展程序线共用 Trae 的两个池，
     按池名做键会让「展开 traework-cn」把 traecode-cn 一起展开，读起来莫名其妙）。 */
  poolOpen: new Set(),
  namespaces: new Set(["wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "qoder-global"]),
  keys: [
    { id: "u1", name: "我的主力 Key", masked: "sk-uni-a1b2••••••••9f3c", ns: ["wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "qoder-global"], biz: "wb-cn", created: "2026-10-14", lastUsed: "2 分钟前", revoked: false },
    { id: "u2", name: "只给 Trae 用的 Key", masked: "sk-uni-c3d4••••••••0a1b", ns: ["trae-cn", "trae-global"], biz: null, created: "2026-10-14", lastUsed: "1 小时前", revoked: false },
    { id: "u3", name: "临时调试（误建）", masked: "sk-uni-77e0••••••••41cd", ns: ["wb-cn"], biz: "wb-cn", created: "2026-10-13", lastUsed: "3 天前", revoked: true },
  ],
  form: { name: "", ns: new Set(["wb-cn"]), biz: "wb-cn" },
};

const uniNsById = (id) => UNI_NS.find((x) => x.id === id);
const uniPlats = () => [...new Set(UNI_NS.map((x) => x.plat))];
const uniKeysUsing = (ns) => UNI.keys.filter((k) => k.ns.includes(ns));

/* 错误示例（§4.3）—— 原型里可展开，让评审看到「每条都有出路」。
   ★ 2026-10-22：Trae 侧补齐 `/v1/responses`，原先那条 501 示例已移除。 */
const UNI_ERRORS = [
  ["裸模型名被拒", "400 namespace_prefix_required",
    "统一网关要求模型名带命名空间前缀。本网关启用的命名空间：wb-cn/ / wb-global/ / trae-cn/ / trae-global/ / qoder-cn/ / qoder-global/。\n你填的是 `deepseek-v4.1-flash`，请改成 `wb-cn/deepseek-v4.1-flash` 这类形式；旧配置里的冒号格式仍兼容。"],
  ["命名空间未授权", "403 namespace_forbidden",
    "该 API Key 未被授权使用命名空间 `trae-global`（它只授权了 wb-cn、wb-global）。\n请到「网关 → 统一网关 → 密钥」为该 Key 勾选，或另建一把。"],
  ["命名空间未启用", "400 namespace_not_enabled",
    "命名空间 `traework-cn` 未在本网关启用（下方「启用的命名空间」里没有它）。"],
  ["在旧端口填命名空间", "400 namespace_not_parsed_here",
    "模型名 `wb-cn/deepseek-v4.1-flash` 看起来是统一网关的命名空间前缀，\n但本端口（57891）不解析命名空间。请改用统一网关 http://127.0.0.1:57892/v1，\n或去掉前缀、改用 `cn:` / `global:` 前缀。"],
];

/* ── 命名空间勾选（按平台分组 · 表驱动）──
   ★ 三条修正（2026-10-14 第二轮优化）：
   ① **不再给「最后一条」加 `disabled`** —— 它与守卫逻辑互相抵消：用户点不动、也看不到任何解释。
      现在保留可点，点了给 toast 说明（守卫在 `onUniNsToggle` 里）。
   ② **去掉外层分组框**：卡片自身已有边框，再套一层是三层嵌套边框。
   ③ 客户端名从正文移到 `title`（`trae-cn` 已经说明了来源，正文再写一遍是冗余）。 */
function uniNsPickerHtml() {
  const ids = UNI.showMore ? UNI_NS : UNI_NS.filter((x) => x.tier === "core");
  const plats = [...new Set(ids.map((x) => x.plat))];
  const body = plats.map((plat) => `<div class="uni-ns-group">
      <div class="uni-ns-plat">${esc(plat)}</div>
      <div class="uni-ns-grid">${ids.filter((x) => x.plat === plat).map((x) => {
        const on = UNI.namespaces.has(x.id);
        const users = uniKeysUsing(x.id).length;
        const warn = !on && users;
        const p = uniPoolOf(x.id);
        return `<label class="uni-ns" title="${esc(x.id)} · ${esc(x.client)} · ${esc(x.program)} · 池 ${p.target}：${p.available} 可用 / 共 ${p.total}">
          <input type="checkbox" data-uni-ns="${x.id}"${on ? " checked" : ""}>
          <span class="uni-ns-dot" style="background:${p.available ? "var(--success)" : "var(--destructive)"}"></span>
          <code>${esc(x.id)}</code>
          <span class="uni-ns-name">${esc(x.client)}</span>
          ${warn ? `<span class="badge warn" title="${users} 把密钥仍授权它">${users}</span>` : ""}
        </label>`;
      }).join("")}</div>
    </div>`).join("");
  const hidden = UNI_NS.filter((x) => x.tier === "extra").length;
  return `<div class="uni-ns-groups">${body}</div>
    <button class="btn ghost xs uni-more" data-act="uni-more">${UNI.showMore ? "收起额外程序线" : `显示更多程序线（${hidden}）`}</button>`;
}

/* ── 卡 3 · 密钥 ── */
function uniNsBadges(list) {
  const shown = list.slice(0, 3);
  const rest = list.length - shown.length;
  const off = (id) => !UNI.namespaces.has(id);
  return shown.map((id) => `<span class="badge${off(id) ? " bad" : " info"}"${off(id) ? ` title="本网关已停用该命名空间，调用会返回 400"` : ""}>${esc(id)}</span>`).join(" ")
    + (rest > 0 ? ` <span class="badge" title="${esc(list.join(", "))}">+${rest}</span>` : "");
}

function uniKeyTableHtml() {
  if (!UNI.keys.length) {
    return emptyBlock(ICON.key, "还没有统一密钥", "统一网关的密钥可同时授权多个命名空间（如一把 Key 同时用 WorkBuddy 国内 + Trae 国内）。",
      `<button class="btn primary" data-act="uni-key-new">${ICON.plus}创建密钥</button>`);
  }
  return `<div class="tbl-wrap"><table class="tbl">
    <thead><tr><th>名称</th><th>授权命名空间</th><th>密钥</th><th>创建于</th><th>最后使用</th><th>状态</th><th style="width:150px"></th></tr></thead>
    <tbody>${UNI.keys.map((k) => `<tr${k.revoked ? ' class="row-off"' : ""}>
      <td><b>${esc(k.name)}</b>${k.biz ? `<br><span class="tiny muted">业务转发 → ${esc(k.biz)}</span>` : ""}</td>
      <td>${uniNsBadges(k.ns)}</td>
      <td class="mono">${esc(k.masked)}</td>
      <td class="muted nowrap tiny">${esc(k.created)}</td>
      <td class="muted nowrap tiny">${esc(k.lastUsed)}</td>
      <td>${k.revoked ? `<span class="badge">已吊销</span>` : `<span class="badge ok">启用</span>`}</td>
      <td>${k.revoked
        /* ★ 已吊销 ⇒ **两个出口都在**：恢复（可逆，同一把 Key 明文未变）+ 删除（不可逆）。
           只留删除 = 逼用户为一次误吊销删掉重建、再改所有客户端配置。恢复在前。 */
        ? `<button class="btn ghost xs" data-act="uni-key-restore|${k.id}">恢复</button>
           <button class="btn ghost xs danger" data-act="uni-key-delete|${k.id}">删除</button>`
        : `<button class="btn ghost xs" data-act="uni-key-revoke|${k.id}">吊销</button>`}</td>
    </tr>`).join("")}</tbody></table></div>
    <p class="tiny muted" style="margin:10px 2px 0">
      明文只在创建时展示一次（库中只存 sha256），此处永远只显示掩码。<b>吊销可逆</b>：已吊销的密钥仍留在表里，
      可「恢复」回启用态 —— 库中存的是同一把 Key，客户端无需改配置。红色徽标 = 该命名空间已被<b>上方「启用哪些」</b>停用，调用会返回 400。
    </p>`;
}

/* ── 卡 2 · 逐命名空间的清单来源与预览（只列已启用的，与上方勾选一一对应）── */
function uniNsTableHtml() {
  const on = UNI_NS.filter((x) => UNI.namespaces.has(x.id));
  if (!on.length) {
    return emptyBlock(ICON.list, "没有启用任何命名空间", "统一网关需要至少一个命名空间才有意义 —— 在上面「启用哪些」里勾一个。");
  }
  const rows = [];
  [...new Set(on.map((x) => x.plat))].forEach((plat) => {
    rows.push(`<tr class="uni-grp"><td colspan="7">${esc(plat)}</td></tr>`);
    on.filter((x) => x.plat === plat).forEach((x) => {
      const c = UNI_CATALOG[x.id] || { source: "builtin", fetchedAt: null, count: 0, note: "尚无清单" };
      const m = CATALOG_META[c.source] || CATALOG_META.builtin;
      const open = UNI.expanded.has(x.id);
      const h = uniNsHealth(x);
      rows.push(`<tr>
        <td><div class="row" style="gap:4px"><code class="mono"><b>${esc(x.id)}</b></code>
          <button class="btn ghost xs" data-act="copy|${esc(x.id)}" title="复制命名空间前缀">${ICON.copy}</button></div></td>
        <td>${esc(x.client)}<br><span class="tiny muted">${esc(x.program)}</span></td>
        <td><code class="mono">${esc(x.fn)}</code></td>
        <td><span class="badge ${m.cls}">${m.label}</span><br><span class="tiny muted">${c.fetchedAt ? esc(c.fetchedAt) : "尚未识别过"}${c.count ? ` · ${c.count} 个` : ""}</span>
          ${c.note ? `<div class="uni-clamp tiny cat-note" title="${esc(c.note)}">${esc(c.note)}</div>` : ""}</td>
        <td>${uniPoolCellHtml(x.id)}</td>
        <td><span class="badge ${h.cls}" title="${esc(h.hint)}">${h.label}</span></td>
        <td style="width:78px"><button class="btn ghost xs" data-act="uni-expand|${x.id}">${open ? "收起" : "看清单"}</button></td>
      </tr>`);
      if (open) {
        rows.push(`<tr class="uni-sub"><td colspan="7">
          <div class="uni-models">${c.models.map((mm) => `<code>${esc(x.id)}:${esc(mm)}</code>`).join("")}</div>
          <div class="tiny muted" style="margin-top:6px">以上为该段前 ${c.models.length} 条，共 ${c.count} 条 —— 客户端从 <span class="mono">/v1/models</span> 拿到的 id 就是这种带前缀的形式，<b>自动发现即可用</b>。</div>
        </td></tr>`);
      }
      /* ★ 池明细**就地展开**（不跳走）—— 本轮把「查看池」从导航改成展开的落点。 */
      if (UNI.poolOpen.has(x.id)) {
        rows.push(`<tr class="uni-sub"><td colspan="7">${uniPoolDetailHtml(x.id)}</td></tr>`);
      }
    });
  });
  return `<div class="tbl-wrap"><table class="tbl">
    <thead><tr>
      <th scope="col">命名空间</th><th scope="col">客户端 · 程序位</th><th scope="col">上游 function</th>
      <th scope="col">来源 · 已识别 · 原因</th><th scope="col">账号池</th><th scope="col">可用性</th><th scope="col"></th>
    </tr></thead>
    <tbody>${rows.join("")}</tbody></table></div>`;
}

/* ── 五条错误响应（抽屉，不撑开主区）── */
function uniErrorsHtml() {
  return `<div class="dsec">
    <p class="tiny muted" style="margin:0 0 10px">统一网关下<b>每一条错误都带出路</b> —— 只说「不支持」会让人反复试错。</p>
    <div class="uni-ns-groups">${UNI_ERRORS.map(([t, code, msg]) => `<div class="uni-err">
      <div class="row" style="gap:8px;align-items:center"><b style="font-size:12.5px">${esc(t)}</b><span class="badge bad">${esc(code)}</span></div>
      <pre>${esc(msg)}</pre></div>`).join("")}</div>
  </div>`;
}

/* ══════════ 统一网关 = 网关页的**第二个类型**（2026-10-15 第四轮）══════════
   原先它是「4 张卡纵向堆叠」的一个整页；现在拆成 **4 个分区**，与「独立网关」的 6 个分区**同形**：
   左栏顶部切**类型**，下面切**该类型的分区** —— 两个类型共用同一套交互。
   ⚠️ 分区 id 前缀 `u-`，与独立网关的 6 个**不相交** ⇒ 一个 `gwSub` state 就够，不必两个。 */

function poolStateBadge(x) {
  if (x.excluded) return `<span class="badge bad">已排除</span>`;
  if (x.state === "冷却") return `<span class="badge warn">冷却</span>`;
  if (x.state === "禁用") return `<span class="badge bad">禁用</span>`;
  if (x.state === "零积分") return `<span class="badge warn">零积分</span>`;
  return `<span class="badge ok">可用</span>`;
}

const GW_SECTIONS = {
  independent: [["overview", "概览"], ["keys", "密钥"], ["models", "模型"], ["pool", "账号池"], ["proxy", "请求代理"], ["logs", "请求日志"]],
  /* ★ 4 个分区 —— 「接入说明」**并回概览**，与独立网关一致（它的接入说明也在概览里）。
     「账号池」与独立网关**同名同位**（都在配置之后），但语义不同：统一网关没有自己的池，
     这一区是**跨平台的只读汇总**（见 `uniPoolSection` 的注释）。 */
  unified: [["u-ov", "概览"], ["u-ns", "命名空间"], ["u-keys", "密钥"], ["u-pool", "账号池"]],
};
const GW_TYPES = [["independent", "独立网关"], ["unified", "统一网关"]];
const gwSections = () => GW_SECTIONS[state.gwType];
/** 当前分区 id：**按当前类型 fail-closed**（非法值回该类型第一项，不把任意串塞进渲染）。 */
function gwSubId() {
  const ids = gwSections().map(([id]) => id);
  return ids.includes(state.gwSub) ? state.gwSub : ids[0];
}

/* ── 分区 ① · 概览 ──
   ★ 骨架**逐块对齐「独立网关」的概览**：一张「服务状态」卡（**全是 `.srow` 行**）+ 一张「接入说明」卡。
     不再用自造的 `.uni-sum` 摘要条 / `.uni-note` 提示条 —— 摘要就是 `.srow` 行，提示就是一条 `.tiny cat-note`。 */
function uniOverviewSection() {
  const running = UNI.enabled;
  const onCount = UNI.namespaces.size;
  /* ★ 两档语义（#165）：`base` 是**根地址**（Anthropic 系要它），`baseV1` 是 OpenAI 基址。
     接入地址行显示 / 复制的是 `baseV1` —— 与下方「接入说明」同口径，否则照抄必然 404。 */
  const base = `http://127.0.0.1:${UNI.port}`;
  const baseV1 = `${base}/v1`;
  const tot = uniPoolTotals();
  const verdict = uniVerdict();
  /* 失败态走深链（`?err=unified`），与既有 `?err=gateway` / `?err=usage` 同一口径。 */
  const errBlock = state.errors.unified ? errorState({
    title: "最近一次请求失败：命名空间背后没有可用账号",
    desc: "请求 `trae-global/deepseek-v4.1-flash` 已按契约回落到自动择优，但 trae-global 的池里一个账号都没有。网关不会因此拒绝服务 —— 它返回一条可诊断的错误。",
    action: { label: "重试校验", act: "retry|unified" },
  }) : "";
  return `${errBlock}
  <p class="tiny cat-note" style="margin:0 2px 12px">
    <b>本网关跨全部作用域</b>（wb-cn / wb-global / trae-cn / trae-global / qoder-cn / qoder-global）——
    顶栏的作用域选择器<b>对它不生效</b>。只用一个平台请切「独立网关」。
  </p>
  ${running ? "" : `<p class="tiny cat-note" style="margin:0 2px 12px"><b>当前未启用</b>：下面的配置会照常保存，<b>启用后生效</b>；端口上现在没有监听，任何调用都会连接失败。</p>`}
  <section class="card">
    <div class="card-head"><h3>服务状态</h3><div class="grow"></div>
      <span class="badge ${verdict.cls}" title="${esc(verdict.hint)}">${verdict.label}</span></div>
    <div class="srow"><div class="lab"><b>启用统一网关</b><span>在 ${esc(UNI.bind)}:${UNI.port} 上提供带命名空间前缀的单一入口</span></div>
      <button class="switch${running ? " on" : ""}" data-act="uni-toggle" aria-label="启用统一网关"></button></div>
    <div class="srow"><div class="lab"><b>接入地址</b><span class="mono">${baseV1}</span></div>
      <button class="btn sm" data-act="copy|${baseV1}">${ICON.copy}复制</button></div>
    <div class="srow"><div class="lab"><b>监听地址</b><span class="mono">${esc(UNI.bind)}${UNI.bind === "0.0.0.0" ? " · 局域网内任何设备都能消耗你的额度" : ""}</span></div>
      <select class="inp" data-uni-bind aria-label="监听地址">
        <option value="127.0.0.1"${UNI.bind === "127.0.0.1" ? " selected" : ""}>仅本机 127.0.0.1</option>
        <option value="0.0.0.0"${UNI.bind === "0.0.0.0" ? " selected" : ""}>局域网 0.0.0.0</option>
      </select></div>
    <div class="srow"><div class="lab"><b>端口</b><span>改端口需重启。别撞上既有端口：界面 57890 · WorkBuddy 57891 · 统一 57892 · hook 57893 · Trae 57894 · Qoder 57895</span></div>
      <input class="uni-port" type="text" inputmode="numeric" data-uni-port value="${UNI.port}" aria-label="统一网关端口"></div>
    <div class="srow"><div class="lab"><b>命名空间</b><span>已启用 ${onCount} / ${UNI_NS.length} 个</span></div>
      <button class="btn sm" data-act="gw-sub|u-ns">查看</button></div>
    <div class="srow"><div class="lab"><b>账号池</b><span>${tot.available} 个可用 / 共 ${tot.total} 个 —— 统一网关<b>没有自己的池</b>，按命名空间分派到各产品线的池</span></div>
      <button class="btn sm" data-act="gw-sub|u-pool">查看</button></div>
    <div class="srow"><div class="lab"><b>裸模型名</b><span>不带前缀的模型名会被<b>拒绝</b>，并给出可用前缀清单</span></div>
      <button class="btn sm" data-act="uni-err">看错误响应</button></div>
  </section>
  ${uniGuideCard()}
  <p class="proto-note">原型说明 · 2026-10-15 <b>第五轮：统一网关的交互逐块对齐「独立网关」</b>。概览 = 卡「服务状态」+ 卡「接入说明」（与独立网关同形，协议 Tab 还是<b>同一个</b> gwApi 状态）；命名空间 = cat-bar 工具条 + 勾选卡 + 裸表 + 说明段；密钥 = 工具条 + 裸表 + 说明段（同一条工具条也补给了独立网关）。自造的 uni-note / uni-sec / uni-sum 三个容器<b>已删除</b>。<br>可试：① 左栏切「统一网关」⇒ 子导航换成 概览 / 命名空间 / 密钥（接入说明已并回概览）；② 概览关掉开关 ⇒ 出现「启用后生效」、结论徽标变「未启用」；③ 监听地址选「局域网」⇒ 危险确认，取消会还原；④ 命名空间分区点「看池」就地展开（不跳走），空池行给「去加账号」；⑤ 概览与独立网关<b>共用</b>同一个协议 Tab。深链 <span class="mono">?dest=gateway&amp;type=unified&amp;err=unified</span>。</p>`;
}

/* ── 接入说明卡 ──
   ★ 与「独立网关」的 `quickAccessHtml` **同形**：卡头放协议 seg，卡体放代码块 + 说明段落。
   ★ 协议 Tab 复用 `state.gwApi` —— 与独立网关**是同一个状态**，来回切不会跳回默认值。 */
function uniGuideCard() {
  const base = `http://127.0.0.1:${UNI.port}`;
  const api = state.gwApi || "openai";
  const model = "wb-cn/deepseek-v4.1-flash";
  const snippet = api === "anthropic"
    ? `curl ${base}/v1/messages \\
  -H "x-api-key: $BUDDY_SWITCH_KEY" \\
  -H "anthropic-version: 2023-06-01" \\
  -d '{"model":"${model}","max_tokens":256,"messages":[{"role":"user","content":"hi"}]}'`
    : `curl ${base}/v1/chat/completions \\
  -H "Authorization: Bearer $BUDDY_SWITCH_KEY" \\
  -d '{"model":"${model}","messages":[{"role":"user","content":"hi"}]}'`;
  return `<section class="card">
    <div class="card-head"><h3>接入说明</h3><div class="grow"></div>
      <div class="seg">
        <button class="${api === "openai" ? "on" : ""}" data-act="gw-api|openai">OpenAI 兼容</button>
        <button class="${api === "anthropic" ? "on" : ""}" data-act="gw-api|anthropic">Anthropic 兼容</button>
      </div>
    </div>
    <div class="card-pad">
      <pre class="mono" style="margin:0;padding:12px;background:var(--card-2);border-radius:10px;overflow-x:auto">${esc(snippet)}</pre>
      <p class="tiny muted" style="margin:10px 2px 0">
        Base URL：OpenAI 系 <span class="mono">${base}/v1</span> ·
        Anthropic 系 <span class="mono">${base}</span>（<b>不带 /v1</b>，客户端会自己拼）。
      </p>
      <p class="tiny muted" style="margin:6px 2px 0">
        <b>模型名必须带命名空间前缀</b>（如 <span class="mono">${model}</span>）——
        从 <span class="mono">/v1/models</span> 自动发现拿到的就是这种形式。
        <span class="mono">/v1/responses</span> 三条产品线都支持（Trae / Qoder 由网关做协议翻译）。
      </p>
      <p class="tiny muted" style="margin:6px 2px 0">
        一把统一密钥可同时授权多个命名空间 —— 见「密钥」分区。
      </p>
    </div>
  </section>`;
}

/* ── 分区 ② · 命名空间 ──
   ★ 骨架对齐「独立网关」的**模型**分区：`cat-bar` 工具条 + 裸表 + 说明段。
     勾选区是统一网关**独有**的能力（独立网关没有对应物），用一张**无卡头卡**（`.card` + `.card-pad`）承载 ——
     复用既有卡语言，不新造容器。 */
function uniNsSection() {
  const onCount = UNI.namespaces.size;
  return `<div class="cat-bar">
    <span class="badge info">已启用 ${onCount} / ${UNI_NS.length}</span>
    <span class="tiny muted">逐段标注来源与原因；非实时必有原因</span>
    <div class="grow"></div>
    <button class="btn sm" data-act="uni-scan"${UNI.scanning ? " disabled" : ""}>${UNI.scanning ? `<span class="spinner"></span>识别中…` : `${ICON.refresh}重新识别全部`}</button>
  </div>
  <section class="card" style="margin-bottom:12px">
    <div class="card-pad">
      <div class="lab" style="margin-bottom:10px"><b>启用哪些</b><span>未启用的：不解析、不列清单、调用返回 400。<b>至少保留一个。</b></span></div>
      ${uniNsPickerHtml()}
    </div>
  </section>
  ${uniNsTableHtml()}
  <p class="tiny muted" style="margin:10px 2px 0">
    每段<b>单独标注来源与原因</b>（非实时必有原因）—— 一个总徽标糊过去不允许。来源徽标与模型页<b>同一套词</b>。
    <b>「账号池」列</b>：每个命名空间背后<b>就是一个池</b>（路由按命名空间前缀分派到对应产品线的池），
    <b>「看池」就地展开</b>账号明细 —— 不跳走，因为跳走会丢掉本页<b>唯一</b>的价值：跨平台视野。
    <b>「可用性」列才是「能不能调通」的判据</b> —— 「已识别」只是清单识别过，不等于可用。
  </p>`;
}

/* ── 分区 ③ · 密钥 ──
   ★ 骨架对齐「独立网关」的**密钥**分区：工具条 + 裸表 + 说明段。
     同一条工具条也补给了独立网关那边（`keysBar` 是**两个类型共用**的构件）。 */
function uniKeysSection() {
  return `${keysBar(UNI.keys.length, UNI.keys.filter((k) => !k.revoked).length, "uni-key-new")}
  ${uniKeyTableHtml()}
  <p class="tiny muted" style="margin:10px 2px 0">
    一把密钥可同时授权多个命名空间。<b>吊销可逆</b>：已吊销的密钥仍留在表里，可「恢复」回启用态 ——
    库中存的是同一把 Key，客户端无需改配置。红色徽标 = 该命名空间已被「命名空间」分区停用，调用会返回 400。
  </p>`;
}

/* ── 分区 ④ · 账号池 ──
   ★ 统一网关**没有自己的账号池** —— 它按模型名的命名空间前缀，把请求分派到三条产品线各自的池。
     所以这一区是**跨平台的只读汇总**（独立网关那一区是「管理当前这一个池」）。
     管理动作（选号 / 粘性 / 恢复）**按产品线**设，仍回各平台自己的网关页 —— 深链在每组的右侧。
   ★ 计数一律从 `GATEWAY[target].pool` **逐条数出来**，绝不另写一套（演示数据红线）。
   ★ 按**池**去重：多条命名空间共用一个池（`traework-cn` / `traecode-cn` 与 `trae-cn` 同池）。 */
function uniPoolSection() {
  const on = UNI_NS.filter((x) => UNI.namespaces.has(x.id));
  if (!on.length) {
    return emptyBlock(ICON.pool, "没有启用任何命名空间",
      "池是按命名空间分派的 —— 先在「命名空间」分区里勾一个。",
      `<button class="btn primary" data-act="gw-sub|u-ns">去启用命名空间</button>`);
  }
  const seen = new Set();
  const groups = [];
  on.forEach((x) => {
    const p = uniPoolOf(x.id);
    if (seen.has(p.target)) return;
    seen.add(p.target);
    groups.push({ ...p, namespaces: on.filter((y) => uniPoolOf(y.id).target === p.target).map((y) => y.id) });
  });
  const tot = uniPoolTotals();
  const rows = [];
  groups.forEach((g) => {
    const pool = (GATEWAY[g.target] || {}).pool || [];
    rows.push(`<tr class="uni-grp"><td colspan="3">
      <div class="row" style="gap:8px;flex-wrap:wrap;align-items:center">
        <code class="mono">${esc(g.target)}</code>
        <span class="tiny muted">${g.namespaces.map(esc).join(" / ")}</span>
        <span class="badge ${g.available ? "ok" : "bad"}">${g.available} 可用</span>
        ${g.excluded ? `<span class="badge bad">${g.excluded} 已排除</span>` : ""}
        <span class="tiny muted">共 ${g.total} 个</span>
        <div class="grow"></div>
        <button class="btn ghost xs" data-act="uni-pool-go|${esc(g.target)}">去该平台管理</button>
      </div>
    </td></tr>`);
    if (!pool.length) {
      rows.push(`<tr><td colspan="3"><span class="tiny muted">池里一个账号都没有 —— 去该平台的账号页添加后才能调通。</span></td></tr>`);
      return;
    }
    pool.forEach((a) => {
      rows.push(`<tr${a.excluded ? ' class="row-off"' : ""}>
        <td><b>${esc(a.account)}</b>${a.sticky ? ` <span class="badge info">粘性</span>` : ""}</td>
        <td class="num">${fmt(a.credits)}</td>
        <td>${poolStateBadge(a)}${(a.modelCool || []).length ? ` <span class="badge warn">${(a.modelCool || []).length} 模型限流</span>` : ""}</td>
      </tr>`);
    });
  });
  return `<div class="cat-bar">
    <span class="badge info">${groups.length} 个池</span>
    <span class="tiny muted"><b>${tot.available}</b> 个可用账号 / 共 ${tot.total} 个</span>
    <div class="grow"></div>
    <span class="tiny muted">只读汇总 —— 选号 / 粘性 / 恢复在各自平台的网关页</span>
  </div>
  <div class="tbl-wrap"><table class="tbl">
    <thead><tr><th scope="col">账号</th><th scope="col">积分</th><th scope="col">状态</th></tr></thead>
    <tbody>${rows.join("")}</tbody>
  </table></div>
  <p class="tiny muted" style="margin:10px 2px 0">
    统一网关<b>没有自己的账号池</b> —— 它按模型名的命名空间前缀分派到三条产品线各自的池：
    <span class="mono">wb-*</span> → WorkBuddy · <span class="mono">trae-*</span> / <span class="mono">traework-*</span> / <span class="mono">traecode-*</span> → Trae ·
    <span class="mono">qoder-*</span> → Qoder。所以这里给的是<b>跨平台的汇总视图</b>；
    选号策略是<b>按产品线</b>设的，改它要回该平台自己的网关页（每组右侧的「去该平台管理」）。
  </p>`;
}

/* 密钥工具条 —— **两个类型共用**（差异只走三个入参：总数 / 启用数 / 创建动作）。
   形态与 `catalogBar` 同款（`.cat-bar`），不另造容器。 */
function keysBar(total, live, act) {
  return `<div class="cat-bar">
    <span class="badge info">共 ${total} 把</span>
    <span class="tiny muted">${live} 把启用 · 明文只在创建时展示一次</span>
    <div class="grow"></div>
    <button class="btn sm" data-act="${act}">${ICON.plus}创建密钥</button>
  </div>`;
}
/* ── 创建密钥表单（抽屉）── */
function uniKeyFormHtml() {
  const f = UNI.form;
  const groups = [...new Set(UNI_NS.map((x) => x.plat))];
  const wbNs = [...f.ns].filter((id) => (uniNsById(id) || {}).plat === "WorkBuddy");
  return `<div class="dsec">
    <h4>名称</h4>
    <input class="uni-port" style="width:100%" type="text" data-uni-name value="${esc(f.name)}" placeholder="例如：我的主力 Key" aria-label="密钥名称">
  </div>
  <div class="dsec">
    <h4>授权命名空间（至少一个）</h4>
    <div class="uni-ns-groups">${groups.map((plat) => {
      const list = UNI_NS.filter((x) => x.plat === plat);
      return `<div class="uni-ns-group"><div class="uni-ns-plat">${esc(plat)}</div><div class="uni-ns-row">${list.map((x) => `<label class="uni-ns">
        <input type="checkbox" data-uni-ns="${x.id}" data-uni-form="1"${f.ns.has(x.id) ? " checked" : ""}>
        <code>${esc(x.id)}</code><span class="uni-ns-desc">${esc(x.client)}</span></label>`).join("")}</div></div>`;
    }).join("")}</div>
    <p class="tiny muted" style="margin:8px 0 0">不勾任何一项 ⇒「创建」按钮禁用。已停用的命名空间也可以先授权（启用后自动生效）。</p>
  </div>
  <div class="dsec">
    <h4>业务转发命名空间（/biz/*path）</h4>
    <div class="uni-ns-row">${wbNs.length ? wbNs.map((id) => `<label class="uni-ns">
        <input type="radio" name="uni-biz" data-uni-biz="${id}"${f.biz === id ? " checked" : ""}><code>${esc(id)}</code></label>`).join("")
      : `<span class="tiny muted">该 Key 未授权任何 WorkBuddy 命名空间 ⇒ 业务转发不可用（仅 WorkBuddy 有这条通道）。</span>`}</div>
    <p class="tiny muted" style="margin:8px 0 0">业务转发没有模型名可解析，所以命名空间只能来自 Key 本身；Trae 命名空间不合法（Trae 业务域不可配）。</p>
  </div>
  <div class="dsec">
    <button class="btn primary" data-act="uni-key-create"${f.ns.size ? "" : " disabled"}>创建密钥</button>
    <button class="btn ghost sm" data-act="close-drawer">取消</button>
  </div>`;
}

/* ── 一次性明文（抽屉 · **锁定**：遮罩点击与 ESC 都不关）── */
function uniPlaintextHtml(value, name) {
  return `<div class="dsec">
    <p class="tiny muted" style="margin:0 0 8px">密钥明文<b>只展示这一次</b>（库中只存 sha256）。关闭后无法再查看，只能吊销重建 —— 所以这里<b>点遮罩、按 ESC 都不会关</b>。</p>
    <div class="row" style="gap:8px;align-items:center">
      <code class="mono" style="flex:1;padding:8px 10px;border:1px solid var(--border);border-radius:8px;background:var(--muted);word-break:break-all;user-select:all">${esc(value)}</code>
      <button class="btn sm" data-act="copy|${esc(value)}">${ICON.copy}复制</button>
    </div>
    <p class="tiny muted" style="margin:8px 0 0">名称：<b>${esc(name)}</b> · 复制按钮不禁用、可反复点（可能要粘到多个客户端，或先存进密码管理器）。</p>
  </div>
  <div class="dsec"><button class="btn primary" data-act="uni-plaintext-ok">我已保存，关闭</button></div>`;
}

/* ══════════════════════ 密钥权限（issue #76）══════════════════════
   行内两枚 chip + 右侧抽屉；两项策略：**用量配额** 与 **可访问账号**。
   依据：`docs/specs/KEY-PERMISSION-UI-DESIGN.md`（决策 D1–D17）。 */

/* 用量数字：中文优先「万」（100 万比 1M 好读），≥1 亿才用 M。 */
function fmtQuota(n) {
  const v = Number(n || 0);
  if (v >= 1e8) return (v / 1e6).toFixed(v % 1e6 === 0 ? 0 : 1) + "M";
  if (v >= 1e4) return (v / 1e4).toFixed(v % 1e4 === 0 ? 0 : 1) + "万";
  return String(v);
}
/* 取某把密钥的策略。★ `scope.accounts` **归一化成数组**：
   老记录只有 `{mode:"all"}`、没有该字段（后端 `#[serde(default)]` 同款），
   不归一化时切到「指定账号」会读到 undefined.length 直接崩。 */
const keyPolicyOf = (k) => {
  const p = KEY_POLICY[k.id] || { quota: { mode: "unlimited" }, scope: { mode: "all" } };
  return { quota: p.quota, scope: { mode: p.scope.mode, accounts: [...(p.scope.accounts || [])] } };
};
const keyQuotaLevel = (q) => {
  if (q.mode !== "limited" || !q.limit) return "";
  const p = Math.round((q.used / q.limit) * 100);
  return p >= 100 ? "danger" : p >= 80 ? "warn" : "";
};

/* 列表里的「用量」列：进度条画的是**已用 / 上限**（用户在意「还能用多少」）。 */
/* 列表里的「用量」列 —— **只做一览**（2026-10-22 重新设计）。
 * ★ 此前这一列塞了四层文字（已用/上限、剩余、单位、周期），截图实测**四层全在换行**，
 *   把行高撑到 4 行文字，与权限列叠在一起整行密不透风。
 * ⇒ 现在只留一行：`已用 / 上限` + 3px 迷你条。水位状态由**条的颜色 + 后缀字**表达
 *   （危险 = 红条 + 「已用尽」，接近 = 黄条）；单位、周期、剩余全部移进行内展开区
 *   （点行展开）—— 那是「想看才看」的信息，不该占用每行的视线。 */
function keyUsageHtml(k, p) {
  const q = p.quota;
  if (q.mode !== "limited") {
    return `<div class="kusage"><span class="muted">不限</span><span class="tiny muted">累计 ${fmt(k.requests)} 次请求</span></div>`;
  }
  const lv = keyQuotaLevel(q);
  const pct = Math.min(100, Math.round((q.used / q.limit) * 100));
  return `<div class="kusage">
    <span class="num">${fmtQuota(q.used)}</span><span class="muted"> / ${fmtQuota(q.limit)}</span>
    ${lv === "danger" ? `<span class="tiny" style="color:var(--danger)">已用尽</span>` : ""}
    <i class="kbar ${lv}"><i style="width:${pct}%"></i></i>
  </div>`;
}

/* 列表里的「权限」列 —— **一枚 chip**（2026-10-22 重新设计）。
 * ★ 此前是两枚（额度 + 账号），实测两枚在 16% 宽的列里**各占一行**，整列三行高。
 * ⇒ 砍掉额度 chip：上限值已经在用量列以 `/ 1000万` 体现，再写一遍「额度 1000万/自然月」
 *   是同一信息的第二次展示，纯占宽度。账号范围无法从别处推知 ⇒ 保留，且**可点**
 *   （点它直接开抽屉的账号段，是「改白名单」的快捷方式）。 */
function keyPermChipsHtml(k, p) {
  const n = p.scope.mode === "all" ? 0 : p.scope.accounts.length;
  return p.scope.mode === "all"
    ? `<button class="kchip" data-act="key-perm|${k.id}|scope"><i class="dot"></i>账号 全部</button>`
    : `<button class="kchip ${n ? "on" : "danger"}" data-act="key-perm|${k.id}|scope"><i class="dot"></i>账号 ${n} 个</button>`;
}

/* ★ 行内展开区（点行展开）—— 把「一览」让出去的信息收在这里。
   两行明细，各带一个「编辑」快捷钮（开抽屉对应段）。展开是**纯本地状态**
 * （`state.keyExpand`），不发任何请求；再点一次行即收起。 */
function keyRowDetailHtml(k, p) {
  const q = p.quota;
  const sc = p.scope;
  const quotaLine = q.mode !== "limited"
    ? `不限额 —— 这把密钥不设用量上限（与改造前行为一致）`
    : `${fmtQuota(q.used)} / ${fmtQuota(q.limit)} ${q.unit === "request" ? "次请求" : "token"} · ${KEY_PERIOD_TEXT[q.period]} · 剩余 ${fmtQuota(Math.max(0, q.limit - q.used))}`;
  const scopeLine = sc.mode === "all"
    ? `全部账号（${keyPolicyAccounts().length} 个）—— 沿用网关当前的选号策略`
    : sc.accounts.length
      ? [...sc.accounts].map((id) => {
          const a = keyPolicyOfAccount(id);
          return `<span class="kp">${esc(a ? a.name : id)}</span>`;
        }).join("")
      : `<span class="tiny" style="color:var(--danger)">一个都没选 —— 这把密钥将永远选不到号，请至少选一个</span>`;
  return `<div class="krow-detail">
    <div class="krd-row">
      <span class="krd-k">用量配额</span>
      <span class="krd-v">${quotaLine}</span>
      <button class="btn ghost xs" data-act="key-perm|${k.id}|quota">编辑配额</button>
    </div>
    <div class="krd-row">
      <span class="krd-k">可访问账号</span>
      <span class="krd-v kpicked">${scopeLine}</span>
      <button class="btn ghost xs" data-act="key-perm|${k.id}|scope">编辑范围</button>
    </div>
  </div>`;
}

/* 抽屉状态：**打开时从策略表拷一份草稿**，取消即丢弃（与账号页「切换向导」同款）。 */
let keyPolicyDraft = null;
let keyAcctQuery = "";

function keyPolicyAccounts() { return curScope().accounts || []; }
function keyPolicyGroups() {
  const seen = [];
  keyPolicyAccounts().forEach((a) => { const g = a.group || "默认"; if (!seen.includes(g)) seen.push(g); });
  return seen;
}
function keyPolicyOfAccount(id) { return keyPolicyAccounts().find((a) => a.id === id); }

/* 抽屉正文（整块重画；输入框的实时反馈走 `key-policy-preview` 单点更新，不重画整块）。 */
function keyPolicyHtml() {
  const d = keyPolicyDraft;
  const q = d.quota;
  const sc = d.scope;
  const groups = keyPolicyGroups();

  const quotaPart = `<div class="dsec">
      <h4>用量配额</h4>
      <button class="opt${q.mode === "unlimited" ? " on" : ""}" data-act="key-perm-q|unlimited">
        <span class="ico">${ICON.key}</span>
        <span class="t"><b>不限</b><span>这把密钥不设上限，消耗多少都放行（与现在的行为一致）。</span></span>
      </button>
      <button class="opt${q.mode === "limited" ? " on" : ""}" data-act="key-perm-q|limited">
        <span class="ico">${ICON.spark}</span>
        <span class="t"><b>限额</b><span>达到上限后拒绝新请求；超出只影响这把密钥，其它密钥不受影响。</span></span>
      </button>
      ${q.mode === "limited" ? `
        <div class="row" style="gap:8px;margin-top:4px">
          <span class="tiny muted" style="width:56px;flex-shrink:0">计量单位</span>
          <div class="seg">
            <button class="${q.unit === "token" ? "on" : ""}" data-act="key-perm-unit|token">token</button>
            <button class="${q.unit === "request" ? "on" : ""}" data-act="key-perm-unit|request">请求数</button>
          </div>
        </div>
        <p class="tiny muted" style="margin:2px 0 0">${q.unit === "request"
          ? "按请求数计：适用于 Trae 的业务代理（签到、领取等没有 token 的接口），以及统一网关里跨业务命名空间的 key。"
          : "按 token 计：适用于 LLM 请求（/v1/chat/completions、/v1/responses 等）。"}</p>
        <div class="row" style="gap:8px;margin-top:8px">
          <span class="tiny muted" style="width:56px;flex-shrink:0">上限</span>
          ${keyLimitInputs(q)}
        </div>
        <div class="row" style="gap:8px;margin-top:8px">
          <span class="tiny muted" style="width:56px;flex-shrink:0">重置周期</span>
          <div class="seg">
            <button class="${q.period === "none" ? "on" : ""}" data-act="key-perm-period|none">不重置</button>
            <button class="${q.period === "daily" ? "on" : ""}" data-act="key-perm-period|daily">每日</button>
            <button class="${q.period === "weekly" ? "on" : ""}" data-act="key-perm-period|weekly">每周</button>
            <button class="${q.period === "monthly" ? "on" : ""}" data-act="key-perm-period|monthly">自然月</button>
          </div>
        </div>` : ""}
      ${keyQuotaNoteHtml(q)}
    </div>`;

  const scopePart = `<div class="dsec">
      <h4>可访问账号</h4>
      <button class="opt${sc.mode === "all" ? " on" : ""}" data-act="key-perm-scope|all">
        <span class="ico">${ICON.pool}</span>
        <span class="t"><b>全部账号</b><span>沿用网关当前的选号策略，在全部可用账号里挑。</span></span>
      </button>
      <button class="opt${sc.mode === "selected" ? " on" : ""}" data-act="key-perm-scope|selected">
        <span class="ico">${ICON.accounts}</span>
        <span class="t"><b>指定账号</b><span>这把密钥只落到勾选的账号上；未勾选的账号不会被它消耗。</span></span>
      </button>
      ${sc.mode === "selected" ? `
        <div class="row" style="gap:8px;margin-top:4px">
          <input class="inp" id="key-acct-search" placeholder="搜索账号名 / 邮箱" style="flex:1;min-width:110px">
          <button class="btn ghost sm" data-act="key-perm-acct|all">全选</button>
          <button class="btn ghost sm" data-act="key-perm-acct|none">清空</button>
        </div>
        ${groups.length > 1 ? `<div>
          <p class="tiny muted" style="margin:6px 0 5px">按分组整组选取（组内换号时，这把密钥的策略不用改）</p>
          <div class="row wrap">${groups.map((g) => {
            const members = keyPolicyAccounts().filter((a) => (a.group || "默认") === g).map((a) => a.id);
            const on = members.filter((m) => sc.accounts.includes(m)).length;
            const all = on === members.length;
            return `<button class="kgrp${all ? " on" : ""}" data-act="key-perm-group|${encodeURIComponent(g)}">${all ? "✓ " : ""}${esc(g)} <span class="tiny muted">${on}/${members.length}</span></button>`;
          }).join("")}</div>
        </div>` : ""}
        <div class="kpicked" id="key-picked" style="margin-top:8px">${keyPickedHtml()}</div>
        <div class="klist" id="key-acct-list" style="margin-top:6px">${keyAcctListHtml()}</div>` : ""}
      ${keyScopeNoteHtml(sc)}
    </div>`;

  return quotaPart + scopePart;
}

/* 上限输入：值 + 单位下拉（万 / M / 次），避免让用户手算 token 数。 */
function keyLimitInputs(q) {
  const mul = q.limit >= 1e6 ? 1e6 : q.limit >= 1e4 ? 1e4 : 1;
  const val = mul === 1 ? q.limit : q.limit / mul;
  const opts = q.unit === "request"
    ? [[1, "次"], [1e4, "万次"]]
    : [[1, "tokens"], [1e4, "万 tokens"], [1e6, "M tokens"]];
  return `<input class="inp" id="key-limit" type="number" min="0" value="${val}" style="width:96px">
    <select class="inp" id="key-limit-mul">${opts.map(([m, t]) => `<option value="${m}"${m === mul ? " selected" : ""}>${t}</option>`).join("")}</select>`;
}

function keyQuotaNoteHtml(q) {
  /* ★ 带 `id`：改上限时只重画这一句（整块重画会打掉输入框的光标）。 */
  if (q.mode === "unlimited") {
    return `<p id="key-policy-note" class="tiny muted" style="margin:2px 0 0">不限额：这把密钥不设用量上限，消耗多少都放行。</p>`;
  }
  if (q.limit <= 0) {
    return `<p id="key-policy-note" class="tiny" style="margin:2px 0 0;color:var(--warning)">上限必须大于 0。</p>`;
  }
  if (q.used >= q.limit) {
    return `<p id="key-policy-note" class="tiny" style="margin:2px 0 0;color:var(--warning)">保存后立即超限（已用 ${fmtQuota(q.used)} ≥ 上限 ${fmtQuota(q.limit)}）：这把密钥的请求会立刻被拒（429）。</p>`;
  }
  if (q.used >= q.limit * 0.8) {
    return `<p id="key-policy-note" class="tiny" style="margin:2px 0 0;color:var(--warning)">保存后用量已达新上限的 ${Math.round((q.used / q.limit) * 100)}%，接近上限会立刻提示。</p>`;
  }
  return `<p id="key-policy-note" class="tiny muted" style="margin:2px 0 0">按${q.unit === "request" ? "请求数" : " token"}计，${KEY_PERIOD_TEXT[q.period]}；超额时该密钥的请求被拒（429），其它密钥不受影响。</p>`;
}

function keyScopeNoteHtml(sc) {
  if (sc.mode === "all") {
    return `<p class="tiny muted" style="margin:2px 0 0">全部账号：沿用网关当前的选号策略（积分择优 / 粘性 / 随机）。</p>`;
  }
  if (!sc.accounts.length) {
    return `<p class="tiny" style="margin:2px 0 0;color:var(--warning)">至少要选一个账号，否则这把密钥永远选不到号。</p>`;
  }
  return `<p class="tiny muted" style="margin:2px 0 0">指定账号后，未勾选的账号不会参与这把密钥的选号，也就不会被它消耗。</p>`;
}

/* 已选 chips（可单个移除）。 */
function keyPickedHtml() {
  const sc = keyPolicyDraft.scope;
  if (!sc.accounts.length) return `<span class="tiny muted">还没有选择账号</span>`;
  return `<span class="tiny muted">已选 <b style="color:var(--foreground)">${sc.accounts.length}</b> 个：</span>` + sc.accounts.map((id) => {
    const a = keyPolicyOfAccount(id);
    return `<span class="kp">${esc(a ? a.name : id)}<button data-act="key-perm-unpick|${esc(id)}" title="移除">✕</button></span>`;
  }).join("");
}

/* 账号勾选列表（搜索只重画这一块，不动整页 —— 否则输入框会掉焦点）。 */
function keyAcctListHtml() {
  const q = (keyAcctQuery || "").trim().toLowerCase();
  const picked = keyPolicyDraft.scope.accounts;
  const list = keyPolicyAccounts().filter((a) => !q || a.name.toLowerCase().includes(q) || String(a.email || "").toLowerCase().includes(q));
  if (!list.length) return `<div class="kacct"><span class="tiny muted">没有匹配的账号</span></div>`;
  return list.map((a) => {
    const on = picked.includes(a.id);
    return `<div class="kacct" data-act="key-perm-acct|${esc(a.id)}" role="checkbox" aria-checked="${on}" tabindex="0">
      <span class="check${on ? " on" : ""}">${on ? ICON.check : ""}</span>
      <span class="grow"><span class="nm">${esc(a.name)}</span><br>
        <span class="tiny muted">${esc(a.email || "")} · 积分 ${fmt(a.credits)}${a.group && a.group !== "默认" ? " · " + esc(a.group) : ""}</span></span>
    </div>`;
  }).join("");
}

/* 底部预览句：保存前把后果说清。 */
function keyPolicyPreviewHtml() {
  const d = keyPolicyDraft;
  const q = d.quota;
  const scopeText = d.scope.mode === "all" ? "全部可用账号" : `${d.scope.accounts.length} 个指定账号`;
  const quotaText = q.mode === "unlimited" ? "不限额"
    : `${q.unit === "request" ? "请求数" : "token"} ${fmtQuota(q.limit)}${q.period === "none" ? "" : "（" + KEY_PERIOD_SHORT[q.period] + "）"}`;
  const over = q.mode === "limited" && q.limit > 0 && q.used >= q.limit;
  return `保存后，这把密钥的请求只会使用 <b>${scopeText}</b>，配额 <b>${quotaText}</b>。` +
    (over ? ` <b style="color:var(--danger)">（保存后立即超限，请求会被拒）</b>` : "");
}

/* 抽屉底栏：预览 + 取消 / 保存。 */
function keyPolicyFootHtml() {
  const d = keyPolicyDraft;
  const canSave = !(d.scope.mode === "selected" && d.scope.accounts.length === 0) && !(d.quota.mode === "limited" && d.quota.limit <= 0);
  return `<div class="tiny muted" id="key-policy-preview" style="flex:1;min-width:0">${keyPolicyPreviewHtml()}</div>
    <button class="btn ghost grow0" data-act="key-perm-cancel">取消</button>
    <button class="btn primary grow0" data-act="key-perm-save"${canSave ? "" : " disabled"}>保存</button>`;
}

function drawerKeyPolicy(keyId) {
  const k = curGateway().keys.find((x) => x.id === keyId);
  if (!k) return;
  const p = keyPolicyOf(k);
  keyPolicyDraft = JSON.parse(JSON.stringify(p));
  keyAcctQuery = "";
  state.drawer = { kind: "key-policy", id: keyId };
  openDrawer(keyPolicyHtml(), `权限设置 · ${k.name}`, keyPolicyFootHtml());
}

/* 只重画抽屉（不动底栏的输入焦点）。 */
function renderKeyPolicyDrawer() {
  if (!state.drawer || state.drawer.kind !== "key-policy") return;
  $("#drawer-body").innerHTML = keyPolicyHtml();
  const foot = $("#drawer-foot");
  if (foot) { foot.innerHTML = keyPolicyFootHtml(); foot.classList.add("show"); }
}

/* 从输入框读回上限（值 × 倍数）。 */
function readKeyLimit() {
  const q = keyPolicyDraft.quota;
  if (q.mode !== "limited") return;
  const input = $("#key-limit");
  const mul = $("#key-limit-mul");
  if (!input || !mul) return;
  q.limit = Math.max(0, Number(input.value || 0)) * Number(mul.value || 1);
}

/* ══════════════════════ 账号池：选号解释（2026-10-22 从 3ba8080^ 搬回源文件）══════════════════════
   原型里没有真实选号器，但下面这几个函数**复刻了真实算法的判定顺序**
   （已排除 > 禁用 > 账号级冷却 > 零积分 > 模型级冷却 > 在途占满 > 成本分层），
   而且是**纯派生**的：排除一个号 / 翻一个开关，结论立刻跟着变。
   ⇒ 「点一下就能看出网关会怎么选」在原型里是真的，不是写死的文案。 */

/** 秒 → `3m12s` / `48s`。冷却靠**墙钟**到期 ⇒ 必须显示剩余，只说「冷却中」等于让用户去猜。 */
function dur(sec) {
  const s = Math.max(0, Math.round(sec));
  return s >= 60 ? `${Math.floor(s / 60)}m${String(s % 60).padStart(2, "0")}s` : `${s}s`;
}

/** 互斥五态徽标（已排除 / 冷却 / 禁用 / 零积分 / 可用）。
 *  ★ 五态**逐条相加 = 条目数**，所以「可用」里绝不能再混进已排除的号 ——
 *  否则卡片说「4 可用」，用户却只能选中 3 个，数字与事实不符。 */
/* ★ 这里曾有一份**逐字重复**的 `poolStateBadge` 声明（2026-10-30 删除）：
   脚本作用域里同名 `function` 重复声明是 **SyntaxError** ⇒ 整份原型在浏览器里
   一行都不执行（页面只剩静态骨架）。门禁只做文本匹配，所以一直没红。 */
/** 本次「演示请求」用的模型：模型闸门的模型 > 第一个可用模型。
 *  ★ 不再给下拉选择：模型是**请求**的属性，不是网关的配置项。
 *  把它做成池卡上的选择器，会让人以为「网关有一个全局模型设置」—— 那是假控件。 */
function gwModelOf(g) {
  if (g.modelGate) return g.modelGate.model;
  const first = (g.models || []).find((m) => m.available);
  return first ? first.name : "";
}

/** 当前作用域的策略 —— 与后端 `AccountStrategy` 一一对应。 */
function gwModeOf(scope) {
  return state.gwMode[scope] || "auto";
}

/** 均匀抽签用的确定性 PRNG（xorshift32）。
 *  ★ 不用 `Math.random()`：原型要**可复现**（同一 seed 同一结果），否则断言只能靠运气。 */
function rollIndex(n, seed) {
  if (n <= 1) return 0;
  let x = (seed | 0) || 0x9e3779b9;
  x ^= x << 13; x ^= x >>> 17; x ^= x << 5;
  return Math.abs(x) % n;
}

/** 某账号对某模型的**跳过原因**（`null` = 可参与选号）。返回顺序即真实判据顺序。 */
function poolSkipReason(x, model, tried) {
  if (x.excluded) return { code: "excluded", text: "已排除（用户设置）" };
  if (x.state === "禁用") return { code: "disabled", text: "已禁用" };
  if (x.state === "冷却") return { code: "cooling", text: "账号级冷却" };
  if (x.state === "零积分") return { code: "no_credits", text: "零积分" };
  const mc = (x.modelCool || []).find((c) => c.model === model && c.remain > 0);
  if (mc) return { code: "model_cool", text: `${model} 模型冷却 ${dur(mc.remain)}` };
  if (x.inFlight >= x.maxInFlight) return { code: "in_flight", text: `在途 ${x.inFlight}/${x.maxInFlight} 已满` };
  /* `tried` 放最后：本轮试过的号若同时还有硬状态，说硬状态更有信息量。 */
  if (tried && tried.has(x.account)) return { code: "tried", text: "本轮已试过" };
  return null;
}

/** 池计数：前五项**互斥且穷尽**（相加 = 条目数）；后两项正交（可与「可用」重叠）。 */
function poolCounts(g) {
  const rows = g.pool || [];
  const c = { total: rows.length, available: 0, cooling: 0, disabled: 0, noCredits: 0, excluded: 0, modelCool: 0, inFlightFull: 0, low: 0 };
  rows.forEach((x) => {
    if (x.excluded) c.excluded += 1;
    else if (x.state === "冷却") c.cooling += 1;
    else if (x.state === "禁用") c.disabled += 1;
    else if (x.state === "零积分") c.noCredits += 1;
    else c.available += 1;
    if (!x.excluded && x.low) c.low += 1;
    if ((x.modelCool || []).some((m) => m.remain > 0)) c.modelCool += 1;
    if (!x.excluded && x.inFlight >= x.maxInFlight) c.inFlightFull += 1;
  });
  return c;
}

/** 本次请求的选号结论。四档：命中 / 模型暂停 / 只剩收费号 / 一个都没有。
 *
 *  `mode` 四档与真实策略对齐（后端是同一个枚举 `AccountStrategy`）：
 *  - `auto`        —— 自动择优（六因子权重 → 短名单 → 加权抽签）；
 *  - `max_credits` —— 按实时积分择优（候选内积分最高者）；
 *  - `random`      —— **均匀抽签**（不看权重，避免某个号被抽干）；
 *  - `pinned`      —— 显式指定（偏好，不可用时回落 auto，见 `relay::pick_with_preference`）。
 *  后三种**都不改变硬约束**：排除 / 禁用 / 冷却 / 模型冷却 / 在途满 / 成本分层照样生效。 */
function poolVerdict(g, model, opts) {
  const { payFallback, mode, tried, seed } = opts;
  const gate = g.modelGate;
  const rows = g.pool || [];
  const skipped = rows
    .map((x) => ({ account: x.account, reason: poolSkipReason(x, model, tried) }))
    .filter((x) => x.reason);
  const cands = rows.filter((x) => !poolSkipReason(x, model, tried));

  /* 模型级暂停**发生在选号之前**（真实实现里这一档短路整段轮换）：
     否则每个请求都要把每个账号各撞一遍 429，重试次数全耗在同一堵墙上。 */
  if (gate && gate.model === model && gate.phase === "paused") {
    return { blocked: "model_gate", skipped, cands, gate,
      why: `${model} 已被 ${gate.accounts} 个账号限流，整体暂停 ${dur(gate.remain)}` };
  }
  if (!cands.length) return { blocked: "none", skipped, cands, why: "没有可用账号" };

  /* 成本分层**硬过滤**（复刻真实算法：Free(0) > Unknown(1) > Paid(2)，只留最好的一层）。
     ★ `unknown` 必须单独一层：把「没观测过成本」当成「收费」会让新号永远上不了场
       —— 真实实现里 `CostTier::Unknown` 正是为了「保留被观测的机会」才存在的。 */
  const tierOf = (x) => (x.tier === "free" ? 0 : x.tier === "paid" ? 2 : 1);
  const bestTier = Math.min(...cands.map(tierOf));
  const layer = cands.filter((x) => tierOf(x) === bestTier);
  const layerName = ["免费层", "无观测层", "收费层"][bestTier];
  if (bestTier === 2 && !payFallback) {
    return { blocked: "paid_only", skipped, cands, why: "剩下的候选都是收费号，按设置拒绝（不会偷偷花积分）" };
  }
  /* 层内选择（**策略只影响这一层**，硬过滤在它之前）：
     - `random`      ⇒ 均匀抽签（先按账号名排序，保证同 seed 同结果）；
     - `max_credits` ⇒ 按积分降序；
     - 其它          ⇒ 按权重降序（真实实现是 Top-5 短名单内加权抽签，原型取确定值只为让结论可读）。 */
  if (mode === "random") {
    const stable = layer.slice().sort((a, b) => a.account.localeCompare(b.account));
    const hit = stable[rollIndex(stable.length, seed)];
    return { hit, pool: stable, skipped, cands, tier: bestTier, mode,
      why: `随机模式：${layerName} ${layer.length} 个候选均匀抽签（不看权重），这一跳抽到 ${hit.account}` };
  }
  const ordered = layer.slice().sort((a, b) => (mode === "max_credits" ? b.credits - a.credits : b.weight - a.weight));
  const hit = ordered[0];
  return {
    hit, pool: layer, skipped, cands, tier: bestTier, mode,
    why: bestTier === 2
      ? `免费层已无可用号 ⇒ 用收费号兜底（已开启）${mode === "max_credits" ? " · 按积分择优" : ""}`
      : mode === "max_credits"
        ? `${layerName} ${layer.length} 个候选，按实时积分择优（${fmt(hit.credits)} 积分最高）`
        : `${layerName} ${layer.length} 个候选，权重最高者命中`,
  };
}

/** 换号重试的预算与闸门阈值（与方案 §9 的默认值一致）。 */
const POOL_MAX_ROTATE = 3;
const POOL_GATE_THRESHOLD = 2;

/** 模拟**一轮完整请求**：选号 → 上游结果 → 失败写冷却 → 换号 → …（与真实 relay 同序）。
 *
 *  `willFail` 是演示用的失败注入：真实实现里「会不会 429」由上游决定，网关只能**事后**知道。
 *  它把用户最关心的两件事一次演出来：
 *    ① 失败后**确实会换到另一个符合条件的账号**（不是把同一堵墙撞 3 次）；
 *    ② 当同模型在多个账号上都失败时**停止换号**（再换也不会好，只会烧配额）。
 *
 *  ★ 每次换号都**按当前策略重新选号**，并把已试过的号排除 —— 所以「随机」模式下每次重抽、
 *    「积分择优」模式下取次高、「指定」模式下回落自动择优，三条路径在这里是同一段代码。 */
function poolSimulate(g, model, opts) {
  const steps = [];
  const tried = new Set();
  for (let attempt = 0; attempt < POOL_MAX_ROTATE; attempt++) {
    const v = poolVerdict(g, model, { ...opts, tried, seed: (opts.seed || 1) + attempt });
    if (!v.hit) { steps.push({ kind: "stop", text: v.why }); break; }
    const acc = v.hit;
    tried.add(acc.account);
    if (acc.willFail === "429") {
      acc.modelCool = (acc.modelCool || []).concat([{ model, remain: 60 }]);
      steps.push({ kind: "fail", account: acc.account, text: `429 6004（${model} 模型限流）→ 写模型冷却 60s → 换号` });
      const cooled = (g.pool || []).filter((x) => (x.modelCool || []).some((c) => c.model === model)).length;
      if (cooled >= POOL_GATE_THRESHOLD) {
        g.modelGate = { model, accounts: cooled, remain: 60, phase: "paused" };
        steps.push({ kind: "stop", text: `同一模型已在 ${cooled} 个账号上被限流 ⇒ 触发模型闸门，停止换号（第 ${attempt + 2} 次重试也不会好）` });
        break;
      }
      continue;
    }
    steps.push({ kind: "ok", account: acc.account, text: `200 OK（第 ${attempt + 1} 跳命中）` });
    break;
  }
  return steps;
}

/** 演示快照：**第一次**改动池状态前深拷贝一份，供「重置」还原。
 *  只拷池数据与闸门 —— 策略（指定 / 模式 / 兜底开关）属于用户设置，重置不该把它们也抹掉。 */
function poolSnapshot(g) {
  if (g.__snap) return;
  g.__snap = {
    pool: JSON.parse(JSON.stringify(g.pool || [])),
    gate: g.modelGate ? { ...g.modelGate } : null,
  };
}

/** 还原到快照。返回是否真的还原过（没改过就返回 false，由调用方给出不同提示）。 */
function poolReset(g) {
  if (!g.__snap) return false;
  g.pool = JSON.parse(JSON.stringify(g.__snap.pool));
  g.modelGate = g.__snap.gate ? { ...g.__snap.gate } : null;
  delete g.__snap;
  return true;
}

/** 跳过清单（每条都是「账号 + 一句人话」）。空表不渲染，避免出现一个空标题。 */
function poolSkipListHtml(skipped) {
  if (!skipped.length) return "";
  return `<ul>${skipped
    .map((s) => `<li>跳过 <code>${esc(s.account)}</code>：${esc(s.reason.text)}</li>`)
    .join("")}</ul>`;
}

/** 模型级暂停条。`paused` = 还在暂停；`recovered` = 半开试探已成功（可重置）。 */
function poolGateHtml(gate) {
  const paused = gate.phase !== "recovered";
  return `<div class="pool-gate${paused ? "" : " probe"}">
    <b>${esc(gate.model)} ${paused ? `在 ${gate.accounts} 个账号上被限流` : "已恢复"}</b>
    <span>${paused
      ? `该模型整体暂停 ${dur(gate.remain)} —— 到期后只放一个请求做半开试探，而不是到期瞬间把所有请求一起放上去`
      : "半开试探成功：只放了一个请求出去，成功后才放开全量（失败则退避加倍）"}</span>
    <div class="grow"></div>
    ${paused ? `<button class="btn xs" data-act="pool-probe|${esc(gate.model)}">立即试探</button>` : ""}
  </div>`;
}

/** 换号链路（点「模拟请求」后出现）。空表不渲染。 */
function poolChainHtml(steps) {
  if (!steps || !steps.length) return "";
  return `<div class="pool-explain" style="background:transparent;border:1px dashed var(--border)">
    <b>这一轮请求的换号链路</b>
    <ul>${steps
      .map((s) => `<li>${
        s.account
          ? `<code>${esc(s.account)}</code> → ${esc(s.text)}`
          : `<b>停</b>：${esc(s.text)}`
      }</li>`)
      .join("")}</ul>
    <div class="tiny muted">
      规则：每一跳都<b>按当前策略重新选号</b>，并把本轮试过的号排除（所以「随机」会重抽、「积分择优」取次高、「指定」会回落自动择优）。
      同模型在 ${POOL_GATE_THRESHOLD} 个账号上失败即判定为<b>模型级问题</b>，停止换号并整体暂停 —— 继续把第 3 次重试撞上去只会烧配额。
    </div>
  </div>`;
}

/** 账号池分区（独立网关）。 */
function poolSection(g) {
  const scope = state.scope;
  const model = gwModelOf(g);
  const mode = gwModeOf(scope);
  const pinned = mode === "pinned" ? state.pins[scope] || null : null;
  const payFallback = !!state.gwPayFallback[scope];
  /* ★ issue #129：按**产品线**取（见 `gwAutoFailover` 的注释）——WB 两个版本共用一份。 */
  const autoFailover = !!state.gwAutoFailover[curScope().platform];
  const seed = state.gwRoll[scope] || 1;
  const c = poolCounts(g);
  const v = poolVerdict(g, model, { payFallback, mode, seed });

  /* 排序：指定置顶（用户正在关注的那一行），排除沉底（不需要再操作）。 */
  const rows = (g.pool || []).slice().sort((a, b) => {
    const rank = (x) => (x.account === pinned ? 0 : x.excluded ? 2 : 1);
    return rank(a) - rank(b) || b.weight - a.weight;
  });

  const tiles = [
    { k: "可用", n: c.available, tone: c.available ? "t-ok" : "t-zero" },
    { k: "冷却", n: c.cooling, tone: c.cooling ? "t-warn" : "t-zero" },
    { k: "禁用", n: c.disabled, tone: c.disabled ? "t-bad" : "t-zero" },
    { k: "零积分", n: c.noCredits, tone: c.noCredits ? "t-warn" : "t-zero" },
    { k: "已排除", n: c.excluded, tone: c.excluded ? "t-bad" : "t-zero" },
  ];

  const gateBar = g.modelGate && g.modelGate.model === model ? poolGateHtml(g.modelGate) : "";

  const explain = v.hit
    ? `<div class="pool-explain">
        <b>下一轮请求会选中 ${esc(v.hit.account)}</b>
        <span class="tiny muted">（${esc(v.why)}）</span>
        ${poolSkipListHtml(v.skipped)}
      </div>`
    : `<div class="pool-explain">
        <span class="no">选不出账号：${esc(v.why)}</span>
        <div class="tiny muted">→ ${esc(
          v.blocked === "paid_only" ? "打开上面的「收费号兜底」，或等免费号冷却结束"
          : v.blocked === "model_gate" ? "等暂停结束（或点「立即试探」）；请求仍会按重试策略换号"
          : "去账号页补一个账号，或取消某些账号的排除")}</div>
        ${poolSkipListHtml(v.skipped)}
      </div>`;

  /* 「指定账号」下拉：四档**策略**收在同一个下拉里（与真实池卡 `AccountPoolCard` 同形）——
     不指定（自动择优）/ 按实时积分择优 / **随机** / 某个账号。四者在后端是同一个枚举
     `AccountStrategy{Current, Pinned, MaxCredits, Random}`，所以必须互斥、不能并列成多个控件。
     ★ 已排除的账号**置灰**：选它等于「指定一个永不使用的号」，两条规则直接打架。 */
  const pinValue = mode === "pinned" ? pinned || "" : `__${mode}__`;
  const pinOpts = [
    `<option value="__auto__"${pinValue === "__auto__" ? " selected" : ""}>不指定（自动择优）</option>`,
    `<option value="__max_credits__"${pinValue === "__max_credits__" ? " selected" : ""}>按实时积分择优（每次请求查询）</option>`,
    `<option value="__random__"${pinValue === "__random__" ? " selected" : ""}>随机（每次请求随机选，不看权重）</option>`,
  ]
    .concat(
      (g.pool || []).map(
        (x) => `<option value="${esc(x.account)}"${pinValue === x.account ? " selected" : ""}${x.excluded ? " disabled" : ""}>${esc(x.account)}${x.excluded ? "（已排除）" : ""}</option>`
      )
    )
    .join("");

  /* 护栏卡在池区**之上**：它决定「谁能被选」，是池的上游条件。 */
  return quotaCardHtml(g) + `<div class="cat-bar">
      <span class="tiny muted">指定账号</span>
      <select class="inp" data-gw-pin aria-label="指定账号">${pinOpts}</select>
      <div class="grow"></div>
      <button class="btn xs" data-act="pool-simulate" title="按当前策略跑一轮完整请求：选号 → 失败写冷却 → 换号 → …">模拟请求</button>
      <button class="btn ghost xs" data-act="pool-reset" title="把演示数据复位（含冷却、模型闸门、排除）">重置</button>
      <span class="tiny muted">收费号兜底</span>
      <button class="switch${payFallback ? " on" : ""}" data-act="pool-payfallback"
        role="switch" aria-checked="${payFallback}" aria-label="允许用收费号兜底"></button>
      <span class="tiny muted" title="一个账号在回复中途挂掉时，把这次失败变成「客户端可重试的错误」：客户端自动换号重跑整个步骤，你看到的是从头完整重写的回复。代价：已输出的部分作废、这一步再消耗一次额度。默认关 —— 它改变对外报错语义，属于行为变更。">账号故障时自动切换</span>
      <button class="switch${autoFailover ? " on" : ""}" data-act="pool-autofailover"
        role="switch" aria-checked="${autoFailover}" aria-label="账号故障时自动切换"></button>
    </div>
    <div class="kpi-row">${tiles
      .map((t) => `<div class="${t.tone}"><b>${t.n}</b><span>${t.k}</span></div>`)
      .join("")}</div>
    <p class="tiny muted" style="margin:0 2px 12px">
      前五格<b>互斥且穷尽</b>（相加 = ${c.total} 个条目）。模型冷却 ${c.modelCool} 个、在途已满 ${c.inFlightFull} 个是<b>正交标记</b>
      —— 一个号可以「可用，但只对这个模型限流」，也可以「可用，但此刻并发占满」，两者都不改变它的五态。
      当前演示请求的模型：<span class="mono">${esc(model)}</span>（模型属于请求，不是网关设置，故不提供选择器）。
    </p>
    ${gateBar}
    <div class="tbl-wrap"><table class="tbl">
      <thead><tr><th>账号</th><th>积分</th><th>权重</th><th>状态</th><th>模型冷却</th><th>在途</th><th style="width:150px">选号</th></tr></thead>
      <tbody>${rows.map((x) => {
        const cool = (x.modelCool || []).filter((m) => m.remain > 0);
        const full = x.inFlight >= x.maxInFlight;
        return `<tr${x.excluded ? ' class="row-off"' : ""}>
          <td><b>${esc(x.account)}</b>${x.account === pinned ? ` <span class="badge info">已指定</span>` : ""}
            ${x.sticky ? ` <span class="badge info" title="该账号持有本会话的粘性绑定">粘性</span>` : ""}
            ${x.excluded && x.excludedNote ? `<br><span class="tiny muted">${esc(x.excludedNote)}</span>` : ""}</td>
          <td class="num">${fmt(x.credits)}${x.low ? ` <span class="badge warn">余额偏低</span>` : ""}</td>
          <td class="num">${x.excluded ? "—" : x.weight}</td>
          <td>${poolStateBadge(x)}</td>
          <td>${cool.length
            ? cool.map((m) => `<span class="badge warn" title="${esc(m.model)} 剩余 ${dur(m.remain)}">${esc(m.model)} · ${dur(m.remain)}</span>`).join(" ")
            : `<span class="muted tiny">—</span>`}</td>
          <td class="num${full ? " full" : ""}" title="${full ? "已满：先排队等一个租约释放（最多 2s），超时才换号 —— 别把「此刻忙」误报成「这个号不可用」" : `在途 ${x.inFlight}/${x.maxInFlight}`}">${x.inFlight}/${x.maxInFlight}</td>
          <td>${x.excluded
            ? `<button class="btn xs" disabled title="已排除的账号不能作为上游">指定</button>
               <button class="btn ghost xs" data-act="pool-exclude|${esc(x.account)}">取消排除</button>`
            : x.account === pinned
              ? `<button class="btn xs" data-act="pin|">取消指定</button>
                 <button class="btn ghost xs" data-act="pool-exclude|${esc(x.account)}">排除</button>`
              : `<button class="btn xs" data-act="pin|${esc(x.account)}">指定</button>
                 <button class="btn ghost xs" data-act="pool-exclude|${esc(x.account)}">排除</button>`}</td>
        </tr>`;
      }).join("")}</tbody></table></div>
    ${explain}
    ${poolChainHtml(state.gwChain[scope])}
    <p class="tiny muted" style="margin:10px 2px 0">
      选号顺序：<b>模型级暂停</b> &gt; 策略（指定 / 积分择优 / 随机 / 自动）&gt; 粘性会话
      （硬过滤：排除 &gt; 禁用 &gt; 冷却 &gt; 模型冷却 &gt; 在途满 &gt; 成本分层）。
      <b>排除</b>是硬约束：自动选号、全冷却兜底、粘性、指定都不会用它；它<b>不等于禁用账号</b> —— 桌面端照常能用。
      <b>失败即换号</b>与策略无关：任何模式下失败都会写冷却、把该号加入本轮已试、再按同一策略重新选号。
    </p>`;
}

function viewGateway() {
  const g = GATEWAY[state.scope], p = curPlatform();
  /* ★ 网关页有**两个类型**（见 `GW_SECTIONS`）：独立网关 / 统一网关。
     左栏顶部切**类型**，下面切**该类型的分区** —— 两个类型共用同一套交互。
     `sub` 已按当前类型 fail-closed，下面所有分支都用它（不再直接用 `state.gwSub`）。
     ★ 2026-10-22：这套东西此前只存在于**手改的单文件原型**里，而单文件是生成产物
     ⇒ 一次 `npm run proto:single` 就全丢了。现已搬回本文件（源）。 */
  const unified = state.gwType === "unified";
  const sub = gwSubId();

  let main = "";
  if (unified) {
    if (sub === "u-ns") main = uniNsSection();
    else if (sub === "u-keys") main = uniKeysSection();
    else if (sub === "u-pool") main = uniPoolSection();
    else main = uniOverviewSection();
  } else if (sub === "overview") {
    /* 上游凭据失效 → 行内错误态 + 重试（用「校验」按钮可复现）。 */
    const errBlock = state.errors.gateway ? errorState({
      title: "上游账号凭据已失效",
      desc: "账号池中的上游凭据无法解密，网关将无法转发请求。",
      action: { label: "重试校验", act: "retry|gateway" },
    }) : "";
    main = `${errBlock}<section class="card">
      <div class="card-head"><h3>服务状态</h3><div class="grow"></div>
        <span class="badge ${g.enabled ? "ok" : ""}">${g.enabled ? "运行中" : "已停用"}</span></div>
      <div class="srow"><div class="lab"><b>启用本地网关</b><span>在 127.0.0.1 上提供 OpenAI / Anthropic 兼容接口</span></div>
        <button class="switch${g.enabled ? " on" : ""}" data-act="toggle|gw-enabled"></button></div>
      <div class="srow"><div class="lab"><b>接入地址</b><span class="mono">${g.baseUrl}/v1</span></div>
        <button class="btn sm" data-act="copy|${g.baseUrl}/v1">${ICON.copy}复制</button></div>
      <div class="srow"><div class="lab"><b>上游账号凭据</b><span>账号池读取上游凭据的有效性</span></div>
        <button class="btn sm" data-act="gw-verify">${ICON.refresh}校验</button></div>
      <div class="srow"><div class="lab"><b>可用模型</b><span>${g.models.filter((m) => m.available).length} 个</span></div>
        <button class="btn sm" data-act="gw-sub|models">查看</button></div>
      <div class="srow"><div class="lab"><b>账号池</b><span>${g.pool.length} 个条目</span></div>
        <button class="btn sm" data-act="gw-sub|pool">查看</button></div>
    </section>
    ${quickAccessHtml(g)}`;
  } else if (sub === "keys") {
    /* ★ 密钥三态动作：吊销（置标记）· 恢复（清标记 ⇒ **同一把 Key 重新可用**）· 删除（不可逆）。
       已吊销的行必须**同时**给出「恢复」与「删除」—— 只留删除，用户撤销一次误吊销就要
       删掉重建、再把所有客户端配置改一遍。真实组件 `gateway/api-key-table.tsx` 同形。

       ★ issue #76：表里多了**用量**与**权限**两列（原「累计请求」升级成「用量」——
       配额才是用户真正要看的数；「最后使用」并进名称的次行，**总列数不变**，不产生横向滚动）。
       权限用两枚可点 chip 表达，编辑走右侧抽屉（见 `keyPolicyHtml`）。 */
    main = g.keys.length ? `${keysBar(g.keys.length, g.keys.filter((k) => !k.revoked).length, "new-key")}
      <div class="tbl-wrap"><table class="tbl">
      <thead><tr>
        <th style="width:20%">名称</th>
        <th style="width:15%">密钥</th>
        <th style="width:7%">归属</th>
        <th style="width:21%">用量</th>
        <th style="width:16%">权限</th>
        <th style="width:7%">状态</th>
        <th style="width:132px"></th></tr></thead>
      <tbody>${g.keys.map((k) => {
        const p = keyPolicyOf(k);
        const lv = keyQuotaLevel(p.quota);
        const open = state.keyExpand === k.id;
        /* ★ 行整体可点（展开明细）—— 但**操作列不展开**：那里是按钮，
           点它们是动作，不是「想看详情」。用 `<td>` 上的 stop 传播实现。 */
        return `<tr class="krow${open ? " krow-open" : ""}${k.revoked ? " row-off" : ""}" data-act="key-expand|${k.id}">
        <td><b>${esc(k.name)}</b><br><span class="tiny muted nowrap">创建于 ${k.created} · 最后使用 ${esc(k.lastUsed)}</span></td>
        <td class="mono">${esc(k.masked)}</td>
        <td><span class="badge">${esc(k.scope)}</span></td>
        <td>${keyUsageHtml(k, p)}</td>
        <td>${keyPermChipsHtml(k, p)}</td>
        <td>${k.revoked ? `<span class="badge">已吊销</span>`
            : lv === "danger" ? `<span class="badge" style="color:var(--danger)">已用尽</span>`
            : lv === "warn" ? `<span class="badge" style="color:var(--warning)">接近上限</span>`
            : `<span class="badge ok">启用</span>`}</td>
        <td data-stop="1">${k.revoked
            ? `<button class="btn ghost xs" data-act="key-restore|${k.id}">恢复</button>
               <button class="btn ghost xs danger" data-act="key-delete|${k.id}">删除</button>`
            : `<button class="btn ghost xs" data-act="copy|${esc(k.masked)}">${ICON.copy}</button>
               <button class="btn ghost xs" data-act="revoke|${k.id}">${ICON.trash}</button>`}</td>
      </tr>
      ${open ? `<tr class="krow-detail-row"><td colspan="7">${keyRowDetailHtml(k, p)}</td></tr>` : ""}`; }).join("")}</tbody></table></div>
      <p class="tiny muted" style="margin:10px 2px 0">密钥明文只在创建时展示一次；此处永远只显示掩码。请求数为该密钥创建以来的<b>累计值</b>，与概览的「今日」口径不同。<b>吊销可逆</b>：已吊销的密钥仍留在表里，可「恢复」回启用态（库中存的是同一把 Key，明文未变，客户端无需改配置），也可「删除」清掉记录。<br>
      <b>用量配额</b>按这把密钥自己的消耗计（与账号积分无关）：单位可选 token 或请求数，周期可选不重置 / 每日 / 每周 / 自然月；<b>可访问账号</b>为「指定」时，这把密钥<b>不会</b>落到未勾选的账号上（白名单外不参与选号）。两枚 chip 可点，编辑在右侧抽屉里完成。</p>`
      : emptyBlock(ICON.key, "还没有密钥", "创建一个密钥后即可通过本地网关调用模型。",
          `<button class="btn primary" data-act="new-key">${ICON.plus}创建密钥</button>`);
  } else if (sub === "models") {
    const served = g.models.filter((m) => m.available && !m.disabled).length;
    const trae = curScope().platform === "trae";
    /* 降级链卡在「上下文策略」与「清单来源条」之间：
       前两者都是**策略**（怎么用这批模型），来源条必须紧贴表格（它说的是「这份清单从哪来」）。
       卡片默认展开 —— 它比下面的长表更需要被看见，用户不必滚到底才想起有这功能。 */
    main = `${trae ? maxModePolicyCard() : contextFixedCard()}${fallbackCard(g)}${catalogBar(g.catalog)}
    <div class="tbl-wrap"><table class="tbl">
      <thead><tr><th>模型</th><th>协议</th><th>归属</th><th>上下文</th><th>思考档位</th><th>积分倍率</th><th>上游状态</th><th style="width:124px">网关暴露</th></tr></thead>
      <tbody>${g.models.map((m) => `<tr${m.disabled ? ' class="row-off"' : ""}>
        <td class="mono"><b>${esc(m.name)}</b></td><td>${esc(m.provider)}</td><td>${esc(m.scope)}</td>
        <td>${contextCell(m)}</td><td>${effortCell(m)}</td><td>${creditsCell(m)}</td>
        <td>${m.available ? `<span class="badge ok">可用</span>` : `<span class="badge warn">不可用</span>`}</td>
        <td>${m.disabled
          ? `<span class="badge bad">已禁用</span> <button class="btn xs" data-act="model-enable|${esc(m.name)}|${esc(m.scope)}">启用</button>`
          : `<span class="badge ok">已暴露</span> <button class="btn xs" data-act="model-disable|${esc(m.name)}|${esc(m.scope)}">禁用</button>`}</td>
      </tr>`).join("")}</tbody></table></div>
      <p class="tiny muted" style="margin:10px 2px 0">
        禁用的模型<b>不会出现在 <span class="mono">/v1/models</span></b>，直接调用也会被拒绝并说明原因
        —— 两个出口同时生效，否则禁用就是假开关。当前暴露 <b>${served}</b> / ${g.models.length} 个。
      </p>`;
  } else if (sub === "pool") {
    /* 「显式指定」是选号优先级的第一级；指定是排他的，被指定的行置顶。
       ★ 账号池分区的**全部内容**收在 `poolSection()`：计数格 / 模型暂停条 / 表 / 选号解释 /
         失败明细，都在那儿按同一份池数据派生 —— 不在这里手写任何数字。 */
    main = poolSection(g);
  } else if (sub === "proxy") {
    main = proxyPanelHtml();
  } else {
    /* 列集按平台分化 —— 这是**数据差异**，不是形态差异（与真实
       `components/gateway/request-log.tsx` / `trae-request-log.tsx` 同一口径）：
       · WB：有「版本」（每条日志带 `region`）+「积分」（上游 `usage.credit`）；
       · Qoder：只有「积分」（上游逐请求回报 `usage.credits`，**复数**，无 region 维度）；
       · Trae：两者都没有 —— 它的上游不回报积分，画一列恒 0 等于宣称「Trae 免费」。 */
    const platform = curScope().platform;
    /* 平台标识是 `workbuddy`（不是 `wb`）—— 见 `PLATFORMS` 的键。 */
    const showRegion = platform === "workbuddy";
    const showCredit = platform !== "trae";
    /* 键名不同：WB 单数 `credit`、Qoder 复数 `credits`（Rust `record_request` 写的就是这个）。 */
    const creditOf = (l) => (platform === "qoder" ? l.credits : l.credit);
    const creditHint =
      "本次请求消耗的积分；0 表示上游未上报，不等于免费。逐条相加是请求口径，与「积分」页的余额口径可能不同（重试 / 多设备会重复计入）";
    main = `<div class="tbl-wrap"><table class="tbl">
      <thead><tr><th>时间</th>${showRegion ? "<th>版本</th>" : ""}<th>模型</th><th>上游账号</th><th>状态</th><th>耗时</th>${
        showCredit ? `<th class="num" title="${creditHint}">积分</th>` : ""
      }<th>Token</th></tr></thead>
      <tbody>${g.logs.map((l) => `<tr>
        <td class="mono muted nowrap">${l.time}</td>${
          showRegion ? `<td>${esc(l.region || "—")}</td>` : ""
        }<td class="mono">${esc(l.model)}</td><td>${esc(l.account)}</td>
        <td>${l.status === 200 ? `<span class="badge ok">200</span>` : l.status === 429 ? `<span class="badge warn">429</span>` : `<span class="badge bad">${l.status}</span>`}</td>
        <td class="num">${l.ms} ms</td>${
          showCredit ? `<td class="num">${fmtLogCredit(creditOf(l))}</td>` : ""
        }<td class="num">${l.tokens ? fmt(l.tokens) : "—"}</td>
      </tr>`).join("")}</tbody></table></div>`;
  }

  return `<div class="page">
    <div class="page-head">
      <div><h1>网关</h1><p>${unified
        ? "跨全部作用域 · 一个 provider 用遍全部平台与版本"
        : `${scopeLabel(state.scope)} · 把账号池暴露成 OpenAI / Anthropic 兼容接口`}</p></div>
      <div class="grow"></div>
      ${unified
        ? `<span class="badge warn" title="本网关跨全部作用域 —— 顶栏的作用域选择器对它不生效">跨全部作用域</span>`
        : `<span class="scope-chip">${p.mark}${scopeLabel(state.scope)}</span>`}
    </div>
    ${!unified && isClientless(curScope()) ? srvStripHtml("gateway") : ""}
    <div class="split">
      <div class="side-col">
        <div>
          <div class="gw-type-label" id="gw-type-label">网关类型</div>
          <div class="gw-type-seg" role="tablist" aria-labelledby="gw-type-label">
            ${GW_TYPES.map(([id, label]) => `<button role="tab" aria-selected="${state.gwType === id ? "true" : "false"}" class="${state.gwType === id ? "on" : ""}" data-act="gw-type|${id}">${label}</button>`).join("")}
          </div>
        </div>
        <nav class="subnav" aria-label="网关分区">${gwSections().map(([v, l]) => `<button class="${sub === v ? "on" : ""}" data-act="gw-sub|${v}">${l}</button>`).join("")}</nav>
      </div>
      <div class="split-main">${main}</div>
    </div>
  </div>`;
}

/* ══════════════════════ 会话工作台（PLAN §3.15）══════════════════════ */

/* 待同步会话组数（落后 + 分叉）—— 侧栏徽章用。 */
function sessionPendingCount() {
  return SESSION_GROUPS.filter((g) => sessionGroupStatus(g) !== "latest").length;
}

const SESSION_STATUS_META = {
  behind: { label: "待同步", cls: "warn" },
  diverge: { label: "有分歧", cls: "bad" },
  latest: { label: "已一致", cls: "ok" },
};

/* 状态筛选选项**按需出现**（§3.4 规则 1）：没有任何组处于该状态的选项不渲染。 */
function sessionFilterOptions(clientGroups) {
  const present = new Set(clientGroups.map((g) => sessionGroupStatus(g)));
  return [["all", "全部"], ["behind", "待同步"], ["diverge", "有分歧"], ["latest", "已一致"]]
    .filter(([v]) => v === "all" || present.has(v));
}

function viewSessions() {
  /* ★ 能力检查（§3.15 能力边界）：会话能力是**平台固有**的，当前只有 WorkBuddy 具备。
     Trae 经 URL 直达时给**结构化空态**并说明原因，
     **不能列出 WorkBuddy 的会话** —— 那会让用户以为"会话已经复制过来了"。 */
  if (!curPlatform().capabilities.includes("sessionCopy")) {
    const p = curPlatform();
    return `<div class="page">
      <div class="page-head">
        <div><h1>关联会话</h1><p>跨账号会话副本的关联与同步</p></div>
        <div class="grow"></div>
        <span class="scope-chip">${p.mark}${scopeLabel(state.scope)}</span>
      </div>
      ${emptyBlock(ICON.sessions, `${p.label} 暂不支持会话管理`,
        "会话复制依赖该平台自身的会话存储与云端归属机制，当前只有 WorkBuddy 具备该能力。",
        `<button class="btn sm" data-act="nav|accounts">去账号页</button>`)}
    </div>`;
  }

  const client = state.sessionClient;
  const groups = SESSION_GROUPS.filter((g) => g.client === client);
  const opts = sessionFilterOptions(groups);
  const filtered = groups.filter((g) => state.sessionFilter === "all" || sessionGroupStatus(g) === state.sessionFilter);
  const sorted = state.sessionSort === "oldest" ? [...filtered].reverse() : filtered;
  const active = SESSION_CLIENTS.find((c) => c.id === client);

  /* ★ 客户端 Tab 只在**多于 1 项**时渲染（§3.15.1）：
     只有单个选项的「切换器」是假控件 —— 本仓当前正是这种情况
     （会话复制只有 WorkBuddy 桌面）。退化成静态标题，功能一点不少。 */
  const tabs = SESSION_CLIENTS.length > 1
    ? `<div class="cli-tabs">${SESSION_CLIENTS.map((c) => {
        const n = SESSION_GROUPS.filter((g) => g.client === c.id).length;
        return `<button class="cli-tab${client === c.id ? " on" : ""}" data-act="sess-client|${c.id}">
          <span class="cli-mark">${c.mark}</span>
          <span class="cli-text"><b>${esc(c.label)}</b><i>${n} 组</i></span>
        </button>`;
      }).join("")}</div>`
    : "";

  const cards = sorted.map((g) => {
    const st = SESSION_STATUS_META[sessionGroupStatus(g)];
    return `<div class="sg-card" data-act="sess-open|${g.key}" tabindex="0" role="button" aria-label="打开会话组 ${esc(g.title)}">
      <div class="sg-head">
        <span class="badge ${st.cls}">${st.label}</span>
        <span class="tiny muted">${g.members.length} 个副本</span>
      </div>
      <h4>${esc(g.title)}</h4>
      <div class="tiny muted">${esc(g.updated)}</div>
    </div>`;
  }).join("");

  /* 空态二分（§3.4 规则 3）：真的没有 vs 被筛没了 —— 文案与出口都不同。 */
  const empty = groups.length === 0
    ? emptyBlock(ICON.sessions, "这个客户端还没有关联会话",
        "在账号页切换账号时勾选「复制会话」，复制过的会话会自动在这里建立关联。",
        `<button class="btn sm" data-act="nav|accounts">去账号页</button>`)
    : emptyBlock(ICON.search, "没有符合条件的会话",
        "当前筛选条件下没有会话组。",
        `<button class="btn sm" data-act="sess-filter|all">清除筛选</button>`);

  return `<div class="page">
    <div class="page-head">
      <div><h1>关联会话</h1><p>同一份会话在各账号里的副本 —— 谁落后、谁分叉、同步给谁</p></div>
      <div class="grow"></div>
      <span class="scope-chip">${curPlatform().mark}${scopeLabel(state.scope)}</span>
    </div>

    ${tabs}

    <div class="toolbar">
      <h2 class="tb-title">${esc(active ? active.label : "")} 会话 <span class="badge">${groups.length}</span></h2>
      <div class="grow"></div>
      <div class="seg sess-filter-seg">${opts.map(([v, l]) => `<button class="${state.sessionFilter === v ? "on" : ""}" data-act="sess-filter|${v}">${l}</button>`).join("")}</div>
      <div class="seg sess-sort-seg">
        <button class="${state.sessionSort === "recent" ? "on" : ""}" data-act="sess-sort|recent">最近更新</button>
        <button class="${state.sessionSort === "oldest" ? "on" : ""}" data-act="sess-sort|oldest">最早更新</button>
      </div>
      <!-- issue #87 · 会话导出 / 导入。导出**只读**（只写用户选的那个文件）；
           导入会先预览再确认 —— 写用户数据的东西不许一步到位。 -->
      <button class="btn" data-act="sess-export" title="把当前账号的全部会话导出成一个 JSON 包（备份 / 换机用）">${ICON.download}导出会话</button>
      <button class="btn ghost" data-act="sess-import" title="从导出的 JSON 包里恢复会话（只新增，不覆盖）">${ICON.upload}导入会话</button>
    </div>

    ${sorted.length ? `<div class="sg-grid">${cards}</div>` : empty}
  </div>`;
}

/* 会话关联图（§3.15.2）：共同旧版 → 各账号副本分支。
   每个副本显示**相对共同旧版的差异**，而不是只给时间戳（时间新 ≠ 内容新）。 */
function sessionGraphHtml(g) {
  const st = sessionGroupStatus(g);
  const branch = (m) => {
    const cls = m.state === "diverge" ? "bad" : m.state === "behind" ? "warn" : "ok";
    return `<div class="sgm">
      <div class="sgm-acct">${esc(m.account)}</div>
      <div class="sgm-delta"><span class="badge ${cls}">${esc(m.delta)}</span></div>
    </div>`;
  };
  return `
    <div class="sg-graph">
      <div class="sg-base"><span class="tiny muted">共同旧版</span><b>${esc(g.base)}</b></div>
      <div class="sg-branches">${g.members.map(branch).join("")}</div>
    </div>
    ${st === "diverge" ? `<div class="bk-warn" role="alert">检测到内容分歧：各副本都有各自的更新。统一前必须先选择保留哪一份。</div>` : ""}
    <div class="tiny muted" style="margin:8px 0">同步是<b>加法</b>：只把来源的新增内容追加到目标，不会删除目标已有的内容。</div>
    <div class="bk-actions">
      ${st === "diverge"
        ? `<button class="btn sm" data-act="sess-unify|${g.key}">选择保留哪一份…</button>`
        : `<button class="btn primary sm" data-act="sess-sync|${g.key}">同步到全部副本</button>`}
      <button class="btn ghost sm" data-act="sess-unlink|${g.key}">解除关联</button>
    </div>`;
}

/* ★★ P14 S4a · 插件侧「复制会话」抽屉（VS Code 插件 / CodeBuddy IDE）。
 *
 * ## 为什么**不**复用桌面版的迁移向导
 *
 * 两者模型根本不同：桌面版是跨账号**副本组**（有账本、可双向同步、有「谁落后 / 谁分叉」）；
 * 插件侧是**一次性单向复制**，副本**恒取新 id** ⇒ 构不成可同步的副本组。
 * 所以这里**没有**「同步 / 统一」两个动作 —— 它们只在副本组上才有意义。
 *
 * ## 三条诚实规则（每条都有断言）
 *
 * 1. **未检测到客户端**（`dataRoot === null`）与「这个账号没有会话」**文案与出口都不同**
 *    —— 压成一句「没有会话」就是把「你没装 / 没登录」说成「你确实没有会话」；
 * 2. `skipped > 0` 要**如实标注**有几个工作区索引读不出来，不假装「全都列在这儿了」；
 * 3. 目标账号**不含源账号自己**（自我复制无意义，后端也会拒）。
 *
 * ⚠️ 复制是**加法**：恒取新 id ⇒ 目标已有内容**一个字都不会被动**。
 * 这一点必须写在界面上 —— 用户最怕的正是「复制会不会覆盖我目标账号的会话」。
 */
function extSessionCopyHtml(accountId) {
  const s = curScope();
  const view = EXT_SESSIONS[state.extVariant];
  const source = s.accounts.find((a) => a.id === accountId);

  /* 规则 1：未检测到客户端 ⇒ **独立空态**（不是「没有会话」）。 */
  if (!view.dataRoot) {
    return `<div class="dsec" data-ext-state="missing">
      ${emptyBlock(ICON.sessions, "未检测到 VS Code 插件的数据目录",
        "本机没找到 CodeBuddyExtension 的数据目录。这与「这个账号没有会话」是**两件事** —— 请先在 VS Code 里登录一次插件。")}
    </div>`;
  }
  /* 规则 1（另一半）：装了客户端但账号没会话 ⇒ 另一段文案，并给出**数据目录**作为可核对的事实。 */
  if (!view.sessions.length) {
    return `<div class="dsec" data-ext-state="empty">
      ${emptyBlock(ICON.sessions, "这个账号在插件里还没有会话",
        `数据目录已找到：${esc(view.dataRoot)}`)}
    </div>`;
  }

  /* 目标候选 = **本区域里除源账号以外的全部账号**（不写死列表：
     写死会让「多了一个账号但选不到」这种缺陷看不见）。跨区域**不**给候选 ——
     插件侧没有跨版本数据通道。 */
  const targets = s.accounts.filter((x) => x.id !== accountId);
  const target = targets.find((a) => a.id === state.extTarget) || targets[0] || null;
  const picked = view.sessions.filter((x) => state.extPicked.has(x.id));

  const rows = view.sessions.map((x) => {
    const on = state.extPicked.has(x.id);
    return `<label class="ext-row" data-ext-session="${esc(x.id)}">
      <input type="checkbox" data-act="ext-sess|pick|${esc(x.id)}" ${on ? "checked" : ""} />
      <span class="grow"><b>${esc(x.title)}</b>
        <i class="tiny muted">${esc(x.workspaceHash)} · ${esc(x.updated)}${x.hasHistory ? "" : " · 无正文"}</i></span>
    </label>`;
  }).join("");

  const targetBtns = targets.map((a) => `<button class="opt${target && target.id === a.id ? " on" : ""}"
    data-act="ext-sess|target|${a.id}">${esc(a.name)}</button>`).join("");

  return `<div class="dsec" data-ext-state="ok">
    <div class="kv"><span class="k">来源账号</span><span class="v">${esc(source ? source.name : accountId)}</span></div>
    <div class="kv"><span class="k">数据目录</span><span class="v tiny muted" style="word-break:break-all">${esc(view.dataRoot)}</span></div>
    ${view.skipped > 0
      ? `<p class="tiny" style="color:var(--warning);margin:4px 0" data-ext-skipped="${view.skipped}">
          有 ${view.skipped} 个工作区索引读不出来，这些工作区里的会话**没有列在这里**。</p>`
      : ""}
  </div>

  <div class="dsec">
    <h4>选择要复制的会话 <span class="badge">${view.sessions.length}</span></h4>
    <div class="row" style="gap:6px;margin-bottom:6px">
      <button class="btn ghost sm" data-act="ext-sess|all">${picked.length === view.sessions.length ? "全不选" : "全选"}</button>
    </div>
    <div class="ext-list">${rows}</div>
  </div>

  <div class="dsec">
    <h4>复制到</h4>
    <div class="row wrap">${targetBtns || `<span class="tiny muted">本区域没有其它账号可作为目标。</span>`}</div>
    <p class="tiny muted" style="margin:6px 0 0">副本会**新建**会话（新 id）—— 目标账号原有的会话**一个字都不会被动**。</p>
    <button class="btn primary" data-act="ext-sess|copy" ${picked.length && target ? "" : "disabled"}>
      ${ICON.arrowRight}复制 ${picked.length} 个会话${target ? ` 到 ${esc(target.name)}` : ""}
    </button>
    ${picked.length ? "" : `<p class="tiny muted" style="margin:4px 0 0">先勾选要复制的会话。</p>`}
  </div>`;
}

function drawerExtSessionCopy(accountId) {
  const view = EXT_SESSIONS[state.extVariant];
  state.drawer = { kind: "ext-sessions", id: accountId };
  /* 默认**全选**：复制是加法（新 id、不覆盖）⇒ 默认带走全部是安全且省事的。 */
  state.extPicked = new Set(view.sessions.map((x) => x.id));
  const a = curScope().accounts.find((x) => x.id === accountId);
  openDrawer(extSessionCopyHtml(accountId), `插件会话 · ${a ? a.name : accountId}`);
}

/** 只重画抽屉**内容**（不重跑 `drawerExtSessionCopy` —— 那会把勾选重置成全选）。 */
function renderExtDrawer() {
  if (!state.drawer || state.drawer.kind !== "ext-sessions") return;
  $("#drawer-body").innerHTML = extSessionCopyHtml(state.drawer.id);
}

function drawerSession(key) {
  const g = SESSION_GROUPS.find((x) => x.key === key);
  if (!g) return;
  openDrawer(sessionGraphHtml(g), `会话 · ${g.title}`);
}

/* ══════════════════════ 设置 ══════════════════════ */
/* issue #122 · 每个设置分区的**作用域归属**。
   判据（与真实现 `SETTINGS_SCOPE` 同一条）：看该分区的读写命令里有没有 scope / region。
   全局 = 改一次对所有作用域生效；作用域 = 每个作用域各有一份。
   ★ 用户的原话是「看起来不清楚哪些是改了影响所有作用域的」—— 这一条就是回答它。 */
const SETTINGS_SCOPE = {
  general: "global", account: "scoped", checkin: "global", gateway: "scoped",
  schedule: "global", client: "scoped", cli: "global",
  diagnostics: "global", logs: "global", backup: "global",
};

function viewSettings() {
  const p = curPlatform();
  const group = SETTINGS.find((s) => s.id === state.setSub);
  const scopeKind = SETTINGS_SCOPE[group.id] || "global";
  return `<div class="page">
    <div class="page-head">
      <div><h1>${scopeLabel(state.scope)}作用域设置</h1><p>按主题分区，不再是一屏长滚动</p></div>
      <div class="grow"></div>
      <span class="scope-chip">${p.mark}${scopeLabel(state.scope)}</span>
    </div>
    <div class="split">
      <nav class="subnav">${SETTINGS.map((s) => `<button class="${state.setSub === s.id ? "on" : ""}" data-act="set-sub|${s.id}">${s.label}</button>`).join("")}</nav>
      <div class="split-main">
        <div class="scope-note" data-settings-scope="${scopeKind}">
          <span>${scopeKind === "global"
            ? "全局设置 · 对所有作用域生效，切换作用域不会改变它"
            : `仅影响当前作用域（${scopeLabel(state.scope)}）· 其他作用域有各自的设置`}</span>
        </div>
        ${group.kind === "backup" ? viewBackup()
          : group.kind === "cli" ? viewCliIntegration()
          : group.groups.map((g) => {
          const rows = g.rows.filter((r) => !r.cap || p.capabilities.includes(r.cap));
          if (!rows.length) return "";
          return `<section class="card">
            <div class="card-head"><h3>${esc(g.title)}</h3></div>
            ${rows.map((r) => settingsRow(r)).join("")}
            ${g.foot === "jitter" ? jitterPreviewHtml() : ""}
          </section>`;
        }).join("")}
      </div>
    </div>
  </div>`;
}

/* ══════════════════════ CodeBuddy CLI 接入方式（issue #109）══════════════════════
 *
 * ## 为什么它是「二选一」，而不是再加一个功能开关
 *
 * CLI 的凭据只有**一份**（`~/.codebuddy/settings.json`），两条路都要写它：
 *   · 直连上游：本工具写**上游 token**（`CODEBUDDY_AUTH_TOKEN` / `apiKeyHelper`），
 *     选号由本工具的自动轮换决定；
 *   · 走本机网关：本工具写**网关 Key**（`CODEBUDDY_BASE_URL` / `CODEBUDDY_API_KEY`），
 *     选号由网关**按模型**决定（某个模型限流时自动换号）。
 *
 * 混用 ⇒ CLI 把**上游 token** 发到本机网关 ⇒ 401；而轮换每轮又重写一次 settings
 * ⇒ 表现为**时好时坏**，症状正像「API 密钥无效」（issue #106 那类观感）。
 *
 * 所以这块 UI 必须满足三条：① 同一时刻只选一个；② 切换要显式告知代价；③ 当前状态一眼可见。
 *
 * ## 与账号卡 `cliControl` 的分工（容易混）
 *
 * 账号卡那个是「**按账号**切 CLI 的默认账号」（逐账号动作，需要客户端在运行）；
 * 这里是「**凭据从哪来**」（全局一次性）。网关模式下前者失效 —— 选号已经不归本工具了。
 *
 * ## 冲突态不是错误
 *
 * 当 settings 里已有网关地址、用户还想点「直连上游」时，**禁用而不是报错**：
 * 后端会拒绝（PR #114 的护栏），但让用户点了才看到报错是下策。文案刻意写
 * 「这不是错误，是护栏」+「混用会时好时坏」—— 后半句是关键，那是它最难查的地方。
 */

/** 模型下拉的候选。真实实现读网关 `/v1/models`（当前启用的命名空间），原型写死三个。 */
/* ══════════════════════ CodeBuddy CLI 接入方式（issue #109）══════════════════════
 *
 * ## 这块 UI 的本质
 *
 * 不是「一个功能入口」，而是 **CLI 的凭据通道二选一**：`~/.codebuddy/settings.json`
 * 只有一份，两条路都要写它。
 *   · 直连上游：本工具写**上游 token**，选号由本工具的轮换决定（按账号、按积分到期）；
 *   · 走本机网关：本工具写**网关 Key**，选号由网关按模型决定（一个模型限流只影响它自己）。
 *
 * 混用 ⇒ CLI 把上游 token 发到本机网关 ⇒ 401；轮换每轮又重写一次 ⇒ **时好时坏**。
 *
 * ## 为什么是「状态条 + 两张模式卡」，而不是一个分段器（设计判断）
 *
 * 上一版把它做成了 `.srow` 里一条 `.seg`（直连 / 网关），与「主题：跟随系统 / 浅色 / 深色」
 * 同一视觉权重。那是**错的语义**：
 *   ① 分段器表达的是「同一个东西的不同取值」，可随时来回切、无代价；
 *      而这里是**两套不同的凭据通道**，切换会清 token、关轮换、且要重启 CLI 才生效。
 *   ② 分段器只能写名字。而用户选哪条路的依据是**能力差异**（按账号切 vs 按模型切），
 *      这个差异必须在选项上**并列可见**，不能藏在说明文字里。
 *   ③ 打开这页的第一个问题是「我现在是什么状态」，不是「我能改什么」——
 *      所以状态条置顶，且要回答「生效了吗」。
 *
 * 因此：
 *   · **状态条**（置顶）：一句话说清「现在走哪条路 / 谁在选号」，右侧给生效态
 *     （`已生效` / `待重启 CLI`）。env 不热重载，用户最容易在这里误判「没生效」。
 *   · **两张模式卡**（并列）：名称 + 一句价值主张 + **✓/— 能力对比（左右对齐，可横比）** + 动作。
 *     当前那张标「当前」且动作位是 disabled 的「已启用」；另一张给「切换到此模式」。
 *   · **切换走向导**（抽屉）：低频高影响的操作，先列代价、再选默认模型、最后执行。
 *   · **高级折叠**：默认模型与 Key 是低频项，收起来，不占主视线。
 *
 * ## 冲突态不是「禁用 + 一段话」
 *
 * 检测到 settings 已被外部改成网关地址时：把**状态条变成警示条**，并给出**唯一出路**
 * （「接管网关配置」）。只禁用「直连上游」按钮而不给下一步，用户会卡在原地。
 */

/** 两条通道的**能力矩阵** —— 两卡并列展示，选哪条路的依据就在这里。 */
const CLI_MODES = [
  {
    id: "direct",
    name: "直连上游",
    tagline: "本工具管理凭据，并按积分到期选号",
    icon: "key",
    caps: [
      ["按账号切换（积分到期优先）", true],
      ["自动轮换 / 到期提醒", true],
      ["某个模型限流时自动换号", false],
    ],
  },
  {
    id: "gateway",
    name: "走本机网关",
    tagline: "CLI 指向本机网关，由网关按模型选号",
    icon: "route",
    caps: [
      ["某个模型限流时自动换号", true],
      ["按模型统计用量与成本", true],
      ["按账号指定", false],
    ],
    recommended: true,
  },
];

const CLI_MODELS = ["", "glm-5.3", "deepseek-v4-flash", "claude-sonnet-4.5"];

/* 图标用 inline SVG：全局 `svg { stroke: currentColor; fill: none }` 已定义，
   所以这里只写路径，颜色自动跟随文字色。 */
const CLI_ICON = {
  key: '<svg viewBox="0 0 24 24"><circle cx="8.5" cy="15.5" r="3.5"/><path d="M11 13l7.5-7.5 2.5 2.5-7.5 7.5"/></svg>',
  route: '<svg viewBox="0 0 24 24"><circle cx="6" cy="6" r="2"/><circle cx="18" cy="18" r="2"/><path d="M8 6h5a5 5 0 0 1 5 5v5"/></svg>',
  check: '<svg viewBox="0 0 24 24"><path d="M4 12.5l5 5L20 6.5"/></svg>',
  dash: '<svg viewBox="0 0 24 24"><path d="M5 12h14"/></svg>',
};

function viewCliIntegration() {
  const c = state.cli;
  const gateway = c.mode === "gateway";
  /* 冲突 = settings 里已有网关地址（外部改的），而当前 mode 还是直连。 */
  const blocked = c.foreignGateway && !gateway;

  /* ── 状态条：先回答「我现在是什么状态 / 生效了吗」 ── */
  const strip = blocked
    ? `<div class="mode-strip warn" role="status">
        <span class="ms-ico">${CLI_ICON.route}</span>
        <div class="ms-main">
          <b>检测到 settings 已指向本机网关（<span class="mono">127.0.0.1:57891</span>）</b>
          <span>「直连上游」暂时不可选：再写上游 token，CLI 会把 token 发到网关 ⇒ 401，而且轮换每轮重写一次 ⇒ <b>时好时坏</b>。这不是错误，是护栏。</span>
        </div>
        <button class="btn primary" data-act="cli-mode|gateway">接管网关配置</button>
      </div>`
    : `<div class="mode-strip ${gateway ? "info" : "ok"}" role="status">
        <span class="ms-ico">${CLI_ICON[gateway ? "route" : "key"]}</span>
        <div class="ms-main">
          <b>${gateway ? "走本机网关" : "直连上游"}<span class="ms-sep">·</span>${gateway ? "由网关按模型选号" : "由本工具按积分到期选号"}</b>
          <span>${gateway
            ? "CLI 的请求打到 <span class=\"mono\">127.0.0.1:57891</span>，凭据是一把专用网关 Key"
            : "上游 token 写在 <span class=\"mono\">~/.codebuddy/settings.json</span>，由本工具维护"}</span>
        </div>
        ${c.pendingRestart
          ? `<span class="badge warn" title="env 不热重载">待重启 CLI</span>`
          : `<span class="badge ok">已生效</span>`}
      </div>`;

  /* ── 两张模式卡：能力并列可比 ── */
  const card = (m) => {
    const on = c.mode === m.id;
    const dis = blocked && m.id === "direct";
    return `<div class="mode-card${on ? " on" : ""}${dis ? " off" : ""}">
      <div class="mc-head">
        <span class="mc-ico">${CLI_ICON[m.icon]}</span>
        <div class="mc-ttl">
          <div class="mc-name">${m.name}${m.recommended && !on ? ' <span class="badge info">推荐</span>' : ""}</div>
          <div class="mc-tag">${m.tagline}</div>
        </div>
        ${on ? '<span class="badge ok mc-cur">当前</span>' : ""}
      </div>
      <ul class="cap">
        ${m.caps
          .map(([text, yes]) => `<li class="${yes ? "yes" : "no"}">${yes ? CLI_ICON.check : CLI_ICON.dash}<span>${text}</span></li>`)
          .join("")}
      </ul>
      <div class="mc-foot">
        ${on
          ? '<button class="btn ghost" disabled>已启用</button>'
          : `<button class="btn${m.recommended ? " primary" : ""}" data-act="cli-mode|${m.id}"${dis ? " disabled" : ""}>切换到此模式</button>`}
      </div>
    </div>`;
  };

  /* ── 高级（折叠）：默认模型与 Key 是低频项 ── */
  const adv = `<section class="card">
    <button class="adv-toggle" data-act="cli-advanced" aria-expanded="${c.advanced ? "true" : "false"}">
      <span class="adv-caret">${c.advanced ? "▾" : "▸"}</span>高级
      <span class="tiny muted">默认模型 · CLI 专用 Key</span>
    </button>
    ${c.advanced
      ? `<div class="adv-body">
          <div class="srow">
            <div class="lab"><b>默认模型</b><span>留空 = 由 CLI 自己决定；固定模型会让「按模型选号」失去一半意义</span></div>
            <select class="inp" data-act="cli-model">
              ${CLI_MODELS.map((m) => `<option value="${esc(m)}"${c.model === m ? " selected" : ""}>${m === "" ? "留空 · 由 CLI 自己决定" : esc(m)}</option>`).join("")}
            </select>
          </div>
          <div class="srow">
            <div class="lab"><b>CLI 专用 Key</b><span>${gateway ? "切换时自动创建，网关页可吊销" : "切到网关模式时才会创建"}</span></div>
            ${gateway
              ? '<span class="mono">sk-wb-a1b2••••••••9f3c</span>'
              : '<span class="muted tiny">—</span>'}
          </div>
          ${gateway
            ? `<div class="srow">
                <div class="lab"><b>自动轮换</b><span>选号已交给网关；轮换每轮都会把网关 Key 覆盖回去，故已关闭</span></div>
                <span class="badge warn">已关闭</span>
              </div>`
            : ""}
        </div>`
      : ""}
  </section>`;

  /* 演示开关（**仅原型**）：真实实现里这个状态由后端 `status().gatewayMode` 给出。 */
  const demo = `<section class="card">
    <div class="srow">
      <div class="lab"><b>演示：模拟「settings 已被外部改成网关地址」</b><span>仅原型可见 —— 用来看冲突态（状态条变警示 + 只留一条出路）</span></div>
      <button class="switch${c.foreignGateway ? " on" : ""}" data-act="cli-demo-foreign" aria-label="演示开关"></button>
    </div>
  </section>`;

  return `${strip}
  <section class="card">
    <div class="card-head"><h3>接入方式</h3><span class="grow"></span>
      <span class="tiny muted">两者互斥，切换会重写 settings.json</span>
    </div>
    <div class="mode-cards">${CLI_MODES.map(card).join("")}</div>
  </section>
  ${adv}
  ${demo}`;
}

/**
 * 切换向导（抽屉）：先列代价 → 再选默认模型 → 最后执行。
 *
 * 为什么是向导而不是一个确认框：这次切换会**清掉上游 token**（不可见的破坏性操作），
 * 还要选一个可能长期生效的默认模型。两件事挤在一个「确定/取消」里，用户只会点确定。
 */
function drawerCliConfirm(target) {
  const toGateway = target === "gateway";
  const c = state.cli;
  const body = toGateway
    ? `<p class="tiny muted" style="margin:0 0 8px">会改写 <code>~/.codebuddy/settings.json</code>：</p>
       <ul class="notes">
         <li>写入网关地址 <span class="mono">http://127.0.0.1:57891</span> 与一把新 Key（列表里叫「CodeBuddy CLI（网关）」）</li>
         <li><b>清掉</b>现有的上游 token 与 <code>apiKeyHelper</code></li>
         <li><b>关闭自动轮换</b>（选号改由网关负责）</li>
       </ul>
       <div class="srow" style="padding:12px 0 0;border:0">
         <div class="lab"><b>默认模型</b><span>留空 = 由 CLI 自己决定（推荐）</span></div>
         <select class="inp" id="cli-wiz-model">
           ${CLI_MODELS.map((m) => `<option value="${esc(m)}"${c.model === m ? " selected" : ""}>${m === "" ? "留空 · 由 CLI 自己决定" : esc(m)}</option>`).join("")}
         </select>
       </div>
       <div class="note-warn">改完需要<b>重启终端与 CodeBuddy CLI</b> 才生效（环境变量不热重载）。<br>
         上游 token 只是不再写进 settings，<b>账号库里仍有</b> —— 想切回来点「直连上游」即可，不需要重新登录。</div>`
    : `<p class="tiny muted" style="margin:0 0 8px">会改写 <code>~/.codebuddy/settings.json</code>：</p>
       <ul class="notes">
         <li><b>删掉</b>网关地址、CLI 专用 Key 与 <code>CODEBUDDY_MODEL</code></li>
         <li>重新写入当前账号的上游 token（或恢复 <code>apiKeyHelper</code>）</li>
         <li><b>重新开启自动轮换</b>（选号回到本工具）</li>
       </ul>
       <div class="note-ok">切回后由本工具按积分到期择优换号；网关里那把「CodeBuddy CLI（网关）」Key 会保留，
         你可以在网关页自行吊销。</div>`;

  openDrawer(
    body,
    toGateway ? "切到「走本机网关」？" : "切回「直连上游」？",
    `<div class="tiny muted" style="flex:1;min-width:0">动的是用户级配置文件，确认后立即写入</div>
     <button class="btn ghost grow0" data-act="drawer-cancel">取消</button>
     <button class="btn primary grow0" data-act="cli-confirm|${target}">确认切换</button>`,
  );
}

function settingsRow(r) {
  /* 抖动行自带「开关 + 幅度分段器」，形态与普通 switch 行不同，故整体交给渲染函数。 */
  if (r.type === "jitter") return jitterRowHtml();
  const label = `<div class="lab"><b>${esc(r.label)}</b><span>${esc(r.desc || "")}</span></div>`;
  let ctl = "";
  if (r.type === "switch") ctl = `<button class="switch${r.value ? " on" : ""}" data-act="toggle|${esc(r.label)}"></button>`;
  else if (r.type === "select") ctl = `<select class="inp" data-act="noop">${r.options.map((o) => `<option${o === r.value ? " selected" : ""}>${esc(o)}</option>`).join("")}</select>`;
  else if (r.type === "number" || r.type === "time") ctl = `<input class="inp" type="${r.type === "time" ? "time" : "text"}" value="${esc(r.value)}"${r.bind ? ` data-bind="${esc(r.bind)}"` : ""} />`;
  else if (r.type === "button") ctl = `<button class="btn sm danger" data-act="setting-action|${esc(r.label)}">${esc(r.value)}</button>`;
  else ctl = `<span class="mono muted">${esc(r.value)}</span>`;
  return `<div class="srow">${label}${ctl}</div>`;
}

/* ══════════════════════ 随机抖动（签到执行时刻）══════════════════════
 *
 * 需求（issue #27 的另一支）：给「执行时刻」加一个开关，打开后每次触发在该时刻
 * 前后随机偏移一点，避免每天都精确落在同一分钟。
 *
 * 原型要回答的问题不是「能不能抖」，而是**抖了之后用户看得懂吗**：
 *   · 开/关的差异必须一眼可见（预览直接给出未来三次的真实时刻与偏移量）；
 *   · 偏移必须**可复现** —— 同一 (日期, 幅度) 永远得到同一时刻，否则用户没法解释
 *     「今天为什么这个点签的」，测试也没法断言。故这里用确定性派生，不用 Math.random。
 */

/** 幅度三档（分钟）。只给三档：原型验证的是「开关是否被理解」，不是参数空间。 */
const JITTER_STEPS = [5, 15, 30];

/** 「执行时刻」的当前值（预览基准点）。取自 SETTINGS，避免与上面那一行漂移。 */
function checkinBaseTime() {
  const group = SETTINGS.find((s) => s.id === "checkin");
  const row = group && group.groups.flatMap((g) => g.rows).find((r) => r.type === "time");
  return (row && row.value) || "08:00";
}

/**
 * 抖动偏移（分钟）：由 (日期, 幅度) 派生的**确定性**伪随机，落在 [-max, +max]。
 *
 * 用 FNV-1a 而不是 `Math.random()`：真实实现同样要按 (任务, 日期) 派生偏移
 * （随机源会让「同一份配置两次运行结果不同」，排程不可复现、测试无法断言）。
 * 原型的数字因此与将来后端算出的形状一致 —— 只是这里的哈希写在前端便于演示。
 */
function jitterOffset(dateStr, max) {
  let h = 2166136261;
  for (let i = 0; i < dateStr.length; i += 1) {
    h ^= dateStr.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return ((h >>> 0) % (max * 2 + 1)) - max;
}

/** `"08:00"` + n 分钟 → `"07:52"`；跨零点回绕，绝不产出 `24:xx`。 */
function shiftTime(hhmm, minutes) {
  const [h, m] = hhmm.split(":").map(Number);
  const total = (((h * 60 + m + minutes) % 1440) + 1440) % 1440;
  return `${String(Math.floor(total / 60)).padStart(2, "0")}:${String(total % 60).padStart(2, "0")}`;
}

/** 演示用的三天：**固定日期**，保证截图与评审看到的是同一组数字。 */
const JITTER_DAYS = [
  { iso: "2026-10-17", label: "今天" },
  { iso: "2026-10-18", label: "明天" },
  { iso: "2026-10-19", label: "后天" },
];

/** 设置行：开关 + （开启时）幅度分段器。 */
function jitterRowHtml() {
  const j = state.jitter;
  const seg = j.on
    ? `<div class="seg" role="group" aria-label="抖动幅度">${JITTER_STEPS.map(
        (m) =>
          `<button class="${j.minutes === m ? "on" : ""}" data-act="jitter-range|${m}" aria-pressed="${j.minutes === m}">±${m} 分</button>`,
      ).join("")}</div>`
    : "";
  return `<div class="srow">
    <div class="lab">
      <b>随机抖动 <i class="badge info">新增</i></b>
      <span>${
        j.on
          ? `每次触发在 <b>${esc(checkinBaseTime())}</b> 前后 <b>±${j.minutes} 分钟</b>内偏移（每天不同，同一天恒定）`
          : "关闭时严格按「执行时刻」准点触发（当前行为，默认）"
      }</span>
    </div>
    ${seg}
    <button class="switch${j.on ? " on" : ""}" role="switch" aria-checked="${j.on}"
      aria-label="随机抖动" data-act="jitter-toggle"></button>
  </div>`;
}

/** 预览：未来三次触发的真实时刻 + 偏移量。开关关掉时三格都是准点，差异一眼可见。 */
function jitterPreviewHtml() {
  const j = state.jitter;
  const base = checkinBaseTime();
  const cells = JITTER_DAYS.map(({ iso, label }) => {
    const off = j.on ? jitterOffset(iso, j.minutes) : 0;
    const delta = off === 0 ? "准点" : `${off > 0 ? "+" : "−"}${Math.abs(off)} 分`;
    return `<span class="jcell">
      <i>${label}</i>
      <b class="mono">${shiftTime(base, off)}</b>
      <em class="${off === 0 ? "" : "hit"}">${delta}</em>
    </span>`;
  }).join("");
  return `<div class="jitter-preview">
    <span class="tiny muted">${
      j.on ? `未来三次触发（基准 ${base}，±${j.minutes} 分钟）` : `未来三次触发（基准 ${base}，抖动已关闭）`
    }</span>
    <div class="jcells">${cells}</div>
    <p class="tiny muted jnote">偏移由 (日期, 幅度) 派生：同一组合永远得到同一时刻 —— 刷新、重启都不会漂移，便于排查「今天为什么是这个点签的」。</p>
  </div>`;
}

/* ══════════════════════ 全局备份与恢复（PLAN §3.14）══════════════════════ */

/* parts 懒初始化 = 默认「全部作用域 × 全部内容」，与 §3.14 的默认全选一致。 */
function backupParts() {
  if (!Object.keys(state.backup.parts).length) {
    for (const s of BACKUP_SECTIONS) state.backup.parts[s.id] = { accounts: true, config: true, gateway: true };
  }
  return state.backup.parts;
}

/* 预估体积与条目数：**全部由已勾选的分区推导**，不写死（§3.10 第 1 条）。 */
function backupEstimate() {
  const parts = backupParts();
  let bytes = BACKUP_BYTES.base, accounts = 0, scopes = 0, configs = 0, keys = 0;
  for (const s of BACKUP_SECTIONS) {
    const p = parts[s.id];
    if (p.accounts || p.config || p.gateway) scopes += 1;
    if (p.accounts) { accounts += s.accounts; bytes += s.accounts * BACKUP_BYTES.account; }
    if (p.config) { configs += s.configs; bytes += s.configs * BACKUP_BYTES.config; }
    if (p.gateway) { keys += s.gatewayKeys; bytes += s.gatewayKeys * BACKUP_BYTES.gatewayKey; }
  }
  if (state.backup.creds) bytes += accounts * BACKUP_BYTES.credential;
  return { bytes, accounts, scopes, configs, keys };
}

function viewBackup() {
  const b = state.backup;
  const parts = backupParts();
  const est = backupEstimate();

  const rows = BACKUP_SECTIONS.map((s) => {
    const p = parts[s.id];
    const all = p.accounts && p.config && p.gateway;
    const none = !p.accounts && !p.config && !p.gateway;
    const tri = all ? "on" : none ? "" : "mixed";
    const cell = (key, label, count) =>
      `<span class="bk-part">
        <button class="check${p[key] ? " on" : ""}" data-act="bk-part|${s.id}|${key}"
          role="checkbox" aria-checked="${p[key] ? "true" : "false"}"
          aria-label="${esc(s.label)} 的${label}">${p[key] ? ICON.check : ""}</button>
        <span class="bk-lab">${label}<i class="tiny muted"> ${count}</i></span>
      </span>`;
    return `<div class="bk-row">
      <button class="check${tri === "on" ? " on" : ""}${tri === "mixed" ? " mixed" : ""}"
        data-act="bk-scope|${s.id}"
        role="checkbox" aria-checked="${tri === "mixed" ? "mixed" : tri === "on" ? "true" : "false"}"
        aria-label="全选 ${esc(s.label)}">${tri === "on" ? ICON.check : tri === "mixed" ? "–" : ""}</button>
      <span class="bk-scope">${esc(s.label)}</span>
      <span class="bk-parts">
        ${cell("accounts", "账号", s.accounts)}
        ${cell("config", "配置", s.configs)}
        ${cell("gateway", "网关", s.gatewayKeys)}
      </span>
    </div>`;
  }).join("");

  return `
    <section class="card">
      <div class="card-head"><h3>导出备份</h3></div>
      <p class="tiny muted" style="margin:0 0 10px">一次覆盖全部作用域。默认不含凭据 —— 文件里不会出现任何 token 字段。</p>
      <div class="bk-list bk-export-list">${rows}</div>

      <div class="srow">
        <div class="lab"><b>包含登录凭据（token）</b><span>开启后文件可被他人直接用来登录你的账号</span></div>
        <button class="switch${b.creds ? " on" : ""}" data-act="bk-creds" role="switch"
          aria-checked="${b.creds ? "true" : "false"}" aria-label="包含登录凭据"></button>
      </div>
      ${b.creds ? `<div class="bk-warn" role="alert">⚠️ 文件将包含明文凭据，请只保存在可信位置，不要通过聊天工具发送。</div>` : ""}

      <div class="bk-est">
        预计 <b>~${Math.max(1, Math.round(est.bytes / 1024))} KB</b> ·
        <b>${est.accounts}</b> 个账号 · <b>${est.scopes}</b> 个作用域 ·
        <b>${est.configs}</b> 项配置 · <b>${est.keys}</b> 个网关密钥 ·
        ${b.creds ? "<b>含凭据</b>" : "不含凭据"}
      </div>
      <div class="bk-actions">
        <button class="btn primary" data-act="bk-export"${est.scopes ? "" : " disabled"}>
          ${ICON.download}${b.creds ? "导出（含凭据）…" : "导出为文件…"}
        </button>
      </div>
    </section>

    <section class="card">
      <div class="card-head"><h3>导入备份</h3></div>
      ${b.result ? backupResultHtml(b.result) : b.preview ? backupPreviewHtml() : `
        <p class="tiny muted" style="margin:0 0 10px">选择文件后<b>先预览</b>，确认新增 / 覆盖 / 跳过数量再落盘。导入前会自动快照当前状态。</p>
        <button class="btn" data-act="bk-import">${ICON.download}选择备份文件…</button>`}
    </section>`;
}

function backupPreviewHtml() {
  const f = BACKUP_FILE_SAMPLE;
  const rows = Object.keys(f.scopes).map((id) => {
    const s = f.scopes[id];
    return `<div class="bk-row">
      <span class="bk-scope">${esc(scopeLabel(id))}</span>
      <span class="tiny">新增 <b>${s.added}</b> · 覆盖 <b>${s.replaced}</b> · 跳过 <b>${s.skipped}</b> · 冲突 <b>${s.conflict}</b></span>
    </div>`;
  }).join("");
  const cfgs = Object.values(f.scopes).flatMap((s) => s.configs);
  const opts = [["keep-local", "保留本地"], ["overwrite", "覆盖"], ["keep-both", "保留两者"], ["ask", "逐条询问"]];
  return `
    <div class="bk-pv-head">
      将导入 <b>buddy-switch-backup</b>
      <span class="tiny muted">formatVersion ${f.formatVersion} · ${f.exportedAt.slice(0, 10)} · ${f.includesCredentials ? "含凭据" : "不含凭据"}</span>
    </div>
    <div class="bk-list bk-pv-list">${rows}</div>
    ${cfgs.length ? `<div class="tiny muted" style="margin:6px 0">配置：${cfgs.length} 项将被覆盖（${cfgs.join(" / ")}）</div>` : ""}
    ${!f.includesCredentials ? `<div class="bk-warn" role="alert">该文件不含凭据 ⇒ 导入后 8 个账号需重新登录。</div>` : ""}
    <div class="srow">
      <div class="lab"><b>冲突处理</b><span>同一账号（按 uid 匹配）已存在时怎么办</span></div>
      <div class="seg">${opts.map(([v, l]) => `<button class="${state.backup.conflict === v ? "on" : ""}" data-act="bk-conflict|${v}">${l}</button>`).join("")}</div>
    </div>
    <div class="bk-actions">
      <button class="btn ghost" data-act="bk-cancel">取消</button>
      <button class="btn primary" data-act="bk-run">开始导入</button>
    </div>`;
}

function backupResultHtml(r) {
  return `<div class="bk-res">
    <div class="bk-est">
      <span class="badge ok">成功</span>
      新增 <b>${r.added}</b> · 覆盖 <b>${r.replaced}</b> · 跳过 <b>${r.skipped}</b>
      ${r.fail ? ` · <span class="badge bad">失败 ${r.fail}</span>` : ""}
    </div>
    ${r.fail ? `<div class="bk-warn" role="alert">${r.fail} 个账号导入失败（凭据文件被客户端占用）。
      <button class="btn sm" data-act="bk-retry">重试失败项</button></div>` : ""}
    <div class="tiny muted" style="margin:6px 0">已自动快照导入前状态，可在「从自动备份恢复」中回退。</div>
    <div class="bk-actions"><button class="btn ghost sm" data-act="bk-reset">完成</button></div>
  </div>`;
}

/* ══════════════════════ 抽屉 ══════════════════════ */
/**
 * 打开右侧抽屉。
 *
 * @param foot 固定底栏的 HTML（只有**账号详情**用；向导 / 扫描这类流程不给底栏，
 *   它们的「上一步 / 下一步」在正文里，底栏再放一份就成了两套按钮）。
 */
/* ★ 一次性明文抽屉的「锁」：置 true 时**遮罩点击与 ESC 都不关**。
   明文不可复原（库中只存 sha256）⇒ 误关一次就得吊销重建 + 改所有客户端配置。 */
let drawerLock = false;
function openDrawer(html, title, foot) {
  clearInterval(permTimer); permTimer = null;
  $("#drawer-title").textContent = title;
  $("#drawer-body").innerHTML = html;
  const footEl = $("#drawer-foot");
  if (footEl) {
    footEl.innerHTML = foot || "";
    footEl.classList.toggle("show", Boolean(foot));
  }
  /* 每次打开都解锁：锁只属于「刚刚创建密钥」那一次。 */
  drawerLock = false;
  $("#drawer").classList.add("open");
  $("#drawer").setAttribute("aria-hidden", "false");
  $("#drawer-overlay").classList.add("open");
}
function closeDrawer() {
  if (drawerLock) return;
  clearInterval(permTimer); permTimer = null;
  $("#drawer").classList.remove("open");
  $("#drawer").setAttribute("aria-hidden", "true");
  $("#drawer-overlay").classList.remove("open");
  state.drawer = null;
}

/* 积分 / 资源包明细 —— 对齐「积分统计」页与设计参考图：
   每行 = 包名 + 到期时刻 + 剩余/总量 + 已用 + 进度条；按到期升序，已用完的不占位置。

   三条容易做错的：
   ① 进度条画的是**剩余 / 总量**，不是已用 —— 用户关心「这个包还能用多少」，
      画反了就变成「条越长越穷」；已用只做右侧对照数字。
   ② 颜色按**到期紧迫度**（7 天内橙、否则绿），不是按用了多少：
      同一批发放的包，没动过的也可能下周就过期，那才是要提醒的事。
   ③ 到期显示到分钟（`expireAt`）—— 只写「3 天后过期」时，用户没法判断赶不赶得上；
      数据里没有 `expireAt` 的旧包才退回天数。 */
function packsHtml(a) {
  const now = Date.now();
  const packs = (a.packs || [])
    .filter((p) => p.remaining > 0)
    .sort((x, y) => (x.expireAt || Infinity) - (y.expireAt || Infinity) || x.expireInDays - y.expireInDays);
  if (!packs.length) return `<div class="tiny muted">暂无可用资源包</div>`;
  const sumLeft = packs.reduce((sum, p) => sum + p.remaining, 0);
  const sumAll = packs.reduce((sum, p) => sum + p.total, 0);
  const nearest = packs[0];
  const nearestText = nearest.expireAt ? fmtDateTime(nearest.expireAt) : `${nearest.expireInDays} 天后`;
  return `<div class="pk-sum">共 ${packs.length} 个包 · 剩余 <b>${fmtQty(sumLeft)}</b> / ${fmtQty(sumAll)} · 最近 ${nearestText} 到期</div>
    <div class="pk-list">
      ${packs.map((p) => {
        const pct = p.total > 0 ? Math.max(0, Math.min(100, (p.remaining / p.total) * 100)) : 0;
        const soon = p.expireAt ? p.expireAt - now <= 7 * 86400000 : p.expireInDays <= 7;
        const expText = p.expireAt ? `到期 ${fmtDateTime(p.expireAt)}` : `${p.expireInDays} 天后过期`;
        return `<div class="pk">
          <div class="pk-top">
            <span class="pk-name">${esc(p.name)}</span>
            <span class="pk-exp${soon ? " warn" : ""}">${expText}</span>
          </div>
          <div class="pk-num">
            <span class="pk-left">${fmtQty(p.remaining)}<em> / ${fmtQty(p.total)}</em></span>
            <span class="pk-used">已用 ${fmtQty(p.total - p.remaining)}</span>
          </div>
          <div class="pk-bar"><i class="${soon ? "warn" : ""}" style="width:${pct.toFixed(1)}%"></i></div>
        </div>`;
      }).join("")}
    </div>`;
}
/* 签到历史：近 7 天。积分数额按作用域取（Trae +50 / WorkBuddy +100），不硬编码。 */
function checkinHistoryHtml(a) {
  const reward = curScope().checkinReward || 100;
  const hist = a.checkinHistory || [];
  if (!hist.length) return `<div class="tiny muted">暂无签到记录</div>`;
  return `<div class="tbl-wrap"><table class="tbl">
    <thead><tr><th>日期</th><th>结果</th><th>获得积分</th></tr></thead>
    <tbody>${hist.map((h) => `<tr>
      <td class="nowrap">${esc(h.date)}</td>
      <td>${h.ok ? `<span class="badge ok">成功</span>` : `<span class="badge bad">失败</span>`}</td>
      <td class="num">${h.ok ? "+" + reward : "—"}</td>
    </tr>`).join("")}</tbody></table></div>`;
}

/* 登录态快照：只有声明了 snapshot 能力的平台才渲染（能力开关驱动，非平台硬编码）。 */
function snapshotsHtml(a) {
  const list = a.snapshots || [];
  return `<div class="dsec">
    <h4>登录态快照</h4>
    ${list.length ? `<div class="tbl-wrap"><table class="tbl">
      <thead><tr><th>时间</th><th>大小</th><th style="width:70px"></th></tr></thead>
      <tbody>${list.map((s, i) => `<tr>
        <td class="nowrap">${esc(s.ts)}</td><td class="num">${esc(s.size)}</td>
        <td><button class="btn xs" data-act="snap-restore|${a.id}|${i}">恢复</button></td>
      </tr>`).join("")}</tbody></table></div>`
      : `<div class="empty" style="padding:22px 12px"><div class="ico">${ICON.clock}</div><b>还没有快照</b><p>保存当前登录态，之后可一键恢复。</p></div>`}
    <button class="btn sm" data-act="snap-save|${a.id}">${ICON.plus}保存当前登录态</button>
  </div>`;
}

function nowStamp() {
  const d = new Date();
  const pad = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/* ─────────── 账号详情抽屉（v2：指标条 + Tab + 固定底栏）───────────
   重设计的核心是**分工**，评审请看这一条：
     · 卡片页脚     → 勾选 / 切换程序位（点一下就切，最高频）
     · 卡片「更多」 → **所有单步动作**：4 项刷新、手动签到、导出、删除
     · 账号详情     → **只看 + 需要上下文的深操作**：指标 / 资源包 / 签到历史 / 凭据 / 快照，
                      动作只剩「带迁移的切换」「续期 JWT」「权限诊断」「复制插件会话」
   判据：**能一步做完的进菜单；要看数据才敢决定的留在抽屉。** 同一个动作不许两处都有 ——
   上一版「刷新」在菜单、「刷新 Token」在抽屉、「手动签到」两边都能点，就是乱在重复上。 */
const ACCOUNT_TABS = [
  { id: "overview", label: "概览" },
  { id: "credits", label: "积分" },
  { id: "checkin", label: "签到" },
  { id: "credential", label: "凭据" },
];

/* 分组：真实的组是**用户自建**的。下面几档只是演示数据里已经在用的名字，
   真正的来源是 `curScope().groups`（新建分组会写进去）+ 当前值兜底。 */
const ACCOUNT_GROUPS = ["常用", "测试", "闲置", "团队", "默认"];

/** 当前作用域里可选的分组名：内置 ∪ 用户新建过的 ∪ 当前值。 */
function scopeGroups() {
  const own = curScope().groups || [];
  return [...new Set([...ACCOUNT_GROUPS, ...own])];
}

/**
 * 分组选择器（就地改，改完即存）。
 *
 * 为什么用原生 `<select>` 而不是自建弹层：分组是**单值枚举**，原生 select 自带键盘、
 * 触屏与无障碍语义；自建弹层只会得到一个「看起来像下拉但其实不会用 Tab 操作」的控件。
 * 真实实现里这里是 shadcn 的 `Select`（同样是 Radix 的单值选择器）。
 */
function groupSelect(a) {
  const cur = a.group || "默认";
  const base = scopeGroups();
  const opts = base.includes(cur) ? base : [cur, ...base];
  /* 新建态：下拉原地变成输入框 —— 不弹第二个弹层，避免「弹层里开弹层」的焦点跳走。 */
  if (state.groupNew === a.id) {
    return `<span class="group-new">
      <input id="group-new-input" class="inp sel-inline" style="width:118px" maxlength="20"
        placeholder="新分组名" aria-label="新分组名" autocomplete="off" />
      <button class="btn xs primary" data-act="group-create|${a.id}">创建</button>
      <button class="btn ghost xs" data-act="group-create-cancel|${a.id}">取消</button>
    </span>`;
  }
  return `<select class="inp sel-inline" data-account-group="${a.id}" aria-label="分组">
    ${opts.map((g) => `<option value="${esc(g)}"${g === cur ? " selected" : ""}>${esc(g)}</option>`).join("")}
    <option value="__new__">＋ 新建分组…</option>
  </select>`;
}

/**
 * 指标块 + **就地刷新**。
 *
 * ★ 为什么抽屉里也留刷新入口：抽屉就是「看数据」的地方，看完发现数字旧了却要关掉抽屉、
 * 点卡片「⋯」、再点刷新、再打开抽屉 —— 这个来回正是上一版被吐槽的那种别扭。
 * 四个块各对应一个数据源，`data-act` 与卡片菜单里的四项**完全一致**（`acct-refresh|<id>|<kind>`），
 * 所以状态、反馈、失败口径全都复用同一套，不是第二套实现。
 */
function drawerStatTile(a, kind, label, valueHtml, subHtml, tone) {
  const key = `${a.id}:${kind}`;
  const busy = state.refreshing.has(key);
  const done = state.refreshDone.has(key);
  return `<div class="stat-tile${busy ? " busy" : ""}">
      <div class="lab">${label}<button class="tile-rf" data-act="acct-refresh|${a.id}|${kind}"
        title="刷新${label}" aria-label="刷新${label}"${busy ? " disabled" : ""}
        >${busy ? '<span class="spinner"></span>' : done ? ICON.check : ICON.refresh}</button></div>
      <div class="val">${valueHtml}</div>
      <div class="sub${tone ? " " + tone : ""}">${subHtml}</div>
    </div>`;
}

/** 四个关键指标：一眼看清「这个账号现在什么状态」，不用往下滚。 */
function drawerStats(a) {
  const hist = a.checkinHistory || [];
  const okDays = hist.filter((h) => h.ok).length;
  const credTone = a.expired ? "bad" : a.needsRelogin ? "bad" : "";
  const credText = a.expired ? "已过期" : a.needsRelogin ? "需重登" : "有效";
  const credSub = a.expired ? "先重新登录" : a.needsRelogin ? "会话已失效" : "可正常使用";
  return `<div class="acct-stats">
    ${drawerStatTile(a, "credits", "积分",
      `${fmt(a.credits)}`,
      /* ★ 与产品一致（#193）：副文本是**警示**，0 是常态不是信息 ⇒ 整行不渲染。
         产品侧闸门是 `credit-expiry.ts::expiringSubtextAmount`（> 0 才给金额）。 */
      a.expiring ? `7 天内到期 ${fmt(a.expiring)} 积分` : "",
      a.expiring ? "warn" : "")}
    ${drawerStatTile(a, "tokens", "今日 Token", fmtTok(a.todayTokens), `累计 ${fmtTok(a.totalTokens)}`)}
    ${drawerStatTile(a, "checkin", "今日签到", a.checkedIn ? "已签到" : "未签到", `近 7 天 ${okDays}/${hist.length || 0}`)}
    ${drawerStatTile(a, "credential", "凭据", credText, credSub, credTone)}
  </div>`;
}

function drawerTabsNav(a, active, tabCounts) {
  const items = ACCOUNT_TABS.concat(curPlatform().capabilities.includes("snapshot") ? [{ id: "snapshot", label: "快照" }] : []);
  return `<div class="drawer-tabs" role="tablist">
    ${items.map((t) => `<button role="tab" aria-selected="${t.id === active}" class="${t.id === active ? "on" : ""}"
      data-act="drawer-tab|${a.id}|${t.id}">${t.label}${tabCounts && tabCounts[t.id] ? `<span class="n">${tabCounts[t.id]}</span>` : ""}</button>`).join("")}
  </div>`;
}

/** 概览：身份类信息 + 资源包 + 插件会话（备注在这一页就地编辑，因为改之前必须看见原文）。 */
function drawerOverview(a, editing) {
  const p = curPlatform();
  const ext = p.programs.find((pg) => (pg.id === "vscode" || pg.id === "ide") && a.programs[pg.id]);
  const loginOn = p.programs.filter((pg) => a.programs[pg.id]).map((pg) => pg.label);
  return `<div class="dsec">
      <h4>账号信息</h4>
      <div class="kv"><span class="k">分组</span><span class="v">${groupSelect(a)}</span></div>
      ${editing
        ? `<div class="kv"><span class="k">备注</span><span class="v"><input id="remark-input" class="inp" style="width:100%" value="${esc(a.remark || "")}" placeholder="输入备注…" /></span></div>
           <div class="row" style="gap:6px">
             <button class="btn sm primary" data-act="act|remark-save|${a.id}">保存</button>
             <button class="btn ghost sm" data-act="act|remark-cancel|${a.id}">取消</button>
           </div>`
        : `<div class="kv"><span class="k">备注</span><span class="v">${esc(a.remark || "—")}
             <button class="btn ghost xs" style="margin-left:6px" data-act="act|remark|${a.id}">${ICON.wand}编辑</button></span></div>`}
      <div class="kv"><span class="k">最后使用</span><span class="v">${esc(a.lastUsed)}</span></div>
      <div class="kv"><span class="k">登录程序位</span><span class="v">${loginOn.length ? esc(loginOn.join(" · ")) : `<span class="muted">未绑定</span>`}</span></div>
    </div>
    ${ext ? `<div class="dsec">
      <h4>插件会话</h4>
      <button class="btn sm" data-act="ext-sess|open|${a.id}">${ICON.sessions}复制插件会话（${esc(ext.label)}）</button>
      <div class="tiny muted">把该账号在插件侧的历史会话<b>单向复制</b>到当前工作区，不会回写。</div>
    </div>` : ""}`;
}

function drawerCheckin(a) {
  return `<div class="dsec">
      <h4>近 7 天签到</h4>
      ${checkinHistoryHtml(a)}
      <div class="tiny muted">手动签到在卡片右上角的「更多」里 —— 这里只负责看历史，不放第二个签到按钮。</div>
    </div>`;
}

/** 凭据：这里才有写操作（续期会改写客户端凭据），所以必须先把当前状态摆在上面。 */
function drawerCredential(a) {
  const state = a.expired ? { tone: "bad", text: "已过期" } : a.needsRelogin ? { tone: "bad", text: "需重新登录" } : { tone: "ok", text: "有效" };
  return `<div class="dsec">
      <h4>凭据状态</h4>
      <div class="kv"><span class="k">状态</span><span class="v"><span class="badge ${state.tone}">${state.text}</span></span></div>
      <div class="kv"><span class="k">来源</span><span class="v">本机客户端登录态</span></div>
      <div class="row wrap" style="margin-top:2px">
        <button class="btn sm" data-act="act|refresh-token|${a.id}">${ICON.refresh}续期 JWT</button>
        <button class="btn sm" data-act="perm-guide|${a.id}">${ICON.shield}切换权限诊断</button>
      </div>
      <div class="tiny muted">「续期 JWT」会<b>写入</b>客户端凭据文件；只想看有效期，用卡片「更多 → 刷新凭据状态」（只读）。</div>
      ${(a.expired || a.needsRelogin)
        ? `<div class="tiny" style="color:var(--destructive)">凭据已失效：积分 / Token / 签到三项在修好它之前都读不到，先重新登录。</div>`
        : ""}
    </div>`;
}

function drawerCredits(a) {
  return `<div class="dsec">
      <h4>积分 / 资源包</h4>
      ${packsHtml(a)}
      <div class="tiny muted">「刷新积分」在卡片「更多」里，也可以直接点上面「积分」指标块右上角的 ⟳。</div>
    </div>`;
}

function accountDrawerBody(a, tab, editing) {
  if (tab === "credits") return drawerCredits(a);
  if (tab === "checkin") return drawerCheckin(a);
  if (tab === "credential") return drawerCredential(a);
  if (tab === "snapshot") return snapshotsHtml(a);
  return drawerOverview(a, editing);
}

/** 抽屉底栏：**全抽屉唯一的动作出口** —— 带迁移的切换（正文里的程序位按钮已上移到卡片）。 */
function accountDrawerFoot(a) {
  return `<button class="btn primary" data-act="wizard|${a.id}">${ICON.arrowRight}用向导切换（可选迁移内容）</button>`;
}

/**
 * 打开账号详情抽屉。
 *
 * @param ref      裸 id（账号页）或 `${scope}:${id}`（聚合页）
 * @param editing  是否直接进入「编辑备注」态
 *
 * ★ 为什么用「临时切 state.scope」而不是给 8 个装配函数各加一个 scope 参数：
 *   抽屉内容由 `erStats` / `accountDrawerBody` / `accountDrawerFoot` / `drawerTabsNav`
 *   等一串函数拼出来，它们**全部**按 `curScope()` 取数。逐个加参数只要漏一个，
 *   聚合页打开别的作用域的账号时就会静默读到**错误作用域**的数据（页面有内容、数据全错，
 *   最难发现的一类 bug）。而 `erAccount` 全程不触发主内容区重绘（`openDrawer` 只写抽屉 DOM），
 *   所以在这一个入口上临时切换、`finally` 还原，是改动面最小且不会漏的写法。
 */
function drawerExternalAccount(ref) {
  const a = refAccount(ref);
  if (!a) return;
  state.drawer = { kind: "account", id: ref, scope: refScope(ref), tab: "overview" };
  openDrawer(`
    <div class="acct-hd"><span class="avatar" style="width:44px;height:44px;border-radius:13px;background:${avatarTone(a.name)}">${initials(a.name)}</span>
      <span class="who"><b>${esc(a.name)}</b><span>商汤小浣熊 · 账号 ID ${esc(a.id)}</span></span></div>
    <div class="kv"><div><span>余额</span><b>${fmt(a.credits)}</b></div><div><span>今日消耗</span><b>${fmt(a.dailyConsumed)}</b></div></div>
    <p class="muted" style="margin-top:12px">签到状态：${a.checkedIn ? "今日已签到" : "今日未签到"}</p>`,
    "小浣熊账号详情",
    `<button class="btn" data-act="act|checkin|${ref}">${a.checkedIn ? "今日已签到" : "签到"}</button>
     <button class="btn ghost" data-act="act|export|${ref}">导出</button>`);
}

function drawerAccount(ref, editing) {
  const scopeId = refScope(ref);
  if (AGGREGATE_EXTERNAL_SCOPES[scopeId]) {
    drawerExternalAccount(ref);
    return;
  }
  const prev = state.scope;
  state.scope = scopeId;
  try {
    drawerAccountIn(refId(ref), ref, editing);
  } finally {
    state.scope = prev;
  }
}

function drawerAccountIn(id, ref, editing) {
  const s = curScope(), p = curPlatform();
  const a = s.accounts.find((x) => x.id === id);
  if (!a) return;
  /* 保持当前 Tab：点「续期 JWT」这类动作后会重绘抽屉，跳回「概览」会让用户以为点错了。 */
  /* 换账号就别留在「新建分组」输入态（那只属于上一个账号）。 */
  if (state.groupNew && state.groupNew !== id) state.groupNew = null;
  /* `state.drawer.id` 存 **ref**（而不是裸 id）：聚合页里同一 id 可能在两个区域各有一个账号，
     抽屉重绘 / `syncOpenDrawer` 的比较必须用 ref 才分得清。 */
  const keepTab = state.drawer && state.drawer.kind === "account" && state.drawer.id === ref ? state.drawer.tab : "overview";
  const tab = editing ? "overview" : (keepTab || "overview");
  state.drawer = { kind: "account", id: ref, scope: refScope(ref), tab, editingRemark: Boolean(editing) };
  const isCur = p.programs.some((pg) => a.programs[pg.id]);
  openDrawer(`
    <div class="acct-hd">
      <span class="avatar" style="width:44px;height:44px;border-radius:13px;font-size:16px;background:${avatarTone(a.name)}">${initials(a.name)}</span>
      <span class="who"><b>${esc(a.name)}</b><span>${esc(maskEmail(a.email) || "—")} · UID ${esc(a.id)}</span></span>
      ${isCur ? `<span class="badge info">当前登录</span>` : ""}
    </div>
    ${drawerStats(a)}
    ${drawerTabsNav(a, tab)}
    ${accountDrawerBody(a, tab, Boolean(editing))}
  `, "账号详情", accountDrawerFoot(a));
  if (editing) setTimeout(() => { const i = $("#remark-input"); if (i) { i.focus(); if (i.select) i.select(); } }, 40);
}

/* 切换向导：三步。第二步的会话迁移从「布尔」升级为可展开的三层会话树
   （类型 → 目录 → 会话）。来源账号可显式指定，含跨作用域。
   opts: { program, source:{scope,id}, pickCross, sessions, memory, connectors,
           treeSel:Set<"ti/di/si">, openTree:Set<"t0"/"t0/d1"> } */
function sourceAccount(opts) {
  const s = SCOPES[opts.source.scope];
  return s ? s.accounts.find((a) => a.id === opts.source.id) || null : null;
}
function defaultTreeSel(acc) {
  const sel = new Set();
  if (acc && acc.sessionTree && acc.sessionTree[0]) {
    acc.sessionTree[0].dirs.forEach((d, di) => d.sessions.forEach((_, si) => sel.add(`0/${di}/${si}`)));
  }
  return sel;
}
function treeStats(tree, sel) {
  let total = 0, selected = 0, dirsSelected = 0;
  tree.forEach((t, ti) => t.dirs.forEach((d, di) => {
    let has = false;
    d.sessions.forEach((s, si) => { total++; if (sel.has(`${ti}/${di}/${si}`)) { selected++; has = true; } });
    if (has) dirsSelected++;
  }));
  return { total, selected, dirsSelected };
}
function allTreeOpen(acc) {
  const s = new Set();
  if (acc && acc.sessionTree) acc.sessionTree.forEach((t, ti) => {
    s.add(`t${ti}`);
    t.dirs.forEach((_, di) => s.add(`t${ti}/d${di}`));
  });
  return s;
}
function wizardDefaultOpts(a) {
  const p = curPlatform();
  const src = currentAccount(state.scope);
  const source = { scope: state.scope, id: src ? src.id : a.id };
  const srcAcc = SCOPES[source.scope].accounts.find((x) => x.id === source.id) || null;
  return {
    program: p.programs.find((pg) => pg.installed).id,
    source, pickCross: false, sessions: true, memory: false, connectors: false,
    openTree: allTreeOpen(srcAcc),
    treeSel: defaultTreeSel(srcAcc),
  };
}
function treeTypeNode(t, ti, opts) {
  const sel = opts.treeSel;
  let total = 0, selN = 0;
  t.dirs.forEach((d, di) => d.sessions.forEach((_, si) => { total++; if (sel.has(`${ti}/${di}/${si}`)) selN++; }));
  const allOn = total > 0 && selN === total;
  const open = opts.openTree.has(`t${ti}`);
  return `<div class="tree-node">
    <div class="tree-row">
      <button class="check${allOn ? " on" : ""}${selN && !allOn ? " part" : ""}" data-act="wiz-tree|type|${ti}" aria-label="选择类型">${allOn ? ICON.check : selN ? ICON.minus : ""}</button>
      <button class="tree-label" data-act="wiz-collapse|t${ti}">
        <span class="caret">${open ? "▾" : "▸"}</span><b>${esc(t.type)}</b><span class="tiny muted">${selN}/${total}</span>
      </button>
    </div>
    ${open ? t.dirs.map((d, di) => treeDirNode(d, ti, di, opts)).join("") : ""}
  </div>`;
}
function treeDirNode(d, ti, di, opts) {
  const sel = opts.treeSel;
  const keys = d.sessions.map((_, si) => `${ti}/${di}/${si}`);
  const selN = keys.filter((k) => sel.has(k)).length;
  const allOn = keys.length > 0 && selN === keys.length;
  const open = opts.openTree.has(`t${ti}/d${di}`);
  return `<div class="tree-node tree-dir">
    <div class="tree-row">
      <button class="check${allOn ? " on" : ""}${selN && !allOn ? " part" : ""}" data-act="wiz-tree|dir|${ti}/${di}" aria-label="选择目录">${allOn ? ICON.check : selN ? ICON.minus : ""}</button>
      <button class="tree-label" data-act="wiz-collapse|t${ti}/d${di}">
        <span class="caret">${open ? "▾" : "▸"}</span><span>${esc(d.name)}</span><span class="tiny muted">${selN}/${keys.length}</span>
      </button>
    </div>
    ${open ? d.sessions.map((s, si) => {
      const on = sel.has(`${ti}/${di}/${si}`);
      return `<button class="tree-session${on ? " on" : ""}" data-act="wiz-tree|sess|${ti}/${di}/${si}">
        <span class="check${on ? " on" : ""}">${on ? ICON.check : ""}</span>
        <span class="t">${esc(s.title)}</span><span class="tiny muted">${s.msgs} 条</span>
      </button>`;
    }).join("") : ""}
  </div>`;
}

function drawerWizard(id, step, opts) {
  const a = curScope().accounts.find((x) => x.id === id);
  if (!a) return;
  const p = curPlatform();
  step = step || 1;
  opts = opts || wizardDefaultOpts(a);
  state.drawer = { kind: "wizard", id, step, opts };

  const stepBar = `<div class="steps">
    ${[1, 2, 3].map((n, i) => `${i ? '<span class="line"></span>' : ""}
      <span class="s${step >= n ? " on" : ""}"><i>${n}</i>${["目标程序位", "迁移内容", "确认"][n - 1]}</span>`).join("")}
  </div>`;

  let body = "";
  if (step === 1) {
    const srcScopes = opts.pickCross ? Object.keys(SCOPES) : [state.scope];
    const accRow = (acc, sid) => {
      const on = opts.source.scope === sid && opts.source.id === acc.id;
      return `<button class="opt${on ? " on" : ""}" data-act="wiz-src|${sid}|${acc.id}">
        <span class="avatar" style="width:28px;height:28px;border-radius:8px;font-size:11px;background:${avatarTone(acc.name)}">${initials(acc.name)}</span>
        <span class="t"><b>${esc(acc.name)}</b><span>${esc(maskEmail(acc.email) || acc.remark || "")}</span></span>
        ${on ? `<span class="badge info">来源</span>` : ""}
      </button>`;
    };
    body = `
      <div class="dsec"><h4>把哪个客户端切到 ${esc(a.name)}？</h4>
        ${p.programs.map((pg) => `<button class="opt${opts.program === pg.id ? " on" : ""}" ${pg.installed ? "" : "disabled"} data-act="wiz-prog|${pg.id}">
          <span class="ico">${p.mark}</span>
          <span class="t"><b>${esc(pg.label)}</b><span>${pg.installed ? "已检测到客户端" : "未检测到，需先在设置中接入"}</span></span>
          ${opts.program === pg.id ? `<span class="badge info">已选</span>` : ""}
        </button>`).join("")}
      </div>
      <div class="dsec">
        <h4>从哪里迁移内容？</h4>
        <p class="tiny muted" style="margin:0">默认是当前登录账号；可换成作用域内任一账号，或从其他作用域选择。</p>
        ${srcScopes.map((sid) => `${srcScopes.length > 1 ? `<div class="tiny muted" style="margin-top:6px">${esc(scopeLabel(sid))}</div>` : ""}
          ${SCOPES[sid].accounts.length ? SCOPES[sid].accounts.map((acc) => accRow(acc, sid)).join("")
            : `<div class="tiny muted">该作用域暂无账号</div>`}`).join("")}
        <button class="btn ghost sm" data-act="wiz-cross">${opts.pickCross ? "仅看当前作用域" : "从其他作用域选择…"}</button>
      </div>`;
  } else if (step === 2) {
    const srcAcc = sourceAccount(opts);
    const tree = srcAcc ? srcAcc.sessionTree : [];
    const stats = treeStats(tree, opts.treeSel);
    const items = [["sessions", "复制会话", "把来源账号的会话按下方选择带过去"], ["memory", "迁移记忆", "同步记忆库内容"], ["connectors", "迁移连接器", "同步 MCP / 连接器配置"]];
    body = `<div class="dsec"><h4>要一并迁移哪些内容？</h4>
      ${items.map(([k, l, d]) => `<button class="opt${opts[k] ? " on" : ""}" data-act="wiz-opt|${k}">
        <span class="ico">${opts[k] ? ICON.check : ICON.arrowRight}</span>
        <span class="t"><b>${l}</b><span>${d}</span></span>
        <span class="badge ${opts[k] ? "info" : ""}">${opts[k] ? "迁移" : "跳过"}</span>
      </button>`).join("")}
      ${!opts.sessions ? `<p class="tiny muted" style="margin:2px 0 0">不迁移会话时，目标账号保持自己的既有会话。</p>` : ""}
    </div>
    ${opts.sessions ? `<div class="dsec">
      <div class="row"><h4 style="margin:0">选择要复制的会话</h4><div class="grow"></div><span class="tiny muted">已选 ${stats.selected} / ${stats.total}</span></div>
      <div class="row" style="gap:6px">
        <button class="btn xs" data-act="wiz-tree-all|1">全选</button>
        <button class="btn xs" data-act="wiz-tree-all|0">全不选</button>
        <div class="grow"></div>
        <span class="tiny muted">来源：${esc(srcAcc ? srcAcc.name : "—")}</span>
      </div>
      <div class="tree">${tree.map((t, ti) => treeTypeNode(t, ti, opts)).join("")}</div>
    </div>` : ""}`;
  } else {
    const pg = p.programs.find((x) => x.id === opts.program);
    const srcAcc = sourceAccount(opts);
    const stats = treeStats(srcAcc ? srcAcc.sessionTree : [], opts.treeSel);
    const mig = [];
    if (opts.sessions) mig.push(stats.selected ? `会话（已选 ${stats.selected} 个会话 / ${stats.dirsSelected} 个目录）` : "会话（未选择任何会话）");
    if (opts.memory) mig.push("记忆");
    if (opts.connectors) mig.push("连接器");
    body = `<div class="dsec"><h4>确认</h4>
      <div class="kv"><span class="k">目标账号</span><span class="v"><b>${esc(a.name)}</b> ${esc(maskEmail(a.email) || "")}</span></div>
      <div class="kv"><span class="k">来源账号</span><span class="v">${srcAcc ? `${esc(srcAcc.name)} · ${esc(scopeLabel(opts.source.scope))}` : "—"}</span></div>
      <div class="kv"><span class="k">程序位</span><span class="v">${esc(pg.label)}</span></div>
      <div class="kv"><span class="k">迁移内容</span><span class="v">${mig.join("、") || "不迁移"}</span></div>
      <div class="kv"><span class="k">影响</span><span class="v">客户端将被重启，未保存的编辑器内容可能丢失</span></div>
    </div>
    <div class="dsec"><button class="btn primary" data-act="wiz-run">${ICON.check}执行切换</button></div>`;
  }

  openDrawer(`${stepBar}
    ${body}
    <div class="row" style="margin-top:auto;padding-top:12px;border-top:1px solid var(--border)">
      <button class="btn ghost sm" data-act="wizard|${id}">返回详情</button>
      <div class="grow"></div>
      ${step > 1 ? `<button class="btn sm" data-act="wiz-back">上一步</button>` : ""}
      ${step < 3 ? `<button class="btn primary sm" data-act="wiz-next">下一步</button>` : ""}
    </div>`, `切换账号 · ${a.name}`);
}

function drawerAdd() {
  state.drawer = { kind: "add" };
  const s = curScope(), headless = isClientless(s);
  openDrawer(`
    <p class="tiny muted" style="margin:0">当前作用域：<b>${scopeLabel(state.scope)}</b>。选择一种方式添加账号。</p>
    <div class="dsec">
      <button class="opt" data-act="add-way|oauth">
        <span class="ico">${ICON.login}</span>
        <span class="t"><b>浏览器授权登录</b><span>${headless
          ? "生成链接与二维码，用任意设备浏览器授权，服务端自己收结果"
          : "打开官方授权页，登录后自动入库（也可复制链接到手机）"}</span></span>
        ${ICON.arrowRight}
      </button>
      <button class="opt" data-act="add-way|paste">
        <span class="ico">${ICON.key}</span>
        <span class="t"><b>粘贴授权凭据</b><span>${esc(pasteHint())}</span></span>
        ${ICON.arrowRight}
      </button>
      <button class="opt${headless ? " is-off" : ""}" data-act="add-way|local">
        <span class="ico">${ICON.upload}</span>
        <span class="t"><b>从本机导入${headless ? "（本机没有客户端）" : ""}</b><span>${headless
          ? "读不到客户端目录 —— 改用上面两条，或在装了客户端的机器上导出备份再导入"
          : "读取当前客户端的登录态，把正在用的账号加进来"}</span></span>
        ${ICON.arrowRight}
      </button>
      <button class="opt" data-act="add-way|backup">
        <span class="ico">${ICON.download}</span>
        <span class="t"><b>导入备份文件</b><span>从导出的 JSON 备份批量恢复账号</span></span>
        ${ICON.arrowRight}
      </button>
    </div>
    ${headless ? `<div class="card card-pad">
      <div class="row" style="gap:9px;align-items:flex-start">
        <span class="badge info">无客户端</span>
        <span class="tiny muted">缺客户端只影响「从本机导入 / 程序位切换 / 客户端用量 / 会话浏览」。
          <b>登录授权与网关都不受影响</b> —— 前两条路就是为了这种部署形态留的。</span>
      </div></div>` : ""}
  `, "添加账号");
}

/* ── 权限错误升级引导 ──
   真实应用最高频的故障：写入凭据需要管理员权限。
   三步引导 + 每 2 秒一次的自检轮询（演示 3 轮后自愈成功）。 */
let permTimer = null;
function permStatusHtml() {
  const d = state.drawer || {};
  if (d.permDone) return `<div class="perm-check ok"><span class="badge ok">${ICON.check}已检测到管理员权限</span><span class="tiny muted">现在可以重试切换</span></div>`;
  return `<div class="perm-check"><span class="spinner" aria-hidden="true"></span><span>自动检测中… 第 ${d.permRound || 0}/3 次自检</span></div>`;
}
function startPermCheck() {
  clearInterval(permTimer);
  state.drawer.permRound = 0; state.drawer.permDone = false;
  const paint = () => { const box = $("#perm-status"); if (box) box.innerHTML = permStatusHtml(); };
  paint();
  permTimer = setInterval(() => {
    const d = state.drawer;
    if (!d || d.kind !== "perm") { clearInterval(permTimer); permTimer = null; return; }
    d.permRound = (d.permRound || 0) + 1;
    if (d.permRound >= 3) {
      clearInterval(permTimer); permTimer = null;
      d.permDone = true;
      paint();
      const btn = $("#perm-retry"); if (btn) btn.disabled = false;
      toast("ok", "已检测到管理员权限", "第 3 次自检通过，可以重试切换了");
    } else { paint(); }
  }, 2000);
}
function drawerPermGuide(id) {
  const a = curScope().accounts.find((x) => x.id === id);
  if (!a) return;
  state.drawer = { kind: "perm", id, permRound: 0, permDone: false };
  const steps = [
    ["关闭客户端", `完全退出正在使用 ${a.name} 的客户端（含系统托盘）`],
    ["以管理员身份重启", "右键客户端图标 →「以管理员身份运行」"],
    ["回到本应用重试", "权限就绪后，点下方按钮重试切换"],
  ];
  openDrawer(`
    <div class="dsec">
      <div class="row" style="gap:10px">
        <span class="badge bad">${ICON.warn}权限不足</span>
        <span class="tiny muted">切换到 ${esc(a.name)} 时被系统拒绝</span>
      </div>
      <p class="tiny muted" style="margin:0">写入账号凭据需要管理员权限。按以下三步操作，应用会自动检测权限是否就绪。</p>
    </div>
    <div class="dsec">
      ${steps.map((s, i) => `<div class="guide-step"><i>${i + 1}</i><div class="t"><b>${s[0]}</b><span>${s[1]}</span></div></div>`).join("")}
    </div>
    <div class="dsec" id="perm-status">${permStatusHtml()}</div>
    <div class="dsec">
      <button class="btn primary" id="perm-retry" data-act="perm-retry|${id}" disabled>${ICON.check}重试切换</button>
      <p class="tiny muted" style="margin:0">权限未就绪前按钮保持禁用，避免无效点击。</p>
    </div>
  `, "权限诊断");
  startPermCheck();
}

/* ══════════════════════ 运行形态：无客户端（服务器部署）══════════════════════
 *
 * 缘起（issue #62）：用户在服务器上部署，本机没装任何平台的客户端，账号页只给
 * 「重新检测 / 从本机导入」两条**死路** —— 登录不了，也就开不了网关。
 *
 * 结论：这不是「缺一个入口」，而是**少了一个维度**。旧设计把「没装客户端」当成
 * 异常态（未检测到 → 劝你去装），但在服务器 / 容器部署里它是**正常形态**：
 *
 *   · 客户端提供的是「登录态来源」+「程序位切换」+「本地会话/用量文件」；
 *   · 账号与网关只依赖**凭据本身**，与客户端在不在同一台机器上无关。
 *
 * 所以这里把「无客户端」升格成一等形态，四处表达：
 *   ① 账号页：没账号 ⇒ 引导卡（三条可用登录路径 + 能力矩阵）；
 *              有账号 ⇒ 细条（一句说清什么受影响、什么不受）；
 *   ② 添加账号：「从本机导入」不可用时**给出替代**，而不是只报错；
 *   ③ 授权弹窗：链接 + 二维码 + 轮询，浏览器在哪台机器上都能完成
 *      （Trae 例外：授权页要探 127.0.0.1:17388，额外给端口转发 / 粘贴回调两条路）；
 *   ④ 网关页：一条常驻说明 —— 网关不受影响，别让用户以为「没客户端 = 网关不能用」。
 *
 * ⚠️ 判据是 `scope.installed === false`（本机没这个客户端），**不是**「本机是不是服务器」：
 *    桌面用户也可能只装了其中一个平台。两种情形下 UI 与行为完全一样。
 */
const isClientless = (s) => Boolean(s) && s.installed === false;

/** 细条：已经有账号、只是没有客户端。`kind` 决定说哪一句话。 */
function srvStripHtml(kind) {
  const what = kind === "gateway"
    ? "<b>网关照常可用</b>：它只依赖账号池里的凭据，与客户端在不在本机无关。"
    : "<b>账号与网关不受影响</b>：缺的只是程序位切换、客户端用量扫描与会话浏览。";
  return `<div class="srv-strip" role="status">
    <span class="badge info">无客户端</span>
    <span class="grow">未检测到 ${esc(scopeLabel(state.scope))} 客户端 —— ${what}</span>
    <button class="btn ghost xs" data-act="srv-help">降级说明</button>
  </div>`;
}

/** 账号页细条的挂载点内容：只有「无客户端 + 已经有账号」才出现（0 个账号走引导卡）。 */
function srvSlotHtml() {
  const s = curScope();
  return isClientless(s) && s.accounts.length ? srvStripHtml() : "";
}

/** 能力矩阵：**必须两列并排**。只列「不可用」会让用户以为整页都废了。 */function capMatrixHtml() {
  const ok = [
    "浏览器授权登录（链接 / 二维码，任意设备）",
    "账号库、凭据刷新、签到与积分",
    "API 网关、密钥管理、请求日志",
    "上下文档位：用内置默认值（不再向上游探测）",
  ];
  const off = [
    "从本机导入 —— 需要读客户端目录里的登录态",
    "程序位切换 —— 要改客户端自己的配置",
    "客户端用量扫描 —— 数据源是客户端会话文件",
    "会话浏览与复制 —— 同上",
  ];
  return `<div class="cap-matrix">
    <div class="cap-col ok"><h5>${ICON.check}没有客户端也能用</h5><ul>${ok.map((x) => `<li>${esc(x)}</li>`).join("")}</ul></div>
    <div class="cap-col off"><h5>${ICON.minus}需要客户端在场</h5><ul>${off.map((x) => `<li>${esc(x)}</li>`).join("")}</ul></div>
  </div>`;
}

/** 账号页空态（无客户端 + 0 个账号）：三条可用路径 + 能力矩阵。 */
function clientlessEmptyHtml() {
  const p = curPlatform();
  return `<div class="card srv-card">
    <div class="srv-card-head">
      <span class="badge info">无客户端形态</span>
      <b>本机没有 ${esc(p.label)} 客户端 —— 也能登录，也能开网关</b>
      <p>账号库里存的是凭据本身；客户端只是「现成的登录态来源」与「程序位开关」。选一条路登录一次，之后与装了客户端的机器没有区别。</p>
    </div>
    <div class="srv-ways">
      <button class="srv-way primary" data-act="add-way|oauth">
        <span class="ico">${ICON.login}</span>
        <b>浏览器授权登录</b>
        <span>生成链接与二维码，手机或任意电脑打开即可</span>
      </button>
      <button class="srv-way" data-act="add-way|paste">
        <span class="ico">${ICON.key}</span>
        <b>粘贴授权凭据</b>
        <span>${esc(pasteHint())}</span>
      </button>
      <button class="srv-way" data-act="add-way|backup">
        <span class="ico">${ICON.download}</span>
        <b>导入备份文件</b>
        <span>在装了客户端的机器上导出，这里导入</span>
      </button>
    </div>
    ${curScope().platform === "trae" ? `<div class="cap-note">${ICON.warn}
      <span>Trae 例外：授权与续期都依赖客户端里的<b>设备私钥</b>，纯浏览器登录走不通 —— 点「浏览器授权登录」看两条现实路径。</span></div>` : ""}
    ${capMatrixHtml()}
  </div>`;
}

/** 「粘贴凭据」的字段说明 —— 三家拿到的凭据形状不同，别写一句万能话。 */
function pasteHint() {
  const id = curScope().platform;
  if (id === "workbuddy") return "粘贴 auth/workbuddy-desktop-ai.info 里的 JSON（access_token / refresh_token）";
  if (id === "trae") return "粘贴 refresh_token，或授权页跳回的那串回调链接";
  return "粘贴 Qoder 的个人访问令牌（PAT）";
}
function pastePlaceholder() {
  const id = curScope().platform;
  if (id === "workbuddy") return `{"accessToken":"…","refreshToken":"…","expiresAt":1790000000000}`;
  if (id === "trae") return "http://127.0.0.1:17388/authorize?authCodeInfo=…";
  return "qdr_pat_…";
}

/** 降级说明抽屉：账号页细条与空态卡片的「降级说明」都落在这里。 */
function drawerSrvHelp() {
  state.drawer = { kind: "srvHelp" };
  openDrawer(`
    <div class="dsec">
      <h4>为什么「没客户端」不是故障</h4>
      <p class="tiny muted" style="margin:0 0 4px">账号库里存的是<b>凭据</b>（access / refresh token），网关转发、签到、积分统计都只用它。客户端在不在同一台机器上，对这三件事没有影响。</p>
      <p class="tiny muted" style="margin:0">旧版把「未检测到客户端」渲染成红字 + 只留「重新检测 / 从本机导入」，等于告诉服务器用户「你用不了」—— 那是把<b>一种部署形态</b>当成了错误。</p>
    </div>
    ${capMatrixHtml()}
    <div class="dsec">
      <h4>想把另一台机器上的账号搬过来</h4>
      <p class="tiny muted" style="margin:0">在那台机器上「设置 → 备份 → 导出账号」，得到 JSON；回到这里用「导入备份文件」。备份里含凭据，导入后刷新与网关立即生效，不需要再登录一次。</p>
    </div>
  `, "无客户端说明");
}

/* ── 授权弹窗：链接 + 二维码 + 轮询 ──
 *
 * 设计要点（为什么不是「点一下自动打开浏览器」就完事）：
 *   ① 服务器上 `openInBrowser` 必然失败（没有 GUI），旧实现整个流程就断在这里；
 *   ② 所以**弹窗本身就是完整路径**：链接可复制、二维码可扫、状态自己轮询；
 *   ③ 桌面形态只是「额外帮你自动开一次浏览器」，失败不报错、不影响上面的路径。
 *
 * 平台差异只有一处：Trae 的授权页在「认证中」会探 `127.0.0.1:17388` 判断客户端在线，
 * 远程部署必须先把这条端口接回去（ssh -L）或手工粘贴回调链接；WB / Qoder 是纯轮询，
 * 服务端就能收结果，不需要任何本机端口。 */
const AUTH_TTL = 300;   // 与后端 `OAUTH_TIMEOUT_SECONDS` 对齐（5 分钟）
let authTimer = null;   // 倒计时句柄；关闭弹窗 / 超时 / 成功都要清，否则会往已销毁的 DOM 写

/** 二维码（**原型示意**）：真实现引 qrcode 库渲染同一个 `verificationUri`；
    原型不引依赖，画确定性的伪点阵 + 三个定位角，只为评审「版面留没留位置」。 */
function qrSvg(seed) {
  const N = 25, M = 4;
  let h = 2166136261;
  for (let i = 0; i < seed.length; i++) h = ((h ^ seed.charCodeAt(i)) * 16777619) >>> 0;
  const rnd = () => ((h = (h * 1664525 + 1013904223) >>> 0) / 4294967296);
  const inFinder = (x, y) => (x < 7 && y < 7) || (x > N - 8 && y < 7) || (x < 7 && y > N - 8);
  let cells = "";
  for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) {
    if (inFinder(x, y) || rnd() <= 0.5) continue;
    cells += `<rect x="${x + M}" y="${y + M}" width="1" height="1"/>`;
  }
  const finder = (x, y) => `<rect x="${x + M}" y="${y + M}" width="7" height="7"/>` +
    `<rect x="${x + M + 1}" y="${y + M + 1}" width="5" height="5" fill="#fff"/>` +
    `<rect x="${x + M + 2}" y="${y + M + 2}" width="3" height="3"/>`;
  return `<svg viewBox="0 0 ${N + M * 2} ${N + M * 2}" shape-rendering="crispEdges" role="img" aria-label="授权二维码（原型示意）">
    <rect width="${N + M * 2}" height="${N + M * 2}" fill="#fff"/>
    <g fill="#111">${cells}${finder(0, 0)}${finder(N - 7, 0)}${finder(0, N - 7)}</g>
  </svg>`;
}

/** 授权地址（示意）：三家各用自己的授权页域名。 */
function authUrlFor(s, nonce) {
  const tag = `${s.platform}_${s.region}_${nonce}`;
  if (s.platform === "workbuddy") return `${s.region === "cn" ? "https://www.codebuddy.cn" : "https://www.codebuddy.ai"}/login?state=${tag}`;
  if (s.platform === "trae") return `${s.region === "cn" ? "https://www.trae.cn" : "https://www.trae.ai"}/authorize?login_channel=native_ide&state=${tag}`;
  return `${s.region === "cn" ? "https://qoder.cn" : "https://qoder.com"}/device?code=${tag}`;
}

const fmtLeft = (sec) => `${Math.floor(sec / 60)}:${String(sec % 60).padStart(2, "0")}`;

function ensureAuthOverlay() {
  let el = $("#auth-overlay");
  if (el) return el;
  el = document.createElement("div");
  el.className = "overlay";
  el.id = "auth-overlay";
  el.setAttribute("aria-hidden", "true");
  el.innerHTML = `<div class="auth" role="dialog" aria-modal="true" aria-labelledby="auth-title"></div>`;
  document.body.appendChild(el);
  el.addEventListener("click", (e) => { if (e.target.id === "auth-overlay") closeAuth(); });
  return el;
}

function openAuth() {
  const s = curScope();
  /* 每次打开 / 重新生成都换 nonce：旧 state 立刻作废，与后端「一 state 一登录」一致。 */
  const nonce = Math.random().toString(36).slice(2, 10);
  state.auth = { step: "waiting", left: AUTH_TTL, nonce, cb: "", url: authUrlFor(s, nonce), who: "" };
  const el = ensureAuthOverlay();
  el.classList.add("open");
  el.setAttribute("aria-hidden", "false");
  paintAuth();
  clearInterval(authTimer);
  authTimer = setInterval(() => {
    const a = state.auth;
    if (!a || a.step !== "waiting") { clearInterval(authTimer); authTimer = null; return; }
    a.left -= 1;
    if (a.left <= 0) { a.step = "expired"; clearInterval(authTimer); authTimer = null; paintAuth(); return; }
    /* 只改倒计时文本，不整块重绘 —— 重绘会把用户在回调输入框里的光标打掉。 */
    const left = $("#auth-left");
    if (left) left.textContent = fmtLeft(a.left);
  }, 1000);
}

function closeAuth() {
  clearInterval(authTimer); authTimer = null;
  state.auth = null;
  const el = $("#auth-overlay");
  if (el) { el.classList.remove("open"); el.setAttribute("aria-hidden", "true"); }
}

function paintAuth() {
  const el = $("#auth-overlay");
  const a = state.auth;
  if (!el || !a) return;
  el.querySelector(".auth").innerHTML = authDialogHtml();
}

function authDialogHtml() {
  const s = curScope(), a = state.auth;
  const trae = s.platform === "trae";

  if (a.step === "done") {
    return `<div class="auth-head">
      <div class="t"><h3 id="auth-title">已登录 ${esc(scopeLabel(state.scope))}</h3>
        <p>授权结果已由服务端轮询取回，账号写进账号库。</p></div>
      <button class="cp-x" data-act="auth-close" aria-label="关闭">✕</button>
    </div>
    <div class="auth-body" style="grid-template-columns:1fr">
      <div class="auth-done">
        <div class="who"><span class="badge ok">${ICON.check}</span>${esc(a.who)}</div>
        <div class="auth-note">凭据已入库：<b>刷新、签到、网关</b>都走这一条，不再需要客户端。<br>
          ${trae ? "Trae 的刷新要发 DeviceProof，私钥只在内存里用，不落盘、不进日志。" : "授权结果里没有设备指纹，服务端轮询即可。"}</div>
      </div>
    </div>
    <div class="auth-foot"><span class="grow"></span>
      <button class="btn primary" data-act="auth-complete">${ICON.check}完成</button>
    </div>`;
  }

  const expired = a.step === "expired";
  return `<div class="auth-head">
      <div class="t"><h3 id="auth-title">登录 ${esc(scopeLabel(state.scope))}</h3>
        <p>授权在浏览器里完成，本窗口只负责等结果 —— 浏览器在哪台机器上都行。</p></div>
      <button class="cp-x" data-act="auth-close" aria-label="关闭">✕</button>
    </div>
    <div class="auth-body">
      <div class="auth-qr">
        <div class="qr-frame">${qrSvg(a.url)}</div>
        <div class="qr-cap">手机扫码，或复制链接<br>在任意浏览器打开</div>
      </div>
      <div class="auth-right">
        ${trae ? tunnelHtml() : ""}
        <div class="auth-status">
          ${expired
            ? `<span class="badge warn">已超时</span><span class="tiny muted">这个 state 已作废，重新生成一条</span>`
            : `<span class="spinner" aria-hidden="true"></span><span>等待授权…</span><span class="left" id="auth-left">${fmtLeft(a.left)}</span>`}
        </div>
        <div class="link-box">
          <code title="${esc(a.url)}">${esc(a.url)}</code>
          <button class="btn xs" data-act="copy|${esc(a.url)}">${ICON.copy}复制</button>
        </div>
        <ol class="auth-steps">
          <li><i>1</i><span>用手机或任意电脑的浏览器打开上面的链接。</span></li>
          <li><i>2</i><span>登录并点「授权」——<b>不需要在这台机器上装客户端</b>。</span></li>
          <li><i>3</i><span>本窗口自动收到结果，账号直接进账号库。</span></li>
        </ol>
        ${trae ? "" : `<div class="auth-note"><b>不需要本机回调。</b>服务端轮询官方接口取结果，所以服务器 / 容器里也能登录完成。</div>`}
      </div>
    </div>
    <div class="auth-foot">
      <span class="tiny muted" style="align-self:center">${expired ? "超时后必须重新生成（旧 state 已作废）" : "关闭窗口后这条链接立即失效"}</span>
      <span class="grow"></span>
      <button class="btn" data-act="auth-retry">${ICON.refresh}重新生成</button>
      <button class="btn primary" data-act="auth-done"${expired ? " disabled" : ""}>模拟：已完成授权</button>
    </div>`;
}

/** Trae 专属限制块（★ 必须说实话，别画一个「扫码就能用」的饼）。
 *
 *  实测两处硬依赖，缺一不可：
 *    ① **设备私钥**：`storage.json` 的 icube 条目里那把 EC P-256 私钥 —— 换 token 要它签名、
 *       续期（DeviceProof）也要它。本机没客户端 = 没有这把钥匙，授权页登得进去，
 *       换 token 会失败在 20403。备份里只有 `device_bindings`（uid → deviceId），**不含私钥**。
 *    ② **127.0.0.1:17388**：授权页停在「认证中」时会探这个端口，远程部署得用 ssh -L 接回来。
 *  ⇒ 所以 Trae 的「无客户端」不是「扫码即可」，而是「把客户端那把钥匙带过来」。 */
function tunnelHtml() {
  const cmd = "ssh -L 17388:127.0.0.1:17388 root@your-server";
  const store = "%APPDATA%\\Trae CN\\User\\globalStorage\\storage.json";
  return `<div class="tunnel">
    <div class="hd">${ICON.warn}<span>Trae 不能纯浏览器授权：它要客户端里那把设备私钥</span></div>
    <p class="tiny muted" style="margin:0">Trae 的<b>换 token 与续期</b>都用客户端 <span class="mono">storage.json</span> 里的 icube 设备密钥（EC P-256）签名。本机没有客户端就没有这把钥匙 —— 授权页能登进去，最后一步会失败在 <span class="mono">20403</span>。备份文件里只有设备绑定，<b>不含私钥</b>。</p>
    <p class="tiny muted" style="margin:0"><b>两条现实路径：</b></p>
    <div class="code-line"><code>${esc(store)}</code>
      <button class="btn xs" data-act="copy|${esc(store)}">${ICON.copy}复制路径</button></div>
    <p class="tiny muted" style="margin:0">① 把装了客户端那台机器的这个文件拷到服务器<b>同一路径</b>，再回来授权；<br>
      ② 或者不在这台机器登录 —— 用「导入备份文件」搬已有账号，但<b>续期仍要这把私钥</b>，没有就只能用到 access_token 过期。</p>
    <p class="tiny muted" style="margin:0">另外授权页还要探 <span class="mono">127.0.0.1:17388</span> 判断客户端在线。它在你的浏览器机器上，不在服务器上，所以要么开端口转发：</p>
    <div class="code-line"><code>${esc(cmd)}</code>
      <button class="btn xs" data-act="copy|${esc(cmd)}">${ICON.copy}复制</button></div>
    <p class="tiny muted" style="margin:0">要么把授权后地址栏那串 <span class="mono">127.0.0.1:17388/authorize?…</span> 贴进来：</p>
    <div class="row" style="gap:8px">
      <input class="inp" id="auth-cb" placeholder="http://127.0.0.1:17388/authorize?authCodeInfo=…"
        value="${esc(state.auth.cb || "")}" style="flex:1" autocomplete="off" />
      <button class="btn sm" data-act="auth-cb">解析</button>
    </div>
  </div>`;
}

/** 模拟「浏览器那边授权完成」—— 真实现里这是 `oauth_status` 返回 `done`。 */
function finishAuth() {
  const a = state.auth;
  if (!a || a.step === "done") return;
  a.step = "done";
  a.who = curScope().platform === "trae" ? "jackey@example.com" : "ops@example.com";
  paintAuth();
}

/** 「完成」：把账号写进账号库（真实现走 `reconcileAccounts` 后重绘）。 */
function completeAuth() {
  const a = state.auth, s = curScope();
  if (!a) return;
  const acc = makeAccount(`srv-${Date.now()}`, `server-${s.accounts.length + 1}`, a.who, {
    remark: "服务器授权", credits: 500, creditsTotal: 1000, programs: {},
    lastUsed: "刚刚", todayTokens: 0, totalTokens: 0,
  });
  s.accounts.push(acc);
  closeAuth();
  renderAll();
  toast("ok", `已添加 ${acc.name}`, "凭据已入库 · 网关立即可用", {
    label: "去网关", run: () => { state.dest = "gateway"; renderAll(); },
  });
}

/** 粘贴凭据抽屉：服务器场景下唯一「不用浏览器」的入库路径。 */
function drawerPaste() {
  state.drawer = { kind: "paste" };
  openDrawer(`
    <p class="tiny muted" style="margin:0">从任意一台装了客户端的机器复制凭据，或在浏览器授权后手工粘贴。本机不需要装客户端。</p>
    <div class="dsec">
      <h4>${esc(scopeLabel(state.scope))} 的凭据</h4>
      <textarea class="inp area" id="paste-box" rows="6" placeholder="${esc(pastePlaceholder())}" spellcheck="false"></textarea>
      <p class="tiny muted" style="margin:8px 0 0">${esc(pasteHint())}。凭据只写入本机账号库，不上传任何地方。</p>
    </div>
    <div class="dsec">
      <h4>为什么可以手工粘贴</h4>
      <p class="tiny muted" style="margin:0">账号库存的就是凭据本身，「从本机导入」只是替你去客户端目录里读一次。入库之后，刷新、签到、网关走的是同一条路 —— 所以「没客户端」不影响这三件事。</p>
    </div>
  `, "粘贴授权凭据", `<button class="btn" data-act="close-drawer">取消</button>
     <button class="btn primary" data-act="paste-save">${ICON.check}验证并添加</button>`);
}

/* ── 不可逆操作的确认 Dialog ── */
let pendingConfirm = null;
/* 与 `pendingConfirm` 成对：取消时要还原那个「已经显示新值」的控件。 */
let pendingConfirmCancel = null;
function openConfirm(o) {
  $("#confirm-title").textContent = o.title;
  $("#confirm-body").innerHTML = o.body;
  const ok = $("#confirm-ok");
  ok.textContent = o.okLabel || "确认";
  ok.className = "btn " + (o.danger === false ? "primary" : "danger");
  pendingConfirm = o.onOk || null;
  /* ★ `onCancel`：有些确认框的**控件已经显示新值**了（如监听地址下拉、开关），
     取消时必须把它退回去 —— 否则用户看到「已开放局域网」而其实没有。
     这一步只能由调用方做，因为只有它知道该还原哪个控件。 */
  pendingConfirmCancel = o.onCancel || null;
  $("#confirm-overlay").classList.add("open");
  $("#confirm-overlay").setAttribute("aria-hidden", "false");
}
function closeConfirm() {
  $("#confirm-overlay").classList.remove("open");
  $("#confirm-overlay").setAttribute("aria-hidden", "true");
  pendingConfirm = null;
  pendingConfirmCancel = null;
}

/* ══════════════════════ 应用更新：升级前先讲清「这一版改了什么」══════════════════════
 *
 * 用户原话：「每次升级都不知道这个版本的变化内容是什么」。
 * 旧实现（侧栏 ↑ → 抽屉里三行 bullet → 点了立刻下载）有两处硬伤：
 *   ① 说明与动作塞在同一个抽屉里，说明沦为背景 —— 用户根本来不及读；
 *   ② 一进「升级」就开始下载：**不可逆动作发生在读懂之前**。
 *
 * 现在拆成「先说明，后决定」，四个阶段全部在同一枚弹窗里：
 *   available（这一版改了什么 + 立即升级）→ downloading（进度，期间不可关闭）
 *   → ready（已下载，等重启）；失败走 error（说清失败原因 + 重试 / 打开下载页）。
 *
 * 两个刻意的取舍：
 *   - **破坏性变更置顶**（`.upd-alert`）：混在长列表里必然被划走，端口 / 数据格式这类
 *     一旦漏看就是「升级完直接用不了」。
 *   - **进度只刷节点、不重画弹窗**：整块 innerHTML 重写会把正文滚动位置打回顶部，
 *     正在读说明的人被弹回第一行（本仓已出过同类事故：抽屉重画导致旧节点脱离文档）。
 */
let updTimer = null;

function updBusy() { return state.update.stage === "downloading"; }

/* 「10 月 17 日 18:33」：同一年省略年份，减少噪声；解析失败就不显示，不留一个假日期。 */
function fmtUpdDate(iso) {
  const d = new Date(iso);
  if (!iso || Number.isNaN(d.getTime())) return "";
  const pad = (n) => String(n).padStart(2, "0");
  const md = `${d.getMonth() + 1} 月 ${d.getDate()} 日 ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  return d.getFullYear() === new Date().getFullYear() ? md : `${d.getFullYear()} 年 ${md}`;
}

function updHeadHtml() {
  /* 说明态页头三行：标题「发现新版本」、第二行「现版本：v…」、第三行「新版本：v…，发布于 …」。
     发布时间只属于新版本（issue #284 评论 8145983047）。查不到更新信息时**不摆**包大小：
     那是上一次检查的旧值，摆在失败态里等于告诉用户「这次也查到了」。 */
  const when = state.update.stage === "error" ? "" : fmtUpdDate(APP_UPDATE.publishedAt);
  const meta = [`现版本：v${esc(APP_UPDATE.current)}`];
  if (state.update.stage === "error") {
    meta.push("无法获取更新信息");
  } else if (APP_UPDATE.size) {
    meta.push(esc(APP_UPDATE.size));
  }
  const newLine = state.update.stage === "available"
    ? `<p>新版本：v${esc(APP_UPDATE.latest)}${when ? `，发布于 ${esc(when)}` : ""}</p>`
    : "";
  const titles = {
    available: "发现新版本",
    downloading: `正在升级到 <b>v${esc(APP_UPDATE.latest)}</b>`,
    ready: `v${esc(APP_UPDATE.latest)} 已就绪`,
    error: "无法完成更新检查",
  };
  const mark = state.update.stage === "error" ? ICON.warn : ICON.download;
  return `
    <header class="upd-head">
      <span class="upd-mark${state.update.stage === "error" ? " bad" : ""}">${mark}</span>
      <div class="upd-head-t">
        <h3 id="upd-title">${titles[state.update.stage] || titles.available}</h3>
        <p>${meta.join(" · ")}</p>
        ${newLine}
      </div>
      <button class="icon-btn" data-act="upd-close" title="${updBusy() ? "下载中不能关闭" : "关闭"}"
        aria-label="关闭"${updBusy() ? " disabled" : ""}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M18 6 6 18M6 6l12 12"/></svg>
      </button>
    </header>`;
}

/* 分组渲染：组标题 + 条目。**不解析 markdown** —— 版本说明来自外部发布资产，
   这里只吃 { title, items[] } 纯文本，`esc()` 之后才进 innerHTML。 */
function updBreakingHtml() {
  /* 装完之后再喊「升级前必读」是自相矛盾的（已经升了）⇒ 只在说明 / 下载两态出现。
     失败态不渲染更新内容（见 renderUpdateDialog）：没有可信数据就不摆数据。 */
  if (state.update.stage === "ready") return "";
  const items = APP_UPDATE.breaking || [];
  if (!items.length) return "";
  return `<div class="upd-alert" role="alert" data-upd-breaking>
    <div class="upd-alert-h">${ICON.warn}<b>升级前必读</b><span class="upd-count">${items.length} 项会改变既有行为</span></div>
    <ul class="upd-alert-list">
      ${items.map((x) => `<li><b>${esc(x.title)}</b><span>${esc(x.desc)}</span></li>`).join("")}
    </ul>
  </div>`;
}

function updNotesHtml() {
  const secs = APP_UPDATE.sections || [];
  if (!secs.length) {
    /* 拿不到说明就**如实说**，不要留一块空标题假装「本版没有更新」。 */
    return `<div class="upd-sec" data-upd-notes-empty>
      <h4>本版更新</h4>
      <p class="upd-empty">这次发布没有附带说明。可以打开完整发布说明查看提交记录。</p>
    </div>`;
  }
  const total = secs.reduce((n, s) => n + s.items.length, 0);
  return `<div class="upd-sec" data-upd-notes>
    <h4>本版更新 <span class="upd-count">${secs.length} 组 · ${total} 条</span></h4>
    ${secs.map((s) => `<div class="upd-grp">
      <b>${esc(s.title)}</b>
      <ul class="upd-list">${s.items.map((i) => `<li>${esc(i)}</li>`).join("")}</ul>
    </div>`).join("")}
  </div>`;
}

function updOlderHtml() {
  const older = APP_UPDATE.older || [];
  if (!older.length) return "";
  if (!state.update.olderOpen) {
    return `<button class="upd-more" data-act="upd-older" aria-expanded="false">
      ${ICON.clock}<span>更早的 ${older.length} 个版本</span><span class="upd-caret">▾</span></button>`;
  }
  return `<div class="upd-sec" data-upd-older>
    <button class="upd-more" data-act="upd-older" aria-expanded="true">
      ${ICON.clock}<span>收起更早版本</span><span class="upd-caret">▴</span></button>
    ${older.map((v) => `<div class="upd-grp is-older">
      <div class="upd-grp-h"><b>v${esc(v.version)}</b><span class="upd-count">${esc(fmtUpdDate(v.publishedAt))}</span></div>
      <ul class="upd-list">${v.items.map((i) => `<li>${esc(i)}</li>`).join("")}</ul>
    </div>`).join("")}
  </div>`;
}

/* 阶段块：进度 / 就绪 / 失败。三种都在正文顶部 —— 眼睛刚落在标题下方就能看到结果。 */
function updStageHtml() {
  if (state.update.stage === "downloading") {
    const p = Math.max(0, Math.min(100, Math.round(state.update.progress)));
    return `<div class="upd-progress" data-upd-progress>
      <div class="upd-pbar"><i style="width:${p}%"></i></div>
      <div class="upd-pmeta"><span>正在下载并安装 · 期间不要退出应用</span><span data-upd-pct>${p}%</span></div>
    </div>`;
  }
  if (state.update.stage === "ready") {
    return `<div class="upd-alert ok" role="status" data-upd-ready>
      <div class="upd-alert-h">${ICON.check}<b>下载完成，重启后生效</b></div>
      <p class="upd-alert-p">重启只需几秒；账号库、网关设置与请求日志都会保留。</p>
    </div>`;
  }
  if (state.update.stage === "error") {
    return `<div class="upd-alert bad" role="alert" data-upd-error>
      <div class="upd-alert-h">${ICON.warn}<b>检查更新失败</b></div>
      <p class="upd-alert-p">无法连接更新源（GitHub Releases 不可达）。若本机需要代理，可在「全局设置 → 更新代理」里填写后重试；也可以直接打开下载页手动安装。</p>
    </div>`;
  }
  return "";
}

function updFootHtml() {
  const st = state.update.stage;
  if (st === "downloading") {
    return `<span class="upd-foot-hint">${ICON.clock}下载完成后会提示你重启</span><span class="upd-spacer"></span>
      <button class="btn" disabled><i class="spinner"></i>下载中</button>`;
  }
  if (st === "ready") {
    return `<span class="upd-foot-hint">${ICON.check}v${esc(APP_UPDATE.latest)} 已下载</span><span class="upd-spacer"></span>
      <button class="btn" data-act="upd-later">稍后重启</button>
      <button class="btn primary" data-act="upd-restart">${ICON.refresh}立即重启</button>`;
  }
  if (st === "error") {
    return `<button class="btn ghost sm" data-act="upd-release">${ICON.external}打开下载页</button><span class="upd-spacer"></span>
      <button class="btn" data-act="upd-later">关闭</button>
      <button class="btn primary" data-act="upd-retry">${ICON.refresh}重试</button>`;
  }
  return `<button class="btn ghost sm" data-act="upd-release">${ICON.external}查看完整发布说明</button><span class="upd-spacer"></span>
    <button class="btn" data-act="upd-later">稍后升级</button>
    <button class="btn primary" data-act="upd-start">${ICON.download}立即升级</button>`;
}

function renderUpdateDialog() {
  const box = $("#update-overlay");
  if (!box) return;
  /* 失败态只有「为什么失败 + 怎么办」：查不到就没有可信的版本内容，
     把旧说明摆在旁边会让人以为「这些也查到了」。 */
  const body = state.update.stage === "error"
    ? updStageHtml()
    : `${updStageHtml()}${updBreakingHtml()}${updNotesHtml()}${updOlderHtml()}`;
  box.innerHTML = `<div class="upd" role="dialog" aria-modal="true" aria-labelledby="upd-title" data-upd-stage="${state.update.stage}">
    ${updHeadHtml()}
    <div class="upd-body">${body}</div>
    <footer class="upd-foot">${updFootHtml()}</footer>
  </div>`;
}

function openUpdateDialog(stage) {
  state.update.stage = stage || "available";
  if (state.update.stage === "available") state.update.progress = 0;
  state.update.open = true;
  $("#update-overlay").classList.add("open");
  $("#update-overlay").setAttribute("aria-hidden", "false");
  renderUpdateDialog();
  /* 打开即把焦点落到主操作上：键盘用户不用先 Tab 一圈才知道「升级」在哪。
     失败态落到「重试」，与「主操作 = 最可能想做的事」同一条判据。 */
  const main = $("#update-overlay").querySelector('[data-act="upd-start"], [data-act="upd-retry"], [data-act="upd-restart"]');
  if (main) main.focus();
}

function closeUpdateDialog() {
  stopUpdateTimer();
  state.update.open = false;
  /* 记住「这版看过了」：自动检查每 30 分钟一轮，不能每次都把说明弹回用户脸上。 */
  state.update.seenVersion = APP_UPDATE.latest;
  $("#update-overlay").classList.remove("open");
  $("#update-overlay").setAttribute("aria-hidden", "true");
  $("#update-overlay").innerHTML = "";
}

function stopUpdateTimer() {
  if (updTimer) { clearInterval(updTimer); updTimer = null; }
}

/* 进度只改两个节点（宽度 + 百分比）：整块重画会把正文滚动位置打回顶部。 */
function paintUpdateProgress() {
  const p = Math.max(0, Math.min(100, Math.round(state.update.progress)));
  const bar = $("#update-overlay .upd-pbar > i");
  const pct = $("#update-overlay [data-upd-pct]");
  if (bar) bar.style.width = p + "%";
  if (pct) pct.textContent = p + "%";
}

function startUpdateDownload() {
  if (updBusy()) return;
  state.update.stage = "downloading";
  state.update.progress = 0;
  renderUpdateDialog();
  stopUpdateTimer();
  /* 原型用定时器模拟 tauri updater 的 chunk 事件；真实实现按 received/total 计算。 */
  updTimer = setInterval(() => {
    state.update.progress = Math.min(100, state.update.progress + 9);
    paintUpdateProgress();
    if (state.update.progress < 100) return;
    stopUpdateTimer();
    state.update.stage = "ready";
    renderUpdateDialog();
    toast("ok", `v${APP_UPDATE.latest} 已下载`, "重启应用后生效");
    const btn = $("#update-overlay").querySelector('[data-act="upd-restart"]');
    if (btn) btn.focus();
  }, 200);
}

/* ── 应用更新入口（数据驱动，见 demo-data.js 的 APP_UPDATE）── */
function checkUpdate() {
  /* `?err=update` 深链：与 gateway / usage 的错误态同一套约定，便于直接复现失败分支。 */
  if (state.errors.update) { openUpdateDialog("error"); return; }
  if (!APP_UPDATE.hasUpdate) {
    toast("ok", `已是最新版本 v${APP_UPDATE.current}`, "上次检查：刚刚");
    return;
  }
  openUpdateDialog("available");
}

/* ══════════════════════ 命令面板 ══════════════════════ */
function paletteItems(q) {
  const items = [];
  DESTINATIONS.forEach((d) => items.push({ grp: "页面", title: d.label, sub: `${scopeLabel(state.scope)} · 跳转`, icon: d.icon, run: () => { state.dest = d.id; state.selected.clear(); renderAll(); } }));
  Object.keys(SCOPES).forEach((id) => {
    const c = currentAccount(id);
    items.push({ grp: "作用域", title: scopeLabel(id), sub: `${c ? "已登录 " + c.name : "未登录"} · ${SCOPES[id].accounts.length} 个账号`, icon: PLATFORMS[SCOPES[id].platform].mark, run: () => switchScope(id) });
  });
  Object.keys(SCOPES).forEach((sid) => {
    SCOPES[sid].accounts.forEach((a) => items.push({
      grp: "账号", title: a.name, sub: `${scopeLabel(sid)} · ${maskEmail(a.email) || a.remark || ""}`, icon: ICON.accounts,
      run: () => { if (sid !== state.scope) switchScope(sid, true); state.dest = "accounts"; state.q = a.name; renderAll(); setTimeout(() => drawerAccount(a.id), 60); },
    }));
  });
  items.push({ grp: "动作", title: "刷新当前作用域", sub: scopeLabel(state.scope), icon: ICON.refresh, run: () => doRefresh() });
  items.push({ grp: "动作", title: "添加账号", sub: scopeLabel(state.scope), icon: ICON.plus, run: () => drawerAdd() });
  items.push({ grp: "动作", title: "一键签到全部账号", sub: `${curScope().accounts.filter((a) => !a.checkedIn).length} 个未签到`, icon: ICON.spark, run: () => batchCheckin() });
  items.push({ grp: "动作", title: "切换明暗主题", sub: "立即生效", icon: ICON.wand, run: () => toggleTheme() });
  items.push({ grp: "动作", title: "打开数据目录", sub: "~/.buddy-switch/", icon: ICON.shield, run: () => toast("ok", "已在文件管理器中打开", "~/.buddy-switch/") });

  const k = q.trim().toLowerCase();
  if (!k) return items;
  return items.filter((i) => (i.title + " " + (i.sub || "") + " " + i.grp).toLowerCase().includes(k));
}

function renderPalette() {
  const items = paletteItems(state.palette.q);
  if (state.palette.cursor >= items.length) state.palette.cursor = Math.max(0, items.length - 1);
  let html = "", lastGrp = "";
  items.forEach((it, i) => {
    if (it.grp !== lastGrp) { html += `<div class="palette-grp">${it.grp}</div>`; lastGrp = it.grp; }
    html += `<button class="palette-item${i === state.palette.cursor ? " cursor" : ""}" data-act="pal-run|${i}">
      <span class="ico">${it.icon}</span><span class="t"><b>${esc(it.title)}</b><span>${esc(it.sub || "")}</span></span></button>`;
  });
  $("#palette-list").innerHTML = html || `<div class="empty" style="padding:36px 16px"><div class="ico">${ICON.search}</div><b>没有匹配项</b><p>换个关键词试试。</p></div>`;
  window.__palItems = items;
}

function openPalette() {
  state.palette.open = true; state.palette.q = ""; state.palette.cursor = 0;
  $("#palette-overlay").classList.add("open");
  $("#palette-overlay").setAttribute("aria-hidden", "false");
  $("#palette-input").value = "";
  renderPalette();
  setTimeout(() => $("#palette-input").focus(), 30);
}
function closePalette() {
  state.palette.open = false;
  $("#palette-overlay").classList.remove("open");
  $("#palette-overlay").setAttribute("aria-hidden", "true");
}

/* ══════════════════════ 作用域菜单 ══════════════════════ */
function renderScopeMenu() {
  const ids = Object.keys(SCOPES);
  const all = aggAll();
  const attention = all.filter((x) => aggNeedsAttention(x.a)).length;
  /* ★「聚合」放在**第一项**，并且用一条分隔线把它和「作用域（平台 × 区域）」分开。
     两个理由：
       · 它是最高频入口（默认想看的就是全量），排在 6 个作用域之后意味着每次都要扫完菜单；
       · 它**不是第 7 个作用域** —— 分隔线 + 独立分组标题让「聚合 ≠ 作用域」在视觉上成立，
         否则用户会以为多了一个能切的作用域（真实实现里这还关系到 `Scope` 是封闭字面量）。 */
  const aggItem = `<div class="grp">全部</div>
    <button class="scope-item agg-entry${state.agg ? " on" : ""}" data-act="scope|aggregate">
      <span class="scope-mark" style="background:color-mix(in oklab, var(--primary) 20%, transparent);color:var(--primary)">${ICON.grid}</span>
      <span class="t"><b>聚合 <span class="dim">· 全部账号</span></b>
        <span>${all.length} 个账号${attention ? ` · ${attention} 个需处理` : ""} · 跨 ${aggScopeIds().length} 个作用域</span></span>
    </button>
    <div class="sep"></div>`;
  $("#scope-menu").innerHTML = aggItem + `<div class="grp">作用域（平台 × 区域）</div>` + ids.map((id, i) => {
    const s = SCOPES[id], p = PLATFORMS[s.platform], c = currentAccount(id);
    return `<button class="scope-item${!state.agg && id === state.scope ? " on" : ""}" data-act="scope|${id}">
      <span class="scope-mark" style="background:color-mix(in oklab, ${p.accent} 18%, transparent);color:${p.accent}">${p.mark}</span>
      <span class="t"><b>${scopeLabel(id)}</b>
        <span>${c ? "已登录 " + esc(c.name) : s.installed ? "未登录" : "未装客户端"} · ${s.accounts.length} 个账号${expiredCount(s) ? ` · ${expiredCount(s)} 个需处理` : ""}</span></span>
      <span class="run-pill${s.running ? "" : " off"}" style="height:18px;padding:0 7px"><i class="dot"></i></span>
      <span class="key">⌘${i + 1}</span>
    </button>`;
  }).join("") + `<div class="hint-row">作用域决定「我现在管的是哪一套账号」。选「聚合」看全部 6 个作用域的账号；选任一作用域回到它的账号页。</div>`;
}

/* ══════════════════════ 行为 ══════════════════════ */
/** 进入聚合视图。**不改 `state.scope`** —— 退出时原样回到原来的作用域与页面。 */
function enterAggregate() {
  closeScopeMenu();
  if (state.agg) return;
  state.agg = true;
  state.selected.clear();     /* 选择集里是裸 id，跨到聚合页必须清（否则与 ref 混存） */
  state.acctMenu = null;
  state.q = "";
  state.aggQ = "";
  closeAcctMenu();
  renderAll();
  toast("ok", "已进入聚合视图", `${aggAll().length} 个账号 · 7 个作用域铺在一屏`);
}

function switchScope(id, silent) {
  if (id === "aggregate") { enterAggregate(); return; }
  /* 从聚合页选任一作用域 = 离开聚合，回到它的账号页（顶栏是唯一出口，必须通）。 */
  const leavingAgg = state.agg;
  if (!leavingAgg && id === state.scope) { closeScopeMenu(); return; }
  closeScopeMenu();
  state.agg = false;
  state.scope = id;
  state.selected.clear();
  state.q = "";
  state.aggQ = "";
  state.aggFilterOpen = false;
  /* 菜单跟着账号走：不清掉的话，切到另一个作用域时同 id 的账号会被误挂上菜单。 */
  closeAcctMenu();
  state.checkinResult = null;
  state.loading = true;
  renderAll();
  setTimeout(() => {
    state.loading = false;
    renderAll();
    if (!silent) toast("ok", (leavingAgg ? "已离开聚合视图，进入 " : "已切换到 ") + scopeLabel(id), `${curScope().accounts.length} 个账号 · ${curScope().running ? "客户端运行中" : "客户端未运行"}`);
  }, 260);
}
function openScopeMenu() {
  renderScopeMenu();
  const r = $("#scope-trigger").getBoundingClientRect();
  const m = $("#scope-menu");
  m.style.left = r.left + "px";
  m.style.top = r.bottom + 6 + "px";
  m.classList.add("open"); m.setAttribute("aria-hidden", "false");
  $("#scope-trigger").setAttribute("aria-expanded", "true");
}
function closeScopeMenu() {
  $("#scope-menu").classList.remove("open");
  $("#scope-menu").setAttribute("aria-hidden", "true");
  $("#scope-trigger").setAttribute("aria-expanded", "false");
}
function toggleTheme() {
  state.theme = state.theme === "dark" ? "light" : "dark";
  document.documentElement.classList.toggle("dark", state.theme === "dark");
  toast("ok", state.theme === "dark" ? "已切换到深色主题" : "已切换到浅色主题");
}
function doRefresh() {
  /* 顶栏 ⟳ 的进行中反馈：图标旋转 + 禁用（点击必有动效，不再「点了没反应」）。 */
  const btn = $("#refresh-btn");
  if (btn) { btn.classList.add("spinning"); btn.disabled = true; }
  state.loading = true; renderContent();
  setTimeout(() => {
    state.loading = false; renderContent();
    if (btn) { btn.classList.remove("spinning"); btn.disabled = false; }
    toast("ok", "已刷新", scopeLabel(state.scope) + " 的账号与积分状态已更新");
  }, 500);
}
/* ── 卡片「更多」菜单：四类数据**各自**刷新（原型 · 待确认）──────────────
   为什么拆成四个而不是一个「刷新全部」：
     · 积分要走**上游**接口（慢、可能限流）；
     · 今日 Token 读**本机**客户端会话日志 + 网关日志（快，离线也能读）；
     · 签到状态读本机签到记录（快）；
     · 凭据状态读本机 JWT（最快）。
   合成一个动作时，慢的那项把另外三项一起拖住，而且**失败原因分不清**——
   凭据过期的账号其实只有「凭据状态」能刷出真值，另外三项必然失败。
   拆开之后，用户能只刷手上要用的那一项，也能从失败项里看出到底卡在哪一层。 */
const REFRESH_KINDS = [
  { kind: "credits", label: "刷新积分", icon: "refresh", ms: 650, hint: "向上游查询剩余积分与到期时间（最慢，可能被限流）" },
  { kind: "tokens", label: "刷新今日 Token", icon: "usage", ms: 420, hint: "重读本机客户端会话日志 + 网关日志（本地，快）" },
  { kind: "checkin", label: "刷新签到状态", icon: "spark", ms: 260, hint: "重读今天这个账号的签到结果（本地）" },
  { kind: "credential", label: "刷新凭据状态", icon: "key", ms: 180, hint: "重读本机登录凭据的有效期（凭据过期时只有这项还能用）" },
];

/** 某一项刷新的结果。**必须如实**：凭据失效时积分 / Token / 签到读不到，就是失败。 */
function refreshOutcome(a, kind) {
  const dead = a.expired ? "凭据已过期" : a.needsRelogin ? "需要重新登录" : null;
  /* 凭据状态**永远能刷出答案**：它读的是本机凭据，过期与否本身就是要读的结果 ——
     这也是「拆成四项」最直接的好处：账号挂了，至少还能知道挂在哪一步。 */
  if (kind === "credential") {
    return {
      ok: true,
      desc: a.expired ? "凭据已过期 —— 需要重新登录" : a.needsRelogin ? "会话已失效 —— 需要重新登录" : "凭据有效，客户端可正常使用",
    };
  }
  if (dead) {
    const what = kind === "credits" ? "积分" : kind === "tokens" ? "今日 Token" : "签到状态";
    return { ok: false, desc: `${dead}，读不到${what} —— 先在客户端重新登录` };
  }
  if (kind === "credits") {
    return {
      ok: true,
      desc: `积分 ${fmt(a.credits)}${a.expiring ? ` · 7 天内到期 ${fmt(a.expiring)} 积分` : ""}`,
    };
  }
  if (kind === "tokens") return { ok: true, desc: `今日 ${fmtTok(a.todayTokens)} · 累计 ${fmtTok(a.totalTokens)}` };
  return { ok: true, desc: a.checkedIn ? "今日已签到" : "今日未签到" };
}

function acctMenuInner(a, ref) {
  /* `ref` = 裸 id（账号页）或 `${scope}:${id}`（聚合页）。
     进行中态的键必须含 ref —— 否则同一 id 在两个区域会互相吞掉转圈（D4.1 的第二个实例）。 */
  const r = ref || a.id;
  const keyOf = (kind) => `${r}:${kind}`;
  /* 聚合页里 6 个作用域共存，同名的号可能不止一个（`jackey` 在 3 个平台都有）
     ⇒ 菜单头必须带作用域，否则用户不知道这一串动作作用在哪个渠道上。
     账号页的 `ref` 是裸 id，头部保持原样（作用域已知，不必重复）。 */
  const head = r.includes(":") ? `${esc(a.name)} · ${esc(scopeLabel(refScope(r)))}` : esc(a.name);
  return `<div class="am-head">${head}</div>
    <div class="am-grp">刷新</div>
    ${REFRESH_KINDS.map((k) => {
      const busy = state.refreshing.has(keyOf(k.kind));
      const done = state.refreshDone.has(keyOf(k.kind));
      return `<button class="am-item${done ? " done" : ""}" role="menuitem"
        data-act="acct-refresh|${r}|${k.kind}" title="${esc(k.hint)}"${busy ? " disabled" : ""}>
        <span class="am-ico">${busy ? '<span class="spinner"></span>' : done ? ICON.check : ICON[k.icon]}</span>
        <span class="am-lab">${k.label}</span>
        <span class="am-state">${busy ? "刷新中…" : done ? "已更新" : ""}</span>
      </button>`;
    }).join("")}
    <div class="am-sep"></div>
    <div class="am-grp">账号</div>
    ${a.checkedIn
      ? `<button class="am-item" disabled title="今天已经签过，无需重复"><span class="am-ico">${ICON.check}</span><span class="am-lab">今日已签到</span></button>`
      : (a.expired || a.needsRelogin)
        ? `<button class="am-item" disabled title="凭据已失效，先重新登录才能签到"><span class="am-ico">${ICON.spark}</span><span class="am-lab">手动签到</span><span class="am-state">需先登录</span></button>`
        : `<button class="am-item" data-act="act|checkin|${r}"><span class="am-ico">${ICON.spark}</span><span class="am-lab">手动签到</span></button>`}
    <button class="am-item" data-act="act|export|${r}"><span class="am-ico">${ICON.download}</span><span class="am-lab">导出账号</span></button>
    <div class="am-sep"></div>
    <button class="am-item danger" data-act="act|delete|${r}"><span class="am-ico">${ICON.trash}</span><span class="am-lab">删除账号</span></button>
    <div class="am-note">备注与登录态在账号详情里（点卡片打开）</div>`;
}

/* 菜单挂在 **body** 上（`position: fixed`），不塞进卡片：
   卡片高度只有 ~170px，四项刷新的菜单比它还高 —— 塞进去必然溢出卡片；
   而 `#content` 是滚动容器，`overflow:auto` 会把溢出的菜单裁掉。
   真实实现里这就是 Radix `DropdownMenu` 的行为（Portal + 视口定位），原型照它来。 */
function renderAcctMenu() {
  /* `state.acctMenu` 是 ref（裸 id 或 `scope:id`）⇒ 统一用 `refAccount` 解析，
     聚合页因此能打开别的作用域的账号菜单。 */
  const a = state.acctMenu ? refAccount(state.acctMenu) : null;
  let node = document.getElementById("acct-menu");
  if (!a) { if (node) node.remove(); return; }
  if (!node) {
    node = document.createElement("div");
    node.id = "acct-menu";
    node.className = "acct-menu";
    node.dataset.act = "noop";      /* 点菜单空白处不冒泡成「打开账号抽屉」 */
    node.setAttribute("role", "menu");
    document.body.appendChild(node);
  }
  node.setAttribute("aria-label", `刷新 ${a.name} 的数据`);
  node.innerHTML = acctMenuInner(a, state.acctMenu);
}

/**
 * 打开 / 收起「更多」。位置在**打开时算一次**：
 * 之后菜单内容会随「刷新中 → 已更新」重绘，重绘不能让它跳位。
 */
function toggleAcctMenu(id, btn) {
  if (state.acctMenu === id) { closeAcctMenu(); return; }
  state.acctMenu = id;
  renderAcctMenu();
  const node = document.getElementById("acct-menu");
  if (node && btn) {
    const r = btn.getBoundingClientRect();
    const w = node.offsetWidth || 250;
    const h = node.offsetHeight || 210;
    const left = Math.max(12, Math.min(r.right - w, window.innerWidth - w - 12));
    /* 默认从按钮下面展开；下方放不下就翻到上面（与桌面下拉菜单同一套翻转规则）。 */
    let top = r.bottom + 6;
    if (top + h > window.innerHeight - 12) top = Math.max(12, r.top - h - 6);
    node.style.left = `${Math.round(left)}px`;
    node.style.top = `${Math.round(top)}px`;
  }
  renderCurrentList();
}

function closeAcctMenu() {
  if (!state.acctMenu) return;
  state.acctMenu = null;
  renderAcctMenu();     /* 传不了 id ⇒ 内部直接移除节点 */
  renderCurrentList();
}

/** 「重绘当前列表」—— 账号页与聚合页共用一个入口，避免每个动作都写 if (state.agg)。 */
function renderCurrentList() {
  if (state.agg) renderAggList();
  else renderAccountList();
}

/**
 * 新建分组并把账号归入其中。
 *
 * 分组是**自由文本**（后端 `groupName`），所以「新建」= 记到本作用域的分组清单里
 * （下拉下次能选到）+ 立刻归入。空名 / 同名不新建，直接归入已有那个。
 */
function createGroup(id) {
  const a = curScope().accounts.find((x) => x.id === id);
  const input = $("#group-new-input");
  if (!a || !input) return;
  const name = input.value.trim();
  if (!name) {
    toast("err", "分组名不能为空", "输入一个名字，或点「取消」回到原来的分组");
    input.focus();
    return;
  }
  const exists = scopeGroups().includes(name);
  if (!exists) curScope().groups = [...(curScope().groups || []), name];
  state.groupNew = null;
  a.group = name;
  renderAll();
  syncOpenDrawer(id);
  toast("ok", exists ? `${a.name} 已归入「${name}」` : `已新建分组「${name}」`,
    exists ? "该分组已存在，直接归入" : "分组下拉里下次可以直接选它");
}

/** 改分组：写回账号 + 重绘（抽屉保持当前 Tab，列表上的分组统计同步）。 */
function setAccountGroup(id, group) {
  const a = curScope().accounts.find((x) => x.id === id);
  if (!a || a.group === group) return;
  a.group = group;
  renderAll();
  syncOpenDrawer(id);
  toast("ok", `${a.name} 已归入「${group}」`, "分组只影响本机的整理方式");
}

/** 抽屉正开着这个账号时重绘它（保持当前 Tab）；没开着就什么都不做。 */
function syncOpenDrawer(id) {
  if (state.drawer && state.drawer.kind === "account" && state.drawer.id === id) drawerAccount(id);
}

/**
 * 刷新某个账号的**某一项**数据。
 *
 * 菜单**不关**：刷完一项还想刷另一项是很常见的（比如先看凭据再决定要不要刷积分），
 * 关掉菜单等于让用户重新点开一次；而且进行中/已更新这两个状态只有在菜单里才看得见。
 */
function refreshAccountPart(id, kind) {
  /* `id` 可能是裸 id（账号页）或 `scope:id`（聚合页）—— `refAccount` 两种都认。 */
  const a = refAccount(id);
  const conf = REFRESH_KINDS.find((k) => k.kind === kind);
  if (!a || !conf) return;
  const key = `${id}:${kind}`;
  if (state.refreshing.has(key)) return;
  state.refreshing.add(key);
  state.refreshDone.delete(key);
  renderCurrentList();
  renderAcctMenu();
  /* 抽屉开着同一个账号时也要重绘：指标块上的 ⟳ 就在抽屉里，不重绘就没有「进行中」。 */
  syncOpenDrawer(id);
  setTimeout(() => {
    state.refreshing.delete(key);
    const outcome = refreshOutcome(a, kind);
    if (outcome.ok) {
      state.refreshDone.add(key);
      /* 「已更新」只停留 900ms：它是**刚刚发生了什么**的反馈，不是常驻状态。 */
      setTimeout(() => { state.refreshDone.delete(key); renderCurrentList(); renderAcctMenu(); }, 900);
      toast("ok", `${a.name} · ${conf.label}完成`, outcome.desc);
    } else {
      toast("err", `${a.name} · ${conf.label}失败`, outcome.desc,
        { label: "打开账号", run: () => drawerAccount(id) });
    }
    renderCurrentList();
    renderAcctMenu();
    syncOpenDrawer(id);
  }, conf.ms);
}
/* 批量签到：目标 = 已勾选账号（若有），否则整个作用域。
   批量操作必然可能部分失败——凭据过期 / 需重新登录是结构性失败，
   再补 1 个瞬时失败，凑成「8 个里 3 个失败」。失败项保留 checkedIn=false，
   用汇总条呈现，可「重试失败项」。 */
function checkinTargets() {
  const s = curScope();
  return state.selected.size ? s.accounts.filter((a) => state.selected.has(a.id)) : s.accounts.slice();
}
function runBatchCheckin(targets) {
  const structural = targets.filter((a) => a.expired || a.needsRelogin);
  const others = targets.filter((a) => !(a.expired || a.needsRelogin));
  const wantFail = Math.min(3, targets.length);
  const failIds = new Set(structural.map((a) => a.id));
  const pad = [...others.filter((a) => !a.checkedIn), ...others.filter((a) => a.checkedIn)];
  for (const a of pad) { if (failIds.size >= wantFail) break; failIds.add(a.id); }
  targets.forEach((a) => { a.checkedIn = !failIds.has(a.id); });
  const fails = targets.filter((a) => failIds.has(a.id));
  state.checkinResult = { ok: targets.length - fails.length, failIds: fails.map((a) => a.id) };
  return fails.length;
}
function batchCheckin() {
  const targets = checkinTargets();
  if (!targets.length) { toast("ok", "没有可签到的账号"); return; }
  const fails = runBatchCheckin(targets);
  renderAll();
  if (fails) toast("err", `签到完成：成功 ${targets.length - fails} · 失败 ${fails}`, "失败项保留未签到状态，可在汇总条重试");
  else toast("ok", `已为 ${targets.length} 个账号签到`, "积分将在稍后到账");
}

/* ══════════════════════ 事件 ══════════════════════ */
document.addEventListener("input", (e) => {
  const name = e.target.closest("[data-uni-name]");
  if (name) { UNI.form.name = name.value; return; }
  const port = e.target.closest("[data-uni-port]");
  if (port) {
    const digits = port.value.replace(/[^\d]/g, "");
    if (digits !== port.value) port.value = digits;
  }
});

document.addEventListener("change", (e) => {
  const ns = e.target.closest("[data-uni-ns]");
  if (ns) { onUniNsToggle(ns.dataset.uniNs, ns.checked, ns.dataset.uniForm === "1"); return; }
  const biz = e.target.closest("[data-uni-biz]");
  if (biz) { UNI.form.biz = biz.dataset.uniBiz; return; }
  const port = e.target.closest("[data-uni-port]");
  if (port) { onUniPortCommit(port); return; }
  const bind = e.target.closest("[data-uni-bind]");
  if (bind) onUniBindChange(bind.value);
});

/* 监听地址（下拉）：★ 开放局域网是**危险动作**，必须两步确认 ——
   与三个既有网关页**同一文案、同一形态**（ShieldAlert + destructive）。
   ⚠️ 取消时要把下拉的显示值还原：控件已经显示新值了，不还原会让人以为已经生效。 */
function onUniBindChange(next) {
  if (next === UNI.bind) return;
  const toLan = next === "0.0.0.0";
  openConfirm({
    title: toLan ? "允许局域网访问？" : "改回仅本机？",
    body: toLan
      ? `<p>改为 <span class="mono">0.0.0.0</span> 后，<b>局域网内任何设备</b>都能通过你的机器调用模型，直接消耗你的账号额度。</p><p class="tiny muted">默认只监听 127.0.0.1。</p>`
      : `<p>监听地址改回 <span class="mono">127.0.0.1</span>，仅本机可访问。</p>`,
    okLabel: toLan ? "确认开放" : "确认",
    danger: toLan,
    onOk: () => {
      UNI.bind = next;
      toast("ok", `监听地址已改为 ${UNI.bind}`, toLan ? "局域网内任何设备都能消耗你的额度" : "仅本机可访问");
      renderContent();
    },
    /* ★ 取消必须**还原下拉的显示值**：控件已经显示新值了，只重绘内容不会把它退回去
       （下拉在概览卡里，`renderContent` 会重建它 —— 但为了不依赖重建时机，这里显式写回）。
       不还原 = 用户以为「已经开放局域网」而其实没有，这是最坏的一种谎。 */
    onCancel: () => {
      const el = document.querySelector("[data-uni-bind]");
      if (el) el.value = UNI.bind;
      renderContent();
    },
  });
}

/* 命名空间勾选：卡 1 带「至少保留一个」守卫 + 跨卡联动；表单态只维护 form.ns。 */
function onUniNsToggle(id, checked, formMode) {
  if (formMode) {
    if (checked) UNI.form.ns.add(id); else UNI.form.ns.delete(id);
    /* 业务转发命名空间必须落在已授权的 WorkBuddy 命名空间里（Trae 无此通道）。 */
    const wb = [...UNI.form.ns].filter((x) => (uniNsById(x) || {}).plat === "WorkBuddy");
    if (!wb.includes(UNI.form.biz)) UNI.form.biz = wb.length ? wb[0] : null;
    openDrawer(uniKeyFormHtml(), "创建统一密钥");
    return;
  }
  if (!checked) {
    if (UNI.namespaces.size === 1) {
      toast("err", "至少保留一个命名空间", "统一网关需要至少一个命名空间才有意义");
      renderContent();
      return;
    }
    UNI.namespaces.delete(id);
    const hit = uniKeysUsing(id);
    /* ★ 跨卡联动：改的是卡 1 的配置，影响的是卡 2 里的数据 —— 不提示就会出现
       「Key 上明明勾着、调用却 400」这种诡异体验。 */
    if (hit.length) {
      toast("warn", `已停用 ${id}`,
        `${hit.length} 把 Key 仍授权它，它们对该命名空间的调用会返回 400（密钥表里已标红）`);
    }
  } else {
    UNI.namespaces.add(id);
  }
  renderContent();
}

function onUniPortCommit(input) {
  const v = Number.parseInt(input.value, 10);
  if (!Number.isFinite(v) || v < 1 || v > 65535) {
    toast("err", "端口不合法", "请输入 1 – 65535 之间的整数");
    input.value = UNI.port;
    return;
  }
  if (v === UNI.port) return;
  if ([57890, 57891, 57893, 57894, 57895, 8899].includes(v)) {
    toast("err", `端口 ${v} 已被占用`,
      "57890 = 界面本体 · 57891 = WorkBuddy 网关 · 57893 = hook · 57894 = Trae 网关 · 57895 = Qoder 网关 · 8899 = Trae 登录代理");
    input.value = UNI.port;
    return;
  }
  UNI.port = v;
  toast("ok", `端口已改为 ${v}`, "端口在路由构建期固化，需重启统一网关才生效");
  renderContent();
}

/* 密钥权限抽屉的实时反馈：**只更新需要变的那一块** ——
   整块重画会把输入框的光标打掉（用户在数字框里改到一半就被重置，体验是坏的）。 */
document.addEventListener("input", (e) => {
  const t = e.target;
  if (!t || !t.id || !keyPolicyDraft) return;
  if (t.id === "key-limit" || t.id === "key-limit-mul") {
    readKeyLimit();
    const preview = $("#key-policy-preview");
    if (preview) preview.innerHTML = keyPolicyPreviewHtml();
    const note = $("#key-policy-note");
    if (note) note.outerHTML = keyQuotaNoteHtml(keyPolicyDraft.quota);
  }
  if (t.id === "key-acct-search") {
    keyAcctQuery = t.value || "";
    const list = $("#key-acct-list");
    if (list) list.innerHTML = keyAcctListHtml();
  }
});

document.addEventListener("click", (e) => {
  const trigger = e.target.closest("#scope-trigger");
  if (trigger) { $("#scope-menu").classList.contains("open") ? closeScopeMenu() : openScopeMenu(); return; }
  if (!e.target.closest("#scope-menu")) closeScopeMenu();
  /* 卡片「更多」菜单：点菜单外的地方收起（点菜单本身、或点另一张卡的「更多」不算外面 ——
     后者由 `acct-more` 分支接管，直接换到那张卡的菜单）。 */
  if (state.acctMenu && !e.target.closest(".acct-menu") && !e.target.closest('[data-act^="acct-more|"]')) closeAcctMenu();
  /* 聚合页的筛选面板：点面板外收起（点面板本身、或点筛选按钮不算外面 —— 后者由
     `agg-filter-toggle` 分支接管）。 */
  if (state.aggFilterOpen && !e.target.closest("#agg-filter-pop") && !e.target.closest("#agg-filter-btn")) closeAggFilter();

  const node = e.target.closest("[data-act]");
  /* ★ `data-stop` 子树（如密钥表操作列的按钮区）：点它的**空白处**不冒泡成外层行的动作
     —— 否则点「吊销」旁边的空白会把行展开，用户会以为「展开」是误触。
     判定用 `contains`：点中的是子树内的按钮（node 在子树里）⇒ 照常执行按钮自己的动作。 */
  const stopZone = e.target.closest("[data-stop]");
  if (stopZone && !stopZone.contains(node)) return;
  /* 自定义时间弹层：点弹层外部收起（触发器与弹层内部除外），与本次动作同帧生效。 */
  const willCloseRange = state.rangeOpen && !e.target.closest(".range-pop") && !(node && node.dataset.act === "range-custom-open");
  if (willCloseRange) state.rangeOpen = false;
  if (!node) { if (willCloseRange) renderContent(); return; }
  const [act, a1, a2] = node.dataset.act.split("|");
  const stop = () => { e.preventDefault(); e.stopPropagation(); };

  switch (act) {
    case "nav": stop(); state.dest = a1; state.selected.clear(); closeAcctMenu(); renderAll(); break;
    /* 侧栏折叠开关（⌘/Ctrl+B 同款，见下方快捷键）。 */
    case "side-toggle": stop(); state.sideCollapsed = !state.sideCollapsed; renderSidebar(); break;
    case "scope": stop(); switchScope(a1); break;
    case "scope-open": stop(); openScopeMenu(); break;

    /* ── 聚合账号面板（issue #50）────────────────────────────────────
       注意这里的动作**全部原地完成**：不 navigate、不弹「请前往 XX 作用域操作」。
       聚合页如果只能看、要操作还得切回去，那它就把切换成本原样保留了。 */
    case "agg-mode": stop();
      state.aggMode = a1 === "flat" ? "flat" : "group";
      renderAggList();
      break;
    case "agg-filter-toggle": stop();
      if (state.aggFilterOpen) closeAggFilter(); else openAggFilter();
      break;
    /* 勾选与展开是**两个**命中区（见 `aggFilterPanelHtml` 的注释）。 */
    case "agg-fp-toggle": {
      stop();
      const refs = aggScope(a1).accounts.map((x) => refOf(a1, x.id));
      const allOn = refs.length > 0 && refs.every((r) => state.aggDraft.has(r));
      refs.forEach((r) => (allOn ? state.aggDraft.delete(r) : state.aggDraft.add(r)));
      renderAggFilterPop();
      break;
    }
    case "agg-fp-expand": stop();
      if (state.aggExpanded.has(a1)) state.aggExpanded.delete(a1); else state.aggExpanded.add(a1);
      renderAggFilterPop();
      break;
    case "agg-fp-acc": stop();
      if (state.aggDraft.has(a1)) state.aggDraft.delete(a1); else state.aggDraft.add(a1);
      renderAggFilterPop();
      break;
    case "agg-fp-all": {
      stop();
      const all = aggAllRefs();
      if (state.aggDraft.size === all.size) state.aggDraft.clear();
      else state.aggDraft = new Set(all);
      renderAggFilterPop();
      break;
    }
    case "agg-fp-apply": {
      stop();
      const d = state.aggDraft;
      const all = aggAllRefs();
      /* 选满 / 全不选都规范化为「无筛选」：前者等于没筛，后者等于「什么都不想看」——
         都不该被持久化成一份「上次的筛选」。 */
      state.aggVisible = !d || !d.size || d.size === all.size ? null : new Set(d);
      writeAggVisible(state.aggVisible);
      state.aggFilterOpen = false;
      state.aggDraft = null;
      state.selected.clear();       /* 可见集变了，旧的批量选择可能已不在屏上 */
      renderContent();
      toast("ok", state.aggVisible ? `已筛选：显示 ${state.aggVisible.size} / ${all.size} 个账号` : "已显示全部账号",
        state.aggVisible ? "关闭应用后仍会保留这次筛选" : "筛选偏好已清除");
      break;
    }
    case "agg-fp-cancel": stop(); closeAggFilter(); break;
    case "agg-clear-filter": stop();
      state.aggVisible = null; writeAggVisible(null);
      state.aggQ = ""; state.selected.clear();
      renderContent();
      toast("ok", "已显示全部账号");
      break;
    case "agg-clear-q": stop(); state.aggQ = ""; renderContent(); break;
    case "agg-retry": stop();
      state.aggFailed.delete(a1);
      renderAggList();
      toast("ok", `已重新加载 ${scopeLabel(a1)}`);
      break;
    case "agg-group-sel": {
      stop();
      aggShown().filter((x) => x.scope === a1).forEach((x) => state.selected.add(x.ref));
      renderAggList();
      break;
    }
    case "agg-newcomer-add": stop();
      state.aggNewcomer = false; state.aggVisible = null; writeAggVisible(null);
      renderContent();
      toast("ok", "已加入并清除筛选", "现在显示全部账号");
      break;
    case "agg-newcomer-ignore": stop(); state.aggNewcomer = false; renderContent(); break;
    case "agg-batch-refresh": stop();
      toast("ok", `已提交批量刷新`, `${state.selected.size} 个账号 · 四项刷新按固定顺序执行`);
      break;
    case "agg-batch-checkin": stop();
      toast("ok", `已提交批量签到`, `${state.selected.size} 个账号 · Qoder「通道未开放」会单独成档，不混进成功或失败`);
      break;
    case "agg-batch-export": stop(); toast("ok", `已导出 ${state.selected.size} 个账号`); break;
    case "agg-batch-delete": stop();
      toast("err", `已移入回收站`, `${state.selected.size} 个账号 · 可撤销`);
      break;
    case "view": stop(); state.view = a1; renderAccountList(); break;
    case "range": stop();
      if (a1 === "today") { state.rangeMode = "today"; state.range = 1; }
      else { state.rangeMode = "preset"; state.range = Number(a1); }
      state.rangeOpen = false;
      renderContent(); break;
    /* 自定义时间：先开弹层选日期，再「应用」——不选就不改当前区间。 */
    case "range-custom-open": stop(); state.rangeOpen = !state.rangeOpen; renderContent(); break;
    case "range-custom-cancel": stop(); state.rangeOpen = false; renderContent(); break;
    case "range-custom-apply": {
      stop();
      const fromEl = $("#range-from"), toEl = $("#range-to");
      const from = fromEl ? fromEl.value : "", to = toEl ? toEl.value : "";
      if (!from || !to) { toast("err", "请选择起止日期"); break; }
      state.customFrom = from <= to ? from : to;
      state.customTo = from <= to ? to : from;
      state.rangeMode = "custom";
      const i = dayIndexOf(mdOfIso(state.customFrom)), j = dayIndexOf(mdOfIso(state.customTo));
      state.range = i >= 0 && j >= 0 ? Math.abs(j - i) + 1 : state.range;
      state.rangeOpen = false;
      renderContent();
      break;
    }
    case "merge": stop(); state.merge = a1 === "1"; renderContent(); break;
    case "usage-tab": stop(); state.usageTab = a1; renderContent(); break;
    case "usage-book": stop(); state.usageBook = a1; closeRecon(); renderContent(); break;
    case "recon-open": stop(); openRecon(); break;
    case "recon-close": stop(); closeRecon(); break;
    case "gw-type": {
      stop();
      if (!GW_SECTIONS[a1]) break;
      state.gwType = a1;
      state.gwSub = GW_SECTIONS[a1][0][0];
      renderContent(); break;
    }
    case "gw-sub": stop(); state.gwSub = a1; renderContent(); break;
    /* ── 模型降级链（P13）────────────────────────────────────────────
       全部动作都作用在 `GATEWAY[state.scope].fallback` 上 —— 与账号池、模型清单同源，
       不在别处存第二份。`fbDraft` 只是抽屉里的临时态，关掉即丢。 */
    case "fb-toggle": {
      stop();
      const fb = GATEWAY[state.scope].fallback;
      if (!fb) break;
      fb.enabled = !fb.enabled;
      renderContent();
      toast(fb.enabled ? "ok" : "info", fb.enabled ? "已启用降级" : "已关闭降级",
        fb.enabled ? "主模型明确失败时会按链改用备选" : "配置保留，但一次都不会触发");
      break;
    }
    case "fb-events": stop(); state.fbOpen = true; state.fbEvents = !state.fbEvents; renderContent(); break;
    case "fb-toggle-open": stop(); state.fbOpen = !state.fbOpen; renderContent(); break;
    case "fb-new": stop(); openFbDrawer(null); break;
    case "fb-edit": stop(); openFbDrawer(a1); break;
    case "fb-chain-toggle": {
      stop();
      const c = (GATEWAY[state.scope].fallback?.chains || []).find((x) => x.from === a1);
      if (!c) break;
      c.enabled = !c.enabled;
      renderContent();
      break;
    }
    case "fb-trigger": {
      stop();
      const t = state.fbDraft.triggers;
      const i = t.indexOf(a1);
      if (i >= 0) t.splice(i, 1); else t.push(a1);
      /* 重开抽屉只刷新画面，草稿由 `openFbDrawer` 的 `same` 判断保住。 */
      openFbDrawer(state.fbDraft.isNew ? null : state.fbDraft.from);
      break;
    }
    case "fb-move": {
      stop();
      const i = Number(a1);
      const t = state.fbDraft.targets;
      const j = a2 === "up" ? i - 1 : i + 1;
      if (j >= 0 && j < t.length) [t[i], t[j]] = [t[j], t[i]];
      openFbDrawer(state.fbDraft.isNew ? null : state.fbDraft.from);
      break;
    }
    case "fb-save": {
      stop();
      const g = GATEWAY[state.scope];
      const fb = g.fallback || (g.fallback = { enabled: true, chains: [], events: [] });
      const d = state.fbDraft;
      if (!d || !d.from) break;
      const targets = d.targets.filter(Boolean).slice(0, 2);
      const exist = fb.chains.find((c) => c.from === d.from);
      if (exist) {
        exist.targets = targets;
        exist.triggers = [...d.triggers];
      } else {
        fb.chains.push({ from: d.from, targets, triggers: [...d.triggers], enabled: true });
      }
      /* 没有任何跳的链等于没配 —— 直接拦下，不写进配置（否则卡片上会出现一条空链）。 */
      if (!targets.length) {
        toast("err", "至少选一个备选模型", "只配主模型不构成降级链");
        break;
      }
      state.fbDraft = null;
      closeDrawer();
      renderContent();
      toast("ok", "降级链已保存", "立即生效，无需重启网关");
      break;
    }
    case "uni-toggle": {
      stop();
      UNI.enabled = !UNI.enabled;
      toast("ok", UNI.enabled ? "统一网关已启用" : "统一网关已停用",
        UNI.enabled ? `监听 http://${UNI.bind}:${UNI.port}` : "端口上将不再有人监听；两个旧网关不受影响");
      renderContent(); break;
    }
    /* 监听地址已改为**下拉**（与三个既有网关页同形）⇒ 不再是点击动作，
       走 change 委托的 `onUniBindChange`（危险确认在那边）。 */
    case "uni-more": stop(); UNI.showMore = !UNI.showMore; renderContent(); break;
    /* ★ 池明细**就地展开**（第三轮：从「跳走」改成「展开」）。
       理由：统一网关唯一的价值就是跨平台视野 —— 一跳走就退化成普通网关卡，
       想对比两个命名空间的池得来回切作用域。键用**命名空间 id**（不是池名，
       四条扩展程序线共用 Trae 的两个池，用池名会把它们一起展开）。 */
    case "uni-pool-toggle": {
      stop();
      if (UNI.poolOpen.has(a1)) UNI.poolOpen.delete(a1); else UNI.poolOpen.add(a1);
      renderContent(); break;
    }
    /* 次要出口：真要看选号 / 粘性 / 恢复这些**操作**，才去该平台自己的网关页。 */
    case "uni-pool-go": {
      stop();
      if (!SCOPES[a1]) break;
      state.scope = a1;
      state.dest = "gateway";
      /* ★ 切到**独立网关**类型 —— 账号池分区属于它。 */
      state.gwType = "independent";
      state.gwSub = "pool";
      state.selected.clear();
      renderAll();
      toast("ok", `已切到 ${scopeLabel(a1)} 的账号池`, "汇总在统一网关；选号 / 粘性 / 恢复等操作在该平台自己的页");
      break;
    }
    /* 五条错误响应改**抽屉**：它是参考资料，不该把主区撑长、更不该离触发点隔三行。 */
    case "uni-err": stop(); openDrawer(uniErrorsHtml(), "统一网关的错误响应（5 条）"); break;
    case "uni-expand": {
      stop();
      if (UNI.expanded.has(a1)) UNI.expanded.delete(a1); else UNI.expanded.add(a1);
      renderContent(); break;
    }
    /* 重新识别全部：先「识别中」，再出结果 —— 演示非阻塞探测。 */
    case "uni-scan": {
      stop();
      if (UNI.scanning) break;
      UNI.scanning = true; renderContent();
      setTimeout(() => {
        UNI.scanning = false;
        toast("ok", `已重新识别 ${UNI.namespaces.size} 个命名空间`,
          "其中 1 段仍读不到客户端清单，已按来源标注 —— 非实时必有原因");
        renderContent();
      }, 900);
      break;
    }
    case "uni-key-new": {
      stop();
      UNI.form = { name: "", ns: new Set(["wb-cn"]), biz: "wb-cn" };
      openDrawer(uniKeyFormHtml(), "创建统一密钥");
      break;
    }
    case "uni-key-revoke": {
      stop();
      const k = UNI.keys.find((x) => x.id === a1); if (!k) break;
      openConfirm({
        title: `吊销「${k.name}」？`, danger: true,
        body: `<p>吊销后该 Key 立即失效（客户端会拿到 401）。</p><p class="tiny muted">这是<b>可逆</b>的：库中存的是同一把 Key（明文未变），随时可「恢复」，不需要改任何客户端配置。</p>`,
        okLabel: "吊销",
        onOk: () => { k.revoked = true; toast("ok", `已吊销「${k.name}」`, "仍留在表里，可随时「恢复」"); renderContent(); },
      });
      break;
    }
    /* ★ 恢复：清标记 ⇒ 同一把 Key 重新可用（不需要重建、不需要改客户端）。 */
    case "uni-key-restore": {
      stop();
      const k = UNI.keys.find((x) => x.id === a1); if (!k) break;
      k.revoked = false;
      toast("ok", `已恢复「${k.name}」`, "库中存的是同一把 Key，客户端无需改配置");
      renderContent(); break;
    }
    case "uni-key-delete": {
      stop();
      const k = UNI.keys.find((x) => x.id === a1); if (!k) break;
      openConfirm({
        title: `删除「${k.name}」？`, danger: true,
        body: `<p><b>删除不可逆</b> —— 记录被清掉，明文也无法再取回。</p><p class="tiny muted">只是想让客户端暂时不可用的话，请用「吊销」（可恢复）。</p>`,
        okLabel: "确认删除",
        onOk: () => { UNI.keys = UNI.keys.filter((x) => x.id !== k.id); toast("ok", `已删除「${k.name}」`); renderContent(); },
      });
      break;
    }
    case "uni-key-create": {
      stop();
      if (!UNI.form.ns.size) break;
      const name = (UNI.form.name || "").trim() || "未命名密钥";
      const hex = () => Math.random().toString(16).slice(2, 10);
      const secret = `sk-uni-${hex()}${hex()}`;
      UNI.keys.unshift({
        id: "u" + Date.now(), name, masked: secret.slice(0, 11) + "••••••••" + secret.slice(-4),
        ns: [...UNI.form.ns], biz: UNI.form.biz, created: "2026-10-14", lastUsed: "从未使用", revoked: false,
      });
      closeDrawer();
      UNI.form = { name: "", ns: new Set(["wb-cn"]), biz: "wb-cn" };
      /* 一次性明文：**锁定抽屉** —— 之后点遮罩、按 ESC 都不关（明文不可复原）。 */
      openDrawer(uniPlaintextHtml(secret, name), "密钥已创建");
      drawerLock = true;
      toast("ok", `已创建「${name}」`, "明文只展示这一次，请立刻复制");
      renderContent();
      break;
    }
    case "uni-plaintext-ok": { stop(); drawerLock = false; closeDrawer(); break; }
    case "max-context": {
      stop();
      state.maxContext = a1 !== "0";
      toast(state.maxContext ? "ok" : "info",
        state.maxContext ? "已使用最大上下文" : "已回到默认上下文",
        state.maxContext ? "清单声明目录里的上限窗口" : "清单声明目录里的默认窗口");
      renderContent();
      break;
    }
    /* Trae 上下文策略（Max Mode）：切换即时反映到清单的「上下文」列。
       演示「一个模型一条记录」—— 不存在 -max 影子 id。 */
    case "max-mode": {
      stop();
      state.maxMode = a1 === "off" ? "off" : "always";
      toast(state.maxMode === "off" ? "info" : "ok",
        state.maxMode === "off" ? "已关闭 Max Mode" : "已开启 Max Mode",
        state.maxMode === "off"
          ? "清单回到各模型的默认窗口，不再注入 is_max_mode"
          : "清单按各模型自己的上限声明（1M / 256k …），不是统一的 1M");
      renderContent();
      break;
    }
    case "gw-api": stop(); state.gwApi = a1; state.gwTool = ACCESS_TOOLS[a1][0][0]; renderContent(); break;
    case "gw-tool": stop(); state.gwTool = a1; renderContent(); break;
    /* 禁用 / 启用模型（§3.18）：禁用是**用户偏好**，与「上游可用性」正交。
       禁用后两个出口同时生效：/v1/models 不列出 + 直接调用被拒绝并说明原因。 */
    case "model-disable": {
      stop();
      const m = curGateway().models.find((x) => x.name === a1 && x.scope === a2);
      if (m) { m.disabled = true; toast("ok", `已禁用 ${a1}`, "它不再出现在 /v1/models，直接调用会被拒绝并说明原因"); }
      renderContent();
      break;
    }
    case "model-enable": {
      stop();
      const m = curGateway().models.find((x) => x.name === a1 && x.scope === a2);
      if (m) { m.disabled = false; toast("ok", `已启用 ${a1}`, "已重新出现在 /v1/models"); }
      renderContent();
      break;
    }
    /* 重新识别模型清单（§3.17）：先进入「识别中」，再出结果 —— 演示非阻塞的探测。 */
    case "gw-scan": {
      stop();
      if (state.gwScanning) break;
      state.gwScanning = true;
      renderContent();
      setTimeout(() => {
        state.gwScanning = false;
        toast("ok", "已识别 6 个模型", "来源：实时 · 刚刚");
        renderContent();
      }, 900);
      break;
    }
    /* ── 限额护栏 ──
       保存会**真的改数据并重绘**（不是只弹 toast）：原型里「点了没反应」的控件
       正是我们要在评审时抓出来的东西，别自己再造一个。 */
    case "quota-save": {
      stop();
      const g = curGateway();
      if (!g.quota) break;
      const read = (key) => {
        const el = document.querySelector(`[data-quota="${key}"]`);
        const raw = (el && el.value ? String(el.value) : "").trim();
        if (raw === "") return 0;
        const n = Number(raw);
        return Number.isFinite(n) && n >= 0 ? n : null;
      };
      const next = {
        reserveCredits: read("reserve"),
        dailyTokenLimit: read("daily"),
        dailyCreditLimit: read("credit"),
        modelDailyTokenLimit: read("model"),
      };
      if (Object.values(next).some((v) => v === null)) {
        toast("err", "只能填非负数字", "0 = 关闭该条");
        break;
      }
      Object.assign(g.quota.limits, next);
      renderContent();
      toast("ok", "已保存限额", "四条阈值即时生效（0 = 关闭）");
      break;
    }
    case "quota-refresh": stop();
      toast("ok", "已刷新护栏状态", "逐账号用量来自网关自己的记账，每天 10:00 重置");
      break;
    case "pin": stop();
      if (a1) {
        /* 已排除的账号不能成为上游（UI 已禁用按钮，这里再兜一层）。
           判据是 `excluded` 标记，不是 `state` —— 排除是**用户意图**，与账号健康正交。 */
        const row = (GATEWAY[state.scope].pool || []).find((x) => x.account === a1);
        if (row && row.excluded) { toast("err", `${a1} 已被排除，不能指定`, "先取消排除，再指定它"); break; }
        /* 指定是**策略的第四个取值**（不是额外的开关）⇒ 切过去就把其它三档顶掉。 */
        state.gwMode[state.scope] = "pinned";
        state.pins[state.scope] = a1; toast("ok", `已指定 ${a1}`, "该账号优先承接；它不可用时会自动换号（偏好不是约束）");
      }
      else { state.gwMode[state.scope] = "auto"; state.pins[state.scope] = null; toast("ok", "已取消指定", "恢复按权重自动择优"); }
      state.gwChain[state.scope] = null;
      renderContent(); break;
    /* ── 账号池：排除 / 收费兜底 / 半开试探 / 模拟换号 / 重置 ──
       ★ 排除是**硬约束**：自动选号、全冷却兜底、粘性、指定都不用它。
       与「禁用」的区别必须讲清：禁用 = 这个号坏了（需人工恢复），排除 = 用户不想让网关用它。 */
    case "pool-exclude": {
      stop();
      const g = GATEWAY[state.scope];
      const row = (g.pool || []).find((x) => x.account === a1);
      if (!row) break;
      poolSnapshot(g);
      row.excluded = !row.excluded;
      if (row.excluded) {
        row.excludedNote = row.excludedNote || "手动排除";
        /* ① 排除与「指定」互斥：同一行既被指定又被排除，是两条规则在打架。 */
        const wasPinned = state.gwMode[state.scope] === "pinned" && state.pins[state.scope] === row.account;
        if (wasPinned) { state.pins[state.scope] = null; state.gwMode[state.scope] = "auto"; }
        /* ② 排除时按 uid 清粘性：否则每个请求都要先查一次「它还能不能用」再解绑 ——
              白跑一跳，而且「粘性」徽标会继续挂在已被排除的行上，自相矛盾。 */
        const wasSticky = Boolean(row.sticky);
        row.sticky = false;
        toast("ok", `已排除 ${row.account}`,
          `${wasPinned ? "已同时取消指定 · " : ""}${wasSticky ? "已解除 1 个会话绑定 · " : ""}网关不会再用它（含兜底与指定），账号本身仍可在客户端正常使用`);
      } else {
        delete row.excludedNote;
        toast("ok", `已取消排除 ${row.account}`, "下一轮请求起重新参与选号");
      }
      state.gwChain[state.scope] = null;
      renderContent();
      break;
    }
    case "pool-autofailover": {
      stop();
      /* 按**产品线**存（真实实现就是三份 config 各一个同名布尔）——WB 的两个版本 Tab 共用一个值，
         否则「切到国际版开关自己变了」会被演成一个不存在的 bug。 */
      const platform = curScope().platform;
      state.gwAutoFailover[platform] = !state.gwAutoFailover[platform];
      const on = state.gwAutoFailover[platform];
      toast(
        on ? "ok" : "info",
        on ? "已开启：账号故障时自动切换" : "已关闭：账号故障时自动切换",
        on
          ? "回复中途账号挂掉 ⇒ 网关发一条可重试错误（429 / 502），客户端自动换号重跑这一步，你会看到回复从头重写"
          : "回到改造前的行为：上游报错按原样透出（流中途失败仍会被补终止标记）"
      );
      state.gwChain[state.scope] = null;
      renderContent();
      break;
    }
    case "pool-payfallback": {
      stop();
      state.gwPayFallback[state.scope] = !state.gwPayFallback[state.scope];
      const on = state.gwPayFallback[state.scope];
      toast("ok", on ? "允许用收费号兜底" : "已关闭收费号兜底",
        on ? "免费号全部不可用时切到收费号 —— 会真的消耗积分" : "免费号全部不可用时直接报错，不会偷偷花积分");
      state.gwChain[state.scope] = null;
      renderContent();
      break;
    }
    case "pool-probe": {
      stop();
      const g = GATEWAY[state.scope];
      const gate = g.modelGate;
      if (!gate || gate.phase === "recovered") break;
      poolSnapshot(g);
      /* 半开：清掉该模型的全部冷却（试探成功的最强证据），闸门标记为已恢复。 */
      (g.pool || []).forEach((x) => {
        if (x.modelCool) x.modelCool = x.modelCool.filter((c) => c.model !== gate.model);
      });
      g.modelGate = { ...gate, phase: "recovered", remain: 0 };
      state.gwChain[state.scope] = null;
      toast("ok", "半开试探成功", `${gate.model} 已恢复：只放一个请求出去试，成功后才放开全量（失败则退避加倍）`);
      renderContent();
      break;
    }
    /* 模拟一轮完整请求（选号 → 429 → 写冷却 → 换号 → …）。演示用，真实实现里这条链在 relay 内。 */
    case "pool-simulate": {
      stop();
      const g = GATEWAY[state.scope];
      const model = gwModelOf(g);
      const scope = state.scope;
      poolSnapshot(g);
      state.gwRoll[scope] = (state.gwRoll[scope] || 1) + 1;
      const steps = poolSimulate(g, model, {
        payFallback: !!state.gwPayFallback[scope],
        mode: gwModeOf(scope),
        seed: state.gwRoll[scope],
      });
      state.gwChain[scope] = steps;
      const last = steps[steps.length - 1] || {};
      if (last.kind === "ok") toast("ok", `命中 ${last.account}`, "失败的那一跳已写冷却，下一轮请求会跳过它");
      else toast("err", "这一轮没成功", last.text || "没有可用账号");
      renderContent();
      break;
    }
    case "pool-reset": {
      stop();
      const g = GATEWAY[state.scope];
      const ok = poolReset(g);
      state.gwChain[state.scope] = null;
      state.gwRoll[state.scope] = 1;
      toast(ok ? "ok" : "err", ok ? "演示数据已复位" : "没有可复位的改动",
        ok ? "冷却 / 模型闸门 / 排除都回到初始状态（策略与开关保持不变）" : "池还是初始状态");
      renderContent();
      break;
    }
    case "set-sub": stop(); state.setSub = a1; renderContent(); break;
    /* ── CodeBuddy CLI 接入方式（issue #109） ── */
    case "cli-mode": {
      stop();
      /* 已经是当前档 ⇒ 不重复确认（避免「点了取消但状态没变」的困惑）。 */
      if (state.cli.mode === a1) break;
      if (a1 === "gateway") { drawerCliConfirm("gateway"); break; }
      drawerCliConfirm("direct");
      break;
    }
    case "cli-advanced": {
      stop();
      state.cli.advanced = !state.cli.advanced;
      renderContent();
      break;
    }
    case "cli-confirm": {
      stop();
      const target = a1;
      /* 向导里的模型下拉（`#cli-wiz-model`）在抽屉里，不是 `data-act` ⇒ 直接读值。 */
      const wiz = $("#cli-wiz-model");
      if (wiz) state.cli.model = wiz.value || "";
      closeDrawer();
      state.cli.mode = target;
      /* env 不热重载：切换后一律标「待重启 CLI」，直到用户下次进来重看。 */
      state.cli.pendingRestart = true;
      /* 切到网关后，settings 里的网关地址就是**我们自己**写的 ⇒ 冲突态解除。 */
      if (target === "gateway") state.cli.foreignGateway = false;
      state.cli.rotate = target === "direct";
      renderContent();
      toast("ok",
        target === "gateway" ? "已切到本机网关" : "已切回直连上游",
        target === "gateway"
          ? "已创建 CLI 专用 Key 并关闭自动轮换；重启终端与 CLI 后生效"
          : "已清掉网关配置并恢复上游 token；自动轮换已重新开启");
      break;
    }
    case "cli-model": {
      /* select 的 value 是空串时 `a1` 会是 `""`，`split("|")` 拿不到它 ⇒ 从事件目标取。 */
      state.cli.model = e.target.value || "";
      break;
    }
    case "drawer-cancel": stop(); closeDrawer(); break;
    case "cli-demo-foreign": {
      stop();
      state.cli.foreignGateway = !state.cli.foreignGateway;
      renderContent();
      break;
    }
    /* ── 会话工作台（§3.15） ── */
    case "sess-client": stop(); state.sessionClient = a1; state.sessionFilter = "all"; renderContent(); break;
    case "sess-filter": stop(); state.sessionFilter = a1; renderContent(); break;
    case "sess-sort": stop(); state.sessionSort = a1; renderContent(); break;
    /* issue #87 · 会话导出 / 导入（导出只读；导入先预览再确认、只做加法）。 */
    case "sess-export":
      stop();
      toast("ok", "已导出 12 个会话", "BuddySwitch-sessions-2026-11-03.json",
        null, "原型说明：导出只写你选的那个文件，不碰客户端数据");
      break;
    case "sess-import":
      stop();
      toast("ok", "已导入 12 个会话", "只新增，不覆盖任何现有会话",
        null, "原型说明：同一份包导两次就是两份 —— 不做静默去重");
      break;
    case "sess-open": stop(); drawerSession(a1); break;
    case "sess-sync": stop(); closeDrawer(); toast("ok", "已同步 1 个会话组", "新增内容已追加到落后的副本（加法，不删除原有内容）"); break;
    case "sess-unify": stop(); closeDrawer(); toast("ok", "已统一到其他副本", "保留了你选择的那一份"); break;
    case "sess-unlink": stop(); closeDrawer(); toast("ok", "已解除关联", "各副本从此独立，不再互相同步"); break;
    /* ── ★ P14 S4a · 插件侧「复制会话」（**不是**副本组，没有同步/统一） ── */
    case "ext-sess": {
      stop();
      if (a1 === "open") { drawerExtSessionCopy(a2); break; }
      if (a1 === "all") {
        const view = EXT_SESSIONS[state.extVariant];
        state.extPicked = state.extPicked.size === view.sessions.length
          ? new Set()
          : new Set(view.sessions.map((x) => x.id));
        renderExtDrawer();
        break;
      }
      if (a1 === "pick") {
        if (state.extPicked.has(a2)) state.extPicked.delete(a2);
        else state.extPicked.add(a2);
        renderExtDrawer();
        break;
      }
      if (a1 === "target") { state.extTarget = a2; renderExtDrawer(); break; }
      if (a1 === "copy") {
        const n = state.extPicked.size;
        closeDrawer();
        toast("ok", `已复制 ${n} 个会话`,
          "副本是**新会话**（新 id）—— 目标账号原有的会话一个字都没动");
        break;
      }
      break;
    }
    /* ── 全局备份与恢复（§3.14） ── */
    case "bk-part": {
      stop();
      const p = backupParts()[a1];
      if (p) { p[a2] = !p[a2]; renderContent(); }
      break;
    }
    case "bk-scope": {
      stop();
      const p = backupParts()[a1];
      if (p) {
        const all = p.accounts && p.config && p.gateway;
        p.accounts = p.config = p.gateway = !all;
        renderContent();
      }
      break;
    }
    case "bk-creds": stop(); state.backup.creds = !state.backup.creds; renderContent(); break;
    case "bk-export": {
      stop();
      const est = backupEstimate();
      if (!est.scopes) { toast("err", "没有可导出的内容", "至少勾选一个作用域"); break; }
      toast("ok", "已导出备份",
        `${est.accounts} 个账号 · ${est.scopes} 个作用域 · ${state.backup.creds ? "含凭据" : "不含凭据"}`,
        null, "buddy-switch-backup-2026-10-01.json");
      break;
    }
    case "bk-import": stop(); state.backup.preview = true; state.backup.result = null; renderContent(); break;
    case "bk-conflict": stop(); state.backup.conflict = a1; renderContent(); break;
    case "bk-cancel": stop(); state.backup.preview = false; renderContent(); break;
    case "bk-run": {
      stop();
      const agg = Object.values(BACKUP_FILE_SAMPLE.scopes).reduce(
        (t, s) => ({ added: t.added + s.added, replaced: t.replaced + s.replaced, skipped: t.skipped + s.skipped }),
        { added: 0, replaced: 0, skipped: 0 });
      state.backup.preview = false;
      state.backup.result = { ...agg, fail: 1 };   // 演示「部分失败态」（§3.6）
      renderContent();
      break;
    }
    case "bk-retry": stop(); toast("ok", "已重试 1 项", "导入完成"); break;
    case "bk-reset": stop(); state.backup.result = null; renderContent(); break;
    case "clear-q": stop();
      state.q = "";
      { const i = $("#acct-q"); if (i) i.value = ""; }
      renderAccountList(); break;
    case "refresh": stop(); doRefresh(); break;
    /* 请求代理（§3.19 / P12）：默认关；开启/关闭都只改本地开关，**不碰系统解析**。 */
    case "proxy-toggle": {
      stop();
      state.proxyOn = !state.proxyOn;
      if (state.proxyOn) {
        toast("ok", "请求代理已开启", `拦截方式 ${PROXY.modeLabel}；被代理域名的流量会经过本机网关`);
      } else {
        toast("ok", "请求代理已关闭", "客户端配置已还原，无残留");
      }
      renderContent();
      break;
    }
    case "proxy-restore": {
      stop();
      state.proxyOn = false;
      toast("ok", "已一键还原", "代理设置已撤、CA 未安装、未改 hosts —— 系统无残留");
      renderContent();
      break;
    }
    /* 两个入口（侧栏版本行 / 全局设置抽屉）都收敛到 checkUpdate()。先收抽屉：
       否则弹窗关掉后底下还压着一层抽屉，用户会以为「关错了东西」。 */
    case "check-update": stop(); closeDrawer(); checkUpdate(); break;
    /* 桌面悬浮窗（§3.16 / D21）：**只读** —— 点击只做"回到原会话"，没有任何写操作。 */
    case "cp-toggle": stop(); state.companionOpen = !state.companionOpen; renderCompanion(); break;
    case "cp-close": stop(); state.companionOpen = false; renderCompanion(); break;
    case "cp-jump": {
      stop();
      const c = COMPANION_SOURCES.find((x) => x.id === a1);
      if (c) toast("ok", `已回到 ${c.source} 的会话`, c.title);
      break;
    }
    case "setting-action": {
      stop();
      /* 设置页的危险按钮：重置设备标识不可逆 → 先确认；导出只给反馈。 */
      if (a1 === "重置设备标识") {
        openConfirm({
          title: "重置设备标识？",
          body: `将重新生成设备 ID，可能影响 <b>${esc(scopeLabel(state.scope))}</b> 下所有账号的登录态。<br><span class="tiny muted">此操作不可撤销。</span>`,
          okLabel: "重置",
          onOk: () => toast("ok", "设备标识已重置", "受影响账号可能需要重新登录"),
        });
      } else {
        toast("ok", `已开始${a1}`, "诊断包将保存到下载目录（不含凭据）");
      }
      break;
    }
    case "select-all": stop();
      if (a1 === "1") filteredAccounts().forEach((a) => state.selected.add(a.id));
      else state.selected.clear();
      renderAccountList(); break;
    case "acct-select": stop();
      state.selected.has(a1) ? state.selected.delete(a1) : state.selected.add(a1);
      /* 用 `renderCurrentList`：聚合页里选择集也会变，但重绘的是聚合列表（没有 `#acct-list`）。 */
      renderCurrentList(); break;
    case "acct-open": stop(); drawerAccount(a1); break;
    /* 抽屉 Tab：只切内容区，不动抽屉本身（保留滚动位置与底部动作）。 */
    case "group-create": stop(); createGroup(a1); break;
    case "group-create-cancel": {
      stop();
      state.groupNew = null;
      drawerAccount(a1);
      break;
    }
    case "drawer-tab": {
      stop();
      if (state.drawer && state.drawer.kind === "account") state.drawer.tab = a2;
      drawerAccount(a1);
      break;
    }
    /* 单项刷新：a1 = 账号 id，a2 = 数据种类（credits / tokens / checkin / credential）。 */
    case "acct-refresh": stop(); refreshAccountPart(a1, a2); break;
    case "acct-more": stop(); toggleAcctMenu(a1, node); break;
    case "acct-prog": {
      stop();
      /* a1 可能是裸 id（账号页）或 `scope:id`（聚合页）—— 两者都认。 */
      const acc = refAccount(a1);
      const sc = SCOPES[refScope(a1)];
      const pg = refPlatform(a1).programs.find((x) => x.id === a2);
      if (!acc || !pg) break;
      /* ⚠️ `planned`（本仓尚未支持）**必须排在 `installed` 之前**判断 ——
         否则会走「未检测到客户端 → 去设置接入」那条引导，而那条路**装好了也没用**。 */
      if (pg.planned) {
        toast("err", `${pg.label}：本应用尚未支持`, "这是计划新增的客户端，装好插件也还不能切换",
          null, "与「本机没装」区分：后者引导去装，前者只能等实现（§3.3 B 表）");
        break;
      }
      if (!pg.installed) {
        /* 真能跳：toast 给一个可点按钮，点了就进「设置 → 权限与诊断」。
           ★ 这是聚合页上**唯一会离开聚合页**的卡片动作 —— 文案必须标明，
             不能装作没这回事（issue #50 R3）。 */
        toast("err", `${pg.label} 未检测到客户端`, "需要先在「设置 → 权限与诊断」完成接入",
          { label: "去设置", run: () => { state.agg = false; state.scope = refScope(a1); state.dest = "settings"; state.setSub = "diagnostics"; state.selected.clear(); renderAll(); } },
          state.agg
            ? "⚠️ 这一项会离开聚合页（诊断区是单作用域页面）"
            : "未检测到的程序位不置灰：可点 + 明确给出下一步，而不是一个点不动的灰按钮");
        break;
      }
      const wasOn = Boolean(acc.programs[a2]);
      if (wasOn) { toast("ok", `${pg.label} 已是 ${acc.name}`, "无需重复切换"); break; }
      /* 模型：一个**程序位**同时只有一个账号；一个**账号**可绑 0..N 个程序位。
         所以只清「同一个程序位」在**其他账号**上的绑定，
         **不动本账号的其他程序位**（把 IDE 切到 X，不该让 X 从 WorkBuddy 登出）。 */
      const before = sc.accounts.map((o) => ({ id: o.id, on: Boolean(o.programs[a2]) }));
      acc.programs[a2] = true;
      sc.accounts.forEach((o) => { if (o.id !== acc.id) o.programs[a2] = false; });
      renderAll();
      if (state.drawer && state.drawer.kind === "account") drawerAccount(a1);
      toast("ok", `已把 ${pg.label} 切到 ${acc.name}`, "客户端将自动重启以生效",
        { label: "撤销", run: () => {
          /* 撤销要回到操作前的**全部**绑定（含被清掉的其他账号）。 */
          before.forEach(({ id, on }) => { const o = sc.accounts.find((x) => x.id === id); if (o) o.programs[a2] = on; });
          renderAll();
          if (state.drawer && state.drawer.kind === "account") drawerAccount(a1);
          toast("ok", "已撤销切换", "程序位已恢复");
        } });
      break;
    }
    case "wizard": stop(); drawerWizard(a1, 1); break;
    case "wiz-prog": stop(); state.drawer.opts.program = a1; drawerWizard(state.drawer.id, state.drawer.step, state.drawer.opts); break;
    case "wiz-src": {
      stop();
      const o = state.drawer.opts;
      o.source = { scope: a1, id: a2 };
      o.treeSel = defaultTreeSel(sourceAccount(o));
      o.openTree = allTreeOpen(sourceAccount(o));
      drawerWizard(state.drawer.id, state.drawer.step, o); break;
    }
    case "wiz-cross": stop(); state.drawer.opts.pickCross = !state.drawer.opts.pickCross; drawerWizard(state.drawer.id, state.drawer.step, state.drawer.opts); break;
    case "wiz-opt": {
      stop();
      const o = state.drawer.opts; o[a1] = !o[a1];
      drawerWizard(state.drawer.id, 2, o); break;
    }
    case "wiz-collapse": {
      stop();
      const o = state.drawer.opts;
      o.openTree.has(a1) ? o.openTree.delete(a1) : o.openTree.add(a1);
      drawerWizard(state.drawer.id, 2, o); break;
    }
    case "wiz-tree": {
      stop();
      const o = state.drawer.opts;
      const src = sourceAccount(o);
      const tree = src ? src.sessionTree : [];
      const keys = [];
      if (a1 === "type") { const ti = Number(a2); tree[ti].dirs.forEach((d, di) => d.sessions.forEach((_, si) => keys.push(`${ti}/${di}/${si}`))); }
      else if (a1 === "dir") { const [ti, di] = a2.split("/").map(Number); tree[ti].dirs[di].sessions.forEach((_, si) => keys.push(`${ti}/${di}/${si}`)); }
      else { keys.push(a2); }
      const allOn = keys.length > 0 && keys.every((k) => o.treeSel.has(k));
      keys.forEach((k) => allOn ? o.treeSel.delete(k) : o.treeSel.add(k));
      drawerWizard(state.drawer.id, 2, o); break;
    }
    case "wiz-tree-all": {
      stop();
      const o = state.drawer.opts;
      const src = sourceAccount(o);
      const tree = src ? src.sessionTree : [];
      if (a1 === "1") tree.forEach((t, ti) => t.dirs.forEach((d, di) => d.sessions.forEach((_, si) => o.treeSel.add(`${ti}/${di}/${si}`))));
      else o.treeSel.clear();
      drawerWizard(state.drawer.id, 2, o); break;
    }
    case "wiz-next": stop(); drawerWizard(state.drawer.id, state.drawer.step + 1, state.drawer.opts); break;
    case "wiz-back": stop(); drawerWizard(state.drawer.id, state.drawer.step - 1, state.drawer.opts); break;
    case "wiz-run": {
      stop();
      const a = curScope().accounts.find((x) => x.id === state.drawer.id);
      const o = state.drawer.opts, p = curPlatform();
      const srcAcc = sourceAccount(o);
      const stats = treeStats(srcAcc ? srcAcc.sessionTree : [], o.treeSel);
      p.programs.forEach((x) => { a.programs[x.id] = x.id === o.program; });
      closeDrawer(); renderAll();
      const parts = [];
      if (o.sessions) parts.push(`已复制 ${stats.selected} 个会话 / ${stats.dirsSelected} 个目录`);
      if (o.memory) parts.push("记忆已迁移");
      if (o.connectors) parts.push("连接器已同步");
      toast("ok", `已把 ${p.programs.find((x) => x.id === o.program).label} 切到 ${a.name}`,
        `来源 ${srcAcc ? srcAcc.name : "—"} · ${parts.join("、") || "未迁移额外内容"}`);
      break;
    }
    case "add-account": stop(); drawerAdd(); break;
    case "add-way": {
      stop();
      const label = { oauth: "浏览器授权登录", paste: "粘贴授权凭据", local: "从本机导入", backup: "导入备份" }[a1];
      /* 授权：抽屉换成弹窗（抽屉里放不下二维码 + 轮询状态，且授权期间还要能看别的页面）。 */
      if (a1 === "oauth") { closeDrawer(); openAuth(); break; }
      if (a1 === "paste") { drawerPaste(); break; }
      /* 「从本机导入」在无客户端时**不静默失败**：给出两条能走的路。 */
      if (a1 === "local" && isClientless(curScope())) {
        toast("err", "本机没有客户端可读", "改用「浏览器授权登录」或「粘贴授权凭据」；也可以在装了客户端的机器上导出备份再导入");
        break;
      }
      closeDrawer();
      toast("ok", `已开始「${label}」`, "这里会打开对应的流程抽屉");
      break;
    }
    /* ── 无客户端形态（issue #62）── */
    case "srv-help": stop(); drawerSrvHelp(); break;
    case "auth-close": stop(); closeAuth(); break;
    case "auth-retry": stop(); openAuth(); break;
    case "auth-done": stop(); finishAuth(); break;
    case "auth-complete": stop(); completeAuth(); break;
    case "auth-cb": {
      stop();
      const box = $("#auth-cb");
      const v = (box && box.value || "").trim();
      /* 只认整串回调地址：手工粘贴最容易漏掉 `http://`，那时后端解析会失败在半路。 */
      if (!/^https?:\/\//.test(v) || !/authCodeInfo=/.test(v)) {
        toast("err", "回调链接不完整", "需要整串 http://127.0.0.1:17388/authorize?authCodeInfo=…");
        break;
      }
      state.auth.cb = v;
      finishAuth();
      break;
    }
    case "paste-save": {
      stop();
      const box = $("#paste-box");
      const v = (box && box.value || "").trim();
      if (!v) { toast("err", "凭据是空的", "把 auth 文件内容或 refresh_token 粘进来"); break; }
      const s = curScope();
      const acc = makeAccount(`paste-${Date.now()}`, `pasted-${s.accounts.length + 1}`, "pasted@example.com", {
        remark: "粘贴导入", credits: 500, creditsTotal: 1000, programs: {},
        lastUsed: "刚刚", todayTokens: 0, totalTokens: 0,
      });
      s.accounts.push(acc);
      closeDrawer(); renderAll();
      toast("ok", `已添加 ${acc.name}`, "凭据校验通过 · 刷新与网关立即生效");
      break;
    }
    case "act": {
      stop();
      /* 菜单里的动作点完就收起（刷新四项除外 —— 它们要在菜单里显示进行中/已更新）。 */
      closeAcctMenu();
      /* a2 可能是裸 id 或 `scope:id`：统一解析成 (账号, 所属作用域)，
         聚合页因此能在原地签到 / 删除别的作用域的账号，不需要先切过去。 */
      const sc = aggScope(refScope(a2));
      const acc = refAccount(a2);
      if (a1 === "delete") {
        if (!acc) break;
        /* 不可逆操作：先弹确认 Dialog，确认后才删。 */
        openConfirm({
          title: "删除账号？",
          body: `即将删除 <b>${esc(acc.name)}</b>${acc.email ? `（${esc(maskEmail(acc.email))}）` : ""}。<br><span class="tiny muted">仅删除本地记录，不影响服务端账号。</span>`,
          okLabel: "删除",
          onOk: () => {
            sc.accounts = sc.accounts.filter((x) => x.id !== refId(a2));
            closeDrawer(); renderAll();
            toast("ok", `已删除 ${acc.name}`, "删除只影响本地记录", { label: "撤销", run: () => { sc.accounts.push(acc); renderAll(); toast("ok", "已恢复 " + acc.name); } });
          },
        });
      } else if (a1 === "checkin") {
        if (!acc) break;
        acc.checkedIn = true; renderAll();
        /* 只有抽屉正开着这个账号时才重绘 —— 从卡片菜单签到时**不该**顺手打开抽屉。 */
        if (state.drawer && state.drawer.kind === "account" && state.drawer.id === a2) drawerAccount(a2);
        toast("ok", `${acc.name} 签到成功`, "获得 100 积分");
      } else if (a1 === "refresh-token") {
        toast("ok", "Token 已刷新", "凭据有效期已延长");
      } else if (a1 === "remark") {
        drawerAccount(a2, true); /* 真进编辑态：备注行变输入框 + 保存/取消 */
      } else if (a1 === "remark-save") {
        const inp = $("#remark-input");
        if (acc && inp) { acc.remark = inp.value.trim(); renderAll(); drawerAccount(a2, false); toast("ok", "备注已保存", acc.remark || "（已清空）"); }
      } else if (a1 === "remark-cancel") {
        drawerAccount(a2, false);
      } else if (a1 === "export") {
        toast("ok", "已导出账号", "保存为 JSON 备份文件");
      }
      break;
    }
    case "batch-clear": stop(); state.selected.clear(); renderContent(); break;
    case "batch-refresh": stop(); toast("ok", `已刷新 ${state.selected.size} 个账号的 Token`); break;
    case "batch-checkin": stop(); batchCheckin(); break;
    case "batch-export": stop(); toast("ok", `已导出 ${state.selected.size} 个账号`, "保存为 JSON 备份文件"); break;
    case "batch-delete": {
      stop();
      const n = state.selected.size;
      const removed = curScope().accounts.filter((a) => state.selected.has(a.id));
      curScope().accounts = curScope().accounts.filter((a) => !state.selected.has(a.id));
      state.selected.clear(); renderAll();
      toast("ok", `已删除 ${n} 个账号`, "删除只影响本地记录", { label: "撤销", run: () => { curScope().accounts.push(...removed); renderAll(); toast("ok", "已恢复 " + n + " 个账号"); } });
      break;
    }
    case "toggle": stop(); node.classList.toggle("on");
      toast("ok", `${node.classList.contains("on") ? "已开启" : "已关闭"}：${a1}`); break;
    /* ── 随机抖动（签到执行时刻）──
       必须**重渲染**而不是只翻 CSS 类：预览区的三次时刻要跟着变，
       否则评审点完开关看到的仍是准点数字，会以为功能没生效。 */
    case "jitter-toggle": {
      stop();
      state.jitter.on = !state.jitter.on;
      renderContent();
      toast(
        "ok",
        state.jitter.on ? `已开启随机抖动（±${state.jitter.minutes} 分钟）` : "已关闭随机抖动",
        state.jitter.on ? "每天在设定时刻前后随机偏移；同一天内恒定，可复现" : "恢复为严格准点触发",
      );
      break;
    }
    case "jitter-range": {
      stop();
      state.jitter.minutes = Number(a1);
      renderContent();
      break;
    }
    case "copy": stop();
      if (navigator.clipboard) navigator.clipboard.writeText(a1).catch(() => {});
      toast("ok", "已复制到剪贴板"); break;
    /* ── 密钥三态动作（吊销 / 恢复 / 删除）──
       ★ 三者都改 `curGateway().keys` 并重渲染：原型要让评审**点得动** —— 一张静态表
       看不出「恢复后回到启用态」。真实组件同样在每个动作后重载列表。 */
    case "revoke": {
      stop();
      const key = curGateway().keys.find((x) => x.id === a1);
      if (!key) break;
      openConfirm({
        title: "吊销 API Key",
        body: `吊销后「<b>${esc(key.name)}</b>」立即失效（401）。<br><span class="tiny muted">密钥仍留在列表里，可随时「恢复」；明文未变，客户端无需改配置。</span>`,
        okLabel: "吊销",
        onOk: () => { key.revoked = true; renderContent(); toast("ok", `已吊销「${key.name}」`, "使用该密钥的请求立即失败（401）；行内现在有「恢复」与「删除」两个出口"); },
      });
      break;
    }
    case "key-restore": {
      stop();
      const key = curGateway().keys.find((x) => x.id === a1);
      if (!key) break;
      openConfirm({
        title: "恢复 API Key",
        body: `恢复后「<b>${esc(key.name)}</b>」立即重新可用。<br><span class="tiny muted">库里存的是<b>同一把</b> Key（明文未变），客户端无需改配置。</span>`,
        okLabel: "恢复",
        danger: false,
        onOk: () => { key.revoked = false; renderContent(); toast("ok", `已恢复「${key.name}」`, "已回到启用态；明文与吊销前完全相同"); },
      });
      break;
    }
    case "key-delete": {
      stop();
      const keys = curGateway().keys;
      const key = keys.find((x) => x.id === a1);
      if (!key) break;
      openConfirm({
        title: "删除 API Key",
        body: `确定删除已吊销的「<b>${esc(key.name)}</b>」？<br><span class="tiny muted">此操作<b>不可撤销</b>（与可逆的「恢复」不同）；用该密钥的客户端需重新配置。</span>`,
        okLabel: "删除",
        onOk: () => { curGateway().keys = keys.filter((x) => x.id !== a1); renderContent(); toast("ok", `已删除「${key.name}」`, "记录已移除；此操作不可撤销"); },
      });
      break;
    }
    case "new-key": stop(); toast("ok", "已创建新密钥", "明文只显示这一次：bs_live_9f3a7d21c4e88b0f"); break;
    case "key-expand": {
      stop();
      state.keyExpand = state.keyExpand === a1 ? null : a1;
      renderContent();
      break;
    }
    /* ── 密钥权限（issue #76）──────────────────────────────────────────
       两项策略都**先改草稿、再整块重画抽屉**：草稿是打开时的副本，
       「取消」直接丢弃 ⇒ 不会留下半个改了一半的策略。 */
    case "key-perm": {
      stop();
      drawerKeyPolicy(a1);
      if (a2 === "scope") { const el = $("#key-acct-search"); if (el) el.focus(); }
      break;
    }
    case "key-perm-q": {
      stop();
      if (!keyPolicyDraft) break;
      readKeyLimit();
      keyPolicyDraft.quota.mode = a1;
      renderKeyPolicyDrawer();
      break;
    }
    case "key-perm-unit": {
      stop();
      if (!keyPolicyDraft) break;
      readKeyLimit();
      keyPolicyDraft.quota.unit = a1;
      renderKeyPolicyDrawer();
      break;
    }
    case "key-perm-period": {
      stop();
      if (!keyPolicyDraft) break;
      keyPolicyDraft.quota.period = a1;
      renderKeyPolicyDrawer();
      break;
    }
    case "key-perm-scope": {
      stop();
      if (!keyPolicyDraft) break;
      keyPolicyDraft.scope.mode = a1;
      renderKeyPolicyDrawer();
      break;
    }
    case "key-perm-acct": {
      stop();
      if (!keyPolicyDraft) break;
      const ids = keyPolicyAccounts().map((x) => x.id);
      if (a1 === "all") keyPolicyDraft.scope.accounts = ids;
      else if (a1 === "none") keyPolicyDraft.scope.accounts = [];
      else {
        const set = new Set(keyPolicyDraft.scope.accounts);
        set.has(a1) ? set.delete(a1) : set.add(a1);
        keyPolicyDraft.scope.accounts = [...set];
      }
      renderKeyPolicyDrawer();
      break;
    }
    case "key-perm-group": {
      stop();
      if (!keyPolicyDraft) break;
      const g = decodeURIComponent(a1);
      const members = keyPolicyAccounts().filter((x) => (x.group || "默认") === g).map((x) => x.id);
      const set = new Set(keyPolicyDraft.scope.accounts);
      const all = members.every((m) => set.has(m));
      members.forEach((m) => (all ? set.delete(m) : set.add(m)));
      keyPolicyDraft.scope.accounts = [...set];
      renderKeyPolicyDrawer();
      break;
    }
    case "key-perm-unpick": {
      stop();
      if (!keyPolicyDraft) break;
      keyPolicyDraft.scope.accounts = keyPolicyDraft.scope.accounts.filter((x) => x !== a1);
      renderKeyPolicyDrawer();
      break;
    }
    case "key-perm-save": {
      stop();
      if (!keyPolicyDraft || !state.drawer) break;
      readKeyLimit();
      const k = curGateway().keys.find((x) => x.id === state.drawer.id);
      if (!k) break;
      KEY_POLICY[k.id] = JSON.parse(JSON.stringify(keyPolicyDraft));
      closeDrawer();
      renderContent();
      toast("ok", `已保存「${k.name}」的权限`, "策略立即生效：网关下一次请求就按新的配额与账号范围执行");
      break;
    }
    case "key-perm-cancel": stop(); closeDrawer(); break;
    case "pal-run": {
      stop();
      const it = (window.__palItems || [])[Number(a1)];
      if (it) { closePalette(); it.run(); }
      break;
    }
    case "toast-action": {
      stop();
      const fn = pendingActions[a1];
      if (fn) fn();
      const el = document.getElementById(a1); if (el) el.remove();
      break;
    }
    case "noop": stop(); break;

    /* ── 错误态的可点入口与重试（P1-1）── */
    case "gw-verify": stop();
      state.errors.gateway = true; renderContent();
      toast("err", "上游凭据校验失败", "账号池中的上游凭据无法解密，网关暂时无法转发请求");
      break;
    case "usage-refresh-credits": stop();
      state.errors.usage = true; renderContent();
      toast("err", "积分刷新失败", "无法从上游读取积分余额");
      break;
    case "retry": stop();
      state.errors[a1] = false; renderContent();
      toast("ok", "已恢复", a1 === "gateway" ? "上游凭据已重新校验通过" : "积分余额已刷新");
      break;

    /* ── 权限错误升级引导（P1-3）── */
    case "perm-guide": stop(); drawerPermGuide(a1); break;
    case "perm-retry": {
      stop();
      /* 渲染端是 data-act="perm-retry|${id}"（只带一个参数）⇒ 账号 id 在 a1，不是 a2。 */
      const a = curScope().accounts.find((x) => x.id === a1);
      const p = curPlatform();
      const pg = p.programs.find((x) => x.installed);
      if (a && pg) {
        const before = curScope().accounts.map((o) => ({ id: o.id, on: Boolean(o.programs[pg.id]) }));
        a.programs[pg.id] = true;
        curScope().accounts.forEach((o) => { if (o.id !== a.id) o.programs[pg.id] = false; });
        closeDrawer(); renderAll();
        toast("ok", `已把 ${pg.label} 切到 ${a.name}`, "管理员权限已就绪，凭据写入成功",
          { label: "撤销", run: () => { before.forEach(({ id, on }) => { const o = curScope().accounts.find((x) => x.id === id); if (o) o.programs[pg.id] = on; }); renderAll(); toast("ok", "已撤销切换", "程序位已恢复"); } });
      } else { closeDrawer(); renderAll(); }
      break;
    }

    /* ── 部分失败汇总（P1-2）── */
    case "retry-checkin": {
      stop();
      const prev = state.checkinResult || { ok: 0, failIds: [] };
      const targets = curScope().accounts.filter((a) => prev.failIds.includes(a.id));
      if (!targets.length) { state.checkinResult = null; renderAll(); break; }
      const stillFail = targets.filter((a) => a.expired || a.needsRelogin);
      const recovered = targets.filter((a) => !(a.expired || a.needsRelogin));
      recovered.forEach((a) => { a.checkedIn = true; });
      state.checkinResult = { ok: prev.ok + recovered.length, failIds: stillFail.map((a) => a.id) };
      renderAll();
      if (stillFail.length) toast("err", `仍有 ${stillFail.length} 个账号失败`, "凭据过期或需重新登录的账号需先处理");
      else toast("ok", "重试成功", "失败项已全部签到");
      break;
    }
    case "dismiss-result": stop(); state.checkinResult = null; renderAll(); break;

    /* ── 抽屉 / 更新 ── */
    case "close-drawer": stop(); closeDrawer(); break;
    case "packs-toggle": stop();
      { const a = curScope().accounts.find((x) => x.id === a1); if (a) { a._packsOpen = !a._packsOpen; drawerAccount(a1); } }
      break;
    case "snap-save": stop();
      { const a = curScope().accounts.find((x) => x.id === a1);
        if (a) { a.snapshots = a.snapshots || []; a.snapshots.unshift({ ts: nowStamp(), size: (16 + a.snapshots.length * 1.6).toFixed(1) + " MB" }); drawerAccount(a1); toast("ok", "已保存登录态快照", `${a.name} · ${a.snapshots[0].size}`); } }
      break;
    case "snap-restore": {
      stop();
      const a = curScope().accounts.find((x) => x.id === a1);
      const snap = a && a.snapshots ? a.snapshots[Number(a2)] : null;
      if (!a || !snap) break;
      /* 恢复登录态不可逆：先确认。 */
      openConfirm({
        title: "恢复登录态？",
        body: `将用快照 <b>${esc(snap.ts)}</b>（${esc(snap.size)}）覆盖 <b>${esc(a.name)}</b> 的当前登录态。<br><span class="tiny muted">恢复不可撤销，当前登录态会被替换。</span>`,
        okLabel: "恢复",
        onOk: () => { drawerAccount(a1); toast("ok", `已恢复 ${snap.ts} 的登录态`, `${a.name} 的凭据已回滚到该快照`); },
      });
      break;
    }
    case "confirm-cancel": {
      stop();
      const undo = pendingConfirmCancel;
      closeConfirm();          /* 先清状态，再执行还原（还原里可能又会 render） */
      if (undo) undo();
      break;
    }
    case "confirm-ok": { stop(); const fn = pendingConfirm; closeConfirm(); if (fn) fn(); break; }

    /* ── 升级前说明弹窗（版本内容）──
       「立即升级」之前**只有阅读**：下载动作一律发生在这个 case 里，
       所以用户总是先看到「这一版改了什么」再决定。 */
    case "upd-start": case "upd-retry": stop(); startUpdateDownload(); break;
    case "upd-later": case "upd-close": stop();
      if (updBusy()) break;          /* 下载中关闭会让安装半途而废 ⇒ 按钮本身也已禁用 */
      closeUpdateDialog();
      break;
    case "upd-older": stop();
      state.update.olderOpen = !state.update.olderOpen;
      renderUpdateDialog();
      break;
    case "upd-release": stop();
      toast("ok", "已在浏览器打开发布页", APP_UPDATE.releaseUrl);
      break;
    case "upd-restart": stop();
      closeUpdateDialog();
      toast("ok", `已重启到 v${APP_UPDATE.latest}`, "更新已生效，正在重新连接网关");
      break;
  }
});

/* 输入类控件：事件委托。搜索只重绘列表区，保住光标与中文输入法组词。 */
document.addEventListener("input", (e) => {
  const t = e.target;
  if (t.id === "acct-q") { state.q = t.value; renderAccountList(); return; }
  /* 聚合页搜索：**只重绘列表区**，不重绘输入框（否则中文输入法连续组词会丢字）。 */
  if (t.id === "agg-q") { state.aggQ = t.value; renderAggList(); return; }
  if (t.id === "palette-input") { state.palette.q = t.value; state.palette.cursor = 0; renderPalette(); return; }
  /* 回调链接要写回 state：倒计时每秒刷新时**不整块重绘**，但「解析」失败重绘时必须还在。 */
  if (t.id === "auth-cb" && state.auth) { state.auth.cb = t.value; return; }
});
document.addEventListener("change", (e) => {
  const t = e.target;
  if (t.dataset && t.dataset.input === "sort") { state.sort = t.value; renderAccountList(); }
  if (t.dataset && t.dataset.input === "group") { state.group = t.value; renderAccountList(); }
  /* 账号池的「指定账号」下拉：四档策略在同一个下拉里，边界处转成 `gwMode` + `pins` 两个状态位。
     ★ 必须互斥 —— 它们是同一个枚举 `AccountStrategy` 的四个取值；
       同时置位会让「指定」和「随机」互相打架（指定了却又在抽签）。
     ★ 换策略 ⇒ 上一轮的换号链路不再代表当前策略，必须清掉（否则是陈旧假数据）。 */
  if (t.hasAttribute && t.hasAttribute("data-gw-pin")) {
    const v = t.value;
    const mode = v === "__auto__" ? "auto"
      : v === "__max_credits__" ? "max_credits"
      : v === "__random__" ? "random"
      : "pinned";
    state.gwMode[state.scope] = mode;
    state.pins[state.scope] = mode === "pinned" ? v : null;
    state.gwChain[state.scope] = null;
    renderContent();
  }
  /* 抽屉里的分组选择器：改完即存（单值枚举，没有「保存」这一步的必要）。 */
  if (t.dataset && t.dataset.accountGroup) {
    if (t.value === "__new__") {
      /* 选「＋ 新建分组…」⇒ 就地变输入框，并把焦点放进去（用户刚做了选择，下一步必然是打字）。 */
      state.groupNew = t.dataset.accountGroup;
      drawerAccount(t.dataset.accountGroup);
      setTimeout(() => { const i = $("#group-new-input"); if (i) i.focus(); }, 30);
    } else {
      setAccountGroup(t.dataset.accountGroup, t.value);
    }
  }
});

/* 全局快捷键 */
document.addEventListener("keydown", (e) => {
  const mod = e.metaKey || e.ctrlKey;
  if (mod && e.key.toLowerCase() === "k") { e.preventDefault(); state.palette.open ? closePalette() : openPalette(); return; }
  if (mod && e.key.toLowerCase() === "b") { e.preventDefault(); state.sideCollapsed = !state.sideCollapsed; renderSidebar(); return; }
  if (mod && /^[1-9]$/.test(e.key)) {
    const ids = Object.keys(SCOPES); const id = ids[Number(e.key) - 1];
    if (id) { e.preventDefault(); switchScope(id); }
    return;
  }
  /* 键盘可达：账号卡 / 表格行聚焦时，Enter / Space 打开抽屉。
     只处理落在 [data-act^="acct-open"] 本身的事件，内层勾选框/程序位按钮不受影响。 */
  if ((e.key === "Enter" || e.key === " " || e.key === "Spacebar") &&
      e.target && e.target.matches && e.target.matches('[data-act^="acct-open"]')) {
    e.preventDefault();
    drawerAccount(e.target.dataset.act.split("|")[1]);
    return;
  }
  if (state.palette.open) {
    const items = window.__palItems || [];
    if (e.key === "Escape") { e.preventDefault(); closePalette(); }
    else if (e.key === "ArrowDown") { e.preventDefault(); state.palette.cursor = Math.min(items.length - 1, state.palette.cursor + 1); renderPalette(); }
    else if (e.key === "ArrowUp") { e.preventDefault(); state.palette.cursor = Math.max(0, state.palette.cursor - 1); renderPalette(); }
    else if (e.key === "Enter") { e.preventDefault(); const it = items[state.palette.cursor]; if (it) { closePalette(); it.run(); } }
    return;
  }
  /* 卡片「更多」菜单：Esc 收起（菜单是浮层，键盘用户必须能不用鼠标退出）。 */
  if (e.key === "Escape" && state.acctMenu) { e.preventDefault(); closeAcctMenu(); return; }
  /* 升级说明弹窗在上层：Esc 先关它，且**下载中不响应**（关掉 = 安装半途而废）。 */
  if (state.update.open && e.key === "Escape") {
    e.preventDefault();
    if (!updBusy()) closeUpdateDialog();
    return;
  }
  /* 授权弹窗在抽屉之上：Esc 先关它（否则用户按 Esc 只关掉底下的抽屉，弹窗还挂着）。 */
  if (state.auth && e.key === "Escape") { e.preventDefault(); closeAuth(); return; }
  if (e.key === "Escape") { if ($("#drawer").classList.contains("open")) closeDrawer(); }
  if (e.key === "/" && !/INPUT|SELECT|TEXTAREA/.test(document.activeElement.tagName)) {
    e.preventDefault();
    if (state.dest !== "accounts") { state.dest = "accounts"; state.selected.clear(); renderAll(); }
    const i = $("#acct-q");
    if (i) i.focus();
  }
});

/* 按钮绑定 */
$("#search-btn").addEventListener("click", openPalette);
$("#refresh-btn").addEventListener("click", doRefresh);
$("#theme-btn").addEventListener("click", toggleTheme);
$("#app-settings-btn").addEventListener("click", () => {
  openDrawer(`<div class="dsec"><h4>应用级设置（L0，不属于任何作用域）</h4>
    <div class="srow"><div class="lab"><b>界面语言</b><span>简体中文 / English</span></div><select class="inp"><option>简体中文</option><option>English</option></select></div>
    <div class="srow"><div class="lab"><b>开机自启</b><span>系统启动时在后台运行</span></div><button class="switch on"></button></div>
    <div class="srow"><div class="lab"><b>自动检查更新</b><span>每 30 分钟检查一次</span></div><button class="switch on"></button></div>
    <div class="srow"><div class="lab"><b>最小化到托盘</b><span>关闭窗口时保持后台运行</span></div><button class="switch on"></button></div>
  </div>
  <div class="dsec">
    <h4>关于与更新</h4>
    <!-- 第二个入口（与侧栏版本行同源）：设置里也得能查一次，不能只留一个角落里的图标。 -->
    <div class="srow">
      <div class="lab"><b>当前版本</b><span>v${esc(APP_UPDATE.current)} · ${APP_UPDATE.hasUpdate ? `有新版本 v${esc(APP_UPDATE.latest)}` : "已是最新"}</span></div>
      <button class="btn sm${APP_UPDATE.hasUpdate ? " primary" : ""}" data-act="check-update">${APP_UPDATE.hasUpdate ? "查看更新内容" : "检查更新"}</button>
    </div>
  </div>`, "全局设置");
});
/* 卡片「更多」菜单是 fixed 浮层：页面一滚动它就和锚点脱开了 —— 直接收起，
   比「跟着乱飘 / 悬在半空」好。捕获阶段监听，`#content` 自己的滚动也能收到。 */
window.addEventListener("scroll", () => { if (state.acctMenu) closeAcctMenu(); }, { passive: true, capture: true });
$("#drawer-close").addEventListener("click", closeDrawer);
$("#drawer-overlay").addEventListener("click", closeDrawer);
$("#palette-overlay").addEventListener("click", (e) => { if (e.target.id === "palette-overlay") closePalette(); });
/* 点遮罩关闭升级说明：与其它弹层同一套模式；下载中不关（同上，避免安装半途而废）。 */
$("#update-overlay").addEventListener("click", (e) => {
  if (e.target.id === "update-overlay" && !updBusy()) closeUpdateDialog();
});
$("#hint-close").addEventListener("click", () => $("#hint").classList.add("hidden"));

/* 「执行时刻」改了要立刻反映到抖动预览 —— 否则评审把 08:00 改成别的时刻后，
   预览仍显示旧基准，会误判成「预览是死的」。改动写回 SETTINGS 再重渲染。 */
document.addEventListener("change", (e) => {
  const el = e.target && e.target.closest && e.target.closest("[data-bind]");
  if (!el || !el.value) return;
  const group = SETTINGS.find((s) => s.id === "checkin");
  const row = group && group.groups.flatMap((g) => g.rows).find((r) => r.bind === el.dataset.bind);
  if (!row) return;
  row.value = el.value;
  renderContent();
});

/* 降级链抽屉里的下拉：主模型与备选都走 change（`select` 不发 click）。
   改完重开抽屉以刷新「保存」按钮可用态与模拟路径 —— 两处都由 draft 派生。 */
document.addEventListener("change", (e) => {
  const el = e.target;
  if (!el || !el.dataset || !state.fbDraft) return;
  if (el.dataset.fbFrom !== undefined) {
    state.fbDraft.from = el.value;
    openFbDrawer(null);
  } else if (el.dataset.fbSlot !== undefined) {
    const i = Number(el.dataset.fbSlot);
    while (state.fbDraft.targets.length <= i) state.fbDraft.targets.push("");
    state.fbDraft.targets[i] = el.value;
    openFbDrawer(state.fbDraft.isNew ? null : state.fbDraft.from);
  }
});

/* 确认 Dialog：按钮走 data-act 委托；遮罩点击沿用现有 overlay 模式 */
$("#confirm-overlay").addEventListener("click", (e) => { if (e.target.id === "confirm-overlay") closeConfirm(); });

/* ══════════════════════ 启动 ══════════════════════
   URL 深链：原型也能被分享。例如
     ?scope=trae-cn&dest=accounts&view=table&q=code
     ?dest=gateway&gw=pool
     ?open=palette  /  ?open=account:t1  /  ?open=add
   这同时是「URL 是唯一真值」这条设计原则在原型里的体现。 */
function bootFromUrl() {
  const p = new URLSearchParams(location.search);
  /* 聚合页的可见性筛选**持久化**（R4 硬要求）：冷启动先读偏好，深链 `?aggvis=` 再覆盖。
     读失败一律回退全量 —— 偏好坏了是小事，页面打不开是大事。 */
  state.aggVisible = readAggVisible();
  if (p.get("scope") && SCOPES[p.get("scope")]) state.scope = p.get("scope");
  if (p.get("dest") && DESTINATIONS.some((d) => d.id === p.get("dest"))) state.dest = p.get("dest");
  /* ★ 网关页的两个轴：`type` = 独立网关 / 统一网关；`gw` = 该类型下的分区。
     ⚠️ 兼容**两代**旧深链 —— 统一网关先后放过「子导航第 7 项」与「侧栏独立目的地」，
     两条链分别是 `?dest=gateway&gw=unified` 与 `?dest=unified`，一律等价于 `type=unified`。
     **旧链接不许失效。** */
  const wantsUnified = p.get("type") === "unified" || p.get("gw") === "unified" || p.get("dest") === "unified";
  if (p.get("dest") === "unified") state.dest = "gateway";
  if (wantsUnified) {
    state.gwType = "unified";
    /* ★ `?type=unified&gw=u-pool` 必须落到指定分区 —— 原先无条件写 `u-ov`，
       把显式给的分区**静默吃掉**（深链失效，评审点开发现停在概览）。 */
    const wantSub = p.get("gw");
    state.gwSub = GW_SECTIONS.unified.some(([id]) => id === wantSub) ? wantSub : "u-ov";
  } else if (p.get("gw") && GW_SECTIONS.independent.some(([id]) => id === p.get("gw"))) {
    state.gwSub = p.get("gw");
  }
  /* Trae 上下文策略也可深链：`?max=off` 直接看「关闭」态，便于评审对照。 */
  if (p.get("max") === "off") state.maxMode = "off";
  if (p.get("api")) state.gwApi = p.get("api");
  if (p.get("pin")) state.pins[state.scope] = p.get("pin");
  if (p.get("set")) state.setSub = p.get("set");
  if (p.get("usage")) state.usageTab = p.get("usage");
  if (p.get("book")) state.usageBook = p.get("book");
  if (p.get("view")) state.view = p.get("view");
  if (p.get("group")) state.group = p.get("group");
  if (p.get("range")) {
    const r = p.get("range");
    if (r === "today") { state.rangeMode = "today"; state.range = 1; }
    else if (r === "custom" && p.get("from") && p.get("to")) {
      state.rangeMode = "custom"; state.customFrom = p.get("from"); state.customTo = p.get("to");
    } else { state.rangeMode = "preset"; state.range = Number(r) || 30; }
  }
  if (p.get("q")) state.q = p.get("q");
  /* 聚合视图（issue #50）也走深链，便于评审直接落到某个状态：
     `?agg=1` / `?agg=1&aggmode=flat` / `?agg=1&aggfail=qoder-cn` / `?agg=1&aggnew=1`
     / `?agg=1&aggvis=wb-cn:a1,trae-cn:t1`（可见性筛选集，逗号分隔的账号键）。 */
  if (p.get("agg") === "1") state.agg = true;
  if (p.get("aggmode") === "flat") state.aggMode = "flat";
  if (p.get("aggfail")) p.get("aggfail").split(",").forEach((k) => { if (SCOPES[k]) state.aggFailed.add(k); });
  if (p.get("aggnew") === "1") state.aggNewcomer = true;
  if (p.get("aggvis")) {
    const refs = p.get("aggvis").split(",").map((s) => s.trim()).filter((s) => aggAllRefs().has(s));
    if (refs.length) state.aggVisible = new Set(refs);
  }
  /* 错误态也走深链：?err=gateway / ?err=usage（可逗号分隔），便于直接复现。 */
  if (p.get("err")) p.get("err").split(",").forEach((k) => { if (k) state.errors[k] = true; });
  if (p.get("theme") === "light") { state.theme = "light"; document.documentElement.classList.remove("dark"); }
  if (p.get("hint") === "0") $("#hint").classList.add("hidden");
  /* 侧栏版本号与弹窗里的「当前版本」必须同一个值：两处各写一遍必然漂移。 */
  const footVer = $("#foot-ver");
  if (footVer) footVer.textContent = `v${APP_UPDATE.current}`;
  renderAll();
  const open = p.get("open");
  if (open === "palette") openPalette();
  else if (open === "add") drawerAdd();
  /* 授权弹窗也可深链：`?open=auth` 直接看「等待授权」；`&auth=expired|done` 审另外两态。 */
  else if (open === "auth") {
    openAuth();
    const stage = p.get("auth");
    if (stage === "expired" && state.auth) { state.auth.step = "expired"; clearInterval(authTimer); authTimer = null; paintAuth(); }
    else if (stage === "done") finishAuth();
  }
  else if (open && open.startsWith("account:")) drawerAccount(open.slice(8));
  else if (open && open.startsWith("wizard:")) drawerWizard(open.slice(7), 1);
  else if (open && open.startsWith("perm:")) drawerPermGuide(open.slice(5));
  /* 升级前说明弹窗：?open=update 直接看「有更新」；&upd=downloading|ready|error 审各阶段。 */
  else if (open === "update") {
    const stages = ["available", "downloading", "ready", "error"];
    const stage = stages.includes(p.get("upd")) ? p.get("upd") : "available";
    /* 下载态要**从说明态起跑**：startUpdateDownload 的守卫是「已在下载中就返回」，
       所以这里先落到 available，再让它自己切到 downloading。 */
    openUpdateDialog(stage === "downloading" ? "available" : stage);
    if (stage === "downloading") startUpdateDownload();
  }
  if (p.get("updolder") === "1") { state.update.olderOpen = true; renderUpdateDialog(); }
}

bootFromUrl();

/* 引导条：15 秒后自动退场，别一直压着内容 */
setTimeout(() => $("#hint").classList.add("hidden"), 15000);
