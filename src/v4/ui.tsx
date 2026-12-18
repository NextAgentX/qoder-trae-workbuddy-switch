import type { ReactNode } from "react";
import {
  Activity, AlertTriangle, ArrowDown, ArrowRight, ArrowUp, BarChart3, Bot, Check, CheckCircle2,
  ChevronDown, ChevronRight, CircleHelp, Clock, Copy, Database, Download, ExternalLink, Eye,
  FileText, Gamepad2, Gauge, GitBranch, Globe, Info, KeyRound, Layers, LayoutDashboard, Lock,
  MessageSquare, Monitor, MoreHorizontal, PanelLeftClose, PanelLeftOpen, Play, Plug, Plus,
  RefreshCw, Route, Search, Server, Settings, Settings2, Shield, ShieldCheck, Sparkles, Terminal,
  Trash2, TriangleAlert, Upload, User, Users, Wifi, X, XCircle, Zap,
} from "lucide-react";

import { cn } from "@/lib/utils";
import { PLATFORM_FILTERS, platformKeyOfScope, scopeLabelOf, type V4PlatformKey } from "./store";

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
} as const;

export type IconName = keyof typeof ICONS;

export function Icon({ name, className, size = 15 }: { name: IconName; className?: string; size?: number }) {
  const Cmp = ICONS[name] ?? CircleHelp;
  return <Cmp className={className} size={size} strokeWidth={1.8} />;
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
  return (
    <span className={cn("chip", outline && "outline")} data-platform={key}>
      {key === "external" ? <Globe size={11} /> : null}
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

export function PlatformFilterBar({
  active, onSelect, counts, role = "platform-filter", dest = "account",
}: { active: V4PlatformKey; onSelect: (k: V4PlatformKey) => void; counts?: Partial<Record<V4PlatformKey, number>>; role?: string; dest?: string }) {
  return (
    <div className="toolbar" data-role={role} style={{ marginBottom: 10 }}>
      <span className="tiny" style={{ fontWeight: 600 }}>平台</span>
      {(Object.keys(PLATFORM_FILTERS) as V4PlatformKey[]).map((k) => (
        <button
          key={k}
          type="button"
          className={cn("chip", active === k ? "info" : "outline")}
          style={{ cursor: "pointer" }}
          data-write=""
          data-act={`${dest}-platform|${k}`}
          onClick={() => onSelect(k)}
        >
          {PLATFORM_FILTERS[k].label}
          {counts && counts[k] != null ? <span className="chip-count">{counts[k]}</span> : null}
        </button>
      ))}
      <span className="grow" />
      <span className="tiny">默认聚合全部平台；切换只筛选当前页，不是全局上下文</span>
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

export function PageHead({
  title, subtitle, actions, children, eyebrow, anno,
}: { title: string; subtitle?: ReactNode; actions?: ReactNode; children?: ReactNode; eyebrow?: ReactNode; anno?: ReactNode }) {
  return (
    <div className="page-head">
      <div>
        <div className="eyebrow">{eyebrow ?? "Buddy Switch"}{anno ? <span className="anno">{anno}</span> : null}</div>
        <h1>{title}</h1>
        {subtitle ? <p>{subtitle}</p> : null}
        {children}
      </div>
      <div className="grow" />
      {actions ? <div className="page-actions">{actions}</div> : null}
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
  title, children, footer, onClose, wide, "data-role": dataRole,
}: { title: string; children: ReactNode; footer?: ReactNode; onClose: () => void; wide?: boolean; "data-role"?: string }) {
  return (
    <div className="overlay drawer-overlay" data-role={dataRole}>
      <div className="drawer-backdrop" onClick={onClose} />
      <aside className={cn("drawer", wide && "wide")} role="dialog" aria-modal="true" aria-label={title}>
        <div className="drawer-head">
          <div className="drawer-title">{title}</div>
          <button type="button" className="icon-btn" aria-label="关闭抽屉" data-act="close-drawer" onClick={onClose}>
            <Icon name="x" />
          </button>
        </div>
        <div className="drawer-body">{children}</div>
        {footer ? <div className="drawer-foot">{footer}</div> : null}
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