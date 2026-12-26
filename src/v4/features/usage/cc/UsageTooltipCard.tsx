// 热力图格子 / 趋势柱的悬停卡片（等价 cc-switch UsageTooltipCard）：
// 同一时间段的 Token、请求数、费用一起看；传 hitRate 时多显示一行缓存命中率。
import { Fragment } from "react";
import {
  formatHitRatePercent,
  formatMoney,
  formatTokensCompact,
  fmtInt,
  type MoneyDisplay,
} from "./logic";

export function UsageTooltipCard({
  heading,
  tokens,
  requests,
  cost,
  hitRate,
  money,
}: {
  heading: string;
  tokens: number;
  requests: number;
  /** 美元；null 表示没有可计价的数据 */
  cost: number | null;
  /** 传了才多显示一行缓存命中率（0–1）；null 表示没有输入、无从算起 */
  hitRate?: number | null;
  money: MoneyDisplay;
}) {
  const rows: Array<{ label: string; value: string }> = [
    { label: "Tokens", value: formatTokensCompact(tokens) },
    { label: "请求数", value: fmtInt(requests) },
    { label: "费用", value: cost == null ? "—" : formatMoney(cost, 2, money) },
  ];
  if (hitRate !== undefined) {
    rows.push({ label: "缓存命中率", value: hitRate == null ? "—" : formatHitRatePercent(hitRate) });
  }

  return (
    <div className="cc-tooltip-card" role="tooltip">
      <h4>{heading}</h4>
      <div className="cc-tooltip-rows">
        {rows.map((row) => (
          <Fragment key={row.label}>
            <div className="cc-tooltip-label">{row.label}</div>
            <div className="cc-tooltip-value">{row.value}</div>
          </Fragment>
        ))}
      </div>
    </div>
  );
}
