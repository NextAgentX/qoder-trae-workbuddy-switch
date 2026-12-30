import data from "./fusion-i18n/ja.json";

/**
 * 日本語コア辞書。
 *
 * コアキーの実翻訳のみを格納します。未カバーの拡張キーは実行時に
 * 「現在の言語 → en → zh」のフォールバック連鎖で解決されます。
 */
export const ja: Record<string, string> = data;
