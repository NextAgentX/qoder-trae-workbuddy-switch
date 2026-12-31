// P2 · 生产构建的 demo 入口替身。
//
// `vite.config.ts` 在**非 demo 构建**（`VITE_DEMO_MODE` / `VITE_SCREENSHOT_DEMO` 未开启）里把
// `@/lib/screenshot-demo` alias 到本文件，使 `src/lib/demo/**` 完全不进入生产包。
//
// 运行时 demo 分支本就不可达（`demoModeEnabled` 是编译期常量 `false`），这里只保留同形签名。
// 若真被调用，说明构建开关或调用分支接错了 —— 直接抛错，绝不静默返回假数据。
export const screenshotDemoEnabled = false;

export function screenshotDemoResponse(
  command: string,
  _args?: Record<string, unknown>,
): unknown {
  throw new Error(`demo 未启用：${command}`);
}
