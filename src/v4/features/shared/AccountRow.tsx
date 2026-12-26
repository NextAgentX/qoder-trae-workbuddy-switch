// 统一账号行（AccountRow）：授权中心视图 · 平台账号池 · 网关账号池 · 供应商订阅卡共用的唯一账号行组件。
// 设计依据：docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md §5.10 / §11.3「一账号」。
import type { ReactNode } from "react";

import { Icon, type IconName } from "../../ui";

export type AccountRowTone = "ok" | "warn" | "accent" | "outline" | "danger";

export interface AccountRowBadge {
  label: string;
  tone?: AccountRowTone;
}

export interface AccountRowAction {
  key: string;
  label: string;
  icon?: IconName;
  title?: string;
  tone?: "default" | "danger";
  disabled?: boolean;
  busy?: boolean;
  onClick: () => void;
}

export interface AccountRowProps {
  id?: string;
  agentId?: string;
  /** 账号显示名（登录名 / 邮箱 / 备注）。 */
  name: string;
  /** 次要说明（套餐 / 组织 / 槽位等）。 */
  sub?: string | null;
  /** 状态徽标（默认 / 在用 / 待重登 …）；不只用颜色表达状态。 */
  badges?: AccountRowBadge[];
  /** 额度 / 容量插槽（CapacityMeter 或一行文本）。 */
  quota?: ReactNode;
  /** 行内动作按钮（设为默认 / 切换 / 删除 …）。 */
  actions?: AccountRowAction[];
  /** 状态圆点：ok = 可用，warn = 需处理（待重登），idle = 未启用。 */
  dot?: "ok" | "warn" | "idle";
  /** 行主区是否可点击（如进入账号详情）。 */
  onOpen?: () => void;
}

const DOT_COLOR: Record<NonNullable<AccountRowProps["dot"]>, string> = {
  ok: "var(--success)",
  warn: "var(--warning)",
  idle: "var(--muted-fg)",
};

export function AccountRow({
  id,
  agentId,
  name,
  sub,
  badges = [],
  quota,
  actions = [],
  dot = "idle",
  onOpen,
}: AccountRowProps) {
  return (
    <div
      className="ac-row"
      data-role="account-row"
      data-account={id}
      data-agent={agentId}
    >
      <span
        className="ac-dot"
        aria-hidden="true"
        style={{ background: DOT_COLOR[dot], width: 7, height: 7, borderRadius: 99, flex: "none" }}
      />
      <div className="ac-row-main" style={{ minWidth: 0, flex: "1 1 140px", display: "grid", gap: 2 }}>
        <div style={{ display: "flex", alignItems: "baseline", gap: 6, minWidth: 0, flexWrap: "wrap" }}>
          {onOpen ? (
            <button type="button" className="ac-row-name-btn" onClick={onOpen} title="查看账号详情">
              {name}
            </button>
          ) : (
            <b className="ac-row-name" style={{ fontWeight: 600, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
              {name}
            </b>
          )}
          {sub ? <span className="tiny ac-row-sub" style={{ color: "var(--muted-fg)" }}>{sub}</span> : null}
        </div>
        {badges.length > 0 ? (
          <div className="ac-row-badges" style={{ display: "flex", flexWrap: "wrap", gap: 4 }}>
            {badges.map((badge) => (
              <span
                key={`${badge.tone ?? "outline"}:${badge.label}`}
                className={`chip${badge.tone ? ` ${badge.tone}` : ""}`}
                data-role="account-badge"
              >
                {badge.label}
              </span>
            ))}
          </div>
        ) : null}
      </div>
      {quota ? <div className="ac-row-quota" style={{ flex: "0 1 auto" }}>{quota}</div> : null}
      {actions.length > 0 ? (
        <div className="ac-row-actions" style={{ display: "flex", gap: 4, flexWrap: "wrap", flex: "none" }}>
          {actions.map((action) => (
            <button
              key={action.key}
              type="button"
              className={`btn sm${action.tone === "danger" ? " ghost ac-act-danger" : " ghost"}`}
              data-act={action.key}
              title={action.title ?? action.label}
              disabled={action.disabled || action.busy}
              aria-busy={action.busy || undefined}
              onClick={(event) => {
                event.stopPropagation();
                action.onClick();
              }}
            >
              {action.icon ? <Icon name={action.icon} size={12} /> : null}
              {action.label}
            </button>
          ))}
        </div>
      ) : null}
    </div>
  );
}