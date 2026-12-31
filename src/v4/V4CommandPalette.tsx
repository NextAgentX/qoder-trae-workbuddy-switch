import { useShallow } from "zustand/react/shallow";
import { useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import { hasOpenModal, Icon, type IconName } from "./ui";
import { NAV, useV4Store, type V4Dest } from "./store";
import {
  filterNavByPagePlugins,
  isPagePluginDestEnabled,
} from "./features/plugins/page-plugins";
import { usePagePluginStore } from "./features/plugins/usePagePluginStore";
import type { V4Account } from "./useAccountsData";
import { useNavLanguage, useSidebar } from "./features/shell/navigation";

interface Entry {
  group: string;
  title: string;
  sub: string;
  icon: IconName;
  run: () => void;
  /** 目标页面若由页面插件控制，关闭该插件后对应条目一并隐藏。 */
  dest?: V4Dest;
}

export function V4CommandPalette({ accounts, navigate }: { accounts: V4Account[]; navigate: (dest: V4Dest) => void }) {
  const open = useV4Store((s) => s.paletteOpen);
  const set = useV4Store((s) => s.set);
  const pagePluginEnabled = usePagePluginStore((s) => s.enabled);
  const store = useV4Store(useShallow((s) => ({ companion: s.companion, readonly: s.readonly, set: s.set, theme: s.theme, v4Tabs: s.v4Tabs })));
  const { toggle } = useSidebar();
  const { en, label, group: groupLabel } = useNavLanguage();
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const prevFocusRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (open) {
      // v20：任意抽屉 / 模态打开时禁止命令面板叠开（防止焦点逃逸与双层遮罩）。
      if (hasOpenModal()) {
        set({ paletteOpen: false });
        return;
      }
      prevFocusRef.current = document.activeElement as HTMLElement | null;
      setQuery("");
      setActiveIndex(0);
      document.body.classList.add("v4-palette-open");
      const timer = window.setTimeout(() => inputRef.current?.focus(), 0);
      return () => {
        window.clearTimeout(timer);
        document.body.classList.remove("v4-palette-open");
      };
    }
    // 关闭后把焦点还原到打开前的元素（A1-20）；若动作已打开抽屉 / 嵌套模态 / 新页面，让抽屉自己接管焦点（v19/v20）。
    if (!useV4Store.getState().drawer && !hasOpenModal()) prevFocusRef.current?.focus?.();
    prevFocusRef.current = null;
  }, [open, set]);

  const entries = useMemo<Entry[]>(() => {
    const pages: Entry[] = filterNavByPagePlugins(NAV, pagePluginEnabled).flatMap((group) =>
      group.items.map((item) => ({
        group: en ? "Pages" : "页面",
        title: `${en ? "Go to " : "跳转到"}${label(item)}`,
        sub: groupLabel(group.group),
        icon: item.icon as IconName,
        run: () => navigate(item.id),
        dest: item.id,
      })),
    );
    pages.push({ group: en ? "Pages" : "页面", title: en ? "Go to Settings" : "跳转到设置", sub: en ? "System" : "系统", icon: "settings", run: () => navigate("settings") });
    const demo = api.isDemoMode();
    const demoActions: Entry[] = [
      { group: "动作", title: "前往路由 What-if 仿真", sub: "WP-C · X3", icon: "play", run: () => { store.set({ routeTab: "sim" }); navigate("routing"); } },
      { group: "动作", title: "新建自动化规则", sub: "X7", icon: "plus", run: () => { store.set({ v4Tabs: { ...store.v4Tabs, automation: "gen:rules" }, drawer: { type: "auto-new" } }); navigate("automation"); } },
      { group: "动作", title: "审阅 feishu-bridge 能力授权", sub: "WP-I", icon: "plug", run: () => { store.set({ drawer: { type: "consent" } }); navigate("plugins"); } },
      { group: "动作", title: "配置企业 CA（上游 TLS）…", sub: "WS-28 · WP-E", icon: "shield", run: () => { store.set({ gwSub: "overview", drawer: { type: "tls" } }); navigate("gateway"); } },
      { group: "动作", title: "配置 E2EE 同步…", sub: "X9", icon: "shield", run: () => { store.set({ v4Tabs: { ...store.v4Tabs, trust: "gen:sync" }, drawer: { type: "sync-config" } }); navigate("trust"); } },
      { group: "动作", title: "复制 Claude Code 终端续跑命令", sub: "X2 · WS-26", icon: "terminal", dest: "sessions", run: async () => {
        try {
          await navigator.clipboard.writeText("claude --resume");
          toast(en ? "Copied: claude --resume" : "已复制终端续跑命令：claude --resume");
        } catch { toast(en ? "Copy failed: claude --resume" : "复制失败：claude --resume"); }
      } },
      // 本地只读预览开关仅演示模式提供；真实模式的写操作由后端命令与 [data-write] 拦截共同约束（A1-01）。
      { group: "动作", title: "开启 / 退出只读预览", sub: "X9 · 演示", icon: "lock", run: () => { const next = !store.readonly; store.set({ readonly: next }); toast(next ? "已开启只读预览" : "已退出只读预览"); } },
    ];
    const realActions: Entry[] = [
      { group: "动作", title: "查看路由观测与决策", sub: "真实 route_metrics", icon: "route", run: () => navigate("routing") },
      { group: "动作", title: "打开真实 MCP 中心", sub: "配置与接入", icon: "settings2", run: () => { store.set({ v4Tabs: { ...store.v4Tabs, config: "gen:library" } }); navigate("config"); } },
      { group: "动作", title: "前往脱敏诊断包", sub: "隐私与安全", icon: "shield", run: () => { store.set({ v4Tabs: { ...store.v4Tabs, trust: "gen:diag" } }); navigate("trust"); } },
    ];
    const commonActions: Entry[] = [
      { group: "动作", title: "打开项目配置（.buddy/profile.json）", sub: "配置与接入", icon: "settings2", run: () => { store.set({ v4Tabs: { ...store.v4Tabs, config: "gen:project" } }); navigate("config"); } },
      { group: "动作", title: "查看 Agent / 配置 / 扩展边界说明", sub: "帮助", icon: "shield", run: () => store.set({ drawer: { type: "axes" } }) },
      { group: "动作", title: "切换主题（深色 / 浅色）", sub: "外观", icon: "settings", run: () => store.set({ theme: store.theme === "dark" ? "light" : "dark" }) },
      { group: "动作", title: "开关桌面悬浮窗", sub: "外观", icon: "monitor", run: () => { const next = !store.companion; store.set({ companion: next }); toast(next ? "桌面悬浮窗已开启" : "桌面悬浮窗已关闭"); } },
      { group: "动作", title: "折叠 / 展开侧栏", sub: "外观", icon: "panelLeft", run: toggle },
      { group: "动作", title: "添加供应商（API Key / OAuth / 本机模型）", sub: "连接 › 供应商", icon: "providers", run: () => { useV4Store.getState().set({ pendingAction: "provider-add" }); navigate("providers"); } },
      { group: "动作", title: "前往绑定校验", sub: "连接 › Agent", icon: "agent-binding", dest: "agent-binding", run: () => navigate("agent-binding") },
      { group: "动作", title: "登录 / 添加账号…", sub: "账号", icon: "user", run: () => { store.set({ drawer: { type: "add-account" } }); navigate("accounts"); } },
      { group: "动作", title: "查看 v4 设计说明", sub: "设计", icon: "file", run: () => store.set({ drawer: { type: "design-notes" } }) },
    ];
    const actions: Entry[] = [...(demo ? demoActions : realActions), ...commonActions];
    const accountEntries: Entry[] = accounts.map((account) => ({
      group: en ? "Accounts" : "账号",
      title: account.name,
      sub: account.state,
      icon: "user",
      run: () => { store.set({ drawer: { type: "account", payload: account.ref } }); navigate("accounts"); },
    }));
    // 页面插件（「会话」「Agent 绑定」）关闭后：对应页面项与跳转动作一并隐藏。
    const localized = en ? actions.map((item) => ({ ...item, group: "Actions", title: english[item.title] ?? item.title, sub: english[item.sub] ?? item.sub })) : actions;
    return [...pages, ...localized, ...accountEntries].filter(
      (entry) => !entry.dest || isPagePluginDestEnabled(entry.dest, pagePluginEnabled),
    );
  }, [accounts, navigate, store, pagePluginEnabled, en, label, groupLabel, toggle]);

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

  // 高亮项滚动到可见区域（键盘 ↑↓ 移动时保持选中项在列表内，不改变外层页面滚动）。
  useEffect(() => {
    const el = listRef.current?.querySelector<HTMLElement>(`[data-pal-index="${activeIndex}"]`);
    el?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [activeIndex]);

  if (!open) return null;
  let palIdx = -1;

  return (
    <div className="overlay palette-overlay" data-role="palette">
      <div className="palette-backdrop" onClick={() => set({ paletteOpen: false })} />
      <div
        className="palette"
        role="dialog"
        aria-modal="true"
        aria-label={en ? "Command palette" : "命令面板"}
        data-role="palette-dialog"
        onKeyDown={(e) => {
          // v20：Tab 在面板内循环（输入框 → 可选结果 / 清空按钮），不落到被遮罩的背景。
          if (e.key !== "Tab") return;
          const root = e.currentTarget as HTMLElement;
          const items = Array.from(
            root.querySelectorAll<HTMLElement>('button:not([disabled]), input:not([disabled]), [href], [tabindex]:not([tabindex="-1"])'),
          ).filter((el) => el.getClientRects().length > 0 || el === document.activeElement);
          if (items.length === 0) return;
          const first = items[0];
          const last = items[items.length - 1];
          if (e.shiftKey && (document.activeElement === first || !root.contains(document.activeElement))) {
            e.preventDefault();
            last.focus();
          } else if (!e.shiftKey && document.activeElement === last) {
            e.preventDefault();
            first.focus();
          }
        }}
      >
        <div className="palette-input">
          <Icon name="search" />
          <input
            id="palette-input"
            ref={inputRef}
            type="text"
            aria-label={en ? "Search commands" : "搜索命令"}
            placeholder={en ? "Search pages, actions or accounts…" : "搜索页面、动作、账号或项目…"}
            autoComplete="off"
            role="combobox"
            aria-expanded="true"
            aria-autocomplete="list"
            aria-controls="palette-list"
            aria-activedescendant={filtered[activeIndex] ? `pal-opt-${activeIndex}` : undefined}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing) return;
              if (e.key === "ArrowDown") {
                e.preventDefault();
                setActiveIndex((i) => Math.max(0, Math.min(filtered.length - 1, i + 1)));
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
                // v19：有输入时先清空搜索（保留面板），无输入再关闭；并阻止冒泡到全局 Esc 处理器。
                e.stopPropagation();
                if (query.length > 0) {
                  setQuery("");
                  setActiveIndex(0);
                } else {
                  set({ paletteOpen: false });
                }
              }
            }}
          />
          <kbd>ESC</kbd>
        </div>
        <div className="palette-list" id="palette-list" ref={listRef} role="listbox" aria-label={en ? "Commands" : "命令结果"}>
          {groups.length === 0 ? (
            <div className="pal-empty" data-role="palette-empty">
              <span>{en ? `No results for “${query}”` : `没有匹配「${query}」的页面或动作`}</span>
              <button
                type="button"
                className="btn sm"
                data-role="palette-clear"
                onClick={() => {
                  setQuery("");
                  setActiveIndex(0);
                  inputRef.current?.focus();
                }}
              >
                {en ? "Clear search" : "清空搜索"}
              </button>
            </div>
          ) : null}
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
        <div className="palette-foot" data-role="palette-foot">
          {/* v20 B7：唯一结果计数 live 区域（atomic 完整短语，不抢焦点）；空态 palette-empty 为静态视觉文案，不重复播报。 */}
          <span data-role="palette-count" aria-live="polite" aria-atomic="true">
            {en ? `${filtered.length} results` : filtered.length > 0 ? `找到 ${filtered.length} 条结果` : "没有匹配结果"}
          </span>
          <span className="grow" />
          <span className="pal-key-hint">{en ? "↑↓ Select · Enter Run · Esc Close" : "↑↓ 选择 · Enter 运行 · Esc 关闭"}</span>
        </div>
      </div>
    </div>
  );
}

const english: Record<string, string> = {
  "前往路由 What-if 仿真": "Open routing simulation",
  新建自动化规则: "New automation rule", "审阅 feishu-bridge 能力授权": "Review feishu-bridge permissions",
  "配置企业 CA（上游 TLS）…": "Configure enterprise CA…", "配置 E2EE 同步…": "Configure E2EE sync…",
  "复制 Claude Code 终端续跑命令": "Copy Claude Code resume command", "开启 / 退出只读预览": "Toggle read-only preview",
  "X9 · 演示": "X9 · Demo", 查看路由观测与决策: "View routing decisions", "真实 route_metrics": "Route metrics",
  "打开真实 MCP 中心": "Open MCP center", 配置与接入: "Configuration", 前往脱敏诊断包: "Go to diagnostics", 隐私与安全: "Privacy & security",
  "打开项目配置（.buddy/profile.json）": "Open project configuration (.buddy/profile.json)",
  "查看 Agent / 配置 / 扩展边界说明": "View agent, configuration and extension help", 帮助: "Help",
  "切换主题（深色 / 浅色）": "Toggle theme", 外观: "Appearance", 开关桌面悬浮窗: "Toggle companion",
  "折叠 / 展开侧栏": "Toggle sidebar", "添加供应商（API Key / OAuth / 本机模型）": "Add provider (API key / OAuth / local model)",
  "连接 › 供应商": "Connections › Providers", 前往绑定校验: "Go to binding checks", "连接 › Agent": "Connections › Agent",
  "登录 / 添加账号…": "Sign in / add account…", 账号: "Accounts", "查看 v4 设计说明": "View design notes", 设计: "Design",
};
