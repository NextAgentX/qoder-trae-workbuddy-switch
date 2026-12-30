# 账号故障时自动切换（`auto_failover`）

> 状态：现行（issue #129，2026-10-30 落地）
> 代码入口：[`crates/buddy-switch-gateway/src/failover.rs`](../crates/buddy-switch-gateway/src/failover.rs)
> 关联：[`POOL-PICK-EXCLUDE-PLAN.md`](POOL-PICK-EXCLUDE-PLAN.md) §9.2（换号决策矩阵，已同步本开关）、[`VOCABULARY.md`](VOCABULARY.md) 文末附节（6 个术语）、issue #66 / #106（换号与闸门的上一轮排查）

## 一、这个开关做什么

一个账号在回复中途挂掉时，**不让回复静默截断**：网关把这次失败变成一条
「客户端可重试」的错误，并把该账号写冷却、解绑会话粘性 ⇒ 客户端整步重跑时
必然落到另一个账号，用户看到的是从头完整重写的回复。

字段：`auto_failover`（WB / Trae / Qoder 三份配置各一份，**默认 `false`）。
界面：账号池卡片顶部工具条（三平台共用的 `AccountPoolCard`）。

**为什么不是「静默续写」**：OpenAI 兼容上游没有 assistant 前缀续写能力，
半截 `reasoning_content` / 半截 `tool_calls`（JSON 中间截断）都无法重放。
能成立的等价形态只有「整步重跑」。

## 二、对外错误形状是**协议契约**，不是文案

客户端（DeepSeek Harness 的 `openai-completions` 适配器）**只做文本正则**：
`429` / `rate limit` → `RATE_LIMIT`，`5\d\d` → `SERVER`，`401|403` → `AUTH`（终态）。
`RATE_LIMIT` / `SERVER` 在可重试集合里；`QUOTA` 的判定排在前面且**不可重试**。

唯一映射点：`failover::client_error(event, account, model)`

| 上游事件 | 对外 `status` | 对外 `type` | 客户端归类 | 可重试 |
|:--|:--|:--|:--|:--|
| `SoftRate` / `HardCredit` / `SessionDead` / `AuthRejected` | 429 | `rate_limit_error` | `RATE_LIMIT` | 是 |
| `Server` / `Timeout` / 上游断流 | 502 | `api_error` | `SERVER` | 是 |
| `ModelBlocked` / `NotFound` / `Client` / `BadRequest` | 400 | `invalid_request_error` | `INVALID_REQUEST` | 否 |

三条硬约束（改文案前必读）：

1. `message` 里**必须**出现等价状态码（`HTTP 429` / `HTTP 502`）；
2. **不许**出现配额类短语（余额 / 配额 / 积分 / `quota` / `insufficient` /
   `out of credit` / `balance` / `exhausted`）—— 它们会把归类抢成不可重试的 `QUOTA`；
3. **不许**把 401/403 形状发到流中途 —— `AUTH` 是一次终态，UI 还会渲染成「密钥无效」。

### 调用方参数错**不得**伪装成账号故障（`TraeErrKind::BadRequest`）

Trae 的 `4027` 是「工具定义不是 `type: object` 的 JSON Schema」：
`tool call failed: tools.N.function.parameters must be a JSON Schema of type object`。
这是**请求体**的错 —— 换账号重发同一个请求体必然复现，冷却账号也毫无意义。

改造前它落进 `TraeErrKind::Business` 兜底档 ⇒ `client_error_of` 归成 `SoftRate` ⇒ 对外
**429 `rate_limit_error`「账号不可用…网关已尝试其它账号」**。客户端把 429 当可重试，
于是拿着同一个坏 schema 无限重试，表现为「发什么都 429」；同时 `cooldown_of(Business)`
会把好账号冷 5 分钟，把假象放大成「全池不可用」。

现在归 `BadRequest`：对外 400 `invalid_request_error`（不可重试），冷却秒数 `0`
（= 不写冷却，并清掉该账号残留的旧判定），换号循环遇到它立即中止。

上游原文（含 `6004` / `12153` / 账号名）**只进日志与账号池**，不进对外文案。
Qoder 侧额外把原文放进错误帧的非标准字段 `error.upstream`（客户端忽略），
给本进程的 `UsageTapStream` 记日志用。

### WB 请求失败诊断（issue #204，2026-11-14）

WB 的 Chat Completions、Messages、Responses 三个入口在中继失败时，也将上游错误摘要写入
`gateway_logs.json` 的 `error`；写入前脱敏并截断，不再仅靠客户端显示的错误排查。
成功请求仍为 `error: null`，每日用量统计文件仍不包含错误正文。

CN 的 LLM 请求在 core 实际发送边界再次执行基础规范化（`developer` → `system`、强制流式、
规范化 `tool_choice`），与入口的出站管线共用实现；业务请求仍按原文发送。
Responses 的 `input` / `instructions` 先转换为 chat `messages`，只规范化消息角色，
不递归改写正文、工具参数或元数据中的同名字段。

上游 HTTP 非 2xx 时，运行日志的 `[wb-chat]` 行记录实际出站消息数、`developer` 总数和
最多 64 个角色标签（未知角色统一记为 `other`），不记录提示词、工具参数或凭据。
该诊断用于核对 400/11128 的真实请求形状；补齐发送边界不能证明用户实际 400 的根因已确认。

## 三、三协议出口的改造点

| 协议 | 出口 | 断流（`Err`） | 流内错误帧 |
|:--|:--|:--|:--|
| OpenAI | `protocol::openai::SsePassthrough` | 开关开启：先发 `error` 帧再补 `[DONE]` | 由 `UsageTap` 嗅探后写信号槽，出口收尾时发 |
| Anthropic | `protocol::anthropic::AnthropicSseStream` | 开关开启：发 `event: error`，**不补** `message_stop` | `ingest` 逐帧 `sniff_payload`，命中即 `fail()` |
| Responses | `protocol::responses::ResponsesSseStream` | 同上，**不补** `response.completed` | 同上 |

`[DONE]` / `message_stop` / `response.completed` 仍然要发（否则客户端挂死等流结束），
但**错误帧必须在它们之前**：客户端见到 `[DONE]` 就判成功，后面的错误帧会被忽略。

### Codex 进度消息提前结束

小浣熊和 WorkBuddy 的流式 `/v1/responses` 对已识别的 Codex + Kimi 请求提供持续执行增强。
使用进程环境变量 `BUDDY_SWITCH_CODEX_CONTINUATION` 配置，重启测试实例生效。
默认 `auto`，`prompt` 只追加行动约束并处理响应阶段、结束原因，`off` 保留原路径。
要求有模型可用的工具、自动工具选择和文本输出。Plan 模式、明确暂停指令及其它客户端不应触发补救。
WorkBuddy 自定义提示词和模型降级路径不追加补救请求。

仅在收到 `finish_reason=stop` 和 `[DONE]`、没有工具调用、上下文允许继续且短回复符合进度特征时，
才基于相同的任务和工具结果追加一次模型推理。匹配依赖文本和工具状态，可能漏判或误判。
每次补救最多等待 45 秒、接收 1 MiB，客户端断开会丢弃补救 future。
同一用户轮次通过历史调用 ID 的 `call_bsc_` 前缀识别连续补救，连续两次后停止追加。
小浣熊复用命中账号，WorkBuddy 经原有中继重新校验 Key、配额并按配置选号。额外推理会消耗额度。

补救只接受完整且已声明的工具调用，校验参数对象、必填字段和基础类型，拒绝同轮同参数重复动作
（空输入的 `write_stdin` 轮询除外）。补救中的 `write_stdin` 只允许非负整数会话 ID 和空字符串输入。
若上次空输入轮询仍在运行，补救模型可省略输入字段，此时只对与上次一致的会话 ID 补全空字符串，
不改写非空输入。由 Codex 负责执行和审批。超时、无效补救保留原正文。
正文与工具同返时，完成的消息项标为 `commentary`，纯文本正常结束标为 `final_answer`。
长度截断或内容过滤返回 `response.incomplete`，传输错误返回错误事件。
运行日志 `codex-continuation` 仅记录补救结果和调用数，不记录提示词或工具参数。

## 四、失败信号为什么是共享槽

链路：`上游 → UsageTap → ReasoningDelta → 协议出口`，三类消费者各只看得见一段：

- `UsageTap`：唯一能看见「这一帧是错误信封」与「上游 `Err`」的地方；
- 协议出口：决定收尾方式；
- `StreamingLogSink`：流结束时落日志（必须知道这次其实是失败）。

`failover::StreamFailure` 是三者共用的极小槽。**嗅探只做一次**（在 `UsageTap`），
否则「出口认为失败、日志认为成功」这种漂移一定会在某次改动后出现。

## 五、关闭态不变量（默认关闭 = 回归基线）

`auto_failover = false` 时，下列行为必须与改造前**逐字一致**。任何一条被破坏，
都说明门控失效 —— 每条都有单测钉住（见第六节）：

1. `SsePassthrough` 断流只补 `data: [DONE]\n\n`，不追加任何错误帧；
2. `AnthropicSseStream` 断流仍 `finalize()`（补 `message_stop`）；
3. `ResponsesSseStream` 断流仍 `finish()`（补 `response.completed`）；
4. `UsageTap` 断流不写失败槽、不上报治理；
5. `StreamFailure::record` 直接丢弃，不留任何状态（连一次写锁都不做）；
6. `QoderOpenAiStream` 断流只补 `[DONE]`；
7. 请求日志 `status` 仍取模板里的 200、`error` 为 `null`。

## 六、五条治理链路（一次都不能省）

「对外保持可用 ≠ 对内保持静默」。开关开启时，每一次被静默处理的失败都要走完：

| 链路 | 落点 |
|:--|:--|
| 账号冷却 / 熔断 / 模型闸门 | `relay::note_envelope_failure` → `Pool::apply_upstream_error` |
| 粘性解绑 | `EnvelopeErrorSink::on_error` → `state.sticky.unbind`（Qoder：`stream_relay` 内） |
| 管理面 `last_error` | 同上 → `state.note_last_error` |
| 请求日志 `status` / `error` | `StreamingLogSink::finish` 读失败槽覆盖 |
| 决策向量 / 降级判据 | 冷却写入即被 `pool::pick` 与 `model_fallback` 读到（无独立落点） |

## 七、可证伪清单（单测索引）

| 断言 | 用例 |
|:--|:--|
| 关闭态收尾字节逐字一致 | `protocol::openai::tests::passthrough_without_failover_keeps_the_legacy_tail_bytes` |
| 开启态「错误帧在前、`[DONE]` 在后」 | `…::passthrough_with_failover_emits_a_retryable_error_before_done` |
| 6004 对外是 429 | `…::passthrough_with_failover_emits_429_for_envelope_errors` |
| 干净流不被加料 | `…::passthrough_with_failover_keeps_a_clean_stream_clean` |
| Anthropic 断流不发 `message_stop` | `protocol::anthropic::tests::broken_stream_with_failover_emits_error_instead_of_message_stop` |
| 私有信封 `{"code":6004}` 被识别 | `…::private_envelope_frame_fails_the_turn` |
| Responses 断流不发 `response.completed` | `protocol::responses::tests::broken_stream_with_failover_emits_error_instead_of_completed` |
| 断流写 502 并上报治理 | `protocol::usage_tap::tests::upstream_break_records_a_server_failure_and_reports_it` |
| 关闭态断流不上报 | `…::upstream_break_is_ignored_when_failover_is_off` |
| 402 只是冷却、不返回「已禁用」 | `pool::tests::apply_error_hard_credit_cools_until_next_4am_and_does_not_disable` |
| 对外文案无配额短语 | `failover::tests::outward_messages_never_mention_quota_words` |

## 八、已知边界

- **`ModelBlocked` 对外 400 ⇒ 客户端不重试**：换号对「该模型被上游封禁」通常也无意义，
  按 issue #129 §3.4 的口径让它落进不可重试集合；
- **首帧前失败**不走本开关：那条路径本来就能真换号（`peek_first_frame`，20s 窗口），
  开关只补「首帧之后」这一段；
- **单账号池**：开关开启时客户端仍会重试并失败，但错误形状变成可重试的 `429`，
  文案含「已尝试其它账号」—— 用户能看出是池里只有一个号，而不是模型坏了；
- **`402` 换号 ≠ `402` 降级**：本开关顺带修掉了「402 上一击就终止换号」的缺陷
  （`Pool::apply_upstream_error` 的 `HardCredit` 分支返回 `false`）。
  这与 [`MODEL-FALLBACK.md`](MODEL-FALLBACK.md) 「402 不降级」**不矛盾**：
  降级是换**模型**（额度问题换模型仍 402），换号是换**账号**（别的号可能有钱）。
- **本地失败不进账号治理**：`UpstreamErrorKind::Local`（UA/身份解析失败、HTTP 客户端
  构造失败、调用方取消 —— 请求一个字节都没发出去，`status` 恒为 0）在 `relay` 里
  **早退**：不冷却、不计失败、不解绑粘性、不换号，`event` 置空（不触发降级），
  对外 502 / `type: "local"`。与 `status == 0` 的**传输层**失败（PR #285：按 `Server`
  处置，冷却 + 熔断）分开 —— 否则一次本机代理配错会让池里的号逐个进熔断，
  界面看起来像「上游全挂」。

## 九、Trae `403 access_rejected [U002]`（code 4011）分类边界

> 关联 issue #347；代码：`crates/buddy-switch-core/src/modules/trae/pool.rs`
> （`TraeErrKind::AccessRejected`）、`crates/buddy-switch-gateway/src/trae/routes.rs`。

- **判定为端点级拒绝，不做账号轮换**：`AccessRejected` 是**不可重试**错误，冷却 `0`、
  不暂停账号、**不进入换号/降级循环**。现有证据：同一账号在官方客户端与签到链路正常，
  换其它账号仍被同样拒绝 —— 拒绝发生在端点/版本/设备维度，不在凭据维度，换号无意义。
  本轮未把 4011 翻成可轮换错误，也未翻转既有分类。
- **失败当次已解绑粘性**：出站失败后会话粘性立即解绑（`routes.rs`），下一轮重新选号；
  粘性是优化不是约束。
- **错误诊断无条件落盘**：上游非 2xx 时把状态码 + 关键追踪响应头（`x-request-id` /
  `x-trae-request-id` / `x-custom-trace-id` 等）+ 响应体写到固定文件名
  `_last_upstream_http_error.txt` / `_last_agent_v3_http_error.txt`，**不依赖抓取开关**；
  请求对（入口体 / 上游体 / 原始 SSE）仍受 `capture_enabled` 开关控制。
- **配置热加载**：`api_gateway.json`（含 `preferred_uid`）在每次读快照前按**内容哈希**
  比对，磁盘有改动即重新解析，无需重启；文件缺失/损坏保留内存现有配置。判定不依赖 mtime
  精度（同毫秒同长度写回不能漏检），见 `trae/mod.rs::config_content_hash`。
- **v3 出站版本动态解析**：agent v3 通道的 `ide_version` / `ide_version_code` 口径为
  环境变量 > 本机客户端探测（≥ 默认值，防降级）> 回落常量，不再写死旧版本号。
- **v3 `available_tool_list` 固定 16 项（#367 / #378）**：Trae CN 2026-12-26 起对该字段做数量
  校验（0–9 项 → 403 `access_rejected [U002]`，10+ 项 → 200）。请求体发字符串列表：真实工具
  写 `client_<name>`（与 `mcp_tool_list` 的 `full_label` 对应），不足 16 项用
  `__trae_client_tool_slot_<index>` 占位补齐；响应侧过滤以该占位前缀命名的工具调用。
