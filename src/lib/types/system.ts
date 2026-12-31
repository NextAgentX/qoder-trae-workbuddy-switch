// WS-6：本文件由 src/lib/types.ts 按域机械拆分（system）。声明体/签名保持不变；对外统一由 src/lib/types.ts barrel 重导出。

import type { AccountMeta } from "./accounts";
import type { ClientSettingsProxyGroup } from "./gateway";
import type { ExtCopyResponse } from "./sessions";



// ---------------------------------------------------------------------------
// 上游客户端 settings.json 统一托管（core `client_settings::*`，camelCase）
// ---------------------------------------------------------------------------

/** 一个上游客户端槽位（core `client_settings::slot_view`）。 */
export interface ClientSettingsSlot {
  /** 稳定标识（前端传参 / 备份目录名）。 */
  key: string;
  /** i18n 键（模块级常量表存键不存文案，由前端渲染成当前语言）。 */
  displayKey: string;
  /** 所属产品：`workbuddy` / `trae`。 */
  product: string;
  /** 该槽位的 `settings.json` 是否存在（未安装者仍在列表内）。 */
  installed: boolean;
  /** 解析到的绝对路径；取不到基目录时为 null。 */
  path: string | null;
}


/** `list_client_settings_slots` 的返回。 */
export interface ClientSettingsSlotsResponse {
  slots: ClientSettingsSlot[];
}


/** 原文件的排版指纹。`indent = null` 表示**全文无换行**（压缩式）。 */
export interface ClientSettingsFingerprint {
  /** 首个成员行的前导空白（`"  "` / `"\t"` / `""`）；无换行 ⇒ null。 */
  indent: string | null;
  /** 文中首个换行符（`\r\n` 或 `\n`）。 */
  newline: string;
}


/** `read_client_settings` 的返回（原文 + 解析后键值 + 格式指纹）。 */
export interface ClientSettingsReadResponse {
  slot: string;
  displayKey: string;
  product: string;
  path: string;
  installed: boolean;
  /** 客户端进程是否正在运行（运行中禁止写入）。 */
  running: boolean;
  /** 原始文本；未安装为 null。 */
  text: string | null;
  /** 解析后的键值；未安装为 null。 */
  values: unknown | null;
  /** 顶层键顺序（`values` 已被 BTreeMap 排序，此表保留原顺序）。 */
  keyOrder: string[];
  /** 格式指纹；未安装为 null。 */
  fingerprint: ClientSettingsFingerprint | null;
}


/** `patch_client_settings` / `restore_client_settings_backup` 的返回。 */
export interface ClientSettingsWriteResult {
  slot: string;
  displayKey: string;
  product: string;
  path: string;
  installed: boolean;
  /** 本次是否真的改写了文件（幂等重跑为 false）。 */
  changed: boolean;
  /** 改前原文的备份路径；无改动 / 备份失败时为 null。 */
  backup: string | null;
  /** 本次 patch 涉及的键（点号路径）。 */
  keys: string[];
  /** 改写后的全文。 */
  text: string;
  /** 改写后的解析键值。 */
  values: unknown;
  /** 仅恢复时出现：来源备份点 id。 */
  restoredFrom?: string;
}


/** 一个历史备份点。 */
export interface ClientSettingsBackupEntry {
  /** 备份点 id（`utc_iso` 时间戳，可含 `-N` 去重后缀）。 */
  id: string;
  path: string;
  size: number;
}


/** `list_client_settings_backups` 的返回。 */
export interface ClientSettingsBackupsResponse {
  slot: string;
  displayKey: string;
  /** 该槽位的备份根目录。 */
  dir: string;
  backups: ClientSettingsBackupEntry[];
}


/** 比对里的一条「仅某一侧有」。 */
export interface ClientSettingsDiffOnlyEntry {
  /** 拍平后的点号路径。 */
  path: string;
  value: unknown;
}


/** 比对里的一条「值不同」。 */
export interface ClientSettingsDiffChangedEntry {
  path: string;
  a: unknown;
  b: unknown;
}


/** `diff_client_settings` 的返回（仅 A 有 / 仅 B 有 / 值不同）。 */
export interface ClientSettingsDiffResponse {
  onlyA: ClientSettingsDiffOnlyEntry[];
  onlyB: ClientSettingsDiffOnlyEntry[];
  different: ClientSettingsDiffChangedEntry[];
  counts: { onlyA: number; onlyB: number; different: number; same: number };
  /** 跨产品比对时归并出的代理语义组；同产品为空数组。 */
  proxyGroups: ClientSettingsProxyGroup[];
  slotA: { key: string; displayKey: string; path: string; installed: boolean };
  slotB: { key: string; displayKey: string; path: string; installed: boolean };
}


export interface CodeBuddyCliStatus {
  configured: boolean;
  authMode?: "settings-env" | "api-key-helper";
  environmentOverride?: boolean;
  settingsPresent: boolean;
  helperPresent: boolean;
  helperSupportsAccountIds: boolean;
  helperCurrent?: boolean;
  migrationRequired?: boolean;
  syncPending?: boolean;
  activeIndex: number | null;
  activeAccountId: string | null;
  activeAccountName: string | null;
  accountCount: number;
  statePath: string;
  /**
   * CLI 是否已被指向**本机网关**（issue #109）。
   *
   * 非 `null` = 已走网关（值就是命中的 URL）⇒「接入 CLI / 切号」会被后端拒绝、
   * 自动轮换会跳过。界面据此把控件置灰并说明原因，而不是让用户点了才看到报错。
   */
  gatewayMode?: string | null;
}


export interface CodeBuddyCliSwitchResult {
  ok: boolean;
  configured: boolean;
  synced: boolean;
  verified?: boolean;
  authMode?: "settings-env" | "api-key-helper";
  activeIndex?: number;
  activeAccountId?: string;
  source?: string;
  skipped?: boolean;
  message?: string;
  error?: string;
}


export interface CodeBuddyCliInstallResult {
  ok: boolean;
  configured: boolean;
  helperPresent: boolean;
  helperSupportsAccountIds: boolean;
  verified?: boolean;
  authMode?: "settings-env" | "api-key-helper";
  message?: string;
  error?: string;
}


export interface GithubConfig {
  owner?: string;
  repo?: string;
  proxy?: string;
}


/**
 * 应用级偏好里**宿主也要读**的那一类（`buddy-switch-core::modules::app_prefs`）。
 *
 * ⚠️ 纯渲染层的偏好**不在这里**：主题 / 语言 / 快捷键 / 自动检查更新走 `localStorage`
 * （判据是「谁需要读它」）。后端一律返回完整对象（缺失字段已按默认值补齐），
 * 因此这里的字段是必填的 —— 前端不再自己兜默认值，免得两处默认值漂移。
 *
 * 字段名与后端**逐字一致**（snake_case，同 `ScheduleConfig` 等）：本仓对后端配置对象
 * 不做 camelCase 适配，类型即线上形状。
 */
/**
 * 界面语言的后端取值（P6 · B4「后端设置校正语言」）。
 * `""` = 未设置（老用户 / 从未切换过语言），前端完全沿用 `localStorage`；
 * 只有显式切换过才会写成对应的 8 语言代码，所有窗口与 WebUI 浏览器以它为准。
 */
export type AppLanguage = "" | "zh" | "zh-TW" | "en" | "de" | "ja" | "ko" | "ru" | "tr";

export interface AppPrefs {
  /** 关闭窗口时隐藏到托盘并保持后台运行；false = 关闭即退出。 */
  close_to_tray: boolean;
  /**
   * 账号授权是否默认在**应用内**完成（内嵌授权窗），不跳出系统浏览器。
   *
   * 默认 `true`。★ 它只是默认路径，不是硬约束：`auth-open.ts` 在开窗失败时会退回
   * 系统浏览器 —— 否则一次建窗失败就等于「登不了账号」。webui / 无内嵌窗口的形态
   * 恒为 `false`（那里没有别的选择）。
   */
  auth_in_app: boolean;
  /**
   * 是否开启外部 Agent 会话监听（给别的客户端装 hook）。默认 `false`。
   *
   * 存在这里是因为**宿主**要在「装/卸 hook」时读它；跟随 `set_app_prefs` 一起读写，
   * 免得一次开关切换把它冲回默认值。
   */
  watch_agent_sessions: boolean;
  /**
   * 首次启动「风险确认」的时间戳（epoch 毫秒）；**0 = 尚未确认**。
   *
   * 它只有渲染层读，却**刻意**存在后端而不是 `localStorage`：清一次站点数据就会
   * 抹掉「已确认风险」的证据（见 `app_prefs.rs` 模块头的例外说明）。
   * 后端归一化只认非负整数，字符串 / 负数 / 小数 / 缺字段一律回落 0 —— 宁可再问一次，
   * 也不能凭空认定用户已同意。
   */
  legal_consent_at: number;
  /**
   * 界面语言（`""` 或 8 语言代码）。默认 `""` = 未设置，前端沿用 `localStorage`；
   * 用户在设置页显式切换后写入，启动时读回做**二次校正**（首屏仍先按 localStorage 渲染）。
   */
  language: AppLanguage;
}


/**
 * 一条「升级前必读」：会改变既有行为的变更（端口 / 数据格式 / 需要手动跟进的步骤）。
 *
 * 为什么单独一档、而不是混进 `sections`：端口这类一旦漏看就是「升级完直接用不了」，
 * 混在十几条更新里必被划走。空数组 = 不渲染该区块（不写「本版无必读项」这种恒显噪声）。
 */
export interface ReleaseNoteBreaking {
  title: string;
  desc?: string;
}


/** 一组更新条目：`title` 是主题，`items` 是「一句话说清结果」（不是提交标题）。 */
export interface ReleaseNoteSection {
  title: string;
  items: string[];
}


/** 更早版本的一组内容（结构与本版 `sections` 同形，历史版本不做「必读」置顶）。 */
export interface ReleaseNoteOlder {
  version: string;
  publishedAt?: string;
  sections: ReleaseNoteSection[];
}


/**
 * 版本说明（发布资产 `release-notes.json` 的形状）。
 *
 * 生产者：`scripts/gen-release-notes.mjs --json`（发布时写进 release 资产，同时打进应用做离线兜底）。
 * 消费者：`UpdateInstallDialog` 的说明阶段 —— **只吃结构化纯文本**，不解析 markdown、
 * 不把 release body 原串塞进 innerHTML（版本说明来自外部发布资产）。
 * 见 `docs/specs/UPDATE-NOTES-ARCH.md` §4。
 */
export interface ReleaseNotes {
  version: string;
  /** ISO 时间；渲染时按当前语言与时区格式化。 */
  publishedAt?: string;
  /** 安装包字节数；缺失时不显示体积，不猜。 */
  size?: number;
  releaseUrl?: string;
  breaking?: ReleaseNoteBreaking[];
  sections?: ReleaseNoteSection[];
  /**
   * 其它版本的说明（发布侧从 `docs/releases/*.md` 全量解析，新→旧）。
   *
   * 只做**数据**：哪些版本该显示由前端按「当前版本 < v ≤ 最新版本」切片
   * （`lib/release-notes.ts` 的 `olderNotes`）。切片放在渲染层而不是发布侧，
   * 是因为「用户从哪一版升上来」只有客户端知道。
   */
  history?: ReleaseNoteOlder[];
}


export interface UpdateInfo {
  ok: boolean;
  current?: string;
  latest?: string;
  latestTag?: string;
  hasUpdate?: boolean;
  releaseName?: string;
  releaseUrl?: string;
  publishedAt?: string;
  /** 这一版的说明。`null` = 查不到（发布侧没产出 / 网络失败），前端要**如实说**，不许假装「本版没有更新」。 */
  notes?: ReleaseNotes | null;
  error?: string;
  message?: string;
}


/** CodeBuddy CN IDE（桌面客户端）状态；与 CodeBuddy CLI 独立。 */
export interface CodeBuddyCnIdeStatus {
  installed: boolean;
  running: boolean;
  dataDir: string | null;
  dbPath: string | null;
  dbExists: boolean;
  appPath: string | null;
  activeAccountId: string | null;
  activeAccountName: string | null;
  detectedFrom?: string;
  statePath?: string;
}


export interface CodeBuddyCnIdeSwitchResult {
  ok: boolean;
  account: string;
  accountId: string;
  dbPath?: string;
  restarted?: boolean;
  message?: string;
  sessionSync?: import("@/lib/switch-session-links").LinkedSwitchReport;
  sessionCopy?: ExtCopyResponse;
}


/**
 * VS Code 内 CodeBuddy 扩展（`tencent-cloud.coding-copilot`）状态。
 *
 * 与 [`CodeBuddyCnIdeStatus`] **刻意分开**：一个是桌面客户端，一个是编辑器里的扩展，
 * 「装了哪个」是两件独立的事（共用加解密流程，但探测目标不同）。
 */
export interface VscodeCodebuddyPluginStatus {
  /** VS Code 用户数据目录是否存在（≠ 扩展已安装）。 */
  installed: boolean;
  /** 扩展是否已安装：`<数据目录>/User/globalStorage/<extensionId>` 存在。 */
  extensionInstalled: boolean;
  running: boolean;
  /** `state.vscdb` 里是否存在会话 secret 行（**只查 key、不解密**，仅用于文案）。 */
  loggedIn: boolean;
  dataDir: string | null;
  dbPath: string | null;
  dbExists: boolean;
  activeAccountId: string | null;
  activeAccountName: string | null;
  detectedFrom?: string;
  statePath?: string;
}


/** JetBrains IDE 里一个受支持产品的配置目录（IDEA / PyCharm，含社区版）。 */
export interface JetbrainsTargetStatus {
  /** 配置目录名，如 `PyCharm2026.2`（= 切换时的选择键）。 */
  configDir: string;
  pluginInstalled: boolean;
  running: boolean;
  loggedIn: boolean;
  secretPath: string;
}


/**
 * JetBrains IDE 内 CodeBuddy 插件状态。
 *
 * ⚠️ 与 VS Code 不同：本机**可能同时装多个 IDE**（IDEA + PyCharm），
 * 一次切换会写入**全部装了插件**的产品 ⇒ 状态是「多目标」的（`targets`）。
 */
export interface JetbrainsCodebuddyPluginStatus {
  /** 配置根下存在任一受支持产品的配置目录。 */
  installed: boolean;
  /** 其中至少一个装了 CodeBuddy 插件。 */
  pluginInstalled: boolean;
  running: boolean;
  loggedIn: boolean;
  configRoot: string | null;
  targets: JetbrainsTargetStatus[];
  activeAccountId: string | null;
  activeAccountName: string | null;
  detectedFrom?: string;
  statePath?: string;
}


/**
 * 两个 CodeBuddy **插件**程序位（VS Code / JetBrains）的切换结果。
 *
 * 后端两条命令返回同一个形状（`programs::switch` 统一出口）⇒ 前端也只定义一份，
 * 避免两处抄写漂移。`dbPath`（VS Code）与 `written`（JetBrains）各自可缺省。
 */
export interface CodebuddyPluginSwitchResult {
  ok: boolean;
  sessionSync?: import("@/lib/switch-session-links").LinkedSwitchReport;
  sessionCopy?: ExtCopyResponse;
  account: string;
  accountId: string;
  dbPath?: string;
  /** JetBrains：本次实际写入的配置目录名列表。 */
  written?: string[];
  restarted?: boolean;
  closedByUs?: boolean;
  /** VS Code：写入前是否已存在会话（用于文案）。 */
  existingSession?: boolean;
  message?: string;
}


/** 两个 CodeBuddy 插件程序位的「从本机探测当前登录」结果。 */
export interface CodebuddyPluginDetectResult {
  ok: boolean;
  /** 本机是否读到该插件的登录 secret。 */
  found: boolean;
  /** 读到了且能在账号库里匹配到账号。 */
  matched?: boolean;
  accountId?: string;
  account?: AccountMeta;
  uid?: string | null;
  message?: string;
}
