// 统一来源卡（SourceCard）：服务视图（平台 / 授权 / 2API / 外部）与授权中心视图、供应商订阅卡同组件。
// 设计依据：docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §5.10 / §7.4 / DP-5。
import type { ReactNode } from "react";

export interface SourceCardProps {
  /** 卡片标题（Agent 名 / 供应商名）。 */
  title: ReactNode;
  /** 标题下副标题（类型 · id / 登录方式等）。 */
  subtitle?: ReactNode;
  /** 左上角方块缩写（如 WB / CX）与底色。 */
  tile?: { text: string; color?: string };
  /** 标题右侧的角标（如授权中心顺序号、kind 徽标）。 */
  corner?: ReactNode;
  /** 标题行下的能力 / 备注 chips。 */
  chips?: ReactNode;
  /** 卡片主体（AccountRow 列表等）。 */
  children?: ReactNode;
  /** 主体为空时的占位文案。 */
  emptyText?: ReactNode;
  /** 卡片底部动作与说明。 */
  footer?: ReactNode;
  /** 高亮（被筛中 / 固定）。 */
  active?: boolean;
  /** `source-card`（服务视图）或 `auth-card`（授权中心视图）。 */
  kind?: "source-card" | "auth-card";
  /** 来源类型（5 种 kind：provider / platform / subscription / external / upstream），渲染为 data-source-kind。 */
  sourceKind?: "provider" | "platform" | "subscription" | "external" | "upstream";
  /** Agent / 供应商标识。 */
  agentId?: string;
  className?: string;
}

export function SourceCard({
  title,
  subtitle,
  tile,
  corner,
  chips,
  children,
  emptyText,
  footer,
  active = false,
  kind = "source-card",
  sourceKind,
  agentId,
  className = "",
}: SourceCardProps) {
  return (
    <article
      className={`ac-card${active ? " is-active" : ""} ${className}`.trim()}
      data-role={kind}
      data-source-kind={sourceKind}
      data-agent={agentId}
      style={{
        display: "flex",
        flexDirection: "column",
        gap: 10,
        padding: 14,
        borderRadius: "var(--radius)",
        border: `1px solid ${active ? "var(--primary)" : "var(--border)"}`,
        background: "var(--card)",
        minWidth: 0,
      }}
    >
      <header style={{ display: "flex", alignItems: "center", gap: 10, minWidth: 0 }}>
        {tile ? (
          <span
            className="ac-tile"
            aria-hidden="true"
            style={{
              width: 34,
              height: 34,
              borderRadius: 9,
              flex: "none",
              display: "grid",
              placeItems: "center",
              fontWeight: 700,
              fontSize: 12,
              letterSpacing: ".02em",
              background: `color-mix(in oklch, ${tile.color ?? "var(--accent)"} 22%, var(--card-2))`,
              color: tile.color ?? "var(--foreground)",
              border: `1px solid color-mix(in oklch, ${tile.color ?? "var(--border)"} 36%, transparent)`,
            }}
          >
            {tile.text}
          </span>
        ) : null}
        <div style={{ display: "grid", gap: 1, minWidth: 0, flex: 1 }}>
          <b className="ac-card-title" style={{ fontSize: 13.5, fontWeight: 650, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
            {title}
          </b>
          {subtitle ? (
            <span className="tiny ac-card-sub" style={{ color: "var(--muted-fg)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
              {subtitle}
            </span>
          ) : null}
        </div>
        {corner ? <div className="ac-card-corner" style={{ flex: "none" }}>{corner}</div> : null}
      </header>

      {chips ? (
        <div className="ac-card-chips" style={{ display: "flex", flexWrap: "wrap", gap: 4 }}>
          {chips}
        </div>
      ) : null}

      <div className="ac-card-body" style={{ display: "grid", gap: 8, minWidth: 0 }}>
        {children ?? (
          <div className="ac-card-empty tiny" style={{ color: "var(--muted-fg)", padding: "6px 0" }}>
            {emptyText ?? "还没有账号"}
          </div>
        )}
      </div>

      {footer ? (
        <footer className="ac-card-foot" style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap", marginTop: "auto", paddingTop: 2 }}>
          {footer}
        </footer>
      ) : null}
    </article>
  );
}