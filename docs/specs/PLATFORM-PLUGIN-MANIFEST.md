# 平台 manifest 与插件骨架（E1–E5 / A3 / A4 / G）

> 状态：实施中（2026-12-16，E1 收尾已落地）· 方向稿 `NEXT-DIRECTIONS-2026-12.md` 方向 E / G / A3 / A4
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
| `trae` | `null` | `null` | 客户端存在三套版本流（launcher `0.1.69` / Electron base `1.107.1` / 清单 IDE `3.4.4`，见 `trae/versions.rs`），跨流比较无意义，区间保持开放，待版本探测样本收口 |

> 下界是代码内置兜底 / 协议锚点，不等于「实测兼容下限」；上界一律未设（没有证据证明更新版本会破坏）。
> 概览 `OutOfRange` 待办与设置页「已验证版本区间」标注已接线 WB 概览 / 设置；Trae / Qoder 概览待办接线见 §7。

### 4.2 本地覆写（A3）

- 路径：`~/.buddy-switch/platform_overrides/<id>.json`，只覆写 `compat` 段；平台身份 / 作用域 / 能力仍以仓库 manifest 为准。
- 允许键：`versions`（`min` / `max`）、`fingerprints`、`refreshWindow`（`kind` ∈ `preset`/`sliding`，`minutes` 可空）。
- 校验 fail-closed：版本号不可解析、下界高于上界、窗口类型非法、空指纹、未知键 ⇒ 整条覆写拒绝并回落仓库 manifest，不做半合并。
- 加载入口：`platform_manifest::load_manifest_with_override(store, id)`；文件缺失视为无覆写。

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
- 变更即落盘；文件缺失 / 损坏回落出厂默认（不猜用户意图）。

边界（方向稿 E 风险）：v1 不做插件市场、不做沙箱；外部插件不得读写 `~/.buddy-switch/`
下其他作用域账号库；脚本插件（subprocess / daemon）在威胁模型拍板后才开放，且仅出口方向。
**本阶段不提供任何子进程 / 守护进程执行面**，清单 `kind` 仅为声明式元数据。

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

## 7. 跨 lane 集成请求

| 请求 | 落点 | 说明 |
|:--|:--|:--|
| Trae / Qoder 概览待办接线 | Trae / Qoder 概览页（WS-D） | WB 概览已按 `compatStatus` 出 `OutOfRange` 待办；Trae / Qoder 侧需把探测到的客户端版本接入同一判定，`Unknown` 不提示。 |
| 插件状态 / 兼容判定命令暴露 | Tauri / server 命令层（WS-D / WS-B） | core 已提供 `PluginRuntime`（启停 / 排序）、`load_manifest_with_override`、`compat_status`；需要时由后续 lane 追加只读 / 受控写命令（热文件只加法）。 |
| 外部插件目录加载 | `~/.buddy-switch/plugins/<id>/manifest.json`（后续） | E2 收尾：运行期插件清单 = 内置随仓 + 外部目录；外部默认不加载，须显式启用。 |

## 8. 开放问题（E5 与后续）

- **UCP 合流判断**：见 §9 E5 评估小节。
- 版本区间的真实下界 / 上界需要版本探测样本支撑；Trae 三版本流收口前区间保持开放。
- 脚本插件执行通道、外部插件市场、沙箱均未实现。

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
