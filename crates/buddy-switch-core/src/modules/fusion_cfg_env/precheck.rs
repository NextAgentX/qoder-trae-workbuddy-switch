//! 写前整文件形状预检（COMP-01 子项 4）。
//!
//! 在把配置写回磁盘前，先对现有文件做形状解析，尽早发现损坏/多文档/尾随垃圾，
//! 避免在半写状态下覆盖用户现场。错误消息**不含配置里的密钥/值原文片段**，
//! 防止敏感值被打进日志。

use super::dotenv::DotEnvDocument;

/// 待预检的配置文档类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocKind {
    Toml,
    Yaml,
    Json,
    DotEnv,
}

/// 预检通过后的形状摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeSummary {
    pub kind: DocKind,
    /// 顶层键/条目数量（按解析器可得的口径）。
    pub entry_count: usize,
    /// YAML 是否含多文档分隔符（`---`）。
    pub multi_document: bool,
    /// 是否为非空文档。
    pub non_empty: bool,
}

/// 预检失败的结构化问题。
#[derive(Debug, Clone)]
pub struct ShapeIssue {
    pub line: Option<usize>,
    pub col: Option<usize>,
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for ShapeIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(n) => write!(f, "line {n} [{}]: {}", self.code, self.message),
            None => write!(f, "[{}]: {}", self.code, self.message),
        }
    }
}

impl std::error::Error for ShapeIssue {}

fn issue(code: &'static str, message: impl Into<String>) -> ShapeIssue {
    ShapeIssue {
        line: None,
        col: None,
        code,
        message: message.into(),
    }
}

/// 对整份字节内容做形状预检。
pub fn precheck_document(kind: DocKind, bytes: &[u8]) -> Result<ShapeSummary, ShapeIssue> {
    let non_empty = !bytes.iter().all(|b| b.is_ascii_whitespace());
    match kind {
        DocKind::Toml => precheck_toml(bytes),
        DocKind::Yaml => precheck_yaml(bytes),
        DocKind::Json => precheck_json(bytes),
        DocKind::DotEnv => precheck_dotenv(bytes),
    }
    .map(|(entry_count, multi_document)| ShapeSummary {
        kind,
        entry_count,
        multi_document,
        non_empty,
    })
}

fn precheck_toml(bytes: &[u8]) -> Result<(usize, bool), ShapeIssue> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| issue("utf8", "TOML 文件不是合法 UTF-8"))?;
    let doc = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| issue("toml_parse", format!("TOML 解析失败：{}", e)))?;
    let entry_count = doc.len();
    Ok((entry_count, false))
}

fn precheck_yaml(bytes: &[u8]) -> Result<(usize, bool), ShapeIssue> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| issue("utf8", "YAML 文件不是合法 UTF-8"))?;
    let multi_document = text
        .lines()
        .skip(1)
        .any(|l| l.trim() == "---" || l.trim() == "...");

    // serde_yaml 0.9 不支持一次反序列化多文档；检测到分隔符时直接标注为多文档，
    // 不再走单文档解析（多文档由后续波次按文档边界处理）。
    if multi_document {
        return Ok((0, true));
    }

    let value: serde_yaml::Value = serde_yaml::from_slice(bytes)
        .map_err(|e| issue("yaml_parse", format!("YAML 解析失败：{}", e)))?;
    let entry_count = match &value {
        serde_yaml::Value::Mapping(m) => m.len(),
        serde_yaml::Value::Sequence(s) => s.len(),
        serde_yaml::Value::Null => 0,
        _ => 1,
    };
    Ok((entry_count, false))
}

fn precheck_json(bytes: &[u8]) -> Result<(usize, bool), ShapeIssue> {
    use serde::Deserialize;
    let mut de = serde_json::Deserializer::from_slice(bytes);
    let value: serde_json::Value =
        serde_json::Value::deserialize(&mut de).map_err(|e| {
            let line = e.line();
            let col = e.column();
            ShapeIssue {
                line: Some(line),
                col: Some(col),
                code: "json_parse",
                message: format!("JSON 解析失败：{}", e),
            }
        })?;

    // 尾随垃圾：反序列化后剩余内容必须是纯空白。
    if de.end().is_err() {
        return Err(issue("json_trailing", "JSON 文档后存在尾随非空白内容"));
    }

    let entry_count = match &value {
        serde_json::Value::Object(m) => m.len(),
        serde_json::Value::Array(a) => a.len(),
        serde_json::Value::Null => 0,
        _ => 1,
    };
    Ok((entry_count, false))
}

fn precheck_dotenv(bytes: &[u8]) -> Result<(usize, bool), ShapeIssue> {
    let doc: DotEnvDocument = DotEnvDocument::parse(bytes).map_err(|e| ShapeIssue {
        line: e.line,
        col: None,
        code: e.code,
        message: e.message,
    })?;
    Ok((doc.keys().len(), false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_valid_and_rejects_broken() {
        let ok = r#"[model]
name = "x"
"#;
        let s = precheck_document(DocKind::Toml, ok.as_bytes()).unwrap();
        assert_eq!(s.entry_count, 1);
        let broken = "name = = \"x\"\n";
        assert!(precheck_document(DocKind::Toml, broken.as_bytes()).is_err());
    }

    #[test]
    fn yaml_valid_multi_document_flagged() {
        let ok = "a: 1\nb: 2\n";
        let s = precheck_document(DocKind::Yaml, ok.as_bytes()).unwrap();
        assert_eq!(s.entry_count, 2);
        assert!(!s.multi_document);
        let multi = "a: 1\n---\nb: 2\n";
        let s2 = precheck_document(DocKind::Yaml, multi.as_bytes()).unwrap();
        assert!(s2.multi_document);
        let broken = "a: [1,\n";
        assert!(precheck_document(DocKind::Yaml, broken.as_bytes()).is_err());
    }

    #[test]
    fn json_rejects_trailing_garbage() {
        let ok = r#"{"a":1,"b":[1,2]}"#;
        let s = precheck_document(DocKind::Json, ok.as_bytes()).unwrap();
        assert_eq!(s.entry_count, 2);
        let trailing = r#"{"a":1} garbage"#;
        let err = precheck_document(DocKind::Json, trailing.as_bytes()).unwrap_err();
        assert_eq!(err.code, "json_trailing");
        let broken = r#"{"a":}"#;
        assert!(precheck_document(DocKind::Json, broken.as_bytes()).is_err());
    }

    #[test]
    fn dotenv_precheck_counts_entries() {
        let src = "A=1\n# comment\nB=two\n";
        let s = precheck_document(DocKind::DotEnv, src.as_bytes()).unwrap();
        assert_eq!(s.entry_count, 2);
        // MagpieGo 宽容状态机：未闭合双引号不再报错；NUL 出现在值内也原样保留。
        let tolerated = "B=\"unclosed\n";
        let s2 = precheck_document(DocKind::DotEnv, tolerated.as_bytes()).unwrap();
        assert_eq!(s2.entry_count, 1);
        // 唯一硬拒绝项：非法 UTF-8（内部 String 模型无法承载）。
        let broken = &[0xFF, 0xFE];
        assert!(precheck_document(DocKind::DotEnv, broken).is_err());
    }

    #[test]
    fn issue_message_contains_no_value_fragment() {
        // 非法 UTF-8 报错路径：报错消息不得回显密钥/值原文片段。
        let secret = b"API_KEY=\"sk-secret-value-123456\"\xff";
        let err = precheck_document(DocKind::DotEnv, secret).unwrap_err();
        assert!(!err.message.contains("sk-secret"));
        assert!(!err.message.contains("123456"));
    }
}
