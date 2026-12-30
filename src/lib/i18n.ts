import { useCallback, useSyncExternalStore } from "react";

import { zh, type TranslationKey } from "@/locales/zh";

/**
 * 轻量 i18n 内核：`Locale` 状态 + 持久化 + `useT()`。
 *
 * ## 为什么自研而不是引入 react-i18next
 *
 * 本仓只需要三件事：**一张词表、一个当前语言、一个插值**。引入 i18next 要多两个依赖、
 * 一层 Provider、以及一套与既有 zustand store 并存的订阅模型，而它带来的复数/命名空间/
 * 富文本能力在这里都用不上。内核与 `lib/theme.ts` 同构（都是「localStorage + 启动时读一次
 * + 应用副作用」），读代码的人不必再学一套约定。
 *
 * ## 三条约定
 *
 * 1. **默认中文，且刻意不跟随 `navigator.language`。** 理由不是懒：现有用户里存在
 *    「系统语言非中文、但一直在用中文界面」的人，若按系统语言自动切换，升级后他们的界面会
 *    **无故变成英文**。语言切换是显式动作，不做隐式迁移（与「CN 行为零变化」同一原则）。
 *    后端 `app_prefs.language` 的二次校正（见 {@link applyBackendLocale}）同样只认
 *    **用户显式写入过**的值：空串 = 未设置 ⇒ 不动当前语言。
 * 2. **缺键回落链：当前语言 → en → zh**，绝不渲染成空白或键名。见 `translate`。
 * 3. **不做「模块加载时读 localStorage」的副作用**：读取只发生在 {@link initLocale}
 *    （`main.tsx` 在首次渲染前调用一次），此后以模块内 `current` 为准 —— 这样
 *    渲染期读到的值一定是稳定的，`useSyncExternalStore` 的快照语义才成立。
 *
 * ## 语言包懒加载
 *
 * 中文是默认语言、静态打包；其余语言包（含英文）通过动态 `import()` 在用户选中时进入，
 * 避免所有中文用户白扛一份其它语言文案。动态 `import()` 均为**显式字面量路径**，
 * 以便 Vite 正确切分每个语言包。
 */
export type Locale = "zh" | "zh-TW" | "en" | "de" | "ja" | "ko" | "ru" | "tr";

/** 界面可选语言（顺序即下拉框顺序）。 */
export const LOCALES: readonly Locale[] = ["zh", "zh-TW", "en", "de", "ja", "ko", "ru", "tr"];

/** 各语言在切换器中显示的本名（原生拼写，便于用户在不认识外语时认出自己的语言）。 */
export const LOCALE_LABELS: Record<Locale, string> = {
  zh: "简体中文",
  "zh-TW": "繁體中文",
  en: "English",
  de: "Deutsch",
  ja: "日本語",
  ko: "한국어",
  ru: "Русский",
  tr: "Türkçe",
};

const STORAGE_KEY = "buddy-switch.language";
/** localStorage 持久化键名（沿用历史键名，不随语言扩宽改变）。 */
export const LOCALE_STORAGE_KEY = STORAGE_KEY;
const DEFAULT_LOCALE: Locale = "zh";

/** 缺键兜底词表 —— 同时是**键的权威**。 */
const FALLBACK: Record<string, string> = zh;

/** 语言 → `<html lang>` 值。 */
const HTML_LANG: Record<Locale, string> = {
  zh: "zh-CN",
  "zh-TW": "zh-TW",
  en: "en",
  de: "de",
  ja: "ja",
  ko: "ko",
  ru: "ru",
  tr: "tr",
};

/**
 * 各语言包加载器。`zh` 是静态默认包，直接 resolve；其余均为字面量动态 `import()`。
 * 新增语言时只需在此登记一个加载器，并在 `LOCALES` 追加一项。
 */
const localeLoaders: Record<Locale, () => Promise<Record<string, string>>> = {
  zh: () => Promise.resolve(zh),
  "zh-TW": () => import("@/locales/zh-TW").then((module) => module.zhTW),
  en: () => import("@/locales/en").then((module) => module.en),
  de: () => import("@/locales/de").then((module) => module.de),
  ja: () => import("@/locales/ja").then((module) => module.ja),
  ko: () => import("@/locales/ko").then((module) => module.ko),
  ru: () => import("@/locales/ru").then((module) => module.ru),
  tr: () => import("@/locales/tr").then((module) => module.tr),
};

/** 已就绪的词典缓存（`zh` 启动即在其中）。 */
const dictionaries: Partial<Record<Locale, Record<string, string>>> = { zh };
/** 进行中的加载 Promise，避免同一语言被重复请求。 */
const loading: Partial<Record<Locale, Promise<void>>> = {};

/** 确保指定语言词典已加载；加载失败只回落兜底，不阻断界面。 */
function ensureDictionary(locale: Locale): Promise<void> {
  if (dictionaries[locale]) return Promise.resolve();
  if (!loading[locale]) {
    loading[locale] = localeLoaders[locale]()
      .then((table) => {
        dictionaries[locale] = table;
      })
      .catch((error: unknown) => {
        console.warn(`语言包 ${locale} 加载失败，暂时回落中文`, error);
      })
      .finally(() => {
        loading[locale] = undefined;
      });
  }
  return loading[locale];
}

/**
 * 预加载指定语言的词典（`zh` 是静态默认包，零等待）。
 *
 * `main.tsx` 在首次 `render` 前 `await preloadLocale()`，用户不会看到「先中文后译文」；
 * 运行期切到其它语言时才加载：`setLocale` 先切 locale（界面立即响应），加载完成后再通知一次，
 * 由 `useLocale` 的快照版本号触发重渲染。
 */
export function preloadLocale(locale: Locale = getLocale()): Promise<void> {
  return ensureDictionary(locale);
}

/** 加载并返回指定语言词典；对外暴露给测试与工具函数使用。 */
export function loadLocale(locale: Locale): Promise<Record<string, string>> {
  return ensureDictionary(locale).then(() => dictionaries[locale] ?? {});
}

export function isLocale(value: unknown): value is Locale {
  return LOCALES.includes(value as Locale);
}

/** 读取已持久化的偏好；不可用（隐私模式、非浏览器环境）或值非法时回落默认语言。 */
export function getLocale(): Locale {
  try {
    const stored = localStorage.getItem(STORAGE_KEY);
    if (isLocale(stored)) return stored;
  } catch {
    // 存储不可用时仍要能跑，用默认语言。
  }
  return DEFAULT_LOCALE;
}

/** 把语言写到 `<html lang>`（无障碍与字重回退都读它）。 */
export function applyLocale(locale: Locale): void {
  if (typeof document === "undefined") return;
  document.documentElement.lang = HTML_LANG[locale] ?? HTML_LANG[DEFAULT_LOCALE];
}

let current: Locale = DEFAULT_LOCALE;
const listeners = new Set<() => void>();

/** 启动时调用一次（`main.tsx`，在 `ReactDOM.createRoot(...).render` 之前）。 */
export function initLocale(): Locale {
  current = getLocale();
  applyLocale(current);
  return current;
}

/** 当前语言。**渲染期不要直接读它**，用 {@link useLocale} 才会订阅到变化。 */
export function currentLocale(): Locale {
  return current;
}

/** 词典版本号：异步语言包加载完成后 +1，让已挂载组件重新取词。 */
let revision = 0;

function localeSnapshot(): string {
  return `${current}:${revision}`;
}

function notifyListeners(): void {
  for (const listener of listeners) listener();
}

/**
 * P6 · B4「后端设置校正语言」：首屏先按 `localStorage` 同步渲染（无等待），
 * 后端 `app_prefs.language` 读回后调用本函数做**二次校正**。
 *
 * - 合法 `Locale`：用户显式设置过 ⇒ 以它为准（跨窗口 / WebUI 多浏览器一致），
 *   同时经 {@link setLocale} 写回 `localStorage`，下次首屏就已是正确语言；
 * - `""` / 非法值 / 缺字段：未设置 ⇒ **不动当前语言**（老用户行为零变化）。
 *
 * 返回值表示是否发生了切换（便于测试与调用方记录）。
 */
export function applyBackendLocale(language: unknown): boolean {
  if (!isLocale(language)) return false;
  if (language === current) return false;
  setLocale(language);
  return true;
}

/** 切换语言：持久化 + 应用 + 通知订阅者（组件因此重渲染）。 */
export function setLocale(next: Locale): void {
  if (!isLocale(next)) return;
  try {
    localStorage.setItem(STORAGE_KEY, next);
  } catch {
    // 存不下也要立即生效，只是下次启动会回到旧值。
  }
  applyLocale(next);
  const changed = current !== next;
  current = next;
  if (changed) notifyListeners();
  // 词典尚未加载：加载完成后再通知一次（快照里的 revision 变化会触发重渲染）。
  void preloadLocale(next).then(() => {
    revision += 1;
    notifyListeners();
  });
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** 订阅当前语言。语言切换时**只有用到它的组件**重渲染。 */
export function useLocale(): Locale {
  const snapshot = useSyncExternalStore(
    subscribe,
    localeSnapshot,
    () => `${DEFAULT_LOCALE}:0`,
  );
  const tag = snapshot.split(":")[0] as Locale;
  return isLocale(tag) ? tag : DEFAULT_LOCALE;
}

/**
 * 把 `{name}` 占位符替换为参数值。
 *
 * 参数**缺席**时保留原占位符而不是替换成空串：宁可让漏配一眼可见
 * （界面上出现 `{version}`），也不要静默产出「已是最新版本 v」这种半句话。
 */
export function interpolate(
  template: string,
  params?: Record<string, string | number>,
): string {
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (whole, name: string) =>
    Object.prototype.hasOwnProperty.call(params, name) ? String(params[name]) : whole,
  );
}

/** 沿「当前语言 → en → zh」回退链取词；找不到才回退到键名。 */
function lookup(locale: Locale, key: string): string | undefined {
  return dictionaries[locale]?.[key] ?? dictionaries.en?.[key] ?? FALLBACK[key];
}

/** 纯函数版本（可测、可在非组件代码里用）。 */
export function translate(
  locale: Locale,
  key: TranslationKey,
  params?: Record<string, string | number>,
): string {
  const template = lookup(locale, key) ?? key;
  return interpolate(template, params);
}

export type Translate = (
  key: TranslationKey,
  params?: Record<string, string | number>,
) => string;

/** 组件内翻译函数。它会订阅语言变化，因此切换后自动重渲染。 */
export function useT(): Translate {
  const locale = useLocale();
  return useCallback((key, params) => translate(locale, key, params), [locale]);
}

/** 非组件代码（工具函数、事件处理）用的翻译；**不订阅**，取的是当前值。 */
export function t(key: TranslationKey, params?: Record<string, string | number>): string {
  return translate(current, key, params);
}
