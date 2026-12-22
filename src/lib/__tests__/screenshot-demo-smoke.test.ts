/**
 * A3-17：screenshot-demo 全 case 冒烟。
 *
 * 从源码静态抽取 screenshotDemoResponse 的全部 `case "..."` 名，逐个以「空参 / 最小合法参」
 * 调用，断言不抛且返回非 undefined —— 防止新增 case 漏写返回、或参数敏感分支在空参下崩溃
 * （demo 构建 build:demo 与截图流程都依赖这些 mock）。
 *
 * 个别 case 必须带最小合法参数（探测后登记到 MIN_ARGS）；确实需要特殊夹具 / 真实定时器的
 * case 才允许进 SKIP，并必须写明原因（不得静默跳过）。
 */
import { describe, expect, it } from "vitest";
import fs from "node:fs";
import path from "node:path";

import { screenshotDemoResponse } from "@/lib/screenshot-demo";

const demoSource = fs.readFileSync(
  path.resolve(process.cwd(), "src/lib/screenshot-demo.ts"),
  "utf8",
);
const CASE_NAMES = [...demoSource.matchAll(/case\s+"([^"]+)"/g)].map((m) => m[1]);

/** 必须带最小合法参数的 case（空参会在参数解析处抛错）；键=case 名，值=最小 args。 */
const MIN_ARGS: Record<string, Record<string, unknown>> = {
  // 账号删除：需要 live 内存态中存在的种子 id（demo-account-h），成功后写入回收站。
  account_delete: { accountId: "demo-account-h" },
  // 导入预览 / 导入：需要非空 JSON 数组文本（demoParseAccountsJson 对空文本抛「文件内容为空」）。
  preview_import_accounts: {
    fileText: JSON.stringify([{ email: "demo@example.com", nickname: "Demo", access_token: "sk-demo" }]),
  },
  accounts_import: {
    fileText: JSON.stringify([{ email: "demo@example.com", nickname: "Demo", access_token: "sk-demo" }]),
    indexes: [0],
  },
  // CodeBuddy CLI 切换：需要 hydratedAccounts() 种子里存在的账号 id。
  switch_codebuddy_cli_account: { accountId: "demo-account-a" },
  // 个人覆写层保存：content 必须是合法 JSON 对象文本（空参会被 demo 校验拒绝）。
  save_local_profile: { content: JSON.stringify({ demo: true, note: "smoke" }) },
  // 项目级 profile 保存：需要 projectId + 合法 JSON 对象 content（空参会被 demo 校验拒绝）。
  save_project_local_profile: {
    projectId: "demo-project",
    content: JSON.stringify({ demo: true, note: "smoke" }),
  },
};

/** 确需特殊夹具 / 非同步路径的 case；跳过必须写明原因（不得静默跳过）。 */
const SKIP: Record<string, string> = {
  // restore/purge 的 key 由 account_delete → demoTrashEntryOf 动态生成，静态最小参无法独立
  // 构造（需「删除 → trash_list 取 key → 恢复/清除」的夹具序列）；由 demo 截图 / 手工流程覆盖。
  account_restore: "依赖回收站动态 key，需前置 account_delete + account_trash_list 夹具序列",
  account_purge: "依赖回收站动态 key，需前置 account_delete + account_trash_list 夹具序列",
};

describe("screenshot-demo 全 case 冒烟", () => {
  it("case 名非空且无重复（与门禁 demoCase 同源）", () => {
    expect(CASE_NAMES.length).toBeGreaterThan(100);
    expect(new Set(CASE_NAMES).size).toBe(CASE_NAMES.length);
  });

  for (const name of CASE_NAMES) {
    if (SKIP[name]) {
      it.skip(`case ${name}（跳过：${SKIP[name]}）`, () => {});
      continue;
    }
    it(`case ${name} 空/最小参数不抛且返回非 undefined`, () => {
      const result = screenshotDemoResponse(name, MIN_ARGS[name] ?? {});
      expect(result, `case ${name} 不应返回 undefined`).not.toBeUndefined();
    });
  }

  it("gateway_providers_list 的 provider 带 lastTestedAt（ISO 字符串或 null，A3-17）", () => {
    const payload = screenshotDemoResponse("gateway_providers_list") as {
      providers?: Array<{ lastTestedAt?: string | null }>;
    };
    expect(Array.isArray(payload.providers)).toBe(true);
    expect(payload.providers!.length).toBeGreaterThan(0);
    for (const provider of payload.providers!) {
      expect(provider.lastTestedAt === null || typeof provider.lastTestedAt === "string").toBe(true);
    }
  });

  it("agent_sessions_list 每条会话带数字型 sizeBytes（整数且 >=0，后端 u64，A4 会话契约）", () => {
    const payload = screenshotDemoResponse("agent_sessions_list") as {
      sessions?: Array<{ sizeBytes?: number }>;
    };
    expect(Array.isArray(payload.sessions)).toBe(true);
    expect(payload.sessions!.length).toBeGreaterThan(0);
    for (const session of payload.sessions!) {
      expect(typeof session.sizeBytes).toBe("number");
      expect(Number.isInteger(session.sizeBytes)).toBe(true);
      expect(session.sizeBytes!).toBeGreaterThanOrEqual(0);
    }
  });
});
