//! Content-Encoding coding 识别、别名归一与编码链解析。
//!
//! 对齐上游固定 SHA `c4c6674d53fcbe511d9880bd089f2ee062ab169a`
//! `src-tauri/src/proxy/content_encoding.rs` 的 `split_codings` / `is_single_supported` /
//! `is_supported_content_encoding`。
//!
//! 上游事实（逐字核实）：
//! - 可解压单 coding 集合为 `"gzip" | "x-gzip" | "deflate" | "br" | "zstd" | "zst"`
//!   （`x-gzip` 与 `zst` 是别名，前序 Wave 1 模块漏过这两个）。
//! - 编码链以逗号分隔，`identity` 与空项剔除；HTTP 允许堆叠编码（如 `gzip, zstd`），
//!   codings 按应用顺序列出，解压须反向（最后应用的先解）。
//! - 链中只要有一个不支持，整体放弃解压、保头透传（返回 `Ok(None)`），避免半解码脏数据。

/// 单 coding 是否可被解压（别名归一后比较，忽略大小写与首尾空白）。
///
/// 对齐上游 `is_single_supported`（第 23–28 行），别名 `x-gzip`、`zst` 一并识别。
pub fn is_supported_coding(coding: &str) -> bool {
    canonical_coding(coding).is_some()
}

/// 把 `Content-Encoding` 头值拆成有序 coding 列表（剔除 `identity` 与空项），逐项小写归一。
///
/// 对齐上游 `split_codings`（第 14–20 行）：逗号分隔、逐项 trim、过滤空串与 `identity`。
/// 重复的 `content-encoding` 头在 HTTP 语义上等同逗号拼接，应由调用方先按 `, ` 合并。
pub fn split_codings(content_encoding: &str) -> Vec<String> {
    content_encoding
        .split(',')
        .map(str::trim)
        .filter(|c| !c.is_empty() && !c.eq_ignore_ascii_case("identity"))
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// 该 `Content-Encoding`（含堆叠，如 `gzip, zstd`）是否全部可被解压。
///
/// 对齐上游 `is_supported_content_encoding`（第 174–177 行）：空链视为不可解压。
pub fn is_supported_content_encoding(content_encoding: &str) -> bool {
    let codings = split_codings(content_encoding);
    !codings.is_empty() && codings.iter().all(|c| is_supported_coding(c))
}

/// 归一到标准 coding 名；未知编码返回 `None`。
///
/// 标准名：`gzip`（`x-gzip` 归并）、`deflate`、`br`、`zstd`（`zst` 归并）。
pub fn canonical_coding(coding: &str) -> Option<&'static str> {
    match coding.trim().to_ascii_lowercase().as_str() {
        "gzip" | "x-gzip" => Some("gzip"),
        "deflate" => Some("deflate"),
        "br" => Some("br"),
        "zstd" | "zst" => Some("zstd"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_supported_alias_codings() {
        for coding in ["gzip", "x-gzip", "deflate", "br", "zstd", "zst"] {
            assert!(is_supported_coding(coding), "{coding} 应受支持");
        }
    }

    #[test]
    fn recognizes_case_insensitively() {
        for coding in ["GZIP", "X-Gzip", "Deflate", "BR", "ZSTD", "ZST"] {
            assert!(is_supported_coding(coding), "{coding} 应大小写不敏感识别");
        }
    }

    #[test]
    fn rejects_unknown_codings() {
        for coding in ["snappy", "compress", "lz4", "", "bzip2"] {
            assert!(!is_supported_coding(coding), "{coding} 不应受支持");
        }
    }

    #[test]
    fn splits_chain_trimming_whitespace_and_dropping_identity() {
        let chain = split_codings(" gzip , identity , ZSTD , ");
        assert_eq!(chain, vec!["gzip", "zstd"]);
    }

    #[test]
    fn supported_content_encoding_matches_decompressable() {
        for enc in [
            "gzip",
            "x-gzip",
            "deflate",
            "br",
            "zstd",
            "zst",
            "gzip, zstd",
            "gzip, br",
        ] {
            assert!(is_supported_content_encoding(enc), "{enc} 应受支持");
        }
        for enc in ["identity", "snappy", "compress", "", "gzip, snappy", "br, xz"] {
            assert!(!is_supported_content_encoding(enc), "{enc} 不应受支持");
        }
    }

    #[test]
    fn canonical_merges_aliases() {
        assert_eq!(canonical_coding("x-gzip"), Some("gzip"));
        assert_eq!(canonical_coding("zst"), Some("zstd"));
        assert_eq!(canonical_coding("  gzip "), Some("gzip"));
        assert_eq!(canonical_coding("snappy"), None);
    }

    #[test]
    fn empty_chain_is_not_supported() {
        assert!(!is_supported_content_encoding(""));
        assert!(!is_supported_content_encoding("identity"));
        assert!(split_codings("").is_empty());
    }
}
