import { useShallow } from "zustand/react/shallow";
import { Suspense, useEffect, useMemo, useState } from "react";
import { Navigate, Route, Routes, useLocation, useNavigate } from "react-router-dom";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { listAgentBindings } from "@/lib/api/agent-bindings";
import { listPlugins } from "@/lib/api/plugins";
import { listGatewayProviders } from "@/lib/api/providers";
import { AGENT_PLUGINS } from "./features/plugins/agent-plugins";
import { useAgentPluginStore } from "./features/plugins/useAgentPluginStore";
import { useAgentPluginPersistence } from "./features/plugins/useAgentPluginPersistence";
import { useAccountsStore } from "@/stores/accounts";
import { Icon, V4DestContext } from "./ui";
import { useV4Store } from "./store";
import { ALL_DESTS, NAV, PAGES, type V4Dest } from "./route-registry";
import { useV4Accounts, V4AccountsContext } from "./useAccountsData";
import { useGatewayStore } from "@/stores/gateway";
import {
  unifiedGatewayAddress,
  unifiedGatewayPort,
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
  const accounts = useV4Accounts();
  const agentEnabled = useAgentPluginStore((s) => s.enabled);
  const unifiedGw = useUnifiedGatewayRuntime((s) => s.snapshot);
  const refreshUnifiedGw = useUnifiedGatewayRuntime((s) => s.refresh);
  const loadGateway = useGatewayStore((s) => s.loadAll);
  const appVersion = useAccountsStore((s) => s.status?.version ?? s.global.status?.version ?? "");
  const gwRunning = unifiedGw?.running ?? false;
  const gwPort = unifiedGatewayPort(unifiedGw);
  const gwAddr = unifiedGatewayAddress(unifiedGw);
  const demo = api.isDemoMode();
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

  useEffect(() => {
    document.documentElement.classList.toggle("dark", store.theme === "dark");
    document.body.classList.toggle("anno-on", store.anno);
    document.body.classList.toggle("readonly", store.readonly);
  }, [store.theme, store.anno, store.readonly]);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      const mod = event.metaKey || event.ctrlKey;
      if (!mod) return;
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
        const s = useV4Store.getState();
        if (s.drawer) s.set({ drawer: null });
        else if (s.paletteOpen) s.set({ paletteOpen: false });
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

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
    store.set({ drawer: null });
    navigate(`/v4/${id}`);
  }

  return (
    <div id="v4-app" className={store.theme === "dark" ? "dark" : ""} data-v4-app="true" data-prototype-version="v4">
      <div className="app" data-prototype-version="v4">
        <header className="topbar" id="topbar" data-testid="v4-topbar">
          <button
            type="button"
            className="icon-btn"
            data-act="toggle-sidebar"
            title="折叠 / 展开侧栏"
            aria-label="折叠侧栏"
            onClick={() => store.set({ sidebarCollapsed: !store.sidebarCollapsed })}
          >
            {store.sidebarCollapsed ? "»" : "«"}
          </button>
          <TopbarDrag>
            <span className="topbar-brand" title="Buddy Switch" aria-label="Buddy Switch">
              <BrandMark size={20} />
            </span>
            <span className="run-pill" title="网关运行状态">
              <i className={`dot ${gwRunning ? "" : "bad"}`} />
              <span>{gwRunning ? `运行中 · :${gwPort}` : "网关已停止"}</span>
            </span>
          </TopbarDrag>
          <div className="grow" />
          <button
            type="button"
            className="search-btn"
            data-act="open-palette"
            aria-label="打开命令面板"
            onClick={() => store.set({ paletteOpen: true })}
          >
            <Icon name="search" />
            <span>搜索、跳转或执行动作…</span>
            <kbd>⌘K</kbd>
          </button>
          <button
            type="button"
            className={`icon-btn ${store.companion ? "on" : ""}`}
            data-act="toggle-companion"
            title="桌面悬浮窗（只读速览）"
            aria-pressed={store.companion}
            onClick={() => {
              const next = !store.companion;
              store.set({ companion: next });
              toast(next ? "桌面悬浮窗已开启（只读速览）" : "桌面悬浮窗已关闭");
            }}
          >
            ◫
          </button>
          <button
            type="button"
            className={`icon-btn ${store.anno ? "on" : ""}`}
            data-act="toggle-anno"
            title="显示 / 隐藏规格标注（S / WP / X 编号）"
            aria-pressed={store.anno}
            onClick={() => store.set({ anno: !store.anno })}
          >
            {store.anno ? "标注·开" : "标注"}
          </button>
          <button
            type="button"
            className="icon-btn"
            data-act="open-design-notes"
            title="v4 设计说明与功能逻辑覆盖"
            aria-label="重设计说明"
            onClick={() => store.set({ drawer: { type: "design-notes" } })}
          >
            说明
          </button>
          <button
            type="button"
            className="icon-btn"
            data-act="open-help"
            title="帮助 / 快捷键"
            aria-label="帮助"
            onClick={() => store.set({ drawer: { type: "help" } })}
          >
            帮助
          </button>
          <button
            type="button"
            className="icon-btn"
            data-act="toggle-theme"
            title="切换明暗主题"
            aria-label="切换主题"
            onClick={() => store.set({ theme: store.theme === "dark" ? "light" : "dark" })}
          >
            {store.theme === "dark" ? "☾" : "☀"}
          </button>
          <WindowControls />
        </header>

        {store.readonly ? (
          <div className="readonly-bar" id="readonly-bar">
            <Icon name="lock" />
            <span><b>只读模式</b> · {demo ? "当前会话来自远程只读连接（局域网 + 配对码，已验证）—— 写操作已禁用，原因会逐项提示" : "本地只读预览 · 写操作已禁用（真实模式不会模拟未接入的写命令，写操作由后端命令执行）"}</span>
            <button type="button" className="btn sm" data-act="toggle-readonly" onClick={() => store.set({ readonly: false })}>
              退出只读预览
            </button>
          </div>
        ) : null}

        <div className="body">
          <aside className={`sidebar ${store.sidebarCollapsed ? "collapsed" : ""}`} id="sidebar">
            <div className="brand" title="Buddy Switch">
              <span className="brand-mark">
                <BrandMark size={26} title="Buddy Switch" />
              </span>
              <span className="brand-copy"><b>Buddy Switch</b><i>{demo ? "演示模式 · 交互原型" : "本地 AI 账号与网关控制台"}</i></span>
            </div>
            <nav className="nav" aria-label="目的地导航">
              {NAV.map((group) => (
                <div className="nav-group" key={group.group}>
                  <div className="nav-group-label">{group.group}</div>
                  {group.items.map((item) => {
                    const badge = badgeFor(item.id);
                    return (
                      <button
                        key={item.id}
                        type="button"
                        className={`nav-item ${dest === item.id ? "active" : ""}`}
                        data-act={`nav|${item.id}`}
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
                onClick={() => go("settings")}
              >
                <span className="nav-ico"><Icon name="settings" /></span>
                <span className="nav-label">设置</span>
              </button>
              <div className="ver-row"><i className={`dot ${appVersion ? "" : "bad"}`} /><span>{appVersion ? `v${appVersion}` : "版本读取中"}</span><span className="grow" /><span>{demo ? "演示模式" : "本地控制台"}</span></div>
            </div>
          </aside>

          <main className="main">
            <div id="view" data-dest={dest} className={`view${store.readonly ? " readonly-view" : ""}`}>
              <Suspense fallback={<div className="v4-empty">加载中…</div>}>
                <V4AccountsContext.Provider value={accounts}>
                  <V4DestContext.Provider value={dest}>
                    {/* A1-12：整页级错误边界；resetKey=dest 使切页自动复位，避免崩溃后停在旧兜底卡。 */}
                    <ErrorBoundary resetKey={dest} dataRole="v4-page-boundary">
                      <PluginPage />
                    </ErrorBoundary>
                  </V4DestContext.Provider>
                </V4AccountsContext.Provider>
              </Suspense>
            </div>
          </main>
        </div>

        <V4Drawers accounts={accounts.accounts} navigate={go} reload={accounts.reload} />
        <V4CommandPalette accounts={accounts.accounts} navigate={go} />
        <V4Companion accounts={accounts.accounts} gwRunning={gwRunning} navigate={go} />
      </div>
    </div>
  );
}

export default function V4App() {
  return (
    <Routes>
      <Route index element={<Navigate to="/v4/overview" replace />} />
      <Route path=":dest" element={<V4Shell />} />
      <Route path="*" element={<Navigate to="/v4/overview" replace />} />
    </Routes>
  );
}
