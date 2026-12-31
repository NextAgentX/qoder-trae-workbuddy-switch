// W8-B7 · 配置面板测试（node 环境）：renderToStaticMarkup 标记断言 + config-logic 预检 / 两段式流断言。
// 关键断言：未二次确认不调用执行接口；预检失败不调用；执行接口参数严格带 confirm: true。

import { describe, expect, it, vi, beforeEach } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";

vi.mock("@/lib/api/fusion-wave4", () => ({
  fusionYamlMergePreview: vi.fn(),
  fusionSchemaSafetyCheck: vi.fn(),
}));
vi.mock("@/lib/api/fusion-exec", () => ({
  fusionExecConfigApply: vi.fn(),
  fusionExecModeSwitch: vi.fn(),
}));

import { FusionConfigPanel } from "../features/fusion/config/FusionConfigPanel";
import {
  CONFIG_MODES,
  buildConfigPreviewSummary,
  isValidTargetRelativePath,
  runConfigApplyFlow,
  runConfigPreviewFlow,
  runModeSwitchFlow,
  type ConfigExecApi,
  type FusionExecEnvelope,
} from "../features/fusion/config/config-logic";

const execApi = (overrides: Partial<ConfigExecApi> = {}): ConfigExecApi => ({
  applyConfigApply: vi.fn(),
  execModeSwitch: vi.fn(),
  ...overrides,
});

const okEnvelope: FusionExecEnvelope = { ok: true, confirmed: true };

describe("FusionConfigPanel · SSR 标记渲染", () => {
  it("渲染面板标题与三个受控 Tab", () => {
    const html = renderToStaticMarkup(<FusionConfigPanel />);
    expect(html).toContain("融合配置与事务下发");
    expect(html).toContain('data-testid="fusion-config-tabs"');
    expect(html).toContain('data-testid="fusion-config-tab-apply"');
    expect(html).toContain('data-testid="fusion-config-tab-precheck"');
    expect(html).toContain('data-testid="fusion-config-tab-mode"');
  });

  it("下发区渲染目标根 / 文件 JSON / 预览与写入按钮", () => {
    const html = renderToStaticMarkup(<FusionConfigPanel />);
    expect(html).toContain('data-testid="fusion-config-target-root"');
    expect(html).toContain("fusion-sandbox/claude");
    expect(html).toContain('data-testid="fusion-config-files"');
    expect(html).toContain('data-testid="fusion-config-preview-button"');
    expect(html).toContain("生成写入预览");
    expect(html).toContain('data-testid="fusion-config-apply-button"');
    expect(html).toContain("确认执行事务写入");
  });

  it("预检区渲染格式触发器 / 文本框 / 两个预检按钮", () => {
    const html = renderToStaticMarkup(<FusionConfigPanel />);
    expect(html).toContain('data-testid="fusion-config-precheck-format-trigger"');
    expect(html).toContain('data-testid="fusion-config-precheck-text"');
    expect(html).toContain('data-testid="fusion-config-precheck-yaml-button"');
    expect(html).toContain("YAML 合并预检");
    expect(html).toContain('data-testid="fusion-config-precheck-schema-button"');
    expect(html).toContain("Schema 安全预检");
  });

  it("模式区渲染应用 / 模式触发器 / 代理路由 / 切换按钮", () => {
    const html = renderToStaticMarkup(<FusionConfigPanel />);
    expect(html).toContain('data-testid="fusion-config-mode-app"');
    expect(html).toContain('data-testid="fusion-config-mode-trigger"');
    expect(html).toContain('data-testid="fusion-config-proxy-route"');
    expect(html).toContain('data-testid="fusion-config-switch-button"');
    expect(html).toContain("切换运行模式");
  });

  it("模式枚举为 direct / proxy", () => {
    expect(CONFIG_MODES).toEqual(["direct", "proxy"]);
  });
});

describe("config-logic · 路径与预检", () => {
  it("isValidTargetRelativePath：合法相对路径通过，越界路径拒绝", () => {
    expect(isValidTargetRelativePath("fusion-sandbox/claude")).toBe(true);
    expect(isValidTargetRelativePath("settings.json")).toBe(true);
    expect(isValidTargetRelativePath("")).toBe(false);
    expect(isValidTargetRelativePath("../secret")).toBe(false);
    expect(isValidTargetRelativePath("a/../../b")).toBe(false);
    expect(isValidTargetRelativePath("/etc/passwd")).toBe(false);
    expect(isValidTargetRelativePath("C:/Users/x")).toBe(false);
  });

  it("buildConfigPreviewSummary：目标根非法时本地拦截", () => {
    const summary = buildConfigPreviewSummary("[]", "../escape");
    expect(summary.ok).toBe(false);
    expect(summary.error).toContain("相对路径");
  });

  it("buildConfigPreviewSummary：JSON 语法错误拦截", () => {
    const summary = buildConfigPreviewSummary("{not-json", "fusion-sandbox/claude");
    expect(summary.ok).toBe(false);
    expect(summary.error).toContain("JSON 解析失败");
  });

  it("buildConfigPreviewSummary：顶层非数组拦截", () => {
    const summary = buildConfigPreviewSummary('{"path":"settings.json"}', "fusion-sandbox/claude");
    expect(summary.ok).toBe(false);
    expect(summary.error).toContain("JSON 数组");
  });

  it("buildConfigPreviewSummary：文件路径含 .. 拦截", () => {
    const summary = buildConfigPreviewSummary(
      '[{"path":"../settings.json","content":"{}"}]',
      "fusion-sandbox/claude",
    );
    expect(summary.ok).toBe(false);
    expect(summary.error).toContain("文件路径非法");
  });

  it("buildConfigPreviewSummary：合法文件列表返回文件数与路径", () => {
    const summary = buildConfigPreviewSummary(
      '[{"path":"settings.json","content":"{}"},{"path":"env.json","content":"{}"}]',
      "fusion-sandbox/claude",
    );
    expect(summary.ok).toBe(true);
    expect(summary.fileCount).toBe(2);
    expect(summary.files).toEqual(["settings.json", "env.json"]);
  });
});

describe("config-logic · 两段式事务下发流", () => {
  beforeEach(() => vi.clearAllMocks());

  const validFiles = '[{"path":"settings.json","content":"{}"}]';
  const input = { filesJson: validFiles, targetRoot: "fusion-sandbox/claude" };
  const file = { path: "settings.json", bytes: 2, action: "create", beforeSha256: null, afterSha256: "a".repeat(64) };
  const plan = { ...input, planId: "ticket", demo: false, files: [{ ...file, before: null, after: file.afterSha256 }] };
  const receipt = { ...okEnvelope, applied: true, planId: "ticket", targetRoot: input.targetRoot,
    writtenCount: 1, files: [{ ...file, readbackSha256: file.afterSha256 }] };

  it("预览和执行使用同一个接口；无计划或目标、内容过期一律拦截", async () => {
    const api = execApi({ applyConfigApply: vi.fn(async () => ({ ok: true, confirmed: false, applied: false,
      preview: { targetRoot: input.targetRoot, planId: "ticket", files: [file] } })) });
    const preview = await runConfigPreviewFlow(input, api);
    expect(api.applyConfigApply).toHaveBeenCalledWith({ ...input, confirm: false });
    expect(preview.plan?.planId).toBe("ticket");
    expect((await runConfigApplyFlow(api, input, { confirmed: true })).ok).toBe(false);
    for (const changed of [{ ...input, targetRoot: "fusion-sandbox/other" }, { ...input, filesJson: validFiles + " " }]) {
      expect((await runConfigApplyFlow(api, changed, { confirmed: true, plan: preview.plan })).ok).toBe(false);
    }
    expect(api.applyConfigApply).toHaveBeenCalledTimes(1);
  });

  it("缺失回读或回读与计划不符不得报成功", async () => {
    for (const response of [okEnvelope, { ...receipt, files: [{ ...file, readbackSha256: "wrong" }] }]) {
      const api = execApi({ applyConfigApply: vi.fn(async () => response) });
      expect((await runConfigApplyFlow(api, input, { confirmed: true, plan })).ok).toBe(false);
    }
  });

  it("预检失败：不调用执行接口，返回错误", async () => {
    const api = execApi();
    const result = await runConfigApplyFlow(api, { filesJson: "[]", targetRoot: "../escape" }, { confirmed: true });
    expect(api.applyConfigApply).not.toHaveBeenCalled();
    expect(result.ok).toBe(false);
    expect(result.error).toContain("相对路径");
  });

  it("未二次确认：不调用执行接口，返回「未确认，未写入」", async () => {
    const api = execApi();
    const result = await runConfigApplyFlow(api, { filesJson: validFiles, targetRoot: "fusion-sandbox/claude" }, { confirmed: false });
    expect(api.applyConfigApply).not.toHaveBeenCalled();
    expect(result.ok).toBe(false);
    expect(result.confirmed).toBe(false);
    expect(result.error).toBe("未确认，未写入");
  });

  it("确认后调用执行接口，参数严格带 confirm: true", async () => {
    const api = execApi({ applyConfigApply: vi.fn(async () => receipt) });
    const result = await runConfigApplyFlow(api, input, { confirmed: true, plan });
    expect(api.applyConfigApply).toHaveBeenCalledTimes(1);
    expect(api.applyConfigApply).toHaveBeenCalledWith({
      filesJson: validFiles,
      targetRoot: "fusion-sandbox/claude",
      planId: "ticket",
      confirm: true,
    });
    expect(result.ok).toBe(true);
    expect(result.confirmed).toBe(true);
  });

  it("信封 ok:false 时判失败并透传错误", async () => {
    const api = execApi({
      applyConfigApply: vi.fn(async () => ({ ok: false, error: "落盘被拒" })),
    });
    const result = await runConfigApplyFlow(api, input, { confirmed: true, plan });
    expect(result.ok).toBe(false);
    expect(result.error).toBe("落盘被拒");
  });

  it("信封 confirmed:false 时判「未确认，未写入」", async () => {
    const api = execApi({
      applyConfigApply: vi.fn(async () => ({ ok: true, confirmed: false })),
    });
    const result = await runConfigApplyFlow(api, input, { confirmed: true, plan });
    expect(result.ok).toBe(false);
    expect(result.error).toBe("未确认，未写入");
  });

  it("执行接口抛错时归一化错误且不抛异常", async () => {
    const api = execApi({
      applyConfigApply: vi.fn(async () => { throw new Error("磁盘已满"); }),
    });
    const result = await runConfigApplyFlow(api, input, { confirmed: true, plan });
    expect(result.ok).toBe(false);
    expect(result.error).toBe("磁盘已满");
  });
});

describe("config-logic · 模式切换流", () => {
  beforeEach(() => vi.clearAllMocks());

  it("应用名为空：本地拦截，不调用执行接口", async () => {
    const api = execApi();
    const result = await runModeSwitchFlow(api, { app: "  ", mode: "direct" }, { confirmed: true });
    expect(api.execModeSwitch).not.toHaveBeenCalled();
    expect(result.error).toBe("应用名不能为空");
  });

  it("未二次确认：不调用执行接口", async () => {
    const api = execApi();
    const result = await runModeSwitchFlow(api, { app: "claude", mode: "proxy", proxyRoute: "coding" }, { confirmed: false });
    expect(api.execModeSwitch).not.toHaveBeenCalled();
    expect(result.error).toBe("未确认，未切换");
  });

  it("确认后调用执行接口，参数严格带 confirm: true 与代理路由", async () => {
    const api = execApi({ execModeSwitch: vi.fn(async () => okEnvelope) });
    const result = await runModeSwitchFlow(api, { app: "claude", mode: "proxy", proxyRoute: "coding" }, { confirmed: true });
    expect(api.execModeSwitch).toHaveBeenCalledTimes(1);
    expect(api.execModeSwitch).toHaveBeenCalledWith({
      app: "claude",
      mode: "proxy",
      proxyRoute: "coding",
      confirm: true,
    });
    expect(result.ok).toBe(true);
  });

  it("代理路由为空时透传 undefined", async () => {
    const api = execApi({ execModeSwitch: vi.fn(async () => okEnvelope) });
    await runModeSwitchFlow(api, { app: "claude", mode: "direct", proxyRoute: "  " }, { confirmed: true });
    expect(api.execModeSwitch).toHaveBeenCalledWith({
      app: "claude",
      mode: "direct",
      proxyRoute: undefined,
      confirm: true,
    });
  });

  it("信封 ok:false 时判失败并透传错误", async () => {
    const api = execApi({
      execModeSwitch: vi.fn(async () => ({ ok: false, error: "客户端文件占用" })),
    });
    const result = await runModeSwitchFlow(api, { app: "claude", mode: "direct" }, { confirmed: true });
    expect(result.ok).toBe(false);
    expect(result.error).toBe("客户端文件占用");
  });
});
