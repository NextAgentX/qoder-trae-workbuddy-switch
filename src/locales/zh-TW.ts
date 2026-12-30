import data from "./fusion-i18n/zh-TW.json";

/**
 * 繁體中文核心詞包。
 *
 * 只包含核心鍵的真實譯文；非核心擴展鍵不寫入本包，運行時按「當前語言 → en → zh」
 * 回退鏈取值（見 `src/lib/i18n.ts`）。
 */
export const zhTW: Record<string, string> = data;
