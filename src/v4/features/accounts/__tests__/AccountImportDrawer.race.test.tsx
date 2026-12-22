// @vitest-environment jsdom
// B5 补测 A2-10：AccountImportDrawer 校验预览的请求序号守卫。
// 连续两次经文件选择器触发预览（解析中可再次触发），无论旧响应先到还是后到，
// 过期响应都必须被丢弃，最终 UI 只展示最后一次（seq 最新）的预览结果。

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { AccountImportDrawer } from "../AccountImportDrawer";

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn(), message: vi.fn(), warning: vi.fn() },
}));

const apiMocks = vi.hoisted(() => ({
  isDemoMode: vi.fn(() => false),
  isWebui: vi.fn(() => true),
  asError: vi.fn((e: unknown) => (e instanceof Error ? e.message : String(e))),
  previewImportAccounts: vi.fn(),
  importAccounts: vi.fn(async () => ({ ok: true, imported: 0, skipped: 0, overwritten: 0 })),
}));

// 不使用 vi.importActual("@/lib/api")：B4 在途的 screenshot-demo.ts 注释存在语法错误，
// 会连带 transform 失败；本抽屉只用到下列 api，自包含 mock 即可。
vi.mock("@/lib/api", () => ({ ...apiMocks }));

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

/** 假 FileReader：readAsText 后以微任务异步回调 onload，result 取文件上挂的 __buddyText。 */
class FakeFileReader {
  result: string | null = null;
  // 测试桩不模拟 FileReader 的 this 绑定，去掉 this 形参以避免 TS2684。
  onload: ((ev: ProgressEvent<FileReader>) => unknown) | null = null;
  onerror: ((ev: ProgressEvent<FileReader>) => unknown) | null = null;
  readAsText(file: File) {
    const text = (file as File & { __buddyText?: string }).__buddyText ?? "{}";
    queueMicrotask(() => {
      this.result = text;
      this.onload?.({ target: { result: text } } as unknown as ProgressEvent<FileReader>);
    });
  }
}

function makeFile(name: string, text: string): File {
  const file = new File([""], name, { type: "application/json" });
  Object.defineProperty(file, "__buddyText", { value: text });
  return file;
}

function renderRace() {
  const d1 = deferred<{ accounts: Array<{ index: number; nickname: string }>; total: number }>();
  const d2 = deferred<{ accounts: Array<{ index: number; nickname: string }>; total: number }>();
  apiMocks.previewImportAccounts.mockImplementationOnce(() => d1.promise).mockImplementationOnce(() => d2.promise);

  const utils = render(<AccountImportDrawer onClose={vi.fn()} />);
  const fileInput = utils.container.querySelector('input[type="file"]') as HTMLInputElement;
  return { ...utils, fileInput, d1, d2 };
}

beforeEach(() => {
  vi.clearAllMocks();
  vi.stubGlobal("FileReader", FakeFileReader);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("AccountImportDrawer · A2-10 校验竞态序号守卫", () => {
  it("旧请求先 resolve、新请求后 resolve：旧预览被丢弃，最终展示最后一次结果", async () => {
    const { fileInput, d1, d2 } = renderRace();

    fireEvent.change(fileInput, { target: { files: [makeFile("slow.json", "SLOW_JSON")] } });
    fireEvent.change(fileInput, { target: { files: [makeFile("fast.json", "FAST_JSON")] } });

    await waitFor(() => expect(apiMocks.previewImportAccounts).toHaveBeenCalledTimes(2));
    expect(apiMocks.previewImportAccounts.mock.calls[1]?.[0]).toBe("FAST_JSON");

    // 第一个（旧 seq）先返回：必须被序号守卫丢弃。
    d1.resolve({ accounts: [{ index: 0, nickname: "旧预览-应丢弃" }], total: 1 });
    await new Promise((r) => setTimeout(r, 0));
    expect(screen.queryByText("旧预览-应丢弃")).toBeNull();

    // 第二个（最新 seq）返回：展示其预览。
    d2.resolve({ accounts: [{ index: 0, nickname: "新预览-最终展示" }], total: 1 });
    await waitFor(() => expect(screen.getByText("新预览-最终展示")).toBeTruthy());
    expect(screen.queryByText("旧预览-应丢弃")).toBeNull();
  });

  it("新请求先 resolve、旧请求后 resolve：晚到的旧响应同样不得覆盖新预览", async () => {
    const { fileInput, d1, d2 } = renderRace();

    fireEvent.change(fileInput, { target: { files: [makeFile("slow.json", "SLOW_JSON")] } });
    fireEvent.change(fileInput, { target: { files: [makeFile("fast.json", "FAST_JSON")] } });
    await waitFor(() => expect(apiMocks.previewImportAccounts).toHaveBeenCalledTimes(2));

    // 最新请求先返回并渲染。
    d2.resolve({ accounts: [{ index: 0, nickname: "新预览-先到" }], total: 1 });
    await waitFor(() => expect(screen.getByText("新预览-先到")).toBeTruthy());

    // 旧请求晚到：过期响应被丢弃，UI 保持新预览。
    d1.resolve({ accounts: [{ index: 0, nickname: "旧预览-晚到应丢弃" }], total: 1 });
    await new Promise((r) => setTimeout(r, 0));
    expect(screen.queryByText("旧预览-晚到应丢弃")).toBeNull();
    expect(screen.getByText("新预览-先到")).toBeTruthy();
  });
});
