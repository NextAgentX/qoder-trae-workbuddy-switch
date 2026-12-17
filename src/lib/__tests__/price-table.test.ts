/**
 * C4 · 价格表 / 美元账本 —— 前端纯函数单测。
 *
 * 覆盖：单价 / 上下文窗口解析口径、草稿校验（空模型、非法单价、免费豁免）、
 * 草稿 ↔ 视图条目双向转换、美元水位「无数据显 — 不造 0」。命令面真实读写不在此单测内。
 */
import { describe, expect, it } from "vitest";

import {
  draftToEntry,
  entryToDraft,
  formatUsd,
  groupPriceDrafts,
  parseContextWindow,
  parsePriceAmount,
  validatePriceDraft,
  type PriceEntryDraft,
} from "@/lib/price-table";

const draft = (overrides: Partial<PriceEntryDraft> = {}): PriceEntryDraft => ({
  model: "wb-model-a",
  inputPerMtok: "2.0",
  outputPerMtok: "8.0",
  cachedPerMtok: "",
  free: false,
  contextWindow: "128000",
  source: "user",
  ...overrides,
});

describe("单价解析", () => {
  it("空串 → null；合法数字原样返回", () => {
    expect(parsePriceAmount("")).toBeNull();
    expect(parsePriceAmount("   ")).toBeNull();
    expect(parsePriceAmount("1.5")).toBe(1.5);
  });

  it("非法 / 负数 / Infinity → null", () => {
    expect(parsePriceAmount("abc")).toBeNull();
    expect(parsePriceAmount("-2")).toBeNull();
    expect(parsePriceAmount("Infinity")).toBeNull();
  });
});

describe("上下文窗口解析", () => {
  it("空 → null；正整数原样返回", () => {
    expect(parseContextWindow("")).toBeNull();
    expect(parseContextWindow("128000")).toBe(128000);
  });

  it("小数 / 非正 → null", () => {
    expect(parseContextWindow("12.5")).toBeNull();
    expect(parseContextWindow("0")).toBeNull();
    expect(parseContextWindow("-1")).toBeNull();
  });
});

describe("草稿校验", () => {
  it("合法非免费条目通过", () => {
    expect(validatePriceDraft(draft())).toBeNull();
  });

  it("空模型名拒绝", () => {
    expect(validatePriceDraft(draft({ model: "  " }))).toBe("priceTable.error.emptyModel");
  });

  it("非法输入 / 输出单价拒绝", () => {
    expect(validatePriceDraft(draft({ inputPerMtok: "x" }))).toBe(
      "priceTable.error.invalidInput",
    );
    expect(validatePriceDraft(draft({ outputPerMtok: "-3" }))).toBe(
      "priceTable.error.invalidOutput",
    );
  });

  it("缓存价留空合法；非法缓存价拒绝", () => {
    expect(validatePriceDraft(draft({ cachedPerMtok: "" }))).toBeNull();
    expect(validatePriceDraft(draft({ cachedPerMtok: "bad" }))).toBe(
      "priceTable.error.invalidCached",
    );
  });

  it("免费条目豁免单价校验", () => {
    expect(
      validatePriceDraft(draft({ free: true, inputPerMtok: "", outputPerMtok: "" })),
    ).toBeNull();
  });
});

describe("草稿 ↔ 视图条目转换", () => {
  it("草稿转条目：缓存价留空时跟随输入价", () => {
    const entry = draftToEntry(draft());
    expect(entry.inputPerMtok).toBe(2.0);
    expect(entry.outputPerMtok).toBe(8.0);
    expect(entry.cachedPerMtok).toBe(2.0);
    expect(entry.free).toBe(false);
    expect(entry.contextWindow).toBe(128000);
    expect(entry.source).toBe("user");
  });

  it("条目回填草稿：免费条目单价置空；缓存价与输入同值时留空", () => {
    const entry = draftToEntry(draft());
    const back = entryToDraft(entry);
    expect(back.model).toBe("wb-model-a");
    expect(back.cachedPerMtok).toBe("");
    expect(back.free).toBe(false);
  });

  it("免费条目回填单价置空", () => {
    const entry = draftToEntry(
      draft({ free: true, inputPerMtok: "", outputPerMtok: "", contextWindow: "", source: "builtin" }),
    );
    const back = entryToDraft(entry);
    expect(back.free).toBe(true);
    expect(back.inputPerMtok).toBe("");
    expect(back.outputPerMtok).toBe("");
  });
});

describe("美元水位格式化", () => {
  it("无数据显 —，不造 0", () => {
    expect(formatUsd(null)).toBe("—");
    expect(formatUsd(undefined)).toBe("—");
  });

  it("有值按两位小数带 $ 前缀", () => {
    expect(formatUsd(1.2)).toBe("$1.20");
    expect(formatUsd(0)).toBe("$0.00");
  });
});

describe("来源分组", () => {
  it("builtin 在前、user 在后，组内保持原顺序", () => {
    const drafts = [
      draft({ model: "u1" }),
      draft({ model: "b1", source: "builtin" }),
      draft({ model: "u2" }),
      draft({ model: "b2", source: "builtin" }),
    ];
    const groups = groupPriceDrafts(drafts);
    expect(groups.map((group) => group.key)).toEqual(["builtin", "user"]);
    expect(groups[0].rows.map((row) => row.draft.model)).toEqual(["b1", "b2"]);
    expect(groups[1].rows.map((row) => row.draft.model)).toEqual(["u1", "u2"]);
  });

  it("未知 / 空来源归入用户覆写", () => {
    const drafts = [
      draft({ model: "x", source: "" }),
      draft({ model: "y", source: "external" }),
    ];
    const groups = groupPriceDrafts(drafts);
    expect(groups[0].rows).toHaveLength(0);
    expect(groups[1].rows.map((row) => row.draft.model)).toEqual(["x", "y"]);
  });

  it("分组行保留扁平数组原始下标，便于按下标回写", () => {
    const drafts = [draft({ model: "b", source: "builtin" }), draft({ model: "u" })];
    const groups = groupPriceDrafts(drafts);
    expect(groups[0].rows[0].index).toBe(0);
    expect(groups[1].rows[0].index).toBe(1);
  });
});
