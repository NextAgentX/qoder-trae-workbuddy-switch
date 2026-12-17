/**
 * 旧设置分区 → 新目的地映射（IR-1 M-10 / IDP-4）。
 *
 * ## 背景
 *
 * 交互重设计 §4.11：全局设置只保留**应用级** 4 组（外观、启动与更新、
 * 账号空间 / 工作区设置去向说明、备份与关于）；旧的 10 个产品设置分区
 * （account / checkin / schedule / client / network / cli / diagnostics /
 * logs / plugins / backup）不再在本页渲染。
 *
 * IDP-4：旧设置 10 分区的深链 / 快捷方式**保留重定向到新位置，不保留旧 UI**。
 * 本文件是路由重定向与去向说明卡片共用的同一张映射表 —— 不复制表，避免漂移。
 *
 * ## 映射口径
 *
 * | 旧分区 | 新目的地 | 依据 |
 * |:---|:---|:---|
 * | account（账号与登录） | accounts | 账号库按产品 + 区域分家，对象旁设置 |
 * | checkin（签到与积分） | overview | 概览行动 + 账号页（spec §4.11） |
 * | schedule（计划任务） | automation | 自动化工作台 |
 * | client（客户端） | config | 配置与接入 |
 * | cli（CodeBuddy CLI） | config | 配置与接入 |
 * | network（网络） | gateway | 网关 / 出站连接 |
 * | diagnostics（权限与诊断） | trust | 隐私与安全 · 信任 |
 * | logs（日志） | trust | 隐私与安全 · 审计 |
 * | plugins（插件管理） | plugins | 扩展工作台 |
 * | backup（备份与恢复） | settings | 应用级备份能力，仍留在本设置页 |
 */

import type { Destination } from "./platforms/registry";

/** 旧分区 → 新目的地映射（不含留在本页的 backup）。 */
export const LEGACY_SECTION_RELOCATION: Readonly<Record<string, Destination>> = {
  account: "accounts",
  checkin: "overview",
  schedule: "automation",
  client: "config",
  cli: "config",
  network: "gateway",
  diagnostics: "trust",
  logs: "trust",
  plugins: "plugins",
};

/** 仍留在本设置页的旧分区（应用级能力，不迁移）。 */
export const RELOCATION_STAY_SECTIONS: readonly string[] = ["backup"];

/**
 * 解析旧 `?section=` 落点。
 *
 * - 备份 / 恢复 → `settings`（留在本页）；
 * - 已映射分区 → 对应新目的地；
 * - 未知 / 缺失 → `null`（留在本页，不重定向；fail-closed，不把任意串塞进路由）。
 */
export function relocateLegacySection(raw: string | null | undefined): Destination | null {
  if (!raw) return null;
  if (RELOCATION_STAY_SECTIONS.includes(raw)) return "settings";
  return LEGACY_SECTION_RELOCATION[raw] ?? null;
}

/** 去向说明卡片展示的迁移条目（旧分区 → 新目的地），顺序即卡片展示顺序。 */
export const RELOCATION_ENTRIES: readonly { legacy: string; dest: Destination }[] = [
  { legacy: "account", dest: "accounts" },
  { legacy: "checkin", dest: "overview" },
  { legacy: "schedule", dest: "automation" },
  { legacy: "client", dest: "config" },
  { legacy: "cli", dest: "config" },
  { legacy: "network", dest: "gateway" },
  { legacy: "diagnostics", dest: "trust" },
  { legacy: "logs", dest: "trust" },
  { legacy: "plugins", dest: "plugins" },
];
