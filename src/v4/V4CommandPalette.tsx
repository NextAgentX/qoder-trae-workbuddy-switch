import { useShallow } from "zustand/react/shallow";
import { useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";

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
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) {
      setQuery("");
      setTimeout(() => inputRef.current?.focus(), 0);
    }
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
    const actions: Entry[] = [
      {
        group: "动作", title: "运行路由 What-if 仿真", sub: "WP-C · X3", icon: "play",
        run: () => { store.set({ routeTab: "sim" }); navigate("routing"); },
      },
      {
        group: "动作", title: "用草稿规则 night-cheap 做仿真并对比", sub: "X3", icon: "route",
        run: () => { store.set({ routeTab: "sim" }); navigate("routing"); },
      },
      {
        group: "动作", title: "打开项目配置（.buddy/profile.json）", sub: "配置与接入", icon: "settings2",
        run: () => { store.set({ v4Tabs: { ...store.v4Tabs, config: "gen:project" } }); navigate("config"); },
      },
      {
        group: "动作", title: "查看平台 / 配置 / 扩展边界说明", sub: "帮助", icon: "shield",
        run: () => store.set({ drawer: { type: "axes" } }),
      },
      {
        group: "动作", title: "开启 / 退出只读预览", sub: "X9", icon: "lock",
        run: () => {
          const next = !store.readonly;
          store.set({ readonly: next });
          toast(next ? "已开启只读预览" : "已退出只读预览");
        },
      },
      {
        group: "动作", title: "新建自动化规则", sub: "X7", icon: "plus",
        run: () => { store.set({ v4Tabs: { ...store.v4Tabs, automation: "gen:rules" }, drawer: { type: "auto-new" } }); navigate("automation"); },
      },
      {
        group: "动作", title: "审阅 feishu-bridge 能力授权", sub: "WP-I", icon: "plug",
        run: () => { store.set({ drawer: { type: "consent" } }); navigate("plugins"); },
      },
      {
        group: "动作", title: "切换主题（深色 / 浅色）", sub: "外观", icon: "settings",
        run: () => store.set({ theme: store.theme === "dark" ? "light" : "dark" }),
      },
      {
        group: "动作", title: "开关桌面悬浮窗", sub: "外观", icon: "monitor",
        run: () => {
          const next = !store.companion;
          store.set({ companion: next });
          toast(next ? "桌面悬浮窗已开启" : "桌面悬浮窗已关闭");
        },
      },
      {
        group: "动作", title: "折叠 / 展开侧栏", sub: "外观", icon: "panelLeft",
        run: () => store.set({ sidebarCollapsed: !store.sidebarCollapsed }),
      },
      {
        group: "动作", title: "添加账号…", sub: "账号", icon: "user",
        run: () => { store.set({ drawer: { type: "add-account" } }); navigate("accounts"); },
      },
      {
        group: "动作", title: "配置企业 CA（上游 TLS）…", sub: "WS-28 · WP-E", icon: "shield",
        run: () => { store.set({ gwSub: "overview", drawer: { type: "tls" } }); navigate("gateway"); },
      },
      {
        group: "动作", title: "配置 E2EE 同步…", sub: "X9", icon: "shield",
        run: () => { store.set({ v4Tabs: { ...store.v4Tabs, trust: "gen:sync" }, drawer: { type: "sync-config" } }); navigate("trust"); },
      },
      {
        group: "动作", title: "生成脱敏诊断包", sub: "X8 · 只写本地", icon: "shield",
        run: () => {
          store.set({ v4Tabs: { ...store.v4Tabs, trust: "gen:diag" } });
          store.addAudit("诊断包", "生成脱敏诊断包 · 原值 0 命中", "成功");
          navigate("trust");
          toast("诊断包已生成到本地");
        },
      },
      {
        group: "动作", title: "复制 Claude Code 终端续跑命令", sub: "X2 · WS-26", icon: "terminal",
        run: () => {
          try { void navigator.clipboard?.writeText("claude --resume").catch(() => {}); } catch { /* ignore */ }
          store.set({ sessionView: "list" });
          navigate("sessions");
          toast("已复制终端续跑命令：claude --resume");
        },
      },
      { group: "动作", title: "查看 v4 设计说明", sub: "设计", icon: "file", run: () => store.set({ drawer: { type: "design-notes" } }) },
    ];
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
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && filtered[0]) {
                set({ paletteOpen: false });
                filtered[0].run();
              }
            }}
          />
          <kbd>ESC</kbd>
        </div>
        <div className="palette-list" id="palette-list">
          {groups.length === 0 ? <div className="pal-empty">没有匹配「{query}」的页面或动作</div> : null}
          {groups.map(([group, list]) => (
            <div key={group}>
              <div className="pal-group">{group}</div>
              {list.map((entry) => {
                palIdx += 1;
                const runIndex = palIdx;
                return (
                <button
                  key={`${group}-${runIndex}-${entry.title}`}
                  type="button"
                  className="pal-item"
                  data-act={`pal-run|${runIndex}`}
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
