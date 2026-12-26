// 轻量 i18next 替身：本项目界面语言为简体中文，reader 文案默认值即中文。
import { useCallback } from "react";

type TranslateOptions = Record<string, unknown> & { defaultValue?: string };

const LANGUAGE = "zh-CN";

const interpolate = (template: string, options?: TranslateOptions) => {
  if (!options) return template;
  let out = template;
  for (const [key, value] of Object.entries(options)) {
    if (key === "defaultValue") continue;
    out = out.replace(
      new RegExp(`\\{\\{\\s*${key}\\s*\\}\\}`, "g"),
      value == null ? "" : String(value),
    );
  }
  return out;
};

export function translate(key: string, options?: TranslateOptions): string {
  const fallback =
    typeof options?.defaultValue === "string" ? options.defaultValue : key;
  return interpolate(fallback, options);
}

export function useTranslation() {
  const t = useCallback(
    (key: string, options?: TranslateOptions) => translate(key, options),
    [],
  );
  return {
    t,
    i18n: { language: LANGUAGE, resolvedLanguage: LANGUAGE },
    ready: true,
  };
}