/**
 * 二.12 A1-19 导出契约守卫（B4 分区，tests 归 src/lib）。
 *
 * 守护稳定对外导出面，防止 B6 物理拆分 / 并行重构误删或改名：
 *  1) 运行时 barrel：`@/lib/api/client`、`@/lib/api`、`@/lib/screenshot-demo` 的关键导出存在且类型正确；
 *  2) 静态契约锚点：client.ts 内供 `scripts/check-api-contract.cjs` 源码扫描的
 *     ROUTES / DEMO_READ_COMMANDS / DEMO_UNSUPPORTED_ARGS 声明，以及 check-api-contract.cjs 内的
 *     ROUTE_EXEMPT_COMMANDS 豁免表（含 dedicated_port_status 桌面专属命令）。
 *
 * 说明（B6 拆分后的真实形态，勿按旧记忆断言）：
 *  - ROUTES / DEMO_READ_COMMANDS / DEMO_UNSUPPORTED_ARGS 在 client.ts 中是「模块私有 const」，
 *    仅作 check-api-contract 的静态扫描锚点，并非运行时 export；故用源码文本断言而非 import。
 *  - ROUTE_EXEMPT_COMMANDS 的权威副本在 scripts/check-api-contract.cjs（静态豁免表），不在 client.ts。
 *  - 本测试只读、不发起网络；类型层面的导出完整性由 `tsc --noEmit` 兜底。
 */
import { describe, expect, it } from "vitest";
import fs from "node:fs";
import path from "node:path";

import * as client from "@/lib/api/client";
import * as api from "@/lib/api";
import { screenshotDemoResponse, screenshotDemoEnabled } from "@/lib/screenshot-demo";

const readRepo = (rel: string): string =>
  fs.readFileSync(path.resolve(process.cwd(), rel), "utf8");

describe("导出契约 · @/lib/api/client 运行时 barrel", () => {
  const FUNCTION_EXPORTS = [
    "call",
    "httpCall",
    "asError",
    "reportSlowCall",
    "sessionGroupsAction",
    "openDataDir",
    "variantArgs",
    "isDemoMode",
    "isWebui",
    "isDesktop",
  ] as const;

  const VALUE_EXPORTS = [
    "ALIASES",
    "DEMO_ONLY_BYPASS_COMMANDS",
    "ENCRYPTED_CREDENTIAL_REASON",
    "SESSION_REVOKED_REASON",
    "normalizeAccountMeta",
    "normalizeAppStatus",
    "regionArg",
  ] as const;

  it.each(FUNCTION_EXPORTS)("导出函数 %s", (name) => {
    expect(typeof (client as Record<string, unknown>)[name]).toBe("function");
  });

  it.each(VALUE_EXPORTS)("导出值 %s 已定义", (name) => {
    expect((client as Record<string, unknown>)[name]).toBeDefined();
  });

  it("ALIASES 为非空记录（旧名→新名映射，基线 ≥17）", () => {
    expect(client.ALIASES).toBeTypeOf("object");
    expect(Object.keys(client.ALIASES).length).toBeGreaterThanOrEqual(17);
  });

  it("DEMO_ONLY_BYPASS_COMMANDS 为非空 Set", () => {
    expect(client.DEMO_ONLY_BYPASS_COMMANDS).toBeInstanceOf(Set);
    expect(client.DEMO_ONLY_BYPASS_COMMANDS.size).toBeGreaterThan(0);
  });
});

describe("导出契约 · @/lib/api 聚合 barrel", () => {
  // api.ts 第 25 行从 ./api/client 显式重导出的稳定子集。
  const API_CLIENT_REEXPORTS = [
    "ALIASES",
    "asError",
    "ENCRYPTED_CREDENTIAL_REASON",
    "isDemoMode",
    "isDesktop",
    "isWebui",
    "openDataDir",
    "reportSlowCall",
    "SESSION_REVOKED_REASON",
  ] as const;

  it.each(API_CLIENT_REEXPORTS)("重导出 client 符号 %s", (name) => {
    expect((api as Record<string, unknown>)[name]).toBeDefined();
  });

  it("域模块代表导出 getV4Policies / saveV4Policies 存在", () => {
    expect(typeof api.getV4Policies).toBe("function");
    expect(typeof api.saveV4Policies).toBe("function");
  });
});

describe("导出契约 · screenshot-demo 薄入口", () => {
  it("screenshotDemoResponse 为函数", () => {
    expect(typeof screenshotDemoResponse).toBe("function");
  });

  it("screenshotDemoEnabled 为布尔常量（demoModeEnabled 透传）", () => {
    expect(typeof screenshotDemoEnabled).toBe("boolean");
  });
});

describe("导出契约 · 静态扫描锚点（check-api-contract 依赖）", () => {
  const clientSrc = readRepo("src/lib/api/client.ts");

  it.each([
    ["ROUTES 声明", /\bconst\s+ROUTES\s*:/],
    ["DEMO_READ_COMMANDS 声明", /\bconst\s+DEMO_READ_COMMANDS\s*=/],
    ["DEMO_UNSUPPORTED_ARGS 声明", /\bconst\s+DEMO_UNSUPPORTED_ARGS\s*:/],
    ["ALIASES 导出", /export\s+const\s+ALIASES\b/],
    ["DEMO_ONLY_BYPASS_COMMANDS 导出", /export\s+const\s+DEMO_ONLY_BYPASS_COMMANDS\b/],
  ])("client.ts 含 %s", (_label, re) => {
    expect(clientSrc).toMatch(re);
  });

  const contractSrc = readRepo("scripts/check-api-contract.cjs");

  it("ROUTE_EXEMPT_COMMANDS 豁免表登记 dedicated_port_status（桌面专属，webui 由 list 投影承载）", () => {
    expect(contractSrc).toMatch(/ROUTE_EXEMPT_COMMANDS/);
    expect(contractSrc).toMatch(/dedicated_port_status/);
  });
});
