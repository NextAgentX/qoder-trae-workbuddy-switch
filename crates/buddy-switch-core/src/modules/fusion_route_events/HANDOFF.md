# W6-E 交付交接：`fusion_route_events`（COMP-16 route-events 内核）

> 状态：内核层完成，harness 测试全绿；HTTP/Tauri/UI 接线与真实定时器未挂载（见末尾边界）。
> 上游锚点：Magpie 固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`
> - `internal/gateway/route_events.go`（全文 417 行）
> - `internal/gateway/route_events_test.go`（5 个测试全文）
> - `internal/usage/ledger.go`（`CanceledBy` / `StatusCanceled` / `AgentCanceled`）
> - `internal/gateway/usage_api.go`（`heldKey` / `refuseHeld`）、`internal/access/issue.go` `Limited()`、`internal/access/models.go` `Restricted()`

## 1. 文件清单（独占模块目录）

根目录：`/home/user/Doubao/chats/38412532716016421/work/wave5-drop/crates/buddy-switch-core/src/modules/fusion_route_events/`

| 文件 | 职责 |
|:--|:--|
| `mod.rs` | 模块根、子模块声明、三个跨层预览接口（`route_activity_preview` / `route_events_access_preview` / `route_replay_preview`） |
| `activity.rs` | `routeActivity` 字段白名单、`activityOf` 阶段/失败判定、`activityChange`、base36 编码、`CanceledBy` |
| `ringlog.rs` | 512 条环形缓冲、`epoch:seq` 游标、`after` 重放、snapshot、dropped 离流标记 |
| `access.rs` | 本机/LAN 共享/Key 启用/held（预算·模型·账号受限）纯函数门闸 |
| `stream.rs` | SSE 帧编码、`StreamSession` 时间步进状态机（心跳 15s、Key 复查 1s、重置/关停收尾） |

harness 目录：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w6-e/`（`Cargo.toml` + `src/lib.rs`，默认白名单依赖，未追加 codec）。

## 2. 公开 API 签名

### `activity.rs`
```rust
pub const PHASE_STARTED / PHASE_ATTEMPT / PHASE_RESPONDING / PHASE_TRY_DONE / PHASE_DONE / PHASE_DROPPED: &str
pub const STATUS_CANCELED: i32 = 499
pub const AGENT_CANCELED: &str = "the agent canceled the request"

pub struct TryInput { id, model, served: String, status: i32, millis: i64, ttft: i64, first_ms: i64, done: bool, error: String }
pub struct SeatInput { id, provider, model: String }
pub struct RouteInput { id: i64, time, agent: String, tries: Vec<TryInput>, order: Vec<SeatInput>, done: bool, status: i32, error: String, off_feed: bool, millis: i64 }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct RouteActivity { id, time, agent, provider, model: String, attempt: i32, fallback: bool, phase: String, status: i32, failed: bool, ms, ttft_ms: i64 }

pub fn canceled_by(status: i32, err: &str) -> bool
pub fn format_base36(n: u64) -> String
pub fn activity_of(r: &RouteInput) -> RouteActivity
pub fn activity_change(before: &RouteActivity, after: &RouteActivity) -> &'static str
```

### `ringlog.rs`
```rust
pub const ROUTE_EVENTS_KEEP: i64 = 512

pub struct RouteActivityEvent { cursor, kind: String, active: i32, route: RouteActivity }
pub enum AfterError { InvalidCursor, StaleOrForeignEpoch }
pub struct Snapshot { cursor: String, active: i32, routes: Vec<RouteActivity> }

pub struct RouteActivityLog { /* 私有字段 */ }
impl RouteActivityLog {
    pub fn new(epoch: impl Into<String>) -> Self
    pub fn new_random_epoch() -> Self
    pub fn epoch(&self) -> &str
    pub fn seq(&self) -> i64
    pub fn cursor(&self) -> String
    pub fn active(&self) -> i32
    pub fn upsert(&mut self, a: RouteActivity)
    pub fn drop_route(&mut self, id: &str)
    pub fn push_activity(&mut self, r: &RouteInput, kind: &str)
    pub fn note_dropped(&mut self, r: &RouteInput)
    pub fn after(&self, cursor: &str) -> Result<Vec<RouteActivityEvent>, AfterError>
    pub fn snapshot(&self) -> Snapshot
}
```

### `access.rs`
```rust
pub const KEY_HELD_CODE: &str = "gateway_key_held"
pub const KEY_READ_ONLY_CODE: &str = "gateway_key_read_only"
pub const ROUTE_EVENTS_REFUSED: &str = /* 上游 line 50 原文 */
pub const HELD_REFUSED: &str = /* 上游 line 227 原文 */

pub struct AccessParams { peer_is_loopback, shared_on_lan, key_present, key_enabled, key_read_only, key_held_budget, key_restricted_models, key_restricted_accounts: bool }
pub struct AccessDecision { allowed: bool, status: u16, code: Option<String>, message: String }

pub fn route_events_access(p: &AccessParams) -> AccessDecision
```

### `stream.rs`
```rust
pub const ROUTE_EVENTS_BEAT_MS: i64 = 15_000
pub const ROUTE_EVENTS_RECHECK_MS: i64 = 1_000
pub const ROUTE_SNAPSHOT_PATH: &str = "/v1/magpie/route-events/snapshot"
pub const ROUTE_EVENTS_PATH: &str = "/v1/magpie/route-events"
pub const SNAPSHOT_REQUIRED: &str = "snapshot_required"

pub fn encode_frame(event: &str, id: &str, data: &serde_json::Value) -> String
pub fn reset_frame() -> String

pub enum StreamOutput {
    Head,
    EventFrame(String),
    ResetRequired { snapshot_path: String },
    Close { reason: String },
}

pub struct StreamSession { /* 私有状态 */ }
impl StreamSession {
    pub fn new(cursor: String, now_ms: i64) -> Self
    pub fn with_timings(self, beat_ms: i64, recheck_ms: i64) -> Self
    pub fn cursor(&self) -> &str
    pub fn ended(&self) -> bool
    pub fn poll(&mut self, now_ms: i64, log: &RouteActivityLog, key_enabled: bool, gateway_stopping: bool) -> Vec<StreamOutput>
}
```

### `mod.rs` 预览接口
```rust
pub fn route_activity_preview(route_json: String) -> Result<serde_json::Value, String>
pub fn route_events_access_preview(params_json: String) -> serde_json::Value
pub fn route_replay_preview(history_json: String, after_cursor: String, append_json: String) -> serde_json::Value
```

## 3. 编译与测试结果

命令（全部经 `cargo-locked.sh` 全局 flock，裸 cargo 未使用）：

```bash
W5=/home/user/Doubao/chats/38412532716016421/work/w5-coord
bash "$W5/cargo-locked.sh" "$W5/harnesses/w6-e" w6-e test -- --test-threads=2
bash "$W5/cargo-locked.sh" "$W5/harnesses/w6-e" w6-e check --lib
```

- `test`：**67 passed, 0 failed, 0 ignored, 0 measured**，`cargo exited with code 0`。
  - 日志绝对路径：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w6-e-20261230-114905-37342.log`
- `check --lib`：exit 0，自有源码 0 warning（仅 harness 清单对未使用的 `base64/hmac/urlencoding` 产生 manifest unused-dependency 警告，按 COMMON-RULES-W6 §4 忽略）。
  - 日志绝对路径：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w6-e-20261230-114913-37704.log`
- 测试分布：access 13、activity 21、ringlog 15、stream 12、mod 预览 6。无 `todo!()` / `unimplemented!()` / 恒真断言。
- 依赖：仅默认白名单（serde / serde_json / sha2）；未用 chrono / tokio / rand / hex / regex / uuid / tempfile；base36、epoch 哈希、LCG 伪随机均为手写。

## 4. 上游逐项对账

### 4.1 活动结构与 `activityOf`（route_events.go 54–108）
- 字段与 `omitempty` 一一对应：`id/time/agent` 与 `attempt/fallback/phase` 无 skip；`provider/model/status/failed/ms/ttft_ms` 全部 `skip_serializing_if` 空/零/假。
- 阶段赋值顺序照源码：无 try → `started`；有 try → `attempt`；`ttft>0` → `responding`；`tr.done` → `attempt_done`；`r.done` → `done`（整体 status/ms 覆盖）。
- 模型取 `cmp.Or(tr.Served, tr.Model)`；TTFT 取 `cmp.Or(tr.TTFT, tr.firstMs)`。
- provider 只由 seat `id == tr.ID && model == tr.Model` 匹配得到；seat ID / Who（账号、Key 指纹）不进 JSON，测试断言序列化结果不含 seat 标识。
- 失败公式：try 阶段 `(error != "" || status >= 400) && !CanceledBy`；整体 `(status >= 400 || error != "") && !CanceledBy`。
- `CanceledBy`：仅 `status == 499 && error == "the agent canceled the request"`（ledger.go 57–68）。499 但其它错误串（如 magpie 自身超时）仍算失败。
- 错误文本零泄露：测试断言 `serde_json::to_string` 结果不含错误串、也不含 `error` 键。

### 4.2 `activityChange`（110–123）
- 顺序：`request_finished` → `attempt_started` → `attempt_finished` → `first_content` → 默认 `route_changed`。五个分支均有独立测试。

### 4.3 环形日志与游标（149–179）
- `epoch` 进程级标识；`seq` 初始 0，每次记录先 `seq++` 再写 `events[(seq-1)%512]`；事件游标 `epoch:seq`。
- `after(cursor)`：按第一个 `:` 切分，seq 必须可解析为 i64；`epoch` 必须相同；`0 <= n <= seq` 且 `n >= seq-512` 才返回。
  - 边界精确测试：`seq=600`，`after("ep:88")` 差 512 → 恰好 512 条（首 89、末 600）；`after("ep:87")` 差 513 → Err；`after("ep:600")` 空 `Ok`；`after("ep:601")` Err；foreign epoch Err；空串 / 无冒号 / 非数字 → `InvalidCursor`；负值 → `StaleOrForeignEpoch`。
- 上游 `after` 只返回一个 bool（格式错与过期不区分）；内核层拆成 `InvalidCursor` / `StaleOrForeignEpoch`，预览层两者都映射 `needsSnapshot: true`，与上游 handler 行为等价。
- snapshot：`{cursor, active, routes}`（251 行），在途路由由宿主经 `upsert/drop_route` 维护；`Done` / `offFeed` 路由不进快照（237–239 行语义由宿主调用点保证）。

### 4.4 dropped 离流（184–207）
- `noteActivity` 在 `r.offFeed` 时直接返回；`noteDropped` 强制 `phase=dropped`、`kind=request_dropped`，并置 `offFeed`；迟到的 Done 更新不再上推送、不进快照。测试覆盖该路径。

### 4.5 访问门闸（222–228 + 前置 Key 中间件）
- 裁决顺序：
  1. 非本机且未携带启用 Key → 401（无 Key / 失效或输错两种文案，照 `refusedKey` 1217–1226）；
  2. 非本机且未在 LAN 共享 → 403 `routeEventsRefused`（line 50 原文）；
  3. held Key（存在且启用，受预算 / 模型白名单 / 账号白名单任一限制）→ 403 `gateway_key_held` + `HELD_REFUSED`（line 227 原文）；
  4. 其余放行。read-only Key 可读本 feed，不构成拒绝。
- 13 个门闸测试覆盖：本机无 Key、本机 read-only、LAN 共享 full/read-only、LAN 无 Key 401、LAN 失效 Key 401、LAN 未共享 403、预算/模型/账号受限 Key 各 403、本机 held Key 仍 403、read-only 非 held 放行。

### 4.6 SSE 帧与流生命周期（259–405）
- 帧格式：`id` 非空先写 `id: <id>\n`，再 `event: <event>\ndata: <紧凑 JSON>\n\n`；heartbeat data 为 `{}`；reset data 为 `{"error":"snapshot_required","snapshot":"/v1/magpie/route-events/snapshot"}`。
- 游标失效：流已开始 → 发 `reset` 事件帧；尚未开始 → 409 等价的 `ResetRequired`（282–291 行）。
- Key 复查：有事件可发时按 `routeEventsRecheck = 1s` 节奏 `still.ok()`（窗口内沿用上次结论）；空闲流由心跳路径 `now()` 强制复查；Key 被关后空闲流最长保持 `routeEventsBeat = 15s`。
- 网关关停（`streamsEnding`）→ 流结束。
- 纯时间步进：`poll(now_ms, ...)` 不用真异步定时器，节奏可经 `with_timings` 覆盖便于测试边界。

## 5. 上游 5 个测试的镜像情况

| 上游测试 | 内核镜像 |
|:--|:--|
| `TestRouteEventsTold`（37–122） | access.rs 13 例：本机/LAN、full/read-only/held、401/403/200 与文案；未共享 LAN 拒绝 |
| `TestRouteEventsReplayAndRevocation`（193–254） | ringlog 重放连续/边界/foreign epoch；stream Key 关闭后按复查节奏/心跳收尾；旧游标与旧进程 epoch 走 reset/snapshot |
| `TestRouteEventsDroppedRouteGoes`（259–288） | `note_dropped` 置 `dropped`、迟到更新不上推送、不出现在快照 |
| `TestRouteEventsEndWithTheGateway`（292–309） | `gateway_stopping` 输入直接产出 `Close { streams_ending }` |
| `TestRouteEventsLiveFallback`（315–400） | fallback=true、attempt 增加、`attempt_started`/`first_content`/`request_finished` 变更类型；provider 只取匹配 seat，不泄露 seat ID；首内容 TTFT/responding 阶段 |

洪峰与重连测试（spec §3）：
- 窗口内 300 条洪峰：重连续传连续 101..400，无重复无遗漏（`ring_overwrite_keeps_window_contiguous` / `replay_after_reconnect_no_dup_no_gap`）。
- 700 条超窗洪峰：旧游标失效 → `needsSnapshot`；重拉 snapshot 对齐最新游标后再续推 50 条无缺口（`flood_beyond_window_requires_snapshot`）。
- 20 轮确定性 LCG 断连重连（每轮 1..480 条）：收到事件序列与理论序列完全相等，零丢失零重复（`twenty_random_reconnects_zero_loss_zero_dup`）。

## 6. 与 T4 台账 / 方案措辞的真实差异（诚实标注）

1. **held Key 的拒绝语义**：T4 台账/二手转述曾写成「模型受限 Key 按模型过滤事件」。上游固定 SHA 源码实际是：受预算（`Limited`）、模型受限（`Models` 非空）或账号受限（`Accounts` 非空）的 Key，**整条拒绝读取 route-events 与 snapshot**（403 `gateway_key_held`，文案指向 `/v1/magpie/usage/requests`），不在 feed 内做事件级模型过滤。内核按上游真实实现。
2. **超窗重连行为**：上游不是「断连后自动续推」——游标超出 512 窗口或来自旧进程时，已开始的流收一帧 `reset`（`snapshot_required`），未开始的请求直接 409；客户端必须重新拉 snapshot 拿到最新游标后再订阅。内核 `StreamSession` / `route_replay_preview` 照此产出 `ResetRequired` / `needsSnapshot`。
3. **401 vs 403 归属**：401（无 Key / Key 失效或输错）来自网关前置 Key 校验中间件，不在 `routeEventsAllowed` 函数内；内核把它显式建模为门闸第一档，便于预览接口返回完整裁决。
4. **epoch 生成**：上游用 `crypto/rand.Text()`；内核无 rand crate，用系统时间 + 进程 ID + 原子计数的 SHA-256 十六进制前缀替代，进程内唯一性与可测性等价。

## 7. 未完成边界（需宿主层接线，本轨道未做）

- 未挂载到 Wave 1 既有网关路由：`/v1/magpie/route-events/snapshot` 与 `/v1/magpie/route-events` 的 HTTP handler、SSE 写入与 flush、`Last-Event-ID` / `?after=` 解析、`Authorization` / `x-api-key` 解析均未接入；本模块只提供内核与预览接口。
- 未接 Tauri 命令/事件通道；`route_activity_preview` / `route_events_access_preview` / `route_replay_preview` 供接线调用，未挂前端。
- 未接真实 `trace`：在途路由表（快照输入）、`begin/update/drop` 钩子、Key 状态实时查询由宿主 trace 层注入；内核的 `upsert/drop_route` 与 `poll` 入参是对接点。
- 未改动 Wave 1 网关已挂载的 `fusion_gw_compat`；本模块为独立目录，合入主仓时仅需加一行 `pub mod fusion_route_events;`。
- 未做真机/外部活体验证、并发压测；时间边界测试均为纯 Rust 确定性步进。
- 未触碰其它模块目录（含 `fusion_release_crypto`），未执行任何 git 写操作。
