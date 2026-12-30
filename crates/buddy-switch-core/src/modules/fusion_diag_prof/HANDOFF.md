# G3 · COMP-26 交接手册（本机诊断与 Rust 等价性能剖析核心）

> 轨道：Wave 3 / G3。模块目录：`crates/buddy-switch-core/src/modules/fusion_diag_prof/`
> 父级 `pub mod fusion_diag_prof;` 已由主 Agent 预注册于 `core/src/modules/mod.rs`，本模块只在自己 `mod.rs` 内声明子模块。
> 上游只读基准：Magpie 固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`。

## 1. 文件清单

| 文件 | 职责 |
|:--|:--|
| `mod.rs` | 模块声明与公开 API 再导出 |
| `access.rs` | 调用面守卫（等价上游 `local` / `fromBrowser` / `loopbackHost` / `profileRefused` / `restartRefused`） |
| `doctor.rs` | doctor 检查项注册表、`catch_unwind` 单项 panic 隔离、ok/problem/unknown 状态机、报告聚合 |
| `proc_sampler.rs` | 可注入 `ProcessSampler` trait、进程快照、两次采样差值引擎（除零保护 / PID 变化与回绕重置 / 滑动窗口） |
| `stats_header.rs` | CPU/Heap/Goroutine 统计头构造器（字段名对齐上游 `X-Magpie-*` JSON） |
| `handoff.rs` | restart 一次性交接票据状态机（原子写 + 0600 + HMAC-SHA256 + TTL + 消费上限 + 重放拒绝）与 `RestartReply` 模型 |
| `trace_store.rs` | 有界环形追踪存储、多条件过滤、游标分页、会话标识键控哈希脱敏 |

独立测试 harness：`target/agent-coord/verify-g3/`（`Cargo.toml` / `.cargo/config.toml` / `src/lib.rs` / `Cargo.lock`）。

## 2. 公开 API 签名

### 2.1 `access.rs`

```rust
pub struct CallerContext {
    pub remote_addr: Option<std::net::IpAddr>,
    pub via_proxy: bool,
    pub host: String,
    pub origin: Option<String>,
    pub sec_fetch_site: Option<String>,
    pub sec_fetch_mode: Option<String>,
    pub user_agent: Option<String>,
}

pub fn is_loopback_host(host: &str) -> bool;
pub fn is_local(c: &CallerContext) -> bool;
pub fn from_browser(c: &CallerContext) -> bool;
pub fn diagnose_profile_allowed(c: &CallerContext, what: &str, cmd: &str) -> Result<(), String>;
pub fn restart_allowed(c: &CallerContext) -> Result<(), String>;
```

### 2.2 `doctor.rs`

```rust
pub const STATE_OK: &str;        // "ok"
pub const STATE_PROBLEM: &str;   // "problem"
pub const STATE_UNKNOWN: &str;   // "unknown"
pub const CAN_YES: &str;         // "yes"
pub const CAN_NO: &str;          // "no"
pub const CAN_UNKNOWN: &str;     // "unknown"
pub const DOCTOR_HEADER: &str;        // "X-Magpie-Doctor"
pub const DOCTOR_HEADER_VALUE: &str;  // "1"

pub struct FindingAccount {
    pub account: String,
    pub name: Option<String>,
    pub can: String,
    pub why: Option<String>,
    pub until: Option<i64>, // unix 秒
}
pub struct Finding {
    pub check: String,
    pub about: Option<String>,
    pub name: Option<String>,
    pub state: String,
    pub why: Option<String>,
    pub until: Option<i64>,
    pub accounts: Vec<FindingAccount>,
}

pub fn state_of_can(can: &str) -> &'static str;
pub fn better_state(a: &str, b: &str) -> String; // yes > unknown > no
pub fn worst_state(a: &str, b: &str) -> String; // 报告级取最差

pub struct DoctorContext { pub named: bool, pub notes: Vec<(String, String)> }
pub struct CheckSpec {
    pub name: String,
    pub run: Box<dyn Fn(&DoctorContext) -> Vec<Finding> + Send + Sync>,
}
impl CheckSpec {
    pub fn new(name: impl Into<String>, run: impl Fn(&DoctorContext) -> Vec<Finding> + Send + Sync + 'static) -> Self;
}
pub struct ReportSummary { pub state: String, pub ok: usize, pub problems: usize, pub unknown: usize }
pub struct DoctorReport {
    pub object: String,            // 固定 "list"
    pub data: Vec<Finding>,
    pub pid: u32,
    pub serves: String,
    pub summary: ReportSummary,
}
pub struct DoctorAggregator;
impl DoctorAggregator {
    pub fn new(pid: u32, serves: impl Into<String>) -> Self;
    pub fn run(&self, checks: Vec<CheckSpec>, ctx: &DoctorContext) -> DoctorReport;
}
```

### 2.3 `proc_sampler.rs`

```rust
pub fn now_ms() -> i64;

pub struct ProcessSnapshot {
    pub pid: u32,
    pub captured_at_ms: i64,
    pub cpu_user_ms: Option<u64>,
    pub cpu_kernel_ms: Option<u64>,
    pub cpu_total_ms: Option<u64>,
    pub rss_bytes: Option<u64>,
    pub heap_alloc_bytes: Option<u64>,
    pub thread_count: Option<u32>,
    pub handle_count: Option<u32>,
    pub known: bool,
}
impl ProcessSnapshot {
    pub fn unavailable(pid: u32, captured_at_ms: i64) -> Self;
}

pub trait ProcessSampler: Send + Sync {
    fn sample(&self) -> ProcessSnapshot;
}
pub struct StdProcessSampler; // 纯 std 默认：仅 PID/时间可用，其余 None 诚实标注

pub enum DiffError { IntervalNonPositive { interval_ms: i64 } }

pub struct SampleDiff {
    pub interval_ms: i64,
    pub reset: bool,
    pub cpu_user_delta_ms: Option<u64>,
    pub cpu_kernel_delta_ms: Option<u64>,
    pub cpu_total_delta_ms: Option<u64>,
    pub cpu_delta_ms: Option<u64>,
    pub rss_delta_bytes: Option<i64>,
    pub cpu_used_ratio: Option<f64>,
}
pub fn diff(prev: &ProcessSnapshot, now: &ProcessSnapshot, num_cpus: u32) -> Result<SampleDiff, DiffError>;

pub struct RollingWindow { /* 容量有界，淘汰最旧 */ }
impl RollingWindow {
    pub fn new(capacity: usize) -> Self;
    pub fn push(&mut self, value: f64);
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn latest(&self) -> Option<f64>;
    pub fn mean(&self) -> Option<f64>;
    pub fn peak(&self) -> Option<f64>;
    pub fn clear(&mut self);
}
pub struct SequenceSampler; // 测试序列回放 mock
impl SequenceSampler { pub fn new(snapshots: Vec<ProcessSnapshot>) -> Self; }
```

### 2.4 `stats_header.rs`

```rust
pub const CPU_STATS_HEADER: &str;        // "X-Magpie-CPU-Stats"
pub const HEAP_STATS_HEADER: &str;       // "X-Magpie-Heap-Stats"
pub const GOROUTINE_STATS_HEADER: &str;  // "X-Magpie-Goroutine-Stats"

pub struct CpuStats { /* pid/program/version/window/uptime/seconds/cpuKnown/cpu/cpuTotal/goroutines/numCPU/gomaxprocs */ }
impl CpuStats {
    pub fn from_diff(pid: i32, program: impl Into<String>, version: impl Into<String>,
        window: bool, uptime_secs: u64, seconds: f64, diff: Option<&SampleDiff>,
        goroutines: i32, num_cpu: i32, gomaxprocs: i32) -> Self;
}
pub struct HeapStats { /* pid/program/version/window/uptime/heapAlloc/heapInuse/heapIdle/heapReleased/heapSys/stackSys/sys/profTable/liveHeap/numGC/goroutines，读不到为 None */ }
pub struct GoroutineStats { /* pid/program/version/window/uptime/goroutines */ }

pub fn uptime_from_secs(total_secs: u64) -> String;
pub fn cpu_stats_header(stats: &CpuStats) -> Result<(String, String), HeaderError>;
pub fn heap_stats_header(stats: &HeapStats) -> Result<(String, String), HeaderError>;
pub fn goroutine_stats_header(stats: &GoroutineStats) -> Result<(String, String), HeaderError>;
pub struct HeaderError(pub serde_json::Error);
```

### 2.5 `handoff.rs`

```rust
pub const HANDOFF_FILE: &str;          // "handover.json"
pub const DEFAULT_TTL_MS: i64;         // 120_000（上游 pointerFresh 2 分钟）
pub const DEFAULT_MAX_CONSUMES: u32;    // 1
pub const STATE_RESTARTING: &str;      // "restarting"
pub const STATE_WAITING: &str;         // "waiting"
pub const STATE_CURRENT: &str;        // "current"
pub const STATE_UNSUPPORTED: &str;     // "unsupported"

pub struct HandoffTicket {
    pub ticket_id: String,
    pub issued_at_ms: i64,
    pub expires_at_ms: i64,
    pub version: String,
    pub pid: u32,
    pub nonce: String,
    pub consumed: bool,
    pub consume_count: u32,
    pub signature: String, // base64 URL-SAFE_NO_PAD HMAC-SHA256
}
pub enum HandoffError {
    Io(std::io::Error),
    Serialize(serde_json::Error),
    NotFound,
    Corrupted { reason: String },
    Expired,
    AlreadyConsumed,
    MaxConsumesExceeded,
}
pub fn generate_key() -> [u8; 32];

pub struct RestartRequest { pub version: String, pub force: bool }
pub struct RestartReply {
    pub state: String,
    pub version: String,
    pub handover: Option<bool>,
    pub using: Option<bool>,
    pub forced: Option<bool>,
    pub drain: Option<i32>,
}

pub struct HandoffStore;
impl HandoffStore {
    pub fn new(dir: impl Into<PathBuf>, key: &[u8], ttl_ms: i64, max_consumes: u32) -> Self;
    pub fn with_defaults(dir: impl Into<PathBuf>, key: &[u8]) -> Self;
    pub fn prepare_restart(&self, version: &str, now_ms: i64) -> Result<HandoffTicket, HandoffError>;
    pub fn peek(&self, now_ms: i64) -> Result<HandoffTicket, HandoffError>; // 校验不消费（重启后幂等恢复）
    pub fn consume(&self, now_ms: i64) -> Result<HandoffTicket, HandoffError>;
}
```

### 2.6 `trace_store.rs`

```rust
pub fn hash_tag(kind: &str, value: &str, key: &[u8]) -> String; // "h:<hex12>"

pub struct TraceRecord {
    pub id: i64,
    pub trace_id: String,
    pub time_ms: i64,
    pub agent: String,
    pub session: String, // 落库前脱敏
    pub model: String,
    pub provider: String,
    pub route: String,
    pub status: Option<i32>,
    pub error: String,
    pub ms: i64,
    pub done: bool,
}
pub struct TraceQuery {
    pub trace_id: Option<String>,
    pub route: Option<String>,
    pub status: Option<i32>,
    pub error_only: bool,
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    pub limit: usize,
    pub cursor: Option<u64>, // 上游 `after` 语义：id 严格小于游标
}
pub struct TracePage {
    pub records: Vec<TraceRecord>,
    pub next_cursor: Option<u64>,
    pub total_matched: usize,
}
pub struct TraceStore;
impl TraceStore {
    pub fn new(capacity: usize, redact_key: &[u8]) -> Self;
    pub fn insert(&mut self, mut record: TraceRecord) -> i64;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn clear(&mut self);
    pub fn query(&self, q: &TraceQuery) -> TracePage;
}
```

## 3. 测试命令、通过数与日志

### 3.1 独立 `#[path]` harness（`target/agent-coord/verify-g3`）

命令：

```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs "test --offline" `
  -WorkDir "D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\verify-g3" `
  -LockTimeoutSec 1800 -MinFreeMemMB 1100
```

- 结果：**72 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out**，exit code **0**。
- 自有文件：0 warning（唯一一次历史 warning `b64_decode` dead_code 已删除；无 `#[allow(dead_code)]` 掩盖）。
- 日志：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-54700-20261230-022932-366.out.log`（最终复跑；此前同绿记录 `cargo-42092-20261230-022003-495.out.log`）

测试分布：access 9 · doctor 12 · handoff 16 · proc_sampler 12 · stats_header 9 · trace_store 14。

### 3.2 正式 crate 过滤测试（`buddy-switch-core --lib`）

命令：

```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs "test --offline -p buddy-switch-core --lib fusion_diag_prof -- --test-threads=2" `
  -LockTimeoutSec 1800 -MinFreeMemMB 1100
```

- 结果：**72 passed; 0 failed; 0 ignored; 0 measured; 4052 filtered out**，exit code **0**。
- 日志：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-50856-20261230-022336-982.out.log`
- 说明：首次正式编译（`cargo-58416-20261230-022051-985.out.log`）被其他轨道在编模块 `fusion_provider_schema` / `fusion_cli_dialects` 的瞬时编译错误阻断（非本轨道文件，未改动）；等待后重试一次即全绿。正式构建仅剩 2 条 openssl 静态库 PDB 链接器提示（LNK4099，第三方 rlib，非本模块源码告警）。

### 3.3 覆盖的关键负面/边界测试

- HMAC 篡改拒绝：改 `version` 后签名不匹配 → `Corrupted`；错密钥 → `Corrupted`；缺字段 → `Corrupted`；malformed JSON → `Corrupted`。
- TTL 过期拒绝：`now >= expires_at` → `Expired`；临界点前放行。
- 重放拒绝：二次消费 → `AlreadyConsumed` / `MaxConsumesExceeded`；跨进程重载后状态持久化、再次消费仍被拒。
- 采样间隔 0 / 负值 → `IntervalNonPositive`，拒绝除零。
- 环形缓冲超容量淘汰最旧；游标分页两页不重叠、末页 `next_cursor: None`。
- PID 变化 / 计数器回绕 → `reset: true` 且差值置 `None`。
- 单项检查 panic 隔离为 `unknown` 结论，其余检查继续执行。
- 采样不可用字段序列化为 `null`，不伪造 0。

## 4. CC / MG 编号对账

| 编号 | 模型描述 | 本轨道落地情况 |
|:--|:--|:--|
| CC IDs | 模型 `fp-model-v2.json` 给 COMP-26 填 `[]` | 无 CC 条目需对账 |
| MG-07-06 | 原生管理 API（`/v1/magpie/admin/`）、Library 写 API 与 CLIProxyAPI 兼容管理面 | 本模块覆盖的是 `/v1/magpie/` 下**非 admin** 的诊断/剖析/重启/trace 端面，属 MG-07-06 未覆盖的补充面；鉴权守卫纯逻辑（`access.rs`）已按上游 `profileRefused` / `restartRefused` 等价实现。 |

## 5. 未完成 / 未接线边界（诚实声明）

1. **未挂载 HTTP 端点**：本模块只交付 core 纯逻辑 + 可注入 trait；`/v1/magpie/doctor`、`/cpu`、`/heap`、`/goroutines`、`/restart`、`/trace` 的路由绑定、请求体解码、响应头 `Header.Set` 与 403 状态码由宿主/Gateway 层接线。
2. **未接真实 re-exec 系统调用**：`handoff.rs` 只做票据生成/校验/一次性消费与落盘幂等；进程退出前交接、重启后 `peek` 恢复的系统侧动作由宿主完成。
3. **真实进程指标采集为注入点**：`StdProcessSampler` 用纯 std，CPU/内存/线程/句柄读不到时返回 `None`（`known: false`）；宿主可实现 `ProcessSampler` 接 Windows `GetProcessTimes` / 工作集等真实读数后注入。
4. **trace 为内存有界存储**：未接 SQLite 持久化；重启后历史不保留。
5. **doctor 检查项超时**：单项 panic 已隔离；未实现 per-check 异步超时（上游靠 context 超时并发），检查项闭包需自行快速返回。
6. **pprof/flamegraph 二进制产物**：本模块只构造统计头 JSON 与采样差值；Go pprof gzipped protobuf / flamegraph 内容不在 Rust 等价范围，未伪造 profile 字节流。

## 6. Gateway / 宿主接线建议

1. **路由守卫**：每个诊断/剖析/重启端点入口先构造 `CallerContext`（`remote_addr` 取连接对端 IP；`via_proxy` 按 `Forwarded` / `X-Forwarded-For` / `Cf-Connecting-IP` 等转发头判定；`host` 取 `Host` 头；`origin` / `sec_fetch_*` / `user_agent` 取请求头），再调 `diagnose_profile_allowed`（剖析端面）或 `restart_allowed`（重启端面）；`Err` 回 403，文案直接复用返回串。
2. **doctor 端点**：宿主按供应商/账号构造 `CheckSpec` 列表（`accounts` 类结论填 `FindingAccount`），调 `DoctorAggregator::run`；响应头加 `X-Magpie-Doctor: 1`；响应体形状 `{"object":"list","data":[…],"pid":…,"serves":…}`。
3. **CPU 端点**：两次注入采样器快照后 `diff(prev, now, num_cpus)`，`CpuStats::from_diff` 组装，`cpu_stats_header` 取 `(头名, JSON)` 写入响应头；`seconds` 用实际录制时长。`?seconds=` 夹取口径对齐上游 5–120、默认 30（夹取逻辑由宿主层完成）。
4. **Heap / Goroutine 端点**：`HeapStats` / `GoroutineStats` 由宿主填真实读数（不可用字段留 `None`），经 `heap_stats_header` / `goroutine_stats_header` 写头。
5. **restart 端点**：进程退出前 `prepare_restart(version, now_ms)` 落盘；新进程启动后 `peek` 校验恢复、按需 `consume`；`RestartRequest{version, force}` 解码后映射到 `RestartReply`（`restarting/waiting/current/unsupported`）。HMAC 密钥用 `generate_key()` 生成后持久化到本机配置目录（0600），不要硬编码。
6. **trace 端点**：`TraceStore::new(capacity, redact_key)` 长驻；每次路由裁决后 `insert`；查询端把 query 参数映射到 `TraceQuery`（`after` → `cursor`），按 `TracePage` 回包；`redact_key` 与其他脱敏模块共用或独立持久化。
7. **并发**：本模块公开方法不持内部锁；宿主跨线程共享 `TraceStore` / `HandoffStore` 时在外层加锁（注意不要在持锁回调里再调用会重入的公开方法）。
