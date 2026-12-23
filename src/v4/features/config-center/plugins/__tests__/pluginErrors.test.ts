import { describe, expect, it } from "vitest";

import {
  PLUGIN_AUTH_REQUIRED,
  PLUGIN_CLI_NOT_INSTALLED,
  PLUGIN_IN_USE,
  PLUGIN_LOGIN_COMMAND,
  PLUGIN_NEEDS_TERMINAL_CONFIRM,
  PLUGIN_UPDATE_NEEDS_REINSTALL,
  PLUGIN_UPDATE_UNSUPPORTED_SOURCE,
  describePluginError,
} from "../pluginErrors";

const claude = { id: "claude", label: "Claude Code", cli: "claude" };
const agy = { id: "agy", label: "Antigravity", cli: "agy" };
const mcode = { id: "mcode", label: "MiniMax Code", cli: "mcode" };

describe("describePluginError", () => {
  it("把 CLI 缺失错误码翻译成带客户端命令名的提示", () => {
    const text = describePluginError(PLUGIN_CLI_NOT_INSTALLED, claude);
    expect(text).toContain("claude");
    expect(text).toContain("Claude Code");
    expect(text).not.toBe(PLUGIN_CLI_NOT_INSTALLED);
  });

  it("终端确认提示带安装命令", () => {
    const text = describePluginError(PLUGIN_NEEDS_TERMINAL_CONFIRM, claude, "pdf@official");
    expect(text).toContain("claude plugin install pdf@official");
    expect(describePluginError(PLUGIN_NEEDS_TERMINAL_CONFIRM, claude)).toContain("claude plugin install <插件>");
  });

  it("占用、重装与来源不支持提示", () => {
    expect(describePluginError(PLUGIN_IN_USE, agy)).toContain("Antigravity / agy");
    expect(describePluginError(PLUGIN_UPDATE_NEEDS_REINSTALL, agy)).toContain("重新安装");
    expect(describePluginError(PLUGIN_UPDATE_UNSUPPORTED_SOURCE, agy)).toContain("agy plugin install");
  });

  it("登录提示按客户端给登录命令，默认 <cli> login", () => {
    expect(PLUGIN_LOGIN_COMMAND.mcode).toBe("mcode login");
    expect(describePluginError(PLUGIN_AUTH_REQUIRED, mcode)).toContain("mcode login");
    expect(describePluginError(PLUGIN_AUTH_REQUIRED, claude)).toContain("claude login");
  });

  it("未识别的错误原样返回", () => {
    expect(describePluginError("some CLI failure\nmore detail", claude)).toBe("some CLI failure\nmore detail");
  });
});