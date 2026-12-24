// 「成本」tab —— 回答「值不值」。不随 Agent 筛选变化（订阅 / 定价 / 汇率都是全局台账）。
//
// 结构：3 张 tab 头 KPI（月订阅支出 / 本月会话成本 / 最近续费）
//      → 订阅台账（SubscriptionsPanel，去掉重复的定价卡）
//      → 模型定价（单一入口：按钮打开抽屉里的 PricingConfigPanel）
//      → 汇率在订阅台账内维护（finance 基准币与汇率）。
// 对应 docs/specs/QUOTA-PAGE-REDESIGN-2026-12.md §3.4。

import { Chip, Icon } from "../../ui";
import { QuotaTabKpis } from "./QuotaTabKpis";
import { SubscriptionsPanel } from "./SubscriptionsPanel";
import type { TabKpiItem } from "./quota-tab-kpi";

export interface QuotaCostTabProps {
  kpis: TabKpiItem[];
  kpiLoading?: boolean;
  /** 单一「模型定价」入口：打开 QuotaPage 持有的抽屉（PricingConfigPanel）。 */
  onOpenPricing: () => void;
}

export function QuotaCostTab({ kpis, kpiLoading, onOpenPricing }: QuotaCostTabProps) {
  return (
    <div data-role="quota-cost-tab">
      <div className="notice" data-role="quota-cost-scope-note">
        <Icon name="info" size={14} /> 成本 tab 不随顶部 Agent 筛选变化：订阅台账、模型定价与汇率都是全局设置。
      </div>
      <QuotaTabKpis items={kpis} loading={kpiLoading} scope="cost" />
      <SubscriptionsPanel />
      <section className="card" data-role="quota-pricing-entry" style={{ marginTop: 12 }}>
        <div className="card-head">
          <h3>模型定价</h3>
          <span className="card-sub">
            自定义模型单价（USD / 百万 Token）· 覆盖内置价格表，会话用量账本按它重算成本
          </span>
          <span className="grow" />
          <Chip outline>单一入口</Chip>
          <button type="button" className="btn sm" data-role="quota-open-pricing" onClick={onOpenPricing}>
            编辑模型定价
          </button>
        </div>
        <div className="tiny">
          模型定价只在成本 tab 维护；用量 tab 的「用量设置」与用量趋势里的「配置定价」都会把你带到这里。
        </div>
      </section>
    </div>
  );
}