// @vitest-environment jsdom
// B3 首选终端设置对话框：选项 / 草稿 / 保存回调 / 错误与关闭态。
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SessionTerminalSettingsDialog, TERMINAL_OPTIONS } from "./SessionDialogs";

afterEach(() => cleanup());

describe("SessionTerminalSettingsDialog", () => {
  it("提供 自动/wt/powershell/cmd 四个中文选项，且初始值选中", () => {
    const onSave = vi.fn();
    render(
      <SessionTerminalSettingsDialog
        open
        value="wt"
        saving={false}
        error={null}
        onClose={vi.fn()}
        onSave={onSave}
      />,
    );
    expect(TERMINAL_OPTIONS.map((o) => o.value)).toEqual(["", "wt", "powershell", "cmd"]);
    expect(screen.getByText("自动选择")).toBeTruthy();
    expect(screen.getByText("Windows Terminal")).toBeTruthy();
    expect(screen.getByText("PowerShell")).toBeTruthy();
    expect(screen.getByText("命令提示符（cmd）")).toBeTruthy();
    const wt = document.querySelector('input[value="wt"]') as HTMLInputElement;
    expect(wt.checked).toBe(true);
  });

  it("切换选项后点保存，回调携带新值", () => {
    const onSave = vi.fn();
    render(
      <SessionTerminalSettingsDialog open value="" saving={false} error={null} onClose={vi.fn()} onSave={onSave} />,
    );
    const ps = document.querySelector('input[value="powershell"]') as HTMLInputElement;
    fireEvent.click(ps);
    expect(ps.checked).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    expect(onSave).toHaveBeenCalledWith("powershell");
  });

  it("保存中禁用按钮并显示错误文案", () => {
    render(
      <SessionTerminalSettingsDialog
        open
        value="cmd"
        saving
        error="后端未就绪"
        onClose={vi.fn()}
        onSave={vi.fn()}
      />,
    );
    const savingButton = screen.getByRole("button", { name: "保存中…" }) as HTMLButtonElement;
    expect(savingButton.disabled).toBe(true);
    expect(screen.getByText(/保存失败：后端未就绪/)).toBeTruthy();
  });

  it("open=false 时不渲染", () => {
    const { container } = render(
      <SessionTerminalSettingsDialog open={false} value="" saving={false} error={null} onClose={vi.fn()} onSave={vi.fn()} />,
    );
    expect(container.querySelector(".sm-modal-overlay")).toBeNull();
  });
});
