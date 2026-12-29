//! Trae CN `create_agent_task`（agent v3）出站协议（issue #347 第二轮）。
//!
//! ## 为什么需要它
//!
//! 2026-12-21 起 Trae CN 网关对部分账号的 `llm_utils_chat` 做**端点级拒绝**：
//! 一律回 `HTTP 403 {"code":4011,"message":"access_rejected [U002]"}`，
//! 而同一账号的官方客户端仍能正常对话（issue #347 反馈；社区同形态问题见
//! magpie-community/plugins#2836、iJetLi/dsh-providers-hub#291/#292）。
//! 根因在于官方客户端走的是另一条通道：`POST /api/agent/v3/create_agent_task`
//! （请求体 AES-256-GCM 加封 + 任务事件流），社区开源实现
//! （magpie `packages/trae/agentv3.mjs`，MIT；dsh-providers-hub
//! `trae-agent-task-wire.ts` / `trae-agent-task.ts`，MIT）已验证该端点对这类账号
//! 仍返回 200。本模块按其线格式（wire format）独立移植，不引入外部代码。
//!
//! ## 它做什么
//!
//! 1. 把「原始 OpenAI 请求体（`raw`）+ 已改写好的 `llm_utils_chat` 请求体（`prepared`）」
//!    组装成 v3 请求体（[`build_v3_body`]）：消息拍平、工具声明、SOLO 变量、Max 字段；
//! 2. AES-256-GCM 加封（[`seal`]）并生成 v3 出站头（[`v3_headers`]）；
//! 3. 把 v3 任务事件流**就地翻译回**本网关既有的 SOLO 事件流
//!    （[`v3_stream_to_solo`]）：`output` / `token_usage` / `done` / `error`，
//!    后续 `sse::stream_convert` / `sse::aggregate` 一行不改。
//!
//! ## 已知边界
//!
//! - **带图消息不走回退**：图片上传链路未移植，[`build_v3_body`] 返回 `None`，
//!   调用方继续走原 `llm_utils_chat` 路径（拿到原错误）。
//! - 非 solo 通道（`git_ai` / `multimodal`）不走回退：dsh 的实现明确这两个通道
//!   无法用 agent task 协议承载。

use std::collections::{HashMap, HashSet};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use axum::body::Bytes;
use base64::Engine as _;
use futures_util::StreamExt;
use serde_json::{json, Map, Value};

use super::TRAE_APP_ID;

/// v3 端点路径（拼在 `state.upstream` 之后）。
pub const V3_PATH: &str = "/api/agent/v3/create_agent_task";

/// v3 插件渠道头。
const V3_PLUGIN_CHANNEL: &str = "stable_cn";

/// 出站 IDE 版本（issue #347 第三轮）：优先读本机已安装客户端版本，探测不到或更旧才
/// 回落核心层常量；解析口径见 `buddy_switch_core::modules::trae::versions`。
fn v3_client_version() -> String {
    buddy_switch_core::modules::trae::versions::v3_ide_version()
}

/// 出站配套版本码（口径与 [`v3_client_version`] 同）。
fn v3_client_code() -> String {
    buddy_switch_core::modules::trae::versions::v3_ide_version_code()
}

/// AES-256 根密钥（32 字节 hex）。
///
/// 来源：magpie `agentv3.mjs` 的 `BASE_KEY`，与公开实现 trae2api-hub
/// `trae_agent_v3.py` 的 `DEFAULT_BASE_KEY_HEX` 逐字一致。它只是官方客户端
/// 内置的混淆密钥，不是账号凭据；每次请求仍会与随机 salt XOR 派生会话密钥。
///
/// 以 hex 原样保存（与参考实现同形），避免再做一次编码转换时抄错：
/// issue #347 第二轮曾把常量写成一个错误的 base64 值，导致服务端解封失败，
/// 对 `create_agent_task` 一律回 `HTTP 400 {"error":"crypto decrypt failed"}`。
const V3_BASE_KEY_HEX: &str = "6195f24ca4d430f8a4833de7db8dac37d148a084e7464a351ffa68585c16b955";

/// 解码后的 32 字节根密钥。
fn base_key() -> [u8; 32] {
    let raw = hex_decode(V3_BASE_KEY_HEX).expect("v3 根密钥必须是合法 hex");
    let mut key = [0u8; 32];
    key.copy_from_slice(&raw);
    key
}

/// 一次加封的结果：HTTP 体（base64 文本）+ 两颗校验头（`pin` / `at`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    /// 直接作为 HTTP 请求体发送的 base64 文本（`nonce ‖ ciphertext ‖ tag`）。
    pub body: String,
    /// `X-Request-Pin`：salt 的 hex。
    pub pin: String,
    /// `X-Requested-At`：秒级时间戳（AAD 原文）。
    pub at: String,
}

/// 用指定 salt / nonce 加封（测试可复现；生产走 [`seal`] 随机化）。
///
/// 线格式：`key = BASE_KEY` 前 8 字节与 `salt` 逐字节 XOR；AES-256-GCM，
/// AAD = ASCII(`at`)；密文 = `ciphertext ‖ tag(16)`；`body = base64(nonce ‖ 密文)`。
pub fn seal_with(plain: &str, at: u64, salt: [u8; 8], nonce: [u8; 12]) -> Option<Sealed> {
    let mut key = base_key();
    for (byte, s) in key.iter_mut().take(8).zip(salt.iter()) {
        *byte ^= *s;
    }
    let cipher = Aes256Gcm::new_from_slice(&key).ok()?;
    let at_text = at.to_string();
    let sealed = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: plain.as_bytes(),
                aad: at_text.as_bytes(),
            },
        )
        .ok()?;
    let mut blob = Vec::with_capacity(12 + sealed.len());
    blob.extend_from_slice(&nonce);
    blob.extend_from_slice(&sealed);
    Some(Sealed {
        body: base64::engine::general_purpose::STANDARD.encode(&blob),
        pin: hex(salt.iter().copied()),
        at: at_text,
    })
}

/// 随机 salt（8 字节）+ nonce（12 字节）加封。随机源用 `Uuid::new_v4`（OS CSPRNG）。
pub fn seal(plain: &str, at: u64) -> Option<Sealed> {
    let a = uuid::Uuid::new_v4().into_bytes();
    let b = uuid::Uuid::new_v4().into_bytes();
    let mut salt = [0u8; 8];
    salt.copy_from_slice(&a[..8]);
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&b[..12]);
    seal_with(plain, at, salt, nonce)
}

/// [`seal_with`] 的逆运算（测试与排查用）。
pub fn unseal(body: &str, pin: &str, at: &str) -> Option<String> {
    let blob = base64::engine::general_purpose::STANDARD
        .decode(body)
        .ok()?;
    if blob.len() < 12 + 16 {
        return None;
    }
    let salt = hex_decode(pin)?;
    if salt.len() != 8 {
        return None;
    }
    let mut key = base_key();
    for (byte, s) in key.iter_mut().take(8).zip(salt.iter()) {
        *byte ^= *s;
    }
    let cipher = Aes256Gcm::new_from_slice(&key).ok()?;
    let plain = cipher
        .decrypt(
            Nonce::from_slice(&blob[..12]),
            Payload {
                msg: &blob[12..],
                aad: at.as_bytes(),
            },
        )
        .ok()?;
    String::from_utf8(plain).ok()
}

fn hex(bytes: impl Iterator<Item = u8>) -> String {
    let mut out = String::new();
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    let trimmed = text.trim();
    if trimmed.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(trimmed.len() / 2);
    let bytes = trimmed.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let pair = std::str::from_utf8(&bytes[index..index + 2]).ok()?;
        out.push(u8::from_str_radix(pair, 16).ok()?);
        index += 2;
    }
    Some(out)
}

/// 生成 v3 出站请求头（名字大小写不敏感；HTTP/2 会小写）。
///
/// 与 magpie `v3Headers` / dsh `buildAgentTaskHeaders` 对齐：`TraeClient/TTNet` UA、
/// `Authorization: Cloud-IDE-JWT` + `X-Ide-Token` + `X-Cloudide-Token` 三通道、
/// `X-User-Region: CN`、以及 `X-Request-Pin` / `X-Requested-At`（服务端解封所需）。
pub fn v3_headers(
    jwt: &str,
    uid: &str,
    device_id: &str,
    machine_id: &str,
    sealed: &Sealed,
    now_ms: i64,
) -> Vec<(&'static str, String)> {
    let a = uuid::Uuid::new_v4().simple().to_string();
    let b = uuid::Uuid::new_v4().simple().to_string();
    let c = uuid::Uuid::new_v4().simple().to_string();
    let trace = format!("{}{}", &a[..16], &b[..16]);
    let span = &c[..16];
    let request_uuid = uuid::Uuid::new_v4().to_string();
    let ide_version = v3_client_version();
    let ide_version_code = v3_client_code();
    vec![
        ("Content-Type", "application/json".to_string()),
        ("Accept", "text/event-stream".to_string()),
        ("Accept-Encoding", "identity".to_string()),
        ("User-Agent", "TraeClient/TTNet".to_string()),
        ("Authorization", format!("Cloud-IDE-JWT {jwt}")),
        ("X-Cloudide-Token", jwt.to_string()),
        ("X-Ide-Token", jwt.to_string()),
        ("X-Uid", uid.to_string()),
        ("X-App-Id", TRAE_APP_ID.to_string()),
        ("App-Version", ide_version.clone()),
        ("X-App-Version", ide_version.clone()),
        ("X-Ide-Version", ide_version.clone()),
        ("X-Ide-Version-Code", ide_version_code.clone()),
        ("X-App-Version-Code", ide_version_code.clone()),
        ("X-Ide-Version-Type", "stable".to_string()),
        ("X-Plugin-Channel", V3_PLUGIN_CHANNEL.to_string()),
        ("Package-Type", "stable_cn".to_string()),
        ("X-Device-Id", device_id.to_string()),
        ("X-Machine-Id", machine_id.to_string()),
        ("X-Device-Type", "windows".to_string()),
        ("X-Device-Cpu", "Intel".to_string()),
        ("X-OS-Version", "Windows 11 Pro".to_string()),
        ("X-Device-Brand", "All%20Series".to_string()),
        ("Request-Traffic-Type", "prod".to_string()),
        ("X-User-Region", "CN".to_string()),
        ("X-Harness", "1".to_string()),
        ("X-Bridge-Transport", "aha".to_string()),
        ("X-Agent-Host-Type", "0".to_string()),
        ("X-Lgw-Req-Sdk-Type", "3".to_string()),
        ("X-Custom-Trace-Id", trace.clone()),
        ("Traceparent", format!("00-{trace}-{span}-01")),
        ("X-Flow-Traceparent", format!("04-{trace}-{span}-01")),
        ("X-Request-Id", format!("req_{request_uuid}")),
        ("X-Trae-Request-Id", request_uuid),
        ("X-Request-Pin", sealed.pin.clone()),
        ("X-Requested-At", sealed.at.clone()),
        ("X-Requested-At-Ms", now_ms.to_string()),
    ]
}

// ---------------------------------------------------------------------------
// 请求体组装
// ---------------------------------------------------------------------------

/// 工具声明（由 `tools` + `tool_choice` 过滤后的结果）。
#[derive(Debug, Clone)]
struct OfferedTool {
    name: String,
    description: String,
    parameters: Value,
}

/// 调用方声明的工具名集合（供事件流里 `run_mcp` / `client_` 前缀调用解包）。
pub fn declared_tool_names(raw: &Value) -> HashSet<String> {
    offered_tools(raw)
        .into_iter()
        .map(|tool| tool.name)
        .collect()
}

fn offered_tools(raw: &Value) -> Vec<OfferedTool> {
    let choice = raw.get("tool_choice");
    if choice.and_then(Value::as_str) == Some("none") {
        return Vec::new();
    }
    // `tool_choice` 指定了具体函数 ⇒ 只保留该函数；`auto` / `required` / 缺省 ⇒ 全留。
    let only = match choice {
        Some(Value::Object(map)) => map
            .get("function")
            .and_then(|f| f.get("name"))
            .or_else(|| map.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
        Some(Value::String(text)) if !matches!(text.as_str(), "" | "auto" | "required" | "any") => {
            text.trim().to_string()
        }
        _ => String::new(),
    };
    let mut out: Vec<OfferedTool> = Vec::new();
    let Some(tools) = raw.get("tools").and_then(Value::as_array) else {
        return out;
    };
    for tool in tools {
        let func = tool
            .get("function")
            .filter(|v| v.is_object())
            .unwrap_or(tool);
        let name = func
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if name.is_empty() {
            continue;
        }
        if !only.is_empty() && name != only {
            continue;
        }
        if out.iter().any(|existing| existing.name == name) {
            continue;
        }
        let description = func
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let parameters = func
            .get("parameters")
            .cloned()
            .filter(|v| v.is_object())
            .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
        out.push(OfferedTool {
            name,
            description,
            parameters,
        });
    }
    out
}

/// 拍平消息时遇到图片（本期不支持）⇒ `Err(())`。
fn content_text(content: Option<&Value>) -> Result<String, ()> {
    let Some(content) = content else {
        return Ok(String::new());
    };
    match content {
        Value::Null => Ok(String::new()),
        Value::String(text) => Ok(text.clone()),
        Value::Array(parts) => {
            let mut chunks: Vec<String> = Vec::new();
            for part in parts {
                match part {
                    Value::String(text) => chunks.push(text.clone()),
                    Value::Object(map) => {
                        let kind = map.get("type").and_then(Value::as_str).unwrap_or("");
                        if matches!(kind, "image_url" | "image" | "input_image")
                            || map.contains_key("image_url")
                            || map.contains_key("image")
                        {
                            return Err(());
                        }
                        let text = map
                            .get("text")
                            .and_then(Value::as_str)
                            .or_else(|| map.get("content").and_then(Value::as_str));
                        if let Some(text) = text {
                            chunks.push(text.to_string());
                        }
                    }
                    _ => {}
                }
            }
            Ok(chunks.join("\n"))
        }
        Value::Object(map) => {
            if map.contains_key("image_url") || map.contains_key("image") {
                return Err(());
            }
            Ok(map
                .get("text")
                .and_then(Value::as_str)
                .or_else(|| map.get("content").and_then(Value::as_str))
                .unwrap_or("")
                .to_string())
        }
        _ => Ok(String::new()),
    }
}

/// 消息拍平：system/developer 汇总成 system 指令；正文与工具调用/结果拍成一段文本。
///
/// 形状对齐 dsh `flatten` / magpie `v3Body`：`User: …`、`Assistant: …` 后跟
/// `[Assistant called tool <name> (call_id=<id>) with arguments: <args>]`、
/// `Tool result (call_id=<id>[, name=…]):\n<text>`，块间以空行分隔。
/// 返回 `Err(())` 表示含图（不走 v3）。
fn flatten_messages(messages: &[Value]) -> Result<Option<(String, Option<String>)>, ()> {
    let mut system_parts: Vec<String> = Vec::new();
    let mut blocks: Vec<String> = Vec::new();
    // 先收工具名映射：OpenAI 的 tool 消息不一定带 name，靠前文 assistant.tool_calls 补齐。
    let mut tool_names: HashMap<String, String> = HashMap::new();
    for message in messages {
        let role = message.get("role").and_then(Value::as_str).unwrap_or("");
        if matches!(role, "assistant" | "model") {
            if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
                for call in calls {
                    collect_tool_name(call, &mut tool_names);
                }
            }
            if let Some(call) = message.get("function_call").filter(|v| v.is_object()) {
                collect_tool_name(call, &mut tool_names);
            }
        }
    }

    for message in messages {
        let role = message.get("role").and_then(Value::as_str).unwrap_or("");
        let text = content_text(message.get("content"))?;
        let text = text.trim().to_string();
        match role {
            "system" | "developer" => {
                if !text.is_empty() {
                    system_parts.push(text);
                }
            }
            "user" => {
                blocks.push(format!("User: {text}"));
            }
            "assistant" | "model" => {
                let mut block = if text.is_empty() {
                    "Assistant:".to_string()
                } else {
                    format!("Assistant: {text}")
                };
                if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
                    for call in calls {
                        block.push_str(&tool_call_note(call));
                    }
                }
                if let Some(call) = message.get("function_call").filter(|v| v.is_object()) {
                    block.push_str(&tool_call_note(call));
                }
                blocks.push(block);
            }
            "tool" | "function" => {
                let id = message
                    .get("tool_call_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let name = message
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| tool_names.get(&id).cloned());
                let suffix = match name.as_deref().filter(|n| !n.is_empty()) {
                    Some(name) => format!(", name={name}"),
                    None => String::new(),
                };
                blocks.push(format!("Tool result (call_id={id}{suffix}):\n{text}"));
            }
            other => {
                if !text.is_empty() {
                    blocks.push(format!("{other}: {text}"));
                }
            }
        }
    }

    if blocks.is_empty() {
        return Ok(None);
    }
    let system = if system_parts.is_empty() {
        None
    } else {
        Some(system_parts.join("\n\n"))
    };
    Ok(Some((blocks.join("\n\n"), system)))
}

fn collect_tool_name(call: &Value, out: &mut HashMap<String, String>) {
    let func = call.get("function").unwrap_or(call);
    let name = func.get("name").and_then(Value::as_str).unwrap_or("");
    let id = call.get("id").and_then(Value::as_str).unwrap_or("");
    if !id.is_empty() && !name.is_empty() {
        out.insert(id.to_string(), name.to_string());
    }
}

fn args_to_text(args: Option<&Value>) -> String {
    match args {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn tool_call_note(call: &Value) -> String {
    let func = call.get("function").unwrap_or(call);
    let name = func.get("name").and_then(Value::as_str).unwrap_or("");
    let id = call.get("id").and_then(Value::as_str).unwrap_or("");
    let args = args_to_text(func.get("arguments"));
    format!("\n[Assistant called tool {name} (call_id={id}) with arguments: {args}]")
}

/// 工具声明提示（只在声明了工具时附在 prompt 末尾）。
fn tool_note(names: &[String]) -> Option<String> {
    if names.is_empty() {
        return None;
    }
    Some(format!(
        "Available tools: {}.\nOnly these can be run in this conversation. Call one through run_mcp, with server_name \"client\" and tool_name exactly as written here. A call to any other name fails, even if an earlier turn made one.",
        names.join(",")
    ))
}

/// 本轮带回了工具结果时的收尾提示（dsh `TOOL_RESULT_FOLLOWUP_NOTE`）：
/// 避免模型反复以相同参数重调同一工具。
const TOOL_RESULT_FOLLOWUP_NOTE: &str = "[System] The tool result(s) above are the completed results of the tool calls made for this turn. Do NOT call the same tool with the same arguments again. If you now have enough information to answer the user, reply directly in plain text.";

/// Trae CN 2026-12-26 起对 `available_tool_list` 做数量校验：实测 0–9 项 → 403
/// `access_rejected [U002]`，10 项及以上 → 200（对照实现见 dsh-connect-trae 4.20.2）。
/// 该字段是**工具名字符串列表**：真实工具用 `client_<name>`（与 `mcp_tool_list` 的
/// `full_label` 对应），不足 16 项时用占位名补齐。取 16 比最低阈值 10 更稳。
const AGENT_V3_AVAILABLE_TOOL_SLOTS: usize = 16;
const AGENT_V3_TOOL_SLOT_PREFIX: &str = "__trae_client_tool_slot_";

fn available_tool_list_for_upstream(tool_names: &[String]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in tool_names {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let label = format!("client_{name}");
        if !names.contains(&label) {
            names.push(label);
        }
    }
    let length = AGENT_V3_AVAILABLE_TOOL_SLOTS.max(names.len());
    (0..length)
        .map(|index| {
            names
                .get(index)
                .cloned()
                .unwrap_or_else(|| format!("{AGENT_V3_TOOL_SLOT_PREFIX}{index}"))
        })
        .collect()
}

fn has_tool_result(messages: &[Value]) -> bool {
    messages.iter().any(|message| {
        matches!(
            message.get("role").and_then(Value::as_str),
            Some("tool" | "function")
        )
    })
}

/// 组装 v3 请求体。返回 `None` ⇒ 本期不支持，调用方回到原路径（带图 / 非 solo 通道 /
/// 无有效消息 / 无法序列化）。
///
/// `raw` = 进站的 OpenAI 形态请求体（含 `messages` / `tools` / `tool_choice`）；
/// `prepared` = 已改写好的 `llm_utils_chat` 请求体（取 `config_name` / `model_name` /
/// `function` / `conversation_id` / `max_tokens` / `reasoning_effort_level` / `is_max_mode`）。
pub fn build_v3_body(
    raw: &Value,
    prepared: &Value,
    uid: &str,
    jwt: &str,
    device_id: &str,
    now_ms: i64,
) -> Option<Value> {
    let messages = raw.get("messages")?.as_array()?;
    let (flat_prompt, system) = flatten_messages(messages).ok()??;

    let offered = offered_tools(raw);
    let tool_names: Vec<String> = offered.iter().map(|tool| tool.name.clone()).collect();

    let mut prompt_parts: Vec<String> = vec![flat_prompt];
    if let Some(note) = tool_note(&tool_names) {
        prompt_parts.push(note);
    }
    if has_tool_result(messages) {
        prompt_parts.push(TOOL_RESULT_FOLLOWUP_NOTE.to_string());
    }
    let prompt = prompt_parts.join("\n\n");

    let function = prepared
        .get("function")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("solo_agent")
        .to_string();
    // dsh：这两个通道（git_ai / multimodal）不走 agent task，不硬转。
    if matches!(function.as_str(), "git_ai" | "multimodal") {
        return None;
    }
    let agent_type = if function == "code_reviewer" {
        "code_reviewer"
    } else {
        "solo_agent"
    };

    let model_name_field = prepared
        .get("model_name")
        .and_then(Value::as_str)
        .unwrap_or("");
    let config_name = prepared
        .get("config_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| prepared.get("model").and_then(Value::as_str))
        .or_else(|| raw.get("model").and_then(Value::as_str))
        .unwrap_or("")
        .trim()
        .to_string();
    let base_model = if !config_name.is_empty() {
        config_name.clone()
    } else {
        model_name_field
            .trim_end_matches("__dev")
            .trim_end_matches("__max")
            .to_string()
    };
    if base_model.is_empty() {
        return None;
    }

    // Max 模式：prepared 里 model_name 带 `__max` 且 is_max_mode=true。
    // mode_type 采信 dsh：非 Max 显式 0（否则服务端按 `__max` 策略选模型会报 4001），Max 为 1。
    let is_max = prepared.get("is_max_mode").and_then(Value::as_bool) == Some(true)
        && model_name_field.ends_with("__max");

    let conversation_id = prepared
        .get("conversation_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let session_id = random_hex(24);
    let user_input_id = random_hex(24);

    let (date, current_time) = shanghai_date_and_time(now_ms);

    let mcp_tool_list = if offered.is_empty() {
        json!([])
    } else {
        let tools: Vec<Value> = offered
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "full_label": format!("client_{}", tool.name),
                    "description": tool.description,
                    "input_schema": serde_json::to_string(&tool.parameters)
                        .unwrap_or_else(|_| "{\"type\":\"object\",\"properties\":{}}".to_string()),
                })
            })
            .collect();
        json!([{
            "server_name": "client",
            "defer_loading_server_name": "client",
            "tools": tools,
        }])
    };
    let mcp_tool_name = if offered.is_empty() {
        json!({})
    } else {
        json!({ "client": tool_names })
    };

    // SOLO 会话变量（dsh `variablesOf` / magpie `v3Body`）。字段多，直接建 Map
    // 而不是一整块 `json!({...})`：后者会顶到 `json!` 宏的递归上限。
    let mut vars = Map::new();
    let mut put = |key: &str, value: Value| {
        vars.insert(key.to_string(), value);
    };
    put("agent_name", json!("Agent"));
    put("agent_type", json!(agent_type));
    put("is_solo_mode", json!(true));
    put("is_in_chat_mode", json!(false));
    put("is_in_plan_v2", json!(true));
    put("finish_tool_name", json!("finish"));
    put("response_can_be_text", json!(true));
    put("native_function_call", json!(true));
    put("is_auto_mode", json!(false));
    put("powered_by", json!(base_model));
    put("date", json!(date));
    put("current_time", json!(current_time));
    put("user_timezone", json!("Asia/Shanghai"));
    put("workspace_folder", json!(""));
    put("workspace_folders", json!(""));
    put("workspace_rule", json!(""));
    put("global_rule", json!(""));
    put("left_turns", json!(null));
    put("enable_multi_agent_reader", json!(false));
    put("sub_agents", json!(null));
    put("parent_agent_instruction", json!(null));
    put("user_auto_run_prompt", json!(null));
    put("custom_agent_prompt", json!(system));
    put("system_type", json!("Windows"));
    put("locale", json!("zh-cn"));
    put("language_settings", json!("zh-cn"));
    put("environment_context", json!(""));
    put("os_version", json!("Windows 11 Pro"));
    put("available_commands", json!(null));
    put("actived_environments", json!(""));
    put("supported_environments", json!(""));
    put("init_env_enabled", json!("true"));
    put("has_terminal_info", json!(true));
    put("max_terminals_count", json!(5));
    put("available_terminals_count", json!(0));
    put("available_terminals", json!("<available_terminal>\nNo available terminals. Running command will automatically create a new terminal.\n</available_terminal>"));
    put("terminal_shell_type", json!("powershell7+"));
    put("memory_info", json!(null));
    put("project_chat_memory_folder", json!(""));
    put("chat_memory_folder", json!(""));
    put("project_id_for_chat_memory", json!(""));
    put("enable_chat_memory_with_history", json!(false));
    put("enable_todo_list", json!(true));
    put("empty_todo_list", json!(true));
    put("current_filename", json!(""));
    put("brand", json!("Trae"));
    put("hash_workspace", json!(false));
    put("hash_code", json!(0));
    put("hash_file", json!(0));
    put("hash_folder", json!(0));
    put("is_command", json!(false));
    put("identifier", json!(""));
    put("is_inline_chat", json!(false));
    put("badge_clickable", json!(true));
    put("workspace_path", json!(""));
    put("file_path", json!(null));
    put("is_workspace_folder_changed", json!(false));
    put("is_worktree", json!(false));
    put("home_dir", json!(""));
    put(
        "unique_user_id",
        json!(if device_id.trim().is_empty() {
            uid
        } else {
            device_id
        }),
    );
    put("workspace_id", json!(""));
    put("user_data_dir", json!(""));
    put("skills_dir", json!(null));
    put("vm_session_base_dir", json!(null));
    put("work_dir", json!(null));
    put("upload_dir", json!(null));
    put("design_libraries_dir", json!(null));
    put("enable_terminal_tool", json!(null));
    put("enable_plan_mode", json!(null));
    put("language", json!(""));
    put("raw_input", json!(prompt));
    put("input", json!(prompt));
    put("doc_type", json!(""));
    put("sandbox_mode_enabled", json!("true"));
    put("sandbox_filesystem_config", json!(""));
    put("sandbox_network_config", json!(null));
    put("ralph_loop_context", json!(null));
    put("is_scheduled_task", json!(null));
    let render_variables = Value::Object(vars);
    let render_variables_text = serde_json::to_string(&render_variables).ok()?;

    let query = json!([{"type": "text", "data": {"content": prompt}}]).to_string();
    let user_query = json!([{"type": "text", "data": {"content": prompt}}]).to_string();

    let mut body = Map::new();
    body.insert("agent_id".into(), Value::Null);
    body.insert("tunnel_id".into(), Value::Null);
    body.insert("is_custom_model".into(), json!(false));
    body.insert("provider".into(), json!(""));
    body.insert("conversation_id".into(), json!(conversation_id));
    body.insert("session_id".into(), json!(session_id));
    body.insert("user_id".into(), json!(uid));
    body.insert("device_id".into(), json!(device_id));
    body.insert("ide_version".into(), json!(v3_client_version()));
    body.insert("plugin_channel".into(), json!(V3_PLUGIN_CHANNEL));
    body.insert("agent_type".into(), json!(agent_type));
    body.insert("function".into(), json!(function));
    body.insert("config_name".into(), json!(base_model));
    body.insert("model_name".into(), json!(base_model));
    body.insert("config_source".into(), json!(1));
    body.insert("agent_version".into(), json!("v3"));
    body.insert("mode_type".into(), json!(if is_max { 1 } else { 0 }));
    body.insert("is_solo_mode".into(), json!(true));
    body.insert("session_type".into(), json!("side_chat"));
    body.insert("permission_profile_id".into(), json!("auto_approval"));
    body.insert(
        "extra".into(),
        json!({"auth_token": jwt, "user_scope": "marscode"}),
    );
    // 思考档位：prepared 里注入在 `model_info.reasoning_effort_level`（effort.rs），
    // 也兼容顶层同名键；`off` / `none` 不发（dsh `normalizeAgentEffort` 口径）。
    let effort = prepared
        .get("reasoning_effort_level")
        .and_then(Value::as_str)
        .or_else(|| {
            prepared
                .get("model_info")
                .and_then(|info| info.get("reasoning_effort_level"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|s| !s.is_empty() && !matches!(s.to_ascii_lowercase().as_str(), "off" | "none"));
    if let Some(effort) = effort {
        body.insert("reasoning_effort_level".into(), json!(effort));
    }
    body.insert("query".into(), json!(query));
    body.insert(
        "user_input".into(),
        json!({
            "id": user_input_id,
            "messages": [{"type": "text", "text_content": prompt}],
            "query": user_query,
        }),
    );
    let available_tool_list = available_tool_list_for_upstream(&tool_names);
    body.insert("history_id_list".into(), json!([]));
    body.insert("missing_history".into(), Value::Null);
    body.insert("available_tool_list".into(), json!(available_tool_list));
    body.insert("mcp_tool_list".into(), mcp_tool_list);
    body.insert("mcp_tool_name".into(), mcp_tool_name);
    body.insert(
        "render_context".into(),
        json!({"variables": render_variables_text, "references": {}}),
    );
    body.insert("request_seq".into(), json!(1));
    body.insert("queue_id".into(), Value::Null);
    body.insert("custom_agent_list".into(), json!([]));
    body.insert("custom_subagent_info".into(), json!({}));
    body.insert(
        "extra_config".into(),
        json!({
            "disable_parallel_agent": true,
            "enable_todo_list": true,
            "enable_core_memory": false,
            "enable_ask_user_question_tool_user_config": true,
            "enable_init_command_user_config": false,
            "enable_chat_memory_user_config": false,
            "enable_cloud_memory_client_config": false,
            "disable_exit_plan_mode_tool": true,
            "visible_session_ids": null,
            "hooks_configured": false,
        }),
    );
    body.insert("skill_list".into(), json!([]));
    body.insert("skill_list_changed".into(), json!(false));
    body.insert("access_type".into(), json!(0));
    body.insert("is_remote_req".into(), json!(false));
    body.insert("mcp_folder_base_path".into(), json!(""));
    body.insert("enable_decouple_model_extra_config".into(), json!(true));
    body.insert("history_message_limit".into(), json!(600));
    body.insert(
        "raw_rules".into(),
        json!([{
            "file_path": "SYSTEM_INSTRUCTIONS.md",
            "content": system.clone().unwrap_or_default(),
            "rule_type": "always_apply",
        }]),
    );

    let prepared_max_tokens = prepared
        .get("max_tokens")
        .and_then(Value::as_i64)
        .filter(|v| *v > 0);
    if is_max {
        // dsh 的 Max 档：百万上下文 / 大预算（与 `traeMaxModeFields` 常量一致）。
        body.insert(
            "max_tokens".into(),
            json!(prepared_max_tokens.unwrap_or(64_000)),
        );
        body.insert("context_window_size".into(), json!(1_000_000));
        body.insert("prompt_max_tokens".into(), json!(936_000));
        body.insert("model_selection_strategy".into(), json!("max"));
        body.insert(
            "model_auto_selection".into(),
            json!({
                "strategy": "max",
                "fallback_to_advance_model": null,
                "entitlement_id": null,
            }),
        );
    } else if let Some(max_tokens) = prepared_max_tokens {
        body.insert("max_tokens".into(), json!(max_tokens));
    }

    Some(Value::Object(body))
}

/// 随机 n 位小写 hex（用 `Uuid::new_v4` 拼接，够用且不引入 `rand`）。
fn random_hex(len: usize) -> String {
    let mut out = String::new();
    while out.len() < len {
        out.push_str(&uuid::Uuid::new_v4().simple().to_string());
    }
    out.truncate(len);
    out
}

/// 北京时间（UTC+8）的 `(YYYY-MM-DD, YYYYMMDD HH:MM:SS, Weekday)`。
fn shanghai_date_and_time(now_ms: i64) -> (String, String) {
    let offset = chrono::FixedOffset::east_opt(8 * 3600);
    let stamp = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(now_ms)
        .and_then(|utc| offset.map(|offset| utc.with_timezone(&offset)));
    match stamp {
        Some(local) => (
            local.format("%Y-%m-%d").to_string(),
            local.format("%Y%m%d %H:%M:%S, %A").to_string(),
        ),
        None => (String::new(), String::new()),
    }
}

// ---------------------------------------------------------------------------
// SSE：v3 任务事件流 → SOLO 事件流
// ---------------------------------------------------------------------------

fn solo_event(event: &str, data: Value) -> String {
    format!("event: {event}\ndata: {data}\n\n")
}

/// 把 v3 任务事件流翻译成 SOLO 事件流（`output` / `token_usage` / `done` / `error`），
/// 供既有的 `sse::stream_convert` / `sse::aggregate` 直接消费。
///
/// `declared` 是调用方声明的工具名集合（[`declared_tool_names`]），用于把模型发回的
/// `run_mcp` / `client_<name>` 形态调用归一成声明里的名字。
pub fn v3_stream_to_solo(
    response: reqwest::Response,
    declared: HashSet<String>,
) -> impl futures_util::Stream<Item = Result<Bytes, std::io::Error>> + Send {
    async_stream::stream! {
        let mut upstream = response.bytes_stream();
        let mut parser = V3Parser::new(declared);
        while let Some(item) = upstream.next().await {
            match item {
                Ok(chunk) => {
                    for frame in parser.feed(&chunk) {
                        yield Ok(Bytes::from(frame));
                    }
                }
                Err(error) => {
                    for frame in parser.fail(&format!("上游 agent 任务连接中断：{error}")) {
                        yield Ok(Bytes::from(frame));
                    }
                    return;
                }
            }
        }
        for frame in parser.finish() {
            yield Ok(Bytes::from(frame));
        }
    }
}

/// 一条尚在累积中的工具调用。
#[derive(Debug, Default)]
struct V3Call {
    id: String,
    name: String,
    pieces: Vec<Value>,
}

/// v3 任务事件流解析器（行缓冲 → 每帧翻译成 SOLO 事件文本）。
struct V3Parser {
    declared: HashSet<String>,
    buf: Vec<u8>,
    event: String,
    data: String,
    calls: Vec<V3Call>,
    call_index: HashMap<String, usize>,
    done_sent: bool,
    tool_id_seq: u32,
}

impl V3Parser {
    fn new(declared: HashSet<String>) -> Self {
        Self {
            declared,
            buf: Vec::new(),
            event: String::new(),
            data: String::new(),
            calls: Vec::new(),
            call_index: HashMap::new(),
            done_sent: false,
            tool_id_seq: 0,
        }
    }

    fn feed(&mut self, chunk: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        self.buf.extend_from_slice(chunk);
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = self.buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line_bytes[..line_bytes.len() - 1]).to_string();
            let line = line.trim_end_matches('\r').to_string();
            self.line(&line, &mut out);
            if self.done_sent {
                // 服务端已宣告 turn 完成：后续（若有）的尾帧不再解释。
                break;
            }
        }
        out
    }

    fn finish(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.buf.is_empty() {
            let rest = String::from_utf8_lossy(&std::mem::take(&mut self.buf)).to_string();
            let rest = rest.trim_end_matches('\r').to_string();
            self.line(&rest, &mut out);
        }
        self.dispatch(&mut out);
        if !self.done_sent {
            self.done_sent = true;
            out.push(solo_event(
                "error",
                json!({
                    "code": 502,
                    "message": "上游 agent 任务在 turn 完成前结束（未收到 turn_completion）",
                }),
            ));
        }
        out
    }

    fn fail(&mut self, message: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.dispatch(&mut out);
        if !self.done_sent {
            self.done_sent = true;
            out.push(solo_event(
                "error",
                json!({"code": 502, "message": message}),
            ));
        }
        out
    }

    fn line(&mut self, line: &str, out: &mut Vec<String>) {
        if self.done_sent {
            return;
        }
        if line.is_empty() {
            self.dispatch(out);
            return;
        }
        if let Some(rest) = line.strip_prefix("event:") {
            self.event = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("data:") {
            self.data.push_str(rest);
        }
    }

    fn dispatch(&mut self, out: &mut Vec<String>) {
        let event = std::mem::take(&mut self.event);
        let data = std::mem::take(&mut self.data);
        let data = data.trim();
        if data.is_empty() || self.done_sent {
            return;
        }
        if data == "[DONE]" {
            self.done_sent = true;
            out.push(solo_event("done", json!({"finish_reason": "stop"})));
            return;
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else {
            return;
        };
        if !value.is_object() {
            return;
        }
        let d = &value;
        let typ = event.to_ascii_lowercase();
        match typ.as_str() {
            "error" => {
                let (code, message) = error_of(d, data).unwrap_or((0, data.to_string()));
                self.done_sent = true;
                out.push(solo_event(
                    "error",
                    json!({"code": code, "message": message}),
                ));
            }
            "token_usage" | "usage" => {
                if let Some(usage) = normalize_usage(d) {
                    out.push(solo_event("token_usage", usage));
                }
            }
            "tool_call" | "tool_calls" => {
                self.collect_call(d);
            }
            "turn_completion" | "done" | "chat_done" => {
                out.extend(self.flush_tool_calls());
                let reason = normalize_finish(d);
                self.done_sent = true;
                out.push(solo_event("done", json!({"finish_reason": reason})));
            }
            "" if d.get("thought").is_none()
                && d.get("response").is_none()
                && d.get("content").is_none()
                && (d.get("code").is_some() || d.get("error").is_some()) =>
            {
                let (code, message) = error_of(d, data).unwrap_or((0, data.to_string()));
                self.done_sent = true;
                out.push(solo_event(
                    "error",
                    json!({"code": code, "message": message}),
                ));
            }
            "" | "thought" | "output" | "message" | "content" | "delta" => {
                let text = if typ == "thought" {
                    d.get("thought")
                        .and_then(Value::as_str)
                        .or_else(|| d.get("response").and_then(Value::as_str))
                        .or_else(|| d.get("content").and_then(Value::as_str))
                        .unwrap_or("")
                } else {
                    d.get("response")
                        .and_then(Value::as_str)
                        .or_else(|| d.get("content").and_then(Value::as_str))
                        .or_else(|| d.get("delta").and_then(Value::as_str))
                        .or_else(|| d.get("thought").and_then(Value::as_str))
                        .unwrap_or("")
                };
                let reasoning = d
                    .get("reasoning_content")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if !text.is_empty() || !reasoning.is_empty() {
                    let mut payload = Map::new();
                    if !text.is_empty() {
                        payload.insert("response".into(), json!(text));
                    }
                    if !reasoning.is_empty() {
                        payload.insert("reasoning_content".into(), json!(reasoning));
                    }
                    out.push(solo_event("output", Value::Object(payload)));
                }
            }
            _ => {}
        }
    }

    fn collect_call(&mut self, d: &Value) {
        let id =
            str_of(d, &["toolcall_id", "tool_call_id", "toolCallId", "id"]).unwrap_or_default();
        let name = str_of(d, &["tool_name", "name"]).unwrap_or_default();
        let args = d.get("arguments").or_else(|| d.get("args")).cloned();

        let index = if !id.is_empty() {
            let key = format!("id:{id}");
            if let Some(&index) = self.call_index.get(&key) {
                index
            } else if let Some(index) = self
                .calls
                .iter()
                .position(|call| call.id.is_empty() && (call.name == name || name.is_empty()))
            {
                self.calls[index].id = id.clone();
                if self.calls[index].name.is_empty() && !name.is_empty() {
                    self.calls[index].name = name.clone();
                }
                self.call_index.insert(key, index);
                index
            } else {
                self.calls.push(V3Call {
                    id: id.clone(),
                    name: name.clone(),
                    pieces: Vec::new(),
                });
                let index = self.calls.len() - 1;
                self.call_index.insert(key, index);
                index
            }
        } else {
            let key = format!("name:{name}");
            if let Some(&index) = self.call_index.get(&key) {
                index
            } else {
                self.calls.push(V3Call {
                    id: String::new(),
                    name: name.clone(),
                    pieces: Vec::new(),
                });
                let index = self.calls.len() - 1;
                self.call_index.insert(key, index);
                index
            }
        };

        let call = &mut self.calls[index];
        if call.name.is_empty() && !name.is_empty() {
            call.name = name;
        }
        if let Some(args) = args {
            if !args.is_null() {
                call.pieces.push(args);
            }
        }
    }

    /// 收尾工具调用：合并参数、解包 `run_mcp` / `client_` 前缀、对齐声明名，
    /// 产出**一帧**完整 `tool_calls` 的 `output` 事件。
    fn flush_tool_calls(&mut self) -> Vec<String> {
        if self.calls.is_empty() {
            return Vec::new();
        }
        let calls = std::mem::take(&mut self.calls);
        self.call_index.clear();
        let mut rendered: Vec<Value> = Vec::new();
        for call in calls {
            if let Some(one) = self.render_call(call) {
                rendered.push(one);
            }
        }
        if rendered.is_empty() {
            return Vec::new();
        }
        vec![solo_event("output", json!({"tool_calls": rendered}))]
    }

    fn render_call(&mut self, call: V3Call) -> Option<Value> {
        let whole: String = call
            .pieces
            .iter()
            .map(|piece| match piece {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .collect::<Vec<_>>()
            .join("");
        let whole_trimmed = whole.trim();

        let parsed = if whole_trimmed.is_empty() {
            None
        } else {
            serde_json::from_str::<Value>(whole_trimmed)
                .ok()
                .filter(Value::is_object)
        };

        let (mut name, args) = if let Some(object) = parsed {
            unwrap_call(&call.name, object, &self.declared)
        } else if is_key_by_key_pieces(&call.pieces) {
            let merged = merge_args(&call.pieces);
            unwrap_call(&call.name, merged, &self.declared)
        } else {
            // 模型直接把参数写成自由文本（不是 JSON）：原样透传，别吞掉调用。
            if call.name.trim().is_empty() {
                return None;
            }
            (
                call.name.trim().to_string(),
                json!({"arguments": whole_trimmed.to_string()}),
            )
        };

        name = declared_name(&name, &self.declared);
        if name.trim().is_empty() || name.starts_with(AGENT_V3_TOOL_SLOT_PREFIX) {
            return None;
        }
        let id = if call.id.trim().is_empty() {
            self.tool_id_seq += 1;
            format!("call_v3_{}", self.tool_id_seq)
        } else {
            call.id.clone()
        };
        let arguments = serde_json::to_string(&args).unwrap_or_else(|_| "{}".to_string());
        Some(json!({
            "id": id,
            "type": "function",
            "function": {"name": name, "arguments": arguments},
        }))
    }
}

fn str_of(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        value
            .get(*key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    })
}

fn code_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// 从错误事件里取 `(code, message)`。
fn error_of(d: &Value, raw: &str) -> Option<(i64, String)> {
    let error = d.get("error");
    let message = d
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| d.get("msg").and_then(Value::as_str))
        .or_else(|| error.and_then(|e| e.get("message")).and_then(Value::as_str))
        .or_else(|| error.and_then(Value::as_str))
        .unwrap_or(raw)
        .to_string();
    let code = d
        .get("code")
        .or_else(|| error.and_then(|e| e.get("code")))
        .and_then(code_i64)
        .unwrap_or(0);
    if message.is_empty() && code == 0 {
        return None;
    }
    Some((code, message))
}

fn normalize_finish(d: &Value) -> String {
    let raw = d
        .get("finish_reason")
        .or_else(|| d.get("stop_reason"))
        .and_then(Value::as_str)
        .unwrap_or("stop")
        .trim()
        .to_ascii_lowercase();
    match raw.as_str() {
        "" | "stop" | "end_turn" | "stop_sequence" => "stop".to_string(),
        "tool_use" | "tool_calls" | "function_call" => "tool_calls".to_string(),
        "length" | "max_tokens" | "max_output_tokens" => "length".to_string(),
        "content_filter" | "refusal" => "content_filter".to_string(),
        other => other.to_string(),
    }
}

/// 用量归一化：`token_usage` 帧可能把用量包在 `usage` 里，字段名也有多套别名。
/// 在保留原始字段的基础上补齐 `prompt_tokens` / `completion_tokens` / `total_tokens`
/// 及缓存字段（`sse::TokenUsage::from_value` 读的就是它们）。
fn normalize_usage(d: &Value) -> Option<Value> {
    let usage = d.get("usage").filter(|v| v.is_object()).unwrap_or(d);
    let map = usage.as_object()?;
    let num = |keys: &[&str]| -> u64 {
        keys.iter()
            .find_map(|key| map.get(*key).and_then(Value::as_u64))
            .unwrap_or(0)
    };
    let prompt = num(&["prompt_tokens", "input_tokens"]);
    let completion = num(&["completion_tokens", "output_tokens"]);
    let cache_read = num(&[
        "cache_read_input_tokens",
        "cached_tokens",
        "prompt_cache_hit_tokens",
    ])
    .max(
        map.get("prompt_tokens_details")
            .and_then(|details| details.get("cached_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
    );
    let cache_creation = num(&["cache_creation_input_tokens", "cache_write_input_tokens"]);
    let reasoning = num(&["reasoning_tokens"]).max(
        map.get("completion_tokens_details")
            .and_then(|details| details.get("reasoning_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
    );
    let total = num(&["total_tokens"]).max(prompt + completion);
    if prompt == 0 && completion == 0 && total == 0 && cache_read == 0 && cache_creation == 0 {
        return None;
    }
    let mut out = map.clone();
    out.insert("prompt_tokens".into(), json!(prompt));
    out.insert("completion_tokens".into(), json!(completion));
    out.insert("total_tokens".into(), json!(total));
    if cache_read > 0 {
        out.insert("cache_read_input_tokens".into(), json!(cache_read));
    }
    if cache_creation > 0 {
        out.insert("cache_creation_input_tokens".into(), json!(cache_creation));
    }
    if reasoning > 0 {
        out.insert("reasoning_tokens".into(), json!(reasoning));
    }
    Some(Value::Object(out))
}

/// 参数分片是不是「按 key 逐段发的对象」：要么全是对象，要么有一片是完整 JSON 对象，
/// 要么后续片以 `{` 开头。用来区分「整段 JSON 被切成碎字符串」与「逐 key 发对象」。
fn is_key_by_key_pieces(pieces: &[Value]) -> bool {
    if pieces.len() < 2 {
        return false;
    }
    let starts_object = pieces[1..].iter().any(|piece| match piece {
        Value::Object(_) => true,
        Value::String(text) => text.trim_start().starts_with('{'),
        _ => false,
    });
    if starts_object {
        return true;
    }
    pieces.iter().all(|piece| match piece {
        Value::Object(_) => true,
        Value::String(text) => serde_json::from_str::<Value>(text)
            .map(|value| value.is_object())
            .unwrap_or(false),
        _ => false,
    })
}

/// 按 key 合并参数分片：字符串值「后一片以上一片为前缀 ⇒ 替换，否则拼接」；非字符串覆盖。
fn merge_args(pieces: &[Value]) -> Value {
    struct KeyState {
        key: String,
        text: String,
        raw: Value,
    }
    let mut states: Vec<KeyState> = Vec::new();
    for piece in pieces {
        let object = match piece {
            Value::Object(map) => Some(map.clone()),
            Value::String(text) => serde_json::from_str::<Value>(text)
                .ok()
                .and_then(|value| value.as_object().cloned()),
            _ => None,
        };
        let Some(object) = object else {
            continue;
        };
        for (key, value) in object {
            let index = states.iter().position(|state| state.key == key);
            let index = match index {
                Some(index) => index,
                None => {
                    states.push(KeyState {
                        key: key.clone(),
                        text: String::new(),
                        raw: Value::Null,
                    });
                    states.len() - 1
                }
            };
            let state = &mut states[index];
            match value {
                Value::String(text) => {
                    if text.is_empty() {
                        continue;
                    }
                    if !state.text.is_empty() && text.starts_with(state.text.as_str()) {
                        state.text = text;
                    } else {
                        state.text.push_str(&text);
                    }
                }
                other => state.raw = other,
            }
        }
    }
    let mut out = Map::new();
    for state in states {
        if !state.text.is_empty() {
            out.insert(state.key, Value::String(state.text));
        } else {
            out.insert(state.key, state.raw);
        }
    }
    Value::Object(out)
}

/// 去掉 `client_` 前缀（若去前缀后的名字在声明里）。
fn strip_client_prefix(name: &str, declared: &HashSet<String>) -> String {
    if !declared.contains(name) {
        if let Some(rest) = name.strip_prefix("client_") {
            if declared.contains(rest) {
                return rest.to_string();
            }
        }
    }
    name.to_string()
}

/// 把 `run_mcp` 包装调用解成 `(真实工具名, 参数对象)`；其余调用原样返回。
fn unwrap_call(name: &str, args: Value, declared: &HashSet<String>) -> (String, Value) {
    let name = name.trim();
    if name != "run_mcp" {
        return (strip_client_prefix(name, declared), args);
    }
    let Some(object) = args.as_object() else {
        return (name.to_string(), json!({}));
    };
    let mut inner = object
        .get("tool_name")
        .or_else(|| object.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if inner.is_empty() {
        return (name.to_string(), args);
    }
    inner = strip_client_prefix(&inner, declared);
    let inner_args = match object.get("args").or_else(|| object.get("arguments")) {
        Some(Value::String(text)) => {
            serde_json::from_str::<Value>(text).unwrap_or_else(|_| json!({"arguments": text}))
        }
        Some(other) => other.clone(),
        None => Value::Null,
    };
    let args = inner_args
        .as_object()
        .cloned()
        .map(Value::Object)
        .unwrap_or_else(|| json!({}));
    (inner, args)
}

/// 名字对齐声明：先精确，再做「忽略大小写/标点」的宽松匹配。
fn declared_name(name: &str, declared: &HashSet<String>) -> String {
    if declared.is_empty() || declared.contains(name) {
        return name.to_string();
    }
    let plain = |text: &str| -> String {
        text.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect()
    };
    let target = plain(name);
    if let Some(hit) = declared.iter().find(|candidate| plain(candidate) == target) {
        return hit.clone();
    }
    name.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_prepared() -> Value {
        json!({
            "model": "glm-5.3",
            "config_name": "glm-5.3",
            "model_name": "glm-5.3__dev",
            "function": "solo_agent",
            "stream": true,
            "conversation_id": "11111111-2222-4333-8444-555555555555",
        })
    }

    #[test]
    fn seal_and_unseal_roundtrip_and_tamper_fails() {
        let sealed = seal_with(
            "{\"hello\":\"世界\"}",
            1_700_000_000,
            [1, 2, 3, 4, 5, 6, 7, 8],
            [9; 12],
        )
        .expect("加封应成功");
        assert_eq!(sealed.at, "1700000000");
        assert_eq!(sealed.pin, "0102030405060708");
        let plain = unseal(&sealed.body, &sealed.pin, &sealed.at).expect("解封应成功");
        assert_eq!(plain, "{\"hello\":\"世界\"}");

        // AAD（at）不对 ⇒ 解封失败；pin 不对 ⇒ 解封失败。
        assert!(unseal(&sealed.body, &sealed.pin, "1700000001").is_none());
        assert!(unseal(&sealed.body, "0000000000000000", &sealed.at).is_none());

        // 随机盐/nonce 两次加封结果不同，但都能解回原文。
        let a = seal("payload", 1_700_000_000).expect("随机加封");
        let b = seal("payload", 1_700_000_000).expect("随机加封");
        assert_ne!(a.body, b.body);
        assert_eq!(unseal(&a.body, &a.pin, &a.at).as_deref(), Some("payload"));
        assert_eq!(unseal(&b.body, &b.pin, &b.at).as_deref(), Some("payload"));
    }

    /// 根密钥必须与参考实现（magpie `agentv3.mjs` 的 `BASE_KEY` / trae2api-hub
    /// `trae_agent_v3.py` 的 `DEFAULT_BASE_KEY_HEX`）逐字节一致。
    /// issue #347 第三轮：常量曾写错一个字节都不对的值，上游解封阶段就回
    /// `HTTP 400 {"error":"crypto decrypt failed"}`；本断言防止再次漂移。
    #[test]
    fn base_key_matches_reference_implementations() {
        assert_eq!(
            hex(base_key().iter().copied()),
            "6195f24ca4d430f8a4833de7db8dac37d148a084e7464a351ffa68585c16b955"
        );
    }

    /// 已知向量：由参考实现（Node `node:crypto` 与 magpie `agentv3.mjs` 的 `seal`
    /// 分别计算，结果一致）在固定 salt / nonce / at 下产出。两边必须逐字节相同
    /// （含中文 UTF-8 正文），线格式也一并锁定。
    #[test]
    fn seal_with_matches_reference_known_answers() {
        let salt = [1, 2, 3, 4, 5, 6, 7, 8];
        let nonce = [9u8; 12];
        let cases = [
            (
                "{\"hello\":\"v3\"}",
                "CQkJCQkJCQkJCQkJfPZ7Mly1heOhm9+PIQ8QAscfQPfWFtsYs3X2S4JZ",
            ),
            (
                "{\"msg\":\"你好，世界\"}",
                "CQkJCQkJCQkJCQkJfPZ+JFf70ON/BAlZps90K3fRcs8u2sQvqpvOLzIOIf/65hPGdFE7AMw=",
            ),
        ];
        for (plain, expected_body) in cases {
            let sealed = seal_with(plain, 1_700_000_000, salt, nonce).expect("加封应成功");
            assert_eq!(sealed.body, expected_body);
            assert_eq!(sealed.pin, "0102030405060708");
            assert_eq!(sealed.at, "1700000000");
            assert_eq!(
                unseal(&sealed.body, &sealed.pin, &sealed.at).as_deref(),
                Some(plain)
            );
        }
    }

    #[test]
    fn v3_headers_carry_required_auth_identity_and_pin() {
        let sealed = seal("{}", 1_700_000_000).expect("加封");
        let headers = v3_headers(
            "jwt-a",
            "uid-a",
            "dev-1",
            "machine-1",
            &sealed,
            1_700_000_000_123,
        );
        let get = |name: &str| {
            headers
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.clone())
                .unwrap_or_default()
        };
        assert_eq!(get("Authorization"), "Cloud-IDE-JWT jwt-a");
        assert_eq!(get("X-Ide-Token"), "jwt-a");
        assert_eq!(get("X-Cloudide-Token"), "jwt-a");
        assert_eq!(get("X-Uid"), "uid-a");
        assert_eq!(get("User-Agent"), "TraeClient/TTNet");
        assert_eq!(get("X-User-Region"), "CN");
        assert_eq!(get("X-Plugin-Channel"), "stable_cn");
        assert_eq!(get("X-Request-Pin"), sealed.pin);
        assert_eq!(get("X-Requested-At"), "1700000000");
        assert_eq!(get("X-Requested-At-Ms"), "1700000000123");
        assert_eq!(
            get("X-Ide-Version"),
            buddy_switch_core::modules::trae::versions::v3_ide_version()
        );
        assert_eq!(
            get("X-Ide-Version-Code"),
            buddy_switch_core::modules::trae::versions::v3_ide_version_code()
        );
        assert_eq!(get("X-App-Id"), TRAE_APP_ID);
        let trace = get("X-Custom-Trace-Id");
        assert_eq!(trace.len(), 32, "trace 应为 32 hex: {trace}");
        assert!(get("Traceparent").starts_with(&format!("00-{trace}-")));
        assert!(get("X-Flow-Traceparent").starts_with(&format!("04-{trace}-")));
        assert!(get("X-Request-Id").starts_with("req_"));
    }

    #[test]
    fn flatten_messages_maps_roles_tool_calls_and_results() {
        let messages = vec![
            json!({"role": "system", "content": "be brief"}),
            json!({"role": "developer", "content": [{"type": "text", "text": "extra rule"}]}),
            json!({"role": "user", "content": "weather?"}),
            json!({
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": {"name": "get_weather", "arguments": "{\"city\":\"SZ\"}"}
                }]
            }),
            json!({"role": "tool", "tool_call_id": "call_1", "content": "sunny"}),
            json!({"role": "assistant", "content": "It is sunny."}),
        ];
        let (prompt, system) = flatten_messages(&messages).unwrap().unwrap();
        assert_eq!(system.as_deref(), Some("be brief\n\nextra rule"));
        assert_eq!(
            prompt,
            "User: weather?\n\nAssistant:\n[Assistant called tool get_weather (call_id=call_1) with arguments: {\"city\":\"SZ\"}]\n\nTool result (call_id=call_1, name=get_weather):\nsunny\n\nAssistant: It is sunny."
        );

        // 带图 ⇒ Err（不走 v3）。
        let with_image = vec![json!({"role": "user", "content": [
            {"type": "text", "text": "look"},
            {"type": "image_url", "image_url": {"url": "data:image/png;base64,xxx"}}
        ]})];
        assert!(flatten_messages(&with_image).is_err());
        // 只有 system、没有对话块 ⇒ None。
        let system_only = vec![json!({"role": "system", "content": "only"})];
        assert!(flatten_messages(&system_only).unwrap().is_none());
    }

    #[test]
    fn build_v3_body_carries_expected_shape_and_tools() {
        let raw = json!({
            "model": "glm-5.3",
            "messages": [
                {"role": "system", "content": "be brief"},
                {"role": "user", "content": "hi"}
            ],
            "tools": [
                {"type": "function", "function": {"name": "get_weather", "description": "query", "parameters": {"type": "object", "properties": {"city": {"type": "string"}}}}},
                {"type": "function", "function": {"name": "unused", "description": "", "parameters": {"type": "object"}}}
            ],
            "tool_choice": {"type": "function", "function": {"name": "get_weather"}},
            "stream": true
        });
        let body = build_v3_body(
            &raw,
            &base_prepared(),
            "uid-a",
            "jwt-a",
            "dev-1",
            1_700_000_000_000,
        )
        .expect("应能组装 v3 请求体");
        assert_eq!(body["agent_version"], "v3");
        assert_eq!(body["function"], "solo_agent");
        assert_eq!(body["agent_type"], "solo_agent");
        assert_eq!(body["mode_type"], 0);
        assert_eq!(body["config_name"], "glm-5.3");
        assert_eq!(body["model_name"], "glm-5.3");
        assert_eq!(
            body["conversation_id"],
            "11111111-2222-4333-8444-555555555555"
        );
        assert_eq!(body["user_id"], "uid-a");
        assert_eq!(body["device_id"], "dev-1");
        assert_eq!(
            body["ide_version"],
            buddy_switch_core::modules::trae::versions::v3_ide_version()
        );
        assert_eq!(body["session_id"].as_str().unwrap().len(), 24);
        assert_eq!(body["user_input"]["id"].as_str().unwrap().len(), 24);
        // tool_choice 指定了 get_weather ⇒ 只留它。
        let tools = body["mcp_tool_list"][0]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["name"], "get_weather");
        assert_eq!(tools[0]["full_label"], "client_get_weather");
        assert!(tools[0]["input_schema"]
            .as_str()
            .unwrap()
            .contains("\"city\""));
        assert_eq!(body["mcp_tool_name"]["client"], json!(["get_weather"]));
        // available_tool_list 至少 10 项（0–9 项会 403）：真实工具用 client_ 前缀，其余占位补齐到 16。
        let available = body["available_tool_list"].as_array().unwrap();
        assert_eq!(available.len(), 16);
        assert_eq!(available[0], "client_get_weather");
        assert_eq!(available[1], "__trae_client_tool_slot_1");
        assert_eq!(available[15], "__trae_client_tool_slot_15");
        // prompt 带工具提示（没有 tool 结果，不带 followup）。
        // render_context.variables 是 JSON 字符串。
        let variables: Value =
            serde_json::from_str(body["render_context"]["variables"].as_str().unwrap()).unwrap();
        let prompt = variables["raw_input"].as_str().unwrap();
        assert!(prompt.contains("User: hi"));
        assert!(prompt.contains("Available tools: get_weather."));
        assert!(!prompt.contains("Do NOT call the same tool"));
        let query: Value = serde_json::from_str(body["query"].as_str().unwrap()).unwrap();
        assert_eq!(query[0]["type"], "text");
        assert_eq!(query[0]["data"]["content"], prompt);
        assert_eq!(
            body["user_input"]["messages"][0]["text_content"],
            json!(prompt)
        );
        assert_eq!(variables["agent_type"], "solo_agent");
        assert_eq!(variables["custom_agent_prompt"], "be brief");
        assert_eq!(variables["raw_input"], prompt);
        assert_eq!(variables["input"], prompt);
        assert_eq!(variables["brand"], "Trae");
        assert_eq!(body["raw_rules"][0]["content"], "be brief");
        assert!(body.get("max_tokens").is_none(), "非 Max 不注入 max_tokens");
    }

    #[test]
    fn build_v3_body_handles_max_mode_and_rejects_images() {
        let raw = json!({
            "messages": [{"role": "user", "content": "hi"}],
            "tools": [{"type": "function", "function": {"name": "a", "parameters": {"type": "object"}}}],
            "tool_choice": "none"
        });
        let mut prepared = base_prepared();
        prepared["model_name"] = json!("glm-5.3__max");
        prepared["is_max_mode"] = json!(true);
        prepared["max_tokens"] = json!(32000);
        prepared["model_info"] = json!({"reasoning_effort_level": "high"});
        let body = build_v3_body(
            &raw,
            &prepared,
            "uid-a",
            "jwt-a",
            "dev-1",
            1_700_000_000_000,
        )
        .unwrap();
        assert_eq!(body["mode_type"], 1);
        assert_eq!(
            body["reasoning_effort_level"], "high",
            "思考档位取自 prepared.model_info.reasoning_effort_level"
        );
        assert_eq!(body["max_tokens"], 32000);
        assert_eq!(body["context_window_size"], 1_000_000);
        assert_eq!(body["prompt_max_tokens"], 936_000);
        assert_eq!(body["model_selection_strategy"], "max");
        assert_eq!(body["model_auto_selection"]["strategy"], "max");
        // tool_choice = none ⇒ 不带真实工具；但 available_tool_list 仍发 16 个占位名（防 4011）。
        assert_eq!(body["mcp_tool_list"], json!([]));
        assert_eq!(body["mcp_tool_name"], json!({}));
        let placeholders: Vec<String> = (0..16)
            .map(|index| format!("__trae_client_tool_slot_{index}"))
            .collect();
        assert_eq!(body["available_tool_list"], json!(placeholders));
        assert!(!body["query"].as_str().unwrap().contains("Available tools"));

        // 带图 ⇒ None（走原路径）。
        let with_image = json!({
            "messages": [{"role": "user", "content": [
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,xxx"}}
            ]}]
        });
        assert!(
            build_v3_body(&with_image, &base_prepared(), "uid-a", "jwt-a", "dev-1", 0).is_none()
        );
        // git_ai 通道 ⇒ None。
        let mut git_ai = base_prepared();
        git_ai["function"] = json!("git_ai");
        let plain = json!({"messages": [{"role": "user", "content": "hi"}]});
        assert!(build_v3_body(&plain, &git_ai, "uid-a", "jwt-a", "dev-1", 0).is_none());
        // 思考档位 off / none ⇒ 不发 reasoning_effort_level。
        let mut off = base_prepared();
        off["model_info"] = json!({"reasoning_effort_level": "off"});
        let body = build_v3_body(&plain, &off, "uid-a", "jwt-a", "dev-1", 0).unwrap();
        assert!(body.get("reasoning_effort_level").is_none());
    }

    #[test]
    fn tool_call_arguments_merge_split_json_and_objects() {
        let pieces = vec![json!("{\"city\""), json!(":\"Shen"), json!("zhen\"}")];
        assert!(!is_key_by_key_pieces(&pieces));
        let whole: String = pieces
            .iter()
            .map(|p| p.as_str().unwrap())
            .collect::<Vec<_>>()
            .join("");
        assert_eq!(whole, "{\"city\":\"Shenzhen\"}");

        // 对象分片：后一片以上一片为前缀 ⇒ 替换，否则拼接。
        let objects = vec![
            json!({"city": "She"}),
            json!({"city": "Shenzhen", "unit": "c"}),
            json!({"unit": "c", "days": 3}),
        ];
        assert!(is_key_by_key_pieces(&objects));
        let merged = merge_args(&objects);
        assert_eq!(merged, json!({"city": "Shenzhen", "unit": "c", "days": 3}));
    }

    #[test]
    fn unwrap_call_handles_run_mcp_and_client_prefix() {
        let declared: HashSet<String> = ["get_weather".to_string()].into_iter().collect();
        let (name, args) = unwrap_call(
            "run_mcp",
            json!({"tool_name": "client_get_weather", "args": "{\"city\":\"SZ\"}"}),
            &declared,
        );
        assert_eq!(name, "get_weather");
        assert_eq!(args, json!({"city": "SZ"}));

        // run_mcp 的参数本来就是对象。
        let (name, args) = unwrap_call(
            "run_mcp",
            json!({"name": "client_get_weather", "args": {"city": "SZ"}}),
            &declared,
        );
        assert_eq!(name, "get_weather");
        assert_eq!(args, json!({"city": "SZ"}));

        // 直接发 client_ 前缀。
        let (name, args) =
            unwrap_call("mcp__client__get_weather", json!({"city": "SZ"}), &declared);
        assert_eq!(name, "mcp__client__get_weather");
        assert_eq!(args, json!({"city": "SZ"}));
        let (name, _) = unwrap_call("client_get_weather", json!({}), &declared);
        assert_eq!(name, "get_weather");
        // 宽松对齐声明名。
        assert_eq!(declared_name("Get-Weather", &declared), "get_weather");
        assert_eq!(declared_name("unknown", &declared), "unknown");
    }

    /// 逐帧喂字节（含跨块断行）驱动解析器，收集所有合成帧。
    fn drive(parser: &mut V3Parser, raw: &str, chunk: usize) -> Vec<String> {
        let bytes = raw.as_bytes();
        let mut out = Vec::new();
        for part in bytes.chunks(chunk.max(1)) {
            out.extend(parser.feed(part));
        }
        out.extend(parser.finish());
        out
    }

    #[test]
    fn parser_translates_text_reasoning_tool_calls_and_usage() {
        let raw = "\
event: thought\ndata: {\"thought\":\"thinking...\"}\n\n\
event: output\ndata: {\"response\":\"Hi\",\"reasoning_content\":\"step\"}\n\n\
event: tool_call\ndata: {\"toolcall_id\":\"c1\",\"tool_name\":\"run_mcp\",\"arguments\":\"{\\\"tool_name\\\":\\\"client_get_weather\\\",\\\"args\\\":\"}\n\n\
event: tool_call\ndata: {\"toolcall_id\":\"c1\",\"arguments\":\"{\\\"city\\\":\\\"SZ\\\"}}\"}\n\n\
event: token_usage\ndata: {\"usage\":{\"input_tokens\":7,\"output_tokens\":3,\"cache_read_input_tokens\":2}}\n\n\
event: turn_completion\ndata: {\"finish_reason\":\"end_turn\"}\n\n";
        let declared: HashSet<String> = ["get_weather".to_string()].into_iter().collect();
        let mut parser = V3Parser::new(declared);
        let frames = drive(&mut parser, raw, 7);
        let joined = frames.join("");

        assert!(
            joined.contains("data: {\"response\":\"thinking...\"}"),
            "{joined}"
        );
        assert!(
            joined.contains("\"reasoning_content\":\"step\""),
            "{joined}"
        );
        // 工具调用在 turn_completion 一次性发出，run_mcp 被解包。
        assert!(joined.contains("\"tool_calls\":[{"), "{joined}");
        assert!(joined.contains("\"name\":\"get_weather\""), "{joined}");
        assert!(joined.contains("\\\"city\\\":\\\"SZ\\\""), "{joined}");
        assert!(joined.contains("event: token_usage\ndata: {"), "{joined}");
        assert!(joined.contains("\"prompt_tokens\":7"), "{joined}");
        assert!(joined.contains("\"completion_tokens\":3"), "{joined}");
        assert!(joined.contains("\"total_tokens\":10"), "{joined}");
        assert!(joined.contains("\"cache_read_input_tokens\":2"), "{joined}");
        assert!(
            joined.contains("event: done\ndata: {\"finish_reason\":\"stop\"}"),
            "{joined}"
        );
        assert!(!joined.contains("event: error"), "{joined}");
    }

    #[test]
    fn parser_emits_error_when_turn_ends_without_completion() {
        let raw = "event: output\ndata: {\"response\":\"partial\"}\n\n";
        let mut parser = V3Parser::new(HashSet::new());
        let joined = drive(&mut parser, raw, 3).join("");
        assert!(
            joined.contains("event: error\ndata: {\"code\":502"),
            "{joined}"
        );
        assert!(joined.contains("turn_completion"), "{joined}");
        assert!(!joined.contains("event: done"), "{joined}");
    }

    #[test]
    fn parser_surfaces_error_event_and_stops() {
        let raw = "event: error\ndata: {\"code\":4011,\"message\":\"access_rejected [U002]\"}\n\nevent: output\ndata: {\"response\":\"late\"}\n\n";
        let mut parser = V3Parser::new(HashSet::new());
        let joined = drive(&mut parser, raw, 5).join("");
        assert!(
            joined.contains("event: error\ndata: {\"code\":4011,"),
            "{joined}"
        );
        assert!(joined.contains("access_rejected [U002]"), "{joined}");
        assert!(
            !joined.contains("late"),
            "error 之后的帧不应再产出: {joined}"
        );
    }

    #[test]
    fn parser_handles_free_text_tool_arguments_and_unnamed_error() {
        let raw = "\
event: tool_call\ndata: {\"id\":\"x1\",\"name\":\"get_weather\",\"args\":\"not-json-at-all\"}\n\n\
event: turn_completion\ndata: {\"stop_reason\":\"tool_use\"}\n\n";
        let mut parser = V3Parser::new(HashSet::new());
        let joined = drive(&mut parser, raw, 4).join("");
        assert!(joined.contains("\"name\":\"get_weather\""), "{joined}");
        assert!(joined.contains("not-json-at-all"), "{joined}");
        assert!(
            joined.contains("event: done\ndata: {\"finish_reason\":\"tool_calls\"}"),
            "{joined}"
        );

        // 无名帧且含 code/error ⇒ 错误帧。
        let raw = "data: {\"code\":500,\"message\":\"boom\"}\n\n";
        let mut parser = V3Parser::new(HashSet::new());
        let joined = drive(&mut parser, raw, 64).join("");
        assert!(
            joined.contains("event: error\ndata: {\"code\":500,\"message\":\"boom\"}"),
            "{joined}"
        );
    }
}
