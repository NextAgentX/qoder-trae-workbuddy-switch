# 平台 manifest 与插件骨架（E1–E5 / A3 / A4 / G）

> 状态：实施中（2026-12-16，I2 影子双读期）· 方向稿 `NEXT-DIRECTIONS-2026-12.md` 方向 E / G / A3 / A4
> 本稿只固化**已落地**的形状与裁决规则；运行期插件启停 / 排序持久化、脚本插件执行、官方插件目录市场均未开放（见「开放问题」）。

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

兼容等级判定（后端 `platform_manifest::compat_status`）：

| 结论 | 条件 |
|:--|:--|
| `Verified` | 版本可解析且落在区间内 |
| `OutOfRange` | 版本明确越出区间 |
| `Unknown` | 探测不到版本，或版本号不可解析 —— 保守，不判越界 |

> A4 现状：三平台 manifest 已带 `versions` 区间字段；区间当前多为开放界（`null`），
> 待客户端版本号探测（既有 `manifest.json` / `appVersion` 读取先例）积累观测证据后再收紧。
> 概览待办「版本超出已验证区间」的 UI 接线属前端 / 概览 lane，见 §7 集成请求。

## 5. 插件安全模型（E3 骨架）

后端 `modules/plugins.rs` 固化的裁决规则（默认保守）：

1. **启用门**：清单 `enabled` 为 `false` ⇒ `DisabledByDefault`（外部插件默认不加载）；
2. **信任门**：`trust.trusted` 为 `false` ⇒ `Untrusted`（未信任不执行）；
3. **钉扎门**：声明了 `sha256` 钉扎但与实际产物不符 ⇒ `HashMismatch`；
4. **权限门**：写类动作（写配置 / 切号）未在 `permissions` 声明 ⇒ `WritePermissionUndeclared`；
   读类动作同样需声明。
5. **审计**：每次裁决记一条 `PluginAuditEntry`（插件 id / 动作 / 结论 / 时间戳）。
   I2 阶段为内存有界台账，持久化到运行日志是后续接线点。

边界（方向稿 E 风险）：v1 不做插件市场、不做沙箱；外部插件不得读写 `~/.buddy-switch/`
下其他作用域账号库；脚本插件（subprocess / daemon）在威胁模型拍板后才开放，且仅出口方向。

## 6. 当前迁移状态（影子双读）

- **E1**：manifest 已落地 6 份（内置三 + 外部三）；后端 `product.rs` 的 `ProductSpec`
  与前端 `registry.ts` 的 `PLATFORM_DESCRIPTORS` 仍是运行时唯一事实来源。
- **对拍回归**：
  - Rust：`platform_manifest.rs::builtin_manifests_match_product_spec_table` 等；
  - 前端：`src/lib/__tests__/platform-manifest.test.ts`；
  - 门禁：`scripts/check-platforms.cjs`（进 `npm run build` 的 `check:platforms`）。
- 旧表删除（方向稿 E 实施步骤 2 的收尾）排在对拍全绿之后的下一轮，本迭代不做。

## 7. 跨 lane 集成请求

| 请求 | 落点 | 说明 |
|:--|:--|:--|
| A4 待办接线 | 概览页 / 概览 store（WS-D） | 消费 `platform_manifest::compat_status`：`OutOfRange` 出现一条可操作待办；`Unknown` 不提示。后端尚未暴露 Tauri / server 命令，需要时由后续 lane 追加（热文件只加法）。 |
| `check:scope` 改读 manifest | `scripts/check-scope-registry.cjs`（WS-B / MainAgent 收口） | 当前门禁仍读源码文本；manifest 稳定后改为读 `platforms/` 目录生成作用域校验。本 lane 不改既有 `check-*.cjs`。 |
| 插件启停 / 排序持久化 | 设置 store + 后端偏好（WS-D / WS-B） | E2 收尾：运行期插件清单 = 内置 + 外部（`~/.buddy-switch/plugins/<id>/manifest.json`，默认不加载）。 |

## 8. 开放问题（E5 与后续）

- **UCP 合流判断**：E1 落地后再评估 manifest 是否并入 UCP 的 provider 描述文件（E5，无代码动作）。
- 版本区间的真实下界 / 上界需要版本探测样本支撑，当前开放界仅为占位。
- 脚本插件执行通道、审计台账持久化、外部插件端点白名单校验均未实现。
