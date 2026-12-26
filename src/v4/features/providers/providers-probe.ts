// §C 供应商 tab · O1 测速 / O2 可达性探活的前端纯逻辑（不依赖 React/DOM，便于 vitest）。
// 后端契约见 src/lib/api/providers.ts 的 SpeedtestResult / ReachabilityResult；
// 语义对齐 cc-switch services/speedtest.rs 与 services/stream_check.rs。
import type {
  ReachabilityResult,
  SpeedtestEndpointResult,
  StreamProbeResult,
} from "@/lib/api/providers";

/**
 * 由供应商 Base URL 构造测速端点列表。
 * 当前卡片入口只测 base 自身（host 可达性 + TTFB）；core `speedtest` 支持任意多 URL，
 * 后续若要并发测 `/v1/models` 等候选，只需扩展本函数返回值。
 */
export function buildSpeedtestUrls(baseUrl: string): string[] {
  const url = baseUrl.trim();
  if (!url) return [];
  return [url];
}

export interface SpeedtestSummary {
  total: number;
  okCount: number;
  failedCount: number;
  bestLatencyMs: number | null;
  worstLatencyMs: number | null;
  /** 面向卡片的一句话摘要（中文，无假数据）。 */
  text: string;
}

/** 汇总并发测速结果：成功端点（无 error 且有延迟）计数 + 最快/最慢延迟。 */
export function summarizeSpeedtest(
  results: readonly SpeedtestEndpointResult[],
): SpeedtestSummary {
  const latencies = results
    .map((r) => r.latencyMs)
    .filter((v): v is number => typeof v === "number" && Number.isFinite(v));
  const okCount = results.filter((r) => r.error == null && r.latencyMs != null).length;
  const failedCount = results.length - okCount;
  const bestLatencyMs = latencies.length ? Math.min(...latencies) : null;
  const worstLatencyMs = latencies.length ? Math.max(...latencies) : null;

  let text: string;
  if (results.length === 0) {
    text = "无测速端点";
  } else if (okCount === results.length) {
    text = `全部可达 · 最快 ${bestLatencyMs} ms`;
  } else if (okCount === 0) {
    text = `全部失败（${failedCount}）`;
  } else {
    text = `${okCount}/${results.length} 可达 · 最快 ${bestLatencyMs} ms`;
  }
  return { total: results.length, okCount, failedCount, bestLatencyMs, worstLatencyMs, text };
}

export interface ReachabilityDisplay {
  tone: "ok" | "warn" | "bad";
  text: string;
}

/** 把 O2 探活结果映射为卡片展示色调与文案；webui 降级结果单独标 warn。 */
export function describeReachability(result: ReachabilityResult): ReachabilityDisplay {
  if (result.unsupported) {
    return { tone: "warn", text: result.message || "WebUI 暂不支持连通探活" };
  }
  if (!result.success) {
    return { tone: "bad", text: result.message || "不可达" };
  }
  const ms = result.responseTimeMs != null ? ` · ${result.responseTimeMs} ms` : "";
  const status = result.httpStatus != null ? `HTTP ${result.httpStatus}` : "可达";
  if (result.status === "degraded") {
    return { tone: "warn", text: `可达但较慢（${status}${ms}）` };
  }
  return { tone: "ok", text: `${status}${ms}` };
}

export interface StreamProbeDisplay {
  tone: "ok" | "warn" | "bad";
  text: string;
}

/**
 * D4 把真实 SSE 流检查结果映射为卡片展示色调与文案。
 * ok=true 且 sse=true → 成功（带延迟与首个事件摘要）；HTTP 200 但非 SSE → warn；
 * 其余失败 → bad。不伪造事件内容：firstEvent 缺省时只显示「SSE 已建立」。
 */
export function describeStreamProbe(result: StreamProbeResult): StreamProbeDisplay {
  const ms = result.latencyMs != null ? ` · ${result.latencyMs} ms` : "";
  const status = result.status != null ? `HTTP ${result.status}` : "";
  if (result.ok && result.sse) {
    const event = result.firstEvent ? ` · 首事件 ${result.firstEvent.slice(0, 48)}` : "";
    return { tone: "ok", text: `SSE 流正常${status ? `（${status}${ms}）` : ms}${event}` };
  }
  if (result.ok && !result.sse) {
    return { tone: "warn", text: result.message || "响应不是 SSE 流" };
  }
  return { tone: "bad", text: result.message || `SSE 流检查失败${status ? `（${status}）` : ""}` };
}
