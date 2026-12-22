// 第六轮 B4：demo 写状态 localStorage 持久化（**仅 demo 模块调用**）。
//
// 纪律：
// 1. key 统一前缀 `buddy-switch.demo.v6.`；读写全部 try/catch，localStorage 不可用 / 配额满时
//    静默退回内存模式（返回 fallback / false），绝不抛到 demo 交互。
// 2. 真实模式（`VITE_DEMO_MODE` / `VITE_SCREENSHOT_DEMO` 均非 "1"）下 active()=false，
//    所有读写直接 no-op，**绝不触碰** `buddy-switch.demo.v6.*` key。
// 3. 测试隔离：vitest 全局 node 环境无 localStorage，可用 `__setDemoStorageForTest` 注入内存
//    Storage、`__setDemoPersistenceEnabledForTest(true)` 显式开启；`resetDemoPersistence()`
//    清空本前缀全部 key。新增持久化测试在 beforeEach/afterEach 使用。
//
// 本模块刻意不 import 任何 demo / i18n 模块，保持叶子，避免与 store 形成循环依赖。

const PREFIX = "buddy-switch.demo.v6.";

export const DEMO_PERSIST_KEYS = {
  /** v4_policies（policies-store：save_v4_policies / refresh_fx_rates 后写）。 */
  v4Policies: `${PREFIX}v4_policies`,
  /** config-store 的 MCP / agent_wiring 内存态。 */
  configStore: `${PREFIX}config_store`,
  /** 本机个人覆写层 profile.local.json。 */
  localProfile: `${PREFIX}local_profile`,
  /** 项目级 .buddy/profile.local.json（按 projectId 聚合的 map）。 */
  projectLocalProfile: `${PREFIX}project_local_profile`,
  /** app_prefs 演示偏好（_kernel）。 */
  appPrefs: `${PREFIX}app_prefs`,
  /** risk_control_settings 演示风控设置（_kernel）。 */
  riskControlSettings: `${PREFIX}risk_control_settings`,
} as const;

/** 最小 Storage 形状（localStorage 与测试注入的内存实现都满足）。 */
export interface DemoStorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
  key(index: number): string | null;
  readonly length: number;
}

// undefined = 自动探测 globalThis.localStorage；null = 显式禁用；对象 = 测试注入。
let testStorage: DemoStorageLike | null | undefined;
// null = 跟随构建期 demoModeEnabled；true/false = 测试显式覆盖。
let testEnabled: boolean | null = null;

/** 测试专用：注入内存 Storage（null=显式禁用；undefined=恢复自动探测 globalThis.localStorage）。 */
export function __setDemoStorageForTest(storage: DemoStorageLike | null | undefined): void {
  testStorage = storage;
}

/** 测试专用：显式开启 / 关闭持久化（null 恢复跟随构建期 demo 开关）。 */
export function __setDemoPersistenceEnabledForTest(enabled: boolean | null): void {
  testEnabled = enabled;
}

function buildDemoActive(): boolean {
  try {
    return (
      import.meta.env.VITE_DEMO_MODE === "1" ||
      import.meta.env.VITE_SCREENSHOT_DEMO === "1"
    );
  } catch {
    return false;
  }
}

function active(): boolean {
  return testEnabled ?? buildDemoActive();
}

function resolveStorage(): DemoStorageLike | null {
  if (!active()) return null;
  if (testStorage !== undefined) return testStorage;
  try {
    const g = globalThis as { localStorage?: DemoStorageLike };
    return g.localStorage ?? null;
  } catch {
    // 某些沙箱 / iframe 访问 localStorage 会抛 SecurityError。
    return null;
  }
}

/** 读取并 JSON.parse；缺失 / 损坏 / 不可用时返回 fallback。 */
export function demoPersistGet<T>(key: string, fallback: T): T {
  const storage = resolveStorage();
  if (!storage) return fallback;
  try {
    const raw = storage.getItem(key);
    if (raw == null) return fallback;
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

/** JSON.stringify 后写入；不可用 / 配额满 / 序列化失败时返回 false（静默内存模式）。 */
export function demoPersistSet(key: string, value: unknown): boolean {
  const storage = resolveStorage();
  if (!storage) return false;
  try {
    storage.setItem(key, JSON.stringify(value));
    return true;
  } catch {
    return false;
  }
}

/** 删除单个 key（不可用时静默）。 */
export function demoPersistRemove(key: string): void {
  const storage = resolveStorage();
  if (!storage) return;
  try {
    storage.removeItem(key);
  } catch {
    /* ignore */
  }
}

/** 清空本前缀全部 demo key（测试隔离 / 重置用）。 */
export function resetDemoPersistence(): void {
  const storage = resolveStorage();
  if (!storage) return;
  try {
    const keys: string[] = [];
    for (let i = 0; i < storage.length; i += 1) {
      const k = storage.key(i);
      if (k && k.startsWith(PREFIX)) keys.push(k);
    }
    for (const k of keys) storage.removeItem(k);
  } catch {
    /* ignore */
  }
}
