//! FP-28 · 内置离线手册 / 帮助索引（MG-26-02）。
//!
//! 纯 Rust 倒排索引：标题 > 别名 > 正文权重、中英混合分词、前缀联想、安全片段、
//! `manual://<slug>` 交叉引用悬空校验。断网可用，不访问外部文档站。
//!
//! # 上游锚点
//!
//! - `site/search-index.mjs:1-40`：上游按语言构建文档搜索索引，条目含标题 /
//!   小节标题 / 正文纯文本；本仓复刻其「标题 / 别名 / 正文」分级权重，分词改为
//!   纯 Rust（ASCII 词 + 单字 CJK）。
//! - `site/docs-index.mjs:1-12`：上游索引覆盖 `docs/` 多语言目录；本模块 `lang`
//!   字段保留同一语义。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::err::ObsError;

/// 单篇手册文档。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualDoc {
    /// kebab-case slug（唯一标识，`manual://<slug>` 引用）。
    pub slug: String,
    pub title: String,
    pub category: String,
    pub lang: String,
    pub body: String,
    pub aliases: Vec<String>,
    pub version: String,
}

const MAX_SLUG_LEN: usize = 64;

/// 校验 slug：`[a-z0-9]+(-[a-z0-9]+)*`，非空且 ≤64 字符。
pub fn validate_slug(slug: &str) -> Result<(), ObsError> {
    if slug.is_empty() || slug.len() > MAX_SLUG_LEN {
        return Err(ObsError::InvalidInput(format!(
            "slug 长度必须为 1..={MAX_SLUG_LEN}"
        )));
    }
    if slug.starts_with('-') {
        return Err(ObsError::InvalidInput("slug 不能以 '-' 开头".to_string()));
    }
    let mut prev_hyphen = false;
    for b in slug.bytes() {
        match b {
            b'a'..=b'z' | b'0'..=b'9' => prev_hyphen = false,
            b'-' => {
                if prev_hyphen {
                    return Err(ObsError::InvalidInput("slug 不允许连续 '-'".to_string()));
                }
                prev_hyphen = true;
            }
            _ => return Err(ObsError::InvalidInput(format!("slug 非法字符：{slug}"))),
        }
    }
    if slug.ends_with('-') {
        return Err(ObsError::InvalidInput("slug 不能以 '-' 结尾".to_string()));
    }
    Ok(())
}

fn is_cjk(ch: char) -> bool {
    let c = ch as u32;
    (0x4E00..=0x9FFF).contains(&c)
        || (0x3040..=0x30FF).contains(&c)
        || (0x3400..=0x4DBF).contains(&c)
}

/// 分词：ASCII 连续字母数字成词（小写），CJK 逐字成词。
pub fn tokenize(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = String::new();
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            buf.push(ch.to_ascii_lowercase());
        } else {
            if !buf.is_empty() {
                out.push(buf.clone());
                buf.clear();
            }
            if is_cjk(ch) {
                out.push(ch.to_string());
            }
        }
    }
    if !buf.is_empty() {
        out.push(buf);
    }
    out
}

const WEIGHT_TITLE: u8 = 3;
const WEIGHT_ALIAS: u8 = 2;
const WEIGHT_BODY: u8 = 1;

/// 一条搜索命中。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub slug: String,
    pub title: String,
    pub category: String,
    pub lang: String,
    pub score: u32,
    pub snippet: String,
}

/// 悬空交叉引用。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenLink {
    pub slug: String,
    pub reference: String,
}

/// 离线手册倒排索引。
#[derive(Clone, Debug, Default)]
pub struct ManualIndex {
    docs: Vec<ManualDoc>,
    /// token → (文档下标, 权重)。
    postings: BTreeMap<String, Vec<(usize, u8)>>,
}

impl ManualIndex {
    /// 构建索引；校验 slug 模式与唯一性。
    pub fn build(docs: Vec<ManualDoc>) -> Result<Self, ObsError> {
        let mut seen: BTreeMap<&str, ()> = BTreeMap::new();
        for doc in &docs {
            validate_slug(&doc.slug)?;
            if seen.insert(&doc.slug, ()).is_some() {
                return Err(ObsError::InvalidInput(format!(
                    "slug 重复：{}",
                    doc.slug
                )));
            }
        }
        let mut postings: BTreeMap<String, Vec<(usize, u8)>> = BTreeMap::new();
        for (idx, doc) in docs.iter().enumerate() {
            for token in tokenize(&doc.title) {
                postings
                    .entry(token)
                    .or_default()
                    .push((idx, WEIGHT_TITLE));
            }
            for alias in &doc.aliases {
                for token in tokenize(alias) {
                    postings
                        .entry(token)
                        .or_default()
                        .push((idx, WEIGHT_ALIAS));
                }
            }
            for token in tokenize(&doc.body) {
                postings
                    .entry(token)
                    .or_default()
                    .push((idx, WEIGHT_BODY));
            }
        }
        Ok(ManualIndex { docs, postings })
    }

    /// 全文检索：标题 > 别名 > 正文权重累加；按分数降序、slug 升序排列。
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        let query_tokens = tokenize(query);
        if query_tokens.is_empty() || self.docs.is_empty() {
            return Vec::new();
        }
        let mut scores: BTreeMap<usize, u32> = BTreeMap::new();
        for token in &query_tokens {
            if let Some(postings) = self.postings.get(token) {
                for (idx, weight) in postings {
                    *scores.entry(*idx).or_insert(0) += *weight as u32;
                }
            }
        }
        let mut hits: Vec<SearchHit> = scores
            .into_iter()
            .map(|(idx, score)| {
                let doc = &self.docs[idx];
                SearchHit {
                    slug: doc.slug.clone(),
                    title: doc.title.clone(),
                    category: doc.category.clone(),
                    lang: doc.lang.clone(),
                    score,
                    snippet: snippet_for(&doc.body, &query_tokens),
                }
            })
            .collect();
        hits.sort_by(|a, b| b.score.cmp(&a.score).then(a.slug.cmp(&b.slug)));
        hits.truncate(limit);
        hits
    }

    /// 前缀联想：匹配 slug / 标题 / 别名前缀，返回去重后的 slug 列表。
    pub fn suggest(&self, prefix: &str, limit: usize) -> Vec<String> {
        let prefix = prefix.to_ascii_lowercase();
        if prefix.is_empty() {
            return Vec::new();
        }
        let mut out: BTreeMap<String, ()> = BTreeMap::new();
        for doc in &self.docs {
            let mut candidates = vec![doc.slug.clone(), doc.title.clone()];
            candidates.extend(doc.aliases.iter().cloned());
            for candidate in candidates {
                if candidate.to_ascii_lowercase().starts_with(&prefix) {
                    out.insert(doc.slug.clone(), ());
                    break;
                }
            }
        }
        let mut slugs: Vec<String> = out.into_keys().collect();
        slugs.sort();
        slugs.truncate(limit);
        slugs
    }

    /// 校验所有文档正文里的 `manual://<slug>` 交叉引用，返回悬空条目。
    pub fn validate_manual_links(&self) -> Vec<BrokenLink> {
        let known: BTreeMap<&str, ()> = self
            .docs
            .iter()
            .map(|d| (d.slug.as_str(), ()))
            .collect();
        let mut broken = Vec::new();
        for doc in &self.docs {
            for reference in extract_manual_links(&doc.body) {
                if !known.contains_key(reference.as_str()) {
                    broken.push(BrokenLink {
                        slug: doc.slug.clone(),
                        reference,
                    });
                }
            }
        }
        broken
    }

    /// 文档总数。
    pub fn len(&self) -> usize {
        self.docs.len()
    }

    /// 是否为空索引。
    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }
}

/// 从正文提取全部 `manual://<slug>` 引用（slug 字符集 `[a-z0-9-]`）。
pub fn extract_manual_links(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = body.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"manual://") {
            let start = i + b"manual://".len();
            let mut end = start;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'-')
            {
                end += 1;
            }
            if end > start {
                out.push(String::from_utf8_lossy(&bytes[start..end]).into_owned());
            }
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

fn sanitize_text(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// 取查询词首次出现位置附近的安全片段（≤160 字符）。
pub fn snippet_for(body: &str, query_tokens: &[String]) -> String {
    let clean = sanitize_text(body);
    if clean.is_empty() || query_tokens.is_empty() {
        return clean.chars().take(160).collect();
    }
    let lower = clean.to_ascii_lowercase();
    let mut position: Option<usize> = None;
    for token in query_tokens {
        if let Some(p) = lower.find(token.as_str()) {
            position = Some(match position {
                Some(prev) => prev.min(p),
                None => p,
            });
        }
    }
    let pos = match position {
        Some(p) => p,
        None => return clean.chars().take(160).collect(),
    };
    let start = pos.saturating_sub(60);
    let end = (pos + 100).min(clean.len());
    let slice = &clean[start..end.min(clean.len())];
    let snippet: String = slice.chars().take(160).collect();
    if start > 0 {
        format!("…{snippet}")
    } else {
        snippet
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_docs() -> Vec<ManualDoc> {
        vec![
            ManualDoc {
                slug: "getting-started".to_string(),
                title: "快速开始".to_string(),
                category: "guide".to_string(),
                lang: "zh".to_string(),
                body: "安装完成后，按照引导完成账号切换与供应商配置。".to_string(),
                aliases: vec!["入门".to_string(), "quick start".to_string()],
                version: "1.0".to_string(),
            },
            ManualDoc {
                slug: "provider-settings".to_string(),
                title: "供应商设置".to_string(),
                category: "reference".to_string(),
                lang: "zh".to_string(),
                body: "在供应商页面添加 API Key，支持多家服务商。详见 manual://getting-started".to_string(),
                aliases: vec!["provider config".to_string()],
                version: "1.0".to_string(),
            },
            ManualDoc {
                slug: "otel-export".to_string(),
                title: "OTLP 导出".to_string(),
                category: "reference".to_string(),
                lang: "en".to_string(),
                body: "OTLP/HTTP exports traces and metrics to a collector.".to_string(),
                aliases: Vec::new(),
                version: "1.1".to_string(),
            },
        ]
    }

    #[test]
    fn slug_validation_accepts_kebab_and_rejects_bad() {
        validate_slug("getting-started").unwrap();
        validate_slug("a1-b2-c3").unwrap();
        for bad in ["", "Getting-Started", "get_started", "a--b", "a-", "-a", "a_b"] {
            assert!(validate_slug(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn build_rejects_duplicate_slug() {
        let mut docs = sample_docs();
        docs[1].slug = "getting-started".to_string();
        assert!(ManualIndex::build(docs).is_err());
    }

    #[test]
    fn search_ranks_title_above_body() {
        let index = ManualIndex::build(sample_docs()).unwrap();
        let hits = index.search("供应商", 10);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].slug, "provider-settings");
        assert!(hits[0].score >= WEIGHT_TITLE as u32);
    }

    #[test]
    fn search_matches_alias_and_english_token() {
        let index = ManualIndex::build(sample_docs()).unwrap();
        let hits = index.search("quick", 10);
        assert!(hits.iter().any(|h| h.slug == "getting-started"));
        let hits = index.search("traces", 10);
        assert!(hits.iter().any(|h| h.slug == "otel-export"));
    }

    #[test]
    fn suggest_prefix_matches_title_alias_slug() {
        let index = ManualIndex::build(sample_docs()).unwrap();
        let got = index.suggest("prov", 10);
        assert!(got.contains(&"provider-settings".to_string()));
        let got = index.suggest("快速", 10);
        assert!(got.contains(&"getting-started".to_string()));
        assert!(index.suggest("", 10).is_empty());
    }

    #[test]
    fn snippet_is_bounded_and_sanitized() {
        let index = ManualIndex::build(sample_docs()).unwrap();
        let hits = index.search("供应商", 1);
        assert!(hits[0].snippet.len() <= 161);
        assert!(!hits[0].snippet.contains('\u{1b}'));
    }

    #[test]
    fn validate_links_detects_dangling_reference() {
        let mut docs = sample_docs();
        docs[1].body = "详见 manual://does-not-exist 与 manual://getting-started".to_string();
        let index = ManualIndex::build(docs).unwrap();
        let broken = index.validate_manual_links();
        assert_eq!(broken.len(), 1);
        assert_eq!(broken[0].slug, "provider-settings");
        assert_eq!(broken[0].reference, "does-not-exist");
    }

    #[test]
    fn valid_links_pass_validation() {
        let index = ManualIndex::build(sample_docs()).unwrap();
        assert!(index.validate_manual_links().is_empty());
    }

    #[test]
    fn extract_manual_links_handles_boundary() {
        let body = "见 manual://a-b-c，末尾 manual://z9。";
        let links = extract_manual_links(body);
        assert_eq!(links, vec!["a-b-c".to_string(), "z9".to_string()]);
    }
}
