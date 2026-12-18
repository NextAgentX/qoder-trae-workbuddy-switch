import { useShallow } from "zustand/react/shallow";
import { Suspense, useEffect, useMemo, type ComponentType } from "react";
import { Navigate, Route, Routes, useLocation, useNavigate } from "react-router-dom";
import { toast } from "sonner";

import { Icon } from "./ui";
import { ALL_DESTS, NAV, useV4Store, type V4Dest } from "./store";
import { useV4Accounts } from "./useAccountsData";
import { useGatewayStore } from "@/stores/gateway";
import { V4CommandPalette } from "./V4CommandPalette";
import { V4Drawers } from "./V4Drawers";
import { V4Companion } from "./V4Companion";
import { OverviewPage } from "./pages/OverviewPage";
import { AccountsPage } from "./pages/AccountsPage";
import { QuotaPage } from "./pages/QuotaPage";
import { SessionsPage } from "./pages/SessionsPage";
import { GatewayPage } from "./pages/GatewayPage";
import { RoutingPage } from "./pages/RoutingPage";
import { ConfigPage } from "./pages/ConfigPage";
import { AutomationPage } from "./pages/AutomationPage";
import { TrustPage } from "./pages/TrustPage";
import { PluginsPage } from "./pages/PluginsPage";
import { SettingsPage } from "./pages/SettingsPage";
import "./v4.css";
import "./v4-extra.css";

const PAGES: Record<V4Dest, ComponentType> = {
  overview: OverviewPage,
  accounts: AccountsPage,
  quota: QuotaPage,
  sessions: SessionsPage,
  gateway: GatewayPage,
  routing: RoutingPage,
  config: ConfigPage,
  automation: AutomationPage,
  trust: TrustPage,
  plugins: PluginsPage,
  settings: SettingsPage,
};

function destFromPath(pathname: string): V4Dest {
  const seg = pathname.replace(/^\/v4\/?/, "").split("/")[0] as V4Dest | "";
  return (ALL_DESTS as string[]).includes(seg) ? (seg as V4Dest) : "overview";
}

function V4Shell() {
  const location = useLocation();
  const navigate = useNavigate();
  const dest = destFromPath(location.pathname);
  const store = useV4Store(useShallow((s) => ({ anno: s.anno, companion: s.companion, gwType: s.gwType, pluginConsent: s.pluginConsent, readonly: s.readonly, rules: s.rules, set: s.set, sidebarCollapsed: s.sidebarCollapsed, theme: s.theme, tls: s.tls })));
  const accounts = useV4Accounts();
  const gatewayStatus = useGatewayStore((s) => s.status);
  const loadGateway = useGatewayStore((s) => s.loadAll);
  const gwRunning = gatewayStatus?.running ?? false;
  const PluginPage = PAGES[dest] ?? OverviewPage;

  useEffect(() => {
    void loadGateway();
  }, [loadGateway]);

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

  const badgeFor = useMemo(() => (id: V4Dest) => {
    if (id === "accounts") return accounts.accounts.length ? String(accounts.accounts.length) : null;
    if (id === "plugins" && store.pluginConsent === "pending") return { text: "待授权", tone: "warn" };
    if (id === "routing" && store.rules.some((r) => r.draft && !r.locked)) return { text: "草稿", tone: "info" };
    return null;
  }, [accounts.accounts.length, store.pluginConsent, store.rules]);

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
          <span className="run-pill" title="网关运行状态">
            <i className={`dot ${gwRunning ? "" : "bad"}`} />
            <span>{gwRunning ? "运行中 · :57892" : "网关已停止"}</span>
          </span>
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
            data-act="toggle-theme"
            title="切换明暗主题"
            aria-label="切换主题"
            onClick={() => store.set({ theme: store.theme === "dark" ? "light" : "dark" })}
          >
            {store.theme === "dark" ? "☾" : "☀"}
          </button>
        </header>

        {store.readonly ? (
          <div className="readonly-bar" id="readonly-bar">
            <Icon name="lock" />
            <span><b>只读模式</b> · 当前会话来自远程只读连接（局域网 + 配对码，已验证）—— 写操作已禁用，原因会逐项提示</span>
            <button type="button" className="btn sm" data-act="toggle-readonly" onClick={() => store.set({ readonly: false })}>
              退出只读预览
            </button>
          </div>
        ) : null}

        <div className="body">
          <aside className={`sidebar ${store.sidebarCollapsed ? "collapsed" : ""}`} id="sidebar">
            <div className="brand" title="Buddy Switch">
              <span className="brand-mark">BS</span>
              <span className="brand-copy"><b>Buddy Switch</b><i>功能逻辑与交互原型 · v4</i></span>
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
                        {badge ? <span className={`nav-badge ${typeof badge === "object" ? badge.tone : ""}`}>{typeof badge === "object" ? badge.text : badge}</span> : null}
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
                  <small>127.0.0.1:{store.gwType === "unified" ? "57892" : "57890"} · {store.tls.mode === "custom" ? "企业 CA" : "系统根证书"}</small>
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
              <div className="ver-row"><i className="dot" /><span>v2026.12.18</span><span className="grow" /><span>v4 · 平台插件</span></div>
            </div>
          </aside>

          <main className="main">
            <div id="view" data-dest={dest} className={`view${store.readonly ? " readonly-view" : ""}`}>
              <Suspense fallback={<div className="v4-empty">加载中…</div>}>
                <PluginPage />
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

export { useLocation };


