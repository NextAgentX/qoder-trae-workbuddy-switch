// WS-6：本文件由 src/lib/trae-types.ts 按域机械拆分（labels）。声明体/签名保持不变；对外统一由 src/lib/trae-types.ts barrel 重导出。

import { t } from "@/lib/i18n";
import type { TraeProgramId, TraeRegionId, TraeVariantId } from "./common";



/**
 * 程序位的展示名（收敛后只剩合并版 `Trae`）。
 *
 * ⚠️ 与 {@link traeVariantLabel} 的区别：本函数**只接程序位标识**。
 * 之所以仍然过词表，是为了让「程序位有哪些、各自叫什么」只有**一处**可查，
 * 将来新增程序位时 `zh.ts` 的 `TranslationKey` 会编译期提醒补英文条目。
 */
export function traeProgramLabel(program: TraeProgramId): string {
  // 收敛后唯一可选取值。`TraeWork` / `TraeCode` 是**退役**程序位：官方已把它们
  // 合并进 `Trae`（issue #28），界面上不再出现，返回合并版的名字才是事实。
  void program;
  return t("trae.program.trae");
}


/**
 * `TraeVariantId` → 展示名。
 *
 * 区域 → 客户端产品名；程序位 → 客户端的官方别名写法。
 * 与 Rust 侧 `TraeRegion::display_name()` / `program_spec().display_name` 同源。
 *
 * ★ **退役变体按其现在的落点显示**（issue #28 收敛）：`trae_work` / `trae_cn` /
 * `global` / `global_trae_code` 这四个历史标识在**老 Key 记录 / 老网关日志**里仍有，
 * 它们现在全部落到该区域的**合并版客户端** ⇒ 显示合并版的名字才是准确描述。
 * 显示 `TraeWork CN` 反而会指向一个已被卸载、不再可切换的客户端。
 *
 * **什么场景用它**：手上只有标识、需要**立刻**显示名字时（例如登录弹窗要说清
 * 「正在为哪条线登录」）。能拿到后端探测结果时优先用 `variantLabel`，避免前端多维护文案。
 */
export function traeVariantLabel(variant: TraeVariantId): string {
  switch (variant) {
    // 区域名（Trae 侧）：客户端自己的产品名，见 `trae.region.*` 的说明。
    case "cn":
      return t("trae.region.cn");
    case "global":
      return t("trae.region.global");
    // 合并后的客户端：两个区域各一个。
    case "trae_merged":
      return t("trae.program.traeCn");
    case "global_trae_merged":
      return t("trae.program.traeGlobal");
    // ⚠️ `trae` 有两种身份：作为**程序位标识**是合并版；作为**变体参数**是
    //   改造前的国内 TraeCode 落盘标识（`TraeVariant::parse("trae")`）。两者现在
    //   指向同一个客户端，故共用同一个展示名。
    case "trae":
      return t("trae.program.traeCn");
    // 退役的国内两条：老记录里出现，一律显示合并版的名字（见函数头）。
    case "trae_cn":
    case "trae_code":
    case "trae_work":
      return t("trae.program.traeCn");
    // 退役的国际两条：同上，落国际合并版。
    case "global_trae_code":
      return t("trae.program.traeGlobal");
    // 不可达（上面的分支已覆盖 `TraeVariantId` 的全部取值）；保留旧兜底值不动。
    default:
      return t("trae.program.trae");
  }
}


/**
 * `TraeVariantId` → **区域**展示名（国内版 / 国际版）。
 *
 * 与 {@link traeVariantLabel} 的分工：后者回答「这个标识自己是谁」（程序位就叫程序名），
 * 本函数只回答「它落在哪个区域」。
 *
 * ## 用途（2026-09-30 收窄）
 *
 * 原先它的两个用途之一是 API Key 的「归属」列 —— **那个用法已撤掉**：
 * 程序位现在真的决定行为（`/v1/models` 列哪份清单、请求体带哪个 `function`，
 * 见 `trae-api-key-table.tsx` 的 `PROGRAMS`），所以列里必须显示**程序位**，
 * 显示区域会让「TraeWork 与 TraeCode 两把 Key」看起来一模一样。
 * 现在它只服务于「只关心账号体系落在哪一档」的场景 —— 目前是 API Key 归属 badge
 * 的 `title`（提示该 Key 走哪本账号库）。
 *
 * ⚠️ 为什么不能直接用 `traeVariantLabel`：历史上写进 Key 记录的是**改造前的产品线标识**
 * （`trae_work` / `trae_cn`），而那两个产品线**都是国内构建**。照 `traeVariantLabel`
 * 显示就会得到「TraeWork / TraeCode」两个名字，而它们在**账号库**维度上完全相同
 * （同一本国内账号库、同一个池、Token 统计里同属「国内版」一档）——
 * 本函数回答的正是那个维度。
 *
 * 未建模的组合（例如国际版程序位，本机未安装）交回 {@link traeVariantLabel}，
 * **不猜**：宁可显示它的本名，也不要替后端发明一个区域。
 */
export function traeRegionLabelOf(variant: TraeVariantId): string {
  switch (variant) {
    case "global":
    // 国际版 TraeCode 也落国际区域（它与 `global` 是同一区域的两条程序）。
    case "global_trae_code":
    // 合并版国际客户端（issue #20）同样落国际区域。
    case "global_trae_merged":
      return t("trae.region.global");
    case "cn":
    case "trae_work":
    case "trae_cn":
    // 合并后的客户端 `trae` / `trae_merged` 落**国内**（后端
    // `TraeVariant::parse("trae") == Trae`、`TraeMerged.region() == Cn`）。
    case "trae":
    case "trae_merged":
      return t("trae.region.cn");
    default:
      return traeVariantLabel(variant);
  }
}


/**
 * `TraeVariantId` → **区域标识**（P5 T03）。
 *
 * ## 为什么需要它
 *
 * P5 把命令面按 `scope` 参数化，而 `scope` 是 `${平台}-${区域}` —— **只认区域**。
 * 但 Trae 侧的调用方手上常常只有一个 `TraeVariantId`（它把「区域 × 程序位」合成了一个字段，
 * 见类型注释），所以需要一个**明确的**「变体 → 区域」映射出口。
 *
 * ## 与 {@link traeRegionLabelOf} 的关系
 *
 * 两者是**同一套映射的两种输出**：那个返回展示名（给界面），本函数返回区域标识（给 scope）。
 * ⚠️ 故意分成两个函数、而不是「返回标识再翻译」：调用方要的是不同的东西，
 * 让每个调用点各写一遍 `.map(...)` 只会让映射散开。
 *
 * ## 为什么 `default` 抛错而不是猜
 *
 * `TraeVariantId` 是**闭合联合** ⇒ 上面已覆盖全部取值，`default` 在类型层面不可达。
 * 留 `never` 检查是让**将来新增变体时编译期就报错**，而不是静默落进某个默认区域 ——
 * 那会把登录态 / 账号库写进**错的区域**（`traeRegionLabelOf` 的注释也强调过「不猜」）。
 */
export function traeRegionOf(variant: TraeVariantId): TraeRegionId {
  switch (variant) {
    case "global":
    // 国际版 TraeCode 也落国际区域（它与 `global` 是同一区域的两条程序）。
    case "global_trae_code":
    // 合并版国际客户端（issue #20）。
    case "global_trae_merged":
      return "global";
    case "cn":
    // `trae_work` / `trae_cn` 是改造前的产品线标识，两者**都是国内构建**。
    case "trae_work":
    case "trae_cn":
    // `TraeProgramId` 的 `trae_code`：程序位不含区域，按其归属的国内库处理。
    case "trae_code":
    // `TraeProgramId` 的 `trae`（合并版客户端，issue #20）：同样落国内 ——
    // 后端 `TraeVariant::parse("trae") == Trae`（`region() == Cn`），
    // 而合并版变体 `trae_merged` 的 `region()` 也是 `Cn`。
    case "trae":
    case "trae_merged":
      return "cn";
    default: {
      const exhaustive: never = variant;
      throw new Error(`未知的 TraeVariantId：${String(exhaustive)}`);
    }
  }
}
