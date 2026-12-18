/**
 * 作用域可见性 —— **P17 白名单模型**（存「可见」的作用域）。
 *
 * ## 为什么是 zustand store 而不是每组件一份 `useState`
 *
 * 可见性被四个入口同时消费（顶栏选择器 / 命令面板 / 概览页「其他作用域」/ 首次引导）。
 * 各存一份 `useState` 时，`storage` 事件**只在跨 tab 触发**，设置里关掉一个作用域后
 * 其余入口要刷新页面才生效 —— 所以唯一真值放 store，写入即全应用同步。
 *
 * ## 顺序即快捷键序号
 *
 * `planScopeShortcuts` 按**传入顺序**分配 `⌘1..⌘N`。读取与写入都**按 `SCOPES`
 * 注册表顺序排序**：用户的勾选顺序、storage 里的乱序都不会让序号漂移，
 * 与「序号 = 注册表序号」的既有约定（§3.1）保持一致。
 */

import { create } from "zustand";

import { EXTERNAL_SCOPES, SCOPES, type Scope } from "@/lib/scope";

const STORAGE_KEY = "buddy-switch:v3:visible-scopes";
const LEGACY_V2_STORAGE_KEY = "buddy-switch:v2:visible-scopes";
const LEGACY_V1_STORAGE_KEY = "buddy-switch:v1:visible-scopes";

/** v2 → v3 新增的外部作用域：老用户没手动关过它，迁移时默认补进可见集合。 */
const V3_ADDED_SCOPES: readonly Scope[] = ["minimax-cn"];

function safeStorage(): Pick<Storage, "getItem" | "setItem"> | undefined {
  try {
    /* 浏览器用 `window.localStorage`；单元测试（node 环境）没有 `window`，
       但可能给 `globalThis.localStorage` 装了内存实现，两条都认。 */
    if (typeof window !== "undefined") return window.localStorage;
    const candidate = (globalThis as { localStorage?: Storage }).localStorage;
    return typeof candidate?.getItem === "function" ? candidate : undefined;
  } catch {
    return undefined;
  }
}

/** 把任意集合收敛成「按 `SCOPES` 顺序去重后的合法子集」。 */
function normalizeScopes(value: unknown): Scope[] {
  const raw = Array.isArray(value) ? value : [];
  const valid = raw.filter(
    (s): s is Scope => typeof s === "string" && (SCOPES as readonly string[]).includes(s),
  );
  return SCOPES.filter((s) => valid.includes(s));
}

function readVisibleScopes(storage: Pick<Storage, "getItem" | "setItem"> | undefined): Scope[] {
  try {
    const raw = storage?.getItem(STORAGE_KEY);
    if (raw) {
      const scopes = normalizeScopes(JSON.parse(raw));
      // 至少保留 1 个：解析结果为空 ⇒ 视为坏数据，回落全量
      return scopes.length >= 1 ? scopes : [...SCOPES];
    }
    const migrate = (legacyKey: string, added: readonly Scope[]): Scope[] | null => {
      const legacy = storage?.getItem(legacyKey);
      if (!legacy) return null;
      const oldScopes = normalizeScopes(JSON.parse(legacy));
      /* 旧值是坏数据（`[]` / 全是非法项）⇒ 与常规路径同样回落全量；
         不能只剩新增平台 —— 那会让升级后的用户看不到自己的 WorkBuddy 账号。 */
      const migrated = oldScopes.length === 0
        ? [...SCOPES]
        : normalizeScopes([...oldScopes, ...added]);
      /* 回写 v3：迁移只发生一次，之后旧键即使被改也不再影响结果。 */
      try {
        storage?.setItem(STORAGE_KEY, JSON.stringify(migrated));
      } catch {
        /* 存不进去就下次再迁，不影响本次结果 */
      }
      return migrated;
    };
    /* v2 用户（2026-11-25 外部平台接入后的存量用户）：只补 v3 新增的
       MiniMax，保留他们对已有作用域（含豆包 / Loomy / 小浣熊）的显隐选择。 */
    const fromV2 = migrate(LEGACY_V2_STORAGE_KEY, V3_ADDED_SCOPES);
    if (fromV2) return fromV2;
    /* v1 用户：补全部外部平台（与旧版 v1 → v2 迁移一致）。 */
    const fromV1 = migrate(LEGACY_V1_STORAGE_KEY, EXTERNAL_SCOPES);
    if (fromV1) return fromV1;
    return [...SCOPES];
  } catch {
    return [...SCOPES];
  }
}

interface ScopeVisibilityState {
  visibleScopes: readonly Scope[];
  setVisibleScopes: (next: readonly Scope[]) => void;
}

export const useVisibleScopes = create<ScopeVisibilityState>((set, get) => ({
  visibleScopes: readVisibleScopes(safeStorage()),
  setVisibleScopes: (next) => {
    const scopes = normalizeScopes(next);
    // 至少保留 1 个：全被取消时保留当前值（调用方 UI 另有「最后一个不可关」的禁用）
    const result = scopes.length >= 1 ? scopes : get().visibleScopes;
    try {
      safeStorage()?.setItem(STORAGE_KEY, JSON.stringify(result));
    } catch {
      /* 存储不可用（隐私模式）⇒ 记不住，不影响本次会话 */
    }
    set({ visibleScopes: result });
  },
}));

/* 跨 tab 同步：本 store 的写入已即时通知本 tab 的所有订阅者，
   `storage` 事件补上「另一个 tab 改了可见性」这一条路。 */
if (typeof window !== "undefined") {
  window.addEventListener("storage", (e) => {
    if (e.key === STORAGE_KEY) {
      useVisibleScopes.setState({ visibleScopes: readVisibleScopes(window.localStorage) });
    }
  });
}
