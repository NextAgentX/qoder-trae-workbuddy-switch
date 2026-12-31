import { useEffect, useState } from "react";
import { create } from "zustand";
import { useLocale } from "@/lib/i18n";
import { useV4Store, type V4Dest } from "../../store";

const labels: Record<V4Dest, string> = {
  overview: "Overview", accounts: "Accounts", quota: "Quota", sessions: "Sessions",
  gateway: "Gateway", providers: "Providers", "agent-binding": "Agent", routing: "Routing",
  config: "Configuration", automation: "Automation", plugins: "Extensions", trust: "Privacy & security", settings: "Settings",
};
const groups: Record<string, string> = {
  工作台: "Workspace", 连接: "Connections", 配置: "Configuration", 安全与扩展: "Security & extensions",
};

export function useNavLanguage() {
  const locale = useLocale();
  const en = locale !== "zh" && locale !== "zh-TW";
  return {
    en,
    label: (item: { id: V4Dest; label: string }) => en ? labels[item.id] : item.label,
    group: (name: string) => en ? groups[name] ?? name : name,
  };
}

export function commandShortcut(platform: string) {
  return /Mac|iPhone|iPad/i.test(platform) ? "⌘K" : "Ctrl+K";
}

// Narrow and desktop layouts have independent preferences. Resizing never writes either.
const narrowKey = "v4:sidebar-narrow";
const useCompact = create(() => {
  try { return localStorage.getItem(narrowKey) !== "expanded"; } catch { return true; }
});
export function useSidebar() {
  const wideCollapsed = useV4Store((s) => s.sidebarCollapsed);
  const [narrow, setNarrow] = useState(() => window.innerWidth < 900);
  const compact = useCompact();
  useEffect(() => {
    const resize = () => setNarrow(window.innerWidth < 900);
    window.addEventListener("resize", resize);
    return () => window.removeEventListener("resize", resize);
  }, []);
  function toggle() {
    if (!narrow) return useV4Store.getState().set({ sidebarCollapsed: !wideCollapsed });
    try { localStorage.setItem(narrowKey, compact ? "expanded" : "collapsed"); } catch { /* session only */ }
    useCompact.setState(!compact);
  }
  return { collapsed: narrow ? compact : wideCollapsed, toggle };
}
