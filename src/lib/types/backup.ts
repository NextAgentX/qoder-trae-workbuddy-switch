// WS-6：本文件由 src/lib/types.ts 按域机械拆分（backup）。声明体/签名保持不变；对外统一由 src/lib/types.ts barrel 重导出。




/** 导入文件账号的脱敏预览（不含 token）。 */
export interface ImportPreviewAccount {
  index: number;
  uid: string | null;
  nickname: string | null;
  email: string | null;
  hasToken: boolean;
}


// ── P7 全局备份：导入预览 / 结果 / 自动备份（与后端 `backup.rs` 同源）─────────────

/**
 * 冲突策略：命中同 uid 时怎么办（与后端 `ConflictPolicy` 同源）。
 *
 * ⚠️ 本期 UI **只给三种批量策略**（§7 #5）：`keepLocal`（默认，D16）/ `overwrite` /
 * `keepBoth`。后端枚举里还有一个 `Ask`（逐条询问），但**不渲染**入口 ⇒ 用户侧恒取默认。
 */
export type BackupConflictPolicy = "keepLocal" | "overwrite" | "keepBoth";


/** 导入预览的逐 scope 行（`rejected` = 未知 scope 被整体拒绝，fail-closed）。 */
export interface ImportPreviewScopeRow {
  scope: string;
  added: number;
  overwritten: number;
  skipped: number;
  conflicts: number;
  /** 未知 scope ⇒ 该分区整体拒绝（不静默跳过、不回落，§1.6）。 */
  rejected?: boolean;
  error?: string;
  /**
   * ★ C1：本行是否**可重试**。未知 scope 为 `false`（键名非法是来件的结构性缺陷，
   * 重试同一个文件必然再失败）；合并 / 写入失败为 `true`。
   */
  retryable?: boolean;
}


/** 导入预览（**不落盘**；供安全阀展示，§1.7）。 */
export interface ImportPreview {
  formatVersion: number;
  exportedAt: string;
  includesCredentials: boolean;
  scopes: ImportPreviewScopeRow[];
  /** 将被覆盖的配置项（签到 / 旅行 / 轮换 / 切换）。 */
  configOverwrites: string[];
  /** 不含凭据 ⇒ 需重新登录的账号数（断言）。 */
  needRelogin: number;
}


/** 导入结果（部分失败态：失败计数 + 可重试 + 快照路径）。 */
export interface ImportSummary {
  perScope: ImportPreviewScopeRow[];
  failed: number;
  /** 可重试的 scope 数（= `retryableScopes.length`）。 */
  retryable: number;
  /**
   * ★ C1：**可重试的具体 scope id**，原样回传给 `importBackup` 的 `onlyScopes`
   * 即可「只重试失败项」。未知 scope（键名非法）**不在**此列——重试必然再失败。
   */
  retryableScopes?: string[];
  /** 导入前强制快照的路径（D18；可「从自动备份恢复」）。 */
  snapshotPath: string;
}


/** 自动备份 / 导入前快照的一条记录。 */
export interface AutoBackupEntry {
  fileName: string;
  path: string;
  sizeBytes: number;
  modifiedAt: number;
  kind: "auto" | "preImport" | "other";
  /** B4：该快照是否已用本机主密钥密封（旧明文快照为 `false`）。 */
  encrypted: boolean;
}


/** 加密备份导出产物（B4/F4 · `.buddy-backup`；字段与后端 `backup.rs` 同源）。 */
export interface EncryptedBackupArtifact {
  fileName: string;
  path: string;
  encrypted: boolean;
  includesCredentials: boolean;
  /** 导出成功后写入的迁移冻结时刻（RFC3339）；未冻结为 `null`。 */
  frozenAt: string | null;
}


/** 迁移冻结状态（F4）：`frozen` 为真时旧机后台刷新 / 签到被跳过，直至手动解除。 */
export interface MigrationFrozenStatus {
  frozen: boolean;
  frozenAt: string | null;
  reason: string | null;
  /** 标记文件损坏 / 不可解析 ⇒ `true`（不静默升级为冻结状态，UI 需提示处置）。 */
  invalid: boolean;
}


/** 自动备份配置（**默认开**；可在设置里关掉，§7 #7）。 */
export interface AutoBackupConfig {
  enabled: boolean;
}
