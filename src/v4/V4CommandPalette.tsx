import { useShallow } from "zustand/react/shallow";
import { useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { Icon, type IconName } from "./ui";
import { NAV, useV4Store, type V4Dest } from "./store";
import type { V4Account } from "./useAccountsData";

interface Entry {
  group: string;
  title: string;
  sub: string;
  icon: IconName;
  run: () => void;
}

export function V4CommandPalette({ accounts, navigate }: { accounts: V4Account[]; navigate: (dest: V4Dest) => void }) {
  const open = useV4Store((s) => s.paletteOpen);
  const set = useV4Store((s) => s.set);
  const store = useV4Store(useShallow((s) => ({ addAudit: s.addAudit, companion: s.companion, readonly: s.readonly, set: s.set, sidebarCollapsed: s.sidebarCollapsed, theme: s.theme, v4Tabs: s.v4Tabs })));
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const prevFocusRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (open) {
      prevFocusRef.current = document.activeElement as HTMLElement | null;
      setQuery("");
      setActiveIndex(0);
      const timer = window.setTimeout(() => inputRef.current?.focus(), 0);
      return () => window.clearTimeout(timer);
    }
    // 关闭后把焦点还原到打开前的元素（A1-20）。
    prevFocusRef.current?.focus?.();
    prevFocusRef.current = null;
  }, [open]);

  const entries = useMemo<Entry[]>(() => {
    const pages: Entry[] = NAV.flatMap((group) =>
      group.items.map((item) => ({
        group: "页面",
        title: `跳转到${item.label}`,
        sub: group.group,
        icon: item.icon as IconName,
        run: () => navigate(item.id),
      })),
    );
    pages.push({ group: "页面", title: "跳转到设置", sub: "系统", icon: "settings", run: () => navigate("settings") });
    const demo = api.isDemoMode();
    const demoActions: Entry[] = [
      { group: "动作", title: "运行路由 What-if 仿真", sub: "WP-C · X3", icon: "play", run: () => { store.set({ routeTab: "sim" }); navigate("routing"); } },
      { group: "动作", title: "用草稿规则 night-cheap 做仿真并对比", sub: "X3", icon: "route", run: () => { store.set({ routeTab: "sim" }); navigate("routing"); } },
      { group: "动作", title: "新建自动化规则", sub: "X7", icon: "plus", run: () => { store.set({ v4Tabs: { ...store.v4Tabs, automation: "gen:rules" }, drawer: { type: "auto-new" } }); navigate("automation"); } },
      { group: "动作", title: "审阅 feishu-bridge 能力授权", sub: "WP-I", icon: "plug", run: () => { store.set({ drawer: { type: "consent" } }); navigate("plugins"); } },
      { group: "动作", title: "配置企业 CA（上游 TLS）…", sub: "WS-28 · WP-E", icon: "shield", run: () => { store.set({ gwSub: "overview", drawer: { type: "tls" } }); navigate("gateway"); } },
      { group: "动作", title: "配置 E2EE 同步…", sub: "X9", icon: "shield", run: () => { store.set({ v4Tabs: { ...store.v4Tabs, trust: "gen:sync" }, drawer: { type: "sync-config" } }); navigate("trust"); } },
      { group: "动作", title: "复制 Claude Code 终端续跑命令", sub: "X2 · WS-26", icon: "terminal", run: () => { try { void navigator.clipboard?.writeText("claude --resume").catch(() => {}); } catch { /* ignore */ } store.set({ sessionView: "list" }); navigate("sessions"); toast("已复制终端续跑命令：claude --resume"); } },
      // 本地只读预览开关仅演示模式提供；真实模式的写操作由后端命令与 [data-write] 拦截共同约束（A1-01）。
      { group: "动作", title: "开启 / 退出只读预览", sub: "X9 · 演示", icon: "lock", run: () => { const next = !store.readonly; store.set({ readonly: next }); toast(next ? "已开启只读预览" : "已退出只读预览"); } },
    ];
    const realActions: Entry[] = [
      { group: "动作", title: "查看路由观测与决策", sub: "真实 route_metrics", icon: "route", run: () => navigate("routing") },
      { group: "动作", title: "打开真实 MCP 中心", sub: "配置与接入", icon: "settings2", run: () => { store.set({ v4Tabs: { ...store.v4Tabs, config: "gen:library" } }); navigate("config"); } },
      { group: "动作", title: "生成脱敏诊断包", sub: "隐私与安全", icon: "shield", run: () => { store.set({ v4Tabs: { ...store.v4Tabs, trust: "gen:diag" } }); navigate("trust"); } },
    ];
    const commonActions: Entry[] = [
      { group: "动作", title: "打开项目配置（.buddy/profile.json）", sub: "配置与接入", icon: "settings2", run: () => { store.set({ v4Tabs: { ...store.v4Tabs, config: "gen:project" } }); navigate("config"); } },
      { group: "动作", title: "查看平台 / 配置 / 扩展边界说明", sub: "帮助", icon: "shield", run: () => store.set({ drawer: { type: "axes" } }) },
      { group: "动作", title: "切换主题（深色 / 浅色）", sub: "外观", icon: "settings", run: () => store.set({ theme: store.theme === "dark" ? "light" : "dark" }) },
      { group: "动作", title: "开关桌面悬浮窗", sub: "外观", icon: "monitor", run: () => { const next = !store.companion; store.set({ companion: next }); toast(next ? "桌面悬浮窗已开启" : "桌面悬浮窗已关闭"); } },
      { group: "动作", title: "折叠 / 展开侧栏", sub: "外观", icon: "panelLeft", run: () => store.set({ sidebarCollapsed: !store.sidebarCollapsed }) },
      { group: "动作", title: "添加供应商（API Key / OAuth / 本机模型）", sub: "连接 › 供应商", icon: "providers", run: () => navigate("providers") },
      { group: "动作", title: "校验全部 Agent 绑定", sub: "连接 › Agent 绑定", icon: "agent-binding", run: () => navigate("agent-binding") },
      { group: "动作", title: "登录 / 添加账号…", sub: "账号", icon: "user", run: () => { store.set({ drawer: { type: "add-account" } }); navigate("accounts"); } },
      { group: "动作", title: "查看 v4 设计说明", sub: "设计", icon: "file", run: () => store.set({ drawer: { type: "design-notes" } }) },
    ];
    const actions: Entry[] = [...(demo ? demoActions : realActions), ...commonActions];
    const accountEntries: Entry[] = accounts.map((account) => ({
      group: "账号",
      title: account.name,
      sub: account.state,
      icon: "user",
      run: () => { store.set({ drawer: { type: "account", payload: account.ref } }); navigate("accounts"); },
    }));
    return [...pages, ...actions, ...accountEntries];
  }, [accounts, navigate, store]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return entries.filter((entry) => !q || `${entry.title} ${entry.sub} ${entry.group}`.toLowerCase().includes(q));
  }, [entries, query]);

  const groups = useMemo(() => {
    const map = new Map<string, Entry[]>();
    filtered.forEach((entry) => {
      const list = map.get(entry.group);
      if (list) list.push(entry);
      else map.set(entry.group, [entry]);
    });
    return [...map.entries()];
  }, [filtered]);

  // 查询变化时高亮回到首项；结果收缩时把索引收敛到合法范围。
  useEffect(() => { setActiveIndex(0); }, [query]);
  useEffect(() => {
    if (activeIndex > filtered.length - 1) setActiveIndex(Math.max(0, filtered.length - 1));
  }, [filtered.length, activeIndex]);

  // 高亮项滚动到可见区域。
  useEffect(() => {
    const el = listRef.current?.querySelector<HTMLElement>(`[data-pal-index="${activeIndex}"]`);
    el?.scrollIntoView({ block: "nearest" });
  }, [activeIndex]);

  if (!open) return null;
  let palIdx = -1;

  return (
    <div className="overlay palette-overlay" data-role="palette">
      <div className="palette-backdrop" onClick={() => set({ paletteOpen: false })} />
      <div className="palette" role="dialog" aria-modal="true" aria-label="命令面板">
        <div className="palette-input">
          <Icon name="search" />
          <input
            id="palette-input"
            ref={inputRef}
            type="text"
            placeholder="搜索页面、动作、账号或项目…"
            autoComplete="off"
            role="combobox"
            aria-expanded="true"
            aria-controls="palette-list"
            aria-activedescendant={filtered[activeIndex] ? `pal-opt-${activeIndex}` : undefined}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "ArrowDown") {
                e.preventDefault();
                setActiveIndex((i) => Math.min(filtered.length - 1, i + 1));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setActiveIndex((i) => Math.max(0, i - 1));
              } else if (e.key === "Enter") {
                e.preventDefault();
                const entry = filtered[activeIndex] ?? filtered[0];
                if (entry) {
                  set({ paletteOpen: false });
                  entry.run();
                }
              } else if (e.key === "Escape") {
                e.preventDefault();
                set({ paletteOpen: false });
              }
            }}
          />
          <kbd>ESC</kbd>
        </div>
        <div className="palette-list" id="palette-list" ref={listRef} role="listbox" aria-label="命令结果">
          {groups.length === 0 ? <div className="pal-empty">没有匹配「{query}」的页面或动作</div> : null}
          {groups.map(([group, list]) => (
            <div key={group}>
              <div className="pal-group">{group}</div>
              {list.map((entry) => {
                palIdx += 1;
                const runIndex = palIdx;
                const active = runIndex === activeIndex;
                return (
                <button
                  key={`${group}-${runIndex}-${entry.title}`}
                  id={`pal-opt-${runIndex}`}
                  type="button"
                  role="option"
                  aria-selected={active}
                  className={`pal-item${active ? " active" : ""}`}
                  data-act={`pal-run|${runIndex}`}
                  data-pal-index={runIndex}
                  onMouseEnter={() => setActiveIndex(runIndex)}
                  onClick={() => { set({ paletteOpen: false }); entry.run(); }}
                >
                  <span className="pal-ico"><Icon name={entry.icon} /></span>
                  <span>{entry.title}</span>
                  <small>{entry.sub}</small>
                </button>
                );
              })}
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
