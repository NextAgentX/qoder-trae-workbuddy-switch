// WS-5：本文件由 src/lib/api.ts 按域机械拆分（codebuddy）。函数体/签名/运行行为保持不变；
// 共享基础设施见 ./client.ts，对外统一由 src/lib/api.ts barrel 重导出。

import type { CodeBuddyCliInstallResult, CodeBuddyCliStatus, CodeBuddyCliSwitchResult, CodeBuddyCnIdeStatus, CodeBuddyCnIdeSwitchResult, CodebuddyPluginDetectResult, CodebuddyPluginSwitchResult, JetbrainsCodebuddyPluginStatus, MemeryMergeReport, VscodeCodebuddyPluginStatus } from "../types";
import { demoModeEnabled } from "../demo-mode";
import { screenshotDemoResponse } from "@/lib/screenshot-demo";
import { call, sessionGroupsAction } from "./client";



export function getCodebuddyCliStatus(): Promise<CodeBuddyCliStatus> {
  return call("get_codebuddy_cli_status");
}


export function installCodebuddyCliHelper(): Promise<CodeBuddyCliInstallResult> {
  return call("install_codebuddy_cli_helper");
}


/**
 * 把 CodeBuddy CLI 切到**本机网关**模式（issue #109 §PR-2）。
 *
 * 一次调用做三件事：建一把 CLI 专用网关 Key、写 `settings.json`（并清掉上游 token 与
 * `apiKeyHelper`）、关掉自动轮换。**互斥**：与「接入 CLI / 切号」不能同时开
 * （两条通道都往 settings 写凭据，混用会让 CLI 把上游 token 发到网关 ⇒ 401）。
 */
/**
 * 从「走本机网关」切回**直连上游**（issue #109）。
 *
 * 会做两件事：清掉 settings 里的三个网关键、按当前账号重建直连凭据。
 * **不会**自动重开自动轮换（切到网关时是被强制关掉的，但自动开启后台任务比自动关闭
 * 更危险 —— 用户可能本来就因别的原因关着）⇒ 看 `rotateDisabled` 决定要不要提示。
 */
export function disableCodebuddyCliGateway(): Promise<{
  ok: boolean;
  changed?: boolean;
  restored?: boolean;
  rotateDisabled?: boolean;
  message?: string;
  error?: string;
}> {
  return call("codebuddy_cli_disable_gateway");
}


export function enableCodebuddyCliGateway(input: {
  region?: string;
  model?: string;
}): Promise<{ ok: boolean; baseUrl?: string; message?: string; error?: string }> {
  return call("codebuddy_cli_enable_gateway", input);
}


export function switchCodebuddyCliAccount(accountId: string): Promise<CodeBuddyCliSwitchResult> {
  // A3-02/A3-05：demo 分支刻意保留 1200ms 假延迟（模拟切换耗时），手工走 screenshotDemoResponse；
  // 该命令已登记在 client.ts 的 DEMO_ONLY_BYPASS_COMMANDS，门禁第 6b 条校验其 case 存在且不与 DEMO_READ 重叠。
  if (demoModeEnabled) {
    return new Promise((resolve, reject) => {
      window.setTimeout(() => {
        try {
          resolve(screenshotDemoResponse("switch_codebuddy_cli_account", { accountId }) as CodeBuddyCliSwitchResult);
        } catch (error) {
          reject(error);
        }
      }, 1200);
    });
  }
  return call("switch_codebuddy_cli_account", { accountId });
}


export function getCodebuddyCnIdeStatus(): Promise<CodeBuddyCnIdeStatus> {
  return call("get_codebuddy_cn_ide_status");
}


export function switchCodebuddyCnIdeAccount(
  accountId: string,
  restart = true,
  options?: import("@/lib/switch-session-links").ExtensionSwitchOptions,
): Promise<CodeBuddyCnIdeSwitchResult> {
  return call("switch_codebuddy_cn_ide_account", { accountId, restart, ...options });
}


export function detectCodebuddyCnIdeAccount(): Promise<{
  ok: boolean;
  found: boolean;
  matched?: boolean;
  accountId?: string;
  message?: string;
}> {
  return call("detect_codebuddy_cn_ide_account");
}


// ---------------------------------------------------------------------------
// P0 §3.3 B 表 · 编辑器内 CodeBuddy 插件（VS Code / JetBrains）两个程序位
// ---------------------------------------------------------------------------
//
// 与 `codebuddy_cn_ide` 同构（状态 / 切换 / 探测三条），差别只在**目标**：
// VS Code 写 `state.vscdb` 的 Safe Storage secret，JetBrains 写
// `options/secret-storage.xml`。后端两条命令走**同一个** `programs::switch` 出口，
// 故返回形状一致（[`CodebuddyPluginSwitchResult`]），前端也只定义一份类型。

export function getVscodeCodebuddyPluginStatus(): Promise<VscodeCodebuddyPluginStatus> {
  return call("get_vscode_codebuddy_plugin_status");
}


export function switchVscodeCodebuddyPluginAccount(
  accountId: string,
  restart = true,
  options?: import("@/lib/switch-session-links").ExtensionSwitchOptions,
): Promise<CodebuddyPluginSwitchResult> {
  return call("switch_vscode_codebuddy_plugin_account", { accountId, restart, ...options });
}


export function detectVscodeCodebuddyPluginAccount(): Promise<CodebuddyPluginDetectResult> {
  return call("detect_vscode_codebuddy_plugin_account");
}


export function getJetbrainsCodebuddyPluginStatus(): Promise<JetbrainsCodebuddyPluginStatus> {
  return call("get_jetbrains_codebuddy_plugin_status");
}


export function switchJetbrainsCodebuddyPluginAccount(
  accountId: string,
  restart = true,
): Promise<CodebuddyPluginSwitchResult> {
  return call("switch_jetbrains_codebuddy_plugin_account", { accountId, restart });
}


export function detectJetbrainsCodebuddyPluginAccount(): Promise<CodebuddyPluginDetectResult> {
  return call("detect_jetbrains_codebuddy_plugin_account");
}


export function getCodebuddyIdeStatus(): Promise<CodeBuddyCnIdeStatus> {
  return sessionGroupsAction("getCodebuddyIdeStatus", { client: "codebuddyIde", variantScope: "ai" });
}


/**
 * ★ issue #86 · 把源账号的 CodeBuddy IDE **长期记忆**合并给目标账号。
 *
 * ## 三条口径
 *
 * 1. **加法**：逐行去重，不覆盖目标已有内容（与「复制会话」同一条纪律）；
 * 2. **只碰正文**：`user-memery-state.json` 的版本语义未知，一律不动 ——
 *    乱改等于告诉客户端「记忆是脏的」；
 * 3. **认不出就拒绝**：记忆文件结构未经取证（本机没有样本），所以纯 markdown 走逐行合并、
 *    JSON 信封只替换识别到的正文键；两者都不是时返回错误并**列出实际键名**，
 *    而不是猜着写坏一份长期记忆。
 *
 * ⚠️ **写操作**：不进演示站的只读命令表。
 */
export function migrateCodebuddyIdeMemory(
  sourceUid: string,
  targetUid: string,
): Promise<MemeryMergeReport> {
  return call("migrate_codebuddy_ide_memory", { sourceUid, targetUid });
}
