//! 远端应答体分类与本地排除规则。
//!
//! 上游锚点：`internal/davsync/notbackup.go` `whatIs`（行 156-201）按字节判定
//! empty / cut / page / xml / format / json / other；`backupHead`（行 204-213）
//! 识别截断的备份头。本内核把同一套分类移植到 manifest 信封；排除谓词对应上游
//! 不同步 / 临时文件契约（`dav.go` 行 488-492 临时后缀 `.tmp`/`.part`）。

use serde::Deserialize;
use serde::Serialize;

/// 远端应答体分类（对齐上游 `ServerFile.What`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BodyKind {
    /// 0 字节：上次写入未完成。
    Empty,
    /// 备份头开头但被截断 / 损坏。
    Cut,
    /// HTML 网页 / 登录页 / 代理页。
    Page,
    /// XML 文档。
    Xml,
    /// 另一应用带 `format` 字段的 JSON。
    Format,
    /// 普通 JSON（非本内核信封）。
    Json,
    /// 其它二进制 / 未知类型。
    Other,
}

/// 分类结果：种类 + 大小 + 识别出的 format 字段（若有）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyClass {
    pub kind: BodyKind,
    pub size: usize,
    pub format: Option<String>,
}

/// 本内核信封头（与上游 `{"format":"magpie-backup"}` 同构）。
pub const MANIFEST_HEAD_PREFIX: &str = "{\"format\":\"fusion-cloud-sync-manifest\"";

fn normalize_head(b: &[u8], limit: usize) -> String {
    let take = b.len().min(limit);
    let mut out = String::with_capacity(take);
    for ch in b[..take].iter().map(|c| *c as char) {
        if ch != ' ' && ch != '\t' && ch != '\n' && ch != '\r' {
            out.push(ch);
        }
    }
    out
}

/// 字节开头是否像被截断的本内核信封（双向前缀匹配，对齐上游 `backupHead`）。
fn looks_like_truncated_head(data: &[u8]) -> bool {
    let head = normalize_head(data, 64);
    let want = MANIFEST_HEAD_PREFIX;
    if head.is_empty() {
        return false;
    }
    want.starts_with(&head) || head.starts_with(want)
}

/// 按字节分类应答体（不依赖网络 / 内容嗅探之外的副作用）。
pub fn classify_body(data: &[u8]) -> BodyClass {
    let size = data.len();
    let trim = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    if size == 0 {
        return BodyClass {
            kind: BodyKind::Empty,
            size,
            format: None,
        };
    }
    if looks_like_truncated_head(trim) {
        return BodyClass {
            kind: BodyKind::Cut,
            size,
            format: None,
        };
    }
    let head = trim
        .get(..trim.len().min(512))
        .map(|h| String::from_utf8_lossy(h).to_lowercase())
        .unwrap_or_default();

    if head.starts_with('<') && (head.contains("<html") || head.starts_with("<!doctype html")) {
        return BodyClass {
            kind: BodyKind::Page,
            size,
            format: None,
        };
    }
    if head.starts_with("<?xml") || head.starts_with('<') {
        return BodyClass {
            kind: BodyKind::Xml,
            size,
            format: None,
        };
    }
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(trim) {
        if let Some(fmt) = value.get("format").and_then(|v| v.as_str()) {
            return BodyClass {
                kind: BodyKind::Format,
                size,
                format: Some(fmt.to_string()),
            };
        }
        return BodyClass {
            kind: BodyKind::Json,
            size,
            format: None,
        };
    }
    BodyClass {
        kind: BodyKind::Other,
        size,
        format: None,
    }
}

/// 该对象键是否属于不同步 / 临时文件（内核本地约定，可被上层覆盖）。
///
/// 对齐上游临时后缀 `.tmp` / `.part`（dav.go 行 488-492）与锁文件名 `sync.lock`。
pub fn is_excluded(key: &str) -> bool {
    if key.ends_with(".tmp") || key.ends_with(".part") {
        return true;
    }
    match key.rsplit('/').next().unwrap_or(key) {
        "sync.lock" => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_empty() {
        let c = classify_body(b"");
        assert_eq!(c.kind, BodyKind::Empty);
        assert_eq!(c.size, 0);
    }

    #[test]
    fn classify_cut_truncated_head() {
        let partial = b"{\"format\":\"fusion-cloud-sync-manifest\",\"seq\":";
        let c = classify_body(partial);
        assert_eq!(c.kind, BodyKind::Cut);
    }

    #[test]
    fn classify_page_and_xml() {
        let page = b"<!doctype html><html><body>sign in</body></html>";
        assert_eq!(classify_body(page).kind, BodyKind::Page);
        let xml = b"<?xml version=\"1.0\"><ListBucket/>";
        assert_eq!(classify_body(xml).kind, BodyKind::Xml);
        let xml2 = "<root/>".as_bytes();
        assert_eq!(classify_body(xml2).kind, BodyKind::Xml);
    }

    #[test]
    fn classify_json_format_and_plain() {
        let fmt = b"{\"format\":\"some-other-app\",\"v\":1}";
        let c = classify_body(fmt);
        assert_eq!(c.kind, BodyKind::Format);
        assert_eq!(c.format, Some("some-other-app".to_string()));
        let plain = b"{\"hello\":1}";
        assert_eq!(classify_body(plain).kind, BodyKind::Json);
    }

    #[test]
    fn classify_other_binary() {
        let bin = [0x1f, 0x8b, 0x08, 0x00, 0x01, 0x02];
        assert_eq!(classify_body(&bin).kind, BodyKind::Other);
    }

    #[test]
    fn classify_bom_stripped() {
        let mut bom = Vec::new();
        bom.extend_from_slice(b"\xef\xbb\xbf");
        bom.extend_from_slice(b"{}");
        assert_eq!(classify_body(&bom).kind, BodyKind::Json);
    }

    #[test]
    fn exclusion_rules() {
        assert!(is_excluded("magpie/backup.tmp"));
        assert!(is_excluded("a/b.part"));
        assert!(is_excluded("sync.lock"));
        assert!(!is_excluded("magpie/magpie.magpie-backup"));
        assert!(!is_excluded("providers.json"));
    }

    #[test]
    fn classify_empty_object_json() {
        assert_eq!(classify_body(b"{}").kind, BodyKind::Json);
    }

    #[test]
    fn excluded_nested_lock_file() {
        assert!(is_excluded("dir/sync.lock"));
        assert!(!is_excluded("dir/sync.lock.bak"));
    }
}
