// WS-5：本文件由 src/lib/api.ts 按域机械拆分（companion）。函数体/签名/运行行为保持不变；
// 共享基础设施见 ./client.ts，对外统一由 src/lib/api.ts barrel 重导出。

import type { CompanionSnapshot } from "../companion";
import { call } from "./client";



// ---------------------------------------------------------------------------
// 桌面悬浮窗（P9 · 只读 + 显隐 + 聚焦）
// ---------------------------------------------------------------------------
//
// ★ 只读红线（`PLAN §3.16`）：命令面**只有**读 / 显隐 / 聚焦，**无任何写操作**。
//   尤其 `companionJump` **不切账号、不导航主窗口** —— 它只「把你带到来源客户端」。
//
// ★ 悬浮窗本体是**桌面端**的独立窗口：webui（浏览器）没有它，`set_visible` /
//   `toggle` / `jump` 在 webui 会返回结构化「仅桌面端可用」。故这三条**不**进
//   `DEMO_READ_COMMANDS`（演示模式统一提示不可操作）。

/** 读取悬浮窗的**只读**快照（app 级聚合，无 scope 参数）。 */
export function companionStatus(): Promise<CompanionSnapshot> {
  return call<CompanionSnapshot>("companion_status");
}


/** 显示 / 隐藏悬浮窗（可见性的**唯一收敛点**：侧栏图标 / 托盘 / 窗口内关闭按钮都走它）。 */
export function companionSetVisible(visible: boolean): Promise<void> {
  return call<void>("companion_set_visible", { visible });
}


/** 翻转悬浮窗可见性，返回翻转**之后**的状态。 */
export function companionToggle(): Promise<boolean> {
  return call<boolean>("companion_toggle");
}


/**
 * 聚焦 / 唤起**来源客户端**（P9 ✅ #1）。
 *
 * ★ **不切账号、不导航主窗口、不删改任何数据**。来源客户端未运行 ⇒ 后端返回
 * **可理解的错误**，调用方须渲染成明确反馈（**不静默失败**）。
 */
export function companionJump(id: string): Promise<void> {
  return call<void>("companion_jump", { id });
}
