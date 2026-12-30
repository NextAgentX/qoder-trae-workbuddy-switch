//! 托管块拼接（COMP-01 子项 5）：块外字节逐字节保留。
//!
//! 直接在字节切片上操作，块外即使含非 UTF-8 字节（如 `0xFF`）也原样保留；
//! 正确处理 CRLF/LF 标记行；缺失结束标记、重复/嵌套开始标记直接报错，绝不乱截断。
//! 同一 body 重复拼接结果幂等，不会无限增长。

use std::fmt;

/// 块拼接错误。
#[derive(Debug, Clone)]
pub struct BlockError {
    pub code: &'static str,
    pub message: String,
}

impl fmt::Display for BlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}]: {}", self.code, self.message)
    }
}

impl std::error::Error for BlockError {}

#[derive(Debug, Clone, Copy)]
struct LineSpan {
    start: usize,
    end: usize,
    eol: Eol,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Eol {
    Lf,
    Crlf,
    None,
}

fn split_lines(bytes: &[u8]) -> Vec<LineSpan> {
    let mut lines = Vec::new();
    let mut i = 0;
    let mut line_start = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            let eol = if i > 0 && bytes[i - 1] == b'\r' {
                Eol::Crlf
            } else {
                Eol::Lf
            };
            lines.push(LineSpan {
                start: line_start,
                end: i + 1,
                eol,
            });
            line_start = i + 1;
        }
        i += 1;
    }
    if line_start < bytes.len() {
        lines.push(LineSpan {
            start: line_start,
            end: bytes.len(),
            eol: Eol::None,
        });
    }
    lines
}

fn line_text<'a>(bytes: &'a [u8], span: &LineSpan) -> &'a [u8] {
    let mut end = span.end;
    if matches!(span.eol, Eol::Lf | Eol::Crlf) {
        end -= 1;
        if span.eol == Eol::Crlf {
            end -= 1;
        }
    }
    &bytes[span.start..end]
}

fn trim_bytes(b: &[u8]) -> &[u8] {
    let mut s = 0;
    let mut e = b.len();
    while s < e && b[s].is_ascii_whitespace() {
        s += 1;
    }
    while e > s && b[e - 1].is_ascii_whitespace() {
        e -= 1;
    }
    &b[s..e]
}

/// 选择原文件主导行尾：出现过 CRLF 就用 CRLF，否则 LF。
fn dominant_eol(lines: &[LineSpan]) -> Eol {
    if lines.iter().any(|l| l.eol == Eol::Crlf) {
        Eol::Crlf
    } else {
        Eol::Lf
    }
}

/// 把托管块拼进原文档。
///
/// - 已存在 `begin_marker` … `end_marker` 块：替换两标记之间的内容为 `body`，
///   标记行本身保留。
/// - 不存在标记：在文档末尾规范换行后追加完整块。
/// - `body` 为空时替换为空块（保留标记行）。
pub fn splice_managed_block(
    original: &[u8],
    begin_marker: &str,
    end_marker: &str,
    body: &[u8],
) -> Result<Vec<u8>, BlockError> {
    let begin = begin_marker.as_bytes();
    let end = end_marker.as_bytes();
    let lines = split_lines(original);
    let eol = dominant_eol(&lines);

    let begin_idx = lines
        .iter()
        .position(|l| trim_bytes(line_text(original, l)) == begin);

    let Some(begin_idx) = begin_idx else {
        // 无标记：末尾追加。
        let mut out = Vec::with_capacity(original.len() + body.len() + begin.len() + end.len() + 8);
        out.extend_from_slice(original);
        if !out.is_empty() && !out.ends_with(b"\n") {
            out.push(b'\n');
        }
        append_block(&mut out, begin, end, body, eol);
        return Ok(out);
    };

    // 重复/嵌套开始标记：begin 之后再出现一次 begin 即报错。
    let duplicate_begin = lines.iter().skip(begin_idx + 1).any(|l| {
        trim_bytes(line_text(original, l)) == begin
    });
    if duplicate_begin {
        return Err(BlockError {
            code: "nested_begin",
            message: "检测到重复/嵌套的开始标记，拒绝拼接".to_string(),
        });
    }

    let end_idx = lines
        .iter()
        .skip(begin_idx + 1)
        .position(|l| trim_bytes(line_text(original, l)) == end);
    let Some(rel_end) = end_idx else {
        return Err(BlockError {
            code: "missing_end",
            message: "找到开始标记但缺少结束标记，拒绝截断".to_string(),
        });
    };
    let end_idx = begin_idx + 1 + rel_end;

    let begin_line = &lines[begin_idx];
    let end_line = &lines[end_idx];

    let mut out = Vec::with_capacity(original.len());
    // 前缀：原文档到开始标记行尾（含）。
    out.extend_from_slice(&original[..begin_line.end]);
    // 块体（保留 body 原有行结构，统一行尾）。
    append_body(&mut out, body, eol);
    // 后缀：结束标记行起。
    out.extend_from_slice(&original[end_line.start..]);
    Ok(out)
}

fn append_block(out: &mut Vec<u8>, begin: &[u8], end: &[u8], body: &[u8], eol: Eol) {
    let nl = match eol {
        Eol::Crlf => b"\r\n".as_slice(),
        _ => b"\n".as_slice(),
    };
    out.extend_from_slice(begin);
    out.extend_from_slice(nl);
    append_body(out, body, eol);
    out.extend_from_slice(end);
    out.extend_from_slice(nl);
}

fn append_body(out: &mut Vec<u8>, body: &[u8], eol: Eol) {
    if body.is_empty() {
        return;
    }
    // 去掉尾部换行，内部行结构原样保留；结尾统一补一个规范行尾。
    let trimmed = body
        .iter()
        .copied()
        .rev()
        .skip_while(|b| *b == b'\n' || *b == b'\r')
        .collect::<Vec<u8>>()
        .into_iter()
        .rev()
        .collect::<Vec<u8>>();
    if trimmed.is_empty() {
        return;
    }
    out.extend_from_slice(&trimmed);
    match eol {
        Eol::Crlf => out.extend_from_slice(b"\r\n"),
        Eol::None | Eol::Lf => out.extend_from_slice(b"\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEGIN: &str = "# >>> managed";
    const END: &str = "# <<< managed";

    #[test]
    fn append_when_no_marker_preserves_prefix_bytes() {
        let original = "header=1\n# note\n";
        let body = "a=1\nb=2\n";
        let out = splice_managed_block(original.as_bytes(), BEGIN, END, body.as_bytes()).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.starts_with("header=1\n# note\n"));
        assert!(text.contains(BEGIN));
        assert!(text.contains("a=1\nb=2\n"));
        assert!(text.contains(END));
    }

    #[test]
    fn replace_existing_block_keeps_outside_byte_exact() {
        let original = "prefix=0\n# >>> managed\nold=1\n# <<< managed\nsuffix=9\n";
        let body = "new=2\n";
        let out = splice_managed_block(original.as_bytes(), BEGIN, END, body.as_bytes()).unwrap();
        let text = String::from_utf8(out.clone()).unwrap();
        assert!(text.starts_with("prefix=0\n"));
        assert!(text.ends_with("suffix=9\n"));
        assert!(!text.contains("old=1"));
        assert!(text.contains("new=2"));
    }

    #[test]
    fn idempotent_re_splice_does_not_grow() {
        let original = "header=1\n";
        let body = "a=1\nb=2\n";
        let once = splice_managed_block(original.as_bytes(), BEGIN, END, body.as_bytes()).unwrap();
        let twice = splice_managed_block(&once, BEGIN, END, body.as_bytes()).unwrap();
        assert_eq!(once, twice);
    }

    #[test]
    fn missing_end_marker_errors_without_truncation() {
        let original = "prefix\n# >>> managed\nold=1\n";
        let err = splice_managed_block(original.as_bytes(), BEGIN, END, b"x=1\n").unwrap_err();
        assert_eq!(err.code, "missing_end");
    }

    #[test]
    fn duplicate_begin_errors() {
        let original = "# >>> managed\nx=1\n# >>> managed\ny=2\n# <<< managed\n";
        let err = splice_managed_block(original.as_bytes(), BEGIN, END, b"z=1\n").unwrap_err();
        assert_eq!(err.code, "nested_begin");
    }

    #[test]
    fn crlf_lines_preserved_outside_block() {
        let original = "a=1\r\nb=2\r\n# >>> managed\r\nold=1\r\n# <<< managed\r\nz=9\r\n";
        let body = "c=3\r\n";
        let out = splice_managed_block(original.as_bytes(), BEGIN, END, body.as_bytes()).unwrap();
        let text = String::from_utf8(out.clone()).unwrap();
        assert!(text.starts_with("a=1\r\nb=2\r\n"));
        assert!(text.ends_with("z=9\r\n"));
        assert!(text.contains("c=3\r\n"));
    }

    #[test]
    fn non_utf8_outside_block_preserved() {
        let mut original = Vec::new();
        original.extend_from_slice(b"\xFF\xFE outside\n");
        original.extend_from_slice(BEGIN.as_bytes());
        original.push(b'\n');
        original.extend_from_slice(b"old\n");
        original.extend_from_slice(END.as_bytes());
        original.push(b'\n');
        original.extend_from_slice(b"\x01\x02 tail\n");
        let out = splice_managed_block(&original, BEGIN, END, b"new\n").unwrap();
        assert_eq!(&out[..2], b"\xFF\xFE");
        assert!(out.windows(3).any(|w| w == b"\x01\x02 "));
    }
}
