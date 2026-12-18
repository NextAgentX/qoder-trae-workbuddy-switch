// WS-6：本文件由 src/lib/types.ts 按域机械拆分（plugins）。声明体/签名保持不变；对外统一由 src/lib/types.ts barrel 重导出。




/** 一个 skill 的视图（core `skill::SkillEntry`，camelCase）。 */
export interface SkillEntry {
  /** 目录名（唯一键，启停 / 导入都以它定位）。 */
  dirName: string;
  /** frontmatter `name`，缺失回落目录名。 */
  name: string;
  /** 优先 `description_zh`；缺失回落 `description`。 */
  description: string;
  version: string | null;
  /** 推导值：**非全停用即启用**。 */
  enabled: boolean;
  /** 两个启停字段只写了一半 ⇒ 状态不一致，界面给「修复」入口。 */
  inconsistent: boolean;
  agentCreated: boolean;
  /** 无合法 frontmatter ⇒ 不可启停（不擅自造 frontmatter）。 */
  hasFrontmatter: boolean;
}


/** `list_skills` 的返回。 */
export interface SkillListResponse {
  region: string;
  skills: SkillEntry[];
}


/** `set_skill_enabled` 的返回。 */
export interface SkillToggleResult {
  dirName: string;
  enabled: boolean;
  /** 本次是否真的改写了文件（幂等重跑为 false）。 */
  changed: boolean;
  /** 改前原文的备份路径；无改动 / 备份失败时为 null。 */
  backup: string | null;
}


/** `copy_skills_cross` 的返回（合并补齐报告）。 */
export interface SkillCopyReport {
  sourceRegion: string;
  targetRegion: string;
  copied: string[];
  skippedConflict: string[];
  skippedIdentical: string[];
  changed: boolean;
  backup: string | null;
}


/** `import_skill` 的返回。 */
export interface SkillImportResult {
  region: string;
  dirName: string;
  imported: boolean;
  conflict: boolean;
  identical: boolean;
}


/** R3 · 插件运行期状态（启停覆写 + 排序）。 */
export interface PluginStateView {
  enabled: Record<string, boolean>;
  order: string[];
}


/** R3 · 插件目录里的一条条目（清单 + 运行期裁决 + 来源）。 */
export interface PluginCatalogEntry {
  id: string;
  name: string;
  source: "bundled" | "external";
  level: "official" | "community" | "experimental";
  enabled: boolean;
  trusted: boolean;
  /** 清单钉扎的 SHA-256；`null` = 暂无钉扎。 */
  sha256: string | null;
  permissions: {
    readConfig: boolean;
    writeConfig: boolean;
    switchAccount: boolean;
    checkin: boolean;
    /** v2 新增权限位（旧 v1 清单缺省为 false / []）。 */
    gatewayBody?: boolean;
    gatewayStream?: boolean;
    settings?: boolean;
    network?: string[];
  };
  endpoints: string[];
  note: string | null;
  decision: string;
}


/** R3 · 插件目录组装结果。 */
export interface PluginCatalog {
  plugins: PluginCatalogEntry[];
  state: PluginStateView;
  loadError: string | null;
  scanErrors: string[];
}


/** R3 · 平台 manifest 视图（只读；字段与后端 `PlatformManifest` 对齐）。 */
export interface PlatformManifestView {
  id: string;
  displayName: string;
  slug: string | null;
  dirName: string | null;
  scopes: string[];
  regions: string[];
  capabilities: string[];
  processNames: string[];
  compat: {
    versions: { min: string | null; max: string | null };
    fingerprints: string[];
    refreshWindow: { kind: string; minutes: number | null };
  };
  gateway: { namespace: string | null; protocols: string[] } | null;
  riskLevel: string | null;
  level: string | null;
}


/** R3 · 兼容区间判定结果。 */
export interface CompatStatusResult {
  status: "verified" | "outOfRange" | "unknown";
  versions: { min: string | null; max: string | null };
}


/** 「清除缓存」的类别 id —— 与 core `cache.rs` 的类别常量一一对应（勿单方面改）。 */
export type CacheCategoryId = "session_backups" | "snapshots" | "caches" | "logs";


/** `cache_scan` 里一个类别的体积（`entries` 是文件数，仅作次要信息）。 */
export interface CacheCategoryStat {
  id: CacheCategoryId;
  bytes: number;
  entries: number;
}


/** `cache_scan` 的返回：各类别体积 + 总量 + 数据目录路径（给页脚展示）。 */
export interface CacheScanReport {
  storePath: string;
  totalBytes: number;
  categories: CacheCategoryStat[];
}


/** `cache_clear` 单类的清除结果（`bytes` 是实际释放的字节）。 */
export interface CacheClearedEntry {
  id: CacheCategoryId;
  bytes: number;
}


/** `cache_clear` 的返回：逐类释放量 + 总量 + 逐条 errors（部分失败不中断）。 */
export interface CacheClearResult {
  cleared: CacheClearedEntry[];
  freedBytes: number;
  errors: { id: CacheCategoryId; error: string }[];
}
