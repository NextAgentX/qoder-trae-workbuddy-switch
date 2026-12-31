// P2 · 生产构建的 `demoAccountsAuth` 替身（与 `screenshot-demo.prod.ts` 同一开关）。
//
// `upstream-accounts.ts` 只在 `demoModeEnabled` 分支调用它；生产构建里该分支不可达，
// 因此这里只保留同形签名并直接抛错，确保 `src/lib/demo/accounts-auth.ts`（10 个 Agent 的
// 演示账号夹具）不进入生产包。
export function demoAccountsAuth(
  command: string,
  _args: Record<string, unknown> = {},
): unknown {
  throw new Error(`demo 未启用：${command}`);
}
