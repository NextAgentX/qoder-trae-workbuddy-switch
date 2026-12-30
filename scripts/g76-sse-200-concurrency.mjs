#!/usr/bin/env node
/**
 * G7.6 · 200 路长流（SSE）并发压测脚本。
 *
 * 两种模式（均严格无外部依赖，仅用 Node 内置 http/fetch）：
 * 1. 自检/基准模式（默认，不传 `--target`）：
 *    在本机 `127.0.0.1` 临时端口启动参考 SSE 流服务（不占用任何固定端口，结束后 `close` + `closeAllConnections`），
 *    并发发起 **200 路长流连接**，每路持续接收 **50 个带间隔推送的 SSE 事件 chunk**（每 10ms 一个，模拟持续流式输出），
 *    测量 200 路建立成功率、每路事件数完整度（50/50）、首字节延迟（TTFT）p50/p95/p99、流完成时间 p50/p95/p99、
 *    总吞吐事件/秒与结束后活跃客户端 socket 数。
 * 2. 真实网关目标模式（`--target http://127.0.0.1:PORT/v1/...`）：
 *    对本仓已运行的网关 SSE 端点发起 200 路并发长流请求（可配 `--concurrency` 与 `--events`），
 *    统计非 2xx 拒绝数、断流/超时失败数与分位延迟（此时如实标记为对外部目标实测，服务端的模型吞吐由目标决定）。
 *
 * 用法：
 *   node scripts/g76-sse-200-concurrency.mjs
 *   node scripts/g76-sse-200-concurrency.mjs --target http://127.0.0.1:3425/v1/responses --concurrency 200
 */
"use strict";

import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

function parseArgs(argv) {
  const out = { concurrency: 200, events: 50, intervalMs: 10, target: "", report: "" };
  for (let i = 2; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--target") out.target = argv[++i] || "";
    else if (a === "--concurrency") out.concurrency = Number(argv[++i] || 200);
    else if (a === "--events") out.events = Number(argv[++i] || 50);
    else if (a === "--interval-ms") out.intervalMs = Number(argv[++i] || 10);
    else if (a === "--report") out.report = argv[++i] || "";
  }
  return out;
}

function pct(sorted, p) {
  if (!sorted.length) return 0;
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[idx];
}

function percentileStats(arr) {
  const s = [...arr].sort((a, b) => a - b);
  return {
    min: +(s[0] || 0).toFixed(2),
    p50: +pct(s, 50).toFixed(2),
    p95: +pct(s, 95).toFixed(2),
    p99: +pct(s, 99).toFixed(2),
    max: +(s[s.length - 1] || 0).toFixed(2),
  };
}

async function startReferenceSseServer(events, intervalMs) {
  const server = http.createServer((req, res) => {
    // 提供明确的测试 SSE 流，立即写响应头并周期性推送指定数量事件
    res.writeHead(200, {
      "content-type": "text/event-stream",
      "cache-control": "no-cache",
      connection: "keep-alive",
      "x-accel-buffering": "no",
    });
    res.write(`event: response.created\ndata: {"type":"response.created","conn":"${Date.now()}"}\n\n`);
    let sent = 1;
    const timer = setInterval(() => {
      if (res.writableEnded || res.destroyed) {
        clearInterval(timer);
        return;
      }
      if (sent >= events) {
        res.write(`event: response.completed\ndata: {"type":"response.completed"}\n\n`);
        clearInterval(timer);
        res.end();
        return;
      }
      res.write(`event: response.delta\ndata: {"delta":"tok-${sent}"}\n\n`);
      sent += 1;
    }, intervalMs);
    req.on("close", () => clearInterval(timer));
    res.on("error", () => clearInterval(timer));
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = server.address().port;
  return {
    url: `http://127.0.0.1:${port}/v1/responses`,
    async close() {
      server.closeAllConnections?.();
      await new Promise((resolve) => server.close(resolve));
    },
  };
}

async function runOneStream(url, expectedMinEvents, timeoutMs) {
  const t0 = process.hrtime.bigint();
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), timeoutMs);
  const rec = { ok: false, status: 0, ttftMs: 0, totalMs: 0, events: 0 };
  try {
    const resp = await fetch(url, {
      method: "POST",
      headers: { "content-type": "application/json", accept: "text/event-stream" },
      body: JSON.stringify({ model: "bench-stream", stream: true, input: "hello" }),
      signal: ctrl.signal,
    });
    rec.status = resp.status;
    if (!resp.ok || !resp.body) {
      rec.totalMs = Number(process.hrtime.bigint() - t0) / 1e6;
      return rec;
    }
    const reader = resp.body.getReader();
    const decoder = new TextDecoder();
    let firstChunk = false;
    let buf = "";
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      if (!firstChunk) {
        rec.ttftMs = Number(process.hrtime.bigint() - t0) / 1e6;
        firstChunk = true;
      }
      buf += decoder.decode(value, { stream: true });
      // SSE 事件以空行分隔
      let idx;
      while ((idx = buf.indexOf("\n\n")) !== -1 || (idx = buf.indexOf("\r\n\r\n")) !== -1) {
        const block = buf.slice(0, idx);
        buf = buf.slice(idx + (buf[idx] === "\r" ? 4 : 2));
        if (block.includes("data:") && !block.includes('"response.completed"')) {
          rec.events += 1;
        }
      }
    }
    rec.totalMs = Number(process.hrtime.bigint() - t0) / 1e6;
    rec.ok = rec.events >= expectedMinEvents;
  } catch (e) {
    rec.totalMs = Number(process.hrtime.bigint() - t0) / 1e6;
    rec.error = String(e && e.message ? e.message : e).slice(0, 120);
  } finally {
    clearTimeout(timer);
  }
  return rec;
}

async function main() {
  const opts = parseArgs(process.argv);
  const isSelfContained = !opts.target;
  const srv = isSelfContained ? await startReferenceSseServer(opts.events, opts.intervalMs) : null;
  const targetUrl = opts.target || srv.url;
  const repoRoot = path.resolve(__dirname, "..");
  const defaultReport = isSelfContained
    ? "g76-sse-200-bench-report.json"
    : "g76-sse-target-bench-report.json";
  const reportPath =
    opts.report || path.join(repoRoot, "target", "agent-coord", "wave8", defaultReport);

  // 统计当前进程的活跃 socket 数（自检模式下参考服务也在同进程，但 stream 结束后全部关闭）
  const activeHandlesBefore = process._getActiveHandles ? process._getActiveHandles().filter((h) => h && h.constructor && h.constructor.name === "Socket").length : 0;

  const wall0 = process.hrtime.bigint();
  const results = await Promise.all(
    Array.from({ length: opts.concurrency }, () => runOneStream(targetUrl, Math.min(opts.events, opts.events), 60_000)),
  );
  const wallMs = Number(process.hrtime.bigint() - wall0) / 1e6;

  if (srv) await srv.close();
  // 给 keep-alive 连接池一个微任务/短延时清理机会
  await new Promise((r) => setTimeout(r, 150));
  const activeHandlesAfter = process._getActiveHandles ? process._getActiveHandles().filter((h) => h && h.constructor && h.constructor.name === "Socket").length : 0;

  const okResults = results.filter((r) => r.ok);
  const totalEvents = results.reduce((acc, r) => acc + r.events, 0);
  const report = {
    mode: isSelfContained ? "self_contained_reference_server_200_stream_harness" : "external_gateway_target",
    boundaryNote: isSelfContained
      ? "自检基准模式：压测 200 路真实 TCP 并发长流客户端连接保持、SSE 分块解析与参考流服务吞吐；不等同于本仓生产网关进程的转发吞吐。"
      : "外部目标模式：对本参数 `--target` 指定的真实运行服务发起的 200 路并发流式请求实测。",
    nodeVersion: process.version,
    targetUrl: isSelfContained ? "http://127.0.0.1:<ephemeral-port>/v1/responses" : targetUrl,
    concurrency: opts.concurrency,
    eventsPerStreamTarget: opts.events,
    intervalMsBetweenEventsInReferenceServer: opts.intervalMs,
    wallTimeMs: +wallMs.toFixed(2),
    succeededStreams: okResults.length,
    failedStreams: opts.concurrency - okResults.length,
    successRatePercent: +((okResults.length / opts.concurrency) * 100).toFixed(2),
    totalSseDataEventsReceived: totalEvents,
    aggregateEventsPerSecond: +(totalEvents / (wallMs / 1000)).toFixed(1),
    ttftMs: percentileStats(results.map((r) => r.ttftMs)),
    streamDurationMs: percentileStats(results.map((r) => r.totalMs)),
    activeSocketHandlesBefore: activeHandlesBefore,
    activeSocketHandlesAfter: activeHandlesAfter,
    overallPass: okResults.length === opts.concurrency,
  };

  fs.mkdirSync(path.dirname(reportPath), { recursive: true });
  fs.writeFileSync(reportPath, JSON.stringify(report, null, 2) + "\n", "utf8");
  console.log(JSON.stringify({
    mode: report.mode,
    overallPass: report.overallPass,
    concurrency: report.concurrency,
    succeededStreams: report.succeededStreams,
    failedStreams: report.failedStreams,
    wallTimeMs: report.wallTimeMs,
    aggregateEventsPerSecond: report.aggregateEventsPerSecond,
    ttftMs: report.ttftMs,
    streamDurationMs: report.streamDurationMs,
    reportPath,
  }, null, 2));
  process.exit(report.overallPass ? 0 : 1);
}

main().catch((err) => {
  console.error("g76-sse bench crashed:", err);
  process.exit(1);
});
