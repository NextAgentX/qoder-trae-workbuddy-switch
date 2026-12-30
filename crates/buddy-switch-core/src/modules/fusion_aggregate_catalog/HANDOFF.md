# HANDOFF — Wave 6 轨道 B：`fusion_aggregate_catalog`（COMP-14 / CC-PRX-10）

- 上游固定 SHA：cc-switch `c4c6674d53fcbe511d9880bd089f2ee062ab169a`（只读，未修改）。
- staging 模块目录：`/home/user/Doubao/chats/38412532716016421/work/wave5-drop/crates/buddy-switch-core/src/modules/fusion_aggregate_catalog/`
- harness 目录：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w6-b/`
- harness tag：`w6-b`；未加 `--with-codec`；依赖仅白名单 serde/serde_json/sha2/hmac/base64/urlencoding；未使用 `uuid`/`hex`/`regex`/`tempfile`/`rand`/`tokio`。

## 1. 文件清单

| 文件 | 职责 |
| --- | --- |
| `mod.rs` | 模块根、子模块声明、公开 API 再导出、版本标识 `MODULE_VERSION`。 |
| `one_m.rs` | `[1m]` 1M 上下文标记识别与剥离（对齐 `proxy/model_mapper.rs`、`live/project/claude.rs`）。 |
| `prefix.rs` | 成员模型 id 前缀编码/解码（Claude Code / Codex / Antigravity / Claude Desktop Stack）、slug、FNV-1a 6 位反查码。 |
| `member.rs` | 聚合成员结构、共享上游合并引擎（`supports_1m` OR、能力并集去重）、按对外 id 去重与冲突明细。 |
| `claude_desktop.rs` | Desktop 槽位安全判定、角色关键词/排序、默认槽位路由、小版本目录 id、Haiku 新旧版回退、借用防撞名、请求路由回落、网关 token 生成与校验。 |
| `codex.rs` | Codex `model_catalog` spec 解析、profile、模板骨架、条目合成、推理档位 canonical 化、模态推断、`base_instructions` REQUIRED 与覆盖优先级。 |
| `preview.rs` | 跨层纯 JSON 预览入口（供后续 Tauri/HTTP 接线）。 |

## 2. 公开 API 签名

### `one_m.rs`
- `pub const ONE_M_MARKER: &'static str`
- `pub const ONE_M_MARKER_FOR_CLIENT: &'static str`
- `pub fn has_one_m_marker(model: &str) -> bool`
- `pub fn strip_one_m_suffix(model: &str) -> &str`

### `prefix.rs`
- `pub enum AppType { Claude, Codex, Agy, ClaudeDesktop, Other }`
- `pub fn AppType::from_slug(value: &str) -> AppType`
- `pub fn AppType::as_slug(self) -> &'static str`
- `pub fn slug(text: &str) -> String`
- `pub fn desktop_code(key: &str, model: &str) -> String`
- `pub fn encode(app: AppType, key: &str, model: &str, one_m: bool) -> String`
- `pub enum Decoded<'a> { Plain, Malformed, Stack { key: &'a str, model: &'a str, one_m: bool }, Code(&'a str) }`
- `pub fn decode(app: AppType, id: &str) -> Decoded<'_>`
- `pub fn is_reserved_ccs_id(id: &str) -> bool`
- `pub fn encode_member_model_id(key: &str, model: &str, one_m: bool, app: AppType) -> String`
- `pub fn decode_member_model_id(id: &str, app: AppType) -> Decoded<'_>`

### `member.rs`
- `pub struct MemberModel { model, display_name, context_window, supports_1m, reasoning_levels, default_reasoning_level, input_modalities, base_instructions }`
- `pub struct AggregationMember { id, label, enabled, provider, models }`
- `pub struct CatalogEntry { published_id, member_key, provider, upstream_model, upstream_raw, display_name, context_window, supports_1m, reasoning_levels, default_reasoning_level, input_modalities, base_instructions, merged }`
- `pub struct CatalogConflict { conflict_id, kept_member, dropped_member, upstream_model }`
- `pub struct AggregationCatalog { entries, conflicts }`
- `impl MemberModel::from_json(value: &Value) -> Option<Self>`
- `impl AggregationMember::from_json(value: &Value) -> Option<Self>`
- `pub fn build_aggregation_catalog(members: &[AggregationMember], app: AppType) -> AggregationCatalog`
- `pub fn dedup_by_published_id(entries: Vec<CatalogEntry>) -> (Vec<CatalogEntry>, Vec<CatalogConflict>)`

### `claude_desktop.rs`
- `pub struct ClaudeDesktopDefaultRoute { route_id, env_key, supports_1m }`
- `pub const DEFAULT_PROXY_ROUTES: &[ClaudeDesktopDefaultRoute]`
- `pub struct ClaudeRoute { route_id, upstream_model, label_override, supports_1m }`
- `pub fn is_safe_model_id(model: &str) -> bool`
- `pub fn role_rank(model: &str) -> usize`
- `pub fn point_release_client_id(family_alias: &str, upstream: &str) -> Option<&'static str>`
- `pub fn is_pre_5_haiku(upstream_model: &str) -> bool`
- `pub fn published_route_id(route_id: &str, upstream_model: &str, reserved: &HashSet<String>) -> String`
- `pub fn next_catalog_safe_route_id(existing: &[ClaudeRoute], reserved: &HashSet<String>) -> String`
- `pub fn reserved_from_keys(route_ids: &[String]) -> HashSet<String>`
- `pub fn resolve_requested_route<'a>(routes: &'a [ClaudeRoute], requested: &str) -> Option<&'a ClaudeRoute>`
- `pub const GATEWAY_TOKEN_PREFIX: &'static str`
- `pub fn derive_gateway_token(entropy: &str) -> String`
- `pub fn is_gateway_token(token: &str) -> bool`
- `pub fn resolve_gateway_token(proposed: Option<String>, generator: &mut dyn FnMut() -> String) -> String`

### `codex.rs`
- `pub const DEFAULT_CONTEXT_WINDOW: u64 = 128_000`
- `pub enum CodexProfile { NativeResponses, ProxyChat, Copilot, Anthropic, GeminiNative }`
- `pub fn CodexProfile::from_slug(value: &str) -> Self` / `pub fn CodexProfile::as_slug(self) -> &'static str`
- `pub struct CodexSpec { model, display_name, context_window, supports_parallel_tool_calls, input_modalities, base_instructions, reasoning_levels, default_reasoning_level }`
- `pub fn parse_specs(settings: &Value) -> Vec<CodexSpec>`
- `pub fn canonical_efforts(levels: &[String]) -> Vec<&str>`
- `pub fn resolve_input_modalities(model: &str, declared: Option<&[String]>) -> Vec<String>`
- `pub fn build_entry(spec: &CodexSpec, priority: usize, profile: CodexProfile, default_context_window: u64) -> Value`
- `pub fn build_catalog(specs: &[CodexSpec], profile: CodexProfile, default_context_window: u64) -> Value`

### `preview.rs`
- `pub fn aggregate_catalog_preview(members_json: String, opts_json: Option<String>) -> Result<Value, String>`
- `pub fn codex_catalog_preview(input_json: String) -> Result<Value, String>`

## 3. 编译与测试结果

- 命令（均经共享互斥脚本，裸 cargo 未使用）：
  - `bash "$W5/cargo-locked.sh" "$W5/harnesses/w6-b" w6-b test -- --test-threads=2`
  - `bash "$W5/cargo-locked.sh" "$W5/harnesses/w6-b" w6-b check --lib`
- 测试结果：`test result: ok. 83 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`，`cargo exited with code 0`。
- `check --lib`：exit 0；自有源码 0 warning（无 `dead_code`/`unused_imports`/类型告警）。
- 测试分布：`one_m` 4、`prefix` 17、`member` 13、`claude_desktop` 21、`codex` 19、`preview` 9，合计 83（≥60）。
- 测试日志绝对路径（最新一次）：
  - test：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w6-b-20261230-115326-46919.log`
  - check --lib：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w6-b-20261230-115332-47053.log`
- 说明：harness `Cargo.toml` 由 `setup_harness_w6.py` 生成，其中 `base64`/`hmac`/`urlencoding` 三个白名单 crate 本轨道源码未引用，`cargo test` 阶段产生 manifest 级 `unused dependency` 告警；按 COMMON-RULES-W6.md §4，此不计入自有源码 warning。

## 4. 上游锚点逐项对账

| 规格要求 | 上游锚点（固定 SHA 内） | 本内核实现位置 | 状态 |
| --- | --- | --- | --- |
| Codex/Claude/Agy/Desktop 前缀编码与分隔符 | `src-tauri/src/mode/stack.rs` `encode`（Claude `ccs-claude-<key>--<model>[1m]`、Codex `ccs-<key>/<model>`、Agy `ccs-<key>--<model>`、Desktop `claude-fable-ccs-<6 位>`） | `prefix.rs::encode/decode` | 已实现 |
| FNV-1a 6 位反查码（非标准库散列） | `mode/stack.rs` `desktop_code`（0xcbf29ce484222325 / 0x100000001b3，6 位零填充） | `prefix.rs::desktop_code` | 已实现 |
| slug 归一化（小写、去非 ASCII、合并 `-`、截断） | `mode/stack.rs` `slug` | `prefix.rs::slug` | 已实现 |
| 共享上游跨别名合并为一条 route，`supports_1m` OR | `commands/provider.rs::suggested_claude_desktop_routes`（注释 "Shared upstream across aliases merges into one route with OR-aggregated supports_1m"，约 600–780 行） | `member.rs::build_aggregation_catalog`（按归一化上游模型分桶，OR 合并，能力列表并集去重，首条保留身份字段） | 已实现 |
| 禁用成员跳过、显式顺序保留 | `provider.rs` 构造顺序；`stack.rs` 成员启用语义 | `member.rs`（`enabled=false` 整组跳过；条目按成员→模型顺序稳定输出） | 已实现 |
| 对外 id 冲突保留首条并记录明细 | `provider.rs`/路由列表 `dedup_by` 保留首条语义 | `member.rs::dedup_by_published_id`（kept/dropped/conflict_id/upstream_model） | 已实现 |
| Desktop 槽位安全前缀判定（sonnet/opus/haiku/fable；拒绝退化值与 1M 标记） | `claude_desktop_config.rs:355 is_claude_safe_model_id` | `claude_desktop.rs::is_safe_model_id` | 已实现 |
| 角色关键词判定顺序 opus→haiku→fable→sonnet；排序 sonnet→opus→fable→haiku | `claude_desktop_config.rs:1018 claude_role_keyword`、`:1037 claude_role_rank` | `claude_desktop.rs` 私有 `role_keyword` + `role_rank` | 已实现 |
| 默认槽位路由物理顺序 sonnet→opus→haiku→fable | `claude_desktop_config.rs` `DEFAULT_PROXY_ROUTES`（env key `ANTHROPIC_DEFAULT_*_MODEL`，`supports1m=true`） | `claude_desktop.rs::DEFAULT_PROXY_ROUTES` | 已实现 |
| 小版本目录 id 表（Opus/Sonnet 5.5/5.6、Fable 5.1/5.2） | `live/project/claude.rs:634 POINT_RELEASE_CLIENT_IDS`、`:643 point_release_client_id`（分隔符 `.`/`-`，剩余片段以数字/`.` 开头不算命中） | `claude_desktop.rs::point_release_client_id` + 常量表 | 已实现 |
| Haiku 5 之前旧版判定 | `claude_desktop_config.rs:796 is_pre_5_claude_haiku` | `claude_desktop.rs::is_pre_5_haiku` | 已实现 |
| 发布路由 id：小版本换名 / Haiku 新版回退 / 被 reserved 占用则保留原键 | `claude_desktop_config.rs:779 published_route_id` | `claude_desktop.rs::published_route_id` | 已实现 |
| 借用防撞名：跳过 reserved 与既有占用（含小版本换名），回退 `<sonnet>-r2` 起 | `claude_desktop_config.rs:803 next_catalog_safe_route_id` | `claude_desktop.rs::next_catalog_safe_route_id` | 已实现 |
| 请求模型路由回落：精确 id/上游 → fable 回落 opus → 角色关键词 | `claude_desktop_config.rs` `map_proxy_request_model`（fable 无槽位回落 opus；日期后缀完整官方名按关键词匹配） | `claude_desktop.rs::resolve_requested_route` | 已实现 |
| 网关 token `ccs-<32 hex>` 形态 | `claude_desktop_config.rs:408`（上游 `uuid::Uuid::new_v4().simple()`） | `claude_desktop.rs::derive_gateway_token`（sha256 前 32 hex，确定性）+ `is_gateway_token`；`resolve_gateway_token` 支持注入固定序列 | 已实现（uuid crate 按规则禁用，替换为 sha2 派生） |
| Codex spec 解析（camelCase/snake_case、模型去重） | `codex_config.rs:1748 codex_catalog_model_specs` | `codex.rs::parse_specs` | 已实现 |
| Codex 条目字段：slug/visibility/list/显示名/上下文窗口/优先级 1000+n/空 speed/service tier/`availability_nux`、`upgrade` null | `codex_config.rs:1588 codex_catalog_model_entry` | `codex.rs::build_entry` | 已实现 |
| `base_instructions` REQUIRED（任何条目非空）；显式非空覆盖优先；`model_messages.instructions_template` 同步 | `codex_config.rs` 条目合成；测试 `codex_config/tests.rs:967`、`:1025`（`gpt-5.5-relay` 前缀别名同样覆盖）、`:1379`（"base_instructions is REQUIRED"） | `codex.rs::apply_base_instructions_override` + 条目末尾兜底非空 | 已实现 |
| 推理档位 canonical 过滤与描述；默认档位解析（显式合法 → 模板默认仍在列表 → 最高档） | `codex_config.rs:1455 CODEX_REASONING_LEVEL_DESCRIPTIONS`、条目 reasoning override 段 | `codex.rs::canonical_efforts`、`apply_reasoning_override` | 已实现 |
| 模态推断：显式声明优先；纯文本注册表命中仅 text；未知 fail-open 文本+图片；音频仅在声明时追加 | `model_capabilities.rs:62 image_input_capability_from_modalities`、`:80 is_confirmed_text_only_model`；`codex_config.rs:1431 codex_catalog_input_modalities` | `codex.rs::resolve_input_modalities` + `CONFIRMED_TEXT_ONLY_TAILS`（上游确认尾名子集） | 已实现 |
| 工具 profile 剥离规则：原生 Responses/Anthropic/Gemini 剥除 apply_patch/web_search/tools/model_messages、shell_command；Copilot 并行默认 false；ProxyChat/Copilot `supports_image_detail_original=false`；GeminiNative `supports_search_tool=true` | `codex_config.rs` 条目合成 profile 段 | `codex.rs::build_entry` | 已实现 |
| 跨层预览入口 | 规格 §3 | `preview.rs::aggregate_catalog_preview` / `codex_catalog_preview` | 已实现 |

## 5. 与方案/台账措辞的真实差异（诚实标注）

### 5.1 `claude-fable-ccs-<6位数字>` 命名差异（重点）

T4 台账曾把 `claude-fable-ccs-<6位数字>` 当作 Claude Desktop 目录槽位命名。**上游固定 SHA 源码核实结论：**

1. `claude-fable-ccs-<6 位数字>` 这一形态真实存在，但位于 `src-tauri/src/mode/stack.rs`（41–51、119、130–138 行），是 **Claude Desktop 的 Stack（应用/卡片切换层）反查 id**：Desktop 侧 id 放不进 key 和模型名，只放 FNV-1a 散列的 6 位数字；`fable` 前缀仅用于命名空间，**不代表目录里的 fable 模型槽位**。
2. `claude_desktop_config.rs` 里的 fable **目录槽位 route id** 是 `claude-fable-5`（`DEFAULT_PROXY_ROUTES`）；小版本目录 id 是 `claude-fable-5-1` / `claude-fable-5-2`（`live/project/claude.rs:634` 表），**不存在** `claude-fable-ccs-<6位>` 这种目录 id。
3. 网关 token 是第三种形态：`ccs-<32 位 uuid simple hex>`（`claude_desktop_config.rs:408`），既不是目录槽位 id，也不是 Stack 反查码。
4. 本内核把三层分层保留：Stack 层编码在 `prefix.rs`（`desktop_code`/`AppType::ClaudeDesktop`），目录槽位规则在 `claude_desktop.rs`，token 生成在 `claude_desktop.rs::derive_gateway_token/resolve_gateway_token`。未把三者混为一层。

### 5.2 其它措辞对账

- 上游 Claude 默认上下文窗口为 `CLAUDE_DEFAULT_WINDOW = 200_000`（`mode/stack.rs:57`）；Codex 默认上下文窗口为 `128_000`。本内核 `DEFAULT_CONTEXT_WINDOW = 128_000` 仅用于 Codex 目录合成；Claude 侧默认窗口由宿主卡片接线决定，未在本内核写死。
- 上游纯文本注册表（`CONFIRMED_TAILS`）里有意**排除** `deepseek-v4-flash`、`deepseek-v4-pro` 等旧别名（fail-open 保留图片能力）；本内核 `CONFIRMED_TEXT_ONLY_TAILS` 只收录上游明确列出的确认尾名，未自行新增别名。
- 上游 `uuid::new_v4()` 被规则禁用；token 以 sha256(entropy) 前 32 hex 派生替代，形态校验与上游 `ccs-<32 hex>` 一致；测试通过注入闭包使用固定序列。
- 上游 profile 枚举还含 Copilot 等更多宿主分支；本内核覆盖 ProxyChat / NativeResponses / Copilot / Anthropic / GeminiNative 五种目录合成分支。

## 6. 已在纯逻辑层达成 / 仍需宿主接线的边界

### 已在模块纯逻辑层测试达成
- 前缀编码/解码双向可逆（含中文 model id、含 `/`、含 `--`、`[1M]` 后缀、空成员、默认/命名成员差异）。
- 跨别名共享上游合并：2 个别名合并为 1 条 route；`supports_1m` OR（false+true→true、false+false→false）；独立上游不合并。
- 对外 id 去重：同 id 保留首条，conflicts 精确报告 kept/dropped。
- Desktop 槽位借用防撞名：默认槽位被占用/小版本换名后下一条不重复借用；token 长度与字符集校验。
- Codex 目录：`base_instructions` 永远非空；显式覆盖优先并同步 `instructions_template`；上下文窗口回退 128k；推理档位类型/取值；模态推断。
- 两个预览入口解析 JSON 并返回合成目录，解析错误返回 `Result::Err(String)`。

### 仍需宿主接线 / 外部条件（本内核未挂载）
- 未接 Tauri command、HTTP 路由、provider 卡片存储与数据库；预览入口尚未被主网关调用。
- 未做真机 Claude Desktop / Codex 客户端配置落盘校验（`claude_desktop_config.json`、`config.toml` 写入与 `apply_patch_tool_type` 等宿主落盘策略由主仓接线层负责）。
- 未挂载上游官方目录镜像、CLI 探测、主模型补发与自动审批模型还原（`codex_config.rs:3182/3646/4193` 等宿主接线段）。
- 未接入上游 Magpie 侧任何逻辑；未做并发/性能与跨平台（Windows）真机验证。
- 未触碰其它 `fusion_*` 模块目录（含 `fusion_release_crypto`）；本模块源码完全自包含，不引用兄弟模块。

## 7. 复现命令

```bash
W5=/home/user/Doubao/chats/38412532716016421/work/w5-coord
bash "$W5/cargo-locked.sh" "$W5/harnesses/w6-b" w6-b test -- --test-threads=2
bash "$W5/cargo-locked.sh" "$W5/harnesses/w6-b" w6-b check --lib
```
