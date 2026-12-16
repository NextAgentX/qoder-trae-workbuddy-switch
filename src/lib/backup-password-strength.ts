/**
 * 备份口令强度评估（纯函数，供加密备份面板做强度提示与二次确认闸门）。
 *
 * 口径刻意保守：只看长度 / 字符类别，不做熵估算；弱口令在导出前由 UI 拦一道，
 * 后端 PBKDF2 600k 轮仍兜底派生成本。
 */

export type PasswordStrength = 0 | 1 | 2 | 3;

export interface PasswordStrengthResult {
  /** 0 弱 / 1 中 / 2 强 / 3 很强。 */
  score: PasswordStrength;
  /** 是否满足导出闸门要求（长度 ≥ 8 且至少两类字符）。 */
  strong: boolean;
  /** 强度档位 i18n 键，供面板展示。 */
  labelKey:
    | "backup.encrypted.strength.weak"
    | "backup.encrypted.strength.medium"
    | "backup.encrypted.strength.strong"
    | "backup.encrypted.strength.very";
}

const MIN_LENGTH = 8;

/** 统计口令覆盖的字符类别数：小写 / 大写 / 数字 / 符号。 */
function charClasses(password: string): number {
  let classes = 0;
  if (/[a-z]/.test(password)) classes += 1;
  if (/[A-Z]/.test(password)) classes += 1;
  if (/\d/.test(password)) classes += 1;
  if (/[^A-Za-z0-9]/.test(password)) classes += 1;
  return classes;
}

/** 评估口令强度；空口令返回 `score=0, strong=false`。 */
export function assessBackupPassword(password: string): PasswordStrengthResult {
  const trimmed = password.trim();
  if (trimmed.length === 0) {
    return { score: 0, strong: false, labelKey: "backup.encrypted.strength.weak" };
  }
  const classes = charClasses(trimmed);
  let score: PasswordStrength = 0;
  if (trimmed.length >= MIN_LENGTH && classes >= 2) score = 2;
  if (trimmed.length >= 12 && classes >= 3) score = 3;
  if (score === 0 && trimmed.length >= 6) score = 1;

  const strong = trimmed.length >= MIN_LENGTH && classes >= 2;
  const labelKey = (["weak", "medium", "strong", "very"] as const)[score];
  return {
    score,
    strong,
    labelKey: `backup.encrypted.strength.${labelKey}` as PasswordStrengthResult["labelKey"],
  };
}
