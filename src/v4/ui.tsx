import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import {
  Activity, AlertTriangle, ArrowDown, ArrowRight, ArrowUp, BarChart3, BookOpen, Bot, Cable, Check, CheckCircle2,
  ChevronDown, ChevronRight, CircleHelp, Clock, Copy, Database, Download, ExternalLink, Eye,
  FileText, Gamepad2, Gauge, GitBranch, Globe, Info, KeyRound, Layers, LayoutDashboard, Lock,
  MessageSquare, Monitor, Moon, MoreHorizontal, Package, PanelLeftClose, PanelLeftOpen, Play, Plug, Plus,
  RefreshCw, Route, Search, Server, Settings, Settings2, Shield, ShieldCheck, Sparkles, Sun, Tag, Terminal,
  Trash2, TriangleAlert, Upload, User, Users, Wifi, X, XCircle, Zap,
} from "lucide-react";

import { cn } from "@/lib/utils";
import { PAGE_HELP, type PageHelp, type PageHelpKey } from "./page-help";
import { PLATFORM_FILTERS, platformKeyOfScope, scopeLabelOf, type V4Dest, type V4PlatformKey } from "./store";
import { AgentLogo } from "./features/plugins/AgentLogo";
import { agentIdForAccountScope } from "./features/plugins/agent-inbox";
import "./features/plugins/plugins.css";

/** 当前目的地（由 V4App 壳层提供）；PageHead 不传 helpKey / help 时按当前 dest 自动挂「?」本页说明。 */
export const V4DestContext = createContext<V4Dest | null>(null);

const ICONS = {
  dashboard: LayoutDashboard, user: User, users: Users, chart: BarChart3, session: GitBranch,
  server: Server, route: Route, settings2: Settings2, bot: Bot, plug: Plug, shield: ShieldCheck,
  settings: Settings, search: Search, x: X, close: X, plus: Plus, check: Check, copy: Copy,
  refresh: RefreshCw, play: Play, file: FileText, lock: Lock, unlock: Eye, eye: Eye,
  panelLeft: PanelLeftOpen, panelLeftClose: PanelLeftClose, terminal: Terminal, key: KeyRound,
  alert: AlertTriangle, warn: TriangleAlert, info: Info, help: CircleHelp, arrowUp: ArrowUp,
  arrowDown: ArrowDown, arrowRight: ArrowRight, chevronDown: ChevronDown, chevronRight: ChevronRight,
  trash: Trash2, download: Download, upload: Upload, globe: Globe, layers: Layers,
  database: Database, zap: Zap, activity: Activity, gauge: Gauge, clock: Clock, monitor: Monitor,
  message: MessageSquare, more: MoreHorizontal, external: ExternalLink, shield2: Shield,
  checkCircle: CheckCircle2, xCircle: XCircle, gamepad: Gamepad2, sparkles: Sparkles, wifi: Wifi,
  providers: Package, "agent-binding": Cable,
  // v21：顶栏图标化（替代字符 « » ◫ ☾ ☀）与设计说明入口。
  bookOpen: BookOpen, moon: Moon, sun: Sun, tag: Tag,
} as const;

export type IconName = keyof typeof ICONS;

export function Icon({ name, className, size = 15 }: { name: IconName; className?: string; size?: number }) {
  const Cmp = ICONS[name] ?? CircleHelp;
  // v20：装饰性图标默认 aria-hidden，读屏只读按钮 aria-label / 相邻文本，不重复播报图标名。
  return <Cmp className={className} size={size} strokeWidth={1.8} aria-hidden="true" focusable="false" />;
}

/* ---------------------------------------------------------------------------
 * v20 模态层级管理：所有抽屉 / 模态（V4Drawer、PageHelpDrawer、嵌套抽屉）共用
 * 同一套能力 —— 焦点陷阱、Esc 关闭（最顶层才响应）、关闭还焦、滚动锁、
 * 背景滚动禁用、未保存修改离开确认。嵌套时只有栈顶响应键盘与焦点。
 * ------------------------------------------------------------------------- */
interface ModalEntry {
  id: symbol;
  dirtyRef: { current: boolean };
  confirmingRef: { current: boolean };
  setConfirming: (v: boolean) => void;
  onCloseRef: { current: () => void };
  nodeRef: { current: HTMLElement | null };
  confirmNodeRef: { current: HTMLElement | null };
}
const modalStack: ModalEntry[] = [];
let bodyScrollLockCount = 0;
let bodyOverflowBeforeLock = "";

/** 当前是否有任意抽屉 / 模态打开（供壳层 ⌘K / Esc 快捷键守卫使用）。
 *  含复用自旧版的 Radix Dialog（DonateDialog / UpdateInstallDialog）：它们 Portal 到 body，
 *  不经过 v4 的 modalStack，但同样是模态层，打开时不应再叠开命令面板或折叠侧栏。 */
export function hasOpenModal(): boolean {
  if (modalStack.length > 0) return true;
  if (typeof document === "undefined") return false;
  return document.querySelector('[data-slot="dialog-content"][data-state="open"]') !== null;
}

/** 当前最顶层模态的数据角色提示（调试 / 测试断言用）。 */
export function activeModalRole(): string | null {
  const top = modalStack[modalStack.length - 1];
  return top?.nodeRef.current?.getAttribute("data-role") ?? top?.nodeRef.current?.getAttribute("aria-label") ?? null;
}

function lockBodyScroll() {
  if (typeof document === "undefined") return;
  if (bodyScrollLockCount === 0) {
    bodyOverflowBeforeLock = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    document.body.classList.add("v4-modal-locked");
  }
  bodyScrollLockCount += 1;
}

function unlockBodyScroll() {
  if (typeof document === "undefined") return;
  bodyScrollLockCount = Math.max(0, bodyScrollLockCount - 1);
  if (bodyScrollLockCount === 0) {
    document.body.style.overflow = bodyOverflowBeforeLock;
    document.body.classList.remove("v4-modal-locked");
  }
}

// v20 B6：纳入真正可编辑的 contenteditable（裸值 / "true"）；显式 contenteditable="false" 不纳入，
// 带 tabindex 的元素仍由末段选择器覆盖（contenteditable 无 tabindex 时浏览器本身也可聚焦）。
const FOCUSABLE_SELECTOR =
  'button:not([disabled]):not([aria-disabled="true"]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [contenteditable]:not([contenteditable="false"]), [tabindex]:not([tabindex="-1"])';

export function visibleFocusables(root: HTMLElement | null): HTMLElement[] {
  if (!root) return [];
  const view = root.ownerDocument?.defaultView;
  return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter((el) => {
    if (el.hidden || el.closest("[hidden]")) return false;
    // 浏览器里用布局可见性（offsetParent / getClientRects）；JSDOM 无布局时退回 computed display，保证键盘陷阱单测可跑。
    if (el.offsetParent !== null || el.getClientRects().length > 0) return true;
    const style = view?.getComputedStyle(el);
    return !style || (style.display !== "none" && style.visibility !== "hidden");
  });
}

/**
 * v20 B2：Radix 顶层浮层（Popover / Select / DropdownMenu 等 Portal 内容）的 Escape 目标选择器。
 * 这些浮层通过 Portal 渲染在 drawer aside 之外，不能只查询模态节点内部；
 * 仅匹配 data-state="open"，避免命中退出动画中已关闭的残留节点。
 */
const RADIX_ESCAPE_CONTENT_SELECTOR = [
  '[data-slot="popover-content"][data-state="open"]',
  '[data-slot="select-content"][data-state="open"]',
  '[data-slot="dropdown-menu-content"][data-state="open"]',
  /* 复用自旧版的 Radix Dialog（打赏 / 升级弹窗）与抽屉叠开时，Esc 同样先关弹窗。 */
  '[data-slot="dialog-content"][data-state="open"]',
].join(",");

/**
 * 取当前文档中最上层的打开态 Radix 浮层内容：默认按 DOM 顺序取最后一个（后打开 = 更上层）；
 * 若焦点位于某个浮层内，则优先返回该浮层。只读 helper，供 useModalLayer 与单测使用。
 */
export function findTopRadixEscapeTarget(doc: Document = document): HTMLElement | null {
  if (typeof doc === "undefined") return null;
  const nodes = Array.from(doc.querySelectorAll<HTMLElement>(RADIX_ESCAPE_CONTENT_SELECTOR));
  if (nodes.length === 0) return null;
  const active = doc.activeElement;
  const focused = active ? nodes.filter((node) => node.contains(active)) : [];
  if (focused.length > 0) return focused[focused.length - 1];
  return nodes[nodes.length - 1];
}

/**
 * 模态统一行为 hook：挂载时入栈 + 锁滚动 + 聚焦，卸载时出栈 + 解锁 + 还焦。
 * dirtyRef 为真时，按 Esc / 点遮罩 / 点关闭按钮不会直接关闭，而是触发未保存确认。
 */
function useModalLayer(
  nodeRef: { current: HTMLElement | null },
  confirmNodeRef: { current: HTMLElement | null },
  onClose: () => void,
  dirty: boolean,
  initialFocus?: () => HTMLElement | null,
) {
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;
  const confirmingRef = useRef(false);
  const [confirming, setConfirmingState] = useState(false);
  const setConfirming = (v: boolean) => {
    confirmingRef.current = v;
    setConfirmingState(v);
  };
  const entryRef = useRef<ModalEntry | null>(null);
  // 确认层出现后同步把焦点放到首个动作（「继续编辑」），Tab 陷阱随之收窄到确认层内。
  useEffect(() => {
    if (confirming) visibleFocusables(confirmNodeRef.current)[0]?.focus();
  }, [confirming, confirmNodeRef]);
  if (!entryRef.current) {
    entryRef.current = {
      id: Symbol("modal"),
      dirtyRef,
      confirmingRef,
      setConfirming,
      onCloseRef,
      nodeRef,
      confirmNodeRef,
    };
  }

  // 仅在挂载 / 卸载时入栈出栈，避免 dirty 变化导致重复聚焦或滚动锁计数错乱。
  useEffect(() => {
    const entry = entryRef.current!;
    const node = nodeRef.current;
    if (!node) return;
    const prevActive = document.activeElement as HTMLElement | null;
    modalStack.push(entry);
    lockBodyScroll();
    const focusTarget = initialFocus?.() ?? node.querySelector<HTMLElement>('button[aria-label="关闭抽屉"], button[aria-label="关闭本页说明"], button[aria-label="关闭确认"]') ?? visibleFocusables(node)[0];
    // 立即聚焦一次（JSDOM / 首帧断言），下一帧在布局稳定后兜底再聚焦一次。
    focusTarget?.focus();
    const timer = window.setTimeout(() => {
      if (!node.contains(document.activeElement)) focusTarget?.focus();
    }, 0);

    function requestClose() {
      if (dirtyRef.current) {
        entry.setConfirming(true);
        window.setTimeout(() => visibleFocusables(entry.confirmNodeRef.current)[0]?.focus(), 0);
        return;
      }
      entry.onCloseRef.current();
    }

    // v20 B2：向 Radix 浮层派发合成 Escape 期间，本捕获监听会再次进入；用可重入标志放行，避免自我拦截。
    let dispatchingRadixEscape = false;
    function onKeyDown(event: KeyboardEvent) {
      if (modalStack[modalStack.length - 1] !== entry) return;
      if (event.key === "Escape") {
        // 合成事件（派发给 Radix 浮层）直接放行，让 Radix DismissableLayer 的 document 监听关闭浮层。
        if (dispatchingRadixEscape) return;
        // B2：顶层 Radix 浮层（Popover/Select/DropdownMenu 等 Portal）打开时，优先把 Escape 交给它关闭：
        // 不关闭 V4Drawer，也不在 dirty 时误弹 DiscardConfirm。浮层可能在 drawer 之外，故全局查询 document。
        const radixTarget = findTopRadixEscapeTarget();
        if (radixTarget) {
          event.preventDefault();
          event.stopPropagation();
          dispatchingRadixEscape = true;
          try {
            radixTarget.dispatchEvent(
              new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true, cancelable: true }),
            );
          } finally {
            dispatchingRadixEscape = false;
          }
          return;
        }
        event.preventDefault();
        event.stopPropagation();
        if (entry.confirmingRef.current) {
          entry.setConfirming(false);
          window.setTimeout(() => {
            (entry.nodeRef.current?.querySelector<HTMLElement>('button[aria-label="关闭抽屉"], button[aria-label="关闭本页说明"]') ?? visibleFocusables(entry.nodeRef.current)[0])?.focus();
          }, 0);
          return;
        }
        requestClose();
        return;
      }
      if (event.key !== "Tab") return;
      const root = entry.confirmingRef.current ? entry.confirmNodeRef.current : entry.nodeRef.current;
      const items = visibleFocusables(root);
      if (items.length === 0) {
        event.preventDefault();
        return;
      }
      const first = items[0];
      const last = items[items.length - 1];
      const active = document.activeElement as HTMLElement | null;
      if (event.shiftKey && (active === first || !root?.contains(active))) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && (active === last || !root?.contains(active))) {
        event.preventDefault();
        first.focus();
      }
    }
    document.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.clearTimeout(timer);
      document.removeEventListener("keydown", onKeyDown, true);
      const index = modalStack.indexOf(entry);
      if (index >= 0) modalStack.splice(index, 1);
      unlockBodyScroll();
      if (prevActive && prevActive.isConnected) prevActive.focus?.();
    };
  }, []);

  return { confirming, setConfirming, requestClose: () => {
    if (dirtyRef.current) {
      setConfirming(true);
      window.setTimeout(() => visibleFocusables(confirmNodeRef.current)[0]?.focus(), 0);
    } else onCloseRef.current();
  } };
}

/** 统一的「未保存修改」离开确认层（V4Drawer / PageHelpDrawer 共用）。 */
function DiscardConfirm({ title, onStay, onDiscard, nodeRef }: { title: string; onStay: () => void; onDiscard: () => void; nodeRef: { current: HTMLElement | null } }) {
  return (
    <div className="v20-discard-layer" data-role="discard-confirm-layer">
      <div
        ref={(el) => { nodeRef.current = el; }}
        className="v20-discard-confirm"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby="v20-discard-title"
        aria-describedby="v20-discard-desc"
        data-role="discard-confirm"
      >
        <div className="v20-discard-icon" aria-hidden="true"><Icon name="warn" size={18} /></div>
        <div className="v20-discard-copy">
          <h3 id="v20-discard-title">放弃未保存的修改？</h3>
          <p id="v20-discard-desc">「{title}」里还有尚未保存的内容，离开后这些修改会丢失。</p>
        </div>
        <div className="v20-discard-actions">
          <button type="button" className="btn" data-role="discard-stay" onClick={onStay}>继续编辑</button>
          <button type="button" className="btn danger" data-role="discard-confirm-btn" onClick={onDiscard}>放弃修改</button>
        </div>
      </div>
    </div>
  );
}

export function Chip({
  children, tone = "", outline = false, className, ok, warn, bad, info,
}: { children: ReactNode; tone?: "ok" | "warn" | "bad" | "info" | ""; outline?: boolean; className?: string; ok?: boolean; warn?: boolean; bad?: boolean; info?: boolean }) {
  const resolved = tone || (ok ? "ok" : warn ? "warn" : bad ? "bad" : info ? "info" : "");
  return <span className={cn("chip", resolved, outline && "outline", className)}>{children}</span>;
}

export function PlatformChip({ scope, outline = true, short = false }: { scope: string; outline?: boolean; short?: boolean }) {
  const key = platformKeyOfScope(scope);
  const label = short
    ? PLATFORM_FILTERS[key].label
    : scopeLabelOf(scope);
  /* 所有平台都是 Agent：能映射到 Agent 就只显示官方 logo，名称 / 区域放悬停 title 与 aria-label。 */
  const agentId = agentIdForAccountScope(scope);
  if (agentId) {
    return (
      <span className="agent-chip" data-platform={key}>
        <AgentLogo id={agentId} size={short ? "log" : "bar"} title={label} />
      </span>
    );
  }
  return (
    <span className={cn("chip", outline && "outline")} data-platform={key}>
      {label}
    </span>
  );
}

export function Toggle({
  checked, onChange, label, disabled, "data-act": dataAct,
}: { checked: boolean; onChange: (v: boolean) => void; label?: string; disabled?: boolean; "data-act"?: string }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      data-write={dataAct ? "" : undefined}
      data-act={dataAct}
      className={cn("switch", checked && "on")}
      onClick={(e) => { e.stopPropagation(); if (!disabled) onChange(!checked); }}
    />
  );
}

const PLATFORM_FILTER_AGENT: Record<Exclude<V4PlatformKey, "all" | "external">, string> = {
  workbuddy: "workbuddy",
  trae: "trae",
  qoder: "qoder",
};
const EXTERNAL_FILTER_AGENTS = ["doubao", "loomy", "raccoon"] as const;

export function PlatformFilterBar({
  active, onSelect, counts, role = "platform-filter", dest = "account",
}: { active: V4PlatformKey; onSelect: (k: V4PlatformKey) => void; counts?: Partial<Record<V4PlatformKey, number>>; role?: string; dest?: string }) {
  return (
    <div className="toolbar" data-role={role} style={{ marginBottom: 10 }}>
      <span className="tiny" style={{ fontWeight: 600 }}>Agent</span>
      {(Object.keys(PLATFORM_FILTERS) as V4PlatformKey[]).map((k) => {
        const label = PLATFORM_FILTERS[k].label;
        const n = counts?.[k];
        const tip = n != null ? `${label} · ${n}` : label;
        const on = active === k;
        return (
          <button
            key={k}
            type="button"
            className={cn("agp-chip", k === "all" ? "agp-chip-all" : "agp-chip-logo", on && "on")}
            data-write=""
            data-act={`${dest}-platform|${k}`}
            aria-pressed={on}
            aria-label={tip}
            title={tip}
            onClick={() => onSelect(k)}
          >
            {k === "all" ? (
              <>
                <span>全部</span>
                {n != null ? <i className="agp-chip-n">{n}</i> : null}
              </>
            ) : k === "external" ? (
              <span className="agent-chip-stack" aria-hidden="true">
                {EXTERNAL_FILTER_AGENTS.map((id) => <AgentLogo key={id} id={id} size="log" />)}
              </span>
            ) : (
              <AgentLogo id={PLATFORM_FILTER_AGENT[k]} size="bar" />
            )}
          </button>
        );
      })}
      <span className="grow" />
      <span className="tiny">默认聚合全部 Agent；切换只筛选当前页，不是全局上下文</span>
    </div>
  );
}

export function SegTabs({
  tabs, active, onSelect, dataRole, actPrefix,
}: { tabs: { id: string; label: ReactNode; badge?: number | string }[]; active: string; onSelect: (id: string) => void; dataRole?: string; actPrefix?: string }) {
  return (
    <div className="tabs" role="tablist" data-role={dataRole} style={{ marginBottom: 12 }}>
      {tabs.map((tab) => (
        <button
          key={tab.id}
          type="button"
          role="tab"
          aria-selected={active === tab.id}
          className={cn("tab", active === tab.id && "on")}
          data-act={actPrefix ? `${actPrefix}|${tab.id}` : undefined}
          onClick={() => onSelect(tab.id)}
        >
          {tab.label}
          {tab.badge != null ? <span className="chip-count" style={{ marginLeft: 5 }}>{tab.badge}</span> : null}
        </button>
      ))}
    </div>
  );
}

/** 页头副标题上限（v7 模板：副标题 ≤ 30 字、主按钮 ≤ 1）。 */
export const PAGE_SUBTITLE_MAX = 30;

/** 本页说明抽屉（v7 UX-3 模板：标题「本页说明 · 页名」+ 导语 + 怎么用 + 边界 + 「知道了」）。 */
function PageHelpDrawer({ help, helpKey, onClose }: { help: PageHelp; helpKey?: string; onClose: () => void }) {
  const asideRef = useRef<HTMLElement>(null);
  const confirmRef = useRef<HTMLElement>(null);
  // v20：与 V4Drawer 共用 useModalLayer —— 焦点入内、Tab 循环、Esc 关闭、滚动锁、关闭还焦。
  const { confirming, setConfirming, requestClose } = useModalLayer(
    asideRef,
    confirmRef,
    onClose,
    false,
    () => asideRef.current?.querySelector<HTMLElement>('button[aria-label="关闭本页说明"]') ?? null,
  );
  return (
    <div className="overlay drawer-overlay" data-role="page-help" data-help={helpKey}>
      <div className="drawer-backdrop" onClick={requestClose} />
      <aside ref={asideRef} className="drawer" role="dialog" aria-modal="true" aria-label={`本页说明 · ${help.title}`} data-role="page-help-drawer">
        <div className="drawer-head">
          <div className="drawer-title">本页说明 · {help.title}</div>
          <button type="button" className="icon-btn" aria-label="关闭本页说明" data-act="close-drawer" onClick={requestClose}>
            <Icon name="x" />
          </button>
        </div>
        <div className="drawer-body">
          <p className="v7-confirm-lead">{help.what}</p>
          <div className="v7-confirm-impact">
            <h4>怎么用</h4>
            <ul>
              {help.how.map((line, i) => (
                <li key={i}>{line}</li>
              ))}
            </ul>
          </div>
          {help.edge?.length ? (
            <div className="v7-confirm-impact">
              <h4>边界</h4>
              <ul>
                {help.edge.map((line, i) => (
                  <li key={i}>{line}</li>
                ))}
              </ul>
            </div>
          ) : null}
        </div>
        <div className="drawer-foot">
          <button type="button" className="btn primary" data-act="close-drawer" onClick={requestClose}>
            知道了
          </button>
        </div>
        {confirming ? (
          <DiscardConfirm
            title={`本页说明 · ${help.title}`}
            nodeRef={confirmRef}
            onStay={() => setConfirming(false)}
            onDiscard={() => { setConfirming(false); onClose(); }}
          />
        ) : null}
      </aside>
    </div>
  );
}

export function PageHead({
  title, subtitle, actions, children, eyebrow, anno, helpKey, help,
}: {
  title: string; subtitle?: ReactNode; actions?: ReactNode; children?: ReactNode; eyebrow?: ReactNode; anno?: ReactNode;
  /** 本页说明的 key（dest）；不传则取 `help`。都没有时不显示「?」按钮。 */
  helpKey?: PageHelpKey;
  help?: PageHelp;
}) {
  const [helpOpen, setHelpOpen] = useState(false);
  const ctxDest = useContext(V4DestContext);
  const key = helpKey ?? ctxDest ?? undefined;
  const resolvedHelp = help ?? (key ? PAGE_HELP[key] : undefined);
  const resolvedKey = helpKey ?? (resolvedHelp && key && PAGE_HELP[key] === resolvedHelp ? key : (Object.keys(PAGE_HELP) as PageHelpKey[]).find((k) => PAGE_HELP[k] === resolvedHelp));
  if (import.meta.env.DEV && typeof subtitle === "string" && Array.from(subtitle).length > PAGE_SUBTITLE_MAX) {
    console.warn(`[v4] PageHead「${title}」副标题超过 ${PAGE_SUBTITLE_MAX} 字：${subtitle}`);
  }
  return (
    <div className="page-head v7-head">
      <div>
        <div className="eyebrow">{eyebrow ?? "Buddy Switch"}{anno ? <span className="anno">{anno}</span> : null}</div>
        <div className="v7-head-main">
          <h1>{title}</h1>
          {resolvedHelp ? (
            <button
              type="button"
              className="v7-help-btn"
              data-act="open-page-help"
              data-help={resolvedKey}
              title="本页说明"
              aria-label={`本页说明：${title}`}
              aria-expanded={helpOpen}
              onClick={() => setHelpOpen(true)}
            >
              ?
            </button>
          ) : null}
        </div>
        {subtitle ? <p>{subtitle}</p> : null}
        {children}
      </div>
      <div className="grow" />
      {actions ? <div className="page-actions">{actions}</div> : null}
      {helpOpen && resolvedHelp ? <PageHelpDrawer help={resolvedHelp} helpKey={resolvedKey} onClose={() => setHelpOpen(false)} /> : null}
    </div>
  );
}

export function SectionCard({
  title, subtitle, actions, children, className, role, "data-plugin": dataPlugin, "data-section": dataSection,
}: {
  title?: ReactNode; subtitle?: ReactNode; actions?: ReactNode; children: ReactNode; className?: string;
  role?: string; "data-plugin"?: string; "data-section"?: string;
}) {
  return (
    <section className={cn("card", className)} data-role={role} data-plugin={dataPlugin} data-section={dataSection}>
      {title ? (
        <div className="card-head">
          <h3>{title}</h3>
          {subtitle ? <span className="card-sub">{subtitle}</span> : null}
          <span className="grow" />
          {actions}
        </div>
      ) : null}
      {children}
    </section>
  );
}

export function KV({ k, children, mono }: { k: ReactNode; children: ReactNode; mono?: boolean }) {
  return (
    <div className="kv">
      <span className="k">{k}</span>
      <span className={cn("v", mono && "mono")}>{children}</span>
    </div>
  );
}

export function V4Drawer({
  title, children, footer, onClose, wide, dirty, closeDisabled, busy, "data-role": dataRole,
}: { title: string; children: ReactNode; footer?: ReactNode; onClose: () => void; wide?: boolean;
  /** true/false 显式控制是否启用「未保存修改」离开确认；不传时自动对比抽屉内表单控件相对打开时的初始值。 */
  dirty?: boolean;
  /** v20 B5：确认/删除等异步在途期间禁用头部关闭按钮（disabled + aria-disabled + aria-busy），避免点击无反应。 */
  closeDisabled?: boolean;
  /** 抽屉整体 busy 语义（aria-busy）；一般在途期间与 closeDisabled 一起传。 */
  busy?: boolean;
  "data-role"?: string }) {
  const asideRef = useRef<HTMLElement>(null);
  const confirmRef = useRef<HTMLElement>(null);

  // v20：未显式传 dirty 的抽屉自动检测表单改动（覆盖全部抽屉的统一未保存确认）；搜索框 / 文件框不计入。
  const [autoDirty, setAutoDirty] = useState(false);
  const baselineRef = useRef<string | null>(null);
  useEffect(() => {
    const node = asideRef.current;
    if (!node) return;
    const collect = () => Array.from(
      node.querySelectorAll<HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement>(
        'input:not([type="search"]):not([type="file"]):not([data-ignore-dirty]), select:not([data-ignore-dirty]), textarea:not([data-ignore-dirty])',
      ),
    ).map((el) => (el instanceof HTMLInputElement && (el.type === "checkbox" || el.type === "radio") ? String(el.checked) : el.value)).join("\u0001");
    baselineRef.current = collect();
    // 首次交互（按键 / 点击）时用当下的表单值刷新基线，避免异步预填被误判成用户改动。
    let armed = false;
    const arm = () => {
      if (armed) return;
      armed = true;
      baselineRef.current = collect();
    };
    const onEdit = () => {
      if (baselineRef.current === null) return;
      setAutoDirty(collect() !== baselineRef.current);
    };
    node.addEventListener("pointerdown", arm, true);
    node.addEventListener("keydown", arm, true);
    node.addEventListener("input", onEdit, true);
    node.addEventListener("change", onEdit, true);
    return () => {
      node.removeEventListener("pointerdown", arm, true);
      node.removeEventListener("keydown", arm, true);
      node.removeEventListener("input", onEdit, true);
      node.removeEventListener("change", onEdit, true);
    };
  }, []);
  const effectiveDirty = dirty ?? autoDirty;

  // v20：统一模态行为（焦点陷阱、栈顶响应 Esc、遮罩/关闭按钮、滚动锁、关闭还焦、未保存离开确认）。
  const { confirming, setConfirming, requestClose } = useModalLayer(
    asideRef,
    confirmRef,
    onClose,
    effectiveDirty,
    () => asideRef.current?.querySelector<HTMLElement>('button[aria-label="关闭抽屉"]') ?? null,
  );

  return (
    <div className="overlay drawer-overlay" data-role={dataRole} data-dirty={effectiveDirty ? "true" : undefined}>
      <div className="drawer-backdrop" onClick={requestClose} />
      <aside ref={asideRef} className={cn("drawer", wide && "wide")} role="dialog" aria-modal="true" aria-label={title} aria-busy={busy ? "true" : undefined} data-role={dataRole ? `${dataRole}-dialog` : "v4-drawer-dialog"}>
        <div className="drawer-head">
          <div className="drawer-title">{title}</div>
          <button
            type="button"
            className="icon-btn"
            aria-label="关闭抽屉"
            data-act="close-drawer"
            disabled={closeDisabled}
            aria-disabled={closeDisabled || undefined}
            aria-busy={busy || closeDisabled || undefined}
            onClick={requestClose}
          >
            <Icon name="x" />
          </button>
        </div>
        <div className="drawer-body">{children}</div>
        {footer ? <div className="drawer-foot">{footer}</div> : null}
        {confirming ? (
          <DiscardConfirm
            title={title}
            nodeRef={confirmRef}
            onStay={() => {
              setConfirming(false);
              window.setTimeout(() => asideRef.current?.querySelector<HTMLElement>('button[aria-label="关闭抽屉"]')?.focus(), 0);
            }}
            onDiscard={() => { setConfirming(false); onClose(); }}
          />
        ) : null}
      </aside>
    </div>
  );
}

export function EmptyState({ icon = "info", title, desc, action }: { icon?: IconName; title: string; desc?: string; action?: ReactNode }) {
  return (
    <div className="v4-empty">
      <Icon name={icon} size={24} />
      <b>{title}</b>
      {desc ? <p className="tiny">{desc}</p> : null}
      {action}
    </div>
  );
}

export function formatTimeNow(): string {
  const d = new Date();
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}