// 收口到 usage-format：本项目暂只支持美元显示（不做汇率换算）。
import { useMemo } from "react";
import {
  formatMoney,
  formatMoneyCompact,
  formatMoneyShort,
  formatMoneyTick,
  USD_DISPLAY,
} from "./usage-format";

export function useMoneyFormat() {
  return useMemo(() => {
    const display = USD_DISPLAY;
    return {
      currency: display.currency,
      rate: display.rate,
      money: (usd: unknown, digits: number, fallback?: string) =>
        formatMoney(usd, digits, display, fallback),
      moneyCompact: (usd: number) => formatMoneyCompact(usd, display),
      moneyShort: (usd: unknown) => formatMoneyShort(usd, display),
      moneyTick: (value: unknown) => formatMoneyTick(value, display),
      usdHint: () => undefined,
      moneyTitle: (usd: unknown, digits: number) =>
        formatMoney(usd, digits, display),
    };
  }, []);
}
