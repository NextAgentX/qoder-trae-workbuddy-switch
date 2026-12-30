# W5-B 交付交接：`fusion_proto_translate`（N×M 四协议转换纯函数内核）

> 轨道：Wave 5 基础实现 · tag `w5-b` · 环境：Linux 云主机 `vm`
> 状态：**已完成并绿测**（`cargo test` exit 0、0 failed；`check --lib` exit 0、自有源码 0 warning）。
> 本文件由 W5-B 子 Agent 撰写，所有数字与签名均来自本 staging 源码与 cargo 日志原文。

## 1. 模块定位与边界

- 方案 §7「网关协议基础层」的四协议互译内核：OpenAI Chat Completions / OpenAI Responses / Anthropic Messages / Google Gemini GenerateContent。
- 纯函数 + 纯内存状态机：请求体 / 响应体先解码为统一 IR（`ir.rs`）再编码到目标协议；SSE 流事件先解码为内部增量事件 `Ev`，再按目标协议生命周期编码。
- **未完成 / 不属本层的边界（诚实声明）**：
  - 未新建任何 HTTP 服务、未新增或修改任何转发路由 / 中继 / 网关接入点。
  - 未接主网关中继链路、UI、落盘持久化、鉴权、重试、并发调度；本模块只提供可被既有转发链路按需调用的转换规则库。
  - 未修改上游 Magpie / cc-switch 源码、未修改其他轨道目录、未改公共脚本。
  - 依赖白名单内本内核实际只直接使用 `serde` / `serde_json`；`base64` / `urlencoding` / `hmac` / `sha2` 仅在 harness manifest 中声明（manifest 级 unused-dep warning 属允许项，自有 `.rs` 源码 0 warning）。

## 2. 文件清单（独占 staging 目录）

根目录：`/home/user/Doubao/chats/38412532716016421/work/wave5-drop/crates/buddy-switch-core/src/modules/fusion_proto_translate/`

| 文件 | 职责 |
|:--|:--|
| `mod.rs` | 门面：`convert_request` / `convert_response` 分发、decode 入参对象校验、pub re-export、facade 单元测试 |
| `ir.rs` | 统一中间表示：`WireFormat`、`RequestIR`、`ResponseIR`、`MessageIR`、`Part`、`CallIR`、`ToolSpec`、`ToolChoice`、`ThinkingIR`、`FinishReason`、`UsageIR`、`TranslateError`；`normalize_request` / `normalize_response` 归一化 |
| `effort.rs` | reasoning effort 档位归一化与 Anthropic `thinking.budget_tokens` 双向映射（`normalize` / `normalize_responses` / `budget_of` / `effort_of_budget` / `is_off`） |
| `schema.rs` | JSON Schema 清洗：去 `x-` 厂商私有键、布尔 schema `true→{}` / `false` 省略、缺省类型推断（`clean_schema` / `infer_type` / `prepare_schema`） |
| `common.rs` | 共享辅助：`parse_data_url` / `normalize_image_url` / `top_str` / `top_u64` / `as_string_list` / `non_null` / `as_object` |
| `openai_chat.rs` | OpenAI Chat Completions 请求 / 响应 / usage / tool / choice 编解码 |
| `openai_responses.rs` | OpenAI Responses 请求 / 响应 / usage / tool / `text.format` 编解码 |
| `anthropic.rs` | Anthropic Messages 请求 / 响应 / usage / tool / tool_use / tool_result / thinking 编解码 |
| `gemini.rs` | Gemini GenerateContent 请求 / 响应 / usage / functionDeclarations / inlineData / fileData 编解码 |
| `stream.rs` | `StreamTranslator` SSE 流事件状态机：四协议事件解码、四目标编码、工具 arguments 跨块分片拼接、流 usage 解码/编码 |
| `tests.rs` | 集成 / 断言测试套件（请求矩阵、响应矩阵、跨协议流路径、错误分支、golden 样本、schema/边界） |
| `HANDOFF.md` | 本交接文件 |

## 3. 公开 API 签名（源码原样复制）

### 3.1 门面（`mod.rs`）

```rust
pub fn convert_request(
    from: WireFormat,
    to: WireFormat,
    body: &Value,
) -> Result<Value, TranslateError>

pub fn convert_response(
    from: WireFormat,
    to: WireFormat,
    body: &Value,
) -> Result<Value, TranslateError>
```

- 同格式直通：`from == to` 时原样返回 `body.clone()`，不做改写。
- 异协议：`decode_request` / `decode_response`（先校验 `body.is_object()`，非对象返回 `TranslateError`）→ 归一化 → `encode_request` / `encode_response`。

### 3.2 协议标识（`ir.rs`）

```rust
pub enum WireFormat {
    OpenAiChat,
    OpenAiResponses,
    AnthropicMessages,
    GeminiGenerate,
}

impl WireFormat {
    pub fn as_str(self) -> &'static str;
    pub fn parse(s: &str) -> Option<WireFormat>;
}
```

`as_str`：`openai_chat` / `openai_responses` / `anthropic_messages` / `gemini_generate`。
`parse` 兼容别名：`chat` / `openai`、`responses`、`anthropic` / `messages`、`gemini` / `generatecontent`；未知串返回 `None`。

### 3.3 错误类型（`ir.rs`）

```rust
pub struct TranslateError {
    pub message: String,
}

impl TranslateError {
    pub fn new(msg: impl Into<String>) -> Self;
}
```

### 3.4 流状态机（`stream.rs`）

```rust
#[derive(Debug, Clone)]
pub struct StreamOutEvent {
    pub event: Option<String>,
    pub data: String,
}

impl StreamOutEvent {
    pub fn new(event: Option<&str>, data: &str) -> Self;
}

pub struct StreamTranslator { /* 私有 */ }

impl StreamTranslator {
    pub fn new(from: WireFormat, to: WireFormat) -> Self;
    pub fn push_event(
        &mut self,
        event_name: Option<&str>,
        data_json: &str,
    ) -> Result<Vec<StreamOutEvent>, TranslateError>;
    pub fn finish(&mut self) -> Result<Vec<StreamOutEvent>, TranslateError>;
}
```

- `push_event`：`data_json` 为 `"[DONE]"` 时直接转 `finish()`；否则先 `serde_json::from_str` 解析（坏 JSON → `invalid stream data` 错误），解码为增量事件后逐条 apply 并编码。
- `finish`：关闭尚未收尾的块、补发收尾事件（Anthropic `message_delta` + `message_stop`；Responses `response.completed`；Gemini 候选收尾；Chat 收尾 chunk + `[DONE]`）。

### 3.5 挂载方式（主仓集成建议，本层未执行）

主仓 `buddy-switch-core` 的模块声明中加一行即可（harness 已用 `#[path]` 独立挂载验证，零耦合）：

```rust
pub mod fusion_proto_translate;
```

## 4. 已实现的转换能力（对照任务书 §3）

### 4.1 请求体 12 个有向方向（4 源 × 3 目标）
Chat / Responses / Anthropic / Gemini 互为源目，全部解码→IR→编码。覆盖字段：
- **system / instructions**：OpenAI `system`/`developer` ↔ Anthropic 顶层 `system`（string 或 text blocks）↔ Gemini `systemInstruction.parts`；Responses 顶层 `instructions` 与 `input` 内 `developer`/`system`。
- **max_tokens**：Chat `max_tokens`/`max_completion_tokens` ↔ Anthropic `max_tokens`（缺省 16384）↔ Gemini `generationConfig.maxOutputTokens` ↔ Responses `max_output_tokens`。
- **工具与工具结果**：`tools[].function` ↔ Anthropic `tools[]`（`name`/`description`/`input_schema`）↔ Gemini `functionDeclarations`（schema 经 `schema.rs` 清洗）↔ Responses 扁平 `tools`。assistant `tool_calls` ↔ Anthropic `tool_use` ↔ Gemini `functionCall` ↔ Responses `function_call`；`role: "tool"` ↔ Anthropic `user` 内 `tool_result` ↔ Gemini `functionResponse` ↔ Responses `function_call_output`。
- **多模态**：`image_url`（http URL 与 `data:<mime>;base64,...`）↔ Anthropic `image`（base64/url source）↔ Gemini `inlineData` / `fileData` ↔ Responses `input_image`。
- **推理 / 思考**：`reasoning_effort` ↔ Anthropic `thinking`（`type: enabled` + `budget_tokens`）↔ Gemini `thinkingConfig` ↔ Responses `reasoning.effort`；thinking 文本保留。
- **tool_choice**：`Auto`/`None`/`Required`/`Tool(name)` ↔ Anthropic `{"type":"auto"|"none"|"any"|"tool","name":...}` ↔ Gemini `toolConfig.functionCallingConfig.mode`（`AUTO`/`NONE`/`ANY`）↔ Responses `tool_choice`。
- **response_format / schema**：`json_object`/`json_schema` ↔ Gemini `responseMimeType` + `responseSchema` ↔ Responses `text.format`。

### 4.2 非流式响应 12 个有向方向
文本与多块、tool call/use 提取、finish/stop reason 双向映射；usage（prompt/input、completion/output、缓存命中 `cached_tokens`/`cache_read_input_tokens`/`cachedContentTokenCount`、reasoning tokens）对齐；缺字段不伪造。Responses 非流式输出按 `output` item 数组处理（`output_text`/`function_call`/`reasoning`），不按 `choices`。

### 4.3 SSE 流状态机
- 事件源：Chat chunk（`delta.content` / `delta.tool_calls` 累积 / `reasoning_content` / `[DONE]`）、Anthropic（`message_start` / `content_block_start` / `content_block_delta`（`text_delta`/`input_json_delta`/`thinking_delta`）/ `content_block_stop` / `message_delta` / `message_stop`）、Gemini（`candidates[].content.parts` / `finishReason`）、Responses（`response.created` / `response.output_item.added` / `response.output_text.delta` / `response.function_call_arguments.delta` / `response.output_item.done` / `response.completed`）。
- 目标生命周期顺序合法；工具调用 arguments 跨多个 chunk 分片在 `ToolState.args` 累积，`finish` 时拼接为完整 JSON。

### 4.4 effort 档位常量（`effort.rs`，上游 `wire_effort.go` / `ir.go` / `modelprefs.go`）
- 档位表：`["none","minimal","low","medium","high","xhigh","max"]`。
- `none`/`minimal` → `low`；`ultra` → `max`；Responses `disabled` → `persistent`。
- Anthropic 预算：low 4096 / medium 10000 / high 24000 / xhigh·max·persistent 32000；反向阈值 4096 / 12000 / 24000。

## 5. 测试与编译结果

### 5.1 命令（全部经加锁脚本，绝不裸跑 cargo）

```bash
# 测试
bash /home/user/Doubao/chats/38412532716016421/work/w5-coord/cargo-locked.sh \
  /home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w5-b w5-b test -- --test-threads=2

# 仅编译检查（lib）
bash /home/user/Doubao/chats/38412532716016421/work/w5-coord/cargo-locked.sh \
  /home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w5-b w5-b check --lib
```

harness 目录：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w5-b`（`Cargo.toml` + `src/lib.rs`，`lib.rs` 用 `#[path=...]` 挂载本模块 `mod.rs`）。

### 5.2 最新测试结果（原文）

- 日志：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w5-b-20261230-115714-54075.log`
- `test result: ok. 106 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s`
- `[cargo-locked] cargo exited with code 0 in 1s`

### 5.3 编译检查结果（原文）

- 日志：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w5-b-20261230-115723-54795.log`
- `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 0.44s`
- `[cargo-locked] cargo exited with code 0 in 1s`
- 自有 staging `.rs` 源码 **0 warning**；日志中仅有的 4 条 `warning: unused dependency ...` 为 harness manifest 级 unused-dep 提示（`base64`/`hmac`/`sha2`/`urlencoding`），属规则允许项。

### 5.4 测试构成（共 106 个 `#[test]`）

| 分组 | 数量 | 说明 |
|:--|:--|
| 请求矩阵（`req_`） | 31 | 覆盖 12 个异协议方向 + 标量透传、tool_choice、多模态、effort、system、schema、response_format 等字段断言 |
| 响应矩阵（`resp_`） | 22 | 覆盖 12 个异协议方向 + usage 缓存对齐、reasoning 透传、finish_reason 映射、id/model 透传 |
| 跨协议流路径（`stream_`） | 21 | ≥8 条跨协议路径；含工具 arguments 分片跨块拼接等价、文本收集、usage/收尾 reason/id/model 透传、未知事件忽略 |
| 错误分支（`error_`） | 7 | 非对象请求 / 响应、坏 JSON 流、未知 Responses item、缺失 choices、标量 body、数值 body |
| 上游 golden（`golden_`） | 5 | 见 5.5 |
| schema / 规则边界 | 4 | enum/数组类型推断、布尔 schema 归一、嵌套 `x-` 键清洗 |
| 内聚单元测试 | 12 | `mod.rs` facade 3、`common.rs` 2、`effort.rs` 4、`schema.rs` 3 |

### 5.5 上游 golden 样本（5 组）

1. `golden_responses_to_chat_roles_and_calls` — Responses reasoning + function_call + function_call_output → Chat 角色与 tool_calls。
2. `golden_schema_drops_x_keys_and_true` — Schema 去 `x-` 私有键、布尔 schema `true→{}` / `false` 省略。
3. `golden_chat_multimodal_to_anthropic` — Chat system + 文本 + image data URL + assistant tool_calls + tool 结果 → Anthropic `system` / `image` / `tool_use` / `tool_result`。
4. `golden_gemini_function_roundtrip` — Gemini `inlineData` + `functionCall` + `functionResponse` → Chat tool_calls / tool 消息。
5. `golden_responses_reasoning_and_call` — Responses reasoning summary + function_call + output → Chat `reasoning_content` + tool_calls。

## 6. 上游（MG）与方案编号关联

- 上游只读根 `<MG>`：`/home/user/Doubao/chats/38412532716016421/work/fusion-w5-upstream/magpie-1161d7fa77716470b9113980abd2404f0cfa0b2b`（SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`，`internal/gateway/`）。
- 方案编号：COMP-13（HTTP 请求体压缩解码，属另一既有层，本模块不重复实现）；**FP-06 / 方案 §7 网关协议基础层**（本模块对应）。

对照的上游源码锚点（移植前已 Read 核对真实字段与规则）：

| 内核位置 | 上游 MG 文件 |
|:--|:--|
| Chat ↔ Responses | `chat_responses_body.go`、`responses_items.go`、`responses_end.go`、`chat_delta.go`、`chat_call_ids.go`、`responses.go`（`toChat`/`fromChat`/`toResponses` 段） |
| Chat ↔ Anthropic | `chat_messages.go`、`textcalls_anthropic.go`、`anthropic.go`、`anthropic_shapes.go`、`anthropic_as_sent.go`、`chattidy.go` |
| Chat ↔ Gemini | `gemini.go`、`gemini_parts.go`、`gemini_schema.go`、`gemini_level_body.go`、`gemini_budget_level.go`、`gemini_partial.go` |
| 公共 effort / format | `wire_effort.go`、`format.go`、`ir.go`（`effortOf`/`budgetOf`/`effortOfBudget`/`responsesEffort`） |

关键上游规则核对点：
- Anthropic `tool_choice`：`anthropic.go` 约 1902–1921（`none→{type:none}`、`required→{type:any}`、`name:→{type:tool}`）。
- Gemini 响应顶层 `responseId` / `modelVersion`：`gemini.go:838`（`candidates` 同级 `modelVersion`、`responseId`）。
- Gemini `responseMimeType`：`gemini.go:301`（`application/json` 前缀判定为 JSON 对象格式）。
- Schema 布尔 / `x-` 键清洗：`gemini_schema.go`（`true→{}`、`false` 省略、去厂商私有键）。
- effort 预算常量：`wire_effort.go` / `ir.go` `budgetOf`、`effortOfBudget`。

## 7. 已知差异与注意事项

- 工具选择 / 工具数组：Anthropic、Gemini、Responses 编码器在工具列表为空时不输出对应的 `tool_choice` / `toolConfig`（与上游按工具可用性下发的做法一致）；测试夹具在断言 tool_choice 时携带了最小工具数组。
- 缓存 token：OpenAI `cached_tokens`、Anthropic `cache_read_input_tokens`、Gemini `cachedContentTokenCount` 在解码侧交叉填充到 IR，编码侧取 `cached_tokens.or(cache_read)` 兜底，保证跨协议 round-trip 不丢缓存命中计数。
- 本内核不做 base64 解码 / 重编码，图像 payload 以原始 base64 字符串透传（与上游字节级保留语义一致）；未引入 `base64` crate 依赖。
- 流状态机为同步纯内存实现，不持有 tokio / 网络 / 文件句柄。
