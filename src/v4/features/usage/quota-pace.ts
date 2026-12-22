// 额度节奏（pace）纯函数 —— 对齐 cc-switch `quotaPace.ts` 口径。
//
// 给定「已用占比」与「时间已过占比」，判断当前消耗节奏：
// - behind   宽裕：已用明显落后于时间进度；
// - on_pace  正常：与账期时间进度基本一致；
// - ahead    偏快：已用快于时间进度；
// - fast     极快：明显透支节奏；
// - not_started 未开始：账期刚开始或尚无用量。
//
// 本仓额度口径与 cc-switch / magpie 不同：本地拿不到服务端下发的
// 5h / 周 / 月多档额度，节奏只对本地可得的账期窗口（自然月 / 订阅账期）计算；
// 缺数据时返回 null，由展示层渲染「—」，不写 0、不臆造总额度。

export type QuotaPaceStatus = "not_started" | "behind" | "on_pace" | "ahead" | "fast";

export interface QuotaPaceInput {
  /** 已用占比 0..1；无总额度 / 无数据传 null。 */
  usedPct: number | null;
  /** 账期时间已过占比 0..1；窗口未知传 null。 */
  elapsedPct: number | null;
}

export interface QuotaPace {
  status: QuotaPaceStatus;
  usedPct: number | null;
  elapsedPct: number | null;
}

const clamp01 = (value: number): number => Math.min(1, Math.max(0, value));

/** 节奏阈值（与 cc-switch 一致：0.85 / 1.15 / 1.4）。 */
const RATIO_BEHIND = 0.85;
const RATIO_ON_PACE = 1.15;
const RATIO_AHEAD = 1.4;

export function computeQuotaPace({ usedPct, elapsedPct }: QuotaPaceInput): QuotaPace {
  const used = usedPct == null || !Number.isFinite(usedPct) ? null : clamp01(usedPct);
  const elapsed =
    elapsedPct == null || !Number.isFinite(elapsedPct) ? null : clamp01(elapsedPct);

  if (used == null || elapsed == null) {
    return { status: "not_started", usedPct: used, elapsedPct: elapsed };
  }
  // 时间进度未知 / 账期刚开始：节奏无从判断，记未开始（不按已用占比武断判快）。
  if (elapsed <= 0) {
    return { status: "not_started", usedPct: used, elapsedPct: elapsed };
  }

  const ratio = elapsed > 0 ? used / elapsed : Number.POSITIVE_INFINITY;
  let status: QuotaPaceStatus;
  if (ratio <= RATIO_BEHIND) {
    status = "behind";
  } else if (ratio <= RATIO_ON_PACE) {
    status = "on_pace";
  } else if (ratio <= RATIO_AHEAD) {
    status = "ahead";
  } else {
    status = "fast";
  }
  return { status, usedPct: used, elapsedPct: elapsed };
}

/** 节奏徽标文案（对齐 cc-switch：宽裕 / 正常 / 偏快 / 极快 / 未开始）。 */
export function quotaPaceLabel(status: QuotaPaceStatus): string {
  switch (status) {
    case "behind":
      return "宽裕";
    case "on_pace":
      return "正常";
    case "ahead":
      return "偏快";
    case "fast":
      return "极快";
    case "not_started":
      return "未开始";
  }
}

/** 节奏徽标色调（复用 Chip tone：ok / warn / bad / info）。 */
export function quotaPaceTone(status: QuotaPaceStatus): "ok" | "warn" | "bad" | "info" {
  switch (status) {
    case "behind":
      return "ok";
    case "on_pace":
      return "info";
    case "ahead":
      return "warn";
    case "fast":
      return "bad";
    case "not_started":
      return "info";
  }
}

/**
 * 按当前速率外推预计耗尽时刻（毫秒时间戳）。
 * 仅当已有部分用量（0 < usedPct < 1）且账期已过若干天（elapsedDays > 0）时可算；
 * 否则返回 null。
 */
export function estimateRunsOutAt(input: {
  usedPct: number | null;
  elapsedDays: number;
  nowMs?: number;
}): number | null {
  const used = input.usedPct;
  if (used == null || used <= 0 || used >= 1 || input.elapsedDays <= 0) return null;
  const now = input.nowMs ?? Date.now();
  const remainingDays = (input.elapsedDays * (1 - used)) / used;
  return now + Math.round(remainingDays * 86_400_000);
}
