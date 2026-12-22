// 第四轮 B4 拆分：从 ./shared.ts 按域搬移（纯搬移，行为不变）。
// 导出名经 shared.ts re-export；域 barrel 与 screenshot-demo 导入路径不变。
import { atLocalTime } from "./_core-time";
import type { AutoBackupEntry } from "../types";
export function demoBackupEnvelope(): unknown {
  return {
    kind: "buddy-switch-backup",
    formatVersion: 1,
    appVersion: "2026.10.1",
    exportedAt: new Date().toISOString(),
    includesCredentials: false,
    scopes: Object.fromEntries(
      ["wb-cn", "wb-global", "trae-cn", "trae-global"].map((scope) => [
        scope,
        { accounts: [], config: {}, gateway: { keys: [], models: [], pool: [] } },
      ]),
    ),
    appSettings: { "buddy-switch.language": "zh", "buddy-switch.theme": "system" },
  };
}

/** 自动备份 / 导入前快照（演示，最新在前）。 */
export function demoAutoBackups(): { backups: AutoBackupEntry[] } {
  return {
    backups: [
      { fileName: "pre-import-2026-10-04-0912.json", path: "/demo/buddy-switch/backups/pre-import-2026-10-04-0912.json", sizeBytes: 184_320, modifiedAt: atLocalTime(0, 9, 12), kind: "preImport", encrypted: false },
      { fileName: "auto-backup-2026-10-04-0300.json", path: "/demo/buddy-switch/backups/auto-backup-2026-10-04-0300.json", sizeBytes: 176_128, modifiedAt: atLocalTime(0, 3, 0), kind: "auto", encrypted: false },
      { fileName: "auto-backup-2026-10-03-0300.json", path: "/demo/buddy-switch/backups/auto-backup-2026-10-03-0300.json", sizeBytes: 174_080, modifiedAt: atLocalTime(1, 3, 0), kind: "auto", encrypted: false },
    ],
  };
}

// ---------------------------------------------------------------------------
// 四 tab 移植（使用量 / Agent 会话 / 供应商 / Agent 绑定）的演示只读数据
//
// ⚠️ 只覆盖**只读**命令（见 client.ts 的 DEMO_READ_COMMANDS）；写操作 / 动作
// （sync / save_pricing / delete / save / test / models / apply / unbind / verify）
// 不进演示只读面，由 demoUnavailableMessage 统一拒绝。
// 入参约定：`call(cmd, { payload })` → `args.payload` 是业务入参对象；
// 返回体与真实后端同形（字段见 src/lib/api/{usage-stats,agent-sessions,providers,agent-bindings}.ts）。
// ---------------------------------------------------------------------------

export function demoPayload(args?: Record<string, unknown>): Record<string, unknown> {
  const payload = args?.payload;
  return payload && typeof payload === "object" ? (payload as Record<string, unknown>) : {};
}

/** 使用量演示：模型定价（内置价表，与后端默认价表同口径：USD / 百万 tokens）。 */
