// B8 · 信任安全页融合面板测试：静态 markup 断言 + 口令校验 / 风险识别 / 导入守卫纯逻辑。
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

vi.mock("@/lib/api/fusion-wave4", () => ({
  fusionDeeplinkImportPreview: vi.fn(),
}));
vi.mock("@/lib/api/fusion-wave56", () => ({
  fusionDataMovePrecheckPreview: vi.fn(),
  fusionTxnJournalSelftest: vi.fn(),
}));
vi.mock("@/lib/api/fusion-exec", () => ({
  fusionExecBackupOpen: vi.fn(),
  fusionExecBackupSeal: vi.fn(),
  fusionExecProviderImport: vi.fn(),
}));

import { FusionTrustWorkbench } from "../features/fusion/trust/FusionTrustWorkbench";
import {
  formatBackupResult,
  inspectDeeplinkPreview,
  providerImportArgs,
  summarizeDataMove,
  summarizeJournal,
  validateBackupPassword,
} from "../features/fusion/trust/trust-logic";

function renderMarkup(): string {
  return renderToStaticMarkup(createElement(FusionTrustWorkbench));
}

describe("B8 · FusionTrustWorkbench 静态 markup", () => {
  it("渲染面板容器与标题", () => {
    const html = renderMarkup();
    expect(html).toContain('data-testid="fusion-trust-workbench"');
    expect(html).toContain("融合安全 · 深链导入 / 加密备份 / 搬迁预检");
  });

  it("深链输入框带默认示例链接（textarea 内容在完整 markup 中）", () => {
    const html = renderMarkup();
    expect(html).toContain('data-testid="fusion-trust-deeplink-input"');
    expect(html).toContain("ccswitch://v1/import?resource=providers");
  });

  it("预览 / 导入按钮就位", () => {
    const html = renderMarkup();
    expect(html).toContain('data-testid="fusion-trust-deeplink-preview-btn"');
    expect(html).toContain('data-testid="fusion-trust-deeplink-import-btn"');
  });

  it("加密备份与搬迁预检 Tab 触发器就位", () => {
    const html = renderMarkup();
    expect(html).toContain("加密备份与恢复");
    expect(html).toContain("搬迁与日志预检");
  });
});

describe("B8 · 备份口令校验", () => {
  it("短于 8 位口令不通过", () => {
    const check = validateBackupPassword("short12");
    expect(check.ok).toBe(false);
    expect(check.reason).toContain("至少 8 位");
  });

  it("8 位及以上口令通过", () => {
    expect(validateBackupPassword("long-enough-123").ok).toBe(true);
    expect(validateBackupPassword("12345678").ok).toBe(true);
  });

  it("空口令不通过", () => {
    expect(validateBackupPassword("").ok).toBe(false);
  });
});

describe("B8 · 深链预览风险识别", () => {
  it("携带 command 字段时标记 hasRisk 并提取命令", () => {
    const inspection = inspectDeeplinkPreview({
      ok: true,
      providerName: "risky",
      command: "npm install evil",
    });
    expect(inspection.hasRisk).toBe(true);
    expect(inspection.command).toBe("npm install evil");
  });

  it("干净配置预览不标记风险", () => {
    const inspection = inspectDeeplinkPreview({ ok: true, providerName: "demo-provider" });
    expect(inspection.hasRisk).toBe(false);
    expect(inspection.command).toBeNull();
  });

  it("文本中出现 shell 命令关键字也标记风险", () => {
    const inspection = inspectDeeplinkPreview({ ok: true, note: "contains bash -c in config" });
    expect(inspection.hasRisk).toBe(true);
  });
});

describe("B8 · 供应商导入参数守卫", () => {
  it("未确认步骤返回 null（绝不产生执行参数）", () => {
    expect(providerImportArgs("ccswitch://x", false)).toBeNull();
  });

  it("确认后保留原始深链并带 confirm:true，overwrite 默认 false", () => {
    const args = providerImportArgs("ccswitch://v1/import?x=1", true);
    expect(args).toEqual({ deeplink: "ccswitch://v1/import?x=1", overwrite: false, confirm: true });
  });

  it("显式 overwrite=true 时透传", () => {
    const args = providerImportArgs("ccswitch://v1/import?x=2", true, true);
    expect(args?.overwrite).toBe(true);
  });
});

describe("B8 · 备份结果格式化与搬迁摘要", () => {
  it("formatBackupResult 摘要不含口令字段，抽取字节与成员数", () => {
    const result = formatBackupResult({
      ok: true,
      bytes: 4096,
      members: 3,
      password: "should-not-appear",
    });
    expect(result.ok).toBe(true);
    expect(result.summary).toContain("4096");
    expect(result.summary).toContain("3");
    expect(JSON.stringify(result.raw)).not.toContain("should-not-appear");
    expect(JSON.stringify(result.raw)).not.toContain("password");
  });

  it("formatBackupResult 失败时回显错误且不出现口令", () => {
    const result = formatBackupResult({ ok: false, error: "wrong passphrase", openPassword: "abc" });
    expect(result.ok).toBe(false);
    expect(result.summary).toBe("wrong passphrase");
    expect(JSON.stringify(result.raw)).not.toContain("abc");
    expect(JSON.stringify(result.raw)).not.toContain("openPassword");
  });

  it("summarizeDataMove 抽取存在性与冲突数", () => {
    const s = summarizeDataMove({ sourceExists: true, destExists: false, conflicts: 1 });
    expect(s.sourceExists).toBe(true);
    expect(s.destExists).toBe(false);
    expect(s.conflicts).toBe(1);
  });

  it("summarizeJournal 抽取自检结果与备注", () => {
    const s = summarizeJournal({ ok: true, note: "journal intact" });
    expect(s.ok).toBe(true);
    expect(s.note).toBe("journal intact");
  });
});
