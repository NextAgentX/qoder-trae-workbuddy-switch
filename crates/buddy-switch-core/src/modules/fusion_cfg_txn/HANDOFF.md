# H4 交接单 · COMP-03 配置落盘事务 + COMP-09 真实分页拉取 + COMP-14 代理契约收口

> 轨道：Wave 4 · H4（`fusion_cfg_txn`）。独占目录：`crates/buddy-switch-core/src/modules/fusion_cfg_txn/`
> 只读复用：`fusion_cli_dialects`（G1）、`fusion_cfg_env`（B）、`fusion_provider_schema`（G2）、`fusion_proxy_hardening`（G4），未修改其中任何文件。
> 上游基准（只读）：cc-switch `c4c6674d`、Magpie `1161d7fa`。

## 1. 文件清单

| 文件 | 职责 |
|:--|:--|
| `mod.rs` | 子模块声明、公开 API 再导出 |
| `apply_txn.rs` | 多文件两阶段落盘事务：预检快照 → 提交 → 逆序回滚；干跑预览入口 |
| `golden_13.rs` | 13 条 CC-CLI 样例 provider、Codex 模型目录条目（推理档位元数据）构造器 |
| `http_pager.rs` | async 真实 HTTP 分页拉取内核：SSRF 逐跳校验、认证头、退避重试、护栏、跨页去重、游标死循环 |
| `proxy_contracts.rs` | 策略名/参数归一化、服务生命周期 FSM、聚合模型 id 前缀合并、回环管理端口守卫 |

测试 harness（独立 `#[path]`，不计入 core 源码）：`target/agent-coord/verify-h4/`
（`Cargo.toml` / `Cargo.lock` / `.cargo/config.toml` / `src/lib.rs`）。

## 2. 公开 API 签名（从源码复制）

### 2.1 落盘事务（`apply_txn.rs`）

```rust
pub struct TxnError {
    pub code: &'static str,
    pub message: String,
    pub rolled_back: usize,
    pub rollback_all_ok: bool,
}
pub struct TxnFilePlan {
    pub relative_path: String,
    pub role: &'static str,
    pub action: &'static str,
    pub old_len: usize,
    pub new_len: usize,
    pub skipped: bool,
}
pub struct TxnReport {
    pub files: Vec<TxnFilePlan>,
    pub skipped: usize,
    pub created: usize,
    pub updated: usize,
    pub bytes_written: u64,
}

pub fn apply_fragments_transaction(
    root_dir: &Path,
    fragments: Vec<FileFragment>,
    dry_run: bool,
    fail_inject_path: Option<&Path>,
) -> Result<TxnReport, TxnError>;

pub fn apply_config_preview(
    client_id: Option<String>,
    provider_json: Option<String>,
    _sandbox_relative: Option<String>,
) -> Result<Value, String>;
```

### 2.2 样例与 Codex 目录（`golden_13.rs`）

```rust
pub const CODEX_REASONING_LEVELS: [(&str, &str); 8];
pub fn all_h4_clients() -> &'static [&'static str];
pub fn h4_sample_provider(client_id: &str) -> WireProvider;
pub fn build_codex_catalog_entry(
    model_id: &str,
    display_name: &str,
    context_window: u64,
    default_reasoning: Option<&str>,
) -> Value;
```

### 2.3 分页拉取（`http_pager.rs`）

```rust
pub struct PageAuth { pub header_name: Option<String>, pub token: String }
impl PageAuth {
    pub fn bearer(token: impl Into<String>) -> Self;
    pub fn api_key(header_name: impl Into<String>, token: impl Into<String>) -> Self;
}

pub struct PageFetchPolicy {
    pub max_pages: usize,
    pub max_items: usize,
    pub retry_attempts: u32,
    pub retry_on_status: Vec<u16>,
    pub max_page_bytes: usize,
    pub max_redirects: u32,
    pub backoff_base_ms: u64,
    pub guard: GuardPolicy,
}

pub struct PageFetchReport {
    pub models: Vec<Value>,
    pub unique_ids: Vec<String>,
    pub pages_fetched: usize,
    pub total_raw_items: usize,
    pub duplicates_removed: usize,
    pub stop_reason: String,
}

pub enum PageFetchError {
    Ssrf(String),
    Permanent { status: u16, message: String },
    TransientExhausted { status: u16, message: String },
    TooLarge(String),
    BadResponse(String),
    Network(String),
}

pub async fn fetch_models_paged(
    client: &Client,
    start_url: &str,
    auth: Option<&PageAuth>,
    policy: &PageFetchPolicy,
    resolver: Option<&dyn DnsResolver>,
) -> Result<PageFetchReport, PageFetchError>;
```

### 2.4 代理契约（`proxy_contracts.rs`）

```rust
pub fn map_proxy_strategy_name(input: &str) -> Option<&'static str>;
pub fn normalize_strategy_params(params: &Value) -> Value;

pub enum ServeState { Stopped, Starting, Running, Reloading, Stopping, Failed }
pub enum ServeEvent {
    Start, Started, Reload, ReloadSucceeded, ReloadFailed, Stop, Stopped, StartFailed(String),
}
pub struct ServeFsmError { pub code: &'static str, pub message: String }
pub struct ServeLifecycleFsm { /* 见源码 */ }
impl ServeLifecycleFsm {
    pub fn new() -> Self;
    pub fn state(&self) -> ServeState;
    pub fn active_config_revision(&self) -> u64;
    pub fn last_error(&self) -> Option<&str>;
    pub fn apply(&mut self, event: ServeEvent) -> Result<(), ServeFsmError>;
}

pub struct AggMember {
    pub member_id: String,
    pub enabled: bool,
    pub models: Vec<Value>,
}
pub struct AggregateReport {
    pub models: Vec<Value>,
    pub member_prefixes: BTreeMap<String, String>,
    pub conflicts: usize,
    pub disabled_skipped: usize,
}
pub fn merge_aggregate_models(
    members: &[AggMember],
    default_member: Option<&str>,
    agy_separator: bool,
) -> AggregateReport;

pub fn is_management_loopback_target(
    target_host: &str,
    target_port: u16,
    mgmt_ports: &[u16],
    caller_authenticated: bool,
) -> bool;

pub fn merge_aggregate_models_json(
    members_json: Option<String>,
    opts_json: Option<String>,
) -> Result<Value, String>;
```

## 3. 推荐给 MainAgent 跨层包装的两个纯函数

1. **配置写入预览**（Tauri command / server `/api` 干跑展示用，不落盘、不读既有文件）：

```rust
pub fn apply_config_preview(
    client_id: Option<String>,
    provider_json: Option<String>,
    _sandbox_relative: Option<String>,
) -> Result<Value, String>;
// 返回: { clientId, targets: [{ path, role, action, bytesLen, skipped }], targetCount, skippedCount }
```

2. **聚合模型合并**（聚合网关配置收口用，纯函数，无 IO）：

```rust
pub fn merge_aggregate_models_json(
    members_json: Option<String>,
    opts_json: Option<String>,
) -> Result<Value, String>;
// members_json: [{ "member_id"|"id", "enabled", "models" }]
// opts_json:    { "default_member": str, "agy_separator": bool }
// 返回: { models, memberPrefixes, conflicts, disabledSkipped }
```

## 4. 测试命令与结果

### 4.1 独立 harness（`target/agent-coord/verify-h4`）

```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs 'test --offline -p wbs_verify_h4 -- --test-threads=2' `
  -LockTimeoutSec 2400 -MinFreeMemMB 1100 `
  -WorkDir 'D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\verify-h4'
```

- 结果：**270 passed / 0 failed / 0 ignored**，exit code **0**。其中本轨道自有测试 **22** 个
  （apply_txn 9 / golden_13 2 / http_pager 4 / proxy_contracts 7）；其余 248 个为只读复用兄弟模块既有测试。
- 日志（绝对路径）：
  - 输出：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-60404-20261230-091502-308.out.log`
  - 其中核实到：`test result: ok. 270 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.24s`

### 4.2 正式 core 过滤单测（`--lib fusion_cfg_txn`）

```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs 'test --offline -p buddy-switch-core --lib fusion_cfg_txn -- --test-threads=2' `
  -LockTimeoutSec 2400 -MinFreeMemMB 1100
```

- 结果：**22 passed / 0 failed**，exit code **0**（4322 个其他模块测试被过滤）。
- 日志：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-21500-20261230-091659-129.out.log`
  - 核实到：`test result: ok. 22 passed; 0 failed; 0 ignored; 0 measured; 4322 filtered out; finished in 0.08s`

### 4.3 正式 core 非 test lib 检查

```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs 'check --offline -p buddy-switch-core --lib' -LockTimeoutSec 1200 -MinFreeMemMB 1100
```

- 结果：exit **0**；本轨道目录 **0 error / 0 warning**。
- 日志：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-39220-20261230-091837-510.out.log`
  - 既有 2 条 `dead_code` 警告位于 `usage_stats_pricing.rs` / `usage_stats_peak.rs`，非本轨道文件，未改动。

## 5. CC / MG / COMP 编号完成度对账

| 编号 | 事项 | 本层完成项 | 未完成 / 边界（不在本轨道） |
|:--|:--|:--|:--|
| CC-CLI-01/03/04/09/10/11/12/13/14/15/17/18/19（13 条） | 客户端方言落盘 | 13 个客户端样例均可投影出 ≥1 个可写片段；事务执行器对 JSON/YAML/TOML/Env 片段做预检、合并、原子写；块外键保留、既有用户配置不被覆盖、损坏原文件 fail-closed、失败逆序回滚 | 各方言专属字段映射/目录解析/条目校验属 G1；官方账号快照、Stack 模型卡、OAuth 导入、IDE 同步由启动/认证/IDE 适配层承接 |
| COMP-09 模型列表分页拉取 | 真实 HTTP 分页 | `fetch_models_paged`：`data[]/models[]/顶层数组` 三形态记录提取；游标 `next_page_token/last_id` 解析；跨页按记录 id 去重；429/5xx 指数退避；页数/条数/单页体积护栏；游标死循环检测；SSRF 守卫逐跳校验；错误脱敏不回显 token/凭据 URL | 未接真实上游账号；测试用本机临时 TcpListener 模拟。系统 DNS resolver 由宿主注入（`None` 时非字面量主机 fail-closed） |
| CC-PRX-01 | 代理服务生命周期 | `ServeLifecycleFsm`：Stopped/Starting/Running/Reloading/Stopping/Failed 白名单转移；非法转移不改状态；`ReloadSucceeded` 递增激活配置版本，`ReloadFailed` 版本不变；启动失败记录脱敏原因 | FSM 纯内存，不做进程/监听生命周期持久化；真正的监听启停、端口绑定属宿主网关层 |
| CC-PRX-10 | 聚合模型 id 前缀 | 默认成员模型保留无前缀 id；其他启用成员编码 `ccs-<member>/<model>`（`agy_separator=true` 时 `ccs-<member>--<model>`）；禁用成员跳过；前缀 id 冲突保留首条并计数；记录保留 `upstream_id`/`member` | Claude Desktop `claude-fable-ccs-<6 位数字>` 桌面端命名规则不在本层；聚合网关实际选号/分发属网关层 |
| CC-PRX-14 | 策略命名/参数映射 | `map_proxy_strategy_name` 归一化 order/rotate/usage/pace/weight/fast/cheap/drain/pace_drain 及别名；`normalize_strategy_params` 保留 weight（1..=100 夹取）/pace，丢弃未知参数 | 未知策略名返回 `None`，由调用方按默认 `order` 兜底；具体选号算法在网关 `routing.rs` |
| CC-PRX-29 | 本机管理端口回环守卫 | `is_management_loopback_target`：已鉴权放行；非回环放行；回环但非管理端口放行；未鉴权回环 + 管理端口拒绝；识别 localhost/127.x/::1/::ffff:127.0.0.1 | 管理端口清单由宿主传入；未做 DNS rebinding 二次钉住（复用 G4 `validate_target` 既有判定） |
| MG-10-01 | 客户端覆盖矩阵/能力规格表 | 不在 H4 范围 | 归 G1 / 矩阵对齐轨道 |

## 6. 明确边界（未接线 / 未完成）

1. **CLI / Tauri command / server `/api` / TS wrapper / demo 全部未挂载**：本模块只提供纯函数、事务内核与 async 拉取内核；跨层包装由主 Agent 在 core API 交付后统一接线。
2. **`fetch_models_paged` 调用约束**：调用方需用 `reqwest::Client::builder().redirect(Policy::none())` 构造客户端，重定向由本层逐跳手动跟随并校验；core 的 `tokio` 无 multi-thread runtime，外层用 `tokio::runtime::Builder::new_current_thread()` 阻塞包裹。
3. **Codex 目录补齐为部分完成**：`build_codex_catalog_entry` 只补齐模型 id / 名称 / 上下文窗口 / 推理档位元数据；上游模板匹配、模态裁剪、基础指令覆盖、官方供应商模板镜像未移植。
4. 本模块未引入 `regex`；未改任何 `Cargo.toml` / `Cargo.lock` / `lib.rs` / `src-tauri/` / server / gateway / 前端 / docs / scripts / 其他 `fusion_*` 目录。
5. 测试全部使用 `tempfile::tempdir()` 沙箱目录与 `127.0.0.1` 临时端口，未写真实用户家目录；错误消息不回显密钥原文。
6. 自有目录无 `todo!()` / `unimplemented!()` / `unreachable!()` / 空 `Ok(())` 假桩 / `assert!(true)` 假测试。

## 7. 校验记录

- 自有 4 个 `.rs` 子文件均在 `mod.rs` 声明并完整写盘，非 test lib 0 warning。
- 边界覆盖：干跑不落盘、新建写入、既有块外键保留、损坏原文件 fail-closed、注入失败逆序回滚、只读片段跳过、YAML 块合并保留、TOML 他表保留、两页拉取去重、SSRF 拒绝、403 不可重试、超大响应拒绝、策略别名表、参数归一化、FSM 正向/非法转移、聚合前缀/禁用/冲突/AGY 分隔、回环管理端口矩阵。
