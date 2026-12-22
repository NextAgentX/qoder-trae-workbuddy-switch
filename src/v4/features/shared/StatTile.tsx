// A1-14 / A2-23：KPI 统计瓦片共享原语。
// 对齐原型 .kpi 结构（span 标签 / b 主值 / small 副文案），与 pages/OverviewPage.tsx、
// features/usage/QuotaKpiStrip.tsx 的既有 DOM 保持一致；供应商 summary（pv-summary，
// 使用 <em> 且带独立 data-role）结构不同，不强行套用本组件。
import type { ReactNode } from "react";

export interface StatTileProps {
  label: ReactNode;
  value: ReactNode;
  /** 副文案；为 null/undefined 时不渲染 <small>，避免空标签。 */
  sub?: ReactNode;
  /** 可选语气修饰，追加 `kpi-${tone}` class（现有 .kpi 无 tone 变体，预留）。 */
  tone?: string;
  className?: string;
  /** 透传到瓦片根节点的 data-role（一般不需要；条级 data-role 在外层 strip）。 */
  dataRole?: string;
  /** 透传到瓦片根节点的 data-kpi（QuotaKpiStrip 按 key 标记）。 */
  dataKpi?: string;
}

export function StatTile({ label, value, sub, tone, className, dataRole, dataKpi }: StatTileProps) {
  const cls = ["kpi", tone ? `kpi-${tone}` : "", className].filter(Boolean).join(" ");
  return (
    <div
      className={cls}
      data-role={dataRole}
      data-kpi={dataKpi}
    >
      <span>{label}</span>
      <b>{value}</b>
      {sub !== undefined && sub !== null ? <small>{sub}</small> : null}
    </div>
  );
}
