# HANDOFF — Wave 4 轨道 H5：`fusion_security_closeout`

> 上游基准：Magpie 固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`；cc-switch `c4c6674d53fcbe511d9880bd089f2ee062ab169a`（本轨道无 cc-switch 直接移植面）。
> 状态：core 层纯逻辑与单测全部交付；**Tauri 命令 / server `/api` / TS wrapper / demo 均未接线**（按纪律由 MainAgent 统一挂载）。

## 1. 文件清单与行数（独占目录）

根目录：`crates/buddy-switch-core/src/modules/fusion_security_closeout/`

| 行数 | 文件 | 职责 |
|---:|---|---|
| 21 | `mod.rs` | 子模块声明 + 两个跨层入口 re-export |
| 574 | `json_schema_safety.rs` | JSON Schema `$ref` 循环防护、有界解析/展开、实例有界校验 |
| 184 | `yaml_merge.rs` | YAML 合并键 `<<` / 锚点别名有界展开 |
| 102 | `toast_router.rs` | toast 动作载荷路由与激活幂等状态机 |
| 344 | `standins.rs` | HEIF 预检 / 转码 trait / ownAsk 头剥离与非重入槽 / 搜索替身编排 |
| 165 | `audit_records_check.rs` | 5 份 fork 审计 JSON 自洽性校验（含反向测试名 grep） |
| 332 | `json_schema_safety/tests.rs` | Schema 安全与内存/栈安全测试 |
| 105 | `yaml_merge/tests.rs` | YAML 合并展开测试 |
| 70 | `toast_router/tests.rs` | toast 路由状态机测试 |
| 176 | `standins/tests.rs` | HEIF / ownAsk / 搜索替身测试 |
| 422 | `scripts/audit_third_party_forks.py` | 可复现 fork 审计生成/校验脚本（`--check` 无漂移） |
| 64/52/54/41/41 | `audit_records/fork_01..05_*.json` | 5 份 fork-delta 审计记录 |
| 92 | `audit_records/summary.json` | 汇总统计（5 fork / 14 条目 / 3 tested / 11 not-triggered） |

harness：`target/agent-coord/verify-h5/`（package `wbs_verify_h5`，独立 `[workspace]`，`#[path]` 引用上面真实源码）。

## 2. 精确公开 API 签名（从源码复制）

### 2.1 `json_schema_safety.rs`

```rust
pub enum SchemaSafetyError {
    CycleDetected { pointer: String },
    MaxDepthExceeded { limit: usize },
    NodeBudgetExceeded { budget: usize },
    BadPointer { pointer: String },
    IoOrRefusedExternal { reference: String },
    ValidationFailed { instance_path: String, rule: String },
}
// 实现 Display 与 std::error::Error

pub struct SchemaSafetyPolicy {
    pub max_ref_chain_depth: usize,   // 默认 32
    pub max_recursive_depth: usize,   // 默认 64（Rust 调用栈硬上限）
    pub max_node_steps: usize,        // 默认 20_000
    pub max_output_nodes: usize,      // 默认 4_096
    pub max_validation_steps: usize,  // 默认 50_000
}

pub struct SchemaSafetyReport {
    pub has_ref_cycle: bool,
    pub cycle_pointers: Vec<String>,
    pub max_ref_depth: usize,
    pub estimated_expanded_nodes: usize,
    pub safe: bool,
    pub error: Option<String>,
}

pub fn resolve_pointer<'a>(
    root: &'a Value,
    pointer: &str,
) -> Result<Option<&'a Value>, SchemaSafetyError>;

pub fn check_schema_safety_raw(
    schema: &Value,
    policy: SchemaSafetyPolicy,
) -> Result<SchemaSafetyReport, SchemaSafetyError>;

pub fn resolve_schema_bounded(
    schema: &Value,
    policy: SchemaSafetyPolicy,
) -> Result<Value, SchemaSafetyError>;

pub fn validate_instance_bounded(
    schema: &Value,
    instance: &Value,
    policy: SchemaSafetyPolicy,
) -> Result<(), SchemaSafetyError>;
```

### 2.2 `yaml_merge.rs`

```rust
pub enum YamlSafetyError {
    ParseError(String),
    MaxDepthExceeded { limit: usize },
    BudgetExceeded { keys: usize },
    BadMerge(String),
}

pub struct YamlMergePolicy {
    pub max_merge_depth: usize,    // 默认 16
    pub max_result_keys: usize,   // 默认 10_000
}

pub fn expand_yaml_merges_bounded(input: &str) -> Result<Value, YamlSafetyError>;
pub fn yaml_value_to_json(v: &Value) -> Result<serde_json::Value, String>;
```

### 2.3 `toast_router.rs`

```rust
pub struct ToastButton { pub id: String, pub label: String }
pub struct ToastActivation { pub action_id: String, pub label: String }

pub enum ToastOutcome {
    Activated { action_id: String },
    DefaultActivated,
    Dismissed,
    IgnoredExpired,
    AlreadyConsumed,
}

pub struct ToastNotification {
    pub id: String,
    pub buttons: Vec<ToastButton>,
    pub default_action: Option<String>,
    pub expires_at: Option<i64>,
    // consumed 字段私有
}
impl ToastNotification {
    pub fn new(id: String, buttons: Vec<ToastButton>, default_action: Option<String>, expires_at: Option<i64>) -> Self;
    pub fn is_consumed(&self) -> bool;
    pub fn resolve(&mut self, activation: &ToastActivation, now: i64) -> ToastOutcome;
}
```

### 2.4 `standins.rs`

```rust
pub const HEIF_BRANDS: [&str; 10]; // heic, heix, heim, heis, hevc, hevx, hevm, hevs, mif1, msf1

pub struct HeifProbe {
    pub is_heif: bool,
    pub major_brand: Option<String>,
    pub minor_version: u32,
    pub compatible_brands: Vec<String>,
}
pub fn is_heif_container(bytes: &[u8]) -> HeifProbe;

pub trait HeifTranscoder {
    fn transcode_heif_to_jpeg(&self, input: &[u8]) -> Result<Vec<u8>, String>;
}
pub struct UnavailableHeifTranscoder;

pub enum TranscodeOutcome {
    Passthrough,
    Transcoded { mime: String, data: Vec<u8> },
}
pub fn transcode_if_heif(bytes: &[u8], transcoder: &dyn HeifTranscoder) -> Result<TranscodeOutcome, String>;

pub const OWN_ASK_MARKER_HEADER: &str = "X-Magpie-Own-Ask";
pub const OWN_ASK_USER_AGENT: &str = "magpie-own-ask/1";
pub fn prepare_own_ask_headers(caller: &[(String, String)]) -> Vec<(String, String)>;

pub struct NonReentrantSlot { /* 私有字段 */ }
impl NonReentrantSlot {
    pub fn try_acquire(occupied: &Arc<AtomicUsize>, limit: usize, already_counted: bool) -> Option<Self>;
    pub fn acquired(&self) -> bool;
}

pub const WEB_SEARCH_TOOL: &str = "web_search";

pub struct SearchSource { pub title: String, pub url: String, pub snippet: String }
pub struct SearchStandInPlan { pub enabled: bool, pub injected_tools: Vec<Value>, pub rewritten_body: Value }

pub fn plan_search_stand_in(body: &Value, native_search_supported: bool) -> SearchStandInPlan;
pub fn extract_stand_in_queries(reply_body: &Value) -> Vec<String>;
pub fn format_search_context(sources: &[SearchSource]) -> String;
```

### 2.5 `audit_records_check.rs`

```rust
pub fn validate_audit_records() -> Result<(), String>;
```

## 3. 推荐给 MainAgent 跨层接线的 2 个入口纯函数

两个函数均为**纯内存、零 IO、零网络**，可直接挂 Tauri command / server `/api`；返回 `serde_json::Value` 可直接序列化，无需 `spawn_blocking`。

1. **Schema 安全检查**（`json_schema_safety_check`）
   ```rust
   pub fn schema_safety_check(schema_json: Option<String>) -> serde_json::Value
   ```
   - 入参：JSON Schema 字符串（≤ 2 MB；超限返回 `{"ok":false,"error":"schema too large"}`）。
   - 返回：`{ok, hasRefCycle, cyclePointers, maxRefDepth, estimatedExpandedNodes, safe, error}`。
   - 内部：有界安全分析（环检测 / 引用链深度 / 闭包规模），默认预算毫秒级返回，不展开炸弹、不联网。

2. **YAML 合并键展开预览**（`yaml_merge_expand_preview`）
   ```rust
   pub fn yaml_merge_expand_preview(yaml_text: Option<String>) -> serde_json::Value
   ```
   - 入参：YAML 字符串（≤ 512 KB）。
   - 返回：`{ok, expandedJson: serde_json::Value, error: Option<String>}`。
   - 内部：有界展开 `<<` 合并键与锚点别名后转 JSON；非字符串键字符串化，不 panic。

## 4. 测试与日志（均亲自打开 `.out.log` 核对）

### 4.1 独立 harness（`target/agent-coord/verify-h5/`）

命令：
```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs 'test --offline --lib' -LockTimeoutSec 2400 -MinFreeMemMB 1100 `
  -WorkDir 'D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\verify-h5'
```
- 日志：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-38400-20261230-093358-013.out.log`
- 已核实：`test result: ok. 52 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.17s`，wrapper 控制台记录 `cargo exited with code 0`，进程 exit code **0**。
- 非 test 库 `cargo check --offline`：自有文件 **0 warning**；测试构建自有文件 **0 warning**。

### 4.2 正式主仓 core 复核

命令：
```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs 'test --offline -p buddy-switch-core --lib fusion_security_closeout -- --test-threads=2' `
  -LockTimeoutSec 2400 -MinFreeMemMB 1100 -WorkDir 'D:\_03_WorkBuddy\workbuddy-switch'
```
- 日志：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-31280-20261230-093501-670.out.log`
- 已核实：`test result: ok. 52 passed; 0 failed; 0 ignored; 0 measured; 4297 filtered out; finished in 0.17s`，wrapper 控制台记录 `cargo exited with code 0`，进程 exit code **0**。
- 日志中 2 条 LNK4099 PDB warning 来自第三方 `libopenssl_sys` rlib（非本轨道代码）；本模块无自有 warning。

### 4.3 内存 / 栈安全实测（schema_safety_memory_delta_under_limit）

- Windows 裸 FFI `GetProcessMemoryInfo`（`psapi.dll`，`PROCESS_MEMORY_COUNTERS.WorkingSetSize`）。
- 样本：纯自引用 `{"$ref":"#"}`、双节点互引用、2,000 节点环图、5,000 点共享子树宽引用炸弹，各 ×100 轮。
- 实测（`--nocapture` 单次探针，日志 `cargo-39652-20261230-093904-600.out.log`）：基线 7.65 MiB → 11.28 MiB，**增量 3.63 MiB**（断言上限 64 MiB），单次耗时 13.52 ms（断言上限 5 s）。
- 20,000 节点环图由 64 帧递归深度硬上限结构化拦截（`MaxDepthExceeded`/`CycleDetected`），不栈溢出；serde_json 20,000 层字符串嵌套由其 recursion limit 128 拒绝。

## 5. fork-delta 审计对账（COMP-07 验收第 1 条）

审计脚本：`scripts/audit_third_party_forks.py`；`--check` 输出：
`[check] OK: 5 forks, 14 items, 3 tested / 11 not-triggered; all test names present.`

| Fork | 上游模块 | 官方 tag/commit | 类别 | disposition | 对拍测试 / 不触发理由 |
|---|---|---|---|---|---|
| yaml.v3 | gopkg.in/yaml.v3 | v3.0.1 | upstream_sync | explicitly_not_triggered | emitter 事件队列整文档内存策略，Rust core 用 serde_yaml/serde_json，不移植 Go emitter 队列 |
| yaml.v3 | gopkg.in/yaml.v3 | v3.0.1 | other | explicitly_not_triggered | encode.go/resolve.go 包级正则 sync.Once 懒编译，Go runtime init 细节；core 无 regex crate |
| yaml.v3 | gopkg.in/yaml.v3 | v3.0.1 | other | explicitly_not_triggered | 同上，resolve.go 浮点正则懒编译 |
| yaml.v3 | gopkg.in/yaml.v3 | v3.0.1 | yaml_merge_key | **rust_equivalent_tested** | `yaml_merge_expands_anchor_inheritance`、`yaml_merge_sequence_priority`、`yaml_merge_nested_merge_chain`、`yaml_merge_budget_rejects`、`yaml_merge_deep_alias_bomb_returns_err` |
| jsonschema | github.com/santhosh-tekuri/jsonschema/v6 | v6.0.3 | json_schema_dialect | explicitly_not_triggered | draft 元模式首次 Compile 时 sync.Once 编译；Go 编译器初始化链路，Rust 侧不运行 |
| jsonschema | github.com/santhosh-tekuri/jsonschema/v6 | v6.0.3 | json_schema_dialect | explicitly_not_triggered | Compiler.Compile ensureDrafts 兜底，同上 |
| jsonschema | github.com/santhosh-tekuri/jsonschema/v6 | v6.0.3 | json_schema_ref | **rust_equivalent_tested** | `schema_self_ref_cycle_detected`、`schema_mutual_ref_cycle_detected`、`schema_external_ref_refused`、`validator_recursive_link_schema_ok`、`validator_recursive_bad_leaf_reports_path`、`schema_dag_ref_budget_intercepted`、`schema_safety_memory_delta_under_limit` |
| govalidator | github.com/asaskevich/govalidator | a9d515a09cc2 | other | explicitly_not_triggered | lazy.go lazyRegexp sync.Once；core 不依赖 govalidator |
| govalidator | github.com/asaskevich/govalidator | a9d515a09cc2 | other | explicitly_not_triggered | patterns.go 47 个包级正则改 newLazyRegexp，同上 |
| govalidator | github.com/asaskevich/govalidator | a9d515a09cc2 | other | explicitly_not_triggered | types.go 正则 map sync.Once 惰性填充，同上 |
| go-toast | git.sr.ht/~jackmordaunt/go-toast/v2 | v2.0.3 | toast_button | explicitly_not_triggered | 删除 PowerShell here-string 兜底（命令注入修复）；Rust core 永不 shell out 到 PowerShell 渲染通知 |
| go-toast | git.sr.ht/~jackmordaunt/go-toast/v2 | v2.0.3 | toast_activation_callback | **rust_equivalent_tested** | `toast_activation_routes_named_button`、`toast_activation_default_fallback`、`toast_expired_ignored`、`toast_consumed_idempotent` |
| clipboard | github.com/atotto/clipboard | v0.1.4 | platform | explicitly_not_triggered | Unix init behind sync.Once/LookPath；core 不直接读写系统剪贴板 |
| clipboard | github.com/atotto/clipboard | v0.1.4 | platform | explicitly_not_triggered | Windows NewLazyDLL/NewProc 懒加载；core 不经 user32/kernel32 剪贴板 API |

**基准来源诚实口径**：本机无 Go toolchain、无 `GOMODCACHE` 官方 tag 快照，fork 目录内无 `.patch`/`.orig`；未与官方源码做 unified diff，`addedLines/deletedLines` 记 0，不虚构 diff 行数。基准 = `go.mod` 声明官方模块 tag + fork 内 `MAGPIE.md` 自注定制说明 + fork 源码符号行号核对（见每份 JSON 的 `baselineSource` 字段）。模型 `fork 代码总行数 21,605` 为口径值；实测非测试 `.go` 总行数 21,660（含注释/空行口径差异，见 `summary.json` `measuredForkTotalLines`）。

## 6. CC / MG / COMP 与卡片 acceptance 对账表

| 编号 | 卡片验收 / 子项 | 状态 | 依据 / 测试 |
|---|---|---|---|
| COMP-07 验收 1 | 「产出 5 份 fork-delta 审计记录，每条 fork 差异都有 Rust 等价测试覆盖或显式不触发说明」 | **已完成并测试通过** | 5 份 JSON + summary；14 条目：3 tested / 11 not-triggered；`audit_records_self_consistent` 反向 grep 测试名真实存在、理由 ≥20 字符、summary 自洽、id 唯一 |
| COMP-07 验收 2 | 「JSON Schema 循环引用样本不触发栈溢出/5GB 内存膨胀」 | **已完成并测试通过** | 自环/互环/20k 环图/DAG 炸弹/深嵌套全部预算内返回；实测增量 3.63 MiB、13.52ms；无栈溢出/panic |
| COMP-07 tasks 1 | 5 个 fork 与官方 tag 源码 diff 提取（脚本输出定制补丁清单） | **部分完成** | 脚本可复现生成清单；受限于本机无 Go 基准源码，diff 行数以 fork 自注 + 符号行号为准，未跑 unified diff（见 §5 口径） |
| COMP-07 tasks 2 | YAML 合并键/锚点、JSON Schema 方言与循环 `$ref`、toast 按钮与回调的 Rust 等价对拍 | **已完成并测试通过** | 见 §5 tested 条目；方言侧仅移植本仓实际使用的关键字子集 |
| MG-05-06 ① | Web 搜索替身：不可联网模型改写请求注入 `web_search` 工具、容错提取查询、格式化来源上下文（防注入） | **逻辑完成，未挂 HTTP/UI** | `plan_search_stand_in` / `extract_stand_in_queries` / `format_search_context`；测试覆盖注入、容错非法 JSON、`</source>` 转义 |
| MG-05-06 ② | 视觉替身 ownAsk：剥离外层 Agent 中间件标识头防并发死锁/死循环 | **逻辑完成，未挂 HTTP/UI** | `prepare_own_ask_headers` 剥 Authorization/X-Magpie-Session/X-Magpie-Account/X-Magpie-Browser-Session，打内部标记；`NonReentrantSlot` 非重入槽；测试验证占满 1 槽时内部调用不死锁、外部第二请求被拒 |
| MG-05-06 ③ | HEIC/HEIF 解码：容器品牌预检 + 转码接口 | **部分完成** | 预检 + trait 接口完成；core 未链接原生 libheif，`UnavailableHeifTranscoder` 返回诚实错误，不伪造 JPEG；测试桩验证编排管线（FF D8 FF 前缀 happy path） |
| MG-05-06 ④ | imagemcp：按选定模型 AutoVideomaker 生成图片/视频并保存项目目录 | **未做** | 不在本轨道范围；core 无图像/视频生成与落盘编排 |
| CC 侧 | cc-switch `c4c6674d` | **无移植面** | 本轨道条目均来自 Magpie；cc-switch 侧无可对账移植点 |

## 7. 未完成边界与接线建议

**未挂载（待 MainAgent 统一接线，core 层不越界）**
- Tauri command、server `/api` 路由、`src/lib/api` TS wrapper、demo 页面：均未挂载。建议直接包装 §3 两个入口纯函数；`schema_safety_check` 可挂到 Schema 校验/导入前的安全预检，`yaml_merge_expand_preview` 可挂到 YAML 预览/配置导入场景。
- 搜索替身真实调用 Tavily/Brave/Exa 等搜索源、视觉替身真实模型描述调用：core 仅提供请求改写与结果拼装纯逻辑，传输层在 gateway/前端。
- HEIF 真实解码：待接入外部原生解码器（实现 `HeifTranscoder` trait 注入即可）；当前默认实现诚实报 `heif_transcoder_unavailable`。

**实现边界说明**
- `validate_instance_bounded` 支持关键字：`type`（string/array）、`properties`、`required`、`items`（单 Schema / 元组）、`additionalProperties`（bool/Schema）、`$ref`、`allOf`/`anyOf`/`oneOf`、`enum`、`minimum`/`maximum`、`minLength`/`maxLength`（Unicode chars）；其余 draft 2020-12 关键字（如 `pattern`、`format`、`$schema`、`dependentRequired` 等）未实现，遇到不识别的关键字按通过处理。
- 外部 `$ref` URL 默认拒绝（`IoOrRefusedExternal`），不联网；未提供可注入离线 Resolver 闭包（如后续需要可在 `SchemaSafetyPolicy` 上扩展）。
- ownAsk 内部 User-Agent 合并为自有标记 `magpie-own-ask/1`；上游按 RouterAgent/SearchAgent/VisionAgent 三个 UA 区分角色，跨层如需区分可在 header 上补充角色字段。
- 异步/通道超时语义：core 无多线程 runtime，`NonReentrantSlot` 为同步原子计数；未使用 `recv_timeout` 通道（规格异步 flavor 在本 core 层不适用）。

**自检**
- 目录内所有在 `mod.rs` 声明的 `.rs` 子文件均已完整落盘可编译；`mod.rs` 未改动父级 `core/src/modules/mod.rs`；未修改任何 `Cargo.toml`/`Cargo.lock`/`lib.rs`/`src-tauri`/server/gateway/前端/ docs/scripts/其他 `fusion_*` 目录；未执行任何 git add/commit/checkout/restore/reset/clean/stash/switch。
