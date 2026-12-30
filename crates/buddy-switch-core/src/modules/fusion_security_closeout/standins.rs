//! COMP-15 `MG-05-06` 替身与 HEIC 预检纯逻辑（搜索替身 / 视觉替身 ownAsk / HEIF·HEIF 转码接口）。
//!
//! 对齐上游 Magpie 网关源码（`internal/gateway/heic.go`、`search.go`、`middleware.go`、`plugins/search`）：
//! - HEIF：ISO BMFF `ftyp` brand 白名单预检；解码器可注入 trait；本机未链接原生解码器时返回诚实错误，
//!   绝不伪造 JPEG 字节。
//! - ownAsk：内部调用剥离外层 Agent 中间件识别头 / 会话粘性头 / 外部鉴权头，并标记内部调用；
//!   配合 [`NonReentrantSlot`] 保证内部调用不重复占用外层并发槽，防中间件并发死锁。
//! - 搜索替身：不可原生联网的模型改写请求注入 `web_search` 工具、容错提取查询、来源上下文格式化（防注入）。
//!
//! 本文件不含真实外部模型调用；不伪造搜索结果或图像字节。

use serde_json::Value;
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// HEIC / HEIF ISO BMFF 预检
// ---------------------------------------------------------------------------

/// 上游 `heic.go:40` 注册的 HEVC still brand 白名单（ISO/IEC 23008-12）。
pub const HEIF_BRANDS: [&str; 10] = [
    "heic", "heix", "heim", "heis", "hevc", "hevx", "hevm", "hevs", "mif1", "msf1",
];

/// `ftyp` 预检结果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HeifProbe {
    pub is_heif: bool,
    pub major_brand: Option<String>,
    pub minor_version: u32,
    pub compatible_brands: Vec<String>,
}

fn brand_matches(brand: &str) -> bool {
    HEIF_BRANDS.contains(&brand)
}

fn read_u32_be(bytes: &[u8], off: usize) -> Option<u32> {
    bytes.get(off..off + 4)?.try_into().ok().map(|b: [u8; 4]| u32::from_be_bytes(b))
}

/// 扫描前 256 字节内顶层 ISO BMFF box，解析 `ftyp` 并判定 brand。
/// 截断 / 超大 `box_size` / 畸形结构均安全返回 `is_heif = false`，不 panic、不越界。
pub fn is_heif_container(bytes: &[u8]) -> HeifProbe {
    let limit = bytes.len().min(256);
    let mut probe = HeifProbe::default();
    let mut offset = 0usize;

    while offset + 8 <= limit {
        let box_size = match read_u32_be(bytes, offset) {
            Some(s) => s as u64,
            None => break,
        };
        let box_type = match bytes.get(offset + 4..offset + 8) {
            Some(t) => String::from_utf8_lossy(t).into_owned(),
            None => break,
        };

        let box_end: u64 = if box_size == 1 {
            // 64 位 largesize 扩展头
            match bytes.get(offset + 8..offset + 16) {
                Some(b) => u64::from_be_bytes(b.try_into().unwrap_or([0u8; 8])),
                None => break,
            }
        } else if box_size == 0 {
            bytes.len() as u64
        } else {
            box_size
        };

        if box_end < offset as u64 + 8 {
            break; // 恶意 size 回绕
        }
        if box_end > bytes.len() as u64 {
            break; // 截断盒：声明长度超出文件，不做 brand 判定
        }

        if box_type == "ftyp" {
            let major = match bytes.get(offset + 8..offset + 12) {
                Some(b) => String::from_utf8_lossy(b).into_owned(),
                None => break,
            };
            let minor = read_u32_be(bytes, offset + 12).unwrap_or(0);
            let mut brands = Vec::new();
            let mut pos = offset + 16;
            while pos + 4 <= limit && (box_end == 0 || pos < box_end as usize) {
                let b = String::from_utf8_lossy(&bytes[pos..pos + 4]).into_owned();
                brands.push(b);
                pos += 4;
            }
            let is_heif = brand_matches(major.trim()) || brands.iter().any(|b| brand_matches(b.trim()));
            probe = HeifProbe {
                is_heif,
                major_brand: Some(major),
                minor_version: minor,
                compatible_brands: brands,
            };
            return probe;
        }

        offset = box_end as usize;
        if offset <= 8 {
            break;
        }
    }
    probe
}

/// HEIF 转码接口：生产环境由外部解码器注入；测试可注入桩。
pub trait HeifTranscoder {
    /// 把 HEIF/HEIC 原始字节转成 JPEG（透明图按上游可返回 PNG）。失败返回诚实错误字符串。
    fn transcode_heif_to_jpeg(&self, input: &[u8]) -> Result<Vec<u8>, String>;
}

/// 未链接原生 HEIF 解码器的默认实现：返回诚实错误，绝不伪造 JPEG。
pub struct UnavailableHeifTranscoder;

impl HeifTranscoder for UnavailableHeifTranscoder {
    fn transcode_heif_to_jpeg(&self, _input: &[u8]) -> Result<Vec<u8>, String> {
        Err("heif_transcoder_unavailable: native HEIF decoder is not linked in this build".to_string())
    }
}

/// 转码结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranscodeOutcome {
    /// 非 HEIF 输入：按上游规则直通，不调用解码器。
    Passthrough,
    /// 已由解码器转码。
    Transcoded { mime: String, data: Vec<u8> },
}

/// 预检后按需转码：非 HEIF 直通；HEIF 交给注入的 transcoder。
pub fn transcode_if_heif(
    bytes: &[u8],
    transcoder: &dyn HeifTranscoder,
) -> Result<TranscodeOutcome, String> {
    let probe = is_heif_container(bytes);
    if !probe.is_heif {
        return Ok(TranscodeOutcome::Passthrough);
    }
    let data = transcoder.transcode_heif_to_jpeg(bytes)?;
    Ok(TranscodeOutcome::Transcoded {
        mime: "image/jpeg".to_string(),
        data,
    })
}

// ---------------------------------------------------------------------------
// ownAsk 内部调用上下文：头剥离 + 非重入并发槽
// ---------------------------------------------------------------------------

/// 内部调用标记头（对应上游 ownAsk 的 ctx 标记；网关侧据此识别自有 ask）。
pub const OWN_ASK_MARKER_HEADER: &str = "X-Magpie-Own-Ask";
/// 内部调用 User-Agent（上游按 RouterAgent / SearchAgent / VisionAgent 区分，这里合并为自有标记）。
pub const OWN_ASK_USER_AGENT: &str = "magpie-own-ask/1";

/// 内部调用剥离的外层 Agent 识别 / 会话粘性 / 外部鉴权头（对齐上游 ownAsk 不再跑外层中间件的语义）。
const STRIPPED_CALLER_HEADERS: [&str; 4] = [
    "authorization",
    "x-magpie-session",
    "x-magpie-account",
    "x-magpie-browser-session",
];

/// 从外层请求头构造内部 ownAsk 头：剥离鉴权 / 会话粘性 / 账号钉住头，打内部标记与自有 UA。
pub fn prepare_own_ask_headers(caller: &[(String, String)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = caller
        .iter()
        .filter(|(k, _)| !STRIPPED_CALLER_HEADERS.contains(&k.to_ascii_lowercase().as_str()))
        .cloned()
        .collect();
    out.retain(|(k, _)| !k.eq_ignore_ascii_case("user-agent"));
    out.push((OWN_ASK_MARKER_HEADER.to_string(), "1".to_string()));
    out.push(("User-Agent".to_string(), OWN_ASK_USER_AGENT.to_string()));
    out
}

/// 并发槽守卫：内部 ownAsk 调用 `already_counted = true` 时不再占用外层槽；
/// 外层请求外部获取槽位，drop 时释放。非重入：守卫本身不加锁，仅操作原子计数。
#[derive(Debug)]
pub struct NonReentrantSlot {
    occupied: Arc<AtomicUsize>,
    acquired: bool,
}

impl NonReentrantSlot {
    /// 尝试占用一个槽。`already_counted = true` 表示外层已计入，守卫不再增减计数。
    pub fn try_acquire(
        occupied: &Arc<AtomicUsize>,
        limit: usize,
        already_counted: bool,
    ) -> Option<Self> {
        if already_counted {
            return Some(Self {
                occupied: occupied.clone(),
                acquired: false,
            });
        }
        let mut cur = occupied.load(Ordering::Relaxed);
        loop {
            if cur >= limit {
                return None;
            }
            match occupied.compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Relaxed) {
                Ok(_) => {
                    return Some(Self {
                        occupied: occupied.clone(),
                        acquired: true,
                    })
                }
                Err(next) => cur = next,
            }
        }
    }

    pub fn acquired(&self) -> bool {
        self.acquired
    }
}

impl Drop for NonReentrantSlot {
    fn drop(&mut self) {
        if self.acquired {
            self.occupied.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

// ---------------------------------------------------------------------------
// 搜索替身编排
// ---------------------------------------------------------------------------

/// 上游替身工具名（`internal/gwtool` `WebSearch = "web_search"`）。
pub const WEB_SEARCH_TOOL: &str = "web_search";

/// 后端搜索来源条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchSource {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

/// 搜索替身改写计划。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchStandInPlan {
    pub enabled: bool,
    pub injected_tools: Vec<Value>,
    pub rewritten_body: Value,
}

fn web_search_tool_definition() -> Value {
    serde_json::json!({
        "type": "function",
        "function": {
            "name": WEB_SEARCH_TOOL,
            "description": "Search the web for the user's query",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "What to search for"
                    }
                },
                "required": ["query"]
            }
        }
    })
}

/// 按上游语义规划搜索替身：模型不支持原生联网时，请求注入 `web_search` 工具；否则原样直通。
pub fn plan_search_stand_in(body: &Value, native_search_supported: bool) -> SearchStandInPlan {
    if native_search_supported {
        return SearchStandInPlan {
            enabled: false,
            injected_tools: Vec::new(),
            rewritten_body: body.clone(),
        };
    }

    let tool = web_search_tool_definition();
    let mut rewritten = body.clone();
    let tools = rewritten
        .get_mut("tools")
        .and_then(|t| t.as_array_mut());
    match tools {
        Some(arr) => arr.push(tool.clone()),
        None => {
            rewritten["tools"] = serde_json::json!([tool.clone()]);
        }
    }

    SearchStandInPlan {
        enabled: true,
        injected_tools: vec![tool],
        rewritten_body: rewritten,
    }
}

fn extract_query_from_arguments(args: &Value) -> Option<String> {
    let query = match args.get("query").and_then(|q| q.as_str()) {
        Some(q) => q.trim().to_string(),
        None => return None,
    };
    if query.is_empty() {
        None
    } else {
        Some(query)
    }
}

/// 容错从回复体提取替身搜索查询：支持 `messages[].tool_calls[]` 与顶层 `tool_calls[]`；
/// arguments 为字符串时按 JSON 容错解析，非法 JSON 跳过，不 panic。
pub fn extract_stand_in_queries(reply_body: &Value) -> Vec<String> {
    let mut queries: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut consider = |call: &Value| {
        let name = call
            .get("function")
            .and_then(|f| f.get("name"))
            .and_then(|n| n.as_str())
            .or_else(|| call.get("name").and_then(|n| n.as_str()));
        if name != Some(WEB_SEARCH_TOOL) {
            return;
        }
        let args_val = call.get("function").and_then(|f| f.get("arguments")).or_else(|| call.get("arguments"));
        let args: Value = match args_val {
            Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::Null),
            Some(v) => v.clone(),
            None => Value::Null,
        };
        if let Some(q) = extract_query_from_arguments(&args) {
            if seen.insert(q.clone()) {
                queries.push(q);
            }
        }
    };

    if let Some(messages) = reply_body.get("messages").and_then(|m| m.as_array()) {
        for msg in messages {
            if let Some(calls) = msg.get("tool_calls").and_then(|c| c.as_array()) {
                for call in calls {
                    consider(call);
                }
            }
        }
    }
    if let Some(calls) = reply_body.get("tool_calls").and_then(|c| c.as_array()) {
        for call in calls {
            consider(call);
        }
    }
    queries
}

fn escape_injection(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// 把搜索来源格式化为注入模型的上下文块；字段做标签转义，防 `</source>` 类提示注入。
/// 上游来源行格式：`- <title> — <url>`；这里包进 `<source>` 块并附 snippet（若有）。
pub fn format_search_context(sources: &[SearchSource]) -> String {
    if sources.is_empty() {
        return String::new();
    }
    let mut out = String::from("Sources:\n");
    for s in sources {
        out.push_str("<source>\n");
        out.push_str(&format!("- title: {}\n", escape_injection(&s.title)));
        out.push_str(&format!("- url: {}\n", escape_injection(&s.url)));
        if !s.snippet.trim().is_empty() {
            out.push_str(&format!("- snippet: {}\n", escape_injection(&s.snippet)));
        }
        out.push_str("</source>\n");
    }
    out
}

#[cfg(test)]
mod tests;
