import { describe, expect, it } from "vitest";

import {
  buildSpeedtestUrls,
  describeReachability,
  summarizeSpeedtest,
} from "./providers-probe";

describe("buildSpeedtestUrls · O1 测速端点构造", () => {
  it("trim 后返回单端点；空白 Base URL 返回空数组", () => {
    expect(buildSpeedtestUrls("https://api.x.com/v1")).toEqual(["https://api.x.com/v1"]);
    expect(buildSpeedtestUrls("  https://api.x.com/v1  ")).toEqual(["https://api.x.com/v1"]);
    expect(buildSpeedtestUrls("")).toEqual([]);
    expect(buildSpeedtestUrls("   ")).toEqual([]);
  });
});

describe("summarizeSpeedtest · O1 结果汇总", () => {
  it("全部成功：计数、最快/最慢延迟与中文摘要", () => {
    const summary = summarizeSpeedtest([
      { url: "a", latencyMs: 120, status: 200 },
      { url: "b", latencyMs: 300, status: 200 },
    ]);
    expect(summary.total).toBe(2);
    expect(summary.okCount).toBe(2);
    expect(summary.failedCount).toBe(0);
    expect(summary.bestLatencyMs).toBe(120);
    expect(summary.worstLatencyMs).toBe(300);
    expect(summary.text).toContain("全部可达");
    expect(summary.text).toContain("120 ms");
  });

  it("混合成功/失败：按成功数汇总；全失败给出失败文案", () => {
    const mixed = summarizeSpeedtest([
      { url: "a", latencyMs: 100, status: 200 },
      { url: "b", error: "请求超时" },
    ]);
    expect(mixed.okCount).toBe(1);
    expect(mixed.failedCount).toBe(1);
    expect(mixed.text).toContain("1/2");

    const allFailed = summarizeSpeedtest([{ url: "b", error: "连接失败" }]);
    expect(allFailed.okCount).toBe(0);
    expect(allFailed.text).toContain("全部失败");
  });

  it("空结果给出诚实空态文案", () => {
    expect(summarizeSpeedtest([]).text).toBe("无测速端点");
  });
});

describe("describeReachability · O2 探活展示映射", () => {
  it("operational 为 ok；degraded 为 warn 且提示较慢", () => {
    const ok = describeReachability({
      status: "operational",
      success: true,
      message: "可达（HTTP 200）",
      responseTimeMs: 80,
      httpStatus: 200,
    });
    expect(ok.tone).toBe("ok");
    expect(ok.text).toContain("HTTP 200");

    const slow = describeReachability({
      status: "degraded",
      success: true,
      message: "可达（HTTP 200）",
      responseTimeMs: 7000,
      httpStatus: 200,
    });
    expect(slow.tone).toBe("warn");
    expect(slow.text).toContain("较慢");
  });

  it("失败为 bad；webui 降级为 warn", () => {
    const failed = describeReachability({
      status: "failed",
      success: false,
      message: "请求超时",
      errorKind: "timeout",
    });
    expect(failed.tone).toBe("bad");
    expect(failed.text).toBe("请求超时");

    const unsupported = describeReachability({
      status: "failed",
      success: false,
      message: "WebUI 暂不支持连通探活，请使用桌面端",
      unsupported: true,
    });
    expect(unsupported.tone).toBe("warn");
    expect(unsupported.text).toContain("WebUI");
  });
});
