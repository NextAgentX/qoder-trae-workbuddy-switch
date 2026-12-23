/**
 * 插件错误码与提示文案 —— 移植 cc-switch `src/lib/api/plugins.ts` 的错误码常量与
 * `PluginsPage.tsx` 的中文提示映射。
 *
 * 后端（`agent_plugin.rs`）对可识别的失败返回纯错误码，前端按当前客户端替换成可操作的中文提示；
 * 未识别的错误原样展示 CLI 输出摘要。
 */
import type { PluginAppKey } from "@/lib/api/center";

/** 工具没装（或不在 PATH 里）时后端返回的错误码。 */
export const PLUGIN_CLI_NOT_INSTALLED = "PLUGIN_CLI_NOT_INSTALLED";

/** CLI 要用户在终端里亲自确认市场声明的命令时后端返回的错误码。 */
export const PLUGIN_NEEDS_TERMINAL_CONFIRM = "PLUGIN_NEEDS_TERMINAL_CONFIRM";

/** 插件装在无法原地更新的位置（Antigravity 旧版的数字目录）时后端返回的错误码。 */
export const PLUGIN_UPDATE_NEEDS_REINSTALL = "PLUGIN_UPDATE_NEEDS_REINSTALL";

/** 插件不是从市场装的（GitHub 地址 / 本地目录 / 从其他工具导入），查不了上游版本。 */
export const PLUGIN_UPDATE_UNSUPPORTED_SOURCE = "PLUGIN_UPDATE_UNSUPPORTED_SOURCE";

/** CLI 要求先登录账号（MiniMax Code 未登录时安装插件）；原样来自 CLI 的 stderr。 */
export const PLUGIN_AUTH_REQUIRED = "PLUGIN_AUTH_REQUIRED";

/** 插件目录正被同应用的其它进程占用（例如 Windows 下运行中的 Antigravity / agy 会话）。 */
export const PLUGIN_IN_USE = "PLUGIN_IN_USE";

/** 各 CLI 的登录命令，提示用户去终端登录时用。 */
export const PLUGIN_LOGIN_COMMAND: Partial<Record<PluginAppKey, string>> = {
  mcode: "mcode login",
};

export interface PluginErrorAppMeta {
  id: string;
  label: string;
  cli: string;
}

export function pluginLoginCommand(app: string, cli: string): string {
  return PLUGIN_LOGIN_COMMAND[app as PluginAppKey] ?? `${cli} login`;
}

/**
 * 把后端错误码翻译成用户能照做的中文提示。
 * `installId` 用于终端确认提示里的安装命令（`claude plugin install <id>`）。
 */
export function describePluginError(
  raw: string,
  app: PluginErrorAppMeta,
  installId?: string,
): string {
  const code = raw.trim();
  switch (code) {
    case PLUGIN_CLI_NOT_INSTALLED:
      return `未检测到 ${app.cli} CLI（${app.label}）：请先安装 ${app.label} CLI 并确保它在 PATH 中，然后点右上角「刷新」。`;
    case PLUGIN_NEEDS_TERMINAL_CONFIRM:
      return `这个插件安装时要在本机运行市场声明的命令，插件中心不会替你同意。请在终端里运行 ${
        installId ? `${app.cli} plugin install ${installId}` : `${app.cli} plugin install <插件>`
      }，确认后再回来刷新。`;
    case PLUGIN_IN_USE:
      return `该插件正被其他 ${app.label} / ${app.cli} 进程占用（如运行中的会话、Hub 或后台服务）。请关闭正在运行的会话或相关进程后重试。`;
    case PLUGIN_UPDATE_NEEDS_REINSTALL:
      return "这个插件装在旧版 Antigravity 用的目录里，无法替它更新。卸载后在「发现」里重新安装，就能装上最新版本。";
    case PLUGIN_UPDATE_UNSUPPORTED_SOURCE:
      return `这个插件不是从 ${app.label} 市场安装的（例如从 GitHub 地址、本地目录安装或从其他工具导入），查不到它的新版本，也无法替它更新。请从原来的安装来源更新，例如在终端重新执行 ${app.cli} plugin install <原安装地址>。`;
    case PLUGIN_AUTH_REQUIRED:
      return `${app.label} 需要先登录账号。请在终端里运行 ${pluginLoginCommand(app.id, app.cli)} 登录，再回来重试。`;
    default:
      return raw;
  }
}