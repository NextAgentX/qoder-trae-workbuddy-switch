//! Codex 的一条 Responses 请求至多追加一次推理。仅接受完整、未执行过的工具调用。
//! 网关不执行工具，不把进度文本伪装成用户确认，也不启动脱离下游连接的后台任务。
use super::openai::{CompletionAccumulator, ToolCallAccum};
use axum::{body::Bytes, http::HeaderMap};
use futures_util::{future::BoxFuture, Stream, StreamExt};
use serde_json::{json, Value};
use std::{future::Future, time::Duration};

const HINT: &str = "When work remains and the next action is authorized, include the actual next tool call in the SAME response as any progress update. If needed, skip the update and call the tool alone. Use text alone when done, blocked, awaiting consent or answering a question. Respect plan mode and all permission boundaries.";
const RECHECK: &str = "Recheck the original task against the latest tool results. A previous draft only announced progress. If an authorized action is still necessary, return ONLY the next tool call now. Do not repeat completed actions. If done, unsure, blocked or awaiting permission, return text alone. This is not new user authorization.";
const PREFIX: &str = "call_bsc_";
const POLL_HINT: &str = r#"To poll a process, call write_stdin with its integer session_id and an empty string for chars. Use yield_time_ms for waiting if supported."#;
const MAX_REPLAY_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Off,
    Prompt,
    Auto,
    Polling,
}

impl Mode {
    pub(crate) fn can_retry(self) -> bool {
        matches!(self, Self::Auto | Self::Polling)
    }
}

pub(crate) fn prepare(headers: &HeaderMap, original: &Value, chat: &mut Value) -> Mode {
    let setting =
        std::env::var("BUDDY_SWITCH_CODEX_CONTINUATION").unwrap_or_else(|_| "auto".into());
    configure(headers, original, chat, setting.trim())
}

fn configure(headers: &HeaderMap, original: &Value, chat: &mut Value, setting: &str) -> Mode {
    if !matches!(setting, "auto" | "prompt")
        || original["stream"] != true
        || !original["model"]
            .as_str()
            .is_some_and(|m| m.to_ascii_lowercase().contains("kimi"))
        || !(original["tool_choice"].is_null() || original["tool_choice"] == "auto")
        || original["text"]["format"]["type"]
            .as_str()
            .is_some_and(|t| t != "text")
    {
        return Mode::Off;
    }
    let Some(tools) = chat["tools"].as_array().filter(|t| !t.is_empty()) else {
        return Mode::Off;
    };
    // CC Switch 可以重写 User-Agent。还可由 Codex 的指令前缀或成对工具识别。
    let codex = ["user-agent", "originator"].iter().any(|h| {
        headers
            .get(*h)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.to_ascii_lowercase().contains("codex"))
    }) || original["instructions"]
        .as_str()
        .is_some_and(|s| s.trim_start().starts_with("You are Codex"))
        || ["exec_command", "write_stdin"]
            .iter()
            .all(|name| tools.iter().any(|t| t["function"]["name"] == *name));
    if !codex {
        return Mode::Off;
    }
    let Some(messages) = chat["messages"].as_array() else {
        return Mode::Off;
    };
    let developer = messages
        .iter()
        .rev()
        .filter(|m| m["role"] == "developer")
        .filter_map(|m| m["content"].as_str())
        .find(|s| s.contains("<collaboration_mode>"));
    if developer.is_some_and(|s| s.contains("Plan Mode") || s.contains("Mode: Plan")) {
        return Mode::Off;
    }
    let Some(user) = crate::session_headers::turn_key(chat) else {
        return Mode::Off;
    };
    let user = user.trim().to_lowercase();
    if user.is_empty()
        || contains(
            &user,
            &[
                "仅计划",
                "只制定计划",
                "只给方案",
                "先出方案",
                "只做计划",
                "仅制定计划",
                "先不要动",
                "不要运行",
                "等我确认",
                "先征得",
                "不要执行",
                "先别执行",
                "不要继续",
                "停止执行",
                "等待确认",
                "plan only",
                "do not execute",
                "do not continue",
                "stop working",
                "<turn_aborted>",
            ],
        )
    {
        return Mode::Off;
    }
    let Some(last) = messages.last() else {
        return Mode::Off;
    };
    let tool_result = last["content"].as_str().unwrap_or("").to_ascii_lowercase();
    let polling = last["role"] == "tool"
        && running(&tool_result)
        && messages
            .iter()
            .rev()
            .take_while(|m| m["role"] != "user")
            .filter_map(|m| m["tool_calls"].as_array())
            .flatten()
            .any(|c| {
                c["id"] == last["tool_call_id"]
                    && matches!(
                        c["function"]["name"].as_str(),
                        Some("exec_command" | "write_stdin")
                    )
            });
    let mut can_retry = last["role"] == "tool" && !blocked(&tool_result)
        || last["role"] == "user"
            && !user.ends_with(['?', '？'])
            && contains(
                &user,
                &[
                    "执行",
                    "查找",
                    "排查",
                    "修复",
                    "实现",
                    "编译",
                    "测试",
                    "构建",
                    "继续",
                    "跟踪",
                    "implement ",
                    "monitor ",
                    "run ",
                    "fix ",
                    "continue",
                ],
            );
    // 通过回传的调用 ID 计算连续次数。无全局会话缓存，不跨用户轮次。
    let consecutive = messages
        .iter()
        .rev()
        .take_while(|m| m["role"] != "user")
        .filter_map(|m| m["tool_calls"].as_array())
        .take_while(|calls| {
            calls
                .iter()
                .any(|c| c["id"].as_str().is_some_and(|id| id.starts_with(PREFIX)))
        })
        .take(2)
        .count();
    can_retry &= consecutive < 2;
    let stdin = tools.iter().any(|t| t["function"]["name"] == "write_stdin");
    add_instruction(chat, HINT);
    if stdin {
        add_instruction(chat, POLL_HINT);
    }
    if setting == "auto" && can_retry && polling {
        Mode::Polling
    } else if setting == "auto" && can_retry {
        Mode::Auto
    } else {
        Mode::Prompt
    }
}

fn add_instruction(chat: &mut Value, text: &str) {
    let Some(messages) = chat["messages"].as_array_mut() else {
        return;
    };
    if let Some(first) = messages
        .first_mut()
        .filter(|m| m["role"] == "system" && m["content"].is_string())
    {
        first["content"] = json!(format!(
            "{}\n\n{text}",
            first["content"].as_str().unwrap_or_default()
        ));
    } else {
        messages.insert(0, json!({"role":"system","content":text}));
    }
}

fn contains(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|s| text.contains(s))
}

fn running(text: &str) -> bool {
    contains(
        text,
        &[
            "process running with session id",
            "still running",
            " running ",
            "仍在运行",
            "仍在编译",
        ],
    ) && !contains(
        text,
        &[
            "process exited",
            "exit code",
            "finished successfully",
            "运行结束",
            "已结束",
        ],
    )
}

fn blocked(text: &str) -> bool {
    contains(
        text,
        &[
            "请确认",
            "需确认后",
            "用户确认",
            "确认后",
            "允许后",
            "等待批准",
            "等待同意",
            "等待用户",
            "等待您的",
            "等你",
            "你批准",
            "明确确认",
            "批准后",
            "确认再",
            "同意后",
            "等您",
            "你确认",
            "你同意",
            "等待你",
            "如果你",
            "如果您",
            "是否继续",
            "需要你",
            "需要您",
            "请提供",
            "请先",
            "请手动",
            "已取消",
            "已停止",
            "无法继续",
            "权限不足",
            "需要授权",
            "请授权",
            "等待授权",
            "审批",
            "<proposed_plan>",
            "request_user_input",
            "permission denied",
            "approval request failed",
            "approval required",
            "approval declined",
            "rejected by user",
            "user cancelled",
            "user interrupted",
            "awaiting approval",
            "user denied",
            "user rejected",
            "if you",
            "please confirm",
            "your approval",
            "would you",
            "cannot proceed",
            "need your",
            "blocked",
            "cancelled",
        ],
    )
}

/// 已确认 stop、无调用，仍只对短小的行动承诺尝试一次。疑问、建议、计划与交付摘要不补。
pub(super) fn progress(text: &str, mode: Mode) -> bool {
    let text = text.trim().to_lowercase();
    if text.is_empty()
        || text.chars().count() > 420
        || blocked(&text)
        || contains(
            &text,
            &[
                "?",
                "？",
                "~~~",
                "任务已完成",
                "全部完成",
                "已全部完成",
                "已完成所有",
                "最终结论",
                "验收完成",
                "建议你",
                "后续可以",
                "可选",
                "供你",
                "all done",
                "task is complete",
                "all tasks",
                "you can",
                "i can ",
                "if needed",
            ],
        )
        || text.contains("```")
    {
        return false;
    }
    if mode == Mode::Polling
        && contains(
            &text,
            &[
                "仍在",
                "还在",
                "尚未完成",
                "正在编译",
                "进度",
                "已耗时",
                "尚未结束",
                "继续",
                "运行中",
                "in progress",
                "still running",
                "not finished",
                "so far",
                "elapsed",
            ],
        )
    {
        return true;
    }
    let tail = text
        .trim_end_matches(['。', '.', '！', '!'])
        .rsplit(['。', '\n', '；', ';'])
        .next()
        .unwrap_or("");
    let action = contains(
        tail,
        &[
            "检查", "核对", "复核", "验证", "查找", "排查", "查询", "测试", "执行", "修正", "修复",
            "修改", "补齐", "补上", "跟踪", "等待", "编译", "构建", "轮询", "重跑", "打开", "替换",
            "启动", "实现", "读取", "查看", "探测", "分析", "接入", "定位", "运行", "整理", "对照",
            "确认",
        ],
    );
    action
        && (tail.starts_with("正在")
            || contains(
                tail,
                &[
                    "我正",
                    "我会",
                    "我先",
                    "现在",
                    "我正在",
                    "接下来",
                    "下一步",
                    "我继续",
                    "继续",
                    "随后",
                    "马上",
                    "立即",
                    "还需确认",
                ],
            ))
        || contains(
            tail,
            &[
                "i will ", "i'll ", "i’ll ", "i am ", "i'm ", "i’m ", "let me ",
            ],
        ) && contains(
            tail,
            &[
                "check",
                "run ",
                "test",
                "monitor",
                "poll",
                "build",
                "verify",
                "inspect",
                "fix",
                "implement",
                "update",
                "look ",
                "wait",
                "write ",
                "investigate",
            ],
        )
}

pub(crate) type Retry = BoxFuture<'static, Option<CompletionAccumulator>>;

/// 惰性 future 在第一条流结束且符合条件时才会被轮询。取消下游即丢弃整个请求。
pub(crate) fn retry<F, Fut>(mut body: Value, send: F) -> Retry
where
    F: FnOnce(Value) -> Fut + Send + 'static,
    Fut: Future<Output = Option<CompletionAccumulator>> + Send + 'static,
{
    Box::pin(async move {
        add_instruction(&mut body, RECHECK);
        let parallel = body["parallel_tool_calls"] != false;
        let allowed = body["tools"]
            .as_array()?
            .iter()
            .filter_map(|t| {
                let f = &t["function"];
                Some((f["name"].as_str()?.to_owned(), f["parameters"].clone()))
            })
            .collect::<std::collections::HashMap<_, _>>();
        let prior = body["messages"]
            .as_array()?
            .iter()
            .rev()
            .take_while(|m| m["role"] != "user")
            .filter_map(|m| m["tool_calls"].as_array())
            .flatten()
            .map(|c| c["function"].clone())
            .collect::<Vec<_>>();
        let poll_session = restrict_poll(&mut body);
        let mut acc = tokio::time::timeout(Duration::from_secs(45), send(body))
            .await
            .ok()??;
        if let Some(session) = poll_session {
            for call in acc
                .tool_calls
                .iter_mut()
                .filter(|c| c.name == "write_stdin")
            {
                if let Some(mut args) = arguments(call) {
                    if args["session_id"] == session && args.get("chars").is_none() {
                        args["chars"] = json!("");
                        call.arguments = args.to_string();
                    }
                }
            }
        }
        let valid = acc.finish_reason.as_deref() == Some("tool_calls")
            && !blocked(&acc.content.to_lowercase())
            && !acc.tool_calls.is_empty()
            && (parallel || acc.tool_calls.len() == 1)
            && acc.tool_calls.iter().enumerate().all(|(i, c)| {
                let Some(schema) = allowed.get(&c.name) else {
                    return false;
                };
                let Some(args) = arguments(c) else {
                    return false;
                };
                if schema["required"].as_array().is_some_and(|keys| {
                    keys.iter()
                        .any(|k| !k.as_str().is_some_and(|key| args.get(key).is_some()))
                }) {
                    return false;
                }
                // 只检查声明的基础类型，不猜测或强转会话 ID 等参数。
                if let Some(props) = schema["properties"].as_object() {
                    for (key, prop) in props {
                        let Some(arg) = args.get(key) else { continue };
                        let valid_type = match prop["type"].as_str() {
                            Some("integer") => arg.is_i64() || arg.is_u64(),
                            Some("number") => arg.is_number(),
                            Some("string") => arg.is_string(),
                            Some("boolean") => arg.is_boolean(),
                            Some("object") => arg.is_object(),
                            Some("array") => arg.is_array(),
                            _ => true,
                        };
                        if !valid_type {
                            return false;
                        }
                    }
                }
                if acc.tool_calls[..i]
                    .iter()
                    .any(|prev| prev.name == c.name && arguments(prev).as_ref() == Some(&args))
                {
                    return false;
                }
                // 空输入轮询是只读的；其它工具不重复提交本轮已经执行过的同参动作。
                if c.name == "write_stdin" {
                    return args["chars"] == ""
                        && args["session_id"].as_u64().is_some()
                        && poll_session.is_none_or(|id| args["session_id"] == id);
                }
                !prior.iter().any(|f| {
                    f["name"] == c.name
                        && f["arguments"]
                            .as_str()
                            .and_then(|s| serde_json::from_str::<Value>(s).ok())
                            .as_ref()
                            == Some(&args)
                })
            });
        if valid {
            for c in &mut acc.tool_calls {
                c.id = format!("{PREFIX}{}", uuid::Uuid::new_v4().simple());
            }
        } else {
            acc.tool_calls.clear();
        }
        Some(acc)
    })
}

/// 上次确实为空输入轮询时，向补救模型只暴露只读轮询参数。部分模型即使
/// 指定空串枚举也会生成控制字符。绝不改写非空输入，或替模型选择会话。
fn restrict_poll(body: &mut Value) -> Option<u64> {
    let messages = body["messages"].as_array()?;
    let last = messages.last()?;
    if !running(&last["content"].as_str()?.to_ascii_lowercase()) {
        return None;
    }
    let id = last["tool_call_id"]
        .as_str()
        .filter(|_| last["role"] == "tool")?;
    let previous = messages
        .iter()
        .rev()
        .take_while(|m| m["role"] != "user")
        .filter_map(|m| m["tool_calls"].as_array())
        .flatten()
        .find(|c| c["id"] == id && c["function"]["name"] == "write_stdin")?;
    let args: Value = serde_json::from_str(previous["function"]["arguments"].as_str()?).ok()?;
    let session = args["session_id"]
        .as_u64()
        .filter(|_| args["chars"] == "")?;
    let function = &mut body["tools"]
        .as_array_mut()?
        .iter_mut()
        .find(|t| t["function"]["name"] == "write_stdin")?["function"];
    let schema = &mut function["parameters"];
    if schema["properties"]["chars"]["type"] != "string"
        || schema["properties"]["session_id"]["type"] != "integer"
    {
        return None;
    }
    schema["properties"].as_object_mut()?.remove("chars");
    if let Some(required) = schema["required"].as_array_mut() {
        required.retain(|key| key != "chars");
    }
    function["description"] =
        json!("Read-only poll of the running session. Supply session_id only. Input is disabled.");
    if let Some(text) = body["messages"][0]["content"].as_str() {
        body["messages"][0]["content"] = json!(text.replace(
            POLL_HINT,
            "To poll with write_stdin supply only the original session_id."
        ));
    }
    Some(session)
}

fn arguments(c: &ToolCallAccum) -> Option<Value> {
    serde_json::from_str::<Value>(&c.arguments)
        .ok()
        .filter(Value::is_object)
}

/// 不将补救请求的任何增量直接暴露给客户端。半截参数、错误帧或不完整终止均丢弃。
pub(crate) async fn collect<S, E>(stream: S) -> Option<CompletionAccumulator>
where
    S: Stream<Item = Result<Bytes, E>>,
{
    futures_util::pin_mut!(stream);
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.ok()?;
        if bytes.len() + chunk.len() > MAX_REPLAY_BYTES {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let mut acc = CompletionAccumulator::default();
    let mut done = false;
    for line in std::str::from_utf8(&bytes).ok()?.lines() {
        let Some(data) = line.strip_prefix("data:").map(str::trim) else {
            continue;
        };
        if data.is_empty() {
            continue;
        }
        if done || super::error_sniffer::sniff_payload(data).is_some() {
            return None;
        }
        if data == "[DONE]" {
            done = true;
            continue;
        }
        let chunk: Value = serde_json::from_str(data).ok()?;
        if chunk.get("error").is_some() || chunk["choices"].as_array().is_some_and(|a| a.len() > 1)
        {
            return None;
        }
        if let Some(calls) = chunk["choices"][0]["delta"]["tool_calls"].as_array() {
            if calls.iter().any(|c| c["index"].as_u64().unwrap_or(0) >= 32) {
                return None;
            }
        }
        acc.ingest_chunk(&chunk);
    }
    done.then_some(acc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::responses::{to_upstream_request, ResponsesSseStream};
    use serde_json::json;
    use std::sync::Arc;

    fn request() -> Value {
        json!({"model":"sn-kimi-k3-1-pro","instructions":"You are Codex, a coding agent.","stream":true,
            "input":[{"role":"user","content":"请编译并测试"}],
            "tools":[{"type":"function","name":"poll_test","parameters":{"type":"object","required":["job"]}}]})
    }

    fn mode(req: &Value, setting: &str) -> Mode {
        configure(
            &HeaderMap::new(),
            req,
            &mut to_upstream_request(req),
            setting,
        )
    }

    #[test]
    fn scoped_to_codex_streaming_kimi_auto_tools() {
        let req = request();
        let mut chat = to_upstream_request(&req);
        assert_eq!(
            configure(&HeaderMap::new(), &req, &mut chat, "auto"),
            Mode::Auto
        );
        assert!(chat["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains(HINT));
        assert_eq!(mode(&req, "prompt"), Mode::Prompt);
        assert_eq!(mode(&req, "off"), Mode::Off);
        for (key, value) in [
            ("model", json!("gpt")),
            ("instructions", json!("other")),
            ("stream", json!(false)),
            ("tool_choice", json!("none")),
            ("tool_choice", json!({"type":"function","name":"poll_test"})),
            ("tools", json!([])),
            ("input", json!("只给方案，不要执行")),
            ("text", json!({"format":{"type":"json_schema"}})),
        ] {
            let mut sample = req.clone();
            sample[key] = value;
            let mut chat = to_upstream_request(&sample);
            let original = chat.clone();
            assert_eq!(
                configure(&HeaderMap::new(), &sample, &mut chat, "auto"),
                Mode::Off,
                "{key}"
            );
            assert_eq!(chat, original);
        }
    }

    #[test]
    fn live_process_requires_a_matching_tool_result() {
        let mut req = request();
        req["input"].as_array_mut().unwrap().extend([
            json!({"type":"function_call","name":"write_stdin","call_id":"call_1","arguments":"{}"}),
            json!({"type":"function_call_output","call_id":"call_1","output":"Process running with session ID 233."})
        ]);
        assert_eq!(mode(&req, "auto"), Mode::Polling);
        assert!(progress("编译仍在进行，3/9。", Mode::Polling));
        assert!(!progress("编译仍在进行，3/9。", Mode::Auto));
        assert!(!progress("仍在编译，是否继续？", Mode::Polling));
        req["input"][2]["call_id"] = json!("different");
        assert_ne!(mode(&req, "auto"), Mode::Polling);
    }

    #[test]
    fn plan_mode_denial_and_consecutive_limit() {
        let mut req = request();
        req["input"].as_array_mut().unwrap().push(json!({"role":"developer","content":"<collaboration_mode># Plan Mode</collaboration_mode>"}));
        assert_eq!(mode(&req, "auto"), Mode::Off);
        req["input"][1] =
            json!({"type":"function_call_output","call_id":"x","output":"permission denied"});
        assert_ne!(mode(&req, "auto"), Mode::Auto);
        for n in 1..=2 {
            let id = format!("{PREFIX}{n}");
            req["input"].as_array_mut().unwrap().extend([
                json!({"type":"function_call","call_id":id,"name":"poll_test","arguments":"{}"}),
                json!({"type":"function_call_output","call_id":id,"output":"running"}),
            ]);
            assert_eq!(
                mode(&req, "auto"),
                if n == 1 { Mode::Auto } else { Mode::Prompt }
            );
        }
        req["input"]
            .as_array_mut()
            .unwrap()
            .push(json!({"role":"user","content":"继续执行"}));
        assert_eq!(mode(&req, "auto"), Mode::Auto);
    }

    #[test]
    fn progress_and_safe_stops() {
        for s in [
            "我正在继续核对为何多个客户端会互相使凭据失效。",
            "还需确认当前版本的回写。",
            "我会继续沿着官方客户端的积分页和网络请求定义查找，区分证据。",
            "我会用少量只读 GET 探测接口。",
            "我现在修正这两处并立即重跑测试。",
            "现在构建隔离验收用服务。",
            "正在重新打开小浣熊网关页面。",
            "现在只停止并替换监听测试端口的进程。",
            "现在继续小浣熊功能的编译、测试与验收。",
            "I’ll keep polling until it finishes.",
        ] {
            assert!(progress(s, Mode::Auto), "{s}");
        }
        for s in [
            "如果你需要，我可以继续执行编译和测试。",
            "任务已完成，现在测试全部通过。",
            "正在等待你的确认。",
            "请确认是否继续执行。",
            "缺少权限，无法继续执行。",
            "已完成。",
            "我会继续执行吗？",
            "<proposed_plan>我会继续编译</proposed_plan>",
            "I will test once I have your approval.",
            "报告显示进程正在运行。",
            "下一步建议你检查代理。",
            "我会等待用户确认后继续执行。",
        ] {
            assert!(!progress(s, Mode::Auto), "{s}");
        }
    }

    fn raw(text: &str, reason: &str) -> String {
        format!(
            "data: {}\r\n\r\ndata: [DONE]\r\n\r\n",
            json!({"choices":[{"delta":{"content":text},"finish_reason":reason}],"usage":{"prompt_tokens":5,"completion_tokens":3,"prompt_cache_hit_tokens":2}})
        )
    }

    fn tool_sse(name: &str, args: &str) -> String {
        format!(
            "data: {}\n\ndata: [DONE]\n\n",
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"upstream","function":{"name":name,"arguments":args}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":8,"completion_tokens":4,"prompt_tokens_details":{"cached_tokens":4},"completion_thinking_tokens":1}})
        )
    }

    fn replay(chat: Value, data: String) -> Retry {
        retry(chat, move |body| async move {
            assert!(body["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains(RECHECK));
            assert_eq!(
                body["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|m| m["role"] == "user")
                    .count(),
                1
            );
            collect(futures_util::stream::iter(
                data.as_bytes()
                    .chunks(3)
                    .map(|x| Ok::<_, ()>(Bytes::copy_from_slice(x))),
            ))
            .await
        })
    }

    async fn run(data: String, retry: Retry) -> Vec<Value> {
        let input = futures_util::stream::iter(
            data.as_bytes()
                .chunks(5)
                .map(|x| Ok::<_, ()>(Bytes::copy_from_slice(x))),
        );
        let mut stream = ResponsesSseStream::new(input, "kimi".into(), Arc::default())
            .with_codex(Mode::Auto, Some(retry));
        let mut events = Vec::new();
        while let Some(v) = stream.next().await {
            let b = v.unwrap();
            let s = std::str::from_utf8(&b).unwrap();
            let val: Value =
                serde_json::from_str(s.lines().find_map(|l| l.strip_prefix("data: ")).unwrap())
                    .unwrap();
            events.push(val);
        }
        events
    }

    fn never() -> Retry {
        Box::pin(async { panic!("unexpected extra upstream request") })
    }

    #[tokio::test]
    async fn progress_stop_recovers_one_call_with_original_text_and_combined_usage() {
        let events = run(
            raw("我会继续跟踪。", "stop"),
            replay(
                to_upstream_request(&request()),
                tool_sse("poll_test", r#"{"job":"A"}"#),
            ),
        )
        .await;
        let end = events.last().unwrap();
        assert_eq!(end["type"], "response.completed");
        let out = &end["response"]["output"];
        assert_eq!(out[0]["phase"], "commentary");
        assert_eq!(out[0]["content"][0]["text"], "我会继续跟踪。");
        assert_eq!(out[1]["name"], "poll_test");
        assert!(out[1]["call_id"].as_str().unwrap().starts_with(PREFIX));
        assert_eq!(end["response"]["usage"]["total_tokens"], 20);
        assert_eq!(
            end["response"]["usage"]["input_tokens_details"]["cached_tokens"],
            6
        );
        assert_eq!(
            end["response"]["usage"]["output_tokens_details"]["reasoning_tokens"],
            1
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| e["type"] == "response.completed")
                .count(),
            1
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| e["type"] == "response.output_item.done")
                .map(|e| e["item"].clone())
                .collect::<Vec<_>>(),
            *out.as_array().unwrap()
        );
        for (i, e) in events.iter().enumerate() {
            assert_eq!(e["sequence_number"], i)
        }
    }

    #[tokio::test]
    async fn ordinary_answer_existing_call_and_length_never_retry() {
        let events = run(raw("已完成测试。", "stop"), never()).await;
        assert_eq!(
            events.last().unwrap()["response"]["output"][0]["phase"],
            "final_answer"
        );
        let data = tool_sse("poll_test", "{}")
            .replace("\"delta\":{", "\"delta\":{\"content\":\"我会继续检查。\",");
        let events = run(data, never()).await;
        assert_eq!(
            events.last().unwrap()["response"]["output"][0]["phase"],
            "commentary"
        );
        for reason in ["length", "content_filter"] {
            let events = run(raw("我会继续执行。", reason), never()).await;
            assert_eq!(events.last().unwrap()["type"], "response.incomplete");
            assert!(!events.iter().any(|e| e["type"] == "response.completed"));
        }
    }

    #[tokio::test]
    async fn reject_incomplete_unknown_malformed_or_duplicate_retries() {
        let mut chat = to_upstream_request(&request());
        chat["tools"][0]["function"]["parameters"]["properties"] = json!({"job":{"type":"string"}});
        chat["messages"].as_array_mut().unwrap().push(json!({"role":"assistant","tool_calls":[{"function":{"name":"poll_test","arguments":"{ \"job\": \"A\" }"}}]}));
        for s in [
            tool_sse("poll_test", r#"{"job":"A"}"#),
            tool_sse("poll_test", r#"{"job":123}"#),
            tool_sse("unknown", "{}"),
            tool_sse("poll_test", "{"),
            tool_sse("poll_test", "{}"),
            tool_sse("poll_test", r#"{"job":"B"}"#).replace("data: [DONE]", ""),
            raw("我继续执行。", "stop"),
            "data: {\"error\":{\"message\":\"bad\"}}\n\n".into(),
        ] {
            let events = run(raw("我会继续执行。", "stop"), replay(chat.clone(), s)).await;
            let end = events.last().unwrap();
            assert_eq!(end["type"], "response.completed");
            assert_eq!(end["response"]["output"].as_array().unwrap().len(), 1);
        }
    }

    #[tokio::test]
    async fn disconnect_and_partial_stream_never_retry() {
        for data in [
            "data: {bad}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"我会继续测试。\"}}]}\n\n",
            "data: {\"error\":{\"message\":\"bad\"}}\n\n",
        ] {
            let events = run(data.into(), never()).await;
            assert_eq!(events.last().unwrap()["type"], "error");
        }
        let stream = ResponsesSseStream::new(
            futures_util::stream::iter([Err::<Bytes, _>("transport")]),
            "kimi".into(),
            Arc::default(),
        )
        .with_codex(Mode::Auto, Some(never()));
        let bytes = stream.collect::<Vec<_>>().await;
        assert!(std::str::from_utf8(bytes.last().unwrap().as_ref().unwrap())
            .unwrap()
            .contains("event: error"));
    }

    #[tokio::test]
    async fn read_only_poll_requires_matching_live_session_and_never_overwrites_input() {
        let mut req = request();
        req["tools"][0] = json!({"type":"function","name":"write_stdin","parameters":{"type":"object","properties":{"session_id":{"type":"integer"},"chars":{"type":"string"}},"required":["session_id","chars"]}});
        req["input"].as_array_mut().unwrap().extend([
            json!({"type":"function_call","name":"write_stdin","call_id":"call_a","arguments":r#"{"session_id":2131,"chars":""}"#}),
            json!({"type":"function_call_output","call_id":"call_a","output":"Session 2131 RUNNING 60s."})
        ]);
        let mut chat = to_upstream_request(&req);
        assert_eq!(
            configure(&HeaderMap::new(), &req, &mut chat, "auto"),
            Mode::Polling
        );
        let mut restricted = chat.clone();
        assert_eq!(restrict_poll(&mut restricted), Some(2131));
        let schema = &restricted["tools"][0]["function"]["parameters"];
        assert_eq!(schema["required"], json!(["session_id"]));
        assert!(schema["properties"].get("chars").is_none());
        for (args, accepted) in [
            (r#"{"session_id":2131}"#, true),
            (r#"{"session_id":2132,"chars":""}"#, false),
            (r#"{"session_id":2131,"chars":" "}"#, false),
            (r#"{"session_id":"2131"}"#, false),
            ("{}", false),
        ] {
            let acc = replay(chat.clone(), tool_sse("write_stdin", args))
                .await
                .unwrap();
            assert_eq!(acc.tool_calls.len(), usize::from(accepted));
            if accepted {
                assert_eq!(
                    arguments(&acc.tool_calls[0]).unwrap(),
                    json!({"session_id":2131,"chars":""})
                );
            }
        }
        chat["messages"].as_array_mut().unwrap().last_mut().unwrap()["content"] =
            json!("Process exited with code 0");
        assert_eq!(restrict_poll(&mut chat), None);
    }

    #[tokio::test]
    async fn retry_never_writes_to_stdin_even_for_a_new_call() {
        let mut req = request();
        req["tools"][0] =
            json!({"type":"function","name":"write_stdin","parameters":{"type":"object"}});
        let mut chat = to_upstream_request(&req);
        configure(&HeaderMap::new(), &req, &mut chat, "auto");
        assert!(chat["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains(POLL_HINT));
        for chars in [" ", "\u{19}", "\n", "yes"] {
            let args = json!({"session_id":2124,"chars":chars}).to_string();
            let acc = replay(chat.clone(), tool_sse("write_stdin", &args))
                .await
                .unwrap();
            assert!(acc.tool_calls.is_empty());
        }
    }

    #[tokio::test]
    async fn only_empty_stdin_may_repeat() {
        for chars in ["", "yes"] {
            let args = json!({"session_id":123,"chars":chars}).to_string();
            let mut chat = to_upstream_request(&request());
            chat["tools"][0]["function"] = json!({"name":"write_stdin"});
            chat["messages"].as_array_mut().unwrap().push(json!({"role":"assistant","tool_calls":[{"function":{"name":"write_stdin","arguments":args}}]}));
            let acc = replay(chat, tool_sse("write_stdin", &args)).await.unwrap();
            assert_eq!(acc.tool_calls.len(), usize::from(chars.is_empty()));
        }
    }

    #[tokio::test]
    async fn cancellation_drops_pending_retry() {
        let (sender, receiver) = tokio::sync::oneshot::channel::<()>();
        let retry: Retry = Box::pin(async move {
            let _ = receiver.await;
            None
        });
        let input =
            futures_util::stream::iter([Ok::<_, ()>(Bytes::from(raw("我会继续测试。", "stop")))]);
        let mut stream = ResponsesSseStream::new(input, "kimi".into(), Arc::default())
            .with_codex(Mode::Auto, Some(retry));
        while let std::task::Poll::Ready(v) = futures_util::poll!(stream.next()) {
            assert!(v.is_some())
        }
        drop(stream);
        assert!(sender.is_closed());
    }
}
