import { describe, expect, it } from "vitest";

import type { V4SubscriptionItem } from "@/lib/api/policies";
import {
  convertToBase,
  draftFromSubscription,
  draftToSubscription,
  emptySubscriptionDraft,
  formatFxSourceLine,
  formatSubscriptionCost,
  formatSubscriptionCycle,
  formatUsageRatio,
  isValidCalendarDate,
  normalizeBillingCycle,
  parseCycleDays,
  readFinance,
  removeSubscriptionItem,
  subscriptionUsageRatio,
  subscriptionUsageRatioInBase,
  summarizeMonthlyCost,
  sumMonthlyCost,
  upsertSubscriptionItem,
  validateSubscriptionDraft,
} from "../subscriptions";

function draft(over: Partial<ReturnType<typeof emptySubscriptionDraft>> = {}) {
  return { ...emptySubscriptionDraft(), name: "DeepSeek 月付", monthlyCostText: "20", ...over };
}

function item(over: Partial<V4SubscriptionItem> = {}): V4SubscriptionItem {
  return {
    id: "sub_1",
    name: "DeepSeek 月付",
    provider: "DeepSeek",
    plan: "Pro",
    monthlyCost: 20,
    currency: "CNY",
    quotaUsd: null,
    startDate: null,
    renewDay: 15,
    note: "",
    enabled: true,
    ...over,
  };
}

describe("validateSubscriptionDraft", () => {
  it("合法最小草稿通过（name + 非负月费，续费日可空）", () => {
    expect(validateSubscriptionDraft(draft())).toBeNull();
    expect(validateSubscriptionDraft(draft({ renewDayText: "31" }))).toBeNull();
  });

  it("名称必填；月费必须是 ≥0 数字；续费日限 1–31", () => {
    expect(validateSubscriptionDraft(draft({ name: "  " }))).toContain("名称");
    expect(validateSubscriptionDraft(draft({ monthlyCostText: "" }))).toContain("月费");
    expect(validateSubscriptionDraft(draft({ monthlyCostText: "-1" }))).toContain("月费");
    expect(validateSubscriptionDraft(draft({ monthlyCostText: "abc" }))).toContain("月费");
    expect(validateSubscriptionDraft(draft({ renewDayText: "0" }))).toContain("续费日");
    expect(validateSubscriptionDraft(draft({ renewDayText: "32" }))).toContain("续费日");
    expect(validateSubscriptionDraft(draft({ renewDayText: "1.5" }))).toContain("续费日");
  });

  it("额度 USD 留空合法；非负数字才通过", () => {
    expect(validateSubscriptionDraft(draft({ quotaUsdText: "" }))).toBeNull();
    expect(validateSubscriptionDraft(draft({ quotaUsdText: "10" }))).toBeNull();
    expect(validateSubscriptionDraft(draft({ quotaUsdText: "-2" }))).toContain("额度");
  });
});

describe("draftToSubscription / draftFromSubscription", () => {
  it("新建生成 id，文本解析为数字，空续费日 / 额度落 null", () => {
    const saved = draftToSubscription(draft({ quotaUsdText: "", renewDayText: "" }));
    expect(saved.id).toMatch(/^sub_/);
    expect(saved.name).toBe("DeepSeek 月付");
    expect(saved.monthlyCost).toBe(20);
    expect(saved.quotaUsd).toBeNull();
    expect(saved.renewDay).toBeNull();
    expect(saved.currency).toBe("CNY");
    expect(saved.enabled).toBe(true);
  });

  it("编辑回填保留 id 与字段；停用状态可往返", () => {
    const existing = item({ id: "sub_9", enabled: false, quotaUsd: 30, renewDay: 20 });
    const form = draftFromSubscription(existing);
    expect(form.id).toBe("sub_9");
    expect(form.monthlyCostText).toBe("20");
    expect(form.quotaUsdText).toBe("30");
    expect(form.renewDayText).toBe("20");
    expect(form.enabled).toBe(false);
    const roundTrip = draftToSubscription(form);
    expect(roundTrip.id).toBe("sub_9");
    expect(roundTrip.enabled).toBe(false);
    expect(roundTrip.quotaUsd).toBe(30);
    expect(roundTrip.renewDay).toBe(20);
  });

  it("第五轮：billingCycle 草稿↔条目往返（yearly / monthly / 缺省空串→null）", () => {
    // yearly 保存 + 回填
    const yearlyDraft = draft({ billingCycle: "yearly" });
    const yearlySaved = draftToSubscription(yearlyDraft);
    expect(yearlySaved.billingCycle).toBe("yearly");
    expect(draftFromSubscription({ ...item(), billingCycle: "yearly" }).billingCycle).toBe("yearly");

    // monthly 往返
    const monthlySaved = draftToSubscription(draft({ billingCycle: "monthly" }));
    expect(monthlySaved.billingCycle).toBe("monthly");

    // 缺省不填 → null；校验不因空串报错
    const emptySaved = draftToSubscription(draft({ billingCycle: "" }));
    expect(emptySaved.billingCycle).toBeNull();
    expect(validateSubscriptionDraft(draft({ billingCycle: "" }))).toBeNull();

    // 非法值（旧数据 / 脏值）回填归一化为空串，保存落 null
    const dirty = draftFromSubscription(item({ billingCycle: "weekly" as never }));
    expect(dirty.billingCycle).toBe("");
    expect(draftToSubscription(dirty).billingCycle).toBeNull();
  });

  it("第六轮：quarterly / custom 四值往返；anchorDate 与 cycleDays 映射", () => {
    const quarterlySaved = draftToSubscription(draft({ billingCycle: "quarterly" }));
    expect(quarterlySaved.billingCycle).toBe("quarterly");
    expect(draftFromSubscription({ ...item(), billingCycle: "quarterly" }).billingCycle).toBe(
      "quarterly",
    );

    const customSaved = draftToSubscription(
      draft({ billingCycle: "custom", anchorDate: "2026-12-01", cycleDays: "10" }),
    );
    expect(customSaved.billingCycle).toBe("custom");
    expect(customSaved.anchorDate).toBe("2026-12-01");
    expect(customSaved.cycleDays).toBe(10);
    const customForm = draftFromSubscription(
      item({ billingCycle: "custom", anchorDate: "2026-12-01", cycleDays: 10 }),
    );
    expect(customForm.anchorDate).toBe("2026-12-01");
    expect(customForm.cycleDays).toBe("10");

    // 非 custom 时即使填了 cycleDays 也不序列化（仅 custom 生效）
    const monthlyWithDays = draftToSubscription(
      draft({ billingCycle: "monthly", cycleDays: "10" }),
    );
    expect(monthlyWithDays.cycleDays).toBeUndefined();

    // 旧数据无 anchorDate / cycleDays：草稿为空串，保存不新增空键（逐字节兼容）
    const legacyForm = draftFromSubscription(item());
    expect(legacyForm.anchorDate).toBe("");
    expect(legacyForm.cycleDays).toBe("");
    const legacySaved = draftToSubscription(legacyForm);
    expect("anchorDate" in legacySaved).toBe(false);
    expect("cycleDays" in legacySaved).toBe(false);

    // anchorDate 空串不写键；custom 缺 cycleDays 时校验拦截（见 validate 用例），此处兜底为 undefined
    const emptyAnchor = draftToSubscription(draft({ billingCycle: "monthly", anchorDate: "" }));
    expect("anchorDate" in emptyAnchor).toBe(false);
  });

  it("第六轮：非法 billingCycle 归一化；anchorDate 非法日历日 / custom 天数校验", () => {
    expect(normalizeBillingCycle("quarterly")).toBe("quarterly");
    expect(normalizeBillingCycle("custom")).toBe("custom");
    expect(normalizeBillingCycle("weekly")).toBe("");
    expect(normalizeBillingCycle(null)).toBe("");

    expect(isValidCalendarDate("2026-12-21")).toBe(true);
    expect(isValidCalendarDate("2026-02-29")).toBe(false); // 2026 非闰年
    expect(isValidCalendarDate("2026-13-01")).toBe(false);
    expect(isValidCalendarDate("2026-1-1")).toBe(false);
    expect(isValidCalendarDate("abc")).toBe(false);

    expect(parseCycleDays("10")).toBe(10);
    expect(parseCycleDays("1")).toBe(1);
    expect(parseCycleDays("366")).toBe(366);
    expect(parseCycleDays("0")).toBeNull();
    expect(parseCycleDays("367")).toBeNull();
    expect(parseCycleDays("1.5")).toBeNull();
    expect(parseCycleDays("")).toBeNull();

    // anchorDate 非法 → 校验报错
    expect(validateSubscriptionDraft(draft({ anchorDate: "2026-13-40" }))).toContain("锚点日期");
    // anchorDate 合法 → 通过
    expect(validateSubscriptionDraft(draft({ anchorDate: "2026-01-31" }))).toBeNull();
    // custom 缺天数 / 越界 → 报错；合法 → 通过
    expect(validateSubscriptionDraft(draft({ billingCycle: "custom", cycleDays: "" }))).toContain(
      "周期天数",
    );
    expect(validateSubscriptionDraft(draft({ billingCycle: "custom", cycleDays: "400" }))).toContain(
      "周期天数",
    );
    expect(
      validateSubscriptionDraft(draft({ billingCycle: "custom", cycleDays: "10" })),
    ).toBeNull();
    // 非 custom 不校验 cycleDays 文本
    expect(
      validateSubscriptionDraft(draft({ billingCycle: "monthly", cycleDays: "bad" })),
    ).toBeNull();
  });

  it("第六轮：formatSubscriptionCycle 表格周期文案", () => {
    expect(formatSubscriptionCycle({ billingCycle: "monthly" })).toBe("按月");
    expect(formatSubscriptionCycle({ billingCycle: "quarterly" })).toBe("按季");
    expect(formatSubscriptionCycle({ billingCycle: "yearly" })).toBe("按年");
    expect(formatSubscriptionCycle({ billingCycle: "custom", cycleDays: 10 })).toBe("每 10 天");
    expect(formatSubscriptionCycle({ billingCycle: "custom" })).toBe("自定义");
    expect(formatSubscriptionCycle({ billingCycle: null })).toBe("");
    expect(formatSubscriptionCycle({})).toBe("");
  });
});

describe("订阅 CRUD 投影（upsert / remove）", () => {
  it("新增追加、同 id 覆盖更新、按 id 删除", () => {
    const first = item();
    const second = item({ id: "sub_2", name: "OpenAI 月付", monthlyCost: 200, currency: "USD" });

    const added = upsertSubscriptionItem([], first);
    expect(added).toHaveLength(1);
    expect(upsertSubscriptionItem(added, second)).toHaveLength(2);

    const updated = upsertSubscriptionItem(added, { ...first, monthlyCost: 25 });
    expect(updated).toHaveLength(1);
    expect(updated[0].monthlyCost).toBe(25);

    const removed = removeSubscriptionItem([first, second], "sub_1");
    expect(removed).toHaveLength(1);
    expect(removed[0].id).toBe("sub_2");
    expect(removeSubscriptionItem(removed, "missing")).toHaveLength(1);
  });
});

describe("月合计与简单 ROI", () => {
  it("sumMonthlyCost 原值相加（不做汇率换算）", () => {
    expect(sumMonthlyCost([item({ monthlyCost: 20 }), item({ id: "x", monthlyCost: 100.5 })])).toBeCloseTo(120.5);
    expect(sumMonthlyCost([])).toBe(0);
  });

  it("ROI = 当月用量成本 ÷ 月费合计；不可得 / 月费为 0 时 null", () => {
    expect(subscriptionUsageRatio(60, 20)).toBeCloseTo(3);
    expect(subscriptionUsageRatio(null, 20)).toBeNull();
    expect(subscriptionUsageRatio(60, 0)).toBeNull();
    expect(formatUsageRatio(3)).toBe("3.00×");
    expect(formatUsageRatio(null)).toBe("—");
  });

  it("formatSubscriptionCost 按币种格式化", () => {
    expect(formatSubscriptionCost(20, "CNY")).toContain("20");
    expect(formatSubscriptionCost(20, "USD")).toContain("20");
    expect(formatSubscriptionCost(Number.NaN, "CNY")).toBe("—");
  });
});

describe("三.4 finance 多币种安全读取", () => {
  it("缺失 / 非法 policies 返回 null，不造假汇率", () => {
    expect(readFinance(null)).toBeNull();
    expect(readFinance(undefined)).toBeNull();
    expect(readFinance({})).toBeNull();
    expect(readFinance({ finance: null })).toBeNull();
    expect(readFinance({ finance: "x" })).toBeNull();
  });

  it("合法 finance 归一化：基准币大写、汇率键大写、非法汇率丢弃、缺省基准币 CNY", () => {
    const finance = readFinance({
      finance: { baseCurrency: "usd", fxRates: { cny: 7.2, bad: "x", zero: 0, eur: 0.92 } },
    });
    expect(finance).toEqual({
      baseCurrency: "USD",
      fxRates: { CNY: 7.2, EUR: 0.92 },
      fetchedAt: null,
      fxFetchedAt: null,
      fxSource: null,
    });
    const fallback = readFinance({ finance: { fxRates: { USD: 7.2 } } });
    expect(fallback?.baseCurrency).toBe("CNY");
  });

  it("第五轮：fetchedAt 非空字符串透传；非法 / 缺失为 null", () => {
    const ok = readFinance({ finance: { baseCurrency: "CNY", fxRates: {}, fetchedAt: "2026-12-20T00:00:00Z" } });
    expect(ok?.fetchedAt).toBe("2026-12-20T00:00:00Z");
    const bad = readFinance({ finance: { baseCurrency: "CNY", fxRates: {}, fetchedAt: "   " } });
    expect(bad?.fetchedAt).toBeNull();
    const missing = readFinance({ finance: { baseCurrency: "CNY", fxRates: {} } });
    expect(missing?.fetchedAt).toBeNull();
  });

  it("第六轮：fxFetchedAt / fxSource 安全读取（非空字符串透传，脏值 null）", () => {
    const ok = readFinance({
      finance: {
        baseCurrency: "CNY",
        fxRates: {},
        fetchedAt: "2026-12-21T00:00:00Z",
        fxFetchedAt: "2026-12-21T00:00:00Z",
        fxSource: "open.er-api.com",
      },
    });
    expect(ok?.fxFetchedAt).toBe("2026-12-21T00:00:00Z");
    expect(ok?.fxSource).toBe("open.er-api.com");

    const dirty = readFinance({
      finance: { baseCurrency: "CNY", fxRates: {}, fxFetchedAt: "  ", fxSource: 123 },
    });
    expect(dirty?.fxFetchedAt).toBeNull();
    expect(dirty?.fxSource).toBeNull();
  });

  it("第六轮：formatFxSourceLine 有来源带源标识；无来源兼容旧文案；无时间 null", () => {
    expect(
      formatFxSourceLine({
        baseCurrency: "CNY",
        fxRates: {},
        fetchedAt: "2026-12-21T00:00:00Z",
        fxFetchedAt: "2026-12-21T00:00:00Z",
        fxSource: "api.frankfurter.app",
      }),
    ).toBe("在线汇率来源 · api.frankfurter.app · 最近刷新 2026-12-21T00:00:00Z");

    // 无 fxSource → 第五轮旧文案
    expect(
      formatFxSourceLine({ baseCurrency: "CNY", fxRates: {}, fetchedAt: "2026-12-20T00:00:00Z" }),
    ).toBe("在线汇率来源 · 最近刷新 2026-12-20T00:00:00Z");

    // 仅 fxFetchedAt（fetchedAt 缺省）→ 回退时间
    expect(
      formatFxSourceLine({
        baseCurrency: "CNY",
        fxRates: {},
        fxFetchedAt: "2026-12-21T00:00:00Z",
        fxSource: "open.er-api.com",
      }),
    ).toContain("2026-12-21T00:00:00Z");

    expect(formatFxSourceLine({ baseCurrency: "CNY", fxRates: {} })).toBeNull();
  });
});

describe("三.4 convertToBase 单笔折算", () => {
  const finance = { baseCurrency: "CNY", fxRates: { USD: 7.2, EUR: 7.8 } };

  it("未配置 finance 不换算（value=null，由调用方走原值口径）", () => {
    expect(convertToBase(10, "USD", null)).toEqual({ value: null, rate: null, missing: false });
  });

  it("同币种汇率 1:1", () => {
    expect(convertToBase(100, "CNY", finance)).toEqual({ value: 100, rate: 1, missing: false });
  });

  it("按 1 外币 = rate 基准币折算，键大小写不敏感", () => {
    expect(convertToBase(10, "usd", finance).value).toBeCloseTo(72);
    expect(convertToBase(10, "EUR", finance).value).toBeCloseTo(78);
  });

  it("缺少汇率显式标记 missing，禁止静默 1:1", () => {
    const result = convertToBase(10, "JPY", finance);
    expect(result.value).toBeNull();
    expect(result.rate).toBeNull();
    expect(result.missing).toBe(true);
  });
});

describe("三.4 summarizeMonthlyCost 月合计与缺汇率聚合", () => {
  const finance = { baseCurrency: "CNY", fxRates: { USD: 7.2, EUR: 7.8 } };
  const items: V4SubscriptionItem[] = [
    item({ id: "1", monthlyCost: 10, currency: "USD" }),
    item({ id: "2", monthlyCost: 20, currency: "EUR" }),
    item({ id: "3", monthlyCost: 5, currency: "CNY" }),
    item({ id: "4", monthlyCost: 1000, currency: "JPY" }),
  ];

  it("有 finance：折算合计 = 72+156+5=233，缺汇率币种聚合到 missing 且不计入", () => {
    const result = summarizeMonthlyCost(items, finance);
    expect(result.totalBase).toBeCloseTo(233);
    expect(result.baseCurrency).toBe("CNY");
    expect(result.convertedCount).toBe(3);
    expect(result.missing).toEqual([{ currency: "JPY", count: 1, rawSum: 1000 }]);
  });

  it("无 finance：totalBase=null，UI 回退原值相加", () => {
    const result = summarizeMonthlyCost(items, null);
    expect(result.totalBase).toBeNull();
    expect(result.missing).toEqual([]);
  });
});

describe("三.4 subscriptionUsageRatioInBase 折算 ROI", () => {
  const finance = { baseCurrency: "CNY", fxRates: { USD: 7.2 } };

  it("用量 USD 折基准币后除以折算月费", () => {
    expect(subscriptionUsageRatioInBase(100, 720, finance)).toBeCloseTo(1);
  });

  it("用量币种缺汇率 / 月费缺失 / 无 finance 均返回 null", () => {
    expect(subscriptionUsageRatioInBase(100, 720, { baseCurrency: "CNY", fxRates: {} })).toBeNull();
    expect(subscriptionUsageRatioInBase(100, null, finance)).toBeNull();
    expect(subscriptionUsageRatioInBase(null, 720, finance)).toBeNull();
    expect(subscriptionUsageRatioInBase(100, 720, null)).toBeNull();
  });
});
