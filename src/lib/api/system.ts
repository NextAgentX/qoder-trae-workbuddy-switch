// WS-5：本文件由 src/lib/api.ts 按域机械拆分（system）。函数体/签名/运行行为保持不变；
// 共享基础设施见 ./client.ts，对外统一由 src/lib/api.ts barrel 重导出。

import type { ClientSettingsDiffResponse, ClientSettingsReadResponse, ClientSettingsSlotsResponse, ClientSettingsWriteResult, AppPrefs, GithubConfig, Region, UpdateInfo } from "../types";
import { demoModeEnabled, demoUnavailableMessage } from "../demo-mode";
import { t } from "../i18n";
import { scopeOf } from "../scope";
import { call, isDesktop, isWebui, openDataDir } from "./client";



/** 打开系统设置授权面板（桌面端专用；webui 模式由服务进程权限决定，无操作）。 */
export function openPermissionSettings(
  target?: "app_management" | "all_files",
): Promise<void> {
  if (demoModeEnabled) return Promise.reject(new Error(demoUnavailableMessage()));
  if (isWebui()) return Promise.resolve();
  return call("open_permission_settings", { target: target ?? "app_management" });
}


/** 权限自检：桌面端写探针；webui 模式由服务进程权限决定。 */
export function checkAuthPermission(): Promise<{
  ok: boolean;
  message?: string;
  error?: string;
  dir?: string;
  hint?: string;
}> {
  if (demoModeEnabled) return Promise.reject(new Error(demoUnavailableMessage()));
  if (isWebui()) {
    return Promise.resolve({
      ok: true,
      message: t("shared.api.webuiPermissionByProcess"),
      hint: "",
    });
  }
  return call("check_auth_permission");
}


/** 在 Finder 中显示当前 App（桌面端专用；webui 无操作）。 */
export function revealAppInFinder(): Promise<void> {
  if (demoModeEnabled) return Promise.reject(new Error(demoUnavailableMessage()));
  if (isWebui()) return Promise.resolve();
  return call("reveal_app_in_finder");
}


/**
 * 打开 **WorkBuddy 客户端**的数据目录（在文件管理器中）。
 *
 * ⚠️ 这是 {@link openDataDir} 的**薄壳**（只为既有调用点保留）。新代码请直接传 `scope` ——
 * 多一层「按平台选函数」的分支正是 P2 要消除的形态。
 */
export function openWorkbuddyDataDir(region?: Region): Promise<{
  ok?: boolean;
  path?: string;
  capability?: string;
  label?: string;
  supportedOn?: string;
  reason?: string;
}> {
  // P5 T03：改调参数化命令 `open_data_dir`（`scope` 决定平台与区域）。旧 `open_workbuddy_data_dir`
  // 保留为别名（见 `ALIASES`）。
  return openDataDir(scopeOf("workbuddy", region ?? "cn"));
}


/** 在系统文件管理器中打开该版本的账号库所在目录（设置页）。 */
export function openAccountsDir(region?: Region): Promise<{ ok: boolean }> {
  return call("open_accounts_dir", region ? { region } : undefined);
}


// ---------------------------------------------------------------------------
// 上游客户端 settings.json 统一托管（读 · 编辑 · 备份 · 恢复 · 差异比对）
// ---------------------------------------------------------------------------
//
// ⚠️ 管的是**被本工具代理的上游客户端**（WorkBuddy 两版 + Trae 四个程序位）自己的
// `settings.json`，**不是**本工具自己的 `~/.buddy-switch/**`。槽位路径由后端规格表
// （core `client_settings::CLIENT_SLOTS`）唯一决定，前端**不得**自行拼路径。
//
// ⚠️ 只读的 4 条（slots / read / backups / diff）进演示只读表；patch / restore 是**写操作**，
// 演示模式下由页面侧统一提示不可用（`call` 对非只读命令会直接 reject）。

/** 列出 6 个槽位（未安装者 `installed:false` **仍在列表**）。 */
export function listClientSettingsSlots(): Promise<ClientSettingsSlotsResponse> {
  return call("list_client_settings_slots");
}


/** 读取某槽位的原文 + 解析后键值 + 格式指纹。未安装**不是错误**（`installed:false`）。 */
export function readClientSettings(slot: string): Promise<ClientSettingsReadResponse> {
  return call("read_client_settings", { slot });
}


/**
 * 键值级 patch（**格式保持**：缩进 / 换行 / 未知键 / 键顺序逐字节不变）。
 *
 * @param patch 形如 `{ "<点号路径>": <新值> }`（如 `claw.channels.wechatmp.enabled`）。
 *   幂等：值与现状相同时后端返回 `changed: false`（不写盘、不备份）。
 *   客户端运行中会被后端拒绝（`client.settings.process_running`）。
 */
export function patchClientSettings(
  slot: string,
  patch: Record<string, unknown>,
): Promise<ClientSettingsWriteResult> {
  return call("patch_client_settings", { slot, patch });
}


/** 任选两个槽位比对（仅 A 有 / 仅 B 有 / 值不同）。 */
export function diffClientSettings(
  slotA: string,
  slotB: string,
): Promise<ClientSettingsDiffResponse> {
  return call("diff_client_settings", { slotA, slotB });
}


// ---------------------------------------------------------------------------
// 阶段 4：自动更新
// ---------------------------------------------------------------------------

export function getGithubConfig(): Promise<GithubConfig> {
  return call("get_github_config");
}


export function saveGithubConfig(config: GithubConfig): Promise<GithubConfig> {
  return call("save_github_config", {
    config: config as unknown as Record<string, unknown>,
  });
}


export function checkUpdate(proxy?: string, force?: boolean): Promise<UpdateInfo> {
  return call("check_update", { proxy: proxy?.trim() || null, force: force ?? false });
}


/** 重启 App（桌面端专用；webui 无操作）。守卫在 wrapper 内部，保证「webui 不可达」由本函数自证。 */
export function relaunchApp(): Promise<void> {
  if (demoModeEnabled) return Promise.reject(new Error(demoUnavailableMessage()));
  if (isWebui()) return Promise.resolve();
  return call("relaunch_app");
}


// ---------------------------------------------------------------------------
// 应用级偏好（仅桌面端；webui 没有可关闭的窗口，故不提供同名接口，卡片也不在 webui 渲染）
// ---------------------------------------------------------------------------

/**
 * 读取应用级偏好里「宿主也要读」的那一类（目前只有 `close_to_tray`）。
 *
 * 纯渲染层的偏好（主题 / 语言 / 快捷键 / 自动检查更新）**不走这里** ——
 * 它们在 `localStorage`，同步可得，见 `lib/update-preference.ts` 等。
 */
export function getAppPrefs(): Promise<AppPrefs> {
  if (demoModeEnabled) return call("get_app_prefs");
  /* webui 没有宿主进程，`app_prefs.json` 无人维护 ⇒ 这里给「未确认风险」的默认形状，
     风险确认弹层在 webui 下不渲染（见 `legal-consent-dialog.tsx`）。
     `auth_in_app` 给 `false`：webui 没有内嵌窗口，授权只能在浏览器里做。 */
  if (!isDesktop())
    return Promise.resolve({
      close_to_tray: true,
      legal_consent_at: 0,
      auth_in_app: false,
      watch_agent_sessions: false,
      language: "" as const,
    });
  return call("get_app_prefs");
}


/** 保存应用级偏好，返回**归一化后的回读值**（非法值回落默认，见后端模块头）。 */
export function setAppPrefs(prefs: AppPrefs): Promise<AppPrefs> {
  /* 演示模式下这条命令**真的能读写**（会话内状态），不是假控件 ——
     它只改本应用自己的偏好，演示站没有理由拒绝它。 */
  if (demoModeEnabled) return call("set_app_prefs", { prefs: prefs as unknown as Record<string, unknown> });
  if (!isDesktop()) return Promise.resolve(prefs);
  return call("set_app_prefs", { prefs: prefs as unknown as Record<string, unknown> });
}


// ---------------------------------------------------------------------------
// 内嵌授权窗（公共设置 `auth_in_app`）
// ---------------------------------------------------------------------------
//
// 三个平台的登录都是「授权页 URL + 后端轮询取令牌」，所以把授权页从系统浏览器搬到
// 应用内窗口，链路其余部分不用改。**这仍是默认路径而非唯一路径**：调用方必须在
// 失败时退回系统浏览器（见 `lib/auth-open.ts`）。

/**
 * 打开**一个新的**授权窗；返回值里的 `label` 是关窗凭据。
 *
 * ★ 每次调用都新建窗口 + 独立数据目录（多账号并行登录、互不覆盖）。
 * ★ `key` 只用于 label 命名与诊断（`wb-cn` / `trae-…` / `qoder-…`）。
 * ★ `url` 由后端做形状校验（只允许 https / 本机回环），前端不需要自己判。
 */
export interface AuthWebviewOpenResult {
  opened: boolean;
  url: string;
  label: string;
}


/** 在应用内打开账号授权页（公共设置 `auth_in_app`）。 */
export function authWebviewOpen(key: string, url: string): Promise<AuthWebviewOpenResult> {
  return call<AuthWebviewOpenResult>("auth_webview_open", { key, url });
}


/** 关闭某个授权窗（按 [`authWebviewOpen`] 返回的 `label`；幂等，没开也 OK）。 */
export function authWebviewClose(label: string): Promise<{ closed: boolean; label: string }> {
  return call<{ closed: boolean; label: string }>("auth_webview_close", { label });
}


// ---------------------------------------------------------------------------
// 开机自启（仅桌面端；webui 不提供同名接口，卡片也不在 webui 渲染）
// ---------------------------------------------------------------------------

/** 查询系统当前的开机自启注册状态（桌面端）。 */
export function getLaunchAtLoginEnabled(): Promise<boolean> {
  if (demoModeEnabled) return call("get_launch_at_login_enabled");
  if (!isDesktop()) return Promise.resolve(false);
  return call("get_launch_at_login_enabled");
}


/** 注册 / 移除系统开机自启，返回回读后的权威状态（桌面端）。 */
export function setLaunchAtLoginEnabled(enabled: boolean): Promise<boolean> {
  if (demoModeEnabled) return Promise.reject(new Error(demoUnavailableMessage()));
  if (!isDesktop()) return Promise.resolve(false);
  return call("set_launch_at_login_enabled", { enabled });
}
