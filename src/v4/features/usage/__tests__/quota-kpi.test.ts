import { describe, expect, it } from "vitest";

import {
  buildQuotaKpiStrip,
  forecastAnchorView,
  formatForecastAnchorSource,
  quotaExtCalendarCopy,
  quotaExtLedgerNoticeCopy,
  quotaExtOverviewCopy,
  quotaKpiDeltaText,
  quotaKpiHasLedger,
  quotaKpiWho,
  type QuotaKpiInput,
} from "../quota-kpi";

const extDoubao = { id: "doubao", name: "豆包", features: ["api2", "checkin", "quota"] };
const clientClaude = { id: "claude", name: "Claude Code", features: ["bind", "usage"] };
const gatewayWorkbuddy = { id: "workbuddy", name: "WorkBuddy", features: ["api2", "quota", "usage"] };

function baseInput(over: Partial<QuotaKpiInput> = {}): QuotaKpiInput {
  return {
    agent: null,
    today: null,
    todayDeltaPct: null,
    monthUsed: null,
    forecast: null,
    expiring: null,
    cacheRatePct: null,
    ...over,
  };
}

const sampleForecast = {
  monthToDateUsd: "12.345678",
  dailyAvgUsd: "0.617284",
  remainingDays: 11,
  forecastUsd: "19.135802",
  basis: "本月已用 ÷ 已过天数 × 当月天数",
};

describe("quotaKpiHasLedger / quotaKpiWho（原型公式）", () => {
  it("all（null）与含 usage 的 Agent 有统一账本；独立账本型无", () => {
    expect(quotaKpiHasLedger(null)).toBe(true);
    expect(quotaKpiHasLedger(clientClaude)).toBe(true);
    expect(quotaKpiHasLedger(gatewayWorkbuddy)).toBe(true);
    expect(quotaKpiHasLedger(extDoubao)).toBe(false);
  });

  it("who：all → 全部 Agent 合计；选中 → Agent 名", () => {
    expect(quotaKpiWho(null)).toBe("全部 Agent 合计");
    expect(quotaKpiWho(extDoubao)).toBe("豆包");
  });

  it("delta 文本带正负号并取整", () => {
    expect(quotaKpiDeltaText(6.4)).toBe("+6%");
    expect(quotaKpiDeltaText(-3.6)).toBe("-4%");
    expect(quotaKpiDeltaText(0)).toBe("+0%");
  });
});

describe("buildQuotaKpiStrip · 独立账本型（豆包 / Loomy / 小浣熊）", () => {
  it("今日 / 本月 / 缓存显示 — 与原型逐字说明；临期无数据为 0 + 「<who> 无临期积分」", () => {
    const items = buildQuotaKpiStrip(baseInput({ agent: extDoubao }));
    expect(items).toHaveLength(4);
    expect(items[0]).toMatchObject({
      key: "today",
      label: "今日已用",
      value: "—",
      small: "豆包 用量在独立账本 · 见下方余额与用量",
    });
    expect(items[1]).toMatchObject({
      key: "month",
      label: "本月预估",
      value: "—",
      small: "独立账本，不进入统一预算",
    });
    expect(items[2]).toMatchObject({
      key: "expiring",
      label: "临期积分",
      value: "0",
      small: "豆包 无临期积分",
    });
    expect(items[3]).toMatchObject({
      key: "cache",
      label: "缓存命中率",
      value: "—",
      small: "独立账本不统计缓存命中",
    });
  });

  it("临期积分有真实数据时显示数值与「名称 · 平台 · 说明」", () => {
    const items = buildQuotaKpiStrip(
      baseInput({
        agent: extDoubao,
        expiring: { name: "doubao-acc", platform: "豆包国内", note: "7 天内到期", credits: 800 },
      }),
    );
    expect(items[2].value).toBe("800");
    expect(items[2].small).toBe("doubao-acc · 豆包国内 · 7 天内到期");
  });
});

describe("buildQuotaKpiStrip · 全部 / 网关 / 接入型（有统一账本）", () => {
  it("全部：今日与缓存用真实值；预测缺失时本月预估回退 — 并如实说明已用", () => {
    const items = buildQuotaKpiStrip(
      baseInput({
        agent: null,
        today: { value: 1234.5 },
        todayDeltaPct: 6.2,
        monthUsed: { value: 18900 },
        expiring: { name: "wb-cn", platform: "WorkBuddy 国内", note: "7 天内到期", credits: 320 },
        cacheRatePct: 63.4,
      }),
    );
    expect(items[0].value).toBe("1,234.5");
    expect(items[0].small).toBe("全部 Agent 合计 · 较昨日 +6%");
    expect(items[1].value).toBe("—");
    expect(items[1].small).toBe("本月已用 18,900 · 暂无预测数据");
    expect(items[2].value).toBe("320");
    expect(items[2].small).toBe("wb-cn · WorkBuddy 国内 · 7 天内到期");
    expect(items[3].value).toBe("63.4%");
    expect(items[3].small).toBe("近 7 天 · 全部 Agent 合计");
  });

  it("A3：有 forecast 时本月预估显示 $forecastUsd（原样字符串）与口径摘要", () => {
    const items = buildQuotaKpiStrip(baseInput({ agent: null, forecast: sampleForecast }));
    expect(items[1].value).toBe("$19.135802");
    expect(items[1].small).toBe(
      "12.345678 已用 · 日均 0.617284 · 剩余 11 天 · 本月已用 ÷ 已过天数 × 当月天数",
    );
  });

  it("第四轮：startDay=1（含显式账期字段）monthSmall 与 fix2 文案字节一致", () => {
    const forecast = {
      ...sampleForecast,
      billingCycleStartDay: 1,
      cycleStart: "2026-12-01",
      cycleEnd: "2026-12-31",
      cycleTotalDays: 31,
    };
    const items = buildQuotaKpiStrip(baseInput({ agent: null, forecast }));
    expect(items[1].small).toBe(
      "12.345678 已用 · 日均 0.617284 · 剩余 11 天 · 本月已用 ÷ 已过天数 × 当月天数",
    );
    expect(items[1].forecastCycle).toMatchObject({
      billingCycleStartDay: 1,
      cycleStart: "2026-12-01",
      cycleEnd: "2026-12-31",
    });
  });

  it("第四轮：startDay=15 时 monthSmall 前缀账期口径并携带 cycle 结构", () => {
    const forecast = {
      ...sampleForecast,
      billingCycleStartDay: 15,
      cycleStart: "2026-12-15",
      cycleEnd: "2027-01-14",
      cycleTotalDays: 31,
      basis: "账期已用 ÷ 账期已过天数 × 账期总天数",
    };
    const items = buildQuotaKpiStrip(baseInput({ agent: null, forecast }));
    expect(items[1].small.startsWith("账期 12-15～01-14（12-15 起） · ")).toBe(true);
    expect(items[1].small).toContain("账期已用 ÷ 账期已过天数 × 账期总天数");
    expect(items[1].forecastCycle).toEqual({
      billingCycleStartDay: 15,
      cycleStart: "2026-12-15",
      cycleEnd: "2027-01-14",
      cycleTotalDays: 31,
    });
  });

  it("第四轮：非 1 startDay 但缺 cycle 日期时回退「账期 N 日起」前缀，不造假日期", () => {
    const forecast = { ...sampleForecast, billingCycleStartDay: 15 };
    const items = buildQuotaKpiStrip(baseInput({ agent: null, forecast }));
    expect(items[1].small.startsWith("账期 15 日起 · ")).toBe(true);
    expect(items[1].forecastCycle).toBeNull();
  });

  it("第五轮：month 卡携带原始 forecast（锚点展示用）", () => {
    const forecast = { ...sampleForecast, anchorSource: "subscription" as const, subscriptionId: "sub_1" };
    const items = buildQuotaKpiStrip(baseInput({ agent: null, forecast }));
    expect(items[1].forecast?.subscriptionId).toBe("sub_1");
  });
});

describe("buildQuotaKpiStrip · 预测口径与第五轮锚点来源", () => {
  it("anchorSource=subscription 时解析订阅锚点；缺字段安全回落 billingCycleStartDay", () => {
    const sub = forecastAnchorView({
      ...sampleForecast,
      anchorSource: "subscription",
      subscriptionId: "sub_1",
      billingCycleStartDay: 15,
    });
    expect(sub).toEqual({ source: "subscription", subscriptionId: "sub_1", anchorDay: 15 });

    // 旧后端无 anchorSource
    const legacy = forecastAnchorView({ ...sampleForecast, billingCycleStartDay: 15 });
    expect(legacy).toEqual({ source: "billingCycleStartDay", subscriptionId: null, anchorDay: 15 });

    // 缺 anchorDay 不报错
    const noDay = forecastAnchorView({ ...sampleForecast, anchorSource: "subscription", subscriptionId: "sub_1" });
    expect(noDay.source).toBe("subscription");
    expect(noDay.anchorDay).toBeNull();

    expect(forecastAnchorView(null).source).toBe("billingCycleStartDay");
  });

  it("formatForecastAnchorSource：订阅名 + 每月 N 日；自然月 / 自定义起始日", () => {
    const subs = [
      { id: "sub_1", name: "DeepSeek 年付", renewDay: 15, enabled: true },
      { id: "sub_2", name: "停用订阅", renewDay: 20, enabled: false },
    ];
    const subAnchor = forecastAnchorView({
      ...sampleForecast,
      anchorSource: "subscription",
      subscriptionId: "sub_1",
      billingCycleStartDay: 15,
    });
    expect(formatForecastAnchorSource(subAnchor, subs)).toBe("锚点来源：订阅 DeepSeek 年付（每月 15 日）");

    // 订阅被删 / 列表缺失 → 回退显示 subscriptionId，不造假名称
    const missing = forecastAnchorView({
      ...sampleForecast,
      anchorSource: "subscription",
      subscriptionId: "sub_gone",
      billingCycleStartDay: 15,
    });
    expect(formatForecastAnchorSource(missing, subs)).toBe("锚点来源：订阅 sub_gone（每月 15 日）");

    const natural = forecastAnchorView({ ...sampleForecast, billingCycleStartDay: 1 });
    expect(formatForecastAnchorSource(natural, subs)).toBe("锚点来源：自然月");

    const custom = forecastAnchorView({ ...sampleForecast, billingCycleStartDay: 20 });
    expect(formatForecastAnchorSource(custom, subs)).toBe("锚点来源：自定义起始日 20 日");

    // 缺省（旧后端无 startDay）按自然月处理
    expect(formatForecastAnchorSource(forecastAnchorView(sampleForecast), subs)).toBe("锚点来源：自然月");
  });

  it("A3：预测加载中 / 失败（forecast=null 且无 monthUsed）回退 — + 「暂无预测数据」", () => {
    const items = buildQuotaKpiStrip(baseInput({ agent: null }));
    expect(items[1].value).toBe("—");
    expect(items[1].small).toBe("暂无预测数据");
  });

  it("A3：独立账本型即使带 forecast 也不进入统一预算口径", () => {
    const items = buildQuotaKpiStrip(baseInput({ agent: extDoubao, forecast: sampleForecast }));
    expect(items[1].value).toBe("—");
    expect(items[1].small).toBe("独立账本，不进入统一预算");
  });

  it("接入型 Agent 选中时 small 带 Agent 名；无数据显示 — 与诚实说明", () => {
    const items = buildQuotaKpiStrip(baseInput({ agent: clientClaude }));
    expect(items[0].value).toBe("—");
    expect(items[0].small).toBe("Claude Code · 暂无今日用量数据（可在「用量总览」同步会话日志）");
    expect(items[1].small).toBe("暂无预测数据");
    expect(items[2].value).toBe("0");
    expect(items[2].small).toBe("Claude Code 无临期积分");
    expect(items[3].value).toBe("—");
    expect(items[3].small).toBe("近 7 天 · Claude Code · 暂无 Token 统计");
  });

  it("今日有值但昨日无法计算时 delta 显示 —", () => {
    const items = buildQuotaKpiStrip(
      baseInput({ agent: gatewayWorkbuddy, today: { value: 10 }, todayDeltaPct: null }),
    );
    expect(items[0].small).toBe("WorkBuddy · 较昨日 —");
  });

  it("接入型成本用 $ 前缀（usage-stats 美元口径）", () => {
    const items = buildQuotaKpiStrip(
      baseInput({
        agent: clientClaude,
        today: { value: 3.82, prefix: "$" },
        cacheRatePct: 71,
      }),
    );
    expect(items[0].value).toBe("$3.82");
    expect(items[3].value).toBe("71.0%");
  });
});

describe("独立账本文案纯函数（逐字对齐原型）", () => {
  it("overview 提示卡（v10UsageOverview 11383–11384）", () => {
    const copy = quotaExtOverviewCopy(extDoubao, 18080);
    expect(copy.title).toBe("豆包 的用量记在独立账本");
    expect(copy.body).toContain("豆包 是账号型 Agent 插件：提供账号池与 2API（127.0.0.1:18080）");
    expect(copy.body).toContain("不进入统一 Token 账本");
    expect(copy.body).toContain("下方「豆包 · 余额与用量」卡就是它的趋势、模型、请求、密钥与积分。");
  });

  it("非 overview 顶部 notice（extNote 11591）", () => {
    const text = quotaExtLedgerNoticeCopy(extDoubao);
    expect(text).toBe(
      "豆包 的余额与用量记在独立账本：在下方「豆包 · 余额与用量」卡查看趋势 / 模型 / 请求 / 密钥 / 积分；本页的积分台账（额度日历 / 今日处方 / 质量账本 / 订阅台账）只统计有积分台账的账号池。",
    );
  });

  it("日历 tab 替换 WB 图表的如实说明", () => {
    expect(quotaExtCalendarCopy(extDoubao)).toContain("豆包 为独立账本 Agent");
    expect(quotaExtCalendarCopy(extDoubao)).toContain("下方「豆包 · 余额与用量」卡");
  });
});
