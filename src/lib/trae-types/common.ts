// WS-6：本文件由 src/lib/trae-types.ts 按域机械拆分（common）。声明体/签名保持不变；对外统一由 src/lib/trae-types.ts barrel 重导出。




/**
 * Trae 模块前端类型。
 *
 * **命名约定**：字段名与 Rust 侧响应体逐字一致（camelCase）。Trae 模块刻意让
 * 「磁盘、Tauri 响应、HTTP 响应」三处同形，因此这里不需要任何字段转换——
 * 若某天后端把某个字段改回 snake_case，TypeScript 不会报错但页面会读到
 * `undefined`，所以后端有专门的护栏测试钉住 camelCase（见 core 的
 * `settings_use_camel_case_on_disk_and_on_wire` / `account_view_exposes_camel_case_wire_fields`）。
 */

/** JWT 到期状态。 */
export type TraeJwtStatus = "ok" | "warn" | "expired" | "unknown";


/** 客户端环境状态（`get_trae_env`）。 */
export interface TraeEnvStatus {
  installed: boolean;
  running: boolean;
  version: string | null;
  path: string | null;
  dataDir: string | null;
  dataDirExists: boolean;
  platform: string;
  configuredPath: string | null;
  /**
   * `configuredPath` 是否**仍指向一个真实文件**（后端 `env_status`，issue #20）。
   *
   * ## 为什么要单独下发
   *
   * 后端在自定义路径失效时会**静默回落**到自动探测（客户端合并/升级会搬走甚至卸载
   * 旧 exe，不该因此卡住启动）。于是界面会显示「已检测到」，而设置页仍摆着一个
   * 不存在的路径 —— 用户无从知道该改。本字段就是给设置页做那条提示用的。
   *
   * `configuredPath` 为空时恒为 `false`；调用方**只在「填了且失效」时提示**。
   */
  configuredPathExists: boolean;
  /**
   * **按区域**配置的客户端路径（键 = {@link TraeRegionId}），未配置的区域为 `null`。
   *
   * ## 为什么必须有它（issue #20）
   *
   * `configuredPath` 是**全局视角**下的单值 —— 它取「检测到的那条线所属区域」的路径。
   * 设置页是**按区域**渲染的：用户在国际版页面上必须看到国际版的值，
   * 拿 `configuredPath` 会张冠李戴（在国内版页面看到国际版的路径）。
   * 因此后端把每个区域的值都下发，由设置页按当前区域取。
   */
  configuredPaths: Record<TraeRegionId, string | null>;
  /**
   * `configuredPaths` 每个区域的值是否**仍指向一个真实文件**（判据同
   * {@link configuredPathExists}）。设置页的「路径已失效」提示据此**按区域**判定。
   */
  configuredPathsExist: Record<TraeRegionId, boolean>;
  /**
   * 自动探测到的**产品线变体**稳定标识（`"trae_work"` / `"trae_cn"`）。
   *
   * 自动探测横跨全部变体挑最近活跃的那一个，所以界面必须说得出挑中的是谁。
   * 推不出来时为 `null`（调用方可省略标签，不要显示猜测值）。
   */
  variant: TraeVariantId | null;
  /**
   * 产品线**展示名**（`"TraeWork CN"` / `"Trae CN"`），可直接上界面。
   *
   * 与 Rust 侧 `variant::TraeVariant::display_name()` 同源；`Trae Work` 这个名字
   * 来自客户端 `product.json` 的 `nameAlias`（`TRAE SOLO CN` 自称 `TraeWork CN`）。
   */
  variantLabel: string | null;
}


/** 产品线变体标识。 */
/**
 * **区域标识**（持久化轴）：国内版 / 国际版。
 *
 * 账号库、分组、设备绑定、签到、积分、冷却、日志都按它分家 ——
 * 因为国内与国际是两套**互不相通**的账号体系。与 Rust 侧 `TraeRegion::as_str()` 同源。
 */
export type TraeRegionId = "cn" | "global";


/**
 * **程序位标识**（执行轴）：登录态写进哪个客户端、启动谁。
 *
 * 与 Rust 侧 `TraeProgram::as_str()` 同源。区域决定「账号属于哪套体系」，
 * 程序只决定「落到哪个客户端」。
 *
 * ## 三个取值的来历（issue #20）
 *
 * - `trae_work` / `trae_code`：改造前的两条产品线，各自对应一个客户端；
 * - `trae`：2026-10-13 客户端把上面两条**合并**成的一个客户端（CN `Trae CN`、
 *   国际 `Trae`）。
 *
 * ⚠️ `trae` 与 `trae_code` **候选名逐字相同**（客户端合并时复用了 TraeCode 的目录名
 * 与 exe 名），但它们是**两条不同的程序位**、两个不同的**变体**
 * （`trae_merged` / `global_trae_merged`）⇒ 快照目录、Key 归属、日志分档各自独立。
 * 这正是「Trae 是 Trae、TraeCode 是 TraeCode」在数据层的落点。
 */
export type TraeProgramId = "trae_work" | "trae_code" | "trae";


/**
 * 发给后端的「目标」标识 —— **区域与程序位共用一个字段**（后端宽容解析）。
 *
 * @deprecated P5 §2.6：`variant` 一词双义（既指区域、又指程序位），是 VOCABULARY §4 里
 * 最要命的混淆。**新代码不得再引入 `TraeVariantId`**，请改用两根正交轴：
 * {@link TraeRegionId}（持久化：账号库 / 端点）+ {@link TraeProgramId}（执行：写哪个客户端）。
 * 现有引用待逐段迁移（截至 2026-10-05 前端仍有 12 文件 81 处，故暂不能删除本类型）。
 *
 * `trae_work` / `trae_cn` 是改造前的产品线标识，现在表示**国内区域下的两个程序位**
 * （`trae_work`＝TraeWork 客户端、`trae_cn`＝TraeCode 客户端）。保留它们是为了：
 * 账号类接口按区域取库（两者都落国内库），而切换/快照类接口能据此确定**客户端**。
 *
 * `global_trae_code` 是**国际版 TraeCode**（与 `global`＝国际版 TraeWork 分家，
 * 见 `TraeVariant::GlobalTraeCode`）。它必须与 `global` 分开：
 * 两者只差一个后缀，混用会把登录态写进错的客户端。
 *
 * `trae_merged` / `global_trae_merged` 是**合并后的客户端**（issue #20）。
 * 它们与 `trae_cn` / `global_trae_code` **候选名逐字相同**但**变体不同** ——
 * 变体是快照目录 / Key 归属 / 日志分档的派生来源，共用变体会让两条程序位的快照
 * 挤进同一个目录（用户报障原文）。⚠️ 因此**绝不能**用「变体」反推程序位名字：
 * 那正是「点 Trae 却提示 TraeCode」那次缺陷的成因。
 */
export type TraeVariantId =
  | TraeRegionId
  | "trae_work"
  | "trae_cn"
  | "global_trae_code"
  | "trae_merged"
  | "global_trae_merged"
  | TraeProgramId;


/**
 * 单个**程序位**的安装/运行状态（`get_trae_variants().variants[].programs[]`）。
 *
 * 「区域 → 程序位」是两层：区域决定账号体系，程序位决定客户端。
 * 卡片上的切换按钮就是按它渲染的（每枚按钮对应一个程序位）。
 */
export interface TraeProgramStatus {
  /** 程序位标识（`trae_work` / `trae_code` / `trae`）。 */
  program: TraeProgramId;
  /**
   * 展示名。规则 = **国内版带 ` CN` 后缀、国际版不带后缀**，六个名字两两不同：
   * `TraeWork CN` / `TraeCode CN` / `Trae CN`（国内）· `TraeWork` / `TraeCode` / `Trae`（国际）。
   *
   * ★ 六个名字**逐字等于客户端自己的字符串**（`nameAlias` / `nameShort`）。
   * ⚠️ 更正前的约定是「国际版带 `AI` 后缀」—— 错的，且 `Trae AI` 会同时指
   * 国际 TraeCode 与国际合并版（Key 归属下拉里两个同名选项）。
   */
  label: string;
  /** 客户端 `product.json` 的官方别名（诊断与核对用）。 */
  nameAlias: string;
  /**
   * 切换时回传的标识。
   *
   * 自 2026-09-28（issue #3）起**每个程序位都有值**：此前 `(国际版, TraeCode)`
   * 未建模，后端回 `null`、按钮必须禁用。现在四个组合都已建模，
   * `null` 这个形态不再出现 —— 类型收成非空，是为了让「忘了建模」在编译期暴露，
   * 而不是在界面上表现成一枚灰按钮。
   */
  variant: TraeVariantId;
  installed: boolean;
  running: boolean;
  version: string | null;
  path: string | null;
  /**
   * 客户端**最近被用过**的 userData 目录（后端 `platform::select_data_dir_for`，按活跃度）。
   *
   * ⚠️ 它不是「登录态在哪个目录」—— 需要后者时用 {@link TraeProgramStatus.writeDataDir}。
   */
  dataDir: string | null;
  dataDirExists: boolean;
  /**
   * 该目录里**是否真的存在** `storage.json`（后端 `platform::storage_json_present`，issue #136）。
   *
   * 与 {@link dataDirExists} 是**两个问题**：目录在，文件不一定在。
   * 真机现场：`%APPDATA%\Trae CN` 有 Cache / Local Storage（客户端跑过），
   * 但 `User\globalStorage\storage.json` 从未生成 —— 此时 `dataDirExists = true`
   * 而本字段为 `false`，界面**不得**再说「已探测的登录态目录」。
   */
  storageJsonExists: boolean;
  /**
   * **写侧** userData 目录（后端 `platform::detect_data_dir_for`：候选表里**首个存在**的）。
   *
   * 与 {@link TraeProgramStatus.dataDir} 语义不同且**真机上不同值**：那是「客户端最近在用
   * 哪个」，这是「切换器**正在操作**哪个」—— 快照读写 / 保存守卫 / `overview_for().dataDir`
   * 用的都是它，即「登录态在哪」。
   *
   * 真机现场：`TRAE SOLO CN` 有登录态却更旧、更活跃的是 `TRAE SOLO`（**国际版**），
   * 于是拿 `dataDir` 展示会让国内版页签写出国际版目录。
   */
  writeDataDir: string | null;
  writeDataDirExists: boolean;
}


/**
 * 单条**区域**的环境状态（`get_trae_variants().variants[]`）。
 *
 * 与 [`TraeEnvStatus`] 的区别：`TraeEnvStatus` 是**自动挑中的那一条**（单一视角），
 * 本类型是**每个区域各自的状态**（并排视角）—— 界面顶部的区域切换器用它。
 *
 * 区域级字段（`installed` / `running` / `version` / …）是「该区域**任一**程序已装」
 * 的汇总（国际版目前只装了 TraeWork），精确到程序请看 `programs`。
 */
export interface TraeVariantStatus {
  variant: TraeRegionId;
  /**
   * 区域名（`"Trae CN"` / `"Trae"`，**客户端自己的产品名**），与 Rust
   * `TraeRegion::display_name()` 同源。
   *
   * ⚠️ 与 `shared.region.version.*`（`国内版` / `国际版`）**不是一回事**：后者是
   * **跨平台**的区域**词**，用于**组合**标签（作用域芯片 = 平台 + 区域词 ⇒「Trae 国内版」），
   * 且 WorkBuddy 也读它。两者漂了会让演示站与真机文案不同 —— 有跨层门禁钉住。
   */
  variantLabel: string;
  /**
   * 该区域**用户看得见的那一页**所在的域，是**可直接拼 URL 的基址**。
   *
   * 授权页 = `${consoleBase}/authorization`，「关于」外链 = `consoleBase` 本身。
   * 与 Rust `region_endpoints(region).console_base` 同源（客户端 `bootConfig.consoleHost`），
   * **域按区域分家**：国内 `https://www.trae.cn`、国际 `https://www.trae.ai`。
   *
   * 前端**不得**另立一份域常量 —— 漏改的症状不是报错，而是国际版用户被静默导到国内站。
   */
  consoleBase: string;
  installed: boolean;
  running: boolean;
  version: string | null;
  path: string | null;
  /** 主程序「最近被用过」的目录（见 {@link TraeProgramStatus.dataDir} 的告诫）。 */
  dataDir: string | null;
  dataDirExists: boolean;
  /**
   * 该目录里是否真的有 `storage.json`（与 {@link TraeProgramStatus.storageJsonExists} 同源）。
   *
   * 账号页空态用它区分「已探测的登录态目录」与「预期位置」——
   * 用 `dataDirExists` 判会把一个**空壳目录**说成「登录态在这儿」。
   */
  storageJsonExists: boolean;
  /** 主程序的**写侧**目录 —— 「客户端环境」行要核对「登录态在哪」时用它。 */
  writeDataDir: string | null;
  writeDataDirExists: boolean;
  /** 该区域下的程序位（卡片上每个账号要渲染的切换控件）。 */
  programs: TraeProgramStatus[];
}


/** 全部产品线的环境状态（`get_trae_variants`）。 */
export interface TraeVariantsStatus {
  platform: string;
  /** **顺序稳定**（与 Rust `TraeVariant::all()` 一致），可直接按序渲染图标。 */
  variants: TraeVariantStatus[];
}


/** 平台受限能力说明（`get_trae_capabilities`）。 */
export interface TraeUnsupported {
  capability: string;
  label: string;
  supportedOn: string;
  reason: string;
}


/** 平台能力清单。 */
export interface TraeCapabilities {
  platform: string;
  processControl: boolean;
  clientDetection: boolean;
  userDataDir: string | null;
  machineGuidReset: boolean;
  scheduledTask: boolean;
  unsupported: TraeUnsupported[];
}
