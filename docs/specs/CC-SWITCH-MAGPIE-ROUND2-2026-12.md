# cc-switch / magpie 二轮参考分析（2026-12-27）

> 状态：**现行** · 2026-12-27 对 `D:\_refs\cc-switch` 与 magpie（`reference/magpie-main` / 本机资料）逐模块二轮盘点；首批低风险高价值项已落地。同日第二批「后续做」项与第三批（出口 IP 诊断、限流提示 + 403 封禁归因、重置前浪费提醒）也已落地（见 §2 状态列与 §2.3–§2.5 落点），余下项保持未落地并写明受红线 / 场景约束的理由。
> 关联：[`FUSION-PLAN-2026-12.md`](FUSION-PLAN-2026-12.md) · [`CC-SWITCH-CENTER-PORT-2026-12.md`](CC-SWITCH-CENTER-PORT-2026-12.md) · [`AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md`](AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md) · [`SESSIONS-MAGPIE-ANALYSIS-2026-12.md`](SESSIONS-MAGPIE-ANALYSIS-2026-12.md)。
> ⚠️ **2026-12-30 G0.3 治理横幅（依 `DUAL-UPSTREAM-FUSION-ARCH.md` §11.1 / G0.3 与 D64–D81）**：本文保留作历史参考盘点（不删除原档）；其部分「无场景/未覆盖」判断已被后续代码证伪（具体勘误见 §2 表后），最新双上游融合进度、拍板结论与验收口径以 [`DUAL-UPSTREAM-FUSION-ARCH.md`](DUAL-UPSTREAM-FUSION-ARCH.md) 滚动台账（T1 起）与 `DECISIONS.md` **D64–D81** 为准。

## 1. 本轮已落地

| # | 来源 | 内容 | 落点 | 验收 |
|:--:|:--|:--|:--|:--|
| R1 | cc-switch `codex_session_compression.rs` / `codex_rollout_file.rs` | **Codex 压缩 rollout 读取**（`.jsonl.zst` / `.jsonl.zstd`）：解压 helper 从 dsh 提为 `agent_sessions::decompress_zstd_text`（多帧 FrameDecoder，128MB 上限）；`for_each_jsonl` 按扩展名透明解压（列表 / 详情 / 搜索同口径）；`uuid_from_filename` 去压缩后缀；压缩份 `scan_incremental` 返回 `None` 回退全量、`consumed_len=0`；用量扫描 `walk_jsonl` 收压缩转录、`parse_codex_file` 解压读取且 requestId 用去后缀逻辑名（压缩前后不重复记账） | `core/src/modules/agent_sessions.rs` / `agent_sessions_dsh.rs` / `agent_sessions_codex.rs` / `usage_stats_scan.rs` | `scan_and_messages_read_compressed_zst_rollout`、`codex_compressed_rollout_is_scanned_with_logical_name`、`scan_reads_compressed_multiframe_transcript` 均通过；消除「开压缩后列表/用量静默漏会话」缺陷 |
| R2 | magpie `steady/steady.go` / `lastgood/lastgood.go`（Windows 文件重试） | **原子替换 rename 瞬时占用重试**：新增 `config::rename_with_retry`（Windows 对 `ERROR_ACCESS_DENIED(5)` / `SHARING_VIOLATION(32)` / `LOCK_VIOLATION(33)` 最多 20 次退避重试 25→100ms，非瞬时错误立即失败），接入 `atomic_write_bytes_with_fsync`、`state_store::write_bytes_atomic`、`trae::store::atomic_write_text`、`txn_write` 提交 / 前滚 | `core/src/modules/config.rs` / `state_store.rs` / `trae/store.rs` / `txn_write.rs` | `cargo check` + core 全量通过；杀软 / 索引器短暂占用不再把可恢复冲突变成写失败；失败仍清理临时文件 |

## 2. 后续候选（按优先级，含本轮状态）

### cc-switch

| 优先级 | 状态 | 能力 | 参考位置 | 本仓缺口 | 成本 / 价值 / 风险 | 建议 |
|:--:|:--:|:--|:--|:--|:--|:--|
| P1 | ✅ 已落地 | 提示词 / 规则库 + 文件投影 | `prompt_files.rs:21-81`、`services/prompt.rs:55-120` | 仅有策略面板 `PromptsPresetsPanels.tsx`，不写 Agent 指令文件 | 中 / 高 / 中 | 已按「托管块 + `.bak` + `.drift-*.bak` 漂移备份」实现，禁止整文件覆盖；面板新增目标选择（14 个 Agent 指令文件） |
| P1 | ⏸ 未落地（红线） | WebDAV / S3 加密同步 | `sync_protocol.rs`、`sync_crypto.rs`（PBKDF2-SHA256 600k + AES-GCM）、`auto_sync.rs` | 无 | 中高 / 高 / 高 | 涉凭据云同步红线，默认 0 出站；保持单独立项评审，不在本轮范围 |
| P2 | ✅ 只读告警已落地 | 系统 env 冲突检测 + 备份清理 | `services/env_checker.rs:20-59`、`env_manager.rs:21-53` | 无（新增只读告警模块即可） | 低 / 中高 / 低 | 已落 `core/modules/env_check.rs` 并接入系统体检（只报名字与来源、不含值、不改系统 env）；自动清理不做 |
| P2 | ⏸ 未落地（无对应场景） | Codex 官方额度预耗尽保护 | `proxy/codex_quota_protection.rs` | 无（读 `x-codex-*` 5h/周窗口，超阈值暂停官方、第三方仍可用） | 中 / 中高 / 中 | 本仓网关无 Codex 官方 ChatGPT 账号池与 `x-codex-*` 响应头场景，移植无落点；待接入该类上游时再评估 |
| P2 | ✅ 已落地 | 出口 IP 诊断 | `services/ip_diagnostics.rs`、`IpDiagnostics.tsx` | 无 | 低 / 中 / 低 | 已落 `core/modules/exit_ip.rs`（两回显源并发采样 + 归属地绑定观测 IP）+ 桌面 `diagnose_exit_ip` / server `POST /api/exit-ip/diagnose` + 设置→诊断「出口 IP 诊断」卡片；仅显式点击、默认 0 出站、不跟随重定向、非法代理只回 `invalidProxy` 且不回显 |
| P3 | ✅ 探测已落地 | CLI 工具版本探测 + 安装/升级指引 | `commands/tool_version.rs`、`tool_lifecycle_command.rs` | 无 | 探测低 / 全量高 / 中 | 已落 `core/modules/tool_version.rs` 并接入系统体检（只探测 + 给出安装命令，不代跑安装、不联网） |
| P3 | ✅ 已落地 | Prompt cache 断点注入 | `proxy/cache_injector.rs:1-60` | 仅统计（CACHE-HIT-RATE） | 中 / 中 / 中 | 已落：`gateway/src/cache_inject.rs` 纯函数（tools/system/最新消息/倒数第二条 user，最多 4 断点，已有标记与 ttl 原样保留）；统一网关配置新增 `cache_injection`（默认关，可在「路由组 · 降级链 · 代理与限流」卡片开关）；仅 Anthropic 出站协议生效（Upstream 与 Provider 两条路径） |
| P3 | ◐ 部分已落地 | 跨 Agent 统一供应商 / 用量查询 JS 脚本 / 深链导入配置 | `universal_providers.rs` / rquickjs / `ccswitch://` | 部分已有（供应商注册表 / 深链协议） | 中高 | **深链已落**：导入链接源（`providers_import.rs` 的 `link`）支持 `ccswitch://v1/import?resource=provider&…`（app 白名单、endpoint/apiFormat/模型档位映射、`config`/`usageScript` 跳过并写明原因、`configUrl` 拒绝）。**未落**：统一供应商（本仓 Provider 台账本身 agent 无关、统一网关侧只存一份，无 per-app 子供应商映射需求）；用量 JS 脚本（需嵌入 JS 运行时 + 用户脚本执行面，本仓以 Rust 内置额度探测覆盖）。见 §2.8 |

> ⚠️ **2026-12-30 G0.3 代码复核勘误（上表「Codex 官方额度预耗尽保护」的「无场景 / 无落点」理由部分已被代码证伪）**：该行原写「本仓网关无 Codex 官方 ChatGPT 账号池与 `x-codex-*` 响应头场景，移植无落点」，其中**「无 Codex 官方 ChatGPT 账号池场景、无落点」不成立**：授权中心移植波次七已把 Codex 订阅 OAuth 账号接入网关路由——`crates/buddy-switch-gateway/src/sources/upstream.rs:1496-1507` 注入 `Authorization: Bearer <access_token>` 与从 JWT 解析的 `chatgpt-account-id` 头（实现处 L1158 与测试 L3881–4138 实测），`crates/buddy-switch-gateway/src/unified/routes.rs:5291` 起有 Codex `/responses` 与 Chat/Messages 转换的端到端测试。真实剩余缺口仅为「基于 `x-codex-*` 响应头驱动的额度预耗尽暂停保护逻辑」本身，而非「无场景、无落点」；「⏸ 未落地」状态若保留也应仅指该预耗尽策略，不能再用「无场景」作依据。

### magpie

| 优先级 | 状态 | 能力 | 参考位置 | 本仓缺口 | 成本 / 价值 / 风险 | 建议 |
|:--:|:--:|:--|:--|:--|:--|:--|
| P1 | ✅ 已落地 | 上次好副本 last-good（`.bak` 读回退） | `lastgood/lastgood.go:1-120` | 已补 rename 重试；损坏读仍直接回落 | 低 / 高 / 低 | 已落 `core/modules/lastgood.rs`：写前 `.bak` / 坏文件 `.bad-*` 旁证 / 读坏回退 `.bak`（缺失不回退），接入 `state_store`、`app_prefs`、`gateway_rests`、本机密封文件、主密钥；体检卡上报恢复记录 |
| P1 | ✅ 已落地 | 缓存感知会话亲和 + 落盘 | `gateway/affinity.go:3-27,54-95`、`route_seats.go:54-60` | `gateway/src/sticky.rs` 纯内存 30min，不感知 cached/write token、重启丢失 | 低-中 / 高 / 低 | 已落：`affinity.json` 按 `workbuddy`/`trae`/`qoder` 命名空间持久化并启动加载（过滤过期）；chat/messages/responses 拿到 cached tokens 时经 `note_sticky_cache_hit` 把绑定续期并拉长 TTL 至 2 倍 |
| P2 | ✅ 已落地 | 来源 IP 白名单 | `gateway/allow.go:17-54` | 仅 `allow_non_loopback` / browser_guard，无 IP 允许列表 | 低 / 低-中 / 低 | 已落：`GatewayConfig` / Trae / Qoder / 统一网关新增 `allow_ips`（单 IP / CIDR v4+v6，回环始终放行）；`browser_guard` 鉴权前检查真实连接对端（task_local，不信任转发头）；统一网关页可编辑，非法条目在保存校验时拒绝 |
| P2 | ✅ 已落地 | 限流提示独立落盘 + 403 封禁归因 | `gateway/limit_notice.go`、`account_suspended.go`、`account_inactive.go` | `gateway_rests.rs` 只存 until/level/reason 且封顶 30min；403 按普通失败重试 | 低-中 / 中 / 低 | 已落：`gateway_rests.rs` 新增 `notices` 与 `RestReason::Suspended`；上游失败分类新增 `AccountInactive`（403 `account_inactive` / 仅 `account is not active` / Kiro·AutoClaw·xAI 封禁措辞；不写凭据吊销），新增错误码 `upstream_account_suspended`；`gateway_rests.json` 形状向后兼容（旧文件 `notices` 按空表加载） |
| P2 | ✅ 已落地 | models.dev 模型事实补全 | `catalog/model_facts.go:1-90` | `pricing.rs` 只解析 cost/context | 低-中 / 中 / 低 | 已落：`ModelsDevEntry` 与目录 JSON 增加 `facts`（context / maxOutput / toolCall / reasoning / attachment / input+output modalities / knowledge / openWeights / temperature），缺字段为 null / 空数组，不填假值 |
| P3 | ✅ 已落地 | 网关实时体检 doctor + 重置前浪费提醒 | `gateway/doctor.go:3-70`、`quota_alert.go` | 无 | 中 / 中 / 低 | 已在既有系统体检 `doctor_report` 增加状态文件完整性（last-good 恢复）、系统 env 冲突、CLI 版本三项；并补「重置前浪费提醒」：额度刷新后对 24h 内重置且已用 <85% 的非小时级窗口经 `quota_alert` 事件提醒一次（标记落盘 `quota_reset_reminders.json`，0 出站跳过不记已提醒） |
| P3 | ✅ 已评估覆盖 | 脱敏回填后签名还原 putback | `redact/putback.go:10-36` | 无 | 中高 / 中 / 中 | 已评估：本仓脱敏是确定性的（同值同占位 / 同伪形），请求侧会对回传的 assistant / thinking 重新脱敏、`signature` 两侧跳过 ⇒ 回填后的真实值下一轮会被换回同一占位，签名覆盖文本逐字一致，无需额外映射表；回归测试 `masked_signed_turn_roundtrips_without_putback_map` 钉住 |
| P3 | ✅ 已落地 | 条件路由规则子集 / 出站耗时 netTrace / 按 Key 路由 / egress 自检 | `grouprule.go`、`nettrace.go`、`access.go`、`egress/` | 无 | 中 | 已全部落地，见 §2.8：`routing_rules`（tokens/images/effort/time → `use`/`more`/`pause`）、`timing.rs`（own/queue/upstream/head/total + 日志 `timing` + 抽屉展示）、统一 Key `routing` 覆盖来源策略、出口 IP 诊断内置「出口区域自检」（Cloudflare trace + Anthropic 区域表 / 允许出口清单） |
| P3 | ✅ 已落地 | Key expires / readOnly | `access/issue.go`、`gateway/readonly.go` | 统一 Key 无过期时间、无只读约束 | 低-中 / 中 / 低 | 已落：`UnifiedApiKeyRecord` 增加 `expires_at` / `read_only`；过期鉴权 `401 key_expired`（不删账）；只读 Key 仅可读 `/status` 与 `/v1/models`，模型调用与 `/biz/*` 一律 `403 gateway_key_read_only`；新增 `POST /api/unified-gateway/keys/access` + `update_unified_api_key_access`；创建 / 行内「访问限制」/ 徽标均支持。按 Key 路由已在 §2.8 落地（统一 Key `routing` 覆盖来源策略，访问限制弹窗可编辑） |

### 2.3 本轮第二批落点与验证（2026-12-27）

- `core/modules/lastgood.rs`、`env_check.rs`、`tool_version.rs`、`prompt_files.rs`；接入 `state_store.rs`、`app_prefs.rs`、`gateway_rests.rs`、`crypto_at_rest.rs`、`account.rs`、`health_check.rs`。
- `gateway/sticky.rs`（`affinity.json` 持久化 + `note_cache_hit`）、`browser_guard.rs`（`check_ip`）、`socket_stats.rs`（真实连接对端 task_local）、`state.rs` / `trae` / `qoder` / `unified` 四宿主配置与状态视图新增 `allow_ips`。
- `usage_stats_models_dev.rs` 目录模型事实 `facts`。
- 前端：`PromptsPresetsPanels.tsx`（目标选择 + 投影结果 toast）、`unified-gateway-view.tsx`（白名单输入）、`api/gateway.ts`、`api/policies.ts`、`locales/domains/shell.{zh,en}.ts`。
- 验证：`cargo test -p buddy-switch-gateway --lib` 1527 passed；core 定向测试（含新增模块 + health_check/state_store/account/gateway_rests/usage_stats_models_dev）通过；`cargo check --workspace --all-targets` 通过；`npx tsc --noEmit` 通过；`npm run test:unit` 2255 passed（2 skipped）；`check:api` / `check:parity` / `check:docs` / `check:dead-code` / `check:freeze` / `check:scope` 全绿。

### 2.4 第三批 · 出口 IP 诊断（2026-12-27）

- `core/modules/exit_ip.rs`：`diagnose(proxy_url)` 并发采样 `ipv4.icanhazip.com` / `api.ipify.org`，用观测到的 IP 调 `ipwho.is/{ip}` 并校验返回 IP 与观测值一致；10s 总超时 / 5s 连接超时 / 不跟随重定向 / 响应体 64 KiB 上限 / 非法代理只回 `invalidProxy`（显式代理不可达不回落直连）。
- 双宿主接线：桌面 `diagnose_exit_ip(proxyUrl?)`（`src-tauri/src/commands/misc.rs` + `lib.rs`）、server `POST /api/exit-ip/diagnose`（`api/misc.rs` + `api/mod.rs`，登记 `remote_readonly` 只读 POST 白名单）、前端 `api.diagnoseExitIp` + demo 固定夹具 + `ExitIpCard`（设置 → 隐私与安全 → 诊断；代理地址可选、留空跟随系统）。
- 验证：`cargo test -p buddy-switch-core exit_ip --lib` 8 passed；`cargo test -p buddy-switch-server remote_readonly` 9 passed；`cargo check -p buddy-switch-server --all-targets` 与 `cargo check -p buddy-switch-rust` 通过；`npx tsc --noEmit` 通过；`npm run test:unit` 2256 passed（2 skipped）；`check:api`（routes=511 / call=511 / invoke=528）、`check:docs`、`check:parity`、`check:dead-code`、`check:freeze`、`check:scope` 全绿。

### 2.5 第四批 · 限流提示 / 403 封禁归因 / 重置前浪费提醒（2026-12-27）

- `core/modules/gateway_rests.rs`：`RestReason::Suspended`（固定 6h）+ `LimitNotice`（独立 `notices` 落盘，`until` 取 `retry_after` 上限 30 天；未给时间沿用旧 `until`；无 `until` 保留 30 天；成功 / 手动清除一并清）；`snapshot()` 增加 `notices`，旧文件缺字段按空表加载。
- `gateway/src/sources/upstream.rs`：新增 `FailureClass::AccountInactive`（仅 403：`error.code`/`code` = `account_inactive`、原话仅 `account is not active`、`TEMPORARILY_SUSPENDED` / `account has been banned` / `410004` / `blocked:suspended`；带 billing 的仍归 `Quota`）；写 `last_error`、rest `suspended`、提示，不写 `credential_health` 吊销；候选耗尽新增 `502 upstream_account_suspended`（两个独立端口沿用旧信封映射为 401 `auth`；`src/locales/errors.en.ts` 已登记）。
- `core/modules/providers_quota.rs` + `auth_center::quota_refresh_with`：`plan_reset_reminders`（纯函数）+ `check_reset_reminders`；额度刷新成功后对 24h 内重置、已用 <85% 的非小时级窗口（排除 `5h`/`hourly` 等）经 `notify::EVENT_QUOTA_ALERT` 提醒一次；标记 `store_dir()/quota_reset_reminders.json`（40 天清理；仅真正交给通知中心才记，0 出站跳过会重试）。
- 验证：`cargo test -p buddy-switch-gateway --lib` 1529 passed（2 ignored，含新增 `classify_403_account_inactive_and_suspended` / `inactive_failure_maps_to_suspended_code`）；`cargo test -p buddy-switch-core gateway_rests --lib` 12 passed、`providers_quota` 26 passed、`auth_center::` 121 passed；`cargo check -p buddy-switch-gateway --all-targets` 通过。
- **盘点后仍不移植项（非遗漏）**：cc-switch `WebDAV/S3 加密同步`（涉凭据云同步红线，保持单独立项）；`Codex 官方额度预耗尽保护`（无官方账号池 / `x-codex-*` 场景）；`跨 Agent 统一供应商`（本仓 Provider 台账 agent 无关，无 per-app 子供应商映射需求）；`用量查询 JS 脚本`（需嵌入 JS 运行时 + 用户脚本执行面，本仓以 Rust 内置额度探测覆盖）。~~跨 Agent 统一供应商 / 用量 JS 脚本 / 深链导入~~（深链已落）、~~脱敏回填 putback~~（已评估覆盖）、~~条件路由规则子集 / netTrace / 按 Key 路由 / egress 自检~~（均已落）—— 均已在 §2.8 / §2 行收口。

### 2.6 第五批 · Prompt cache 断点注入（2026-12-27）

- `gateway/src/cache_inject.rs`：移植 cc-switch `proxy/cache_injector.rs`，`inject(&mut Value)` + `count_existing(&Value)`；预算 4 个断点，按 tools 末尾 → system 末尾（字符串转数组）→ 最新消息最后一个非 thinking block → 长对话（≥4 条消息）倒数第二条 user 消息依次补 `cache_control: {"type":"ephemeral"}`；已有标记（含调用方 `ttl`）原样保留，已有 ≥4 个时整体 no-op。
- 配置与接线：`UnifiedGatewayConfig.cache_injection`（默认 `false`，`#[serde(default, alias = "cacheInjection")]`，文件缺失字段回落默认）；`sources/upstream.rs`（出站协议为 Anthropic 时）与 `sources/provider.rs`（`UpstreamWire::Anthropic`，放在全部出站整形之后）各接一处；只对 Anthropic 格式请求体生效，不改其它协议。
- 前端：`UnifiedGatewayConfigView.cache_injection?`；`GatewayRoutingPolicyCard` 新增复选框并随配置保存。
- 验证：新增 10 个单测全通过（断点预算 / 已有 ttl 保留 / >4 个不动 / system 字符串转数组 / 跳过 thinking / tool_result 锚点 / 长对话第二锚点）；`npx tsc --noEmit`、`vitest GatewayRoutingPolicyCard + GatewayPage.unified` 10 passed。

### 2.7 第六批 · Key expires / readOnly（2026-12-27）

- `gateway/src/unified/apikey.rs`：`UnifiedApiKeyRecord` 新增 `expires_at: Option<i64>`（Unix 毫秒）与 `read_only: bool`（`#[serde(default)]`，旧账本兼容）；新增 `KeyAccessLimits { expires_at, read_only }`（`validate` 拒绝 `<= now` 的过期时间）、`is_expired`、`create_with_binding_ext_limits`（旧十参 `create_with_binding_ext` 委托默认值，存量调用不动）、`update_access(id, limits)`（正交入口，不覆盖策略 / 授权 / hash / 明文 / 吊销态）；`masked()` 增 `expiresAt` / `readOnly` / `expired`。
- `gateway/src/unified/routes.rs`：`authenticate` 在 `verify` 命中后先判 `is_expired(now)` ⇒ `401 invalid_request_error` / `key_expired`（记录保留便于续期）；`reject_read_only` 在 `relay_llm` 与 `biz` 鉴权后、取模型 / 扣配额前拦截 ⇒ `403 permission_error` / `gateway_key_read_only`；`/status`、`/v1/models` 允许只读 Key。
- 双宿主与管理面：`POST /api/unified-gateway/keys/access`（`api/gateway.rs` + `api/mod.rs`）、Tauri `update_unified_api_key_access`（`commands/gateway.rs` + `lib.rs`）、创建接口新增可选 `expiresAt` / `readOnly`（server + Tauri + `api.createUnifiedApiKey` + `ROUTES`）。
- 前端：新建密钥对话框新增有效期（datetime-local）与只读复选框；密钥行新增「只读」/「至 …」/「已过期」徽标与「访问限制」行内入口（`KeyAccessDialog`）；中英文案 `shell.{zh,en}.ts` 同步。
- 验证：`cargo test -p buddy-switch-gateway --lib` 1542 passed（2 ignored，含新增 `access_limits_validate_and_update_without_touching_other_fields` / `read_only_key_is_rejected_with_read_only_code` / `expired_record_is_reported_in_masked_view`）；`cargo check -p buddy-switch-server --all-targets` 与 `cargo check -p buddy-switch-rust` 通过；`npx tsc --noEmit` 通过；`npm run test:unit` 234 文件全通过；`check:docs` / `check:parity` / `check:dead-code` / `check:freeze` / `check:scope` / `check:api` 全绿。

### 2.8 第七批 · 余下项收口（2026-12-27）

- **出站耗时 netTrace**：新增 `gateway/src/timing.rs`（`UpstreamTiming { queueMs, upstreamMs, asks }` + `attach/take` + `log_value`：`ownMs` 为 `headMs - queueMs - upstreamMs` 下限 0，`totalMs` 到响应读完 / 流结束）；`sources/upstream.rs` 与 `sources/provider.rs` 在成功响应扩展挂阶段耗时（排队 = 等并发 / RPM 槽位，上游 = 发出 → 收到响应头）；`unified/routes.rs` 的 `SourceLogContext` 在 `observe` 取出扩展并写日志顶层 `timing` 键（仅上游账本 / API Key 供应商两条来源；平台中继 / 外部平台缺键 = 未采集）。**诚实边界**：reqwest 无 DNS / connect / TLS 挂点，不写 `dnsMs/connectMs/tlsMs/reused` 伪造字段。前端 `GatewayLogEntry.timing` + `GatewayTraceDrawer`「耗时拆解」一行。
- **按 Key 路由**：`UnifiedApiKeyRecord.routing: Option<String>`（`validate_routing`：空 / follow / group / default ⇒ `None`；内置 / 别名 / 已注册自定义 ⇒ 小写归一；`smart` 等不支持的名字明确拒绝）；`KeyActor.routing` 在 `sources/upstream.rs` 优先于来源级 `upstream_routing`；`update_routing` 正交入口；`POST /api/unified-gateway/keys/access` 与 Tauri `update_unified_api_key_access` 接受可选 `routing`（缺省不改、空串清空）；前端 `KeyAccessDialog` 新增策略输入 + 中英文案。
- **出口区域自检（egress）**：`core/modules/exit_ip.rs` 新增 `EGRESS_TRACE_URL`（`https://api.anthropic.com/cdn-cgi/trace`）、`SUPPORTED_REGIONS`（2026-11-12 版，含属地 `TERRITORIES`）、`judge_egress`（清单空 → Anthropic 列表；非空 → 两位地区码 / 单 IP / CIDR v4+v6 任一命中 `ok` 且 `mine=true`，地址条目缺 ip / 缺地区 ⇒ `unknown`，其余 `unsupported`）、`diagnose_with_ways(proxy_url, allowed_ways)` 与 `diagnose` 并发执行；`IpReport.egress: Option<EgressReport>`。双宿主 `diagnose_exit_ip` / `POST /api/exit-ip/diagnose` 接受 `allowedWays`；`ExitIpCard` 新增允许出口输入与三态提示（仍仅显式点击、0 后台出站、不跟随重定向、64 KiB 上限）。
- **条件路由规则子集**：新增 `gateway/src/routing_rules.rs`（`RoutingRule { use, more, pause, tokens, images, effort, time }`、`context_from_request`（估算 tokens = 请求体字符数 / 4、图片块、`reasoning_effort` / `reasoning.effort` / `thinking.effort`、本地小时）、`evaluate`（排序规则首个命中生效；`pause` 命中即生效）、`apply_routing_rules`（暂停移出、优先账号按序提前、全部暂停回落原候选））；`UnifiedGatewayConfig.routing_rules`（上游来源 id → 规则数组，保存校验，键集契约测试同步）；`sources/upstream.rs` 在选号后应用（固定账号路径不受影响）；`GatewayRoutingPolicyCard` 新增 JSON 编辑框（前端同口径校验）。
- **脱敏 putback 评估**：见 §2 行；`privacy_mask` 新增回归测试 `masked_signed_turn_roundtrips_without_putback_map`（shape 模式 + 签名块 + 回填后二次脱敏逐字一致）。
- **cc-switch 深链导入**：`core/modules/providers_import.rs` 的导入链接源支持 `ccswitch://v1/import?resource=provider&…`（`is_link_text` + `parse_ccswitch_link`）：app 17 项白名单、`endpoint`（多地址取首个）、`apiFormat` 四值映射与按 app 默认格式推导、`model/haikuModel/sonnetModel/opusModel/fableModel` 合并模型清单、`ccswitch` 要求的 model 必填 app 校验、`configUrl` 拒绝、`config` / 用量脚本字段跳过并写明原因、`apiKey` 缺失 / 非法跳过；前端导入链接提示与 demo 夹具同步。
- 验证：`cargo test -p buddy-switch-gateway --lib` 1553 passed（2 ignored，含新增 `timing` / `routing_rules` / `key_routing_validates_and_updates_without_touching_other_fields` / `masked_signed_turn_roundtrips_without_putback_map` / `unified_config_serializes_with_snake_case_keys`）；`cargo test -p buddy-switch-core exit_ip --lib` 12 passed、`providers_import` 12 passed（含 `link_source_parses_ccswitch_provider_deeplink`）；`cargo check -p buddy-switch-server --all-targets` 与 `cargo check -p buddy-switch-rust` 通过；`npx tsc --noEmit` 通过；`npm run test:unit` 2256 passed（2 skipped）；`check:api`（routes=512 / call=512 / server=482 / invoke=529）、`check:docs`、`check:parity`、`check:dead-code`、`check:freeze`、`check:scope` 全绿。

### 2.9 会话用量口径对齐 cc-switch（2026-12-27）

- **时间范围单位**：cc-switch 前端范围是秒级，本仓聚合后端按毫秒闭区间过滤；`cc/api.ts` 的 `fetchOverview` / `fetchRequestLogs` 经 `rangeSecondsToMs` 统一换算（此前「近 30 天」被当 1970 年，KPI 全 0、趋势空、日志 0 条）。
- **输入语义（关键口径 bug）**：聚合层新增 `fresh_input_tokens` 对齐 cc-switch `fresh_input_sql`（`UsageRecord.input_token_semantics`：0 旧口径 / 1 缓存包含 / 2 新鲜输入）；Codex 等缓存包含型 app 先扣缓存桶再算「输入 / 真实 Tokens / 缓存命中率」，修复真实 Tokens 虚高（23.7B → ~15.5B）与命中率被腰斩（50.6% → ~91%）。
- **Codex 解析/计费**：模型名按 cc-switch `normalize_codex_model` 归一（去 `provider/` 前缀、ISO / 紧凑日期后缀）；速率档改为 `thread_settings_applied` 完整快照（缺省回落 Standard）+ `turn_context` 局部补丁，补 Ultrafast 与 `input > 272000` 长上下文加价（input/cache ×2、output ×1.5），输入语义标 1。
- **扫描器补齐**：新增 `usage_stats_scan_extra.rs` 移植 cc-switch DSH（`~/.dsh/sessions/**/session.*.jsonl(.zstd)`）与 Antigravity agy（`~/.gemini/antigravity/brain/**/transcript_full.jsonl`）扫描器；本机 30 天核对：dsh 7,951 条（成本 $332.52）、agy 909 条（成本 $9.59）与 cc-switch 完全一致。
- **定价补齐**：价表补 claude-sonnet-5 / fable / mythos / opus-5 / gpt-5.6 / kimi-k3 / minimax-m3 / glm-5.3 / gemini-4 等条目；查价支持 `:effort` 后缀与 ISO / 紧凑日期后缀；记录口径 `RECORDS_VERSION=3`、扫描缓存版本 3（升级后重扫重建）。
- **DeepSeek 峰谷计价**：新增 `usage_stats_peak.rs`（对齐 cc-switch `proxy/usage/peak_pricing.rs`）：V4 起 Flash / Pro 家族按供应商时段分 `peak` / `off_peak`（官方周一至周五 UTC 01–04、06–10，含中国法定节假日表；另支持 Weekdays / Daily / Ollama 时段）；表价等于官方高峰价时空闲 ×0.5，否则高峰 ×2；记录持久化 `pricing_tier`（`RECORDS_VERSION=4`）。时段按本仓供应商台账 `providers.json` 的 `baseUrl` / `slots` 地址匹配已知分峰谷供应商（`meta.peakPricing` 可显式开关），多个供应商不一致或未配置时不猜（不分峰谷）。按价表重算（`recompute_record_cost`）保留已记录档位。
- **超大 Codex 压缩 rollout**：`parse_codex_file` 改用 `ruzstd::decoding::StreamingDecoder` 流式逐行解压（对齐 cc-switch `codex_rollout_file::open_reader` 无整份上限），修复 7 个 `.jsonl.zst`（含一个 578MB 压缩卷）超过 128MB 解压上限被判「打开失败」而漏账的问题；`SCAN_CACHE_VERSION=4` 强制重扫。
- **诚实边界（本机 2026-11-28 … 12-27 实测核对）**：
  - 会话同源部分完全一致：`dsh` 7,951 条 / $332.52、`agy` 909 条 / $9.59、`opencode` 69 条 / $0 与 cc-switch `dsh_session` / `agy_session` / `opencode_session` 逐项相同；Codex 会话行计费公式逐行一致。
  - 流式修复后本机全量扫描 `imported=138094 / scanned=1547 / errors=0`（修复前 129,966 / errors=7，漏 8,128 条）；30 天 Codex 80,669 条 vs cc-switch `codex_session` 58,223 + `proxy` 23,562 = 81,785，差 1,116 条集中在 cc 代理独占行（cc 在 12/03–12/06、12/16–12/17 等天把大量请求记为 `proxy` 行、会话行近乎为 0）。cc `proxy` 行 `cost_multiplier=1`，不叠 Codex fast / 长上下文倍率，因此这些天 cc 成本低于本仓会话口径成本（如 12/03：本仓 $38.24 vs cc $23.45）。
  - Claude：cc `session_log` 3,734 条 / $46.07 = 12/21 2,682 条（$5.77，源转录已被 Claude Desktop 移走，本机磁盘已无该目录，本仓扫不到）+ 12/25 1,052 条（$40.31）；本仓 1,710 条 = 12/25 1,052 条（$39.27）+ 11/30 571 条 + 12/01 87 条（后两天为 `entrypoint=claude-desktop-3p` 会话，本仓按 claude-code 记，cc 把它们记在 `claude-desktop` `proxy` 的 11,870 条里）。12/25 差 $1.04 正是 DeepSeek 峰谷：cc 因自己 `claude-desktop` 供应商表里有 DeepSeek 供应商而对 411 条高峰行 ×2（按本仓新算法模拟后 $39.2657 + $1.0424 = $40.308 ≈ cc $40.31，档位计数 411/158 与 cc 完全一致）；本仓供应商台账 `~/.buddy-switch/providers.json` 当前未配置 DeepSeek 供应商，所以不判峰谷，配置官方地址或 `meta.peakPricing=true` 后即对齐。
- **列设置弹层裁切**：`RequestLogTable` 右上角列菜单改为右对齐（`usage.css` `.cc-table-toolbar .cc-checklist-panel { left:auto; right:0 }`），不再被面板 `overflow:hidden` 裁掉右侧。
- 验证：`cargo test -p buddy-switch-core usage_stats --lib` 131 passed（含新增 `fresh_input_tokens_matches_cc_switch_semantics` / `normalize_codex_model_strips_namespace_and_dates` / `deepseek_peak_pricing_applies_tier_and_factor` / `usage_stats_peak` 6 项 / dsh-agy 解析用例）；`cargo check -p buddy-switch-server --all-targets`、`cargo check -p buddy-switch-rust`、`npx tsc --noEmit` 通过；`check:docs` / `check:dead-code` / `check:parity` / `check:freeze` / `check:scope` 全绿。

## 3. 红线与不采纳

- 不引入「整文件覆盖 Agent 指令文件」「删除系统 env」「无提示联网云同步」等破坏性或出站默认开启的能力。
- 不做进程内 JS 中间件、JSON 文件真源 + 多进程锁、JSONL 账本（与既有 SQLite/region 化账本和 Tauri 单进程模型冲突）。
- 参考项目已有但本仓已覆盖的能力（会话增量指纹 / FTS5、每会话用量、继续 / 换 Agent、MCP / Skills / 插件三中心、额度四态 + pace、熔断 / failover、隐私规则、钩子、拒绝学习、多窗口限额、峰谷价 + 预留、汇率、测速、自定义图标、自动更新、通知中心、models.dev 价格同步、会话 Markdown 导出、轻量模式）不再重复移植。
