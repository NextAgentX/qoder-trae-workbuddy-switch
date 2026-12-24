/**
 * issue #342：账号卡片网关池治理态（风控暂停 / 已排除）徽标的展示口径。
 *
 * 与 `trae-cooldown.ts` 同一思路：把「该不该出徽标、用什么色调、挂什么提示」收在一处，
 * 主卡片 / 表格行 / 池行共用同一份映射，不再各自从只读派生字段现推语义。
 *
 * 数据口径：这四个字段由后端 `account_meta` join 排除表 + 风控暂停态附加，前端只读；
 * 字段缺失 / 非布尔 / 空白备注一律按「无此状态」处理，不猜值。
 */

export type PoolStatusKind = "riskPaused" | "excluded";

export interface PoolStatusChip {
  kind: PoolStatusKind;
  /** 徽标色调：风控暂停用 destructive，已排除用 secondary。 */
  tone: "destructive" | "secondary";
  labelKey: "shared.poolStatus.riskPaused" | "shared.poolStatus.excluded";
  /** 悬浮提示（风控原因 / 排除备注；空白归一为 `null`）。 */
  hint: string | null;
}

export interface PoolStatusFlags {
  excluded?: boolean;
  excludedNote?: string | null;
  riskPaused?: boolean;
  riskPausedReason?: string | null;
}

/** 空串 / 纯空白归一为 `null`；`undefined` 同空串。 */
function blank(value: string | null | undefined): string | null {
  const trimmed = value?.trim();
  return trimmed ? trimmed : null;
}

/**
 * 把后端只读派生字段换算成待渲染的徽标序列。
 *
 * - 布尔非 `true`（`false` / `undefined` / 其它）⇒ 不出徽标；
 * - 备注 / 原因空白 ⇒ 不挂悬浮提示；
 * - 入参 `null` / `undefined` ⇒ 空序列（该账号无此状态）。
 */
export function describePoolStatus(flags: PoolStatusFlags | null | undefined): PoolStatusChip[] {
  const chips: PoolStatusChip[] = [];

  if (flags?.riskPaused === true) {
    chips.push({
      kind: "riskPaused",
      tone: "destructive",
      labelKey: "shared.poolStatus.riskPaused",
      hint: blank(flags.riskPausedReason),
    });
  }

  if (flags?.excluded === true) {
    chips.push({
      kind: "excluded",
      tone: "secondary",
      labelKey: "shared.poolStatus.excluded",
      hint: blank(flags.excludedNote),
    });
  }

  return chips;
}
