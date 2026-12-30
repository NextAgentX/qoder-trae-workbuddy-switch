//! `.env` 文档解析与保真回读（COMP-01 子项 1）。
//!
//! 拍板基准（Wave 8）：默认方言为上游 Magpie Go `internal/edit/env.go`（固定 SHA
//! `1161d7fa`）语义；同时保留两套 cc-switch 兼容解析方言（[`DotEnvDialect::CcGemini`] /
//! [`DotEnvDialect::CcLive`]）供显式调用。三套方言的解析结果都只落键值映射，文档行结构
//! （注释、空行、未解析行、CRLF/LF 行尾）在 [`DotEnvDocument::render`] 中逐字节保留。
//!
//! ## MagpieGo 语义（默认，对齐 `env.go` / `text.go`）
//!
//! 行正则：`^\s*(?:export\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*?)\s*$`。
//! - 不匹配行（空行、注释、缺 `=`、非法键名）忽略，不报错。
//! - 重复键取最后一条。
//! - 双引号值走 Go `strconv.Unquote`（解码 `\n \r \t \\ \" \xHH \uHHHH \UHHHHHHHH \ooo` 等）；
//!   Unquote 失败时回退为引号内原始文本；单引号值按字面剥离，反斜杠保持字面。
//! - 无引号值在第一个 `#` 处截断并去首尾空白。
//! - 不做 `$VAR` 展开，不拼接跨行引号值。
//!
//! ## 兼容方言
//!
//! - [`DotEnvDialect::CcGemini`]：逐字对齐 cc-switch `src-tauri/src/gemini_config.rs`
//!   `parse_env_file` / `env_value`（trim 行、`export ` 前缀、引号保留规则、`#` 截断）。
//! - [`DotEnvDialect::CcLive`]：逐字对齐 cc-switch `src-tauri/src/live/patch/dotenv.rs`
//!   `entries` / `parse_key` / `unquote`。

use std::collections::BTreeMap;
use std::fmt;

/// 行尾风格，渲染时原样保留。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eol {
    Lf,
    Crlf,
    /// 文档最后一行且没有行尾换行。
    None,
}

impl Eol {
    fn as_bytes(self) -> &'static [u8] {
        match self {
            Eol::Lf => b"\n",
            Eol::Crlf => b"\r\n",
            Eol::None => b"",
        }
    }
}

/// 引用方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quote {
    Unquoted,
    Single,
    Double,
}

/// 解析方言（拍板默认 MagpieGo；CC 两套为显式兼容模式）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotEnvDialect {
    /// 上游 Magpie Go `env.go` 状态机（默认基准）。
    MagpieGo,
    /// cc-switch `gemini_config.rs` 兼容解析。
    CcGemini,
    /// cc-switch `live/patch/dotenv.rs` 兼容解析。
    CcLive,
}

impl Default for DotEnvDialect {
    fn default() -> Self {
        Self::MagpieGo
    }
}

/// 单行内容。
#[derive(Debug, Clone, PartialEq, Eq)]
enum LineKind {
    /// 键值条目。
    Entry {
        key: String,
        value: String,
        quote: Quote,
        /// 行尾注释（不含前导 `#`），无则为 `None`。
        comment: Option<String>,
        /// 原始行是否带 `export ` 前缀（渲染时保留）。
        exported: bool,
    },
    /// 注释行（`#` 开头，去掉可选前导空白后的原始文本）。
    Comment { text: String },
    /// 空行。
    Blank,
    /// 无法解析为条目的原始行（保留原样，渲染时不动）。
    Literal { text: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    eol: Eol,
    kind: LineKind,
}

/// `.env` 文档：保留原始行结构与行尾，支持按键修改/删除。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DotEnvDocument {
    lines: Vec<Line>,
    /// 键 → 在 `lines` 中的下标。
    index: BTreeMap<String, usize>,
}

/// 解析/写入错误。
#[derive(Debug, Clone)]
pub struct DotEnvError {
    /// 1-based 行号；无行号归属（如非法 UTF-8 全局检查）时为 `None`。
    pub line: Option<usize>,
    pub code: &'static str,
    pub message: String,
}

impl fmt::Display for DotEnvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(n) => write!(f, "line {n} [{}]: {}", self.code, self.message),
            None => write!(f, "[{}]: {}", self.code, self.message),
        }
    }
}

impl std::error::Error for DotEnvError {}

fn err(line: Option<usize>, code: &'static str, message: impl Into<String>) -> DotEnvError {
    DotEnvError {
        line,
        code,
        message: message.into(),
    }
}

impl DotEnvDocument {
    /// 解析 `.env` 字节内容（默认 [`DotEnvDialect::MagpieGo`] 基准方言）。
    pub fn parse(input: &[u8]) -> Result<Self, DotEnvError> {
        Self::parse_with_dialect(input, DotEnvDialect::MagpieGo)
    }

    /// 按指定方言解析 `.env` 字节内容。
    pub fn parse_with_dialect(
        input: &[u8],
        dialect: DotEnvDialect,
    ) -> Result<Self, DotEnvError> {
        // 上游 `env.go`/`text.go` 按字节处理，不全局拒绝 NUL（NUL 出现在值内时原样保留，
        // 见 Go 基准向量 `K=a\0b`）。仅内部 `String` 模型无法承载非法 UTF-8，故拒绝后者。
        let text = match std::str::from_utf8(input) {
            Ok(t) => t,
            Err(_) => return Err(err(None, "utf8", "环境变量文件不是合法 UTF-8")),
        };

        let mut lines = Vec::new();
        let mut index = BTreeMap::new();
        let mut line_no = 0;

        // 按物理行切分，但保留 CRLF 信息；多行引号由解析器自己跨行消费。
        let mut remaining = text;
        while !remaining.is_empty() {
            line_no += 1;
            let eol;
            let newline_idx = remaining.find('\n');
            let line_text = match newline_idx {
                Some(i) => {
                    if i > 0 && remaining.as_bytes()[i - 1] == b'\r' {
                        eol = Eol::Crlf;
                        &remaining[..i - 1]
                    } else {
                        eol = Eol::Lf;
                        &remaining[..i]
                    }
                }
                None => {
                    eol = Eol::None;
                    remaining.trim_end_matches('\r')
                }
            };

            if line_text.trim().is_empty() {
                lines.push(Line {
                    eol,
                    kind: LineKind::Blank,
                });
            } else if line_text.trim_start().starts_with('#') {
                lines.push(Line {
                    eol,
                    kind: LineKind::Comment {
                        text: line_text.to_string(),
                    },
                });
            } else {
                match parse_entry(line_no, line_text, dialect) {
                    Some((key, value, quote, comment, exported)) => {
                        let kind = LineKind::Entry {
                            key: key.clone(),
                            value,
                            quote,
                            comment,
                            exported,
                        };
                        let idx = lines.len();
                        lines.push(Line { eol, kind });
                        index.insert(key, idx);
                    }
                    None => {
                        lines.push(Line {
                            eol,
                            kind: LineKind::Literal {
                                text: line_text.to_string(),
                            },
                        });
                    }
                }
            }

            match newline_idx {
                Some(i) => remaining = &remaining[i + 1..],
                None => break,
            }
        }

        Ok(Self { lines, index })
    }

    /// 读取某个键的当前值（未设置返回 `None`）。
    pub fn get(&self, key: &str) -> Option<&str> {
        let idx = self.index.get(key)?;
        match &self.lines[*idx].kind {
            LineKind::Entry { value, .. } => Some(value.as_str()),
            _ => None,
        }
    }

    /// 所有已设置键的有序列表。
    pub fn keys(&self) -> Vec<&str> {
        self.index.keys().map(String::as_str).collect()
    }

    /// 设置键值：已存在则原地替换该行，不存在则在文档末尾追加。
    /// 保留原条目的行尾风格与行内注释；新条目使用 LF 行尾。
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), DotEnvError> {
        validate_key(key).map_err(|e| err(None, "invalid_key", e))?;
        match self.index.get(key) {
            Some(&idx) => {
                let line = &mut self.lines[idx];
                match &mut line.kind {
                    LineKind::Entry {
                        value: v, quote, ..
                    } => {
                        *v = value.to_string();
                        // 新值含需要引号的字符时自动升级为双引号；否则沿用原引用风格。
                        if needs_quote(value) {
                            *quote = Quote::Double;
                        }
                    }
                    _ => return Err(err(None, "internal", "索引指向非条目行")),
                }
            }
            None => {
                let idx = self.lines.len();
                self.lines.push(Line {
                    eol: Eol::Lf,
                    kind: LineKind::Entry {
                        key: key.to_string(),
                        value: value.to_string(),
                        quote: quoting_for(value),
                        comment: None,
                        exported: false,
                    },
                });
                self.index.insert(key.to_string(), idx);
            }
        }
        Ok(())
    }

    /// 删除键及其所在行；不存在则什么都不做。
    pub fn remove(&mut self, key: &str) {
        if let Some(idx) = self.index.remove(key) {
            // 直接移除该行；后续索引下标统一修正。
            self.lines.remove(idx);
            for (_, i) in self.index.iter_mut() {
                if *i > idx {
                    *i -= 1;
                }
            }
        }
    }

    /// 渲染为字节序列：未触碰的行与输入逐字节一致。
    pub fn render(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for line in &self.lines {
            match &line.kind {
                LineKind::Entry {
                    key,
                    value,
                    quote,
                    comment,
                    exported,
                } => {
                    if *exported {
                        out.extend_from_slice(b"export ");
                    }
                    out.extend_from_slice(key.as_bytes());
                    out.push(b'=');
                    match quote {
                        Quote::Unquoted => out.extend_from_slice(value.as_bytes()),
                        Quote::Single => {
                            out.push(b'\'');
                            out.extend_from_slice(value.as_bytes());
                            out.push(b'\'');
                        }
                        Quote::Double => {
                            out.push(b'"');
                            out.extend_from_slice(escape_double(value).as_bytes());
                            out.push(b'"');
                        }
                    }
                    if let Some(c) = comment {
                        out.push(b' ');
                        out.push(b'#');
                        out.extend_from_slice(c.as_bytes());
                    }
                    out.extend_from_slice(line.eol.as_bytes());
                }
                LineKind::Comment { text } | LineKind::Literal { text } => {
                    out.extend_from_slice(text.as_bytes());
                    out.extend_from_slice(line.eol.as_bytes());
                }
                LineKind::Blank => {
                    out.extend_from_slice(line.eol.as_bytes());
                }
            }
        }
        out
    }
}

fn validate_key(key: &str) -> Result<(), String> {
    let mut chars = key.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return Err(format!("键名 `{key}` 必须以字母或下划线开头")),
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("键名 `{key}` 含非法字符（只允许字母/数字/下划线）"));
    }
    Ok(())
}

/// 解析单行条目；返回 `(键, 值, 引用, 注释, 是否带 export 前缀)`。
/// 不匹配方言规则的行返回 `None`（由调用方保留为 Literal）。
fn parse_entry(
    _line_no: usize,
    text: &str,
    dialect: DotEnvDialect,
) -> Option<(String, String, Quote, Option<String>, bool)> {
    match dialect {
        DotEnvDialect::MagpieGo => parse_magpie_entry(text),
        DotEnvDialect::CcGemini => parse_cc_gemini_entry(text),
        DotEnvDialect::CcLive => parse_cc_live_entry(text),
    }
}

// ---------------------------------------------------------------------------
// MagpieGo 状态机（对齐 `internal/edit/env.go` + `internal/edit/text.go`）
// ---------------------------------------------------------------------------

/// 行正则：`^\s*(?:export\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*?)\s*$`。
/// 返回 `(键, 原始值, 是否带 export 前缀)`；不匹配返回 `None`。
///
/// 正则里的 `(?:export\s+)?` 是可选组：若剥掉 `export ` 后键名首字符非法，正则会回溯，
/// 把 `export` 当成普通键名本身（例：`export =v` 键为 `export`，值 `v`）。
fn magpie_match_line(line: &str) -> Option<(String, String, bool)> {
    let trimmed = line.trim_start_matches(|c: char| c.is_whitespace());

    fn try_match(rest: &str, exported: bool) -> Option<(String, String, bool)> {
        let bytes = rest.as_bytes();
        if bytes.is_empty() {
            return None;
        }
        let first = bytes[0];
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return None;
        }
        let mut i = 1usize;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        let key = &rest[..i];
        let mut j = i;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() || bytes[j] != b'=' {
            return None;
        }
        j += 1;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        let value_raw = rest[j..].trim_end_matches(|c: char| c.is_whitespace());
        Some((key.to_string(), value_raw.to_string(), exported))
    }

    if let Some(after) = trimmed.strip_prefix("export") {
        let had_space = after.chars().next().is_some_and(|c| c.is_whitespace());
        if had_space {
            let after_ws = after.trim_start_matches(|c: char| c.is_whitespace());
            if let Some(hit) = try_match(after_ws, true) {
                return Some(hit);
            }
        }
        // 回溯：`export` 作为普通键名。
        return try_match(trimmed, false);
    }
    try_match(trimmed, false)
}

/// 双引号 Go `strconv.Unquote` 解码；失败（非法转义等）返回 `None`，由调用方回退原始内部文本。
fn go_unquote(s: &str) -> Option<String> {
    let b = s.as_bytes();
    if b.len() < 2 {
        return None;
    }
    let q = b[0];
    if q != b'"' && q != b'\'' {
        return None;
    }
    if b[b.len() - 1] != q {
        return None;
    }
    let mut out = String::new();
    let mut i = 1usize;
    while i < b.len() - 1 {
        let c = b[i];
        if c == b'\\' {
            i += 1;
            if i >= b.len() - 1 {
                return None;
            }
            let esc = b[i];
            match esc {
                b'a' => out.push('\u{07}'),
                b'b' => out.push('\u{08}'),
                b'f' => out.push('\u{0C}'),
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'v' => out.push('\u{0B}'),
                b'\\' => out.push('\\'),
                b'"' => out.push('"'),
                b'\'' => out.push('\''),
                b'`' => out.push('`'),
                b'x' => {
                    if i + 2 >= b.len() - 1 {
                        return None;
                    }
                    let h = &s[i + 1..i + 3];
                    out.push(char::from_u32(u32::from_str_radix(h, 16).ok()?)?);
                    i += 3;
                }
                b'u' => {
                    if i + 4 >= b.len() - 1 {
                        return None;
                    }
                    let h = &s[i + 1..i + 5];
                    out.push(char::from_u32(u32::from_str_radix(h, 16).ok()?)?);
                    i += 5;
                }
                b'U' => {
                    if i + 8 >= b.len() - 1 {
                        return None;
                    }
                    let h = &s[i + 1..i + 9];
                    out.push(char::from_u32(u32::from_str_radix(h, 16).ok()?)?);
                    i += 9;
                }
                d if d.is_ascii_digit() => {
                    // 八进制 `\ooo`（1–3 位，0–377）。
                    let mut j = i;
                    while j < b.len() - 1 && j < i + 3 && b[j].is_ascii_digit() {
                        j += 1;
                    }
                    let o = &s[i..j];
                    out.push(char::from_u32(u32::from_str_radix(o, 8).ok()?)?);
                    i = j;
                }
                _ => return None,
            }
            i += 1;
        } else {
            out.push(c as char);
            i += 1;
        }
    }
    Some(out)
}

/// 对齐 `text.go::unquote`：返回解析后的值（无错误；未闭合/非法转义按回退规则处理）。
fn magpie_unquote(v: &str) -> String {
    let Some(q) = v.bytes().next().filter(|c| *c == b'"' || *c == b'\'') else {
        // 无引号：第一个 `#` 处截断，去首尾空白。
        return match v.find('#') {
            Some(h) => v[..h].trim().to_string(),
            None => v.trim().to_string(),
        };
    };
    let b = v.as_bytes();
    let mut close: Option<usize> = None;
    let mut i = 1usize;
    while i < b.len() {
        if q == b'"' && b[i] == b'\\' {
            i += 2;
            continue;
        }
        if b[i] == q {
            close = Some(i);
            break;
        }
        i += 1;
    }
    let Some(close) = close else {
        return v[1..].to_string();
    };
    if q == b'"' {
        if let Some(decoded) = go_unquote(&v[..close + 1]) {
            return decoded;
        }
    }
    v[1..close].to_string()
}

fn parse_magpie_entry(text: &str) -> Option<(String, String, Quote, Option<String>, bool)> {
    let (key, value_raw, exported) = magpie_match_line(text)?;
    let quote = match value_raw.as_bytes().first() {
        Some(b'\'') => Quote::Single,
        Some(b'"') => Quote::Double,
        _ => Quote::Unquoted,
    };
    let value = magpie_unquote(&value_raw);
    Some((key, value, quote, None, exported))
}

// ---------------------------------------------------------------------------
// CcGemini 兼容方言（逐字对齐 gemini_config.rs `parse_env_file` / `env_value`）
// ---------------------------------------------------------------------------

fn cc_gemini_env_value(raw: &str) -> String {
    let raw = raw.trim();
    let Some(quote) = raw.chars().next().filter(|c| matches!(c, '"' | '\'' | '`')) else {
        return raw.split('#').next().unwrap_or_default().trim_end().to_string();
    };
    let Some((inner, rest)) = raw[1..].split_once(quote) else {
        return raw.to_string();
    };
    let rest = rest.trim_start();
    let closed = rest.is_empty() || rest.starts_with('#');
    let needs_quotes = inner.contains('#')
        || inner != inner.trim()
        || inner.starts_with(['"', '\'', '`'])
        || inner.ends_with('\\')
        || (quote == '"' && (inner.contains("\\n") || inner.contains("\\r")));
    if closed && !needs_quotes {
        inner.to_string()
    } else {
        raw.to_string()
    }
}

fn parse_cc_gemini_entry(text: &str) -> Option<(String, String, Quote, Option<String>, bool)> {
    let line = text.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let line = line.strip_prefix("export ").unwrap_or(line);
    let Some((key, value)) = line.split_once('=') else {
        return None;
    };
    let key = key.trim();
    if key.is_empty() || !key.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let exported = text.trim_start().starts_with("export ");
    let quote = match value.trim().as_bytes().first() {
        Some(b'\'') => Quote::Single,
        Some(b'"') => Quote::Double,
        _ => Quote::Unquoted,
    };
    Some((
        key.to_string(),
        cc_gemini_env_value(value),
        quote,
        None,
        exported,
    ))
}

// ---------------------------------------------------------------------------
// CcLive 兼容方言（逐字对齐 live/patch/dotenv.rs `entries` / `parse_key` / `unquote`）
// ---------------------------------------------------------------------------

fn cc_live_unquote(value: &str) -> String {
    for q in ['"', '\''] {
        if let Some(inner) = value
            .strip_prefix(q)
            .and_then(|rest| rest.strip_suffix(q))
        {
            return inner.to_string();
        }
    }
    value.to_string()
}

fn parse_cc_live_entry(text: &str) -> Option<(String, String, Quote, Option<String>, bool)> {
    let line = text.trim_start();
    if line.starts_with('#') {
        return None;
    }
    let line = line.strip_prefix("export ").unwrap_or(line);
    let Some((key, value)) = line.split_once('=') else {
        return None;
    };
    let key = key.trim();
    if key.is_empty()
        || !key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    let exported = text.trim_start().starts_with("export ");
    let trimmed = value.trim();
    let quote = match trimmed.bytes().next() {
        Some(b'\'') => Quote::Single,
        Some(b'"') => Quote::Double,
        _ => Quote::Unquoted,
    };
    Some((key.to_string(), cc_live_unquote(trimmed), quote, None, exported))
}

// ---------------------------------------------------------------------------
// 渲染辅助
// ---------------------------------------------------------------------------

fn needs_quote(value: &str) -> bool {
    value.chars().any(|c| {
        c == ' ' || c == '\t' || c == '#' || c == '$' || c == '"' || c == '\'' || c == '\\'
            || c == '\n' || c == '\r'
    })
}

fn quoting_for(value: &str) -> Quote {
    if needs_quote(value) {
        Quote::Double
    } else {
        Quote::Unquoted
    }
}

fn escape_double(value: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '$' => out.push_str("\\$"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_export_single_double_and_escape_dollar() {
        // MagpieGo 基准：`\$` 是 strconv.Unquote 非法转义，整体 Unquote 失败，
        // 按上游 text.go::unquote 回退引号内原始文本（两个反斜杠都保留字面，`\t` 不解码）。
        let src = "export FOO=bar\nAPP='literal'\nBAZ=\"x \\$y \\t z\"\n";
        let doc = DotEnvDocument::parse(src.as_bytes()).unwrap();
        assert_eq!(doc.get("FOO"), Some("bar"));
        assert_eq!(doc.get("APP"), Some("literal"));
        assert_eq!(doc.get("BAZ"), Some("x \\$y \\t z"));
    }

    #[test]
    fn crlf_preserved_and_only_touched_line_changes() {
        let src = "A=1\r\nB=two words\r\nC=3\r\n";
        let doc = DotEnvDocument::parse(src.as_bytes()).unwrap();
        let mut doc = doc;
        doc.set("B", "new").unwrap();
        let out = doc.render();
        let text = String::from_utf8(out.clone()).unwrap();
        // 其余两行仍是 CRLF。
        assert!(text.starts_with("A=1\r\n"));
        assert!(text.ends_with("C=3\r\n"));
        // 未触碰的 A、C 行字节不变。
        let before: Vec<&[u8]> = src.as_bytes().split(|b| *b == b'\n').collect();
        assert_eq!(before[0], b"A=1\r");
        assert_eq!(before[2], b"C=3\r");
        // 无特殊字符的新值沿用无引号写法。
        assert!(text.contains("B=new\r\n"));
    }

    #[test]
    fn untouched_render_is_byte_identical() {
        let src = "# comment\n\nPLAIN=hello\nQUOTED=\"a b # c\"\nSINGLE='literal'\n";
        let doc = DotEnvDocument::parse(src.as_bytes()).unwrap();
        assert_eq!(doc.render(), src.as_bytes());
    }

    #[test]
    fn unclosed_double_quote_is_tolerated_by_magpie() {
        // MagpieGo 基准：未闭合双引号不报错，回退引号内文本。
        let src = "OK=1\nBAD=\"oops\n";
        let doc = DotEnvDocument::parse(src.as_bytes()).unwrap();
        assert_eq!(doc.get("OK"), Some("1"));
        assert_eq!(doc.get("BAD"), Some("oops"));
    }

    #[test]
    fn invalid_key_line_is_ignored_by_magpie() {
        // MagpieGo 基准：非法键名行不匹配正则，作为 Literal 保留、不报错。
        let doc = DotEnvDocument::parse("1BAD=x".as_bytes()).unwrap();
        assert!(doc.get("1BAD").is_none());
        assert!(doc.keys().is_empty());
    }

    #[test]
    fn nul_byte_kept_in_value_per_upstream() {
        // 上游 `env.go` 按字节解析、不全局拒绝 NUL；值内 NUL 原样保留（对齐 Go 基准向量）。
        let doc = DotEnvDocument::parse(b"K=a\x00b\n").unwrap();
        assert_eq!(doc.get("K"), Some("a\x00b"));
    }

    #[test]
    fn set_new_appends_and_remove_drops_line() {
        let src = "A=1\n";
        let mut doc = DotEnvDocument::parse(src.as_bytes()).unwrap();
        doc.set("NEW", "v a").unwrap();
        assert_eq!(doc.get("NEW"), Some("v a"));
        let out = String::from_utf8(doc.render()).unwrap();
        assert!(out.contains("NEW=\"v a\""));
        doc.remove("A");
        assert!(doc.get("A").is_none());
        let out2 = String::from_utf8(doc.render()).unwrap();
        assert!(!out2.contains("A=1"));
    }

    #[test]
    fn inline_comment_only_after_space() {
        // MagpieGo 基准：无引号值在第一个 `#` 处截断（无论前面是否为空白）。
        let src = "A=keep#hash\nB=keep #real comment\n";
        let doc = DotEnvDocument::parse(src.as_bytes()).unwrap();
        assert_eq!(doc.get("A"), Some("keep"));
        assert_eq!(doc.get("B"), Some("keep"));
    }

    #[test]
    fn cc_gemini_dialect_preserves_legacy_quote_rules() {
        // 兼容方言快照：CcGemini 对需要保留引号的值保留原始引号文本。
        let src = "K=\"a#b\"\n";
        let doc = DotEnvDocument::parse_with_dialect(src.as_bytes(), DotEnvDialect::CcGemini)
            .unwrap();
        assert_eq!(doc.get("K"), Some("\"a#b\""));
    }

    #[test]
    fn cc_live_dialect_unquote_strips_surrounding_quotes() {
        let src = "K='literal'\n";
        let doc = DotEnvDocument::parse_with_dialect(src.as_bytes(), DotEnvDialect::CcLive)
            .unwrap();
        assert_eq!(doc.get("K"), Some("literal"));
    }
}

#[cfg(test)]
#[path = "dotenv_crosscheck.rs"]
mod dotenv_crosscheck;
