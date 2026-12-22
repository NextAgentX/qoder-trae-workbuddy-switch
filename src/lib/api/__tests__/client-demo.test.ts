/**
 * A3-17：API client 的 demo 分支 / 错误归一化 / httpCall 错误体回归。
 *
 * 覆盖：
 *  - demo 模式 call() 对 DEMO_READ_COMMANDS 命令返回 screenshotDemoResponse mock；
 *  - DEMO_UNSUPPORTED_ARGS 参数级例外（get_credit_statistics refresh=true 抛错，空参正常）；
 *  - 非 DEMO_READ 命令在 demo 下抛 demoUnavailable；
 *  - DEMO_ONLY_BYPASS_COMMANDS 手工旁路命令不走 call()（call 路径同样拒绝）；
 *  - asError 循环引用兜底（A3-14）；
 *  - httpCall 非 JSON 错误体保留 status + text 片段（A3-14），JSON 错误与成功路径。
 *
 * 注意：demoModeEnabled 是模块导入期常量，demo 用例通过 vi.stubEnv + resetModules +
 * 动态 import 拿到 demo 实例；本文件不发起真实网络（fetch 全部 stub）。
 */
import fs from "node:fs";
import path from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";

// 非 demo 实例（默认 VITE_DEMO_MODE 未设置）：asError / httpCall 与 demo 开关无关，静态导入。
import { asError, httpCall } from "@/lib/api/client";

// 非 demo 模式 call() 桌面分支走 @tauri-apps/api/core 的 invoke；本文件不发起真实 IPC。
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => undefined) }));

async function loadDemoClient() {
  vi.stubEnv("VITE_DEMO_MODE", "1");
  vi.resetModules();
  return import("@/lib/api/client");
}

describe("call() demo 分支", () => {
  afterEach(() => {
    vi.unstubAllEnvs();
    vi.resetModules();
  });

  it("DEMO_READ 命令返回 screenshotDemoResponse 的 mock（get_status）", async () => {
    const client = await loadDemoClient();
    const result = await client.call<{ status?: string }>("get_status");
    expect(result).toBeDefined();
    expect(typeof result).toBe("object");
  });

  it("DEMO_READ 写语义模拟命令也可响应（cache_scan，A3-04 新语义）", async () => {
    const client = await loadDemoClient();
    const result = await client.call("cache_scan");
    expect(result).toBeDefined();
  });

  it("refresh=true 命中 DEMO_UNSUPPORTED_ARGS 抛 demoUnavailable；空参正常返回", async () => {
    const client = await loadDemoClient();
    await expect(client.call("get_credit_statistics", { refresh: true })).rejects.toThrow();
    const ok = await client.call("get_credit_statistics", {});
    expect(ok).toBeDefined();
  });

  it("非 DEMO_READ 的写命令（run_rotate）在 demo 下抛 demoUnavailable", async () => {
    const client = await loadDemoClient();
    await expect(client.call("run_rotate")).rejects.toThrow();
  });

  it("DEMO_ONLY_BYPASS 命令 switch_codebuddy_cli_account 不经 call() demo 路径", async () => {
    const client = await loadDemoClient();
    expect(client.DEMO_ONLY_BYPASS_COMMANDS.has("switch_codebuddy_cli_account")).toBe(true);
    // 该命令由 codebuddy.ts 手工 screenshotDemoResponse + 假延迟旁路；call() 统一路径应拒绝。
    await expect(client.call("switch_codebuddy_cli_account", { accountId: "demo-1" })).rejects.toThrow();
  });
});

describe("v17 V6 H1：MCP/插件只读命令 demo 夹具", () => {
  afterEach(() => {
    vi.unstubAllEnvs();
    vi.resetModules();
  });

  it("list_plugins 返回同形目录夹具（plugins + state.order），不抛 demoUnavailable", async () => {
    const client = await loadDemoClient();
    const catalog = await client.call<{
      plugins: Array<{ id: string; source: string; enabled: boolean; permissions: Record<string, unknown> }>;
      state: { enabled: Record<string, boolean>; order: string[] };
      loadError: string | null;
      scanErrors: string[];
    }>("list_plugins");
    expect(Array.isArray(catalog.plugins)).toBe(true);
    expect(catalog.plugins.length).toBeGreaterThan(0);
    expect(Array.isArray(catalog.state.order)).toBe(true);
    // 每条目必备前端渲染字段（PluginsCenterPanel / OverviewPage 消费面）。
    for (const entry of catalog.plugins) {
      expect(typeof entry.id).toBe("string");
      expect(["bundled", "external"]).toContain(entry.source);
      expect(typeof entry.enabled).toBe("boolean");
      expect(entry.permissions).toBeTruthy();
    }
    expect(catalog.loadError).toBeNull();
    expect(Array.isArray(catalog.scanErrors)).toBe(true);
  });

  it("list_platform_manifests 返回 6 个平台 manifest 夹具（id/displayName/scopes/capabilities）", async () => {
    const client = await loadDemoClient();
    const manifests = await client.call<
      Array<{ id: string; displayName: string; scopes: string[]; capabilities: string[]; compat: { versions: { min: string | null; max: string | null } } }>
    >("list_platform_manifests");
    expect(Array.isArray(manifests)).toBe(true);
    expect(manifests.length).toBe(6);
    for (const m of manifests) {
      expect(typeof m.id).toBe("string");
      expect(typeof m.displayName).toBe("string");
      expect(Array.isArray(m.scopes)).toBe(true);
      expect(Array.isArray(m.capabilities)).toBe(true);
      expect(m.compat.versions).toBeTruthy();
    }
  });

  it("plan_mcp_sync 返回 { plan: McpSyncPlan }；probe_mcp_server 返回可达探测结论", async () => {
    const client = await loadDemoClient();
    const planRes = await client.call<{
      plan: { target: string; path: string; changes: Array<{ serverId: string; action: string; externalConflict: boolean }>; warnings: string[] };
    }>("plan_mcp_sync", { target: "claude-code", serverIds: ["demo-mcp-filesystem"] });
    expect(planRes.plan.target).toBe("claude-code");
    expect(typeof planRes.plan.path).toBe("string");
    expect(Array.isArray(planRes.plan.changes)).toBe(true);
    expect(Array.isArray(planRes.plan.warnings)).toBe(true);
    expect(planRes.plan.changes[0]?.serverId).toBe("demo-mcp-filesystem");

    const probe = await client.call<{ id: string; reachable: boolean; target: string; detail: string; checkedAt: string }>(
      "probe_mcp_server",
      {
        server: {
          id: "demo-mcp-filesystem",
          name: "本地文件系统（演示）",
          transport: "stdio",
          command: "npx",
          args: ["-y", "@modelcontextprotocol/server-filesystem"],
          env: {},
          url: "",
          headers: {},
          enabled: true,
        },
      },
    );
    expect(probe.reachable).toBe(true);
    expect(typeof probe.target).toBe("string");
    expect(typeof probe.detail).toBe("string");
    expect(typeof probe.checkedAt).toBe("string");
  });

  it("V6 域写 / 动作命令在 demo 下仍抛 demoUnavailable（本轮不新增写白名单）", async () => {
    const client = await loadDemoClient();
    // 注：apply_mcp_sync 已按 v17.2 裁决移至 DEMO_SIMULATED_WRITE_COMMANDS 模拟写通道
    // （demo 下返回内存态模拟写结果），不在本「真实写命令仍抛 demoUnavailable」断言内；
    // 见 .tmp/v17-handoff/followup2-mcp-sync.md。
    const writeCommands = [
      "save_mcp_server",
      "delete_mcp_server",
      "restore_mcp_sync",
      "set_plugin_enabled",
      "set_plugin_order",
      "set_skill_enabled",
      "copy_skills_cross",
      "import_skill",
      "delete_skill",
      "open_skills_dir",
    ];
    for (const cmd of writeCommands) {
      await expect(client.call(cmd, {})).rejects.toThrow();
    }
  });
});

describe("v17.2：apply_mcp_sync 移出 DEMO_READ 只读白名单 → 模拟写通道", () => {
  afterEach(() => {
    vi.unstubAllEnvs();
    vi.resetModules();
    vi.clearAllMocks();
  });

  it("结构：apply_mcp_sync 不在 DEMO_READ_COMMANDS 声明块，而在 DEMO_SIMULATED_WRITE_COMMANDS", async () => {
    const client = await loadDemoClient();
    // DEMO_READ_COMMANDS 是模块私有 const（见 export-contract 测试说明），按仓库惯例从源码
    // 声明块提取断言；只断言 apply_mcp_sync 被移除，不断言集合内不存在其它历史模拟写例外
    // （agent_wiring_apply / agent_wiring_restore 仍暂留，待后续裁决）。
    const clientSrc = fs.readFileSync(path.resolve(process.cwd(), "src/lib/api/client.ts"), "utf8");
    const readBlock = /DEMO_READ_COMMANDS\s*=\s*new\s+Set\s*\(\s*\[([\s\S]*?)\]\s*\)/.exec(clientSrc);
    expect(readBlock, "应能解析 DEMO_READ_COMMANDS 声明块").toBeTruthy();
    expect(readBlock![1]).not.toMatch(/"apply_mcp_sync"/);
    expect(client.DEMO_SIMULATED_WRITE_COMMANDS.has("apply_mcp_sync")).toBe(true);
    // 只读集合仍为非空 Set（常量名保留历史命名，未被误删）。
    expect(client.DEMO_ONLY_BYPASS_COMMANDS).toBeInstanceOf(Set);
  });

  it("demo 模式：apply_mcp_sync 经模拟写通道返回内存态结果，不抛 demoUnavailable", async () => {
    const client = await loadDemoClient();
    const res = await client.call<{ ok: boolean; result: { status: string; applied: string[] } }>(
      "apply_mcp_sync",
      { target: "claude-code", serverIds: ["demo-mcp-filesystem"] },
    );
    expect(res.ok).toBe(true);
    expect(res.result.status).toBe("wired");
    expect(res.result.applied).toEqual(["demo-mcp-filesystem"]);
  });

  it("非 demo 模式：apply_mcp_sync 走真实 invoke，不经过 demo 模拟写通道", async () => {
    // 本用例不 stub VITE_DEMO_MODE；node 测试环境无 window → isWebui()=false → invoke 分支。
    const client = await import("@/lib/api/client");
    vi.mocked(invoke).mockResolvedValueOnce({ ok: true, result: { status: "wired" } });
    const res = await client.call<{ ok: boolean; result: { status: string } }>(
      "apply_mcp_sync",
      { target: "claude-code", serverIds: ["demo-mcp-filesystem"] },
    );
    expect(invoke).toHaveBeenCalledWith("apply_mcp_sync", {
      target: "claude-code",
      serverIds: ["demo-mcp-filesystem"],
    });
    expect(res.ok).toBe(true);
    expect(res.result.status).toBe("wired");
  });
});

describe("asError 归一化（A3-14）", () => {
  it("字符串与 Error 原样/本地化返回", () => {
    expect(asError("plain")).toBe("plain");
    expect(asError(new Error("boom"))).toContain("boom");
  });

  it("null/undefined 兜底为字符串", () => {
    expect(typeof asError(null)).toBe("string");
    expect(typeof asError(undefined)).toBe("string");
  });

  it("循环引用对象不抛错，兜底 String(e)", () => {
    const circular: Record<string, unknown> = { name: "c" };
    circular.self = circular;
    const out = asError(circular);
    expect(typeof out).toBe("string");
    expect(out.length).toBeGreaterThan(0);
  });

  it("B2 错误信封带 code 时前缀 [code]（任务⑦），无 code 行为不变", () => {
    // Error 实例自带 code（如 Tauri/Node 系统错误）
    const errWithCode = Object.assign(new Error("boom"), { code: "E_B2" });
    expect(asError(errWithCode)).toBe("[E_B2] boom");
    // 普通对象信封 { code, message }
    expect(asError({ code: 401, message: "unauthorized" })).toBe("[401] unauthorized");
    // 无 code 的 Error 不加前缀，保持旧输出
    expect(asError(new Error("plain"))).toBe("plain");
    // 有 code 但无 message：不臆造前缀，回退到序列化兜底且不抛
    expect(typeof asError({ code: "X" })).toBe("string");
    // 空字符串 code 视为无 code
    expect(asError({ code: "", message: "m" })).toBe(JSON.stringify({ code: "", message: "m" }));
    // B2 tauri 命令错误串已是 `[code] message` 前缀：字符串通道原样保留，不重复加前缀
    expect(asError("[E_B2] boom")).toBe("[E_B2] boom");
  });
});

describe("httpCall 错误体（A3-14）", () => {
  beforeEach(() => {
    vi.stubGlobal("fetch", vi.fn());
  });
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("非 JSON 错误体保留 status 与文本片段", async () => {
    vi.mocked(fetch).mockImplementation(async () =>
      new Response("Bad Gateway HTML body", {
        status: 502,
        headers: { "content-type": "text/html" },
      }),
    );
    // 单次调用捕获错误（Response body 只能消费一次，不能对同一 mock 响应重复 await）。
    const error = await httpCall("get_status").catch((e: unknown) => e);
    expect(error).toBeInstanceOf(Error);
    expect((error as Error).message).toMatch(/502/);
    expect((error as Error).message).toMatch(/Bad Gateway HTML body/);
  });

  it("JSON 错误体优先使用后端 message", async () => {
    vi.mocked(fetch).mockResolvedValue(
      new Response(JSON.stringify({ message: "后端明确报错" }), {
        status: 400,
        headers: { "content-type": "application/json" },
      }),
    );
    await expect(httpCall("get_status")).rejects.toThrow("后端明确报错");
  });

  it("B2 响应体 code 挂到 Error 并被 asError 渲染为 [code] message", async () => {
    vi.mocked(fetch).mockResolvedValue(
      new Response(JSON.stringify({ code: "E_B2", message: "后端明确报错" }), {
        status: 400,
        headers: { "content-type": "application/json" },
      }),
    );
    const error = await httpCall("get_status").catch((e: unknown) => e);
    expect(error).toBeInstanceOf(Error);
    expect((error as Error & { code?: unknown }).code).toBe("E_B2");
    expect(asError(error)).toBe("[E_B2] 后端明确报错");
  });

  it("成功 JSON 正常解析返回", async () => {
    vi.mocked(fetch).mockResolvedValue(
      new Response(JSON.stringify({ ok: true, n: 1 }), {
        status: 200,
        headers: { "content-type": "application/json" },
      }),
    );
    await expect(httpCall<{ ok: boolean; n: number }>("get_status")).resolves.toEqual({ ok: true, n: 1 });
  });
});
