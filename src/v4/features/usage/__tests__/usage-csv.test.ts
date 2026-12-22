import { describe, expect, it, vi } from "vitest";

import type { RequestLog } from "@/lib/api/usage-stats";
import {
  csvEscape,
  fetchAllUsageLogs,
  logsToCsv,
  usageLogsCsvFilename,
  type FetchAllLogsPage,
} from "../usage-csv";

function log(over: Partial<RequestLog> = {}): RequestLog {
  return {
    requestId: "r1",
    providerId: "p1",
    appType: "claude",
    model: "claude-sonnet-5",
    inputTokens: 100,
    outputTokens: 50,
    cacheReadTokens: 0,
    cacheCreationTokens: 0,
    totalCostUsd: "0.012345",
    statusCode: 200,
    createdAt: Date.UTC(2026, 11, 20, 8, 30, 0),
    ...over,
  };
}

describe("csvEscape", () => {
  it("普通值原样输出；逗号 / 引号 / 换行按 RFC4180 包裹并双写引号", () => {
    expect(csvEscape("abc")).toBe("abc");
    expect(csvEscape("a,b")).toBe('"a,b"');
    expect(csvEscape('say "hi"')).toBe('"say ""hi"""');
    expect(csvEscape("line1\nline2")).toBe('"line1\nline2"');
    expect(csvEscape(null)).toBe("");
    expect(csvEscape(123)).toBe("123");
  });
});

describe("logsToCsv", () => {
  it("空数组只输出表头", () => {
    const csv = logsToCsv([]);
    expect(csv.split("\r\n")).toHaveLength(1);
    expect(csv).toContain("模型");
    expect(csv).toContain("成本USD");
  });

  it("每行按列输出，时间转 ISO，错误信息中的逗号被转义", () => {
    const csv = logsToCsv([
      log(),
      log({ requestId: "r2", statusCode: 500, errorMessage: "500 Internal, Server Error" }),
    ]);
    const lines = csv.split("\r\n");
    expect(lines).toHaveLength(3);
    expect(lines[1]).toContain("claude-sonnet-5");
    expect(lines[1]).toContain("2026-12-20T08:30:00.000Z");
    expect(lines[2]).toContain('"500 Internal, Server Error"');
  });
});

describe("usageLogsCsvFilename", () => {
  it("输出 usage-logs-YYYYMMDD.csv（本地日期补零）", () => {
    const name = usageLogsCsvFilename(new Date(2026, 0, 5));
    expect(name).toBe("usage-logs-20260105.csv");
  });
});

describe("fetchAllUsageLogs 全量循环分页", () => {
  function page(ids: string[], total?: number, hasMore?: boolean): FetchAllLogsPage {
    return { data: ids.map((id) => log({ requestId: id })), total, hasMore };
  }

  it("按 offset/limit 循环到 hasMore=false，累计全部行并回报 total", async () => {
    const fetchPage = vi
      .fn()
      .mockResolvedValueOnce(page(["r1", "r2"], 5, true))
      .mockResolvedValueOnce(page(["r3", "r4"], 5, true))
      .mockResolvedValueOnce(page(["r5"], 5, false));
    const progress: number[] = [];

    const result = await fetchAllUsageLogs({
      fetchPage,
      pageSize: 2,
      onProgress: (loaded) => progress.push(loaded),
    });

    expect(fetchPage.mock.calls.map((c) => c[0])).toEqual([0, 2, 4]);
    expect(result.rows.map((r) => r.requestId)).toEqual(["r1", "r2", "r3", "r4", "r5"]);
    expect(result.total).toBe(5);
    expect(result.truncated).toBe(false);
    expect(result.failed).toBe(false);
    expect(progress).toEqual([2, 4, 5]);
  });

  it("无 hasMore 时按 rows>=total 停止；空页也停止", async () => {
    const fetchPage = vi
      .fn()
      .mockResolvedValueOnce(page(["r1", "r2"], 3))
      .mockResolvedValueOnce(page(["r3"], 3));
    const result = await fetchAllUsageLogs({ fetchPage, pageSize: 2 });
    expect(result.rows).toHaveLength(3);
    expect(fetchPage).toHaveBeenCalledTimes(2);

    const emptyFetch = vi.fn().mockResolvedValueOnce(page([], 0, false));
    const emptyResult = await fetchAllUsageLogs({ fetchPage: emptyFetch, pageSize: 2 });
    expect(emptyResult.rows).toEqual([]);
  });

  it("命中 maxRows 上限时截断到上限并标记 truncated", async () => {
    const fetchPage = vi
      .fn()
      .mockResolvedValueOnce(page(["r1", "r2"], 100, true))
      .mockResolvedValueOnce(page(["r3", "r4"], 100, true));
    const result = await fetchAllUsageLogs({ fetchPage, pageSize: 2, maxRows: 3 });
    expect(result.rows).toHaveLength(3);
    expect(result.truncated).toBe(true);
  });

  it("命中 maxPages 上限时停止并标记 truncated", async () => {
    const fetchPage = vi.fn().mockResolvedValue(page(["r1", "r2"], 100, true));
    const result = await fetchAllUsageLogs({ fetchPage, pageSize: 2, maxPages: 2 });
    expect(fetchPage).toHaveBeenCalledTimes(2);
    expect(result.rows).toHaveLength(4);
    expect(result.truncated).toBe(true);
  });

  it("某页请求失败：保留失败前已拉数据，failed=true 且不抛错", async () => {
    const fetchPage = vi
      .fn()
      .mockResolvedValueOnce(page(["r1", "r2"], 10, true))
      .mockRejectedValueOnce(new Error("network down"));
    const result = await fetchAllUsageLogs({ fetchPage, pageSize: 2 });
    expect(result.failed).toBe(true);
    expect(result.truncated).toBe(false);
    expect(result.rows.map((r) => r.requestId)).toEqual(["r1", "r2"]);
  });
});
