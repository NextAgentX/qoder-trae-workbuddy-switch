/**
 * C4 · 价格表 / 美元账本 —— 前端可测纯函数。
 *
 * 命令面（真实读写 `price_table.json`）在 `api.ts`；本模块只管草稿 ↔ 视图条目
 * 的解析、校验与美元水位格式化，不碰后端、不碰组件状态，便于单测覆盖。
 */
import type { PriceEntryView } from "@/lib/api";

/** 价格表编辑草稿：单价 / 上下文窗口以字符串录入，提交前解析校验。 */
export interface PriceEntryDraft {
  model: string;
  inputPerMtok: string;
  outputPerMtok: string;
  cachedPerMtok: string;
  free: boolean;
  contextWindow: string;
  /** 价格来源标注（`builtin` / `user`）；回填时保留，避免覆写后内置来源被抹掉。 */
  source: string;
}

/**
 * 解析单价文本（美元 / 百万 token）。
 *
 * 空串 → `null`（未填）；非法 / `NaN` / `Infinity` / 负数 → `null`（调用方标错）。
 * 免费条目不填单价，不走这里。
 */
export function parsePriceAmount(text: string): number | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  const value = Number(trimmed);
  if (!Number.isFinite(value) || value < 0) return null;
  return value;
}

/** 解析上下文窗口（token）：空 → `null`；非法 / 非正整数 → `null`。 */
export function parseContextWindow(text: string): number | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  const value = Number(trimmed);
  if (!Number.isInteger(value) || value <= 0) return null;
  return value;
}

/**
 * 校验草稿条目；返回错误词条键（`null` = 通过）。
 *
 * 免费条目不校验单价；非免费条目输入 / 输出单价必填且合法，缓存价留空表示与输入同值。
 */
export function validatePriceDraft(draft: PriceEntryDraft): string | null {
  if (!draft.model.trim()) return "priceTable.error.emptyModel";
  if (draft.free) return null;
  if (parsePriceAmount(draft.inputPerMtok) === null) return "priceTable.error.invalidInput";
  if (parsePriceAmount(draft.outputPerMtok) === null) return "priceTable.error.invalidOutput";
  if (draft.cachedPerMtok.trim() && parsePriceAmount(draft.cachedPerMtok) === null) {
    return "priceTable.error.invalidCached";
  }
  return null;
}

/** 草稿 → 视图条目；调用前须先通过 [`validatePriceDraft`]。 */
export function draftToEntry(draft: PriceEntryDraft): PriceEntryView {
  const input = parsePriceAmount(draft.inputPerMtok) ?? 0;
  const output = parsePriceAmount(draft.outputPerMtok) ?? 0;
  const cached = draft.cachedPerMtok.trim()
    ? parsePriceAmount(draft.cachedPerMtok) ?? input
    : input;
  return {
    model: draft.model.trim(),
    inputPerMtok: input,
    outputPerMtok: output,
    cachedPerMtok: cached,
    free: draft.free,
    contextWindow: parseContextWindow(draft.contextWindow),
    source: draft.source || "user",
  };
}

/** 视图条目 → 草稿（编辑回填；缓存价与输入同值时留空）。 */
export function entryToDraft(entry: PriceEntryView): PriceEntryDraft {
  return {
    model: entry.model,
    inputPerMtok: entry.free ? "" : String(entry.inputPerMtok),
    outputPerMtok: entry.free ? "" : String(entry.outputPerMtok),
    cachedPerMtok:
      entry.cachedPerMtok === entry.inputPerMtok ? "" : String(entry.cachedPerMtok),
    free: entry.free,
    contextWindow: entry.contextWindow == null ? "" : String(entry.contextWindow),
    source: entry.source || "user",
  };
}

/**
 * 美元水位格式化：无数据（`null` / `undefined`）显 `—`，**不造 0**；
 * 有值按两位小数带 `$` 前缀。
 */
export function formatUsd(amount: number | null | undefined): string {
  if (amount == null) return "—";
  return `$${amount.toFixed(2)}`;
}

/** 价格条目来源分组键：内置默认 / 用户覆写。 */
export type PriceGroupKey = "builtin" | "user";

/** 分组内一行：草稿 + 在扁平草稿数组里的原始下标（编辑 / 删除按原下标回写）。 */
export interface PriceGroupRow {
  draft: PriceEntryDraft;
  index: number;
}

export interface PriceGroup {
  key: PriceGroupKey;
  rows: PriceGroupRow[];
}

/**
 * 按来源把扁平草稿分成「内置默认」「用户覆写」两组，组内保持原顺序；
 * 未知 / 空来源归入用户覆写。返回顺序固定：`builtin` 在前、`user` 在后；
 * 空组由渲染层决定是否隐藏标题。
 */
export function groupPriceDrafts(drafts: PriceEntryDraft[]): PriceGroup[] {
  const builtin: PriceGroupRow[] = [];
  const user: PriceGroupRow[] = [];
  drafts.forEach((draft, index) => {
    const row: PriceGroupRow = { draft, index };
    if (draft.source === "builtin") builtin.push(row);
    else user.push(row);
  });
  return [
    { key: "builtin", rows: builtin },
    { key: "user", rows: user },
  ];
}
