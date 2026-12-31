//! 保序补丁器（P4 B1 / A2）：只替换 JSON / JSONC 顶层托管块的值，保留文件其余键顺序、空白与注释。
//!
//! 现有 `agent_wiring::render_json_file` 走「解析整文件 → 修改 → 重新序列化」，
//! `serde_json` 不保证键顺序，托管块之外的内容（含 JSONC 注释）也会被重排 / 丢弃。
//! 本模块用最小扫描器定位顶层键的值区间，只替换该区间；解析失败直接报错，
//! **绝不从空文档重写**。
//!
//! 范围：纯 JSON（[`patch_json_object_block`]）与带注释 JSONC
//! （[`patch_jsonc_object_block`]）。根级合并 / 数组托管块仍走既有逻辑。
//!
//! ## 保真边界
//!
//! - 块外：键顺序、空白、`//` 与 `/* */` 注释逐字保留；`> 2^53` 整数不经过
//!   `serde_json::Number`，因此不会丢精度（只替换托管块自己的区间）。
//! - 块内：托管块整体替换为 2 空格缩进的期望值，块内注释属于已知限制。
//! - 尾随逗号：JSONC 的 `"a": 1, }` 仍会被校验拒绝（与既有 `parse_json_text` 口径一致）。

use serde_json::Value;

/// 替换 `original` 顶层对象里 `block_key` 的值；键不存在时追加到最后一个成员之后。
///
/// - 输入非法 JSON / 顶层不是对象 → `Err`（调用方必须回滚，不得写空文档）；
/// - 补丁结果会再解析一次做自检，自检失败同样 `Err`。
pub fn patch_json_object_block(
    original: &str,
    block_key: &str,
    desired: &Value,
) -> Result<String, String> {
    patch_object_block(original, block_key, desired, |patched| {
        let parsed: Value = serde_json::from_str(patched)
            .map_err(|error| format!("补丁后 JSON 非法（未写入）: {error}"))?;
        if !parsed.is_object() {
            return Err("补丁后 JSON 顶层不是对象（未写入）".to_string());
        }
        Ok(())
    })
}

/// 替换 `original` 顶层对象里 `block_key` 的值（JSONC：扫描时跳过注释，注释原样保留）。
///
/// 校验器由调用方提供 —— JSONC 需要先剥注释再交给 `serde_json`，避免本模块
/// 复制一份注释剥离规则。
pub fn patch_jsonc_object_block(
    original: &str,
    block_key: &str,
    desired: &Value,
    validate: impl Fn(&str) -> Result<(), String>,
) -> Result<String, String> {
    patch_object_block(original, block_key, desired, validate)
}

fn patch_object_block(
    original: &str,
    block_key: &str,
    desired: &Value,
    validate: impl Fn(&str) -> Result<(), String>,
) -> Result<String, String> {
    if original.trim().is_empty() {
        let mut root = serde_json::Map::new();
        root.insert(block_key.to_string(), desired.clone());
        let rendered = serde_json::to_string_pretty(&Value::Object(root))
            .map_err(|error| format!("序列化托管块失败: {error}"))?;
        return Ok(format!("{rendered}\n"));
    }

    let pretty = serde_json::to_string_pretty(desired)
        .map_err(|error| format!("序列化托管块失败: {error}"))?;
    let key_json =
        serde_json::to_string(block_key).map_err(|error| format!("序列化托管键失败: {error}"))?;

    let (open, close) = top_level_object_bounds(original)?;
    let members = top_level_members(original, open, close)?;

    let patched = if let Some(member) = members.iter().find(|member| member.key == block_key) {
        format!(
            "{}{}{}",
            &original[..member.value_start],
            pretty,
            &original[member.value_end..]
        )
    } else if let Some(last) = members.last() {
        // 键不存在：追加到最后一个成员之后（逗号紧贴值，尾随注释仍在块外保留）。
        let indented = pretty.replace('\n', "\n  ");
        format!(
            "{},\n  {}: {}{}",
            &original[..last.value_end],
            key_json,
            indented,
            &original[last.value_end..]
        )
    } else {
        let indented = pretty.replace('\n', "\n  ");
        format!("{}\n  {}: {}\n{}", &original[..close], key_json, indented, &original[close..])
    };

    // 自检：补丁后的文本必须能被调用方的解析器接受。补丁器绝不把坏文件写出去。
    validate(&patched)?;
    Ok(patched)
}

struct MemberSpan {
    key: String,
    value_start: usize,
    value_end: usize,
}

/// 定位顶层对象的 `{` 与其匹配的 `}`（跳过注释）。
fn top_level_object_bounds(text: &str) -> Result<(usize, usize), String> {
    let bytes = text.as_bytes();
    let open = find_object_open(text)?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut i = open;
    while i < bytes.len() {
        let byte = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'/' => {
                if let Some(next) = skip_comment(bytes, i) {
                    i = next;
                    continue;
                }
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && byte == b'}' {
                    return Ok((open, i));
                }
            }
            _ => {}
        }
        i += 1;
    }
    Err("JSON 对象未闭合".to_string())
}

/// 首个非空白、非注释字符必须是 `{`。
fn find_object_open(text: &str) -> Result<usize, String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    skip_ws_comments(bytes, &mut i, bytes.len());
    match bytes.get(i) {
        Some(b'{') => Ok(i),
        Some(_) => Err("JSON 顶层不是对象（首个非注释字符不是 `{`）".to_string()),
        None => Err("不是 JSON 对象：缺少 `{`".to_string()),
    }
}

/// 顶层全部成员的值区间（跳过注释与空白）。
fn top_level_members(text: &str, open: usize, close: usize) -> Result<Vec<MemberSpan>, String> {
    let bytes = text.as_bytes();
    let mut members = Vec::new();
    let mut i = open + 1;
    while i < close {
        skip_ws_comments(bytes, &mut i, close);
        if i >= close {
            break;
        }
        if bytes[i] == b',' {
            i += 1;
            continue;
        }
        if bytes[i] != b'"' {
            return Err(format!("顶层键不是字符串（offset {i}）"));
        }
        let key_start = i;
        let key_end = scan_string(bytes, i)?;
        let key: String = serde_json::from_str(&text[key_start..key_end])
            .map_err(|error| format!("顶层键不是合法 JSON 字符串: {error}"))?;
        i = key_end;
        skip_ws_comments(bytes, &mut i, close);
        if i >= close || bytes[i] != b':' {
            return Err(format!("顶层键 `{key}` 后缺少 `:`"));
        }
        i += 1;
        skip_ws_comments(bytes, &mut i, close);
        let value_start = i;
        let value_end = scan_value(bytes, i, close)?;
        members.push(MemberSpan {
            key,
            value_start,
            value_end,
        });
        i = value_end;
    }
    Ok(members)
}

/// 跳过空白与注释。
fn skip_ws_comments(bytes: &[u8], i: &mut usize, end: usize) {
    loop {
        while *i < end && bytes[*i].is_ascii_whitespace() {
            *i += 1;
        }
        if *i < end && bytes[*i] == b'/' {
            if let Some(next) = skip_comment(bytes, *i) {
                *i = next.min(end);
                continue;
            }
        }
        break;
    }
}

/// `i` 指向 `/`；是注释则返回注释之后的下标，否则 `None`。
fn skip_comment(bytes: &[u8], i: usize) -> Option<usize> {
    match bytes.get(i + 1) {
        Some(b'/') => {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j] != b'\n' {
                j += 1;
            }
            Some(j)
        }
        Some(b'*') => {
            let mut j = i + 2;
            while j + 1 < bytes.len() && !(bytes[j] == b'*' && bytes[j + 1] == b'/') {
                j += 1;
            }
            Some((j + 2).min(bytes.len()))
        }
        _ => None,
    }
}

/// `start` 指向 `"`；返回闭合引号之后的下标。
fn scan_string(bytes: &[u8], start: usize) -> Result<usize, String> {
    let mut i = start + 1;
    let mut escaped = false;
    while i < bytes.len() {
        let byte = bytes[i];
        if escaped {
            escaped = false;
        } else if byte == b'\\' {
            escaped = true;
        } else if byte == b'"' {
            return Ok(i + 1);
        }
        i += 1;
    }
    Err("JSON 字符串未闭合".to_string())
}

/// 扫描一个 JSON 值，返回结束下标（不含尾随空白 / 注释 / 逗号）。
fn scan_value(bytes: &[u8], start: usize, close: usize) -> Result<usize, String> {
    if start >= close {
        return Err("JSON 值缺失".to_string());
    }
    match bytes[start] {
        b'"' => scan_string(bytes, start),
        b'{' | b'[' => scan_container(bytes, start, close),
        _ => scan_primitive(bytes, start, close),
    }
}

/// 容器值：按括号深度扫描，字符串与注释内部的括号不计数。
fn scan_container(bytes: &[u8], start: usize, close: usize) -> Result<usize, String> {
    let open = bytes[start];
    let close_byte = if open == b'{' { b'}' } else { b']' };
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut i = start;
    while i < close {
        let byte = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
        } else {
            match byte {
                b'"' => in_string = true,
                b'/' => {
                    if let Some(next) = skip_comment(bytes, i) {
                        i = next;
                        continue;
                    }
                }
                b if b == open => depth += 1,
                b if b == close_byte => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Ok(i + 1);
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    Err("JSON 值未闭合".to_string())
}

/// 原始值（数字 / true / false / null）：返回最后一个非空白、非注释字符之后的下标。
///
/// 值后面的注释不计入区间，因此保留在块外不被替换。
fn scan_primitive(bytes: &[u8], start: usize, close: usize) -> Result<usize, String> {
    let mut i = start;
    let mut last_token_end = start;
    while i < close {
        let byte = bytes[i];
        if byte == b',' || byte == b'}' {
            break;
        }
        if byte == b'/' {
            if let Some(next) = skip_comment(bytes, i) {
                i = next;
                continue;
            }
        }
        if !byte.is_ascii_whitespace() {
            last_token_end = i + 1;
        }
        i += 1;
    }
    Ok(last_token_end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// JSONC 校验（测试侧最小剥注释；字符串内部的注释标记不在本测试输入里）。
    fn validate_jsonc(patched: &str) -> Result<(), String> {
        let chars: Vec<char> = patched.chars().collect();
        let mut out = String::with_capacity(patched.len());
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            } else if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                i += 2;
                while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                    i += 1;
                }
                i = (i + 2).min(chars.len());
            } else {
                out.push(chars[i]);
                i += 1;
            }
        }
        serde_json::from_str::<Value>(&out)
            .map(|_| ())
            .map_err(|error| format!("补丁后 JSONC 非法（未写入）: {error}"))
    }

    #[test]
    fn replaces_only_the_target_block_and_keeps_key_order() {
        let original = r#"{
  "zeta": 1,
  "env": {
    "OLD": "1"
  },
  "alpha": 3
}
"#;
        let patched =
            patch_json_object_block(original, "env", &json!({"ANTHROPIC_BASE_URL": "http://x"}))
                .expect("patch");
        let value: Value = serde_json::from_str(&patched).expect("valid");
        assert_eq!(value["ANTHROPIC_BASE_URL"], Value::Null); // 顶层没有这个键
        assert_eq!(value["env"]["ANTHROPIC_BASE_URL"], "http://x");
        assert_eq!(value["zeta"], 1);
        assert_eq!(value["alpha"], 3);

        let zeta = patched.find("\"zeta\"").expect("zeta");
        let env = patched.find("\"env\"").expect("env");
        let alpha = patched.find("\"alpha\"").expect("alpha");
        assert!(zeta < env && env < alpha, "顶层键顺序必须保留：{patched}");
    }

    #[test]
    fn appends_missing_block_after_last_member() {
        let original = "{\n  \"a\": 1\n}\n";
        let patched =
            patch_json_object_block(original, "env", &json!({"K": "v"})).expect("patch");
        let value: Value = serde_json::from_str(&patched).expect("valid");
        assert_eq!(value["a"], 1);
        assert_eq!(value["env"]["K"], "v");
        assert!(patched.find("\"a\"").unwrap() < patched.find("\"env\"").unwrap());
    }

    #[test]
    fn invalid_json_is_rejected_and_never_rewritten_from_empty() {
        let error = patch_json_object_block("{ not json", "env", &json!({"K": "v"}))
            .expect_err("必须报错");
        assert!(!error.is_empty());
    }

    #[test]
    fn escaped_keys_and_strings_are_handled() {
        let original = r#"{"a\"b":{"x":"}"},"env":{"OLD":"\\"}}"#;
        let patched =
            patch_json_object_block(original, "env", &json!({"K": "v"})).expect("patch");
        let value: Value = serde_json::from_str(&patched).expect("valid");
        assert_eq!(value["a\"b"]["x"], "}");
        assert_eq!(value["env"]["K"], "v");
    }

    #[test]
    fn empty_input_builds_a_fresh_object() {
        let patched = patch_json_object_block("", "env", &json!({"K": "v"})).expect("patch");
        let value: Value = serde_json::from_str(&patched).expect("valid");
        assert_eq!(value["env"]["K"], "v");
    }

    /// `> 2^53` 整数不经过 Number 重新序列化，逐字保留。
    #[test]
    fn big_integers_are_preserved_verbatim() {
        let original = "{\n  \"big\": 9007199254740993,\n  \"env\": {\"OLD\": \"1\"}\n}\n";
        let patched =
            patch_json_object_block(original, "env", &json!({"K": "v"})).expect("patch");
        assert!(
            patched.contains("9007199254740993"),
            "大整数不得丢精度：{patched}"
        );
        // 语义层面解析后仍可读（Number 侧可能近似，但文本必须原样）。
        let value: Value = serde_json::from_str(&patched).expect("valid");
        assert_eq!(value["env"]["K"], "v");
    }

    /// JSONC：块外注释、键顺序与块后注释全部保留。
    #[test]
    fn jsonc_keeps_comments_outside_the_block() {
        let original = r#"// 顶部说明
{
  // 用户自有的键
  "zeta": 1,
  /* 托管块前面的块注释 */
  "provider": {
    // 块内旧值（会被整体替换）
    "OLD": "1"
  },
  "alpha": 3 // 行尾注释
}
"#;
        let patched = patch_jsonc_object_block(
            original,
            "provider",
            &json!({"buddy-switch": {"name": "buddy-switch"}}),
            validate_jsonc,
        )
        .expect("patch");

        assert!(patched.contains("// 顶部说明"), "顶部注释丢失：{patched}");
        assert!(patched.contains("// 用户自有的键"), "键前注释丢失：{patched}");
        assert!(patched.contains("/* 托管块前面的块注释 */"), "块注释丢失：{patched}");
        assert!(patched.contains("// 行尾注释"), "行尾注释丢失：{patched}");
        assert!(!patched.contains("\"OLD\""), "块内旧值必须被替换：{patched}");
        assert!(
            patched.find("\"zeta\"").unwrap() < patched.find("\"provider\"").unwrap()
                && patched.find("\"provider\"").unwrap() < patched.find("\"alpha\"").unwrap(),
            "键顺序必须保留：{patched}"
        );

        // 剥掉注释后必须是合法 JSON（与 agent_wiring 的 JSONC 预检同口径的简化版）。
        let stripped: String = patched
            .lines()
            .map(|line| match line.find("//") {
                Some(index) => &line[..index],
                None => line,
            })
            .collect::<Vec<_>>()
            .join("\n")
            .replace("/* 托管块前面的块注释 */", "");
        let value: Value = serde_json::from_str(&stripped).expect("剥注释后应合法");
        assert_eq!(value["provider"]["buddy-switch"]["name"], "buddy-switch");
    }

    /// JSONC：校验器拒绝时原样报错（不返回补丁文本）。
    #[test]
    fn jsonc_validator_failure_propagates() {
        let error = patch_jsonc_object_block("{\"a\": 1}", "env", &json!({"K": "v"}), |_| {
            Err("校验失败".to_string())
        })
        .expect_err("必须报错");
        assert_eq!(error, "校验失败");
    }

    /// JSONC：缺失键追加在最后一个成员之后，尾随注释仍在块外。
    #[test]
    fn jsonc_appends_after_last_member_before_trailing_comment() {
        let original = "{\n  \"a\": 1 // 尾注释\n}\n";
        let patched =
            patch_jsonc_object_block(original, "env", &json!({"K": "v"}), validate_jsonc)
                .expect("patch");
        assert!(patched.contains("// 尾注释"), "尾注释丢失：{patched}");
        let value: Value = serde_json::from_str(&patched.replace("// 尾注释", "")).expect("valid");
        assert_eq!(value["a"], 1);
        assert_eq!(value["env"]["K"], "v");
    }
}
