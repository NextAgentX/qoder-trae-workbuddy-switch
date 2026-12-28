#!/usr/bin/env node
/**
 * 统一 Vitest 入口的 Windows 盘符大小写，避免 worker collector 与测试内 `import "vitest"`
 * 分别拿到 `e:/` 和 `E:/` 两份模块实例（后者 `runner` 未初始化）。
 */
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const entry = fileURLToPath(new URL("../node_modules/vitest/vitest.mjs", import.meta.url))
  .replace(/^([a-z]):/, (_, drive) => `${drive.toUpperCase()}:`);

const result = spawnSync(process.execPath, [entry, ...process.argv.slice(2)], {
  stdio: "inherit",
});

if (result.error) {
  console.error(result.error);
  process.exit(1);
}
process.exit(result.status ?? 1);
