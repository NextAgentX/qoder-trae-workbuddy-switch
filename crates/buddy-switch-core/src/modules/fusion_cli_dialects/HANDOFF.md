# G1 交接单 · COMP-03 CC-CLI 13 条客户端接入方言尾款

> 轨道：Wave 3 · G1（COMP-03）。独占目录：`crates/buddy-switch-core/src/modules/fusion_cli_dialects/`
> 上游基准（只读）：cc-switch `c4c6674d`、Magpie `1161d7fa`。
> 本模块只做**专属字段映射 / 目标文件位置 / 还原规则**；底层 config_io 写入引擎（预检、托管块字节保留、symlink 安全写）复用 `super::fusion_cfg_env`，不在此重复实现。

## 1. 文件清单

| 文件 | 职责 |
|:--|:--|
| `mod.rs` | 子模块声明、公开 API 再导出、13 条方言总览 |
| `error.rs` | `DialectError` 结构化错误（脱敏，不回显密钥） |
| `model.rs` | 归一化模型 `WireProvider`/`WireModel`/`UsageScript`、方言规格表 `REGISTRY`、目录/路径解析 |
| `ports.rs` | JSON / YAML / TOML / `.env` 结构化解析、合并、渲染端口（fail-closed 预检） |
| `copilot.rs` | Copilot 混合语义：官方卡启动式不写盘、BYOK 累加、条目校验、备份后缀、路径解析 |
| `qoder.rs` | Qoder 双 edition 目录解析、BYOK provider 累加/移除、字段校验、默认模型回退 |
| `projection.rs` | 归一化卡片 → 13 条方言目标片段 `FileFragment` 投影 |

测试 harness（独立 `#[path]`，不计入 core 源码）：
`target/agent-coord/verify-g1/`（`Cargo.toml` / `Cargo.lock` / `.cargo/config.toml` / `src/lib.rs`）。

## 2. 公开 API 签名

### 2.1 错误
```rust
pub struct DialectError { pub code: &'static str, pub message: String }
impl DialectError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self;
    pub fn shape(message: impl Into<String>) -> Self;   // 形状/解析失败
    pub fn invalid(message: impl Into<String>) -> Self;  // 入参无效
    pub fn unsupported(message: impl Into<String>) -> Self;
}
```

### 2.2 模型与注册表（`model.rs`）
```rust
pub enum DocFormat { Json, Toml, Yaml, DotEnv }
pub enum FileRole { Main, Extra, ReadOnly }
pub enum WritePolicy {
    AdditiveManagedBlock, AdditiveRootMerge, AccumulateObject, AccumulateArray,
    LauncherOnly, Extra,
}
pub struct DialectFile { pub rel: &'static [&'static str], pub format: DocFormat,
                         pub managed_block: &'static str, pub role: FileRole }
pub struct DialectSpec { pub client_id: &'static str, pub display_name: &'static str,
    pub format: DocFormat, pub write_policy: WritePolicy, pub env_vars: &'static [&'static str],
    pub fallback_rel: &'static [&'static str], pub files: &'static [DialectFile], pub notes: &'static str }

pub struct WireModel { pub id: String, pub name: String, pub context_window: Option<u64>,
    pub max_tokens: Option<u64>, pub reasoning: Option<serde_json::Value>, pub input: Vec<String> }
pub struct UsageScript { pub enabled: bool, pub language: String, pub code: String,
    pub timeout: Option<u64>, pub api_key: Option<String>, pub base_url: Option<String>,
    pub access_token: Option<String>, pub user_id: Option<String> }
pub struct WireProvider { pub id: String, pub display_name: String, pub base_url: String,
    pub api_key: String, pub models: Vec<WireModel>, pub wire_api: Option<String>,
    pub protocol: Option<String>, pub headers: BTreeMap<String,String>,
    pub usage_script: Option<UsageScript>, pub reasoning_effort: Option<String>,
    pub extra: BTreeMap<String, serde_json::Value> }

pub type EnvLookup = dyn Fn(&str) -> Option<String>;
pub const REGISTRY: &'static [DialectSpec];
pub fn all_specs() -> &'static [DialectSpec];
pub fn spec_for(client_id: &str) -> Result<&'static DialectSpec, DialectError>;
pub fn resolve_dir(spec: &DialectSpec, home: &Path, env: &EnvLookup) -> Result<PathBuf, DialectError>;
pub fn resolve_file(spec: &DialectSpec, file: &DialectFile, home: &Path, env: &EnvLookup)
    -> Result<PathBuf, DialectError>;
```

### 2.3 端口（`ports.rs`）
```rust
pub fn parse_json(bytes: &[u8]) -> Result<Value, DialectError>;
pub fn parse_json_or_empty(bytes: Option<&[u8]>) -> Result<Value, DialectError>;
pub fn merge_json_root(existing: &Value, managed: &Value) -> Value;
pub fn merge_json_block_object(doc: &mut Value, block: &str, managed: Value) -> Result<(), DialectError>;
pub type IdentityFn = fn(&Value) -> Option<String>;
pub fn upsert_json_array(doc: &mut Value, block: &str, entries: &[Value], identity: IdentityFn) -> Result<(), DialectError>;
pub fn remove_json_array(doc: &mut Value, block: &str, identity: IdentityFn, owned: &str) -> Result<(), DialectError>;
pub fn render_json(value: &Value) -> Result<String, DialectError>;

pub fn parse_yaml(bytes: &[u8]) -> Result<serde_yaml::Value, DialectError>;
pub fn parse_yaml_or_empty(bytes: Option<&[u8]>) -> Result<serde_yaml::Value, DialectError>;
pub fn merge_yaml_root(existing: &serde_yaml::Value, managed: &serde_yaml::Value) -> serde_yaml::Value;
pub fn merge_yaml_block_object(doc: &mut serde_yaml::Value, block: &str, managed: serde_yaml::Value) -> Result<(), DialectError>;
pub fn render_yaml(value: &serde_yaml::Value) -> Result<String, DialectError>;

pub fn parse_toml_or_empty(bytes: Option<&[u8]>) -> Result<toml_edit::DocumentMut, DialectError>;
pub fn upsert_toml_table(doc: &mut DocumentMut, table_key: &str, id: &str, fields: &Value) -> Result<(), DialectError>;
pub fn render_toml(doc: &DocumentMut) -> Result<String, DialectError>;

pub fn render_env_lines(kv: &BTreeMap<String, String>) -> String;
```

### 2.4 Copilot（`copilot.rs`）
```rust
pub struct CopilotCard { pub id: String, pub official: bool, pub provider: Option<Value>,
    pub models: Vec<Value>, pub reasoning_effort: Option<String> }
pub struct CopilotPlan { pub write_providers: bool, pub provider_entry: Option<Value>,
    pub model_entries: Vec<Value>, pub reasoning_effort: Option<String> }

pub const BYOK_ENV_KEYS: &[&str];
pub const MODEL_ENV / BASE_URL_ENV / API_KEY_ENV / BEARER_TOKEN_ENV / PROVIDERS_CONFIG_ENV: &str;
pub const REASONING_EFFORT_KEY: &str;
pub const REASONING_EFFORTS: &[&str];
pub const BACKUP_SUFFIX: &str; // "json.cc-switch-copilot-cli.bak"

pub fn is_byok_settings(settings: &Value) -> bool;
pub fn validate_card_id(id: &str) -> Result<(), DialectError>;
pub fn plan(card: &CopilotCard) -> Result<CopilotPlan, DialectError>;
pub fn provider_identity(item: &Value) -> Option<String>;
pub fn model_identity(item: &Value) -> Option<String>;
pub fn validate_document(document: &Value, own: Option<&str>) -> Result<(), DialectError>;
pub fn providers_path(home: &Path, env: &EnvLookup) -> PathBuf;
pub fn backup_path(target: &Path) -> PathBuf;
pub fn apply_plan(existing: Option<&[u8]>, card: &CopilotCard) -> Result<Option<Value>, DialectError>;
```

### 2.5 Qoder（`qoder.rs`）
```rust
pub enum QoderEdition { Global, Cn }
impl QoderEdition {
    pub const ALL: [QoderEdition; 2];
    pub fn env_var(&self) -> &'static str;
    pub fn fallback_rel(&self) -> &'static [&'static str];
    pub fn command(&self) -> &'static str;
    pub fn cli_executable(&self) -> &'static str;
    pub fn data_dir(home: &Path, env: &EnvLookup) -> PathBuf;
    pub fn settings_path(home: &Path, env: &EnvLookup) -> PathBuf;
}
pub fn edition_from_str(s: &str) -> Option<QoderEdition>;
pub const AUTO_MODEL: &str;
pub fn validate_provider_id(id: &str) -> Result<(), DialectError>;
pub fn validate_provider(id: &str, provider: &Value) -> Result<(), DialectError>;
pub fn current_model(doc: &Value) -> String;
pub fn model_owner(model: &str) -> Option<&str>;
pub fn default_model(provider: &Value) -> Option<&str>;
pub fn put_provider_in(doc: &mut Value, id: &str, provider: Value) -> Result<(), DialectError>;
pub fn remove_provider_in(doc: &mut Value, id: &str) -> Result<(), DialectError>;
pub fn set_model_in(doc: &mut Value, model: &str) -> Result<(), DialectError>;
```

### 2.6 投影（`projection.rs`）
```rust
pub enum FragmentBody { Json(Value), Yaml(serde_yaml::Value), Toml(String), Env(String), Skip }
pub struct FileFragment { pub file: DialectFile, pub body: FragmentBody, pub write_policy: WritePolicy }
pub fn build_targets(client_id: &str, provider: &WireProvider) -> Result<Vec<FileFragment>, DialectError>;
pub fn spec_files(spec: &DialectSpec) -> &'static [DialectFile];
```

## 3. 测试命令与结果

### 3.1 独立 harness（`target/agent-coord/verify-g1`）
命令（全局互斥脚本）：
```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs "test --manifest-path target/agent-coord/verify-g1/Cargo.toml --offline" `
  -LockTimeoutSec 1800 -MinFreeMemMB 1100
```
- 结果：**118 passed / 0 failed / 0 ignored**，exit code **0**（其中本轨道自有测试 **52** 个：copilot 10 / ports 12 / projection 21 / qoder 9；其余 66 个为复用 `fusion_cfg_env` 既有测试）。
- 日志（绝对路径）：
  - 输出：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-40524-20261230-023858-761.out.log`
  - 错误：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-40524-20261230-023858-761.err.log`（0 字节）

### 3.2 正式 core 非 test lib 检查
命令：
```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs "check --offline -p buddy-switch-core --lib" -LockTimeoutSec 1200 -MinFreeMemMB 1100
```
- 结果：exit code **0**；本轨道目录 **0 error / 0 warning**。日志：
  - `D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-39192-20261230-023332-526.out.log`
  - `D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-39192-20261230-023332-526.err.log`
  - 注：core 既有 2 条 `dead_code` 警告位于 `usage_stats_pricing.rs` / `usage_stats_peak.rs`，非本轨道文件，未改动。

### 3.3 正式 core 过滤单测（`--lib fusion_cli_dialects`）
命令：
```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs "test --offline -p buddy-switch-core --lib fusion_cli_dialects -- --test-threads=2" `
  -LockTimeoutSec 1800 -MinFreeMemMB 1100
```
- 结果：**52 passed / 0 failed**，exit code **0**（4094 个其他模块测试被过滤）。日志：
  - 输出：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-5076-20261230-023605-168.out.log`
  - 错误：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-5076-20261230-023605-168.err.log`（仅 OpenSSL PDB 链接提示，非本模块）

## 4. CC / MG 编号完成度对账

| 编号 | 客户端 | 本层完成项 | 未完成 / 边界（不在本轨道） |
|:--|:--|:--|:--|
| CC-CLI-01 | claude | `settings.json` 顶层 `env` 投影（root_url / AUTH_TOKEN / MODEL）；`.claude.json` 标只读 | profile 覆盖检测、Stack 模型卡、官方账号快照属启动/路由层 |
| CC-CLI-03 | codex | `config.toml` `[model_providers.<id>]` 表 upsert（base_url / bearer_token / wire_api / model）；catalog 文件位描述；reasoning 档位字段透传 | catalog 逐字镜像、auth.json 保留/删除策略由既有 wiring/txn 层承接 |
| CC-CLI-04 | gemini | `.env` 标记块 + `settings.json` 根级双文件投影，模型/base 一致 | 官方 OAuth 导入路径与检测未在本层实现 |
| CC-CLI-09 | pi | `providers.<id>` 记录（baseUrl/api/apiKey/compat/models）；usageScript 元数据随 provider 落盘 | prompt template/slug、thinking profile 全量元数据仅透传模型 `reasoning` 标记 |
| CC-CLI-10 | mcode | `custom_provider.<id>` 结构化 YAML 合并；`MINIMAX_DATA_DIR`/`MAVIS_DATA_DIR` 目录覆盖解析 | 先备份后 commit/失败回滚由事务层保证 |
| CC-CLI-11 | kimi | `[providers.<id>]` TOML 字段投影；`credentials/kimi-code.json` 标只读保护 | 内置 provider 区分、凭据快照策略由认证层承接 |
| CC-CLI-12 | dsh | profile 补丁记录 + `.credentials.yaml`/`.env` 联动目标标 Skip 待专用分支 | multica 更多 profile、legacy 临时 home/旧命名条目清理未在本层 |
| CC-CLI-13 | agy | `config/config.json` 根级 `gateway`/`models` 合并；`antigravity-cli/settings.json` 标只读 | 目录探测、桌面版路由由既有探测层承接 |
| CC-CLI-14 | omp | `models.yml`/`config.yml`/`mcp.json` 三目标；provider YAML 条目（api/baseUrl/apiKey/models） | 既有 `models.yml`/`models.yaml` 优先选择在落盘接线层处理 |
| CC-CLI-15 | copilot | 混合语义：官方卡 `write_providers=false` 不写盘；BYOK 供应商/模型条目原位累加；条目/枚举/引用/类型校验；`.bak` 备份后缀；`COPILOT_PROVIDERS_CONFIG`/`COPILOT_HOME` 路径解析 | VSCode `chatLanguageModels.json` 同步写入与 IDE 侧一致性未接线；`reasoningEffort` 仅启动命令透传不落盘 |
| CC-CLI-17 | codebuddy | `models` 数组条目投影（vendor/url/apiKey/toolCall）；严格 JSON 预检复用 `fusion_cfg_env` | 全局登录独立文件隔离、`CODEBUDDY_CONFIG_DIR` override 由 wiring 层承接 |
| CC-CLI-18 | zcode | `v2/provider_config.json` provider 规则投影；`cli/config.json` 标附加、`cli/db/db.sqlite` 标只读 | 用量扫描口径不在本轨道 |
| CC-CLI-19 | qoder | 双 edition 目录/CLI 解析；BYOK provider `providers.<id>` 累加/移除；type/protocol/authType/baseUrl/models 校验；非本仓顶层字段保留；默认模型回退 | 官方 OAuth 设备登录凭据只读导入；积分/签到台账属既有 qoder 子系统 |
| MG-10-01 | 客户端覆盖矩阵/能力规格表 | **不在 G1 范围**：Magpie agent 描述符、StepCode/MothX/PenguinHarness 等矩阵对齐属其他轨道 | — |

## 5. 明确边界（未接线 / 未完成）

1. **CLI / HTTP 入口尚未挂载**：本模块纯函数化，只产出方言片段与校验计划，不直接读写文件；落盘前形状预检、托管块块外字节保留、symlink 安全写由调用方经 `fusion_cfg_env::precheck_document` / `splice_managed_block` / `atomic_write_preserving_symlink` 完成。
2. 本模块未引入 `regex`；未使用 chrono serde feature；未新增任何 Cargo 依赖。
3. 敏感值（apiKey / bearerToken / accessToken）只在投影时进入方言字段，错误消息与测试断言不回显原文（见 `secret_not_in_fragment_errors` / `api_key_not_echoed_in_validation_error`）。
4. 只读边界文件（官方凭据、会话 sqlite、CLI settings、MCP 段等）在片段中一律标 `FragmentBody::Skip` / `FileRole::ReadOnly`，调用方不得写入。

## 6. 推荐接线点（宿主 / Gateway）

- **wiring 层**：`agent_wiring` 分派到客户端时，用 `build_targets(client_id, &WireProvider)` 取 `FileFragment` 列表；按 `file.role` / `body` 决定主写 / 附加联动 / 只读跳过。
- **落盘事务**：每个可写目标先 `fusion_cfg_env::precheck_document` 预检（损坏 fail-closed，不覆盖原文件）；文本类目标走 `splice_managed_block` 保块外字节；JSON/YAML/TOML 用 `ports.rs` 合并后经 `atomic_write_preserving_symlink` 原子写。
- **Copilot**：官方卡（`plan.write_providers == false`）只拉起终端，不触碰 `providers.json`；BYOK 卡先 `validate_document` 再 `upsert_json_array`；VSCode 同步目标待 IDE 适配层接入。
- **Qoder**：按 `QoderEdition` 选目录；`put_provider_in` 合并前先保留既有顶层字段；移除默认模型持有供应商前先换默认模型。
- **多配置位一致性**：gemini/dsh/omp/copilot 等多文件客户端，所有联动目标应在同一事务内提交，避免半截写入。

## 7. 校验记录

- 自有目录 `0` 条 `todo!` / `unimplemented!` / `unreachable!` 空桩；自有文件非 test lib `0` warning。
- 边界测试覆盖：正向生成、已有用户配置保留、损坏原文件 fail-closed、托管块外键保留、数组条目原位替换/追加、多配置位一致、Qoder BYOK 字段映射与密钥不回显。
