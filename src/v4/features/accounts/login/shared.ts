// 真实模式账号登录的共享契约。
//
// 两步式登录选择器（docs/history/review-2026-12-20.md §14）在真实模式下不再跳转旧版
// `/aggregate`，而是在同一个 AddAccountDrawer 内完成各 Agent 的真实登录流程。
// 具体平台由 login/ 下的独立组件实现（WorkBuddy / Trae / Qoder / 外部三平台），
// 共享本文件里的 props 与归一化辅助，避免各组件各自发明一套契约。

import type { Region } from "@/lib/types";
import { scopeParts, type Scope } from "@/lib/scope";
import type { AgentPlugin } from "../../plugins/agent-plugins";

/** 测通 / 校验提示（沿用既有 `{ ok, text }` 形状）。 */
export interface LoginNotice {
  ok: boolean;
  text: string;
}

/** 真实模式第 2 步的六个账号型 Agent 组件共用 props。 */
export interface RealLoginProps {
  agent: AgentPlugin;
  /** 从账号卡片「重新登录」进入时为 true（标题与初始态用）。 */
  relogin?: boolean;
  /** 重新登录时预选的作用域（如 `trae-global` / `doubao-cn`）。 */
  initialScope?: string;
  /** 重新登录时预填的账号标识（只作提示 / 默认值，不代表凭据）。 */
  initialName?: string;
  onBack: () => void;
  onClose: () => void;
  /** 登录成功后刷新账号页真实数据（由 V4Drawers 的 reload 透传）。 */
  onChanged?: () => void | Promise<void>;
}

/** 从作用域推导 WorkBuddy / Trae / Qoder 的区域（`cn` / `global`）。 */
export function regionOfScope(scope: string): Region {
  return scopeParts(scope as Scope).region;
}

/** 与原型 `#acc-email` 校验同口径：必须含 `@` 且不是开头。 */
export function looksLikeEmail(value: string): boolean {
  return value.trim().indexOf("@") > 0;
}

/** 调用刷新回调：失败不回滚「已登录成功」这一事实，也不让未处理 rejection 冒泡。 */
export function notifyChanged(onChanged?: () => void | Promise<void>): void {
  if (!onChanged) return;
  try {
    void Promise.resolve(onChanged()).catch(() => {});
  } catch {
    /* 刷新失败不影响登录结果提示 */
  }
}

/** 把错误对象转成可展示文案（优先复用 api.asError 的调用方直接传字符串）。 */
export function messageOf(cause: unknown, fallback: string): string {
  if (cause instanceof Error && cause.message) return cause.message;
  if (typeof cause === "string" && cause.trim()) return cause;
  return fallback;
}