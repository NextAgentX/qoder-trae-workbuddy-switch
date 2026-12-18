# 平台 manifest 与插件骨架（E1–E5 / A3 / A4 / G）

> 状态：已落地（2026-12-18；E1–E5 / A3 / A4 / G 与平台功能插件——WorkBuddy / Qoder / Trae——已落地，外部脚本插件执行与官方插件目录市场按边界保持关闭）· 方向稿：[`NEXT-DIRECTIONS-PHASE1-2026-12.md`](NEXT-DIRECTIONS-PHASE1-2026-12.md) 方向 E / G / A3 / A4（总纲见 [`NEXT-DIRECTIONS-2026-12.md`](NEXT-DIRECTIONS-2026-12.md)）
> 运行期插件启停 / 排序持久化、端点白名单、审计持久化已在 core 落地；脚本插件执行、官方插件目录市场仍未开放（见「开放问题」）。

## 1. 它解决什么

接入一个新平台原先要同时改：前端 `src/lib/platforms/registry.ts`、后端
`crates/buddy-switch-core/src/modules/product.rs`、页面组件、网关命名空间与多处门禁，
成本高且易漏。E1 的目标是把平台差异收敛成**一份声明 + 一个适配器**：

- 声明：`platforms/<id>/manifest.json`（前后端共享同一份）；
- 适配器：登录 / 签到 / 额度 / 切号的平台特定逻辑（本阶段未新增适配器文件，旧实现保留）。

## 2. 目录与冻结接口

```text
platforms/
  schema.json                  # manifest 结构契约（draft-07 描述）
  workbuddy/manifest.json
  trae/manifest.json
  qoder/manifest.json
  doubao/manifest.json
  loomy/manifest.json
  raccoon/manifest.json
plugins/
  <id>/manifest.json           # 实验 / 社区插件清单（E4 / G）
scripts/check-platforms.cjs     # 本体系的门禁（进 npm run build）
```

冻结接口（CONTRACT §3，不得改名）：

- `platforms/<id>/manifest.json` + `platforms/schema.json` + `scripts/check-platforms.cjs`；
- manifest 含 `compat: { versions, fingerprints, refreshWindow }` 段；
- 既有 6 个核心作用域 id 不变：`wb-cn` / `wb-global` / `trae-cn` / `trae-global` /
  `qoder-cn` / `qoder-global`。

## 3. manifest 字段

| 字段 | 含义 |
|:--|:--|
| `id` | 平台稳定标识（与后端 `Product::as_str` / 前端 `Product` 对齐） |
| `displayName` / `labelKey` / `home` | 展示名 / 词表键 / 首页路径 |
| `slug` / `dirName` | 作用域路径段短标识 / 数据目录名 |
| `kind` | `builtin`（内置可切换产品）/ `external`（第三方积分来源） |
| `scopes` / `regions` | 声明的作用域集合 / 区域轴取值 |
| `capabilities` | 能力标识（checkin / travel / credits / oauth / gateway / autoRotate / sessionCopy） |
| `paths` / `processNames` | 预期路径 / 进程名指纹（漂移预检对照用） |
| `authFile` | 认证文件形态与字段指纹；**不得承载任何明文凭据** |
| `compat` | 兼容清单（见 §4） |
| `checkin` / `credits` / `gateway` | 签到 / 额度 / 网关能力声明 |
| `features` | 可选；平台功能面声明（`id` / `destination` / `section` / `status: ready\|planned` / 可选 `legacySections`），与前端平台功能插件对齐（见 §6.1） |
| `riskLevel` | `low` / `medium` / `high` |
| `level` | `official` / `community` / `experimental` |

## 4. compat 段（A3 声明式兼容清单 / A4 兼容等级）

```json
"compat": {
  "versions": { "min": null, "max": null },
  "fingerprints": [".workbuddy", ".workbuddy-ai"],
  "refreshWindow": { "kind": "preset", "minutes": 30 }
}
```

- `versions`：已验证版本区间（下界含、上界含；`null` = 不设界）。版本号按数值分段比较。
- `fingerprints`：认证文件 / 数据目录 / 信封格式的稳定指纹，**不含凭据内容**。
- `refreshWindow`：刷新 / 保活窗口（`preset` 预设档 / `sliding` 滑动窗口）。

兼容等级判定（后端 `platform_manifest::compat_status` / 前端 `lib/platforms/compat.ts` 同口径）：

| 结论 | 条件 |
|:--|:--|
| `Verified` | 版本可解析且落在区间内 |
| `OutOfRange` | 版本明确越出区间 |
| `Unknown` | 探测不到版本，或版本号不可解析 —— 保守，不判越界 |

### 4.1 已验证区间的数据来源（A4，不臆造）

区间上下界只取仓库内已有版本常量 / 文档；无证据的一侧保持 `null`，不在清单里编版本号。

| 平台 | `min` | `max` | 依据 |
|:--|:--|:--|:--|
| `workbuddy` | `5.5.2` | `null` | `region.rs` 兜底 App 版本：CN `5.5.6` / Global `5.5.2`（同 5.5 流），取较低值作下界 |
| `qoder` | `1.1.64` | `null` | `qoder/cosy.rs::COSY_VERSION = "1.1.64"`；`QODER-PLATFORM.md` UA 同为 `1.1.64` |
| `trae` | `null` | `null` | 三套版本流并存（`trae/versions.rs`：IDE `0.1.50`、清单 IDE `3.4.4`、签到 / 额度 app `0.1.45`），跨流不同口径、无法归一到一条 semver 轴；区间保持开放，待真机版本探测样本收口 |

> 下界是代码内置兜底 / 协议锚点，不等于「实测兼容下限」；上界一律未设（没有证据证明更新版本会破坏）。
> 概览 `OutOfRange` 待办与设置页「已验证版本区间」标注已接线三平台（WB / Trae / Qoder）；Trae 版本取既有探测路径 `get_trae_variants` 的 `version`；Qoder 版本经 R5 `version_probe` best-effort 探测，探测不到保持 `null` ⇒ `Unknown`（见 §4.3）。
> 待办判定的版本口径是**客户端版本**（本机装的 WorkBuddy / Trae / Qoder），不是本工具自身版本；前端取值见 `lib/overview-pending.ts::pendingClientVersion`：WB 探测缺失可回落 WB 切片 `status.version`（同为 WB 客户端版本），Trae / Qoder 探测缺失一律回落 `null`（`unknown`），不拿 WB 切片版本或工具版本冒充。

#### Trae 为什么区间是开放界（R3 收口说明）

Trae 客户端在仓库内存在**三套互不对齐的版本流**，分别服务不同接口面（`trae/versions.rs` 的 `DEFAULT_*` 常量）：

| 版本流 | 默认值 | 用途 |
|:--|:--|:--|
| IDE 版本 | `0.1.50` | 网关 chat / catalog 的 `x-ide-version`、`app-version`、请求体 `ide_version` |
| 清单 IDE 版本 | `3.4.4` | 模型清单拉取（`model_list_upstream`）的同类头 |
| App 版本 | `0.1.45` | 签到 / 额度接口的 `app-version` |

三套数字分段不同、语义不同（IDE 插件版 vs 清单协议版 vs 应用包版），**跨流比较没有意义**：拿 `0.1.50` 去对 `3.4.4` 既不能判高也不能判低。在没有真机采集到「同一客户端可观察到的单一客户端版本」样本之前，强行设下界 / 上界都会变成臆造 ⇒ 区间两侧保持 `null`，`compatStatus` 对 Trae 一律按 `Unknown` 处理（不挂越界待办）。收口路径：真机探测到稳定的客户端版本字段后，在 manifest `compat.versions` 补界；覆盖值走本地覆写（§4.2）。

### 4.2 本地覆写（A3）

- 路径：`~/.buddy-switch/platform_overrides/<id>.json`，只覆写 `compat` 段；平台身份 / 作用域 / 能力仍以仓库 manifest 为准。
- 允许键：`versions`（`min` / `max`）、`fingerprints`、`refreshWindow`（`kind` ∈ `preset`/`sliding`，`minutes` 可空）。
- 校验 fail-closed：版本号不可解析、下界高于上界、窗口类型非法、空指纹、未知键 ⇒ 整条覆写拒绝并回落仓库 manifest，不做半合并。
- 加载入口：`platform_manifest::load_manifest_with_override(store, id)`；文件缺失视为无覆写。

### 4.3 Qoder 已装客户端版本探测（R5 收口）

**结论**：R5 已按候选来源落地 best-effort 探测（`qoder/version_probe.rs`）；任一来源读到合法语义化版本号即回填 `clientVersion`，全部读不到仍保持 `null` ⇒ 兼容判定走 `Unknown`，不判越界。探测**不**用工具内置协议兜底常量冒充实测版本。

探测顺序（任一成功即返回；失败静默继续，不向上抛错）：

1. CLI：`qoder --version` stdout / stderr 里的首个 `x.y.z`（可带 `-rc.N` 预发布后缀）；
2. 安装目录 `resources/app/package.json` 的 `version`（Windows 候选：`%LOCALAPPDATA%\Programs\<Qoder*>`、`%LOCALAPPDATA%\<Qoder*>`；Linux：`~/.config/Qoder`）；
3. macOS：`/Applications/Qoder.app/Contents/Info.plist` 的 `CFBundleShortVersionString`。

纯解析函数（语义化版本 / package.json / plist）与探测编排分开，fixture 单测钉住：端口号 / 年份 / 残缺版本号不被误判为版本；空串 / 非 JSON / 未知来源返回 `None`。结果经 `qoder_program_status` 顶层 `clientVersion` 带出，前端 `use-scope-status` 快照读取。

未接线的候选（证据与取舍）：

| 候选来源 | 状态 | 理由 |
|:--|:--|:--|
| Windows 注册表卸载项 `DisplayVersion` | **未接线** | 仓内未验证其键名 / 输出形状，去解析未验证的注册表形态属于臆造协议；留待真机取证后补 |
| `state.ini` | 仅解析安装目录 | `qoder/native.rs::desktop_install_dir` 只取 `installDir` 路径，不读版本元数据 |
| `campaign.rs DESKTOP_CLIENT_VERSION="0.4.3"` / `cosy.rs COSY_VERSION="1.1.64"` / `usage.rs` mock `"1.1.69"` | 不作为版本源 | 分别是出站头兜底协议值（env 可覆盖）、协议 / UA 锚点常量、测试 mock，均非安装版本 |

收口路径：真机采集到注册表卸载项 / 可执行文件版本资源等更稳定来源后，在 `version_probe` 候选链上追加；在此之前探测不到仍一律 `Unknown` 保守处理。

## 5. 插件安全模型（E2 / E3）

后端 `modules/plugins.rs` 固化的裁决规则（默认保守）：

1. **启用门**：清单 `enabled` 为 `false` ⇒ `DisabledByDefault`（外部插件默认不加载）；
   用户在状态文件里的覆写优先于清单出厂值。
2. **信任门**：`trust.trusted` 为 `false` ⇒ `Untrusted`（未信任不执行）；
3. **钉扎门**：声明了 `sha256` 钉扎但与实际产物不符 ⇒ `HashMismatch`；
4. **权限门**：写类动作（写配置 / 切号）未在 `permissions` 声明 ⇒ `WritePermissionUndeclared`；
   读类动作同样需声明。
5. **端点白名单**：信任通过后，目标端点必须在清单 `endpoints` 内；空白名单 = 不允许外联，
   未声明端点 ⇒ `EndpointNotAllowed`。
6. **审计**：每次裁决记一条 `PluginAuditEntry`（插件 id / 动作 / 结论 / 时间戳），
   JSONL 持久化到 `~/.buddy-switch/plugin_audit.jsonl`，超容量轮转丢弃最旧条目。

### 5.1 运行期启停 / 排序持久化（E2）

- 状态文件：`~/.buddy-switch/plugin_state.json`（`enabled: {id: bool}` + `order: [id]`）。
- 出厂默认取自清单；外部插件出厂 `enabled=false`，必须显式启用才进入加载裁决。
- 排序去重去空、丢弃未知 id；状态文件未列出的插件追加在后（清单原顺序）。
- 变更即落盘。**解析失败不静默丢用户覆写**：解析失败时把原文备份到 `<plugin_state.json>.bak`
  再回落出厂默认，并在运行期状态上挂 `load_error`（可读原因）显式上报，而不是把覆写悄悄
  清空；备份失败不阻断回落路径。文件缺失视为无覆写（出厂默认）。

边界（方向稿 E 风险）：v1 不做插件市场、不做沙箱；外部插件不得读写 `~/.buddy-switch/`
下其他作用域账号库；脚本插件（subprocess / daemon）在威胁模型拍板后才开放，且仅出口方向。
R5 已落地脚本执行**闸门 + 拒绝路径 + 策略上界 + 审计条目工厂**（见 §5.3），但真正的
子进程 / 守护进程执行面仍保持关闭。

### 5.3 E4 脚本执行闸门（R5 收口）

本轮在 `core/modules/plugins.rs` 固化最小脚本通道的**前置闸门**，不开放实际执行：

- **种类识别**：清单 `kind` 新增 `script`；脚本插件出厂 `enabled=false`、未信任，默认不加载 / 不执行。
- **闸门顺序**（fail-closed，任一不过即拒绝、不进入执行面）：启用门 → 信任门 → 钉扎门 → 种类校验（必须为 `script`）→ 不联网校验（脚本清单 `endpoints` 必须为空）。
- **策略上界**（闸门通过后才产出 `ScriptGrant`，清单不能放宽）：单次超时 10s；stdout / stderr 各保留 64 KiB，超出按 UTF-8 边界截断（`truncate_script_output` 纯函数，有单测）。
- **审计**：`script_audit_entry` 审计条目工厂已就绪（动作 `script_exec`，含允许 / 拒绝结论）；**当前尚无生产调用方落盘** `~/.buddy-switch/plugin_audit.jsonl`，待执行面接线后按既有有界轮转写入。
- **仍关闭的部分**：解释器约定、脚本打包格式、文件系统 / 网络隔离、滑动窗口限流、子进程 / daemon 拉起均未实现；闸门产物 `ScriptGrant` 目前没有调用方真正拉起进程。威胁模型（解释器边界、隔离边界）拍板后再接执行面。

**E5 远程市场（边界明确）**：本阶段**不做早期插件市场 / 远程分发**——不提供插件索引拉取、远程清单下载、签名分发或在线评分；插件只来自随仓内置与本机外部目录（`~/.buddy-switch/plugins/<id>/`）。市场形态待 UCP provider 注册表与供应链评审拍板后再评估。

### 5.2 G：MiniMax Code 当前不可用 —— 准入门槛未满足（R3 收口说明）

候选平台 issue #269（MiniMax Code）在本仓只落地了**实验级占位**：清单
`plugins/minimax-code/manifest.json`（`level=experimental`、`enabled=false`、权限全闭、
`trusted=false`、`endpoints=[]`）+ 最小适配器 `plugins/minimax_code.rs`。登录 / 签到 /
额度 / 切号四类动作**全部标记不可用并给出原因**，适配器不发起任何外联或写操作。

#### 为什么当前不可用（证据，不臆造协议）

仓库内**观测不到** MiniMax Code 的上游登录链路、认证文件格式、签到活动、额度查询端点、
账号库形态与切号协议；现有 `minimax-m3` / `minimax-m3.1-flash` 条目只是经本网关中转的
**上游模型目录**，不是 MiniMax Code 账号治理对象。按「不臆造端点 / 凭据键」纪律，四类动作
对应缺口（`minimax_code.rs::unavailable_reason`）：

| 动作 | 不可用原因 |
|:--|:--|
| 登录 | 上游登录链路与认证文件格式未在仓库内观测到 |
| 签到 | 无签到活动证据 |
| 额度 | 无额度查询端点证据 |
| 切号 | 账号库形态与切号协议未确认 |

#### 准入门槛（满足其一再补，禁止凭猜测补协议）

1. **可观察接口**：真机 / 抓包采集到登录 / 签到 / 额度 / 切号任一链路的真实端点、请求头、
   凭据信封格式；
2. **账号治理需求**：有真实多账号切换 / 额度管理诉求，而非单一模型中转；
3. **安全收口**：端点白名单、权限声明、审计条目随适配器一并落地；清单出厂 `enabled=false`、
   未信任，显式启用只越过启用门，仍须通过信任门 / 权限门。

> 区分：网关目录里的 `minimax-m3` 模型与 MiniMax Code 平台是两件事 —— 前者是已接入上游
> 模型的中转条目，后者是尚未满足准入门槛的候选账号平台。

## 6. 当前迁移状态（E1 收尾）

- **E1**：前后端运行时均改读 `platforms/<id>/manifest.json`。后端 `ProductSpec` 由编译期
  内嵌 manifest 解析构建；前端 `PLATFORM_DESCRIPTORS` / `PLATFORM_SLUG` / `PRODUCTS` 由同一份
  manifest 派生；旧手写表副本已移除。
- **对拍回归**：
  - Rust：`product.rs::product_spec_derives_from_shared_manifest`、
    `platform_manifest.rs::builtin_manifests_match_product_spec_table` 等；
  - 前端：`src/lib/__tests__/platform-manifest.test.ts`、`compat.test.ts`；
  - 门禁：`scripts/check-platforms.cjs`（`check:platforms`）、`scripts/check-scope-registry.cjs`（`check:scope`）。
- **新增平台尺子**：新平台 = 一份 manifest 声明 + 一个平台适配器；注册表 / 后端表不再新增副本。
  证据：`check-platforms.cjs` 校验 manifest 与 registry 描述符一一对应；E1 提交后旧表常量已删除。

### 6.1 平台功能插件（IR-1 目的地贡献，2026-12-18）

**方向**：不同平台做成独立插件，各平台功能收在自己的插件里；壳层与宿主不再写 `product === "..."` 分支。

- **清单声明**：`platforms/schema.json` 给每份平台 manifest 增加可选 `features[]`（`id` / `destination` ∈ `routing|config|automation|plugins|trust` / `section` / `status: ready|planned` / 可选 `legacySections`）。`ready` = 前端已有真实插件分区；`planned` = 仅登记、不得伪造贡献。
- **前端契约**：`src/lib/platforms/feature-plugin.ts` 定义 `PlatformFeaturePlugin`（按目的地声明 `PlatformFeatureSection`：稳定 `id`、`labelKey`、`component`、旧 `?section=` 别名）、`sectionsForDestination()` 与 `resolveActiveSection()`（未知分区 fail-closed 回第一项）。
- **宿主**：`src/pages/PlatformDestinationPage.tsx` 接管六平台 × `routing/config/automation/plugins/trust` 路由。有插件贡献时渲染页头 + 页内 `SideSubnav` + 分区组件（`?section=` 驱动，兼容 `legacySections`）；无贡献时回落 `IrPlaceholderPage`（不伪造功能）。
- **插件注册表**：`src/plugins/platforms/index.ts` 登记内置平台插件；插件组件只经既有 API / 宿主读写，不直接碰凭据或数据目录。账号库、凭据、切号事务、审计、网关内核、UI 壳层仍归内核。
- **当前落地**：
  - WorkBuddy：`src/plugins/platforms/workbuddy/`，17 条 `ready` 功能，覆盖自动化（计划任务 / 签到与积分 / 通知中心）、配置与接入（账号与登录 / 客户端 / CodeBuddy CLI）、隐私与安全（权限与诊断 / 日志 / 缓存清理）、扩展（插件管理）；
  - Qoder：`src/plugins/platforms/qoder/`，6 条 `ready` 功能，覆盖账号入口、自动签到与令牌保活排程、本地来源检测、CN / Global 出站代理、插件管理；
  - Trae：`src/plugins/platforms/trae/`，10 条 `ready` 功能，覆盖登录态快照与官网入口、客户端检测与路径、端口与网络、自动签到 / JWT 续期排程、签到策略、设备标识重置与能力矩阵、日志保留与运行日志、插件管理；
  - doubao / loomy / raccoon：未登记功能插件，五目的地维持 `IrPlaceholderPage` 诚实空态（不伪造贡献）。
- **门禁与回归**：`scripts/check-platforms.cjs` 按 schema 校验 `features[]`；`src/plugins/platforms/__tests__/feature-plugin.test.ts` 钉住「ready 功能都有分区 / 插件分区都有 ready 声明（无孤儿）/ 功能 id 平台内唯一 / 已迁移平台注册表」；`npm run build` 全量通过。

## 7. 跨 lane 集成请求（R3 收口状态）

| 请求 | 落点 | R3 状态 |
|:--|:--|:--|
| Trae / Qoder 概览待办接线 | 概览页 `OverviewPage.tsx` | **已闭环**：概览待办按 `compatStatus(product, 探测版本)` 通用挂载；版本取自 `useScopeStatus` 快照，经 `pendingClientVersion` 收口（WB 探测缺失回落切片 `status.version`；Trae 接 `get_trae_variants` 的 `version`；Qoder 客户端版本经 `qoder/version_probe.rs`（CLI `--version` / 安装目录 package.json / macOS plist）探测，无源时回落 `null`（R5 已闭环，见 §4.3；读不到不判越界，也不回落 WB 版本）。设置页三平台区间标注已挂。 |
| 插件状态 / 兼容判定命令暴露 | Tauri 命令 + server 路由 + 前端 `api.ts` / `types.ts` | **已闭环**：`list_plugins` / `set_plugin_enabled` / `set_plugin_order` / `list_platform_manifests` / `get_platform_manifest` / `platform_compat_status` 六命令两端同构；只读清单 + 受控写（外部插件显式启用才加载）。 |
| 外部插件目录加载 | `~/.buddy-switch/plugins/<id>/manifest.json` | **已闭环**：`scan_external_manifests` 扫描随仓内置 + 外部目录，解析失败 / id 重复进 `scanErrors`；外部默认不加载，须显式启用；E3 钉扎 / 权限 / 审计裁决沿用 §5。 |
| 插件管理页面 UI 入口 | 设置页「插件管理」分区（WB / Trae / Qoder 三平台同视图） | **已闭环（R4 落地 WB；R5 挂到 Trae / Qoder）**：目录视图展示来源 / 分级 / 信任态 / 钉扎哈希 / 已声明权限 / 端点 / 启用开关 / 上移下移排序；接 R3 `list_plugins` / `set_plugin_enabled` / `set_plugin_order`；`loadError` 与 `scanErrors` 显式告警；未信任 / 钉扎不符 / 权限未声明 / 端点未放行按裁决语气标红，不渲染成正常条目。纯逻辑在 `src/lib/plugins.ts`（裁决语气 / 阻断判定 / 哈希缩写 / 排序挪动），配 vitest；中英词条 `plugins.*`。 |
| Qoder 客户端版本探测 | `qoder/version_probe.rs` → `qoder_program_status.clientVersion` | **已闭环（R5）**：CLI `--version` / 安装目录 package.json / macOS plist 依次 best-effort 探测，纯解析函数配 fixture 单测；读不到保持 `null` ⇒ Unknown（证据与未接线候选见 §4.3）。 |
| 模型目录来源 chip | 网关目录头部（`unified-gateway-view.tsx` / `catalog-source.ts`） | **已闭环（R5）**：`catalogSourceChip(source)` 只认 `live` / `cached` / `builtin` 既有枚举，未知 / 缺失返回 `null` 不显示 chip；不派生第二真相；配 vitest 与既有 `unifiedGateway.source.*` 词条。 |
| E4 脚本执行闸门 / E5 远程市场 | `core/modules/plugins.rs` + 本 spec §5.3 | **闸门闭环（R5）**：`script` 种类识别、启用 / 信任 / 钉扎 / 种类 / 不联网五道拒绝路径、固定超时与输出截断上界、`script_audit_entry` 审计条目工厂；实际子进程执行面与远程市场明确保持关闭（审计落盘待执行面接线，边界见 §5.3）。 |

## 8. 开放问题（E5 与后续）

- **UCP 合流判断**：见 §9 E5 评估小节。
- 版本区间的真实下界 / 上界需要版本探测样本支撑；Trae 三版本流收口前区间保持开放（§4.1）。
- Qoder 已装客户端版本：R5 已落地 CLI / package.json / plist best-effort 探测（§4.3）；注册表卸载项与可执行文件版本资源待真机取证后追加。
- 脚本插件实际执行面（解释器约定 / 隔离 / 限流）、外部插件市场、沙箱均未实现；边界与已落地闸门见 §5.3。

## 9. E5 评估：与 UCP 合流判断（2026-12-16）

### 9.1 分层结论

UCP 是**运行时仲裁层**（身份 / 路由 / 配置仲裁 / SQLite）；平台 manifest 是**平台差异封装层**
（声明式描述：身份、区域、能力、兼容区间、网关协议）。两者职责正交，**不建议合并成同一份文件**：

- 合流点应是「manifest 描述可被 UCP 的 provider 注册表导入」，而不是把运行时状态（账号库、
  路由权重、健康度、会话）塞进 manifest；
- 运行时事实仍由探测 / 台账命令提供，声明文件只承载稳定元数据。

### 9.2 判据对照（UCP P1：一份描述可被外部工具导入）

| 判据 | 当前状态 |
|:--|:--|
| 声明式 JSON + schema 校验 | 已具备（`platforms/schema.json`，`check:platforms` 门禁） |
| 枚举冻结 / 前后端对拍 | 已具备（6 核心作用域冻结；Rust ↔ manifest ↔ registry 三层对拍） |
| provider 描述字段齐备 | 部分具备：`id` / `gateway.namespace` / `gateway.protocols` / `regions` / `capabilities` / `compat` 已在 manifest |
| 外部工具导入适配层 | **缺口**：UCP provider 注册表到 manifest 的映射适配器尚未做 |
| 运行时健康 / 账号计数 | 不进 manifest，由运行时探测命令提供 |

### 9.3 建议

1. 本轮保持 manifest 独立，不回并入 UCP 运行时结构；
2. UCP P0 拍板后，在 UCP provider 注册表侧加一个「manifest → provider 描述」映射适配器，
   字段对齐清单：命名空间、协议、区域、能力标签、兼容区间；
3. 若 UCP 描述文件最终成为外部工具导入入口，再评估双向生成与字段命名收敛；当前证据不足，
   不预设结论。

### 9.4 待观察项

- UCP provider 描述是否需要图标 / 展示名 / 风险等级等 UI 元数据（manifest 已预留 `displayName` /
  `riskLevel` / `level`）；
- 外部插件（`plugins/`）的描述格式是否与内置平台 manifest 收敛为同一 schema（当前两套清单形状）。
  - 2026-12-17 进展：插件清单 v2（`schemaVersion: 2`）由 `platforms/manifest.v2.schema.json` 约束并由 `scripts/check-platforms.cjs` 实际消费；v2 必填字段、`kind → hooks` 矩阵、外部清单自声明 `enabled/trusted` 不生效（以 `plugin_state.json` 用户状态为准）见 [`NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md`](NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md) §2.4–§2.5。平台 manifest 与插件 manifest 仍是两套形状，尚未合并为同一 schema。
