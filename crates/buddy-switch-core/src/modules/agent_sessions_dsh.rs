//! DeepSeek Harness（dsh）会话扫描（移植自 cc-switch providers/dsh.rs，2026-12 口径）。
//!
//! ## 落盘
//! - 会话目录：`~/.dsh/sessions/<project>/<session>/`；
//! - 转录：`session.vN.jsonl`（明文）或 `session.vN.jsonl.zstd` / `.jsonl.zst`（zstd 压缩，
//!   纯 Rust ruzstd 整块解码后走现存 JSONL 行解析）；
//! - 头记录：`{type:"session"|"header", id, cwd, createdAt}`；
//! - 消息：`user/message`（`data.content[]`）、`assistant/message`（`data.message.content[]`）、
//!   `tool/result`（`data.message.content` + `toolCallId`/`isError`）。
//!
//! ## 取舍
//! - 删除固定拒绝（Native Web UI 自管会话历史，外部删除会破坏其索引）。
//! - 无稳定 CLI resume 契约，不伪造续跑命令；本机无数据时路径扫描正确、列表为空。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::{parse_ts, extra_common::*};

pub(crate) const PROVIDER_ID: &str = "dsh";
pub(crate) const LABEL: &str = "DeepSeek Harness";

/// DSH 扫描根：`~/.dsh/sessions`。
pub(crate) fn roots(home: &Path) -> Vec<PathBuf> {
    vec![home.join(".dsh").join("sessions")]
}

/// 仅识别 `session.vN.jsonl` / `.jsonl.zstd` / `.jsonl.zst` 转录；步骤产物 / 其它文件返回 None。
fn is_session_transcript(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let Some(stripped) = name.strip_prefix("session.v") else {
        return false;
    };
    stripped.ends_with(".jsonl") || stripped.ends_with(".jsonl.zstd") || stripped.ends_with(".jsonl.zst")
}

/// 是否为压缩转录（`.zstd` / `.zst` 后缀）。
fn is_compressed(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name.ends_with(".zstd") || name.ends_with(".zst")
}

/// 单份转录解压上限（参考 cc-switch 128MB；防止损坏 / 拼接帧把内存打爆）。
const MAX_DECOMPRESSED_BYTES: usize = 128 * 1024 * 1024;

/// zstd 解码为明文（纯 Rust，无 C 依赖）。
///
/// 真机转录是**多帧拼接**（每条 JSONL 记录一帧；106 份为 2~5075 帧），
/// ruzstd 的 StreamingDecoder 只解单帧，这里用 FrameDecoder 的多帧循环；
/// 输出容量不足时按 2 倍重试，超过 128MB 上限直接拒绝。
fn decompress_zstd(bytes: &[u8]) -> Result<String, String> {
    use ruzstd::decoding::FrameDecoder;
    use ruzstd::decoding::errors::FrameDecoderError;
    let mut out: Vec<u8> = Vec::new();
    let mut capacity = bytes.len().max(4096);
    loop {
        out.clear();
        out.reserve(capacity.min(MAX_DECOMPRESSED_BYTES));
        let mut decoder = FrameDecoder::new();
        match decoder.decode_all_to_vec(bytes, &mut out) {
            Ok(()) => break,
            Err(FrameDecoderError::TargetTooSmall) => {
                capacity *= 2;
                if capacity > MAX_DECOMPRESSED_BYTES {
                    return Err("zstd 解压超过 128MB 上限".into());
                }
                continue;
            }
            Err(e) => return Err(format!("zstd 解码失败: {e}")),
        }
    }
    String::from_utf8(out).map_err(|e| format!("转录不是有效 UTF-8: {e}"))
}

/// 读取转录明文：压缩份先整块解码，再交现存 JSONL 行解析；明文直接读。
///
/// 106 份压缩转录走列表索引缓存（mtime+size 指纹）；只有缓存未命中才解压，
/// 解码结果在详情缓存内复用，不重复解码同一份转录。
fn read_transcript_text(path: &Path) -> Result<String, String> {
    if is_compressed(path) {
        let bytes = fs::read(path).map_err(|e| format!("读取转录失败: {e}"))?;
        decompress_zstd(&bytes)
    } else {
        fs::read_to_string(path).map_err(|e| format!("读取转录失败: {e}"))
    }
}

/// 逐行回调解析记录；空行 / 坏行跳过。
fn iter_records(path: &Path, mut f: impl FnMut(&Value)) -> Result<(), String> {
    let text = read_transcript_text(path)?;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
            f(&value);
        }
    }
    Ok(())
}

fn session_id_from_path(path: &Path) -> String {
    path.parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string()
}

fn record_kind(record: &Value) -> Option<&'static str> {
    match record.get("type").and_then(Value::as_str) {
        Some("user/message") => Some("user"),
        Some("assistant/message") => Some("assistant"),
        Some("tool/result") => Some("tool"),
        _ => None,
    }
}

/// `surfaceOp.op == "replace"` 是模型侧替换摘要，正文转录保留追加记录；跳过替换记录。
fn is_surface_replace(record: &Value) -> bool {
    record
        .get("surfaceOp")
        .and_then(|op| op.get("op").and_then(Value::as_str))
        == Some("replace")
}

/// 扫描单个 DSH 会话文件；无有效记录返回 None。
pub(crate) fn scan_file(path: &Path) -> Option<Value> {
    if !is_session_transcript(path) {
        return None;
    }
    let mut message_count = 0u32;
    let mut first_user: Option<String> = None;
    let mut last_text: Option<String> = None;
    let mut project_dir: Option<String> = None;
    let mut created_at: Option<i64> = None;
    let mut last_active_at: Option<i64> = None;
    let mut session_id: Option<String> = None;
    let mut session_model: Option<String> = None;

    let _ = iter_records(path, |record| {
        let kind = record.get("type").and_then(Value::as_str);
        if matches!(kind, Some("session" | "header")) {
            session_id = record.get("id").and_then(Value::as_str).map(str::to_string);
            project_dir = record.get("cwd").and_then(Value::as_str).map(str::to_string);
            if let Some(ts) = parse_ts(record.get("createdAt").unwrap_or(&Value::Null)) {
                created_at = Some(ts);
                last_active_at = Some(ts);
            }
            return;
        }
        if is_surface_replace(record) {
            return;
        }
        let Some(role) = record_kind(record) else {
            return;
        };
        message_count += 1;
        let raw = match kind {
            Some("user/message") => record.get("data"),
            _ => record.get("data").and_then(|d| d.get("message")),
        };
        if role == "assistant" && session_model.is_none() {
            session_model = raw
                .and_then(|r| r.get("source"))
                .and_then(|s| s.get("model"))
                .and_then(Value::as_str)
                .map(str::to_string);
        }
        let text = raw.map(|r| content_text(r.get("content"))).unwrap_or_default();
        if !text.trim().is_empty() {
            if role == "user" && first_user.is_none() {
                first_user = Some(text.trim().to_string());
            }
            last_text = Some(text.trim().to_string());
        }
        let ts = record.get("time").and_then(Value::as_i64);
        if let Some(ts) = ts {
            created_at = Some(created_at.map_or(ts, |old| old.min(ts)));
            last_active_at = Some(last_active_at.map_or(ts, |old| old.max(ts)));
        }
    });

    if message_count == 0 && created_at.is_none() {
        return None;
    }

    let session_id = session_id.unwrap_or_else(|| session_id_from_path(path));
    let title = first_user.and_then(|s| title_of(&s));
    let summary = last_text.as_deref().and_then(summary_of);

    let mut meta = Map::new();
    meta.insert("providerId".into(), json!(PROVIDER_ID));
    meta.insert("sessionId".into(), json!(session_id));
    if let Some(title) = title {
        meta.insert("title".into(), json!(title));
    }
    if let Some(summary) = summary {
        meta.insert("summary".into(), json!(summary));
    }
    if let Some(project_dir) = project_dir {
        meta.insert("projectDir".into(), json!(project_dir));
    }
    if let Some(created_at) = created_at {
        meta.insert("createdAt".into(), json!(created_at));
    }
    if let Some(last_active_at) = last_active_at {
        meta.insert("lastActiveAt".into(), json!(last_active_at));
    }
    meta.insert("sourcePath".into(), json!(path.to_string_lossy()));
    meta.insert("messageCount".into(), json!(message_count));
    meta.insert("model".into(), json!(session_model));
    Some(Value::Object(meta))
}

/// 读取 DSH 会话消息，归一化为简化 blocks。
pub(crate) fn parse_messages(path: &Path) -> Result<(Vec<Value>, Option<Value>), String> {
    let mut messages: Vec<Value> = Vec::new();
    let mut turn = 0u32;
    let mut seen: HashSet<String> = HashSet::new();
    let mut session_model: Option<String> = None;

    let _ = iter_records(path, |record| {
        let kind = record.get("type").and_then(Value::as_str);
        if is_surface_replace(record) {
            return;
        }
        let Some(role) = record_kind(record) else {
            return;
        };
        let raw = match kind {
            Some("user/message") => record.get("data"),
            _ => record.get("data").and_then(|d| d.get("message")),
        };
        let Some(raw) = raw else {
            return;
        };
        let model = raw
            .get("source")
            .and_then(|s| s.get("model"))
            .and_then(Value::as_str)
            .map(str::to_string);
        if role == "assistant" && session_model.is_none() {
            session_model = model.clone();
        }
        let ts = record.get("time").and_then(Value::as_i64);
        let id = raw.get("id").and_then(Value::as_str).map(str::to_string);
        if let Some(id) = &id {
            if !seen.insert(id.clone()) {
                return;
            }
        }

        let mut blocks: Vec<Value> = Vec::new();
        if role == "tool" {
            let text = content_text(raw.get("content"));
            let is_error = raw.get("isError").and_then(Value::as_bool).unwrap_or(false);
            blocks.push(tool_result_block(
                raw.get("toolCallId").and_then(Value::as_str),
                &text,
                is_error,
            ));
        } else if let Some(parts) = raw.get("content").and_then(Value::as_array) {
            for part in parts {
                match part.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        let t = part.get("text").and_then(Value::as_str).unwrap_or("");
                        if let Some(b) = text_block(t) {
                            blocks.push(b);
                        }
                    }
                    Some("thinking") | Some("reasoning") => {
                        let t = part
                            .get("text")
                            .and_then(Value::as_str)
                            .or_else(|| part.get("thinking").and_then(Value::as_str))
                            .unwrap_or("");
                        if let Some(b) = thinking_block(t) {
                            blocks.push(b);
                        }
                    }
                    Some("tool-call") => {
                        blocks.push(tool_call_block(
                            part.get("id").and_then(Value::as_str),
                            part.get("name").and_then(Value::as_str),
                            part.get("arguments").or_else(|| part.get("input")),
                        ));
                    }
                    _ => {}
                }
            }
        }

        if blocks.is_empty() {
            return;
        }
        if role == "user" {
            turn += 1;
        }
        let mut msg = Map::new();
        msg.insert("role".into(), json!(role));
        if let Some(ts) = ts {
            msg.insert("ts".into(), json!(ts));
        }
        if let Some(id) = id {
            msg.insert("id".into(), json!(id));
        }
        if role == "user" {
            msg.insert("turnId".into(), json!(format!("t{turn}")));
        }
        if let Some(meta) = message_meta(model.as_deref(), None) {
            msg.insert("meta".into(), meta);
        }
        msg.insert("blocks".into(), json!(blocks));
        messages.push(Value::Object(msg));
    });

    let meta = json!({
        "providerId": PROVIDER_ID,
        "sessionId": session_id_from_path(path),
        "model": session_model,
    });
    Ok((messages, Some(meta)))
}

/// DSH 会话由 Native Web UI 自管，会话页固定拒绝删除。
pub(crate) fn delete_handler(_payload: &Value, _home: &Path) -> Result<Value, String> {
    refuse_delete(
        "DeepSeek Harness 会话由 Native Web UI 自行管理，暂不支持在会话页删除；请在 dsh 界面内删除会话。",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn write_session(dir: &Path, session: &str, content: &str) -> PathBuf {
        let path = dir.join("sessions").join("proj").join(session).join("session.v1.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn scan_reads_header_and_messages() {
        let dir = tempdir().unwrap();
        let events = [
            r#"{"type":"session","id":"sess-1","cwd":"/proj/demo","createdAt":1772791200000}"#,
            r#"{"type":"user/message","time":1772791200000,"data":{"id":"u1","content":[{"type":"text","text":"跑个测试"}]}}"#,
            r#"{"type":"assistant/message","time":1772791260000,"data":{"message":{"id":"a1","content":[{"type":"text","text":"好的"},{"type":"thinking","thinking":"想想"}]}}}"#,
            r#"{"type":"tool/result","time":1772791320000,"data":{"message":{"toolCallId":"c1","content":"结果"}}}"#,
        ]
        .join("\n");
        let path = write_session(dir.path(), "sess-1", &events);

        let meta = scan_file(&path).expect("应解析");
        assert_eq!(meta["providerId"], "dsh");
        assert_eq!(meta["sessionId"], "sess-1");
        assert_eq!(meta["title"], "跑个测试");
        assert_eq!(meta["projectDir"], "/proj/demo");
        assert_eq!(meta["messageCount"], 3);

        let (messages, _) = parse_messages(&path).unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0]["turnId"], "t1");
        assert_eq!(messages[1]["blocks"][1]["type"], "thinking");
        assert_eq!(messages[2]["blocks"][0]["type"], "tool_result");
        assert_eq!(messages[2]["blocks"][0]["callId"], "c1");
    }

    #[test]
    fn scan_samples_model_from_assistant_source() {
        let dir = tempdir().unwrap();
        let events = [
            r#"{"type":"session","id":"sess-m","cwd":"/proj/demo","createdAt":1772791200000}"#,
            r#"{"type":"user/message","time":1772791200000,"data":{"id":"u1","content":[{"type":"text","text":"问个问题"}]}}"#,
            r#"{"type":"assistant/message","time":1772791260000,"data":{"message":{"id":"a1","source":{"model":"deepseek-v4"},"content":[{"type":"text","text":"回答"}]}}}"#,
        ]
        .join("\n");
        let path = write_session(dir.path(), "sess-m", &events);

        let meta = scan_file(&path).expect("应解析");
        assert_eq!(meta["model"], "deepseek-v4");

        let (messages, detail) = parse_messages(&path).unwrap();
        assert_eq!(messages[1]["meta"]["model"], "deepseek-v4");
        assert_eq!(detail.unwrap()["model"], "deepseek-v4");
    }

    #[test]
    fn scan_reads_compressed_multiframe_transcript() {
        use ruzstd::encoding::{compress_to_vec, CompressionLevel};
        let dir = tempdir().unwrap();
        let line1 = r#"{"type":"session","id":"sess-z","cwd":"/proj/zstd","createdAt":1772791200000}"#;
        let line2 = r#"{"type":"user/message","time":1772791200000,"data":{"id":"u2","content":[{"type":"text","text":"压缩会话"}]}}"#;
        let line3 = r#"{"type":"assistant/message","time":1772791260000,"data":{"message":{"id":"a2","content":[{"type":"text","text":"已解压"}]}}}"#;
        let replace = r#"{"type":"user/message","surfaceOp":{"op":"replace"},"data":{"id":"summary","content":[{"type":"text","text":"摘要替换"}]}}"#;
        // 真机为多帧拼接：前半 / 后半分别压缩后连接，校验解码器跨帧重组。
        let mut compressed = compress_to_vec(format!("{line1}\n").as_bytes(), CompressionLevel::Fastest);
        compressed.extend(compress_to_vec(
            format!("{line2}\n{line3}\n{replace}\n").as_bytes(),
            CompressionLevel::Fastest,
        ));
        let path = dir
            .path()
            .join("sessions/proj/sess-z/session.v4.jsonl.zstd");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, &compressed).unwrap();

        let meta = scan_file(&path).expect("压缩转录应跨帧解压并解析");
        assert_eq!(meta["sessionId"], "sess-z");
        assert_eq!(meta["title"], "压缩会话");
        assert_eq!(meta["projectDir"], "/proj/zstd");
        assert_eq!(meta["messageCount"], 2, "surfaceOp replace 记录不计入");

        let (messages, _) = parse_messages(&path).unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["turnId"], "t1");
    }

    #[test]
    fn scan_rejects_non_transcript_files() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sessions/proj/sess-2/notes.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{}").unwrap();
        assert!(scan_file(&path).is_none());
    }

    #[test]
    fn delete_is_refused() {
        let result = delete_handler(&json!({"sourcePath":"x"}), Path::new("/")).unwrap();
        assert_eq!(result["success"], false);
    }
}
