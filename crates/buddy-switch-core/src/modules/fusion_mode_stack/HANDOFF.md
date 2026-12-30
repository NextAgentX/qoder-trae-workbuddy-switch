# W5-A 交付交接：`fusion_mode_stack`（COMP-02 Stack 叠加引擎与模式切换/崩溃恢复基础内核）

- 轨道 tag：`w5-a`
- staging 模块根：`/home/user/Doubao/chats/38412532716016421/work/wave5-drop/crates/buddy-switch-core/src/modules/fusion_mode_stack/`
- harness：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w5-a/`（`#[path]` 指向 staging `mod.rs`，与兄弟轨道零耦合）
- 上游只读根（固定 SHA `c4c6674d53fcbe511d9880bd089f2ee062ab169a`）：
  `<CC> = /home/user/Doubao/chats/38412532716016421/work/fusion-w5-upstream/cc-switch-c4c6674d53fcbe511d9880bd089f2ee062ab169a`
- 移植来源：`<CC>/src-tauri/src/mode/` 下 `stack.rs`、`state.rs`、`contract.rs`、`operation.rs`，
  以及 `controller.rs` 的状态分支语义（契约摘要未变不重写、退出代理按 Contract 记录还原、路由与直连指针独立）。

## 1. 文件清单

| 文件 | 职责 | 上游依据（相对路径） |
|:--|:--|:--|
| `mod.rs` | 模块入口、子模块声明、对外 re-export、`MODULE_VERSION` | `src-tauri/src/mode/mod.rs` |
| `model.rs` | `AppType`/`Provider`/`ProviderMeta`/`StackModelEntry`/`DesktopModelRoute`；marker/slug/env/sha256/digest 工具 | `src-tauri/src/provider.rs`、`src-tauri/src/live/engine.rs`、`src-tauri/src/live/project/claude.rs` |
| `state.rs` | 全量 serde 状态模型：`LiveState`/`Mode`/`Contract`/`ModeState`/`Written`/`StackRoleTarget`/`StackRoleBindings`/`StackState`/`AppLiveState`/`Pending`/`PendingFile`/`PendingTarget`；版本与 JSON 解析 | `src-tauri/src/mode/state.rs` |
| `contract.rs` | 契约摘要 key 纯函数（claude/gemini/grok/agy/claude-desktop） | `src-tauri/src/mode/contract.rs` |
| `fs.rs` | `FileStore` trait；`InMemoryFs`；`TempDirFs`（RAII Drop 清理，无 `tempfile` crate）；状态文件读写 | `src-tauri/src/mode/operation.rs` 的 read/stage/commit 依赖 |
| `operation.rs` | 中断恢复决策：`FilePlan`/`Pending` 持久化、`run`/`recover`/`recover_before_write`/`recover_on_startup`/`apply_target`；故障注入点 `CrashPoint` | `src-tauri/src/mode/operation.rs` |
| `stack.rs` | Stack 叠加引擎：key 分配、编码/解码、Claude/Codex/AGY/Desktop 模型列表、角色绑定/候选、`resolve`/`Resolved`/`StackMiss`、成员与发布过滤 | `src-tauri/src/mode/stack.rs` |
| `switch.rs` | `ModeControllerCore`：Direct/Route/Stack 三态切换、契约比对、启动恢复、客户端配置注入 trait | `src-tauri/src/mode/controller.rs` 状态分支 |
| `scripts/`、`data/` | 预留抽取脚本/golden 数据目录（本内核规则全部内嵌在 Rust 测试，无外部数据文件） | — |

## 2. 公开 API 签名（从源码原样复制）

### `model.rs`

```rust
pub const ONE_M_MARKER: &str = "[1m]";
pub const CLAUDE_DEFAULT_WINDOW: u64 = 200_000;

pub enum AppType { Claude, ClaudeDesktop, Codex, Gemini, GrokBuild, Agy }
impl AppType {
    pub fn as_str(self) -> &'static str;
    pub fn from_str(id: &str) -> Option<Self>;
}

pub fn sha256_hex(bytes: &[u8]) -> String;
pub fn digest(bytes: Option<&[u8]>) -> Option<String>;
pub fn env_string<'a>(env: &'a Map<String, Value>, key: &str) -> Option<&'a str>;
pub fn has_one_m_marker(model: &str) -> bool;
pub fn strip_one_m_suffix_for_upstream(model: &str) -> &str;
pub fn slug(text: &str) -> String;
pub fn is_custom_icon(icon: &str) -> bool;

pub struct StackModelEntry { pub model: String, pub display_name: Option<String>, pub one_m: bool }
pub struct DesktopModelRoute { pub model: String, pub label_override: Option<String>, pub supports_1m: Option<bool> }
pub struct ProviderMeta { pub stack_models: Option<Vec<StackModelEntry>>, pub desktop_routes: Vec<DesktopModelRoute> }
pub struct Provider { pub id: String, pub name: String, pub icon: Option<String>, pub category: Option<String>,
                      pub settings_config: Value, pub meta: Option<ProviderMeta> }
impl Provider { pub fn new(id: impl Into<String>, name: impl Into<String>, settings_config: Value) -> Self;
                pub fn env(&self) -> Option<&Map<String, Value>>; }
```

### `state.rs`

```rust
pub const STATE_VERSION: u32 = 1;
pub enum StateError { InvalidJson(String), UnsupportedVersion(u32) }

pub struct LiveState { pub version: u32, pub apps: BTreeMap<String, AppLiveState>, pub extra: Map<String, Value> }
impl LiveState {
    pub fn from_json_str(text: &str) -> Result<Self, StateError>;
    pub fn check_supported_version(&self) -> Result<(), StateError>;
    pub fn to_json_string(&self) -> Result<String, StateError>;
    pub fn to_json_pretty(&self) -> Result<String, StateError>;
    pub fn prune_empty(&mut self);
}

pub enum Mode { Direct, Proxy }
pub struct Contract { pub version: u32, pub key: String, pub exclusive: Map<String, Value> }
pub struct ModeState { pub mode: Option<Mode>, pub attached: bool, pub proxy_route: Option<String>, pub contract: Option<Contract> }
impl ModeState { pub fn is_proxy(&self) -> bool; pub fn routes_to(&self, id: &str) -> bool; }
pub struct Written { pub tables: Vec<String>, pub extra: Map<String, Value> }
pub struct StackRoleTarget { pub provider_id: String, pub model_id: String }
pub struct StackRoleBindings { pub haiku: Option<StackRoleTarget>, pub sonnet: Option<StackRoleTarget>,
                               pub opus: Option<StackRoleTarget>, pub fable: Option<StackRoleTarget> }
pub struct StackState { pub enabled: bool, pub members: Vec<String>, pub keys: BTreeMap<String, String>,
                        pub role_bindings: StackRoleBindings, pub extra: Map<String, Value> }
pub struct AppLiveState { pub mode: Option<Mode>, pub attached: bool, pub proxy_route: Option<String>,
                          pub contract: Option<Contract>, pub written: Option<Written>,
                          pub pending: Option<Pending>, pub stack: StackState, pub extra: Map<String, Value> }
pub struct Pending { pub op: String, pub files: Vec<PendingFile>, pub target: PendingTarget, pub published: bool }
pub struct PendingFile { pub path: PathBuf, pub pre: Option<String>, pub planned: Option<String>, pub staged: Option<PathBuf> }
pub struct PendingTarget { pub pointer: Option<String>, pub state: Option<ModeState>, pub written: Option<Written>,
                           pub stack: Option<StackState>, pub extra: Map<String, Value> }
pub mod op { pub const SWITCH/APPLY/ENTER/EXIT/DETACH/ATTACH/ROUTE/STACK/CATALOG: &str }
```

### `contract.rs`

```rust
pub const CONTRACT_VERSION: u32 = 1;
pub fn claude(env: &Map<String, Value>, exclusive: &Map<String, Value>, top: &Map<String, Value>) -> Contract;
pub fn gemini(projection: &Value) -> Contract;
pub fn grok(projection: &Value) -> Contract;
pub fn agy(top: &Map<String, Value>) -> Contract;
pub fn claude_desktop(profile: &Value) -> Contract;
```

### `fs.rs`

```rust
pub const STATE_FILE_NAME: &str = "live-state.json";
pub enum StoreError { Io(String) }
pub trait FileStore: Send + Sync {
    fn read(&self, path: &Path) -> Result<Option<Vec<u8>>, StoreError>;
    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), StoreError>;
    fn remove(&self, path: &Path) -> Result<(), StoreError>;
    fn debug_dump(&self) -> Vec<(PathBuf, Vec<u8>)>;
}
pub struct InMemoryFs;
pub struct TempDirFs; // 内部 TempDirGuard 在 Drop 时递归删除沙箱目录
pub fn read_live_state(store: &dyn FileStore) -> Result<LiveState, StateError>;
pub fn write_live_state(store: &dyn FileStore, state: &LiveState) -> Result<(), StoreError>;
pub fn read_live_state_value(store: &dyn FileStore) -> Result<Option<Value>, StateError>;
```

### `operation.rs`

```rust
pub enum OpError { Store(String), Conflict(String), Message(String) }
pub enum RecoveryOutcome { Discarded, RolledForward, RolledForwardExcept { paths: Vec<PathBuf> }, Abandoned { paths: Vec<PathBuf> } }
pub struct FilePlan { pub path: PathBuf, pub pre: Option<String>, pub planned: Option<String>, pub planned_bytes: Option<Vec<u8>> }
pub enum CrashPoint { BeforePending, BeforePublish, Published(usize), BeforeCommit }
pub type CommitTarget<'a> = &'a dyn Fn(&PendingTarget) -> Result<(), OpError>;

pub fn recover(state: &mut LiveState, store: &dyn FileStore, app: &str, commit_target: CommitTarget<'_>)
    -> Result<Option<RecoveryOutcome>, OpError>;
pub fn run(state: &mut LiveState, store: &dyn FileStore, app: &str, op: &str, plans: &[FilePlan],
           target: PendingTarget, commit_target: CommitTarget<'_>, crash: Option<CrashPoint>) -> Result<(), OpError>;
pub fn pending_published(state: &LiveState, app: &str) -> Option<bool>;
pub fn has_pending(state: &LiveState, app: &str) -> bool;
pub fn recover_before_write(state: &mut LiveState, store: &dyn FileStore, app: &str) -> Result<(), OpError>;
pub fn recover_on_startup(state: &mut LiveState, store: &dyn FileStore,
                          commit: &dyn Fn(&str, &PendingTarget) -> Result<(), OpError>)
    -> Vec<(String, Result<RecoveryOutcome, OpError>)>;
pub fn apply_target(state: &mut LiveState, app: &str, target: &PendingTarget);
```

### `stack.rs`

```rust
pub trait ProviderRegistry: Send + Sync { fn get(&self, app: AppType, id: &str) -> Option<Provider>; }

pub fn allocate_key(stack: &mut StackState, provider: &Provider) -> String;
pub fn encode(app: AppType, key: &str, model: &str, one_m: bool) -> String;
pub enum Decoded<'a> { Stack { key: &'a str, model: &'a str, one_m: bool }, Code(&'a str), Plain, Malformed }
pub fn decode<'a>(app: AppType, id: &'a str) -> Decoded<'a>;

pub struct StackModel { pub id: String, pub upstream: String, pub name: String, pub display_name: String,
                       pub description: String, pub one_m: bool, pub window: u64 }
pub fn claude_models(key: &str, provider: &Provider) -> Vec<StackModel>;
pub fn codex_model_ids(key: &str, provider: &Provider) -> Vec<String>;
pub mod agy_unpublished { pub const CANNOT_ROUTE/WIRE_PROTOCOL/NO_MODELS: &str }
pub fn row_wire_protocol(settings: &Value) -> &'static str;
pub fn agy_can_route(provider: &Provider) -> bool;
pub fn agy_unpublished_reason(provider: &Provider, route_protocol: Option<&str>) -> Option<&'static str>;
pub fn split_effort_label(name: &str) -> (&str, &str);
pub fn agy_models(key: &str, provider: &Provider, route_protocol: Option<&str>) -> Vec<Value>;
pub fn agy_published(members: &[Member], route_protocol: Option<&str>) -> Vec<Value>;
pub struct DesktopStackModel { pub id: String, pub upstream: String, pub label: String,
                               pub provider_name: String, pub supports_1m: bool }
pub fn desktop_models(key: &str, provider: &Provider) -> Vec<DesktopStackModel>;
pub fn desktop_published(members: &[Member]) -> Vec<DesktopStackModel>;
pub fn display_name(model: &str, provider_name: &str) -> String;
pub fn model_description(model: &str, window: u64) -> String;
pub fn provider_model_description(provider_name: &str, model: &str, window: u64) -> String;

pub struct Member { pub provider: Provider, pub key: String, pub route: bool,
                    pub model_ids: Vec<String>, pub unpublished: Option<&'static str> }
pub fn route_protocol(registry: &dyn ProviderRegistry, app: AppType, route: Option<&str>) -> Option<&'static str>;
pub fn members(registry: &dyn ProviderRegistry, app: AppType, stack: &StackState, route: Option<&str>) -> Vec<Member>;
pub fn is_published(member: &Member) -> bool;
pub fn published_members(registry: &dyn ProviderRegistry, app: AppType, stack: &StackState, route: Option<&str>) -> Vec<Member>;
pub fn claude_published(members: &[Member]) -> Vec<StackModel>;
pub fn claude_tier_defaults(members: &[Member]) -> BTreeMap<&'static str, StackModel>;
pub fn role_target<'a>(bindings: &'a StackRoleBindings, role: &str) -> Option<&'a StackRoleTarget>;
pub fn claude_role_candidate(members: &[Member], target: &StackRoleTarget) -> Option<StackModel>;
pub enum StackMiss { StackOff, Unknown, Removed, Deleted, CannotRoute, WireProtocol }
pub struct StackTarget { pub provider: Provider, pub upstream_model: String, pub original_model: String }
pub enum Resolved { Plain, Hit(Box<StackTarget>), Miss(StackMiss) }
pub fn in_stack_mode(state: &LiveState, app: &str) -> bool;
pub fn resolve(registry: &dyn ProviderRegistry, state: &LiveState, app: AppType, model: &str) -> Resolved;
```

### `switch.rs`

```rust
pub trait ClientStore: Send + Sync { fn read(&self, app: &str) -> Value; fn write(&self, app: &str, value: &Value); }
pub struct CoreConfig { pub proxy_url: String, pub proxy_token: String }
pub struct MemoryClientsMut;
pub struct CoreSnapshot { pub pointers: BTreeMap<String, String> }

pub struct ModeControllerCore<R, C>;
impl<R: ProviderRegistry, C: ClientStore> ModeControllerCore<R, C> {
    pub fn load(store: Box<dyn FileStore>, registry: R, clients: C, config: CoreConfig, snapshot: CoreSnapshot) -> Result<Self, OpError>;
    pub fn new(store: Box<dyn FileStore>, registry: R, clients: C, config: CoreConfig, pointers: BTreeMap<String, String>) -> Self;
    pub fn state(&self) -> &LiveState;
    pub fn client_value(&self, app: &str) -> Value;
    pub fn enter_proxy(&mut self, app: &str, route_id: &str, stack: Option<&[String]>) -> Result<(), OpError>;
    pub fn exit_proxy(&mut self, app: &str) -> Result<(), OpError>;
    pub fn set_route(&mut self, app: &str, route_id: &str) -> Result<bool, OpError>;
    pub fn recover_on_startup(&mut self) -> Vec<(String, Result<RecoveryOutcome, OpError>)>;
    pub fn has_pending(&self, app: &str) -> bool;
    pub fn store_dump(&self) -> Vec<(PathBuf, Vec<u8>)>;
}
```

## 3. 主仓挂载方式

合入 `buddy-switch-core` 时在模块入口新增一行即可，本轨道不改动 Wave 1 `fusion_cfg_env`：

```rust
pub mod fusion_mode_stack;
```

后续由 `fusion_cfg_env`（或主控制器）调用本内核；供应商注册表与客户端配置经 `ProviderRegistry` / `ClientStore` / `FileStore` trait 注入。

## 4. 测试与编译证据

### 命令（全程走加锁脚本，未裸跑 cargo/rustc）

```bash
bash /home/user/Doubao/chats/38412532716016421/work/w5-coord/cargo-locked.sh \
  /home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w5-a \
  w5-a test -- --test-threads=2
```

### 最终绿测日志（`cargo test`）

- 日志绝对路径：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w5-a-20261230-113923-25686.log`
- `test result` 原文：
  ```
  running 84 tests
  test result: ok. 84 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
  running 0 tests
  test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
  ```
- 退出码原文：`[cargo-locked] cargo exited with code 0 in 1s`
- 日志内 `warning:` 计数：`0`；`error:` 计数：`0`。

### 非测试库编译日志（`check --lib`）

- 日志绝对路径：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w5-a-20261230-113933-26151.log`
- 退出码原文：`[cargo-locked] cargo exited with code 0 in 1s`
- 日志内 `warning:` 计数：`0`；`error:` 计数：`0`。

### 测试分布（共 84 个真实测试，0 failed）

| 文件 | 测试数 |
|:--|--:|
| `model.rs` | 5 |
| `state.rs` | 9 |
| `contract.rs` | 6 |
| `fs.rs` | 4 |
| `operation.rs` | 9 |
| `stack.rs` | 38 |
| `switch.rs` | 13 |
| **合计** | **84** |

### 白名单合规

- 依赖仅使用 `serde`、`serde_json`、`sha2`；harness `Cargo.toml` 已移除未使用的 `hmac`/`base64`/`urlencoding`（白名单内，可在主仓按需加回）。
- 未引入 `hex`/`tempfile`/`regex`/`tokio`/`chrono`/`uuid`/`rand`/`dirs`/`rusqlite`/`reqwest`；临时目录由 `TempDirGuard` RAII Drop 清理；状态模型内不持久化时间戳。
- 无 `todo!()`/`unimplemented!()`/空断言。

## 5. 上游 golden 用例对照表

### 5.1 `mode_tests.rs` 切换/状态/恢复 golden（≥8 组，上游函数名 → 本模块测试函数名）

| 上游函数（`controller/mode_tests.rs`） | 上游行号 | 本模块测试函数（`switch.rs`） | 覆盖点 |
|:--|--:|:--|:--|
| `entering_and_leaving_proxy_mode_only_touches_key_and_exclusive_fields` | 165 | `enter_exit_proxy_restores_direct_and_keeps_route` | 进出代理：直连配置还原、路由记录保留 |
| `a_route_switch_with_the_same_contract_leaves_the_client_file_alone` | 296 | `same_contract_route_switch_skips_client_write` | 契约摘要相同不重写客户端文件 |
| `the_route_providers_exclusive_fields_follow_the_contract` | 340 | `exclusive_fields_follow_contract_and_are_removed_on_exit` | 独有字段随代理写入，退出按契约删除 |
| `the_proxy_route_is_independent_of_the_direct_pointer` | 376 | `proxy_route_is_independent_of_direct_pointer` | 代理路由与直连指针互相独立 |
| `a_crash_at_any_step_is_finished_or_discarded_on_startup` | 784 | `crash_at_pending_is_discarded_on_startup`、`crash_after_publish_is_rolled_forward_on_startup` | 未发布意图丢弃；已发布意图前滚 |
| `a_crash_while_leaving_proxy_mode_is_finished_on_startup` | 825 | `crash_while_leaving_proxy_is_finished_on_startup` | 退出代理中途崩溃，启动补完 |
| `startup_moves_legacy_takeover_state_over_to_the_modes` | 852 | `legacy_state_import_roundtrips_and_keeps_extra` | 上游 live-state.json 导入，未知顶层字段保留 |
| `gemini_proxy_contract_keeps_the_other_env_lines` | 913 | `gemini_proxy_contract_keeps_other_env_lines` | 代理契约保留路由供应商其余 env 行 |

附加内核测试（非上游单测名，属 COMP-02 验收 1/2 直接验证）：

| 本模块测试函数 | 覆盖点 |
|:--|:--|
| `two_hundred_deterministic_switches_leave_no_pending` | 三模式 LCG 确定性互切 200 次，无悬挂 pending，配置与契约一致 |
| `crash_midway_rebuilds_from_disk_and_recovers` | 写第 1/2/3 个目标后崩溃，销毁实例、从 live-state.json 重建、`recover_on_startup` 恢复一致 |
| `user_changed_exclusive_value_is_kept_on_exit` | 退出代理时只删值仍等于契约记录的键；用户改过的新值保留 |
| `stack_members_get_permanent_keys` | Stack 成员 key 一经分配永久归属 |

### 5.2 `stack.rs` 规则/编码对拍（38 组，上游同源断言）

上游 `src-tauri/src/mode/stack.rs` 文件内纯规则测试对应的本模块 `stack.rs::tests` 分组：

| 上游测试主题 | 本模块对应测试 |
|:--|:--|
| `keys_come_from_the_icon_then_the_name` | `keys_come_from_the_icon_then_the_name` |
| `a_key_stays_with_its_provider_forever` | `a_key_stays_with_its_provider_forever` |
| `claude_ids_round_trip` | `claude_ids_round_trip` |
| `codex_ids_round_trip` | `codex_ids_round_trip`、`codex_model_ids_use_catalog_and_dedupe`、`codex_model_ids_handle_catalog_object_entries` |
| AGY id 双连字符与 effort 标记 | `agy_ids_round_trip_and_keep_effort_marker` |
| `plain_ids_and_other_apps_are_not_decoded` | `plain_ids_and_other_apps_are_not_decoded` |
| `reserved_ids_that_do_not_split_are_malformed` | `reserved_ids_that_do_not_split_are_malformed` |
| Desktop 六位数字固定散列（`claude-fable-ccs-473908`） | `desktop_encode_is_six_digit_code_and_stable` |
| Desktop 解码 1M 行与非六位拒绝 | `desktop_decode_takes_1m_row_and_rejects_non_six_digits` |
| `claude_rows_publish_each_model_once` | `claude_rows_publish_each_model_once` |
| `the_description_names_the_upstream_model_and_its_window` | `description_names_upstream_model_and_window` |
| `an_emptied_list_publishes_nothing_and_an_unset_one_follows_the_mapping` | `emptied_list_publishes_nothing_and_unset_follows_mapping` |
| `a_stack_model_list_replaces_the_mapping` | `stack_model_list_replaces_the_mapping` |
| AGY 不可发布原因分类 | `agy_unpublished_reason_classifies_cases`、`agy_can_route_rejects_official_ca_and_keyless` |
| AGY 模型条目前缀与显示名 | `agy_models_encode_prefix_and_effort_variant`、`agy_published_skips_the_route_member` |
| Desktop 模型去重与 1M 标记 | `desktop_models_dedupe_and_label_with_provider_name`、`desktop_published_dedupes_and_marks_1m` |
| effort 档位剥离 | `split_effort_label_strips_known_suffix` |
| 角色绑定取值 | `role_target_maps_each_tier`、`role_target_returns_none_for_unbound_role` |
| 1M 标记候选匹配 | `claude_role_candidate_matches_bare_model_without_1m` |
| 显示名/说明拼装 | `display_name_combines_model_and_provider`、`provider_model_description_trims_blank_provider_name` |
| Stack 模式判定/路由协议/发布判定 | `in_stack_mode_requires_proxy_and_enabled_stack`、`route_protocol_is_only_agy`、`member_is_published_by_route_or_model_ids`、`published_members` 两组 |
| 解析：普通模型不读状态；坏 id 判 Unknown | `resolve_plain_does_not_touch_state`、`resolve_malformed_is_unknown` |
| 成员顺序与默认路由 | `stack_members_keep_member_order`、`unpublished_members_are_filtered_from_published` |
| 纯兜底规则 | `claude_models_empty_env_publishes_nothing`、`codex_top_level_model_parses_quoted_and_bare`、`row_wire_protocol_defaults_to_genai`、`tier_aliases_and_model_keys_are_stable` |

## 6. COMP-02 子项完成度与未接边界

### 6.1 本层基础实现已完成并测试（84 测试全绿）

1. **state.rs 全量状态模型**：`LiveState`（`version`/`apps`/`#[serde(flatten)] extra`）、`Mode`（`direct`/`proxy` 小写）、`Contract`（摘要 key + `exclusive`）、`ModeState`、`Written`、`StackRoleTarget`/`StackRoleBindings`（camelCase）、`StackState`、`AppLiveState`、`Pending`/`PendingFile`/`PendingTarget`；`from_json_str`/`check_supported_version`/`to_json_string`；损坏 JSON 与非支持版本结构化报错；未知字段保留。
2. **stack.rs 叠加规则**：永久 key 分配、Claude/Codex/AGY/Desktop 模型列表生成、1M 标记与窗口、模型去重、AGY 不可发布原因（cannotRoute/wireProtocol/noModels）、角色绑定与候选、`encode`/`decode` round-trip 与损坏拒绝、`resolve`/`Resolved`/`StackMiss`、成员顺序与发布过滤。
3. **operation.rs 中断恢复层**：`FileStore` 注入 trait + `InMemoryFs`/`TempDirFs`；`run`/`recover`/`recover_before_write`/`recover_on_startup`/`apply_target`；覆盖：未发布意图丢弃（含被外部改动时 Abandoned）、已发布意图前滚、外部改动跳过（RolledForwardExcept）、半写临时文件清理、commit 后清 pending、损坏/未知版本 fail-closed。
4. **三态切换内核**：Direct / Route(Proxy) / Stack 切换；契约摘要相同不重写客户端文件；退出代理按 Contract 记录删除独有字段（用户改过的值保留）；路由与直连指针独立；200 次确定性互切无悬挂 pending；三种崩溃点重建恢复一致。
5. **live-state.json 导入兼容**：版本合法、`extra` 保留、导入后 mode/stack/pending 与源一致；8 组上游 golden 场景改写为 Rust 测试。

### 6.2 尚未接主仓的边界（诚实标注，未夸大）

- **数据库/设置持久化链路**：上游 `provider_in_use`/直连供应商指针存 settings/DB；本内核由调用方经 `CoreSnapshot.pointers` 注入，`ProviderRegistry` trait 提供成员行；未接主仓 DB 读写。
- **真实代理服务/中继**：代理地址与占位 Token 由 `CoreConfig` 注入；本内核不启动本地代理、不转发请求，`proxy_env` 只做投影。
- **controller.rs 视图层**：`RouteSwitchResult`/`RouteSwitchKind`/`AppModeView`/`reject_unsupported_official` 等面向 UI 的分支与消息未完整移植；`current.rs` 的直连供应商查询未移植。
- **Desktop/AGY 的 DB 集成测试**：上游 `mode_tests.rs` 中依赖内存 DB、`DeviceStore` 的集成场景未逐组移植；对应的纯规则/编码/恢复决策已在本模块覆盖。
- **客户端配置文件落盘**：真实文件路径、文件权限（0600 语义）与各客户端格式（config.toml 等）由主仓 `FileStore`/`ClientStore` 实现层保证；本层只读写 JSON 抽象内容。
- **`claude_tier_defaults`/`claude_role_models` 的完整 UI 绑定链路**：纯函数已实现并配基础测试，档位选择的会话级状态由主仓接入。

## 7. 与 Wave 1 `fusion_cfg_env` 的关系

本模块是独立完整的 Stack 叠加与恢复引擎，不依赖 `fusion_cfg_env`。合入时新增一行 `pub mod fusion_mode_stack;`；后续 `fusion_cfg_env` 可调用本内核的 `ModeControllerCore`/`stack::resolve` 等纯逻辑，本轨道未修改 `fusion_cfg_env`。
