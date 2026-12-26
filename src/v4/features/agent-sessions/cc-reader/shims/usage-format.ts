// cc-switch 用量/金额显示函数的最小移植（本项目会话阅读页沿用美元口径）。
export type DisplayCurrency = "USD" | "CNY" | "EUR" | "JPY" | "TWD" | "TRY" | "KRW" | "THB";

export function parseFiniteNumber(value: unknown): number | null {
  if (typeof value === "number") return Number.isFinite(value) ? value : null;
  if (typeof value === "string") {
    const parsed = Number.parseFloat(value);
    return Number.isFinite(parsed) ? parsed : null;
  }
  return null;
}

export function fmtInt(
  value: unknown,
  locale?: string,
  fallback = "--",
): string {
  const num = parseFiniteNumber(value);
  if (num == null) return fallback;
  return new Intl.NumberFormat(locale).format(Math.trunc(num));
}

export interface MoneyDisplay {
  currency: DisplayCurrency;
  rate: number;
}

export const USD_DISPLAY: MoneyDisplay = { currency: "USD", rate: 1 };

const CURRENCY_SYMBOL: Record<DisplayCurrency, string> = {
  USD: "$",
  CNY: "¥",
  EUR: "€",
  JPY: "¥",
  TWD: "NT$",
  TRY: "₺",
  KRW: "₩",
  THB: "฿",
};

function groupThousands(fixed: string): string {
  const [whole, frac] = fixed.split(".");
  const grouped = whole.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  return frac == null ? grouped : `${grouped}.${frac}`;
}

export function resolveMoneyDisplay(): MoneyDisplay {
  return USD_DISPLAY;
}

export function formatMoney(
  usd: unknown,
  digits: number,
  display: MoneyDisplay = USD_DISPLAY,
  fallback = "--",
): string {
  const num = parseFiniteNumber(usd);
  if (num == null) return fallback;
  const value = num * display.rate;
  return `${CURRENCY_SYMBOL[display.currency]}${groupThousands(value.toFixed(digits))}`;
}

export function formatMoneyCompact(
  usd: number,
  display: MoneyDisplay = USD_DISPLAY,
): string {
  const value = usd * display.rate;
  const prefix = CURRENCY_SYMBOL[display.currency];
  if (value < 0.01) return `${prefix}${Number(value.toFixed(4))}`;
  if (value < 1) return `${prefix}${Number(value.toFixed(3))}`;
  return `${prefix}${groupThousands(value.toFixed(2))}`;
}

export function formatMoneyShort(
  usd: unknown,
  display: MoneyDisplay = USD_DISPLAY,
): string {
  const num = parseFiniteNumber(usd);
  if (num == null) return "--";
  return formatMoney(num, Math.abs(num * display.rate) >= 100 ? 0 : 2, display);
}

export function formatMoneyTick(
  value: unknown,
  display: MoneyDisplay = USD_DISPLAY,
): string {
  const num = parseFiniteNumber(value) ?? 0;
  return `${CURRENCY_SYMBOL[display.currency]}${groupThousands(String(num))}`;
}

/** 表格和指标卡里的 Token 数：1 万以下写全，以上压成最多 3 位有效数字。 */
export function formatTokensCompact(value: unknown, locale?: string): string {
  const num = parseFiniteNumber(value);
  if (num == null) return "--";
  const abs = Math.abs(num);
  if (abs < 10_000) {
    return new Intl.NumberFormat(locale).format(Math.round(num));
  }
  const units: Array<[number, string]> = [
    [1e9, "B"],
    [1e6, "M"],
    [1e3, "K"],
  ];
  for (let i = 0; i < units.length; i++) {
    const [size, suffix] = units[i];
    if (abs >= size) {
      const scaled = Number((num / size).toPrecision(3));
      if (Math.abs(scaled) >= 1000 && i > 0) {
        const [biggerSize, biggerSuffix] = units[i - 1];
        return `${Number((num / biggerSize).toPrecision(3))}${biggerSuffix}`;
      }
      return `${scaled}${suffix}`;
    }
  }
  return String(num);
}

export function getLocaleFromLanguage(language: string): string {
  if (!language) return "en-US";
  return language.toLowerCase().startsWith("zh") ? "zh-CN" : "en-US";
}

export function getResolvedLang(i18n: {
  resolvedLanguage?: string;
  language?: string;
}): string {
  return i18n.resolvedLanguage || i18n.language || "en";
}