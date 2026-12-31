// v4 store 的共享类型：slice 拆分后各 slice 只依赖本文件，互不 import。
//
// 注意：既有消费方仍从 `@/v4/store` 导入这些类型 —— `store.ts` 负责 re-export，
// 迁移导入路径不是本次目标。

export type V4PlatformKey = "all" | "workbuddy" | "trae" | "qoder" | "external";

export type V4Drawer =
  | { type: "axes" }
  | { type: "design-notes" }
  | {
      type: "add-account";
      /** 重新登录 / 定向入口：预选 Agent、作用域与账号标识（不携带任何凭据）。 */
      payload?: {
        agentId?: string;
        scope?: string;
        accountName?: string;
        relogin?: boolean;
      };
    }
  | { type: "batch-checkin" }
  | { type: "account"; payload: string }
  | { type: "trace"; payload: string }
  | { type: "key-new" }
  | { type: "rule"; payload: string }
  | { type: "mw-config"; payload: string }
  | { type: "group-new" }
  | { type: "auto-new" }
  | { type: "auto-edit"; payload: string }
  | { type: "consent" }
  | { type: "open-manifest" }
  | { type: "mask-rule-add" }
  | { type: "sync-config" }
  | { type: "plugin-detail"; payload: string }
  | { type: "profile-local" }
  | { type: "tls" }
  | { type: "help"; payload?: string };

export interface AuditEntry {
  time: string;
  kind: string;
  text: string;
  result: string;
}

export interface V4Rule {
  id: string;
  order: number;
  name: string;
  locked?: boolean;
  draft?: boolean;
  enabled: boolean;
  when: string[];
  then: string[];
  match: string;
}

export interface V4Middleware {
  id: string;
  name: string;
  hook: string;
  on: boolean;
  key?: boolean;
  desc: string;
}

export interface V4AutoRule {
  id: string;
  name: string;
  on: boolean;
  when: string;
  action: string;
  last: string;
}

export interface V4Alert {
  id: string;
  scope: string;
  title: string;
  desc: string;
  tone: "warn" | "bad" | "info" | "ok";
  at: string;
}

export type V4AccountOverrides = Record<
  string,
  {
    currentId?: string;
    added?: { id: string; scope: string; name: string; note: string }[];
    switched?: { time: string; name: string; scope: string }[];
    checkedIn?: string[];
  }
>;
