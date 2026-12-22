// 账号页抽屉组共享常量 / 小工具（S6）。
// 只放纯数据与无 React 依赖的函数，便于抽屉组件与后续 vitest 复用。

import type { Scope } from "@/lib/scope";
import type { V4Account } from "../../useAccountsData";
import { formatDateTime as formatSharedDateTime } from "../shared/format";

/**
 * 导入 / 导出账号备份支持的网关作用域（accounts_import / accounts_export 真实命令口径：
 * WorkBuddy / Trae / Qoder 三平台；豆包 / Loomy / 小浣熊为独立账本，不走该备份格式）。
 */
export const GATEWAY_ACCOUNT_SCOPES: Scope[] = [
  "wb-cn",
  "wb-global",
  "trae-cn",
  "trae-global",
  "qoder-cn",
  "qoder-global",
];

/**
 * 回收站聚合读取的全部可登录 Agent 作用域（account_trash_list 按 scope 隔离，allSettled 容错）。
 * v14 W9 起含图2 客户端 Agent 的作用域；这些作用域尚未并入 src/lib/scope 的 Scope 联合，
 * 因此此处按 string 处理，调用方按既有 Scope 签名传入。
 */
export const ALL_ACCOUNT_SCOPES: readonly string[] = [
  "wb-cn",
  "wb-global",
  "trae-cn",
  "trae-global",
  "qoder-cn",
  "qoder-global",
  "doubao-cn",
  "loomy-cn",
  "raccoon-cn",
  // v14 W9：图2 客户端 Agent 的作用域（手动导入账号入库后纳入同一台账）。
  "kimi-cn",
  "zcode-cn",
  "codebuddy-cn",
  "gemini-cn",
  "copilot-cn",
  "pi-cn",
  "grokbuild-cn",
  "mcode-cn",
  "agy-cn",
  "omp-cn",
];

/** 导出 / 删除回传键：WorkBuddy=id，Trae=userId，Qoder=uid（与 AccountsPage.setCurrent 同一兜底口径）。 */
export function accountWireId(account: V4Account): string {
  return account.rawId || account.ref.split(":")[1] || account.ref;
}

/** 回收站时间格式（ms → YYYY-MM-DD HH:mm，本地时区；二.8 起走 shared 选项化 full 口径，输出不变）。 */
export function formatTrashTime(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "—";
  return formatSharedDateTime(ms, { style: "full", fallback: "—" });
}

/** 导出备份文件名：buddy-switch-accounts-YYYY-MM-DD.json（与旧导出对话框一致）。 */
export function accountsExportFileName(): string {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `buddy-switch-accounts-${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}.json`;
}
