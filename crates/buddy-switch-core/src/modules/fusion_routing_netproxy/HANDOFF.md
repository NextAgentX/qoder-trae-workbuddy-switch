# H3 HANDOFF · `fusion_routing_netproxy`（路由策略执行 + netproxy 分流 + 地址别名迁移）

> 上游固定 SHA：magpie `1161d7fa77716470b9113980abd2404f0cfa0b2b`；cc-switch `c4c6674d53fcbe511d9880bd089f2ee062ab169a`。
> 本模块只交付 core 纯逻辑与规则匹配；Tauri command、server `/api`、前端 wrapper、系统代理真实读取/探测均由 MainAgent 接线。

## 1. 文件清单（独占目录内）

| 文件 | 行数 | 职责 |
|:--|--:|:--|
| `mod.rs` | 36 | 模块声明与公开 API 再导出 |
| `strategies.rs` | 1274 | MG-06-01：13 个非 Smart 策略纯选择引擎（含跨请求状态） |
| `netproxy.rs` | 808 | MG-08-01：代理 URL 解析 / 凭据脱敏 / NO_PROXY 匹配 / 分层分流决策 / reqwest 构建 |
| `region_aliases.rs` | 208 | MG-04-01：`regionAliases` / `movedEndpoints` 别名归一与端点迁移 |
| `preview.rs` | 175 | 供 MainAgent 跨层包装的 2 个纯函数入口 |
| `region_aliases_golden.json` | 21 | 上游 golden 表（`extract_golden.py` 提取，`include_str!` 嵌入） |
| `region_aliases_manifest.json` | 25 | golden 条目数 / 来源锚点清单 |

Harness（`target/agent-coord/verify-h3/`）：`Cargo.toml`（package `wbs_verify_h3`，独立 `[workspace]`）、`.cargo/config.toml`、`src/lib.rs`（`#[path]` 挂载本模块）、`extract_golden.py`（上游提取脚本）、`Cargo.lock`（从主仓复制锁版本）。

## 2. 公开 API 签名（从源码复制）

### 2.1 `strategies.rs`

```rust
pub const LOW_SHARE: f64 = 90.0;
pub const SPENT_SHARE: f64 = 98.0;
pub const SPENT_SHARE_ORDERED: f64 = 100.0;
pub const USAGE_LAPSING_MIN: f64 = 0.1;
pub const REF_TOKENS: i64 = 200;
pub const PROBE_EVERY: i32 = 5;
pub const ALIKE_RATIO: f64 = 1.1;
pub const SAME_COST_EPSILON: f64 = 1e-6;
pub const FRESH_PACE: f64 = 100.0 / (7.0 * 24.0);

pub enum StrategyError {
    UnknownStrategy(String),
    InvalidInput(String),
}

pub struct StrategyCandidate {
    pub id: String,
    pub weight: u32,
    pub priority: i32,
    pub active_requests: u64,
    pub used_units: f64,
    pub remaining_ratio: f64,
    pub reset_unix: Option<i64>,
    pub latency_ms: Option<f64>,
    pub cost_per_unit: f64,
    pub healthy: bool,
    // 上游 Seat 额外维度：lapsing / lapse_unix / free / free_plan / tps / upload_ms /
    // cache_cost / priced / window / tokens / resting / spent / learns / credits / first /
    // trial / lead / week_low / left_in / pace / untimed / meta（见源码字段注释）
    pub meta: BTreeMap<String, String>,
}

pub struct StrategyContext {
    pub now_unix_ms: i64,
    pub window_unix_ms: Option<i64>,
    pub strategy_name: Option<String>,
    pub params: BTreeMap<String, f64>,
}

pub enum StrategyKind {
    Order, Rotate, Usage, Pace, Weight, Free, Fast, Cheap,
    Drain, PaceDrain, Expiring, FreeCheap, Fit,
}

impl StrategyKind {
    pub const fn as_str(&self) -> &'static str;
    pub const ALL: [StrategyKind; 13];
    pub fn parse(name: &str) -> Result<StrategyKind, StrategyError>;
}

pub struct StrategySelector { /* rotate_cursor / swr / probe_n / probe_turns / drain_key / pacedrain_key */ }

impl StrategySelector {
    pub fn new() -> Self;
    pub fn pick(&mut self, strategy: &str, candidates: &[StrategyCandidate], ctx: &StrategyContext)
        -> Result<Option<usize>, StrategyError>;
    pub fn order(&mut self, strategy: &str, candidates: &[StrategyCandidate], ctx: &StrategyContext)
        -> Result<Vec<usize>, StrategyError>;
}
```

### 2.2 `netproxy.rs`

```rust
pub enum ProxyScheme { Http, Https, Socks5, Socks5h }

pub enum NetproxyError {
    InvalidScheme(String), MissingHost(String), InvalidPort(String),
    Parse(String), InvalidRule(String),
}

pub struct ProxySpec {
    pub scheme: ProxyScheme,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub raw: String,
}

impl ProxySpec {
    pub fn full_url(&self) -> String;
    pub fn redacted_url(&self) -> String;
}

pub fn parse_proxy_url(s: &str) -> Result<ProxySpec, NetproxyError>;
pub fn redact_proxy_url(raw: &str) -> String;

pub struct NoProxyMatcher { /* entries */ }
impl NoProxyMatcher {
    pub fn parse(list: &str) -> Self;
    pub fn matches(&self, host: &str, _port: Option<u16>) -> bool;
}

pub struct DomainProxyRule {
    #[serde(rename = "domainSuffix")] pub domain_suffix: String,
    #[serde(rename = "proxyUrl")]    pub proxy_url: String,
    #[serde(default)]                pub priority: i32,
}

pub enum DefaultProxyPolicy { Direct, FixedProxy(String), SystemProxy, InheritEnv }

pub struct ProxyEnvSnapshot {
    pub http_proxy: Option<String>,
    pub https_proxy: Option<String>,
    pub all_proxy: Option<String>,
    pub system_proxy: Option<String>,
}

pub struct ProxyDecision {
    pub direct: bool,
    pub proxy_url: Option<String>,          // 含真实凭据，仅连接层使用
    pub redacted_proxy_url: Option<String>, // 脱敏，展示/日志/API 用
    pub matched_rule: String,
    pub reason: String,
}

pub struct NetproxyRouter { /* rules / provider_rules / default_policy / no_proxy */ }
impl NetproxyRouter {
    pub fn new(rules: Vec<DomainProxyRule>, provider_rules: BTreeMap<String, String>,
               default_policy: DefaultProxyPolicy, no_proxy: NoProxyMatcher) -> Self;
    pub fn rules(&self) -> &[DomainProxyRule];
    pub fn decide(&self, target_url: &str, provider_id: Option<&str>, env: &ProxyEnvSnapshot)
        -> Result<ProxyDecision, NetproxyError>;
}

pub fn to_reqwest_proxy(spec: &ProxySpec) -> Result<reqwest::Proxy, NetproxyError>;
```

### 2.3 `region_aliases.rs`

```rust
pub const GOLDEN_JSON: &str = include_str!("region_aliases_golden.json");

pub struct MovedEndpointGolden {
    pub original: String,
    pub chat: String,
    pub responses: String,
    pub anthropic: String,
}

pub fn region_aliases_golden() -> &'static BTreeMap<String, BTreeMap<String, String>>;
pub fn moved_endpoints_golden() -> &'static [MovedEndpointGolden];
pub fn region_alias_count() -> usize;
pub fn moved_endpoint_count() -> usize;
pub fn normalize_region_alias(preset: &str, alias: &str) -> String;

pub struct EndpointMigration {
    pub original: String,
    pub resolved: String,
    pub moved: bool,
    pub matched_key: Option<String>,
}

pub fn migrate_moved_endpoint(url: &str) -> EndpointMigration;
```

### 2.4 `preview.rs`（跨层接线入口，见第 4 节）

```rust
pub const MAX_PREVIEW_CANDIDATES: usize = 1_000;
pub const MAX_PREVIEW_ROUNDS: i64 = 100;

pub fn strategy_pick_preview(strategy: Option<String>, candidates_json: Option<String>,
                             count: Option<i64>) -> Result<serde_json::Value, String>;
pub fn netproxy_decide_preview(target_url: Option<String>, rules_json: Option<String>,
                               no_proxy: Option<String>) -> Result<serde_json::Value, String>;
```

## 3. 上游事实锚点（行号依据）

### MG-06-01 · 13 个非 Smart 策略
- 策略名常量：`internal/provider/routing.go:27-79`（`order`/`rotate`/`usage`/`pace`/`weight`/`free`/`fast`/`cheap`/`drain`/`pace-drain`/`expiring`/`free-cheap`/`fit`）。
- 策略注册表：`internal/routes/strategies.go` `Builtin`（13 个非 Smart；`smart` 不在本层枚举内）。
- 阈值：`LowShare=90`、`lapsingMin=0.1`（`strategies.go:19-26`）；`SpentShare=98`（`internal/provider/codex_switch.go:185`）；`RefTokens=200`、`ProbeEvery=5`、`alike=1.1`（`internal/routes/fastest.go:62-71`）。
- SWRR 平滑加权：`internal/routes/round.go`（`cw += weight` 选最大后 `cw -= total`）。
- Fastest 中位 TPS / 估算：`fastest.go:159-169`、`214-222`。

### MG-08-01 · netproxy
- 裸 `host:port` 按 HTTP 代理：`internal/netproxy/netproxy.go:599-612`。
- 凭据脱敏（丢弃 userinfo，只留 scheme/host/port）：`netproxy.go:649-671`。
- NO_PROXY 规则（`*` 全绕过；逗号分隔；剥离端口与前导 `.`/`*`；精确域或 `.suffix` 子域；loopback 永不代理）：`netproxy.go:714-733`。
- 默认端口：http 80 / https 443 / socks5·socks5h 1080（`dial.go:54`、`group.go:255`）。

### MG-04-01 · 别名 / 端点迁移
- `regionAliases`：`internal/provider/presets.go:1178-1180`（`"tencent-cloud": {"enterprise": "plan"}`，1 条）。
- `movedEndpoints`：`presets.go:1171-1174`（2 条：`/plan/v3` → tokenhub 同路径；`/plan/anthropic` → tokenhub anthropic）。
- `RegionID` 归一（别名按 `strings.ToLower(id)` 查找，未命中原样返回）：`presets.go:1185-1190`。
- 迁移值取 `cmp.Or(chat, responses, anthropic)`：`presets.go:1198-1210`。

## 4. 推荐给 MainAgent 跨层包装的 2 个纯函数

1. **策略预览**（Tauri 建议名 `fusion_strategy_pick_preview`；server `POST /api/fusion-routing/strategy-preview`）：
   ```rust
   pub fn strategy_pick_preview(strategy: Option<String>, candidates_json: Option<String>,
                                count: Option<i64>) -> Result<serde_json::Value, String>
   ```
   返回 `{ strategy, sequence:[候选 id], indices:[下标], error: Option<String> }`；候选 ≤ 1000、轮次默认 8 上限 100；全新 `StrategySelector`，纯内存无副作用。

2. **代理分流预览**（Tauri 建议名 `fusion_netproxy_decide_preview`；server `POST /api/fusion-routing/netproxy-decide`）：
   ```rust
   pub fn netproxy_decide_preview(target_url: Option<String>, rules_json: Option<String>,
                                  no_proxy: Option<String>) -> Result<serde_json::Value, String>
   ```
   返回 `{ targetUrl, direct, matchedRule, redactedProxyUrl, reason }`；**只输出 `redactedProxyUrl`，绝不返回含密码的 `proxy_url`**。

## 5. 测试结果（亲自核对日志）

### 5.1 独立 harness（全绿，权威证据）

命令：
```
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs 'test --offline -- --test-threads=2' `
  -WorkDir 'D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\verify-h3' `
  -LockTimeoutSec 2400 -MinFreeMemMB 1100
```
- 结果：`test result: ok. 46 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`；进程 exit code **0**。
- 日志（out.log，已打开核对 `test result` 行，无 error / warning）：
  `D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-12728-20261230-092412-514.out.log`
- harness `cargo check --all-targets`：0 warning；`cargo test` 输出中本模块自有文件 0 warning。

### 5.2 正式 core 复核

- 非 test lib 编译：`cargo check --offline -p buddy-switch-core`，exit code **0**；日志
  `D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-17452-20261230-092516-720.out.log`（stdout）/ 同名 `.err.log`。
  该次仅有的 2 个 dead_code warning 位于他人模块 `usage_stats_pricing.rs:324`、`usage_stats_peak.rs:153`，errLog 中本模块匹配数为 0，**本模块 0 warning**。
- **正式 core `--lib` 过滤测试（已通过）**：
  命令：`cargo test --offline -p buddy-switch-core --lib fusion_routing_netproxy -- --test-threads=2`
  结果：`test result: ok. 46 passed; 0 failed; 0 ignored; 0 measured; 4298 filtered out`；进程 exit code **0**。
  日志：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-42624-20261230-092738-493.out.log`（2 条 LNK4099 PDB 链接提示来自 openssl_sys，非本模块代码；本模块自有文件 0 warning）。
- 备注：此前 09:01–09:14 三次被其他轨道半成品阻断的日志（`fusion_delta_patch/updater.rs:894`、`fusion_desktop_shell/display_shell.rs:275`、`fusion_delta_patch/codec.rs:442`）已随 H1/H2 修复解除，未改对方文件。

## 6. 验收对账表

### MG-06-01（挂 COMP-15；按规格实现 MG-06-01 本身，未动 COMP-15 其它端点）

| 子项 | 状态 | 依据 / 测试 |
|:--|:--:|:--|
| 枚举 13 个非 Smart 策略，规范名 + 别名可解析；未知名返回 `UnknownStrategy` | [x] 已完成并测试 | `all_thirteen_names_parse_and_roundtrip`；`preview_strategy_unknown_strategy_reports_error` |
| `order`：按配置顺序选首个可用项 | [x] 已完成并测试 | `order_picks_first_eligible_in_list_order` |
| `rotate`：游标步进取模回绕，跳过 unhealthy；三成员 10 轮精确序列 | [x] 已完成并测试 | `rotate_wraps_and_skips_unhealthy`、`rotate_three_members_wraps_ten_rounds` |
| `weight` SWRR：`[3,1]` → `0,0,1,0,0,0,1,0`；`[5,1,1]` 前 7 次 `0,0,1,0,2,0,0`；掉线成员恢复后重新参与 | [x] 已完成并测试 | `weight_three_to_one_sequence_matches_upstream`、`weight_five_to_one_to_one_full_period`、`weight_member_resting_returns_when_back` |
| `usage`：用量少者优先；临期积分 ≥ `lapsingMin=0.1` 越过宽裕低水位；常数 = 0.1 | [x] 已完成并测试 | `usage_picks_least_used_first`、`usage_urgent_lapsing_ahead_of_low_share`、`constants_match_upstream` |
| `pace`：按每小时剩余配额（pace）高者优先，带宽分组 | [x] 已完成并测试 | `pace_picks_highest_left_per_hour` |
| `free`：免费席位优先 | [x] 已完成并测试 | `free_first_prefers_free_seat` |
| `fast`：估算 TTFT + RefTokens/TPS，中位 TPS 兜底，带宽分组 | [x] 已完成并测试 | `fast_prefers_lowest_estimate` |
| `cheap`：有单价优先，单价升序，缓存单价次级 | [x] 已完成并测试 | `cheap_prefers_lowest_price_then_cache` |
| `drain`：粘席位直到耗尽再切下一位 | [x] 已完成并测试 | `drain_stays_on_seat_until_spent` |
| `pace-drain`：pace 排序后粘席位 | [x] 已完成并测试 | `pace_drain_picks_pace_winner_then_sticks` |
| `expiring`：免费席位按最早丢失时刻优先，付费 Smart 口径，耗尽置后 | [x] 已完成并测试 | `expiring_prefers_free_seat_soonest_lost` |
| `free-cheap`：免费按过期、付费按单价再按过期，耗尽置后 | [x] 已完成并测试 | `free_cheap_free_then_cheapest_paid` |
| `fit`：分组（lead/普通/耗尽）内窗口小者优先，未知窗口置后 | [x] 已完成并测试 | `fit_prefers_smallest_window_in_group` |
| 空候选 / 全部 unhealthy 返回 `Ok(None)`，不凭空挑不可用成员 | [x] 已完成并测试 | `empty_candidates_and_all_unhealthy_return_none` |
| 同一候选集下不同策略产出不同选择（证明未写成同一函数） | [x] 已完成并测试 | `distinct_strategies_differ_on_same_pool` |

### MG-08-01（挂 COMP-17）

| 子项 | 状态 | 依据 / 测试 |
|:--|:--:|:--|
| HTTP / HTTPS / SOCKS5 / SOCKS5h 解析；裸 host:port；IPv6 `[::1]`；默认端口 80/443/1080 | [x] 已完成并测试 | `parse_http_socks5_urls_and_default_ports`、`parse_ipv6_literal` |
| 拒绝非法 scheme（`file://`/`ftp://`）、缺 host、端口非数字 / 超 65535 | [x] 已完成并测试 | `reject_invalid_scheme_missing_host_bad_port` |
| 凭据脱敏：redacted URL 不含用户名/密码；原 `ProxySpec` 内部保留真实凭据 | [x] 已完成并测试 | `redacted_url_drops_credentials` |
| NO_PROXY：`*` 全绕过；精确域；子域边界（`notexample.com` / `example.com.evil.com` 不匹配）；CIDR v4/v6；loopback 恒绕过；空串 / 逗号 / 空白裁剪 | [x] 已完成并测试 | `no_proxy_star_matches_everything`、`no_proxy_exact_and_subdomain_boundary`、`no_proxy_cidr_v4_v6`、`no_proxy_loopback_always_bypassed` |
| 分流优先级：loopback → NO_PROXY → provider 规则 → 域名后缀规则 → 默认策略（固定/系统/环境变量） | [x] 已完成并测试 | `decision_priority_loopback_then_no_proxy_then_rule`、`provider_rule_overrides_default`、`default_policy_system_and_env_fallback`、`domain_rule_priority_and_longest_suffix` |
| `ProxyDecision` 自定义 `Debug`/`Display`：只打印脱敏 URL，不含密码原文 | [x] 已完成并测试 | `decision_debug_and_display_leak_no_password` |
| `to_reqwest_proxy`：socks5 / http 构建成功，含凭据设 Basic Auth；格式错误返回结构化错误 | [x] 已完成并测试 | `reqwest_proxy_builds_successfully` |
| 域名规则优先级 + 同优先级最长后缀；规则 `direct` 直连 | [x] 已完成并测试 | `domain_rule_priority_and_longest_suffix` |

### MG-04-01（挂 COMP-09）

| 子项 | 状态 | 依据 / 测试 |
|:--|:--:|:--|
| golden 表全量嵌入：1 条别名、2 条端点迁移，条目数与提取脚本一致 | [x] 已完成并测试 | `golden_counts_match_extraction` |
| 别名归一：golden 逐条对拍；大小写不敏感；未命中/未知 preset 原样返回 | [x] 已完成并测试 | `region_alias_full_golden_roundtrip`、`region_alias_miss_returns_original` |
| 端点迁移：golden 逐条对拍；大小写不敏感；未命中原样；anthropic 端点取 anthropic 目标 | [x] 已完成并测试 | `moved_endpoint_full_golden_roundtrip`、`moved_endpoint_case_insensitive_match`、`moved_endpoint_miss_returns_original`、`anthropic_only_endpoint_maps_to_anthropic` |

## 7. 与模型文字描述 / 规格措辞的差异（如实记录）

1. **NO_PROXY 端口条目**：规格措辞为「`example.com:8443` 仅端口相等绕过」；上游 `noProxy`（`netproxy.go:724`）先 `SplitHostPort` 剥离端口并**忽略端口**，只按 host 匹配。本实现对齐上游（端口参数保留在 `matches(host, _port)` 签名但不参与判定），未做端口敏感匹配。
2. **前导点域名**：上游把前导 `.` 剥离后再按精确域 / `.suffix` 匹配，即 `.example.com` 同时匹配根域与子域；本实现一致。
3. **`movedEndpoints` 预设护栏**：上游仅对内置预设官方地址做迁移（`p.Preset` 非空且为内置预设，`presets.go:1198-1210`）；本模块只做 URL 层查找，**预设身份护栏由调用层**（provider 加载/校验侧）决定是否套用。
4. **Smart 策略**：`smart` 不在本层 13 个枚举内；传入 `smart` 走 `UnknownStrategy`，与上游「Smart 由独立模块计算」的边界一致。

## 8. 未完成边界 / 接线建议

- [ ] **未挂载** Tauri command、server `/api` 路由、前端 TS wrapper、demo（MainAgent 统一接线；本模块不碰 `src-tauri/`、`server/`、`src/`）。
- [ ] **未做** 真实系统代理读取（Windows 注册表 / macOS scutil / 环境变量探测）与探测轮询；`ProxyEnvSnapshot` 由调用方注入，`SystemProxy` 策略只在快照提供 `system_proxy` 时走代理。
- [ ] **未做** 代理连通性探测 / 健康检查 / 代理池故障转移（属连接层，不在本层规则引擎范围）。
- [ ] **未做** 策略参数旋钮（带宽比例等）的外部配置注入；`StrategyContext.params` 已预留字段。
- [x] 正式 core `--lib` 过滤单测已通过：46 passed / 0 failed（见 5.2）；harness 46 个用例同样全绿。
- 接线建议：`strategy_pick_preview` / `netproxy_decide_preview` 均为纯内存函数，可直接在 Tauri command 与 server handler 内同步调用；若后续接入文件/网络 IO，再放入 `spawn_blocking`。
