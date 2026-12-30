import data from "./fusion-i18n/ko.json";

/**
 * 한국어 핵심 사전.
 *
 * 핵심 키의 실제 번역만 포함합니다. 미커버 확장 키는 런타임에
 * "현재 언어 → en → zh" 폴백 체인으로 해석됩니다.
 */
export const ko: Record<string, string> = data;
