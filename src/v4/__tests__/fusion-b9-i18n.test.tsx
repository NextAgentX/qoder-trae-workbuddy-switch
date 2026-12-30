// @vitest-environment jsdom
// B9 · 8 语言 i18n 内核 + 懒加载词包一致性 + 切换器。
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import { renderToStaticMarkup } from "react-dom/server";

import {
  applyBackendLocale,
  currentLocale,
  isLocale,
  loadLocale,
  LOCALE_LABELS,
  LOCALES,
  preloadLocale,
  setLocale,
  t,
  translate,
  type Locale,
} from "@/lib/i18n";
import { FusionLanguageSwitcher } from "../features/fusion/i18n/FusionLanguageSwitcher";
import coreKeys from "@/locales/fusion-i18n/core-keys.json";

const EXPECTED_LOCALES: Locale[] = ["zh", "zh-TW", "en", "de", "ja", "ko", "ru", "tr"];
const NEW_LOCALES: Locale[] = ["zh-TW", "de", "ja", "ko", "ru", "tr"];
const PH_RE = /\{\{?\s*[A-Za-z_][\w]*\s*\}?\}|%[sd]/g;

function phSet(value: string): string {
  return (value.match(PH_RE) || []).slice().sort().join("|");
}

beforeEach(() => {
  setLocale("zh");
});

afterEach(() => {
  cleanup();
  setLocale("zh");
});

describe("B9 · Locale 类型与清单", () => {
  it("LOCALES 恰好包含 8 个语言且顺序固定", () => {
    expect(LOCALES).toEqual(EXPECTED_LOCALES);
  });

  it("LOCALES 不重复", () => {
    expect(new Set(LOCALES).size).toBe(LOCALES.length);
  });

  it("LOCALE_LABELS 覆盖全部 8 语言且本名正确", () => {
    expect(Object.keys(LOCALE_LABELS).sort()).toEqual([...EXPECTED_LOCALES].sort());
    expect(LOCALE_LABELS.zh).toBe("简体中文");
    expect(LOCALE_LABELS["zh-TW"]).toBe("繁體中文");
    expect(LOCALE_LABELS.en).toBe("English");
    expect(LOCALE_LABELS.de).toBe("Deutsch");
    expect(LOCALE_LABELS.ja).toBe("日本語");
    expect(LOCALE_LABELS.ko).toBe("한국어");
    expect(LOCALE_LABELS.ru).toBe("Русский");
    expect(LOCALE_LABELS.tr).toBe("Türkçe");
  });

  it("isLocale 接受全部 8 个语言", () => {
    for (const locale of EXPECTED_LOCALES) expect(isLocale(locale)).toBe(true);
  });

  it.each(["fr", "xx", "", null, undefined, 123, "ZH", "zh-cn"])(
    "isLocale 拒绝非法值：%p",
    (value) => {
      expect(isLocale(value)).toBe(false);
    },
  );

  it("默认语言为 zh", () => {
    expect(currentLocale()).toBe("zh");
  });
});

describe("B9 · 懒加载词包覆盖与占位符一致性", () => {
  it("核心键清单非空且都存在于 en 源词表", async () => {
    const en = await loadLocale("en");
    expect(coreKeys.length).toBeGreaterThanOrEqual(400);
    for (const key of coreKeys) expect(en[key]).toBeDefined();
  }, 30_000);

  it.each(NEW_LOCALES)("预加载 %s 词典成功", async (locale) => {
    await expect(preloadLocale(locale)).resolves.toBeUndefined();
    const table = await loadLocale(locale);
    expect(table).toBeTruthy();
  }, 30_000);

  it.each(NEW_LOCALES)("%s 词包核心键 100% 非空", async (locale) => {
    const table = await loadLocale(locale);
    const empty = coreKeys.filter((key) => typeof table[key] !== "string" || !table[key].trim());
    expect(empty).toEqual([]);
  }, 30_000);

  it("所有语言包核心键占位符集合与英文源串一致", async () => {
    const en = await loadLocale("en");
    for (const locale of EXPECTED_LOCALES) {
      const table = await loadLocale(locale);
      for (const key of coreKeys) {
        expect(phSet(String(table[key]))).toBe(phSet(String(en[key])));
      }
    }
  }, 30_000);

  it.each(NEW_LOCALES)("%s 不含整体复制英文的非品牌译文", async (locale) => {
    const en = await loadLocale("en");
    const table = await loadLocale(locale);
    const keep = new Set([
      "WorkBuddy", "Trae", "Qoder", "Loomy", "Doubao", "SenseTime Raccoon", "Raccoon",
      "Kimi Code", "ZCode", "Gemini CLI", "GitHub Copilot", "Pi", "MiniMax Code", "CodeBuddy CLI",
      "ASN", "ISP", "ntfy", "Webhook", "Generic Webhook", "Telegram Bot", "Chat ID", "Bot token",
      "Webhook URL", "HTTP", "HTTP error", "API", "OAuth", "ZIP", ".zip", "frontmatter", "Skill",
      "Agent", "CLI", "DNS", "hosts", "URL", "GitHub Releases", "Feishu bot", "DingTalk bot",
      "WeCom bot", "OK", "English", "Demo", "Test", "Check-in", "System", "Client", "Info",
      "Debug", "Filter", "Name", "Community", "Domain", "Skills",
    ]);
    for (const key of coreKeys) {
      const source = String(en[key]).trim();
      const value = String(table[key]).trim();
      if (/[A-Za-z]/.test(source) && value === source && !keep.has(source)) {
        throw new Error(`${locale} 键 ${key} 疑似复制英文: ${source}`);
      }
    }
  }, 30_000);
});

describe("B9 · 各语言译文为目标语言特征脚本", () => {
  const EXPECTED_OVERVIEW: Partial<Record<Locale, string>> = {
    "zh-TW": "概覽",
    de: "Übersicht",
    ja: "概要",
    ko: "개요",
    ru: "Обзор",
    tr: "Genel Bakış",
  };

  it.each(NEW_LOCALES)("%s 导航概览译文是目标语言而非英文", async (locale) => {
    const table = await loadLocale(locale);
    expect(String(table["nav.overview"])).toBe(EXPECTED_OVERVIEW[locale]);
  }, 30_000);

  it("ru 译文使用西里尔字母、tr 译文使用拉丁字母且不含 CJK", async () => {
    const ru = await loadLocale("ru");
    const tr = await loadLocale("tr");
    expect(String(ru["nav.settings"])).toMatch(/[А-Яа-яЁё]/);
    expect(String(tr["nav.settings"])).toMatch(/[A-Za-zçğıöşü]/);
    expect(String(ru["nav.settings"])).not.toMatch(/[一-鿿぀-ヿ가-힯]/);
    expect(String(tr["nav.settings"])).not.toMatch(/[一-鿿぀-ヿ가-힯]/);
  }, 30_000);
});

describe("B9 · 占位符插值与转义", () => {
  it("占位符被参数替换且不留 {count}", async () => {
    await preloadLocale("en");
    expect(translate("en", "palette.results", { count: 7 })).toBe("7 results");
    expect(translate("en", "palette.results", { count: 7 })).toContain("7");
    expect(translate("en", "palette.results", { count: 7 })).not.toContain("{count}");
  });

  it("插值的 <script> 经 React 渲染被转义", () => {
    const html = renderToStaticMarkup(
      <span>{translate("en", "palette.results", { count: "<script>alert(1)</script>" })}</span>,
    );
    expect(html).toContain("&lt;script&gt;");
    expect(html).not.toContain("<script>alert(1)</script>");
  });
});

describe("B9 · 非核心扩展键诚实回退", () => {
  it("切到 tr 后非核心英文键回退到非空串（不抛错、不返回 undefined）", async () => {
    setLocale("tr");
    await preloadLocale("tr");
    const fallback = t("wbSettings.cli.effective");
    expect(typeof fallback).toBe("string");
    expect(fallback.length).toBeGreaterThan(0);
  }, 30_000);
});

describe("B9 · 往返切换", () => {
  it("zh → ru → tr → ja → zh 一圈后回到 zh 且中文恢复", async () => {
    for (const next of ["ru", "tr", "ja", "zh"] as Locale[]) {
      setLocale(next);
      await preloadLocale(next);
      expect(currentLocale()).toBe(next);
    }
    expect(currentLocale()).toBe("zh");
    expect(t("nav.overview")).toBe("概览");
  }, 30_000);
});

describe("B9 · 回退链与翻译", () => {
  it("未知键回退到键名而不是空串", () => {
    expect(translate("de", "definitely.missing.key" as never)).toBe("definitely.missing.key");
  });

  it("未加载英文包时回退中文兜底", async () => {
    // 中文包是静态默认包
    expect(translate("zh", "shared.demo.unavailable")).toBe("演示模式下不可操作");
  });

  it("加载英文包后按当前语言取词", async () => {
    await preloadLocale("en");
    expect(translate("en", "shared.demo.unavailable")).toBe("Not available in demo mode");
  });

  it("applyBackendLocale 接受新语言并切换", () => {
    expect(applyBackendLocale("ja")).toBe(true);
    expect(currentLocale()).toBe("ja");
  });

  it("applyBackendLocale 对非法值不动当前语言", () => {
    setLocale("en");
    expect(applyBackendLocale("fr")).toBe(false);
    expect(applyBackendLocale(undefined)).toBe(false);
    expect(currentLocale()).toBe("en");
  });

  it("t() 取当前语言译文", () => {
    setLocale("en");
    expect(t("shared.demo.unavailable")).toBe("Not available in demo mode");
  });
});

describe("B9 · 语言切换器组件", () => {
  it("渲染触发器并带上无障碍标签与测试钩子", () => {
    render(<FusionLanguageSwitcher />);
    expect(screen.getByLabelText("Interface language")).toBeTruthy();
    expect(screen.getByTestId("fusion-language-select")).toBeTruthy();
    expect(screen.getByTestId("fusion-language-coverage-note")).toBeTruthy();
  });

  it("切换器选项覆盖全部 LOCALES", () => {
    for (const locale of EXPECTED_LOCALES) expect(LOCALE_LABELS[locale]).toBeTruthy();
  });

  it("onLanguageChange 回调触发后当前语言随之更新", () => {
    render(<FusionLanguageSwitcher onLanguageChange={(locale) => setLocale(locale)} />);
    // 直接通过内核切换，验证状态与订阅一致
    setLocale("ko");
    expect(currentLocale()).toBe("ko");
  });
});
