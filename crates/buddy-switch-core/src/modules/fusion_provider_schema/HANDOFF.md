# G2 HANDOFF — COMP-09 按 AppType 分治的 FieldSpec 表单 Schema 后端 + CC-PRV-11 模型列表分页拉取

> 状态：现行（已实现并通过测试）
> 模块目录：`crates/buddy-switch-core/src/modules/fusion_provider_schema/`
> 上游基准（只读快照）：cc-switch `c4c6674d53fcbe511d9880bd089f2ee062ab169a`

## 0. 边界声明（必读）

本模块**只提供后端 Schema 生成、字段校验规则与分页拉取内核**：

- **未挂载前端表单页面**；
- **未接 HTTP 路由 / Tauri command**；
- `PageSource` 目前**没有真实 HTTP 实现**，仅内置内存 / Flaky / SQLite 三种数据源；响应解析辅助函数已备，待接真实拉取链路。

父级 `core/src/modules/mod.rs` 的 `pub mod fusion_provider_schema;` 由主 Agent 预注册，本模块未改动父 `mod.rs`、任何 `lib.rs`、`Cargo.toml`、`Cargo.lock`、`docs/`、`scripts/`、`src-tauri/`、`gateway/` 或其他 `fusion_*` 目录。

## 1. 文件清单

### 1.1 模块源码（独占目录，7 个 `.rs`）

| 文件 | 职责 |
|:--|:--|
| `mod.rs` | 子模块声明 + 公开再导出 + `is_false` serde 谓词（私有） |
| `error.rs` | `SchemaError` 类型化错误（含 Persistence / DataSource 变体，`From<rusqlite::Error>`） |
| `app_type.rs` | 20 个 `AppType` 变体、`AppSpecMeta` 功能表、别名解析（`from_str`）、`ALL` / `iter_all` |
| `field_spec.rs` | `FieldKind` / `FieldCondition` / `FieldValidation` / `FieldSpec` / `ProviderSchema` 数据模型 + 20 个共享字段预设构造器 + 上游约束常量 |
| `validation.rs` | URL / 头名 / 控制字符 / 枚举 / 范围 / 条目上限校验、条件显隐判定、secret 递归脱敏、默认值安全检查 |
| `registry.rs` | 20 个 Schema 构建、注册表自检、全量/单份 Schema 描述 |
| `paged_fetch.rs` | `PageSource` trait、`Pager` 拉取器、`FetchOutcome`/`StopReason`/`FetchError`、`InMemorySource`/`FlakySource`/`SqliteTableSource`、记录 ID 与多形态响应解析辅助 |

### 1.2 独立测试 harness（`target/agent-coord/verify-g2/`，不进 core workspace）

| 文件 | 说明 |
|:--|:--|
| `Cargo.toml` | package `wbs_verify_g2`；依赖 `serde(derive)` / `serde_json` / `rusqlite 0.32 (bundled, backup)`；dev-dep `tempfile 3` |
| `Cargo.lock` | 复制自主仓 `Cargo.lock` |
| `.cargo/config.toml` | `target-dir` 指回主仓 `target/` 缓存 |
| `src/lib.rs` | `pub mod modules { #[path = ".../fusion_provider_schema/mod.rs"] pub mod fusion_provider_schema; }` |

## 2. 公开 API 签名（精确）

### 2.1 顶层再导出（`mod.rs`）

```rust
pub use app_type::{AppSpecMeta, AppType};
pub use error::SchemaError;
pub use field_spec::{FieldCondition, FieldKind, FieldSpec, FieldValidation, ProviderSchema};
pub use paged_fetch::{
    FetchError, FetchOutcome, InMemorySource, PageRequest, PageResult, PageSource,
    Pager, PagerConfig, SqliteTableSource, StopReason,
};
pub use registry::{all_schemas, build_schema, describe_all, describe, schema_for, schema_for_str};
pub use validation::{
    condition_matches, has_control_chars, is_valid_header_name, is_valid_url,
    redact_secret, schema_secret_defaults_safe, validate_field, validate_provider_schema, FieldIssue,
};
```

### 2.2 `app_type`

```rust
pub enum AppType {
    Claude, ClaudeDesktop, Codex, Gemini, GrokBuild, OpenCode, OpenClaw, Hermes,
    Pi, Mcode, Kimi, Dsh, Agy, Omp, Copilot, WorkBuddy, Codebuddy, ZCode, Qoder, StepCode,
}

pub struct AppSpecMeta {
    pub id: &'static str,
    pub additive: bool,
    pub local_proxy: bool,
    pub route_mode: bool,
    pub stack: bool,
    pub desktop_app: bool,
    pub restart_to_apply: bool,
}

impl AppType {
    pub const ALL: [AppType; 20];
    pub const fn spec(&self) -> AppSpecMeta;
    pub fn as_str(&self) -> &'static str;
    pub fn display_name(&self) -> &'static str;
    pub fn iter_all() -> impl Iterator<Item = AppType>;
    pub fn from_str(s: &str) -> Result<AppType, SchemaError>;
}
```

20 个变体 → ID → 展示名（别名表含 `claude-desktop` 簇、`grokbuild`/`grok`、`copilot` 簇、`omp`/`oh-my-pi`、`agy`/`antigravity`、`workbuddy` 簇、`codebuddy` 簇、`z-code`/`zcode`、`qodercli`/`qoder`、`step-code`/`stepcode`）：

| 变体 | ID | 展示名 |
|:--|:--|:--|
| Claude | `claude` | Claude Code |
| ClaudeDesktop | `claude-desktop` | Claude Desktop |
| Codex | `codex` | Codex |
| Gemini | `gemini` | Gemini CLI |
| GrokBuild | `grokbuild` | Grok Build |
| OpenCode | `opencode` | OpenCode |
| OpenClaw | `openclaw` | OpenClaw |
| Hermes | `hermes` | Hermes |
| Pi | `pi` | Pi |
| Mcode | `mcode` | MiniMax Code |
| Kimi | `kimi` | Kimi Code |
| Dsh | `dsh` | DeepSeek Harness |
| Agy | `agy` | Antigravity |
| Omp | `omp` | Oh My Pi |
| Copilot | `copilot` | Copilot CLI |
| WorkBuddy | `workbuddy` | WorkBuddy |
| Codebuddy | `codebuddy` | CodeBuddy CLI |
| ZCode | `zcode` | ZCode |
| Qoder | `qoder` | Qoder CLI |
| StepCode | `stepcode` | Step Code |

### 2.3 `field_spec`

```rust
pub enum FieldKind {
    String, Url, Secret, Integer, Float, Boolean, Enum,
    HeaderMap, ModelList, EnvMap, JsonConfig,
}

pub struct FieldCondition {
    pub depends_on: String,
    pub equals: Option<Value>,
    pub not_empty: bool,
    pub empty: bool,
}

pub struct FieldValidation {
    pub url: bool,
    pub no_control_chars: bool,
    pub header_name: bool,
    pub header_value: bool,
    pub min_length: Option<usize>,
    pub max_length: Option<usize>,
    pub max_items: Option<usize>,
}

pub struct FieldSpec {
    pub key: String,
    pub label: String,
    pub kind: FieldKind,
    pub required: bool,
    pub secret: bool,
    pub default_value: Option<Value>,
    pub placeholder: Option<String>,
    pub description: Option<String>,
    pub choices: Option<Vec<String>>,
    pub min: Option<Value>,
    pub max: Option<Value>,
    pub condition: Option<FieldCondition>,
    pub validation: FieldValidation,
    pub group: Option<String>,
}

impl FieldSpec {
    pub fn new(key: impl Into<String>, label: impl Into<String>, kind: FieldKind) -> Self;
    pub fn required(self, required: bool) -> Self;
    pub fn secret(self, secret: bool) -> Self;
    pub fn group(self, group: impl Into<String>) -> Self;
    pub fn condition(self, condition: FieldCondition) -> Self;
    pub fn validation(self, validation: FieldValidation) -> Self;
    pub fn choices(self, choices: Vec<String>) -> Self;
    pub fn default_value(self, value: Value) -> Self;
}

pub struct ProviderSchema {
    pub app_type: String,
    pub display_name: String,
    pub spec: Option<AppSpecMeta>,
    pub fields: Vec<FieldSpec>,
    pub notes: Option<String>,
}
impl ProviderSchema {
    pub fn field_index(&self) -> BTreeMap<&str, &FieldSpec>;
    pub fn secret_fields(&self) -> Vec<&FieldSpec>;
}
```

共享字段预设（`pub fn`，键名对齐上游配置 JSON，camelCase）：

| 预设构造器 | 字段键 | 类型 / 候选 |
|:--|:--|:--|
| `name_field()` | `name` | String |
| `website_url_field()` | `websiteUrl` | Url |
| `notes_field()` | `notes` | String |
| `base_url_field(required: bool)` | `baseUrl` | Url |
| `api_key_field()` | `apiKey` | Secret |
| `access_token_field()` | `accessToken` | Secret |
| `access_key_id_field()` | `accessKeyId` | String |
| `secret_access_key_field()` | `secretAccessKey` | Secret |
| `request_headers_field()` | `requestHeaders` | HeaderMap（≤64 条） |
| `models_field()` | `models` | ModelList（≤512 条） |
| `custom_user_agent_field()` | `customUserAgent` | String（无控制字符） |
| `upstream_stream_mode_field()` | `upstreamStreamMode` | Enum：`auto` / `stream` / `nonStream`（默认 `auto`） |
| `reasoning_effort_field()` | `reasoningEffort` | Enum：`auto` / `passthrough` / `off`（默认 `auto`） |
| `env_vars_field()` | `envVars` | EnvMap（≤128 条） |
| `team_organization_id_field()` | `teamOrganizationId` | String |
| `team_project_id_field()` | `teamProjectId` | String |
| `coding_plan_provider_field()` | `codingPlanProvider` | String |
| `user_id_field()` | `userId` | String |
| `default_model_field()` | `defaultModel` | String |
| `account_id_field()` | `accountId` | String |

应用专属字段（注册表内部构建，键名）：Kimi `providerType`(`openai`/`kimi`)、`apiKeyEnv`（条件：`apiKey` 为空时显示）、`defaultModel`；OpenClaw `providerApi`；ZCode `apiType`(`anthropic`/`paas`)；Copilot `model`、`reasoningEffort`（`none`/`minimal`/`low`/`medium`/`high`/`xhigh`/`max`）；Codebuddy `accountId`/`accessToken`/`model`。

### 2.4 `validation`

```rust
pub struct FieldIssue { pub field: String, pub message: String }

pub fn has_control_chars(s: &str) -> bool;
pub fn is_valid_url(s: &str) -> bool;
pub fn is_valid_header_name(name: &str) -> bool;
pub fn condition_matches(condition: &FieldCondition, values: &Value) -> bool;
pub fn validate_field(spec: &FieldSpec, value: Option<&Value>) -> Vec<String>;
pub fn validate_provider_schema(schema: &ProviderSchema, values: &Value) -> Vec<FieldIssue>;
pub fn redact_secret(value: &Value) -> Value;          // 递归脱敏
pub fn secret_default_is_safe(spec: &FieldSpec) -> bool;
pub fn schema_secret_defaults_safe(schema: &ProviderSchema) -> bool;
```

### 2.5 `registry`

```rust
pub fn build_schema(app: AppType) -> ProviderSchema;
pub fn all_schemas() -> Vec<ProviderSchema>;
pub fn schema_for(app: AppType) -> ProviderSchema;
pub fn schema_for_str(s: &str) -> Result<ProviderSchema, SchemaError>;
pub fn describe(app: AppType) -> Result<Value, SchemaError>;
pub fn describe_all() -> Value;
pub fn registry_self_check() -> Result<(), SchemaError>;
```

### 2.6 `paged_fetch`

```rust
pub struct PageRequest { pub page: u32, pub cursor: Option<String>, pub page_size: u32 }

pub struct PageResult {
    pub records: Vec<Value>,
    pub next_cursor: Option<String>,        // Anthropic 式 last_id / after_id
    pub next_page_token: Option<String>,    // Google 式 next_page_token / nextPageToken
    pub has_more: bool,
    pub total: Option<u64>,
}

pub trait PageSource {
    fn fetch_page(&self, req: &PageRequest) -> Result<PageResult, FetchError>;
}

pub enum FetchError {
    Transient { status: u16, message: String },
    Permanent { message: String },
    CursorLoop { cursor: String },
    GuardLimit { message: String },
    DataSource { message: String },
}
impl FetchError { pub fn redacted_message(&self) -> String; }

pub struct PagerConfig {
    pub max_pages: usize,          // 默认 20（对齐上游 MAX_EXTRA_PAGES）
    pub max_items: usize,          // 默认 10_000（防 OOM）
    pub page_size: u32,            // 默认 20
    pub retry_attempts: u32,       // 默认 2（不含首次）
    pub retry_on_status: Vec<u16>, // 默认 [429, 500, 502, 503, 504]
}

pub enum StopReason {
    LastPage, Exhausted, MaxPages, MaxItems, EmptyPage,
    CursorLoop, TransientExhausted, PermanentError,
}

pub struct FetchOutcome {
    pub records: Vec<Value>,          // 去重后记录
    pub pages_fetched: usize,
    pub stopped: StopReason,
    pub last_cursor: Option<String>,  // 中断续传游标
    pub incomplete: bool,
    pub error: Option<String>,        // 脱敏后错误摘要
}

pub struct Pager<S: PageSource> {
    pub fn new(source: S, config: PagerConfig) -> Self;
    pub fn fetch_all(&self) -> Result<FetchOutcome, FetchError>;
}

// 解析辅助（纯函数，接真实 HTTP 链路时复用）
pub fn record_id(v: &Value) -> Option<String>;            // id > slug > name；去 `models/` 前缀
pub fn extract_model_records(v: &Value) -> Vec<Value>;   // 顶层数组 / `data` / `models`
pub fn extract_cursor(v: &Value) -> (Option<String>, Option<String>, bool);
                                                          // (token, last_id, has_more)

// 内置数据源
pub struct InMemorySource {
    pub fn new(records: Vec<Value>, page_size: usize) -> Self;
    pub fn ignoring_cursor(records: Vec<Value>, page_size: usize) -> Self;
}
pub struct FlakySource<S> {
    pub fn new(inner: S, fail_times: usize, status: u16) -> Self;
}
pub struct SqliteTableSource {
    pub fn in_memory(rows: &[(String, Value)], id_column: &str,
                     payload_column: Option<&str>, page_size: u32) -> Result<Self, SchemaError>;
}
```

## 3. 测试结果

### 3.1 命令（全部走全局互斥脚本，禁止裸 cargo）

**独立 harness（`target/agent-coord/verify-g2`）：**

```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs "test --offline -- --test-threads=2" `
  -LockTimeoutSec 1800 -MinFreeMemMB 1100 `
  -WorkDir "D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\verify-g2"
```

**正式 core 过滤测试（主仓工作目录）：**

```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs "test --offline -p buddy-switch-core --lib fusion_provider_schema -- --test-threads=2" `
  -LockTimeoutSec 1800 -MinFreeMemMB 1100 `
  -WorkDir "D:\_03_WorkBuddy\workbuddy-switch"
```

### 3.2 通过数 / exit code / 日志绝对路径

| 运行 | 结果 | exit code | out 日志 | err 日志 |
|:--|:--|:--|:--|:--|
| 独立 harness | **74 passed; 0 failed**（0 ignored / 0 measured / 0 filtered out） | `0` | `D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-31064-20261230-023751-834.out.log` | `D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-31064-20261230-023751-834.err.log` |
| 正式 core `--lib` 过滤 | **74 passed; 0 failed**（4072 个其他测试被过滤） | `0` | `D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-40664-20261230-024033-170.out.log` | `D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-40664-20261230-024033-170.err.log` |

### 3.3 测试分布（harness，合计 74）

| 子模块 | 数量 | 覆盖要点 |
|:--|:--|:--|
| `app_type` | 8 | 20 个变体计数、ID 往返解析、展示名唯一、未知标识报错、别名簇（claude-desktop / grokbuild / copilot / omp） |
| `validation` | 20 | URL 合法/非法、头名 token 字符集、控制字符、枚举候选、整数范围、HeaderMap 条目、ModelList 空条目、EnvMap 控制字符、必填缺失/空串、条件隐藏跳过、条件空值可见、secret 递归脱敏 |
| `registry` | 29 | 20 个 Schema 逐一构建/序列化/枚举候选/secret 默认值安全、全量 20 份、别名解析、自检通过、描述 JSON 对象 |
| `paged_fetch` | 17 | 内存源 3 页以上无重复 ID、末页不满页、重叠 ID 去重、死循环游标陷阱、最大页数/条数护栏、空首页、429 重试成功、500 重试成功、瞬时耗尽保留部分记录、永久错误保留部分记录、SQLite 内存库端到端分页对拍、记录 ID 优先级与前缀剥离、三种响应形态解析、游标字段（token/camel/last_id/has_more）提取、错误文本不泄露 token、游标逐页推进 |

### 3.4 质量红线核验

- 自有文件 **0 warning**：harness err 日志无任何 `warning`/`error` 行；正式 core err 日志中 `fusion_provider_schema` 引用计数为 0。
- 正式 core 日志仅剩两类**非本模块**告警：`usage_stats_peak.rs:153` 既有 dead_code 提示、openssl 静态库 `ossl_static.pdb` LNK4099 链接器 PDB 告警。
- 无 `todo!()` / `unimplemented!()` / `unreachable!()`；`unwrap`/`expect` 仅出现在 `#[cfg(test)]` 内。
- 未引入 `regex`；未使用 `chrono`（时间无涉）；未新增任何 Cargo 依赖（实际仅用 `serde` / `serde_json` / `rusqlite` / std）。

## 4. CC / MG 逐条对账

### 4.1 CC-PRV-11（模型列表抓取：多候选路径、多形态解析、分页循环、去重、防死循环、护栏、脱敏）

| 子项 | 状态 | 落地位置 / 测试 |
|:--|:--|:--|
| 多形态响应解析（顶层数组 / `data` / `models`） | ✅ | `extract_model_records`；`extract_model_records_supports_shapes` |
| 记录 ID 提取（`id` > `slug` > `name`，去 `models/` 前缀） | ✅ | `record_id`；`record_id_extraction_precedence_and_prefix` |
| 分页游标推进（`page` / `cursor` / `page_size`；`next_cursor` / `next_page_token`） | ✅ | `PageRequest` / `PageResult`；`in_memory_cursor_advances_past_first_page` |
| 多形态游标提取（`next_page_token` / `nextPageToken` / `last_id` + `has_more`） | ✅ | `extract_cursor`；`extract_cursor_supports_token_and_last_id` |
| 完整分页循环（3 页以上返回完整模型集） | ✅ | `in_memory_pulls_three_pages_without_duplicate_ids`、`sqlite_table_e2e_pagination_no_duplicates` |
| 去重（重叠 / 重复 ID 不重复入列） | ✅ | seen-id 集合；`deduplicates_overlapping_ids` |
| 防死循环（游标 / 令牌重复立即中止并记录） | ✅ | seen-cursors 集合 + 停滞判定；`cursor_loop_trap_stops_and_marks_incomplete` |
| 最大页数 / 最大条数护栏 | ✅ | `max_pages` / `max_items`；`max_pages_guard_triggers`、`max_items_guard_triggers` |
| 中断可续传（已拉条数 + 失败游标 + 终止原因） | ✅ | `FetchOutcome`（`records` / `pages_fetched` / `last_cursor` / `incomplete` / `error`） |
| 可重试错误（429 / 5xx）重试预算与耗尽保留部分记录 | ✅ | `fetch_with_retry`；`flaky_source_retries_then_succeeds`（429）、`flaky_source_500_retries_then_succeeds`（500）、`transient_exhausted_keeps_partial_records` |
| 不可重试错误保留已拉部分 | ✅ | `permanent_error_keeps_partial_records` |
| 错误脱敏（URL / 参数中的 token / key 不落错误文本；游标只记长度） | ✅ | `FetchError::redacted_message`；`error_messages_do_not_leak_token` |

### 4.2 MG-04-01（三类上游与统一 Provider 模型）

| 子项 | 状态 | 说明 |
|:--|:--|:--|
| Key 型 provider（endpoint + 多 API Key）Schema 建模 | ✅ | 全部 20 个 Schema 以 `baseUrl` + `apiKey`（Secret）为核心字段矩阵 |
| 订阅账号（OAuth 登录态）字段占位 | 🟡 | 以 `accessToken` / `accountId` / `userId` 字段表达；未接 `auth_center` OAuth 适配器与本地账号库读取链路 |
| OpenCode / JS 插件账号（`plugin.Fetch` 走 Bun 宿主） | ❌ 未建模 | 无插件宿主 Fetch 链路，属独立账号体系，不在本 COMP 后端 Schema 范围 |
| 预设地区 / 套餐变体（`regionAliases`、`movedEndpoints` 地址迁移表） | ❌ 未纳入 | 属 provider 预设库范畴（`providers_presets.rs`），本 Schema 只描述字段规格，不承载预设地址表 |

## 5. 未完成 / 未接线边界

1. **前端 / 路由未挂载**：无表单页面、无 HTTP 路由、无 Tauri command；Schema JSON 目前只能由宿主进程内调用。
2. **无真实 HTTP 分页源**：`PageSource` 仅有 `InMemorySource` / `FlakySource` / `SqliteTableSource`；`extract_model_records` / `extract_cursor` 为纯解析辅助，尚未接 reqwest 拉取链路。
3. **字段矩阵为代表性预设**：未逐字段复刻上游 15 个前端专属大表单的全部文案、分组与细粒度校验；Pi 大表单、Copilot 登录态等以占位字段表达。
4. **插件型账号、OAuth 账号库、预设地址迁移表**：未纳入（见 4.2）。

## 6. 宿主 / Gateway 推荐接线点

1. **表单初始化**：前端或 Tauri 命令调 `describe_all()`，返回 20 份 `ProviderSchema` JSON；按 `group`（基础信息 / 凭据 / 路由 / 模型 / 高级）分组渲染。
2. **取值校验**：提交前调 `validate_provider_schema(&schema, &values)`，返回 `Vec<FieldIssue>` 逐条回显；条件显隐 / 条件必填用 `condition_matches(&condition, &values)` 判定。
3. **secret 回显**：展示前走 `redact_secret(&value)`；`schema_secret_defaults_safe` 保证 secret 字段默认值不含真实密钥，`secret_fields()` 可枚举需掩码的字段。
4. **模型列表拉取**：新增一个实现 `PageSource` 的 reqwest 数据源（候选路径 `/v1/models`、`/models`）；响应体先用 `extract_model_records` / `extract_cursor` 解析，再交给 `Pager` 完成游标循环、去重、护栏、重试与脱敏；`FetchOutcome.records` 作为 ModelList 候选。
5. **错误映射**：`SchemaError` / `FetchError` 转成对外错误形状；落日志统一用 `redacted_message()`，不要把原始 URL / 凭据写进错误文本。
