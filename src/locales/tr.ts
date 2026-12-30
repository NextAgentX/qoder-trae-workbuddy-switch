import data from "./fusion-i18n/tr.json";

/**
 * Türkçe temel sözlük.
 *
 * Yalnızca çekirdek anahtarların gerçek çevirilerini içerir; kapsanmayan genişletme
 * anahtarları çalışma zamanında "etkin dil → en → zh" fallback zinciriyle çözülür.
 */
export const tr: Record<string, string> = data;
