// @vitest-environment jsdom
// 外部 Observer 卡片：读取回填、增删改、保存载荷形状与错误展示。
// 后端校验 / reload 在 gateway observability（cargo test 覆盖）；本文件只覆盖前端表单态与调用形状。

import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { argsToText, parseArgsText } from "../args-tokenizer";
import { ExternalObserversCard } from "../ExternalObserversCard";

const observersMock = vi.hoisted(() => ({
  listExternalObservers: vi.fn(async () => ({
    observers: [
      { name: "lark-webhook", command: "curl", args: ["-s", "-X"], timeoutMs: 500, enabled: true },
    ],
    pool: {} as Record<string, unknown>,
    stats: {
      totals: { sent: 1, failed: 0, dropped: 0, retried: 0 },
      observers: [{ name: "lark-webhook", sent: 1, failed: 0, dropped: 0, retried: 0 }],
    },
  })),
  saveExternalObservers: vi.fn(async (observers: unknown, pool: unknown) => ({
    observers: observers as Array<{ name: string; command: string; args: string[]; timeoutMs: number; enabled: boolean }>,
    pool: (pool ?? {}) as Record<string, unknown>,
    active: 1,
    stats: {
      totals: { sent: 1, failed: 0, dropped: 0, retried: 0 },
      observers: [{ name: "lark-webhook", sent: 1, failed: 0, dropped: 0, retried: 0 }],
    },
  })),
}));

vi.mock("@/lib/api/external-observers", () => observersMock);
vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), { success: vi.fn(), error: vi.fn() }) }));

afterEach(() => { cleanup(); vi.clearAllMocks(); });

function renderCard() {
  return render(
    <ExternalObserversCard busy={false} guardWrite={() => true} setBusy={vi.fn()} />,
  );
}

describe("ExternalObserversCard", () => {
  it("回填已保存配置，编辑命令与参数后保存载荷形状正确", async () => {
    renderCard();
    const command = (await screen.findByRole("textbox", { name: /命令/ })) as HTMLInputElement;
    expect(command.value).toBe("curl");

    fireEvent.change(command, { target: { value: "curl -s" } });
    const args = screen.getByRole("textbox", { name: /参数/ });
    fireEvent.change(args, { target: { value: "-s https://hook.example.com" } });

    fireEvent.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() => expect(observersMock.saveExternalObservers).toHaveBeenCalledTimes(1));

    const payload = observersMock.saveExternalObservers.mock.calls[0][0];
    expect(payload).toEqual([
      {
        name: "lark-webhook",
        command: "curl -s",
        args: ["-s", "https://hook.example.com"],
        timeoutMs: 500,
        enabled: true,
      },
    ]);
  });

  it("回填并展示运行期计数摘要（发送 / 失败 / 丢弃 / 重试）", async () => {
    renderCard();
    const summary = await screen.findByTestId("external-observer-stats");
    expect(summary.textContent).toContain("发送 1");
    expect(summary.textContent).toContain("失败 0");
    expect(summary.textContent).toContain("丢弃 0");
    expect(summary.textContent).toContain("重试 0");
    expect(summary.textContent).toContain("lark-webhook 1/0/0/0");
  });

  it("新增一行并删除该行后保存，载荷不含被删除的 Observer", async () => {
    renderCard();
    await screen.findByRole("textbox", { name: /名称/ });

    fireEvent.click(screen.getByRole("button", { name: "新增 Observer" }));
    const names = screen.getAllByRole("textbox", { name: /名称/ });
    expect(names.length).toBe(2);

    fireEvent.click(screen.getAllByRole("button", { name: "删除" })[1]);
    expect(screen.getAllByRole("textbox", { name: /名称/ }).length).toBe(1);

    fireEvent.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() => expect(observersMock.saveExternalObservers).toHaveBeenCalledTimes(1));
    const payload = observersMock.saveExternalObservers.mock.calls[0][0] as Array<{ name: string }>;
    expect(payload.map((item) => item.name)).toEqual(["lark-webhook"]);
  });

  it("名称留空时展示错误且不调用保存", async () => {
    renderCard();
    await screen.findByRole("textbox", { name: /名称/ });
    fireEvent.click(screen.getByRole("button", { name: "新增 Observer" }));
    fireEvent.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("名称与命令都不能为空"));
    expect(observersMock.saveExternalObservers).not.toHaveBeenCalled();
  });

  it("回填含空格的参数时加引号，保存载荷逐字保留", async () => {
    observersMock.listExternalObservers.mockResolvedValueOnce({
      observers: [
        { name: "hook", command: "curl", args: ["--data", "a b"], timeoutMs: 500, enabled: true },
      ],
      pool: {},
      stats: { totals: { sent: 0, failed: 0, dropped: 0, retried: 0 }, observers: [] },
    });
    renderCard();
    const args = (await screen.findByRole("textbox", { name: /参数/ })) as HTMLInputElement;
    // 回填序列化：含空格参数必须被引号包裹。
    expect(args.value).toBe(`--data "a b"`);

    fireEvent.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() => expect(observersMock.saveExternalObservers).toHaveBeenCalledTimes(1));
    const payload = observersMock.saveExternalObservers.mock.calls[0][0] as Array<{ args: string[] }>;
    expect(payload[0].args).toEqual(["--data", "a b"]);
  });

  it("未闭合引号时展示参数错误且不调用保存", async () => {
    renderCard();
    const args = await screen.findByRole("textbox", { name: /参数/ });
    fireEvent.change(args, { target: { value: `-s "unterminated` } });
    fireEvent.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("引号未闭合"));
    expect(observersMock.saveExternalObservers).not.toHaveBeenCalled();
  });

  it("回填共享池参数，保存时第二载荷为折叠后的 pool", async () => {
    observersMock.listExternalObservers.mockResolvedValueOnce({
      observers: [],
      pool: { workers: 3, queueCapacity: 128, maxAttempts: 2, backoffBaseMs: 40 },
      stats: { totals: { sent: 0, failed: 0, dropped: 0, retried: 0 }, observers: [] },
    });
    renderCard();
    const workers = (await screen.findByRole("textbox", { name: /worker 数/ })) as HTMLInputElement;
    expect(workers.value).toBe("3");
    const queue = screen.getByRole("textbox", { name: /队列容量/ }) as HTMLInputElement;
    expect(queue.value).toBe("128");
    const attempts = screen.getByRole("textbox", { name: /重试次数/ }) as HTMLInputElement;
    expect(attempts.value).toBe("2");
    const backoff = screen.getByRole("textbox", { name: /退避基数/ }) as HTMLInputElement;
    expect(backoff.value).toBe("40");

    fireEvent.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() => expect(observersMock.saveExternalObservers).toHaveBeenCalledTimes(1));
    const poolPayload = observersMock.saveExternalObservers.mock.calls[0][1];
    expect(poolPayload).toEqual({ workers: 3, queueCapacity: 128, maxAttempts: 2, backoffBaseMs: 40 });
  });

  it("池参数越界时展示错误且不调用保存", async () => {
    renderCard();
    await screen.findByRole("textbox", { name: /worker 数/ });
    const queue = screen.getByRole("textbox", { name: /队列容量/ });
    fireEvent.change(queue, { target: { value: "0" } });
    fireEvent.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("队列容量"));
    expect(observersMock.saveExternalObservers).not.toHaveBeenCalled();
  });

  it("worker 数留空时不提交 workers，其余走默认值", async () => {
    renderCard();
    await screen.findByRole("textbox", { name: /worker 数/ });
    fireEvent.click(screen.getByRole("button", { name: "保存配置" }));
    await waitFor(() => expect(observersMock.saveExternalObservers).toHaveBeenCalledTimes(1));
    const poolPayload = observersMock.saveExternalObservers.mock.calls[0][1] as Record<string, number>;
    expect(poolPayload.workers).toBeUndefined();
    expect(poolPayload.queueCapacity).toBe(256);
    expect(poolPayload.maxAttempts).toBe(3);
    expect(poolPayload.backoffBaseMs).toBe(20);
  });
});

describe("args-tokenizer", () => {
  it("空白分词：普通参数按空格切分", () => {
    expect(parseArgsText("-s -X POST")).toEqual(["-s", "-X", "POST"]);
  });

  it("双引号内保留空格", () => {
    expect(parseArgsText('--data "a b" --flag="x y"')).toEqual([
      "--data",
      "a b",
      "--flag=x y",
    ]);
  });

  it("单引号内保留空格且不做转义", () => {
    expect(parseArgsText("-d 'hello world'")).toEqual(["-d", "hello world"]);
  });

  it("优先解析 JSON 字符串数组", () => {
    expect(parseArgsText('["--foo", "a b", "--flag=x y"]')).toEqual([
      "--foo",
      "a b",
      "--flag=x y",
    ]);
  });

  it("反斜杠转义：引号外保留被转义的空格与字符", () => {
    expect(parseArgsText("arg\\ with\\ space \"quoted value\"")).toEqual([
      "arg with space",
      "quoted value",
    ]);
  });

  it("空输入返回空数组", () => {
    expect(parseArgsText("")).toEqual([]);
    expect(parseArgsText("   ")).toEqual([]);
  });

  it("round-trip：含空格 / 引号 / 反斜杠 / 空串的参数序列化后可还原", () => {
    const cases = [
      ["--data", "a b"],
      ['say "hi"', "C:\\temp"],
      ["", "plain", "--flag=x y"],
    ];
    for (const args of cases) {
      expect(parseArgsText(argsToText(args))).toEqual(args);
    }
  });

  it("未闭合引号抛错", () => {
    expect(() => parseArgsText('"unterminated')).toThrow(/引号未闭合/);
    expect(() => parseArgsText("'single")).toThrow(/引号未闭合/);
  });

  it("末尾悬空反斜杠抛错", () => {
    expect(() => parseArgsText("foo \\")).toThrow(/悬空转义符/);
  });
});
