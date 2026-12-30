# G4 轨道 HANDOFF — COMP-14 CC-PRX 代理安全/幂等尾款 + COMP-15 native SSRF 纯函数

> 模块：`crates/buddy-switch-core/src/modules/fusion_proxy_hardening/`
> 父级 `pub mod fusion_proxy_hardening;` 已由主 Agent 在 `core/src/modules/mod.rs` 预注册；
> 本轨道**未改动**父 `mod.rs`、`lib.rs`、`Cargo.toml/Cargo.lock`、docs/scripts/src-tauri/gateway
> 及其他任何 fusion 模块；无任何 git 写操作。

## 1. 文件清单（独占目录）

| 文件 | 职责 |
|:--|:--|
| `mod.rs` | 模块文档、子模块声明、公共 API 再导出 |
| `ip.rs` | IP 字面量解析（十进制/十六进制/八进制/简写段、IPv4-in-IPv6、IPv6）与地址分类（对齐 Magpie `netguard.Public`） |
| `url_target.rs` | 手写 URL 解析、SSRF 出站守卫 `GuardPolicy`、`DnsResolver` 扩展点、重定向链校验、静态解析夹具 |
| `native.rs` | COMP-15 `validate_native_request` 原生直通纯函数、剥离头集合、网关 key 查询串剥离 |
| `idempotency.rs` | Idempotency-Key 维度幂等扣费台账（rusqlite 持久化、重放/409/过期重算） |
| `body_limits.rs` | CC-PRX-33 请求体上限（200 MiB 默认 / 窄端点 16 MiB）与 413 信封 |
| `self_guard.rs` | CC-PRX-29 自转发守卫（拒绝打回自身监听端口，错误信息保密） |
| `caller_access.rs` | CC-PRX-31 入站鉴权边界纯判定（回环无 Key / 远端 Key / Admin 范围 / 浏览器来源） |
| `tests/ssrf_matrix_tests.rs` | SSRF 绕过矩阵表驱动测试 |
| `tests/native_tests.rs` | native 直通校验测试 |
| `tests/idempotency_tests.rs` | 幂等台账测试（并发 16 线程、重启持久化、409、过期重算） |
| `tests/mod.rs` | 测试模块聚合 |

## 2. 精确公共 API 签名

### 2.1 地址解析与分类（`ip.rs`）

```rust
pub enum AddressClass { Public, Loopback, Private, LinkLocal, Unspecified, Multicast, Cgnat, ReservedSpecial }
pub enum ParsedIp { V4([u8; 4]), V6(std::net::Ipv6Addr) }

pub fn parse_host_literal(host: &str) -> Option<ParsedIp>;
pub fn classify(ip: &ParsedIp) -> AddressClass;
pub fn is_public(ip: &ParsedIp) -> bool;
impl ParsedIp { pub fn as_v4_mapped(self) -> Option<[u8; 4]>; pub fn is_v4(self) -> bool; }
```

### 2.2 SSRF 出站守卫（`url_target.rs`）

```rust
pub const MAX_REDIRECTS: usize = 5;
pub const ALLOWED_SCHEMES: [&str; 2] = ["http", "https"];

pub struct ParsedUrl { scheme: String, has_userinfo: bool, host: String, port: Option<u16>, path: String, raw_query: String }
pub struct CidrV4 { net: [u8; 4], prefix: u8 }
impl CidrV4 { pub fn contains(&self, addr: &[u8; 4]) -> bool; }

pub struct GuardPolicy {
    pub allow_loopback: bool,
    pub allow_private: bool,
    pub allow_link_local: bool,
    pub allow_multicast: bool,
    pub allow_hosts: Vec<String>,        // 小写 name 或 name:port（fetchAllow.hosts）
    pub allow_v4_nets: Vec<CidrV4>,
    pub deny_hosts: Vec<String>,
}
impl Default for GuardPolicy;                 // 保守：仅公网
impl GuardPolicy { pub fn public_only() -> Self; pub fn with_loopback_allowed(self) -> Self; }

pub trait DnsResolver { fn resolve(&self, host: &str) -> Result<Vec<ParsedIp>, ResolveError>; }
pub struct ResolveError { message: String }

pub enum GuardErrorKind { InvalidUrl, BadScheme, MissingHost, EmbeddedCredentials, BadPort, BlockedAddress, BlockedHost, ResolveFailed, NoAllowedAddress, RedirectTooMany }
pub struct GuardError { kind: GuardErrorKind, message: String }
impl std::error::Error for GuardError;

pub struct ValidatedTarget { scheme: String, host: String, port: Option<u16>, pinned: Option<ParsedIp>, address_class: AddressClass }

pub fn parse_url(raw: &str) -> Result<ParsedUrl, GuardError>;
pub fn validate_target(raw: &str, resolver: &dyn DnsResolver, policy: &GuardPolicy) -> Result<ValidatedTarget, GuardError>;
pub fn validate_redirect_chain(hops: &[&str], resolver: &dyn DnsResolver, policy: &GuardPolicy) -> Result<(), GuardError>;

pub struct StaticResolver { pub answers: Vec<(String, Vec<ParsedIp>)>, pub fail: bool }
impl DnsResolver for StaticResolver;
```

### 2.3 COMP-15 native 直通（`native.rs`）

```rust
pub const NATIVE_METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

pub struct NativeRequest<'a> {
    pub method: &'a str,
    pub provider_id: &'a str,
    pub base_url: &'a str,
    pub raw_path: &'a str,
    pub raw_query: &'a str,
}
pub struct ValidatedNative {
    pub method: String, provider_id: String, scheme: String, host: String,
    pub port: Option<u16>, path: String, raw_path: String, query: String, pinned: Option<ParsedIp>,
}

pub fn validate_native_request(req: &NativeRequest<'_>, resolver: &dyn DnsResolver, policy: &GuardPolicy) -> Result<ValidatedNative, GuardError>;
pub fn is_dropped_native_header(name: &str) -> bool;
pub fn strip_gateway_key(raw_query: &str) -> String;
```

### 2.4 幂等台账（`idempotency.rs`）

```rust
pub const IDEMPOTENCY_TTL_SECS: i64 = 24 * 60 * 60;

pub struct ChargeOutcome { pub amount: i64, pub result_json: String, pub status: u16 }
pub struct IdemRecord {
    pub key: String, payload_hash: String, method: String, target_path: String,
    pub status: u16, result_json: String, amount: i64, created_at: i64, expires_at: i64,
}
pub enum IdemOutcome { First(IdemRecord), Replay(IdemRecord), Conflict(IdemRecord),
    NoKeyBilled { amount: i64, result_json: String, status: u16 } }
pub enum IdemError { Sqlite(String) }

pub struct IdempotencyLedger { /* connection behind Mutex */ }
impl IdempotencyLedger {
    pub fn open(path: Option<&str>) -> Result<Self, IdemError>;   // None = :memory:
    pub fn open_in_memory() -> Result<Self, IdemError>;
    pub fn execute<F: FnOnce() -> ChargeOutcome>(&self, key: Option<&str>, method: &str,
        target_path: &str, payload_json: &str, now: i64, ttl_secs: i64, charge: F)
        -> Result<IdemOutcome, IdemError>;
    pub fn record_count(&self) -> Result<usize, IdemError>;
    pub fn get(&self, key: &str) -> Result<Option<IdemRecord>, IdemError>;
    pub fn prune_expired(&self, now: i64) -> Result<usize, IdemError>;
}

pub fn payload_fingerprint(method: &str, target_path: &str, payload_json: &str) -> String;
pub fn extract_idempotency_key(headers: &[(&str, &str)]) -> Option<String>;
pub fn summarize_result(model: &str, usage_input: i64, usage_output: i64, amount: i64) -> serde_json::Value;
```

### 2.5 体上限 / 自转发 / 入站鉴权

```rust
// body_limits.rs
pub const MAX_REQUEST_BODY_BYTES: usize = 200 * 1024 * 1024;   // 200 MiB
pub const NARROW_ENDPOINT_BODY_BYTES: usize = 16 * 1024 * 1024;
pub fn body_limit_for(endpoint: &str) -> usize;
pub fn check_body_size(actual: usize, limit: usize) -> Result<(), BodyLimitError>;
pub fn body_limit_envelope(limit: usize, actual: usize) -> serde_json::Value;
pub struct BodyLimitError { limit: usize, actual: usize }

// self_guard.rs
pub fn reject_self_forwarding(target: &str, listen_address: &str, listen_port: u16,
    resolver: &dyn DnsResolver) -> Result<(), GuardError>;

// caller_access.rs
pub struct CallerAccess { peer_loopback: bool, has_key: bool, key_admin: bool, key_local_only: bool, browser_origin: bool }
pub enum AccessDecision { Allow, Unauthorized, Forbidden }
impl AccessDecision { pub fn status(self) -> u16; }
pub fn decide_access(ctx: &CallerAccess, admin_route: bool) -> AccessDecision;
```

## 3. 测试命令、通过数、exit code 与日志绝对路径

### 3.1 独立 `#[path]` harness（`target/agent-coord/verify-g4/`）

```
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs "test --offline" `
  -WorkDir "D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\verify-g4" `
  -LockTimeoutSec 1800 -MinFreeMemMB 1100
```
**56 passed / 0 failed / 0 ignored**，exit code **0**（`running 56 tests`，`test result: ok. 56 passed; 0 failed`）；
测试输出日志：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-12300-20261230-021932-231.out.log`（runner 行在同名 `.err.log`）。

- 编译检查 `cargo check --offline` 同样 exit code **0**、本模块 0 warning / 0 error；
  check 输出在 `D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-60716-20261230-022012-775.err.log`（该次 `.out.log` 为 0 字节，check 信息走 stderr）。

### 3.2 正式 `buddy-switch-core --lib` 过滤测试

```
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs "test --offline -p buddy-switch-core --lib fusion_proxy_hardening -- --test-threads=2" `
  -WorkDir "D:\_03_WorkBuddy\workbuddy-switch" `
  -LockTimeoutSec 1800 -MinFreeMemMB 1100
```
**56 passed / 0 failed（4068 filtered out）**，exit code **0**；
日志：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-12676-20261230-022600-635.out.log`。

- 该次正式编译共 2 条 warning，**均不来自本模块**：
  1. `function has_peak_hours is never used` —— 属其他轨道文件 `src/modules/usage_stats_peak.rs`；
  2. `LNK4099 未找到 PDB ossl_static.pdb` —— 第三方 openssl-sys 链接期调试信息提示。
- 首次正式尝试（`cargo-16628-20261230-022104-996.err.log`，`.out.log` 为 0 字节）因其他轨道瞬时编译错失败：
  `fusion_cli_dialects/qoder.rs`（G1）与 `fusion_provider_schema/registry.rs`；按纪律未改动对方文件，
  等待对方收尾后重试即通过。

### 3.3 测试覆盖分布（共 56 个 `#[test]`）

- **SSRF 矩阵 ≥30 变形用例（实际 55 个表驱动断言）**：
  v4 十进制整数 `2130706433`、十六进制 `0x7f000001`、八进制 `0177.0.0.1`、混合进制段、简写段 `127.1`/`127.0.1`；
  IPv4-mapped IPv6 `::ffff:127.0.0.1`、IPv6 回环 `::1`、未指定 `0.0.0.0`/`::`、链路本地/云元数据
  `169.254.169.254`、`[fe80::1]`、RFC1918、CGNAT `100.64.0.0/10`、组播、文档/保留段；
  非 http scheme（ftp/file/gopher/javascript）、userinfo 嵌入、端口 0 / 越界；
  DNS 混合 A 记录（一公网一回环）拒绝、DNS 空答案拒绝、解析失败拒绝、私网答案拒绝；
  `allow_private` / 显式主机白名单 / v4 CIDR 白名单 / deny 名单；重定向链超 5 跳拒绝、链上私网跳拒绝。
- **幂等**：首次扣费落库、同体重放不二次扣费、同键异体 409、同键异方法/异路径 409、无 Key 直接扣费不落库、
  过期记录重算、**16 线程同键只扣 1 次**（1 First / 15 Replay）、**临时文件重开跨重启仍重放不二次扣费**、
  键提取优先级、指纹稳定性、过期清理、结果摘要 JSON。
- **native 直通**：方法白名单、provider 合法性、路径穿越/`.`/`..`/编码 `%2e%2e`/反斜杠/NUL/`://`/scheme 段拒绝、
  base scheme/host 校验、回环 base 按策略拒绝/放行、剥离头分类、网关 key 查询串剥离。
- 体上限 3、自转发 2、入站鉴权 5、地址分类 4。

## 4. CC / MG 编号完成度对账

| 编号 | 子项 | 状态 | 说明 |
|:--|:--|:--|:--|
| CC-PRX-29 | 出站 SSRF 回环/自身端口黑名单 + scheme 显式校验 | ✅ 已实现 | `url_target.rs` + `self_guard.rs`；回环/私网/链路本地/元数据/CGNAT/保留段拦截，scheme http/https 显式校验，自转发守卫，错误信息不泄露凭证 |
| CC-PRX-31 | per-app token / 本地无 Key 回环放行边界 | ✅ 已实现 | `caller_access.rs`；回环无 Key 放行、远端必须持 Key、管理端点 Admin 范围、本地 Key 远端拒绝、浏览器来源拒绝 |
| CC-PRX-33 | 各端点 body 上限默认值对齐 | ✅ 已实现 | `body_limits.rs`；默认 200 MiB（对齐 cc-switch `MAX_REQUEST_BODY_BYTES`），窄端点 16 MiB，413 信封 |
| CC-PRX-43 | 失败请求计费口径 + request_id 幂等去重键统一 | ⚠️ 部分（边界已隔离） | `request_id` 语义去重、会话先导行替换、`<id>:collision:<sha256>` 碰撞回退由 `fusion_ledger_honesty` 实现并测绿，**本模块不重复**；本模块只覆盖 Idempotency-Key / X-Idempotency-Key 头维度的请求级幂等扣费与结果重放（First/Replay/Conflict/NoKeyBilled） |
| CC-PRX-10 | 外部供应商聚合网关（前缀编码/目录聚合/开关回落） | ❌ 未实现 | 属聚合路由层，非本轨道纯安全/正确性层 |
| CC-PRX-04 | hermes/openclaw/agydesktop 接管清单补齐 | ❌ 未实现 | 属 `agent_wiring` 接线层 |
| CC-PRX-05 | JSONC/TOML/YAML/Env 方言映射补齐 | ❌ 未实现 | 属配置方言层（`fusion_cli_dialects` 方向） |
| CC-PRX-06 | 多 profile 联动 restore / 回滚兜底 | ❌ 未实现 | 属备份恢复层 |
| CC-PRX-01 | 内嵌/独立 serve 生命周期 start/stop/reload 状态机 | ❌ 未实现 | 属服务编排层 |
| CC-PRX-14 | 策略命名参数映射 | ❌ 未实现 | 本仓账号池选号能力更强；差集仅为策略名别名，未移植 |
| COMP-15 · `/v1/magpie/native/` | 原生直通 SSRF/方法/路径钉住纯函数 | ✅ 纯函数已实现，**未接线** | `native.rs::validate_native_request`；尚未挂进 `/v1/magpie/native/*path` 转发路由，由主 Agent 后续统一接线 |
| COMP-15 · `/v1/live` WebRTC | 信令/票据脱敏 | ❌ 未实现 | 不在本轨道 |
| COMP-15 · `/v1/search` 双端点、`/v1/codex/models` 目录截断 | 搜索钳制/目录 MAX_MODEL_CATALOG_BYTES 裁剪 | ❌ 未实现 | 不在本轨道 |
| MG-05-06 | 搜索/视觉替身/HEIC 转码 | ❌ 未实现 | 不在本轨道 |
| MG-06-01 | 13 策略执行语义 | ❌ 未实现 | 不在本轨道 |

## 5. 未完成 / 未接线边界（诚实声明）

- `validate_native_request` 是纯校验函数：**尚未**在网关路由中调用；出站 URL 校验、重定向链校验同样为纯函数，需宿主接入 HTTP 客户端层。
- 幂等台账为进程内 `Mutex<Connection>` 封装；跨进程并发、台账文件路径管理、与预算账本的回填联动尚未接线。
- `DnsResolver` 为 trait 扩展点，测试用 `StaticResolver` 注入；正式宿主需接系统 resolver（或网关现有 DNS 通道）。
- 未实现：聚合网关、接管清单、配置方言、备份回滚、生命周期状态机、策略命名、WebRTC、搜索端点、目录裁剪。
- core 无 `regex`、无 `url` crate：URL 解析与 scheme 段判定均为手写；chrono 未开 serde feature，时间统一用 unix 秒 `i64`。

## 6. Gateway / 宿主接线建议点

1. **native 路由**：收到 `/v1/magpie/native/:provider/*path` 时，构造 `NativeRequest`（method、provider、provider base、原始路径、查询串），注入真实 `DnsResolver` 与 `GuardPolicy::public_only()`（provider 自有 host 加进 `allow_hosts`），调用 `validate_native_request`；拒绝时按 400/403 转 OpenAI 形状错误信封；通过后用 `ValidatedNative` 的 `scheme/host/port/path/query` 组装出站请求，响应原样透传。
2. **出站转发前**：对目标 URL 调 `validate_target`；3xx 响应对每跳调 `validate_redirect_chain`，钉住 `pinned` 地址防 DNS rebinding。
3. **幂等计费**：入账前用用户数据目录下的文件路径打开 `IdempotencyLedger`，`execute` 包裹扣费闭包；`NoKeyBilled` 走现网直接计费；`Conflict` 映射 409；`Replay` 直接回填缓存结果。
4. **入站中间件**：从连接 peer 与请求头填充 `CallerAccess`，`decide_access` 结果映射 200/401/403；管理路由 `admin_route=true`。
5. **请求体**：读取 body 前 `body_limit_for(endpoint)` 取上限，`check_body_size` 超限返回 `body_limit_envelope` 413。
6. **上游配置校验**：保存 provider base 时调 `reject_self_forwarding` 拦截指向自身监听端口的上游。
