# cc-switch 与本仓（workbuddy-switch）全量源码级功能与架构审计报告

> 状态：只读历史（不再更新）—— 针对 cc-switch `c4c6674d53fcbe511d9880bd089f2ee062ab169a`（v4.0.65）与审计日（2026-12-29）本仓工作树的已完结一次性源码审计快照；文中会话沙箱绝对路径为审计时存档位置，其结论与全量对账已被 `docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md` 吸收；后续代码演进请另起新基线审计。  
> **生成日期**：2026-12-29（Asia/Shanghai, UTC+8）  
> **基线锁定**：cc-switch 主基线 = `main` commit `c4c6674d53fcbe511d9880bd089f2ee062ab169a`（v4.0.65，`2026-12-29T08:04:32Z`）；旧对照基线 = `reference/cc-switch-main`（v4.0.63，`8bd49eb`）；本仓 = 分支 `next_version` HEAD `6e7c25c5` 当前工作树（含并行会话未提交改动，🔵 单独标注）。  
> **口径声明**：本报告只审计 cc-switch 与本仓（不审计 Magpie 本体，Magpie 侧审计见同目录 `docs/history/magpie-audit-1161d7fa-2026-12-29.md`）。  
> **合并与复核说明**：由 OrganizerAgent（6 个只读子审计代理撰写分片报告）与 MainAgent 交叉核验并落盘：6 份分片表格经统一 9 列 schema 与状态规则归一为 **18 张主表（412 条）+ 17 条 NX 非计数附表**；§1–§3 由 Organizer 的数据采集/渲染脚本在修正第 279 行一处 `lib.rs:` 正则空指针后完整执行生成；`check-api-contract.cjs` 与 `check-capabilities.cjs` 均于 2026-12-29 在当前工作树真实只读执行。  
> **五态定义**：✅已融合可用（主线已提交且链路闭环）/ 🟡部分移植（主体在但有明确差集）/ 🔵在途未提交（核心实现位于工作树未跟踪或已修改未提交文件，附具体文件名）/ ❌未移植 / ♻️本仓有等价或更强替代（列出本仓实现与外部兼容薄层建议）。

## 目录
- [§1 基线、体量、存储与协议总体架构](#1-基线体量存储与协议总体架构)
- [§2 客户端接入矩阵（含主表 T01）](#2-客户端接入矩阵)
- [§3 命令层全景（409 条逐条清单）、门禁与深链协议](#3-命令层全景门禁与深链协议)
- [§4 分域全量对账主表 T02–T18](#4-分域功能与架构全量对账主表t02t18t01-见-23)
- [§5 既有移植文档声明与代码逐条对账](#5-既有移植文档声明与代码逐条对账)
- [§6 未闭合清单汇总与理由索引](#6-未闭合清单汇总与明确不移植理由索引)
- [§7 精确统计、三档人日与 Top 未融合缺口](#7-精确统计三档人日与-top-未融合缺口)
- [§8 许可证与开源合规](#8-许可证与开源合规cc-switch-侧核验)
- [附录 A：跨域专项参考表 A1–A6（非计数）](#附录-a跨域专项参考表非计数避免与-18-主表-412-条重复计数)
- [附录 B：NX 非计数附表（17 条）](#nx-非计数附表)

---

## §1 基线、体量、存储与协议总体架构

### 1.1 三个代码基线与读取口径

| 基线 | 绝对路径 | 版本 | Git / 快照性质 | 关键锚点 |
|---|---|---|---|---|
| **NEW 主基线**（cc-switch 最新快照） | `C:\Users\Jackey\AppData\Local\Doubao\User Data\Default\.doubao\agent_mode\workspace\.sessions\38412532716016421\agents\m_0cLyf5Gptlm\analysis\upstream\cc-switch-c4c6674d` | v4.0.65 | 独立 checkout，commit `c4c6674d53fcbe511d9880bd089f2ee062ab169a`（`2026-12-29T08:04:32Z`） | `SCHEMA_VERSION = 32`（`src-tauri/src/database/schema.rs`（`create_tables_on_conn` `:55`，常量定义处 `:46`））；`AppType` 20 变体；409 条 Tauri 命令 |
| **OLD 旧对照基线** | `D:\_03_WorkBuddy\workbuddy-switch\reference\cc-switch-main` | v4.0.63 | **仓内参考快照目录，无独立 `.git`**（在该目录跑 `git rev-parse HEAD` 会解析到外层本仓 HEAD `6e7c25c5`，切勿误当作 cc-switch 提交号） | `use super::{lock_conn, Database, SCHEMA_VERSION};`（`schema.rs:5`）；388 条有效 Tauri 命令（`lib.rs:1658-2088`） |
| **REPO 本仓当前工作树** | `D:\_03_WorkBuddy\workbuddy-switch` | `package.json` / workspace 版本随 16 载体版本戳 | 分支 `next_version`，HEAD `6e7c25c5`，`origin = https://github.com/NextAgentX/qoder-trae-workbuddy-switch.git`；含大量已跟踪未提交修改（` M`）与 **47 个未跟踪源码文件（`??`）** | Tauri 命令实测 **529**（`src-tauri/src/lib.rs` `generate_handler!`）；存储以 `~/.buddy-switch` JSON 真源为主，SQLCipher 仅用于 Trae vault 验证/导出 |

> **命名口径**：本报告所有上游证据路径均展开为相对 NEW 根目录的真实仓库路径（如 `src-tauri/src/services/mcp.rs`），不存在 `up/` 简写；文中「本仓」一律指 `D:\_03_WorkBuddy\workbuddy-switch`，「上游 / cc-switch」指 NEW 快照。引用历史文档原文时如出现当时口径数字，均保留原文并紧跟当前实测值。

### 1.2 代码体量与「内联 `#[cfg(test)]` 剥离」真实生产代码测算

**测算方法（NEW 与 OLD 完全同一算法，构建脚本内确定性执行）**：统计 `src-tauri/src/**/*.rs` 全部物理行；先剔除纯测试路径文件（路径含 `tests/` 目录，或文件名为 `tests.rs` / `test_support.rs` / `test_*.rs` / `*_test.rs`），再对每个保留文件用带字符串/注释/字符字面量识别的花括号配对扫描器剥离 `#[cfg(test)] mod ... { ... }` 模块，剩余部分计为**真实生产代码物理行与非空行**。这是关键：只按文件名排除测试文件会严重虚高 Rust 代码体量，因为上游大量单元测试内嵌在业务模块底部。

| 统计口径 | NEW v4.0.65 实测 | OLD v4.0.63 实测 | NEW − OLD 增量 | 说明 |
|---|---|---|---|---|
| Rust `src-tauri/src` 全部 `.rs` | 538 文件 / 526,384 行 | 514 文件 / 497,771 行 | +24 文件 / +28,613 行 | 含纯测试文件与内联测试 |
| 剔除纯测试路径文件后（未剥内联测试） | 495 文件 / 435,208 行 | 474 文件 / 410,630 行 | +21 文件 | NEW 其中 396 个文件含 `#[cfg(test)]` 内联测试模块 |
| **剥离 `#[cfg(test)]` 模块后真实生产 Rust** | **495 文件 / 281,742 物理行 / 260,670 非空行** | **474 文件 / 266,244 物理行 / 246,217 非空行** | **+21 文件 / +15,498 物理行（+5.8%）** | 不剥内联测试会虚高 153,466 行（+54.5%） |
| Rust 测试规模 | `src-tauri/tests` 集成测试 **32 个 `.rs` / 16,163 行**；纯测试路径文件 91,176 行 | `src-tauri/tests` **30 个 `.rs` / 15,707 行** | 集成文件 +2 | `src-tauri/src` 内 `#[test]` 属性 **5,585** 个、`#[tokio::test...]` **1,019** 个（二者有重叠计数属性名差异，另顶层 `tests/` 见下） |
| 前端 `src`（非测试、排除 locales JSON） | 602 文件 / 204,728 物理行（其中 `.ts/.tsx` 非空行 194,203） | 587 文件 / 198,348 物理行 | +15 文件 / +6,380 行 | 前端测试文件（`.test.` / `.spec.`）23 文件 / 4,036 行 |
| 顶层 `tests/` 目录全部文件 | 427 文件 / 128,758 行 | 417 文件 / 123,880 行 | +10 文件 | 上游 Vitest + 配置门禁测试（`tests/config/*.test.ts`） |
| i18n 语种与键级 parity | **8 个 locale JSON**，各 **4772 个叶子 key**（全部相等） | 8 个 locale JSON | — | 语种：`de`, `en`, `ja`, `ko`, `ru`, `tr`, `zh`, `zh-TW`；本仓自研字典仅中/英 2 语、无键级 parity 门禁（CC-SYS-08/09、CC-ENG-11） |

NEW 真实生产 Rust 按顶层子目录分布（剥离 `#[cfg(test)]` 后）：

| `src-tauri/src` 子目录 | 生产 `.rs` 文件数 | 生产物理行 | 生产非空行 | 占生产物理行比 |
|---|---|---|---|---|
| services | 148 | 86,915 | 80,369 | 30.8% |
| proxy | 111 | 64,312 | 59,360 | 22.8% |
| (根目录散文件) | 67 | 48,013 | 44,365 | 17.0% |
| commands | 61 | 30,628 | 28,543 | 10.9% |
| session_manager | 33 | 20,105 | 18,661 | 7.1% |
| database | 19 | 10,762 | 10,001 | 3.8% |
| mcp | 21 | 5,528 | 5,077 | 2.0% |
| mode | 7 | 4,887 | 4,590 | 1.7% |
| deeplink | 10 | 4,588 | 4,215 | 1.6% |
| live | 14 | 4,465 | 4,090 | 1.6% |
| pi_config | 1 | 534 | 484 | 0.2% |
| tray_panel | 1 | 510 | 478 | 0.2% |
| grok_desktop_usage | 1 | 254 | 225 | 0.1% |
| copilot_vscode | 1 | 241 | 212 | 0.1% |

### 1.3 顶层工程、构建裁剪与 CI 供应链对比

| 工程项 | 上游 cc-switch NEW v4.0.65 | 本仓 workbuddy-switch 当前工作树 | 关联主表 |
|---|---|---|---|
| Rust release profile | `src-tauri/Cargo.toml:173 [profile.release]`：`codegen-units = 16`(:176)、`lto = "thin"`(:177)、`opt-level = "s"`(:178)、`panic = "unwind"`(:180)、`strip = "symbols"`(:181)；`[profile.release.package.cc-switch]` `opt-level = "z"`(:186-187) | 根 `Cargo.toml` 与 `src-tauri/Cargo.toml` 均无 `[profile.release]` 段定制 | CC-ENG-13 🟡 |
| Tauri 未用命令裁剪 | `src-tauri/tauri.conf.json` `build.removeUnusedCommands: true`（有 `tests/config/ciWorkflow.test.ts` 测试断言） | `tauri.conf.json` 无 `removeUnusedCommands`（529 个命令全量打进二进制） | CC-ENG-13 🟡 |
| GitHub Actions 权限最小化 | `ci.yml` workflow 级 `permissions: contents: read`（`:14-15`）+ job 级显式声明（如 `:28-30`）；全目录 7 个 workflow 中 4 个声明 `contents: read`（未声明：`release.yml`, `schema-version.yml`, `stale.yml`） | 共 8 个 workflow，6 个声明 `contents: read`；未声明 `build.yml`, `reopen-issue-command.yml` | CC-ENG-14 🟡 |
| 第三方 action SHA pin | 全目录非本地 `uses:` 共 47 处、SHA pin 20 处；**其中第三方（非 `actions/` 官方）19 处、SHA pin 19 处 = 19/19（100% SHA pin）**，官方 `actions/checkout@v6`、`actions/setup-node@v6` 用主版本 tag（见 CC-ENG-14） | 全目录非本地 `uses:` **64 处，SHA pin 0 处（0%）**；其中第三方 uses 16 处亦 0 SHA pin，全部用 tag/分支引用 | CC-ENG-14 🟡（差距明确） |
| 更新产物签名（updater `.sig`） | Tauri updater 插件 + `tauri.conf.json` 配 `pubkey` 与 GitHub Releases `latest.json`，`createUpdaterArtifacts: true`；私有签名 key 注入 CI secret（updater 私钥签名，非 Apple/Authenticode 代码签名） | **同链更强/已对齐**：`src-tauri/tauri.conf.json` 配 updater pubkey 与 `releases/latest/download/latest.json`（与 origin 仓库一致），`lib.rs:446` 注册 updater 插件；`.github/workflows/build.yml:289-297` Preflight 强制检查 `secrets.TAURI_SIGNING_PRIVATE_KEY` 为空即 `exit 1`，`:356-357` 打包注入 `TAURI_SIGNING_PRIVATE_KEY` 与 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | CC-SYS-22、§5.5 自动更新核验 |
| 开发/测试脚本链 | `package.json` scripts 精简（dev/build/tauri/typecheck/format/knip/test:unit 等），引入 Vitest + Testing Library + MSW 式 mock 门禁 + knip（CC-ENG-09） | 自研 Node `.cjs` 门禁体系（`check-api-contract.cjs` 通过，`check-capabilities.cjs` 当前失败 exit=1，详见 §3.4）；单 `vitest` 配置、无 MSW handlers/knip | CC-ENG-01..14 |

### 1.4 AppType / AppId、AppSpec 字段与黄金对拍

- **Rust 侧**：没有 `pub enum AppId`（脚本全仓检索确认）；客户端枚举是 `src-tauri/src/app_config.rs` 的 `pub enum AppType`（**20 个变体**，逐一核验清单见 §2.1）。`AppType::ALL` 在 `:599`（无空格写法 `:599` 起），`AppType::all()` 在 `:622`（`app_config.rs:622`）返回迭代器。
- **Rust `AppSpec`（`app_config.rs:356` `pub struct AppSpec`）**：共 **7 个字段**——`id, additive, local_proxy, route_mode, stack, desktop_app, restart_to_apply`。逐变体映射表在 `app_config.rs:380` `pub const fn spec(&self)`（注意 `spec_ln` 与 `ALL` 顺序），`ROUTE_MODE_APP_IDS` 对应 `local_proxy` / `route_mode` 组合。`FUSION-PLAN` 早期写的“4 轴 AppSpec”已过时，现为 7 字段结构。
- **TypeScript `AppId` 类型**：`src/lib/api/types.ts:2` `export type AppId = "claude" | "claude-desktop" | ...`（20 个字符串字面量联合，与 `AppSpec.id` 一一对应）。前端能力表 `src/config/appSpecs.ts:10` `export interface AppCaps` 有 **14 个 boolean 能力轴**（比后端 AppSpec 多出的 `skills, mcp, prompts, plugins, managedAccount, piFamily, editorView, officialSubscription` 描述界面/业务功能可见性），`APP_SPECS` 表在 `src/config/appSpecs.ts:54` 起。
- **黄金对拍机制**：后端测试生成共享 fixture `tests/config/appSpecs.json`（后端测试断言函数名与 F CC 行核验一致），前端 `tests/config/appSpecs.test.ts` 逐字段比对 `APP_SPECS` 与 `APP_IDS` / `ROUTE_MODE_APP_IDS`，并配有 `tests/config/appSpecs.test.ts` 与 `tests/lib/registeredCommands.test.ts`（注册命令契约测试）。
- **Step Code 规范 id**：规范 `AppSpec.id` 是 **`"stepcode"`**（`src-tauri/src/app_config.rs`，配置目录 `~/.stepcode`）；`"step-code"`、`"step_code"` 只是 `FromStr` 解析别名（`app_config.rs` FromStr 映射处），UI/路由/深链参数用 `"stepcode"`。

### 1.5 存储引擎、数据库 Schema、目录布局与 settings 分工

#### 1.5.1 cc-switch：SQLite 主库 + 独立 FTS5 全文索引库 + 少量 `settings.json`
| 存储层 | 位置与规模 | Schema / 内容分工 | 源码证据 |
|---|---|---|---|
| SQLite 主库 | `~/.cc-switch/cc-switch.db`；`SCHEMA_VERSION = 32`（`mod.rs:71`，OLD 为 31） | **常驻用户表 17 张**（脚本从 `schema.rs` 的 `CREATE TABLE` 剔除迁移期临时表 `proxy_config_new`/`proxy_config_v14`（分别在 `schema.rs:1206→1238`、`:1780→1860` `ALTER TABLE ... RENAME TO proxy_config` 后消失）与 SQLite 内部表后实测）：`mcp_servers`, `model_pricing`, `profiles`, `prompts`, `provider_endpoints`, `provider_health`, `providers`, `proxy_config`, `proxy_live_backup`, `proxy_request_logs`, `session_log_sync`, `session_usage_dedup`, `settings`, `skill_repos`, `skills`, `stream_check_logs`, `usage_daily_rollups`。注意：**早期 `FUSION-PLAN` 写“24 张表”与当前实测 17 张不符** | `src-tauri/src/database/mod.rs`（打开/备份/迁移）、`src-tauri/src/database/schema.rs:55`（`create_tables_on_conn`） |
| 独立全文检索库 | `~/.cc-switch/session-index.db` | **3 张表**：`indexed_sources`, `message_short`, `message_text`。其中 `message_text` 为 FTS5 虚表，`tokenize = 'trigram case_sensitive 1'`（支持中文 CJK 检索）；`message_short` 为 FTS5 `content=''` 无内容外部索引表（`tokenize='ascii'`）；`indexed_sources` 为普通元数据表记录源文件 mtime/len 做增量指纹 | `src-tauri/src/session_manager/search.rs`（`CREATE VIRTUAL TABLE` 段） |
| 设备/应用级设置 JSON | `~/.cc-switch/settings.json` | 存 `AppSettings`：设备维度偏好（`managedApps`、`disabledFeatures`、`setupTourSeen`、`appOrder`、轻量模式/托盘/主题、WebDAV/S3 配置含 `password`、`secret_access_key`、`encryption_key` 等） | `src-tauri/src/settings.rs`（`:197 password`、`:278 secret_access_key`、`:292 encryption_key` 均落明文 settings，**不进系统钥匙串**） |
| SQLite `settings` KV 表 | `cc-switch.db` 内 `settings` 表（`key TEXT PRIMARY KEY, value TEXT`，`schema.rs:175`） | 存内部运行态 KV（如 provider 排序内部键、live 同步标记、一次性迁移标记、内部状态等），与磁盘 `settings.json` 的 `AppSettings` 不是同一层 | `src-tauri/src/database/schema.rs:175` 与 `src-tauri/src/settings.rs` |
| 其他落盘目录与文件 | `~/.cc-switch/`（目录解析 `src-tauri/src/config.rs`） | 子项含：`cc-switch.db`、`session-index.db`、`settings.json`、`backups/`（自动备份默认保留 10 份 / 间隔 24h）、`skills/`、`skill-backups/`、`logs/`（`cc-switch.log` 4 份×20MB 轮转；`crash.log` 5MB×2 含 backtrace）、`codex_oauth_auth.json`、`qoder_accounts.json`、`skills.json`、`grokbuild-desktop-managed-mcp.json`、`copilot-mcp-options.json`、`plugins/` 等 | 目录解析与权限加固：`config.rs` `get_app_config_dir`（支持 `app_store` override 与测试 `CC_SWITCH_TEST_HOME`、Windows 旧版 HOME 目录回退、Unix 强制 `0700` 并拒非本人 symlink） |

#### 1.5.2 本仓存储架构对照：与 FUSION-PLAN 假设相反的「JSON 真源 + 跨进程锁」现实

| 对比轴 | cc-switch v4.0.65 | 本仓 workbuddy-switch 当前代码事实 | 架构判断 |
|---|---|---|---|
| 主状态持久化 | SQLite（17 张常驻表，`user_version`/`SCHEMA_VERSION` 32 迁移链）+ 1 份 `settings.json` | 固定 `~/.buddy-switch`（`crates/buddy-switch-core/src/modules/config.rs`；注意 `~/.wb-switch` 属另一项目不可混用，环境变量 `BUDDY_SWITCH_HOME_ENV` 校验绝对路径）下 **40+ 个 JSON 文件**作为多域真源，由 `state_store.rs` 统一管理 | **两仓主存储范式根本不同**：cc-switch 是单库事务模型，本仓是多 JSON 文件 + 聚合状态模型 |
| 并发与互斥 | SQLite 事务 + 进程内连接锁；Tauri 桌面单实例为主 | `state_store.rs` 除 temp+flush+sync_all+rename 原子替换外，还使用**常驻 `.lock` 文件锁（跨进程锁）**；CLI、headless server、桌面后端、托盘可并发访问同一 `~/.buddy-switch` | 本仓确有跨进程并发写者（CLI/server/desktop 多进程），这正是需要 `.lock` 的原因；但与文档自述“Tauri 单进程+内存状态”矛盾（详见 §5.4 line 345） |
| 主用量账本 | SQLite `proxy_request_logs` / `usage_daily_rollups` + 会话同步游标表（`session_log_sync` / `session_usage_dedup`） | 主用量账本是 **`~/.buddy-switch/usage_stats/records.json` 全量 JSON 快照**（`usage_stats_model.rs` `{version,lastSync,records[]}` 按 `requestId` 合并后整体原子写回，损坏时 `load_json_or_default` 告警后重扫）；**append-only JSONL 是网关请求流水** `<store_dir>/gateway_usage/<YYYY-MM-DD>.jsonl`（`usage_stats_quality.rs` 注释说明用于质量账本合并） | **本仓主用量账本不是 SQLite/region 化账本**；`buddy-switch-vault`（SQLCipher）仅见 `crates/buddy-switch-server/src/api/trae.rs:220` Trae vault verify 与测试，非主账本 |
| 凭据静态加密与明文边界 | 部分 OAuth/订阅账号凭据走系统 keyring（如 `services/agy_account/keychain.rs`、`services/kimi_oauth/mod.rs`）或独立 auth 文件；但云同步密码/S3 secret/加密密钥明文存 `settings.json` | `accounts.json` 中 `access_token`/`refresh_token` **明文落盘**（`config.rs` 注释明确说明）；本仓另有 `crypto_at_rest.rs` / `auth_file.rs` 加密信封用于部分渠道 | 两仓在“同步口令入 settings 明文”上相似，但本仓 OAuth token 明文落盘范围更大，属安全合规关注点 |
| 会话搜索索引 | 独立 SQLite FTS5（trigram CJK）+ 源文件增量指纹表，接入会话搜索 | 本仓 `agent_sessions_search_index.rs` 文件头明写**不建 FTS5 虚表**，用 `agent_sessions_search_index.json` + 内存扫描，且只被 `agent_sessions.rs:35` `#[path]` 声明、未被内容搜索命令 `sessions.rs:518` 调用（详见 §5.2 第 1 项） | ROUND2 line 109 把本项列为“已覆盖 FTS5”不成立 |

### 1.6 协议 / 客户端能力矩阵与 UP-01…UP-11 交叉核验

#### 1.6.1 上游前端 `APP_SPECS`（14 轴 `AppCaps`）与本仓写入目标对照矩阵

说明：`skills / mcp / prompts / plugins` 取自上游 `src/config/appSpecs.ts` `APP_SPECS`（表示该应用是否出现在对应中心并被托管同步）；`localProxy` 表示完整本地路由与故障转移；后端 `AppSpec` 6 个布尔字段已由脚本与前端 6 轴（`localProxy, routeMode, stack, additive, desktopApp, restartToApply`）逐格核对一致（对拍证据：`tests/config/appSpecs.json` + `tests/config/appSpecs.test.ts`）。本仓列对应 `agent_wiring.rs` `TARGETS` 的 14 个 BYOK 写入目标或域内其它模块。

| 上游 AppId | 后端 localProxy/routeMode | 上游 MCP/Skill/Prompt/Plugin 托管 | managedAccount | officialSubscr. | desktopApp | 本仓 `TARGETS` BYOK 写入覆盖 | CC-CLI 对应行 |
|---|---|---|---|---|---|---|---|
| `claude` | true/true | ✔/✔/✔/✔ | ✔ | ✔ | — | `TARGETS.claude-code`（WiringFormat::Json） | CC-CLI-01 ✅已融合可用 |
| `claude-desktop` | false/true | —/—/—/— | ✔ | — | ✔ | 见 CC-CLI-02（❌ 桌面接管差集） | CC-CLI-02 ❌未移植 |
| `codex` | true/true | ✔/✔/✔/✔ | ✔ | ✔ | ✔ | `TARGETS.codex`（WiringFormat::Toml） | CC-CLI-03 ✅已融合可用 |
| `gemini` | true/true | ✔/✔/✔/— | — | ✔ | — | `TARGETS.gemini`（WiringFormat::Env） | CC-CLI-04 ✅已融合可用 |
| `grokbuild` | true/true | ✔/✔/✔/✔ | ✔ | ✔ | — | `TARGETS.grokbuild`（WiringFormat::Toml） | CC-CLI-05 ✅已融合可用 |
| `opencode` | false/false | ✔/✔/✔/— | — | — | — | `TARGETS.opencode`（WiringFormat::Jsonc） | CC-CLI-06 ✅已融合可用 |
| `openclaw` | false/false | —/—/—/✔ | — | — | — | 不在 `TARGETS` 14 项内（能力/专项通道见 CC-CLI 行） | CC-CLI-07 🟡部分移植 |
| `hermes` | false/false | ✔/✔/✔/— | — | — | — | 不在 `TARGETS` 14 项内（能力/专项通道见 CC-CLI 行） | CC-CLI-08 🟡部分移植 |
| `pi` | false/false | ✔/✔/✔/✔ | — | — | — | `TARGETS.pi`（WiringFormat::Json） | CC-CLI-09 ✅已融合可用 |
| `mcode` | false/false | ✔/✔/✔/✔ | — | — | — | `TARGETS.mcode`（WiringFormat::Yaml） | CC-CLI-10 ✅已融合可用 |
| `kimi` | false/false | ✔/✔/✔/— | — | — | — | `TARGETS.kimi`（WiringFormat::Toml） | CC-CLI-11 ✅已融合可用 |
| `dsh` | false/false | ✔/✔/✔/— | — | — | — | `TARGETS.dsh`（WiringFormat::Yaml） | CC-CLI-12 ✅已融合可用 |
| `agy` | true/true | ✔/✔/✔/✔ | ✔ | ✔ | ✔ | `TARGETS.agy`（WiringFormat::Json） | CC-CLI-13 ✅已融合可用 |
| `omp` | false/false | ✔/✔/✔/— | — | — | — | `TARGETS.omp`（WiringFormat::Yaml） | CC-CLI-14 ✅已融合可用 |
| `copilot` | false/false | ✔/✔/✔/— | ✔ | — | — | `TARGETS.copilot`（WiringFormat::Json） | CC-CLI-15 ✅已融合可用 |
| `workbuddy` | false/false | ✔/✔/✔/— | ✔ | — | — | 不在 `TARGETS` 14 项内（本仓另有平台通道，非 BYOK 写入表） | CC-CLI-16 ♻️本仓有等价或更强替代 |
| `codebuddy` | false/false | ✔/✔/✔/— | ✔ | — | — | `TARGETS.codebuddy`（WiringFormat::Json） | CC-CLI-17 ✅已融合可用 |
| `zcode` | false/false | ✔/✔/✔/— | — | — | — | `TARGETS.zcode`（WiringFormat::Json） | CC-CLI-18 ✅已融合可用 |
| `qoder` | false/false | ✔/✔/✔/— | — | — | — | BYOK 主文件不支持 | CC-CLI-19 ♻️本仓有等价或更强替代 |
| `stepcode` | false/false | ✔/✔/✔/— | ✔ | — | — | BYOK 主文件不支持 | CC-CLI-20 ❌未移植 |

#### 1.6.2 UP-01 … UP-11 上游新特性组交叉核验表（交叉索引，不重复计入 §7 总数）

| 编号 | 能力组范围 | 上游 cc-switch 源码证据 | 本仓现状与差集证据 | UP 综合判定（不计入 §7） | 主表交叉引用（计入 §7） |
|---|---|---|---|---|---|
| UP-01 | `managedApps` 应用级启用闸门：未启用应用不出现在可切列表/循环，`require_enabled` 拒绝写入，源码扫描测试禁止裸 `AppType::all()` 遍历 | `src-tauri/src/scope.rs`（`enabled_apps`、`require_enabled`；`app_loops_go_through_enabled_apps` 扫描测试）；命令 `set_app_managed`（v4.0.65 409 清单新增） | 全仓 `managedApps` 业务门控 0 匹配 | ❌ 整体未移植 | CC-SCOPE-01 ❌未移植；CC-SCOPE-04 ❌未移植（另含 CC-SCOPE-06 首启未设置时 app_enabled 拦截） |
| UP-02 | `disabledFeatures` Feature 9 开关（Mcp/Skills/Prompts/Plugins/Sessions/Auth/Usage/Routing/Stack）与依赖回退 | `src-tauri/src/scope.rs`（`Feature` 9 变体，`Stack` as_str 为 `"stack"` 中文聚合/英文 Aggregation；`Auth` 仅隐藏入口后端仍可用；`Usage` 只停会话日志导入而代理记账不停；`Routing/Stack` 关闭退回直连且 Stack 依赖 Routing）；命令 `set_feature_enabled` | 全仓 `disabledFeatures` 业务门控 0 匹配；仅聚合开关局部存在 | ❌ 整体未移植（聚合子项 🟡） | CC-SCOPE-02 ❌未移植；CC-SCOPE-03 ❌未移植；CC-MCP-12 ❌未移植；CC-SKL-14 ❌未移植；CC-DLK-15 ❌未移植；CC-PRX-50 🟡部分移植（🟡） |
| UP-03 | 新手/升级引导 tour 与首启待设置闸门（`setupTourSeen`、10 步 tour、`initial_setup_pending`） | `src-tauri/src/scope.rs`（`initial_setup_pending`、`awaits_initial_setup`）；命令 `begin_initial_setup` / `complete_initial_setup`（均在 409 新增 21 命令内） | `setupTourSeen` / `complete_initial_setup` 0 匹配（本仓仅有 Claude 自身 onboarding 跳过 `apply_claude_onboarding_skip`） | ❌ 未移植 | CC-SCOPE-05 ❌未移植；CC-SCOPE-06 ❌未移植 |
| UP-04 | SQLite `SCHEMA_VERSION` 32 迁移前备份 fail-closed（`PreMigrationBackup` + 原生三选一对话框）、拒绝更新版本库打开、启动 512 页/批分批 vacuum、`quick_check` 校验 | `src-tauri/src/database/mod.rs`（`init_allowing_failed_backup`、`VACUUM_BATCH_PAGES = 512`）；`lib.rs` 原生对话框与版本比较拒绝逻辑；`database/tests.rs` 内联测试 | 主存储非 SQLite `user_version` 迁移链，无 `incremental_vacuum`；备份保护思想部分存在于 JSON `state_store.rs` 与未跟踪的 `txn_write.rs` | ❌ 上游形态未移植（理念部分借鉴在途） | CC-BAK-04 ❌未移植；CC-BAK-07 ❌未移植；CC-BAK-08 ❌未移植；CC-CFG-06 🔵在途未提交（🔵） |
| UP-05 | Step Code（`stepcode`）全矩阵接入：BYOK 写入（Pi 家族表单/模型 JSON）、MCP/Prompt 同步、官方 Step Plan 账号、会话与用量扫描、CLI 安装源 | `src-tauri/src/stepcode_config.rs`、`prompt_files.rs` StepCode 分支、`app_config.rs:556`、409 命令含 `get_stepcode_current_state` / `open_stepcode_settings`、新增会话与用量扫描器 | 本仓全仓 `stepcode` / `StepCode` **0 匹配** | ❌ 全缺 | CC-CLI-20 ❌未移植；CC-AUTH-19 ❌未移植；CC-SES-10 ❌未移植；CC-USG-19 ❌未移植；CC-ENV-16 ❌未移植 |
| UP-06 | Grok Build Desktop（原 Cursor）合并：桌面 BYOK/run-modes/prefs 写入、不强杀进程的快照切号、受管 MCP 注册表 adopt（不动用户手加项）、插件/桌面分组 UI、`~/.cursor/hooks.json` stop hook 用量导入与子代理去重 | 8 个 `grokbuild_desktop_account_*` 命令 + `get_grok_desktop_usage` + `open_grokbuild_desktop_settings`（v4.0.65 新增）、桌面受管 MCP 合并逻辑 | 本仓有 Grok Build **CLI**（`TARGETS.grokbuild` 写 `~/.grok/config.toml` 托管块）与 CLI 账号；但 Grok Build **Desktop** 整套全缺（账号切换、桌面 BYOK、受管注册表 adopt、hooks 用量均无） | 🟡 总体（CLI ✅ / Desktop 子块 ❌） | CC-CLI-05 ✅已融合可用（CLI ✅）；CC-CLI-05b ❌未移植（Desktop ❌）；CC-AUTH-20 ❌未移植（❌）；CC-MCP-09 🟡部分移植（🟡）；CC-USG-11 ❌未移植（❌） |
| UP-07 | 用量 Excel 多 sheet（手写 OOXML zip，非第三方 xlsx 库）与 CSV（带 BOM、防公式注入）导出 | `src-tauri/src/services/usage_export.rs`（`zip` crate 手写 OOXML）；命令 `export_usage_data`（v4.0.65 新增） | `src/v4/features/usage` 搜 csv/excel/xlsx/导出 0 匹配，无对应 Tauri/HTTP 导出命令（仅 Trae 平台日志无关 CSV） | ❌ 未移植 | CC-USG-43 ❌未移植；CC-USG-44 ❌未移植 |
| UP-08 | privacy-filter 请求隐私过滤：内置 PII + gitleaks secrets + 熵检测（v4.0.63 已有）→ v4.0.65 新增自定义关键词（Aho-Corasick/RegexSet）/正则、自定义占位符、内置规则逐条开关与占位符覆写、`preview_privacy_filter` 实时预览命令；不动 thinking/签名/工具定义 | `src-tauri/src/proxy/privacy_filter/mod.rs`、`custom.rs`；命令 `preview_privacy_filter`、`get_privacy_filter_builtin_rules`（v4.0.65 新增） | 本仓 `crates/buddy-switch-gateway/src/privacy_mask/` 走 **Magpie 可逆 mask+restore** 路线（HMAC 占位符 + LRU 反向映射、跨 chunk `RestoreWriter` 回填、422 block、`CustomRule`/`words`/`categories`/`preview` 纯函数），**已接入生产网关中间件链**；差集为自定义占位符模板、上游式逐条占位符覆写面板与实时预览命令/UI | 🟡（路线等价增强 + 上游新增配置面未补齐） | CC-PRX-40 ♻️本仓有等价或更强替代（♻️）；CC-PRX-41 🟡部分移植（🟡，已纠正原 ❌） |
| UP-09 | Codex 专项加固：① OAuth 刷新一致性四件套（串行刷新锁、采纳 CLI 已刷新 token、401 后刷新重放一次、锁定 workspace 拒绝跨租户覆盖）+ refresh_token 轮换回写；② 500K 上下文（450K auto-compact）配置；③ WSL `daemon.pid` 发现（`wsl.exe --exec ps`）；④ 额度 `reset_after_seconds`（0% 但窗口已开始的 reset 判定）与 ≥3 限额窗口每行倒计时；⑤ 100% 用量锁定保护（上游 `settings.rs` 默认开） | `src-tauri/src` Codex 账号/OAuth 服务与 `codex_config.rs`、额度解析 `reset_after_seconds`、WSL 进程发现 | ① 四件套全 ❌（`CC-AUTH-06/07/08/09`），`auth_center/adapters/codex.rs` 只是纯 HTTP 构造/解析器；② `500_000`/`450_000` 无对应配置 ❌；③ 本仓 `wsl.exe` 0 匹配 ❌；④ `reset_after_seconds`/`resetAfterSeconds` 0 匹配 ❌；⑤ 100% 锁定保护未核到 ❌。**已具备的正向项**：上游出站链已带 `originator: codex_cli_rs` 与 `version: 0.177.3`（`crates/buddy-switch-gateway/src/sources/upstream.rs:1494,1504` 及内联断言测试，文件为 ` M`） | ❌ 多数加固未移植（originator/version 头已具备） | CC-AUTH-06 ❌未移植；CC-AUTH-07 ❌未移植；CC-AUTH-08 ❌未移植；CC-AUTH-09 ❌未移植；CC-AUTH-22 🟡部分移植（🟡）；CC-AUTH-24 🟡部分移植（🟡，含 0% 窗口判定） |
| UP-10 | 协议与兼容细节增量：`capability_rejected` 降级判定、`x-openai-actor-authorization` 透传、Agy 非流开关、火山模型点号版本转横杠查价、Copilot `reasoning_text` 归一、剥离 Content-Length / 空流 502、后台代理防环、MCP 高危 env/扩展字段剔除（`http_headers_helper` / `bearer_token_env_var` 等）、`model_fetch` 自定义 `http_headers` 与 401/403 语义区分、深链与图标 SSRF | 见各关联行 `src-tauri/src/proxy/...`、`services/mcp.rs`、`src-tauri/src/deeplink/` 与 `commands/provider.rs`（均已由主表逐行验证文件存在） | 分项见右列关联主表行状态（❌ 4 项独立协议缺口，🟡 多项部分实现；MCP `http_headers_helper`/`bearer_token_env_var` 剔除本仓 `mcp*.rs` 0 匹配） | 🟡 部分移植（混合，明细见各主表行） | CC-PRX-45 ❌未移植；CC-PRX-47 ❌未移植；CC-PRX-49 ❌未移植；CC-USG-50 ❌未移植；CC-PRX-46 🟡部分移植（🟡）；CC-PRX-48 🟡部分移植（🟡）；CC-PRX-51 🟡部分移植（🟡）；CC-PRV-12 ✅已融合可用（✅）；CC-PRV-13 🟡部分移植（🟡）；CC-DLK-11 ❌未移植（❌） |
| UP-11 | 构建与 CI 安全：release 瘦身 profile、`removeUnusedCommands`、CI `contents: read` 与第三方 action SHA pin；对比本仓 CI updater 强制签名 | `src-tauri/Cargo.toml:173-187`、`tauri.conf.json`、`.github/workflows/ci.yml:14-15,28-30` | 本仓无 release profile 与 `removeUnusedCommands`；8 workflow 0 SHA pin、2 workflow 无 `contents: read`；但 `build.yml` updater 签名 secret Preflight 强制校验（正面） | 🟡（供应链 pin 与裁剪 🔴/❌，签名 Preflight ✅） | CC-ENG-13 🟡部分移植（🟡）；CC-ENG-14 🟡部分移植（🟡） |

## §2 客户端接入矩阵

### 2.1 上游 `AppType` 20 个 Rust 变体与 `AppSpec` 后端定义明细

| Rust 枚举变体 | 定义位置 | `AppSpec.id`（TS `AppId`） | `AppSpec` 后端 6 布尔字段 | 备注 |
|---|---|---|---|---|
| `AppType::Claude` | `app_config.rs:329` | `"claude"` | additive=false, local_proxy=true, route_mode=true, stack=true, desktop_app=false, restart_to_apply=false |  |
| `AppType::ClaudeDesktop` | `app_config.rs:330` | `"claude-desktop"` | additive=false, local_proxy=false, route_mode=true, stack=true, desktop_app=true, restart_to_apply=true | Claude Desktop 有 routeMode 但无 localProxy（经路由转发无故障转移） |
| `AppType::Codex` | `app_config.rs:331` | `"codex"` | additive=false, local_proxy=true, route_mode=true, stack=true, desktop_app=true, restart_to_apply=true |  |
| `AppType::Gemini` | `app_config.rs:332` | `"gemini"` | additive=false, local_proxy=true, route_mode=true, stack=false, desktop_app=false, restart_to_apply=true |  |
| `AppType::GrokBuild` | `app_config.rs:333` | `"grokbuild"` | additive=false, local_proxy=true, route_mode=true, stack=false, desktop_app=false, restart_to_apply=true |  |
| `AppType::OpenCode` | `app_config.rs:334` | `"opencode"` | additive=true, local_proxy=false, route_mode=false, stack=false, desktop_app=false, restart_to_apply=false |  |
| `AppType::OpenClaw` | `app_config.rs:335` | `"openclaw"` | additive=true, local_proxy=false, route_mode=false, stack=false, desktop_app=false, restart_to_apply=false |  |
| `AppType::Hermes` | `app_config.rs:336` | `"hermes"` | additive=true, local_proxy=false, route_mode=false, stack=false, desktop_app=false, restart_to_apply=false |  |
| `AppType::Pi` | `app_config.rs:337` | `"pi"` | additive=true, local_proxy=false, route_mode=false, stack=false, desktop_app=false, restart_to_apply=false | Pi 家族 |
| `AppType::Mcode` | `app_config.rs:338` | `"mcode"` | additive=true, local_proxy=false, route_mode=false, stack=false, desktop_app=false, restart_to_apply=false |  |
| `AppType::Kimi` | `app_config.rs:339` | `"kimi"` | additive=true, local_proxy=false, route_mode=false, stack=false, desktop_app=false, restart_to_apply=false |  |
| `AppType::Dsh` | `app_config.rs:340` | `"dsh"` | additive=true, local_proxy=false, route_mode=false, stack=false, desktop_app=false, restart_to_apply=false |  |
| `AppType::Agy` | `app_config.rs:341` | `"agy"` | additive=false, local_proxy=true, route_mode=true, stack=true, desktop_app=true, restart_to_apply=true |  |
| `AppType::Omp` | `app_config.rs:342` | `"omp"` | additive=true, local_proxy=false, route_mode=false, stack=false, desktop_app=false, restart_to_apply=false | Pi 家族 |
| `AppType::Copilot` | `app_config.rs:343` | `"copilot"` | additive=true, local_proxy=false, route_mode=false, stack=false, desktop_app=false, restart_to_apply=false |  |
| `AppType::WorkBuddy` | `app_config.rs:344` | `"workbuddy"` | additive=true, local_proxy=false, route_mode=false, stack=false, desktop_app=false, restart_to_apply=false |  |
| `AppType::Codebuddy` | `app_config.rs:345` | `"codebuddy"` | additive=true, local_proxy=false, route_mode=false, stack=false, desktop_app=false, restart_to_apply=false |  |
| `AppType::ZCode` | `app_config.rs:346` | `"zcode"` | additive=true, local_proxy=false, route_mode=false, stack=false, desktop_app=false, restart_to_apply=false |  |
| `AppType::Qoder` | `app_config.rs:347` | `"qoder"` | additive=true, local_proxy=false, route_mode=false, stack=false, desktop_app=false, restart_to_apply=false |  |
| `AppType::StepCode` | `app_config.rs:348` | `"stepcode"` | additive=true, local_proxy=false, route_mode=false, stack=false, desktop_app=false, restart_to_apply=false | 规范 id 为 `"stepcode"`（`"step-code"`/`"step_code"` 仅 FromStr 别名） |

### 2.2 本仓 `agent_wiring.rs` `TARGETS` 14 个 BYOK 写入目标明细

来源：`crates/buddy-switch-core/src/modules/agent_wiring.rs:133`–`292`（`AgentTargetSpec` 字段：`id, client_id, additive, name, format, path_rel, managed_block, process_image, extra_files`）。每个目标写**标记托管块**（`managed_block`）而非整文件覆盖，并支持进程运行守卫、写前备份与写后校验回滚。配套黄金 fixture `crates/buddy-switch-core/tests/golden/agent_targets.json` 与 `session-open-targets.json` 当前也为 `??` **未跟踪文件**。

| 序号 | `id`（冻结接口） | `client_id` | 显示名 | `format` | 配置相对路径 | 托管块键 | `additive` |
|---|---|---|---|---|---|---|---|
| 1 | `claude-code` | `claude` | Claude Code | WiringFormat::Json | `~/.claude/settings.json` | `env` | true |
| 2 | `codex` | `codex` | Codex | WiringFormat::Toml | `~/.codex/config.toml` | `model_providers.buddy-switch` | true |
| 3 | `opencode` | `opencode` | opencode | WiringFormat::Jsonc | `~/.config/opencode/opencode.jsonc` | `provider` | true |
| 4 | `dsh` | `dsh` | DeepSeek Harness | WiringFormat::Yaml | `~/.dsh/cordis.patch.yml` | `providers` | true |
| 5 | `kimi` | `kimi` | Kimi Code | WiringFormat::Toml | `~/.kimi-code/config.toml` | `providers.buddy-switch` | true |
| 6 | `zcode` | `zcode` | ZCode | WiringFormat::Json | `~/.zcode/v2/provider_config.json` | `provider` | true |
| 7 | `codebuddy` | `codebuddy` | CodeBuddy | WiringFormat::Json | `~/.codebuddy/models.json` | `models` | true |
| 8 | `gemini` | `gemini` | Gemini CLI | WiringFormat::Env | `~/.gemini/.env` | `buddy-switch` | true |
| 9 | `copilot` | `copilot` | GitHub Copilot | WiringFormat::Json | `~/.copilot/providers.json` | `providers` | true |
| 10 | `pi` | `pi` | Pi | WiringFormat::Json | `~/.pi/agent/models.json` | `providers` | true |
| 11 | `grokbuild` | `grokbuild` | Grok Build | WiringFormat::Toml | `~/.grok/config.toml` | `models.buddy-switch` | true |
| 12 | `mcode` | `mcode` | MiniMax Code | WiringFormat::Yaml | `~/.minimax/config.yaml` | `custom_provider` | true |
| 13 | `agy` | `agy` | Antigravity | WiringFormat::Json | `~/.gemini/config/config.json` | `ROOT_BLOCK` | true |
| 14 | `omp` | `omp` | Oh My Pi | WiringFormat::Yaml | `~/.omp/agent/models.yml` | `providers` | true |

> **与 §2 客户端主表对应**：这 14 个 BYOK 写入目标精确对应主表 T01 中 14 个 `✅已融合可用` 客户端行。`stepcode`、`claude-desktop` 与 Grok Build **Desktop** 3 个为 `❌未移植`（注意 Grok Build **CLI** 已 ✅）；`workbuddy`、`qoder` 为 `♻️本仓有等价或更强替代`（本仓原生 WorkBuddy / Qoder 渠道与授权面板接管，不依赖 cc-switch 式 BYOK 切换路径）。

### 2.3 主表 T01：CC-CLI 客户端接入逐项对账（21 行计入 §7）

状态分布与逐行源码证据如下（A 报告 `up/` 已全部展开为 `src-tauri/src/`；客户端描述统一从 A 的 13 列宽表归一为本报告 9 列标准结构，AppId 与配置路径/切换方式/独有字段合并保留在「功能说明」列）：

#### 主表 T01 · CC-CLI · 客户端接入矩阵（21 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-CLI-01 | 客户端 `claude / Claude`（Claude Code）。配置：`~/.claude/settings.json`（JSON，私有 0600）；`~/.claude.json`（MCP）；官方凭据走快照；切换：live 配置改写（顶层 `env`）+ 本地路由/Stack；官方 OAuth 凭据保留，不吊销；独有字段：私有文件权限；MCP 段独立；路由 profile 覆盖检测 | `src-tauri/src/config.rs:104 get_claude_config_dir` / `:113 get_default_claude_mcp_path` / `:299 get_claude_mcp_path` / `:311 get_claude_settings_path`；`src-tauri/src/services/provider/claude_direct.rs` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:135` id `claude-code`（clientId `claude`，managedBlock `env`，format json）；`crates/buddy-switch-core/src/modules/agent_sessions_claude.rs`、`auth_center/adapters/claude.rs` | 本仓托管块仅写 `env`；reference 的 Stack 模型卡、profile 覆盖检测、官方账号快照为更强能力，可按需补 | S（0.5） | 无；settings.json 损坏需预检兜底 | `src/lib/__tests__/agent-wiring-golden.test.ts`；`crates/.../agent_wiring.rs` 内联单测 |
| CC-CLI-02 | 客户端 `claude-desktop / ClaudeDesktop`（Claude Desktop）。配置：平台相关：Win `%APPDATA%/Claude/claude_desktop_config.json`；macOS `~/Library/Application Support/Claude/...`；Linux `~/.config/Claude/...`（JSON）；切换：桌面端路由转发；**无** `proxy_config` 行、不做故障转移；需优雅重启；独有字段：目录探测按版本号取最近；route id 安全分配；`desktop_app=true`、`restart_to_apply=true` | `src-tauri/src/claude_desktop_config.rs:306 get_config_library_path` / `:1637` / `:1643`；`src-tauri/src/app_config.rs:386` spec | ❌未移植 | 全仓无 `claude-desktop`/`claude_desktop` 枚举与配置适配器（grep 无命中） | 桌面端 JSON 合并 + 安装探测 + 优雅重启 + 版本目录探测整套未落地；本仓目标桌面为 WorkBuddy 宿主，可评估是否需要（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | XL（6） | 桌面进程探测、平台路径分叉、重启不杀进程；工作量集中在 macOS/Win 路径与 catalog 路由 id | reference `tests/components/ClaudeDesktopProviderForm.test.tsx`；本仓无锚点 |
| CC-CLI-03 | 客户端 `codex / Codex`（Codex）。配置：`~/.codex/auth.json`（JSON，官方 OAuth 保留/删除）；`~/.codex/config.toml`（TOML，`toml_edit` 原位增删）；`~/.codex/cc-switch-model-catalog.json`（模型目录）；切换：live 改写 `config.toml` 的 `[model_providers.*]`；本地路由/Stack；切换第三方时按策略删除/保留 `auth.json`；模型目录逐字镜像；独有字段：reasoning level（reasoning）；catalog 重排；profile 覆盖路由检测；子代理；官方 OAuth 标记文件 | `src-tauri/src/codex_config.rs:324 get_codex_config_dir` / `:333 get_codex_auth_path` / `:994 get_codex_config_path` / `:998 get_codex_model_catalog_path`；`src-tauri/src/live/patch/toml.rs` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:146` id `codex`（format toml，managedBlock `model_providers.buddy-switch`）；`agent_sessions_codex.rs`、`auth_center/adapters/codex.rs`、`mcp/codex` 对应 | 本仓 TOML 走标记块文本手术（非 toml_edit 整解析）；reference 的 catalog 镜像、profile 覆盖检测、reasoning 档位未对齐 | M（1.5） | TOML 注释/表格保真；auth.json 删除策略；并发写 `config.toml` | `src/lib/__tests__/agent-wiring-golden.test.ts`；reference `tests/components/CodexFormFields.catalogReorder.test.tsx` |
| CC-CLI-04 | 客户端 `gemini / Gemini`（Gemini CLI）。配置：`~/.gemini/.env`（Env `KEY=VALUE`）；`~/.gemini/settings.json`（JSON）；切换：环境变量块 + settings.json 双文件联动；本地路由；`restart_to_apply=true`；独有字段：双文件事务；`.env` 标记块；settings 根级合并 | `src-tauri/src/gemini_config.rs:9 get_gemini_dir` / `:18 get_gemini_env_path` / `:289 get_gemini_settings_path`；`src-tauri/src/live/patch/dotenv.rs` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:212` id `gemini`（format env，extraFiles 含 `.gemini/settings.json` 根级合并）；`agent_sessions_gemini.rs` | 双文件联动已由 txn_write 覆盖；reference 官方 OAuth 导入路径未对齐 | S（0.5） | `.env` 行内引号/注释；settings.json 根级合并冲突 | golden 对拍；`agent_sessions_gemini.rs` 单测 |
| CC-CLI-05 | 客户端 `grokbuild / GrokBuild`（Grok Build（CLI））。配置：`~/.grok/config.toml`（TOML，`[models.*]`）；`~/.grok/auth.json`；切换：live 改写 TOML `models`；本地路由；`restart_to_apply=true`；独有字段：BYOK 模型表；与桌面端共用同一 AppType 入口（见 CC-CLI-05b） | `src-tauri/src/grok_config.rs:25 get_grok_config_dir` / `:31 get_grok_config_path`；`src-tauri/src/live/patch/toml.rs` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:249` id `grokbuild`（format toml，managedBlock `models.buddy-switch`）；`agent_sessions_grokbuild.rs`、`auth_center/adapters/xai.rs` | CLI TOML 写入已通；**桌面端（原 Cursor）整套未移植**（见 CC-CLI-05b） | S（0.5，CLI） | TOML 保真；桌面/CLI 共享入口分组 | golden 对拍；`agent_sessions_grokbuild.rs` |
| CC-CLI-05b | 客户端 `（GrokBuild 子项）GroK Build Desktop（原 Cursor）`（Grok Desktop）。配置：`~/.grok/build-desktop/byok.json`、`model-catalog.json`；Cursor 用户数据 `<userdata>/molten/run-modes.json`、`prefs.json`；`~/.cursor/mcp.json`；`~/.cursor/hooks.json`（stop hook 导入用量）；切换：桌面快照切号；**不强杀进程**（写 `state.vscdb` 前仅提示手动关闭）；第三方 Key 不同步（默认关）；MCP/插件同步不动用户手加项；HEAD 内置 CLI 与独立 CLI 分组管理 UI；独有字段：BYOK/模型目录/run-modes/prefs/stop hook 导入；只读进程检测；环境变量 `CC_SWITCH_GROKBUILD_DESKTOP_USER_DATA_DIR`、`MOLTEN_GLASS_USER_DATA` | `src-tauri/src/grok_desktop.rs:19 grok_build_desktop_dir` / `:24 grok_build_desktop_byok_path` / `:29 grok_build_desktop_model_catalog_path` / `:34 desktop_molten_dir` / `:49 cursor_dot_dir` / `:54 cursor_mcp_path`；`src-tauri/src/grok_desktop_byok.rs`；`src-tauri/src/grok_auth.rs` | ❌未移植 | 本仓 grep `build-desktop`/`cursor_dot`/`grok_desktop`/`hooks.json`（cursor 侧）无命中；`~/.cursor/hooks.json` stop hook 未接入 | 桌面 BYOK 落盘、run-modes/prefs、`state.vscdb` 只读探测、Cursor hooks 用量导入、CLI/桌面分组 UI 均缺；风险高（桌面 DB 误写）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | XL（6） | 桌面 DB 并发、不杀进程、用户手加 MCP/插件不可覆盖；跨平台 Cursor 数据目录 | reference `tests/components/GrokBuildProviderForm.test.tsx`；本仓无锚点 |
| CC-CLI-06 | 客户端 `opencode / OpenCode`（OpenCode）。配置：`~/.config/opencode/opencode.jsonc`（或 `.json`，JSONC，`JsoncDocument` 保注释）；`~/.local/share/opencode/opencode.db`（SQLite，只读）；切换：累加式写顶层 `provider`；`restart_to_apply=false`（2.x 自重读）；独有字段：JSONC 注释保留；SQLite 会话库只读；内置 provider 区分 | `src-tauri/src/opencode_config.rs:53 get_opencode_dir` / `:63 get_opencode_config_path` / `:79 get_opencode_db_path`；`src-tauri/src/jsonc_document.rs` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:157` id `opencode`（format jsonc，managedBlock `provider`）；`agent_sessions_opencode.rs` | JSONC 块外注释保留已通；SQLite 只读会话库扫描在本地 sessions 体系内另算 | S（0.5） | JSONC 注释/尾随逗号；SQLite 只读不写 | golden 对拍；`agent_sessions_opencode.rs` |
| CC-CLI-07 | 客户端 `openclaw / OpenClaw`（OpenClaw）。配置：`~/.openclaw/openclaw.json`（JSON5/JSONC，`json_five`）；env/tools 节点；切换：累加式写 `openclaw.json`；自带备份目录 `backups/openclaw`（retain 计数）；独有字段：JSON5 容错；env 节点、tools 节点；备份保留策略 | `src-tauri/src/openclaw_config.rs:36 get_openclaw_dir` / `:47 get_openclaw_config_path` / `:378 backup_dir`；`src-tauri/src/jsonc_document.rs` | 🟡部分移植 | `crates/buddy-switch-core/src/modules/agent_plugin.rs:55 PluginApp::Openclaw`（仅插件/技能安装清单扫描：`parse_openclaw_installed:980`、`parse_openclaw_catalog:1014`）；未进 `TARGETS`，无 live 配置写入 | 缺 live `openclaw.json` 累加写入、env/tools 节点合并、JSON5 解析与 per-client 备份；本仓仅做插件目录读取 | M（1.5） | JSON5 注释/尾逗号；备份 retain；与插件扫描分离 | reference `tests/components/OpenClawFormFields.test.tsx`；本仓 `agent_plugin.rs` 解析单测 |
| CC-CLI-08 | 客户端 `hermes / Hermes`（Hermes）。配置：`~/.hermes/config.yaml`（YAML，`serde_yaml`；Win 走 `%LOCALAPPDATA%/hermes`）；SOUL.md 等提示文件；切换：累加式写 YAML provider；自带备份保留；独有字段：YAML 整份解析/序列化；builtin key 区分；提示文件联动 | `src-tauri/src/hermes_config.rs:55 get_hermes_dir` / `:110 get_hermes_config_path`；`src-tauri/src/settings.rs` broken-<time> 备份 | 🟡部分移植 | `crates/buddy-switch-core/src/modules/mcp_center.rs:64 McpApp::Hermes`（MCP 下发矩阵枚举）；`agent_skill.rs:436` 只读其配置路径；未进 `TARGETS`，无 live YAML 写入 | 缺 `config.yaml` provider 累加写入、YAML 保真、备份保留；本仓仅 MCP 矩阵与技能路径 | M（1.5） | YAML 锚点/注释保真；Win 本地目录分叉 | reference `tests/components/HermesFormFields.test.tsx`；本仓 mcp_center 单测 |
| CC-CLI-09 | 客户端 `pi / Pi`（Pi）。配置：`<agentDir>/models.json`（JSON5/JSON）；`<agentDir>/settings.json`；agentDir 可被 env 覆盖（`PI_CODING_AGENT_DIR`）；切换：累加式写顶层 `providers`；usageScript 按 provider 存元数据；独有字段：thinking profiles；usage script（`usageScript`）；prompt template/slug；会话资源 | `src-tauri/src/pi_config/mod.rs:34 get_pi_agent_dir` / `:75 get_pi_models_path` / `:79 get_pi_settings_path`；`src-tauri/src/commands/pi.rs:22 update_pi_provider_usage_script` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:238` id `pi`（format json，managedBlock `providers`）；`agent_sessions_pi.rs` | usageScript、thinking profile、prompt 模板等独有元数据未落进本仓 wiring payload | S（1） | JSON5；agentDir env 覆盖；prompt 模板隔离 | golden 对拍；`agent_sessions_pi.rs` |
| CC-CLI-10 | 客户端 `mcode / Mcode`（MiniMax Code）。配置：`~/.minimax/config.yaml`（YAML；env `MINIMAX_DATA_DIR`/`MAVIS_DATA_DIR` 覆盖）；`mcp.json`；切换：累加式写标记块 `custom_provider`；先备份后 commit，失败回滚；独有字段：YAML 标记块；环境变量目录覆盖；列表解析 | `src-tauri/src/mcode_config.rs:21`（data_dir 兜底 `.minimax`）；`src-tauri/src/live/patch/` yaml 分支 | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:260` id `mcode`（format yaml，managedBlock `custom_provider`）；`agent_sessions_mcode.rs`、`plugins/minimax_code.rs` | YAML 走标记块文本手术；整文件结构化 YAML 合并缺失；env 目录覆盖未对齐 | S（0.5） | YAML 保真；目录覆盖；备份回滚 | golden 对拍；`agent_sessions_mcode.rs` |
| CC-CLI-11 | 客户端 `kimi / Kimi`（Kimi Code）。配置：`~/.kimi-code/config.toml`（TOML，`[providers.*]`）；`credentials/kimi-code.json`（官方凭据）；切换：累加式写 TOML provider；官方凭据文件保留；独有字段：TOML 节；凭据文件独立；内置 provider 区分 | `src-tauri/src/kimi_config.rs:96`（data_dir 兜底 `.kimi-code`）；`src-tauri/src/live/patch/toml.rs` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:179` id `kimi`（format toml，managedBlock `providers.buddy-switch`）；`agent_sessions_kimi.rs`、`auth_center/adapters/kimi.rs` | TOML 标记块 vs toml_edit；credentials 官方凭据保留快照未对齐 | S（0.5） | TOML 保真；凭据文件隔离 | golden 对拍；`agent_sessions_kimi.rs` |
| CC-CLI-12 | 客户端 `dsh / Dsh`（DeepSeek Harness）。配置：`$DSH_HOME`/`~/.dsh`：`profiles/{web,desktop,headless,acp}/cordis.patch.yml`（YAML 补丁序列）；`.credentials.yaml`；`.env`（三件联动）；切换：多 profile 补丁序列 + refs + env 联动；专用写入器；独有字段：多 profile 路由表；refs 引用；.env 联动；清理 legacy 临时 home | `src-tauri/src/dsh_config.rs:25`（data_dir 兜底 `.dsh`）；本仓 `crates/.../agent_wiring/dsh.rs` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:168` id `dsh`（format yaml，managedBlock `providers`，专用分支 `apply_dsh`）；`agent_sessions_dsh.rs`、`auth_center/adapters/dsh.rs`、`agent_wiring/dsh.rs` | 三 profile 联动已由 dsh 专用模块 + txn_write 覆盖；reference 更多 profile（multica）与 legacy 清理口径可对齐 | L（2） | 多文件一致性；YAML 补丁序列；凭据 refs；进程守卫 | `crates/.../agent_wiring/dsh.rs` 单测；`crates/buddy-switch-server/src/api/tests.rs` dsh 清理用例 |
| CC-CLI-13 | 客户端 `agy / Agy`（Antigravity）。配置：`~/.gemini/config/config.json`（JSON，根级 `gateway`/`models`，可写）；`~/.gemini/antigravity-cli/settings.json`（只读，不写）；`<config>/Antigravity` 数据目录；切换：根级合并 JSON；本地路由/Stack；桌面探测；`restart_to_apply=true`；独有字段：Enterprise Gateway 段；模型目录文档；只读 CLI settings 不污染；binary 路径探测 | `src-tauri/src/agy_config.rs:45`（root 兜底 `.gemini`）/ `:245` default `Antigravity`；`src-tauri/src/live/project/agy.rs` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:271` id `agy`（format json，managedBlock `__root__`）；`agent_sessions_agy.rs`、`auth_center/adapters/agy.rs` | 根级合并已通；只读 settings 边界、模型目录探测未对齐 | M（1） | 根级合并覆盖用户字段；只读边界；平台路径 | golden 对拍；`agent_sessions_agy.rs` |
| CC-CLI-14 | 客户端 `omp / Omp`（Oh My Pi）。配置：`<agentDir>/models.yml`（或 `models.yaml`，YAML）；`config.yml`；`mcp.json`；可被 env 覆盖；切换：累加式写 YAML providers；与 Pi 同源的 profile 体系；独有字段：models.yml/config.yml/mcp.json 多文件；native agent dir；env 前缀 | `src-tauri/src/omp_config.rs:28 get_omp_agent_dir` / `:117 get_omp_native_agent_dir` / `:133 get_omp_data_dir` / `:182 get_omp_models_path` / `:194 get_omp_settings_path` / `:206 get_omp_mcp_path` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:282` id `omp`（format yaml，managedBlock `providers`）；`agent_sessions_omp.rs` | YAML 标记块；多文件 mcp.json/config.yml 联动部分未进 extraFiles | S（0.5） | YAML 保真；agentDir env 覆盖 | golden 对拍；`agent_sessions` omp 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-CLI-15 | 客户端 `copilot / Copilot`（Copilot CLI）。配置：`~/.copilot/providers.json`（BYOK，顶层 `providers` 数组）；`settings.json`、`mcp-config.json`；VSCode 侧同步文件；切换：**混合**：BYOK 卡累加写 `providers.json`；官方登录卡是启动式（只开终端、不写文件，启动时照旧从 settings.json 导入）；VSCode 设置同步；独有字段：providers 数组；官方/ BYOK 混合语义；`.json.cc-switch-copilot-cli.bak` 备份；VSCode 侧同步 | `src-tauri/src/copilot_config.rs:112`（data_dir 兜底 `.copilot`）；`src-tauri/src/copilot_vscode.rs:368` 备份；`src-tauri/src/provider_kind.rs`（GitHubCopilot 判定） | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:227` id `copilot`（format json，managedBlock `providers`）；`agent_sessions_copilot.rs`、`auth_center/adapters/copilot.rs`、`copilot_vscode` 对应 | 官方登录卡「启动式不写文件」语义、VSCode 侧同步、`.bak` 保留策略未对齐 | M（1.5） | 数组去重/合并；VSCode 文件分叉；官方凭据不动 | golden 对拍；`agent_sessions_copilot.rs` |
| CC-CLI-16 | 客户端 `workbuddy / WorkBuddy`（WorkBuddy）。配置：`~/.workbuddy/models.json`（CN）/ `~/.workbuddy-ai/models.json`（Global），JSON models 数组 + `availableModels`，条目打 `OWNER_FIELD` 标记归属；切换：累加式写 models 数组；热加载；未标记条目属用户只读不改；独有字段：双 edition（CN/Global）；归属标记；模型 id 三职（查找/上游/展示）；凭据 proper-lockfile | `src-tauri/src/workbuddy_config.rs:1` 头注 / `:30 WorkBuddyEdition` / `:109` 目录名；`src-tauri/src/settings.rs:1845 get_workbuddy_override_dir` | ♻️本仓有等价或更强替代 | 本仓即 WorkBuddy 宿主产品：`crates/buddy-switch-core/src/modules/account.rs:175 normalize_workbuddy_accounts`、`linked_workbuddy/`（backup/copy/paths/preview/recovery/sync_plan）、`session::session_data_dir`；`agent_wiring` TARGETS 未单列 workbuddy | 本仓账号/会话/链接同步自成体系；reference 的 models.json 归属标记热加载模型表未作为独立 BYOK 客户端管理（属宿主自身数据，通常不需要反向接入） | —（0，替代） | 双 edition 目录隔离；归属标记不覆盖用户模型；凭据锁 | `crates/.../linked_workbuddy/` 各模块单测；`account.rs` 单测 |
| CC-CLI-17 | 客户端 `codebuddy / Codebuddy`（CodeBuddy CLI）。配置：`~/.codebuddy/models.json`（严格 JSON，不接受注释/尾逗号）；`settings.json`；全局登录走独立文件，live 写入跳过；切换：累加式写 `models` 数组；严格 JSON 校验；私有 Mutex 序列化；独有字段：严格 JSON（注释/尾逗号整体拒绝）；条目前缀；配置目录可 override（`CODEBUDDY_CONFIG_DIR`）；全局登录不写 | `src-tauri/src/codebuddy_config.rs:1` 头注 / `:33`（data_dir 兜底 `.codebuddy`）/ `:44` models_path / `:66` 严格 JSON 报错 | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:201` id `codebuddy`（format json，managedBlock `models`）；`agent_sessions_codebuddy.rs`、`codebuddy_cli.rs`、`auth_center/adapters/codebuddy.rs` | 严格 JSON 校验已在预检；全局登录隔离、目录 override 未对齐 | S（0.5） | 严格 JSON 不容错；数组并发；CLI/IDE 两侧分叉 | golden 对拍；`codebuddy_cli.rs` |
| CC-CLI-18 | 客户端 `zcode / ZCode`（ZCode）。配置：`~/.zcode/v2/provider_config.json`（JSON，顶层 `provider`）；`~/.zcode/cli/config.json`；`~/.zcode/cli/db/db.sqlite`（只读）；切换：累加式写 provider；SQLite 只读；独有字段：多文件；JSON provider 块；会话库只读 | `src-tauri/src/zcode_config.rs`（v2/provider_config.json、cli/config.json、db.sqlite）；会话读取 `src-tauri/src/session_manager/providers/zcode.rs` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:190` id `zcode`（format json，managedBlock `provider`）；`agent_sessions_zcode.rs` | cli/config.json 与 SQLite 只读未纳入 wiring extraFiles；reference 用量扫描口径另算 | S（0.5） | JSON 块；SQLite 只读；多版本目录 | golden 对拍；`agent_sessions_zcode.rs` |
| CC-CLI-19 | 客户端 `qoder / Qoder`（Qoder CLI）。配置：`~/.qoder/settings.json`（Global）/ `~/.qoder-cn/settings.json`（CN），JSONC `providers`；账号凭据落 `<APPDATA>/com.qoder*.app.stable`；切换：累加式写所选版本 settings 的 providers；按设备 edition 选目录/CLI；官方 OAuth 凭据独立；独有字段：双 edition；JSONC 保留；device/ OAuth 设备登录；积分/签到台账 | `src-tauri/src/qoder_config.rs:266`/`:295`/`:299`（`.qoder-cn`）；`src-tauri/src/qoder_accounts.rs`、`src-tauri/src/qoder_models.rs` | ♻️本仓有等价或更强替代 | 独立 `crates/buddy-switch-core/src/modules/qoder/` 子系统（account/device/oauth/switch/api/paths/region/store/refresh/credits）；`crates/buddy-switch-core/src/modules/qoder/paths.rs:7` 明确官方客户端凭据**只读导入**；未进 `agent_wiring` TARGETS | 本仓为托管账号体系（导入/签到/额度），未做 reference 那种把 BYOK provider 累加写进 `~/.qoder*/settings.json`；如需作为本地切号客户端可补 wiring 目标 | M（1，若补 BYOK 写入） | 双 edition 目录；JSONC 保真；凭据只读红线 | `crates/.../qoder/` 各模块单测；`crates/buddy-switch-server/src/api/qoder.rs` |
| CC-CLI-20 | 客户端 `stepcode / StepCode`（Step Code）。配置：`<configRoot>/models.json`（JSON，JSONC 文档保序）；`config.toml`（TOML，默认/会话提示）；`<config_path>.lock`（`defaultProvider`/`defaultModel`）；默认根 `~/.stepcode`（env `STEPCODE_CONFIG_DIR`/`STEP_CODING_AGENT_DIR` 覆盖）；切换：累加式管理 models.json 自定义 provider；读 config.toml 默认值；更新 `.lock` 默认选择；官方 OAuth provider 标记 `stepcode_oauth`；独有字段：三文件联动；`.lock` 并发 stale（10s）；models/config 双 Mutex；IndexMap 保序；别名 `step-code`/`step_code` | `src-tauri/src/stepcode_config.rs:1` 头注 / `:25 OFFICIAL_AUTH_PROVIDER` / `:114` 默认 `.stepcode` / `:133 get_stepcode_config_root` / `:136 get_stepcode_agent_dir` / `:139 get_stepcode_models_path` / `:142 get_stepcode_config_path`；`src-tauri/src/app_config.rs:555` spec、`:686` 别名解析 | ❌未移植 | 全仓 grep `stepcode`/`step-code`/`step_code` 无命中；未进 TARGETS/MCP/会话矩阵 | models.json 累加写入、config.toml 默认读取、`.lock` 默认选择更新、env 目录覆盖、官方 OAuth 标记整套未落地（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M（1.5） | 三文件一致性；`.lock` stale 判定；JSON/TOML 保真；别名解析 | reference `tests/config/qoder.test.ts` 同类；本仓无锚点 |

## §3 命令层全景、门禁与深链协议

### 3.1 Tauri 命令注册面：上游 409（相对 OLD 388 净增 21、删 0）vs 本仓 529

| 指标 | 上游 NEW v4.0.65 | 上游 OLD v4.0.63 | 本仓当前工作树 |
|---|---|---|---|
| `generate_handler![...]` 位置 | `src-tauri/src/lib.rs:1506`–`1958` | `src-tauri/src/lib.rs:1658`–`2088` | `src-tauri/src/lib.rs:645` 起，宏闭合于 `:1258` |
| 注册命令总数（去重后） | **409**（唯一名 409） | **388**（唯一名 388） | **529**（唯一名 529） |
| 相对上游 OLD 变更 | **新增 21 条、删除 0 条**（v4.0.63 → v4.0.65） | — | 含本仓自研账号中心、Trae/Qoder 平台、策略中心与网关管理命令 |
| 后端 `#[tauri::command]` 函数定位 | **409/409 全部定位到唯一定义函数与行号**（无 0 命中、无多义 cfg 重复定义） | — | 由 `check-api-contract.cjs` 校验 invoke 映射 |
| 前端调用面覆盖 | **409/409 有前端调用面，0 死命令**：406 个命令名在非测试前端 `.ts/.tsx` 源码中有字符串字面量调用；其余 3 个（`get_pi_current_state`、`get_omp_current_state`、`get_stepcode_current_state`）由 `src/lib/api/pi.ts:31` 模板 `` invoke(`get_${app}_current_state`) `` 动态拼接调用 | — | 本仓由 `scripts/check-api-contract.cjs` 做路由/invoke 契约对账 |

#### 3.1.1 上游 v4.0.63 → v4.0.65 新增的 21 条 Tauri 命令（净增 21、删 0）

| 序号 | 新增命令名 | 后端定义位置（行号精确） | 前端调用证据 |
|---|---|---|---|
| 1 | `complete_initial_setup` | src-tauri/src/commands/settings.rs:257 | src/lib/api/settings.ts:101 |
| 2 | `export_usage_data` | src-tauri/src/commands/usage.rs:186 | src/lib/api/usage.ts:179 |
| 3 | `get_apps_in_use` | src-tauri/src/commands/settings.rs:320 | src/lib/api/settings.ts:106 |
| 4 | `get_grok_desktop_usage_status` | src-tauri/src/commands/settings.rs:302 | src/lib/api/usage.ts:244 |
| 5 | `get_grokbuild_desktop_status` | src-tauri/src/commands/config.rs:200 | src/lib/api/settings.ts:203 |
| 6 | `get_privacy_filter_builtin_rules` | src-tauri/src/commands/settings.rs:1255 | src/lib/api/settings.ts:540 |
| 7 | `get_stepcode_current_state` | src-tauri/src/commands/stepcode.rs:51 | src/lib/api/pi.ts:31（模板 ``get_${app}_current_state`` 动态拼接，覆盖 pi/omp/stepcode） |
| 8 | `grokbuild_desktop_account_import_current` | src-tauri/src/commands/grokbuild_desktop_account.rs:40 | src/lib/api/auth.ts:276 |
| 9 | `grokbuild_desktop_account_live_state` | src-tauri/src/commands/grokbuild_desktop_account.rs:33 | src/lib/api/auth.ts:270 |
| 10 | `grokbuild_desktop_account_open_app` | src-tauri/src/commands/grokbuild_desktop_account.rs:66 | src/lib/api/auth.ts:287 |
| 11 | `grokbuild_desktop_account_prepare_new_login` | src-tauri/src/commands/grokbuild_desktop_account.rs:55 | src/lib/api/auth.ts:282 |
| 12 | `preview_privacy_filter` | src-tauri/src/commands/settings.rs:1263 | src/lib/api/settings.ts:548 |
| 13 | `retry_grok_desktop_sync` | src-tauri/src/commands/provider.rs:120 | src/lib/api/providers.ts:192 |
| 14 | `set_app_managed` | src-tauri/src/commands/settings.rs:95 | src/lib/api/settings.ts:82 |
| 15 | `set_feature_enabled` | src-tauri/src/commands/settings.rs:173 | src/lib/api/settings.ts:90 |
| 16 | `set_grok_desktop_usage_enabled` | src-tauri/src/commands/settings.rs:311 | src/lib/api/usage.ts:249 |
| 17 | `set_stepcode_default_model` | src-tauri/src/commands/stepcode.rs:61 | src/lib/api/pi.ts:54 |
| 18 | `stepcode_account_import_current` | src-tauri/src/commands/stepcode_account.rs:22 | src/lib/api/stepcodeAccount.ts:20 |
| 19 | `stepcode_account_live` | src-tauri/src/commands/stepcode_account.rs:15 | src/lib/api/stepcodeAccount.ts:16 |
| 20 | `stepcode_account_quota` | src-tauri/src/commands/stepcode_account.rs:84 | src/lib/api/stepcodeAccount.ts:30 |
| 21 | `stepcode_account_switch_provider` | src-tauri/src/commands/stepcode_account.rs:59 | src/lib/api/stepcodeAccount.ts:24 |

#### 3.1.2 上游 409 条命令按后端实现文件分组汇总

| 后端定义文件 | 命令数 | 占 409 比例 | 代表命令示例 |
|---|---|---|---|
| `src-tauri/src/commands/provider.rs` | 33 | 8.1% | `get_providers`, `get_unreadable_providers`, `get_current_provider`, `add_provider`, `update_provider` 等 33 条 |
| `src-tauri/src/commands/settings.rs` | 32 | 7.8% | `get_settings`, `save_settings`, `set_app_managed`, `set_feature_enabled`, `complete_initial_setup` 等 32 条 |
| `src-tauri/src/commands/skill.rs` | 29 | 7.1% | `get_installed_skills`, `refresh_local_skill_metadata`, `get_skill_backups`, `delete_skill_backup`, `install_skill_unified` 等 29 条 |
| `src-tauri/src/commands/proxy.rs` | 25 | 6.1% | `start_proxy_server`, `stop_proxy_server`, `stop_proxy_with_restore`, `get_proxy_takeover_status`, `set_proxy_takeover_for_app` 等 25 条 |
| `src-tauri/src/commands/usage.rs` | 22 | 5.4% | `get_usage_summary`, `get_session_usage_summary`, `get_usage_summary_by_app`, `get_usage_trends`, `get_usage_first_date` 等 22 条 |
| `src-tauri/src/commands/misc.rs` | 21 | 5.1% | `open_external`, `get_init_error`, `get_migration_result`, `get_skills_migration_result`, `check_for_updates` 等 21 条 |
| `src-tauri/src/commands/import_export.rs` | 14 | 3.4% | `export_config_to_file`, `import_config_from_file`, `save_file_dialog`, `open_file_dialog`, `open_zip_file_dialog` 等 14 条 |
| `src-tauri/src/commands/openclaw.rs` | 14 | 3.4% | `import_openclaw_providers_from_live`, `get_openclaw_live_provider_ids`, `get_openclaw_live_provider`, `scan_openclaw_config_health`, `get_openclaw_default_model` 等 14 条 |
| `src-tauri/src/commands/prompt.rs` | 14 | 3.4% | `get_prompts`, `upsert_prompt`, `delete_prompt`, `enable_prompt`, `import_prompt_from_file` 等 14 条 |
| `src-tauri/src/commands/session_manager.rs` | 14 | 3.4% | `list_sessions`, `sync_session_index`, `search_session_content`, `cancel_session_content_search`, `clear_session_index` 等 14 条 |
| `src-tauri/src/commands/config.rs` | 11 | 2.7% | `get_agy_desktop_status`, `get_grokbuild_desktop_status`, `get_dsh_desktop_status`, `get_opencode_desktop_status`, `get_agy_admin_gateway_path` 等 11 条 |
| `src-tauri/src/commands/mcp.rs` | 10 | 2.4% | `get_mcp_servers`, `scan_unmanaged_mcp_servers`, `get_unreadable_mcp_servers`, `start_mcp_connectivity_checks`, `cancel_mcp_connectivity_checks` 等 10 条 |
| `src-tauri/src/commands/plugin_manager.rs` | 10 | 2.4% | `list_installed_plugins`, `list_plugin_catalog`, `list_plugin_marketplaces`, `install_plugin`, `uninstall_plugin` 等 10 条 |
| `src-tauri/src/commands/hermes.rs` | 9 | 2.2% | `import_hermes_providers_from_live`, `get_hermes_live_provider_ids`, `get_hermes_model_config`, `open_hermes_web_ui`, `launch_hermes_dashboard` 等 9 条 |
| `src-tauri/src/commands/kimi_oauth.rs` | 8 | 2.0% | `kimi_oauth_status`, `kimi_oauth_start`, `kimi_oauth_poll`, `kimi_oauth_cancel`, `kimi_oauth_remove` 等 8 条 |
| `src-tauri/src/commands/workspace.rs` | 8 | 2.0% | `read_workspace_file`, `write_workspace_file`, `list_daily_memory_files`, `read_daily_memory_file`, `write_daily_memory_file` 等 8 条 |
| `src-tauri/src/commands/auth.rs` | 7 | 1.7% | `auth_start_login`, `auth_poll_for_account`, `auth_cancel_login`, `auth_get_status`, `auth_remove_account` 等 7 条 |
| `src-tauri/src/commands/qoder_auth.rs` | 7 | 1.7% | `get_qoder_auth_status`, `start_qoder_login`, `poll_qoder_login`, `cancel_qoder_login`, `use_qoder_account` 等 7 条 |
| `src-tauri/src/commands/agy_account.rs` | 6 | 1.5% | `agy_account_quota`, `agy_account_last_quota`, `agy_account_import_current`, `agy_account_open_login_terminal`, `agy_account_open_desktop` 等 6 条 |
| `src-tauri/src/commands/omo.rs` | 6 | 1.5% | `read_omo_local_file`, `get_current_omo_provider_id`, `disable_current_omo`, `read_omo_slim_local_file`, `get_current_omo_slim_provider_id` 等 6 条 |
| `src-tauri/src/commands/profile.rs` | 6 | 1.5% | `list_profiles`, `create_profile`, `update_profile`, `delete_profile`, `clear_current_profile` 等 6 条 |
| `src-tauri/src/commands/s3_sync.rs` | 6 | 1.5% | `s3_test_connection`, `s3_sync_upload`, `s3_sync_download`, `s3_sync_save_settings`, `s3_sync_clear_settings` 等 6 条 |
| `src-tauri/src/commands/webdav_sync.rs` | 6 | 1.5% | `webdav_test_connection`, `webdav_sync_upload`, `webdav_sync_download`, `webdav_sync_save_settings`, `webdav_sync_clear_settings` 等 6 条 |
| `src-tauri/src/commands/workbuddy_account.rs` | 6 | 1.5% | `workbuddy_account_live_state`, `workbuddy_model_owners`, `workbuddy_account_import_current`, `workbuddy_account_prepare_new_login`, `workbuddy_account_open_app` 等 6 条 |
| `src-tauri/src/commands/codebuddy_account.rs` | 5 | 1.2% | `codebuddy_account_live`, `codebuddy_account_import_current`, `codebuddy_account_open_login_terminal`, `codebuddy_account_quota`, `codebuddy_account_switch_provider` |
| `src-tauri/src/commands/copilot.rs` | 5 | 1.2% | `copilot_get_models`, `copilot_get_models_for_account`, `copilot_get_usage`, `copilot_get_usage_for_account`, `copilot_cli_signed_in_account` |
| `src-tauri/src/commands/deeplink.rs` | 5 | 1.2% | `merge_deeplink_config`, `fetch_deeplink_icon`, `import_from_deeplink_unified`, `peek_pending_deeplink`, `ack_pending_deeplink` |
| `src-tauri/src/commands/dsh.rs` | 5 | 1.2% | `dsh_account_status`, `dsh_account_sign_out`, `dsh_account_login_start`, `dsh_account_login_poll`, `dsh_account_login_cancel` |
| `src-tauri/src/commands/failover.rs` | 5 | 1.2% | `get_failover_queue`, `add_to_failover_queue`, `remove_from_failover_queue`, `get_auto_failover_enabled`, `set_auto_failover_enabled` |
| `src-tauri/src/commands/global_proxy.rs` | 5 | 1.2% | `get_global_proxy_url`, `set_global_proxy_url`, `test_proxy_url`, `scan_local_proxies`, `diagnose_ip` |
| `src-tauri/src/tray_panel.rs` | 5 | 1.2% | `tray_panel_state`, `tray_panel_placement`, `tray_panel_layout`, `tray_panel_hide`, `tray_panel_action` |
| `src-tauri/src/commands/claude_account.rs` | 4 | 1.0% | `claude_account_submit_paste`, `get_claude_account_quota`, `get_claude_default_plan`, `get_claude_login_switch` |
| `src-tauri/src/commands/custom_icon.rs` | 4 | 1.0% | `get_custom_icons`, `add_custom_icon`, `rename_custom_icon`, `delete_custom_icon` |
| `src-tauri/src/commands/grokbuild_desktop_account.rs` | 4 | 1.0% | `grokbuild_desktop_account_live_state`, `grokbuild_desktop_account_import_current`, `grokbuild_desktop_account_prepare_new_login`, `grokbuild_desktop_account_open_app` |
| `src-tauri/src/commands/stepcode_account.rs` | 4 | 1.0% | `stepcode_account_live`, `stepcode_account_import_current`, `stepcode_account_quota`, `stepcode_account_switch_provider` |
| `src-tauri/src/commands/copilot_vscode.rs` | 3 | 0.7% | `get_copilot_vscode_targets`, `get_copilot_vscode_sync_status`, `sync_copilot_vscode` |
| `src-tauri/src/commands/model_fetch.rs` | 3 | 0.7% | `fetch_models_for_config`, `get_agy_models`, `get_opencode_models` |
| `src-tauri/src/commands/pi.rs` | 3 | 0.7% | `get_pi_current_state`, `update_pi_provider_usage_script`, `get_pi_session_discovery` |
| `src-tauri/src/commands/plugin.rs` | 3 | 0.7% | `apply_claude_plugin_config`, `apply_claude_onboarding_skip`, `clear_claude_onboarding_skip` |
| `src-tauri/src/commands/codex_oauth.rs` | 2 | 0.5% | `get_codex_oauth_quota`, `get_codex_oauth_models` |
| `src-tauri/src/commands/desktop_app.rs` | 2 | 0.5% | `get_desktop_app_status`, `restart_desktop_app` |
| `src-tauri/src/commands/env.rs` | 2 | 0.5% | `check_env_conflicts`, `delete_env_vars` |
| `src-tauri/src/commands/stepcode.rs` | 2 | 0.5% | `get_stepcode_current_state`, `set_stepcode_default_model` |
| `src-tauri/src/commands/xai_oauth.rs` | 2 | 0.5% | `get_xai_oauth_models`, `get_xai_oauth_quota` |
| `src-tauri/src/commands/zcode.rs` | 2 | 0.5% | `import_zcode_providers_from_live`, `get_zcode_live_provider_ids` |
| `src-tauri/src/tray.rs` | 2 | 0.5% | `take_tray_navigation`, `tray_app_page_seen` |
| `src-tauri/src/commands/balance.rs` | 1 | 0.2% | `get_balance` |
| `src-tauri/src/commands/coding_plan.rs` | 1 | 0.2% | `get_coding_plan_quota` |
| `src-tauri/src/commands/omp.rs` | 1 | 0.2% | `get_omp_current_state` |
| `src-tauri/src/commands/qoder.rs` | 1 | 0.2% | `set_qoder_default_model` |
| `src-tauri/src/commands/stream_check.rs` | 1 | 0.2% | `stream_check_provider` |
| `src-tauri/src/commands/subscription.rs` | 1 | 0.2% | `get_subscription_quota` |
| `src-tauri/src/commands/terminal_launch.rs` | 1 | 0.2% | `open_provider_terminal` |
| `src-tauri/src/lib.rs` | 1 | 0.2% | `update_tray_menu` |

#### 3.1.3 上游 409 条 Tauri 命令全量明细（409/409 逐条列出）

列说明：`后端定义` 为扫描全量 `src-tauri/src/**/*.rs` 中 `#[tauri::command]` 标注的函数真实位置；`lib.rs 登记` 为 `generate_handler!` 宏内出现的行号；`前端调用点` 为非测试前端源码中匹配 `'cmd'`/`"cmd"`/`` `cmd` `` 字面的前两处位置（字符串字面量引用计数已排除测试文件）。

| # | 命令名（`generate_handler!` 内条目） | 后端定义（文件:行） | lib.rs 登记 | 前端调用点（非测试源码） |
|---|---|---|---|---|
| 1 | `commands::get_providers` | src-tauri/src/commands/provider.rs:31 | lib.rs:1507 | src/lib/api/providers.ts:109 |
| 2 | `commands::get_unreadable_providers` | src-tauri/src/commands/provider.rs:138 | lib.rs:1508 | src/lib/api/providers.ts:170 |
| 3 | `commands::get_current_provider` | src-tauri/src/commands/provider.rs:152 | lib.rs:1509 | src/lib/api/providers.ts:113 |
| 4 | `commands::add_provider` | src-tauri/src/commands/provider.rs:166 | lib.rs:1510 | src/lib/api/providers.ts:122 |
| 5 | `commands::update_provider` | src-tauri/src/commands/provider.rs:223 | lib.rs:1511 | src/lib/api/providers.ts:136 |
| 6 | `commands::get_provider_editor_view` | src-tauri/src/commands/provider.rs:283 | lib.rs:1512 | src/lib/api/providers.ts:155 |
| 7 | `commands::delete_provider` | src-tauri/src/commands/provider.rs:317 | lib.rs:1513 | src/lib/api/providers.ts:165 |
| 8 | `commands::retry_grok_desktop_sync` | src-tauri/src/commands/provider.rs:120 | lib.rs:1514 | src/lib/api/providers.ts:192 |
| 9 | `commands::add_provider_to_live_config` | src-tauri/src/commands/provider.rs:346 | lib.rs:1515 | src/lib/api/providers.ts:175 |
| 10 | `commands::remove_provider_from_live_config` | src-tauri/src/commands/provider.rs:361 | lib.rs:1516 | src/lib/api/providers.ts:183 |
| 11 | `commands::switch_provider` | src-tauri/src/commands/provider.rs:403 | lib.rs:1517 | src/lib/api/providers.ts:187 |
| 12 | `commands::import_default_config` | src-tauri/src/commands/provider.rs:518 | lib.rs:1518 | src/lib/api/providers.ts:196 |
| 13 | `commands::get_claude_desktop_status` | src-tauri/src/commands/provider.rs:530 | lib.rs:1519 | src/components/providers/mode/useDesktopConfigMessages.ts:8, src/lib/api/providers.ts:212 |
| 14 | `commands::get_agy_desktop_status` | src-tauri/src/commands/config.rs:193 | lib.rs:1520 | src/lib/api/settings.ts:199 |
| 15 | `commands::get_grokbuild_desktop_status` | src-tauri/src/commands/config.rs:200 | lib.rs:1521 | src/lib/api/settings.ts:203 |
| 16 | `commands::get_dsh_desktop_status` | src-tauri/src/commands/config.rs:208 | lib.rs:1522 | src/lib/api/settings.ts:207 |
| 17 | `commands::get_opencode_desktop_status` | src-tauri/src/commands/config.rs:215 | lib.rs:1523 | src/lib/api/settings.ts:211 |
| 18 | `commands::get_agy_admin_gateway_path` | src-tauri/src/commands/config.rs:224 | lib.rs:1524 | src/lib/api/settings.ts:216 |
| 19 | `commands::get_claude_desktop_default_routes` | src-tauri/src/commands/provider.rs:538 | lib.rs:1525 | src/lib/api/providers.ts:216 |
| 20 | `commands::import_claude_desktop_providers_from_claude` | src-tauri/src/commands/provider.rs:544 | lib.rs:1526 | src/lib/api/providers.ts:200 |
| 21 | `commands::ensure_claude_desktop_official_provider` | src-tauri/src/commands/provider.rs:599 | lib.rs:1527 | src/lib/api/providers.ts:204 |
| 22 | `commands::ensure_grokbuild_official_provider` | src-tauri/src/commands/provider.rs:612 | lib.rs:1528 | src/lib/api/providers.ts:208 |
| 23 | `commands::get_config_status` | src-tauri/src/commands/config.rs:12 | lib.rs:1529 | src/lib/api/settings.ts:184 |
| 24 | `commands::is_desktop_app_installed` | src-tauri/src/commands/config.rs:173 | lib.rs:1530 | src/lib/api/settings.ts:192 |
| 25 | `commands::get_desktop_app_status` | src-tauri/src/commands/desktop_app.rs:4 | lib.rs:1531 | src/lib/api/desktopApp.ts:18 |
| 26 | `commands::restart_desktop_app` | src-tauri/src/commands/desktop_app.rs:17 | lib.rs:1532 | src/lib/api/desktopApp.ts:22 |
| 27 | `commands::get_config_dir` | src-tauri/src/commands/config.rs:233 | lib.rs:1533 | src/lib/api/settings.ts:173 |
| 28 | `commands::pick_directory` | src-tauri/src/commands/config.rs:287 | lib.rs:1534 | src/lib/api/settings.ts:220, src/lib/api/settings.ts:224 |
| 29 | `commands::open_external` | src-tauri/src/commands/misc.rs:59 | lib.rs:1535 | src/components/DatabaseUpgrade.tsx:269, src/components/sessions/reader/SessionMarkdown.tsx:41 |
| 30 | `commands::get_init_error` | src-tauri/src/commands/misc.rs:134 | lib.rs:1536 | src/main.tsx:91, src/main.tsx:92 |
| 31 | `commands::get_migration_result` | src-tauri/src/commands/misc.rs:141 | lib.rs:1537 | src/App.tsx:955 |
| 32 | `commands::get_skills_migration_result` | src-tauri/src/commands/misc.rs:148 | lib.rs:1538 | src/App.tsx:974 |
| 33 | `commands::open_app_config_folder` | src-tauri/src/commands/config.rs:318 | lib.rs:1539 | src/components/DatabaseUpgrade.tsx:280, src/lib/api/settings.ts:228 |
| 34 | `commands::reveal_app_log_file` | src-tauri/src/commands/config.rs:333 | lib.rs:1540 | src/lib/api/settings.ts:232 |
| 35 | `commands::read_live_provider_settings` | src-tauri/src/commands/provider.rs:1137 | lib.rs:1541 | src/lib/api/vscode.ts:14 |
| 36 | `commands::get_settings` | src-tauri/src/commands/settings.rs:421 | lib.rs:1542 | src/lib/api/settings.ts:67 |
| 37 | `commands::save_settings` | src-tauri/src/commands/settings.rs:426 | lib.rs:1543 | src/lib/api/settings.ts:71 |
| 38 | `commands::set_app_managed` | src-tauri/src/commands/settings.rs:95 | lib.rs:1544 | src/lib/api/settings.ts:82 |
| 39 | `commands::set_feature_enabled` | src-tauri/src/commands/settings.rs:173 | lib.rs:1545 | src/lib/api/settings.ts:90 |
| 40 | `commands::complete_initial_setup` | src-tauri/src/commands/settings.rs:257 | lib.rs:1546 | src/lib/api/settings.ts:101 |
| 41 | `commands::get_apps_in_use` | src-tauri/src/commands/settings.rs:320 | lib.rs:1547 | src/lib/api/settings.ts:106 |
| 42 | `commands::has_codex_unify_history_backup` | src-tauri/src/commands/settings.rs:659 | lib.rs:1548 | src/lib/api/settings.ts:111 |
| 43 | `commands::codex_forces_multi_agent_v2` | src-tauri/src/commands/settings.rs:666 | lib.rs:1549 | src/lib/api/settings.ts:116 |
| 44 | `commands::get_codex_session_compression` | src-tauri/src/commands/settings.rs:675 | lib.rs:1550 | src/lib/api/settings.ts:121 |
| 45 | `commands::set_codex_session_compression` | src-tauri/src/commands/settings.rs:681 | lib.rs:1551 | src/lib/api/settings.ts:126 |
| 46 | `commands::get_codex_sessions_disk_usage` | src-tauri/src/commands/settings.rs:695 | lib.rs:1552 | src/lib/api/settings.ts:131 |
| 47 | `commands::restore_codex_unified_history` | src-tauri/src/commands/settings.rs:706 | lib.rs:1553 | src/lib/api/settings.ts:136 |
| 48 | `commands::get_rectifier_config` | src-tauri/src/commands/settings.rs:1194 | lib.rs:1554 | src/lib/api/settings.ts:516 |
| 49 | `commands::set_rectifier_config` | src-tauri/src/commands/settings.rs:1201 | lib.rs:1555 | src/lib/api/settings.ts:520 |
| 50 | `commands::get_optimizer_config` | src-tauri/src/commands/settings.rs:1210 | lib.rs:1556 | src/lib/api/settings.ts:524 |
| 51 | `commands::set_optimizer_config` | src-tauri/src/commands/settings.rs:1217 | lib.rs:1557 | src/lib/api/settings.ts:528 |
| 52 | `commands::get_privacy_filter_config` | src-tauri/src/commands/settings.rs:1226 | lib.rs:1558 | src/lib/api/settings.ts:532 |
| 53 | `commands::set_privacy_filter_config` | src-tauri/src/commands/settings.rs:1235 | lib.rs:1559 | src/lib/api/settings.ts:536 |
| 54 | `commands::get_privacy_filter_builtin_rules` | src-tauri/src/commands/settings.rs:1255 | lib.rs:1560 | src/lib/api/settings.ts:540 |
| 55 | `commands::preview_privacy_filter` | src-tauri/src/commands/settings.rs:1263 | lib.rs:1561 | src/lib/api/settings.ts:548 |
| 56 | `commands::get_log_config` | src-tauri/src/commands/settings.rs:1278 | lib.rs:1562 | src/lib/api/settings.ts:556 |
| 57 | `commands::set_log_config` | src-tauri/src/commands/settings.rs:1285 | lib.rs:1563 | src/lib/api/settings.ts:560 |
| 58 | `commands::restart_app` | src-tauri/src/commands/settings.rs:732 | lib.rs:1564 | src/lib/api/settings.ts:140 |
| 59 | `commands::install_update_and_restart` | src-tauri/src/commands/settings.rs:755 | lib.rs:1565 | src/components/DatabaseUpgrade.tsx:102, src/lib/api/settings.ts:144 |
| 60 | `commands::get_auto_update_status` | src-tauri/src/commands/settings.rs:853 | lib.rs:1566 | src/lib/api/settings.ts:148 |
| 61 | `commands::download_app_update` | src-tauri/src/commands/settings.rs:863 | lib.rs:1567 | src/lib/api/settings.ts:153 |
| 62 | `commands::check_app_update_available` | src-tauri/src/commands/settings.rs:878 | lib.rs:1568 | src/components/DatabaseUpgrade.tsx:66 |
| 63 | `commands::check_for_updates` | src-tauri/src/commands/misc.rs:84 | lib.rs:1569 | src/lib/api/settings.ts:157 |
| 64 | `commands::open_portable_update_download` | src-tauri/src/commands/misc.rs:114 | lib.rs:1570 | src/lib/api/settings.ts:161 |
| 65 | `commands::is_portable_mode` | src-tauri/src/commands/misc.rs:127 | lib.rs:1571 | src/lib/api/settings.ts:165 |
| 66 | `commands::copy_text_to_clipboard` | src-tauri/src/commands/misc.rs:68 | lib.rs:1572 | src/lib/clipboard.ts:5 |
| 67 | `commands::list_installed_plugins` | src-tauri/src/commands/plugin_manager.rs:21 | lib.rs:1573 | src/lib/api/plugins.ts:160 |
| 68 | `commands::list_plugin_catalog` | src-tauri/src/commands/plugin_manager.rs:26 | lib.rs:1574 | src/lib/api/plugins.ts:163 |
| 69 | `commands::list_plugin_marketplaces` | src-tauri/src/commands/plugin_manager.rs:31 | lib.rs:1575 | src/lib/api/plugins.ts:165 |
| 70 | `commands::install_plugin` | src-tauri/src/commands/plugin_manager.rs:36 | lib.rs:1576 | src/lib/api/plugins.ts:167 |
| 71 | `commands::uninstall_plugin` | src-tauri/src/commands/plugin_manager.rs:41 | lib.rs:1577 | src/lib/api/plugins.ts:169 |
| 72 | `commands::set_plugin_enabled` | src-tauri/src/commands/plugin_manager.rs:51 | lib.rs:1578 | src/lib/api/plugins.ts:171 |
| 73 | `commands::update_plugin` | src-tauri/src/commands/plugin_manager.rs:62 | lib.rs:1579 | src/lib/api/plugins.ts:173 |
| 74 | `commands::add_plugin_marketplace` | src-tauri/src/commands/plugin_manager.rs:72 | lib.rs:1580 | src/lib/api/plugins.ts:175 |
| 75 | `commands::remove_plugin_marketplace` | src-tauri/src/commands/plugin_manager.rs:80 | lib.rs:1581 | src/lib/api/plugins.ts:177 |
| 76 | `commands::refresh_plugin_marketplaces` | src-tauri/src/commands/plugin_manager.rs:88 | lib.rs:1582 | src/lib/api/plugins.ts:179 |
| 77 | `commands::apply_claude_plugin_config` | src-tauri/src/commands/plugin.rs:5 | lib.rs:1583 | src/lib/api/settings.ts:247 |
| 78 | `commands::apply_claude_onboarding_skip` | src-tauri/src/commands/plugin.rs:15 | lib.rs:1584 | src/lib/api/settings.ts:251 |
| 79 | `commands::clear_claude_onboarding_skip` | src-tauri/src/commands/plugin.rs:21 | lib.rs:1585 | src/lib/api/settings.ts:255 |
| 80 | `commands::queryProviderUsage` | src-tauri/src/commands/provider.rs:759 | lib.rs:1587 | src/lib/api/usage.ts:28 |
| 81 | `commands::testUsageScript` | src-tauri/src/commands/provider.rs:1108 | lib.rs:1588 | src/lib/api/usage.ts:42 |
| 82 | `commands::get_subscription_quota` | src-tauri/src/commands/subscription.rs:19 | lib.rs:1590 | src/config/appSpecs.ts:45, src/lib/api/subscription.ts:14 |
| 83 | `commands::get_codex_oauth_quota` | src-tauri/src/commands/codex_oauth.rs:32 | lib.rs:1591 | src/lib/api/subscription.ts:16 |
| 84 | `commands::get_codex_oauth_models` | src-tauri/src/commands/codex_oauth.rs:193 | lib.rs:1592 | src/lib/api/model-fetch.ts:169 |
| 85 | `commands::get_xai_oauth_models` | src-tauri/src/commands/xai_oauth.rs:168 | lib.rs:1593 | src/lib/api/model-fetch.ts:178 |
| 86 | `commands::get_xai_oauth_quota` | src-tauri/src/commands/xai_oauth.rs:145 | lib.rs:1594 | src/lib/api/subscription.ts:18 |
| 87 | `commands::get_coding_plan_quota` | src-tauri/src/commands/coding_plan.rs:4 | lib.rs:1595 | src/lib/api/subscription.ts:51 |
| 88 | `commands::get_balance` | src-tauri/src/commands/balance.rs:4 | lib.rs:1596 | src/lib/api/subscription.ts:64 |
| 89 | `commands::get_mcp_servers` | src-tauri/src/commands/mcp.rs:45 | lib.rs:1598 | src/lib/api/mcp.ts:50 |
| 90 | `commands::scan_unmanaged_mcp_servers` | src-tauri/src/commands/mcp.rs:61 | lib.rs:1599 | src/lib/api/mcp.ts:24 |
| 91 | `commands::get_unreadable_mcp_servers` | src-tauri/src/commands/mcp.rs:53 | lib.rs:1600 | src/lib/api/mcp.ts:55 |
| 92 | `commands::start_mcp_connectivity_checks` | src-tauri/src/commands/mcp.rs:14 | lib.rs:1601 | src/lib/api/mcp.ts:32 |
| 93 | `commands::cancel_mcp_connectivity_checks` | src-tauri/src/commands/mcp.rs:33 | lib.rs:1602 | src/lib/api/mcp.ts:39 |
| 94 | `commands::upsert_mcp_server` | src-tauri/src/commands/mcp.rs:71 | lib.rs:1603 | src/lib/api/mcp.ts:62 |
| 95 | `commands::delete_mcp_server` | src-tauri/src/commands/mcp.rs:79 | lib.rs:1604 | src/lib/api/mcp.ts:69 |
| 96 | `commands::toggle_mcp_app` | src-tauri/src/commands/mcp.rs:85 | lib.rs:1605 | src/lib/api/mcp.ts:80 |
| 97 | `commands::import_mcp_from_apps` | src-tauri/src/commands/mcp.rs:98 | lib.rs:1606 | src/lib/api/mcp.ts:88 |
| 98 | `commands::resync_mcp_to_apps` | src-tauri/src/commands/mcp.rs:111 | lib.rs:1607 | src/lib/api/mcp.ts:96 |
| 99 | `commands::get_prompts` | src-tauri/src/commands/prompt.rs:18 | lib.rs:1609 | src/lib/api/prompts.ts:36 |
| 100 | `commands::upsert_prompt` | src-tauri/src/commands/prompt.rs:27 | lib.rs:1610 | src/lib/api/prompts.ts:40 |
| 101 | `commands::delete_prompt` | src-tauri/src/commands/prompt.rs:38 | lib.rs:1611 | src/lib/api/prompts.ts:44 |
| 102 | `commands::enable_prompt` | src-tauri/src/commands/prompt.rs:48 | lib.rs:1612 | src/lib/api/prompts.ts:48 |
| 103 | `commands::import_prompt_from_file` | src-tauri/src/commands/prompt.rs:58 | lib.rs:1613 | src/lib/api/prompts.ts:52 |
| 104 | `commands::get_current_prompt_file_content` | src-tauri/src/commands/prompt.rs:67 | lib.rs:1614 | src/lib/api/prompts.ts:56 |
| 105 | `commands::get_prompt_file_location` | src-tauri/src/commands/prompt.rs:81 | lib.rs:1615 | src/lib/api/prompts.ts:60 |
| 106 | `commands::open_prompt_folder` | src-tauri/src/commands/prompt.rs:92 | lib.rs:1616 | src/lib/api/prompts.ts:64 |
| 107 | `commands::get_pi_prompt_file` | src-tauri/src/commands/prompt.rs:113 | lib.rs:1617 | src/lib/api/prompts.ts:68 |
| 108 | `commands::replace_pi_prompt_file` | src-tauri/src/commands/prompt.rs:118 | lib.rs:1618 | src/lib/api/prompts.ts:76 |
| 109 | `commands::delete_pi_prompt_file` | src-tauri/src/commands/prompt.rs:128 | lib.rs:1619 | src/lib/api/prompts.ts:87 |
| 110 | `commands::list_pi_prompt_templates` | src-tauri/src/commands/prompt.rs:136 | lib.rs:1620 | src/lib/api/prompts.ts:91 |
| 111 | `commands::upsert_pi_prompt_template` | src-tauri/src/commands/prompt.rs:141 | lib.rs:1621 | src/lib/api/prompts.ts:100 |
| 112 | `commands::delete_pi_prompt_template` | src-tauri/src/commands/prompt.rs:152 | lib.rs:1622 | src/lib/api/prompts.ts:112 |
| 113 | `commands::get_pi_current_state` | src-tauri/src/commands/pi.rs:12 | lib.rs:1624 | src/lib/api/pi.ts:31（模板 ``get_${app}_current_state`` 动态拼接，覆盖 pi/omp/stepcode） |
| 114 | `commands::set_qoder_default_model` | src-tauri/src/commands/qoder.rs:11 | lib.rs:1625 | src/lib/api/qoder.ts:86 |
| 115 | `commands::get_qoder_auth_status` | src-tauri/src/commands/qoder_auth.rs:220 | lib.rs:1626 | src/lib/api/qoder.ts:69 |
| 116 | `commands::start_qoder_login` | src-tauri/src/commands/qoder_auth.rs:457 | lib.rs:1627 | src/lib/api/qoder.ts:74 |
| 117 | `commands::poll_qoder_login` | src-tauri/src/commands/qoder_auth.rs:533 | lib.rs:1628 | src/lib/api/qoder.ts:76 |
| 118 | `commands::cancel_qoder_login` | src-tauri/src/commands/qoder_auth.rs:546 | lib.rs:1629 | src/lib/api/qoder.ts:78 |
| 119 | `commands::use_qoder_account` | src-tauri/src/commands/qoder_auth.rs:229 | lib.rs:1630 | src/lib/api/qoder.ts:80 |
| 120 | `commands::delete_qoder_account` | src-tauri/src/commands/qoder_auth.rs:285 | lib.rs:1631 | src/lib/api/qoder.ts:83 |
| 121 | `commands::import_current_qoder_account` | src-tauri/src/commands/qoder_auth.rs:562 | lib.rs:1632 | src/lib/api/qoder.ts:72 |
| 122 | `commands::update_pi_provider_usage_script` | src-tauri/src/commands/pi.rs:22 | lib.rs:1633 | src/lib/api/pi.ts:39 |
| 123 | `commands::get_pi_session_discovery` | src-tauri/src/commands/pi.rs:37 | lib.rs:1634 | src/lib/api/pi.ts:47 |
| 124 | `commands::get_omp_current_state` | src-tauri/src/commands/omp.rs:25 | lib.rs:1636 | src/lib/api/pi.ts:31（模板 ``get_${app}_current_state`` 动态拼接，覆盖 pi/omp/stepcode） |
| 125 | `commands::get_stepcode_current_state` | src-tauri/src/commands/stepcode.rs:51 | lib.rs:1638 | src/lib/api/pi.ts:31（模板 ``get_${app}_current_state`` 动态拼接，覆盖 pi/omp/stepcode） |
| 126 | `commands::set_stepcode_default_model` | src-tauri/src/commands/stepcode.rs:61 | lib.rs:1639 | src/lib/api/pi.ts:54 |
| 127 | `commands::list_profiles` | src-tauri/src/commands/profile.rs:102 | lib.rs:1641 | src/lib/api/profiles.ts:62 |
| 128 | `commands::create_profile` | src-tauri/src/commands/profile.rs:144 | lib.rs:1642 | src/lib/api/profiles.ts:69 |
| 129 | `commands::update_profile` | src-tauri/src/commands/profile.rs:157 | lib.rs:1643 | src/lib/api/profiles.ts:80 |
| 130 | `commands::delete_profile` | src-tauri/src/commands/profile.rs:173 | lib.rs:1644 | src/lib/api/profiles.ts:92 |
| 131 | `commands::clear_current_profile` | src-tauri/src/commands/profile.rs:178 | lib.rs:1645 | src/lib/api/profiles.ts:107 |
| 132 | `commands::apply_profile` | src-tauri/src/commands/profile.rs:194 | lib.rs:1646 | src/lib/api/profiles.ts:100 |
| 133 | `commands::fetch_models_for_config` | src-tauri/src/commands/model_fetch.rs:192 | lib.rs:1649 | src/lib/api/model-fetch.ts:125 |
| 134 | `commands::get_agy_models` | src-tauri/src/commands/model_fetch.rs:23 | lib.rs:1650 | src/lib/api/model-fetch.ts:145 |
| 135 | `commands::get_opencode_models` | src-tauri/src/commands/model_fetch.rs:119 | lib.rs:1651 | src/lib/api/model-fetch.ts:158 |
| 136 | `commands::test_api_endpoints` | src-tauri/src/commands/provider.rs:1143 | lib.rs:1653 | src/lib/api/vscode.ts:21 |
| 137 | `commands::get_custom_endpoints` | src-tauri/src/commands/provider.rs:1151 | lib.rs:1654 | src/lib/api/vscode.ts:31 |
| 138 | `commands::add_custom_endpoint` | src-tauri/src/commands/provider.rs:1164 | lib.rs:1655 | src/lib/api/vscode.ts:42 |
| 139 | `commands::remove_custom_endpoint` | src-tauri/src/commands/provider.rs:1178 | lib.rs:1656 | src/lib/api/vscode.ts:54 |
| 140 | `commands::get_app_config_dir_override` | src-tauri/src/commands/settings.rs:892 | lib.rs:1658 | src/lib/api/settings.ts:236 |
| 141 | `commands::set_app_config_dir_override` | src-tauri/src/commands/settings.rs:899 | lib.rs:1659 | src/lib/api/settings.ts:240 |
| 142 | `commands::update_providers_sort_order` | src-tauri/src/commands/provider.rs:1197 | lib.rs:1661 | src/lib/api/providers.ts:227 |
| 143 | `commands::export_config_to_file` | src-tauri/src/commands/import_export.rs:30 | lib.rs:1663 | src/lib/api/settings.ts:267 |
| 144 | `commands::import_config_from_file` | src-tauri/src/commands/import_export.rs:51 | lib.rs:1664 | src/lib/api/settings.ts:271 |
| 145 | `commands::webdav_test_connection` | src-tauri/src/commands/webdav_sync.rs:71 | lib.rs:1665 | src/lib/api/settings.ts:280 |
| 146 | `commands::webdav_sync_upload` | src-tauri/src/commands/webdav_sync.rs:79 | lib.rs:1666 | src/lib/api/settings.ts:289 |
| 147 | `commands::webdav_sync_download` | src-tauri/src/commands/webdav_sync.rs:88 | lib.rs:1667 | src/lib/api/settings.ts:293 |
| 148 | `commands::webdav_sync_save_settings` | src-tauri/src/commands/webdav_sync.rs:93 | lib.rs:1668 | src/lib/api/settings.ts:300 |
| 149 | `commands::webdav_sync_clear_settings` | src-tauri/src/commands/webdav_sync.rs:101 | lib.rs:1669 | src/lib/api/settings.ts:307 |
| 150 | `commands::webdav_sync_fetch_remote_info` | src-tauri/src/commands/webdav_sync.rs:106 | lib.rs:1670 | src/lib/api/settings.ts:313 |
| 151 | `commands::s3_test_connection` | src-tauri/src/commands/s3_sync.rs:68 | lib.rs:1671 | src/lib/api/settings.ts:322 |
| 152 | `commands::s3_sync_upload` | src-tauri/src/commands/s3_sync.rs:76 | lib.rs:1672 | src/lib/api/settings.ts:331 |
| 153 | `commands::s3_sync_download` | src-tauri/src/commands/s3_sync.rs:84 | lib.rs:1673 | src/lib/api/settings.ts:335 |
| 154 | `commands::s3_sync_save_settings` | src-tauri/src/commands/s3_sync.rs:89 | lib.rs:1674 | src/lib/api/settings.ts:342 |
| 155 | `commands::s3_sync_clear_settings` | src-tauri/src/commands/s3_sync.rs:97 | lib.rs:1675 | src/lib/api/settings.ts:349 |
| 156 | `commands::s3_sync_fetch_remote_info` | src-tauri/src/commands/s3_sync.rs:102 | lib.rs:1676 | src/lib/api/settings.ts:353 |
| 157 | `commands::save_file_dialog` | src-tauri/src/commands/import_export.rs:98 | lib.rs:1677 | src/lib/api/settings.ts:259 |
| 158 | `commands::open_file_dialog` | src-tauri/src/commands/import_export.rs:113 | lib.rs:1678 | src/lib/api/settings.ts:263 |
| 159 | `commands::open_zip_file_dialog` | src-tauri/src/commands/import_export.rs:126 | lib.rs:1679 | src/lib/api/skills.ts:378 |
| 160 | `commands::create_db_backup` | src-tauri/src/commands/import_export.rs:142 | lib.rs:1680 | src/lib/api/settings.ts:765 |
| 161 | `commands::list_db_backups` | src-tauri/src/commands/import_export.rs:160 | lib.rs:1681 | src/lib/api/settings.ts:769 |
| 162 | `commands::list_backup_locations` | src-tauri/src/commands/import_export.rs:221 | lib.rs:1682 | src/lib/api/settings.ts:787 |
| 163 | `commands::delete_backup_location` | src-tauri/src/commands/import_export.rs:230 | lib.rs:1683 | src/lib/api/settings.ts:792 |
| 164 | `commands::reveal_backup_location` | src-tauri/src/commands/import_export.rs:240 | lib.rs:1684 | src/lib/api/settings.ts:796 |
| 165 | `commands::restore_db_backup` | src-tauri/src/commands/import_export.rs:169 | lib.rs:1685 | src/lib/api/settings.ts:775 |
| 166 | `commands::rename_db_backup` | src-tauri/src/commands/import_export.rs:196 | lib.rs:1686 | src/lib/api/settings.ts:779 |
| 167 | `commands::delete_db_backup` | src-tauri/src/commands/import_export.rs:209 | lib.rs:1687 | src/lib/api/settings.ts:783 |
| 168 | `commands::sync_current_providers_live` | src-tauri/src/commands/import_export.rs:80 | lib.rs:1688 | src/lib/api/settings.ts:357 |
| 169 | `commands::merge_deeplink_config` | src-tauri/src/commands/deeplink.rs:24 | lib.rs:1690 | src/lib/api/deeplink.ts:124, src/utils/deepLinkConfigPreview.ts:270 |
| 170 | `commands::fetch_deeplink_icon` | src-tauri/src/commands/deeplink.rs:34 | lib.rs:1691 | src/lib/api/deeplink.ts:132, src/utils/customIcon.ts:192 |
| 171 | `commands::import_from_deeplink_unified` | src-tauri/src/commands/deeplink.rs:40 | lib.rs:1692 | src/lib/api/deeplink.ts:143 |
| 172 | `commands::peek_pending_deeplink` | src-tauri/src/commands/deeplink.rs:11 | lib.rs:1693 | src/lib/api/deeplink.ts:107 |
| 173 | `commands::ack_pending_deeplink` | src-tauri/src/commands/deeplink.rs:17 | lib.rs:1694 | src/lib/api/deeplink.ts:112 |
| 174 | `update_tray_menu` | src-tauri/src/lib.rs:387 | lib.rs:1695 | src/lib/api/providers.ts:220 |
| 175 | `commands::check_env_conflicts` | src-tauri/src/commands/env.rs:6 | lib.rs:1697 | src/lib/api/env.ts:16 |
| 176 | `commands::delete_env_vars` | src-tauri/src/commands/env.rs:12 | lib.rs:1698 | src/lib/api/env.ts:27 |
| 177 | `commands::get_installed_skills` | src-tauri/src/commands/skill.rs:36 | lib.rs:1700 | src/lib/api/skills.ts:213 |
| 178 | `commands::refresh_local_skill_metadata` | src-tauri/src/commands/skill.rs:50 | lib.rs:1701 | src/lib/api/skills.ts:218 |
| 179 | `commands::get_skill_backups` | src-tauri/src/commands/skill.rs:58 | lib.rs:1702 | src/lib/api/skills.ts:223 |
| 180 | `commands::delete_skill_backup` | src-tauri/src/commands/skill.rs:63 | lib.rs:1703 | src/lib/api/skills.ts:228 |
| 181 | `commands::install_skill_unified` | src-tauri/src/commands/skill.rs:74 | lib.rs:1704 | src/lib/api/skills.ts:236 |
| 182 | `commands::uninstall_skill_unified` | src-tauri/src/commands/skill.rs:91 | lib.rs:1705 | src/lib/api/skills.ts:241 |
| 183 | `commands::get_missing_skills` | src-tauri/src/commands/skill.rs:103 | lib.rs:1706 | src/lib/api/skills.ts:246 |
| 184 | `commands::remove_missing_skills` | src-tauri/src/commands/skill.rs:112 | lib.rs:1707 | src/lib/api/skills.ts:251 |
| 185 | `commands::restore_skill_backup` | src-tauri/src/commands/skill.rs:123 | lib.rs:1708 | src/lib/api/skills.ts:259 |
| 186 | `commands::toggle_skill_app` | src-tauri/src/commands/skill.rs:137 | lib.rs:1709 | src/lib/api/skills.ts:264 |
| 187 | `commands::scan_unmanaged_skills` | src-tauri/src/commands/skill.rs:152 | lib.rs:1710 | src/lib/api/skills.ts:269 |
| 188 | `commands::import_skills_from_apps` | src-tauri/src/commands/skill.rs:163 | lib.rs:1711 | src/lib/api/skills.ts:276 |
| 189 | `commands::discover_available_skills` | src-tauri/src/commands/skill.rs:179 | lib.rs:1712 | src/lib/api/skills.ts:284 |
| 190 | `commands::discover_repo_skills` | src-tauri/src/commands/skill.rs:194 | lib.rs:1713 | src/lib/api/skills.ts:292 |
| 191 | `commands::check_skill_updates` | src-tauri/src/commands/skill.rs:212 | lib.rs:1714 | src/lib/api/skills.ts:297 |
| 192 | `commands::resync_skills_to_apps` | src-tauri/src/commands/skill.rs:227 | lib.rs:1715 | src/lib/api/skills.ts:302 |
| 193 | `commands::update_skill` | src-tauri/src/commands/skill.rs:237 | lib.rs:1716 | src/lib/api/skills.ts:307 |
| 194 | `commands::migrate_skill_storage` | src-tauri/src/commands/skill.rs:251 | lib.rs:1717 | src/lib/api/skills.ts:314 |
| 195 | `commands::get_cc_switch_skills_dir` | src-tauri/src/commands/skill.rs:265 | lib.rs:1718 | src/lib/api/skills.ts:319 |
| 196 | `commands::open_cc_switch_skills_dir` | src-tauri/src/commands/skill.rs:271 | lib.rs:1719 | src/lib/api/skills.ts:324 |
| 197 | `commands::open_skill_dir` | src-tauri/src/commands/skill.rs:282 | lib.rs:1720 | src/lib/api/skills.ts:329 |
| 198 | `commands::search_skills_sh` | src-tauri/src/commands/skill.rs:293 | lib.rs:1721 | src/lib/api/skills.ts:337 |
| 199 | `commands::get_skill_repos` | src-tauri/src/commands/skill.rs:302 | lib.rs:1723 | src/lib/api/skills.ts:344 |
| 200 | `commands::add_skill_repo` | src-tauri/src/commands/skill.rs:307 | lib.rs:1724 | src/lib/api/skills.ts:349 |
| 201 | `commands::remove_skill_repo` | src-tauri/src/commands/skill.rs:324 | lib.rs:1725 | src/lib/api/skills.ts:354 |
| 202 | `commands::get_skill_repo_tokens` | src-tauri/src/commands/skill.rs:343 | lib.rs:1726 | src/lib/api/skills.ts:361 |
| 203 | `commands::set_skill_repo_token` | src-tauri/src/commands/skill.rs:355 | lib.rs:1727 | src/lib/api/skills.ts:366 |
| 204 | `commands::delete_skill_repo_token` | src-tauri/src/commands/skill.rs:369 | lib.rs:1728 | src/lib/api/skills.ts:371 |
| 205 | `commands::install_skills_from_zip` | src-tauri/src/commands/skill.rs:382 | lib.rs:1729 | src/lib/api/skills.ts:386 |
| 206 | `commands::set_auto_launch` | src-tauri/src/commands/settings.rs:908 | lib.rs:1731 | src/lib/api/settings.ts:380 |
| 207 | `commands::start_proxy_server` | src-tauri/src/commands/proxy.rs:34 | lib.rs:1733 | src/lib/api/proxy.ts:22 |
| 208 | `commands::stop_proxy_server` | src-tauri/src/commands/proxy.rs:45 | lib.rs:1734 | src/lib/api/proxy.ts:27 |
| 209 | `commands::stop_proxy_with_restore` | src-tauri/src/commands/proxy.rs:63 | lib.rs:1735 | src/lib/api/proxy.ts:32 |
| 210 | `commands::get_proxy_takeover_status` | src-tauri/src/commands/proxy.rs:68 | lib.rs:1736 | src/lib/api/proxy.ts:44 |
| 211 | `commands::set_proxy_takeover_for_app` | src-tauri/src/commands/proxy.rs:78 | lib.rs:1737 | src/lib/api/proxy.ts:55 |
| 212 | `commands::get_app_mode` | src-tauri/src/commands/proxy.rs:104 | lib.rs:1738 | src/lib/api/proxy.ts:74, src/types/proxy.ts:49 |
| 213 | `commands::set_proxy_route` | src-tauri/src/commands/proxy.rs:120 | lib.rs:1739 | src/lib/api/proxy.ts:69 |
| 214 | `commands::take_startup_attach_failures` | src-tauri/src/commands/proxy.rs:139 | lib.rs:1740 | src/lib/api/proxy.ts:79 |
| 215 | `tray::take_tray_navigation` | src-tauri/src/tray.rs:3920 | lib.rs:1741 | src/hooks/useTrayNavigation.ts:57 |
| 216 | `tray_panel::tray_panel_state` | src-tauri/src/tray_panel.rs:1541 | lib.rs:1742 | src/tray-panel/api.ts:155 |
| 217 | `tray_panel::tray_panel_placement` | src-tauri/src/tray_panel.rs:1554 | lib.rs:1743 | src/tray-panel/api.ts:156 |
| 218 | `tray_panel::tray_panel_layout` | src-tauri/src/tray_panel.rs:1582 | lib.rs:1744 | src/tray-panel/api.ts:158 |
| 219 | `tray_panel::tray_panel_hide` | src-tauri/src/tray_panel.rs:1622 | lib.rs:1745 | src/tray-panel/api.ts:159 |
| 220 | `tray_panel::tray_panel_action` | src-tauri/src/tray_panel.rs:1632 | lib.rs:1746 | src/tray-panel/api.ts:160 |
| 221 | `tray::tray_app_page_seen` | src-tauri/src/tray.rs:2345 | lib.rs:1747 | src/hooks/useTrayNavigation.ts:95 |
| 222 | `commands::exit_proxy_apps_in_mode` | src-tauri/src/commands/proxy.rs:146 | lib.rs:1748 | src/lib/api/proxy.ts:85 |
| 223 | `commands::get_proxy_status` | src-tauri/src/commands/proxy.rs:230 | lib.rs:1749 | src/lib/api/proxy.ts:37 |
| 224 | `commands::get_global_proxy_config` | src-tauri/src/commands/proxy.rs:240 | lib.rs:1751 | src/lib/api/proxy.ts:136 |
| 225 | `commands::update_global_proxy_config` | src-tauri/src/commands/proxy.rs:254 | lib.rs:1752 | src/lib/api/proxy.ts:141 |
| 226 | `commands::get_proxy_client_host` | src-tauri/src/commands/proxy.rs:267 | lib.rs:1753 | src/lib/api/proxy.ts:146 |
| 227 | `commands::set_proxy_client_host` | src-tauri/src/commands/proxy.rs:276 | lib.rs:1754 | src/lib/api/proxy.ts:151 |
| 228 | `commands::get_proxy_config_for_app` | src-tauri/src/commands/proxy.rs:297 | lib.rs:1755 | src/lib/api/proxy.ts:156 |
| 229 | `commands::update_proxy_config_for_app` | src-tauri/src/commands/proxy.rs:310 | lib.rs:1756 | src/lib/api/proxy.ts:161 |
| 230 | `commands::get_pricing_model_source` | src-tauri/src/commands/proxy.rs:350 | lib.rs:1757 | src/lib/api/proxy.ts:168 |
| 231 | `commands::set_pricing_model_source` | src-tauri/src/commands/proxy.rs:376 | lib.rs:1758 | src/lib/api/proxy.ts:173 |
| 232 | `commands::get_proxy_stack` | src-tauri/src/commands/proxy.rs:155 | lib.rs:1759 | src/lib/api/proxy.ts:92 |
| 233 | `commands::set_proxy_stack_member` | src-tauri/src/commands/proxy.rs:191 | lib.rs:1760 | src/lib/api/proxy.ts:102 |
| 234 | `commands::set_proxy_stack_role_bindings` | src-tauri/src/commands/proxy.rs:210 | lib.rs:1761 | src/lib/api/proxy.ts:111 |
| 235 | `commands::adopt_codex_stack_catalog` | src-tauri/src/commands/proxy.rs:223 | lib.rs:1762 | src/lib/api/proxy.ts:117 |
| 236 | `commands::restart_codex_app_server_daemon` | src-tauri/src/commands/proxy.rs:166 | lib.rs:1763 | src/lib/api/proxy.ts:123 |
| 237 | `commands::acknowledge_codex_stale_clients` | src-tauri/src/commands/proxy.rs:178 | lib.rs:1764 | src/lib/api/proxy.ts:129 |
| 238 | `commands::get_provider_health` | src-tauri/src/commands/proxy.rs:387 | lib.rs:1766 | src/lib/api/failover.ts:12 |
| 239 | `commands::get_failover_queue` | src-tauri/src/commands/failover.rs:158 | lib.rs:1768 | src/lib/api/failover.ts:19 |
| 240 | `commands::add_to_failover_queue` | src-tauri/src/commands/failover.rs:183 | lib.rs:1769 | src/lib/api/failover.ts:24 |
| 241 | `commands::remove_from_failover_queue` | src-tauri/src/commands/failover.rs:198 | lib.rs:1770 | src/lib/api/failover.ts:32 |
| 242 | `commands::get_auto_failover_enabled` | src-tauri/src/commands/failover.rs:215 | lib.rs:1771 | src/lib/api/failover.ts:37 |
| 243 | `commands::set_auto_failover_enabled` | src-tauri/src/commands/failover.rs:231 | lib.rs:1772 | src/lib/api/failover.ts:45 |
| 244 | `commands::get_usage_summary` | src-tauri/src/commands/usage.rs:28 | lib.rs:1774 | src/lib/api/usage.ts:63 |
| 245 | `commands::get_session_usage_summary` | src-tauri/src/commands/usage.rs:50 | lib.rs:1775 | src/lib/api/usage.ts:76 |
| 246 | `commands::get_usage_summary_by_app` | src-tauri/src/commands/usage.rs:63 | lib.rs:1776 | src/lib/api/usage.ts:85 |
| 247 | `commands::get_usage_trends` | src-tauri/src/commands/usage.rs:82 | lib.rs:1777 | src/components/usage/UsageHeatmap.tsx:252, src/lib/api/usage.ts:100 |
| 248 | `commands::get_usage_first_date` | src-tauri/src/commands/usage.rs:104 | lib.rs:1778 | src/lib/api/usage.ts:115 |
| 249 | `commands::get_provider_stats` | src-tauri/src/commands/usage.rs:121 | lib.rs:1779 | src/lib/api/usage.ts:129 |
| 250 | `commands::get_model_stats` | src-tauri/src/commands/usage.rs:142 | lib.rs:1780 | src/lib/api/usage.ts:145 |
| 251 | `commands::get_request_logs` | src-tauri/src/commands/usage.rs:163 | lib.rs:1781 | src/lib/api/usage.ts:159 |
| 252 | `commands::get_request_detail` | src-tauri/src/commands/usage.rs:176 | lib.rs:1782 | src/lib/api/usage.ts:167 |
| 253 | `commands::export_usage_data` | src-tauri/src/commands/usage.rs:186 | lib.rs:1783 | src/lib/api/usage.ts:179 |
| 254 | `commands::get_model_pricing` | src-tauri/src/commands/usage.rs:247 | lib.rs:1784 | src/lib/api/usage.ts:183 |
| 255 | `commands::update_model_pricing` | src-tauri/src/commands/usage.rs:305 | lib.rs:1785 | src/lib/api/usage.ts:194 |
| 256 | `commands::delete_model_pricing` | src-tauri/src/commands/usage.rs:385 | lib.rs:1786 | src/lib/api/usage.ts:230 |
| 257 | `commands::get_models_dev_sync_config` | src-tauri/src/commands/usage.rs:332 | lib.rs:1787 | src/lib/api/usage.ts:205 |
| 258 | `commands::save_models_dev_sync_config` | src-tauri/src/commands/usage.rs:343 | lib.rs:1788 | src/lib/api/usage.ts:211 |
| 259 | `commands::record_models_dev_sync_result` | src-tauri/src/commands/usage.rs:354 | lib.rs:1789 | src/lib/api/usage.ts:222 |
| 260 | `commands::fetch_models_dev` | src-tauri/src/commands/usage.rs:373 | lib.rs:1790 | src/lib/modelsDev.ts:59 |
| 261 | `commands::fetch_modelinfo_dev` | src-tauri/src/commands/usage.rs:379 | lib.rs:1791 | src/lib/modelInfoDev.ts:121 |
| 262 | `commands::sync_session_usage` | src-tauri/src/commands/usage.rs:399 | lib.rs:1793 | src/lib/api/usage.ts:235 |
| 263 | `commands::get_grok_desktop_usage_status` | src-tauri/src/commands/settings.rs:302 | lib.rs:1794 | src/lib/api/usage.ts:244 |
| 264 | `commands::set_grok_desktop_usage_enabled` | src-tauri/src/commands/settings.rs:311 | lib.rs:1795 | src/lib/api/usage.ts:249 |
| 265 | `commands::rebuild_codex_usage` | src-tauri/src/commands/usage.rs:432 | lib.rs:1796 | src/lib/api/usage.ts:253 |
| 266 | `commands::get_session_usage_last_sync` | src-tauri/src/commands/usage.rs:416 | lib.rs:1797 | src/lib/api/usage.ts:240 |
| 267 | `commands::fetch_exchange_rates` | src-tauri/src/commands/usage.rs:452 | lib.rs:1798 | src/types.ts:438, src/lib/api/usage.ts:258 |
| 268 | `commands::stream_check_provider` | src-tauri/src/commands/stream_check.rs:15 | lib.rs:1800 | src/lib/api/connectivity-check.ts:38 |
| 269 | `commands::list_sessions` | src-tauri/src/commands/session_manager.rs:17 | lib.rs:1802 | src/lib/api/sessions.ts:42 |
| 270 | `commands::sync_session_index` | src-tauri/src/commands/session_manager.rs:27 | lib.rs:1803 | src/lib/api/sessions.ts:47 |
| 271 | `commands::search_session_content` | src-tauri/src/commands/session_manager.rs:42 | lib.rs:1804 | src/lib/api/sessions.ts:67 |
| 272 | `commands::cancel_session_content_search` | src-tauri/src/commands/session_manager.rs:36 | lib.rs:1805 | src/lib/api/sessions.ts:60 |
| 273 | `commands::clear_session_index` | src-tauri/src/commands/session_manager.rs:65 | lib.rs:1806 | src/lib/api/sessions.ts:80 |
| 274 | `commands::get_session_messages` | src-tauri/src/commands/session_manager.rs:74 | lib.rs:1807 | src/lib/api/sessions.ts:87 |
| 275 | `commands::stream_session_messages` | src-tauri/src/commands/session_manager.rs:93 | lib.rs:1808 | src/lib/api/sessions.ts:101 |
| 276 | `commands::get_session_block_content` | src-tauri/src/commands/session_manager.rs:140 | lib.rs:1809 | src/lib/api/sessions.ts:115 |
| 277 | `commands::get_session_image` | src-tauri/src/commands/session_manager.rs:158 | lib.rs:1810 | src/lib/api/sessions.ts:130 |
| 278 | `commands::reveal_session_path` | src-tauri/src/commands/session_manager.rs:173 | lib.rs:1811 | src/components/sessions/reader/PathChip.tsx:97 |
| 279 | `commands::export_session_markdown` | src-tauri/src/commands/session_manager.rs:320 | lib.rs:1812 | src/lib/api/sessions.ts:142 |
| 280 | `commands::delete_session` | src-tauri/src/commands/session_manager.rs:292 | lib.rs:1813 | src/lib/api/sessions.ts:147 |
| 281 | `commands::delete_sessions` | src-tauri/src/commands/session_manager.rs:309 | lib.rs:1814 | src/lib/api/sessions.ts:157 |
| 282 | `commands::launch_session_terminal` | src-tauri/src/commands/session_manager.rs:219 | lib.rs:1815 | src/lib/api/sessions.ts:166 |
| 283 | `commands::get_tool_versions` | src-tauri/src/commands/misc.rs:447 | lib.rs:1816 | src/lib/api/settings.ts:417 |
| 284 | `commands::run_tool_lifecycle_action` | src-tauri/src/commands/misc.rs:1479 | lib.rs:1817 | src/lib/api/settings.ts:437 |
| 285 | `commands::get_install_manager_availability` | src-tauri/src/commands/misc.rs:1118 | lib.rs:1818 | src/lib/api/settings.ts:423 |
| 286 | `commands::prepare_tool_uninstall` | src-tauri/src/commands/misc.rs:570 | lib.rs:1819 | src/lib/api/settings.ts:456 |
| 287 | `commands::probe_tool_installations` | src-tauri/src/commands/misc.rs:2978 | lib.rs:1820 | src/lib/api/settings.ts:467 |
| 288 | `commands::list_tool_installations` | src-tauri/src/commands/misc.rs:3166 | lib.rs:1821 | src/lib/api/settings.ts:498 |
| 289 | `commands::get_tool_installation_reports` | src-tauri/src/commands/misc.rs:3192 | lib.rs:1822 | src/lib/api/settings.ts:491 |
| 290 | `commands::get_preferred_tool_installation` | src-tauri/src/commands/misc.rs:3310 | lib.rs:1823 | src/lib/api/settings.ts:504 |
| 291 | `commands::set_preferred_tool_installation` | src-tauri/src/commands/misc.rs:3319 | lib.rs:1824 | src/lib/api/settings.ts:512 |
| 292 | `commands::get_tool_installation_updates` | src-tauri/src/commands/misc.rs:610 | lib.rs:1825 | src/lib/api/settings.ts:481 |
| 293 | `commands::get_official_claude_desktop_installation` | src-tauri/src/commands/misc.rs:3398 | lib.rs:1826 | src/lib/api/settings.ts:385 |
| 294 | `commands::get_official_workbuddy_installation` | src-tauri/src/commands/misc.rs:3404 | lib.rs:1827 | src/lib/api/settings.ts:391 |
| 295 | `commands::open_provider_terminal` | src-tauri/src/commands/terminal_launch.rs:227 | lib.rs:1829 | src/lib/api/providers.ts:260 |
| 296 | `commands::get_universal_providers` | src-tauri/src/commands/provider.rs:1236 | lib.rs:1831 | src/lib/api/providers.ts:359 |
| 297 | `commands::upsert_universal_provider` | src-tauri/src/commands/provider.rs:1260 | lib.rs:1832 | src/lib/api/providers.ts:366 |
| 298 | `commands::delete_universal_provider` | src-tauri/src/commands/provider.rs:1277 | lib.rs:1833 | src/lib/api/providers.ts:373 |
| 299 | `commands::sync_universal_provider` | src-tauri/src/commands/provider.rs:1294 | lib.rs:1834 | src/lib/api/providers.ts:380 |
| 300 | `commands::get_custom_icons` | src-tauri/src/commands/custom_icon.rs:11 | lib.rs:1836 | src/lib/api/customIcons.ts:19 |
| 301 | `commands::add_custom_icon` | src-tauri/src/commands/custom_icon.rs:16 | lib.rs:1837 | src/lib/api/customIcons.ts:23 |
| 302 | `commands::rename_custom_icon` | src-tauri/src/commands/custom_icon.rs:28 | lib.rs:1838 | src/lib/api/customIcons.ts:27 |
| 303 | `commands::delete_custom_icon` | src-tauri/src/commands/custom_icon.rs:40 | lib.rs:1839 | src/lib/api/customIcons.ts:31 |
| 304 | `commands::import_zcode_providers_from_live` | src-tauri/src/commands/zcode.rs:19 | lib.rs:1841 | src/lib/api/providers.ts:290 |
| 305 | `commands::get_zcode_live_provider_ids` | src-tauri/src/commands/zcode.rs:26 | lib.rs:1842 | src/lib/api/providers.ts:297 |
| 306 | `commands::import_opencode_providers_from_live` | src-tauri/src/commands/provider.rs:1311 | lib.rs:1844 | src/lib/api/providers.ts:275 |
| 307 | `commands::get_opencode_live_provider_ids` | src-tauri/src/commands/provider.rs:1321 | lib.rs:1845 | src/lib/api/providers.ts:283 |
| 308 | `commands::get_opencode_default_model` | src-tauri/src/commands/provider.rs:1327 | lib.rs:1846 | src/lib/api/providers.ts:302 |
| 309 | `commands::set_opencode_default_model` | src-tauri/src/commands/provider.rs:1332 | lib.rs:1847 | src/lib/api/providers.ts:306 |
| 310 | `commands::import_openclaw_providers_from_live` | src-tauri/src/commands/openclaw.rs:18 | lib.rs:1849 | src/lib/api/providers.ts:330 |
| 311 | `commands::get_openclaw_live_provider_ids` | src-tauri/src/commands/openclaw.rs:29 | lib.rs:1850 | src/lib/api/providers.ts:314 |
| 312 | `commands::get_openclaw_live_provider` | src-tauri/src/commands/openclaw.rs:35 | lib.rs:1851 | src/lib/api/openclaw.ts:119 |
| 313 | `commands::scan_openclaw_config_health` | src-tauri/src/commands/openclaw.rs:43 | lib.rs:1852 | src/lib/api/openclaw.ts:113 |
| 314 | `commands::get_openclaw_default_model` | src-tauri/src/commands/openclaw.rs:54 | lib.rs:1853 | src/lib/api/openclaw.ts:29 |
| 315 | `commands::set_openclaw_default_model` | src-tauri/src/commands/openclaw.rs:61 | lib.rs:1854 | src/lib/api/openclaw.ts:38 |
| 316 | `commands::get_openclaw_model_catalog` | src-tauri/src/commands/openclaw.rs:69 | lib.rs:1855 | src/lib/api/openclaw.ts:48 |
| 317 | `commands::set_openclaw_model_catalog` | src-tauri/src/commands/openclaw.rs:76 | lib.rs:1856 | src/lib/api/openclaw.ts:57 |
| 318 | `commands::get_openclaw_agents_defaults` | src-tauri/src/commands/openclaw.rs:84 | lib.rs:1857 | src/lib/api/openclaw.ts:64 |
| 319 | `commands::set_openclaw_agents_defaults` | src-tauri/src/commands/openclaw.rs:91 | lib.rs:1858 | src/lib/api/openclaw.ts:73 |
| 320 | `commands::get_openclaw_env` | src-tauri/src/commands/openclaw.rs:103 | lib.rs:1859 | src/lib/api/openclaw.ts:84 |
| 321 | `commands::set_openclaw_env` | src-tauri/src/commands/openclaw.rs:109 | lib.rs:1860 | src/lib/api/openclaw.ts:91 |
| 322 | `commands::get_openclaw_tools` | src-tauri/src/commands/openclaw.rs:121 | lib.rs:1861 | src/lib/api/openclaw.ts:102 |
| 323 | `commands::set_openclaw_tools` | src-tauri/src/commands/openclaw.rs:127 | lib.rs:1862 | src/lib/api/openclaw.ts:109 |
| 324 | `commands::import_hermes_providers_from_live` | src-tauri/src/commands/hermes.rs:23 | lib.rs:1864 | src/lib/api/providers.ts:338 |
| 325 | `commands::get_hermes_live_provider_ids` | src-tauri/src/commands/hermes.rs:34 | lib.rs:1865 | src/lib/api/providers.ts:322 |
| 326 | `commands::get_hermes_model_config` | src-tauri/src/commands/hermes.rs:45 | lib.rs:1866 | src/lib/api/hermes.ts:20 |
| 327 | `commands::open_hermes_web_ui` | src-tauri/src/commands/hermes.rs:93 | lib.rs:1867 | src/hooks/useHermes.ts:17, src/lib/api/hermes.ts:28 |
| 328 | `commands::launch_hermes_dashboard` | src-tauri/src/commands/hermes.rs:131 | lib.rs:1868 | src/lib/api/hermes.ts:33 |
| 329 | `commands::get_hermes_memory` | src-tauri/src/commands/hermes.rs:54 | lib.rs:1869 | src/lib/api/hermes.ts:41 |
| 330 | `commands::set_hermes_memory` | src-tauri/src/commands/hermes.rs:59 | lib.rs:1870 | src/lib/api/hermes.ts:46 |
| 331 | `commands::get_hermes_memory_limits` | src-tauri/src/commands/hermes.rs:64 | lib.rs:1871 | src/lib/api/hermes.ts:54 |
| 332 | `commands::set_hermes_memory_enabled` | src-tauri/src/commands/hermes.rs:69 | lib.rs:1872 | src/lib/api/hermes.ts:65 |
| 333 | `commands::get_global_proxy_url` | src-tauri/src/commands/global_proxy.rs:27 | lib.rs:1874 | src/lib/api/globalProxy.ts:33 |
| 334 | `commands::set_global_proxy_url` | src-tauri/src/commands/global_proxy.rs:49 | lib.rs:1875 | src/lib/api/globalProxy.ts:44 |
| 335 | `commands::test_proxy_url` | src-tauri/src/commands/global_proxy.rs:127 | lib.rs:1876 | src/lib/api/globalProxy.ts:59 |
| 336 | `commands::scan_local_proxies` | src-tauri/src/commands/global_proxy.rs:221 | lib.rs:1877 | src/lib/api/globalProxy.ts:72 |
| 337 | `commands::diagnose_ip` | src-tauri/src/commands/global_proxy.rs:19 | lib.rs:1878 | src/lib/api/globalProxy.ts:105 |
| 338 | `commands::set_window_theme` | src-tauri/src/commands/misc.rs:3487 | lib.rs:1880 | src/components/theme-provider.tsx:125 |
| 339 | `commands::auth_start_login` | src-tauri/src/commands/auth.rs:313 | lib.rs:1882 | src/lib/api/auth.ts:20, src/lib/api/auth.ts:88 |
| 340 | `commands::auth_poll_for_account` | src-tauri/src/commands/auth.rs:527 | lib.rs:1883 | src/lib/api/auth.ts:101 |
| 341 | `commands::auth_cancel_login` | src-tauri/src/commands/auth.rs:668 | lib.rs:1884 | src/lib/api/auth.ts:112 |
| 342 | `commands::auth_get_status` | src-tauri/src/commands/auth.rs:710 | lib.rs:1885 | src/lib/api/auth.ts:121 |
| 343 | `commands::auth_remove_account` | src-tauri/src/commands/auth.rs:914 | lib.rs:1886 | src/lib/api/auth.ts:130 |
| 344 | `commands::auth_set_default_account` | src-tauri/src/commands/auth.rs:1047 | lib.rs:1887 | src/lib/api/auth.ts:140 |
| 345 | `commands::auth_logout` | src-tauri/src/commands/auth.rs:1151 | lib.rs:1888 | src/lib/api/auth.ts:149 |
| 346 | `commands::agy_account_quota` | src-tauri/src/commands/agy_account.rs:121 | lib.rs:1889 | src/lib/api/subscription.ts:30 |
| 347 | `commands::agy_account_last_quota` | src-tauri/src/commands/agy_account.rs:143 | lib.rs:1890 | src/lib/api/subscription.ts:39 |
| 348 | `commands::agy_account_import_current` | src-tauri/src/commands/agy_account.rs:153 | lib.rs:1891 | src/lib/api/auth.ts:174 |
| 349 | `commands::agy_account_open_login_terminal` | src-tauri/src/commands/agy_account.rs:173 | lib.rs:1892 | src/lib/api/auth.ts:156 |
| 350 | `commands::agy_account_open_desktop` | src-tauri/src/commands/agy_account.rs:182 | lib.rs:1893 | src/lib/api/auth.ts:161 |
| 351 | `commands::agy_account_submit_paste` | src-tauri/src/commands/agy_account.rs:188 | lib.rs:1894 | src/lib/api/auth.ts:169 |
| 352 | `commands::workbuddy_account_live_state` | src-tauri/src/commands/workbuddy_account.rs:46 | lib.rs:1895 | src/lib/api/auth.ts:213 |
| 353 | `commands::workbuddy_model_owners` | src-tauri/src/commands/workbuddy_account.rs:37 | lib.rs:1896 | src/lib/api/providers.ts:346 |
| 354 | `commands::workbuddy_account_import_current` | src-tauri/src/commands/workbuddy_account.rs:55 | lib.rs:1897 | src/lib/api/auth.ts:220 |
| 355 | `commands::workbuddy_account_prepare_new_login` | src-tauri/src/commands/workbuddy_account.rs:86 | lib.rs:1898 | src/lib/api/auth.ts:237 |
| 356 | `commands::workbuddy_account_open_app` | src-tauri/src/commands/workbuddy_account.rs:116 | lib.rs:1899 | src/lib/api/auth.ts:248 |
| 357 | `commands::workbuddy_account_quota` | src-tauri/src/commands/workbuddy_account.rs:198 | lib.rs:1900 | src/lib/api/auth.ts:338 |
| 358 | `commands::grokbuild_desktop_account_live_state` | src-tauri/src/commands/grokbuild_desktop_account.rs:33 | lib.rs:1901 | src/lib/api/auth.ts:270 |
| 359 | `commands::grokbuild_desktop_account_import_current` | src-tauri/src/commands/grokbuild_desktop_account.rs:40 | lib.rs:1902 | src/lib/api/auth.ts:276 |
| 360 | `commands::grokbuild_desktop_account_prepare_new_login` | src-tauri/src/commands/grokbuild_desktop_account.rs:55 | lib.rs:1903 | src/lib/api/auth.ts:282 |
| 361 | `commands::grokbuild_desktop_account_open_app` | src-tauri/src/commands/grokbuild_desktop_account.rs:66 | lib.rs:1904 | src/lib/api/auth.ts:287 |
| 362 | `commands::codebuddy_account_live` | src-tauri/src/commands/codebuddy_account.rs:140 | lib.rs:1905 | src/lib/api/auth.ts:352 |
| 363 | `commands::codebuddy_account_import_current` | src-tauri/src/commands/codebuddy_account.rs:148 | lib.rs:1906 | src/lib/api/auth.ts:357 |
| 364 | `commands::codebuddy_account_open_login_terminal` | src-tauri/src/commands/codebuddy_account.rs:170 | lib.rs:1907 | src/lib/api/auth.ts:362 |
| 365 | `commands::codebuddy_account_quota` | src-tauri/src/commands/codebuddy_account.rs:218 | lib.rs:1908 | src/lib/api/auth.ts:391 |
| 366 | `commands::codebuddy_account_switch_provider` | src-tauri/src/commands/codebuddy_account.rs:196 | lib.rs:1909 | src/lib/api/auth.ts:402 |
| 367 | `commands::stepcode_account_live` | src-tauri/src/commands/stepcode_account.rs:15 | lib.rs:1910 | src/lib/api/stepcodeAccount.ts:16 |
| 368 | `commands::stepcode_account_import_current` | src-tauri/src/commands/stepcode_account.rs:22 | lib.rs:1911 | src/lib/api/stepcodeAccount.ts:20 |
| 369 | `commands::stepcode_account_quota` | src-tauri/src/commands/stepcode_account.rs:84 | lib.rs:1912 | src/lib/api/stepcodeAccount.ts:30 |
| 370 | `commands::stepcode_account_switch_provider` | src-tauri/src/commands/stepcode_account.rs:59 | lib.rs:1913 | src/lib/api/stepcodeAccount.ts:24 |
| 371 | `commands::claude_account_submit_paste` | src-tauri/src/commands/claude_account.rs:11 | lib.rs:1914 | src/lib/api/auth.ts:410 |
| 372 | `commands::get_claude_account_quota` | src-tauri/src/commands/claude_account.rs:26 | lib.rs:1915 | src/lib/api/subscription.ts:21 |
| 373 | `commands::get_claude_default_plan` | src-tauri/src/commands/claude_account.rs:48 | lib.rs:1916 | src/lib/api/subscription.ts:24 |
| 374 | `commands::get_claude_login_switch` | src-tauri/src/commands/claude_account.rs:79 | lib.rs:1917 | src/lib/api/auth.ts:424 |
| 375 | `commands::kimi_oauth_status` | src-tauri/src/commands/kimi_oauth.rs:18 | lib.rs:1918 | src/lib/api/kimiOAuth.ts:38 |
| 376 | `commands::dsh_account_status` | src-tauri/src/commands/dsh.rs:5 | lib.rs:1919 | src/lib/api/dsh.ts:51 |
| 377 | `commands::dsh_account_sign_out` | src-tauri/src/commands/dsh.rs:13 | lib.rs:1920 | src/lib/api/dsh.ts:53 |
| 378 | `commands::dsh_account_login_start` | src-tauri/src/commands/dsh.rs:19 | lib.rs:1921 | src/lib/api/dsh.ts:55 |
| 379 | `commands::dsh_account_login_poll` | src-tauri/src/commands/dsh.rs:26 | lib.rs:1922 | src/lib/api/dsh.ts:58 |
| 380 | `commands::dsh_account_login_cancel` | src-tauri/src/commands/dsh.rs:31 | lib.rs:1923 | src/lib/api/dsh.ts:60 |
| 381 | `commands::kimi_oauth_start` | src-tauri/src/commands/kimi_oauth.rs:26 | lib.rs:1924 | src/lib/api/kimiOAuth.ts:40 |
| 382 | `commands::kimi_oauth_poll` | src-tauri/src/commands/kimi_oauth.rs:35 | lib.rs:1925 | src/lib/api/kimiOAuth.ts:49 |
| 383 | `commands::kimi_oauth_cancel` | src-tauri/src/commands/kimi_oauth.rs:49 | lib.rs:1926 | src/lib/api/kimiOAuth.ts:50 |
| 384 | `commands::kimi_oauth_remove` | src-tauri/src/commands/kimi_oauth.rs:59 | lib.rs:1927 | src/lib/api/kimiOAuth.ts:53 |
| 385 | `commands::kimi_oauth_quota` | src-tauri/src/commands/kimi_oauth.rs:80 | lib.rs:1928 | src/lib/api/kimiOAuth.ts:55 |
| 386 | `commands::kimi_oauth_use_account` | src-tauri/src/commands/kimi_oauth.rs:105 | lib.rs:1929 | src/lib/api/kimiOAuth.ts:60 |
| 387 | `commands::kimi_oauth_models` | src-tauri/src/commands/kimi_oauth.rs:97 | lib.rs:1930 | src/lib/api/kimiOAuth.ts:58 |
| 388 | `commands::copilot_get_models` | src-tauri/src/commands/copilot.rs:27 | lib.rs:1932 | src/lib/api/copilot.ts:63 |
| 389 | `commands::copilot_get_models_for_account` | src-tauri/src/commands/copilot.rs:39 | lib.rs:1933 | src/lib/api/copilot.ts:135 |
| 390 | `commands::copilot_get_usage` | src-tauri/src/commands/copilot.rs:52 | lib.rs:1934 | src/lib/api/copilot.ts:104 |
| 391 | `commands::copilot_get_usage_for_account` | src-tauri/src/commands/copilot.rs:61 | lib.rs:1935 | src/lib/api/copilot.ts:149 |
| 392 | `commands::copilot_cli_signed_in_account` | src-tauri/src/commands/copilot.rs:125 | lib.rs:1936 | src/lib/api/copilot.ts:120 |
| 393 | `commands::get_copilot_vscode_targets` | src-tauri/src/commands/copilot_vscode.rs:2 | lib.rs:1938 | src/lib/api/copilotVscode.ts:11 |
| 394 | `commands::get_copilot_vscode_sync_status` | src-tauri/src/commands/copilot_vscode.rs:17 | lib.rs:1939 | src/lib/api/copilotVscode.ts:14 |
| 395 | `commands::sync_copilot_vscode` | src-tauri/src/commands/copilot_vscode.rs:9 | lib.rs:1940 | src/lib/api/copilotVscode.ts:12 |
| 396 | `commands::read_omo_local_file` | src-tauri/src/commands/omo.rs:10 | lib.rs:1942 | src/lib/api/omo.ts:5 |
| 397 | `commands::get_current_omo_provider_id` | src-tauri/src/commands/omo.rs:15 | lib.rs:1943 | src/lib/api/omo.ts:7 |
| 398 | `commands::disable_current_omo` | src-tauri/src/commands/omo.rs:23 | lib.rs:1944 | src/lib/api/omo.ts:8 |
| 399 | `commands::read_omo_slim_local_file` | src-tauri/src/commands/omo.rs:35 | lib.rs:1945 | src/lib/api/omo.ts:13 |
| 400 | `commands::get_current_omo_slim_provider_id` | src-tauri/src/commands/omo.rs:40 | lib.rs:1946 | src/lib/api/omo.ts:15 |
| 401 | `commands::disable_current_omo_slim` | src-tauri/src/commands/omo.rs:50 | lib.rs:1947 | src/lib/api/omo.ts:16 |
| 402 | `commands::read_workspace_file` | src-tauri/src/commands/workspace.rs:309 | lib.rs:1949 | src/lib/api/workspace.ts:22 |
| 403 | `commands::write_workspace_file` | src-tauri/src/commands/workspace.rs:326 | lib.rs:1950 | src/lib/api/workspace.ts:26 |
| 404 | `commands::list_daily_memory_files` | src-tauri/src/commands/workspace.rs:59 | lib.rs:1952 | src/lib/api/workspace.ts:30 |
| 405 | `commands::read_daily_memory_file` | src-tauri/src/commands/workspace.rs:118 | lib.rs:1953 | src/lib/api/workspace.ts:34 |
| 406 | `commands::write_daily_memory_file` | src-tauri/src/commands/workspace.rs:137 | lib.rs:1954 | src/lib/api/workspace.ts:38 |
| 407 | `commands::delete_daily_memory_file` | src-tauri/src/commands/workspace.rs:288 | lib.rs:1955 | src/lib/api/workspace.ts:42 |
| 408 | `commands::search_daily_memory_files` | src-tauri/src/commands/workspace.rs:193 | lib.rs:1956 | src/lib/api/workspace.ts:48 |
| 409 | `commands::open_workspace_directory` | src-tauri/src/commands/workspace.rs:345 | lib.rs:1957 | src/lib/api/workspace.ts:54 |

### 3.2 本仓 Tauri 命令与只读门禁实测结果

本报告在当前工作树上**只读执行**了两个本仓 Node 门禁脚本（未传任何写盘参数如 `--emit-ts`；全程未改仓库文件）：

- **`node scripts/check-api-contract.cjs`**：退出码 **0**（通过），输出原文：`API 契约校验通过：routes=512，call=512，server=482，invoke=529，demoRead=174，demoSimulatedWrite=53，demoBypass=1，demoCase=228，单Value参数=119，参数化=40，别名=20，桌面专属豁免=17`。
- **`node scripts/check-capabilities.cjs`**：退出码 **1**（**当前工作树下失败**），输出要点：`  - 结构体 ProviderMeta.peak_pricing 未被 capability manifest 登记（camel: peakPricing）`（`ProviderMeta.peak_pricing` 字段未登记进 capability manifest，camel 名为 `peakPricing`）。

**门禁对照结论**：
1. `check-api-contract.cjs` 通过只能证明 HTTP 路由/Tauri invoke/前端调用三者映射闭合（`routes=512, server=482, invoke=529`），且部分平台路由豁免（桌面专属豁免 17、别名 20 等）；它不证明能力字段语义已接线。
2. `check-capabilities.cjs` 有三个结构性弱点（与 FUSION 对拍测试比较）：① `gateway_hook` 字段只检查字符串非空，不验证该钩子在请求链上真被执行；② `test_name` 用正则 `/\bfn\s+.../` 收集任意 Rust 普通函数名冒充测试锚点，不要求 `#[test]`；③ 只核字段名与锚点字符串存在性，不验证前后端真实数据流闭环。且因 `peak_pricing` 未登记 manifest，**`AUTH-CENTER` 多处（如 line 1114、1176、1237、1302）宣称的“`npm run check:capabilities` 通过（93 字段 / 10 域 / 缺项 0）”在当前工作树下已不成立**（详见 §5.5）。
3. 上游对照门禁更偏行为对拍：`tests/lib/registeredCommands.test.ts`（注意真实路径在 `tests/lib/` 而非 `tests/config/`）核对注册命令与前端 API 封装；`tests/config/appSpecs.json` + `tests/config/appSpecs.test.ts` 黄金文件对拍；`tests/config/languages.json` + `languages.test.ts` / `localeParity.test.ts` / `localeCoverage.test.ts` 校验 8 语种键级一致；`tests/config/ciWorkflow.test.ts` 断言 CI 行为。

### 3.3 Deeplink 协议全景（`ccswitch://v1/import`）与本仓深链现状

- **协议形态**：scheme `ccswitch`、host `v1`、path `/import`、查询参数 `resource` 指定导入资源类型。解析器目录 `src-tauri/src/deeplink/`（11 个 `.rs` 文件，`parser.rs` 为入口，内含 `tests.rs` 单元测试）。
- **OS 与窗口接入**：`src-tauri/Cargo.toml` 依赖 `tauri-plugin-deep-link`；`src-tauri/src/lib.rs:573` `.plugin(tauri_plugin_deep_link::init())`；`lib.rs:1042-1110` 注册深链 handler 并实现**三路入口汇聚**（单实例启动 args、`on_open_url` 运行期回调、`get_current()` 冷启动拉取）。**安全闸**：链接解析后先进入待确认队列/暂存槽位（`peek_pending_deeplink` / `ack_pending_deeplink`），前端弹确认框展示风险项，**用户确认后才执行落库命令**。
- **参数硬规则**：`icon` 参数只接受内置图标名；`iconUrl` 不随链接预下载，仅在确认后由专门命令 `fetch_deeplink_icon` 走加固管线拉取（见 `CC-DLK-09`）；`apiFormat` 在解析期按目标 `app` 校验合法值；**`configUrl` 上游明确未实现并在解析期直接报错拒绝**：`src-tauri/src/deeplink/parser.rs` 抛出 `'configUrl' is not supported yet`（注释说明远程配置未实现），`deeplink/tests.rs` 有专门断言拒绝。因此本行对应的 CC-PRV-27 已移入非计数附表，不算本仓落后缺口。

**上游 Deeplink resource / 服务端 action / 参数汇总（原样取自域子报告核验汇总表，主基线行号已复核）**：

| resource | 服务端 action（命令） | 支持参数 | 备注 / 校验 |
|---|---|---|---|
| `provider` | `import_provider_from_deeplink`（`import_from_deeplink_unified` 返回 `{type:"provider",id}`） | `app`、`name`、`homepage`、`endpoint`(逗号多 URL)、`apiKey`、`model`、`notes`、`haikuModel`、`sonnetModel`、`opusModel`、`fableModel`、`apiFormat`、`icon`(内置图标名)、`iconUrl`、`config`、`configFormat`、`enabled`、`usageEnabled`、`usageScript`、`usageApiKey`、`usageBaseUrl`、`usageAccessToken`、`usageUserId`、`usageAutoInterval`；`configUrl` 拒绝 | app 白名单 18（agy/copilot/claude/claude-desktop/codex/gemini/grokbuild/opencode/openclaw/hermes/pi/mcode/kimi/dsh/omp/workbuddy/zcode/stepcode）；pi/mcode/kimi/dsh/omp/workbuddy/zcode/stepcode 必填 model；apiFormat ∈ anthropic/openai_chat/openai_responses/gemini_native；homepage/endpoint/usageBaseUrl 走 URL 白名单校验 |
| `prompt` | `import_prompt_from_deeplink`（返回 `{type:"prompt",id}`） | `app`、`name`、`content`(Base64 UTF-8)、`description`、`enabled` | app 白名单 12（claude/codex/gemini/agy/grokbuild/opencode/openclaw/hermes/pi/mcode/copilot/stepcode）；导入后未启用则先落停用，`enabled=true` 才互斥激活 |
| `mcp` | `import_mcp_from_deeplink`（返回 `{type:"mcp",importedCount,importedIds,failed}`） | `apps`(逗号多 app)、`config`(Base64 JSON)、`enabled` | app 白名单 20（含 `grok`/`grokbuild`、`workbuddy`/`work-buddy` 别名）；被拒凭据/helper 字段、环境变量引用、UNC、嵌套 `server`、非 http/https URL 一律拒绝 |
| `skill` | `import_skill_from_deeplink`（返回 `{type:"skill",key}`） | `repo`(`owner/name`)、`directory`、`branch`(默认 main)、`enabled` | repo 必须两段；branch 走 `validate_repo_ref` 防点段穿越；入库为共享仓库，按 app 安装是独立动作 |

补充说明统一导入辅助命令：除表中的各资源专属 `import_*_from_deeplink` 命令外，上游还有统一入口命令 `import_from_deeplink_unified`（前后端按 `resource` 分发，含 Feature 门控，见 `CC-DLK-15`），以及辅助命令 `merge_deeplink_config`、`peek_pending_deeplink`、`ack_pending_deeplink`、`fetch_deeplink_icon`。静态生成页为仓库根 `deplink.html`（注意上游文件名拼写就是 `deplink` 而非 `deeplink`，对应 `CC-DLK-13`）。

**本仓 Deeplink 现状（只读实测）**：
1. **无 OS 级 scheme 接管**：本仓 `src-tauri/Cargo.toml` 不含 `tauri-plugin-deep-link`；`src-tauri/tauri.conf.json` `plugins` 仅配 `updater`；无 `ccswitch://` 或 `buddy-switch://` 的注册表/Info.plist 协议关联，无待处理深链暂存槽位与确认弹窗链（故 `CC-DLK-01/02/07/08` 等判 ❌）。
2. **仅支持用户在导入框粘贴链接文本解析**：`crates/buddy-switch-core/src/modules/providers_import.rs`（约 `:1294-1330` 深链文本解析段）支持识别 `buddy-switch://import?...`、`https://usemagpie.ai/import?...` 以及 cc-switch provider deeplink **子集**；解析时显式跳过 inline `config` 与 `usageScript`（注释写明不执行/不接收原因），并对 `configUrl` 同样显式拒绝（`providers_import.rs` 对应检查行，与上游行为一致）。
3. **注意同名文件歧义**：本仓前端 `src/v4/deep-link.ts` 是**页面内导航 query 参数**辅助模块，不是 provider/协议导入深链，切勿误判为已具备 `ccswitch://` 能力。

### 3.4 三中心（MCP / Skills / 插件）双栈与 `CENTER-PORT` 46/46 实测核验

| 核验项 | `CC-SWITCH-CENTER-PORT-2026-12.md` 声明（line 14–15） | 当前工作树脚本实测结果 | 判定 |
|---|---|---|---|
| 三中心 Tauri 命令数 | 46 个：`mcp_center_*` 9 + `skill_center_*` 28 + `agent_plugins_*` 9 | `lib.rs` `generate_handler!`（`:645`–`:1258`）实测：`mcp_center_*` = **9**，`skill_center_*` = **28**，`agent_plugins_*` = **9**，合计 **46** | **属实（9/28/9 = 46）** |
| 三中心 HTTP 路由数 | 46 条 `/api/center/*` 路由 | `crates/buddy-switch-server/src/api/mod.rs` 中唯一 `"/api/center/..."` 路由路径字面量实测 **46** 条（分布：mcp 9 / skills 28 / plugins 9） | **属实（46 条，非 47）** |
| 命令处理代码是否已提交 | 文档撰写时称已落地 | `src-tauri/src/commands/center_handlers.rs` 与 server `api/center_handlers.rs` **均不在 47 个 `??` 未跟踪源码文件列表内**，属已进 Git 跟踪的代码（周边其它模块仍可能有未提交修改） | **核心后端已提交（非纯工作树在途）** |
| 前端 UI 入口可达性 | 文档称有三中心管理面板 | **侧栏可达链完整**：`src/v4/route-registry.tsx:135` `{ dest: "config", label: "配置与接入", inNav: true, component: ConfigPage }` → `src/v4/pages/ConfigPage.tsx:13,17` 渲染 `<RealConfigPage />` → `src/v4/real/RealConfigPage.tsx:8,11`（全文仅 12 行）直接 `return <ConfigCenterPage />` → `ConfigCenterPage.tsx`（约 `:129` 等）挂载 `PluginsCenterPanel` 与 MCP/Skills 三中心面板。侧栏另一条 `dest="plugins"`（`route-registry.tsx:138` → `PluginsPage`）是**平台插件开关页**，与三中心并存不冲突 | **UI 真实可达，非藏在不可达路由** |
| 双栈与上游能力边界 | 移植自上游三中心 | 本仓并存新栈 `mcp_center.rs` / `agent_skill.rs` / `agent_plugin.rs`（+ `center_handlers`）与旧简化栈 `mcp` / `skill` + `commands/skills.rs`（3 目标简化版）；与上游 CLI 插件市场（scope/工作区/OpenClaw/Hermes/Project Profile）的差集见主表 `CC-PLG` 15 行、`CC-MCP` 15 行、`CC-SKL` 16 行。上游 `tests/lib/registeredCommands.test.ts` 核对命令注册 | 「46/46 命令闭环」真；「上游插件市场/Profile 全量等价」不成立 |

> 版本演进注记：`CENTER-PORT` 第 52 行旧契约数字（如 `routes=475 / invoke=494`）属于该文档撰写时快照；当前实测契约为 `API 契约校验通过：routes=512，call=512，server=482，invoke=529，demoRead=174，demoSimulatedWrite=53，demoBypass=1，demoCase=228，单Value参数=119，参数化=40，别名=20，桌面专属豁免=17`。同理 `FUSION-PLAN` 的“24 张表 / AppSpec 4 轴”为历史口径，本报告一律以当前源码实测值为准。

---

## §4 分域功能与架构全量对账主表（T02–T18；T01 见 §2.3）


> 主表共 18 张（T01–T18），合计 412 条计数条目；跨域子项或不宜计数的条目已移至文末 NX 附表（17 条，不计入 §7）。主表由 `report_lib.py` 在 6 份专项分片基础上统一状态口径、自动核对未跟踪文件 🔵、补齐 ❌ 条目的既有 FUSION-PLAN/ROUND2 理由索引并校验 cc-switch 证据路径在 v4.0.65 快照真实存在后生成。


#### 主表 T02 · CC-CFG · 配置读写 / 事务 / 切换保护（19 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-CFG-01 | 保序 JSON：键顺序/空白在补丁后保留；`serde_json` preserve_order/indexmap | `src-tauri/src/live/patch/json.rs:3` 头注（preserve_order 与 remove 位置）/ `:30 JsonPatch` / `:54 apply_to` / `:194 parse` / `:236 serialize`；Cargo `indexmap 2` | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/live_patch.rs:24 patch_json_object_block`（最小扫描器只替换值区间，块外字节不动）；调用点 `agent_wiring.rs:1680`；`agent_wiring.rs:802 deep_merge` | backing 模块 `crates/buddy-switch-core/src/modules/live_patch.rs` 为**未跟踪文件**（git status `??`）；已被 `agent_wiring.rs` 与 `mod.rs:10 pub mod live_patch` 引用。块外保序靠区间替换实现，未用 indexmap；>2^53 整数不经 Number | S/1d | 语法/注释保真破坏导致客户端启动失败 | `live_patch.rs` 内联单测；`agent_wiring.rs` 漂移用例 |
| CC-CFG-02 | JSONC 解析与注释保留：扫描跳过 `//`/`/* */`，注释原样保留 | `src-tauri/src/jsonc_document.rs` `JsoncDocument`；`src-tauri/src/opencode_config.rs:63`；`src-tauri/src/live/patch/json.rs` 校验器 | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/live_patch.rs:43 patch_jsonc_object_block`（校验器由调用方提供）；`agent_wiring.rs:875 parse_json_text` / `:894 strip_jsonc_comments`；opencode 目标 `:157` | `live_patch.rs` 未跟踪；尾随逗号仍被拒绝；块内注释属于已知限制（重排托管块时丢弃） | S/0.5d | 语法/注释保真破坏导致客户端启动失败 | `agent_wiring.rs` JSONC 预检单测 |
| CC-CFG-03 | TOML 原位补丁：`toml_edit` 文档解析，原位增删 provider/table，保留用户注释与其余表 | `src-tauri/src/live/patch/toml.rs`；Cargo `toml_edit 0.22`；codex/grok/kimi/qoder 写入 | 🟡部分移植 | 本仓 TOML 目标（codex/kimi/grokbuild）在 `agent_wiring.rs` 走**标记块文本手术**（`# >>> buddy-switch`/`# <<<`，见头注行 40–41），不做整文件 toml_edit 解析；`toml_edit` 仅用于 `agent_plugin.rs:551`、`mcp_center_apps.rs:664`、`local_cli_import.rs:374` | 缺整文件结构化 TOML 补丁：标记块外 TOML 表/注释保真靠文本边界；表内嵌套、引号、多行字符串处理弱；MCP 下发那条 toml_edit 链路可复用 | M/2d | 语法/注释保真破坏导致客户端启动失败 | `agent_plugin.rs` TOML 单测；wiring 标记块用例 |
| CC-CFG-04 | YAML 补丁：整份解析/序列化或标记块写 provider | `src-tauri/src/hermes_config.rs:110`；`src-tauri/src/openclaw_config.rs:47`；`src-tauri/src/mcode_config.rs:21`；`src-tauri/src/omp_config.rs:182`；Cargo `serde_yaml 0.9` | 🟡部分移植 | 本仓 mcode/omp/dsh 走标记块（`agent_wiring.rs:260/282/168`）；`serde_yaml` 用于 `auth_center/adapters/dsh.rs:82/87`、`local_cli_import.rs:316`；无通用 YAML 补丁器 | 缺 YAML 锚点/别名/注释保真；整文件结构化合并缺失；多文件 YAML 联动仅 dsh 专用 | M/1.5d | 语法/注释保真破坏导致客户端启动失败 | `dsh.rs` 单测；`local_cli_import.rs` YAML 解析用例 |
| CC-CFG-05 | Dotenv/Env 行补丁：`KEY=VALUE` 块内替换，块外行不动 | `src-tauri/src/live/patch/dotenv.rs`；`src-tauri/src/gemini_config.rs:18` | ✅已融合可用 | `agent_wiring.rs` gemini env 标记块（`:212`，managedBlock `buddy-switch`）；Env 档 `WiringFormat::Env`（行 74） | 行内引号/export 前缀处理有限；env 与 settings.json 双文件一致性由 txn 覆盖 | S/0.5d | 语法/注释保真破坏导致客户端启动失败 | golden 对拍；gemini wiring 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-CFG-06 | 多文件事务：预检 → 意图落盘 → 暂存 → hash 复核 rename → 失败回滚 | `src-tauri/src/mode/operation.rs:65 run` / `:105 Pending` / `:115 state::set_pending` / `:109 pending_file`；`src-tauri/src/config.rs:21 commit_staged` | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/txn_write.rs:75 commit` / `:80 commit_with_hook` / `:177 commit_one` / `:209 rollback_committed` / `:215 restore_before`；接入 `agent_wiring.rs:2022–2033`（TxnFile + commit） | `txn_write.rs` 为**未跟踪文件**（git status `??`）；意图目录 `state_dir/<target>/txn`；跨卷 rename 可能失败回滚；单进程顺序一致，跨进程并发靠 hash 兜底 | M/2d | 多文件部分写入或中断后状态不一致 | `txn_write.rs` 内联单测；`agent_wiring.rs` apply 回滚用例 |
| CC-CFG-07 | 崩溃前滚/恢复：扫 pending 意图，已完成则清理，否则用暂存前滚，不可行则整体回滚 | `src-tauri/src/mode/operation.rs:74 recover`；`src-tauri/src/mode/state.rs` pending 读取 | 🔵在途未提交 | `txn_write.rs:227 recover` / `:237 recover_one` / `:350 cleanup`；接入 `agent_wiring.rs:1978`（apply 前先 recover）；Tauri 启动 `src-tauri/src/lib.rs:596 recover_pending` | `txn_write.rs` 未跟踪；恢复三态 already-complete/rolled-forward/rolled-back 与 reference 对齐；pending 目录残留需人工兜底 | S/1d | 多文件部分写入或中断后状态不一致 | `txn_write.rs` recover 单测；lib.rs 启动恢复路径 |
| CC-CFG-08 | 写前字节级备份：首次/每次改写前保留原字节，独立于客户端目录 | `src-tauri/src/live/engine.rs:53 first_write_backup_dir`；`src-tauri/src/live/engine.rs` 头注「字节级备份每个文件只做一次」；各 client `backup_dir`（如 openclaw `:378`） | ✅已融合可用 | `agent_wiring.rs:510 backups_dir` / `:2016 write_backup`（定义 `:2088`；备份到 `<base>/.buddy-switch/agent-wiring/<target>/backups/<iso>/`，不污染客户端目录）；`agent_bindings` 台账另记绑定意图 | 备份按 iso 目录；无全局 retain 计数（见 CC-CFG-10）；备份内容不含凭据（红线见 CC-CFG-19） | S/1d | 配置覆盖用户手改内容或回滚不完整 | `agent_wiring.rs:3215 backup_written_before_apply_and_restorable` |
| CC-CFG-09 | 失败回滚：已提交文件按原字节写回，原不存在则删除新文件 | `src-tauri/src/live/engine.rs` 重读比对失败分支；`src-tauri/src/mode/operation.rs:131 drop_unpublished` | ✅已融合可用 | `agent_wiring.rs:2073 rollback`（存在则原子写回，不存在则删文件）/ `:2082 rollback_all`；txn 层 `rollback_committed` | 核心回滚 rollback/rollback_all 位于已跟踪 `agent_wiring.rs:2073/2082`，按规则不列 🔵（原 A 报告标 🔵 已纠正为 ✅）。`agent_wiring.rs` 已改（M），但回滚依赖的 `txn_write.rs` 未跟踪；状态记录写失败也会触发 `rollback_all`（`agent_wiring.rs:2055`） | S/0.5d | 多文件部分写入或中断后状态不一致 | apply 回滚内联单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-CFG-10 | 备份保留策略：per-client retain 计数、旧备份清理、全局自动备份/快照 | `src-tauri/src/hermes_config.rs` / `src-tauri/src/openclaw_config.rs:378` backup retain；`src-tauri/src/settings.rs` effective backup retain count；`src-tauri/src/database/backup.rs` 备份台账 | 🟡部分移植 | `crates/buddy-switch-core/src/modules/backup.rs`（全局 envelope 导出/导入、`snapshot_before_import`、`auto_backup`/`list_auto_backups`/`restore_auto_backup`）；`session_backup.rs`、`backup_sections.rs`；wiring 备份无 retain 计数 | 全局账号/配置备份是更强替代；但 wiring per-target 备份的 retain 上限、旧 iso 清理未落地；reference 各 client 独立备份目录策略未对齐 | M/1.5d | 配置覆盖用户手改内容或回滚不完整 | `backup.rs` 导入/快照单测；`session_backup.rs` |
| CC-CFG-11 | 冲突检测：hash 乐观锁（计划时内容快照），外部改动即 Conflict；重读比对放弃覆盖 | `src-tauri/src/live/patch/mod.rs:74 Guarded` / `:91 Conflict` / `:43 EditConflict`；`src-tauri/src/live/engine.rs:82 digest` / `:87 sha256_hex`；`src-tauri/src/live/patch/mod.rs:141 Conflict` | 🔵在途未提交 | `txn_write.rs:177 commit_one`（beforeHash/afterHash 复核）/ `:72 MAX_HASH_RETRIES=3` / `:337 hash_file` / `:345 hash_bytes`；`agent_wiring.rs:791 fingerprint_of`（SHA-256  canonical 指纹）；`:825 desired_subset_matches` | `txn_write.rs` 未跟踪；乐观锁在事务提交点复核；与 reference `Guarded.expected_pre` 语义等价；无 mtime 维度（纯 hash） | S/1d | 配置覆盖用户手改内容或回滚不完整 | `txn_write.rs` hash 复核单测；指纹漂移 verify 用例 |
| CC-CFG-12 | 原子写：临时文件 + rename + fsync（文件/目录落盘），避免半写状态 | `src-tauri/src/config.rs:573 atomic_write` / `:578 atomic_write_private` / `:593 StagedWrite` / `:622` durable fsync 说明；`src-tauri/src/live/engine.rs:145 stage` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/config.rs:1039 atomic_write` / `:1064 write_private_file` / `:1113 atomic_write_bytes` / `:1119 atomic_write_bytes_with_fsync` / `:1162 atomic_write_with_fsync`；写穿符号链接（`:1126` 注释） | fsync 文件 + rename 后 fsync 父目录（POSIX）；Windows 不支持目录 sync 跳过；事务 pending 文件用 durable 档 | S/1d | Windows 占用/权限/链接替换失败 | `config.rs` atomic 写内联单测 |
| CC-CFG-13 | Windows rename 瞬时占用重试：被占用/只读时有限次重试，失败清临时文件 | `src-tauri/src/config.rs:789`/`:839` retry loop（Windows replace-existing API 说明） | ✅已融合可用 | `config.rs:1177 rename_with_retry`（MAX_ATTEMPTS，瞬时 Windows rename 错误判定）/ `:1140` 失败清 tmp | 重试次数与瞬时错误白名单需与 reference 对齐；重试耗尽留清晰错误 | S/0.5d | Windows 占用/权限/链接替换失败 | `config.rs` rename 重试单测 |
| CC-CFG-14 | 软链接写穿：目标是 symlink 时写到最终文件，rename 不把链接换成普通文件 | `src-tauri/src/config.rs:712` 注释与实现 | ✅已融合可用 | `config.rs:1126` 头注释（dotfiles 场景必须写穿）；`write_private_file` 链路 | 需复核 `rename_with_retry` 在 symlink 场景的落地路径 | S/0.25d | Windows 占用/权限/链接替换失败 | config.rs 链接用例 |
| CC-CFG-15 | last-good 损坏回退：写前保留好副本；坏文件落 `.bad-<时间>` 不动 `.bak`；读坏回退 `.bak`；恢复可观测；损坏文件不静默当空 | `src-tauri/src/app_config.rs:882` config.json.bak；`src-tauri/src/settings.rs:1344` settings.json.broken-<时间>.bak；reference 无通用 last-good 模块，为分散 .bak 策略 | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/lastgood.rs:38 bak_path` / `:45 is_valid_nonempty` / `:50 describe_bad` / `:67 keep_before_write` / `:88 keep_bad` / `:137 read_with_fallback` / `:160 note_recovery` / `:182 recovered_notes`；接入 `account.rs:283/287`、`crypto_at_rest.rs:835/862/1181`、`state_store.rs:147/258`、`prompt_files.rs:532`；诊断 `health_check.rs:423` | `lastgood.rs` 为**未跟踪文件**（git status `??`）；本仓是比 reference 更强的通用 last-good（校验谓词注入、坏副本隔离、进程内恢复清单）；文件不存在时不读 `.bak`（避免把用户删除误当崩溃） | M/1.5d | 配置覆盖用户手改内容或回滚不完整 | `lastgood.rs` 内联单测；`state_store.rs`/`prompt_files.rs` .bak 用例 |
| CC-CFG-16 | 预检：JSON/JSONC 现有文件解析失败即中止，原字节 0 写入；形状不符报错不覆盖 | `src-tauri/src/live/engine.rs:124 plan`；`src-tauri/src/live/patch/mod.rs:117 Parse` / `:128 Shape` | ✅已融合可用 | `agent_wiring.rs:1988–1998` 预检（Json/Jsonc 先 `parse_json_text`，失败直接 Err）；`:875 parse_json_text`；`fail_closed_reason:337` | TOML/Env/Yaml 目标预检弱（标记块不解析整文件）；形状不符在渲染期 `validate_file` 拦截 | S/0.5d | 语法/注释保真破坏导致客户端启动失败 | apply 预检失败 0 写入单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-CFG-17 | 回读校验：写后自读一遍，托管块 == 期望值，不符则回滚全部 | `src-tauri/src/live/engine.rs` 头注「最后重读一次比对 hash」；`src-tauri/src/live/engine.rs` read-back 分支 | ✅已融合可用 | `agent_wiring.rs:2036–2050` 回读 + `validate_file`（定义 `:1708`），失败 `rollback_all`；`validate_file` 比对托管块 | 回读仅校验托管块；块外字节不二次比对；读 IO 失败同样回滚 | S/0.5d | 多文件部分写入或中断后状态不一致 | 回读校验内联单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-CFG-18 | 进程守卫：客户端运行中拒写（按映像名判定），避免写活配置 | `src-tauri/src/desktop_app.rs`（只提示退出不强杀）；`src-tauri/src/windows_launch_guard.rs` | ✅已融合可用 | `agent_wiring.rs:397 client_running` / `:406 guard_client_not_running` / `:390 set_client_running_override`；`super::process::is_image_running`；映像名见各 `process_image`（行 142–289） | 探测失败保守视为在跑（fail-closed）；IDE 类目标进程名判定在 reference 也属后续迭代；不强杀策略与 desktop_app 对齐 | S/0.5d | 配置覆盖用户手改内容或回滚不完整 | 守卫 override 单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-CFG-20 | 官方 auth 保留：切换不吊销 OAuth 凭据；auth.json/credentials 独立保留或按策略删除 | `src-tauri/src/codex_config.rs:333 get_codex_auth_path`（Guarded 保留/删除）；`src-tauri/src/stepcode_config.rs:25 OFFICIAL_AUTH_PROVIDER`；`src-tauri/src/kimi_config.rs` credentials；`src-tauri/src/provider_kind.rs` OAuth 类型判定 | 🟡部分移植 | 本仓 `auth_file.rs`、`crypto_at_rest.rs`（加密信封）；`agent_wiring` 只写托管块；qoder 官方凭据只读（`qoder/paths.rs:7–8`）；未实现 reference 那种 auth.json 快照/按策略删除的通用链路 | 托管块保留逻辑在；多客户端 OAuth auth.json 保留快照、切换第三方时删除/保留策略、官方 provider 标记（如 stepcode_oauth）未全覆盖；qoder 走只读导入 | M/2d | 误删或泄露官方 OAuth 凭据 | `auth_file.rs`/`crypto_at_rest.rs` 单测；qoder 只读路径用例 |


#### 主表 T03 · CC-PRV · Provider / 预设 / 端点 / 计价交互（35 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-PRV-01 | 内置供应商预设库总量与分应用收录：13 个静态直连预设家族，另 8 个家族由 pi/chat 预设在运行时 flatMap 派生（详见附表 A） | `src/config/claudeProviderPresets.ts:1 providerPresets`；`src/config/codexProviderPresets.ts`、`src/config/geminiProviderPresets.ts`、`piProviderPresets.ts:piProviderPresetDefinitions` 等 | 🟡部分移植 | `crates/buddy-switch-core/src/modules/providers_presets.rs:33 PRESETS`（magpie 口径 75 条）；`src/v4/features/providers/ProviderFormDrawer.tsx:173 filteredGroups` | 本仓仅移植 magpie 75 条精简字段（baseUrl/apiFormat/defaultModels/category），缺 cc 按应用家族拆分的上千条中文社区/中转预设；建议按应用分批补录，先补 Claude/Codex/Gemini 三家高频家族 | M/5d | 预设数据量大，字段契约需与前端 `GatewayProviderPreset` 对齐；无后端存储，纯填充 | `providers_presets.rs` 内表驱动断言（category 分组） |
| CC-PRV-02 | 预设按 category（厂商/中转/本机等）分组展示 | `src/config/presetFamilies.ts`；`src/components/providers/AddProviderDialog.tsx` 分组渲染 | ✅已融合可用 | `providers_presets.rs:29 category`（vendor/relay/local）；`ProviderFormDrawer.tsx:173-183 filteredGroups` | 无实质差集；本仓分类口径更粗 | S/0.5d | 低 | 前端分组渲染断言（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-03 | 预设 family/plan/region 合成行：`planKey`/`regionKey`/`family` 字段按地区/套餐展开多条预设 | `src/config/presetFamilies.ts`；`src/config/piProviderPresets.ts` 内 region/plan 合成 | ❌未移植 | 本仓 `ProviderPreset` 结构无 family/planKey/regionKey 字段（`providers_presets.rs:21-30`） | 若后续按地区补录中转预设，需在预设结构上加 plan/region 维度并在下拉分组；当前单地址契约可先不做（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | 低 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-04 | 预设排序 sortIndex / 预设展示顺序可调 | `src/types/` 预设类型含排序字段；`src/config/` 各数组顺序即展示序 | ❌未移植 | `providers_presets.rs:32` 仅沿用 magpie 切片顺序，无 sortIndex 字段 | 预设静态排序需求弱，可暂不做；若要调整顺序改表内常量即可（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.3d | 低 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-05 | 预设搜索别名/标签（presetSearchAliases）：别名参与下拉检索 | `src/types/` 预设类型 aliases 字段；`AddProviderDialog` 检索 | ❌未移植 | `providers_presets.rs:21-30` 无别名/标签字段 | 前端表单已有名称/ID 检索（见 CC-PRV-32），别名可在补录预设时一并加（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | 低 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-06 | 供应商自定义图标：内置图标库 + 自定义图标上传，png 格式校验与存储 | `src/components/providers/` 图标选择；`src/config/` 内置图标名 | 🟡部分移植 | `src/v4/features/providers/providers-logo-upload.ts`；`src/v4/features/providers/providers-logos.tsx`；`ProviderFormDrawer.tsx:385 setIconLibrary` | 需核实内置图标库覆盖度与 png 校验规则是否对齐；本仓以上传图标为主 | S/1d | 低 | 图标上传/裁剪前端测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-07 | 隐藏内置预设：`hidden: true` 标记的内置预设不在新增下拉展示，仅存量记录可见 | `src/config/` 预设项 `hidden` 字段；新增弹窗过滤 | ❌未移植 | 本仓预设结构无 hidden 字段；台账记录与预设未区分隐藏态 | 补录大量预设时需要隐藏位以避免下拉臃肿；当前 75 条规模不必做（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | 低 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-08 | endpointCandidates 多候选地址：预设/供应商携带候选 base_url 列表，可在多端点间择优 | `src/config/` 预设 `endpointCandidates`；`src-tauri/src/services/provider/endpoints.rs:11/33/55` 自定义端点 CRUD | 🟡部分移植 | `crates/buddy-switch-core/src/modules/providers_http.rs:205 models_url_candidates`（仅模型路径候选，非 base_url 候选）；`providers.rs` 无自定义端点表 | 本仓把多端点候选落在模型 URL 层；缺 base_url 级候选列表与自定义端点管理（CC-PRV-40）；建议统一为 endpoint 候选模型 | M/2d | 中：与测速选优联动 | `providers_http.rs:models_url_avoids_double_slash_and_duplicated_v1` |
| CC-PRV-09 | endpoint 延迟测速：延迟测量、超时 clamp（下限 2s/上限 30s）、默认 8s、并发探测、最低延迟取首 | `src-tauri/src/services/speedtest.rs:8 DEFAULT_TIMEOUT_SECS=8`；`:26 test_endpoints`；`:121` 超时兜底；`:146` 常量 | ✅已融合可用 | `crates/buddy-switch-core/src/modules/providers_http.rs:770 sanitize_speedtest_timeout`；`:818 speedtest_endpoints`；`:834 speedtest_endpoints_async` | 本仓同样做超时清洗与异步并发测速；需核对并发上限与下限是否对齐 cc（cc 有 MIN/MAX 常量） | S/1d | 低 | `providers_http.rs` 测速超时清洗/并发测试 |
| CC-PRV-10 | 测速结果用于候选自动选优/故障切换：健康端点优先、坏端点摘除 | `src-tauri/src/services/speedtest.rs`；`src-tauri/src/proxy/upstream_pool.rs` 池内选优 | 🟡部分移植 | 测速结果落台账；路由侧池内选优在 gateway `sources/key_pool.rs`、`sticky.rs`（另一 agent 域） | 本仓 Provider 层只产出可达性/延迟，自动选优与故障摘除由 gateway 池策略承担；需在联调层确认测速结果被池策略消费 | M/2d | 中：跨层联动 | 可达性结果构建测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-11 | 模型列表抓取：多候选 `/v1/models`、`/models` 路径，去重，兼容 OpenAI `data`/`models`/顶层数组多形态解析 | `src-tauri/src/services/model_fetch.rs:173 fetch_models`；`:482 build_models_url_candidates`；`:348` 解析 | ✅已融合可用 | `providers_http.rs:642 fetch_models`；`:205 models_url_candidates`；`:348 parse_models_response_filtered` | 本仓候选路径与多形态解析齐备；需核对分页/翻页模型列表是否覆盖（cc 有分页用例） | S/1.5d | 低 | `providers_http.rs:parse_models_openai_data_shape`、`parse_models_models_array_and_name_fallback`、`parse_models_top_level_array_and_dedup` |
| CC-PRV-12 | 拉模型列表带自定义请求 header，且不跟随重定向，避免 302 把 Key/UA 泄到第三方 | `src-tauri/src/services/model_fetch.rs:213 no_redirect_for_url`；`:418-428` header 校验 | ✅已融合可用 | `providers_http.rs:439 redirect Policy::none`；`:89 validate_custom_header`；`:75 validate_user_agent_value` | 本仓明确不跟随重定向并校验自定义 header；机制闭环 | S/0.5d | 低 | 重定向不跟随测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-13 | 401/403 与「API Key 无效」区分：HTML 错误页截断、无 UA 被 403 不误判为 Key 无效 | `src-tauri/src/services/model_fetch.rs:463` 无 UA 403 说明；`:150/553` HTML 截断 | 🟡部分移植 | `providers_http.rs:590` 401/403 分支；`:137 redact_known_secrets`；错误体截断策略需核 | 本仓有状态码分支与脱敏，但缺 cc 「无 UA 被 403 误判 Key 无效」的专门区分与错误页截断长度常量；建议补错误分类 | S/1d | 低 | 401/403/404/429/5xx 状态码用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-14 | 多档模型映射：haiku/sonnet/opus/fable 等档位模型名映射，导入/切换时按档位替换 | `src/types/` 预设档位模型；`src-tauri/src/deeplink/parser.rs` 解析 haikuModel/sonnetModel/opusModel/fableModel | 🟡部分移植 | `crates/buddy-switch-core/src/modules/providers.rs` modelMappings 字段；`ProviderCapabilityFields.tsx` 映射编辑；`providers_http.rs:1069 build_stream_endpoint` | 本仓有模型 mapping 表，但缺 cc 按 haiku/sonnet/opus 语义档位的默认映射与占位；需确认映射在切换/请求时实际生效 | M/2d | 中 | 模型映射编辑/应用测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-15 | 模型过滤：include/exclude 白名单黑名单 + mapping，从可调用模型集合中筛除 | `src/types/` modelFilters；前端模型过滤 UI | ✅已融合可用 | `providers.rs` apply_model_filters；`src/v4/features/providers/ProviderCard.tsx:154-157 modelFilters 计数`；`ProviderCapabilityFields.tsx:185` | 本仓过滤结构与卡片展示齐备 | S/1d | 低 | 模型过滤应用断言（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-16 | 用量查询 JS 脚本沙箱：rquickjs 执行用户/预设脚本，5s 超时、16MB 内存上限、中断器兜底 | `src-tauri/src/usage_script.rs:189 TIMEOUT=5s`；`:191 MEMORY=16MB`；`:204 set_memory_limit`；`:224 set_interrupt_handler` | ❌未移植 | 本仓 core 无 rquickjs 依赖、无 JS 运行时；`crates/buddy-switch-core/Cargo.toml` 无 quickjs；用量探测走 Rust 内置探针（CC-PRV-37） | 文档口径：`docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md` §26 明确用量脚本不在本期，由 Rust 内置探测覆盖；若未来要开放自定义脚本解析，需引入 JS 引擎并补齐超时/内存/中断隔离（FUSION-PLAN §5.4（line 347）相关不采纳「进程内 JS 中间件」：Rust 侧无等价低成本方案；ROUND2 line 26 亦声明以 Rust 内置额度探测替代 JS 沙箱） | M/3d | 高：沙箱安全面（脚本可触网/内存） | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-17 | 脚本注入变量与内置 fetch：脚本拿到 request/response 上下文，内置 HTTP 实现；SSRF 限制（HTTPS、localhost 例外、禁内网回环、不跟随重定向） | `src-tauri/src/usage_script.rs:281 send_http_request`；`:571-578` base_url HTTPS/loopback；`:636-644` 请求 URL 限制；`:723 is_loopback_host` | ❌未移植 | 随 CC-PRV-16 整体未移植；本仓探针出站地址受台账配置约束，无脚本侧 fetch | 若做自定义脚本沙箱，SSRF 校验必须按 cc 这套（scheme、loopback、重定向、内网段）补齐，不能裸跑 fetch（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 高 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-18 | 内置用量查询模板清单：balanceProviders/codingPlanProviders 等预设脚本模板可直接选用 | `src/config/balanceProviders.ts`；`src/config/codingPlanProviders.ts`；`src/config/claudeProviderPresets.ts`（内嵌 ppio 条目）与 `src/config/ppioProviderPresets.test.ts` 等 | ❌未移植 | 本仓无用量脚本模板目录；余额/套餐探测走 `providers_quota.rs` 内置规则 | 同 CC-PRV-16 文档口径；中转站点余额差异大，长期可考虑模板化，但先靠内置探针覆盖（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | 低 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-20 | 模型价格表内置 + models.dev / modelinfo.dev 远程价格同步 | `src-tauri/src/services/model_pricing.rs` 内置表 + 远程解析；`src-tauri/src/services/exchange_rates.rs` 配合 | 🟡部分移植 | `pricing.rs:194 parse_models_dev_prices`；`usage_stats_models_dev.rs`；`usage_stats_models_dev` 未提交改动 | 本仓有内置 USD 价格表与 models.dev 解析；需核对远程刷新频率、失败回退内置表的闭环 | M/2d | 中 | 价格解析/回退测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-22 | universal_providers 通用供应商：一套供应商配置跨多个应用展开/同步，支持 per-app overrides 覆盖 | `src-tauri/src/database/dao/universal_providers.rs:15 get_all`；`:36 get`；`:42 save`；`:49 delete`；`src/components/universal/UniversalProviderPanel.tsx` | ❌未移植 | 本仓供应商台账是 agent 无关的单套记录，无 universal 实体、无跨应用展开/覆盖层；`providers.rs` 结构无 universal 标识 | 文档口径：`docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md` §86 明确本仓台账不按应用建映射，universal 概念本期不做；后续若多客户端并存再评估（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d | 中：与跨应用复制联动 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-23 | 跨应用复制/同步：把某应用下的供应商复制或同步到其他应用 | `src-tauri/src/commands/` 跨应用复制；`src/components/universal/` 同步面板 | ❌未移植 | 本仓无 per-app 供应商归属，故无跨应用复制/同步动作 | 随 CC-PRV-22 一起评估；当前单台账天然无此问题（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | 低 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-24 | 导入：cc-switch 配置 JSON、SQLite 库、Claude Code settings、Codex config.toml、Alma、剪贴板粘贴，只读解析并脱敏 | `src-tauri/src/commands/import_export.rs:30 export_config_to_file`、`:51 import_config_from_file`（cc-switch 自有配置备份导入导出）；`src-tauri/src/commands/provider.rs:518 import_default_config` 与从 live 导入（如 `:1311 import_opencode_providers_from_live`） | 🟡部分移植 | Tauri `export_backup`/`import_backup`/`preview_import_backup`（`src-tauri/src/lib.rs:720-723`）+ 供应商预览导入 `providers_import_preview/apply`（`lib.rs:700-701`）；本仓另有自有 `providers_import.rs` 多源导入器（支持 claude/codex 等解析测试） | 本仓有 JSON 备份导入导出与供应商预览导入，但格式契约与上游 `export_config_to_file` 的配置备份 JSON 并非逐字节/字段互操作；上游也不含 Alma 导入（原行把本仓自有导入源混入上游）。融合建议：如需跨工具搬家，补上游 config 备份格式的只读兼容导入器（不替代现有备份体系）。原 Alma/SQLite 多源导入说明已移非计数附表 NX 行备注。 | M/2d | 中：解析容错与脱敏 | `providers_import.rs` 五个导入源用例；`local_cli_import.rs:codebuddy_parse_success_and_masked` |
| CC-PRV-25 | 导入链接源解析：`ccswitch://`/magpie 查询参数，app 白名单校验、apiFormat 映射、模型档位合并、Base64 config | `src-tauri/src/deeplink/parser.rs:15 parse_deeplink_url`；`src-tauri/src/deeplink/provider.rs` | 🟡部分移植 | `providers_import.rs` 链接参数解析（`parse_ccswitch_link` 附近）；`src/lib/api/providers-import.ts`（未提交改动） | 本仓支持链接查询参数导入；需核对 app 白名单、apiFormat 映射与模型档位合并规则是否对齐；链接 scheme 唤起见 CC-PRV-26 | M/1.5d | 中：参数安全校验 | 链接解析/脱敏测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-26 | 深链系统：自定义 URL scheme 注册并由外部一键唤起应用导入 | `src-tauri/src/deeplink/`；`src-tauri/src/` scheme 注册（Tauri deep-link 插件） | ❌未移植 | 本仓无 URL scheme 注册/唤起监听；`providers_import.rs` 仅解析粘贴进来的链接文本 | 文档口径：`docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md` §26 外链协议注册不做；桌面端可后续接 Tauri deep-link 插件（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | 中：OS 协议注册权限 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-29 | 自定义供应商表单协议选项：Anthropic / OpenAI Chat / OpenAI Responses / Gemini Native / Codex OAuth / xAI 等 apiFormat 枚举 | `src/config/` 各预设 API 格式枚举；`src/components/providers/EditProviderDialog.tsx` 协议选择 | 🟡部分移植 | `providers_presets.rs:25 api_format`（anthropic/openai-chat/openai-responses）；`provider_capabilities.rs` 协议字段；`src/v4/features/providers/ProviderCapabilityFields.tsx` | 本仓协议枚举以三种主流 wire 格式为主；Gemini Native/Codex OAuth 等协议选项需核对是否在表单可选；协议互转归另一 agent | M/1.5d | 中：与代理协议层对齐 | 协议枚举校验测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-30 | 供应商连通性测试：模型 test / 探测请求 / 流式探测，校验端点与凭据可用 | `src-tauri/src/commands/provider.rs:1143 test_api_endpoints` 探测与模型/流式测试；`src-tauri/src/services/model_fetch.rs` | ✅已融合可用 | `providers_http.rs:502 probe`；`:1069 build_stream_endpoint`；`providers.rs` test/stream_probe/stream_check 命令 | 本仓有探测与流式探测两条路径；需核对前端触发入口与错误回显 | S/1d | 低 | 探测端点/流式构建测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-31 | 供应商健康检查：可达性健康标签（正常/受限/不可达）与周期性可达性判断 | `src-tauri/src/commands/` 健康检查；`src-tauri/src/services/` reachability | ✅已融合可用 | `providers_http.rs:925 reachability_health_label`；`:934 build_reachability_result`；`:962 reachability_check`；`crates/buddy-switch-core/src/modules/health_check.rs`（未提交改动） | 本仓健康标签与可达性判定齐备；周期刷新调度需在前端/命令层确认 | S/1d | 低 | 可达性标签/301 不跟随测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-32 | 供应商列表搜索筛选：按名称/ID 检索，按来源（provider/platform/subscription/external）筛选 | `src/components/providers/ProviderList.tsx:18 Search`；`:108 searchOpen` | ✅已融合可用 | `src/v4/features/providers/ProvidersTab.tsx:35 SourceFilter`；`:120 search query`；`:127-129` 名称/ID 匹配 | 本仓搜索 + 来源筛选齐备；无拖拽排序（CC-PRV-33） | S/0.5d | 低 | 前端筛选/检索断言（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-33 | 供应商拖拽排序：dnd-kit sortable 拖拽改顺序，拖拽句柄与拖拽态样式 | `src/components/providers/ProviderList.tsx:4 SortableContext`；`:31 useDragSort`；`ProviderCard.tsx:6 DraggableAttributes` | ❌未移植 | 本仓 `package.json` 无 `@dnd-kit` 依赖；`ProvidersTab.tsx` 无 sortable/drag 句柄 | 列表顺序当前按台账常量/插入序；若需要手动排序，需引入 dnd-kit 并落盘排序字段；优先级低（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 中：拖拽子集与移动端 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-34 | 供应商复制（duplicate）：一键复制现有供应商生成新记录再编辑 | `src/components/providers/ProviderCard.tsx:100 onDuplicate`；`ProviderList.tsx:97 onDuplicate` | ❌未移植 | 本仓卡片动作区无 duplicate 入口；`ProvidersTab.tsx` 无复制处理 | 复制是便利性功能；落点在前端卡片动作 + 台账新建（清空密钥/ID）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | 低 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-35 | 自定义 header / UA / 代理校验与脱敏：header 名值合法、UA 合法、代理 URL 合法，日志/错误串脱敏 | `src-tauri/src/services/` header/UA/proxy 校验；错误串脱敏 | ✅已融合可用 | `providers_http.rs:75 validate_user_agent_value`；`:89 validate_custom_header`；`:111 validate_proxy_url`；`:137 redact_known_secrets` | 校验与脱敏闭环 | S/0.5d | 低 | 校验/脱敏单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-36 | 官方卡与自定义卡绑定/切换关系：托管官方账号卡与第三方供应商卡通过 authBinding 关联、可互切 | `src-tauri/src/commands/official_cards_sync.rs`；`src-tauri/src/services/provider/official_account_cards.rs`；`src/components/providers/useWorkBuddyOfficial.ts` | 🟡部分移植 | `src/v4/features/providers/providers-auth-binding.ts`；`crates/buddy-switch-core/src/modules/upstream_accounts.rs` 绑定字段；`src/v4/features/accounts/` 账号卡 | 本仓有账号-供应商绑定结构；官方卡与第三方卡的同步/切换 UI 与后端映射需逐家核对 | M/2d | 中：与授权中心联动 | 绑定关系断言（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-37 | 余额探测 balanceProbe：url/path/method/token/auth 方式/按 Key 分别查余额，结果写回台账并掩码 | `src/config/balanceProviders.ts:11 BALANCE_PROVIDERS`（detectBalanceProvider 按 baseUrl 识别）；`src/hooks/useProviderActions.ts:26,107 injectBalanceUsageScript`（自动注入余额 JS 脚本模板）；`src-tauri/src/commands/provider.rs:759 queryProviderUsage` | 🟡部分移植 | `crates/buddy-switch-core/src/modules/providers_quota.rs:1528 balance_probe` / `:1533 balance_probe_with` / `:1542 balance_probe_with_notifier`（url/path/method/token/auth 声明式探针） | 机制不同：上游余额查询依赖 baseUrl 自动识别后注入 usageScript JS 模板（rquickjs 沙箱执行），本仓用声明式 HTTP 探针直接查余额并写台账（不走 JS 沙箱，因此不依赖 CC-PRV-16）。差集：上游各内置模板随版本更新的脚本表达式覆盖需人工同步。建议保留本仓声明式探针为主，仅在模板覆盖不足处参考 `balanceProviders.ts` 补端点参数。 | M/2d | 中：多站点余额格式 | `providers_quota.rs:balance_probe_per_key_masks_keys_and_writes_back_state`、`balance_probe_uses_token_override_and_reports_http_and_parse_failures` |
| CC-PRV-39 | 免费模型计入用量开关、充值倍率、按 Key 固定价格倍率等计价档位 | `src-tauri/src/services/model_pricing.rs`；预设价格字段 | ✅已融合可用 | `provider_capabilities.rs:114 countFree`；`:118 topUpRate`；`:119 keyPriceRates`；`pricing.rs` 计价 | 随 CC-PRV-19 本仓更细；闭环 | S/0.5d | 低 | 计价档位测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRV-40 | 自定义端点 CRUD：在供应商下维护一组自定义端点并持久化、可切换 | `src-tauri/src/services/provider/endpoints.rs:11/33/55` 增删查；`src-tauri/src/commands/provider.rs:1151 get_custom_endpoints`、`:1164 add_custom_endpoint`、`:1178 remove_custom_endpoint` | ❌未移植 | 本仓无自定义端点表/CRUD；`providers.rs` 单 baseUrl + 模型 URL 候选 | 与 CC-PRV-08 合并评估；多端点管理是中转厂商高频需求，建议补一张端点表（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 中：与测速选优联动 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T04 · CC-AUTH · 授权中心 / OAuth / 官方订阅账号（40 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-AUTH-01 | 授权中心统一账号投影：一个账号一个目录，聚合登录态/额度/绑定/健康态，供账号列表与卡片消费 | `src-tauri/src/commands/auth.rs` auth 命令族；`src-tauri/src/services/` 各 account manager | ✅已融合可用 | `crates/buddy-switch-core/src/modules/auth_center/overview.rs`；`auth_center/mod.rs:104 quota_refresh`；`src/v4/features/accounts/AccountsOverview.tsx` | 本仓有统一投影与概览视图；需核对字段映射与 cc ManagedAuthAccount 对齐 | M/1.5d | 中 | overview 投影断言（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-02 | 登录流程状态机：device / browser / paste / cli / snapshot 五种方法，flow 记录、TTL、轮询间隔、取消与过期 | `src-tauri/src/commands/auth.rs` 登录开始/轮询/取消；各服务 flow 状态 | ✅已融合可用 | `auth_center/flow.rs`（状态机/TTL/轮询）；`auth_center/mod.rs:54 accounts_login_start`；`:215/266/301` expiresAt/intervalSecs；`auth_center/adapters/` 各 start/poll | 本仓五态流程齐备；需核对 browser 回调粘贴、CLI 采集、快照三类入口的前端闭环 | M/2d | 中 | `auth_center/mod.rs:login_cancel_and_unknown_flow_and_method_validation` |
| CC-AUTH-03 | Codex 浏览器 Authorization Code + PKCE：verifier/challenge、授权 URL、回调兑换 token、身份解析 | `src-tauri/src/proxy/providers/codex_oauth_auth.rs` PKCE 段；`src-tauri/src/commands/codex_oauth.rs` | ✅已融合可用 | `auth_center/adapters/codex.rs:fixture_browser_pkce_url_and_callback_parse`；`mod.rs:codex_paste_callback_flow_and_relogin_update_in_place` | 浏览器 PKCE 链路在；回调本地监听/前端粘贴入口需核 | S/1d | 中：回调 redirect_uri | `codex.rs` PKCE 用例；`mod.rs` 粘贴回调用例 |
| CC-AUTH-04 | Codex Device Code：usercode/verification_uri/轮询/verifier，设备授权轮询与过期判定 | `src-tauri/src/proxy/providers/codex_oauth_auth.rs:40 DEVICE_AUTH_USERCODE_URL`；`:43 DEVICE_AUTH_TOKEN_URL`；`:49 DEVICE_VERIFICATION_URL`；`:52 DEVICE_REDIRECT_URI` | ✅已融合可用 | `auth_center/adapters/codex.rs:fixture_device_start_parses_openai_shape`；`fixture_device_poll_pending_authorized_expired`；`mod.rs:codex_device_flow_end_to_end_writes_ledger_and_redacts` | 设备码端点与轮询解析在；端点 URL 常量需与上游对齐 | S/1d | 低 | 上述三个 codex 设备码用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-05 | Codex access token 落盘持久化：重启后不重复刷新，token 随台账/原生槽持久化 | `src-tauri/src/proxy/providers/codex_oauth_auth.rs` 采纳/落盘段（v4.0.64 02362c86） | 🟡部分移植 | `auth_center/adapters/codex.rs:55 refresh_token`；`upstream_accounts.rs` 密封台账持久化；`upstream_accounts.rs:sealed_store_roundtrip_has_no_plaintext_on_disk` | 本仓 token 随密封台账落盘；需核实重启后是否直接复用已存 access_token 而非强制重登，以及刷新后是否回写台账 | M/1.5d | 中：持久化与安全 | 台账密封往返测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-06 | Codex 串行刷新：单账号并发刷新去重，同一时刻只允许一个刷新请求 | `src-tauri/src/proxy/providers/codex_oauth_auth.rs` 刷新锁/单飞（02362c86） | ❌未移植 | 本仓 codex adapter 无刷新互斥锁/单飞结构；`auth_center/mod.rs` 未见刷新并发去重 | 并发刷新可能双写/轮换冲突；建议加 per-account 刷新 Mutex 或单飞表（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | 中：并发竞态 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-07 | 采纳 Codex CLI 已刷新 token：检测 CLI 本地 auth.json 已更新则采纳，不强制走自己的刷新 | `src-tauri/src/proxy/providers/codex_oauth_auth.rs` adopt 段（02362c86） | ❌未移植 | 本仓 `codex_config_toml` 解析明确不读 auth.json（`providers_import.rs` 用例名）；无 CLI token 采纳回写 | 与 CC-AUTH-05/06 配套；若要对齐需在切换前读取 CLI 槽并采纳较新 token（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1.5d | 中：覆盖本机 CLI 状态 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-08 | 401 后丢弃 token 并重试一次：请求遇 401 判定 token 失效，刷新后重放一次 | `src-tauri/src/proxy/providers/codex_oauth_auth.rs` 401 重试段（02362c86） | ❌未移植 | 本仓 401 处理在 gateway 出站/健康判定，无「刷新一次再重试」链路；`providers_http.rs:590` 仅探测分支 | 重放链路属代理运行时（另一 agent 域），但触发依据（401 刷新）需在账号侧提供刷新接口；需跨层确认（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 中：跨层重放 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-09 | 锁定 workspace：refresh 返回别的 workspace 时拒绝并保留原 workspace；Codex 正在别的 workspace 用时既不刷新也不写回 auth.json（67941088） | `src-tauri/src/proxy/providers/codex_oauth_auth.rs:3244/3596/4438` chatgpt_account_id 比对；`168` `https://api.openai.com/auth` claim | ❌未移植 | `auth_center/adapters/codex.rs:59` 仅记录 workspace/account id，无跨 workspace 拒绝逻辑；无「他用中不写回」守卫 | 这是 v4.0.64 重点修复；本仓缺 workspace 一致性校验与写回守卫，刷新可能把他用账号覆盖；建议优先补（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 高：账号串用风险 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-10 | Copilot GitHub 设备码授权：device code 轮询，支持 GHE（企业 GitHub）自定义域名 | `src-tauri/src/proxy/providers/copilot_auth.rs:55 login/device/code`；`:60 access_token`；`:66 api.github.com`；`:92 copilot-api.{domain}` | ✅已融合可用 | `auth_center/adapters/copilot.rs:fixture_device_start_and_poll`；`fixture_poll_outcomes`；`mod.rs:copilot_device_flow_accepts_ghe_domain_and_persists_identity` | GHE 域支持已在；端点 URL 与配额域需核对 | S/1d | 低 | 上述 copilot 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-11 | GrokBuild/xAI OIDC 设备码授权：设备码轮询与 token/身份落盘 | `src-tauri/src/commands/xai_oauth.rs`；`src-tauri/src/proxy/providers/xai_oauth_auth.rs` | ✅已融合可用 | `auth_center/adapters/xai.rs`；`mod.rs:grokbuild_xai_device_flow_persists_tokens` | 设备码链路在；额度解析见 CC-AUTH-27 | S/1d | 低 | xAI 设备码落盘用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-12 | Kimi 设备码授权 + 原生凭据收录/写回：device flow，同时支持本机 Kimi 凭据快照采集与回写 | `src-tauri/src/commands/kimi_oauth.rs`；`src-tauri/src/services/kimi_oauth/` | ✅已融合可用 | `auth_center/adapters/kimi.rs:parse_device_start_fixture`；`device_poll_request_shape`；`parse_device_poll_covers_all_branches`；`parse_identity_maps_nickname_and_user_id`；（未提交）`adapters/kimi.rs` | Kimi 设备码与原生收录在；未提交改动需在合并前复核 | S/1d | 低 | 上述 kimi 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-13 | DSH 浏览器授权页 + 粘贴回调兑换：打开授权页，粘贴回调 code 兑换，解析钱包额度 | `src-tauri/src/commands/dsh.rs`；`src-tauri/src/services/dsh_account/` | 🟡部分移植 | `auth_center/adapters/dsh.rs`；`provider_capabilities.rs` DSH 协议映射 | DSH 链路在；钱包额度字段解析与前端授权页入口需核对 | S/1d | 中 | DSH 解析用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-14 | Antigravity(agy) CLI 登录 + 系统钥匙串槽位读取 + 当前账号额度：本机 ACP/CLI 登录态采集，钥匙串槽位取 token | `src-tauri/src/commands/agy_account.rs`；`src-tauri/src/services/agy_account/keychain.rs`；`src-tauri/src/services/provider/gemini_auth.rs` | 🟡部分移植 | `auth_center/adapters/agy.rs`（未提交改动）；`auth_center/native.rs` 本机槽位工具 | agy 适配器在；macOS/Linux 钥匙串槽位读取本仓仅接 Windows wincred（见 CC-AUTH-34/35）；Gemini 后端额度见 CC-AUTH-26 | M/1.5d | 中：钥匙串跨平台 | agy 适配器解析用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-15 | WorkBuddy 快照收录/写回 + 客户端进程守卫 + 额度：采集本机 WorkBuddy 配置，写回前检测客户端是否在运行 | `src-tauri/src/commands/workbuddy_account.rs`；`src-tauri/src/services/workbuddy_account/` | 🟡部分移植 | `auth_center/adapters/workbuddy.rs`（未提交改动）；`auth_center/native.rs` 进程探测；`official_usage.rs` WorkBuddy 用量投影 | 快照与守卫在；官方额度投影走 `official_usage.rs`（31 天请求明细）；需核对写回守卫与进程探测口径 | M/1.5d | 中：进程守卫 | `official_usage.rs:parses_success_page_and_does_not_copy_prompt_fields` |
| CC-AUTH-16 | CodeBuddy CLI 登录/快照收录 + 写回 + 额度：CLI 登录态采集、原生槽写回、额度解析 | `src-tauri/src/commands/codebuddy_account.rs`；`src-tauri/src/services/codebuddy_account/` | 🟡部分移植 | `auth_center/adapters/codebuddy.rs`；`crates/buddy-switch-core/src/modules/codebuddy_cli.rs`（30 测试）；`src-tauri/src/commands/codebuddy.rs` | CodeBuddy CLI 槽位解析较完整；额度解析与官方卡绑定需核对 | M/1.5d | 中：CLI 状态 | `codebuddy_cli.rs:resolves_account_by_id_or_uid_and_returns_canonical_id`、`state_prefers_account_id_over_legacy_index` |
| CC-AUTH-17 | Qoder 浏览器授权轮询 + 收录 + CLI 槽位切换：浏览器授权页轮询，账号收录，本机 Qoder CLI 槽位切换 | `src-tauri/src/commands/qoder_auth.rs`；`src-tauri/src/services/qoder_auth/` | 🟡部分移植 | `auth_center/adapters/qoder.rs`（85KB 级）；`src/v4/features/accounts/login/QoderLogin.tsx`；`ExternalLogin` 通用框 | Qoder 链路较全；CLI 槽位切换与浏览器轮询超时/取消需核对 | M/2d | 中 | Qoder 前端登录测试（`__tests__/QoderLogin.test.tsx`） |
| CC-AUTH-18 | Claude Code CLI 登录 + 快照收录 + 写回原生槽 + 额度 + 终端入口：CLI 登录态采集、原生配置写回、5h/7d 额度、终端拉起 | `src-tauri/src/commands/claude_account.rs`；`src-tauri/src/services/claude_account/snapshot/`；`src-tauri/src/services/claude_account/usage.rs:160 five_hour` | ✅已融合可用 | `auth_center/adapters/claude.rs:119 collect_native`；`:189 switch_native`；`:21` 额度端点；`auth_center/native.rs:TerminalLaunch`；`local_cli_import.rs` | Claude 快照/写回/终端入口在；额度窗口解析见 CC-AUTH-23；macOS 钥匙串写回见 CC-AUTH-34 | M/2d | 中：原生槽写回 | `claude.rs` 快照/切换用例 |
| CC-AUTH-19 | StepCode（StepFun）Step Plan 账号：浏览器/Step Plan 登录、额度查询、切换、官方卡同步（v4.0.64 新增第 20 个应用） | `src-tauri/src/commands/stepcode_account.rs:1 StepCodeAccountManager`；`:16 stepcode_account_live`；`stepcode_account_import_current`；`src-tauri/src/services/stepcode_account/`；`src/config/stepcodeProviderPresets.ts` | ❌未移植 | 本仓 `auth_center/adapters/` 无 stepcode 适配器；`upstream_providers.rs` 注册表无 stepcode 条目；前端无 StepCode 登录框 | 上游新接入账号族；本仓未跟进，需新建 adapter（登录/额度/切换）+ 注册表 + 前端入口；优先级视产品是否需要 StepFun 渠道（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d | 中：新 OAuth 对接 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-20 | GrokBuild Desktop 桌面账号：桌面客户端登录快照切号，切前正常退出不强杀进程，桌面账号管理列表 | `src-tauri/src/commands/grokbuild_desktop_account.rs:1 GrokBuildDesktopAccountManager`；`src-tauri/src/services/grokbuild_desktop_account/`；`src-tauri/src/services/session_usage_grokbuild_desktop/` | ❌未移植 | 本仓无 grokbuild_desktop 服务/适配器；`xai.rs` 仅覆盖 xAI 设备码云端账号，不含桌面快照切号 | 上游 v4.0.65 新增；桌面进程退出/不强杀、快照切号是平台专属逻辑，需评估桌面客户端是否在支持范围（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d | 中：桌面进程与平台差异 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-21 | 后台调度自动续期：过期阈值提前量（如 60s）后台主动刷新，临期自动续，无需手动触发 | `src-tauri/src/services/` 后台刷新调度；各 account manager 定时刷新 | ❌未移植 | 本仓仅按需 `quota_refresh`（`auth_center/mod.rs:105`），无后台定时器/临期自动刷新；`auth_center/` 无 scheduler/interval 后台任务 | 当前依赖打开页面时刷新；长期挂住的账号可能持过期 token；建议加后台调度（临期阈值、退避、与 CC-AUTH-06 串行刷新配合）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 中：后台任务生命周期 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-22 | refresh_token 轮换回写：刷新返回新 refresh_token 时回写台账，旧 token 作废 | `src-tauri/src/proxy/providers/codex_oauth_auth.rs` 轮换回写段；各服务 token 解析 | 🟡部分移植 | `auth_center/adapters/codex.rs:249` 解析新 refresh_token；`upstream_accounts.rs` 台账更新；其余 adapter 是否回写轮换需逐家核 | 需确认刷新后新 refresh_token 落盘、旧值不残留；与 CC-AUTH-05/06 配套 | M/1d | 中：凭据轮换 | 台账更新断言（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-23 | Claude 额度窗口：5 小时窗 / 7 天窗 utilization 与 resets_at 解析 | `src-tauri/src/services/claude_account/usage.rs:160 five_hour.utilization/resets_at` | 🟡部分移植 | `auth_center/adapters/claude.rs` 额度解析；`AccountQuotaWindow` 结构（`auth_center/adapters/` 共享类型） | 窗口结构在；需核对 7 天窗、resets_at 缺失兜底与前端倒计时展示 | S/1d | 低 | Claude 额度解析用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-24 | Codex 额度窗口：5h/weekly 窗口；0% 用量但窗口已开始时按 reset_at/reset_after_seconds 判定；3 个以上限额窗口每行倒计时卡片 | `src-tauri/src/services/session_usage_codex.rs`；`src-tauri/src/proxy/providers/codex_oauth_auth.rs` 窗口解析；v4.0.64 reset_after_seconds 比较 | 🟡部分移植 | `auth_center/adapters/codex.rs:fixture_wham_usage_parses_windows_credits_plan`；`AccountQuotaWindow` 多窗口 | 本仓解析窗口/套餐在；「0% 但窗口已开始」的 reset_at 判定与多窗口倒计时 UI 未确认闭环 | M/1.5d | 中：额度语义 | codex 窗口/套餐解析用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-25 | Copilot 额度快照：quota_snapshots、quota_reset_date、SKU（free_limited/max_monthly 等）解析 | `src-tauri/src/proxy/providers/copilot_auth.rs:219 SKU`；`:223 quota_reset_date`；`:225 quota_snapshots` | 🟡部分移植 | `auth_center/adapters/copilot.rs:fixture_user_and_quota_parse` | Copilot 额度解析在；SKU 与 reset_date 字段映射需核对 | S/1d | 低 | copilot 额度解析用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-26 | Gemini/Antigravity 额度查询：Gemini 后端额度/配额读取 | `src-tauri/src/services/provider/gemini_auth.rs`；`src-tauri/src/services/agy_account/` | 🟡部分移植 | `auth_center/adapters/agy.rs` 额度段；上游 agy 走 Gemini 后端 | 额度字段口径需对照 Gemini 接口；本仓 agy 适配器未提交改动需复核 | S/1d | 低 | agy 额度解析用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-27 | Kimi/WorkBuddy/CodeBuddy/Qoder/DSH/xAI 各家额度查询：计划/用量/钱包余额解析 | 各 `services/<account>/` 额度段；`src-tauri/src/services/subscription.rs:SubscriptionQuota` | 🟡部分移植 | `kimi.rs:parse_quota_new_plan_ratio_and_legacy_usage`；`workbuddy.rs`；`codebuddy.rs`；`qoder.rs`；`dsh.rs`；`xai.rs` 各自 quota 解析 | 各家 adapter 均有 quota 解析入口；需逐家核对接口 URL、字段、空值/错误兜底，避免「有解析函数但无定时刷新或无 UI 卡片」的半覆盖 | M/2d | 中：多站点格式 | 各 adapter quota 解析用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-28 | 多账号池：池内轮询/粘性会话/冷却/额度耗尽切号，账号与 provider 绑定后按池策略选号 | `src-tauri/src/proxy/upstream_pool.rs`；`src-tauri/src/proxy/circuit_breaker.rs`；`src-tauri/src/commands/failover.rs`；`src-tauri/src/database/dao/failover.rs` | 🟡部分移植 | gateway `sources/key_pool.rs`、`sticky.rs`、`key_budget.rs`；`provider_capabilities.rs:154 accountPool.amounts`；`docs/specs/ACCOUNT-FAILOVER.md`；`upstream_accounts.rs` 池账号 | 池选号/粘性/冷却在 gateway 侧（另一 agent 域）；账号侧提供可用/禁用/冷却状态；需联调确认耗尽切号与 provider 绑定闭环 | M/2d | 中：跨层 failover | `upstream_accounts.rs:credentials_only_returned_for_enabled_account` |
| CC-AUTH-29 | 账号与 Provider 绑定：托管账号通过 authBinding 关联到具体供应商/协议，切换时同步绑定 | `src-tauri/src/commands/auth.rs` 绑定映射；`src-tauri/src/services/provider/official_account_cards.rs` | 🟡部分移植 | `providers-auth-binding.ts`；`upstream_accounts.rs` 绑定字段；`agent_bindings` 相关 | 绑定结构在；官方卡-供应商双向映射需核对 | M/1d | 中 | 绑定断言（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-30 | 终端隔离：用独立环境变量启动 Claude/Codex 等 CLI，不污染全局 live 配置；新开终端窗口注入账号环境变量 | `src-tauri/src/commands/terminal_launch.rs:227 open_provider_terminal`；`:280 extract_env_vars_from_config`；`:290 claude_terminal_launch`；`:338 extract_env_vars_from_config` | 🟡部分移植 | `auth_center/native.rs:57 TerminalLaunch`（Windows `cmd /C start` 新窗口；Unix 独立 spawn）；`switch.rs` 环境变量提取 | 本仓有独立终端启动工具；需核对按账号注入的环境变量集、全局配置不被改写、终端历史目录 | M/1.5d | 中：进程环境隔离 | 终端启动注入断言（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-31 | 官方配置保留机制：切换/写回前保留最后一份有效配置，损坏可回滚，lastgood/备份槽 | `src-tauri/src/services/claude_account/snapshot/` 备份；原生配置备份回滚 | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/lastgood.rs`；`live_patch.rs:9`；`lastgood.rs:keep_before_write_preserves_last_valid_copy`、`read_with_fallback_recovers_from_bak` | 【核心实现位于未跟踪文件 `lastgood.rs`（git status `??`，未进入 HEAD 提交）】本仓 lastgood 备份与回滚齐备；覆盖范围（哪些槽位走备份）需核 | S/1d | 低 | 上述 lastgood 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-32 | 订阅账号与 API Key 混用切换：官方订阅卡与第三方 API Key 卡并存，可在同一应用内互切 | `src-tauri/src/commands/auth.rs` 官方卡；`src-tauri/src/commands/provider.rs` 第三方卡；账号-供应商并列 | 🟡部分移植 | `src/v4/features/accounts/` 账号卡；`src/v4/features/providers/ProvidersTab.tsx:35 SourceFilter`（platform/subscription/external 来源） | 两类台账并存；混用切换时的优先级与默认选中逻辑需核对 | M/1.5d | 中：双台账一致性 | 来源筛选断言（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-33 | 本机凭据快照：文件集 + 钥匙串槽整体采集，识别当前登录账号，结构化为密封快照 | `src-tauri/src/services/claude_account/snapshot/files.rs`；`src-tauri/src/services/claude_account/snapshot/creds.rs`；`state.rs`；各服务 snapshot 采集 | 🟡部分移植 | `auth_center/native.rs` 文件/槽位工具；`upstream_accounts.rs` NativeAccount 快照；`claude.rs:159 kind=claude-snapshot` | 文件集采集在；钥匙串槽位采集跨平台不齐（见 CC-AUTH-34/35） | M/1.5d | 中：跨平台槽位 | 快照结构/脱敏测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-34 | macOS 钥匙串读写：`/usr/bin/security` add-generic-password -U，token 走 stdin/缓冲兜底，ps 不可见 | `src-tauri/src/services/claude_account/snapshot/store/keychain.rs:20 SECURITY=/usr/bin/security`；`:36 add`；`:75 security -i`；`:94 read` | ❌未移植 | 本仓 `auth_center/native.rs` 仅实现 Windows wincred（`native.rs:97 wincred_read`/`:126 delete`/`:141 write`）；macOS `security` 仅在 `crypto_at_rest.rs:539/569` 用于主密钥，未用于 auth 快照 | 本仓运行环境当前以 Windows 为主；macOS 钥匙串读写未接 auth 快照；若出 macOS 包必须补（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1.5d | 中：平台权限 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-35 | Linux secret-service / secret-tool 读取：gnome-keyring/secret-service 凭据槽采集 | `src-tauri/src/services/` Linux 钥匙串槽（secret-service） | ❌未移植 | `crypto_at_rest.rs:569` secret-tool 仅主密钥用途；`auth_center/native.rs` 无 Linux 凭据读取 | 同 CC-AUTH-34；Linux 桌面包需要时再补（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | 中 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-36 | Windows 凭据管理器读写删：通用凭据 target 读写删，ABI 与加密落盘对齐 | `src-tauri/src/services/` wincred 封装 | ✅已融合可用 | `auth_center/native.rs:97 wincred_read`；`:126 wincred_delete`；`:141 wincred_write`；`:166` CREDENTIALW ABI | Windows 侧闭环 | S/0.5d | 低 | wincred 往返/删除测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-37 | 凭据密封落盘：envelope 加密，磁盘无明文，不进入备份包/诊断包/日志 | `src-tauri/src/database/` 密封台账；`src-tauri/src/` 备份脱敏 | ✅已融合可用 | `upstream_accounts.rs:sealed_store_roundtrip_has_no_plaintext_on_disk`；`external_accounts_backup.rs`；`credential_health.rs` 凭据复用检测 | 密封落盘与备份脱敏在；诊断包/日志不泄密需核对 | S/1d | 高：凭据安全 | 密封往返/备份脱敏测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-38 | 进程守卫：目标应用运行中拒绝写盘/覆盖在用标记，避免覆盖正在使用的凭据 | `src-tauri/src/services/` 进程探测/关闭守卫；`workbuddy_account` 关闭客户端守卫 | ✅已融合可用 | `auth_center/native.rs` 进程探测；`workbuddy.rs` closed guard；`agent_app_running`/closed_guard_images | 进程守卫在；需核对各家「运行中」判定信号（进程名/锁文件/端口） | S/1d | 中：误杀/误判 | 进程守卫断言（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-39 | 官方卡-Provider 同步：每个托管账号在 Provider 页同步生成/更新一张官方卡，卡与账号状态一致 | `src-tauri/src/commands/official_cards_sync.rs`；`src-tauri/src/services/provider/official_account_cards.rs`（Claude/Codex/Grok/agy/Copilot/WorkBuddy/CodeBuddy/StepCode 八家） | 🟡部分移植 | `providers-auth-binding.ts`；`upstream_accounts.rs` 投影；`AccountsOverview.tsx` 账号卡 | 同步关系在；官方卡自动生成/状态回写/删除联动需逐家核对；StepCode 卡随 CC-AUTH-19 缺 | M/2d | 中：双台账一致性 | 官方卡投影断言（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-AUTH-40 | 注销/登出/移除：移除账号、撤销本机槽位、relogin 就地更新已有记录而不新建 | `src-tauri/src/commands/auth.rs` logout/remove；`src-tauri/src/services/` 槽位清理 | ✅已融合可用 | `auth_center/mod.rs` remove/relogin；`mod.rs:codex_paste_callback_flow_and_relogin_update_in_place`；`upstream_accounts.rs:duplicate_same_agent_scope_name_upserts_credential` | 登出/移除/就地更新在；原生槽位清理（macOS/Linux 随 CC-AUTH-34/35 受限） | S/1d | 低 | 就地更新/去重测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T05 · CC-PRX · 本地代理 / 协议转换 / 路由容错 / 隐私（49 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-PRX-01 | axum 代理 server 启动/停止/路由器构建；tokio TcpListener 绑定；服务生命周期由命令层驱动 | `src-tauri/src/proxy/server.rs:118` `ProxyServer::start`；`:257` `stop`；`:323` `build_router` | ♻️本仓有等价或更强替代 | `crates/buddy-switch-gateway/src/unified/state.rs`；`src-tauri/src/gateway.rs`；`src-tauri/src/commands/gateway.rs` | 本仓 Tauri 内嵌 + `serve` 独立进程双宿主生命周期；cc-switch 单进程 reload/重启语义需对齐；落点：统一 start/stop 编排 | M/2d | 双宿主共享台账与端口 | `server.rs` start/stop 测试；`unified/state` 生命周期 |
| CC-PRX-02 | 监听地址/端口默认 `127.0.0.1:15721`，可配置；局域网访问（0.0.0.0）开关 | `src-tauri/src/proxy/types.rs:17` `listen_address="127.0.0.1"`；`:18` `listen_port=15721` | 🔵在途未提交 | `crates/buddy-switch-gateway/src/browser_guard.rs`（回环假设） | 【核心实现位于未跟踪文件 `browser_guard.rs`（git status `??`，未进入 HEAD 提交）】本仓回环绑定，但未核到可配置 listen_address / 0.0.0.0 暴露开关；若要局域网共享需补配置项与守卫联动 | S/1d | 暴露面扩大 | `env_check` / browser_guard 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-03 | 端口冲突处理：bind 失败诊断与可读错误；多端口隔离 | `src-tauri/src/proxy/server.rs:133` `TcpListener::bind(&addr)` 失败转 `ProxyError` | 🟡部分移植 | `crates/buddy-switch-gateway/src/dedicated.rs`（纯规划/冲突分类）；`crates/buddy-switch-server/src/dedicated_port.rs` | 本仓运行时 DedicatedPortManager（起停、bind 失败隔离、裸模型名端口）尚在宿主层；dedicated.rs 只做选号与分类，不启动监听 | M/2d | 端口占用隔离 | dedicated 冲突分类用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-04 | per-app 接管开关；支持客户端清单（Claude Code / Claude Desktop / Codex CLI / Gemini CLI / GrokBuild / Agy / OpenCode / OpenClaw / Hermes / mcode 等） | `src-tauri/src/proxy/types.rs:130` `AppProxyConfig`；`src-tauri/src/commands/proxy.rs:75` `set_proxy_takeover_for_app`；`docs/user-manual/zh/4-proxy/4.1-service.md` | ♻️本仓有等价或更强替代 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:9-21` 11 个 target 表 | 本仓 wiring 覆盖 claude-code/codex/opencode/dsh/kimi/zcode/gemini/grokbuild/mcode/agy；缺 hermes/openclaw/agydesktop；客户端映射表需按产品线对齐 | M/3d | 客户端方言差异 | `agent_wiring.rs` `spec_by_id` / `caps_for` |
| CC-PRX-05 | 接管时改写客户端配置：`ANTHROPIC_BASE_URL` / `OPENAI_BASE_URL` / `GOOGLE_GEMINI_BASE_URL` / `config.toml` / env 标记块写入代理地址 | `src-tauri/src/commands/proxy.rs:75` 接管编排；各 `*_config.rs`（claude_desktop/codex/agy/omp/dsh/mcode） | ♻️本仓有等价或更强替代 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:565` `ANTHROPIC_BASE_URL`；`:578`/`:593` `base_url`/`baseURL`；`:666` `GOOGLE_GEMINI_BASE_URL`；`apply` 写标记块 | 本仓按自家协议写标记块/字段；cc-switch 各 CLI 配置方言（TOML/JSONC/Yaml/Env）覆盖更全；落点：补全缺方言的字段映射 | M/3d | 配置写坏风险 | `agent_wiring` apply 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-06 | 停止接管回滚：备份原始配置，restore 只剔除本工具托管块；指纹漂移检测 | `src-tauri/src/commands/proxy.rs:60` `stop_proxy_with_restore`；`src-tauri/src/proxy/types.rs:104` `LiveBackup`（original_config） | ♻️本仓有等价或更强替代 | `crates/buddy-switch-core/src/modules/agent_wiring.rs:28-31` 备份目录 / `restore` 只剔托管块 / `verify` SHA-256 指纹 | 本仓备份-恢复-指纹校验已具备；差异在备份存储位置与多 profile（dsh）联动；回滚失败兜底需对齐 | M/2d | 回滚残留 | `agent_wiring` restore/verify 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-07 | 系统环境变量冲突检测：只读扫描残留 `ANTHROPIC_BASE_URL`/`OPENAI_*` 等并告警，不修改/删除系统 env | `src-tauri/src/services/env_checker.rs`（对照基线） | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/env_check.rs:1` 移植；`:105` `scan_all`；`:120` `scan_app`；只读不清理 | 【核心实现位于未跟踪文件 `env_check.rs`（git status `??`，未进入 HEAD 提交）】无实质差集；关键词映射按 app（claude→ANTHROPIC，codex→OPENAI）对齐即可 | S/0.5d | 只读红线 | `env_check.rs` `matches_env_keyword` |
| CC-PRX-08 | model-router 规则表：条件匹配、优先级、通配/正则；规则选择供应商/模型 | `src-tauri/src/proxy/provider_router.rs`；`src-tauri/src/proxy/model_mapper.rs`；`docs/.../4.2-routing.md` | 🔵在途未提交 | `crates/buddy-switch-gateway/src/routing_rules.rs`（条件规则子集） | 【核心实现位于未跟踪文件 `routing_rules.rs`（git status `??`，未进入 HEAD 提交）】本仓只保留可观测条件（tokens/agent/model 等），缺 Where 全量（images/effort/folders/intent/time 等）、嵌套组、smart 策略；观测面需先补 | L/5d | 规则命中静默失效 | `routing_rules.rs` 用例 |
| CC-PRX-09 | 模型映射：请求模型名 → 上游模型名改写 | `src-tauri/src/proxy/model_mapper.rs` | ♻️本仓有等价或更强替代 | `crates/buddy-switch-gateway/src/sources/provider.rs` 模型映射；`crates/buddy-switch-gateway/src/model_binding.rs` 模型清单判定；出站模型改写 | 映射表配置面与 cc-switch 对齐；本仓 Key 级模型清单绑定是更强约束 | M/2d | 映射错配 | `provider.rs` 模型映射用例 |
| CC-PRX-10 | 聚合模式 aggregation：`ccs-<provider>/<model>` 前缀解码，多供应商并入一个入口，按所选模型路由；聚合内不做 failover；开关关闭退回直连/单家 | `src-tauri/src/proxy/provider_router.rs` 聚合前缀解析；`docs/user-manual/zh/4-proxy/4.6-aggregation.md` | ♻️本仓有等价或更强替代 | `crates/buddy-switch-gateway/src/unified/`（`wb-cn/`、`trae-global/` 前缀合并多产品线账号池） | 本仓聚合对象是内部产品线/账号池，不是外部 AI 供应商；前缀编码、客户端模型目录聚合、聚合开关与直连回落需按 cc-switch 语义补齐 | L/4d | 聚合与路由语义冲突 | `unified` routes 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-11 | 故障转移队列：按候选顺序逐家尝试，队列来自账号/供应商池；单请求内跨家重试 | `src-tauri/src/proxy/failover_switch.rs`；`src-tauri/src/proxy/forwarder.rs` 重试循环 | 🟡部分移植 | `crates/buddy-switch-gateway/src/failover.rs`（流中途失败转可重试错误）；`crates/buddy-switch-gateway/src/sources/upstream.rs` 逐候选转发 | 本仓不做单请求内跨供应商队列续写；流中途失败靠客户端整步重跑；缺代理内多候选自动重试队列与切家续写 | L/5d | 重复副作用/计费 | `failover.rs` 记录 idle/中断用例 |
| CC-PRX-12 | 故障转移触发：HTTP 状态码集合 + 首字/静默/非流超时触发；按错误分类重试 | `src-tauri/src/proxy/forwarder.rs` 重试判定；`src-tauri/src/proxy/types.rs:138-144` 超时字段 | 🟡部分移植 | `crates/buddy-switch-gateway/src/sources/upstream.rs` 429/401/5xx 分类记账；`crates/buddy-switch-gateway/src/sources/throttle.rs` | 本仓触发状态码白名单与超时分类未显式对齐；需补可重试状态码集合与超时触发归类 | M/2d | 误重试打爆上游 | `upstream.rs` 错误分类用例 |
| CC-PRX-13 | 熔断状态机 Closed/Open/HalfOpen：失败阈值、冷却时长、半开探测名额；错误率阈值与最小请求数统计 | `src-tauri/src/proxy/circuit_breaker.rs:16-22` `CircuitState`；`:38` `CircuitBreakerConfig`；`:66` 默认 `failure_threshold=4`；`:94` `half_open_slots` | 🔵在途未提交 | `crates/buddy-switch-gateway/src/circuit_breaker.rs`（同名三态机 + 半开成功阈值 + 冷却） | 【核心实现位于未跟踪文件 `circuit_breaker.rs`（git status `??`，未进入 HEAD 提交）】本仓熔断器默认 `enabled=false`、进程内不落盘；缺错误率阈值/最小请求数统计与落盘健康态；默认开启策略需决策 | M/2d | 熔断误开 | 两仓 circuit breaker 状态机用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-14 | 多账号/多供应商池切换与池策略：顺序/轮询/最久未用/权重/最快/最便宜等 | `src-tauri/src/proxy/upstream_pool.rs`；`src-tauri/src/proxy/provider_router.rs` | ♻️本仓有等价或更强替代 | `crates/buddy-switch-gateway/src/sources/routing.rs`（order/rotate/usage/pace/weight/fast/drain/cheap 等 12 种）；`crates/buddy-switch-gateway/src/key_pool.rs`；`pool` 四因子加权 | 本仓账号池与加权选号能力更强；差集仅在策略命名/参数映射 | S/1d | 选号公平性 | `routing.rs` 策略用例 |
| CC-PRX-15 | 粘性会话：同一会话优先复用上次成功账号；该账号不可用立即解绑换号 | `src-tauri/src/proxy/session.rs` 会话标识；`src-tauri/src/proxy/provider_router.rs` 绑定 | ✅已融合可用 | `crates/buddy-switch-gateway/src/sticky.rs`；`crates/buddy-switch-gateway/src/sources/mod.rs` `reason="sticky"` | 无实质差集；粘性只做优化不做约束的语义一致 | S/1d | 粘死坏账号 | `sticky.rs` 解绑用例 |
| CC-PRX-16 | 上游流模式 upstream_stream_mode：上游 SSE/非流选择与归一 | `src-tauri/src/proxy/upstream_stream_mode.rs`；`proxy/upstream_stream_mode/` 目录 | 🟡部分移植 | `crates/buddy-switch-gateway/src/protocol/usage_tap.rs`（注释：出站强制 `stream:true`） | 本仓出站强制流式，无上游流模式可配置切换与非流回退；缺按协议选 wire 的能力 | M/2d | 非流上游兼容 | `usage_tap` 流末帧用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-18 | Messages → OpenAI Chat：请求体转换 + Chat SSE → Anthropic 事件流 | `src-tauri/src/proxy/providers/transform.rs`；`src-tauri/src/proxy/providers/streaming.rs` | 🟡部分移植 | `crates/buddy-switch-gateway/src/protocol/anthropic.rs`（请求双向 + SSE→Anthropic）；`crates/buddy-switch-gateway/src/sources/stream_convert.rs` | 本仓以 Chat 为枢纽，Messages↔Chat 双向存在但为保真度子集；工具/思考/媒体字段需逐字段对齐补测 | L/4d | 协议字段错漏 | 两仓 Messages/Chat 转换用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-19 | Messages → OpenAI Responses：请求体 + Responses SSE → Anthropic 事件流 | `src-tauri/src/proxy/providers/transform_responses.rs`；`src-tauri/src/proxy/providers/streaming_responses.rs` | 🟡部分移植 | `crates/buddy-switch-gateway/src/sources/responses_bridge.rs`（仅 Chat↔Responses 桥） | 本仓缺 Messages 入站 → Responses 上游直连路径；需补 Messages 到 Responses input/tools/max_output_tokens 映射 | L/4d | 桥接字段缺失 | `responses_bridge.rs` 用例对照 |
| CC-PRX-20 | Messages → Gemini Native：请求体 + Gemini SSE → Anthropic 事件流 | `src-tauri/src/proxy/providers/transform_gemini.rs`；`src-tauri/src/proxy/providers/streaming_gemini.rs` | 🟡部分移植 | `crates/buddy-switch-gateway/src/sources/stream_convert.rs`（Anthropic/Gemini 上游→OpenAI chunk） | 本仓缺 Messages→Gemini 请求 parts/functionCall/thinking 映射；Gemini 上游事件归一已有，入站方向不全 | L/4d | Gemini 结构差异 | `stream_convert.rs` Gemini 用例 |
| CC-PRX-21 | Responses → OpenAI Chat：请求体 + Chat SSE → Responses 事件流 | `src-tauri/src/proxy/providers/transform_codex_chat.rs`；`src-tauri/src/proxy/providers/streaming_codex_chat.rs` | 🟡部分移植 | `crates/buddy-switch-gateway/src/protocol/responses.rs` `to_upstream_request`；`crates/buddy-switch-gateway/src/sources/responses_bridge.rs` | 本仓 Responses→Chat 存在但为子集；input/items/工具/历史聚合对齐不足 | M/3d | 历史回填 | `responses.rs` 转换用例 |
| CC-PRX-22 | Responses → Anthropic Messages：请求体 + Anthropic SSE → Responses 事件流 | `src-tauri/src/proxy/providers/transform_codex_anthropic.rs`；`src-tauri/src/proxy/providers/streaming_codex_anthropic.rs` | ❌未移植 | — | 本仓未移植 Responses→Anthropic 整条链；需补请求映射（input→messages、tools、reasoning）与响应 SSE 整形（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | L/5d | 双向保真 | 两仓对照用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-23 | Responses → Gemini Native：请求体 + Gemini SSE → Responses 事件流 | `src-tauri/src/proxy/providers/transform_codex_gemini.rs`；`src-tauri/src/proxy/providers/streaming_codex_gemini.rs` | ❌未移植 | — | 本仓未移植 Responses→Gemini 整条链（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | L/5d | 双向保真 | 两仓对照用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-24 | 工具调用保真：并行 tool_use/tool_calls、工具结果回填、参数 JSON 增量聚合、legacy function_call | `src-tauri/src/proxy/providers/transform*.rs` 工具段；`handlers.rs:4170` `merge_tool_call_delta`；`:4174` legacy `function_call`；`src-tauri/src/proxy/providers/codex_responses_arguments.rs` | 🟡部分移植 | `crates/buddy-switch-gateway/src/protocol/anthropic.rs` / `openai.rs` / `responses.rs` 工具段 | 并行工具、Responses late arguments、Codex 历史工具回填为子集；需补并行调用索引与参数聚合 | M/3d | 工具残参执行 | 各协议工具调用用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-25 | thinking/reasoning 保真：signature 校验/整流、effort/effortLevel 映射、budget 整流、多字段思考提取与双字段输出 | `src-tauri/src/proxy/thinking_rectifier.rs`；`src-tauri/src/proxy/thinking_budget_rectifier.rs`；`src-tauri/src/proxy/thinking_optimizer.rs`；`src-tauri/src/proxy/providers/claude_reasoning.rs`；`src-tauri/src/proxy/providers/inline_think.rs`；`src-tauri/src/proxy/providers/reasoning_bridge.rs`；`handlers.rs:4167` `extract_reasoning_field_text` | 🟡部分移植 | `crates/buddy-switch-gateway/src/outbound/thinking.rs`；`crates/buddy-switch-gateway/src/protocol/reasoning.rs`；`crates/buddy-switch-gateway/src/outbound/effort.rs` | 缺 thinking signature 整流、budget 整流、reasoning_text→thinking 双字段 chunk 兼容；多字段穷举提取需对齐 | L/4d | 思考块被上游拒 | 思考/effort 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-26 | 图片/PDF/文档附件：base64/URL、document block、媒体兜底替换、纯文本注册表预判 | `src-tauri/src/proxy/media_sanitizer.rs`；`src-tauri/src/proxy/tool_media.rs`；rectifier 媒体降级（`types.rs:176-188`） | 🟡部分移植 | `crates/buddy-switch-gateway/src/model_capability.rs`（图片能力声明）；`crates/buddy-switch-gateway/src/outbound/sanitize.rs` | 缺 PDF/document 附件转换与上游报错后兜底替换为占位；纯文本注册表预判未移植 | M/3d | 附件被拒中断 | 媒体降级用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-27 | prompt caching：客户端 cache_control 透传保留、缓存读取用量归集、与主动注入互补 | `src-tauri/src/proxy/providers/transform.rs` cache_control 透传；`src-tauri/src/proxy/cache_injector.rs` | 🔵在途未提交 | `crates/buddy-switch-gateway/src/cache_inject.rs` 注入；`crates/buddy-switch-gateway/src/sources/mod.rs` `UsageTokens.cached` | 【核心实现位于未跟踪文件 `cache_inject.rs`（git status `??`，未进入 HEAD 提交）】客户端已有 cache_control 是否原样保留需核；cache_read 用量对账口径待对齐 | M/2d | 缓存命中率失真 | 缓存字段/用量用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-28 | stop sequences / system prompt / usage 字段 / SSE 事件保真与已知降级 | `src-tauri/src/proxy/providers/transform*.rs`；`src-tauri/src/proxy/sse.rs`；`src-tauri/src/proxy/usage/mod.rs`；`src-tauri/src/proxy/providers/claude.rs:520` stop 参数剔除 | 🟡部分移植 | `crates/buddy-switch-gateway/src/sources/stream_convert.rs`；`crates/buddy-switch-gateway/src/protocol/usage_tap.rs` | stop 序列、system 分组、部分事件类型为子集；需产出逐事件/逐参数兼容矩阵并标注降级 | M/3d | 事件丢失 | SSE 事件归一用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-29 | SSRF / 上游自转发守卫：scheme 校验、拒绝回环到本机代理自身端口；区分管理 API 与上游转发 | `src-tauri/src/proxy/upstream_guard.rs` | ♻️本仓有等价或更强替代 | `crates/buddy-switch-gateway/src/upstream_http.rs`（重定向不跟跨主机 3xx） | 本仓有重定向安全策略；缺本机回环/自身端口黑名单与 scheme 显式校验；上游 localhost 放行策略需明确 | M/2d | 凭据泄露到恶意主机 | 重定向/自转发用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-30 | DNS rebinding / 浏览器来源守卫：Sec-Fetch/Origin/Referer 校验，回环地址上拦截网页调用 | `src-tauri/src/proxy/browser_guard.rs`；`src-tauri/src/proxy/server.rs:455` `reject_browser_requests` | 🔵在途未提交 | `crates/buddy-switch-gateway/src/browser_guard.rs`（浏览器来源 + DNS rebinding 守卫） | 【核心实现位于未跟踪文件 `browser_guard.rs`（git status `??`，未进入 HEAD 提交）】无实质差集 | S/1d | 网页盗刷额度 | browser_guard 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-31 | 入站代理鉴权：Claude Desktop gateway token / x-api-key 校验；其余端点靠回环 + 守卫 | `src-tauri/src/proxy/handlers.rs` token 校验；`src-tauri/src/proxy/providers/auth.rs` | ♻️本仓有等价或更强替代 | `crates/buddy-switch-gateway/src/apikey.rs`（网关 Key sha256 哈希存储 + 策略/额度） | 本仓鉴权体系更强（Key 台账/策略/预算），但形态是网关 Key 而非 per-app token；本地无 Key 时回环放行策略需对齐 | M/2d | 未授权访问 | `apikey.rs` 鉴权用例 |
| CC-PRX-33 | 请求体大小上限：有界读取，超限可读错误；默认 200MB | `src-tauri/src/proxy/handlers.rs:71` `MAX_REQUEST_BODY_BYTES=200MB`；`:383` `read_request_body_limited` | ♻️本仓有等价或更强替代 | `crates/buddy-switch-gateway/src/lib.rs` `body_limit_envelope` + `state.body_limit_bytes`；`external.rs:445` 16MB 层 | 本仓按配置化上限 + 信封错误；默认值与各端点上限需对齐 | S/1d | 大内存占用 | body limit 信封用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-34 | 出站 header 白/黑名单：hop-by-hop、Host、Content-Length、敏感头剥离；仅携带命中供应商的 http_headers | `src-tauri/src/proxy/codex_models_passthrough.rs:34-44` 剥离表；`src-tauri/src/proxy/forwarder/headers.rs` | 🟡部分移植 | `crates/buddy-switch-gateway/src/sources/provider.rs:2015` content-length 剥离；`crates/buddy-switch-gateway/src/provider_policy.rs:265` 剥离表 | 缺 hop-by-hop 全表与供应商级自定义 header 注入隔离；出站只带实际命中供应商 headers 的策略未核到等价 | M/2d | 敏感头泄露 | header 剥离用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-35 | 提示词缓存注入：tools 末尾 / system 末尾 / 末消息非 thinking 块 / 长对话倒数第二条 user 四断点；`ephemeral` 5m；最多 4 个；已有断点不动；受优化器开关管辖，仅 Bedrock 场景 | `src-tauri/src/proxy/cache_injector.rs:9` `inject`；`:33-60` 断点；`src-tauri/src/proxy/types.rs:217` `OptimizerConfig` 默认关 | 🔵在途未提交 | `crates/buddy-switch-gateway/src/cache_inject.rs`（同四断点：tools/system/末消息非 thinking/长对话倒数第二 user；已有 cache_control 保留） | 【核心实现位于未跟踪文件 `cache_inject.rs`（git status `??`，未进入 HEAD 提交）】缺 Bedrock 限定、TTL 1h 字段、优化器 thinking/cache 子开关；其余主体已对齐 | S/1d | 缓存断点超限 | `cache_inject.rs` 断点用例 |
| CC-PRX-36 | Codex 额度保护：读官方 `x-codex-*` 5 小时/周限额头，阈值 95%/98% 暂停官方请求（第三方仍可用）；快照 TTL 300s、冷查 5s 超时、低于阈值/窗口重置自动恢复 | `src-tauri/src/proxy/codex_quota_protection.rs`；`settings.rs:460-469` 默认 `five_hour=95`、`weekly=98` | 🟡部分移植 | `crates/buddy-switch-gateway/src/key_budget.rs`；`crates/buddy-switch-gateway/src/credits_refresh.rs`；`crates/buddy-switch-gateway/src/key_usage.rs` | 本仓是 Key 级日/月预算与余额刷新，无官方 5h/周窗口头解析、阈值自动暂停到第三方与自动恢复；需补官方额度探测链 | L/4d | 官方额度打爆 | 配额阈值/恢复用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-37 | Codex 上下文压缩桥接：compaction trigger → summary summary；base64 信封 `ccswitch-compaction-v1:` 上下文交接（注：这是上下文压缩，不是 zstd） | `src-tauri/src/proxy/providers/codex_compaction.rs` | ❌未移植 | — | 本仓未移植压缩请求识别与摘要上下文交接；若需 Codex `/compact` 桥接需整链补（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d | 上下文丢失 | compaction 信封用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-38 | zstd rollout 历史压缩读写：会话历史文件 zstd 解压/压缩（级别 3，魔数 `0x28B52FFD`） | `codex_rollout_file.rs:21` `WRITE_LEVEL=3`；`:28` `is_compressed`（顶层模块，非 proxy 目录） | ❌未移植 | — | 属历史文件读写域，代理侧未移植；本仓若需读取 Codex rollout 历史再补；zstd 仅为存储压缩，与会话压缩是两件事（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | 历史兼容 | rollout 解压用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-39 | 统一会话历史：跨客户端历史合并/写回；代理侧提取 session_id 做关联与缓存身份；Codex↔Claude 历史桥接 | `src-tauri/src/proxy/session.rs`；`src-tauri/src/proxy/providers/codex_chat_history.rs`；`src-tauri/src/proxy/providers/codex_chat_tool_history.rs`；`docs/guides/codex-unified-session-history-guide-zh.md` | 🟡部分移植 | `crates/buddy-switch-core/src/modules/local_cli_sync.rs`（只读导入，不写回） | 本仓代理层无统一会话历史桥接；历史文件读改写、跨协议工具历史回填、会话抽屉合并均缺；注意 cc-switch 指南里的历史合并主要在配置/文件层 | L/5d | 写回客户端文件风险 | 历史合并/回填用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-40 | 隐私过滤引擎本体：内置 PII（邮箱/手机/身份证/银行卡/IPv4，排除回环/广播）；secrets（gitleaks 规则 + 上下文口令 + 香农熵）；不可逆占位符；不碰 thinking/签名/工具定义；4 遍注入点；默认关，工具结果子开关 | `src-tauri/src/proxy/privacy_filter/mod.rs:6-25` 三层检测与边界；`src-tauri/src/proxy/privacy_filter/pii.rs`；`src-tauri/src/proxy/privacy_filter/secrets.rs`；`src-tauri/src/proxy/types.rs:245` `PrivacyFilterConfig` 默认关 | ♻️本仓有等价或更强替代 | `crates/buddy-switch-gateway/src/privacy_mask/engine.rs`（HMAC-SHA256 占位符 + 内置密钥/PII 规则族，LRU 反向映射） | 本仓用哈希占位符，cc-switch 用正则区间替换，语义等价；缺熵兜底、IPv4 排除规则、4 遍注入点与工具结果开关 | M/3d | 脱敏破坏协议语义 | 隐私脱敏往返用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-41 | 隐私过滤自定义规则（新基线 8b1e2fba）：用户字面关键词（Aho-Corasick / RegexSet）+ 自定义正则；自定义占位符；真实引擎实时预览；内置规则逐条开关与占位符覆写；自定义优先于重叠内置 | `src-tauri/src/proxy/privacy_filter/custom.rs:1-30` `CustomDetector`；`src-tauri/src/proxy/privacy_filter/mod.rs:12` 自定义优先；`src-tauri/src/proxy/types.rs` `PrivacyCustomRule`/`PrivacyBuiltinOverride`/`PrivacyFilterPreviewResult` | 🟡部分移植 | `crates/buddy-switch-gateway/src/privacy_mask/engine.rs:64 CustomRule`（自定义正则规则）、`:76 MaskOptions`（`:83 categories` 分类开关覆盖、`:84 words` 关键词、`:87 rules`、`:88 allow` 放行）、`:722 preview(text, opts)` 纯函数预览 | 本仓并非完全无自定义规则：已有 rules/words/categories/allow 与纯函数 preview（与上游不可逆正则替换不同，本仓走可逆 HMAC 占位符回填）。真实差集为：① 自定义占位符模板字符串（本仓 `shape` 是固定伪形而非自定义模板）；② 上游式内置规则逐条开关面板与自定义占位符覆写配置（`PrivacyBuiltinOverride` 对应物）；③ `preview` 未暴露成 Tauri/HTTP 预览命令，也无上游 `preview_privacy_filter` 式实时预览 UI 面板。建议仅补薄命令与配置映射层，不推翻现有可逆回填引擎。 | M/3d | 规则误报/漏报 | 自定义规则命中与预览用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-42 | 整流器/错误映射族：thinking signature、budget、媒体兜底、纯文本注册表；上游错误归一与可重试分类；system 位置错误标记 | `src-tauri/src/proxy/thinking_rectifier.rs`；`src-tauri/src/proxy/thinking_budget_rectifier.rs`；`src-tauri/src/proxy/error_mapper.rs`；`src-tauri/src/proxy/system_position_error.rs`；媒体整流在 `types.rs:176-188` | 🟡部分移植 | `crates/buddy-switch-gateway/src/outbound/sanitize.rs`（指纹剥离）；`crates/buddy-switch-gateway/src/sources/mod.rs` `normalize_source_error` | 缺签名/budget/媒体整流与错误标记族；本仓错误归一已覆盖上下文超限，其余整流子项待补 | M/3d | 整流过度改写 | 整流/错误归一做例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-43 | 代理请求日志与用量记账：SQLite `proxy_request_logs`；request_id 语义去重 + 碰撞回退 `<id>:collision:<sha256>`；失败请求记录状态码；usage tap 流末帧回填 | `src-tauri/src/proxy/usage/logger.rs`；`src-tauri/src/proxy/handlers.rs:5236`/`:7228` `proxy_request_logs`；`src-tauri/src/proxy/usage/mod.rs` | ♻️本仓有等价或更强替代 | `crates/buddy-switch-gateway/src/route_recording.rs`；`crates/buddy-switch-gateway/src/key_usage.rs`；`crates/buddy-switch-gateway/src/protocol/usage_tap.rs` | 本仓决策台账 + Key 用量 + 流末帧回填到预算账本；落库表字段、request_id 去重键、失败请求计费口径需对齐 | M/2d | 日志口径不一致 | 记账/去重用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-44 | 超时体系：流式首字超时、流式静默（空闲）超时、非流式总超时，按 app 可配 | `src-tauri/src/proxy/types.rs:139-144`；`src-tauri/src/proxy/forwarder.rs` 超时配置 | 🟡部分移植 | `crates/buddy-switch-gateway/src/sources/throttle.rs`（并发/RPM 闸）；`external.rs`/`upstream.rs` 各 timeout | 本仓有并发/RPM 与连接/总超时，缺首字/静默/非流三档显式配置与流空闲归因 | M/2d | 挂起占用槽位 | 超时归因用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-45 | 【新基线】Qwen 等 chat template 拒收中途 system message：报错注入 `capability_rejected: mid_conv_system; ` 前缀，让 Claude Code 自行改写成不带中途 system 的请求重试；不替用户挪动 system 以免破坏前缀缓存（00605860） | `src-tauri/src/proxy/system_position_error.rs:16` `MARKER`；`:19` `SYSTEM_POSITION_ERROR`；`:34` `mark_system_position_error` | ❌未移植 | — | 本仓缺上游报错文案识别 + 错误标记前缀；落点：在错误归一前加同款标记，请求体不改（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | 标记误触发 | system 位置错误用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-46 | 【新基线】Copilot `reasoning_text` 流/非流转 Claude thinking，兼容双字段 chunk（reasoning_content / reasoning_text）（eb7d8f53） | `src-tauri/src/proxy/handlers.rs:4164-4169` `extract_reasoning_field_text`；`src-tauri/src/proxy/forwarder/tests.rs:3882`/`:3902` | 🟡部分移植 | `crates/buddy-switch-gateway/src/protocol/reasoning.rs`；`crates/buddy-switch-gateway/src/outbound/thinking.rs` | 本仓有快照差分与 DeepSeek 思考回填；未覆盖 reasoning_text 字段提取与双字段 chunk 输出 | M/2d | 思考丢失/刷屏 | 双字段思考用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-47 | 【新基线】Codex 本地 provider 表保留 `x-openai-actor-authorization` 使生图工具出现；出站只带实际命中供应商的 `http_headers`（11de586d） | `src-tauri/src/live/project/codex.rs:312` `ACTOR_AUTHORIZATION_HEADER`；`src-tauri/src/proxy/forwarder/tests.rs:915-951`、`:3669-3683` | ❌未移植 | — | 本仓无 Codex 本地 provider 表特殊头保留，也无供应商级出站 header 隔离；需按命中供应商裁剪自定义 headers（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | 工具能力缺失 | header 隔离用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-48 | 【新基线】流式响应剥离上游 `Content-Length` 强制 chunked，以在流尾完成 usage 记录与错误归因；空流/只发思考后断流记 502（8f6f6cd9） | `src-tauri/src/proxy/handlers.rs:1676`/`:4512`；`src-tauri/src/proxy/response_processor.rs:3284` | 🟡部分移植 | `crates/buddy-switch-gateway/src/sources/provider.rs:3402-3413` 解析 content-length；`provider.rs:2015` 剥离 | 本仓解析/剥离 content-length 已有；空流/思考-only 断流归因 502 与流尾 usage 收尾未核到等价 | M/2d | 截断流假成功 | 空流归因用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-49 | 【新基线】Antigravity 上游非流式开关：响应还原为客户端要的流/非流形状（0a1f5d2c） | `src-tauri/src/proxy/providers/agy.rs:80`/`:160` `generateContent`/`streamGenerateContent` | ❌未移植 | — | 本仓无 agy 入站通道；agy 通道整体（含流/非流形状协商）待补（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 通道缺失 | agy 形状协商用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-50 | 【新基线】Routing/Aggregation 功能开关关闭时退回直连；路由侧聚合开关 | `src-tauri/src/proxy/provider_router.rs` `agy_direct::can_route`；`docs/.../4.6-aggregation.md`；`src-tauri/src/commands/proxy.rs` | 🟡部分移植 | `crates/buddy-switch-gateway/src/unified/` 来源与开关 | 本仓缺「规则/聚合关闭即直连上游」的等价回落判定；需补开关→直连分支 | S/1d | 开关旁路 | 回落直连用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRX-51 | 【新基线】后台 `claude auth login` / `/usage` / agy 系统 HTTP(S) 代理防环路：出站客户端 `no_proxy` / `NO_PROXY` 排除本机；agy 直连剥离 `HTTPS_PROXY` | `agy_config.rs:822`/`:2183`；`src-tauri/src/commands/misc.rs:1863-1926`；`src-tauri/src/database/dao/failover.rs:289` `no_proxy` | 🟡部分移植 | `crates/buddy-switch-gateway/src/sources/http_client.rs`（出站客户端） | 本仓出站 HTTP 客户端是否排除回环/自身端口需核；防环路主要在宿主/命令层，代理链路上需补 NO_PROXY 本机排除 | S/1d | 代理环路回环 | 出站代理排除用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T06 · CC-MCP · MCP 中心与客户端同步（15 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-MCP-01 | 统一 MCP 矩阵：一个 server 库跨 N 个客户端同步；当前 `MCP_IMPORT_APPS` 为 18 个 AppType（Claude/Codex/Gemini/GrokBuild/OpenCode/Hermes/Mcode/Kimi/CodeBuddy/DSH/WorkBuddy/Agy/Pi/OMP/Copilot/ZCode/Qoder/StepCode），ClaudeDesktop/OpenClaw 不入同步矩阵 | `src-tauri/src/services/mcp.rs:43` `MCP_IMPORT_APPS`；`src-tauri/src/services/mcp.rs:763` `live_sync_apps`；`src-tauri/src/services/mcp.rs:772` `resync_targets` | 🟡部分移植 | `crates/buddy-switch-core/src/modules/mcp_center.rs:55-131` `McpApp`；`crates/buddy-switch-core/src/modules/mcp_center_apps.rs` 各 app 写入；`docs/specs/CC-SWITCH-CENTER-PORT-2026-12.md:24` 登记 17 客户端 | 本仓 `McpApp::SUPPORTED` 17 个，**缺 StepCode**；其余 16 个与上游同名同路径。落点：`mcp_center_apps.rs` 增 `stepcode` 分支 + `mcp_center.rs` 白名单补 `stepcode`；StepCode 为 SSE `transport="sse"`、只写差异字段 | S/0.5d | 依赖 StepCode 客户端配置格式已在本仓 provider 矩阵落地；注意不要误写不支持的鉴权字段 | 中心 MCP 面板新增 StepCode 列；`mcp_center_apps` 单测覆盖读写（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-MCP-02 | 三种连接类型归一：统一库 type ∈ `stdio` / `http` / `sse`；各 app 转换器按 CLI 形状把 `http` 映射为 Streamable HTTP、`sse` 映射 legacy SSE；**服务端不做 HTTP↔SSE 桥接**，只做形状归一 | `src-tauri/src/mcp/validation.rs`；`src-tauri/src/mcp/mod.rs` 各 app 模块；`src-tauri/src/app_config.rs:205-217` `McpServer{id,name,server:Value,description,homepage,docs,tags}` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/mcp_center.rs:221-234` `McpServer` 字段；`crates/buddy-switch-core/src/modules/mcp_center_apps.rs` 转换器 | 字段与类型归一已对齐；无桥接需求 | S/0d | — | 既有 MCP 投影单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-MCP-03 | 冲突合并策略：同名 server 再 upsert 时整字段覆盖；`enabled` 按 app 独立开关；同步开关 per-app 独立；重同步只写受管条目，用户手加项不动 | `src-tauri/src/services/mcp.rs:187` `upsert_server`；`src-tauri/src/services/mcp.rs:507` `toggle_app`；`src-tauri/src/services/mcp.rs:795` `resync_app`；`src-tauri/src/services/mcp.rs:981` `import_selected` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/mcp_center.rs:601` 起 `toggle_app`/`resync`/导入；`center_handlers.rs` MCP 路由 | 合并语义与本仓一致；旧栈 `modules/mcp.rs` 为 3 目标简化版，建议后续下线避免双写 | S/0d | 双栈并存期间注意两处存储互不感知 | 覆盖同名覆盖、per-app 开关、重同步不删手加项（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-MCP-04 | 元数据字段：描述 `description`、主页 `homepage`、文档 `docs`、标签 `tags`；无独立图标字段（图标走 provider 体系） | `src-tauri/src/app_config.rs:211-217` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/mcp_center.rs:228-234`；`src/v4/features/config-center/mcp/McpServerDialog.tsx` | 字段一一对应；无缺口 | S/0d | — | 表单往返保存断言四字段（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-MCP-05 | 连通性实测：`rmcp` 0.8.5 客户端握手，stdio 拉起子进程、HTTP/Streamable HTTP 与 legacy SSE 走远程握手；30s 超时、并发 3、批次可取消；401/403 判 `AuthRequired`；只做 `initialize`+`initialized`，**不枚举 tools/list**；SSE 客户端有 SameOrigin 跨源守卫，重定向 `Policy::none` | `src-tauri/src/services/mcp_connectivity.rs:15` `use rmcp`；`:36` `CHECK_TIMEOUT=30s`；`:37` `MAX_CONCURRENT_CHECKS=3`；`:48-50` `AuthRequired`；`:107` `cancel_checks`；`:113` `check_server`；`:219-226` 连接/SSE；`:294` 注释「No tools are called」；`src-tauri/Cargo.toml` `rmcp` | 🟡部分移植 | `crates/buddy-switch-core/src/modules/mcp_center.rs:841` 起 `check_servers`；旧栈探测 `crates/buddy-switch-core/src/modules/mcp.rs:1617` `probe_mcp_server`；`src-tauri/src/commands/skills.rs:248` | 本仓为**手写 JSON-RPC** 握手（未引 rmcp）：12s 超时、并发 3 分片不可取消、SSE 在 404/405/406/415 时回落 GET、无 SameOrigin 守卫、无显式重定向策略、401/403 判 `authRequired`。差距：① 无 rmcp 标准客户端，SSE/HTTP 语义边界可能漏判；② 批次不可中途取消；③ 无跨源/重定向加固。落点：评估是否引入 rmcp 替换手写握手；至少补取消信号、重定向 none、SSE 同源校验 | M/2d | 引入 rmcp 会增加依赖体积；需先确认各客户端 MCP 版本兼容 | 连接测试成功/超时/401/不可达/SSE 回落；取消路径；跨源 URL 被拒（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-MCP-06 | 内置 MCP 模板（5 个）：fetch、time、memory、sequential-thinking、context7；前端抽屉可一键填入 | `src/config/mcpPresets.ts`（5 条 preset） | ✅已融合可用 | `src/v4/features/config-center/mcp/McpServerDialog.tsx:71-145` 5 条 preset；`docs/specs/CC-SWITCH-CENTER-PORT-2026-12.md:18` | 模板数量与内容对齐；Windows 走 `cmd /c npx` 口径一致 | S/0d | — | 抽屉 preset 填充断言（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-MCP-07 | 未管理条目发现：扫各客户端 live 配置识别非本仓受管 server，可导入回库；不可读条目单列台账可清理；空库首次启动从 live 导入 | `src-tauri/src/services/mcp.rs:99` `scan_unmanaged`；`:182` `list_unreadable`；`:862` `import_when_empty`；`:893` `import_from_app`；`:975` `import_from_all_apps` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/mcp_center.rs` `scan_unmanaged`/`import_from_apps`/`list_unreadable`/清理；`docs/specs/CC-SWITCH-CENTER-PORT-2026-12.md:11` | 发现/导入/台账闭环已移植 | S/0d | — | 发现去重、导入落库、不可读清理（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-MCP-08 | Antigravity(Agy) 同步剔除其不支持的 Codex 鉴权字段（`http_headers_helper`/`bearer_token_env_var` 等）并告警；`enabled_tools` → `enabledTools` 字段名映射 | `src-tauri/src/mcp/agy.rs:113-130` 剔除清单 + 告警；`cfba9a07` 系列 | ❌未移植 | 无；`crates/buddy-switch-core/src/modules/mcp_center_apps.rs` Agy 分支未做字段裁剪 | 落点：Agy 写入前剔除 Codex 专属鉴权/helper 字段并在结果台账告警；补 `enabled_tools`→`enabledTools` 映射。缺口在跨 app 字段安全，属高优先级（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | 误删用户在 Agy 内手写的合法字段风险低（被剔字段本就不被 Agy 支持） | 含被剔字段的 spec 写入后 Agy 配置不含该字段且出告警；字段名映射断言（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-MCP-09 | Grok Build Desktop 合并入口：MCP 同步到桌面端，只增/改受管注册表内条目，不动用户手加项；导入的桌面 server 经注册表 adopt 后纳入受管 | `src-tauri/src/mcp/grokbuild.rs:31-32` 受管 registry 路径；`:295` `read_managed_mcp_ids`；`:385` `adopt_imported_desktop_server`；`:392` `adopt_imported_server_at` | 🟡部分移植 | `crates/buddy-switch-core/src/modules/mcp_center_apps.rs` GrokBuild 分支；`crates/buddy-switch-core/src/modules/agent_plugin.rs` Grok 插件侧 | 本仓 GrokBuild 为常规投影；未实现「桌面端注册表 adopt + 手加项保留」的合并语义。落点：参照上游 registry 受管 ID 集合，区分导入条目与手加条目 | S/1d | 需确认 Grok 桌面端配置文件形态与注册表持久化位置 | 手加条目在重同步后保留；adopt 条目后续可被本仓改写（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-MCP-10 | 应用停用/重新启用：Prompt 磁盘文件优先回读；不误删同名自有 Skill/自有 MCP；disabled additive app 不被导入 | `src-tauri/src/services/mcp.rs:749` `resume_for_app`；`:862` `import_when_empty`；`src-tauri/src/services/prompt.rs:355` `resume_for_app` | 🟡部分移植 | `crates/buddy-switch-core/src/modules/mcp_center.rs` 重启用分支；Prompt 侧 `crates/buddy-switch-core/src/modules/prompt_files.rs` | 本仓 MCP 重启用/导入存在，但「同名自有 MCP 不被误删」「disabled additive app 跳过导入」的守卫未逐路径核对；Prompt 回读见 CC-PRM 行。落点：在导入与清理路径加 app enabled 判定与同名自有条目保护 | S/0.5d | 与 provider 启停联动，需共用 enabled 标志 | 停用 app 不被导入；重启用不删自有同名条目（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-MCP-11 | MCP 深链导入：`ccswitch://v1/import?resource=mcp`，批量多 app；拒绝高危扩展字段、环境变量引用、UNC 路径、嵌套 `server` 包裹 | `src-tauri/src/deeplink/mcp.rs:20-29` `REJECTED_DEEPLINK_MCP_KEYS`；`:92-160` 校验（scheme/env 引用/UNC/嵌套 server） | ❌未移植 | 无 MCP 深链解析；`crates/buddy-switch-core/src/modules/providers_import.rs:1293-1549` 仅 provider 子集文本粘贴解析 | 落点：补 MCP 资源解析与导入（参数见 CC-DLK 汇总表），含被拒字段/环境变量/UNC/嵌套包裹校验（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | 深链为不可信输入，校验需前置在解析层 | 合法 JSON 导入成功；被拒字段/环境变量/UNC/嵌套 server 报错（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-MCP-12 | Feature 独立开关门控：`disabledFeatures` 黑名单可关闭 MCP/Skills/Prompts/Plugins；关闭后**既隐藏侧栏入口，也拒绝写入并跳过后台同步**（非仅隐藏） | `src-tauri/src/scope.rs` `Feature::Mcp/Skills/Prompts/Plugins` `enabled_for`/`require`/`require_for`；`src-tauri/src/services/mcp.rs:61` 类同口径 | ❌未移植 | 无 `disabledFeatures`/`Feature` 枚举；`crates/` 全局检索无 `Feature::`；前端无 `disabledFeatures` 读取 | 本仓 `AgentFeatureId` 为 UI 插件页签枚举，与上游 Feature 门控不是一回事。落点：在 settings 增加特性黑名单，读写与后台同步统一走门控；父 agent 交叉引用此机制（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1d | 门控需覆盖命令入口、后台任务、深链导入三处 | 关闭 MCP 后侧栏隐藏、写入报错、后台跳过；重开恢复（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-MCP-13 | 批量启停：按 app 列头批量切换该 app 下受管 server；前端矩阵单元格 + 列头开关 | `src-tauri/src/commands/mcp.rs` 批量 toggle 命令；`src/components/mcp/UnifiedMcpPanel.tsx` | ✅已融合可用 | `src/v4/features/config-center/mcp/McpCenterPanel.tsx` 列头批量启停 + 单元格开关 | 对齐 | S/0d | — | 批量切换落库并投影（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-MCP-14 | MCP 连通性结果分类：reachable / unreachable / AuthRequired / needs-config；前端按状态着色 | `src-tauri/src/services/mcp_connectivity.rs:48-50` `AuthRequired`；`src-tauri/src/services/mcp.rs` 结果台账 | 🟡部分移植 | `crates/buddy-switch-core/src/modules/mcp_center.rs` 状态枚举 | 本仓状态粒度较粗（可达/不可达/鉴权）；`needs-configuration` 类提示在插件侧有，MCP 侧未对齐 | S/0.3d | — | 各状态分支断言（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-MCP-15 | 仓库令牌/私有源探测：MCP 本身不依赖仓库令牌；Skill 仓库令牌为独立体系（见 CC-SKL） | `src-tauri/src/services/skill_repo_tokens.rs` | ♻️本仓有等价或更强替代 | `crates/buddy-switch-core/src/modules/agent_skill.rs` 令牌模块；`docs/specs/CC-SWITCH-CENTER-PORT-2026-12.md:43` | 令牌体系在 Skill 侧已覆盖，MCP 无等价需求 | S/0d | — | —（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T07 · CC-SKL · Skills 仓库、安装与投影（16 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-SKL-01 | 来源一：GitHub/GitLab/Gitea/Forgejo 仓库浏览与发现；按主机配置私有令牌；目录/子目录/分支；发现扫描 SKILL.md 内容指纹判定更新 | `src-tauri/src/services/skill.rs` `discover`/`discover_single_repo`；`src-tauri/src/services/skill/` `src-tauri/src/services/skill/repo.rs`/`src-tauri/src/services/skill/discovery.rs`/`src-tauri/src/services/skill/update.rs`；`docs/specs/CC-SWITCH-CENTER-PORT-2026-12.md:12` 本仓登记 GitLab/Gitea/Forgejo | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_skill.rs` 仓库发现/单仓发现/更新检查；`src/v4/features/config-center/skills/SkillsCenterPanel.tsx` 发现页签 | 仓库源类型与探测对齐；GitLab 用 SKILL.md 内容 sha256 指纹、Gitea 用 blob sha | S/0d | — | 多主机发现、私有仓令牌、指纹更新判定（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-02 | 来源二：skills.sh 官方 registry 搜索；分页/limit 钳制；超时；repo 引用校验 | `src-tauri/src/services/skill/skills_sh.rs`（`https://skills.sh/api/search`，10s，limit 1..200） | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_skill.rs:2191` `search_skills_sh`（offset 分页，limit 1..50，12s） | 差异：本仓 limit 上限 50、带 offset 分页；上游无 offset。能力等价，仅参数口径不同 | S/0d | — | 搜索结果解析、空结果、上限钳制（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-03 | 来源三：本地目录 / ZIP 包导入；ZIP Slip 防护 | `src-tauri/src/services/skill.rs:401-419` 归档预算；`src-tauri/src/services/skill/zip_install.rs` | 🟡部分移植 | `crates/buddy-switch-core/src/modules/agent_skill.rs:2011` `install_from_zip`；`:2060` `..` 路径穿越守卫 | 本仓有路径穿越 `..` 拦截，但**缺压缩炸弹预算**：条目数上限、归档总字节上限、符号链接目标字节上限、下载 stall/总时长上限、SKILL.md/发现扫描字节上限。落点：对齐上游常量（30k 条目 / 512MB / 4KiB 链接目标 / 256KB SKILL.md / 32MB 扫描） | S/1d | 防御性常量收紧可能影响极端大包安装，需提示用户 | 越界条目/超大包/符号链接越界被拒；合法大包放行（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-04 | 主副本目录（SSOT）：默认仓内 store 主副本，可迁移到 `~/.agents/skills`；投影到各客户端目录；copy/symlink 策略；Windows 符号链接失败回退 junction，再回退 copy；Agy 强制 copy；WSL 路径识别 | `src-tauri/src/services/skill.rs:765` `get_ssot_dir`；`:791` `get_app_skills_dir`；`:68` `SyncMethod`；`src-tauri/src/services/skill/sync.rs`（junction 回退、Agy 强制 copy、WSL 检测） | 🟡部分移植 | `crates/buddy-switch-core/src/modules/agent_skill.rs:405-470` `app_skills_dir`；存储迁移 `migrate_storage`；copy/symlink 两种方式 | 缺口：① Windows 符号链接失败直接回退 copy，**未走 junction(`mklink /J`)** 中间层；② 无 Agy 强制 copy 分支；③ 无 WSL UNC 路径检测；④ `SyncMethod` 无 `Auto` 枚举（上游 Auto/Symlink/Copy，本仓 copy/symlink）。落点：补 junction 回退、Agy 强制 copy、WSL 识别、Auto 模式 | S/1d | junction 在非管理员 Windows 可用；需测旧文件回写 | 链接/junction/copy 三层回退；Agy 恒 copy；WSL 路径解析（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-05 | 投影目标客户端目录清单 | `src-tauri/src/services/skill.rs:791` `get_app_skills_dir`（19 AppType，含 ClaudeDesktop/OpenClaw 目录映射） | 🟡部分移植 | `crates/buddy-switch-core/src/modules/agent_skill.rs:415-465`（17 客户端） | 本仓 17 目录，缺 ClaudeDesktop、OpenClaw 两个映射；StepCode 技能目录待补（与 CC-MCP-01 同步） | S/0.3d | — | 新增目录读写往返（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-06 | SKILL.md frontmatter 解析与校验：name/description 等元数据；非法 frontmatter 降级处理 | `src-tauri/src/services/skill.rs:670` `MAX_SKILL_MD_BYTES`；解析/校验在 `src-tauri/src/services/skill/discovery.rs`/`src-tauri/src/services/skill/repo.rs` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_skill.rs` frontmatter 解析与元数据回填 | 对齐；本地元数据刷新命令亦在本仓 | S/0d | — | 合法/损坏 frontmatter 降级（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-07 | per-app 独立同步开关；托盘/面板联动启停；停用不删主副本 | `src-tauri/src/services/skill.rs:1684` `toggle_app`；`src-tauri/src/services/skill.rs:1417` `list_missing`；`src-tauri/src/services/skill.rs:1436` `remove_missing` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_skill.rs` `toggle_app`/`list_missing`/`remove_missing`；中心 Skills 面板矩阵 | 对齐 | S/0d | — | 单 app 停用后主副本保留；缺失记录清理（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-08 | 更新检测与一键更新/批量更新：内容指纹比对；远端 SHA/内容哈希；失败台账 | `src-tauri/src/services/skill/update.rs`/`update_fetch.rs`；`src-tauri/src/services/skill.rs` `check_updates`/`update_skill` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_skill.rs` `check_updates`/`update_skill`；`docs/specs/CC-SWITCH-CENTER-PORT-2026-12.md:12` | 单仓/批量更新闭环已移植；GitLab 旧记录 `remoteSha` 为空时跳过检查口径一致 | S/0d | — | 有更新/无更新/更新失败三态（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-09 | 卸载备份：自动保留最近 20 份；备份列表/删除/恢复；恢复可选目标客户端 | `src-tauri/src/services/skill/backup.rs`；`src-tauri/src/services/skill.rs:1183` `uninstall` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_skill.rs` 备份列表/删除/恢复（保留 20 份）；备份与存储页签 | 对齐 | S/0d | — | 备份往返、超限淘汰、恢复落盘（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-10 | 仓库访问令牌：按主机清单；令牌存系统钥匙串（Win 凭据管理器 / macOS keychain）；清单只记主机名；旧内联令牌懒迁移；Linux 退回用户可读清单 | `src-tauri/src/services/skill_repo_tokens.rs`；`docs/specs/CC-SWITCH-CENTER-PORT-2026-12.md:43` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_skill.rs` 令牌清单/钥匙串读写/懒迁移 | 对齐；字符集与上游一致 | S/0d | 钥匙串不可用平台降级口径需保留 | 令牌存取、清单不含明文、旧令牌迁移（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-11 | 未管理 Skill 导入：扫各客户端 skills 目录，识别非受管条目可导入回库 | `src-tauri/src/services/skill.rs:1779` `scan_unmanaged`；`:1843` `import_from_apps` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_skill.rs` 未管理扫描/导入 | 对齐 | S/0d | — | 发现去重、导入落库（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-12 | 本地目录手动导入 / 打开存储目录 / 存储位置迁移 / 本地元数据刷新 | `src-tauri/src/services/skill.rs:1484` `migrate_storage`；命令层 `src-tauri/src/commands/skill.rs` `open_skill_dir`/`refresh_local_metadata` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_skill.rs` `migrate_storage`/`open_dir`/`refresh_local`；`src-tauri/src/commands/skills.rs:66` `open_skills_dir` | 对齐 | S/0d | — | 迁移前后目录、元数据刷新（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-13 | 深链添加 Skill 仓库：`repo=owner/name`、`directory`、`branch`；branch 路径穿越纵深校验 | `src-tauri/src/deeplink/skill.rs:25-49`（`validate_repo_ref`） | ❌未移植 | 无 Skill 深链解析；`providers_import.rs` 仅 provider 子集 | 落点：补 Skill 资源深链解析与仓库入库（参数见 CC-DLK 汇总表），含 `owner/name` 两段校验与 branch 穿越拦截（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | branch 拼进归档下载 URL，校验需前置 | 合法仓库入库；非法段数/穿越 branch 报错（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-14 | Skill 独立 Feature 门控（停用后隐藏入口、拒绝安装/投影/同步） | `src-tauri/src/scope.rs` `Feature::Skills`；`src-tauri/src/services/skill.rs` 内 `require` | ❌未移植 | 无 Feature 门控（见 CC-MCP-12） | 随统一 Feature 门控一并落地（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.3d | 与 MCP/Prompt/Plugin 门控同批 | 关闭 Skill 后安装/投影被拒（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-15 | 下载加固：私有仓库请求超时、响应大小上限、不走脏代理解析；探测体小尺寸上限 | `src-tauri/src/services/skill/download.rs`；`src-tauri/src/services/skill/repo.rs` 探测 4KiB/6s | 🟡部分移植 | `crates/buddy-switch-core/src/modules/agent_skill.rs` 探测体 4KiB/6s、fetch 25s | 缺口：归档下载总字节/stall 上限未在本仓见到独立常量；探测超时对齐。落点：补下载流式字节上限与 stall 超时 | S/0.5d | 与 CC-SKL-03 归档预算合并实施 | 超大响应被截断/拒绝；stall 超时断开（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SKL-16 | 手动外部修改检测：投影副本被外部改动后的识别/回写冲突提示 | `src-tauri/src/services/skill/sync.rs` 指纹比对 | 🟡部分移植 | `crates/buddy-switch-core/src/modules/agent_skill.rs` 内容哈希比对 | 本仓有内容指纹，但外部改动后的冲突提示/人工确认流程弱于上游；落点：补漂移检测结果到面板 | S/0.5d | 与备份恢复联动 | 外部改动被检出并提示（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T08 · CC-PRM · Prompt 提示词管理与 live 写入（10 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-PRM-01 | Prompt 模板库 CRUD：名称/内容/描述/启用态；单客户端维度；互斥激活（同 app 仅一条生效） | `src-tauri/src/services/prompt.rs:56` `get_prompts`；`:92` `upsert_prompt`；`:131` `delete_prompt`；`:149` `enable_prompt` | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/prompt_files.rs` 投影块；`src/v4/features/policies/PromptsPresetsPanels.tsx:52-109` 面板；`crates/buddy-switch-server/src/api/policy.rs` 读写 `v4-policies.json` | 【核心实现位于未跟踪文件 `prompt_files.rs`（git status `??`，未进入 HEAD 提交）】本仓 Prompt 存于 `v4-policies.json` 整体往返，**无独立 Prompt 台账服务/命令**：无 per-app 记录存储、无互斥激活语义（本仓多条 enabled 并存、各自独立块）。落点：评估是否把 Prompt 从 policies JSON 拆出为独立台账，对齐上游 upsert/delete/enable 与互斥激活 | M/2d | 与现有 policies 面板数据兼容，迁移需双读 | 增删改往返；同 app 仅一条生效；停用清空目标（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRM-02 | 目标指令文件映射表：各客户端 CLAUDE.md / AGENTS.md / GEMINI.md / SOUL.md / CODEBUDDY.md / copilot-instructions.md / MEMORY.md | `src-tauri/src/prompt_files.rs:9-81`（18 可写 app，ClaudeDesktop 不写文件） | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/prompt_files.rs:34-47`（14 目标） | 【核心实现位于未跟踪文件 `prompt_files.rs`（git status `??`，未进入 HEAD 提交）】本仓 14 目标，缺 Hermes SOUL.md、WorkBuddy MEMORY.md、Qoder、OpenClaw、StepCode 映射。落点：按上游表补齐文件名与目录 | S/0.5d | — | 新增目标投影往返（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRM-03 | 写入策略：上游为**整文件覆盖**当前激活 Prompt 内容；停用即清空；未托管的既有内容在覆盖前备份为停用条目（preserving-existing 路径）；无 begin/end 托管块 | `src-tauri/src/services/prompt.rs:33` `write_text_file`；`:120-124` 覆盖/清空；`:306` `sync_to_live_preserving_existing`；`src-tauri/src/services/prompt.rs:554` | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/prompt_files.rs:109-195` `begin_marker`/`end_marker`/`render_block`/`apply_managed_block`/`remove_managed_block` | 【核心实现位于未跟踪文件 `prompt_files.rs`（git status `??`，未进入 HEAD 提交）】**本仓为托管块注入**（marker begin/end 包裹，多条 Prompt 各自成块，只替换自家块、保留用户手写内容），在用户手写内容保护上**强于上游整文件覆盖**；差异：不做上游「旧内容备份为停用 Prompt」的导入路径。可保留本仓块模型，仅补冲突/备份语义 | S/0.5d | 块标记需稳定可解析；迁移老整文件写法时需兼容 | 块注入不触达手写段；停用移除自家块；外部改动保护（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRM-04 | 多客户端同步开关 / per-app 激活；后台 `sync_all_to_live`；Feature 门控跳过停用 app | `src-tauri/src/services/prompt.rs:281` `sync_to_live`；`:368` `sync_all_to_live`；`:370` `Feature::Prompts.apps()` | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/prompt_files.rs` 投影；`policy.rs` 保存触发 | 【核心实现位于未跟踪文件 `prompt_files.rs`（git status `??`，未进入 HEAD 提交）】本仓投影按 targets 集合写多客户端；无独立 per-app 启用台账与 Feature 门控（见 CC-PRM-01/CC-MCP-12） | S/0.5d | — | targets 多选投影；停用 app 不写（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRM-05 | 从 live 导入 Prompt（首启/手动）；读当前 live 文件内容供预览；冲突处理 | `src-tauri/src/services/prompt.rs:231` `import_from_file`；`:264` `get_current_file_content`；`:392` `import_when_empty`；`:426` `import_from_file_on_first_launch` | ❌未移植 | 无；本仓无 Prompt 导入命令/文件回读预览 | 落点：补 live 文件扫描导入、当前文件内容读取预览；冲突时保留既有内容或落为停用条目（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | 与 CC-PRM-01 台账服务依赖 | 首启导入；手动导入；预览回读；冲突保留（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRM-06 | Prompt 编辑器：Markdown/CodeMirror、标签/分类、搜索、排序、导入导出 | `src/components/prompts/PromptPanel.tsx`、`src/components/prompts/PromptLibrary.tsx`、`src/components/prompts/PromptFormPanel.tsx`（真实目录为复数 prompts）；命令层 `src-tauri/src/commands/prompt.rs`；`package.json:49-55,79` CodeMirror 6 依赖 | ❌未移植 | `src/v4/features/policies/PromptsPresetsPanels.tsx`（仅名称/内容/启用/targets 基础表单） | 本仓无标签/分类、搜索、排序、导入导出；落点：面板补标签筛选与搜索排序；导入导出随台账落地（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | 依赖台账模型 | 标签筛选；搜索排序；导入导出往返（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRM-07 | Pi 专用 Prompt 文件服务：AGENTS.md / APPEND_SYSTEM.md 两类；快照 + expectedRevision 乐观并发；replace/delete 带 revision 校验 | `src-tauri/src/services/pi_prompt_files.rs:31` 起（snapshot/revision/replace/delete） | ❌未移植 | 无；`crates/` 检索 `APPEND_SYSTEM`/`expectedRevision`/`PromptTemplate` 0 命中 | 落点：若本仓支持 Pi，需补 Pi 两类指令文件的快照并发写入；否则在矩阵标注 Pi 不纳入 Prompt 投影（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | Pi 客户端配置格式需先确认 | revision 冲突拒绝；快照往返（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRM-08 | Pi Prompt 模板库 CRUD：slug 校验、模板内容/描述 | `src-tauri/src/services/pi_prompt_files.rs` 模板表；命令层 Pi 模板端点 | ❌未移植 | 无 | 随 CC-PRM-07 一并评估（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | — | 模板增删改；slug 校验（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRM-09 | 应用停用/重启用：磁盘 Prompt 文件优先回读，不误写覆盖 | `src-tauri/src/services/prompt.rs:355` `resume_for_app` | ❌未移植 | `crates/buddy-switch-core/src/modules/prompt_files.rs` 无 resume 回读分支 | 落点：重启用时先回读 live 文件再决定投影；与 CC-PRM-05 导入合并（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.3d | 与 app enabled 标志联动 | 重启用回读；不覆盖外部改动（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PRM-10 | Prompt 深链导入：`resource=prompt`，content Base64，按 app 落库并可直接启用 | `src-tauri/src/deeplink/prompt.rs:15-86`；`src-tauri/src/deeplink/parser.rs:258-339` | ❌未移植 | 无 Prompt 深链解析；`providers_import.rs` 仅 provider 子集 | 落点：补 Prompt 资源解析与导入（参数见 CC-DLK 汇总表），含 Base64/UTF-8 校验、按 app 互斥激活（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | 深链不可信输入，Base64/UTF-8 校验前置 | 合法 Prompt 导入；非法 Base64/UTF-8 报错；启用互斥（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T09 · CC-PLG · CLI 插件市场、工作区与 Project Profile（非本仓平台扩展骨架）（15 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-PLG-01 | Claude Code 等 CLI 插件市场：已安装/目录浏览、安装/卸载/启用/禁用/更新；市场增删刷新；CLI 子进程委托、阻塞线程池 | `src-tauri/src/commands/plugin_manager.rs:21-90`；`src-tauri/src/services/plugin_manager/mod.rs:962` `list_installed`；`:974` `list_catalog`；`:1011` `list_marketplaces`；`:1067` `install_plugin`；`:1105` `uninstall_plugin`；`:1153` `set_plugin_enabled`；`:1281` `update_plugin`；`:1356` `add_marketplace`；`:1383` `remove_marketplace`；`:1431` `refresh_marketplaces` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_plugin.rs:45-72` `PluginApp`；列表/目录/安装/卸载/启停/更新/市场增删刷新；`crates/buddy-switch-server/src/api/center_handlers.rs:458-564` 插件路由 | 7 客户端（Claude/Codex/GrokBuild/Mcode/Openclaw/Pi/Agy）与全命令闭环已移植；错误码 `PLUGIN_*` 对齐 | S/0d | — | 已安装/目录/市场三态；安装回执 `needsConfiguration`；更新保持原停用态（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PLG-02 | 插件条目模型：scope(user/project/local/managed)、project_path、manageable/removable/installable 标志；目录条目与已安装条目 id 回填（installedId/catalogId） | `src-tauri/src/services/plugin_manager/mod.rs:113-145` `PluginEntry`；`:127-131` scope/project_path/manageable；`:719-753` 解析 | 🟡部分移植 | `crates/buddy-switch-core/src/modules/agent_plugin.rs:126-157` `PluginEntry` | 本仓 PluginEntry 有 id/name/marketplace/version/description/author/enabled/installed/installable/removable/update_available/location/source/installed_id/catalog_id；**缺 scope、project_path、manageable 字段**（Claude project/local 范围条目不可启停/不可卸载的标注缺失）。落点：补 scope/project_path/manageable 解析与面板置灰 | S/1d | project/local 范围条目跟随项目目录，需正确标注不可托管 | 范围条目 manageable/removable 标注；installedId/catalogId 回填（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PLG-03 | 市场模型：name/source(owner/repo、URL、本地路径)/location/removable；官方内置市场不可删；市场 source 形状校验、WSL UNC 根解析 | `src-tauri/src/services/plugin_manager/mod.rs:156-164` `PluginMarketplace`；`:246` `validate_marketplace_name`；`:256` `validate_marketplace_source`；`:576-619` WSL 根/CLI 路径解析 | 🟡部分移植 | `crates/buddy-switch-core/src/modules/agent_plugin.rs:161-169` `PluginMarketplace`；市场增删刷新 | 字段对齐；缺：市场 source 形状校验细节、WSL UNC 路径解析（`\\wsl$\`/`\\wsl.localhost\`）。落点：补 source 校验与 WSL 路径解析 | S/0.5d | WSL 路径仅在 Windows+WSL 场景触发 | 非法 source 拒绝；WSL 条目路径可读（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PLG-04 | 插件 CLI 运行环境：工具探测定位、环境变量/工作目录上下文、CLI 超时（列表 90s / 启停 60s / 网络 300s）、非终端确认回执解析、失败 stdout+stderr 截断 | `src-tauri/src/services/plugin_manager/mod.rs:63-68` 超时常量；`:291` `cli_context`；`:380` `run_cli`；`:516-536` 回执/更新结果解析 | 🟡部分移植 | `crates/buddy-switch-core/src/modules/agent_plugin.rs` CLI 调用与解析 | 本仓有超时与回执解析；超时常量口径与「非终端需亲自确认」回执分类需逐项核对；落点：对齐 90/60/300s 与 shownCommand 回执分支 | S/0.5d | — | CLI 缺失/需确认/占用/需登录错误码（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PLG-05 | **本仓自身插件宿主（平台集成扩展）**：清单形状/信任模型/SHA-256 钉扎/权限声明/端点白名单/启停排序台账；与上条 CLI 插件市场**不是同一物** | 上游无对应平台宿主（上游插件均为客户端 CLI 插件） | ♻️本仓有等价或更强替代 | `crates/buddy-switch-core/src/modules/plugins.rs:1-53` `PluginKind`（platform/export/entry/protocol/middleware/routing/wiring/script）；`src/v4/features/plugins/` 本地插件骨架 | 注意避免误判：`modules/plugins.rs`/`plugin_host` 是本仓自身扩展平台骨架（默认保守、不加载外部脚本插件），上游 `plugin_manager` 是客户端 CLI 插件目录，二者不可互称等价；差异记录在案 | S/0d | — | 清单裁决/信任/启停台账单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PLG-06 | OpenClaw Workspace 文件面板：白名单 9 个指令文件（AGENTS/SOUL/USER/IDENTITY/TOOLS/MEMORY/HEARTBEAT/BOOTSTRAP/BOOT.md）读写；文件名白名单防穿越 | `src-tauri/src/commands/workspace.rs:9-29` `ALLOWED_FILES`/`validate_filename`；`:309` `read_workspace_file`；`:326` `write_workspace_file`；`:345` `open_workspace_directory` | ❌未移植 | 无；`crates/` 检索 workspace/memory/HEARTBEAT/BOOTSTRAP 0 命中 | 落点：补 OpenClaw workspace 目录文件白名单读写 + 打开目录；属 OpenClaw 面板子能力（provider 表单不在本审计范围）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | 白名单文件名不可扩展；路径固定在 openclaw workspace | 白名单外文件名拒绝；读写往返；目录打开（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PLG-07 | OpenClaw 每日记忆：`workspace/memory/YYYY-MM-DD.md` 列表/读/写/删/全文搜索（片段、匹配计数、日期匹配）；日期正则校验 | `src-tauri/src/commands/workspace.rs:33-43` 日期正则；`:59` `list_daily_memory_files`；`:118` `read`；`:137` `write`；`:193` `search`；`:288` `delete` | ❌未移植 | 无 | 落点：补每日记忆文件 CRUD + 全文搜索（片段 ~120 字符、计数、日期命中）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | 搜索为本地纯文本，注意大目录性能 | 日期格式校验；列表倒序；搜索片段/计数；删除幂等（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PLG-08 | OpenClaw 配置面板：默认模型、模型目录/allowlist、agents.defaults 全量、env、tools 分段读写；live 供应商片段读取；配置健康扫描 | `src-tauri/src/commands/openclaw.rs:18-131`（provider 导入/ID/片段/健康扫描/默认模型/模型目录/agents.defaults/env/tools） | 🟡部分移植 | 本仓 OpenClaw 仅作为插件客户端（`agent_plugin.rs:55`）与 MCP/Skill 目标；无 defaults/env/tools 面板 | 落点：按上游补 defaults/env/tools 分段读写与健康扫描；provider 表单本身归客户端矩阵审计，此处仅登记面板存在性 | S/1d | 与 OpenClaw additive 导入模式一致，不误删用户手加项 | 分段读写往返；健康告警条目；手加项保留（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PLG-09 | Hermes 面板：additive 供应商导入/live ID 读取；model 配置只读（切换时隐式写）；记忆文件（SOUL 等）读写；Web UI 拉起 | `src-tauri/src/commands/hermes.rs:23-60` 起（导入/ID/model/记忆读写/离线错误码） | 🟡部分移植 | `crates/buddy-switch-core/src/modules/mcp_center.rs:63` Hermes MCP；`crates/` 无 Hermes 记忆文件/面板命令 | 落点：补 Hermes 记忆文件读写面板；model 只读口径与离线错误码对齐；provider 导入归矩阵审计 | S/0.5d | — | 记忆读写往返；离线错误分支；只读 model 不被面板改写（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PLG-10 | Project Profile 快照：按 scope（Claude / ClaudeDesktop / Codex）拍当前 provider、MCP server id、Skill id、激活 Prompt id；apply 恢复；快照与目标槽位按 scope 隔离；损坏 payload 降级默认 | `src-tauri/src/services/profile.rs:35-87` `ProfileScope`；`:132-140` `ProfilePayload{providers,mcp,skills,prompts}`；`:216` `snapshot_current`；`src-tauri/src/commands/profile.rs:102` `list_profiles`；`:144` `create_profile`；`:157` `update_profile`；`:173` `delete_profile`；`:178` `clear_current_profile`；`:194` `apply_profile` | ❌未移植 | 无；`crates/` 检索 `profile-applied`/`snapshot_current`/`ProfileScope`/`NO_ACTIVE_PROMPT`/`resnapshot` 0 命中；`crates/buddy-switch-core/src/modules/local_profile.rs` 为个人覆写 JSON 块，**不是**项目快照 | 落点：独立项目快照功能：台账存 per-app provider/MCP/Skill/Prompt id 快照；create/update(可重拍)/delete/clear-current/apply；apply 后发事件并刷新托盘；锁串行化（上游 `PROFILE_LOCK`）。本仓 `local_profile.rs` 仅 256KiB 覆写 JSON，不可替代（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d | 快照恢复会改写多客户端 live 配置，需事务性与失败台账；与 MCP/Skill/Prompt 台账强耦合 | 快照往返；scope 隔离；损坏 payload 降级；apply 恢复各槽位；并发写串行（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PLG-11 | Profile 应用事件联动：apply 后按 scope 内 app 发 `provider-switched`、`profile-applied` 事件并重建托盘菜单；UI 与托盘入口共用同一收尾 | `src-tauri/src/commands/profile.rs:65-99` `emit_profile_apply_events` | ❌未移植 | 无 Profile 事件/托盘联动 | 随 CC-PLG-10 落地；托盘「应用项目」入口同步改快照恢复（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | 依赖事件总线既有形态 | 事件 payload 形状；托盘菜单刷新（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PLG-12 | Profile 合并：跨 scope 合并快照只取目标槽位字段；`NO_ACTIVE_PROMPT` 标记拍到时无启用项（区别于 None=未拍过不动） | `src-tauri/src/services/profile.rs:150-180` `merge_scope_from`/`scope_captured`；`:89-93` `NO_ACTIVE_PROMPT` | ❌未移植 | 无 | 随 CC-PLG-10；注意 Prompt 空槽语义（空串=停用，None=不动）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.3d | 语义易误写，需单测固化 | 合并只改目标槽位；空 Prompt 槽正确停用（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PLG-13 | 托盘快速开关联动：托盘不做单条 MCP/Skill/Plugin 开关；托盘联动入口为「应用项目」快照恢复（同时改 provider/MCP/Skill/Prompt） | `src-tauri/src/tray.rs:2442` `应用项目`；`:4057` 提示文案 | ❌未移植 | 本仓托盘无 Profile 联动入口 | 随 CC-PLG-10/11；本仓托盘现有联动范围以账号/供应商切换为准（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.3d | — | 托盘入口恢复快照并刷新（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PLG-14 | 插件安装/更新回执分类：changed、needs_configuration（装成仍停用，如 Agy 需先配 MCP 变量）；更新已是最新版判 `up_to_date` | `src-tauri/src/services/plugin_manager/mod.rs:172-179` `PluginActionOutcome{changed,message,needs_configuration}`；`:534-536` 更新结果 | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_plugin.rs:193` `PluginActionOutcome`；`docs/specs/CC-SWITCH-CENTER-PORT-2026-12.md:13` | 对齐；`needsConfiguration` 提示在面板落地 | S/0d | — | 装成停用提示；已是最新；更新改动标记（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-PLG-15 | 插件 ID 校验：完整 `name@marketplace`；Antigravity 目录条目与已安装条目 id 不同形；按 app 校验安装参数；市场名校验 | `src-tauri/src/services/plugin_manager/mod.rs:190` `validate_plugin_id`；`:227` `validate_install_plugin_id`；`:246` `validate_marketplace_name` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/agent_plugin.rs` ID 校验分支 | 对齐 | S/0d | — | 短名拒绝；各 app id 形态（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T10 · CC-DLK · Deeplink 深链协议与导入安全（15 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-DLK-01 | 协议注册：`tauri-plugin-deep-link = "2"`，scheme `ccswitch`；`tauri.conf.json` plugins.deep-link.desktop.schemes；注册 `register_all`（Linux/Windows debug）与 `on_open_url` 回调；`get_current` 启动期补收；单实例 args 解析 | `src-tauri/tauri.conf.json` `plugins.deep-link.schemes=["ccswitch"]`；`src-tauri/Cargo.toml` `tauri-plugin-deep-link = "2"`；`src-tauri/src/lib.rs:573` 插件 init；`:1060/1072` `register_all`；`:1081` `on_open_url`；`:1110` `get_current`；`:455-478` 单实例 args | ❌未移植 | `src-tauri/tauri.conf.json` 仅 `plugins.updater`；`src-tauri/Cargo.toml` 无 deep-link；`crates/` 无 deep-link 事件/`get_current`；`src/v4/deep-link.ts` 为本仓内部 SPA query 路由，与 `ccswitch://` 无关 | 落点：引 deep-link 插件、注册 scheme、补启动/单实例/回调三路 URL 入口；当前本仓仅支持用户**粘贴链接文本**解析（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1d | 协议注册涉及安装包 manifest（WiX/macOS bundle），需随打包验证 | 浏览器点链接拉起；冷启动链接补收；单实例第二实例带参（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-DLK-02 | 解析器：scheme 必须 `ccswitch`、host 必须 `v1`、path 必须 `/import`；`resource` 分发到 provider/prompt/mcp/skill；未知 resource 拒绝；参数 HashMap 收集 | `src-tauri/src/deeplink/parser.rs:15-67` `parse_deeplink_url` | 🟡部分移植 | `crates/buddy-switch-core/src/modules/providers_import.rs:1433-1549` `parse_ccswitch_link`（仅 provider 子集） | 本仓解析器只认 provider、`v1/import`、白名单 app；缺 prompt/mcp/skill 分发、未知 resource 报错分支、参数 schema 校验。落点：抽统一解析器，四路分发 | S/1d | 不可信输入，校验全部前置 | 非法 scheme/版本/路径/resource 报错；合法四路解析（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-DLK-03 | Provider 链接参数：app/name/homepage/endpoint(逗号多 URL)/apiKey/model/notes/haikuModel/sonnetModel/opusModel/fableModel/apiFormat/icon/iconUrl/config/configFormat/enabled + 用量脚本族；model 必填 app 校验；apiFormat 按 app 校验；`configUrl` **解析阶段拒绝**（远程配置未实现） | `src-tauri/src/deeplink/parser.rs:81-255`；`:136-142` 多 URL 校验；`:148-156` model 必填；`:163-166` apiFormat 校验；`:182-187` configUrl 拒绝；`:192-208` 用量脚本族 | 🟡部分移植 | `crates/buddy-switch-core/src/modules/providers_import.rs:1469-1538` | 本仓 provider 子集已覆盖 endpoint/apiKey/apiFormat/model 档位；缺口：homepage/notes/四档模型名/icon/iconUrl/config 内联/用量脚本族/多地址/`configUrl` 拒绝说明。`configUrl` 上游同样未实现，保持拒绝即可 | S/1d | 用量脚本执行面未移植，链接携带应跳过并写明原因 | 各必填校验；多 URL 首个；apiFormat 非法拒绝；configUrl 拒绝文案（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-DLK-04 | Prompt 链接参数：app/name/content(Base64)/description/enabled；app 白名单 12 个 | `src-tauri/src/deeplink/parser.rs:258-339` | ❌未移植 | 无 | 落点：补 Prompt 解析（Base64 UTF-8 解码、app 白名单、互斥激活）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | 与 CC-PRM-01 台账依赖 | 合法导入；非法 Base64/UTF-8；白名单外 app（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-DLK-05 | MCP 链接参数：apps(逗号多 app)/config(Base64 JSON)/enabled；app 白名单 20 个（含 grok/grokbuild、workbuddy/work-buddy 别名） | `src-tauri/src/deeplink/parser.rs:342-429` | ❌未移植 | 无 | 落点：补 MCP 解析（多 app 别名归一、JSON 解析、enabled 初始值）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | 与 CC-MCP-11 合并 | 别名归一；JSON 非法拒绝；app 白名单（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-DLK-06 | Skill 链接参数：repo(owner/name)/directory/branch/enabled；branch 穿越纵深校验 | `src-tauri/src/deeplink/parser.rs:432-487`；`src-tauri/src/deeplink/skill.rs:39-49` | ❌未移植 | 无 | 落点：补 Skill 解析（两段 owner/name、branch 校验）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | 与 CC-SKL-13 合并 | 两段校验；branch 穿越拒绝（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-DLK-07 | 待处理链接暂存：冷启动/轻量模式窗口未挂载时先存槽位，发 `deeplink-pending`；前端挂载与收事件各 peek 一次；读不清，按 id ack；同链接多次通知按 id 去重；只保留最新一条 | `src-tauri/src/deeplink/mod.rs:45-83` `PendingDeepLink`/`peek`/`ack`；`src-tauri/src/commands/deeplink.rs:11-19`；`src-tauri/src/lib.rs:369-377` 事件与开窗 | ❌未移植 | 无 pending 槽位/事件/ack 命令 | 落点：补暂存槽位 + 事件 + peek/ack 命令；解决窗口未挂载丢链接（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | 事件总线既有形态需对齐 | 冷启动暂存；peek 不清；id 过期 ack 不动；重复通知去重（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-DLK-08 | 前端确认弹窗：按 resource 渲染 Provider/Prompt/Mcp/Skill 确认子组件；风险分类（endpoint/env 密钥/掩码/风险文案 i18n）；链接 enabled 仅作初始值，导入以弹窗开关为准；累加式 app 初始开、切换式/Prompt 初始关 | `src/components/DeepLinkImportDialog.tsx:79-88` `initialActivation`；`:31-47` 风险工具；`src/components/deeplink/PromptConfirmation.tsx`/`src/components/deeplink/McpConfirmation.tsx`/`src/components/deeplink/SkillConfirmation.tsx`；`src/utils/deeplinkRisk.ts`；`src/utils/deepLinkConfigPreview.ts` | ❌未移植 | 无深链确认弹窗；`src/v4/` 无 DeepLink 对话框 | 落点：补确认弹窗 + 风险分类/掩码 + 激活开关；确认后才落库（不可链接直达导入）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1.5d | 风险分类需覆盖 endpoint/env 密钥/命令类字段 | 预览字段齐全；风险标注；开关初始值；确认/取消（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-DLK-09 | 图标下载加固（iconUrl）：仅 https/域名主机/默认端口/无账号密码；公网单播 IP 校验（拒私网/回环/链路本地/CGNAT/ULA，fake-ip 198.18/15 例外）；钉扎已核对 IP 防 DNS 重绑定；不跟自动重定向，手动最多 3 跳每跳复核；不走系统代理、不带 Cookie/Referer；5s 超时、256KiB 上限；Content-Type 与文件头一致（PNG/JPEG/WebP/SVG），位图核宽高 | `src-tauri/src/deeplink/icon_fetch.rs:22-27` 常量；`:61-83` `parse_icon_url`；`:86-110` `is_public_ip`；`:318-358` 重定向/钉扎；`:393` 超时 | ❌未移植 | 无 icon 下载链路 | 落点：补 iconUrl 下载管线（SSRF 全套校验 + 类型/尺寸复核 + data URI 返回）；失败静默退首字母（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1.5d | SSRF 校验需在解析与每跳重定向重复；不走代理会影响 fake-ip 用户（上游已记录权衡） | 私网/回环/链路本地/IP 字面量/userinfo 拒绝；3 跳上限；256KiB 截断；类型不匹配拒绝（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-DLK-10 | 统一导入命令：`import_from_deeplink_unified` 按 resource 分支返回 `{type, id / importedCount / importedIds / failed / key}`；`merge_deeplink_config` 内联配置合并供预览；`fetch_deeplink_icon` | `src-tauri/src/commands/deeplink.rs:24-29` `merge_deeplink_config`；`:34-36` `fetch_deeplink_icon`；`:40-80` `import_from_deeplink_unified` | ❌未移植 | 无统一导入命令 | 落点：解析器落地后补统一命令分发与返回结构；内联 config 合并供预览（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | 与 CC-DLK-02/04/05/06/09 合并 | 四路导入返回结构；合并预览；图标失败兜底（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-DLK-11 | MCP 深链安全：拒绝凭据/helper 扩展字段（bearer_token_env_var、env_http_headers、http_headers_helper、headersHelper、env_vars、authProviderType 等）；URL/header 拒绝 `${VAR}`/`$VAR`/`%VAR%` 环境变量引用；拒 UNC cwd；禁嵌套 `server` 包裹；URL 仅 http/https | `src-tauri/src/deeplink/mcp.rs:20-29` 被拒键；`:50-90` 环境变量引用检测；`:92-160` 嵌套 server/UNC/scheme/URL 校验 | ❌未移植 | 无 | 落点：随 MCP 深链落地补全套前置校验；与上游被拒清单保持一致（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d | 深链不可信，校验须在解析/入库前 | 被拒键报错；环境变量引用拒绝；UNC 拒绝；嵌套 server 拒绝；非 http/https 拒绝（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-DLK-12 | Skill repo_ref 纵深校验：owner/name 两段、branch 防点段穿越（归档下载 URL 落点不被改写） | `src-tauri/src/deeplink/skill.rs:39-49`；`src-tauri/src/services/skill.rs` `validate_repo_ref` | ❌未移植 | 无 | 随 Skill 深链落地（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.2d | — | 穿越 branch 拒绝；合法 branch 放行（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-DLK-13 | Web 一键拉起中转页：静态 `deplink.html`（挂 ccswitch.io/deplink.html），4 个生成面板（Provider/MCP/Prompt/Skill），表单生成 `ccswitch://` 链接，「在 CC Switch 中打开」+ 复制链接；自包含图标与主题 | `deplink.html:374-399` 面板切换；`:651-681` MCP 面板与打开按钮；`:688-719` Prompt 面板 | ❌未移植 | 仓内无 `deplink*` 文件 | 落点：可作为纯静态页移植（不进安装包），供官网/文档页生成深链；与 CC-DLK-01 协议落地后闭环（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d | 静态页生成的链接需与后端解析 schema 同步 | 四面板链接生成；打开拉起；复制（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-DLK-14 | URL 日志/错误脱敏：userinfo 与 query/fragment 剥离，path 保留供诊断；已知密钥值替换；错误文案不含凭据 | `src-tauri/src/lib.rs:173-305` `RedactedUrl`/`redact_url_for_log*`；`src-tauri/src/deeplink/parser.rs:495` 测试 | 🟡部分移植 | 本仓有日志掩码/凭据脱敏模块（`gateway` privacy_mask） | 落点：核对深链错误路径是否复用统一脱敏；避免链接 secret 进日志 | S/0.3d | — | 日志/错误文案不含 query 密钥（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-DLK-15 | 深链 Feature 门控：各资源导入前 `Feature::Mcp/Skills/Prompts` 拒绝；禁用特性不受理深链导入 | `src-tauri/src/deeplink/prompt.rs:26` `Feature::Prompts.require()`；`src-tauri/src/deeplink/skill.rs:22` `Feature::Skills.require()`；`src-tauri/src/deeplink/mcp.rs` 同类 | ❌未移植 | 无 Feature 门控 | 随统一 Feature 门控落地（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.2d | 与 CC-MCP-12 同批 | 禁用特性深链导入被拒（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T11 · CC-SES · 会话读取、搜索与恢复（32 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-SES-01 | provider 注册表：id/label/roots/扫描与解析回调表，统一枚举 19 个来源；列表/搜索/删除/终端都经注册表分发 | `src-tauri/src/session_manager/mod.rs` `registry()`；`src-tauri/src/session_manager/providers/mod.rs` ProviderSpec | 🟡部分移植 | `crates/buddy-switch-core/src/modules/agent_sessions.rs` `providers()`（14 个 ProviderSpec） | 缺 openclaw/hermes/stepcode/qoder/workbuddy 5 个注册槽；补槽位后接解析器即可复用列表/搜索/删除链路 | M / 2d（5 槽 × 0.4d） | 新来源根目录跨平台差异；只读扫描 | 各 `agent_sessions_*` 单测 roots/parse 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-02 | Claude Code 解析：JSONL 逐行，cwd/project 解码、sessionId、首条 user 消息标题、消息数、时间戳、模型、git 分支、usage 四桶 | `src-tauri/src/session_manager/providers/claude.rs` `scan_file`/`parse_messages` | ✅已融合可用 | `modules/agent_sessions_claude.rs` | 对齐；git 分支字段若前端未展示需补 meta 透传 | S / 0.5d | 大文件尾部追加读取 | claude 解析单测（含 usage 字段）（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-03 | Codex 解析：rollout JSONL + `.zst/.zstd` 多帧解压；逻辑 sessionId 去压缩后缀；压缩份增量回退全量 | `src-tauri/src/session_manager/providers/codex.rs`；`src-tauri/src/codex_rollout_file.rs`/`src-tauri/src/services/codex_session_compression.rs` | ✅已融合可用 | `modules/agent_sessions_codex.rs`；`agent_sessions.rs` `decompress_zstd_text` | 对齐；压缩前后不重复记账 | M / 1d | zstd 128MB 上限、多帧 FrameDecoder | `scan_and_messages_read_compressed_zst_rollout`、`codex_compressed_rollout_is_scanned_with_logical_name`（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-04 | Gemini CLI 解析：tmp/chats JSON(L) 读取与标题/时间解码 | `src-tauri/src/session_manager/providers/gemini.rs` | ✅已融合可用 | `modules/agent_sessions_gemini.rs` | 对齐 | S / 0.5d | JSON 与 JSONL 双形态 | gemini 解析用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-05 | OpenCode 解析：旧版 storage JSONL + 新版 SQLite（V1/V2 表）只读扫描 | `src-tauri/src/session_manager/providers/opencode.rs` `scan_sqlite`/`parse_sqlite_messages` | ✅已融合可用 | `modules/agent_sessions_opencode.rs` | 对齐；SQLite 共库多会话按 `库路径#sessionId` 复合键 | M / 1d | rusqlite 只读、-wal/-shm 指纹并入 | opencode SQLite 扫描用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-06 | OpenClaw 解析：agents JSONL + openclaw-agent.sqlite | `src-tauri/src/session_manager/providers/openclaw.rs` | ❌未移植 | 无 | 需要时新增 provider 槽 + 双存储解析（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M / 2d | 存储格式随版本变 | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-07 | Hermes 解析：state.db SQLite + sessions JSONL | `src-tauri/src/session_manager/providers/hermes.rs` | ❌未移植 | 无 | 同 06（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M / 2d | 同上 | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-08 | Grok Build CLI 解析：sessions JSONL | `src-tauri/src/session_manager/providers/grokbuild.rs` | ✅已融合可用 | `modules/agent_sessions_grokbuild.rs` | 对齐 | S / 0.5d | — | grokbuild 解析用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-09 | Pi / Oh My Pi 解析：JSONL 项目目录；omp 同构独立 id | `src-tauri/src/session_manager/providers/pi.rs`、`src-tauri/src/session_manager/providers/omp.rs` | ✅已融合可用 | `modules/agent_sessions_pi.rs`（`pi`/`omp` 双 id） | 对齐 | S / 0.5d | 目录名含特殊字符（空格/引号/`$`）转义 | pi/omp 目录名注入用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-10 | Step Code 会话来源（v4.0.65 新增） | `src-tauri/src/session_manager/providers/stepcode.rs` | ❌未移植 | 无 | 需先摸清 Step Code 本地落盘格式再接（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M / 2d | 格式未确认 | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-11 | MCode 解析：runtime-state.sqlite | `src-tauri/src/session_manager/providers/mcode.rs` | ✅已融合可用 | `modules/agent_sessions_mcode.rs` | 对齐 | S / 0.5d | SQLite 只读 | mcode 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-12 | Copilot CLI 解析：session-state/<id>/events.jsonl | `src-tauri/src/session_manager/providers/copilot.rs` | ✅已融合可用 | `modules/agent_sessions_copilot.rs` | 对齐 | S / 0.5d | events.jsonl 事件形态 | copilot 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-13 | Qoder CLI 解析：projects CN/Global 双根 | `src-tauri/src/session_manager/providers/qoder.rs` | ❌未移植 | 无（Qoder 走 `qoder::usage` 网关台账域） | 会话阅读器与用量台账两侧需决策归属；避免重复计数（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M / 2d | CN/Global 双根隔离 | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-14 | Kimi Code 解析：state.json 会话状态 | `src-tauri/src/session_manager/providers/kimi.rs` | ✅已融合可用 | `modules/agent_sessions_kimi.rs` | 对齐 | S / 0.5d | state.json 结构 | kimi 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-15 | DSH 解析：session.v*.jsonl(.zstd) | `src-tauri/src/session_manager/providers/dsh.rs` | ✅已融合可用 | `modules/agent_sessions_dsh.rs` | 对齐（Round2 已与 cc-switch 本机 7,951 条/$332.52 对账一致） | S / 0.5d | 压缩 + 增量游标 | dsh 解析用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-16 | Agy/Antigravity 解析：多 brain 目录 transcript_full.jsonl | `src-tauri/src/session_manager/providers/agy.rs` | ✅已融合可用 | `modules/agent_sessions_agy.rs` | 对齐（909 条/$9.59 对账一致） | S / 0.5d | 多 brain 归并 | agy 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-17 | WorkBuddy CLI 解析：projects/<cwd>/<id>.jsonl | `src-tauri/src/session_manager/providers/workbuddy.rs` | ❌未移植 | 无（WB 本机日志在 `token_stats.rs` 自有域） | 若会话页要展示 WB 历史会话，需把 token_stats 的解析适配进 ProviderSpec；否则保持两域分离（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M / 2d | 两域去重 | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-18 | CodeBuddy CLI 解析：projects JSONL | `src-tauri/src/session_manager/providers/codebuddy.rs` | ✅已融合可用 | `modules/agent_sessions_codebuddy.rs` | 对齐 | S / 0.5d | — | codebuddy 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-19 | ZCode 解析：~/.zcode/cli/db/db.sqlite | `src-tauri/src/session_manager/providers/zcode.rs` | ✅已融合可用 | `modules/agent_sessions_zcode.rs` | 对齐 | S / 0.5d | SQLite 只读 | zcode 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-20 | 元数据解析：cwd/project 路径解码、session id、首条消息标题、消息数、时间戳、模型、git 分支、token 用量、成本 | `src-tauri/src/session_manager/mod.rs:27` `SessionMeta`；各 provider `scan_file` | 🟡部分移植 | `modules/agent_sessions.rs` `AgentSessionMeta`；`agent_sessions_extra_common.rs` | 本仓 meta 有 model/messageCount/sizeBytes/时间/cwd；**git 分支未透传**；usage/成本字段见 CC-SES-21 | S / 1d | meta 向后兼容 | meta 投影单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-21 | 会话内 token/成本/缓存用量（阅读器从转录自解析四桶，折 USD 展示） | `providers/*` 读取 usage；`src-tauri/src/commands/session_manager.rs` `get_session_usage_summary` 汇总账本 | 🔵在途未提交 | `src/v4/features/agent-sessions/cc-reader/usage-summary.ts`；core 解析 `agent_sessions_claude.rs` 等 | 【核心实现位于未跟踪文件 `usage-summary.ts`（git status `??`，未进入 HEAD 提交）】本仓**仅从已解析消息 meta 自聚合** token，成本多为 null（未按用量账本按会话聚合、价表折算弱）；cc-switch 另由 `session_log` 导入账本按会话汇总。详见第 5 节点名结论 | M / 3d | 口径：总 token 默认不含缓存；缓存单列 | usage-summary 纯函数测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-22 | 全文搜索：SQLite **FTS5** 虚表（trigram 分词），库存 `~/.cc-switch/session-index.db`；按文件 mtime/size/revision 增量；索引消息截断上限；requestId 取消；source 遗忘 | `src-tauri/src/session_manager/search.rs`（FTS5 建表/`search`/`replace_source`/`forget_source`/`cancel_search`）；`src-tauri/src/session_manager/search_revision.rs` | 🟡部分移植 | `modules/agent_sessions_search_index.rs`（JSON 持久化 + 内存倒排扫描，非 FTS5） | 本仓未引 FTS5：`agent_sessions_search_index.json` + 内存 `Arc<Vec<IndexSource>>`，子串/多 token AND、snippet 带 messageIndex、取消注册表齐备；语义等价但无 trigram 分词与倒排索引性能；大库冷加载 81.6MB 全量解析是已知约束 | M / 3d（若要换 FTS5） | 不新增依赖前提下的等价实现；SQLite 共库复合键 | `agent_sessions_search_index` 测试；windowing 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-23 | 会话详情 turns 解析：用户/助手/工具调用分组、工具块折叠与展开、工具结果截断 | `src-tauri/src/session_manager/providers/blocks.rs`；前端 `components/sessions/reader/` | ✅已融合可用 | `src/v4/features/agent-sessions/cc-reader/blocks.ts`、`adapter.ts` | 对齐；工具名归一化（MCP/前缀）在 blocks 层 | M / 1d | 多形态 content（字符串/块数组/对象） | blocks/adapter 纯函数测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-24 | Markdown 渲染、思考（thinking）块、diff 高亮、多模态图片预览 | `components/sessions/reader/` 消息块组件；`src-tauri/src/commands/session_manager.rs` `get_session_image`/`get_session_block_content` | 🟡部分移植 | `cc-reader/` 块渲染；`agent_sessions_image`/`agent_sessions_block_content` 命令（`commands/sessions.rs`） | 图片预览与大块懒加载命令闭环；**diff 高亮/思考块样式**需逐项核对阅读器组件覆盖；Markdown 渲染依赖既有渲染链 | M / 2d | 大消息块按需取内容 | 阅读器渲染快照测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-25 | 大文件分页/懒加载 + 虚拟列表 | `src-tauri/src/commands/session_manager.rs` `stream_session_messages`；前端阅读器窗口化 | 🟡部分移植 | `agent_sessions.rs` `messages`/`block_content`/`image`；前端 `cc-reader` 窗口化 | 本仓消息分批与块懒加载齐备；虚拟列表为自研窗口（未用 `@tanstack/react-virtual`），行高/列宽固定 56px 约束 | S / 1d | 长会话滚动性能 | windowing 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-26 | 恢复命令生成：按 provider 产出精确 CLI 续跑命令 | `src-tauri/src/session_manager/providers/mod.rs` trait 默认 `resume_command` 与各 provider 覆写：`codebuddy.rs:180`、`kimi.rs`、`qoder.rs`、`stepcode.rs`（`resume_command` 方法） | ✅已融合可用 | `modules/agent_sessions.rs` `resume_command()`；`agent_sessions_resume_terminal` | 已覆盖 claude/codex/gemini/opencode/kimi/codebuddy/copilot/pi/omp/grokbuild/mcode + agy 槽位；zcode/dsh 无稳定 CLI 契约返回 None | S / 1d | 命令字符串跨 shell 转义 | resume_command 单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-27 | 跨平台终端打开：会话 cwd 新开终端执行恢复命令；macOS 终端 Terminal/iTerm/Ghostty/Kitty/WezTerm/Kaku/Alacritty；终端选择配置 | `src-tauri/src/session_manager/terminal/mod.rs` `launch_terminal`（macOS-only resume）；`src-tauri/src/commands/terminal_launch.rs`（新会话启动） | 🟡部分移植 | `commands/sessions.rs` `agent_sessions_resume_terminal`；前端 `agent-sessions.ts` `resumeAgentSessionInTerminal` | cc-switch 的 resume 终端**仅 macOS**；本仓 resume 终端走 Windows（wt/PowerShell/cmd），与上游平台口径不同；Linux/macOS 终端模拟器列表未在本仓实现。无终端配置时回退复制命令并提示 | M / 2d | 跨平台终端探测；cwd 缺失不在错误目录打开 | 终端命令构造测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-29 | 会话 Markdown 导出：整会话转录 / 单条 turn 转 Markdown；可写 `.md` 文件 | `src/components/sessions/reader/exportMarkdown.ts` `transcriptToMarkdown`/`turnToMarkdown`；`src-tauri/src/commands/session_manager.rs` `export_session_markdown` | ✅已融合可用 | `cc-reader/exportMarkdown.ts`；`agent-sessions.ts` `exportAgentSessionMarkdownDesktop`；`commands/sessions.rs` `agent_sessions_export_markdown`；浏览器端 `cc-reader/markdown.ts` 锚点下载 | 整会话 `.md` 文件导出桌面端 Tauri 保存闭环；浏览器端锚点下载兜底；单条转 Markdown 字符串齐备。详见第 5 节点名结论 | S / 1d | 导出不含 Key/对话敏感字段（阅读器文本） | markdown 生成纯函数测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-31 | 删除策略：按 provider 删除会话文件；部分 provider 阻断删除并提示去原生客户端删；删后清转录缓存与搜索索引；无回收站/撤销 | `session_manager/providers/*` `delete_handler`；`src-tauri/src/commands/session_manager.rs` `delete_session`/`delete_sessions` | 🟡部分移植 | `modules/agent_sessions.rs` 各 `delete_handler`；`commands/sessions.rs` `agent_sessions_delete`/`delete_many` | 本仓同为永久删除；claude/codex/gemini/pi/omp 等无 delete_handler（阻断）；**无回收站/恢复/撤销**（回收站仅账号域 `account.rs`，不覆盖会话文件） | M / 2d（若要补回收站） | 永久删除不可逆；活跃会话拒绝删 | delete handler 单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-34 | Codex 统一会话历史迁移：unified session bucket 配置注入/剥离 + 历史会话搬迁（开关驱动） | `src-tauri/src/codex_history_migration.rs`（3200+ 行）；`src-tauri/src/codex_config.rs` `inject_codex_unified_session_bucket`/`strip_codex_unified_session_bucket`；`settings.rs` `unify_codex_session_history` | ❌未移植 | 无（core 内无 `unify_codex_session_history`/`codex_history_migration` 对应物） | 属 Codex 账号切换时的历史归并，与会话阅读器不同域；需要按 Codex 目录布局独立移植（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | L / 5d | 配置注入/剥离可逆；历史搬迁幂等 | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-35 | Codex 会话磁盘占用统计 / 压缩 rollout 管理（compression 开关、磁盘用量） | `src-tauri/src/commands/session_manager.rs` `get_codex_session_compression`/`get_codex_sessions_disk_usage` | ❌未移植 | 无对应命令 | 阅读器只读侧未暴露压缩管理/磁盘占用（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d | — | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SES-36 | 搜索索引状态/清空/取消后台搜索 | `src-tauri/src/commands/session_manager.rs` `sync_session_index`/`clear_session_index`/`cancel_search`/`index_status` | ✅已融合可用 | `commands/sessions.rs` `agent_sessions_sync_index`/`index_status`/`clear_index`/`cancel_content_search`；API `agent-sessions.ts` | 对齐；索引就绪度探测与回退实时扫描 | S / 0.5d | 后台线程生命周期 | 索引状态/取消测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T12 · CC-USG · 用量统计、计价与查询面板（47 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-USG-01 | 数据源分类与链路：proxy 代理实时记账 + session_log 本地日志扫描 + codex_session/gemini_session/opencode_session 等会话源；`data_source` 字段区分 | `src-tauri/src/services/usage_stats.rs` 数据源归并；`src-tauri/src/services/session_usage.rs` `data_source`；`src-tauri/src/database/schema.rs` `proxy_request_logs.data_source` | 🟡部分移植 | `modules/usage_stats.rs` `sync`/`overview`/`logs`；`usage_stats_scan.rs`/`scan_extra.rs` | 本仓 usage_stats 记录**仅来自本地日志扫描**；网关/代理侧请求不入 usage_stats 账本（网关另有 `token_daily.rs`/`gateway_ledger.rs`/`proxy_kpi_view.rs` 台账域）。数据源筛选维度见 CC-USG-40 | M / 3d | 两账本口径隔离，避免重复计费 | overview/logs 聚合测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-02 | proxy 实时记账链路：代理转发路径解析 usage，写 `proxy_request_logs`（四桶 token、成本、provider/model、latency、status_code、cost_multiplier、streaming、created_at） | `src-tauri/src/proxy/usage/logger.rs`；`src-tauri/src/proxy/usage/parser.rs`；`src-tauri/src/proxy/usage/calculator.rs`；`schema.rs:261 proxy_request_logs` | ❌未移植 | 无（`proxy_kpi_view.rs` 仅读 `proxy-kpi.json` 当日计数器；`gateway_ledger.rs` 为 Trae/Qoder 逐日账本） | 缺「代理每请求 token/成本落 usage 记录」链路；若要把网关请求并入用量大盘，需在网关写路径补记录并回写 usage_stats 存储（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | L / 5d | 网关写路径稳定性；只记元数据不落正文（隐私 D29） | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-03 | 本地日志扫描编排：多扫描器汇总 imported/skipped/reconciled/filesScanned/suspectedDuplicates/deferredFiles/errors；压缩转录透明读取；延迟文件队列 | `src-tauri/src/services/session_usage.rs` `sync_all_unlocked` | ✅已融合可用 | `modules/usage_stats.rs` `sync`；`usage_stats_scan.rs` `scan_and_merge` | 对齐；结果口径 imported/skipped/reconciled/filesScanned/suspectedDuplicates/deferredFiles/errors 一致 | M / 1d | 扫描失败不阻断其他扫描器 | sync 结果结构测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-04 | Claude projects jsonl 扫描器 | `src-tauri/src/services/session_usage.rs` Claude 分支 | ✅已融合可用 | `modules/usage_stats_scan.rs` | 对齐 | S / 0.5d | — | claude 扫描对账用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-05 | Codex rollout 扫描器（含 zstd 压缩、requestId 去后缀逻辑名） | `src-tauri/src/services/session_usage_codex.rs` | ✅已融合可用 | `modules/usage_stats_scan.rs` `parse_codex_file` | 对齐；压缩前后不重复记账 | M / 1d | 压缩解压 | codex 扫描测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-06 | Gemini tmp logs 扫描器 | `src-tauri/src/services/session_usage_gemini.rs` | ✅已融合可用 | `modules/usage_stats_scan.rs`（gemini 分支） | 对齐 | S / 0.5d | — | gemini 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-07 | OpenCode SQLite 扫描器 | `src-tauri/src/services/session_usage_opencode.rs` | 🔵在途未提交 | `modules/usage_stats_scan_extra.rs` | 【核心实现位于未跟踪文件 `usage_stats_scan_extra.rs`（git status `??`，未进入 HEAD 提交）】对齐（Round2：opencode 69 条/$0 与 cc-switch 一致） | S / 0.5d | SQLite 只读 | opencode 用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-08 | DSH 扫描器 | `src-tauri/src/services/session_usage_dsh.rs` | 🔵在途未提交 | `modules/usage_stats_scan_extra.rs` | 【核心实现位于未跟踪文件 `usage_stats_scan_extra.rs`（git status `??`，未进入 HEAD 提交）】对齐 | S / 0.5d | — | dsh 对账用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-09 | Agy/Antigravity 扫描器 | `src-tauri/src/services/session_usage_agy.rs` | 🔵在途未提交 | `modules/usage_stats_scan_extra.rs` | 【核心实现位于未跟踪文件 `usage_stats_scan_extra.rs`（git status `??`，未进入 HEAD 提交）】对齐 | S / 0.5d | — | agy 对账用例（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-10 | Grok Build CLI 用量扫描器 | `src-tauri/src/services/session_usage_grokbuild.rs` | ❌未移植 | 无 | 会话阅读器有 grokbuild 解析，用量扫描器缺（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d | — | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-11 | Grok Build **Desktop** 用量：经 `~/.cursor/hooks.json` 注册 `stop` hook 写本地文件导入；保留空 hooks 列表兼容 Grok CLI；不记对话内容；daemon 日志补子代理用量不重复计数；用户自带 Key 子代理不记；默认开、仅装桌面端时显示 | `src-tauri/src/services/session_usage_grokbuild_desktop.rs`（v4.0.65 新增） | ❌未移植 | 无 | 涉及 hook 安装/卸载与本地文件协议，需独立设计隐私与回滚（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | L / 4d | 改用户 hooks.json 属外部配置；隐私边界 | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-12 | Pi / OMP 用量扫描器 | `src-tauri/src/services/session_usage_pi.rs`、`src-tauri/src/services/session_usage_omp.rs` | ❌未移植 | 无 | 会话阅读器已覆盖，用量扫描缺（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d | — | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-13 | MCode 用量扫描器 | `src-tauri/src/services/session_usage_mcode.rs` | ❌未移植 | 无 | 同上（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d | — | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-14 | Copilot CLI 用量扫描器 | `src-tauri/src/services/session_usage_copilot.rs` | ❌未移植 | 无 | 同上（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d | — | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-15 | Qoder CLI 用量扫描器 | `src-tauri/src/services/session_usage_qoder.rs` | ❌未移植 | 无（Qoder 用量在 `qoder::usage` 网关台账域） | 决策账本归属，避免双算（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d | — | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-16 | Kimi Code 用量扫描器 | `src-tauri/src/services/session_usage_kimi.rs` | ❌未移植 | 无 | —（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d | — | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-17 | CodeBuddy CLI 用量扫描器 | `src-tauri/src/services/session_usage_codebuddy.rs` | ❌未移植 | 无（CodeBuddy 本机日志在 `token_stats.rs` 域） | 账本归属决策（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d | — | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-18 | CodeBuddy IDE 用量扫描器 | `src-tauri/src/services/session_usage_codebuddy_ide.rs` | ❌未移植 | 无（IDE 会话复制在 `codebuddy_ide_session.rs`） | —（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d | — | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-19 | Step Code 用量扫描器（v4.0.65 新增） | `src-tauri/src/services/session_usage_stepcode.rs` | ❌未移植 | 无 | 与 CC-SES-10 同源缺口（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M / 1d | 格式未确认 | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-20 | ZCode 用量扫描器 | `src-tauri/src/services/session_usage_zcode.rs` | ❌未移植 | 无 | —（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d | — | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-21 | WorkBuddy 本机日志 Token 统计（自有等价域） | cc-switch 对应 WB 会话源扫描 | ♻️本仓有等价或更强替代 | `modules/token_stats.rs`（WB/CodeBuddy CLI/IDE Token 解码、去重、按时间聚合）；`token_daily.rs` 逐日落库 | 本仓自有台账域，口径与 cc-switch usage_stats 账本不同；不要并入 CC-USG 扫描器清单 | 已落地 | 仅聚合数字 + 脱敏标识，不返正文 | token_stats/token_daily 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-22 | 增量游标：`session_log_sync` 表记录每文件 last_line_offset/last_byte_offset/mtime/size/parser_state；Claude 路径字节游标 seek 增量读；外部重写指纹兜底 | `schema.rs:373 session_log_sync`；`src-tauri/src/services/session_usage.rs` 游标读写 | 🟡部分移植 | `modules/usage_stats_model.rs` `ScanCacheFile`/`ScanCacheEntry`/`FileFingerprint`（mtime/size 指纹 + 扫描缓存文件） | 本仓用 JSON 扫描缓存 + 文件指纹，语义等价增量；非 SQLite 游标表；字节级 offset seek 与 parser_state 续跑口径需核对 | M / 2d | 外部原地重写（同尺寸/更大）检测 | 扫描缓存指纹测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-23 | 去重：request_id + data_source 唯一键；会话行 request_id 为 `session:<message-id>`；proxy↔session_log 按 app_type+token+model+provider 重叠匹配；`session_usage_dedup` 表 | `src-tauri/src/services/usage_stats.rs` 去重；`session_usage.rs:331` request_id+data_source；`schema.rs session_usage_dedup` | 🟡部分移植 | `modules/usage_stats_model.rs` `canonical_cache_key`；`usage_stats_scan.rs` 去重合并 | 本仓按规范化缓存键去重；**proxy/session 重叠归并口径**缺（因 proxy 记录链路未移植，见 CC-USG-02） | M / 2d | 跨源重复计费风险 | 去重纯函数测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-24 | Token 四桶：input / output / cache_read / cache_creation，分桶成本字段 | `src-tauri/src/proxy/usage/calculator.rs` 四桶；`schema.rs proxy_request_logs` 列 | ✅已融合可用 | `modules/usage_stats_model.rs` `UsageRecord`（input/output/cache_read/cache_creation 四成本字段 + total_cost_usd） | 对齐 | S / 0.5d | — | 四桶成本计算测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-25 | Input 语义模式 0/1/2：0=LEGACY（input 含 cache_read，需减 cache_read）；1=TOTAL（input 含 cache_read+cache_creation，两者都减）；2=FRESH（input 已是 fresh，不减） | `src-tauri/src/services/sql_helpers.rs` `INPUT_TOKEN_SEMANTICS_LEGACY/TOTAL/FRESH`；`fresh_input_tokens` 归一 | ✅已融合可用 | `modules/usage_stats_scan.rs` fresh input 口径（Round2 测试 `fresh_input_tokens_matches_cc_switch_semantics`） | 对齐三语义；归一后总输入口径一致 | S / 1d | 误减/漏减导致输入失真 | fresh input 语义测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-26 | 内置定价表：seed 硬编码常见模型四桶单价 + models.dev/modelinfo.dev 在线目录同步补充未收录模型 | `src-tauri/src/services/model_pricing.rs`；`schema.rs:302 model_pricing`；`usage_stats_models_dev` 同步 | ✅已融合可用 | `modules/usage_stats_pricing.rs`；`usage_stats_models_dev.rs`；`pricing.rs` `builtin_price_table()` | 对齐；内置保守默认 + 远端目录只补未收录、不覆盖内置/用户声明 | M / 1d | 未收录模型按 0 计，不臆造 | pricing 合并优先级测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-27 | 自定义定价覆盖：用户按模型改价，覆盖内置；存独立定价表（本仓 pricing.json） | `src-tauri/src/services/model_pricing.rs` 用户覆写；`schema.rs model_pricing` | ✅已融合可用 | `modules/usage_stats_model.rs` `PricingFile`/`PricingEntry`（`pricing.json` 覆盖价）；`usage_stats.rs` `saveUsageStatsPricing`/`deleteModelPricing` | 对齐；同名用户条目优先内置 | S / 0.5d | 覆盖价与目录同步互不污染 | 定价覆盖合并测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-28 | 峰谷价：DeepSeek V4 Flash/Pro 家族按供应商时段分 peak/off_peak；官方工作日 UTC 01–04、06–10 + 中国法定节假日表；另支持 Weekdays/Daily/Ollama 时段；表价等于高峰价时空闲 ×0.5，否则高峰 ×2；记录持久化档位 | `src-tauri/src/proxy/usage/peak_pricing.rs` | 🔵在途未提交 | `modules/usage_stats_peak.rs`（Round2 §2.9 对齐） | 【核心实现位于未跟踪文件 `usage_stats_peak.rs`（git status `??`，未进入 HEAD 提交）】对齐；按本仓供应商台账 baseUrl/slots 匹配已知分峰谷供应商，未配置不猜；`pricing_tier` 持久化 | M / 1d | 多供应商不一致时不判峰谷 | `deepseek_peak_pricing_applies_tier_and_factor`、peak 6 项测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-29 | 长上下文倍率（context tier，如 >200k 价格倍率） | `src-tauri/src/proxy/usage/codex_pricing.rs:118 LONG_CONTEXT_THRESHOLD = 272_000`；`:122-129 adjust_context`（app=codex、input 含缓存 > 272000 且模型在 `supports_tiers`（:77-90 gpt-6 系）内时 input/cache 读写 ×2、output ×1.5；注释明确不改缓存基价、Fast 可叠加） | 🟡部分移植 | `crates/buddy-switch-core/src/modules/usage_stats_scan.rs:993-998`（`codex_supports_tiers(&model)` 与 `delta.input > 272_000` 会话导入侧整单 ×2/×1.5；该文件为已跟踪文件 ` M`，含未提交修改） | 原报告误判上游无长上下文加价，实测上游 `codex_pricing.rs` 明确有 `adjust_context` 且供代理请求、会话导入、补价回填三处共用。本仓已在**会话日志扫描导入**侧实现对齐（>272k 且命中 tier 模型 ×2/×1.5），差集在：① 网关/代理实时请求计费侧未核到统一叠加 `long_context` 的等价调用；② `supports_tiers` 模型白名单版本随上游更新同步。建议把长上下文判断下沉到统一计价纯函数，供会话扫描与代理计费共用。 | S/1d（剩余差集估；原规模列写“已落地”） | — | —（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-30 | Service tier（priority/flex）计价倍率 | `src-tauri/src/proxy/usage/codex_pricing.rs:11 SpeedTier`（Standard/Fast/Ultrafast）、`:19 SpeedTier::parse`（priority/fast→Fast，ultrafast→Ultrafast）、`:97 ultrafast_rate`（gpt-6.2 系 2027-03-01 太平洋时前 ×3 促销，之后/其他指定模型 ×6，`:95` `ULTRAFAST_PROMO_ENDS_AT`）、`:106 speed_rate`（Fast ×2）、`:63 proxy_multiplier` | 🟡部分移植 | `crates/buddy-switch-core/src/modules/usage_stats_scan.rs:841-844`（`CodexSpeedTier` 与 `thread_settings_applied` 完整快照解析）、`:993` 速率档倍率计算（Fast ×2 仅 supports_tiers 模型、Ultrafast 按模型/促销期 ×3 或 ×6）；`usage_stats_model.rs:85` 注释口径 | 原报告误判 service_tier 仅记录不计价：上游 `codex_pricing.rs` 明确用 service_tier 乘整单倍率（Fast ×2 / Ultrafast ×3 促销或 ×6）。本仓会话导入扫描侧已实现等价倍率，剩余差集为：① 代理网关实时请求计费侧未统一叠加 service_tier 倍率；② 促销截止时间戳与模型白名单需随上游维护。与 CC-USG-29 合并下沉到同一计价纯函数。 | S/1d（剩余差集估；原规模列写“已落地”） | — | —（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-31 | 供应商成本倍率 cost_multiplier（按 provider 叠加在成本上） | `src-tauri/src/proxy/usage/calculator.rs` `CostCalculator::calculate_for_app` multiplier | 🟡部分移植 | `modules/pricing.rs` `cost_usd`；`usage_stats_model.rs` 成本字段 | 本仓价表/成本核算链路在；**provider 级 cost_multiplier 叠加**未在 usage_stats 记录层显式建模，需核对成本公式是否接入倍率 | S / 1d | 倍率口径影响成本绝对值 | 成本计算测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-32 | 汇率 USD→CNY（及其他币种）：在线源拉取 + 手动覆盖 + 缓存 12h（对齐 `AUTO_RATE_MAX_AGE_MS`）+ 固定兜底；持久化 auto/manual 汇率 | `src-tauri/src/services/exchange_rates.rs`；前端 `components/usage/` 汇率换算 | ✅已融合可用 | 前端 `src/v4/features/usage/cc/logic.ts` `DEFAULT_EXCHANGE_RATES`（CNY 6.8 兜底）/`useMoneyDisplay`；API `fetchUsageExchangeRates` | 对齐；手动 > 自动 > 兜底；缓存有效期 12h | S / 1d | 离线时兜底汇率 | 汇率选择纯函数测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-33 | 成本计算公式：四桶 token × 单价；缓存创建 1h 1.6× / 5min 5× 缓存读倍率；成本精度（rust_decimal / f64） | `src-tauri/src/proxy/usage/calculator.rs` `calculate_for_app` | 🟡部分移植 | `modules/usage_stats_model.rs` `money6`；`usage_stats_pricing.rs` 重算 `recompute_record_cost` | 本仓 f64/money6 口径；缓存创建/读倍率与上游 1.6×/5min 口径需逐项核对；未用 rust_decimal | M / 1d | 浮点累计误差 | 成本公式单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-35 | 大盘 KPI 卡片：总 token / 总费用 / 缓存 token / 缓存命中率 / 延迟等 Hero 指标 | `src/components/usage/UsageHero.tsx` | ✅已融合可用 | `src/v4/features/usage/cc/UsageHero.tsx`；`usage-charts` 口径适配 | 对齐；读不到/无数据给 `—` 不伪造 0（诚实空态） | S / 0.5d | — | Hero 指标纯函数测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-36 | 趋势折线 / 堆叠面积图（日维度 token 与成本） | `src/components/usage/UsageTrendChart.tsx` | ✅已融合可用 | `usage/cc/UsageCharts.tsx` | 对齐；趋势按窗口 join 后披露覆盖率 | S / 0.5d | 图表库 recharts | 趋势数据构建测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-37 | 模型 / 供应商 / App 分布统计表（排行与占比） | `src/components/usage/ModelStatsTable.tsx`、`src/components/usage/ProviderStatsTable.tsx` | ✅已融合可用 | `usage/cc/StatsTables.tsx`（模型+供应商合并） | 对齐；表内排序/列宽由 `statsColumns.ts`/`tableLayout.ts` | S / 0.5d | — | 分布表测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-38 | 时段热力图（heatmap，按小时/星期分布） | `src/components/usage/UsageHeatmap.tsx` | ✅已融合可用 | `usage/cc/heatmap.ts` | 对齐 | S / 0.5d | — | heatmap 纯函数测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-39 | 项目排行 / 时段分布视图 | cc-switch 分布表含项目维度；前端统计列配置 | 🟡部分移植 | `usage/cc/StatsTables.tsx`/`statsColumns.ts` | 项目维度排行若在本仓聚合缺对应 group by，需补；时段分布由热力图覆盖 | S / 1d | — | 待核对（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-40 | 筛选维度：时间范围 today/7d/30d/custom、app、provider/model、**数据源**（proxy/session_log 等） | `components/usage/` 筛选器；`usageStatsOverview` 入参 appType/providerName/model/startDate/endDate | 🟡部分移植 | `usage/cc/UsageDateRangePicker.tsx`；`usageStats.ts` 过滤器；`types.ts` `RequestLogFilters` | 时间/app/model 筛选齐备；**数据源（proxy/session_log/...）筛选未暴露**（与 CC-USG-02 proxy 链路缺失同源） | S / 1d | 数据源枚举随链路补齐 | 筛选合并纯函数测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-41 | 请求明细表：分页、虚拟滚动、行展开请求明细 | `src/components/usage/RequestLogTable.tsx`、`src/components/usage/TablePagination.tsx`、`src/components/usage/RequestDetailPanel.tsx` | ✅已融合可用 | `usage/cc/RequestLogTable.tsx`；`RequestDetailPanel.tsx`；`usage_stats.rs` `logs`/`request_detail` | 对齐；分页 offset/hasMore，单条明细 found=false 诚实空态 | S / 1d | 大表分页性能 | 分页/明细测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-42 | 列显示配置：可隐藏/排序请求日志列，偏好持久化 | `src/components/usage/requestLogColumns.ts`、`src/components/usage/RequestLogColumnsMenu.tsx`、`src/components/usage/statsColumns.tsx` | ✅已融合可用 | `usage/cc/ChecklistMenu.tsx`、`statsColumns.ts`、`tableLayout.ts`；`useUsageSettings` 持久化 | 对齐；列菜单右对齐防裁切（Round2 §2.9 修复） | S / 0.5d | 偏好存 usageDisplay 设置 | 列配置纯函数测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-43 | 用量导出 **Excel 多 sheet**：Overview、Provider Statistics、Model Statistics、Daily Statistics、Request logs、导出说明 sheet；真实日期单元格；支持当前筛选或全部历史；跨源去重与加速估算口径同页面；日统计含明细已裁剪日期；分批读避免长锁库；临时文件原子替换；错误信息 API Key 脱敏；不含 Key 与对话内容（v4.0.65 `0a3490bc`） | `src-tauri/src/services/usage_export.rs`（`zip` crate 手写 OOXML，**未用** rust_xlsxwriter/calamine）；`src-tauri/src/commands/usage.rs` `export_usage_data` | ❌未移植 | 无 usage_export 模块；`src/v4/features/usage/cc/` 无 UsageExportDialog | 上游用 `zip::ZipWriter` 手写最小 OOXML（无 xlsx 第三方库）；本仓需新增导出服务 + 前端对话框；脱敏/原子替换/分批读取要求随移植带入（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | L / 4d | 长历史导出锁库；导出隐私（Key/正文禁入） | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-44 | 用量导出 **CSV**：仅请求日志，UTF-8 带 BOM，文本字段公式注入防护 | `src-tauri/src/services/usage_export.rs` CSV 分支；`src-tauri/src/commands/usage.rs` | ❌未移植 | 无 | 随 CC-USG-43 一并落地；BOM 与公式转义需保留（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d | 同 43 | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-45 | 实时刷新：记录变更事件通知（Tauri event emit / Web SSE），前端失效重取；刷新间隔可配 | `services/usage_events` 通知中枢；前端 `useUsageData` 订阅；设置刷新间隔 | ✅已融合可用 | `modules/usage_stats_events.rs` `subscribe`/`notify_records_changed`/version；`usage/cc/useUsageData.ts`；`UsageSettingsSheet.tsx` 刷新间隔 | 对齐；边沿触发 + 版本号，错过通知可轮询/可见性刷新兜底；回调 panic 隔离 | S / 1d | 不保证投递顺序 | 订阅/通知生命周期测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-47 | models.dev 目录同步：配置（自动同步开关/周期）、手动同步、同步结果记录、目录选择模型回填定价 | `src/components/usage/ModelsDevPickerDialog.tsx`、`src/components/usage/ModelsDevAutoSyncPanel.tsx`；`src-tauri/src/services/model_pricing.rs` | ✅已融合可用 | `usage/cc/ModelsDevImportDialog.tsx`；`usage_stats.rs` `syncModelsDevPricing`/`getModelsDevSyncConfig`/`recordModelsDevSyncResult` | 对齐 | M / 1d | 目录网络可达性 | 同步配置/结果测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-50 | 火山/BytePlus 模型名版本点→横杠精确回退查价：跳过 `claude-*`/`gpt-*`；定向回填 + 启动补算 $0 记录（`d0d72838`） | `src-tauri/src/services/usage_stats.rs:3101-3111` 火山/BytePlus 版本点号转横杠回退（`:3106` `dashed_version_dot(&candidate.model_id)`，函数定义 `:3750`）；`:3119` `log_pricing_scope_matches` 精准回填范围筛选 | ❌未移植 | `modules/usage_stats_models_dev.rs`（仅命名空间/日期后缀归一，未发现点→横杠 BytePlus 回退） | 本仓有 `normalize_codex_model_strips_namespace_and_dates` 类归一；BytePlus 点杠回退与 $0 补算未移植（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d | 误匹配其他厂商模型 | 待补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-USG-51 | 功能开关语义：Sessions / Usage stats 开关；Usage stats 关闭只停会话日志导入、路由请求仍记账；停用 App 时停止导入用量/删除会话；项目快照跳过关闭功能槽位 | `settings` 功能开关；扫描器启停判断 | 🟡部分移植 | `modules/usage_stats_settings.rs`；`agent_sessions` 设置 `preferredTerminal` | 开关语义需逐项核对：本仓 sessionAutoSync 开关已有；「停用 App 停导入/删会话」「快照跳过关闭槽位」边界需对照上游补全 | M / 2d | 开关关闭后行为可观测 | 开关行为测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T13 · CC-SYN · WebDAV / S3 云同步（18 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-SYN-01 | WebDAV 云后端接入：`enabled / auto_sync / base_url / username / password / remote_root / profile / encryption_key / status` 字段，Basic 认证 | `src-tauri/src/settings.rs:187 WebDavSyncSettings`（189-206 字段） | ❌未移植 | 全仓 grep `webdav/WebDav/WEBDAV`（crates、src-tauri、src）零命中 | 本仓无任何 WebDAV 同步通道；如需跨机同步，先定云后端选型，再落 `crates/buddy-switch-core/src/modules/` 新模块 + server 侧通道（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/8d | WebDAV 客户端依赖、远端目录权限、并发写 | `tests/msw` 无 WebDAV 夹具；需补（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-02 | WebDAV 远端目录探测/列表/上传下载：按 `remote_root` 拼路径，Profile 多套配置隔离 | `src-tauri/src/services/webdav_sync.rs`（`upload`/`download`/`manifest` 读写）；`src-tauri/src/services/webdav.rs`（HTTP 客户端） | ❌未移植 | 同上零命中 | 落点同 CC-SYN-01；远端路径前缀、目录创建、404/401 分支需单独处理（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/4d | 代理环境下 WebDAV 连通性 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-03 | S3 兼容对象存储后端：`endpoint / region / bucket / access_key_id / secret_access_key / remote_root / preset / encryption_key / status`，支持 MinIO/R2/OSS/COS/OBS 等 | `src-tauri/src/settings.rs:266 S3SyncSettings`（272-292 字段） | ❌未移植 | 全仓 grep `s3_/S3Client/aws-sdk/minio` 零业务命中（`src-tauri/src/qoder_web.rs` 一处 `S3` 为序号注释） | 本仓无对象存储同步；若引入需自建签名或引 aws-sdk，注意二进制体积（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/8d | S3 厂商兼容差异、CORS/内网 endpoint | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-04 | S3 SigV4 签名**手写**：`hmac` + `sha2` crate 构造签名派生链，**未用 aws-sdk**；canonical request / string-to-sign / signing-key 逐级 HMAC-SHA256 | `src-tauri/src/services/s3.rs`（`use hmac`/`use sha2`；`Authorization`/`x-amz-*` 构造段）；`src-tauri/Cargo.toml` 依赖 `hmac`/`sha2`，无 `aws-sdk-*` | ❌未移植 | 本仓 `Cargo.toml` 无 hmac/sha2/aws-sdk 依赖 | 融合时可复用其手写 SigV4 实现（无 SDK 体积负担），但需补各厂商端点回归（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/5d | 签名与时区/路径编码边界；开源许可 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-05 | S3 寻址风格：AWS/OSS/COS/OBS 域名走 virtual-hosted style；自定义端点/MinIO/R2 默认 path-style | `src-tauri/src/services/s3.rs`（endpoint 域名判定分支） | ❌未移植 | 无 | 与 CC-SYN-03/04 同批落地；path-style 切换需在设置页暴露（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/1d | 虚拟主机域名 DNS 解析 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-06 | 同步内容范围：**SQLite 全量 SQL dump（`db.sql`）+ Skills 目录打包（`skills.zip`）**；Providers/MCP/Prompts/Skills/Profiles/settings/路由配置随库快照走 | `src-tauri/src/services/sync_protocol.rs`（artifact 枚举：`db.sql`、`skills.zip`）；`src-tauri/src/services/webdav_sync.rs`/`s3_sync.rs`（打包编排） | ❌未移植 | `crates/buddy-switch-core/src/modules/backup.rs`、`backup_sections.rs` 为本仓本地 JSON 分区备份，非云端 SQL dump | 云同步的快照包形态需与本仓 JSON 分区备份对齐：要么云通道复用本地备份产物，要么另走 DB dump（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/3d | dump 与热写一致性；大库打包体积 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-07 | 排除本地运行态：`proxy_request_logs / provider_health / session_log_sync / model_pricing` 等表不进同步快照 | `src-tauri/src/services/sync_protocol.rs`（自动同步表过滤清单段） | ❌未移植 | 本仓 `backup_sections.rs` 表驱动分区表，可扩展“排除运行态”勾选 | 落点：在分区表新增“运行态不备份/不同步”标记（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/2d | 漏排除导致日志/用量被跨机覆盖 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-08 | 冲突策略：**整份快照覆盖写**，无双向合并、无 last-write-wins 时间戳比较、无设备 ID / 版本向量 / 多设备冲突副本 | `src-tauri/src/services/webdav_sync.rs`（upload 直接覆盖远端 manifest+artifacts）；`src-tauri/src/services/s3_sync.rs`（同构）；`src-tauri/src/services/sync_protocol.rs` 无 merge/vector 字段 | ❌未移植 | 本仓 `export_import.rs` 导入按 uid 去重合并；无云端合并策略 | 风险提示：多设备并用时覆盖会丢改；融合前需决策是否引入 revision/device_id 与冲突副本（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/3d | 数据丢失风险，需产品先拍板合并语义 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-09 | Manifest 结构：`device_name / created_at(RFC3339) / artifacts(map) / snapshot_id(= 各 artifact 哈希的哈希)`；无 device_id、无 revision | `src-tauri/src/services/sync_protocol.rs`（Manifest 结构体与 `snapshot_id` 计算） | ❌未移植 | 无 | 若后续做多端冲突，manifest 需补 device_id/revision 字段（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/2d | 字段向后兼容 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-10 | 下载校验：按 manifest 校验 `size` 与 SHA256；ETag / 本地与远端 manifest hash 持久化用于变更判断 | `src-tauri/src/services/sync_protocol.rs`（size+SHA256 校验段）；`src-tauri/src/settings.rs:162 WebDavSyncStatus`（`last_remote_etag`/`last_local_manifest_hash`/`last_remote_manifest_hash`） | ❌未移植 | 无 | 融合时必须保留完整性校验；ETag 仅 WebDAV 语义，S3 用 `ETag`/`LastModified`（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/2d | 哈希算法选型 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-11 | 云数据可选加密：PBKDF2-HMAC-SHA256 **600,000 次迭代**，盐 16B，AES-256-GCM（`ring`），nonce 12B，tag 16B，AAD = HEADER‖SALT，魔数 `CCSWITCH ENC v2`；留空密钥则不加密 | `src-tauri/src/services/sync_crypto.rs:13`（`ITERATIONS`/`SALT_LEN`/`NONCE_LEN`/`TAG_LEN`）、`:53 derive_key`、`:90 encrypt`、`:128 decrypt`；格式头段 | ❌未移植 | `crates/buddy-switch-core/src/modules/crypto_at_rest.rs:56` 本地备份加密：PBKDF2-HMAC-SHA256 **600,000**、盐16、nonce12、tag16、AES-256-GCM，但用 `aes-gcm` crate 而非 ring；密钥进 OS 钥匙串 | 加密参数两者对齐；差异在实现 crate 与密钥托管。云通道可复用本仓 `crypto_at_rest`，但需补云密码独立校验与盐/nonce 随包存储（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/3d | GCM nonce 复用；密码强度 | 本仓 `crypto_at_rest` 单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-12 | 加密密钥校验：HMAC-SHA256 对固定消息 `cc-switch-sync-key-check-v2` 做口令校验，盐+tag 存 manifest，**密码本身不落盘** | `src-tauri/src/services/sync_crypto.rs`（key-check HMAC 段） | ❌未移植 | 本仓 `crypto_at_rest.rs` 有主密钥托管，未见独立“口令校验消息” | 融合云加密时补口令校验消息，避免错误口令静默解出乱码（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/1d | 校验消息可被当作 oracle | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-13 | 同步凭据与加密密钥落盘：WebDAV password / S3 secret_access_key / encryption_key 明文存本机 settings 存储，**不入钥匙串**；keyring/secret-service 仅用于 AGY 登录与 Codex keyring 模式 | `src-tauri/src/settings.rs:197 password`、`:278 secret_access_key`、`:292 encryption_key`（凭据明文存本机 settings，不入系统钥匙串；上游 keyring 调用见 `src-tauri/src/services/agy_account/keychain.rs` 与 `src-tauri/src/services/kimi_oauth/mod.rs`） | ❌未移植 | `crates/buddy-switch-core/src/modules/crypto_at_rest.rs` 主密钥优先 OS 钥匙串（macOS security / Linux secret-tool / Windows Credential Manager），隔离 home 下回退文件 | 融合云同步时凭据应走本仓钥匙串通道，避免明文落盘；这是相对 cc-switch 的安全增强点（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/2d | 钥匙串不可用回退路径 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-14 | 远端版本保留/快照清理：远端只留当前快照，无“保留最近 N 个云快照”策略；本地备份侧另有保留策略（见 CC-BAK） | `src-tauri/src/services/webdav_sync.rs`/`s3_sync.rs`（无远端列表清理逻辑） | ❌未移植 | 无 | 若需云快照回溯，需补远端列表 + 按 N/日期清理；当前 cc-switch 亦无此能力（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/2d | 误删远端快照 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-15 | auto_sync 触发：本地 DB 表变更信号 → **1000ms 防抖 / 10s 最大等待**后自动**仅上传**；无定时 interval、无退出前上传 | `src-tauri/src/services/auto_sync.rs:23 MAX_AUTO_SYNC_WAIT_MS`、防抖段；`src-tauri/src/services/webdav_auto_sync.rs`/`src-tauri/src/services/s3_auto_sync.rs`（仅 `upload` 分支，无 download） | ❌未移植 | 本仓 `background.rs`/`scheduler.rs` 有后台任务与定时任务框架，但无云同步触发 | 落点：复用本仓后台任务框架挂云同步；防抖/最大等待参数可照搬（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/3d | 防抖风暴；退出前未落盘上传 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-16 | 同步方向：自动同步只上传；下载/合并仅手动触发；无“启动后延时拉取远端最新” | `src-tauri/src/services/auto_sync.rs`（上传单向上报）；`webdav_sync.rs`/`s3_sync.rs` 手动 download 命令 | ❌未移植 | 无 | 融合时明确首启拉取策略与双向方向（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/1d | 覆盖本地未提交改动 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-17 | 同步状态/错误通知：`last_sync_at / last_error / last_error_source / last_remote_etag / manifest hash` 持久化并在设置页展示；失败有状态位 | `src-tauri/src/settings.rs:162 WebDavSyncStatus`（164-172 字段） | ❌未移植 | `crates/buddy-switch-core/src/modules/notify.rs` 为 Webhook/IM 推送，本地历史落 `notify_log.jsonl`；与“同步状态回显”不同层 | 云同步状态需独立状态位 + 设置页回显；失败可接本仓 notify 通道告警（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/2d | 错误信息截断避免泄露凭据 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYN-18 | 多套云配置 Profile：`profile` 字段区分多份 WebDAV/S3 配置，可切换 | `src-tauri/src/settings.rs:201 profile`、`:284 profile` | ❌未移植 | 无 | 随云通道一起设计；本地 `external_accounts_backup.rs` 已有多账号导出经验可参考（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/1d | 配置切换误绑 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T14 · CC-BAK · 数据库备份、迁移保护与维护（10 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-BAK-01 | SQLite online backup API 一致性快照：rusqlite `backup` feature 在线拷贝热库，避免热写不一致 | `src-tauri/src/database/backup.rs`（`Backup::new`/online backup 段）；`src-tauri/Cargo.toml` rusqlite backup feature | 🟡部分移植 | `crates/buddy-switch-core/src/modules/backup.rs`（JSON 信封快照，非 SQLite online backup API）；`crates/buddy-switch-core/src/modules/migrate.rs` | 本仓备份为 JSON 分区信封，未走 rusqlite online backup；若 DB 体量增大或需二进制级回滚，再评估在线备份 API | M/4d | 热库一致性；备份期间写入阻塞 | 本仓 `backup.rs` 单测 |
| CC-BAK-02 | 备份目录与文件命名：时间戳 + 类型前缀，受保护快照（protected）与自动快照区分 | `src-tauri/src/database/backup.rs`（备份文件名/目录构造段） | 🟡部分移植 | `crates/buddy-switch-core/src/modules/backup.rs`（备份文件路径/命名段）；`backup_sections.rs` 分区表 | 对齐命名约定与保护标记；本仓需补“受保护快照不被自动清理” | M/2d | 路径遍历/越界覆盖 | 本仓路径守卫单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-BAK-03 | 保留策略：默认保留 **10** 份；可配最大总 MB（默认不限）；自动备份间隔 **24h**；按数量 + 总字节双维度清理 | `src-tauri/src/database/backup.rs:543 effective_backup_interval_hours`、`:743 effective_backup_retain_count`、`:744 effective_backup_max_total_bytes`；`src-tauri/src/settings.rs:2034`（默认 24）、`:2039`（默认 10）、`:2050`（可选 MB） | 🟡部分移植 | `crates/buddy-switch-core/src/modules/backup.rs`（自动备份 daily、retain 7；未见最大总 MB 维度） | 补“最大总字节”清理维度与间隔可配；保留数量/默认值对齐 | M/2d | 清理误删最新备份 | 本仓备份清理单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-BAK-04 | 备份完整性校验：恢复前 `quick_check`/`integrity_check`，校验失败拒绝恢复 | `src-tauri/src/database/backup.rs`（`quick_check`/integrity 段） | ❌未移植 | 本仓 `backup.rs` 未见 SQLite integrity 校验环节 | 融合恢复链路前补完整性校验；JSON 信封可加 schema/哈希校验（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 校验误报/漏报 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-BAK-05 | 恢复前自动安全备份：执行恢复/导入前强制先打一份快照（protected），失败可回滚 | `src-tauri/src/database/backup.rs`（restore 前 safety backup 段）；`src-tauri/src/commands/import_export.rs`（导入前快照） | ✅已融合可用 | `crates/buddy-switch-core/src/modules/backup.rs:566 snapshot_before_import`（导入前强制快照）；`backup.rs` 恢复前再快照 | 本仓已具备同语义；补回滚入口与恢复失败兜底即可 | M/1d | 快照空间不足 | 本仓 `snapshot_before_import` 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-BAK-06 | 跨版本 schema 迁移兼容；`SCHEMA_VERSION = 32`；拒绝打开版本更新的数据库（downgrade 拒绝） | `src-tauri/src/database/mod.rs:71 SCHEMA_VERSION`、`:333`（version > SCHEMA_VERSION 拒绝）、`:380 stored_user_version_exceeds_supported`；`src-tauri/src/database/migration.rs` | 🟡部分移植 | `crates/buddy-switch-core/src/modules/migrate.rs`、`config.rs`；`src-tauri/src/` DB 初始化段 | 本仓有迁移模块；需补“库版本高于应用版本”的硬拒绝分支 | M/2d | 迁移不可逆 | 本仓 migrate 单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-BAK-07 | 迁移前备份失败 **fail-closed**：`AppError::PreMigrationBackup` 阻断；前端三选一对话框（重试 / 不备份继续走 `init_allowing_failed_backup` / 退出），不静默跳过 | `src-tauri/src/database/mod.rs:265`（PreMigrationBackup 注释）、`:271 init_allowing_failed_backup`、`:347`（返回 PreMigrationBackup）；前端对话框配合 | ❌未移植 | 本仓未见“迁移前备份失败”的三选一阻断流程 | 落地迁移前置备份护栏；失败默认阻断，不允许裸奔升级（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d | 用户误选“继续”；跨平台对话框 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-BAK-08 | 启动分批 incremental vacuum：**512 页/批**，`PRAGMA incremental_vacuum(512)`，批间释放连接，避免长事务阻塞；新库 `PRAGMA auto_vacuum = INCREMENTAL` | `src-tauri/src/database/mod.rs:74 VACUUM_BATCH_PAGES`、`:306/:398 auto_vacuum=INCREMENTAL`、`:424 incremental_vacuum_in_batches`、`:431/:432`（512 页/批） | ❌未移植 | 本仓未见分批 vacuum 逻辑 | 库增大后评估接入；批大小/批间释放连接照搬（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | vacuum 期间 IO 压力 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-BAK-09 | 导入导出：SQL dump（备份 `.db` 文件）+ Skills 目录 zip；外部账号/凭据走独立备份 | `src-tauri/src/commands/import_export.rs`（dump/导入编排）；`src-tauri/src/services/sync_protocol.rs`（skills.zip） | 🟡部分移植 | `crates/buddy-switch-core/src/modules/export_import.rs`（账号 JSON 解析/去重合并/导出）；`external_accounts_backup.rs`（第三方积分账号导出导入）；`session_backup.rs` | 本仓以 JSON 为交换格式，缺 SQLite dump 与 skills zip 打包；按产品需要决定是否补二进制备份格式 | M/4d | JSON 与 DB schema 漂移 | 本仓 `parse_accounts_json`/`merge_import_records` 纯函数测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-BAK-10 | 备份产物加密：可选口令加密备份文件；主密钥托管本机 | `src-tauri/src/database/backup.rs`（本地备份默认明文，加密走 sync_crypto 通道） | ♻️本仓有等价或更强替代 | `crates/buddy-switch-core/src/modules/crypto_at_rest.rs`（AES-256-GCM + PBKDF2 600k，密钥进 OS 钥匙串，隔离 home 回退文件）；`backup.rs` 加密备份产物段 | 本仓密钥托管强于 cc-switch；融合云/本地备份加密时以本仓 `crypto_at_rest` 为准 | M/2d | 钥匙串回退明文 | 本仓 `crypto_at_rest` 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T15 · CC-ENV · 环境变量、工具链版本/安装与出口网络（20 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-ENV-01 | 环境变量检测词表：按应用前缀匹配——Claude `ANTHROPIC_`、Codex `OPENAI_`、Gemini `GEMINI_`/`GOOGLE_GEMINI_`、Grok `XAI_API_KEY` 精确名 | `src-tauri/src/services/env_checker.rs`（per-app keywords 段） | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/env_check.rs`（同套真值表移植） | 【核心实现位于未跟踪文件 `env_check.rs`（git status `??`，未进入 HEAD 提交）】已对齐；新增应用时同步两边词表 | M/0.5d | 前缀误伤 | 本仓 env_check 真值表单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-02 | Unix shell rc 文件扫描：`.bashrc/.bash_profile/.zshrc/.zprofile/.profile` + `/etc/profile`、`/etc/bashrc` | `src-tauri/src/services/env_checker.rs`（rc 文件清单段） | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/env_check.rs`（同清单） | 【核心实现位于未跟踪文件 `env_check.rs`（git status `??`，未进入 HEAD 提交）】已对齐 | M/0.5d | 权限/不可读文件 | 本仓 env_check 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-03 | Windows 注册表环境变量扫描：HKCU 与 HKLM `Environment` 键 | `src-tauri/src/services/env_checker.rs`（Windows registry 段） | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/env_check.rs`（注册表段） | 【核心实现位于未跟踪文件 `env_check.rs`（git status `??`，未进入 HEAD 提交）】已对齐 | M/0.5d | 注册表读权限 | 本仓 env_check 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-04 | 冲突检测：rc 文件覆盖当前 live 配置时告警；**进程当前 env 刻意不纳入扫描**（避免误判） | `src-tauri/src/services/env_checker.rs`（冲突告警/不扫进程 env 注释段） | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/env_check.rs`（只读告警定位） | 【核心实现位于未跟踪文件 `env_check.rs`（git status `??`，未进入 HEAD 提交）】已对齐只读语义 | M/0.5d | 告警误报 | 本仓 env_check 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-05 | 未覆盖的 shell：fish config、PowerShell profile（`$PROFILE`）不扫描 | `src-tauri/src/services/env_checker.rs`（清单无 fish/PS profile） | ❌未移植 | 本仓 `env_check.rs` 同缺 fish/PowerShell profile | 若目标用户用 fish/PS，补对应配置文件探测（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 多 shell 解析差异 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-06 | 环境变量一键清理：Windows 注册表值删除（真实写操作） | `src-tauri/src/services/env_manager.rs`（registry delete 段） | ❌未移植 | 本仓 `env_check.rs` 为只读告警，无写清理；`process.rs`/`programs.rs` 为进程管理 | 本仓目前不代改注册表/rc；如要做清理，先补确认弹窗与备份（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 误删用户环境变量 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-07 | rc 文件行级清理：按匹配行从 rc 文件**真实删除**（非注释保留） | `src-tauri/src/services/env_manager.rs`（rc 行删除段） | ❌未移植 | 无对应写路径 | 同 CC-ENV-06；落点为备份后行级删除（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 行匹配误伤、文件编码 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-08 | 清理前 rc 备份到 JSON；无“一键恢复 rc”命令 | `src-tauri/src/services/env_manager.rs`（清理前备份 JSON 段） | ❌未移植 | 无 | 若做清理，必须先备份并提供恢复入口（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1d | 备份丢失则不可恢复 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-09 | 代理环境变量注入/检测：`HTTP_PROXY/HTTPS_PROXY/NO_PROXY` 等 | `src-tauri/src/commands/env.rs`（代理段）；env_checker 词表未含 proxy | ❌未移植 | `crates/buddy-switch-core/src/modules/net.rs`、`proxy.rs`（代理运行态）；未见 env 层 proxy 注入检测 | 代理 env 与网关代理是两层；按需补 env 层展示（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 代理 env 与网关冲突 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-10 | CLI 工具目录：18 个受管 CLI（详见附录 B），版本探测 + 安装源识别 + 生命周期编排 | `src-tauri/src/commands/misc.rs:170 ToolSpec` / `static TOOLS`；`src-tauri/src/commands/tool_discovery.rs`、`src-tauri/src/commands/tool_version.rs` | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/tool_version.rs`（只探测版本 + 生成指引命令文本，不代跑安装/升级） | 【核心实现位于未跟踪文件 `tool_version.rs`（git status `??`，未进入 HEAD 提交）】本仓已有版本探测骨架；缺安装源识别与执行编排（见 12-14） | M/3d | 工具清单与前端面板对齐 | 本仓 tool_version 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-11 | 版本探测：按工具跑 `--version`/专用 probe 命令，正则/前缀解析版本号 | `src-tauri/src/commands/tool_version.rs:1507 version_probe_payload`、`:1745 try_get_version`；`src-tauri/src/commands/misc.rs` 探测命令段 | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/tool_version.rs`（探测与解析段） | 【核心实现位于未跟踪文件 `tool_version.rs`（git status `??`，未进入 HEAD 提交）】补齐各工具版本正则；识别失败回退提示 | M/3d | 版本输出格式漂移 | 本仓 tool_version 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-12 | 安装源识别：npm/pnpm/bun/brew formula/cask/mise/nix/volta/nvm/fnm/scoop/winget/独立安装脚本；按 PATH-only preflight 判定管理器 | `src-tauri/src/commands/misc.rs:1116`（known manager 检测）、`:833`（volta/nvm/fnm 归 npm 渠道）、`:879`（InstallMethod 映射） | ❌未移植 | 本仓 `tool_version.rs` 未识别安装源 | 融合生命周期前先做安装源探测表（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/4d | 多管理器并存归属歧义 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-13 | 安装/升级执行：原生 argv 调用（不经批处理脚本），进程组隔离，stdout/stderr 线程捕获，进度事件流式回传；后台执行而非仅开终端 | `src-tauri/src/commands/tool_process.rs`（Command 构造/进程组/输出线程段）；`src-tauri/src/commands/tool_lifecycle_progress.rs`（进度事件）；`src-tauri/src/commands/tool_lifecycle_command.rs`（计划/执行编排） | ❌未移植 | 本仓无后台代装/代升级执行链路；`process.rs` 为客户端进程探测 | 这是工具生命周期最重的一块；需执行沙箱、进度通道、失败回滚（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/6d | 安装脚本副作用、权限、PATH 刷新 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-14 | 卸载：npm/pnpm/bun/brew 渠道可自动卸载；独立安装脚本安装的工具不支持自动卸载（提示手动） | `src-tauri/src/commands/tool_uninstall.rs`（按渠道分支；standalone 不可卸段） | ❌未移植 | 无 | 随生命周期一起评估；standalone 卸载留手动指引（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 卸载残留 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-15 | PATH 探测：登录 shell env 补全 macOS GUI 启动时缺失的 PATH；识别 nvm/volta/fnm/bun 路径 | `src-tauri/src/commands/misc.rs:1137 login_shell_env`、`:1142`（继承 PATH 合并）、`:1165`（注入 PATH） | ❌未移植 | 本仓 `programs.rs`/`process.rs` 未见登录 shell PATH 补全 | 桌面 GUI 启动场景需补 login-shell PATH 探测（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d | 登录 shell 启动慢/失败 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-16 | Step Code（step）：官方脚本目录 `~/.stepcode/bin` 识别；更新渠道 `update`；非 npm 包 | `src-tauri/src/commands/misc.rs`（step ToolSpec：`~/.stepcode/bin`、`official_update = "update"`、`not_on_npm`） | ❌未移植 | 无 | 随工具目录补齐（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1d | 脚本目录约定变化 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-17 | Grok Build：Desktop 内置 CLI 与独立 CLI **分组展示**，升级路径按渠道区分（内置随桌面端、独立走包管理） | `src-tauri/src/commands/misc.rs`（grok/Desktop 分组字段） | ❌未移植 | 无 | 分组语义需在工具面板数据模型体现（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1d | 两渠道版本混淆 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-18 | WSL 内 Codex 守护进程：读 `daemon.pid`（pid + processStartTime），`wsl.exe --exec ps`（不经登录 shell），`LC_ALL=C ps -ww -Ao pid=,etime=,command=`，**3s 超时**；支持重启守护进程 | `src-tauri/src/services/provider/codex_client_catalog.rs:195`（`PS_ARGS`）、`:198`（`WSL_PS_TIMEOUT` 3s）、`wsl.exe --exec` 段、`restart_daemon` 段 | ❌未移植 | 本仓 Codex 会话模块未见 WSL daemon 探测 | 若支持 WSL 部署 Codex，再落地；注意 WSL 不可用降级（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d | WSL 缺失/超时/进程名漂移 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-19 | 出口 IP 查询：`icanhazip.com`（IPv4）+ `ipify.org`；10s 超时；经代理出网 | `src-tauri/src/services/ip_diagnostics.rs`（两个 echo 端点 + 超时段） | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/exit_ip.rs`（移植两 echo 端点 + 超时；另加 Cloudflare trace 地区自检） | 【核心实现位于未跟踪文件 `exit_ip.rs`（git status `??`，未进入 HEAD 提交）】本仓已移植出口 IP；并补了 `api.anthropic.com/cdn-cgi/trace` 地区自检，强于 cc-switch | M/1d | 端点不可用；IPv6 回退 | 本仓 exit_ip 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENV-20 | 地区/ASN/ISP/城市/时区：`ipwho.is/{ip}` 解析；代理出口与直连对比；无 Cloudflare trace 检测 | `src-tauri/src/services/ip_diagnostics.rs`（ipwho.is 解析段） | 🔵在途未提交 | `crates/buddy-switch-core/src/modules/exit_ip.rs`（ipwho.is 字段映射 + 本仓 trace 补充） | 【核心实现位于未跟踪文件 `exit_ip.rs`（git status `??`，未进入 HEAD 提交）】已对齐并增强 | M/0.5d | 地理库归属误差 | 本仓 exit_ip 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T16 · CC-SYS · 系统托盘、窗口、更新、日志与主题（30 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-SYS-01 | 设置存储分工：设备级 UI/同步凭据存 settings 文件；DB `settings` 表存键值配置片段（rectifier/optimizer/privacy/common_config/迁移标记） | `src-tauri/src/settings.rs`（AppSettings 读写）；`src-tauri/src/database/dao/settings.rs`（DB settings 键值表） | ♻️本仓有等价或更强替代 | `crates/buddy-switch-core/src/modules/app_prefs.rs`（`app_prefs.json`：close_to_tray/language/风险确认时间）；`state_store.rs`；`config.rs` | 本仓按“宿主托管 vs 渲染层”分层落盘，职责更清晰；可对齐其 DB 键值表思路 | M/2d | 双写不一致 | 本仓 app_prefs 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-02 | 自定义配置目录：仅 `CC_SWITCH_TEST_HOME`（测试/调试隔离），**无生产 portable home 环境变量** | `src-tauri/src/config.rs:91 test_home_override`、`:92 CC_SWITCH_TEST_HOME` | ♻️本仓有等价或更强替代 | `crates/buddy-switch-core/src/modules/config.rs:47 BUDDY_SWITCH_HOME_ENV`、`:75 home_dir`、`:116 启动前护栏`（非法值拒绝 + 一次性警告回落真实 home） | 本仓有生产级 `BUDDY_SWITCH_HOME` 可移植部署，强于 cc-switch 仅测试隔离 | M/1d | 隔离 home 下钥匙串不可用 | 本仓 config 护栏单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-03 | tauri-plugin-store：用于覆盖目录/轻量配置存储 | `src-tauri/src/store.rs`、`src-tauri/src/app_store.rs`；`src-tauri/Cargo.toml` plugin-store 依赖 | 🟡部分移植 | 本仓 `config.rs`/`state_store.rs` 自管 JSON 落盘，未引 plugin-store | 按需引入；自管 JSON 已满足现有需求 | M/1d | 插件版本兼容 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-04 | 主题：浅色 / 深色 / 跟随系统（shadcn ThemeProvider），偏好存 localStorage `cc-switch-theme` | `src/hooks/useDarkMode.ts`；`src/i18n` 同层；ThemeProvider 接入 | ✅已融合可用 | `src/v4/features/` 主题层；`lib/theme.ts`（app_prefs 注释引用）；本仓 locale 外主题偏好落 localStorage | 已具备三态主题；与本仓前端主题 token 对齐 | M/1d | 系统主题切换监听 | 本仓主题相关测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-05 | 自定义主题色 / 主题 JSON 导入导出：无 | `src-tauri/src/settings.rs` 无 theme 颜色/JSON 字段；前端无导入导出 | ❌未移植 | 本仓亦无主题色定制 | 非刚需；如做需设计 token 方案（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d | 主题与内置样式冲突 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-06 | 自定义 CSS 注入机制与作用域：无 | 全仓无 customCss 注入 | ❌未移植 | 本仓亦无自定义 CSS 入口 | 不建议优先引入（样式逃逸风险）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | CSS 作用域/安全 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-07 | 字体族 / 字号设置项：无 | `src-tauri/src/settings.rs` 无 font 字段 | ❌未移植 | 本仓亦无 | 非刚需（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1d | 排版溢出 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-08 | i18n：i18next + react-i18next，8 语言 JSON 懒加载，en fallback；语言码前后端一致性约束 | `src/i18n/index.ts`（i18next 初始化/懒加载）；`src/i18n/languages.ts:7 LANGUAGES`；`src/i18n/locales/*.json` | 🟡部分移植 | `src/locales/zh.ts`、`src/locales/en.ts`、`src/locales/domains/*.en.ts`/`*.zh.ts`（**自研字典**，仅中/英 2 语言） | 本仓为自研字典双语言；若需多语言，评估迁 i18next 或补语种字典 | M/5d | 字典键漂移；RTL 布局 | 本仓 `i18n-lazy-en.test.ts`、`settings-language-row.test.tsx` |
| CC-SYS-09 | 语言一致性校验：前端 languages.ts、后端 settings.rs LANGUAGES、托盘语言映射三者由 `languages.test.ts` 对照 `languages.json`；另有 locale parity/coverage 测试 | `tests/config/languages.test.ts`；`tests/config/localeParity.test.ts`、`tests/config/localeCoverage.test.ts`；`src/i18n/languages.ts:5` 注释 | 🟡部分移植 | 本仓 `src/locales/` 无键级 parity 测试；仅 lazy-en 加载测试 | 补中/英字典键级对齐测试，防漏译/冗余键 | M/2d | 测试误拦合法冗余 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-10 | 托盘原生菜单：应用子菜单 → 供应商行；模式（直连/路由/故障转移/堆叠）；额度展示；更新就绪链接；问题；反馈；轻量模式开关；退出 | `src-tauri/src/tray.rs`（TrayEntry/菜单构造段）；`tray.rs:3300` 起菜单装配 | 🟡部分移植 | `src-tauri/src/tray.rs:1`（托盘图标/dock 可见性/轻量模式/签到）；本仓托盘菜单结构以本仓产品为准 | 本仓已有托盘骨架；菜单项按 WorkBuddy 产品线补齐 | M/3d | 菜单事件 id 与后端对齐 | 本仓 tray 相关测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-11 | macOS 原生玻璃托盘面板：独立 webview 窗口；macOS 26 `NSGlassEffectView`（Liquid Glass），更早系统 `NSVisualEffectView` Popover 材质；卡片下垫原生玻璃 | `src-tauri/src/tray_panel.rs:5`（NSGlassEffectView/NSVisualEffectView 段）；`src-tauri/src/macos_tray_window.rs`、`src-tauri/src/macos_tray_menu.rs` | ❌未移植 | 本仓 `tray.rs` 未见独立玻璃面板 webview | 若要桌面级托盘面板，再落地；objc2 桥接成本高（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/6d | macOS 版本兼容；面板失焦隐藏 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-12 | Windows 透明画布托盘面板；Linux AppIndicator 原生菜单 + Wayland 合成器原生模糊 | `src-tauri/src/tray_panel.rs:8`（Windows 透明画布）、`:10`（Linux Wayland 模糊）；`src-tauri/src/tray_panel/wayland_blur.rs` | ❌未移植 | 本仓托盘为原生菜单路线 | 跟随 CC-SYS-11 决策；Linux 路线保留原生菜单（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d | 合成器差异 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-13 | 托盘图标动态显示用量/状态；轻量模式下释放面板 webview | `src-tauri/src/tray.rs`（图标状态刷新段）；`tray_panel.rs:15 release_if_lightweight` | 🟡部分移植 | `src-tauri/src/tray.rs`（dock/轻量联动段） | 图标动态用量为增强项；按需补 | M/2d | 图标刷新频率 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-14 | 原生托盘菜单开关 `native_tray_menu`：关闭则回到系统原生菜单，不出面板 | `src-tauri/src/settings.rs`（native_tray_menu 字段）；`tray_panel.rs:35 uses_native_menu` | ❌未移植 | 本仓无面板/菜单开关 | 随面板路线一起设计（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1d | 平台差异 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-15 | 轻量模式定义：销毁主 webview；Win 隐藏任务栏图标；macOS 切 accessory 策略；停会话缓存；释放空闲连接；清缓存；收缩 DB 内存；释放托盘面板 webview；退出轻量模式时重建窗口 | `src-tauri/src/lightweight.rs`（enter/exit 全量动作段） | 🟡部分移植 | `src-tauri/src/tray.rs:120 enter_lightweight`、`:175`（窗口销毁后保活）、`:197 exit_lightweight`、`:208 apply_dock_visible` | 本仓已有销毁窗口 + dock 隐藏 + 保活；缺“停缓存/释放连接/缩 DB 内存”等资源释放动作 | M/3d | 销毁后进程存活；状态恢复 | 本仓 tray 轻量切换测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-16 | 开机自启：`auto-launch` crate（非 tauri-plugin-autostart） | `src-tauri/src/auto_launch.rs`；`src-tauri/Cargo.toml auto-launch` | ♻️本仓有等价或更强替代 | `src-tauri/Cargo.toml tauri-plugin-autostart = "2"`；`tray.rs` 自启参数联动 | 本仓用官方 autostart 插件；等价替代 | M/0.5d | 各平台自启注册位置 | 本仓自启相关测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-17 | 最小化到托盘 / 关闭窗口到托盘：关闭请求拦截后隐藏窗口 | `src-tauri/src/settings.rs`（close-to-tray 字段）；`src-tauri/src/tray.rs` 关闭拦截段 | ✅已融合可用 | `crates/buddy-switch-core/src/modules/app_prefs.rs:73 close_to_tray`（默认 true）；`tray.rs` 关闭拦截 | 已对齐；默认值一致 | M/0.5d | 关闭即退出的预期冲突 | 本仓 app_prefs 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-18 | macOS activation policy 切换：轻量/隐藏时隐藏 Dock 图标，恢复时还原 | `src-tauri/src/lightweight.rs`（accessory 策略段）；`src-tauri/src/tray.rs` apply_dock_visible | 🟡部分移植 | `src-tauri/src/tray.rs:208 apply_dock_visible`（`set_dock_visibility` 段） | 本仓 dock 可见性已具备；accessory 策略切换补全 | M/1d | 多窗口 dock 还原 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-19 | 窗口状态记忆：tauri-plugin-window-state 持久化 size/position/maximized，启动恢复 | `src-tauri/Cargo.toml` `tauri-plugin-window-state`；`src-tauri/src/lib.rs:565-569,616`（Builder 注册与 skip_initial_state）、`:2639 window_state_flags`、`:2648 save_window_state_before_exit`（隐藏/最小化窗口不保存不可靠尺寸，`lib.rs:2818-2825` 内联测试） | ♻️本仓有等价或更强替代 | `src-tauri/src/window_state.rs:6`（**不引插件**，几何存 `window-geometry.json`，500ms 防抖落盘，退出补落盘，Linux 几何与 maximized 分离） | 本仓自管 JSON，等价替代；Debounce/退出落盘细节可借鉴 | M/1d | 多显示器坐标恢复 | 本仓 window_state 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-20 | 单实例：tauri-plugin-single-instance，二次唤起聚焦/转发参数 | `src-tauri/Cargo.toml tauri-plugin-single-instance`；`src-tauri/src/lib.rs`（单实例回调段） | ✅已融合可用 | `src-tauri/Cargo.toml tauri-plugin-single-instance = "2"`；本仓 lib.rs 单实例唤起 | 已对齐 | M/0.5d | 实例参数传递 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-21 | 深链转发：tauri-plugin-deep-link，scheme `ccswitch`；导入待处理深链；单实例转发到前台 | `src-tauri/Cargo.toml tauri-plugin-deep-link`；`src-tauri/src/lib.rs`（deep-link 回调段）；`src-tauri/tauri.conf.json` scheme | ❌未移植 | 本仓 Cargo.toml 无 deep-link 插件；`main.rs` 仅本地 agent hook 命令 | 如需外部唤起/深链导入再引入（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | URL scheme 注册冲突 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-22 | 自动更新：tauri-plugin-updater，minisign pubkey；双端点（自托管 + GitHub releases）；下载签名由 updater 校验 | `src-tauri/src/app_update.rs`（updater 调用段）；`src-tauri/tauri.conf.json`（pubkey/endpoints）；`src-tauri/Cargo.toml tauri-plugin-updater` | ✅已融合可用 | `crates/buddy-switch-core/src/modules/update.rs:157 updater_manifest_urls`、`:163/166/170`（多候选 manifest URL）；`src-tauri/Cargo.toml tauri-plugin-updater = "2"`；`src/v4/features/updates/v4-updater.tsx` | 本仓已接 updater + 多候选 manifest；端点配置走 `github_config.json` | M/1d | 签名密钥保管；端点不可达 | 本仓 update.rs 单测 |
| CC-SYS-23 | 更新检查频率：首检延迟 **60s**，间隔 **6h**；enabled 且平台支持时后台静默下载 | `src-tauri/src/app_update.rs:23 FIRST_CHECK_DELAY`、`:25 CHECK_INTERVAL`、`:338`（enabled+supported 后台下载） | 🟡部分移植 | `crates/buddy-switch-core/src/modules/update.rs`（版本比对/拉取段）；调度频率由前端/后台触发 | 补首检延迟 + 周期间隔配置；本仓调度框架可复用 | M/2d | 静默下载占带宽 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-24 | 更新提示：弹窗展示 release notes（`update.body`）；确认后重启安装；便携版/Linux 不支持自安装；Windows 安装参数 `REBOOT=ReallySuppress` | `src-tauri/src/app_update.rs:96 notes`、`:230 notes`、便携/Linux 分支、Windows 安装参数段 | 🟡部分移植 | `crates/buddy-switch-core/src/modules/update.rs:209 release-notes.json`；`src/v4/features/updates/UpdateSettingsRows.tsx` | 本仓拉取 release-notes.json；补重启安装流程与平台不可用降级 | M/2d | 安装包兼容性 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-25 | 第三方遥测/报错上报：**无** sentry / posthog / umami / google-analytics / amplitude / mixpanel / datadog / bugsnag；Cargo 与 package.json 均无遥测 SDK | `src-tauri/Cargo.toml` 无遥测依赖；`package.json` 无 analytics 依赖；`src` 无 telemetry/track 调用 | ✅已融合可用 | 本仓 `crates/*/Cargo.toml`、`package.json` grep 无 sentry/posthog/umami/amplitude/mixpanel/analytics/telemetry | 两边均无第三方遥测，符合隐私基线；后续新增埋点需走隐私评审 | M/0d | — | 依赖清单审查（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-26 | 本地日志：tauri-plugin-log，`logs/cc-switch.log`，`KeepSome(4)`，单文件 **20MB** 按大小轮转，本地时区 | `src-tauri/src/lib.rs`（plugin-log 配置段：Folder target / KeepSome 4 / 20MB） | 🟡部分移植 | `crates/buddy-switch-core/src/modules/runtime_log.rs:62 MAX_PARTS_PER_DAY=4`、`:139 logs_dir`、`:147 log_file_for`（按日期分片 + 每片上限，含脱敏 `redact`） | 本仓自研日志按日期分片 + 脱敏；无 plugin-log 大小轮转；可对齐轮转策略 | M/2d | 日志泄露密钥；磁盘占用 | 本仓 runtime_log 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-27 | 崩溃恢复：panic hook 写本地 `crash.log`（5MB，2 归档，含 backtrace），**不上传** | `src-tauri/src/panic_hook.rs`（crash.log 大小/归档/backtrace 段） | ❌未移植 | 本仓 `runtime_log.rs` 未见 panic hook 落盘 | 补 panic hook 本地崩溃日志；不上传（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 崩溃信号丢失 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-28 | 独立 CLI 二进制 / 子命令：**无**。main.rs 纯桌面启动；无 clap 依赖；`src-tauri/src/bin/` 不存在 | `src-tauri/src/main.rs`（setsrc-tauri/src/run 桌面流程）；`src-tauri/Cargo.toml` 无 clap；无 bin 目录 | ♻️本仓有等价或更强替代 | `crates/buddy-switch-server/src/main.rs:1`（`buddy-switch` CLI：`serve/status/version`，`--host/--port/--no-open`，`BUDDY_SWITCH_HOST/PORT` 环境变量）；`crates/buddy-switch-server/Cargo.toml`（axum 0.7 + tokio，手写参数解析，无 clap） | 本仓有真实 CLI 入口（npm 安装形态），强于 cc-switch 纯桌面 | M/0d | CLI 参数与桌面端行为分叉 | 本仓 server 路由测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-29 | 管理面 HTTP API server：**无**。axum 仅用于本地代理网关，未暴露管理 API 供外部调用 | `src-tauri/src/` 无管理 API 路由；axum 依赖仅服务本地代理 | ♻️本仓有等价或更强替代 | `crates/buddy-switch-server/src/api.rs`（路由表）、`api_guard.rs`（Host/Origin/Content-Type 校验）、`main.rs`（57890 默认回环监听）；`Dockerfile`、`docker-compose.yml`、`.github/workflows/docker.yml`（ghcr 镜像 headless 部署） | 本仓具备 headless/Web 部署 + 管理 API + 来源校验，为 cc-switch 所无的特色能力 | M/0d | 暴露面安全；鉴权 | 本仓 api_guard/路由测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SYS-30 | 周边：剪贴板 arboard；全局快捷键：**无**；深链见 CC-SYS-21；诊断包导出 | `src-tauri/Cargo.toml arboard = "3.6"`；无 global-shortcut/hotkey 依赖 | 🟡部分移植 | 本仓 `crates/buddy-switch-core/src/modules/diagnostics.rs`（诊断包导出）；无剪贴板/全局快捷键依赖 | 诊断包导出为本仓增强；剪贴板/全局快捷键按需评估 | M/2d | 全局快捷键冲突 | 本仓 diagnostics 测试（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T17 · CC-SCOPE · 应用级 / 功能级开关、新手引导与作用域治理（6 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-SCOPE-01 | 应用级启用闸门 `managedApps`：`enabled_apps()` / `require_enabled(app)` / `set_app_managed()`；无名单＝全部启用；停用某应用先退回直连、停止读写其配置文件，**数据保留**；停用与侧栏隐藏是两个维度；Claude Desktop 借用面板需避开被停用应用；写过名单后新应用默认停用 | `src-tauri/src/scope.rs:201 enabled_apps`、`:226 require_enabled`；`src-tauri/src/settings.rs managed_apps/manages_app/set_app_managed`；`scope.rs:197 app_enabled` | ❌未移植 | closest：`crates/buddy-switch-core/src/modules/v4_policies.rs:284 agentPlugins.enabled`（按应用插件开关，非应用级启停闸门）；`biz_allowlist.rs` | 若本仓要做“按客户端启停”，需新增应用级启用名单 + 停用回退/保数据语义；先与 v4_policies 插件开关对齐口径（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/4d | 停用误杀在用会话；名单持久化兼容 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SCOPE-02 | 功能独立开关枚举 `Feature`（9 项）：Mcp、Skills、Prompts、Plugins、Sessions、Auth(授权中心)、Usage(用量统计)、Routing、Stack(聚合/Aggregation)；存储于设备级设置 `disabledFeatures`，`set_feature_enabled` 写回 | `src-tauri/src/scope.rs:39 enum Feature`（40-56 变体）、`:76 as_str`、`:109 switched_on`、`:114 feature_disabled`；`settings.rs disabled_features/set_feature_enabled` | ❌未移植 | 本仓 crates 无 `Feature::` 枚举与 disabledFeatures 存储；`v4_policies.rs` 仅按插件/规则 enabled 布尔 | 落地统一 Feature 开关表；注意与现有 v4_policies 插件开关避免两套口径漂移（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d | 开关与后端能力脱节 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SCOPE-03 | 功能关闭语义与依赖回退：Auth 关闭只隐藏侧栏入口，后端仍可用，待重登自动恢复；Usage 关闭只停会话日志导入；Routing/Stack 关闭时在用应用先退回直连，失败则保持开并启动续退；**Stack(聚合) 依赖 Routing**，路由关则聚合关；关闭槽位跳过项目快照；重启用不误删既有数据，手改优先 | `src-tauri/src/scope.rs:105 enabled`（Stack 依赖 Routing）、`:118 enabled_for`、`:129 require`、`:148 require_for`；Auth/Usage/Routing 注释段（`:17-20`） | ❌未移植 | 本仓未见功能级回退语义；`routing_registry.rs`/`route_decision.rs` 为路由决策本体（归业务域） | 融合开关时必须逐项定义关闭回退；依赖关系（Stack→Routing）需在枚举层表达（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d | 关闭后路由残留；数据删除风险 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SCOPE-04 | 作用域治理测试：源码扫描禁止裸 `AppType::all()` 遍历；确需遍历全部应用处必须标注 `// 不看启用：<原因>`，否则测试 `app_loops_go_through_enabled_apps` 失败 | `src-tauri/src/scope.rs:10-12`（约定注释）；`src-tauri/src/scope.rs` 内嵌 `app_loops_go_through_enabled_apps` 测试 | ❌未移植 | 本仓 `scripts/check-scope-registry.cjs`（作用域注册表校验，偏前端/注册表）；无 Rust 侧遍历闸门扫描 | 补 Rust 侧“遍历必须走 enabled_apps”的静态/测试护栏（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 注释漏标误拦 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SCOPE-05 | 新手/升级引导 tour：`setupTourSeen` / `begin_initial_setup` / `complete_initial_setup`；10 步 tour；最后一步原子保存；跳过策略；升级老用户按版本标记重看 | `src-tauri/src/scope.rs:182 begin_initial_setup`、`:187 finish_initial_setup`；前端 tour 组件与 `setupTourSeen` 标记 | ❌未移植 | 本仓无 tour/onboarding；`crates/buddy-switch-core/src/modules/app_prefs.rs` 仅有“首次启动风险确认时间”偏好；前端无 tour 组件 | 按需评估引导流程；本仓已有风险确认弹窗可作首启拦截起点（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d | 多版本升级重看策略 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-SCOPE-06 | 首启待设置闸门：`initial_setup_pending()`（`awaits_initial_setup` 且供应商表为空）；未完成前 `app_enabled` 不纳入任何应用；选择前退出下次启动重新询问；选择（确认或跳过=全部启用）后原子收起 | `src-tauri/src/scope.rs:177 initial_setup_pending`、`:182 begin_initial_setup`、`:187 finish_initial_setup`、`:197 app_enabled`、`:210 enabled_apps` 待设置分支 | ❌未移植 | 本仓无首启待设置闸门；`precondition.rs`/`first-load` 校验属启动前置检查（归业务域） | 与 CC-SCOPE-05 同批设计；待设置期不读写任何客户端配置（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 中途退出状态丢失 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


#### 主表 T18 · CC-ENG · 工程化、构建裁剪、测试体系与 CI 供应链（14 条，计入 §7）

| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| CC-ENG-01 | Rust 测试规模：`#[test]`/`#[tokio::test]` 内嵌单测 + `src-tauri/tests/` 48 个集成测试文件（按工具/命令/MCP 分组） | `src-tauri/src/**/*.rs` 内嵌 `#[cfg(test)]` 测试；`src-tauri/tests/`（实测 32 个 `.rs` 文件 / 16,163 物理行，含子目录集成测试） | ♻️本仓有等价或更强替代 | `crates/**/*.rs` 约 5113 行测试标记；本仓 Rust 单测 + 纯函数测试齐备 | 两套自有体系；按本仓习惯维护 | M/0d | 集成测试环境依赖 | 本仓 Rust 单测（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENG-02 | 前端 vitest workspace 3 projects：`node-unisolated` / `node-isolated` / `jsdom`（不同环境隔离） | `vitest.workspace.ts`（三 project 定义） | 🟡部分移植 | 本仓仅 `vitest.config.ts` 单配置；`vitest run` 单套 | 若前端测试环境分化，再拆 workspace projects | M/2d | 项目隔离配置漂移 | 本仓 `vitest.config.ts` |
| CC-ENG-03 | MSW mock：`tests/msw` handlers 拦截后端命令/接口 | `tests/msw/`（handlers 目录）；`package.json msw` 依赖 | ❌未移植 | 本仓 package.json 无 msw；前端测试走纯函数/组件 Testing Library | 如需命令层 mock 再引 MSW；当前以纯函数测试为主（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d | mock 与真实契约漂移 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENG-04 | Testing Library：@testing-library/react + jest-dom + user-event 组件测试 | `package.json` devDeps；`src/**/*.test.tsx` | ✅已融合可用 | 本仓 `package.json`：`@testing-library/dom`、`@testing-library/react`、jsdom、vitest | 已具备组件测试栈；user-event 可按需补 | M/0.5d | 组件渲染环境 | 本仓 234 个前端测试文件（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENG-05 | Playwright/E2E：**无** Playwright 依赖与配置 | `package.json` 无 playwright；`.github/workflows` 无浏览器 E2E 工作流 | 🟡部分移植 | 本仓 `scripts/e2e-tooltip-hover.mjs`、`web-tooltip-e2e.yml`（自研脚本级 E2E，非 Playwright） | 非 Playwright 路线；保持自研脚本 E2E | M/1d | E2E 稳定性 | 本仓 web-tooltip-e2e 工作流（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENG-06 | nextest：`src-tauri/.config/nextest.toml`，CI 用 `--profile ci`，矩阵分片 2 | `src-tauri/.config/nextest.toml`；`.github/workflows/ci.yml`（nextest profile/shard 段） | ❌未移植 | 本仓 Rust 测试走默认 runner；无 nextest 配置 | 测试量大后评估引入 nextest 提速（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | nextest 与既有测试兼容 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENG-07 | CI 工作流：ci（门禁矩阵）、release、labeler、schema-version、stale、sync-r2、wsl2-nightly | `.github/workflows/`（ci.yml/release.yml/labeler.yml/schema-version.yml/stale.yml/sync-r2.yml/wsl2-nightly.yml） | ♻️本仓有等价或更强替代 | 本仓 `.github/workflows/`：build.yml、docker.yml、pages.yml、pr-check.yml、reopen-issue-command.yml、rust-unix-tests.yml、rust-windows-tests.yml、web-tooltip-e2e.yml | 两套自有 CI；本仓按桌面/CLI/镜像分流水线 | M/0d | 工作流维护成本 | 本仓 CI（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENG-08 | CI 门禁：typecheck、clippy、fmt、nextest、vitest、knip、tauri build 矩阵 | `.github/workflows/ci.yml`（typecheck/clippy/fmt/nextest/vitest/knip/build 步骤） | 🟡部分移植 | 本仓 `pr-check.yml`、`rust-unix/windows-tests.yml`；scripts 下 check-* 门禁 | 对齐门禁矩阵；补齐 fmt/typecheck 强制项 | M/2d | 门禁耗时 | 本仓 check-* 脚本（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENG-09 | knip 死代码/未用导出检查：`knip.json` 配置 entry/exports/unused 规则 | `knip.json`；`package.json knip` 脚本 | ❌未移植 | 本仓 `scripts/check-dead-code.cjs`、`analyze-unused-commands.cjs`、`check-drawer-registry.cjs` 自研死代码/未用导出检查 | 本仓自研门禁等价；可借鉴 knip 规则覆盖度（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d | 误报合法导出 | 本仓 check-dead-code（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENG-10 | 命令契约一致性检查：前端 `invoke("<cmd>")` 字符串 vs 后端 `generate_handler` 登记命令名 | `tests/lib/registeredCommands.test.ts`（invoke 列表 vs handler 登记比对） | ✅已融合可用 | `scripts/check-api-contract.cjs`（校验前端 call 字符串、ROUTES、server `api.rs` 路由、`src-tauri/src/lib.rs` 登记、demo 案例五处一致）；`check-api-contract.selftest.cjs` | 本仓契约校验跨桌面/服务双通道，覆盖面更广 | M/0d | 字符串契约无编译期保护 | 本仓 check-api-contract（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENG-11 | locale parity / coverage 检查：键对齐、覆盖率测试 | `tests/config/localeParity.test.ts`、`tests/config/localeCoverage.test.ts` | 🟡部分移植 | 本仓仅 `i18n-lazy-en.test.ts`；缺键级 parity | 补中/英字典键级对齐测试（见 CC-SYS-09） | M/1d | 冗余/缺失键 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENG-12 | 工程优化：code-inspector-plugin（源码定位）、prettier、picomatch 依赖 | `package.json`：code-inspector-plugin、prettier、picomatch | 🟡部分移植 | 本仓 vite/tailwind/typescript 工具链；无 code-inspector-plugin | 按需补源码定位插件；prettier 规则对齐 | M/1d | 工具版本 | 无（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENG-13 | 构建包体/安全：主 crate `opt-level="s"`，依赖 `opt-level="z"`，lto thin，codegen-units 16，strip 符号；Tauri `removeUnusedCommands` | `src-tauri/Cargo.toml` profile 段；`src-tauri/tauri.conf.json` removeUnusedCommands | 🟡部分移植 | 本仓 Cargo profile 与 tauri 配置未逐项对齐；`scripts/check-cross.ps1`/打包脚本 | 对齐 release profile 优化与未用命令裁剪；注意 strip 对调试影响 | M/2d | 优化与可调试性权衡 | 本仓打包脚本（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |
| CC-ENG-14 | CI 供应链安全：默认 `contents: read`（workflow 级 + job 级）；三方 action pin commit SHA（paths-filter / pnpm-setup / rust-toolchain），官方 action 用 tag（checkout@v6 / setup-node@v6）；签名 secret 走环境变量；Linux secret-service 集成 | `.github/workflows/ci.yml:14`（permissions contents:read）、`:28`（job 级 read）、`:53/:226/:444`（SHA pin）、`:158/:185`（env 段）；`src-tauri/Cargo.toml` secret-service（Linux）；打包脚本 | 🟡部分移植 | 本仓 `docker.yml`/`build.yml`；密钥走 CI env；`scripts/package-linux.sh`、`package-macos.sh`、`package-windows.ps1` | 复核本仓 action 是否统一 pin SHA、permissions 是否最小化；补 secret-service 集成检查 | M/2d | 供应链投毒；secret 泄露 | 本仓 CI 配置审查（测试位置：上游/本仓上述证据模块内联 `#[cfg(test)]` 或对应命令/组件测试；未单列独立文件名） |


---

## §5 既有移植文档声明与代码逐条对账

本仓历史上已形成多份移植方案/评审文档（多数位于 `docs/specs/` 或为未跟踪草稿）。本次以 v4.0.65 / v4.0.64 最新源码和当前工作树代码为准，逐条核验既有声明：

| 既有文档 | 文档主要声明/立场 | 本次源码复核结论 | 完全移植融合方案处理 |
|---|---|---|---|
| `docs/specs/FUSION-PLAN-2026-12.md`（🔵 未跟踪本地文件，从未入 git） | ① 假设本仓“SQLite 真源”或主张统一进 DB；② 认为“网关插件”已交付（引用 `scripts/check-gateway-plugin.cjs` 与 `src/v4/mock/plugin-catalog.json`）；③ 红线不移植 WebDAV/S3 云同步、Claude 桥等部分项；④ 四方（cc-switch / magpie 等）能力挑选融合 | ① 实测本仓核心供应商与配置真源是 **`~/.buddy-switch` JSON 文件 + 跨进程锁**（`provider_store.rs`/`providers.rs`），不是 SQLite（`sec1_3` §1.5.2 专节详证；SQLite 主要用于会话搜索索引等局部域）；② 所称 `scripts/check-gateway-plugin.cjs` 与 `src/v4/mock/plugin-catalog.json` 在当前工作树和 `git log --all` 中**均不存在**；`plugin_host` 源码注释写明“S0 只注册、影子校验，不接网关热路径”；③ 本用户要求**完全移植+真融合**，旧“只挑选部分”口径需推翻重议 | ① 新存储设计尊重 JSON 真源现实并给出增量迁移而非推倒重来（见总方案存储融合章）；② 插件热路径执行从零落地真实链路；③ 旧红线全部列入 §DP 拍板表（推翻/保留/修改条件均写明理由），不再静默沿用 |
| `docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md`（🔵 未跟踪本地文件） | §2.9 行 109 把「FTS5、每会话用量、继续/换 Agent、会话 Markdown 导出」列为已覆盖/不重复移植；§2/§2.5/§3 将 WebDAV/S3 加密同步、Codex 官方额度预耗尽保护、跨 Agent 统一供应商（universal）、用量查询 JS 脚本列为“不移植/涉红线默认 0 出站” | Part E §4.4/§4.5 代码核验：① **会话 Markdown 导出 ✅ 真闭环**（桌面保存对话框写 `.md` + 浏览器锚点兜底）；② **「继续（resume）」✅ 真闭环**，但**「换 Agent 继续」❌ 未闭环**（`AgentSwitchDialog` → `openAgentSessionTarget` 只把 Markdown 摘要 prompt 交给目标终端人工粘贴，不写目标 Agent 会话存储、不转换格式）；③ **每会话用量 🟡 半成品**（阅读器自解析 token 展示，但未接 `usage_stats` 账本按会话聚合成本与缓存明细）；④ **FTS5 ❌ 未实现**（本仓为内存倒排 + JSON 索引持久化，无 SQLite FTS5/trigram）；⑤ WebDAV/S3、Codex 额度保护（本仓已有 Codex OAuth 账号池，场景已成立）、universal、用量查询脚本**均未实现**，与代码一致但与“完全移植”目标冲突 | 修正文档口径漂移；将“换 Agent 原生会话写入与官方导入”、“代理逐请求四桶账本 + 按会话归因成本”、“Codex 额度保护”、“FTS5/trigram 搜索”、“云同步（E2E 加密）”纳入本次完全移植主排期；用量查询 JS 脚本用 MD15 同源 QuickJS 沙箱落地（不只用来算用量，也为通用中间件/Agent 插件铺路） |
| `docs/specs/CC-SWITCH-CENTER-PORT-2026-12.md`（MCP/Skills/插件三中心移植） | 声明三中心移植完成，API 与界面已接通 | `sec1_3` §3.4 实测：`center_handlers.rs` 已被跟踪（不在未跟踪列表），`mcp_center_` 命令、`skill_center_`、`agent_plugins_` 前缀命令及 `/api/center/...` 路由共 **46 条**（mcp 9、plugins 9、skills 28），`check-api-contract.cjs` 通过（`routes=512, server=482, invoke=529`）。但 MCP 标准握手客户端（rmcp）、跨源/SSE 校验、Prompt 台账、Project Profile 快照与 `disabledFeatures` 后台同步门控未闭合（CC-MCP-05、CC-PRM-01 等） | 保留已闭环的三中心资产，在其上补齐 MCP 标准 SDK 握手、Step Code 目标、Prompt 独立台账、Project Profile 事务快照与统一 Feature/Scope 门控 |
| `docs/specs/AUTH-CENTER*`（授权中心系列方案） | 多处（如 line 1114、1176、1237、1302）写明“`npm run check:capabilities` 通过（93 字段 / 10 域 / 缺项 0）”；Codex 登录与额度接入统一网关已完成 | 本次只读运行 `node scripts/check-capabilities.cjs` **退出码 1（失败）**：并行在途改动给 `ProviderMeta` 新增了 `peak_pricing`（camel `peakPricing`）字段但未登记 capability manifest。同时审计发现：① `check-capabilities.cjs` 只查 `gateway_hook` 字符串非空、`test_name` 用正则 `\bfn\s+...` 匹配普通函数冒充测试、不核数据流闭环；② Codex OAuth 登录虽通，但**串行刷新互斥、采纳 CLI 已刷新 token、401 刷新后重试一次、workspace 跨账号锁定与“他用中不写回”守卫 4 项均未闭环（CC-AUTH-06~09）**；后台自动续期缺失；macOS/Linux 账号快照钥匙串未接（仅 Windows wincred） | **Phase 0 强制修复 `peak_pricing` manifest 并升级 `check-capabilities` 校验强度**（强制 `#[test]` 锚点、网关钩子可达性测试），Codex 刷新一致性 4 条与后台续期列为**最高优先级 P0 安全项**（防串号/掉登录） |
| `docs/specs/AGENT-SWITCH-DESIGN*`（会话换 Agent 设计） | S3 断言“没有任何目标 Agent 提供公开『导入为原生会话』接口”，因此只产交接包 | Magpie 源码 `carry_opencode.go:327` 实测调用 **`opencode session import --standalone --directory <cwd> <file>`** 官方导入器，另有 6 种目标原生格式写入器（Claude/Codex/OpenCode/Grok/Pi/OMP）与 `omp --fork` | 推翻 S3 旧判断，落地 L1 摘要交接包（已有/在途保留）+ L2 六格式原生写入器 + L3 官方导入 CLI 桥三层 Carry（见 Magpie MD11-01 与总方案） |
| `docs/specs/REVIEW*`（评审文档） | 对多波次移植做评审与收口结论 | 部分评审结论建立在 v4.0.63 旧快照（`reference/cc-switch-main`）上，未覆盖 v4.0.64 Step Code、`managedApps`/`set_app_managed`、`disabledFeatures` 9 独立开关、增量 vacuum 备份 fail-closed、Grok Build Desktop 等 v4.0.64–65 新增项（UP-01…UP-11 交叉核验见 §1.6.2） | 本方案把评审基线升级为 **cc-switch v4.0.65 (`c4c6674d`) + Magpie `1161d7fa`**，新功能组全部纳入覆盖矩阵与门禁 |

**既有方案冲突的处理原则（面向当前工作树多会话并行状态）**：
1. 当前工作树有大量**已跟踪但未提交（` M`）与未跟踪（`??`）**的在途实现（主表中 31 条 🔵；另有核心文件 `agent_wiring.rs`、`prompt_files.rs`、`txn_write.rs`、`live_patch.rs`、`lastgood.rs`、`routing_rules.rs` 等参与）。方案**绝不推翻或删除这些在途工作**，而是给出“合入/改造/替换”明确映射：凡在途模块达到可用标准的（如 `prompt_files` 托管提示词、`txn_write` 意图日志雏形）作为底层基础吸收进统一引擎并补测试；凡结构导致后续无法融合的（如 `v4_policies` 只落库不被网关读取的 `routeGroups`、与 13 策略名脱节的 `plugin_host` `strategy-*` ID）给出**迁移与收敛路径**（数据迁移脚本 + 兼容读取 + 旧入口下线计划）。
2. 主表中 ♻️（26 条）是**本仓已经存在的等价或更强能力**（如 CLI/headless/Docker/HTTP 管理 API、跨进程锁事务、自有账号池、双引擎识别等）——在完全移植口径下，**保留本仓更强实现作为主体，只补齐上游外部协议兼容的薄适配层**（例如 cc-switch 云同步格式可选导入、ccswitch:// 深链格式兼容），避免为了“代码长得像上游”退化本仓已有优势。


---

## §6 未闭合清单汇总与明确不移植理由索引

### 客户端接入矩阵（CC-CLI，共 21 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-CLI-02 | ❌未移植 | 桌面端 JSON 合并 + 安装探测 + 优雅重启 + 版本目录探测整套未落地；本仓目标桌面为 WorkBuddy 宿主，可评估是否需要（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | XL（6） |
| CC-CLI-05b | ❌未移植 | 桌面 BYOK 落盘、run-modes/prefs、`state.vscdb` 只读探测、Cursor hooks 用量导入、CLI/桌面分组 UI 均缺；风险高（桌面 DB 误写）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | XL（6） |
| CC-CLI-07 | 🟡部分移植 | 缺 live `openclaw.json` 累加写入、env/tools 节点合并、JSON5 解析与 per-client 备份；本仓仅做插件目录读取 | M（1.5） |
| CC-CLI-08 | 🟡部分移植 | 缺 `config.yaml` provider 累加写入、YAML 保真、备份保留；本仓仅 MCP 矩阵与技能路径 | M（1.5） |
| CC-CLI-20 | ❌未移植 | models.json 累加写入、config.toml 默认读取、`.lock` 默认选择更新、env 目录覆盖、官方 OAuth 标记整套未落地（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M（1.5） |

### 配置读写 / 事务 / 切换保护（CC-CFG，共 19 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-CFG-01 | 🔵在途未提交 | backing 模块 `crates/buddy-switch-core/src/modules/live_patch.rs` 为**未跟踪文件**（git status `??`）；已被 `agent_wiring.rs` 与 `mod.rs:10 pub mod live_patch` 引用。块外保序靠区间替换实现，未用 indexmap；>2^53 整数不经 Number | S/1d |
| CC-CFG-02 | 🔵在途未提交 | `live_patch.rs` 未跟踪；尾随逗号仍被拒绝；块内注释属于已知限制（重排托管块时丢弃） | S/0.5d |
| CC-CFG-03 | 🟡部分移植 | 缺整文件结构化 TOML 补丁：标记块外 TOML 表/注释保真靠文本边界；表内嵌套、引号、多行字符串处理弱；MCP 下发那条 toml_edit 链路可复用 | M/2d |
| CC-CFG-04 | 🟡部分移植 | 缺 YAML 锚点/别名/注释保真；整文件结构化合并缺失；多文件 YAML 联动仅 dsh 专用 | M/1.5d |
| CC-CFG-06 | 🔵在途未提交 | `txn_write.rs` 为**未跟踪文件**（git status `??`）；意图目录 `state_dir/<target>/txn`；跨卷 rename 可能失败回滚；单进程顺序一致，跨进程并发靠 hash 兜底 | M/2d |
| CC-CFG-07 | 🔵在途未提交 | `txn_write.rs` 未跟踪；恢复三态 already-complete/rolled-forward/rolled-back 与 reference 对齐；pending 目录残留需人工兜底 | S/1d |
| CC-CFG-10 | 🟡部分移植 | 全局账号/配置备份是更强替代；但 wiring per-target 备份的 retain 上限、旧 iso 清理未落地；reference 各 client 独立备份目录策略未对齐 | M/1.5d |
| CC-CFG-11 | 🔵在途未提交 | `txn_write.rs` 未跟踪；乐观锁在事务提交点复核；与 reference `Guarded.expected_pre` 语义等价；无 mtime 维度（纯 hash） | S/1d |
| CC-CFG-15 | 🔵在途未提交 | `lastgood.rs` 为**未跟踪文件**（git status `??`）；本仓是比 reference 更强的通用 last-good（校验谓词注入、坏副本隔离、进程内恢复清单）；文件不存在时不读 `.bak`（避免把用户删除误当崩溃） | M/1.5d |
| CC-CFG-20 | 🟡部分移植 | 托管块保留逻辑在；多客户端 OAuth auth.json 保留快照、切换第三方时删除/保留策略、官方 provider 标记（如 stepcode_oauth）未全覆盖；qoder 走只读导入 | M/2d |

### Provider / 预设 / 端点 / 计价交互（CC-PRV，共 35 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-PRV-01 | 🟡部分移植 | 本仓仅移植 magpie 75 条精简字段（baseUrl/apiFormat/defaultModels/category），缺 cc 按应用家族拆分的上千条中文社区/中转预设；建议按应用分批补录，先补 Claude/Codex/Gemini 三家高频家族 | M/5d |
| CC-PRV-03 | ❌未移植 | 若后续按地区补录中转预设，需在预设结构上加 plan/region 维度并在下拉分组；当前单地址契约可先不做（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-PRV-04 | ❌未移植 | 预设静态排序需求弱，可暂不做；若要调整顺序改表内常量即可（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.3d |
| CC-PRV-05 | ❌未移植 | 前端表单已有名称/ID 检索（见 CC-PRV-32），别名可在补录预设时一并加（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |
| CC-PRV-06 | 🟡部分移植 | 需核实内置图标库覆盖度与 png 校验规则是否对齐；本仓以上传图标为主 | S/1d |
| CC-PRV-07 | ❌未移植 | 补录大量预设时需要隐藏位以避免下拉臃肿；当前 75 条规模不必做（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |
| CC-PRV-08 | 🟡部分移植 | 本仓把多端点候选落在模型 URL 层；缺 base_url 级候选列表与自定义端点管理（CC-PRV-40）；建议统一为 endpoint 候选模型 | M/2d |
| CC-PRV-10 | 🟡部分移植 | 本仓 Provider 层只产出可达性/延迟，自动选优与故障摘除由 gateway 池策略承担；需在联调层确认测速结果被池策略消费 | M/2d |
| CC-PRV-13 | 🟡部分移植 | 本仓有状态码分支与脱敏，但缺 cc 「无 UA 被 403 误判 Key 无效」的专门区分与错误页截断长度常量；建议补错误分类 | S/1d |
| CC-PRV-14 | 🟡部分移植 | 本仓有模型 mapping 表，但缺 cc 按 haiku/sonnet/opus 语义档位的默认映射与占位；需确认映射在切换/请求时实际生效 | M/2d |
| CC-PRV-16 | ❌未移植 | 文档口径：`docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md` §26 明确用量脚本不在本期，由 Rust 内置探测覆盖；若未来要开放自定义脚本解析，需引入 JS 引擎并补齐超时/内存/中断隔离（FUSION-PLAN §5.4（line 347）相关不采纳「进程内 JS 中间件」：Rust 侧无等价低成本方案；ROUND2 line 26 亦声明以 Rust 内置额度探测替代 JS 沙箱） | M/3d |
| CC-PRV-17 | ❌未移植 | 若做自定义脚本沙箱，SSRF 校验必须按 cc 这套（scheme、loopback、重定向、内网段）补齐，不能裸跑 fetch（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-PRV-18 | ❌未移植 | 同 CC-PRV-16 文档口径；中转站点余额差异大，长期可考虑模板化，但先靠内置探针覆盖（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-PRV-20 | 🟡部分移植 | 本仓有内置 USD 价格表与 models.dev 解析；需核对远程刷新频率、失败回退内置表的闭环 | M/2d |
| CC-PRV-22 | ❌未移植 | 文档口径：`docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md` §86 明确本仓台账不按应用建映射，universal 概念本期不做；后续若多客户端并存再评估（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d |
| CC-PRV-23 | ❌未移植 | 随 CC-PRV-22 一起评估；当前单台账天然无此问题（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-PRV-24 | 🟡部分移植 | 本仓有 JSON 备份导入导出与供应商预览导入，但格式契约与上游 `export_config_to_file` 的配置备份 JSON 并非逐字节/字段互操作；上游也不含 Alma 导入（原行把本仓自有导入源混入上游）。融合建议：如需跨工具搬家，补上游 config 备份格式的只读兼容导入器（不替代现有备份体系）。原 Alma/SQLite 多源导入说明已移非计数附表 NX 行备注。 | M/2d |
| CC-PRV-25 | 🟡部分移植 | 本仓支持链接查询参数导入；需核对 app 白名单、apiFormat 映射与模型档位合并规则是否对齐；链接 scheme 唤起见 CC-PRV-26 | M/1.5d |
| CC-PRV-26 | ❌未移植 | 文档口径：`docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md` §26 外链协议注册不做；桌面端可后续接 Tauri deep-link 插件（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-PRV-29 | 🟡部分移植 | 本仓协议枚举以三种主流 wire 格式为主；Gemini Native/Codex OAuth 等协议选项需核对是否在表单可选；协议互转归另一 agent | M/1.5d |
| CC-PRV-33 | ❌未移植 | 列表顺序当前按台账常量/插入序；若需要手动排序，需引入 dnd-kit 并落盘排序字段；优先级低（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-PRV-34 | ❌未移植 | 复制是便利性功能；落点在前端卡片动作 + 台账新建（清空密钥/ID）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |
| CC-PRV-36 | 🟡部分移植 | 本仓有账号-供应商绑定结构；官方卡与第三方卡的同步/切换 UI 与后端映射需逐家核对 | M/2d |
| CC-PRV-37 | 🟡部分移植 | 机制不同：上游余额查询依赖 baseUrl 自动识别后注入 usageScript JS 模板（rquickjs 沙箱执行），本仓用声明式 HTTP 探针直接查余额并写台账（不走 JS 沙箱，因此不依赖 CC-PRV-16）。差集：上游各内置模板随版本更新的脚本表达式覆盖需人工同步。建议保留本仓声明式探针为主，仅在模板覆盖不足处参考 `balanceProviders.ts` 补端点参数。 | M/2d |
| CC-PRV-40 | ❌未移植 | 与 CC-PRV-08 合并评估；多端点管理是中转厂商高频需求，建议补一张端点表（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |

### 授权中心 / OAuth / 官方订阅账号（CC-AUTH，共 40 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-AUTH-05 | 🟡部分移植 | 本仓 token 随密封台账落盘；需核实重启后是否直接复用已存 access_token 而非强制重登，以及刷新后是否回写台账 | M/1.5d |
| CC-AUTH-06 | ❌未移植 | 并发刷新可能双写/轮换冲突；建议加 per-account 刷新 Mutex 或单飞表（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-AUTH-07 | ❌未移植 | 与 CC-AUTH-05/06 配套；若要对齐需在切换前读取 CLI 槽并采纳较新 token（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1.5d |
| CC-AUTH-08 | ❌未移植 | 重放链路属代理运行时（另一 agent 域），但触发依据（401 刷新）需在账号侧提供刷新接口；需跨层确认（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-AUTH-09 | ❌未移植 | 这是 v4.0.64 重点修复；本仓缺 workspace 一致性校验与写回守卫，刷新可能把他用账号覆盖；建议优先补（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-AUTH-13 | 🟡部分移植 | DSH 链路在；钱包额度字段解析与前端授权页入口需核对 | S/1d |
| CC-AUTH-14 | 🟡部分移植 | agy 适配器在；macOS/Linux 钥匙串槽位读取本仓仅接 Windows wincred（见 CC-AUTH-34/35）；Gemini 后端额度见 CC-AUTH-26 | M/1.5d |
| CC-AUTH-15 | 🟡部分移植 | 快照与守卫在；官方额度投影走 `official_usage.rs`（31 天请求明细）；需核对写回守卫与进程探测口径 | M/1.5d |
| CC-AUTH-16 | 🟡部分移植 | CodeBuddy CLI 槽位解析较完整；额度解析与官方卡绑定需核对 | M/1.5d |
| CC-AUTH-17 | 🟡部分移植 | Qoder 链路较全；CLI 槽位切换与浏览器轮询超时/取消需核对 | M/2d |
| CC-AUTH-19 | ❌未移植 | 上游新接入账号族；本仓未跟进，需新建 adapter（登录/额度/切换）+ 注册表 + 前端入口；优先级视产品是否需要 StepFun 渠道（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d |
| CC-AUTH-20 | ❌未移植 | 上游 v4.0.65 新增；桌面进程退出/不强杀、快照切号是平台专属逻辑，需评估桌面客户端是否在支持范围（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d |
| CC-AUTH-21 | ❌未移植 | 当前依赖打开页面时刷新；长期挂住的账号可能持过期 token；建议加后台调度（临期阈值、退避、与 CC-AUTH-06 串行刷新配合）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-AUTH-22 | 🟡部分移植 | 需确认刷新后新 refresh_token 落盘、旧值不残留；与 CC-AUTH-05/06 配套 | M/1d |
| CC-AUTH-23 | 🟡部分移植 | 窗口结构在；需核对 7 天窗、resets_at 缺失兜底与前端倒计时展示 | S/1d |
| CC-AUTH-24 | 🟡部分移植 | 本仓解析窗口/套餐在；「0% 但窗口已开始」的 reset_at 判定与多窗口倒计时 UI 未确认闭环 | M/1.5d |
| CC-AUTH-25 | 🟡部分移植 | Copilot 额度解析在；SKU 与 reset_date 字段映射需核对 | S/1d |
| CC-AUTH-26 | 🟡部分移植 | 额度字段口径需对照 Gemini 接口；本仓 agy 适配器未提交改动需复核 | S/1d |
| CC-AUTH-27 | 🟡部分移植 | 各家 adapter 均有 quota 解析入口；需逐家核对接口 URL、字段、空值/错误兜底，避免「有解析函数但无定时刷新或无 UI 卡片」的半覆盖 | M/2d |
| CC-AUTH-28 | 🟡部分移植 | 池选号/粘性/冷却在 gateway 侧（另一 agent 域）；账号侧提供可用/禁用/冷却状态；需联调确认耗尽切号与 provider 绑定闭环 | M/2d |
| CC-AUTH-29 | 🟡部分移植 | 绑定结构在；官方卡-供应商双向映射需核对 | M/1d |
| CC-AUTH-30 | 🟡部分移植 | 本仓有独立终端启动工具；需核对按账号注入的环境变量集、全局配置不被改写、终端历史目录 | M/1.5d |
| CC-AUTH-31 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `lastgood.rs`（git status `??`，未进入 HEAD 提交）】本仓 lastgood 备份与回滚齐备；覆盖范围（哪些槽位走备份）需核 | S/1d |
| CC-AUTH-32 | 🟡部分移植 | 两类台账并存；混用切换时的优先级与默认选中逻辑需核对 | M/1.5d |
| CC-AUTH-33 | 🟡部分移植 | 文件集采集在；钥匙串槽位采集跨平台不齐（见 CC-AUTH-34/35） | M/1.5d |
| CC-AUTH-34 | ❌未移植 | 本仓运行环境当前以 Windows 为主；macOS 钥匙串读写未接 auth 快照；若出 macOS 包必须补（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1.5d |
| CC-AUTH-35 | ❌未移植 | 同 CC-AUTH-34；Linux 桌面包需要时再补（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-AUTH-39 | 🟡部分移植 | 同步关系在；官方卡自动生成/状态回写/删除联动需逐家核对；StepCode 卡随 CC-AUTH-19 缺 | M/2d |

### 本地代理 / 协议转换 / 路由容错 / 隐私（CC-PRX，共 49 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-PRX-02 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `browser_guard.rs`（git status `??`，未进入 HEAD 提交）】本仓回环绑定，但未核到可配置 listen_address / 0.0.0.0 暴露开关；若要局域网共享需补配置项与守卫联动 | S/1d |
| CC-PRX-03 | 🟡部分移植 | 本仓运行时 DedicatedPortManager（起停、bind 失败隔离、裸模型名端口）尚在宿主层；dedicated.rs 只做选号与分类，不启动监听 | M/2d |
| CC-PRX-07 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `env_check.rs`（git status `??`，未进入 HEAD 提交）】无实质差集；关键词映射按 app（claude→ANTHROPIC，codex→OPENAI）对齐即可 | S/0.5d |
| CC-PRX-08 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `routing_rules.rs`（git status `??`，未进入 HEAD 提交）】本仓只保留可观测条件（tokens/agent/model 等），缺 Where 全量（images/effort/folders/intent/time 等）、嵌套组、smart 策略；观测面需先补 | L/5d |
| CC-PRX-11 | 🟡部分移植 | 本仓不做单请求内跨供应商队列续写；流中途失败靠客户端整步重跑；缺代理内多候选自动重试队列与切家续写 | L/5d |
| CC-PRX-12 | 🟡部分移植 | 本仓触发状态码白名单与超时分类未显式对齐；需补可重试状态码集合与超时触发归类 | M/2d |
| CC-PRX-13 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `circuit_breaker.rs`（git status `??`，未进入 HEAD 提交）】本仓熔断器默认 `enabled=false`、进程内不落盘；缺错误率阈值/最小请求数统计与落盘健康态；默认开启策略需决策 | M/2d |
| CC-PRX-16 | 🟡部分移植 | 本仓出站强制流式，无上游流模式可配置切换与非流回退；缺按协议选 wire 的能力 | M/2d |
| CC-PRX-18 | 🟡部分移植 | 本仓以 Chat 为枢纽，Messages↔Chat 双向存在但为保真度子集；工具/思考/媒体字段需逐字段对齐补测 | L/4d |
| CC-PRX-19 | 🟡部分移植 | 本仓缺 Messages 入站 → Responses 上游直连路径；需补 Messages 到 Responses input/tools/max_output_tokens 映射 | L/4d |
| CC-PRX-20 | 🟡部分移植 | 本仓缺 Messages→Gemini 请求 parts/functionCall/thinking 映射；Gemini 上游事件归一已有，入站方向不全 | L/4d |
| CC-PRX-21 | 🟡部分移植 | 本仓 Responses→Chat 存在但为子集；input/items/工具/历史聚合对齐不足 | M/3d |
| CC-PRX-22 | ❌未移植 | 本仓未移植 Responses→Anthropic 整条链；需补请求映射（input→messages、tools、reasoning）与响应 SSE 整形（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | L/5d |
| CC-PRX-23 | ❌未移植 | 本仓未移植 Responses→Gemini 整条链（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | L/5d |
| CC-PRX-24 | 🟡部分移植 | 并行工具、Responses late arguments、Codex 历史工具回填为子集；需补并行调用索引与参数聚合 | M/3d |
| CC-PRX-25 | 🟡部分移植 | 缺 thinking signature 整流、budget 整流、reasoning_text→thinking 双字段 chunk 兼容；多字段穷举提取需对齐 | L/4d |
| CC-PRX-26 | 🟡部分移植 | 缺 PDF/document 附件转换与上游报错后兜底替换为占位；纯文本注册表预判未移植 | M/3d |
| CC-PRX-27 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `cache_inject.rs`（git status `??`，未进入 HEAD 提交）】客户端已有 cache_control 是否原样保留需核；cache_read 用量对账口径待对齐 | M/2d |
| CC-PRX-28 | 🟡部分移植 | stop 序列、system 分组、部分事件类型为子集；需产出逐事件/逐参数兼容矩阵并标注降级 | M/3d |
| CC-PRX-30 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `browser_guard.rs`（git status `??`，未进入 HEAD 提交）】无实质差集 | S/1d |
| CC-PRX-34 | 🟡部分移植 | 缺 hop-by-hop 全表与供应商级自定义 header 注入隔离；出站只带实际命中供应商 headers 的策略未核到等价 | M/2d |
| CC-PRX-35 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `cache_inject.rs`（git status `??`，未进入 HEAD 提交）】缺 Bedrock 限定、TTL 1h 字段、优化器 thinking/cache 子开关；其余主体已对齐 | S/1d |
| CC-PRX-36 | 🟡部分移植 | 本仓是 Key 级日/月预算与余额刷新，无官方 5h/周窗口头解析、阈值自动暂停到第三方与自动恢复；需补官方额度探测链 | L/4d |
| CC-PRX-37 | ❌未移植 | 本仓未移植压缩请求识别与摘要上下文交接；若需 Codex `/compact` 桥接需整链补（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d |
| CC-PRX-38 | ❌未移植 | 属历史文件读写域，代理侧未移植；本仓若需读取 Codex rollout 历史再补；zstd 仅为存储压缩，与会话压缩是两件事（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-PRX-39 | 🟡部分移植 | 本仓代理层无统一会话历史桥接；历史文件读改写、跨协议工具历史回填、会话抽屉合并均缺；注意 cc-switch 指南里的历史合并主要在配置/文件层 | L/5d |
| CC-PRX-41 | 🟡部分移植 | 本仓并非完全无自定义规则：已有 rules/words/categories/allow 与纯函数 preview（与上游不可逆正则替换不同，本仓走可逆 HMAC 占位符回填）。真实差集为：① 自定义占位符模板字符串（本仓 `shape` 是固定伪形而非自定义模板）；② 上游式内置规则逐条开关面板与自定义占位符覆写配置（`PrivacyBuiltinOverride` 对应物）；③ `preview` 未暴露成 Tauri/HTTP 预览命令，也无上游 `preview_privacy_filter` 式实时预览 UI 面板。建议仅补薄命令与配置映射层，不推翻现有可逆回填引擎。 | M/3d |
| CC-PRX-42 | 🟡部分移植 | 缺签名/budget/媒体整流与错误标记族；本仓错误归一已覆盖上下文超限，其余整流子项待补 | M/3d |
| CC-PRX-44 | 🟡部分移植 | 本仓有并发/RPM 与连接/总超时，缺首字/静默/非流三档显式配置与流空闲归因 | M/2d |
| CC-PRX-45 | ❌未移植 | 本仓缺上游报错文案识别 + 错误标记前缀；落点：在错误归一前加同款标记，请求体不改（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-PRX-46 | 🟡部分移植 | 本仓有快照差分与 DeepSeek 思考回填；未覆盖 reasoning_text 字段提取与双字段 chunk 输出 | M/2d |
| CC-PRX-47 | ❌未移植 | 本仓无 Codex 本地 provider 表特殊头保留，也无供应商级出站 header 隔离；需按命中供应商裁剪自定义 headers（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-PRX-48 | 🟡部分移植 | 本仓解析/剥离 content-length 已有；空流/思考-only 断流归因 502 与流尾 usage 收尾未核到等价 | M/2d |
| CC-PRX-49 | ❌未移植 | 本仓无 agy 入站通道；agy 通道整体（含流/非流形状协商）待补（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-PRX-50 | 🟡部分移植 | 本仓缺「规则/聚合关闭即直连上游」的等价回落判定；需补开关→直连分支 | S/1d |
| CC-PRX-51 | 🟡部分移植 | 本仓出站 HTTP 客户端是否排除回环/自身端口需核；防环路主要在宿主/命令层，代理链路上需补 NO_PROXY 本机排除 | S/1d |

### MCP 中心与客户端同步（CC-MCP，共 15 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-MCP-01 | 🟡部分移植 | 本仓 `McpApp::SUPPORTED` 17 个，**缺 StepCode**；其余 16 个与上游同名同路径。落点：`mcp_center_apps.rs` 增 `stepcode` 分支 + `mcp_center.rs` 白名单补 `stepcode`；StepCode 为 SSE `transport="sse"`、只写差异字段 | S/0.5d |
| CC-MCP-05 | 🟡部分移植 | 本仓为**手写 JSON-RPC** 握手（未引 rmcp）：12s 超时、并发 3 分片不可取消、SSE 在 404/405/406/415 时回落 GET、无 SameOrigin 守卫、无显式重定向策略、401/403 判 `authRequired`。差距：① 无 rmcp 标准客户端，SSE/HTTP 语义边界可能漏判；② 批次不可中途取消；③ 无跨源/重定向加固。落点：评估是否引入 rmcp 替换手写握手；至少补取消信号、重定向 none、SSE 同源校验 | M/2d |
| CC-MCP-08 | ❌未移植 | 落点：Agy 写入前剔除 Codex 专属鉴权/helper 字段并在结果台账告警；补 `enabled_tools`→`enabledTools` 映射。缺口在跨 app 字段安全，属高优先级（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |
| CC-MCP-09 | 🟡部分移植 | 本仓 GrokBuild 为常规投影；未实现「桌面端注册表 adopt + 手加项保留」的合并语义。落点：参照上游 registry 受管 ID 集合，区分导入条目与手加条目 | S/1d |
| CC-MCP-10 | 🟡部分移植 | 本仓 MCP 重启用/导入存在，但「同名自有 MCP 不被误删」「disabled additive app 跳过导入」的守卫未逐路径核对；Prompt 回读见 CC-PRM 行。落点：在导入与清理路径加 app enabled 判定与同名自有条目保护 | S/0.5d |
| CC-MCP-11 | ❌未移植 | 落点：补 MCP 资源解析与导入（参数见 CC-DLK 汇总表），含被拒字段/环境变量/UNC/嵌套包裹校验（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-MCP-12 | ❌未移植 | 本仓 `AgentFeatureId` 为 UI 插件页签枚举，与上游 Feature 门控不是一回事。落点：在 settings 增加特性黑名单，读写与后台同步统一走门控；父 agent 交叉引用此机制（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1d |
| CC-MCP-14 | 🟡部分移植 | 本仓状态粒度较粗（可达/不可达/鉴权）；`needs-configuration` 类提示在插件侧有，MCP 侧未对齐 | S/0.3d |

### Skills 仓库、安装与投影（CC-SKL，共 16 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-SKL-03 | 🟡部分移植 | 本仓有路径穿越 `..` 拦截，但**缺压缩炸弹预算**：条目数上限、归档总字节上限、符号链接目标字节上限、下载 stall/总时长上限、SKILL.md/发现扫描字节上限。落点：对齐上游常量（30k 条目 / 512MB / 4KiB 链接目标 / 256KB SKILL.md / 32MB 扫描） | S/1d |
| CC-SKL-04 | 🟡部分移植 | 缺口：① Windows 符号链接失败直接回退 copy，**未走 junction(`mklink /J`)** 中间层；② 无 Agy 强制 copy 分支；③ 无 WSL UNC 路径检测；④ `SyncMethod` 无 `Auto` 枚举（上游 Auto/Symlink/Copy，本仓 copy/symlink）。落点：补 junction 回退、Agy 强制 copy、WSL 识别、Auto 模式 | S/1d |
| CC-SKL-05 | 🟡部分移植 | 本仓 17 目录，缺 ClaudeDesktop、OpenClaw 两个映射；StepCode 技能目录待补（与 CC-MCP-01 同步） | S/0.3d |
| CC-SKL-13 | ❌未移植 | 落点：补 Skill 资源深链解析与仓库入库（参数见 CC-DLK 汇总表），含 `owner/name` 两段校验与 branch 穿越拦截（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |
| CC-SKL-14 | ❌未移植 | 随统一 Feature 门控一并落地（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.3d |
| CC-SKL-15 | 🟡部分移植 | 缺口：归档下载总字节/stall 上限未在本仓见到独立常量；探测超时对齐。落点：补下载流式字节上限与 stall 超时 | S/0.5d |
| CC-SKL-16 | 🟡部分移植 | 本仓有内容指纹，但外部改动后的冲突提示/人工确认流程弱于上游；落点：补漂移检测结果到面板 | S/0.5d |

### Prompt 提示词管理与 live 写入（CC-PRM，共 10 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-PRM-01 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `prompt_files.rs`（git status `??`，未进入 HEAD 提交）】本仓 Prompt 存于 `v4-policies.json` 整体往返，**无独立 Prompt 台账服务/命令**：无 per-app 记录存储、无互斥激活语义（本仓多条 enabled 并存、各自独立块）。落点：评估是否把 Prompt 从 policies JSON 拆出为独立台账，对齐上游 upsert/delete/enable 与互斥激活 | M/2d |
| CC-PRM-02 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `prompt_files.rs`（git status `??`，未进入 HEAD 提交）】本仓 14 目标，缺 Hermes SOUL.md、WorkBuddy MEMORY.md、Qoder、OpenClaw、StepCode 映射。落点：按上游表补齐文件名与目录 | S/0.5d |
| CC-PRM-03 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `prompt_files.rs`（git status `??`，未进入 HEAD 提交）】**本仓为托管块注入**（marker begin/end 包裹，多条 Prompt 各自成块，只替换自家块、保留用户手写内容），在用户手写内容保护上**强于上游整文件覆盖**；差异：不做上游「旧内容备份为停用 Prompt」的导入路径。可保留本仓块模型，仅补冲突/备份语义 | S/0.5d |
| CC-PRM-04 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `prompt_files.rs`（git status `??`，未进入 HEAD 提交）】本仓投影按 targets 集合写多客户端；无独立 per-app 启用台账与 Feature 门控（见 CC-PRM-01/CC-MCP-12） | S/0.5d |
| CC-PRM-05 | ❌未移植 | 落点：补 live 文件扫描导入、当前文件内容读取预览；冲突时保留既有内容或落为停用条目（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-PRM-06 | ❌未移植 | 本仓无标签/分类、搜索、排序、导入导出；落点：面板补标签筛选与搜索排序；导入导出随台账落地（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-PRM-07 | ❌未移植 | 落点：若本仓支持 Pi，需补 Pi 两类指令文件的快照并发写入；否则在矩阵标注 Pi 不纳入 Prompt 投影（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-PRM-08 | ❌未移植 | 随 CC-PRM-07 一并评估（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |
| CC-PRM-09 | ❌未移植 | 落点：重启用时先回读 live 文件再决定投影；与 CC-PRM-05 导入合并（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.3d |
| CC-PRM-10 | ❌未移植 | 落点：补 Prompt 资源解析与导入（参数见 CC-DLK 汇总表），含 Base64/UTF-8 校验、按 app 互斥激活（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |

### CLI 插件市场、工作区与 Project Profile（非本仓平台扩展骨架）（CC-PLG，共 15 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-PLG-02 | 🟡部分移植 | 本仓 PluginEntry 有 id/name/marketplace/version/description/author/enabled/installed/installable/removable/update_available/location/source/installed_id/catalog_id；**缺 scope、project_path、manageable 字段**（Claude project/local 范围条目不可启停/不可卸载的标注缺失）。落点：补 scope/project_path/manageable 解析与面板置灰 | S/1d |
| CC-PLG-03 | 🟡部分移植 | 字段对齐；缺：市场 source 形状校验细节、WSL UNC 路径解析（`\\wsl$\`/`\\wsl.localhost\`）。落点：补 source 校验与 WSL 路径解析 | S/0.5d |
| CC-PLG-04 | 🟡部分移植 | 本仓有超时与回执解析；超时常量口径与「非终端需亲自确认」回执分类需逐项核对；落点：对齐 90/60/300s 与 shownCommand 回执分支 | S/0.5d |
| CC-PLG-06 | ❌未移植 | 落点：补 OpenClaw workspace 目录文件白名单读写 + 打开目录；属 OpenClaw 面板子能力（provider 表单不在本审计范围）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-PLG-07 | ❌未移植 | 落点：补每日记忆文件 CRUD + 全文搜索（片段 ~120 字符、计数、日期命中）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |
| CC-PLG-08 | 🟡部分移植 | 落点：按上游补 defaults/env/tools 分段读写与健康扫描；provider 表单本身归客户端矩阵审计，此处仅登记面板存在性 | S/1d |
| CC-PLG-09 | 🟡部分移植 | 落点：补 Hermes 记忆文件读写面板；model 只读口径与离线错误码对齐；provider 导入归矩阵审计 | S/0.5d |
| CC-PLG-10 | ❌未移植 | 落点：独立项目快照功能：台账存 per-app provider/MCP/Skill/Prompt id 快照；create/update(可重拍)/delete/clear-current/apply；apply 后发事件并刷新托盘；锁串行化（上游 `PROFILE_LOCK`）。本仓 `local_profile.rs` 仅 256KiB 覆写 JSON，不可替代（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d |
| CC-PLG-11 | ❌未移植 | 随 CC-PLG-10 落地；托盘「应用项目」入口同步改快照恢复（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |
| CC-PLG-12 | ❌未移植 | 随 CC-PLG-10；注意 Prompt 空槽语义（空串=停用，None=不动）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.3d |
| CC-PLG-13 | ❌未移植 | 随 CC-PLG-10/11；本仓托盘现有联动范围以账号/供应商切换为准（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.3d |

### Deeplink 深链协议与导入安全（CC-DLK，共 15 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-DLK-01 | ❌未移植 | 落点：引 deep-link 插件、注册 scheme、补启动/单实例/回调三路 URL 入口；当前本仓仅支持用户**粘贴链接文本**解析（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1d |
| CC-DLK-02 | 🟡部分移植 | 本仓解析器只认 provider、`v1/import`、白名单 app；缺 prompt/mcp/skill 分发、未知 resource 报错分支、参数 schema 校验。落点：抽统一解析器，四路分发 | S/1d |
| CC-DLK-03 | 🟡部分移植 | 本仓 provider 子集已覆盖 endpoint/apiKey/apiFormat/model 档位；缺口：homepage/notes/四档模型名/icon/iconUrl/config 内联/用量脚本族/多地址/`configUrl` 拒绝说明。`configUrl` 上游同样未实现，保持拒绝即可 | S/1d |
| CC-DLK-04 | ❌未移植 | 落点：补 Prompt 解析（Base64 UTF-8 解码、app 白名单、互斥激活）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |
| CC-DLK-05 | ❌未移植 | 落点：补 MCP 解析（多 app 别名归一、JSON 解析、enabled 初始值）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |
| CC-DLK-06 | ❌未移植 | 落点：补 Skill 解析（两段 owner/name、branch 校验）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |
| CC-DLK-07 | ❌未移植 | 落点：补暂存槽位 + 事件 + peek/ack 命令；解决窗口未挂载丢链接（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |
| CC-DLK-08 | ❌未移植 | 落点：补确认弹窗 + 风险分类/掩码 + 激活开关；确认后才落库（不可链接直达导入）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1.5d |
| CC-DLK-09 | ❌未移植 | 落点：补 iconUrl 下载管线（SSRF 全套校验 + 类型/尺寸复核 + data URI 返回）；失败静默退首字母（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1.5d |
| CC-DLK-10 | ❌未移植 | 落点：解析器落地后补统一命令分发与返回结构；内联 config 合并供预览（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |
| CC-DLK-11 | ❌未移植 | 落点：随 MCP 深链落地补全套前置校验；与上游被拒清单保持一致（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.5d |
| CC-DLK-12 | ❌未移植 | 随 Skill 深链落地（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.2d |
| CC-DLK-13 | ❌未移植 | 落点：可作为纯静态页移植（不进安装包），供官网/文档页生成深链；与 CC-DLK-01 协议落地后闭环（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/1d |
| CC-DLK-14 | 🟡部分移植 | 落点：核对深链错误路径是否复用统一脱敏；避免链接 secret 进日志 | S/0.3d |
| CC-DLK-15 | ❌未移植 | 随统一 Feature 门控落地（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S/0.2d |

### 会话读取、搜索与恢复（CC-SES，共 32 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-SES-01 | 🟡部分移植 | 缺 openclaw/hermes/stepcode/qoder/workbuddy 5 个注册槽；补槽位后接解析器即可复用列表/搜索/删除链路 | M / 2d（5 槽 × 0.4d） |
| CC-SES-06 | ❌未移植 | 需要时新增 provider 槽 + 双存储解析（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M / 2d |
| CC-SES-07 | ❌未移植 | 同 06（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M / 2d |
| CC-SES-10 | ❌未移植 | 需先摸清 Step Code 本地落盘格式再接（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M / 2d |
| CC-SES-13 | ❌未移植 | 会话阅读器与用量台账两侧需决策归属；避免重复计数（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M / 2d |
| CC-SES-17 | ❌未移植 | 若会话页要展示 WB 历史会话，需把 token_stats 的解析适配进 ProviderSpec；否则保持两域分离（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M / 2d |
| CC-SES-20 | 🟡部分移植 | 本仓 meta 有 model/messageCount/sizeBytes/时间/cwd；**git 分支未透传**；usage/成本字段见 CC-SES-21 | S / 1d |
| CC-SES-21 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `usage-summary.ts`（git status `??`，未进入 HEAD 提交）】本仓**仅从已解析消息 meta 自聚合** token，成本多为 null（未按用量账本按会话聚合、价表折算弱）；cc-switch 另由 `session_log` 导入账本按会话汇总。详见第 5 节点名结论 | M / 3d |
| CC-SES-22 | 🟡部分移植 | 本仓未引 FTS5：`agent_sessions_search_index.json` + 内存 `Arc<Vec<IndexSource>>`，子串/多 token AND、snippet 带 messageIndex、取消注册表齐备；语义等价但无 trigram 分词与倒排索引性能；大库冷加载 81.6MB 全量解析是已知约束 | M / 3d（若要换 FTS5） |
| CC-SES-24 | 🟡部分移植 | 图片预览与大块懒加载命令闭环；**diff 高亮/思考块样式**需逐项核对阅读器组件覆盖；Markdown 渲染依赖既有渲染链 | M / 2d |
| CC-SES-25 | 🟡部分移植 | 本仓消息分批与块懒加载齐备；虚拟列表为自研窗口（未用 `@tanstack/react-virtual`），行高/列宽固定 56px 约束 | S / 1d |
| CC-SES-27 | 🟡部分移植 | cc-switch 的 resume 终端**仅 macOS**；本仓 resume 终端走 Windows（wt/PowerShell/cmd），与上游平台口径不同；Linux/macOS 终端模拟器列表未在本仓实现。无终端配置时回退复制命令并提示 | M / 2d |
| CC-SES-31 | 🟡部分移植 | 本仓同为永久删除；claude/codex/gemini/pi/omp 等无 delete_handler（阻断）；**无回收站/恢复/撤销**（回收站仅账号域 `account.rs`，不覆盖会话文件） | M / 2d（若要补回收站） |
| CC-SES-34 | ❌未移植 | 属 Codex 账号切换时的历史归并，与会话阅读器不同域；需要按 Codex 目录布局独立移植（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | L / 5d |
| CC-SES-35 | ❌未移植 | 阅读器只读侧未暴露压缩管理/磁盘占用（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d |

### 用量统计、计价与查询面板（CC-USG，共 47 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-USG-01 | 🟡部分移植 | 本仓 usage_stats 记录**仅来自本地日志扫描**；网关/代理侧请求不入 usage_stats 账本（网关另有 `token_daily.rs`/`gateway_ledger.rs`/`proxy_kpi_view.rs` 台账域）。数据源筛选维度见 CC-USG-40 | M / 3d |
| CC-USG-02 | ❌未移植 | 缺「代理每请求 token/成本落 usage 记录」链路；若要把网关请求并入用量大盘，需在网关写路径补记录并回写 usage_stats 存储（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | L / 5d |
| CC-USG-07 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `usage_stats_scan_extra.rs`（git status `??`，未进入 HEAD 提交）】对齐（Round2：opencode 69 条/$0 与 cc-switch 一致） | S / 0.5d |
| CC-USG-08 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `usage_stats_scan_extra.rs`（git status `??`，未进入 HEAD 提交）】对齐 | S / 0.5d |
| CC-USG-09 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `usage_stats_scan_extra.rs`（git status `??`，未进入 HEAD 提交）】对齐 | S / 0.5d |
| CC-USG-10 | ❌未移植 | 会话阅读器有 grokbuild 解析，用量扫描器缺（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d |
| CC-USG-11 | ❌未移植 | 涉及 hook 安装/卸载与本地文件协议，需独立设计隐私与回滚（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | L / 4d |
| CC-USG-12 | ❌未移植 | 会话阅读器已覆盖，用量扫描缺（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d |
| CC-USG-13 | ❌未移植 | 同上（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d |
| CC-USG-14 | ❌未移植 | 同上（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d |
| CC-USG-15 | ❌未移植 | 决策账本归属，避免双算（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d |
| CC-USG-16 | ❌未移植 | —（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d |
| CC-USG-17 | ❌未移植 | 账本归属决策（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d |
| CC-USG-18 | ❌未移植 | —（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d |
| CC-USG-19 | ❌未移植 | 与 CC-SES-10 同源缺口（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M / 1d |
| CC-USG-20 | ❌未移植 | —（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d |
| CC-USG-22 | 🟡部分移植 | 本仓用 JSON 扫描缓存 + 文件指纹，语义等价增量；非 SQLite 游标表；字节级 offset seek 与 parser_state 续跑口径需核对 | M / 2d |
| CC-USG-23 | 🟡部分移植 | 本仓按规范化缓存键去重；**proxy/session 重叠归并口径**缺（因 proxy 记录链路未移植，见 CC-USG-02） | M / 2d |
| CC-USG-28 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `usage_stats_peak.rs`（git status `??`，未进入 HEAD 提交）】对齐；按本仓供应商台账 baseUrl/slots 匹配已知分峰谷供应商，未配置不猜；`pricing_tier` 持久化 | M / 1d |
| CC-USG-29 | 🟡部分移植 | 原报告误判上游无长上下文加价，实测上游 `codex_pricing.rs` 明确有 `adjust_context` 且供代理请求、会话导入、补价回填三处共用。本仓已在**会话日志扫描导入**侧实现对齐（>272k 且命中 tier 模型 ×2/×1.5），差集在：① 网关/代理实时请求计费侧未核到统一叠加 `long_context` 的等价调用；② `supports_tiers` 模型白名单版本随上游更新同步。建议把长上下文判断下沉到统一计价纯函数，供会话扫描与代理计费共用。 | S/1d（剩余差集估；原规模列写“已落地”） |
| CC-USG-30 | 🟡部分移植 | 原报告误判 service_tier 仅记录不计价：上游 `codex_pricing.rs` 明确用 service_tier 乘整单倍率（Fast ×2 / Ultrafast ×3 促销或 ×6）。本仓会话导入扫描侧已实现等价倍率，剩余差集为：① 代理网关实时请求计费侧未统一叠加 service_tier 倍率；② 促销截止时间戳与模型白名单需随上游维护。与 CC-USG-29 合并下沉到同一计价纯函数。 | S/1d（剩余差集估；原规模列写“已落地”） |
| CC-USG-31 | 🟡部分移植 | 本仓价表/成本核算链路在；**provider 级 cost_multiplier 叠加**未在 usage_stats 记录层显式建模，需核对成本公式是否接入倍率 | S / 1d |
| CC-USG-33 | 🟡部分移植 | 本仓 f64/money6 口径；缓存创建/读倍率与上游 1.6×/5min 口径需逐项核对；未用 rust_decimal | M / 1d |
| CC-USG-39 | 🟡部分移植 | 项目维度排行若在本仓聚合缺对应 group by，需补；时段分布由热力图覆盖 | S / 1d |
| CC-USG-40 | 🟡部分移植 | 时间/app/model 筛选齐备；**数据源（proxy/session_log/...）筛选未暴露**（与 CC-USG-02 proxy 链路缺失同源） | S / 1d |
| CC-USG-43 | ❌未移植 | 上游用 `zip::ZipWriter` 手写最小 OOXML（无 xlsx 第三方库）；本仓需新增导出服务 + 前端对话框；脱敏/原子替换/分批读取要求随移植带入（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | L / 4d |
| CC-USG-44 | ❌未移植 | 随 CC-USG-43 一并落地；BOM 与公式转义需保留（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d |
| CC-USG-50 | ❌未移植 | 本仓有 `normalize_codex_model_strips_namespace_and_dates` 类归一；BytePlus 点杠回退与 $0 补算未移植（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | S / 1d |
| CC-USG-51 | 🟡部分移植 | 开关语义需逐项核对：本仓 sessionAutoSync 开关已有；「停用 App 停导入/删会话」「快照跳过关闭槽位」边界需对照上游补全 | M / 2d |

### WebDAV / S3 云同步（CC-SYN，共 18 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-SYN-01 | ❌未移植 | 本仓无任何 WebDAV 同步通道；如需跨机同步，先定云后端选型，再落 `crates/buddy-switch-core/src/modules/` 新模块 + server 侧通道（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/8d |
| CC-SYN-02 | ❌未移植 | 落点同 CC-SYN-01；远端路径前缀、目录创建、404/401 分支需单独处理（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/4d |
| CC-SYN-03 | ❌未移植 | 本仓无对象存储同步；若引入需自建签名或引 aws-sdk，注意二进制体积（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/8d |
| CC-SYN-04 | ❌未移植 | 融合时可复用其手写 SigV4 实现（无 SDK 体积负担），但需补各厂商端点回归（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/5d |
| CC-SYN-05 | ❌未移植 | 与 CC-SYN-03/04 同批落地；path-style 切换需在设置页暴露（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/1d |
| CC-SYN-06 | ❌未移植 | 云同步的快照包形态需与本仓 JSON 分区备份对齐：要么云通道复用本地备份产物，要么另走 DB dump（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/3d |
| CC-SYN-07 | ❌未移植 | 落点：在分区表新增“运行态不备份/不同步”标记（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/2d |
| CC-SYN-08 | ❌未移植 | 风险提示：多设备并用时覆盖会丢改；融合前需决策是否引入 revision/device_id 与冲突副本（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/3d |
| CC-SYN-09 | ❌未移植 | 若后续做多端冲突，manifest 需补 device_id/revision 字段（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/2d |
| CC-SYN-10 | ❌未移植 | 融合时必须保留完整性校验；ETag 仅 WebDAV 语义，S3 用 `ETag`/`LastModified`（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/2d |
| CC-SYN-11 | ❌未移植 | 加密参数两者对齐；差异在实现 crate 与密钥托管。云通道可复用本仓 `crypto_at_rest`，但需补云密码独立校验与盐/nonce 随包存储（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/3d |
| CC-SYN-12 | ❌未移植 | 融合云加密时补口令校验消息，避免错误口令静默解出乱码（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/1d |
| CC-SYN-13 | ❌未移植 | 融合云同步时凭据应走本仓钥匙串通道，避免明文落盘；这是相对 cc-switch 的安全增强点（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/2d |
| CC-SYN-14 | ❌未移植 | 若需云快照回溯，需补远端列表 + 按 N/日期清理；当前 cc-switch 亦无此能力（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/2d |
| CC-SYN-15 | ❌未移植 | 落点：复用本仓后台任务框架挂云同步；防抖/最大等待参数可照搬（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/3d |
| CC-SYN-16 | ❌未移植 | 融合时明确首启拉取策略与双向方向（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/1d |
| CC-SYN-17 | ❌未移植 | 云同步状态需独立状态位 + 设置页回显；失败可接本仓 notify 通道告警（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/2d |
| CC-SYN-18 | ❌未移植 | 随云通道一起设计；本地 `external_accounts_backup.rs` 已有多账号导出经验可参考（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSION-PLAN §5.4 条目）） | M/1d |

### 数据库备份、迁移保护与维护（CC-BAK，共 10 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-BAK-01 | 🟡部分移植 | 本仓备份为 JSON 分区信封，未走 rusqlite online backup；若 DB 体量增大或需二进制级回滚，再评估在线备份 API | M/4d |
| CC-BAK-02 | 🟡部分移植 | 对齐命名约定与保护标记；本仓需补“受保护快照不被自动清理” | M/2d |
| CC-BAK-03 | 🟡部分移植 | 补“最大总字节”清理维度与间隔可配；保留数量/默认值对齐 | M/2d |
| CC-BAK-04 | ❌未移植 | 融合恢复链路前补完整性校验；JSON 信封可加 schema/哈希校验（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-BAK-06 | 🟡部分移植 | 本仓有迁移模块；需补“库版本高于应用版本”的硬拒绝分支 | M/2d |
| CC-BAK-07 | ❌未移植 | 落地迁移前置备份护栏；失败默认阻断，不允许裸奔升级（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d |
| CC-BAK-08 | ❌未移植 | 库增大后评估接入；批大小/批间释放连接照搬（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-BAK-09 | 🟡部分移植 | 本仓以 JSON 为交换格式，缺 SQLite dump 与 skills zip 打包；按产品需要决定是否补二进制备份格式 | M/4d |

### 环境变量、工具链版本/安装与出口网络（CC-ENV，共 20 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-ENV-01 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `env_check.rs`（git status `??`，未进入 HEAD 提交）】已对齐；新增应用时同步两边词表 | M/0.5d |
| CC-ENV-02 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `env_check.rs`（git status `??`，未进入 HEAD 提交）】已对齐 | M/0.5d |
| CC-ENV-03 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `env_check.rs`（git status `??`，未进入 HEAD 提交）】已对齐 | M/0.5d |
| CC-ENV-04 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `env_check.rs`（git status `??`，未进入 HEAD 提交）】已对齐只读语义 | M/0.5d |
| CC-ENV-05 | ❌未移植 | 若目标用户用 fish/PS，补对应配置文件探测（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-ENV-06 | ❌未移植 | 本仓目前不代改注册表/rc；如要做清理，先补确认弹窗与备份（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-ENV-07 | ❌未移植 | 同 CC-ENV-06；落点为备份后行级删除（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-ENV-08 | ❌未移植 | 若做清理，必须先备份并提供恢复入口（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1d |
| CC-ENV-09 | ❌未移植 | 代理 env 与网关代理是两层；按需补 env 层展示（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-ENV-10 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `tool_version.rs`（git status `??`，未进入 HEAD 提交）】本仓已有版本探测骨架；缺安装源识别与执行编排（见 12-14） | M/3d |
| CC-ENV-11 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `tool_version.rs`（git status `??`，未进入 HEAD 提交）】补齐各工具版本正则；识别失败回退提示 | M/3d |
| CC-ENV-12 | ❌未移植 | 融合生命周期前先做安装源探测表（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/4d |
| CC-ENV-13 | ❌未移植 | 这是工具生命周期最重的一块；需执行沙箱、进度通道、失败回滚（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/6d |
| CC-ENV-14 | ❌未移植 | 随生命周期一起评估；standalone 卸载留手动指引（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-ENV-15 | ❌未移植 | 桌面 GUI 启动场景需补 login-shell PATH 探测（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d |
| CC-ENV-16 | ❌未移植 | 随工具目录补齐（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1d |
| CC-ENV-17 | ❌未移植 | 分组语义需在工具面板数据模型体现（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1d |
| CC-ENV-18 | ❌未移植 | 若支持 WSL 部署 Codex，再落地；注意 WSL 不可用降级（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d |
| CC-ENV-19 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `exit_ip.rs`（git status `??`，未进入 HEAD 提交）】本仓已移植出口 IP；并补了 `api.anthropic.com/cdn-cgi/trace` 地区自检，强于 cc-switch | M/1d |
| CC-ENV-20 | 🔵在途未提交 | 【核心实现位于未跟踪文件 `exit_ip.rs`（git status `??`，未进入 HEAD 提交）】已对齐并增强 | M/0.5d |

### 系统托盘、窗口、更新、日志与主题（CC-SYS，共 30 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-SYS-03 | 🟡部分移植 | 按需引入；自管 JSON 已满足现有需求 | M/1d |
| CC-SYS-05 | ❌未移植 | 非刚需；如做需设计 token 方案（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d |
| CC-SYS-06 | ❌未移植 | 不建议优先引入（样式逃逸风险）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-SYS-07 | ❌未移植 | 非刚需（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1d |
| CC-SYS-08 | 🟡部分移植 | 本仓为自研字典双语言；若需多语言，评估迁 i18next 或补语种字典 | M/5d |
| CC-SYS-09 | 🟡部分移植 | 补中/英字典键级对齐测试，防漏译/冗余键 | M/2d |
| CC-SYS-10 | 🟡部分移植 | 本仓已有托盘骨架；菜单项按 WorkBuddy 产品线补齐 | M/3d |
| CC-SYS-11 | ❌未移植 | 若要桌面级托盘面板，再落地；objc2 桥接成本高（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/6d |
| CC-SYS-12 | ❌未移植 | 跟随 CC-SYS-11 决策；Linux 路线保留原生菜单（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d |
| CC-SYS-13 | 🟡部分移植 | 图标动态用量为增强项；按需补 | M/2d |
| CC-SYS-14 | ❌未移植 | 随面板路线一起设计（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/1d |
| CC-SYS-15 | 🟡部分移植 | 本仓已有销毁窗口 + dock 隐藏 + 保活；缺“停缓存/释放连接/缩 DB 内存”等资源释放动作 | M/3d |
| CC-SYS-18 | 🟡部分移植 | 本仓 dock 可见性已具备；accessory 策略切换补全 | M/1d |
| CC-SYS-21 | ❌未移植 | 如需外部唤起/深链导入再引入（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-SYS-23 | 🟡部分移植 | 补首检延迟 + 周期间隔配置；本仓调度框架可复用 | M/2d |
| CC-SYS-24 | 🟡部分移植 | 本仓拉取 release-notes.json；补重启安装流程与平台不可用降级 | M/2d |
| CC-SYS-26 | 🟡部分移植 | 本仓自研日志按日期分片 + 脱敏；无 plugin-log 大小轮转；可对齐轮转策略 | M/2d |
| CC-SYS-27 | ❌未移植 | 补 panic hook 本地崩溃日志；不上传（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-SYS-30 | 🟡部分移植 | 诊断包导出为本仓增强；剪贴板/全局快捷键按需评估 | M/2d |

### 应用级 / 功能级开关、新手引导与作用域治理（CC-SCOPE，共 6 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-SCOPE-01 | ❌未移植 | 若本仓要做“按客户端启停”，需新增应用级启用名单 + 停用回退/保数据语义；先与 v4_policies 插件开关对齐口径（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/4d |
| CC-SCOPE-02 | ❌未移植 | 落地统一 Feature 开关表；注意与现有 v4_policies 插件开关避免两套口径漂移（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d |
| CC-SCOPE-03 | ❌未移植 | 融合开关时必须逐项定义关闭回退；依赖关系（Stack→Routing）需在枚举层表达（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d |
| CC-SCOPE-04 | ❌未移植 | 补 Rust 侧“遍历必须走 enabled_apps”的静态/测试护栏（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-SCOPE-05 | ❌未移植 | 按需评估引导流程；本仓已有风险确认弹窗可作首启拦截起点（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d |
| CC-SCOPE-06 | ❌未移植 | 与 CC-SCOPE-05 同批设计；待设置期不读写任何客户端配置（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |

### 工程化、构建裁剪、测试体系与 CI 供应链（CC-ENG，共 14 条）

| ID | 状态 | 缺口/建议与不移植理由（含 FUSION-PLAN 标注） | 规模/人日 |
|---|---|---|---|
| CC-ENG-02 | 🟡部分移植 | 若前端测试环境分化，再拆 workspace projects | M/2d |
| CC-ENG-03 | ❌未移植 | 如需命令层 mock 再引 MSW；当前以纯函数测试为主（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/3d |
| CC-ENG-05 | 🟡部分移植 | 非 Playwright 路线；保持自研脚本 E2E | M/1d |
| CC-ENG-06 | ❌未移植 | 测试量大后评估引入 nextest 提速（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-ENG-08 | 🟡部分移植 | 对齐门禁矩阵；补齐 fmt/typecheck 强制项 | M/2d |
| CC-ENG-09 | ❌未移植 | 本仓自研门禁等价；可借鉴 knip 规则覆盖度（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） | M/2d |
| CC-ENG-11 | 🟡部分移植 | 补中/英字典键级对齐测试（见 CC-SYS-09） | M/1d |
| CC-ENG-12 | 🟡部分移植 | 按需补源码定位插件；prettier 规则对齐 | M/1d |
| CC-ENG-13 | 🟡部分移植 | 对齐 release profile 优化与未用命令裁剪；注意 strip 对调试影响 | M/2d |
| CC-ENG-14 | 🟡部分移植 | 复核本仓 action 是否统一 pin SHA、permissions 是否最小化；补 secret-service 集成检查 | M/2d |

## §7 精确统计、三档人日与 Top 未融合缺口

### 7.1 五态分布与分域人日表

| 主表（领域） | 条目数 | ✅已融合 | 🟡部分 | 🔵在途 | ❌未移植 | ♻️等价替代 | 缺口人日基准 S | 全部条目人日 |
|---|---|---|---|---|---|---|---|---|
| CC-CLI 客户端接入矩阵 | 21 | 14 | 2 | 0 | 3 | 2 | 16.5 | 29 |
| CC-CFG 配置读写 / 事务 / 切换保护 | 19 | 9 | 4 | 6 | 0 | 0 | 14 | 19.25 |
| CC-PRV Provider / 预设 / 端点 / 计价交互 | 35 | 10 | 12 | 0 | 13 | 0 | 41.8 | 49.8 |
| CC-AUTH 授权中心 / OAuth / 官方订阅账号 | 40 | 12 | 18 | 1 | 9 | 0 | 44 | 58 |
| CC-PRX 本地代理 / 协议转换 / 路由容错 / 隐私 | 49 | 1 | 22 | 7 | 7 | 12 | 94.5 | 122.5 |
| CC-MCP MCP 中心与客户端同步 | 15 | 6 | 5 | 0 | 3 | 1 | 6.8 | 6.8 |
| CC-SKL Skills 仓库、安装与投影 | 16 | 9 | 5 | 0 | 2 | 0 | 4.1 | 4.1 |
| CC-PRM Prompt 提示词管理与 live 写入 | 10 | 0 | 0 | 4 | 6 | 0 | 7.8 | 7.8 |
| CC-PLG CLI 插件市场、工作区与 Project Profile（非本仓平台扩展骨架） | 15 | 3 | 5 | 0 | 6 | 1 | 9.1 | 9.1 |
| CC-DLK Deeplink 深链协议与导入安全 | 15 | 0 | 3 | 0 | 12 | 0 | 10.7 | 10.7 |
| CC-SES 会话读取、搜索与恢复 | 32 | 17 | 7 | 1 | 7 | 0 | 32 | 43 |
| CC-USG 用量统计、计价与查询面板 | 47 | 17 | 10 | 4 | 15 | 1 | 42.5 | 55 |
| CC-SYN WebDAV / S3 云同步 | 18 | 0 | 0 | 0 | 18 | 0 | 53 | 53 |
| CC-BAK 数据库备份、迁移保护与维护 | 10 | 1 | 5 | 0 | 3 | 1 | 21 | 24 |
| CC-ENV 环境变量、工具链版本/安装与出口网络 | 20 | 0 | 0 | 8 | 12 | 0 | 38.5 | 38.5 |
| CC-SYS 系统托盘、窗口、更新、日志与主题 | 30 | 5 | 11 | 0 | 8 | 6 | 45 | 52.5 |
| CC-SCOPE 应用级 / 功能级开关、新手引导与作用域治理 | 6 | 0 | 0 | 0 | 6 | 0 | 17 | 17 |
| CC-ENG 工程化、构建裁剪、测试体系与 CI 供应链 | 14 | 2 | 7 | 0 | 3 | 2 | 18 | 18.5 |
| **合计（18 主表）** | **412** | **106** | **116** | **31** | **133** | **26** | **516.3** | **618.55** |

- **缺口人日（🟡部分+🔵在途+❌未移植）**：基准 S = **516.3 人日**；乐观 0.7S = **361 人日**；保守 1.5S = **774 人日**。另外对 🔵 在途条目单独拆一档（🔵 人日合计）：🟡 215.4、🔵 39、❌ 261.9（三档相加 = 516.3）

### 7.2 最大规模未融合/部分融合缺口 Top 25（按人日排序）

| 排名 | ID | 功能 | 状态 | 人日 | 缺口摘要 |
|---|---|---|---|---|---|
| 1 | CC-SYN-01 | WebDAV 云后端接入：`enabled / auto_sync / base_url / username / password / remote_root / profile / encryption_key / status` 字段 | ❌未移植 | M/8d | 本仓无任何 WebDAV 同步通道；如需跨机同步，先定云后端选型，再落 `crates/buddy-switch-core/src/modules/` 新模块 + server 侧通道（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 li |
| 2 | CC-SYN-03 | S3 兼容对象存储后端：`endpoint / region / bucket / access_key_id / secret_access_key / remote_root / preset / encryption_key / st | ❌未移植 | M/8d | 本仓无对象存储同步；若引入需自建签名或引 aws-sdk，注意二进制体积（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 FUSIO |
| 3 | CC-CLI-02 | 客户端 `claude-desktop / ClaudeDesktop`（Claude Desktop）。配置：平台相关：Win `%APPDATA%/Claude/claude_desktop_config.json`；macOS `~/ | ❌未移植 | XL（6） | 桌面端 JSON 合并 + 安装探测 + 优雅重启 + 版本目录探测整套未落地；本仓目标桌面为 WorkBuddy 宿主，可评估是否需要（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） |
| 4 | CC-CLI-05b | 客户端 `（GrokBuild 子项）GroK Build Desktop（原 Cursor）`（Grok Desktop）。配置：`~/.grok/build-desktop/byok.json`、`model-catalog.json` | ❌未移植 | XL（6） | 桌面 BYOK 落盘、run-modes/prefs、`state.vscdb` 只读探测、Cursor hooks 用量导入、CLI/桌面分组 UI 均缺；风险高（桌面 DB 误写）（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） |
| 5 | CC-ENV-13 | 安装/升级执行：原生 argv 调用（不经批处理脚本），进程组隔离，stdout/stderr 线程捕获，进度事件流式回传；后台执行而非仅开终端 | ❌未移植 | M/6d | 这是工具生命周期最重的一块；需执行沙箱、进度通道、失败回滚（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） |
| 6 | CC-SYS-11 | macOS 原生玻璃托盘面板：独立 webview 窗口；macOS 26 `NSGlassEffectView`（Liquid Glass），更早系统 `NSVisualEffectView` Popover 材质；卡片下垫原生玻璃 | ❌未移植 | M/6d | 若要桌面级托盘面板，再落地；objc2 桥接成本高（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） |
| 7 | CC-PRV-01 | 内置供应商预设库总量与分应用收录：13 个静态直连预设家族，另 8 个家族由 pi/chat 预设在运行时 flatMap 派生（详见附表 A） | 🟡部分移植 | M/5d | 本仓仅移植 magpie 75 条精简字段（baseUrl/apiFormat/defaultModels/category），缺 cc 按应用家族拆分的上千条中文社区/中转预设；建议按应用分批补录，先补 Claude/Codex/Gemini 三家高频家族 |
| 8 | CC-PRX-11 | 故障转移队列：按候选顺序逐家尝试，队列来自账号/供应商池；单请求内跨家重试 | 🟡部分移植 | L/5d | 本仓不做单请求内跨供应商队列续写；流中途失败靠客户端整步重跑；缺代理内多候选自动重试队列与切家续写 |
| 9 | CC-PRX-22 | Responses → Anthropic Messages：请求体 + Anthropic SSE → Responses 事件流 | ❌未移植 | L/5d | 本仓未移植 Responses→Anthropic 整条链；需补请求映射（input→messages、tools、reasoning）与响应 SSE 整形（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） |
| 10 | CC-PRX-23 | Responses → Gemini Native：请求体 + Gemini SSE → Responses 事件流 | ❌未移植 | L/5d | 本仓未移植 Responses→Gemini 整条链（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） |
| 11 | CC-PRX-39 | 统一会话历史：跨客户端历史合并/写回；代理侧提取 session_id 做关联与缓存身份；Codex↔Claude 历史桥接 | 🟡部分移植 | L/5d | 本仓代理层无统一会话历史桥接；历史文件读改写、跨协议工具历史回填、会话抽屉合并均缺；注意 cc-switch 指南里的历史合并主要在配置/文件层 |
| 12 | CC-SES-34 | Codex 统一会话历史迁移：unified session bucket 配置注入/剥离 + 历史会话搬迁（开关驱动） | ❌未移植 | L / 5d | 属 Codex 账号切换时的历史归并，与会话阅读器不同域；需要按 Codex 目录布局独立移植（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） |
| 13 | CC-USG-02 | proxy 实时记账链路：代理转发路径解析 usage，写 `proxy_request_logs`（四桶 token、成本、provider/model、latency、status_code、cost_multiplier、stream | ❌未移植 | L / 5d | 缺「代理每请求 token/成本落 usage 记录」链路；若要把网关请求并入用量大盘，需在网关写路径补记录并回写 usage_stats 存储（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） |
| 14 | CC-SYN-04 | S3 SigV4 签名**手写**：`hmac` + `sha2` crate 构造签名派生链，**未用 aws-sdk**；canonical request / string-to-sign / signing-key 逐级 HMAC- | ❌未移植 | M/5d | 融合时可复用其手写 SigV4 实现（无 SDK 体积负担），但需补各厂商端点回归（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 |
| 15 | CC-SYS-08 | i18n：i18next + react-i18next，8 语言 JSON 懒加载，en fallback；语言码前后端一致性约束 | 🟡部分移植 | M/5d | 本仓为自研字典双语言；若需多语言，评估迁 i18next 或补语种字典 |
| 16 | CC-PRX-18 | Messages → OpenAI Chat：请求体转换 + Chat SSE → Anthropic 事件流 | 🟡部分移植 | L/4d | 本仓以 Chat 为枢纽，Messages↔Chat 双向存在但为保真度子集；工具/思考/媒体字段需逐字段对齐补测 |
| 17 | CC-PRX-19 | Messages → OpenAI Responses：请求体 + Responses SSE → Anthropic 事件流 | 🟡部分移植 | L/4d | 本仓缺 Messages 入站 → Responses 上游直连路径；需补 Messages 到 Responses input/tools/max_output_tokens 映射 |
| 18 | CC-PRX-20 | Messages → Gemini Native：请求体 + Gemini SSE → Anthropic 事件流 | 🟡部分移植 | L/4d | 本仓缺 Messages→Gemini 请求 parts/functionCall/thinking 映射；Gemini 上游事件归一已有，入站方向不全 |
| 19 | CC-PRX-25 | thinking/reasoning 保真：signature 校验/整流、effort/effortLevel 映射、budget 整流、多字段思考提取与双字段输出 | 🟡部分移植 | L/4d | 缺 thinking signature 整流、budget 整流、reasoning_text→thinking 双字段 chunk 兼容；多字段穷举提取需对齐 |
| 20 | CC-PRX-36 | Codex 额度保护：读官方 `x-codex-*` 5 小时/周限额头，阈值 95%/98% 暂停官方请求（第三方仍可用）；快照 TTL 300s、冷查 5s 超时、低于阈值/窗口重置自动恢复 | 🟡部分移植 | L/4d | 本仓是 Key 级日/月预算与余额刷新，无官方 5h/周窗口头解析、阈值自动暂停到第三方与自动恢复；需补官方额度探测链 |
| 21 | CC-USG-11 | Grok Build **Desktop** 用量：经 `~/.cursor/hooks.json` 注册 `stop` hook 写本地文件导入；保留空 hooks 列表兼容 Grok CLI；不记对话内容；daemon 日志补子代理用量 | ❌未移植 | L / 4d | 涉及 hook 安装/卸载与本地文件协议，需独立设计隐私与回滚（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） |
| 22 | CC-USG-43 | 用量导出 **Excel 多 sheet**：Overview、Provider Statistics、Model Statistics、Daily Statistics、Request logs、导出说明 sheet；真实日期单元格；支持 | ❌未移植 | L / 4d | 上游用 `zip::ZipWriter` 手写最小 OOXML（无 xlsx 第三方库）；本仓需新增导出服务 + 前端对话框；脱敏/原子替换/分批读取要求随移植带入（未列入 docs/specs/FUSION-PLAN-2026-12.md §5.4 明确不采纳清单（本条为本报告按源码识别的上游差集，需产品/架构拍板是否移植）） |
| 23 | CC-SYN-02 | WebDAV 远端目录探测/列表/上传下载：按 `remote_root` 拼路径，Profile 多套配置隔离 | ❌未移植 | M/4d | 落点同 CC-SYN-01；远端路径前缀、目录创建、404/401 分支需单独处理（既有红线不移植理由：docs/specs/CC-SWITCH-MAGPIE-ROUND2-2026-12.md §2 line 20、§2.5 line 62 与 §3 line 107 明确「涉凭据云同步红线，默认 0 出站」「不引入无提示联网云同步」，需单独立项评审（非 |
| 24 | CC-BAK-01 | SQLite online backup API 一致性快照：rusqlite `backup` feature 在线拷贝热库，避免热写不一致 | 🟡部分移植 | M/4d | 本仓备份为 JSON 分区信封，未走 rusqlite online backup；若 DB 体量增大或需二进制级回滚，再评估在线备份 API |
| 25 | CC-BAK-09 | 导入导出：SQL dump（备份 `.db` 文件）+ Skills 目录 zip；外部账号/凭据走独立备份 | 🟡部分移植 | M/4d | 本仓以 JSON 为交换格式，缺 SQLite dump 与 skills zip 打包；按产品需要决定是否补二进制备份格式 |


---

## §8 许可证与开源合规（cc-switch 侧核验）

- **cc-switch 主许可证**：MIT，`Copyright (c) 2025 Jason Young`（仓根 `LICENSE`）。移植其 Rust/TS 源码或将其 TOML/JSON 预设、规则集（如 `gitleaks.toml` 及规则数据，注意 gitleaks 自身规则库 license 为 MIT，需在声明中注明 gitleaks 项目来源）纳入本仓时，须在源文件头部或集中版权归属文件中保留 `Copyright (c) 2025 Jason Young` 及 MIT 许可声明，并在 `THIRD_PARTY_NOTICES` 完整附上 MIT 全文。
- **本仓自身许可证**：`PolyForm-Noncommercial-1.0.0`。cc-switch（MIT）与 Magpie（MIT）代码均可合法并入并再分发于非商业许可之下（二者均允许再许可，保留版权与许可通知即可），但**融合后的整体产品仍为非商业许可，不得默认可用于商业闭源场景**；若未来计划商业发行，需单独评估 PolyForm 非商业约束与第三方依赖商业授权。
- **测试夹具与品牌素材**：cc-switch 测试快照/golden JSON 来自 MIT 代码仓可移植；上游预设中的厂商商标/图标（`icon` 名称或 `iconUrl`）仅作标识用途，不暗示厂商背书；`gitleaks` 规则移植保留 gitleaks 版权归属。
- **与 Magpie 侧合并合规**：详见 `magpie-audit.md` §4（CLIProxyAPI 双版权、NVIDIA Switchyard Apache-2.0 及 NOTICE 义务、捆绑 Bun/ConPTY/llama.cpp 许可证与 Sigstore 身份归属自有仓库原则）。最终本仓以 `cargo-about` 自动生成 `THIRD_PARTY_NOTICES` 并在设置 › 关于与 `buddy-switch licenses` 中完整展示。


---

## 附录 A：跨域专项参考表（非计数，避免与 18 主表 412 条重复计数）


### 附表 A1 · 代理协议互转方向矩阵（上游逐方向实现核对，非计数参考）


| 方向 | 非流式 | 流式 SSE | 工具调用 | thinking/reasoning | 图片/PDF | 缓存控制 | 代码证据路径:符号 |
|---|---|---|---|---|---|---|---|
| Anthropic Messages → OpenAI Chat Completions | ✅ | ✅ | 🟡 | 🟡 | 🟡 | 🟡 | `providers/transform.rs` 请求转换；`providers/streaming.rs` Chat SSE→Anthropic SSE |
| Anthropic Messages → OpenAI Responses | ✅ | ✅ | 🟡 | 🟡 | 🟡 | 🟡 | `providers/transform_responses.rs`；`providers/streaming_responses.rs` |
| Anthropic Messages → Gemini Native | ✅ | ✅ | 🟡 | 🟡 | 🟡 | — | `providers/transform_gemini.rs`；`providers/streaming_gemini.rs` |
| OpenAI Responses → OpenAI Chat Completions | ✅ | ✅ | 🟡 | 🟡 | 🟡 | — | `providers/transform_codex_chat.rs`；`providers/streaming_codex_chat.rs` |
| OpenAI Responses → Anthropic Messages | ✅ | ✅ | 🟡 | 🟡 | 🟡 | — | `providers/transform_codex_anthropic.rs`；`providers/streaming_codex_anthropic.rs` |
| OpenAI Responses → Gemini Native | ✅ | ✅ | 🟡 | 🟡 | 🟡 | — | `providers/transform_codex_gemini.rs`；`providers/streaming_codex_gemini.rs` |
| Anthropic → Anthropic（原生透传） | ✅ | ✅ | ✅ | 🟡 | 🟡 | ✅ | `providers/claude.rs` `claude_api_format_needs_transform`；`providers/auth.rs` |
| Chat → Chat / Responses → Responses（原生透传，仅修正字段） | ✅ | ✅ | ✅ | 🟡 | 🟡 | — | `providers/transform_native_responses.rs`；`providers/codex.rs` |
| Gemini Native 入站（Gemini CLI / Agy） | 🟡 | 🟡 | — | 🟡 | — | — | `providers/gemini.rs`；`providers/agy.rs`（基本为透传/少量适配，未见跨协议转换链） |


### 附表 A2 · cc-switch 会话来源支持清单（19 个会话 provider，非计数参考）


| # | 来源 id | cc-switch 显示名 | 存储路径 / 文件格式 | cc-switch 解析器 | 本仓模块 | 覆盖状态 |
|---|---|---|---|---|---|---|
| 1 | `claude` | Claude Code | `~/.claude/projects/**/*.jsonl`（JSONL，追加写） | `session_manager/providers/claude.rs` | `modules/agent_sessions_claude.rs` | ✅ |
| 2 | `codex` | Codex | `~/.codex/sessions/**/rollout-*.jsonl`，支持 `.jsonl.zst/.zstd` 压缩；另读 state DB 历史 | `providers/codex.rs` | `modules/agent_sessions_codex.rs`（含 zstd 多帧解压 helper） | ✅ |
| 3 | `gemini` | Gemini CLI / Antigravity | `~/.gemini/tmp/<project>/chats/session-*.json(l)` | `providers/gemini.rs` | `modules/agent_sessions_gemini.rs` | ✅ |
| 4 | `opencode` | OpenCode | `storage` 目录 JSONL 旧版 + SQLite（session/message/part V1，session_v2/session_message V2） | `providers/opencode.rs` | `modules/agent_sessions_opencode.rs` | ✅ |
| 5 | `openclaw` | OpenClaw | `<openclaw_dir>/agents` JSONL + `openclaw-agent.sqlite` | `providers/openclaw.rs` | 无 | ❌ |
| 6 | `hermes` | Hermes | `<hermes_dir>/state.db` SQLite + `<hermes_dir>/sessions` JSONL | `providers/hermes.rs` | 无 | ❌ |
| 7 | `grokbuild` | Grok Build（CLI） | `<grok_config>/sessions` JSONL | `providers/grokbuild.rs` | `modules/agent_sessions_grokbuild.rs` | ✅ |
| 8 | `pi` | Pi | `<pi_dir>/...` JSONL | `providers/pi.rs` | `modules/agent_sessions_pi.rs`（`pi`） | ✅ |
| 9 | `omp` | Oh My Pi | `<omp_agent_dir>/sessions/project/*.jsonl` | `providers/omp.rs`（`omp`） | `modules/agent_sessions_pi.rs`（`omp` 同文件） | ✅ |
| 10 | `stepcode` | Step Code | Step Code 会话目录（v4.0.65 新增来源） | `providers/stepcode.rs` | 无 | ❌ |
| 11 | `mcode` | MCode | `<mcode_data>/v2/sqlite/runtime-state.sqlite` | `providers/mcode.rs` | `modules/agent_sessions_mcode.rs` | ✅ |
| 12 | `copilot` | GitHub Copilot CLI | `~/.copilot/session-state/<id>/events.jsonl` | `providers/copilot.rs` | `modules/agent_sessions_copilot.rs` | ✅ |
| 13 | `qoder` | Qoder CLI | `<qoder_data>/projects`（CN 与 Global 两套根） | `providers/qoder.rs` | 无（Qoder 用量在网关台账域，不在会话阅读器） | ❌ |
| 14 | `kimi` | Kimi Code | `<kimi_data>/sessions/<workspace>/<session>/state.json` | `providers/kimi.rs` | `modules/agent_sessions_kimi.rs` | ✅ |
| 15 | `dsh` | DeepSeek Harness | `~/.dsh/sessions/session.v*.jsonl(.zstd)` | `providers/dsh.rs` | `modules/agent_sessions_dsh.rs` | ✅ |
| 16 | `agy` | Antigravity CLI（Agy） | `~/.gemini/antigravity/brain/**/transcript_full.jsonl`（多 brain 目录） | `providers/agy.rs` | `modules/agent_sessions_agy.rs` | ✅ |
| 17 | `workbuddy` | WorkBuddy | `<wb_data>/projects/<cwd>/<id>.jsonl` | `providers/workbuddy.rs` | 无（WB 本机日志由 `token_stats.rs` 自有域统计，未进 Agent 会话阅读器） | ❌ |
| 18 | `codebuddy` | CodeBuddy CLI | `<cb_config>/projects/<cwd>/<id>.jsonl` | `providers/codebuddy.rs` | `modules/agent_sessions_codebuddy.rs` | ✅ |
| 19 | `zcode` | ZCode | `~/.zcode/cli/db/db.sqlite` | `providers/zcode.rs` | `modules/agent_sessions_zcode.rs` | ✅ |


### 附表 A3 · cc-switch 预设文件体量统计（静态 1106 条 + 派生家族对照，非计数参考）


| 上游文件 | 主导出数组 | 条数 | 备注 |
|---|---|---|---|
| claudeProviderPresets.ts | providerPresets | 153 | Claude Code |
| claudeDesktopProviderPresets.ts | claudeDesktopProviderPresets | 142 | Claude Desktop |
| codexProviderPresets.ts | codexProviderPresets | 151 | Codex（另含 miniMaxPaygModelEntries 2 条模型项） |
| geminiProviderPresets.ts | geminiProviderPresets | 56 | Gemini/Antigravity 后端 |
| grokBuildProviderPresets.ts | grokBuildProviderPresets | 57 | Grok Build |
| hermesProviderPresets.ts | hermesProviderPresets | 133 | Hermes（另 hermesApiModes 4 项） |
| openclawProviderPresets.ts | openclawProviderPresets | 134 | OpenClaw |
| opencodeProviderPresets.ts | opencodeProviderPresets | 121 | OpenCode |
| piProviderPresets.ts | piProviderPresetDefinitions | 129 | Pi 基础定义（piProviderPresets 为派生） |
| zcodeProviderPresets.ts | handWritten 13 + main 3 | 16 | ZCode |
| codebuddyProviderPresets.ts | handWritten 8 + main 2 | 10 | CodeBuddy |
| stepcodeProviderPresets.ts | stepcodeProviderPresets | 2 | StepCode（另 STEPCODE_API_FORMATS 3 项） |
| universalProviderPresets.ts | universalProviderPresets | 2 | 通用供应商 |
| **静态直连合计** |  | **1106** | 不含派生家族 |
| 派生家族（运行时从 pi/chat 预设 flatMap/map 展开，静态不可枚举） | copilot、dsh、kimi、mcode、omp、qoder、workbuddy | — | 源：pi 129 + workbuddyChat 34/40 |


### 附表 A4 · OAuth / 官方订阅提供方清单（上游 12 家 vs 本仓 10 adapter，非计数参考）


| # | 提供方 | 上游服务/命令 | 授权方式 | 本仓 adapter | 状态 |
|---|---|---|---|---|---|
| 1 | Claude Code | `services/claude_account/`、`commands/claude_account.rs` | CLI 登录 + 本机快照/钥匙串槽 | `adapters/claude.rs` | ✅ |
| 2 | Codex (ChatGPT) | `proxy/providers/codex_oauth_auth.rs`、`commands/codex_oauth.rs` | 浏览器 Authorization Code + PKCE / Device Code | `adapters/codex.rs` | 🟡（缺串行刷新、采纳 CLI token、401 重试、workspace 锁定，见 CC-AUTH-06~09） |
| 3 | Copilot (GitHub/GHE) | `proxy/providers/copilot_auth.rs`、`commands/copilot.rs` | 设备码，支持 GHE 域 | `adapters/copilot.rs` | ✅ |
| 4 | Kimi | `services/kimi_oauth/`、`commands/kimi_oauth.rs` | 设备码 + 原生凭据收录 | `adapters/kimi.rs` | ✅（未提交改动） |
| 5 | DSH | `services/dsh_account/`、`commands/dsh.rs` | 浏览器授权 + 粘贴回调兑换 | `adapters/dsh.rs` | 🟡 |
| 6 | Antigravity / agy（Gemini 后端） | `services/agy_account/`、`commands/agy_account.rs`、`services/provider/gemini_auth.rs` | CLI 登录 + 钥匙串槽 + ACP | `adapters/agy.rs` | 🟡（未提交改动；macOS/Linux 槽位受限） |
| 7 | WorkBuddy | `services/workbuddy_account/`、`commands/workbuddy_account.rs` | 本机快照 + 进程守卫 | `adapters/workbuddy.rs` | 🟡（未提交改动） |
| 8 | CodeBuddy | `services/codebuddy_account/`、`commands/codebuddy_account.rs` | CLI 登录/快照 + 槽位写回 | `adapters/codebuddy.rs` | 🟡 |
| 9 | Qoder | `services/qoder_auth/`、`commands/qoder_auth.rs` | 浏览器轮询 + CLI 槽位切换 | `adapters/qoder.rs` | 🟡 |
| 10 | xAI / GrokBuild（云端） | `proxy/providers/xai_oauth_auth.rs`、`commands/xai_oauth.rs` | OIDC 设备码 | `adapters/xai.rs` | ✅ |
| 11 | GrokBuild Desktop（桌面） | `services/grokbuild_desktop_account/`、`commands/grokbuild_desktop_account.rs` | 桌面快照切号（切前正常退出） | 无 | ❌ |
| 12 | StepCode (StepFun) | `services/stepcode_account/`、`commands/stepcode_account.rs` | Step Plan 账号登录/额度/切换 | 无 | ❌ |


### 附表 A5 · cc-switch 受管 CLI 工具清单（18 个工具 id，非计数参考）


| # | 工具 id | 包/渠道要点 | 安装/升级备注 |
|---|---|---|---|
| 1 | claude | npm 全局包 | npm/pnpm/bun 渠道 |
| 2 | codex | npm 全局包 | npm/pnpm/bun 渠道 |
| 3 | gemini | npm 全局包 | npm/pnpm/bun 渠道 |
| 4 | grok | npm 包；与 Desktop 内置 CLI 分组区分 | 独立 CLI 走包管理，内置随桌面端 |
| 5 | opencode | npm/pnpm/bun 全局（`node_modules/@opencode/cli/bin`） | 识别安装渠道 |
| 6 | openclaw | 包管理/脚本 | 按渠道 |
| 7 | hermes | 包管理/脚本 | 按渠道 |
| 8 | pi | 包管理/脚本 | 按渠道 |
| 9 | mcode | 包管理/脚本 | 按渠道 |
| 10 | kimi | npm 包 | 渠道识别 |
| 11 | dsh | 包管理/脚本 | 按渠道 |
| 12 | agy | 独立渠道 | 不纳入 npm 清理 |
| 13 | omp | bun 脚本入口；`omp update` 自识别 brew/mise/nix/bun/npm/二进制 | 不适合 npm 安装 |
| 14 | copilot | 包管理 | 按渠道 |
| 15 | codebuddy | 包管理/脚本 | 按渠道 |
| 16 | qoder | 包管理/脚本 | 按渠道 |
| 17 | qodercn | 包管理/脚本 | 按渠道 |
| 18 | step | Step Code；`~/.stepcode/bin` 官方脚本目录；非 npm 包；更新渠道 `update` | 独立脚本渠道 |


### 附表 A6 · cc-switch 8 种 i18n 语言清单（每语言 4,772 叶子 key 全齐，非计数参考）


| 语言码 | 显示名 key | BCP47 locale | 字典文件 |
|---|---|---|---|
| `zh` | settings.languageOptionChinese | zh-CN | `src/i18n/locales/zh.json` |
| `zh-TW` | settings.languageOptionTraditionalChinese | zh-TW | `src/i18n/locales/zh-TW.json` |
| `en` | settings.languageOptionEnglish | en-US | `src/i18n/locales/en.json` |
| `de` | settings.languageOptionGerman | de-DE | `src/i18n/locales/de.json` |
| `ja` | settings.languageOptionJapanese | ja-JP | `src/i18n/locales/ja.json` |
| `ko` | settings.languageOptionKorean | ko-KR | `src/i18n/locales/ko.json` |
| `ru` | settings.languageOptionRussian | ru-RU | `src/i18n/locales/ru.json` |
| `tr` | settings.languageOptionTurkish | tr-TR | `src/i18n/locales/tr.json` |


---

## NX 非计数附表（共 17 条：本仓自有替代/非上游能力/不建议移植项，带原行与移出原因）

### NX-01（原 CC-CFG-19） · 移出类别：不计入·上游无同名机制（本仓自有防御）

- **移出原因**：上游 cc-switch 全仓 `CREDENTIAL_KEYS` 0 匹配；`up/backup.rs CREDENTIAL_KEYS` 实为误引本仓概念。本仓 `agent_wiring.rs:52 contains_credential_key` 的凭据键名红线属自有安全增强
- **原始来源 ID**：`CC-CFG-19`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-01（原 CC-CFG-19） | 凭据红线：产出/写入文本不得命中凭据键（access_token/refresh_token/jwt 等），白名单剔除【移出原因：上游 cc-switch 全仓 `CREDENTIAL_KEYS` 0 匹配；`up/backup.rs CREDENTIAL_KEYS` 实为误引本仓概念。本仓 `agent_wiring.rs:52 contains_credential_key` 的凭据键名红线属自有安全增强】 | `src-tauri/src/backup.rs` CREDENTIAL_KEYS；导出剥离与验收搜索共用常量 | 不计入·上游无同名机制（本仓自有防御） | `agent_wiring.rs:52 contains_credential_key` / `:2008 assert_no_credential_key`；`backup.rs` `CREDENTIAL_KEYS`/`contains_credential_key`（导出剥离 + 验收搜索共用）（注：上游无 `CREDENTIAL_KEYS` 同名常量，本仓该红线属自有防御） | 本仓保留该自有防御即可，无需向上游对齐。 | S/0.5d | 误删或泄露官方 OAuth 凭据 | 凭据红线验收单测 |

### NX-02（原 CC-PRV-19） · 移出类别：不计入·跨域重复与上游外扩展（成本倍率已计入 CC-USG-31）

- **移出原因**：上游真实成本倍率为 `providers.cost_multiplier` / `proxy_config.default_cost_multiplier`（见 CC-USG-31），而本行描述的充值倍率/按 Key 费率/免费模型计入取自本仓 magpie 路线 `provider_capabilities.rs`，非上游字段；且与 CC-PRV-39 重复
- **原始来源 ID**：`CC-PRV-19`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-02（原 CC-PRV-19） | 成本倍率与价格字段：价格倍率、分时倍率窗口、按 Key 费率、按端点费率、充值倍率、免费模型计入开关【移出原因：上游真实成本倍率为 `providers.cost_multiplier` / `proxy_config.default_cost_multiplier`（见 CC-USG-31），而本行描述的充值倍率/按 Key 费率/免费模型计入取自本仓 magpie 路线 `provider_capabilities.rs`，非上游字段；且与 CC-PRV-39 重复】 | `src-tauri/src/services/model_pricing.rs`；`src-tauri/src/services/model_fetch.rs` 价格字段 | 不计入·跨域重复与上游外扩展（成本倍率已计入 CC-USG-31） | `crates/buddy-switch-core/src/modules/provider_capabilities.rs:113 pricing.priceRate`；`:116 rateWindows`；`:119 keyPriceRates`；`:120 keyRateFactors`；`:121 endpointPriceRates`；`:118 topUpRate`；`:114 countFree`；`pricing.rs` | cost_multiplier 统一由 CC-USG-31 跟踪；本仓自有更细计价维度保留即可。 | M/2d | 中：计价口径需与用量统计对账 | 倍率/窗口计价测试 |

### NX-03（原 CC-PRV-21） · 移出类别：不计入·跨域重复（汇率已计入 CC-USG-32 且本仓已闭环）

- **移出原因**：与 CC-USG-32 同源（上游 `src-tauri/src/services/exchange_rates.rs:13,15-16,104`）。原行误判本仓无汇率拉取：本仓 `usage_stats.rs:415 fetch_exchange_rates` 同样使用 open.er-api 主源 + floatrates 备源，前端 `src/v4/features/usage/cc/logic.ts:240-314` 已实现 12h 缓存、手动覆盖与自动汇率回退
- **原始来源 ID**：`CC-PRV-21`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-03（原 CC-PRV-21） | 汇率拉取：USD 兑 CNY/EUR/JPY/TWD/TRY/KRW/THB 七币种，open.er-api 与 floatrates 双源备用，8s 超时，每日更新【移出原因：与 CC-USG-32 同源（上游 `src-tauri/src/services/exchange_rates.rs:13,15-16,104`）。原行误判本仓无汇率拉取：本仓 `usage_stats.rs:415 fetch_exchange_rates` 同样使用 open.er-api 主源 + floatrates 备源，前端 `src/v4/features/usage/cc/logic.ts:240-314` 已实现 12h 缓存、手动覆盖与自动汇率回退】 | `src-tauri/src/services/exchange_rates.rs:13 TARGET_CURRENCIES`；`:15 OPEN_ER_API_URL`；`:16 FLOATRATES_URL`；`:18 8s`；`:104 fetch_usd_rates` | 不计入·跨域重复（汇率已计入 CC-USG-32 且本仓已闭环） | 本仓 `pricing.rs:51/128 cost_usd` 全程 USD 计价；core 无汇率拉取/币种换算（grep 无 exchange_rate 拉取端） | 无新增缺口；统一跟踪 CC-USG-32（✅）。 | M/2d | 中：外部接口可用性 | 无 |

### NX-04（原 CC-PRV-27） · 移出类别：不计入·上游未实现（协议保留参数，两仓一致拒绝）

- **移出原因**：cc-switch v4.0.65 `deeplink/parser.rs:181-188` 明确在解析期拒绝 `configUrl`（`"configUrl" is not supported yet`，注释「远程配置还没实现」），测试 `deeplink/tests.rs:219-223` 专门断言拒绝。本仓 `providers_import.rs:1472-1473` 同样显式拒绝，行为已与上游一致
- **原始来源 ID**：`CC-PRV-27`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-04（原 CC-PRV-27） | configUrl 远程拉取：深链携带 configUrl 时远端拉取配置，超时/大小上限/域名协议白名单/SSRF 校验【移出原因：cc-switch v4.0.65 `deeplink/parser.rs:181-188` 明确在解析期拒绝 `configUrl`（`"configUrl" is not supported yet`，注释「远程配置还没实现」），测试 `deeplink/tests.rs:219-223` 专门断言拒绝。本仓 `providers_import.rs:1472-1473` 同样显式拒绝，行为已与上游一致】 | `src-tauri/src/deeplink/parser.rs:182` 检测 configUrl；`:184` 明确 `not supported yet`，直接拒绝 | 不计入·上游未实现（协议保留参数，两仓一致拒绝） | 上游 v4.0.65 自身也尚未实现远程拉取（parser 显式拒绝）；本仓 `providers_import.rs` 同样只接受内联 config | 不是缺口；若未来上游实现 configUrl 再补 SSRF/大小/超时白名单。 | S/0.5d | 高：SSRF | 无 |

### NX-05（原 CC-PRV-28） · 移出类别：不计入·上游未实现（本体无二维码生成，本仓自有对比）

- **移出原因**：cc-switch v4.0.65 `package.json` 无 `qrcode` 依赖，`src` 下 `QRCode`/`qrcode` 组件 0 匹配、`generate_share`/`share_link` 0 匹配；上游提供的是外部静态链接生成页 `deplink.html`（CC-DLK-13）与 deeplink 导入解析。原行把二维码生成当作上游既有能力属误归因
- **原始来源 ID**：`CC-PRV-28`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-05（原 CC-PRV-28） | 分享链接生成 + 二维码：把供应商配置编码成分享链接，前端生成二维码供扫码导入【移出原因：cc-switch v4.0.65 `package.json` 无 `qrcode` 依赖，`src` 下 `QRCode`/`qrcode` 组件 0 匹配、`generate_share`/`share_link` 0 匹配；上游提供的是外部静态链接生成页 `deplink.html`（CC-DLK-13）与 deeplink 导入解析。原行把二维码生成当作上游既有能力属误归因】 | `src-tauri/src/commands/` 分享编码；`src/` 二维码组件（cc 前端 qrcode 相关） | 不计入·上游未实现（本体无二维码生成，本仓自有对比） | 本仓 `qrcode` 依赖（`package.json:qrcode ^1.5.4`）仅用于授权登录链，无 provider 分享链接/二维码；`src/components/auth-link-panel.tsx` | 深链导入缺口由 CC-DLK 域跟踪；扫码分享如需做属本仓独立产品决策。 | S/1.5d | 中：配置含密钥时编码必须脱敏 | 无 |

### NX-06（原 CC-PRV-38） · 移出类别：不计入·上游未实现（本仓已自研的 magpie 口径预算能力）

- **移出原因**：上游 commands/services 中 `reset_reminder|budget_alert|usage_alert|threshold_alert` 0 匹配，原 CCEV 引用的 `src-tauri/src/commands/providers_quota.rs` 在本仓而非上游。本仓 `providers_quota.rs:678 evaluate_alerts`、`:766 plan_alert_notifications`、`:1049 plan_reset_reminders` 已自研闭环
- **原始来源 ID**：`CC-PRV-38`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-06（原 CC-PRV-38） | 预算上限/告警阈值/按 Key 封顶/重置提醒：月度预算、用量百分比告警、阈值通知、重置提醒【移出原因：上游 commands/services 中 `reset_reminder\|budget_alert\|usage_alert\|threshold_alert` 0 匹配，原 CCEV 引用的 `src-tauri/src/commands/providers_quota.rs` 在本仓而非上游。本仓 `providers_quota.rs:678 evaluate_alerts`、`:766 plan_alert_notifications`、`:1049 plan_reset_reminders` 已自研闭环】 | `src-tauri/src/commands/providers_quota.rs`；`src-tauri/src/services/` 预算与告警 | 不计入·上游未实现（本仓已自研的 magpie 口径预算能力） | `providers_quota.rs:678 evaluate_alerts`；`:766 plan_alert_notifications`；`:1049 plan_reset_reminders`；`:1110 check_reset_reminders`；`provider_capabilities.rs:166 quota.budget`；`key_budget.rs` 按 Key 封顶 | 属本仓自有额度策略能力，不计入 cc-switch 未移植缺口。 | M/2d | 中：提醒调度 | `providers_quota.rs:evaluate_alerts_marks_triggered_by_threshold_and_respects_disabled` |

### NX-07（原 CC-PRX-17） · 移出类别：不计入·上游未实现（本仓自有模型降级链）

- **移出原因**：cc-switch `proxy` 中 `fallback_model` 是响应/记账模型名兜底（`proxy/handler_config.rs:73-74` 注释「落到 fallback_model（映射后的出站模型或客户端请求模型）」），并非主模型失败后换模型重发一次的降级链。本仓 `crates/buddy-switch-gateway/src/model_fallback.rs` 属自有实现
- **原始来源 ID**：`CC-PRX-17`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-07（原 CC-PRX-17） | 模型降级链：主模型上游明确失败后，换备选模型重发一次【移出原因：cc-switch `proxy` 中 `fallback_model` 是响应/记账模型名兜底（`proxy/handler_config.rs:73-74` 注释「落到 fallback_model（映射后的出站模型或客户端请求模型）」），并非主模型失败后换模型重发一次的降级链。本仓 `crates/buddy-switch-gateway/src/model_fallback.rs` 属自有实现】 | （cc-switch 侧模型 fallback，挂在 failover/路由） | 不计入·上游未实现（本仓自有模型降级链） | `crates/buddy-switch-gateway/src/model_fallback.rs` `plan_for`/`trigger_for`；重发在 `routes/relay.rs` hop 循环 | 本仓已实现，保留为自有优势；不作为 cc-switch 未移植缺口。 | M/2d | 降级循环 | `model_fallback.rs` 用例 |

### NX-08（原 CC-PRX-32） · 移出类别：不计入·上游未实现（两仓一致未挂 CORS）

- **移出原因**：上游与本仓网关均未挂 CorsLayer（本机回环使用）；子报告行内亦自述「两仓均未挂 CORS」
- **原始来源 ID**：`CC-PRX-32`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-08（原 CC-PRX-32） | CORS 配置：跨域来源白名单【移出原因：上游与本仓网关均未挂 CorsLayer（本机回环使用）；子报告行内亦自述「两仓均未挂 CORS」】 | （cc-switch `build_router` 未挂 CorsLayer，回环本机用） | 不计入·上游未实现（两仓一致未挂 CORS） | — | 维持本机回环默认；若未来开放局域网监听再评估白名单。 | S/0.5d | 跨域 | 无 |

### NX-09（原 CC-SES-28） · 移出类别：不计入·上游未实现（用户点名对比项）

- **移出原因**：cc-switch `session_manager` 无跨 Agent 会话格式转换器（跨 Agent 迁移格式非上游功能）；本仓为复制交接 prompt + 新开目标终端
- **原始来源 ID**：`CC-SES-28`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-09（原 CC-SES-28） | 换 Agent 继续（跨 Agent 会话迁移：原生 fork 或格式转换落盘到目标 Agent 会话目录，再以目标恢复命令续跑）【移出原因：cc-switch `session_manager` 无跨 Agent 会话格式转换器（跨 Agent 迁移格式非上游功能）；本仓为复制交接 prompt + 新开目标终端】 | 上游参考（magpie `carry_convert.go` 思路；cc-switch 会话管理侧**无**格式转换写入器）；cc-switch 仅只读 + 恢复命令 | 不计入·上游未实现（用户点名对比项） | `cc-reader/agent-switch.ts`、`AgentSwitchDialog.tsx`；core `agent_sessions.rs` 目标 agent 打开槽位 | 如需跨 Agent 历史落盘属独立设计课题，不是移植 cc-switch 欠账。 | L / 5d（白名单 1–2 目标起步） | 写别的 Agent 目录的授权与回滚；转换丢弃 reasoning/系统提示 | 待补 |

### NX-10（原 CC-SES-30） · 移出类别：不计入·上游未实现

- **移出原因**：上游无会话 bundle 打包/导入导出能力；本仓 `session_bundle` 为自有并行域
- **原始来源 ID**：`CC-SES-30`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-10（原 CC-SES-30） | 会话 JSON 包导入/导出（bundle，含会话附属元数据）【移出原因：上游无会话 bundle 打包/导入导出能力；本仓 `session_bundle` 为自有并行域】 | cc-switch 会话管理侧无独立 bundle 导出（Markdown 导出为主） | 不计入·上游未实现 | `modules/session_bundle.rs`（单文件 JSON 包导出/导入）；`session_link.rs`/`session_groups.rs`/`session_backup.rs` | 不计入上游缺口。 | 已落地 | 包内不含敏感凭据 | bundle 导入导出测试 |

### NX-11（原 CC-SES-32） · 移出类别：不计入·上游未实现

- **移出原因**：上游 `session_manager` 中 `favorite|bookmark|session_tag|tags:` 0 匹配，无会话收藏/标签/备注持久化
- **原始来源 ID**：`CC-SES-32`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-11（原 CC-SES-32） | 置顶/收藏/标签/用户分组/备注（持久化）【移出原因：上游 `session_manager` 中 `favorite\|bookmark\|session_tag\|tags:` 0 匹配，无会话收藏/标签/备注持久化】 | cc-switch 会话管理侧**无**持久化收藏/标签/备注；分组仅按 Provider/项目/时间桶展示 | 不计入·上游未实现 | `src/v4/features/agent-sessions/filter.ts` `groupSessionsByProvider`/`merge_project_groups` | 本仓如有此需求属产品增强而非上游移植。 | 已落地 | — | 分组纯函数测试 |

### NX-12（原 CC-SES-33） · 移出类别：不计入·上游未实现（上游备份粒度为 DB 而非会话目录打包）

- **移出原因**：上游无原生会话目录整体打包备份功能（数据库备份见 CC-BAK 域）
- **原始来源 ID**：`CC-SES-33`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-12（原 CC-SES-33） | 原生会话文件备份（会话目录整体备份/恢复）【移出原因：上游无原生会话目录整体打包备份功能（数据库备份见 CC-BAK 域）】 | cc-switch 会话管理侧无原生会话文件备份（备份中心为配置/凭据域） | 不计入·上游未实现（上游备份粒度为 DB 而非会话目录打包） | `modules/session_backup.rs`（账号切换临时备份，非会话文件备份） | 跨客户端原生转录目录整体备份属本仓扩展议题。 | M / 3d | 备份范围与加密边界 | 待补 |

### NX-13（原 CC-USG-34） · 移出类别：不计入·上游未实现（花费预算告警非上游原生能力）

- **移出原因**：上游无日/月花费预算与 80%/100% 阈值告警模块（E 原证据混用本仓 `providers_quota.rs` 能力）
- **原始来源 ID**：`CC-USG-34`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-13（原 CC-USG-34） | 花费预算与阈值告警：日/月预算、80%/100% 阈值系统通知、超额阻断或仅提醒【移出原因：上游无日/月花费预算与 80%/100% 阈值告警模块（E 原证据混用本仓 `providers_quota.rs` 能力）】 | cc-switch 用量域**未发现**花费预算/阈值告警（`budget` 命中均为 thinking budget 或网关 Key 窗口预算，非花费预算） | 不计入·上游未实现（花费预算告警非上游原生能力） | 网关侧 `GatewayKeysSection.tsx` 窗口预算（tokens/Key 周期，不同域）；usage_stats 无预算告警 | 本仓自研预算告警保留，不记为 cc-switch 移植缺口。 | M / 3d | 阻断 vs 提醒策略；通知集成 | 待补 |

### NX-14（原 CC-USG-46） · 移出类别：不计入·跨域重复（官方 5h/7d 额度窗口归 CC-AUTH 域）

- **移出原因**：E 原注即标属 auth 交叉域且判 ❌，但本仓 accounts 域其实有官方额度卡片与刷新（见 CC-AUTH 域额度行），放在用量账本表会造成重复且误判
- **原始来源 ID**：`CC-USG-46`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-14（原 CC-USG-46） | 官方订阅额度窗口（5h / 7d）展示【移出原因：E 原注即标属 auth 交叉域且判 ❌，但本仓 accounts 域其实有官方额度卡片与刷新（见 CC-AUTH 域额度行），放在用量账本表会造成重复且误判】 | 属 auth/账号额度域，非 usage_stats 模块（交叉域） | 不计入·跨域重复（官方 5h/7d 额度窗口归 CC-AUTH 域） | 无（本仓额度窗口见 quota/account 域，不在本次 usage 对账范围） | 官方订阅额度统一看 CC-AUTH 域。 | 待 auth 域 | 口径跨域 | 待补 |

### NX-15（原 CC-USG-48） · 移出类别：不计入·上游未实现（本仓已自研质量账本）

- **移出原因**：上游无 `quality_score`/`model_quality`/质量账本服务文件（0 匹配）；本仓 `crates/buddy-switch-core/src/modules/usage_stats_quality.rs`（A4 质量账本，合并 records.json 与 gateway_usage/*.jsonl）为自有实现
- **原始来源 ID**：`CC-USG-48`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-15（原 CC-USG-48） | 模型 × 账号质量账本（成功率/平均延迟/token/成本/最高频错误，A4）【移出原因：上游无 `quality_score`/`model_quality`/质量账本服务文件（0 匹配）；本仓 `crates/buddy-switch-core/src/modules/usage_stats_quality.rs`（A4 质量账本，合并 records.json 与 gateway_usage/*.jsonl）为自有实现】 | cc-switch 质量账本聚合 | 不计入·上游未实现（本仓已自研质量账本） | `modules/usage_stats_quality.rs` `build_quality_ledger`；`usage/cc/quality-ledger.ts` | 保留为本仓自有增强，不计入 cc-switch 移植缺口。 | 已落地 | — | quality ledger 测试 |

### NX-16（原 CC-USG-49） · 移出类别：不计入·上游未实现（本仓已自研本月耗尽预测）

- **移出原因**：上游无 forecast/runway 预测模块（0 匹配）；本仓 `crates/buddy-switch-core/src/modules/usage_stats_forecast.rs`（本月已用 ÷ 已过天数 × 当月天数，支持自定义账期起始日）为自有实现
- **原始来源 ID**：`CC-USG-49`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-16（原 CC-USG-49） | 本月耗尽预测（A3 纯函数：月内已花/已过天数/日均/预测月末）【移出原因：上游无 forecast/runway 预测模块（0 匹配）；本仓 `crates/buddy-switch-core/src/modules/usage_stats_forecast.rs`（本月已用 ÷ 已过天数 × 当月天数，支持自定义账期起始日）为自有实现】 | cc-switch 预测口径 | 不计入·上游未实现（本仓已自研本月耗尽预测） | `modules/usage_stats_forecast.rs` `build_forecast`；命令 `get_quota_forecast` | 保留为本仓自有增强，不计入 cc-switch 移植缺口。 | 已落地 | — | forecast 纯函数测试 |

### NX-17（原 CC-PRV-24 补充） · 移出类别：不计入·本仓自有导入源扩展说明

- **移出原因**：本仓 providers_import 支持的 Alma/Claude Code settings/剪贴板等额外导入源非上游 cc-switch 功能
- **原始来源 ID**：`CC-PRV-24-NOTE`
| ID | 功能说明 | cc-switch 证据（主基线 v4.0.65） | 本仓状态 | 本仓证据 | 缺口与融合建议 | 规模/人日 | 依赖与风险 | 测试锚点 |
|---|---|---|---|---|---|---|---|---|
| NX-17（原 CC-PRV-24 补充） | 多源配置导入扩展（Alma 等来源）【原 CC-PRV-24 中混入的上游外导入源说明】 | 上游 cc-switch 本体仅提供自有备份 JSON 导入（import_config_from_file）与默认/live 导入；无 Alma 导入器 | 不计入·本仓自有导入源扩展说明 | `crates/buddy-switch-core/src/modules/providers_import.rs`（含 cc_switch_legacy_config_json 解析测试）；`crates/buddy-switch-core/src/modules/import_export.rs`（如存在则以目录为准） | 本仓自有导入器已覆盖这些来源；仅上游互操作格式兼容部分计入 CC-PRV-24 主行 | — | 导入格式漂移 | providers_import.rs 内联测试 |

