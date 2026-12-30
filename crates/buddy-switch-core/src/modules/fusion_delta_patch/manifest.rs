//! 差分补丁清单（上游 `internal/update/delta/delta.go` 的 `Manifest` / `Patch`）。
//!
//! JSON 键名与上游严格一致：`version` / `patches` / `asset` / `from` / `file` /
//! `base` / `target` / `size` / `tree,omitempty`。`base` / `target` 为对应文件
//! （或 macOS app Tree）的 SHA-256 小写 hex。

use serde::{Deserialize, Serialize};

/// 清单在发布资产中的文件名（上游 `delta.ManifestName`）。
pub const MANIFEST_NAME: &str = "DELTAS.json";

/// 一个发布版本的差分补丁清单。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    /// 本清单所属发布版本（必须与 release 版本一致，上游 `m.Version != rel.Version` 拒绝）。
    #[serde(rename = "version")]
    pub version: String,
    /// 补丁条目列表。
    #[serde(rename = "patches")]
    pub patches: Vec<Patch>,
}

/// 单条差分补丁记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Patch {
    /// 目标资产名（如 `magpie-linux-amd64`）。
    #[serde(rename = "asset")]
    pub asset: String,
    /// 来源版本字符串（上游 `build/delta/main.go` 的 `-from` 参数，即上一 Stable 版本）。
    #[serde(rename = "from")]
    pub from: String,
    /// 补丁在发布资产中的文件名。
    #[serde(rename = "file")]
    pub file: String,
    /// 源文件（或源 Tree）的 SHA-256 hex。
    #[serde(rename = "base")]
    pub base: String,
    /// 目标文件（或目标 Tree）的 SHA-256 hex。
    #[serde(rename = "target")]
    pub target: String,
    /// 补丁字节数。
    #[serde(rename = "size")]
    pub size: i64,
    /// 是否为 macOS app Tree 差分（上游 `tree,omitempty`）。
    #[serde(default, rename = "tree", skip_serializing_if = "is_false")]
    pub tree: bool,
}

fn is_false(v: &bool) -> bool {
    !v
}

/// 补丁文件名（上游 `delta.FileName`）：`{asset}.from-{from}.zst`。
pub fn file_name(asset: &str, from: &str) -> String {
    format!("{asset}.from-{from}.zst")
}

impl Manifest {
    /// 找到使 `asset` 由源哈希 `base_sha256_hex` 补丁而来的条目。
    ///
    /// 对齐上游 `Find`：`asset` 精确相等、`base` 忽略大小写比较、`file` 非空。
    pub fn find(&self, asset: &str, base_sha256_hex: &str) -> Option<&Patch> {
        self.patches.iter().find(|p| {
            p.asset == asset && p.base.eq_ignore_ascii_case(base_sha256_hex) && !p.file.is_empty()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_name_matches_upstream_shape() {
        assert_eq!(
            file_name("magpie-linux-amd64", "1.0"),
            "magpie-linux-amd64.from-1.0.zst"
        );
    }

    #[test]
    fn manifest_serde_round_trip() {
        let json = r#"{
            "version": "2.0",
            "patches": [
                {
                    "asset": "magpie-linux-amd64",
                    "from": "1.0",
                    "file": "magpie-linux-amd64.from-1.0.zst",
                    "base": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                    "target": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                    "size": 548,
                    "tree": false
                }
            ]
        }"#;
        let m: Manifest = serde_json::from_str(json).unwrap();
        assert_eq!(m.version, "2.0");
        assert_eq!(m.patches.len(), 1);
        let back = serde_json::to_string(&m).unwrap();
        let m2: Manifest = serde_json::from_str(&back).unwrap();
        assert_eq!(m, m2);
    }

    #[test]
    fn find_is_case_insensitive_on_base_and_skips_empty_file() {
        let m = Manifest {
            version: "2.0".into(),
            patches: vec![
                Patch {
                    asset: "app.bin".into(),
                    from: "1.0".into(),
                    file: "app.bin.from-1.0.zst".into(),
                    base: "ABCD1234".into(),
                    target: "ffff".into(),
                    size: 10,
                    tree: false,
                },
                Patch {
                    asset: "app.bin".into(),
                    from: "1.0".into(),
                    file: String::new(),
                    base: "abcd1234".into(),
                    target: "eeee".into(),
                    size: 0,
                    tree: false,
                },
            ],
        };
        let hit = m.find("app.bin", "abcd1234").unwrap();
        assert_eq!(hit.target, "ffff");
        assert!(m.find("other.bin", "abcd1234").is_none());
    }

    #[test]
    fn tree_field_omitted_when_false_in_serialization() {
        let p = Patch {
            asset: "a".into(),
            from: "1".into(),
            file: "a.from-1.zst".into(),
            base: "x".into(),
            target: "y".into(),
            size: 1,
            tree: false,
        };
        let v = serde_json::to_value(&p).unwrap();
        assert!(v.get("tree").is_none());
    }
}
