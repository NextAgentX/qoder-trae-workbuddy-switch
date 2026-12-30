# Wave 6 轨道 A `fusion_wire_compression` 交接文档（COMP-13）

## 1. 交付边界与文件清单

模块目录（独占，未触碰其它 `fusion_*` 兄弟模块）：
`/home/user/Doubao/chats/38412532716016421/work/wave5-drop/crates/buddy-switch-core/src/modules/fusion_wire_compression/`

| 文件 | 职责 |
|:--|:--|
| `mod.rs` | 模块入口；`pub mod coding/decode/headers/outbound/preview`；重导出两个预览纯函数。自包含，无 `crate::` 引用、不 import 兄弟模块。 |
| `coding.rs` | 编码识别、别名归一（`x-gzip`/`zst`）、逗号链解析、支持性判定。 |
| `decode.rs` | 有界解压（4 KiB 逐块读、输出预算熔断）、膨胀比熔断、deflate zlib→raw 回退（含 `TooLarge` 也回退）、堆叠编码逆序剥离、解码统计量。 |
| `headers.rs` | 解压后 / 出站压缩后的实体头改写纯函数（`HeaderList` 为 `Vec<(String, String)>`，键大小写不敏感）。 |
| `outbound.rs` | zstd 白名单、拒绝检测、zstd 压缩、明文会话记忆表（容量 1024，写满整体清空）与首轮计划 / 重试决策状态机。 |
| `preview.rs` | 两个跨层干跑预览纯函数：解码预览、出站决策预览（不回显原始明文整包）。 |

依赖：标准库 + 白名单 crate（`serde_json`/`sha2`/`base64`/`flate2`(rust_backend)/`brotli 9.1.3`/`ruzstd 0.9`）。
未使用 `hex`/`regex`/`tokio`/`reqwest`/`rand`/`tempfile`；无 `todo!()`/`unimplemented!()`。

## 2. 公开 API 完整签名

### `coding`
```rust
pub fn is_supported_coding(coding: &str) -> bool
pub fn split_codings(content_encoding: &str) -> Vec<String>
pub fn is_supported_content_encoding(content_encoding: &str) -> bool
pub fn canonical_coding(coding: &str) -> Option<&'static str>
```

### `decode`
```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeLimits {
    pub max_output_bytes: usize,        // 默认 32 MiB
    pub max_expansion_ratio: u64,       // 默认 1000（1000:1）
    pub exempt_input_bytes: usize,      // 默认 1024（输入 < 1 KiB 豁免膨胀比熔断）
}
impl Default for DecodeLimits

#[derive(Debug)]
pub enum DecodeError {
    Io(String),
    TooLarge { limit: usize },
    UnsupportedEncoding(String),
}
impl Display for DecodeError   // 文案不含请求体明文；impl std::error::Error

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecodeStats {
    pub bytes_out: usize,
    pub stages: usize,
    pub deflate_fallback: bool,
}

pub fn decompress_body(
    content_encoding: Option<&str>,
    body: &[u8],
    limits: &DecodeLimits,
) -> Result<Option<Vec<u8>>, DecodeError>

pub fn decompress_body_with_stats(
    content_encoding: Option<&str>,
    body: &[u8],
    limits: &DecodeLimits,
) -> Result<Option<(Vec<u8>, DecodeStats)>, DecodeError>

pub fn decompress_unbounded(
    content_encoding: Option<&str>,
    body: &[u8],
) -> Result<Option<Vec<u8>>, DecodeError>
```

### `headers`
```rust
pub type HeaderList = Vec<(String, String)>;
pub fn header_value<'a>(headers: &'a HeaderList, name: &str) -> Option<&'a str>
pub fn has_header(headers: &HeaderList, name: &str) -> bool
pub fn headers_for_decoded_body(headers: &HeaderList, decoded_len: u64) -> HeaderList
pub fn headers_for_encoded_body(headers: &HeaderList, encoding: &str, encoded_len: u64) -> HeaderList
```

### `outbound`
```rust
pub const MIN_BODY_BYTES: usize        // 64 * 1024
pub const OFFLOAD_BODY_BYTES: usize     // 1024 * 1024（保留对齐上游；同步实现不做线程卸载）
pub const ZSTD_LEVEL: i32               // 3（上游口径；实际 ruzstd 级别见 §5 差异 1）
pub const MAX_PLAIN_SESSIONS: usize     // 1024

pub fn accepts_zstd_request(url: &str) -> bool
pub fn is_compression_rejection(body: &[u8]) -> bool
pub fn status_rejection(status: u16, body: &[u8]) -> bool
pub fn zstd_compress(plain: &[u8]) -> Option<Vec<u8>>

#[derive(Debug, Default, Clone)]
pub struct PlainSessionTracker { /* 私有 sessions: HashSet<String> */ }
impl PlainSessionTracker {
    pub fn new() -> Self
    pub fn len(&self) -> usize
    pub fn is_empty(&self) -> bool
    pub fn is_remembered(&self, session_id: &str) -> bool
    pub fn sends_plain_body(&self, session_id: &str, session_client_provided: bool) -> bool
    pub fn remember(&mut self, session_id: &str, session_client_provided: bool)
    pub fn remembered(&self) -> Vec<&str>
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutboundPlan { SendPlain, CompressZstd }

#[derive(Clone, Copy, Debug)]
pub struct OutboundRequest<'a> {
    pub url: &'a str,
    pub method: &'a str,
    pub body_len: u64,
    pub has_content_encoding: bool,
    pub session_id: &'a str,
    pub session_client_provided: bool,
}

pub fn plan_outbound(req: &OutboundRequest, tracker: &PlainSessionTracker) -> OutboundPlan

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetryDecision { KeepResponse, RetryPlain }

pub fn after_compressed_response(status: u16, body: &[u8]) -> RetryDecision
pub fn after_plain_retry(
    tracker: &mut PlainSessionTracker,
    session_id: &str,
    session_client_provided: bool,
    retry_success: bool,
)
```

### `preview`（`mod.rs` 已 `pub use` 导出）
```rust
pub fn decode_body_preview(content_encoding: Option<String>, body_b64: String) -> serde_json::Value
pub fn outbound_compression_decision_preview(
    url: String,
    method: String,
    body_len: u64,
    has_content_encoding: bool,
    session_client_provided: bool,
    remembered_sessions_json: Option<String>,
    simulate_status: Option<u16>,
) -> serde_json::Value
```

## 3. 测试证据（vm 独立 `#[path]` harness）

- Harness：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w6-a`
- 生成命令（`--with-codec` 已带 flate2/brotli/ruzstd，未改 Cargo.toml 加其它 crate）：
  ```bash
  python3 /home/user/Doubao/chats/38412532716016421/work/w5-coord/setup_harness_w6.py \
    --tag w6-a --name fusion_wire_compression \
    --src .../fusion_wire_compression/mod.rs --with-codec
  ```
- 测试命令：`bash "$W5/cargo-locked.sh" "$W5/harnesses/w6-a" w6-a test -- --test-threads=2`
- 最新测试日志（绝对路径）：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w6-a-20261230-115001-39383.log`
  - 结果：`test result: ok. 76 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`，`[cargo-locked] cargo exited with code 0`。
- `check --lib` 命令：`bash "$W5/cargo-locked.sh" "$W5/harnesses/w6-a" w6-a check --lib`
- 最新 check 日志（绝对路径）：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w6-a-20261230-115211-44108.log`
  - 结果：`Finished dev profile ...`，`[cargo-locked] cargo exited with code 0`。自有源码 0 warning；日志里仅有的 3 条 `unused dependency`（hmac/serde/urlencoding）是 harness manifest 级警告，按 COMMON-RULES §4 不计入源码 warning。
- 测试分布：coding 7、decode 27、headers 5、outbound 26、preview 11（合计 76）。全部纯 Rust、无 Linux 专属命令、无子进程依赖，Windows 正式 crate 下可直接跑。

## 4. 上游锚点逐项对账

上游固定 SHA `c4c6674d53fcbe511d9880bd089f2ee062ab169a`（farion1231/cc-switch）。

### 4.1 `src-tauri/src/proxy/content_encoding.rs`
| 上游事实 | 本模块实现 |
|:--|:--|
| 支持集合 `gzip/x-gzip/deflate/br/zstd/zst`（第 26 行） | `coding::is_supported_coding` / `canonical_coding` 一致，`x-gzip`、`zst` 别名均覆盖并有单测。 |
| `split_codings`：逗号分隔、trim、剔除空值与 `identity`（第 14–20 行） | 一致；额外做小写归一（上游 `get_content_encoding` 整体小写，等价口径）。 |
| 链中任一编码不支持 → 整体 `Ok(None)` 保头透传（第 143–146 行） | `decompress_body` 前置 `canonical_coding` 全量校验，不支持返回 `Ok(None)`；有测试。 |
| 堆叠编码按应用顺序列出，解压反向（第 130、148–157 行） | `decompress_body_with_stats` 对 `codings.iter().rev()` 逐阶段解码；gzip+br、deflate+gzip、zstd+br 三条往返逐字节相等测试。 |
| deflate 先 zlib（RFC 1950），失败回退 raw（RFC 1951）；`TooLarge` 也回退（第 97–111 行） | `decode::decompress_single`：zlib 失败（`Io` 或 `TooLarge`）即回退 `DeflateDecoder`；`DecodeStats.deflate_fallback` 记录回退；zlib 合规流、raw 裸流、双模式失败非 panic 三态均有测试。 |
| `read_with_output_limit` 预算耗尽即中止（第 71–84 行） | 4 KiB 逐块读，追加前先检查 `out.len()+n > max_output_bytes`，超预算立即 `TooLarge`；gzip/zstd/br/堆叠中间产物炸弹测试均返回 `TooLarge`。 |
| 重复 `content-encoding` 头按 `, ` 合并（第 183–197 行） | 本模块上游适配层未接入；链解析接受逗号拼接值，合并由未来 HTTP 接线侧完成。 |

### 4.2 `src-tauri/src/proxy/forwarder/request_compression.rs`
| 上游事实 | 本模块实现 |
|:--|:--|
| `MIN_BODY_BYTES = 64 KiB`（第 14 行）；恰好 64 KiB 应压（`< MIN` 才明文） | `outbound::MIN_BODY_BYTES`；64 KiB-1 明文、64 KiB 压缩的边界测试。 |
| `OFFLOAD_BODY_BYTES = 1 MiB`、`ZSTD_LEVEL = 3`、`REJECTION_BODY_TIMEOUT = 10s`、`MAX_PLAIN_SESSIONS = 1024`（第 16–21 行） | 常量按原值保留；10s 超时属运行时接线（见 §6 未完成边界）。 |
| `accepts_zstd_request`：`https` + host 忽略大小写 `chatgpt.com` + path 精确 `/backend-api/codex/responses`（第 151–160 行） | `outbound::accepts_zstd_request`；正/反例对拍对齐上游 `only_the_chatgpt_responses_endpoint_is_compressed` 语料：官方路径、带 query 为 true；同域其它端点、`chatgpt.com.example.com` 仿冒、第三方域名、http、OpenAI/Anthropic 域名、畸形 URL 为 false。 |
| 不压缩条件：`!compress` / 体 < 64 KiB / 已带 `Content-Encoding` / 命中明文记忆表（第 86–92 行） | `plan_outbound` 同四分支；逐分支测试。 |
| 压缩失败或没变小 → 发原文（第 175 行） | `zstd_compress` 仅在 `compressed.len() < plain.len()` 时返回 `Some`。 |
| 415 直接拒绝；400 读正文判压缩特征；其它状态不拒绝（第 185–189、215–232 行） | `status_rejection` + `is_compression_rejection`：`detail == "Bad Request"` 命中；`error.code/message/detail` 小写文本含 `content-encoding`/`body_encoding`/`zstd`/`decompress` 命中；普通参数错误、非 JSON、纯字符串 `Bad Request` 判 false，与上游测试语料一致。 |
| 原文重发成功 + `session_client_provided` → 记忆；失败不记；本地生成会话 ID 不记（第 118–122、135–146 行） | `after_plain_retry` + `PlainSessionTracker::remember` 同语义；四态测试（成功记、失败不记、本地 ID 不记、跨会话不串）。 |
| 记忆表容量 1024，满了 `clear()` 整体清空（非 FIFO）（第 142–145 行） | `remember` 达上限先 `clear()` 再插入；打满 1024 后第 1025 个加入的淘汰行为测试（旧会话全失、仅剩新会话）。 |

## 5. 与上游 / 方案的有意差异（诚实标注）

1. **zstd 压缩级别**：上游用 C 版 `zstd::stream::encode_all` level 3；白名单内纯 Rust 替代 `ruzstd 0.9`，其 `CompressionLevel` 只实现 `Fastest`（≈ level 1），`Default`（≈ level 3）标注 UNIMPLEMENTED。`zstd_compress` 用 `Fastest`；往返正确性、“变小才保留”语义与上游一致，压缩率级别不等价。
2. **头改写纯函数上游不存在**：`headers_for_decoded_body/headers_for_encoded_body` 是本模块按 HTTP 语义补全的——body 表示形式变化后剥除 `Content-MD5`/`Digest`，更新 `Content-Length`，剥除与长度冲突的 `Transfer-Encoding: chunked`。上游 `content_encoding.rs` 未提供对应助手。
3. **膨胀比熔断为本仓加固**：上游只有绝对输出预算；本模块 `DecodeLimits.max_expansion_ratio`（默认 1000:1）+ `exempt_input_bytes`（1 KiB 豁免）为额外防护，可配置、可关闭。
4. **同步状态机**：上游跑在 tokio 异步运行时（`spawn_blocking` 卸载、10s 超时）；本模块为纯同步纯函数 / 内存状态机，无 runtime 依赖。
5. **URI 解析自实现**：按 `http::Uri` 的 scheme/host/path 语义自写解析（剥 userinfo、端口、query/fragment）；端口按 `http::Uri::host()` 口径从 host 中剥离，未纳入白名单拒绝条件（上游语料无端口用例）。
6. **deflate `TooLarge` 回退分支**：上游源码里 zlib 错误与 `TooLarge` 共用同一个 `Err(_) =>` 回退分支；本模块一致实现。回退成功路径（raw 合法流）由单测核验 `deflate_fallback=true`；“zlib 阶段先报 `TooLarge`、raw 再成功”这一特定错误序未单独构造向量断言（上游代码本身也未区分两种错误源再回退）。

## 6. 未完成边界（未接主网关 / 外部条件）

- **未挂载 Tauri / 主网关 HTTP 转发链路**：本模块只提供纯逻辑与内存状态机；没有真实请求发送、真实响应读取、头映射到 axum/hyper `HeaderMap`、`session_token` 提取与会话 ID 绑定。
- **拒绝正文读取超时**：上游 10s `REJECTION_BODY_TIMEOUT` 与 `MAX_RESPONSE_BODY_BYTES` 读取在接线侧实现；`status_rejection` 只接收已读好的正文字节。
- **大 body 阻塞线程池卸载**：`OFFLOAD_BODY_BYTES` 之上的 `spawn_blocking` 属 runtime 接线，本模块同步压缩。
- **预览函数未接 UI / 诊断命令**：`decode_body_preview` / `outbound_compression_decision_preview` 为干跑纯函数，返回 JSON Value；未暴露到 Tauri command。
- **无真机 / 网络集成测试**：所有往返均在 harness 内用白名单 codec crate 自压自解；未对真实上游端点发请求。
- **响应侧 / 请求侧共用解压**：上游请求侧、响应侧共用同一套解压；本模块提供共用解码器，两侧接线由后续轨道接入。

## 7. COMP-13 acceptance 覆盖对照

- 「同一 Anthropic/OpenAI 请求分别以明文、gzip、zstd、br（再加 deflate）发送，上游收到等价 JSON 且解码后逐字节相等」：纯逻辑层已覆盖——`anthropic_and_openai_json_roundtrip_through_each_codec` 对两种 JSON 经 gzip/deflate/br/zstd 解压后字节相等、`serde_json::Value` 相等；含中文、emoji、嵌套 tool_calls。
- 「1000:1 膨胀炸弹在解压超过阈值前中止并返回错误而非 OOM」：已覆盖——8 MiB 全零 gzip/zstd/br 炸弹与堆叠中间产物均在 1 MiB 预算处返回 `TooLarge`；逐块读、追加前预算检查，不先整包展开；小样本豁免场景有测试。
- 「出站拒绝 → 原文重发 → 成功则记忆黑名单」状态机：纯逻辑层已覆盖（计划、415/400 拒绝判定、重试决策、记忆表容量与清空淘汰）。
