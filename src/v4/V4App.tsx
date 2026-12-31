import { useShallow } from "zustand/react/shallow";
import { Suspense, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Navigate, Route, Routes, useLocation, useNavigate } from "react-router-dom";
import { ArrowUp, Coffee } from "lucide-react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { DonateDialog } from "@/components/donate-dialog";
import { UpdateInstallDialog } from "@/components/update-install-dialog";
import { useT } from "@/lib/i18n";
import { useV4Updater, V4UpdateContext } from "./features/updates/v4-updater";
import { listAgentBindings } from "@/lib/api/agent-bindings";
import { listPlugins } from "@/lib/api/plugins";
import { listGatewayProviders } from "@/lib/api/providers";
import { AGENT_PLUGINS } from "./features/plugins/agent-plugins";
import { useAgentPluginStore } from "./features/plugins/useAgentPluginStore";
import { useAgentPluginPersistence } from "./features/plugins/useAgentPluginPersistence";
import {
  filterNavByPagePlugins,
  isPagePluginDestEnabled,
  pagePluginForDest,
  type PagePluginDef,
} from "./features/plugins/page-plugins";
import { usePagePluginStore } from "./features/plugins/usePagePluginStore";
import { hasOpenModal, Icon, V4DestContext } from "./ui";
import { useV4Store } from "./store";
import { buildV4DeepLinkPatch, parseV4DeepLink } from "./deep-link";
import { ALL_DESTS, NAV, PAGES, preloadRoute, type V4Dest } from "./route-registry";
import { useV4Accounts, V4AccountsContext } from "./useAccountsData";
import { useGatewayStore } from "@/stores/gateway";
import {
  unifiedGatewayAddress,
  useUnifiedGatewayRuntime,
} from "./features/gateway/unified-runtime";
import { V4CommandPalette } from "./V4CommandPalette";
import { V4Drawers } from "./V4Drawers";
import { V4Companion } from "./V4Companion";
import { ErrorBoundary } from "./ErrorBoundary";
import { BrandMark } from "./features/shell/BrandMark";
import { WindowControls } from "./features/shell/WindowControls";
import { TopbarDrag } from "./features/shell/TopbarDrag";
// 页面组件与 PAGES 映射统一由 ./route-registry 单表提供（A2-24 / A1-16）。
import "./v4.css";
import "./v4-extra.css";

function destFromPath(pathname: string): V4Dest {
  const seg = pathname.replace(/^\/v4\/?/, "").split("/")[0] as V4Dest | "";
  return (ALL_DESTS as string[]).includes(seg) ? (seg as V4Dest) : "overview";
}

/** 侧栏徽标数据：供应商停用数 / Agent 绑定漂移数 / 外部插件待授权数 / 路由草稿数（v13 口径）。 */
interface SideCounts {
  providersOff: number;
  bindingsDrift: number;
  externalPending: number;
  /** 真实模式：`get_v4_policies().policies.routing.rules` 里的草稿规则数（demo 走 store.rules）。 */
  routingDrafts: number;
}

/** 侧栏徽标（原型 badgeFor：accounts「N 异常」warn / routing「N 草稿」info / plugins「N 待授权」warn / providers「N 停用」info / agent-binding「N 漂移」warn）。 */
type NavBadge = string | { text: string; tone?: string; title?: string } | null;

/** 供应商 / Agent 绑定页写完数据后 dispatch 这个 window 事件，壳层立即刷新侧栏徽标。 */
export const V4_BADGE_REFRESH_EVENT = "v4:refresh-badges";

function V4Shell() {
  const location = useLocation();
  const navigate = useNavigate();
  const dest = destFromPath(location.pathname);
  const store = useV4Store(useShallow((s) => ({ anno: s.anno, companion: s.companion, pluginConsent: s.pluginConsent, readonly: s.readonly, rules: s.rules, set: s.set, sidebarCollapsed: s.sidebarCollapsed, theme: s.theme, tls: s.tls })));
  const setV4State = useV4Store((s) => s.set);
  const deepLinkApplied = useRef("");

  /* P1 / S1：URL 深链一次性落位。
     只认 pathname + search 的变化；同一 URL 只应用一次，避免用户改筛选后被再次覆盖。
     非法参数由 parseV4DeepLink 丢弃；没有可应用字段时不动 store。 */
  useEffect(() => {
    const key = location.pathname + location.search;
    if (deepLinkApplied.current === key) return;
    deepLinkApplied.current = key;
    const link = parseV4DeepLink(location.search);
    if (Object.keys(link).length === 0) return;
    // 额度页的 Agent 筛选存在 useAgentPluginStore（非 v4 store），单独落位。
    if (dest === "quota" && link.platform) {
      useAgentPluginStore.getState().setQuotaAgent(link.platform);
    }
    const patch = buildV4DeepLinkPatch(dest, link);
    if (!patch.state && !patch.tabs) return;
    const currentTabs = useV4Store.getState().v4Tabs;
    setV4State({
      ...(patch.state ?? {}),
      ...(patch.tabs ? { v4Tabs: { ...currentTabs, ...patch.tabs } } : {}),
    } as Parameters<typeof setV4State>[0]);
  }, [location.pathname, location.search, dest, setV4State]);
  const accounts = useV4Accounts();
  const agentEnabled = useAgentPluginStore((s) => s.enabled);
  const pagePluginEnabled = usePagePluginStore((s) => s.enabled);
  const setPagePluginEnabled = usePagePluginStore((s) => s.setPagePluginEnabled);
  // 页面插件（「会话」「Agent 绑定」）关闭时隐藏侧栏入口；默认全开 → 与独立插件化之前一致。
  const visibleNav = useMemo(
    () => filterNavByPagePlugins(NAV, pagePluginEnabled),
    [pagePluginEnabled],
  );
  const offPagePlugin = pagePluginForDest(dest);
  const pageBlockedByPlugin =
    offPagePlugin !== null && !isPagePluginDestEnabled(dest, pagePluginEnabled);
  const unifiedGw = useUnifiedGatewayRuntime((s) => s.snapshot);
  const refreshUnifiedGw = useUnifiedGatewayRuntime((s) => s.refresh);
  const loadGateway = useGatewayStore((s) => s.loadAll);
  const appVersion = accounts.version;
  const gwRunning = unifiedGw?.running ?? false;
  const gwAddr = unifiedGatewayAddress(unifiedGw);
  const demo = api.isDemoMode();
  const t = useT();
  // 版本检测 / 升级（旧版 AppFooter 同源规则）与打赏弹窗（旧版 DonateDialog 复用）。
  const updater = useV4Updater();
  const [donateOpen, setDonateOpen] = useState(false);
  const PluginPage = PAGES[dest] ?? PAGES.overview;
  /* 根级 hydration：任意页首屏都把 v4-policies.json 的 agentPlugins.enabled 合并进 store
     （真实模式落盘 / demo 走 screenshot-demo 内存态）；localStorage 仅作首屏缓存。 */
  useAgentPluginPersistence();
  const [sideCounts, setSideCounts] = useState<SideCounts>({ providersOff: 0, bindingsDrift: 0, externalPending: 0, routingDrafts: 0 });

  useEffect(() => {
    void refreshUnifiedGw();
  }, [refreshUnifiedGw]);

  useEffect(() => {
    /* 网关页挂载 effect 先于本 effect 触发 loadAll；store 内有 in-flight Promise 单例去重，
       这里仅在「从未加载且当前无 loadAll 在途」时兜底发起（模型/日志/探测矩阵需要状态），避免首屏双发。 */
    const gw = useGatewayStore.getState();
    if (gw.lastLoadedAt === 0 && !gw.loading) void loadGateway();
  }, [loadGateway]);

  /* v13 侧栏动态徽标：供应商「N 停用」/ Agent 绑定「N 漂移」。
     路由切换时静默刷新；供应商 / 绑定页做完写操作后 dispatch `v4:refresh-badges` 让徽标立即跟上。 */
  useEffect(() => {
    let alive = true;
    async function refresh() {
      const [provRes, bindRes, plugRes, polRes] = await Promise.allSettled([listGatewayProviders(), listAgentBindings(), listPlugins(), api.getV4Policies()]);
      if (!alive) return;
      const providersOff = provRes.status === "fulfilled" ? provRes.value.providers.filter((p) => p.enabled === false).length : 0;
      const bindingsDrift = bindRes.status === "fulfilled" ? bindRes.value.bindings.filter((b) => b.status === "drift").length : 0;
      /* 原型 pendingPluginCount()：外部插件尚未授权启用 → 「N 待授权」 */
      const externalPending = plugRes.status === "fulfilled" ? plugRes.value.plugins.filter((p) => p.source === "external" && !p.enabled).length : 0;
      /* 原型 draftRules()：真实模式的草稿规则来自持久化的 v4 策略（get_v4_policies → routing.rules）。 */
      const routingDrafts = polRes.status === "fulfilled"
        ? (polRes.value.policies?.routing?.rules ?? []).filter((r) => r.draft === true && r.locked !== true).length
        : 0;
      setSideCounts((prev) => (prev.providersOff === providersOff && prev.bindingsDrift === bindingsDrift && prev.externalPending === externalPending && prev.routingDrafts === routingDrafts
        ? prev
        : { providersOff, bindingsDrift, externalPending, routingDrafts }));
    }
    void refresh();
    const onRefresh = () => { void refresh(); };
    window.addEventListener(V4_BADGE_REFRESH_EVENT, onRefresh);
    return () => {
      alive = false;
      window.removeEventListener(V4_BADGE_REFRESH_EVENT, onRefresh);
    };
  }, [dest]);

  /* P6：令牌已收敛到 `:root` / `.dark`，这里必须在**浏览器绘制前**同步 html 类，
     否则首帧可能按 main.tsx 的 system 主题闪一下再切到用户选择（useLayoutEffect）。 */
  useLayoutEffect(() => {
    document.documentElement.classList.toggle("dark", store.theme === "dark");
    document.body.classList.toggle("anno-on", store.anno);
    document.body.classList.toggle("readonly", store.readonly);
  }, [store.theme, store.anno, store.readonly]);

  // 让复用自旧版的 Radix 弹窗（DonateDialog / UpdateInstallDialog，Portal 到 body）
  // 在 v4 抽屉 / 悬浮窗 / 提示条之上（v4-extra.css 的 body.v4-active 规则）。
  useEffect(() => {
    document.body.classList.add("v4-active");
    return () => document.body.classList.remove("v4-active");
  }, []);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      const mod = event.metaKey || event.ctrlKey;
      if (!mod) return;
      // v20：任意抽屉 / 模态打开时禁止 ⌘K 叠开命令面板、⌘B 折叠侧栏（避免焦点逃逸到被遮罩的背景）。
      if (hasOpenModal()) return;
      if (event.key.toLowerCase() === "k") {
        event.preventDefault();
        store.set({ paletteOpen: true });
      } else if (event.key.toLowerCase() === "b") {
        event.preventDefault();
        store.set({ sidebarCollapsed: !store.sidebarCollapsed });
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [store]);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") {
        // v20：模态栈内 Esc 由 useModalLayer（栈顶）处理，壳层不重复关闭底层抽屉。
        if (hasOpenModal()) return;
        const s = useV4Store.getState();
        if (s.drawer) s.set({ drawer: null });
        // v19：命令面板输入框自己处理 Esc（有输入先清空、无输入再关），全局处理器不抢先关闭。
        else if (s.paletteOpen && (event.target as HTMLElement | null)?.id !== "palette-input") s.set({ paletteOpen: false });
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // v20：路由切换（键盘走查 / 点导航）后把焦点移入主内容区，读屏与 Tab 顺序从新页面开始。
  // v21：.main 是持久 DOM，切换目的地时把滚动位置复位到顶部，避免新页面停在上一页的半截位置。
  const mainRef = useRef<HTMLElement>(null);
  const firstRouteRef = useRef(true);
  useEffect(() => {
    if (mainRef.current) mainRef.current.scrollTop = 0;
    if (firstRouteRef.current) {
      firstRouteRef.current = false;
      return;
    }
    mainRef.current?.focus({ preventScroll: true });
  }, [dest]);

  /* 账号徽标（原型 v8+ badgeFor）：只统计已打开的 Agent 插件分区里的异常账号 → 「N 异常」warn */
  const enabledAccountScopes = useMemo(() => {
    const scopes = new Set<string>();
    for (const p of AGENT_PLUGINS) {
      if (agentEnabled[p.id] === false) continue;
      for (const scope of p.accountScopes) scopes.add(scope);
    }
    return scopes;
  }, [agentEnabled]);

  const badgeFor = useMemo(() => (id: V4Dest): NavBadge => {
    if (id === "accounts") {
      const bad = accounts.accounts.filter((a) => a.tone === "bad" && enabledAccountScopes.has(a.scope)).length;
      return bad ? { text: `${bad} 异常`, tone: "warn", title: "异常或需处理" } : null;
    }
    if (id === "providers" && sideCounts.providersOff > 0) return { text: `${sideCounts.providersOff} 停用`, tone: "info", title: "已停用的供应商" };
    if (id === "agent-binding" && sideCounts.bindingsDrift > 0) return { text: `${sideCounts.bindingsDrift} 漂移`, tone: "warn", title: "有漂移待重新应用" };
    if (id === "plugins") {
      if (demo) {
        return store.pluginConsent === "pending" ? { text: "1 待授权", tone: "warn", title: "外部插件待授权" } : null;
      }
      return sideCounts.externalPending > 0 ? { text: `${sideCounts.externalPending} 待授权`, tone: "warn", title: "外部插件待授权" } : null;
    }
    if (id === "routing") {
      /* demo：原型本地 store.rules；真实模式：get_v4_policies().policies.routing.rules 里的草稿数。 */
      const drafts = demo ? store.rules.filter((r) => r.draft && !r.locked).length : sideCounts.routingDrafts;
      return drafts > 0 ? { text: `${drafts} 草稿`, tone: "info", title: "草稿规则待仿真 / 应用" } : null;
    }
    return null;
  }, [accounts.accounts, demo, enabledAccountScopes, sideCounts.bindingsDrift, sideCounts.externalPending, sideCounts.providersOff, sideCounts.routingDrafts, store.pluginConsent, store.rules]);

  function go(id: V4Dest) {
    store.set({ drawer: null, paletteOpen: false });
    navigate(`/v4/${id}`);
  }

  return (
    <V4UpdateContext.Provider value={updater}>
    <div id="v4-app" className={store.theme === "dark" ? "dark" : ""} data-v4-app="true" data-prototype-version="v4">
      <div className="app" data-prototype-version="v4">
        {/* v20：跳过导航直达主内容（键盘 / 读屏），点击时不改变 HashRouter 路由。 */}
        <a
          href="#main-content"
          className="v20-skip-link"
          data-role="skip-link"
          onClick={(event) => {
            event.preventDefault();
            mainRef.current?.focus();
          }}
        >
          跳到主要内容
        </a>
        <aside className={`sidebar ${store.sidebarCollapsed ? "collapsed" : ""}`} id="sidebar">
          <TopbarDrag className="brand" title="Buddy Switch">
            <span className="brand-mark">
              <BrandMark size={26} title="Buddy Switch" />
            </span>
            <span className="brand-copy"><b>Buddy Switch</b><i>{demo ? "演示模式 · 交互原型" : "本地 AI 账号与网关控制台"}</i></span>
            <button
              type="button"
              className="icon-btn sidebar-toggle"
              data-act="toggle-sidebar"
              title={store.sidebarCollapsed ? "展开侧栏" : "折叠侧栏"}
              aria-label={store.sidebarCollapsed ? "展开侧栏" : "折叠侧栏"}
              aria-expanded={!store.sidebarCollapsed}
              onClick={() => store.set({ sidebarCollapsed: !store.sidebarCollapsed })}
            >
              <Icon name={store.sidebarCollapsed ? "panelLeft" : "panelLeftClose"} size={15} />
            </button>
          </TopbarDrag>
          <nav className="nav" aria-label="目的地导航">
              {visibleNav.map((group) => (
                <div className="nav-group" key={group.group}>
                  <div className="nav-group-label">{group.group}</div>
                  {group.items.map((item) => {
                    const badge = badgeFor(item.id);
                    const badgeText = badge ? (typeof badge === "object" ? badge.text : String(badge)) : "";
                    const navLabel = badgeText ? `${item.label}（${badgeText}）` : item.label;
                    return (
                      <button
                        key={item.id}
                        type="button"
                        className={`nav-item ${dest === item.id ? "active" : ""}`}
                        data-act={`nav|${item.id}`}
                        data-role="nav-item"
                        title={navLabel}
                        aria-label={navLabel}
                        aria-current={dest === item.id ? "page" : undefined}
                        onClick={() => go(item.id)}
                      >
                        <span className="nav-ico"><Icon name={item.icon as never} /></span>
                        <span className="nav-label">{item.label}</span>
                        {badge ? (
                          <span
                            className={`nav-badge ${typeof badge === "object" ? badge.tone ?? "" : ""}`}
                            title={typeof badge === "object" ? badge.title : undefined}
                          >
                            {typeof badge === "object" ? badge.text : badge}
                          </span>
                        ) : null}
                      </button>
                    );
                  })}
                </div>
              ))}
            </nav>
            <div className="sidebar-foot">
              <button type="button" className="side-status" data-act="nav|gateway" title="查看网关运行时" onClick={() => go("gateway")}>
                <i className={`dot ${gwRunning ? "" : "bad"}`} />
                <span className="ss-copy">
                  <b>网关 {gwRunning ? "运行中" : "已停止"}</b>
                  <small>{gwAddr} · {store.tls.mode === "custom" ? "企业 CA" : "系统根证书"}</small>
                </span>
              </button>
              <button
                type="button"
                className={`nav-item ${dest === "settings" ? "active" : ""}`}
                data-act="nav|settings"
                title="设置"
                aria-label="设置"
                aria-current={dest === "settings" ? "page" : undefined}
                onClick={() => go("settings")}
              >
                <span className="nav-ico"><Icon name="settings" /></span>
                <span className="nav-label">设置</span>
              </button>
              <button
                type="button"
                className="nav-item sidebar-donate"
                data-act="open-donate"
                title={t("wbSettings.donate.trigger")}
                aria-label={t("wbSettings.donate.trigger")}
                onClick={() => setDonateOpen(true)}
              >
                <span className="nav-ico"><Coffee aria-hidden="true" /></span>
                <span className="nav-label">{t("wbSettings.donate.trigger")}</span>
              </button>
              <div className="ver-row">
                <i className={`dot ${appVersion ? "" : "bad"}`} />
                <span>{appVersion ? `v${appVersion}` : "版本读取中"}</span>
                <span className="grow" />
                {updater.hasUpdate ? (
                  <button
                    type="button"
                    className="ver-update"
                    data-act="open-update"
                    data-role="update-badge"
                    title={`发现新版本 v${updater.info?.latest ?? ""}，查看更新内容`}
                    aria-label={`发现新版本 v${updater.info?.latest ?? ""}，查看更新内容`}
                    onClick={updater.openDialog}
                  >
                    <ArrowUp aria-hidden="true" />
                  </button>
                ) : null}
                <span>{demo ? "演示模式" : "本地控制台"}</span>
              </div>
            </div>
          </aside>

        <div className="workspace">
          <TopbarDrag className="topbar" id="topbar" data-testid="v4-topbar">
            <div className="grow" />
            <button
              type="button"
              className="search-btn"
              data-act="open-palette"
              aria-label="打开命令面板"
              onClick={() => store.set({ paletteOpen: true })}
            >
              <Icon name="search" />
              <span className="search-label">搜索、跳转或执行动作…</span>
              <kbd>⌘K</kbd>
            </button>
            <button
              type="button"
              className={`icon-btn ${store.companion ? "on" : ""}`}
              data-act="toggle-companion"
              title="桌面悬浮窗（只读速览）"
              aria-label={store.companion ? "关闭桌面悬浮窗" : "开启桌面悬浮窗"}
              aria-pressed={store.companion}
              onClick={() => {
                const next = !store.companion;
                store.set({ companion: next });
                toast(next ? "桌面悬浮窗已开启（只读速览）" : "桌面悬浮窗已关闭");
              }}
            >
              <Icon name="monitor" />
            </button>
            <button
              type="button"
              className={`icon-btn ${store.anno ? "on" : ""}`}
              data-act="toggle-anno"
              title="显示 / 隐藏规格标注（S / WP / X 编号）"
              aria-label={store.anno ? "隐藏规格标注" : "显示规格标注"}
              aria-pressed={store.anno}
              onClick={() => store.set({ anno: !store.anno })}
            >
              <Icon name="tag" />
            </button>
            <button
              type="button"
              className="icon-btn"
              data-act="open-design-notes"
              title="v4 设计说明与功能逻辑覆盖"
              aria-label="重设计说明"
              onClick={() => store.set({ drawer: { type: "design-notes" } })}
            >
              <Icon name="bookOpen" />
            </button>
            <button
              type="button"
              className="icon-btn"
              data-act="open-help"
              title="帮助 / 快捷键"
              aria-label="帮助"
              onClick={() => store.set({ drawer: { type: "help" } })}
            >
              <Icon name="help" />
            </button>
            <button
              type="button"
              className="icon-btn"
              data-act="toggle-theme"
              title="切换明暗主题"
              aria-label="切换主题"
              onClick={() => store.set({ theme: store.theme === "dark" ? "light" : "dark" })}
            >
              <Icon name={store.theme === "dark" ? "moon" : "sun"} />
            </button>
            <WindowControls />
          </TopbarDrag>

          {store.readonly ? (
            <div className="readonly-bar" id="readonly-bar">
              <Icon name="lock" />
              <span><b>只读模式</b> · {demo ? "当前会话来自远程只读连接（局域网 + 配对码，已验证）—— 写操作已禁用，原因会逐项提示" : "本地只读预览 · 写操作已禁用（真实模式不会模拟未接入的写命令，写操作由后端命令执行）"}</span>
              <button type="button" className="btn sm" data-act="toggle-readonly" onClick={() => store.set({ readonly: false })}>
                退出只读预览
              </button>
            </div>
          ) : null}

          <main className="main" id="main-content" ref={mainRef} tabIndex={-1}>
            <div id="view" data-dest={dest} className={`view${store.readonly ? " readonly-view" : ""}`}>
              <Suspense
                fallback={
                  <div className="v4-page-loading" role="status" aria-live="polite" aria-label="页面加载中">
                    <div className="v20-skeleton" style={{ height: 18, width: 168 }} />
                    <div className="v20-skeleton" style={{ height: 34, width: "46%" }} />
                    <div className="v20-skeleton" style={{ height: 132 }} />
                    <div className="v20-skeleton" style={{ height: 132 }} />
                    <span className="v4-sr-only">加载中…</span>
                  </div>
                }
              >
                {/* v21：key={dest} 让每次切页重新挂载并触发克制的 view-in（opacity + translateY 4px）；保留 #view[data-dest] 与 ErrorBoundary/data-role 契约。 */}
                <div className="v4-page-enter" key={dest} data-role="v4-page-enter">
                  <V4AccountsContext.Provider value={accounts}>
                    <V4DestContext.Provider value={dest}>
                      {/* A1-12：整页级错误边界；resetKey=dest 使切页自动复位，避免崩溃后停在旧兜底卡。 */}
                      <ErrorBoundary resetKey={dest} dataRole="v4-page-boundary">
                        {pageBlockedByPlugin && offPagePlugin ? (
                          <PagePluginOffNotice
                            plugin={offPagePlugin}
                            onEnable={() => {
                              setPagePluginEnabled(offPagePlugin.id, true);
                              toast(`已重新打开「${offPagePlugin.name}」插件`);
                            }}
                            onOpenPlugins={() => go("plugins")}
                          />
                        ) : (
                          <PluginPage />
                        )}
                      </ErrorBoundary>
                    </V4DestContext.Provider>
                  </V4AccountsContext.Provider>
                </div>
              </Suspense>
            </div>
          </main>
        </div>

        <V4Drawers accounts={accounts.accounts} navigate={go} reload={accounts.reload} />
        <V4CommandPalette accounts={accounts.accounts} navigate={go} />
        <V4Companion accounts={accounts.accounts} gwRunning={gwRunning} navigate={go} />
        {/* 旧版打赏弹窗（收款码 + 爱发电 + Star）与升级弹窗（版本说明 → 下载 → 安装 → 重启）原样复用。 */}
        <DonateDialog open={donateOpen} onOpenChange={setDonateOpen} />
        <UpdateInstallDialog
          open={updater.dialogOpen}
          onOpenChange={updater.setDialogOpen}
          update={updater.info}
        />
      </div>
    </div>
    </V4UpdateContext.Provider>
  );
}

/** 页面插件被关闭后的深链兜底：说明状态并可原地重新打开（数据不受影响）。 */
function PagePluginOffNotice({
  plugin,
  onEnable,
  onOpenPlugins,
}: {
  plugin: PagePluginDef;
  onEnable: () => void;
  onOpenPlugins: () => void;
}) {
  return (
    <div
      className="v4-empty"
      role="status"
      data-role="page-plugin-off"
      data-plugin={plugin.id}
      style={{ padding: "42px 18px" }}
    >
      <Icon name="plug" size={22} />
      <b>「{plugin.name}」插件已关闭</b>
      <p>这个页面已作为页面插件关闭：侧栏入口已隐藏，数据与配置不受影响。重新打开即可继续使用。</p>
      <div style={{ display: "flex", gap: 8, marginTop: 6 }}>
        <button
          type="button"
          className="btn primary"
          data-act={`page-plugin-enable|${plugin.id}`}
          onClick={onEnable}
        >
          重新打开
        </button>
        <button type="button" className="btn" data-act="nav|plugins" onClick={onOpenPlugins}>
          去扩展页
        </button>
      </div>
    </div>
  );
}

export default function V4App() {
  // P6 `preloadOnIdle`：首屏渲染后的空闲时段预取两个最常去的页面 chunk（失败静默）。
  // 页面 chunk 已按路由拆分，预取只影响导航速度，不改变首屏必须加载的内容。
  useEffect(() => {
    const prefetch = () => {
      preloadRoute("accounts");
      preloadRoute("gateway");
    };
    const idleWindow = window as Window & {
      requestIdleCallback?: (callback: () => void, options?: { timeout: number }) => number;
      cancelIdleCallback?: (handle: number) => void;
    };
    if (typeof idleWindow.requestIdleCallback === "function") {
      const handle = idleWindow.requestIdleCallback(prefetch, { timeout: 3000 });
      return () => idleWindow.cancelIdleCallback?.(handle);
    }
    const timer = window.setTimeout(prefetch, 1500);
    return () => window.clearTimeout(timer);
  }, []);

  return (
    <Routes>
      <Route index element={<Navigate to="/v4/overview" replace />} />
      <Route path=":dest" element={<V4Shell />} />
      <Route path="*" element={<Navigate to="/v4/overview" replace />} />
    </Routes>
  );
}
