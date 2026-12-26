//! B2 会话阅读器深度能力（对照 cc-switch `session_manager/content.rs` + `model.rs`）。
//!
//! 本文件只放**纯函数 / 无缓存依赖**的部分：
//! - 字符分页（[`paginate_chars`]）；
//! - `agent_sessions_messages` 出参装饰（[`decorate_messages`]）：超长文本块给预览 + `full`
//!   ContentRef、把解析器产出的内联图片占位块改写为 opaque `agent_image` 引用；
//! - 缓存消息块 → 全文文本（[`block_text_from_message_block`]）；
//! - 图片 base64 / 本地文件安全校验与 dataUrl 构造。
//!
//! 涉及会话缓存 / 源文件校验的入口（`get_image` / `block_content`）在 `agent_sessions.rs`。
//!
//! ## ContentRef 变体说明（本仓扩展，前端 opaque 原样回传）
//!
//! cc-switch 标准形态为 `jsonl` / `sqlite` / `file` / `sidecar`；本仓解析器不维护字节偏移，
//! 因此消息块全文引用使用自定义变体：
//! ```json
//! { "kind": "agent_block", "messageIndex": 3, "blockIndex": 1, "field": "text" }
//! ```
//! 图片内联引用：
//! ```json
//! { "kind": "agent_image", "messageIndex": 3, "blockIndex": 2 }
//! ```
//! 前端不解析其内部字段，只在 `agent_sessions_block_content` / `agent_sessions_image` 时原样回传。

use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use serde_json::{json, Value};

/// 消息块文本超过该字符数时，wire 响应只给预览并附 `full` 引用。
pub(crate) const BLOCK_PREVIEW_CHARS: usize = 20_000;
/// `agent_sessions_block_content` 默认每页字符数（对齐任务契约）。
pub(crate) const DEFAULT_BLOCK_LIMIT: usize = 20_000;
/// 块全文分页上限（防止一次性拉取超大输出）。
pub(crate) const MAX_BLOCK_LIMIT: usize = 512_000;
/// 图片读取大小上限（20 MiB，对齐 cc-switch `MAX_IMAGE_BYTES`）。
pub(crate) const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
/// 允许的位图扩展名（SVG 等矢量图不做位图内联，避免脚本注入面）。
pub(crate) const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp"];

/// 按字符（Unicode scalar）分页；返回 `(本页文本, 全文长度, 本页 limit, 是否还有更多)`。
pub(crate) fn paginate_chars(text: &str, offset: usize, limit: usize) -> (String, usize, usize, bool) {
    let total = text.chars().count();
    let limit = limit.clamp(1, MAX_BLOCK_LIMIT);
    if offset >= total {
        return (String::new(), total, limit, false);
    }
    let page: String = text.chars().skip(offset).take(limit).collect();
    let end = offset + page.chars().count();
    (page, total, limit, end < total)
}

/// 从缓存的归一化消息块中提取完整文本（供 `agent_sessions_block_content` 解析 `agent_block` 引用）。
pub(crate) fn block_text_from_message_block(block: &Value) -> Option<String> {
    // 本仓解析器的主流字段：text / preview / content（字符串）。
    for key in ["text", "preview", "content"] {
        if let Some(s) = block.get(key).and_then(Value::as_str) {
            if !s.is_empty() {
                return Some(s.to_string());
            }
        }
    }
    // tool_call.input 可能是对象或字符串：对象时美化 JSON。
    if let Some(input) = block.get("input") {
        if input.is_string() {
            let s = input.as_str().unwrap_or("");
            if !s.is_empty() {
                return Some(s.to_string());
            }
        } else if !input.is_null() {
            if let Ok(pretty) = serde_json::to_string_pretty(input) {
                return Some(pretty);
            }
        }
    }
    // 兜底：整块美化 JSON（例如未知块类型）。
    if let Ok(pretty) = serde_json::to_string_pretty(block) {
        if !pretty.is_empty() {
            return Some(pretty);
        }
    }
    None
}

/// 装饰 `agent_sessions_messages` 的消息数组（在缓存克隆上执行，不污染缓存全文）。
///
/// `base_offset` 是本切片在全量消息中的起始下标；切片内 `mi` 与 `base_offset` 相加后
/// 写入 `full` / `agent_image` ContentRef，使分页局部装饰产出的全局索引与全量装饰一致。
///
/// - 超长 `text` / `thinking` / `tool_result.text`：`text` 截断为预览，块上附 `full` ContentRef；
/// - 超长 `tool_call.input`：附 `inputFull` ContentRef（保留原结构，不替换 input）；
/// - 解析器产出的内联图片占位块（`image._data`）：改写为 opaque `agent_image` 引用并移除 `_data`。
pub(crate) fn decorate_messages(messages: &mut [Value], base_offset: usize) {
    for (mi, message) in messages.iter_mut().enumerate() {
        let global_mi = base_offset + mi;
        let Some(blocks) = message.get_mut("blocks").and_then(Value::as_array_mut) else {
            continue;
        };
        for (bi, block) in blocks.iter_mut().enumerate() {
            let Some(block_obj) = block.as_object_mut() else {
                continue;
            };
            // 复制为 owned String，避免后续可变 insert 与不可变借用冲突。
            let block_type = block_obj
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();

            // 1) 文本类块预览 + full 引用。
            let text_field = match block_type.as_str() {
                "text" | "thinking" => Some("text"),
                "tool_result" => Some("text"),
                _ => None,
            };
            if let Some(field) = text_field {
                if let Some(text) = block_obj.get(field).and_then(Value::as_str) {
                    if text.chars().count() > BLOCK_PREVIEW_CHARS {
                        let preview: String = text.chars().take(BLOCK_PREVIEW_CHARS).collect();
                        block_obj.insert(field.to_string(), json!(preview));
                        block_obj.insert(
                            "full".to_string(),
                            json!({
                                "kind": "agent_block",
                                "messageIndex": global_mi,
                                "blockIndex": bi,
                                "field": field,
                            }),
                        );
                    }
                }
            }

            // 2) tool_call 大入参附 inputFull（不替换 input，前端仍可渲染结构）。
            if block_type == "tool_call" {
                if let Some(input) = block_obj.get("input") {
                    let serialized = if input.is_string() {
                        input.as_str().unwrap_or("").to_string()
                    } else {
                        serde_json::to_string(input).unwrap_or_default()
                    };
                    if serialized.chars().count() > BLOCK_PREVIEW_CHARS {
                        block_obj.insert(
                            "inputFull".to_string(),
                            json!({
                                "kind": "agent_block",
                                "messageIndex": global_mi,
                                "blockIndex": bi,
                                "field": "input",
                            }),
                        );
                    }
                }
            }

            // 3) 内联图片占位 → opaque agent_image 引用（缓存里保留 _data 供 image 命令回取）。
            if block_type == "image" {
                if let Some(image) = block_obj.get_mut("image").and_then(Value::as_object_mut) {
                    let has_data = image.contains_key("_data");
                    if has_data {
                        image.insert(
                            "source".to_string(),
                            json!({
                                "kind": "inline",
                                "content": {
                                    "kind": "agent_image",
                                    "messageIndex": global_mi,
                                    "blockIndex": bi,
                                },
                            }),
                        );
                        image.remove("_data");
                    }
                }
            }
        }
    }
}

/// 解码内联图片数据：兼容 `data:<mt>;base64,....` 与裸 base64。
pub(crate) fn decode_image_data(data: &str) -> Result<Vec<u8>, String> {
    let b64 = if let Some(rest) = data.strip_prefix("data:") {
        rest.split_once(',').map(|(_, d)| d).unwrap_or(rest)
    } else {
        data
    };
    // 去掉空白与换行（部分来源 base64 带换行）。
    let cleaned: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
    B64.decode(cleaned).map_err(|e| format!("图片 base64 解码失败：{e}"))
}

/// 由扩展名推断图片 MIME（未知扩展名回退 image/png，与 cc-switch 一致）。
pub(crate) fn image_media_type_from_ext(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        _ => "image/png",
    }
}

/// 校验本地图片路径：
/// - 必须是绝对路径、存在且为普通文件；
/// - 扩展名在白名单内（拒绝 svg 等）；
/// - 大小 ≤ [`MAX_IMAGE_BYTES`]；
/// - 规范化后必须位于 `allowed_dirs` 任一目录之下（provider 扫描根 / 会话源目录 / 用户 home）。
pub(crate) fn validate_local_image_path(
    raw_path: &str,
    allowed_dirs: &[PathBuf],
) -> Result<PathBuf, String> {
    if raw_path.trim().is_empty() {
        return Err("图片路径为空".to_string());
    }
    let path = PathBuf::from(raw_path);
    if !path.is_absolute() {
        return Err("仅允许绝对路径的本地图片".to_string());
    }
    let ext_ok = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false);
    if !ext_ok {
        return Err("仅允许 png/jpg/jpeg/gif/webp/bmp 位图".to_string());
    }
    let metadata = std::fs::metadata(&path).map_err(|e| format!("图片文件不存在或不可读：{e}"))?;
    if !metadata.is_file() {
        return Err("图片路径不是普通文件".to_string());
    }
    if metadata.len() > MAX_IMAGE_BYTES {
        return Err(format!("图片超过 {MAX_IMAGE_BYTES} 字节上限"));
    }
    let canonical = std::fs::canonicalize(&path).map_err(|e| format!("图片路径规范化失败：{e}"))?;
    let allowed = allowed_dirs
        .iter()
        .filter_map(|d| std::fs::canonicalize(d).ok())
        .collect::<Vec<_>>();
    let within = allowed.iter().any(|root| canonical.starts_with(root));
    if !within {
        return Err("图片路径不在允许的会话目录 / 用户 home 范围内".to_string());
    }
    Ok(canonical)
}

/// 构造 `data:<mediaType>;base64,...`。
pub(crate) fn build_data_url(media_type: &str, bytes: &[u8]) -> String {
    format!("data:{media_type};base64,{}", B64.encode(bytes))
}

/// 估算 base64 文本解码后的字节数（对齐 cc-switch `estimate_base64_size`，仅用于展示 size）。
/// 入参为 base64 字符串长度；按 3/4 粗估（末尾 `=` 填充的精确扣减对展示 size 非必需）。
pub(crate) fn estimate_base64_size(base64_len: usize) -> u64 {
    (base64_len as u64 * 3) / 4
}

/// 构造内联图片块（解析器内部占位形态；装饰阶段会把 `_data` 改写为 opaque `agent_image` 引用）。
pub(crate) fn inline_image_block(media_type: &str, data_b64: &str, alt: Option<&str>) -> Value {
    let mut image = json!({
        "source": { "kind": "inline", "content": { "kind": "agent_image_pending" } },
        "mediaType": media_type,
        "size": estimate_base64_size(data_b64.len()),
        "_data": data_b64,
    });
    if let Some(alt) = alt.filter(|a| !a.is_empty()) {
        image["alt"] = json!(alt);
    }
    json!({ "type": "image", "image": image })
}

/// 构造本地文件图片块（`source.kind = local_file`，由 `agent_sessions_image` 做安全校验后读取）。
pub(crate) fn local_image_block(path: &str, media_type: &str, size: u64, alt: Option<&str>) -> Value {
    let mut image = json!({
        "source": { "kind": "local_file", "path": path },
        "mediaType": media_type,
        "size": size,
    });
    if let Some(alt) = alt.filter(|a| !a.is_empty()) {
        image["alt"] = json!(alt);
    }
    json!({ "type": "image", "image": image })
}

/// 去掉 `file://` 前缀，兼容 Windows 盘符 `file:///C:/x.png → C:/x.png` 与 Unix `file:///tmp/x.png`。
pub(crate) fn strip_file_url(url: &str) -> String {
    let Some(rest) = url.strip_prefix("file://") else {
        return url.to_string();
    };
    // Windows 盘符：file:///C:/x → /C:/x → C:/x。
    if rest.len() >= 3
        && rest.starts_with('/')
        && rest.as_bytes()[1].is_ascii_alphabetic()
        && rest.as_bytes()[2] == b':'
    {
        return rest[1..].to_string();
    }
    rest.to_string()
}

/// 是否为本地文件引用：`file://`、Unix 绝对路径、Windows 盘符路径（`C:\` / `C:/`）。
fn is_local_file_ref(value: &str) -> bool {
    if value.starts_with("file://") || value.starts_with('/') {
        return true;
    }
    let b = value.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

/// 从 `data:<mime>;base64,...` 前缀解析媒体类型；失败回退 `fallback`。
fn media_type_from_data_url(value: &str, fallback: &str) -> String {
    if let Some(rest) = value.strip_prefix("data:") {
        if let Some(meta) = rest.split(',').next() {
            let mt = meta.split(';').next().unwrap_or("").trim();
            if mt.starts_with("image/") {
                return mt.to_string();
            }
        }
    }
    fallback.to_string()
}

/// 从一个图片来源字段（base64 / data URL / 本地路径）构造图片块；无有效来源返回 None。
fn image_block_from_source(
    media_type: &str,
    data: Option<&str>,
    path: Option<&str>,
    alt: Option<&str>,
) -> Option<Value> {
    if let Some(data) = data.filter(|d| !d.is_empty()) {
        let mt = if data.starts_with("data:") {
            media_type_from_data_url(data, media_type)
        } else {
            media_type.to_string()
        };
        return Some(inline_image_block(&mt, data, alt));
    }
    if let Some(path) = path.filter(|p| !p.is_empty()) {
        if is_local_file_ref(path) {
            let canonical = strip_file_url(path);
            let mt = image_media_type_from_ext(Path::new(&canonical));
            return Some(local_image_block(&canonical, mt, 0, alt));
        }
    }
    None
}

/// 从 pi/omp、opencode/zcode 风格的 content/part 数组（或单个对象）抽取图片块。
///
/// 兼容形态（对齐 cc-switch `pi_blocks.rs::inline_image` 与 `opencode_blocks.rs::push_file_block`）：
/// - pi：`{type:"image", data:<base64>, mimeType|mediaType}`（也兼容 path/uri 本地）；
/// - opencode/zcode：`{type:"file", mime, filename, url}`，`url` 为 `data:` 内联或 `file://`/绝对路径本地；
/// - 通用 `{type:"image", image_url|url, ...}`。
pub(crate) fn extract_content_images(items: &Value) -> Vec<Value> {
    let list: Vec<&Value> = match items {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(_) => vec![items],
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    for item in list {
        let Some(obj) = item.as_object() else { continue };
        let ty = obj.get("type").and_then(Value::as_str).unwrap_or("");
        let mime = ["mimeType", "mediaType", "mime", "mime_type"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(Value::as_str));
        let mime_is_image = mime.map(|m| m.starts_with("image/")).unwrap_or(false);
        // 门控：image 类类型直接放行；通用 `file` 块必须 mime 为 image/*；mime 本身是图片也放行。
        let type_is_image = matches!(ty, "image" | "input_image" | "image_url");
        if !type_is_image && !mime_is_image {
            continue;
        }
        let fallback_mt = mime.unwrap_or("image/png");
        let alt = ["alt", "name", "filename"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(Value::as_str));

        // 1) 显式 base64 / data 字段（pi data、opencode inline_data）。
        let data_field = ["data", "inline_data"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(Value::as_str));
        if let Some(block) = image_block_from_source(fallback_mt, data_field, None, alt) {
            out.push(block);
            continue;
        }
        // 2) url 字段：data: → 内联；file:// / 绝对路径 → 本地；远程 http(s) 忽略（不臆造下载）。
        if let Some(url) = obj.get("url").and_then(Value::as_str) {
            if url.starts_with("data:") {
                let mt = media_type_from_data_url(url, fallback_mt);
                if !mt.starts_with("image/") {
                    continue;
                }
                out.push(inline_image_block(&mt, url, alt));
                continue;
            }
            if is_local_file_ref(url) {
                let path = strip_file_url(url);
                let mt = image_media_type_from_ext(Path::new(&path));
                out.push(local_image_block(&path, mt, 0, alt));
                continue;
            }
        }
        // 3) 显式本地路径字段（path / file_path / uri）。
        let path_field = ["path", "file_path", "uri"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(Value::as_str));
        if let Some(block) = image_block_from_source(fallback_mt, None, path_field, alt) {
            out.push(block);
        }
    }
    out
}

/// 从 agy 的 `media[]` 数组抽取图片块（对齐 cc-switch `agy.rs::media_images`）。
/// 字段：`mime_type|mimeType|media_type|mediaType` + `data|inline_data|uri|path`。
pub(crate) fn extract_media_images(media: &Value) -> Vec<Value> {
    let Some(arr) = media.as_array() else { return Vec::new() };
    let mut out = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else { continue };
        let mt = ["mime_type", "mimeType", "media_type", "mediaType"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(Value::as_str))
            .unwrap_or("image/png");
        if !mt.starts_with("image/") {
            continue;
        }
        let alt = ["alt", "name", "filename"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(Value::as_str));
        let data = ["data", "inline_data"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(Value::as_str));
        if let Some(block) = image_block_from_source(mt, data, None, alt) {
            out.push(block);
            continue;
        }
        let path = ["uri", "path"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(Value::as_str));
        if let Some(block) = image_block_from_source(mt, None, path, alt) {
            out.push(block);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn paginate_chars_handles_offset_limit_and_overshoot() {
        let text = "abcdefghij";
        let (page, total, limit, has_more) = paginate_chars(text, 2, 3);
        assert_eq!(page, "cde");
        assert_eq!(total, 10);
        assert_eq!(limit, 3);
        assert!(has_more);

        let (page, _, _, has_more) = paginate_chars(text, 9, 10);
        assert_eq!(page, "j");
        assert!(!has_more);

        let (page, total, _, has_more) = paginate_chars(text, 100, 10);
        assert_eq!(page, "");
        assert_eq!(total, 10);
        assert!(!has_more);
    }

    #[test]
    fn decorate_truncates_long_text_and_attaches_full_ref() {
        let long = "x".repeat(BLOCK_PREVIEW_CHARS + 50);
        let mut messages = vec![json!({
            "role": "assistant",
            "blocks": [{"type": "text", "text": long}]
        })];
        decorate_messages(&mut messages, 0);
        let block = &messages[0]["blocks"][0];
        assert_eq!(block["text"].as_str().unwrap().chars().count(), BLOCK_PREVIEW_CHARS);
        assert_eq!(block["full"]["kind"], "agent_block");
        assert_eq!(block["full"]["messageIndex"], 0);
        assert_eq!(block["full"]["blockIndex"], 0);
        assert_eq!(block["full"]["field"], "text");
    }

    #[test]
    fn decorate_rewrites_inline_image_placeholder() {
        let mut messages = vec![json!({
            "role": "user",
            "blocks": [{"type": "image", "image": {
                "source": {"kind": "inline", "content": {"kind": "agent_image_pending"}},
                "mediaType": "image/png", "size": 10, "_data": "AAAA"
            }}]
        })];
        decorate_messages(&mut messages, 0);
        let image = &messages[0]["blocks"][0]["image"];
        assert_eq!(image["source"]["kind"], "inline");
        assert_eq!(image["source"]["content"]["kind"], "agent_image");
        assert_eq!(image["source"]["content"]["messageIndex"], 0);
        assert!(image.get("_data").is_none());
    }

    #[test]
    fn block_text_extracts_text_and_pretty_input() {
        let block = json!({"type": "tool_result", "text": "结果正文"});
        assert_eq!(block_text_from_message_block(&block).unwrap(), "结果正文");
        let call = json!({"type": "tool_call", "input": {"command": "ls"}});
        let text = block_text_from_message_block(&call).unwrap();
        assert!(text.contains("command"));
    }

    #[test]
    fn decode_image_data_accepts_data_url_and_raw() {
        let raw = B64.encode([1u8, 2, 3]);
        let decoded = decode_image_data(&format!("data:image/png;base64,{raw}")).unwrap();
        assert_eq!(decoded, [1, 2, 3]);
        let decoded2 = decode_image_data(&raw).unwrap();
        assert_eq!(decoded2, [1, 2, 3]);
    }

    #[test]
    fn local_image_path_rejects_non_image_and_outside_home() {
        let dir = tempfile::tempdir().unwrap();
        let allowed = vec![dir.path().to_path_buf()];
        // 扩展名白名单。
        let bad = dir.path().join("evil.exe");
        std::fs::write(&bad, b"x").unwrap();
        assert!(validate_local_image_path(bad.to_str().unwrap(), &allowed).is_err());
        // 目录内位图通过。
        let good = dir.path().join("a.png");
        std::fs::write(&good, [0u8; 16]).unwrap();
        assert!(validate_local_image_path(good.to_str().unwrap(), &allowed).is_ok());
        // 不在允许目录。
        let outside = std::env::temp_dir().join("wb2-outside-image.png");
        std::fs::write(&outside, [0u8; 8]).unwrap();
        let result = validate_local_image_path(outside.to_str().unwrap(), &allowed);
        assert!(result.is_err());
        let _ = std::fs::remove_file(&outside);
    }

    #[test]
    fn extract_pi_inline_image_from_content_array() {
        let items = json!([
            { "type": "text", "text": "看图" },
            { "type": "image", "data": "QUJD", "mimeType": "image/png", "alt": "截图" }
        ]);
        let blocks = extract_content_images(&items);
        assert_eq!(blocks.len(), 1);
        let image = &blocks[0]["image"];
        assert_eq!(image["source"]["kind"], "inline");
        assert_eq!(image["_data"], "QUJD");
        assert_eq!(image["mediaType"], "image/png");
        assert_eq!(image["alt"], "截图");
    }

    #[test]
    fn extract_opencode_file_images_data_url_and_file_url() {
        let items = json!([
            { "type": "file", "mime": "image/png", "filename": "a.png",
              "url": "data:image/png;base64,QUJD" },
            { "type": "file", "mime": "image/jpeg", "filename": "b.jpg",
              "url": "file:///tmp/b.jpg" },
            { "type": "file", "mime": "text/plain", "url": "data:text/plain,hello" }
        ]);
        let blocks = extract_content_images(&items);
        assert_eq!(blocks.len(), 2, "非图片 file 块应被忽略");
        assert_eq!(blocks[0]["image"]["source"]["kind"], "inline");
        assert_eq!(blocks[0]["image"]["mediaType"], "image/png");
        assert_eq!(blocks[1]["image"]["source"]["kind"], "local_file");
        assert_eq!(blocks[1]["image"]["source"]["path"], "/tmp/b.jpg");
        assert_eq!(blocks[1]["image"]["mediaType"], "image/jpeg");
    }

    #[test]
    fn extract_agy_media_array_inline_and_local() {
        let media = json!([
            { "mime_type": "image/png", "data": "QUJD", "alt": "内联" },
            { "mimeType": "image/webp", "uri": "file:///tmp/c.webp", "name": "c" },
            { "mime_type": "text/plain", "data": "not-image" }
        ]);
        let blocks = extract_media_images(&media);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["image"]["source"]["kind"], "inline");
        assert_eq!(blocks[0]["image"]["_data"], "QUJD");
        assert_eq!(blocks[1]["image"]["source"]["kind"], "local_file");
        assert_eq!(blocks[1]["image"]["source"]["path"], "/tmp/c.webp");
    }

    #[test]
    fn strip_file_url_handles_unix_and_windows() {
        assert_eq!(strip_file_url("file:///tmp/a.png"), "/tmp/a.png");
        assert_eq!(strip_file_url("file:///C:/Users/a/b.png"), "C:/Users/a/b.png");
        assert_eq!(strip_file_url("C:/Users/a/b.png"), "C:/Users/a/b.png");
    }

    #[test]
    fn extract_images_accepts_single_object_and_ignores_remote() {
        let single = json!({ "type": "image", "data": "QUJD" });
        assert_eq!(extract_content_images(&single).len(), 1);
        let remote = json!([{ "type": "image", "url": "https://example.com/a.png" }]);
        assert!(extract_content_images(&remote).is_empty(), "远程 http 图片不臆造下载");
    }
}
