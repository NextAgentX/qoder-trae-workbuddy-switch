# 插件分离到「插件社区」独立项目：完整方案（含热更新）

> 状态：待拍板（2026-12-25 · v2）
> 目标：把可独立迭代的插件资产从本仓拆到独立「插件社区」仓库，宿主以锁定快照做基线、以**签名目录 + 声明式包**做热更新；不改内核安全边界。
> 相关：[PLATFORM-PLUGIN-MANIFEST.md](PLATFORM-PLUGIN-MANIFEST.md) · [NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md](NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md) · [EXTENSION-GUIDE.md](EXTENSION-GUIDE.md) · [guides/plugins.md](../guides/plugins.md) · [VOCABULARY.md](VOCABULARY.md)

> **v2 修订（相对 v1）**：把原 P3「运行时目录 / 安装 / 更新」升级为正式范围 **H1 声明式热更新**，新增 §10 完整规格（分级、目录与包格式、签名、安装事务、有效视图 resolver、平台 overlay 白名单、权限扩张闸、命令面、UI、失败与回滚、测试矩阵）；相应修订 §0 / §2 / §5 / §6 / §7 / §8 / §9 / §11 / §12 / §13。
> **一句话边界**：**声明能热更，代码不能**——插件清单、平台兼容区间 / 路径 / 进程名、planned 特性、声明式预设可「不升级宿主」更新；前端 React 分区与 Rust 适配器仍需宿主发版。

---

## 0. 结论（先看这页）

**推荐路线：两仓分离 + 锁定快照基线 + 签名目录热更新（仅声明式 H1）。**

1. 新建独立仓库（下称「插件社区」，建议 `NextAgentX/workbuddy-switch-plugins`，中文名「插件社区」），作为插件**声明与资产的单一真源**：承接 `platforms/`（6 份平台 manifest + 两份 schema）、`plugins/`（社区 / 实验插件清单）、纯声明校验器、发布目录与签名、发布流水线。
2. **基线（离线、可复现）**：本仓 `platforms/`、`plugins/` **原路径保留**，内容改为插件社区 tag 的**锁定快照（vendored）**；新增 `plugins.lock.json` + `scripts/sync-plugins.mjs`，`npm run build` 增加 `check:plugins-sync`。路径不变 ⇒ Rust `include_str!`（`platform_manifest.rs` / `product.rs` / `plugins.rs`）、TS 静态 import（`registry.ts` / `compat.ts`）、`check:platforms` 全部不用改代码。
3. **热更新（H1，本次正式范围）**：宿主新增 `plugin_community` 模块。拉取**签名目录** `catalog.json`（默认 GitHub Release，HTTPS 白名单 + ed25519 验签）→ 用户确认或 opt-in 自动 → 下载声明式包 `.zip`（sha256 校验 + 受限解压）→ 原子安装到 `~/.buddy-switch/` → **有效视图 resolver** 立即生效（`list_plugins` / 平台兼容判定 / 概览页区间 / 扩展页），**不重启、不发版**。可热更内容：
   - 新增 / 更新 `plugins/<id>/manifest.json`（社区 / 实验插件、声明式 preset / routing / wiring / export 清单）；
   - 更新 `platforms/<id>/manifest.json` 的**白名单字段**：`compat`（版本区间 / 指纹 / 刷新窗口）、`processNames`、`paths`、`displayName`、`features` 中 `planned` 条目（`id` / `scopes` / `capabilities` / `gateway` 等冻结字段不可改）。
4. **热更新不做的事（写死）**：不做代码级热更新——前端 React 分区（H2）要动态加载可执行 JS，需 SDK + 沙箱 / 签名信任模型；Rust 适配器（H3）编译进二进制，无法热更。二者另立项（§10.1）。不做开放插件市场（评分 / 评论 / 任意作者自由上架）；不做自动启用 / 自动信任；`LoadGate`、权限、审计不变。
5. **不迁**：前端平台功能插件（`src/plugins/platforms/**`）、Agent 插件注册表（`src/v4/features/plugins/**`）、Rust 平台适配器（`qoder/` `trae/` `linked_workbuddy/` `external_*.rs`）和插件宿主底座（`plugin_host/**` + `plugins.rs`）。`agent_plugin.rs`（管理 Claude Code 等外部 Agent 自身插件）与本体系无关，明确排除。
6. **边界变更（需拍板 DP-PC4）**：既有 spec 的「不做早期插件市场 / 远程清单下载」（`PLATFORM-PLUGIN-MANIFEST.md` §5.3 E5、`ITERATION-2026-12-FUNCTIONAL-LOGIC.md` 边界表）修订为「**仅声明式、签名、白名单源、默认关闭、用户可控的插件热更新**」。
7. 工作量：**P0–P2 基线 3–5.5 人日 + H1 热更新 6.5–10 人日 = 9.5–15.5 人日**（1 人）；H2 / H3 另立项（H2 前端 SDK 3–5 人日起步；H3 每平台 1–3 周且高风险）。

```text
┌──────────────── 插件社区（独立仓库 · 单一真源）────────────────┐
│ platforms/<id>/manifest.json ×6   plugins/<id>/manifest.json    │
│ schemas / tools（validate · pack · build-catalog · sign）       │
│ contracts/host-contract.json  contracts/signing-keys.json       │
│ release 资产：snapshot.zip（基线）                               │
│              catalog.json + catalog.json.sig（热更新目录）       │
│              <id>-<version>.zip ×N（声明式包）                   │
└───────────────┬─────────────────────────────┬───────────────────┘
                │ tag（客户端手动 / 定时 bump）  │ HTTPS（GitHub Release 白名单）
                ▼                             ▼
┌──────── 宿主基线：锁定快照 ────────┐  ┌──────── 宿主 H1 热更新 ────────────────┐
│ plugins.lock.json                 │  │ plugin_community：拉目录 → 验签 → 过滤   │
│ platforms/**  plugins/**（同路径） │  │ → 下载 zip → sha256 → 受限解压 → 校验    │
│ scripts/sync-plugins.mjs --check  │  │ → 暂存 → 原子替换 → 写 installs → 审计   │
└───────────────┬───────────────────┘  └───────────────┬────────────────────────┘
                └──────────────► 有效视图 resolver ◄────┘
   平台 manifest：embedded ← community overlay（白名单字段）← 本地 platform_overrides（compat 最高）
   插件清单：bundled ← 托管安装（community，已验签；与手动 external 同 id 互斥）
```

---

## 1. 现状盘点：本仓的「插件」其实有 6 层

### 1.1 资产总表（实测）

| 层 | 资产 | 位置 | 体量 | 谁在消费 | 建议 |
|:--|:--|:--|--:|:--|:--|
| L0 | 平台声明（6 份） + 两份 schema | `platforms/<id>/manifest.json`、`platforms/schema.json`、`platforms/manifest.v2.schema.json` | 8 文件 / 17.5 KB | Rust `include_str!`（`product.rs`、`platform_manifest.rs`）；TS 静态 import（`src/lib/platforms/registry.ts`、`compat.ts`）；`scripts/check-platforms.cjs` | ✅ **P1 迁**；H1 可热更（白名单字段） |
| L0 | 社区 / 实验插件清单 | `plugins/minimax-code/manifest.json`、`plugins/README.md` | 2 文件 / 1.7 KB | Rust `include_str!`（`plugins.rs::bundled_plugin_manifests`）；`check-platforms.cjs` | ✅ **P1 迁**；H1 可热更 |
| L0 | 声明门禁 | `scripts/check-platforms.cjs` | 33.5 KB | `npm run build` → `check:platforms` | 拆两半：纯声明校验迁社区；宿主对拍留本仓 |
| L1 | Agent 插件元数据（20 个 Agent） | `src/v4/features/plugins/agent-plugins.ts` 等（25 文件） | 304.2 KB | 前端：扩展页 / 额度筛选 / 账号页 | ⏳ 不动（与 UI 开关、后端映射耦合）；H2 另议 |
| L2 | 平台功能插件（前端 React 分区） | `src/plugins/platforms/{workbuddy,qoder,trae,doubao}/**` + `feature-plugin.ts` | 10 文件 / 142.9 KB | `PlatformDestinationPage` 挂载 | ⏳ 不动：直接 import 30+ 宿主内部模块，缺 SDK（H2） |
| L2 | 页面 / 功能插件展示 | `page-plugins.ts`、`FunctionPluginsTab.tsx` 内 `PLUGINS`、`RealPluginsPage.tsx` | — | 扩展页（读 `api.listPlatformManifests()`） | 展示层，不动；H1 后自动读到 effective manifest |
| L3 | 插件宿主底座（影子） | `crates/buddy-switch-core/src/modules/plugin_host/**`（9 文件）+ `plugins.rs` | 107.4 KB + 66.9 KB | `list_plugins` / `set_plugin_enabled` / `set_plugin_order` / LoadGate / 审计；`PluginHost` 本身目前无生产调用方（影子） | ❌ 内核，不迁 |
| L4 | Rust 平台适配器 | `modules/qoder/**` 777.4 KB；`modules/trae/**` 1903.3 KB；`modules/linked_workbuddy/**` 436.1 KB；`external_*.rs` 8 文件 232.3 KB；另有平台分支散落在 `account.rs` / `switch.rs` / `credits.rs` 等 | 3.3 MB+ | 账号 / 签到 / 额度 / 切号热路径 | ❌ 不迁；H3 另立项 |
| — | Agent CLI 插件中心 | `agent_plugin.rs`（71 KB）+ 配置中心「插件」页（cc-switch 移植） | — | 管理 Claude Code / Codex 等外部 Agent 自身插件 | ❌ **与本插件体系无关，明确排除** |
| — | 其它可声明化数据 | `providers_presets.rs`（76 条预设）、Agent logos | — | 供应商 / 扩展页 | ⏳ H1+ 可做 declarative 预设包，非本期 |

### 1.2 四种耦合形态（决定迁移难度）

| 形态 | 现状证据 | 影响 |
|:--|:--|:--|
| **编译期内嵌** | `product.rs:424-426`、`platform_manifest.rs:303-308`、`plugins.rs:820` 用 `include_str!("../../../../platforms/...")` | 基线保留同路径即可零改动；**热更**不能改内嵌值，只能在读取时套 overlay（§10.5） |
| **静态 import + 硬编码路径** | `registry.ts:46-51`、`compat.ts:15-20` 直接 import 6 份 manifest | 同上；前端 `compat.ts` 仅有 `OverviewPage.tsx` 两处使用，改走 effective 值改动面很小 |
| **前后端双写镜像** | `BUILTIN_SHADOW_IDS` 在 Rust `plugin_host/builtin.rs` 与 JS `check-platforms.cjs` 各一份；`BUNDLED_PLUGIN_IDS` 在 JS 再一份 | 必须用 `host-contract.json` 收敛；社区不能再写第三份 |
| **UI 深耦合** | `src/plugins/platforms/*/sections.tsx` 共 import 30+ 宿主内部模块（`components/settings/*`、`components/ui/*`、`lib/api`、`stores/*`、`lib/i18n`） | 前端插件不是「独立包」，外置前必须先做 `@buddy-switch/plugin-sdk`（H2） |
| **运行时入口现状** | `manifest_with_override` / `compat_status_for`（`platform_manifest.rs:320-339`）每次调用都读盘 + 本地 `platform_overrides/<id>.json`（只合 `compat`）；`PluginHost` 无生产调用方 | 平台 manifest 已经有「本地 compat 覆写」雏形，H1 只要把它升级为「受签名 overlay 通道 + 白名单字段」；命令层无需重启即可读到新值 |

### 1.3 为什么值得拆（现状痛点）

1. **迭代节奏被主仓绑定**：改一个平台 manifest 或加一个实验插件，要在 100+ 万行的主仓里走完整 `npm run build` 与主仓发布节奏，社区贡献者 clone 成本极高。
2. **社区贡献没有落点**：`plugins/` 只有 1 个实验占位（`minimax-code`）；`docs/guides/plugins.md` 要求的自检 `check-platforms.cjs` 依赖宿主 `src/lib/platforms/registry.ts` 与 Rust 源码，外部贡献者无法在本仓之外独立验证。
3. **规则双写、三处漂移**：schema、`BUILTIN_SHADOW_IDS`、`BUNDLED_PLUGIN_IDS`、`features[]` ↔ 前端分区靠手写镜像与门禁兜底。
4. **「新增内置插件」仍要改 Rust**：`bundled_plugin_manifests()` 每个内置插件一条 `include_str!`，社区侧无法独立发布。
5. **客户端升级后兼容区间滞后**：例如 WorkBuddy / Trae 发了新版本，`compat.versions` 要等宿主发版才能更新；H1 热更后，社区改一条 manifest + 发 tag 即可让用户不升级宿主动态获得新的兼容区间。

---

## 2. 目标、非目标、红线

| 项 | 内容 |
|:--|:--|
| **目标** | ① 插件声明 / 资产有独立仓库、独立 CI、独立版本与发布节奏；② 宿主以确定、可复现、离线可构建的方式消费基线（锁定快照）；③ **不升级宿主即可热更新声明式内容**（插件清单、平台 manifest 白名单字段、后续声明式预设）；④ 社区贡献者只 clone 插件社区即可完成「改清单 → 本地校验 → PR → 发布」；⑤ 为 H2 前端 SDK / H3 适配器外置留好接口 |
| **非目标** | 不做开放插件市场（评分 / 评论 / 搜索 / 任意作者自由上架）；不做代码级热更新（前端 JS / Rust / 脚本 / sidecar）；不做自动启用 / 自动信任；不迁 Rust 适配器与前端 React 分区；不改变 `LoadGate`、权限、审计、信任模型；不重命名冻结接口；不改平台适配器业务逻辑 |
| **红线** | ① 内核不可插件化：账号库与凭据保险箱、作用域数据分区、切号事务、审计、网关内核、UI 壳层仍归宿主；② 凭据红线：清单 / 日志 / 审计 / 插件参数不得出现凭据键名或明文凭据（`CREDENTIAL_KEYS` 扫描随快照保留）；③ 信任模型不降级：外部 / 社区包默认 `enabled=false` + `untrusted`，显式启用 + 信任 + SHA-256 钉扎 + 端点白名单 + 审计；④ 冻结接口不改名：`platforms/<id>/manifest.json`、`platforms/schema.json`、`plugins/<id>/manifest.json`、`plugin_state.json`、`plugin_audit.jsonl`、6 个核心作用域 id；⑤ 不开放模拟客户端 / 读取登录态自动扩池类能力（`G14 antigravity` 下架先例）；⑥ **新增自动开关默认关**（启动时检查 / 自动更新默认 `false`，用户 opt-in）；⑦ **热更新 fail-closed**：验签失败 / 哈希不符 / 越界字段 / 含可执行文件 → 一律拒装且不动旧版 |

---

## 3. 拆分边界：四层迁移梯度

```text
L0 纯声明（manifest / schema / 目录）      ← P1–P2 迁出（零风险、零代码改动）；H1 起可热更
L1 声明式数据（presets / 能力表 / 图标文案）← H1+ 可选（走同一目录 / 包格式）
L2 前端 UI 插件（React 分区）              ← 需 @buddy-switch/plugin-sdk（H2）
L3 Rust 适配器（平台 / 协议 / 中间件实现）   ← 需 plugin-api crate + 边界重构（H3，另立项）
```

### 3.1 逐项决定

| 对象 | 去向 | 阶段 | 热更档位 | 理由 |
|:--|:--|:--|:--|:--|
| `platforms/<id>/manifest.json` ×6、`platforms/schema.json`、`platforms/manifest.v2.schema.json` | 插件社区（单一真源）；宿主锁定快照基线 | **P1** | H1（仅白名单字段 overlay） | 纯数据；基线路径不变零改动；compat 等字段热更 |
| `plugins/minimax-code/manifest.json`、`plugins/README.md` | 插件社区；宿主锁定快照基线 | **P1** | H1（整份清单） | 同上；社区插件入口 |
| `scripts/check-platforms.cjs` 纯声明校验 + 自检夹具 | 插件社区 `tools/validate.mjs` + `tests/fixtures/` | **P1** | — | 外部贡献者可独立校验；fixtures 同时给 Rust 对拍 |
| `scripts/check-platforms.cjs` 宿主对拍（registry / 冻结作用域 / Rust 镜像 / features 双向覆盖） | 留宿主 | P1 | — | 依赖宿主源码，不能外移 |
| `docs/guides/plugins.md` | 拆成社区 `docs/AUTHORING.md` + 宿主短指针 | P1 | — | 贡献指南跟仓库走 |
| `contracts/host-contract.json`（宿主契约导出） | 宿主生成 → 社区 pin → 快照回传 | P2 | — | 消除三处 id / schema 双写漂移 |
| `contracts/signing-keys.json`（验签公钥） | 宿主生成 / 双方各一份，随快照对拍 | H1a | — | 热更新验签锚点（DP-PC5） |
| `catalog.json` + `.sig` + `tools/{pack,build-catalog,sign-catalog}.mjs` | 插件社区 | P1 产出（无签）/ H1a 签名 | H1 | 为发布、展示与热更新共用同一份目录 |
| 前端 `src/plugins/platforms/**`（142.9 KB） | 暂留宿主 | H2 另立项 | ❌ | 30+ 宿主内部 import，无 SDK 无法外置；动态 JS 需沙箱 |
| Agent 插件注册表 `src/v4/features/plugins/**`（304.2 KB） | 暂留宿主 | H2 另议 | ❌ | 与扩展页 UI、后端映射、持久化耦合 |
| `plugin_host/**` + `plugins.rs`（LoadGate / Broker / 审计） | 留宿主 | — | ❌ | 内核安全边界 |
| Rust 平台适配器（3.3 MB+） | 留宿主 | H3 另立项 | ❌ | 与 `account.rs` / `switch.rs` / `credits.rs` / `config.rs` 深度互调，外移需先立 trait 边界 |
| `agent_plugin.rs` / 配置中心「插件」页 | 留宿主 | — | — | 管理 Claude Code / Codex 等外部 Agent 自身插件，不是本插件体系 |
| `providers_presets.rs`（76 条预设） | 暂留宿主 | H1+ 可选 | ⏳ 声明式包 | 可走同一目录 / 包格式，需先定预设包 schema |

> 诚实说明：**H1 热更新不改变「新增一个可切换平台仍需宿主改代码」**（`Product` 枚举、作用域、适配器、页面仍在宿主）。它让既有平台的声明与兼容区间、社区 / 实验插件清单、声明式配置可以不升级宿主就更新。

---

## 4. 目标仓库设计

### 4.1 插件社区仓库（建议名 `workbuddy-switch-plugins`）

目录与宿主**镜像对齐**（`platforms/`、`plugins/` 同名同层级），宿主基线快照可以直接逐目录覆盖、零路径映射：

```text
workbuddy-switch-plugins/
├─ README.md                     # 插件社区说明（中文主，英文摘要）
├─ CONTRIBUTING.md               # 提交清单 / 分级 / 评审流程 / 自检命令
├─ LICENSE                       # 见 DP-PC1（须保证宿主可再分发 vendored 快照）
├─ CODEOWNERS                    # official 包由核心维护者 review
├─ SECURITY.md                   # 漏洞与下架申报
├─ platforms/
│  ├─ schema.json                # = 现 platforms/schema.json（单一真源）
│  ├─ manifest.v2.schema.json    # = 现 platforms/manifest.v2.schema.json
│  ├─ workbuddy/manifest.json
│  ├─ trae/manifest.json
│  ├─ qoder/manifest.json
│  ├─ doubao/manifest.json
│  ├─ loomy/manifest.json
│  └─ raccoon/manifest.json
├─ plugins/
│  ├─ README.md                  # 社区 / 实验插件索引
│  └─ minimax-code/manifest.json
├─ catalog/
│  ├─ catalog.json               # 生成物（schema v2，见 §10.3）
│  └─ catalog.json.sig           # 生成物（detached ed25519 签名）
├─ contracts/
│  ├─ host-contract.json         # pin 自宿主发布（reservedIds / schema 哈希 / minApp）
│  └─ signing-keys.json          # 公钥（keyId / notBefore / notAfter / revoked）；私钥离线或 CI secret
├─ tools/
│  ├─ validate.mjs               # 纯声明校验（schema / 跨字段 / 凭据扫描 / id / 自检）
│  ├─ build-catalog.mjs          # 生成 catalog.json（schema v2）
│  ├─ pack.mjs                   # 打 snapshot.zip（基线）与单包 <id>-<version>.zip
│  ├─ sign-catalog.mjs           # Node 内置 crypto ed25519 签 catalog.json → .sig
│  └─ verify-catalog.mjs         # 自检：目录 + 包校验（与宿主同规则）
├─ docs/
│  ├─ AUTHORING.md               # 清单字段速查 / 包结构 / 示例
│  ├─ REVIEW.md                  # 评审规则、分级、风险标签、下架流程
│  ├─ COMPATIBILITY.md           # schemaVersion / apiVersion / minApp / 版本规则
│  └─ HOT-UPDATE.md              # 目录与包发布 runbook、密钥轮换
├─ tests/fixtures/               # 正 / 负例（同时供宿主 Rust 对拍）
└─ .github/
   ├─ workflows/ci.yml           # PR：validate + selftest + catalog 干跑 + verify
   ├─ workflows/release.yml      # tag：pack + catalog + sign + GitHub Release 资产
   ├─ PULL_REQUEST_TEMPLATE.md
   └─ ISSUE_TEMPLATE/{new-plugin.yml,bug.yml}
```

> 不强制把 `platforms/` / `plugins/` 归一成 `packages/<id>`：镜像布局是 P1 零摩擦落地的关键；归一留给 schema v3（见 DP-PC9）。

### 4.2 宿主仓库的变化

**P1 后（基线）**

```text
platforms/                       # 锁定快照（与上游逐字节一致；只由 sync 工具写）
plugins/                         # 同上
plugins.lock.json                # 锁定元数据（§5.2）
scripts/sync-plugins.mjs         # --from-dir / --tag / --check
scripts/check-platforms.cjs      # 保留：先调用 vendor 校验器，再做宿主对拍
vendor/plugin-community/
├─ validate.mjs                  # 随快照 vendored 的纯声明校验器（规则单一来源）
├─ host-contract.json            # 快照带来的契约副本（与宿主生成值对拍）
├─ catalog.json                  # 快照带来的目录（H1 起宿主可读；基线阶段仅供参考）
└─ fixtures/                     # 与社区同一套正 / 负例（Rust 校验对拍用）
package.json                     # 新增 check:plugins-sync，并挂在 build 链 check:platforms 之前
```

**H1 后（热更新）**

```text
crates/buddy-switch-core/src/modules/plugin_community/
├─ mod.rs                        # 对外 API：state / check / install / update / rollback / uninstall / pin / settings
├─ catalog.rs                    # catalog v2 解析、schema 校验、兼容过滤、序列降级检查
├─ verify.rs                     # ed25519 验签（新增 ed25519-dalek 依赖；sha256 / base64 已有）
├─ policy.rs                     # policy 读写、catalogUrl 白名单校验、默认值
├─ store.rs                      # 本机路径、plugin_installs.json、锁、清理
└─ install.rs                    # 下载、zip 受限解压、原子替换、备份 / 回滚、审计
crates/buddy-switch-core/src/modules/platform_manifest.rs   # + effective_manifest / overlay 白名单
crates/buddy-switch-core/src/modules/plugins.rs             # 托管安装覆盖 bundled + 冲突规则 + list_plugins 新字段
crates/buddy-switch-core/src/resources/plugin_catalog_keys.json?  # 或 include_str 生成的公钥常量
src-tauri/src/commands/plugin_community.rs                  # Tauri 命令（双通道之一）
crates/buddy-switch-server/src/api/plugin_community.rs      # HTTP API（双通道之二）
src/lib/api/plugin-community.ts  src/lib/types/plugin-community.ts
src/v4/features/plugins/PluginsCommunityTab.tsx             # 扩展页第三 tab
scripts/check-api-contract.cjs                              # 契约表 +8 条
src/lib/demo/plugins-store.ts                               # demo mock
```

---

## 5. 契约与数据格式

### 5.1 单一真源归属

| 契约 | 真源 | 宿主副本 | 校验 |
|:--|:--|:--|:--|
| 平台 manifest schema（v1） | 社区 `platforms/schema.json` | 快照同路径 | 社区 `validate.mjs` + 宿主 `check:platforms` |
| 插件 manifest schema（v1 / v2） | 社区 `platforms/manifest.v2.schema.json` | 快照同路径 | 同上 |
| 宿主契约（API 版本、冻结作用域、保留 id、schema 哈希、最低 App 版本） | 宿主生成（`scripts/gen-host-contract.mjs`） | 社区 `contracts/host-contract.json` → 随快照回传 | 宿主 `check:platforms` 对拍；不一致即红 |
| 验签公钥（`keyId` / 有效期 / 撤销） | 宿主生成（`contracts/signing-keys.json`） | 社区 `contracts/signing-keys.json`；宿主内置同内容 | H1 启动 + CI 校验；新增 / 撤销 key 必须走宿主发版 |
| 发布目录 `catalog.json` + `.sig` | 社区（生成物，随 release） | 随快照 `vendor/plugin-community/catalog.json`（离线初始缓存）；运行时另存 `~/.buddy-switch/plugin_community/` | 签名 + schema + sha256；宿主只信验签通过的目录 |
| 锁定信息 | 宿主 `plugins.lock.json` | — | `check:plugins-sync` |

### 5.2 `plugins.lock.json`（宿主基线）

```json
{
  "source": "https://github.com/NextAgentX/workbuddy-switch-plugins",
  "tag": "v2026.12.25",
  "commit": "3f9c2a1d0e5b7c9a2f4d6e8b0c1a3e5f7b9d1c3e",
  "snapshotSha256": "9d2f…",
  "syncedAt": "2026-12-25T01:30:00+08:00",
  "contract": { "contractVersion": 1, "hostApiVersion": 1 },
  "packages": {
    "platform:workbuddy": { "path": "platforms/workbuddy/manifest.json", "sha256": "…" },
    "platform:trae": { "path": "platforms/trae/manifest.json", "sha256": "…" },
    "plugin:minimax-code": { "path": "plugins/minimax-code/manifest.json", "sha256": "…" }
  }
}
```

`sync-plugins.mjs --check`：① `platforms/`、`plugins/` 与 lock 逐包 sha256 一致；② `vendor/plugin-community/**` 与 lock 记录一致；③ 目录里没有 lock 之外的清单文件。任一不符 exit 1，提示「请运行 `npm run plugins:update -- --tag ...` 或 `npm run plugins:sync`」。

### 5.3 `catalog.json`（社区生成物，schema v2）

完整字段、示例与签名规则见 **§10.3**。基线阶段（P1）就按 v2 schema 生成（先不签），H1a 加签；避免先产 v1 再改。

### 5.4 `contracts/host-contract.json`（宿主 → 社区 pin）

```json
{
  "contractVersion": 1,
  "hostApiVersion": 1,
  "manifestSchemas": {
    "platform": { "schemaVersion": 1, "path": "platforms/schema.json", "sha256": "…" },
    "plugin": { "schemaVersions": [1, 2], "path": "platforms/manifest.v2.schema.json", "sha256": "…" }
  },
  "frozenCoreScopes": ["wb-cn", "wb-global", "trae-cn", "trae-global", "qoder-cn", "qoder-global"],
  "reservedIds": ["proto-openai-chat", "…34 个 builtin shadow id…", "minimax-code"],
  "minApp": "2026.12.250000"
}
```

- `reservedIds` 由宿主 `plugin_host::builtin::BUILTIN_SHADOW_IDS` + `bundled_plugin_manifests()` 的 id 生成，**社区不再手写第三份**；社区 `validate.mjs` 拒绝新插件包占用保留 id。
- schema 变更流程：宿主先改 schema 与 `host-contract.json` → 社区同步 `contracts/` 与两份 schema → 社区 CI 用 pin 的 contract 校验。不同步则宿主 `check:platforms` 报 drift。

### 5.5 校验分工

| 校验项 | 社区 `tools/validate.mjs` | 宿主 `check:platforms` | 宿主 `check:plugins-sync` | 宿主 H1 安装期（Rust） |
|:--|:--:|:--:|:--:|:--:|
| JSON Schema（平台 / 插件 v1/v2） | ✅ | ✅（调 vendored validate） | — | ✅ |
| 跨字段（kind×runtime / kind×hooks / 中间件必填 / 隐私 fail-closed / v2 必填） | ✅ | ✅ | — | ✅ |
| 凭据键 0 命中（`CREDENTIAL_KEYS`） | ✅ | ✅ | — | ✅ |
| id 正则 / 唯一 / 占用 `reservedIds` | ✅ | ✅ | — | ✅（新社区插件） |
| semver（`version` / `compat.minApp`）与 `minApp` 合理性 | ✅ | ✅ | — | ✅ |
| 风险字段（`risk` / `riskNote` / `officialAlternative`） | ✅ | ✅ | — | ✅ |
| 包内无大二进制 / 无真实凭据 / 有 README | ✅ | — | — | — |
| `registry.ts` 描述符 ↔ manifest 一一对应（6 平台） | — | ✅ | — | — |
| 冻结 6 作用域 + 外部作用域 | ✅（读 contract） | ✅ | — | ✅（contract） |
| Rust `BUILTIN_SHADOW_IDS` ↔ JS ↔ contract 三向一致 | — | ✅ | — | — |
| `features[]` ↔ 前端分区双向覆盖（ready 有分区 / 分区有 ready） | — | ✅ | — | — |
| 平台 overlay 冻结字段一致 + 白名单字段 | ✅ | — | — | ✅（§10.5） |
| 快照逐文件 sha256 与 `plugins.lock.json` 一致 | — | — | ✅ | — |
| `host-contract.json` 与宿主生成值一致 | — | ✅ | — | — |
| catalog 验签 / schema / 降级 / sha256 / 解压限制 / 权限扩张 | 自检 `verify-catalog.mjs` | — | — | ✅（§10.6） |
| 正 / 负例对拍（社区 `tests/fixtures` 两边都跑） | ✅ | ✅ | — | ✅ `cargo test` |

### 5.6 版本与兼容

| 字段 | 含义 | 规则 |
|:--|:--|:--|
| `schemaVersion` | 清单结构版本（平台 1 / 插件 1、2）/ 目录结构版本（2） | 只在 major 加；破坏性变更 ⇒ 新版本，宿主双读一个窗口 |
| `apiVersion` | 宿主插件 API 版本（现 `HOST_API_VERSION = 1`） | 不等 ⇒ `ApiMismatch` 拒绝（`LoadGate` 已有）；H1 目录过滤同规则 |
| `version` | 插件包语义版本 | 插件 v2 清单已有、必填；平台 manifest 现无此字段，P2 加可选 `version`（additive，不动 schemaVersion）；每包可放 `CHANGELOG.md`；目录条目必填 |
| `compat.minApp` | 最低宿主 App 版本（calver，按数值分段比较，`2026.12.242302` 这类格式同平台版本比较口径） | 社区校验格式；宿主 ≥ minApp 才提供安装；低于则不展示为可更新 |
| `sequence` | 目录单调序号（发布 workflow 自增） | 防回放 / 降级：小于本机已见即拒绝 |
| snapshot tag | 一次发布的整体版本 `vYYYY.MM.DD`（同日多发行加 `.N`） | 基线 lock 只认 tag + commit + sha256；回滚 = revert lock |

---

## 6. 宿主如何消费：基线与热更新两档

| 方案 | 机制 | 优点 | 代价 | 结论 |
|:--|:--|:--|:--|:--|
| **A. 锁定快照 + lock（基线）** | 插件社区 tag 产出 `snapshot.zip`；宿主 `sync-plugins.mjs` 解包覆盖 `platforms/`、`plugins/`，写 `plugins.lock.json`；`--check` 进门禁 | 路径不变，Rust / TS / 门禁零改动；离线可构建；可复现；回滚简单；不引入 submodule；Windows 无坑；本地 `--from-dir` 零发布联调 | 需要一次 bump 步骤；快照在宿主 git 里有一份副本（约 20 KB） | ✅ **采用（基线）** |
| B. git submodule | 宿主挂载社区子模块 | 「单一 checkout」 | clone / CI / 打包必须 `--recursive`；Rust `include_str!` 与 TS 相对路径都要改；Windows 与并行 worktree 里 submodule 状态易污染 | ❌ 不采用 |
| C. npm 包 | 社区发布 npm 包，宿主依赖 | 前端天然适配 | Rust 不能 `include_str!` node_modules；引入 npm 注册与网络依赖；与路径契约冲突 | ❌ 不采用（H2 前端 SDK 可另议） |
| **D. 签名目录热更新（H1）** | 宿主拉 `catalog.json` + `.sig`，下载声明式 `.zip`，验签 / 校验 / 原子安装，resolver 即时生效 | 不升级宿主即可更新声明式插件、平台兼容区间等；离线有基线兜底；可回滚 | 新增网络面（须签名、白名单、默认关）；只能热更声明，不能热更代码 | ✅ **采用（叠加在 A 之上；仅 H1）** |

本地联调流程（P1 即支持）：

```powershell
# 在插件社区仓库改完 manifest 后，不发布、不 tag：
cd D:\_03_WorkBuddy\workbuddy-switch
npm run plugins:sync        # = node scripts/sync-plugins.mjs --from-dir ../workbuddy-switch-plugins
npm run check:platforms
npm run test:unit
```

H1 联调（不联网）：社区 `node tools/build-catalog.mjs --base-url file://...` 或宿主 policy `catalogUrl` 指向本地 `http://127.0.0.1:<port>/catalog.json`（仅 dev profile 允许，见 §10.6）。

---

## 7. 迭代与发布流程

### 7.1 基线迭代（官方 / 社区 / 实验三类共用）

```text
插件作者                          插件社区 CI                    宿主维护者
  │ 改 platforms/<id>/manifest.json   │                              │
  │ 或加 plugins/<id>/manifest.json   │                              │
  ├─ PR ─────────────────────────────►│ validate + selftest + catalog│
  │                                   ├─ 失败 → 评论原因             │
  │                                   ├─ 通过 → CODEOWNERS review   │
  │◄──────────────────────────────────┤ 合并到 main                   │
  │                                   │ 打 tag vYYYY.MM.DD            │
  │                                   ├─ release: snapshot.zip       │
  │                                   │   + catalog.json(+.sig)      │
  │                                   │   + <id>-<ver>.zip + SHA256SUMS
  │                                   │                              │
  │                                   │   基线：npm run plugins:update -- --tag vYYYY.MM.DD
  │                                   │◄─────────────────────────────┤ 生成 diff：只有 platforms/ plugins/ lock/ vendor/
  │                                   │                              ├─ npm run build（全门禁）
  │                                   │                              ├─ PR + review → 合并
  │                                   │                              └─ 随宿主下一版生效（可作为离线基线）
```

### 7.2 热更新到达用户的路径（H1）

```text
[宿主内] 检查更新（手动按钮；或 opt-in 启动检查，默认关）
   │ GET catalog.json + catalog.json.sig（HTTPS 白名单；ETag / 24h 节流）
   ▼
验签（内置 ed25519 公钥，keyId 命中）→ schema → 兼容过滤（minApp / apiVersion / schemaVersion / sequence）
   │ 产出「可更新 / 未安装 / 需升级宿主 / 已下架」列表
   ▼
用户确认（或 autoUpdate=on 且 official + stable + 无权限扩张 + 未固定）
   │ 下载 <id>-<ver>.zip → sha256 + size → 受限解压 → manifest 校验 / overlay 白名单
   ▼
原子替换（staging → backup 旧版 → rename → 写 plugin_installs.json）→ 审计事件
   ▼
有效视图立即生效：list_plugins / platform_compat_status / 扩展页 / 概览页（无需重启）
```

### 7.3 期望管理：两档生效时点

- **基线（bundled snapshot）**：随宿主发版生效——离线安装、首次启动、验签失败或用户没开热更时的兜底。
- **H1 声明式热更新**：用户点「检查更新」或开启自动检查后生效，不升级宿主；覆盖清单 / 兼容区间 / 路径进程名 / planned 特性 / 声明式预设。
- **H2 前端 UI、H3 适配器逻辑**：仍需宿主发版（或另立项做 SDK / sidecar）。
- 宿主补丁版（如 `2026.12.242302`）可以直接带新快照，无需改代码。

---

## 8. 安全、合规、许可

| 主题 | 方案 |
|:--|:--|
| 威胁模型 | P1–P2：不新增执行面（社区包 = 数据）。H1：新增「拉取签名目录 + 声明式包」网络面——只信内置公钥验签的目录；只装 `runtime=declarative` 且不含可执行文件的包；不执行任何 JS / 脚本 / sidecar；`plugin_host` LoadGate、权限、端点白名单、审计原样。**校验细节与攻击负例见 §10.6 / §10.10** |
| 供应链 | 基线：不可变 git tag + `SHA256SUMS` + 宿主 lock（commit + 逐包 sha256）+ `--check` 门禁。H1：`catalog.json.sig`（ed25519，detached，签原始字节）+ 目录内 `archive.sha256` / `archive.size` + `manifestSha256`；下载源仅 GitHub Release 白名单；包不可变、审计留痕 |
| 凭据红线 | 社区 `validate.mjs` 与宿主 Rust 安装校验保留 `CREDENTIAL_KEYS` 扫描；仓库开启 push protection；PR 模板要求确认无抓包私有数据；审计只记 id / version / hash / reason |
| 许可 | 宿主为 **PolyForm Noncommercial 1.0.0**（`LICENSE`）。插件社区许可需拍板（DP-PC1）：建议同许可或更宽松的 MIT / Apache-2.0 并加 DCO；**硬约束：必须允许宿主再分发 vendored 快照与二进制内的声明**；`plugins/` 内各包若引入第三方预设（如 magpie 76 条预设，MIT）需保留署名与来源 |
| 合规红线 | 不收录模拟桌面客户端取数、自动扩池类插件；高风险包必须写 `riskNote` + `officialAlternative`；下架流程见 §7.4；社区文档复述 `docs/specs/RISK-CONTROLS-DESIGN.md` 与免责声明边界 |
| 隐私 | 社区仓库不存真实账号 / 凭据 / 个人路径样本；fixtures 全部合成数据；H1 只发 `GET` 请求，无遥测、无账号标识、无设备指纹（UA 仅 `BuddySwitch/<appVersion>`） |

---

## 9. 分阶段实施计划

### P0 · 契约冻结与拍板（0.5–1 人日）

- 拍板 §13 的 DP-PC1～DP-PC10（至少 PC1 仓库 / 许可、PC2 首期范围、PC3 基线消费、PC4 热更新边界、PC5 签名与密钥、PC6 默认策略、PC7 overlay 白名单）。
- 定义 `host-contract.json` 字段与生成口径（`scripts/gen-host-contract.mjs`）；生成 ed25519 密钥对（公钥进 `contracts/signing-keys.json`，私钥离线 / CI secret，不进仓库）。
- 冻结：6 份平台 manifest 与 `minimax-code` 原样迁出；不改 `id`、`scopes`、`capabilities`、`features`。

**验收**：本 spec 勾选拍板结论；`host-contract.json` 与 `signing-keys.json` 草案可生成。

### P1 · 社区建仓 + 纯声明迁出 + 宿主锁定快照（1.5–2.5 人日）

**插件社区**
- 建仓：README / CONTRIBUTING / LICENSE / CODEOWNERS / SECURITY / PR 模板 / issue 模板。
- 迁入：`platforms/**`（8 文件）、`plugins/**`（2 文件）原样。
- 拆校验器：从 `scripts/check-platforms.cjs` 抽 `tools/validate.mjs`（schema + 跨字段 + 凭据扫描 + id + semver + 风险字段 + `--selftest` 夹具），`tests/fixtures/` 建立正 / 负例。
- `tools/pack.mjs`、`tools/build-catalog.mjs`（按 §10.3 的 catalog v2 结构先产无签目录）。
- CI：`ci.yml`（PR 跑 validate + selftest + catalog 干跑）；`release.yml`（tag → `snapshot.zip`、`catalog.json`、单包 zip、`SHA256SUMS`，资产挂 GitHub Release）。
- `docs/AUTHORING.md`、`docs/REVIEW.md`、`docs/COMPATIBILITY.md`（吸收现 `docs/guides/plugins.md` 内容）。

**宿主**
- `scripts/sync-plugins.mjs`：`--from-dir` / `--tag` / `--check`（解包校验 sha256、白名单拷贝、写 lock、清理孤儿）。
- `plugins.lock.json`、`vendor/plugin-community/{validate.mjs, host-contract.json, catalog.json, fixtures/}`。
- `scripts/check-platforms.cjs` 瘦身：先 `require` vendored validate，再做宿主对拍（registry / 冻结作用域 / Rust↔JS ids / features 双向覆盖 / contract 对拍）。
- `package.json`：`check:plugins-sync` 进 `build` 链。
- 文档：`docs/guides/plugins.md` 改为指向社区的短指针；`docs/specs/PLATFORM-PLUGIN-MANIFEST.md` §2 / §6 / §9.4 注明「声明真源在插件社区，宿主为锁定快照」；`plugins/README.md` 标注 vendored 来源与「不要手改」。

**验收（DoD）**
- 宿主 `npm run build` 全绿，Rust / 前端测试 0 改动通过，`git diff` 中 `platforms/`、`plugins/` 除 `plugins/README.md` 按计划改写为社区索引外与迁出前一致，其余仅新增 lock / vendor / 脚本。
- 在插件社区故意改坏一份 manifest → CI 红；写凭据键名 → CI 红；加重复 id → CI 红。
- 宿主手改 `platforms/**` 不改 lock → `check:plugins-sync` 红并给出修复命令。
- 插件社区打 tag → 宿主 `plugins:update --tag` → diff 仅快照 + lock + vendor。

### P2 · 跨仓一致性与基线流水线（1–2 人日）

- `contracts/host-contract.json` 生成 + 双仓对拍（宿主 `check:host-contract` 并入 `check:platforms`；社区 CI 用 pin 的 contract 校验 `reservedIds` / `frozenCoreScopes`）。
- 平台 manifest schema 增可选 `version`（additive）；`catalog.json` 输出 `version`（缺省回退 tag）+ `minApp` 兼容标记。
- `bundled_plugin_manifests()` 改为读快照内 `plugins/index.json` 列表（新增 bundled 插件不再改 Rust；仍保留编译期 `include_str!` 语义，只内嵌「清单的清单」）。是否本期做见 DP-PC9。
- 自动 bump：宿主 GitHub Action（或脚本 + 文档）在社区新 tag 时自动开 PR（update lock + 跑 build）；默认不自动合并。
- 贡献流程跑通：开一个 `community` 示例包走完 PR → review → tag → bump；写下分支策略、标签、release cadence（建议周更）。
- 文档：`EXTENSION-GUIDE.md` §5/§6.7、`docs/README.md`、`docs/guides/DEVELOPMENT.md` 补「改插件去哪」。

**验收**
- 端到端演练：社区加一个实验插件 → 过 CI → tag → 宿主 `plugins:update` → `npm run build` 过 → `list_plugins` 目录多一条 → revert 恢复。
- `host-contract` 不一致时宿主门禁红，且错误信息说明改哪边。

### H1 · 热更新：声明式插件热更新（6.5–10 人日，需 DP-PC4/PC5/PC6/PC7 拍板）

> 详细规格见 §10；以下按子阶段拆分，每段可独立验收。

| 子阶段 | 做什么 | 估时 | 验收 |
|:--|:--|:--|:--|
| **H1a 发布侧（社区）** | `tools/pack.mjs` 产出受限包 `<id>-<version>.zip`；`tools/build-catalog.mjs` 生成 §10.3 的 `catalog.json`（GitHub Release URL、`sequence`、`archive{url,size,sha256}`、`manifestSha256`）；`tools/sign-catalog.mjs`（Node 内置 crypto ed25519 签原始字节）；`contracts/signing-keys.json`；`tools/verify-catalog.mjs` 自检；`release.yml` 产出 `catalog.json` + `catalog.json.sig` + 各单包 zip + `SHA256SUMS`；`docs/HOT-UPDATE.md` 写明密钥生成 / 轮换 / 离线签发 | 1–1.5 人日 | 本地 / CI 产出的目录与包能被宿主 `verify` 通过；篡改 catalog / zip / manifest 任一字节被 `verify-catalog.mjs` 拒绝；负例进 `tests/fixtures` |
| **H1b 宿主核心** | 新增 `plugin_community` 模块（§4.2）：`policy.rs`（默认值 / URL 白名单）、`store.rs`（路径 / `plugin_installs.json` / 锁 / 启动清理）、`catalog.rs`（拉取 + ETag 缓存 + 超时 + schema + 兼容过滤 + sequence 降级检查）、`verify.rs`（ed25519 验签，新增 `ed25519-dalek`；sha256 / size）、`install.rs`（下载、zip 受限解压复用 `zip` 依赖与 `skill.rs` 安全模式、原子替换、备份 / 回滚 / 卸载 / 固定版本、审计事件、稳定错误码）；Rust 单测 + 攻击负例 | 2.5–4 人日 | `cargo test -p buddy-switch-core` 覆盖 §10.10 矩阵；断网 / 篡改 / 越界 / 权限扩张路径全部 fail-closed；安装后磁盘状态符合 §10.4 |
| **H1c 生效面** | `platform_manifest.rs`：`effective_manifest` = embedded ← overlay（白名单校验）← 本地 `platform_overrides`（compat 最高），`manifest_with_override` / `compat_status_for` / `list_platform_manifests` 切到有效清单；`plugins.rs`：托管安装覆盖同 id bundled、与手动 external 冲突规则、`list_plugins` 增加 `source` / `installedVersion` / `availableVersion` / `updateAvailable` / `pinned`；前端 `compat.ts` 接受 overlay 快照（`OverviewPage` 2 处改走 effective，首屏仍可用静态基线）；`PluginHost` 若已接热路径则同事务 reload（当前为影子，无调用方） | 1–1.5 人日 | 安装平台 overlay 后：`platform_compat_status` / `list_platform_manifests` / 概览页兼容区间即时变化，**无需重启**；改冻结字段的 overlay 被拒并回退 bundled；卸载 / 回滚回落 bundled |
| **H1d 命令面 + UI + 文档** | 8 个命令双通道（§10.8）+ `scripts/check-api-contract.cjs` 契约表 + demo `plugins-store` mock；扩展页第三 tab「插件社区」（列表 / 检查更新 / 安装 / 更新 / 回滚 / 卸载 / 固定版本 / 设置 policy / 权限扩张确认弹窗）；文档更新（`docs/guides/plugins.md`、`EXTENSION-GUIDE.md`、`PLATFORM-PLUGIN-MANIFEST.md`、社区 `docs/HOT-UPDATE.md`） | 2–3 人日 | demo 全链路可点；`check:api-contract` 通过；文案符合词汇表（不叫「插件市场」）；权限扩张必须确认；离线提示可行动 |

**H1 总验收**：见 §12 第 8–15 条。

### H2 / H3 · 另立项（不在本方案工时内）

| 子项 | 前置条件 | 粗估 | 备注 |
|:--|:--|:--|:--|
| **H2 前端插件 SDK**（`@buddy-switch/plugin-sdk`） | 先把 `src/plugins/platforms/*` 对 `@/components/settings/*` 等 30+ 内部 import 收敛为 SDK 导出；i18n key 归属；插件包 `ui.js`（ESM、React externalized、预构建）与加载 / 沙箱 / 签名信任模型（动态执行 JS = 等同于宿主权限，除非 iframe 沙箱 + postMessage 桥）；建议先做「npm 依赖 + 静态注册」而非运行时执行 | 3–5 人日起步（沙箱方案另加） | 收益：平台功能分区（WorkBuddy 17 / Qoder 6 / Trae 10 条）可独立迭代；本期不做 |
| **H3 Rust 适配器 crate 化 / 声明式动作引擎** | 把 7 类 shadow trait 升级为真接口 + DTO + CapabilityBroker；在 core 内先立 adapter 边界；`qoder/` `trae/` `linked_workbuddy/` `external_*` 与 core 的 `account/switch/credits/config` 解耦；或另做「声明式 HTTP 动作」引擎（风险高，需新威胁模型） | 每平台 1–3 周，高风险 | 现状耦合 3.3 MB+、深度互调；不建议与本次同期 |

---

## 10. 热更新设计（H1 声明式热更新 · 完整规格）

### 10.1 能热更什么、不能热更什么

| 层 | 对象 | 热更 | 机制 | 阶段 |
|:--|:--|:--:|:--|:--|
| **H1 声明式** | ① `plugins/<id>/manifest.json`（社区 / 实验插件、声明式 preset / routing / wiring / export 清单）② `platforms/<id>/manifest.json` 白名单字段（`compat` / `processNames` / `paths` / `displayName` / `features` 的 `planned` 条目）③ 后续声明式预设包 | ✅ | 签名目录 `catalog.json` + 包 `.zip` → 校验 → 托管区 → 有效视图 resolver；**不重启、不发版** | **本次范围** |
| **H2 前端代码** | `src/plugins/platforms/**` React 分区、Agent 插件卡片元数据 / logo 等 | ⚠️ 技术上可做 | 受签名 ESM bundle + `plugin-sdk` + 沙箱 / 信任模型；= 动态执行代码，需新威胁模型 | 另立项 |
| **H3 内核逻辑** | Rust 平台适配器（登录 / 签到 / 额度 / 切号 / 协议 / 网关中间件） | ❌ | 编译进二进制，无法热更；只能 sidecar（未开放）或声明式 HTTP 动作引擎（未设计） | 不做 |

> **写死**：H1 热更新的是「数据与声明」，不是「行为代码」。登录、签到、额度、切号、网关协议的具体逻辑仍随宿主发版；UI 分区与 Agent 插件卡片仍随宿主发版。
> 平台 overlay 只允许改 **白名单字段**（§10.5.2），`id` / `scopes` / `capabilities` / `gateway` 等身份与权限字段冻结，避免「一份清单热更新就能越权」。

### 10.2 端到端架构与状态机

```text
检查：   idle ──► fetching ──► verifying(catalog) ──► ready(updates[])
                    │              │
                    └─ 失败 ───────┴─► error(用缓存目录 / 不清空已装插件)

更新：   ready ──► downloading ──► verifying(zip) ──► staging ──► swapping ──► reloaded ──► done
                        │              │                │            │
                        └──────────────┴────────────────┴─ 失败 ─────┴─► failed（旧版保持可用，清理暂存，写审计）
```

- **单飞**：全局同一时刻只有一个检查 / 安装 / 更新作业（进程内 Mutex + 磁盘 `plugin_community/update.lock`）；并发请求返回 `BUSY`。
- **不阻塞启动**：检查更新永远是异步、可失败、可超时的旁路；UI 首屏只读基线 + 已装插件 + 缓存目录。
- **状态落盘**：每次成功安装 / 更新 / 回滚 / 卸载 / 固定版本才写 `plugin_installs.json`（临时文件 + fsync + 原子 rename）；崩溃后启动清理 `staging/` 与过期锁，按 `installs` 记录核对磁盘（不一致则标记异常，可回滚或重装）。

### 10.3 目录与包格式

**`catalog.json`（schema v2）示例**

```json
{
  "schemaVersion": 2,
  "generatedAt": "2026-12-25T00:00:00Z",
  "channel": "stable",
  "sourceTag": "v2026.12.25",
  "sequence": 42,
  "packages": [
    {
      "id": "workbuddy",
      "slot": "platform",
      "kind": "platform",
      "runtime": "declarative",
      "level": "official",
      "version": "2026.12.25",
      "schemaVersion": 1,
      "apiVersion": 1,
      "minApp": "2026.12.250000",
      "maxApp": null,
      "archive": {
        "url": "https://github.com/NextAgentX/workbuddy-switch-plugins/releases/download/v2026.12.25/workbuddy-2026.12.25.zip",
        "size": 1843,
        "sha256": "…"
      },
      "manifestSha256": "…",
      "permissions": [],
      "endpoints": [],
      "risk": "low",
      "riskNote": null,
      "officialAlternative": null,
      "withdrawn": false,
      "withdrawnReason": null,
      "changelogUrl": "https://github.com/NextAgentX/workbuddy-switch-plugins/releases/tag/v2026.12.25",
      "publishedAt": "2026-12-25T00:00:00Z"
    },
    {
      "id": "minimax-code",
      "slot": "plugin",
      "kind": "platform",
      "runtime": "declarative",
      "level": "experimental",
      "version": "0.2.0",
      "schemaVersion": 2,
      "apiVersion": 1,
      "minApp": "2026.12.250000",
      "maxApp": null,
      "archive": { "url": "https://github.com/…/minimax-code-0.2.0.zip", "size": 1204, "sha256": "…" },
      "manifestSha256": "…",
      "permissions": ["…”从 manifest 摘要出的权限名列表”…],
      "endpoints": ["…"],
      "risk": "medium",
      "riskNote": "…",
      "officialAlternative": "…",
      "withdrawn": false,
      "changelogUrl": "https://github.com/…/releases/tag/v2026.12.25",
      "publishedAt": "2026-12-25T00:00:00Z"
    }
  ]
}
```

| 字段 | 必填 | 说明 |
|:--|:--:|:--|
| `schemaVersion` | ✅ | 目录结构版本，H1 固定 `2`；宿主只认自己支持的版本 |
| `generatedAt` / `sourceTag` / `sequence` | ✅ | `sequence` 单调递增（发布 workflow 自增并写入）；宿主拒绝 `<` 本机已见值（防回放 / 降级） |
| `channel` | ✅ | H1 仅 `stable`；`beta` 预留（DP-PC6） |
| `packages[].id` | ✅ | 包 id = manifest `id`；`slot=platform` 时必须属于 6 个平台 id |
| `packages[].slot` | ✅ | `plugin`（落 `plugins/<id>/`）或 `platform`（落 `platform_overlays/<id>/`） |
| `packages[].kind` / `runtime` | ✅ | `runtime` 在 H1 只允许 `declarative`，其余（`builtin` / `sidecar` / `script`）一律不提供安装 |
| `packages[].level` / `version` / `schemaVersion` / `apiVersion` | ✅ | 分级、semver、清单 schema 版本、宿主 API 版本；`apiVersion ≠ 1` 或 `schemaVersion` 不支持 → 不展示为可装 |
| `packages[].minApp` / `maxApp` | ✅ / — | 宿主版本须满足 `minApp ≤ host < maxApp`（`maxApp=null` 不限）；不满足显示「需升级宿主」 |
| `packages[].archive` | ✅ | `url`（HTTPS 白名单）、`size`（字节）、`sha256`（zip 全文件） |
| `packages[].manifestSha256` | ✅ | `manifest.json` 文件字节的 sha256（解压后再次校验） |
| `packages[].permissions` / `endpoints` / `risk` / `riskNote` / `officialAlternative` | ✅ / 条件 | 与 manifest 对应，用于列表展示与**权限扩张闸**（§10.6）；中高风险必须 `riskNote`，高风险必须 `officialAlternative` |
| `packages[].withdrawn` / `withdrawnReason` | ✅ / 条件 | 下架标记；见 §10.9 |
| `packages[].changelogUrl` / `publishedAt` | — | 展示用 |

**签名**：

- `catalog.json.sig`（detached，JSON）：

  ```json
  { "alg": "ed25519", "keyId": "pc-2026-12", "sig": "<base64(64 字节签名)>" }
  ```

- 签名对象 = `catalog.json` 的**原始字节**（不做 JSON 规范化再序列化），Node 侧 `crypto.sign(null, bytes, privateKey)`；宿主 `ed25519-dalek` 验签。缺失 `.sig`、`keyId` 未命中内置 `signing-keys.json`、公钥被撤销或过期 → 一律拒绝（不允许 TOFU）。
- 轮换：先把新公钥随宿主发一版（`signing-keys.json` 同时含新旧两把、各自 `notBefore` / `notAfter`）→ 社区开始用新 key 签 → 旧 key 到期。私钥泄漏：把 key 标 `revoked: true` 随宿主发版，并改用新 key。
- 单包不再单独签名：`archive.sha256` 在被验签的目录里，目录签名即覆盖全部包哈希；`SHA256SUMS` 及单包 `.zip` 同时挂 Release 供人工核对。

**包格式（`.zip`）**：

- 统一布局：顶层 `<id>/manifest.json`（+ 可选 `README.md`、`CHANGELOG.md`、`assets/*.{png,svg}`）。`slot=plugin` 解到 `~/.buddy-switch/plugins/<id>/`；`slot=platform` 解到 `~/.buddy-switch/platform_overlays/<id>/`。
- **为什么用 zip 不用 tar**：宿主已直接依赖 `zip`（Skills 安装）且有安全解压模式可复用；Node 侧打包无新增原生依赖（`fflate` 或系统 zip 均可，选一个轻量 devDependency）；只需新增验签依赖 `ed25519-dalek`。
- 约束（安装期硬校验）：zip ≤ 2 MB，条目 ≤ 200，解压后 ≤ 5 MB，路径 ≤ 200 字符，压缩比 ≤ 100:1，UTF-8；拒绝绝对路径、`..`、符号链接、重复条目；**只允许扩展名** `.json` / `.md` / `.txt` / `.png` / `.svg`，出现 `.js` / `.mjs` / `.cjs` / `.exe` / `.dll` / `.so` / `.sh` / `.ps1` / `.py` 等可执行类型直接拒绝（`DECLARATIVE_ONLY`）。

### 10.4 本机存储与安装事务

```text
~/.buddy-switch/
├─ plugins/<id>/manifest.json            # 插件（已安装 / 手动 external，沿用现有扫描）
├─ platform_overlays/<id>/manifest.json  # 平台 overlay（H1 新增，仅托管安装）
├─ plugin_state.json                     # 不变：enabled / order / options / trusted
├─ plugin_audit.jsonl                    # 不变：新增事件类型（§10.6）
├─ platform_overrides/<id>.json          # 不变：本地只改 compat（优先级最高）
├─ plugin_installs.json                  # 托管安装台账 + policy（见下）
└─ plugin_community/
   ├─ catalog.json                       # 最近一次验签通过的目录（离线回落；首次取快照内 vendor 副本）
   ├─ catalog.meta.json                  # etag / lastCheckedAt / sourceUrl / sequence / keyId
   ├─ staging/<id>-<version>/            # 暂存（成功即删；启动清理残留）
   ├─ backups/<slot>/<id>/<version>/     # 上一版（保留 1 份，供回滚）
   └─ update.lock                        # 单飞锁（含 pid / 时间；>10 分钟视为过期）
```

**`plugin_installs.json` 示例**

```json
{
  "schemaVersion": 1,
  "policy": {
    "channel": "stable",
    "checkOnStartup": false,
    "autoUpdate": false,
    "catalogUrl": "https://github.com/NextAgentX/workbuddy-switch-plugins/releases/latest/download/catalog.json"
  },
  "lastCheckedAt": "2026-12-25T02:00:00+08:00",
  "installs": {
    "minimax-code": {
      "slot": "plugin",
      "source": "community",
      "version": "0.2.0",
      "tag": "v2026.12.25",
      "manifestSha256": "…",
      "archiveSha256": "…",
      "installedAt": "2026-12-25T02:01:00+08:00",
      "previousVersion": "0.1.0",
      "pinned": false
    },
    "workbuddy": {
      "slot": "platform",
      "source": "community",
      "version": "2026.12.25",
      "tag": "v2026.12.25",
      "manifestSha256": "…",
      "archiveSha256": "…",
      "installedAt": "2026-12-25T02:02:00+08:00",
      "previousVersion": null,
      "pinned": false
    }
  }
}
```

**安装 / 更新事务（任何一步失败 → 旧版保持可用）**

1. 前置：单飞锁；兼容过滤通过；非 `withdrawn`；非 pinned（显式更新除外）；目标目录不与「手动 external 同 id 目录」冲突（冲突时拒绝并提示：`PLUGIN_DIR_CONFLICT`，**绝不覆盖手动放进去的插件**）。
2. 下载 zip 到 `plugin_community/staging/<id>-<version>.zip.part`（大小上限、超时、断点不重试过 1 次），校验 `size` + `sha256` → 重命名为 `.zip`。
3. 解压到 `staging/<id>-<version>/`（全部 §10.3 解压约束）→ 校验 `manifest.json` 的 `manifestSha256` + Rust manifest 校验 + overlay 白名单 / 身份冻结校验。
4. 旧版（如有）：`backups/<slot>/<id>/<oldVersion>/` 替换为当前目录（先清旧备份，再 `rename(当前, 备份)`）；新目录 `rename(staging, 目标)`。
5. 写 `plugin_installs.json`（`version` / `previousVersion` / 哈希 / `pinned=false`；保留 `enabled` / `trusted` 不动）；失败则反向 `rename` 还原。
6. 结束：释放锁；删 staging；写审计；通知前端刷新（`v4:refresh-badges` + 数据刷新）。
7. **回滚**：`backups/<slot>/<id>/<version>/` 与当前目录互换 → `plugin_installs.version` 回退 → `pinned=true`（避免自动更新立刻装回新版；用户可手动取消固定）。
8. **卸载**：删除目标目录 + `installs[id]`；`slot=plugin` 若 bundled 同 id 存在 → 自动回落 bundled；保留 `plugin_state.json` 中键值与审计（不删用户数据）；无备份可回滚则视为干净卸载。

### 10.5 生效面：有效视图 resolver

#### 10.5.1 插件清单（`slot=plugin`）

- 入口：`plugins.rs::catalog_listing`（`list_plugins` 命令的数据源）合并三层：
  1. **bundled**：内嵌快照（P2 起读 `plugins/index.json`）；
  2. **community（托管）**：`~/.buddy-switch/plugins/<id>/` 且 `plugin_installs.json` 有记录、`manifestSha256` 与磁盘一致 → 覆盖同 id bundled；`source: "community"`；
  3. **external（手动）**：目录存在但无托管记录 → 沿用现行为（默认 disabled + untrusted；与 bundled 同 id 仍按现规则报冲突 / 跳过）。
- 冲突规则：`plugins/<id>` 是手动 external 且目录无托管记录 → 拒绝安装同 id 社区包（`PLUGIN_DIR_CONFLICT`）；反之托管目录用户手动覆盖了 manifest（sha 不符）→ 视为损坏：不生效、提示回滚 / 重装。
- `list_plugins` 返回新增字段：`source`（`bundled` / `community` / `external`）、`installedVersion`、`availableVersion`（有目录缓存时）、`updateAvailable`、`pinned`；旧字段不变（`enabled` / `trusted` / `order`）。
- **信任与启用**：安装 ≠ 启用 ≠ 信任。安装确认弹窗里的「我信任此插件」勾选（默认不勾）决定是否把 `plugin_state.json.trusted[id]` 置真；`enabled` 仍由用户手动打开并过 `LoadGate`。自动更新永不自动启用 / 信任。更新若权限扩张（§10.6）→ 需重新确认。

#### 10.5.2 平台 manifest overlay（`slot=platform`）

**解析链**（`platform_manifest.rs::effective_manifest(store, id)`）：

```text
embedded manifest（编译期内嵌快照）
   ← community overlay（~/.buddy-switch/platform_overlays/<id>/manifest.json，仅当 installs 有记录且 sha 一致）
   ← 本地 platform_overrides/<id>.json（既有 A3，只合 compat，优先级最高）
```

- `manifest_with_override`、`compat_status_for`、`list_platform_manifests`、`get_platform_manifest` 全部切到 `effective_manifest`；命令每次读盘（与现状一致）→ 安装 / 卸载 / 回滚后**下一次调用即生效，无需重启**。
- overlay 校验失败（安装期已拦）若运行时遇到（被手改、哈希不符）→ 忽略 overlay 回落 bundled + 写审计 `overlay_rejected`，不让应用起不来。

**overlay 字段白名单（建议值，DP-PC7 拍板）**

| 字段 | 允许 overlay 改 | 说明 |
|:--|:--:|:--|
| `schemaVersion` / `id` / `labelKey` / `home` / `slug` / `dirName` / `kind` | ❌ 冻结 | 必须与 bundled 深度相等；动即 `OVERLAY_FIELD_FROZEN` |
| `scopes` / `regions` / `capabilities` | ❌ 冻结 | 权限与作用域是内核边界，只能宿主发版 |
| `authFile` / `checkin` / `credits` / `gateway` / `level` | ❌ 冻结 | 涉及凭据 / 网关协议 / 信任分级 |
| `compat` | ✅ 全部 | `versions`（min/max）/ `fingerprints` / `refreshWindow`：客户端升级后最需要热更的就是这里 |
| `processNames` / `paths` | ✅ | 客户端换进程名 / 安装路径时热更 |
| `displayName` | ✅ | 展示名 |
| `features[]` | ⚠️ 受限 | 仅允许新增 / 修改 `status: "planned"` 条目；**不得新增 / 删除 / 改 `status: "ready"` 条目**（`ready` 集合必须与 bundled 一致，因为 UI 分区是编译进宿主的）；`planned` 条目不得声明 `ready` |

- 前端消费点：`compat.ts` 只有 `OverviewPage.tsx` 两处（`compatStatus` / `verifiedRangeLabel`）。做法：保留静态 import 作首屏基线；应用启动后从 `api.listPlatformManifests()`（已由后端返回 effective）灌入 overlay 快照，`compatStatus` / `verifiedRangeLabel` 优先用快照值；`RealPluginsPage` 已走 `api.listPlatformManifests()` 自动跟随。`features` 的 `planned` 变化随之展示。
- `platform_overrides` 既有语义不变（本地手改只合 compat，最高优先级，便于排障）。

### 10.6 安全模型与校验清单

1. **传输**：仅 HTTPS；默认源 = GitHub Release `latest/download/catalog.json`；host 白名单 `github.com` / `objects.githubusercontent.com` / `release-assets.githubusercontent.com` / `raw.githubusercontent.com`（重定向逐跳校验，禁 userinfo、禁 IP 直连、禁非 443）；连接 10s / 总 20s 超时；重定向 ≤ 3；`catalog.json` ≤ 2 MB；`catalog.json.sig` ≤ 1 KB。自定义 `catalogUrl` 只在 policy 中允许白名单 host（DP-PC8）；dev profile 可额外允许 `http://127.0.0.1`（仅测试，不进生产配置）。
2. **目录验签（fail-closed）**：`catalog.json.sig` 缺失 / `alg≠ed25519` / `keyId` 未命中 / key `revoked` 或过期 → 拒绝（`CATALOG_SIGNATURE_INVALID`）；不允许 TOFU / 首次信任。
3. **防回放 / 降级**：`sequence` 必须 ≥ 本机 `catalog.meta.json.sequence`；`sourceTag` 不早于上次；单包 `version` 必须 > 已装版本（仅显式 `rollback` / `pin` 例外）；旧目录缓存不能覆盖新缓存。
4. **包完整性**：`archive.size` / `archive.sha256` 双校验（先校验大小防超量下载，再校验哈希）；`manifest.json` 字节与 `manifestSha256` 一致。
5. **声明式强制**：`runtime` 仅 `declarative`；zip 扩展名白名单 + §10.3 全部解压约束；出现可执行文件 / 脚本类型 → `DECLARATIVE_ONLY` 拒绝。
6. **Manifest 校验**：Rust `plugin_host::validate` / `plugins.rs` 既有解析校验 + catalog 规则；与社区 `validate.mjs` 共用 `tests/fixtures` 正负例做跨语言对拍（§10.10 最后一行），防两套规则漂移。
7. **平台 overlay 校验**：身份冻结字段深度相等 + 白名单字段合法 + `features` 的 `ready` 集合与 bundled 完全一致（§10.5.2）。
8. **兼容闸**：`minApp ≤ hostVersion`、`apiVersion == 1`、`schemaVersion` 受支持、`channel == "stable"`（H1）；不满足只展示状态，不提供安装。已装插件若宿主降级后不满足 `minApp` → 不生效并提示升级宿主（不静默运行）。
9. **权限扩张闸**：更新前对比已装 manifest / 目录条目的 `permissions`、`endpoints`、`risk`（集合超集或风险升高）。扩张 ⇒ **禁止自动更新**；手动更新必须弹窗展示 diff 并确认；确认前旧版保持生效。自动更新仅允许「无扩张 + level=official + channel=stable + 已安装 + 未固定 + 未下架」。
10. **保留 id**：新社区插件不得占用 `host-contract.reservedIds`；`slot=platform` 的 `id` 必须属于 6 平台；bundled 同 id 仅允许 `level=official` 覆盖（`community` 级同 id 拒绝）。
11. **启发式防呆**：`enabled=true` 的新装包不自动生效（LoadGate 仍要求 `enabled` + `trusted`）；`withdrawn=true` 不提供安装 / 更新（已装见 §10.9）。
12. **审计**（`plugin_audit.jsonl` 追加，不记响应体 / 凭据 / URL 查询串）：`catalog_fetch`（ok / err / etag_hit）、`catalog_rejected`（reason）、`install`、`update`、`rollback`、`uninstall`、`pin`、`permission_escalation`、`overlay_rejected`；字段：`ts` / `event` / `id` / `slot` / `version` / `sha256`（截断 16 位）/ `keyId` / `reason`。
13. **密钥**（DP-PC5）：ed25519；私钥不进仓库（离线保管或 GitHub 受保护 environment secret）；`sign-catalog.mjs --key-file` 支持离线签发；轮换按 §10.3；`signing-keys.json` 变更必须随宿主发版（新增 key 先发宿主，再启用签发）。
14. **失败安全**：任何校验失败 → 不落盘、不动旧版、清理暂存、写一条拒绝审计、返回稳定错误码（`CATALOG_UNREACHABLE` / `CATALOG_SIGNATURE_INVALID` / `CATALOG_SCHEMA_INVALID` / `CATALOG_STALE_SEQUENCE` / `ARCHIVE_HASH_MISMATCH` / `ARCHIVE_TOO_LARGE` / `ARCHIVE_UNSAFE_ENTRY` / `DECLARATIVE_ONLY` / `MANIFEST_INVALID` / `OVERLAY_FIELD_FROZEN` / `MIN_APP_TOO_OLD` / `API_MISMATCH` / `VERSION_NOT_NEWER` / `PERMISSION_ESCALATION` / `PLUGIN_DIR_CONFLICT` / `PLUGIN_PINNED` / `BUSY` / `OFFLINE`）。

### 10.7 更新策略与 UI 交互

| 策略字段（`plugin_installs.json.policy`） | 默认 | 可选 | 说明 |
|:--|:--|:--|:--|
| `channel` | `stable` | `stable`（H1 仅此） | `beta` 预留 |
| `checkOnStartup` | **`false`** | `true` | 遵守红线「新增自动开关默认关」；开启后启动延迟 30s 且距上次 ≥24h 才检查，**仅提示不安装** |
| `autoUpdate` | **`false`** | `true` | 仅 official + stable + 无权限扩张 + 已安装 + 未固定 + 未下架；社区级包一律手动 |
| `catalogUrl` | 内置 GitHub Release `latest/download/catalog.json` | 仅白名单 https host（高级） | DP-PC8；不提供「任意 URL」 |

**UI：扩展页新增第三 tab「插件社区」**（Agent 插件 | 功能插件 | 插件社区）

- 顶栏：上次检查时间、检查更新按钮、设置入口（policies 三个开关）、离线 / stale 标记（显示缓存时间）。
- 列表列：id / 展示名 / `slot` 徽标（平台声明 / 插件）/ `level` / 已装版本 / 最新版本 / 状态（最新 / 可更新 / 未安装 / 需升级宿主 / 已下架 / 已固定 / 有权限扩张）/ 一行操作。
- 详情 / 确认弹窗：版本与 changelog 链接、风险等级与 `riskNote`、`officialAlternative`、**权限与端点 diff（新增项高亮）**、签名 `keyId`、sha256 前 12 位、`level`；按钮「安装 / 更新 / 取消」+ 勾选「我信任此插件」（默认不勾）。
- 操作按钮：安装 / 更新 / 回滚 / 卸载 / 固定版本 / 取消固定；自动更新开关关闭时提示「仅提示，不自动安装」。
- 成功后：toast + 刷新 `list_plugins` + 触发 `v4:refresh-badges`；扩展页其他 tab、概览页兼容区间即时更新（无需重启）。
- 文案：统一叫「插件社区 / 插件更新」，**不叫「插件市场」**（`VOCABULARY.md`）。

### 10.8 命令面（双通道 + 契约）

| 命令 | 入参 | 返回（摘要） | 说明 |
|:--|:--|:--|:--|
| `get_plugin_community_state` | — | `{ policy, lastCheckedAt, catalog: { sequence, sourceTag, fetchedAt, stale, error }, installs, installed, updatesAvailable }` | 首屏读取，纯读盘 + 缓存目录，不联网 |
| `check_plugin_updates` | `{ force?: boolean }` | `{ checkedAt, available: [...], error?: code }` | 联网拉目录 + 验签 + 兼容过滤；`force=false` 时遵循 24h 节流 / ETag；失败不抛（返回 `error` + 旧目录） |
| `install_plugin_package` | `{ id, version, trust?: boolean }` | `{ ok, install: {...} }` | 必须已由 `check_plugin_updates` 缓存目录；未安装才可调；`trust=true` 对应弹窗勾选 |
| `update_plugin_package` | `{ id, allowEscalation?: boolean }` | `{ ok, install: {...} }` | `allowEscalation=true` 仅表示用户已在弹窗确认权限扩张；未确认且扩张 → `PERMISSION_ESCALATION` |
| `rollback_plugin_package` | `{ id }` | `{ ok, version }` | 恢复备份并 `pinned=true`；无备份 → 报错 |
| `uninstall_plugin_package` | `{ id }` | `{ ok }` | 删安装目录 + 记录；回落 bundled |
| `set_plugin_pinned_version` | `{ id, version?: string \| null }` | `{ ok, pinned }` | `null` 取消固定 |
| `set_plugin_community_settings` | `{ policy: { channel?, checkOnStartup?, autoUpdate?, catalogUrl? } }` | `{ ok, policy }` | 校验 `catalogUrl` 白名单；写 `plugin_installs.json` |

- 双通道：Tauri command（`src-tauri/src/commands/plugin_community.rs`）+ HTTP server（`crates/buddy-switch-server/src/api/plugin_community.rs`），命名、字段、错误码一致；`scripts/check-api-contract.cjs` 登记 8 个方法；demo `src/lib/demo/plugins-store.ts` 提供离线 mock。
- 既有命令 `list_plugins` 响应追加字段（§10.5.1），旧字段不改；`set_plugin_enabled` / `set_plugin_order` 不变。

### 10.9 失败、离线、回滚、固定版本、下架

| 场景 | 行为 |
|:--|:--|
| 无网络 / 超时 | 用 `plugin_community/catalog.json`（没有则用快照里的 vendor 副本）；`stale=true`；已装插件照常工作；安装 / 更新返回 `CATALOG_UNREACHABLE` / 下载失败，不阻塞 UI |
| 验签 / 哈希失败 | 拒绝，不落盘，不动旧版，审计 `catalog_rejected` / `failed`；UI 展示 `keyId` / 期望与实际 sha 前 12 位 |
| 崩溃 / 断电 | 启动清理 `staging/` 与过期 `update.lock`；按 `plugin_installs.json` 与磁盘核对：不一致标 `broken`，提供回滚 / 重装 |
| 回滚 | 备份目录与当前互换 + `pinned=true`；无备份则报错并建议卸载 / 重装 |
| 固定版本 | `pinned=true` 跳过自动与「全部更新」；手动单包更新照常，成功后 `pinned=false`；`set_plugin_pinned_version(id, null)` 取消 |
| 下架 `withdrawn` | 不再提供安装 / 自动更新；已装条目保留并显示「已下架」+ 原因；用户可卸载；**不自动卸载**（避免误删用户信任的包） |
| 宿主升级 / 降级 | `minApp` 不满足：目录标「需升级宿主」，已装插件不生效（`LoadGate` 之外补 `minApp` 闸）+ 提示升级 |
| 目录过期 | `catalog.generatedAt` 超过 30 天仅 UI 提示「目录较旧」，不拒绝（离线可用优先） |

### 10.10 测试矩阵（H1 必测）

| 类别 | 用例 | 期望 |
|:--|:--|:--|
| 签名 | 改 `catalog.json` 一字节 / 缺失 sig / `keyId` 未知 / key 过期 / key revoked | `CATALOG_SIGNATURE_INVALID` 拒绝 |
| 完整性 | `archive.sha256` 错 / `archive.size` 超 / `manifestSha256` 不符 | `ARCHIVE_HASH_MISMATCH` / `MANIFEST_INVALID` 拒绝 |
| 解压安全 | `../evil`、绝对路径、符号链接、重复条目、zip bomb（>100:1）、可执行文件（`.js` / `.exe`）、>200 文件、>5 MB | `ARCHIVE_UNSAFE_ENTRY` / `DECLARATIVE_ONLY` / `ARCHIVE_TOO_LARGE` 拒绝 |
| 兼容 | `minApp` 高于宿主 / `apiVersion: 2` / `schemaVersion: 99` / `runtime: "sidecar"` | 不提供安装 / `MIN_APP_TOO_OLD` / `API_MISMATCH` |
| 平台 overlay | 改 `scopes` / `capabilities` / `gateway` / `id` → 拒；只改 `compat` / `processNames` / `paths` / `displayName` / `planned` → 生效；新增 `ready` / 删 `ready` → 拒 | `OVERLAY_FIELD_FROZEN`；生效路径 `platform_compat_status` 立即返回新值 |
| 权限扩张 | 新版本新增 endpoint / 新权限 / 风险升档 | 自动更新跳过；手动需确认（`PERMISSION_ESCALATION`）；确认后旧版被替换 |
| 降级 / 回放 | 目录 `sequence` 更小 / 单包 `version` 更低 / 重放旧 catalog | `CATALOG_STALE_SEQUENCE` / `VERSION_NOT_NEWER` 拒绝（显式 rollback 除外） |
| 冲突 | 手动 external 同 id 已存在 / 托管目录被手改 sha 不符 | `PLUGIN_DIR_CONFLICT` / 标 `broken`，不覆盖手动文件 |
| 离线 / 超时 | 断网、连接超时、DNS 失败 | 旧目录 + 已装插件可用；不阻塞；错误可行动 |
| 回滚 / 卸载 / 固定 | rollback 恢复上版并 pin；uninstall 回落 bundled；pin 跳过自动更新 | 磁盘 / `plugin_installs.json` / 审计一致 |
| 并发 | 同时两次安装 / 检查 | 单飞：第二次 `BUSY`；锁过期 10min 可回收 |
| 崩溃恢复 | staging / 替换 / 写 installs 各阶段中断 | 启动后要么旧版要么新版，无半成品；可回滚 |
| 审计 | 每操作一条；检查日志无凭据 / 响应体 | 事件齐全、字段合规 |
| 跨语言对拍 | 社区 `validate.mjs` 与宿主 Rust 校验跑同一套 `tests/fixtures` 正负例 | 结论逐条一致 |

---

## 11. 风险与缓解

| 风险 | 表现 | 缓解 |
|:--|:--|:--|
| 双真源回潮 | 有人直接改宿主 `platforms/**` / `plugins/**` | 文件头标注（README + docs）；`check:plugins-sync` 门禁；PR 模板提示；CODEOWNERS |
| 规则三写漂移 | schema / `BUILTIN_SHADOW_IDS` / `BUNDLED_PLUGIN_IDS` 在 Rust、JS、社区各一份 | `host-contract.json` 单向发布 + 双向对拍；社区校验器随快照 vendored；共享 `tests/fixtures` 跨语言对拍（§5.5） |
| 社区发布把宿主构建搞崩 | 新 tag 触发 bump PR 失败 | bump 必跑完整 `npm run build` + Rust 测试；不自动合并；回滚 = revert lock commit |
| 用户以为「拆出去就能热更一切」 | 改了前端 UI / 适配器却没生效 | §10.1 写死「声明能热更，代码不能」；UI 文案区分「声明更新」；release notes 说明 |
| 热更新把宿主推上网络面 | 目录 / 包被篡改、供应链攻击 | 目录 detached 验签（fail-closed，无 TOFU）+ 包 sha256 + host 白名单 + 大小 / 解压限制 + 默认关闭自动检查 + 攻击负例测试（§10.10） |
| 签名私钥泄漏 | 攻击者可伪造目录 | 私钥离线 / 受保护 environment；key 轮换（先发公钥再启用）+ `revoked` 随宿主发版；审计记录 `keyId` |
| overlay 破坏不变量 | 热更清单改了 scopes / capabilities / gateway | 冻结字段深度相等 + 白名单 + features `ready` 集合冻结 + 运行期校验失败回落 bundled + 审计 `overlay_rejected` |
| 权限悄悄扩大 | 更新版本加了新端点 / 权限 | 权限扩张闸：自动更新跳过；手动弹窗 diff + 确认；确认前旧版生效 |
| 磁盘半写 / Windows 文件锁 | 安装中途失败 / 杀软占用 | staging 同卷 rename + 备份交换 + 失败反向还原 + 启动自愈 + 单飞锁 |
| 两套校验规则不一致 | JS 通过、Rust 拒绝或反之 | 同一套 `tests/fixtures` 两边跑；Rust 只复用宿主既有校验 + 明确规则表（§5.5） |
| 热更后 UI 不刷新 | 用户看到旧区间 / 旧列表 | 统一更新事件（`v4:refresh-badges` + 数据刷新）；`OverviewPage` 改走 effective；`list_plugins` 每次读盘 |
| 自动更新与固定版本冲突 | pin 了还被升级 | pin 优先；自动更新与「全部更新」都跳过 pinned；手动单包更新成功才清除 pin |
| 许可不兼容 | 宿主以 PolyForm NC 再分发社区包 | DP-PC1 明确社区许可与贡献者授权（DCO / CLA），确保可再分发 |
| 合规下架滞后 | 风险包已随宿主发版或已装 | 下架流程 + `withdrawn` 目录标记 + 宿主 UI 标记 + 紧急手工移除快照条目；`riskNote` / `officialAlternative` 强制 |
| 范围膨胀 | 把前端 UI / Rust 适配器一起搬，工期失控 | §3.1 不迁清单与 H2 / H3 立项门槛（先 SDK / API 边界，后搬） |

---

## 12. 验收标准（总 DoD）

1. 插件社区仓库可独立完成：clone → 改 manifest → `node tools/validate.mjs` → PR CI → tag release（snapshot.zip + catalog.json + catalog.json.sig + 单包 zip + SHA256SUMS）。
2. 宿主：`platforms/`、`plugins/` 与社区 tag 快照逐字节一致；`plugins.lock.json` 记录 source / tag / commit / snapshotSha256 / 逐包 sha256；`npm run check:plugins-sync` 在 `npm run build` 中执行且离线可跑。
3. 宿主 `npm run build`（含 `check:platforms`、`test:unit`、`vite build`）与 Rust 测试全绿，行为 0 变化；`cargo test` 中 `platform_manifest` / `product` / `plugins` 相关既有测试不改即过。
4. 社区 CI 负例全部拒绝：坏 JSON、缺必填、未知字段、id 冲突、占用 `reservedIds`、凭据键名、v2 缺 `runtime/apiVersion/version/compat`、中间件缺 `order/onError/timeoutMs`、隐私类 `onError!=reject`。
5. 端到端演练：一个插件变更走完「社区 PR → tag → 宿主 bump → build 过 → revert 还原」，耗时可在 1 小时内由一人完成。
6. 文档：`docs/README.md` 索引、`docs/specs/PLATFORM-PLUGIN-MANIFEST.md`、`docs/guides/plugins.md`、`plugins/README.md`、`docs/guides/DEVELOPMENT.md` 与社区 README 全部指向新真源。
7. 基线未放开任何既有红线：脚本 / sidecar 执行面仍关闭；外部插件默认 disabled + untrusted；`plugin_state.json` / `plugin_audit.jsonl` / `platform_overrides` 语义不变。
8. **热更新发布侧**：社区 release 产出 `catalog.json`（schema v2）+ `catalog.json.sig` + `<id>-<version>.zip`；`verify-catalog.mjs` 能验过正规产物并拒绝被篡改的目录 / 包 / manifest。
9. **热更新主链路**：policy 默认值下可手动「检查更新 → 安装 / 更新 → 回滚 / 卸载 / 固定版本」；断网时使用缓存 / 快照目录，不阻塞 UI。
10. **平台 overlay 生效**：安装只改 `compat` 的 overlay 后，`platform_compat_status`、`list_platform_manifests` 与概览页兼容区间**不重启**即变；改冻结字段 / 新增 `ready` 的 overlay 安装期即被拒（`OVERLAY_FIELD_FROZEN`）；卸载 / 回滚回落 bundled。
11. **权限扩张闸**：权限 / 端点扩张的更新在 `autoUpdate=true` 下也不会自动安装；手动更新必须弹窗确认；未确认时旧版保持生效。
12. **信任不变**：安装 ≠ 启用 ≠ 信任；未启用 / 未信任的已装插件不生效（`LoadGate` 拦截）；自动更新从不自动启用 / 信任；新自动开关默认关。
13. **攻击负例全过**：§10.10 全表通过（签名、完整性、解压安全、兼容、overlay、权限扩张、降级回放、冲突、离线、并发、崩溃、审计、跨语言对拍）。
14. **工具面齐全**：8 个命令双通道 + `check:api-contract` 通过 + demo 可全链路点击；UI 文案不含「插件市场」；权限 diff 与 `keyId` / sha 前 12 位可见。
15. **文档**：社区 `docs/HOT-UPDATE.md` 写明发布 / 签名 / 密钥轮换 / 下架 runbook；宿主 `PLATFORM-PLUGIN-MANIFEST.md` 更新「声明式热更新与 overlay 白名单」节；`docs/guides/plugins.md` 说明作者如何发布热更包。

---

## 13. 待拍板（DP-PC1～DP-PC10）

| 编号 | 问题 | 推荐选项 | 影响 |
|:--|:--|:--|:--|
| **DP-PC1** | 插件社区仓库归属 / 名称 / 可见性 / 许可 | `NextAgentX/workbuddy-switch-plugins`，公开；许可与宿主一致（PolyForm Noncommercial 1.0.0）或更宽松的 MIT / Apache-2.0 + DCO（须确保宿主可再分发快照与内置声明） | 决定仓库创建与贡献流程；许可写错后续难改 |
| **DP-PC2** | 迁移范围：只迁纯声明 vs 连前端 UI / Rust 一起 | **只迁 L0 纯声明**；H2 前端 SDK / H3 Rust 适配器另立项 | 决定工期 9.5–15.5 人日 vs 数十人日 |
| **DP-PC3** | 宿主消费基线方式 | **锁定快照 + `plugins.lock.json`**（不用 submodule / npm） | 决定脚本、门禁与贡献者体验 |
| **DP-PC4** | **热更新边界**（修改「不做远程清单下载」） | **确认做 H1 声明式热更新**：签名目录 + 声明式包 + 平台 overlay 白名单；不做开放市场、代码插件、自动启用 / 信任 | 修改既有 spec 边界；H1 工期 6.5–10 人日 |
| **DP-PC5** | **签名算法与密钥托管** | ed25519 detached 签 `catalog.json` 原始字节；私钥离线或 GitHub 受保护 environment secret；`keyId` 轮换（新公钥随宿主发一版后再启用）；宿主内置 `signing-keys.json` | H1a 前必须定；泄漏 / 轮换 runbook 依赖它 |
| **DP-PC6** | **热更新默认策略** | `checkOnStartup=false`、`autoUpdate=false`（遵守「新自动开关默认关」）；自动更新仅 `official` + `stable` + 无权限扩张 + 未固定 + 未下架；社区包一律手动；永不自动启用 / 信任 | 决定默认体验与红线合规；用户可 opt-in |
| **DP-PC7** | **平台 overlay 可热更字段白名单** | `compat`（全部）、`processNames`、`paths`、`displayName`、`features` 仅 `planned`；身份 / 作用域 / 能力 / 凭据 / 网关 / `ready` 特性冻结 | 决定平台声明能热更多少；保守 = 只 `compat` |
| **DP-PC8** | **默认目录源与网络白名单** | 默认 GitHub Release `latest/download/catalog.json`；host 白名单四个 GitHub 域名；`catalogUrl` 仅高级项且只允许白名单 https host；dev profile 允许 `127.0.0.1` | 决定联网面与自建镜像能力 |
| **DP-PC9** | **契约与版本模型**：`host-contract` 方向、平台 manifest 加可选 `version`、`bundled_plugin_manifests()` 改读 `plugins/index.json`、是否归一 `packages/<id>` 布局 | 宿主生成 contract → 社区 pin → 快照回传对拍；加可选 `version`；bundled 索引化；布局暂不归一 | 决定新增内置插件是否还要改 Rust 与三处 id 镜像能否收敛 |
| **DP-PC10** | **治理**：谁审社区 PR、何时开放外部 PR、发布节奏 | P1–P2 先核心维护者内部跑通；P2 起开放 `experimental` / `community` PR；周更 tag；H1 发布前跑 `verify-catalog` + 双人复核签名发布 | 影响 CONTRIBUTING / CODEOWNERS 与 SLA |

---

## 附录 A · P1 迁移文件清单

| 现位置（宿主） | 目标 | 动作 |
|:--|:--|:--|
| `platforms/schema.json` | 社区 `platforms/schema.json` | 迁出（宿主快照保留同名副本） |
| `platforms/manifest.v2.schema.json` | 社区 `platforms/manifest.v2.schema.json` | 迁出 |
| `platforms/{workbuddy,trae,qoder,doubao,loomy,raccoon}/manifest.json` | 社区同路径 | 迁出 |
| `plugins/minimax-code/manifest.json` | 社区同路径 | 迁出 |
| `plugins/README.md` | 社区 `plugins/README.md` | 改写为社区索引；宿主版本标注 vendored |
| `scripts/check-platforms.cjs` 纯声明部分 | 社区 `tools/validate.mjs` + `tests/fixtures/` | 抽出 |
| `scripts/check-platforms.cjs` 宿主对拍部分 | 宿主原文件（瘦身） | 保留 |
| `docs/guides/plugins.md` | 社区 `docs/AUTHORING.md`；宿主留短指针 | 拆分改写 |
| `docs/specs/PLATFORM-PLUGIN-MANIFEST.md` | 宿主保留 + 补真源说明 | 更新 |
| —（新建） | 社区 `tools/{build-catalog,pack,sign-catalog,verify-catalog}.mjs`、`catalog/`、`contracts/{host-contract,signing-keys}.json`、`docs/HOT-UPDATE.md`、`.github/**`、`CONTRIBUTING.md`、`CODEOWNERS`、`SECURITY.md`、`LICENSE` | 新建 |
| —（新建） | 宿主 `plugins.lock.json`、`scripts/sync-plugins.mjs`、`vendor/plugin-community/**`、`package.json` 的 `check:plugins-sync` | 新建 |

## 附录 B · H1 热更新新增文件清单

| 侧 | 路径 | 说明 |
|:--|:--|:--|
| 社区 | `tools/pack.mjs` / `build-catalog.mjs` / `sign-catalog.mjs` / `verify-catalog.mjs` | 打包（受限 zip）、目录（schema v2）、ed25519 签名、自检 |
| 社区 | `contracts/signing-keys.json`、`docs/HOT-UPDATE.md` | 公钥与发布 / 轮换 runbook |
| 社区 | `.github/workflows/release.yml` 扩展 | 产出 `catalog.json` + `.sig` + 单包 zip |
| 宿主 core | `modules/plugin_community/{mod,catalog,verify,policy,store,install}.rs` | 目录拉取 / 验签 / 安装事务 / policy / 台账 |
| 宿主 core | `modules/platform_manifest.rs`（+ effective_manifest / overlay 白名单） | 平台 overlay 生效面 |
| 宿主 core | `modules/plugins.rs`（托管覆盖 / 冲突 / list_plugins 字段） | 插件清单生效面 |
| 宿主命令 | `src-tauri/src/commands/plugin_community.rs`、`crates/buddy-switch-server/src/api/plugin_community.rs` | 8 个命令双通道 |
| 宿主前端 | `src/lib/api/plugin-community.ts`、`src/lib/types/plugin-community.ts`、`src/v4/features/plugins/PluginsCommunityTab.tsx`、`PluginsPage.tsx`（第三 tab）、`src/lib/platforms/compat.ts` + `OverviewPage.tsx` | 插件社区 tab、更新确认弹窗、effective 兼容区间 |
| 宿主测试 | `scripts/check-api-contract.cjs`、`src/lib/demo/plugins-store.ts`、`crates/.../plugin_community/tests` | 契约、demo、Rust 单测 / 攻击负例 |
| 宿主依赖 | `Cargo.toml` 增 `ed25519-dalek = "2"`（仅验签） | 其余复用 `sha2` / `base64` / `reqwest` / `zip` |

## 附录 C · 依据与参考

- `docs/specs/PLATFORM-PLUGIN-MANIFEST.md`（§2 目录与冻结接口、§5 安全模型、§5.3 E5 边界、§6.1 平台功能插件、§9.4 两套 schema 现状）
- `docs/specs/NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md`（§1.4 三轴边界、§2.3 运行形态、§2.4 清单 v2、§2.5 加载裁决与状态、§2.6 内置影子清单）
- `docs/guides/plugins.md`、`plugins/README.md`
- 代码证据：`product.rs:424-426`、`platform_manifest.rs:281-339`（`load_manifest_with_override` / `manifest_with_override` / `compat_status_for`）、`platform_manifest.rs:190-200`（`platform_overrides` 路径）、`plugins.rs:818-894`（`bundled_plugin_manifests` / 扫描）、`plugin_host/{load_gate,state,registry,builtin}.rs`、`src/lib/platforms/{registry,compat,feature-plugin}.ts`（`compat.ts` 仅 `OverviewPage.tsx` 两处调用）、`src/plugins/platforms/**`、`src/v4/features/plugins/**`、`scripts/check-platforms.cjs`
- 既有依赖：`crates/buddy-switch-core/Cargo.toml` 已有 `reqwest`（rustls）、`sha2`、`base64`、`zip`、`flate2`（Skills 安装）；H1 仅新增 `ed25519-dalek`
- 同类先例：`docs/history/reference-magpie-2026-12-17.md`（G14 community plugins 与 `antigravity` 下架）、`docs/history/trae-plugin-audit-2026-12-07.md`