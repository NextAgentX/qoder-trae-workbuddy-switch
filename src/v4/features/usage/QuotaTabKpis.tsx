// Tab 头部 KPI 条（按 tab 归属，不再有跨账本的页级 KPI 条）。
// 每张卡固定带：账本小签 + 单位 + 截至时间（有后端时间才写）；视图模型见 ./quota-tab-kpi。

import { StatTile } from "../shared/StatTile";
import type { TabKpiItem } from "./quota-tab-kpi";

export function QuotaTabKpis({
  items,
  loading = false,
  scope,
}: {
  items: TabKpiItem[];
  loading?: boolean;
  /** tab 标识（quota / cost），写到 data-scope 便于测试与样式区分。 */
  scope: string;
}) {
  return (
    <div className={`kpi-strip qkpi-strip qkpi-${items.length}`} data-role="quota-tab-kpis" data-scope={scope}>
      {items.map((item) => (
        <StatTile
          key={item.key}
          dataKpi={item.key}
          dataRole="quota-tab-kpi"
          label={
            <span className="qkpi-label">
              <span className="qkpi-ledger" data-ledger={item.ledgerId ?? ""}>
                {item.ledger}
              </span>
              {item.label}
            </span>
          }
          value={
            <span className="qkpi-value">
              {loading ? "…" : item.value}
              {item.unit && !loading ? <span className="qkpi-unit">{item.unit}</span> : null}
            </span>
          }
          sub={
            <span className="qkpi-sub">
              {item.sub}
              {item.asOf ? <span className="qkpi-asof"> · {item.asOf}</span> : null}
            </span>
          }
        />
      ))}
    </div>
  );
}