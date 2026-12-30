//! 纯 Rust 中英混合分词与 BM25 词法检索。
//!
//! ## 上游锚点（Magpie 固定快照 `1161d7fa`，只读）
//!
//! - 分词规则 `Words`：ASCII 字母/数字小写成词；CJK（汉字/平假名/片假名/谚文）
//!   按单字 + 相邻双字成词；其余字符为分隔符。`internal/memory/search.go:452-487`。
//! - IDF 公式：`1 + ln((N+1)/(df+1))`，`internal/memory/search.go:276,342`。
//! - 上游词法打分是简化 TF-IDF；本移植按任务书实现标准 BM25（`k1=1.5, b=0.75`），
//!   IDF 沿用上游公式，除零全部有保护。
//!
//! 本模块不使用 `regex`（core 无直接 regex 依赖），全部字符扫描走标准库 `unicode`。

use std::collections::HashMap;
use std::collections::HashSet;

use super::model::MemoryRecord;

/// BM25 调节参数（任务书标准值；上游未直接给出 k1/b）。
pub const BM25_K1: f64 = 1.5;
pub const BM25_B: f64 = 0.75;

/// 判断字符是否属于 CJK（上游 `unicode.In(Han, Hiragana, Katakana, Hangul)`，`search.go:473`）。
fn is_cjk(r: char) -> bool {
    match r {
        '\u{4E00}'..='\u{9FFF}'   // CJK Unified Ideographs
        | '\u{3040}'..='\u{309F}' // Hiragana
        | '\u{30A0}'..='\u{30FF}' // Katakana
        | '\u{AC00}'..='\u{D7AF}' // Hangul Syllables
        => true,
        _ => false,
    }
}

/// 分词：ASCII 字母数字小写成词；CJK 单字 + 相邻双字（上游 `Words`，`search.go:452-487`）。
pub fn tokenize(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut word: Vec<char> = Vec::new();
    let mut cjk: Vec<char> = Vec::new();

    let flush_word = |word: &mut Vec<char>, out: &mut Vec<String>| {
        if !word.is_empty() {
            out.push(word.iter().collect());
            word.clear();
        }
    };
    let flush_cjk = |cjk: &mut Vec<char>, out: &mut Vec<String>| {
        for i in 0..cjk.len() {
            out.push(cjk[i].to_string());
            if i + 1 < cjk.len() {
                let pair: String = cjk[i..i + 2].iter().collect();
                out.push(pair);
            }
        }
        cjk.clear();
    };

    for r in s.chars() {
        if is_cjk(r) {
            flush_word(&mut word, &mut out);
            cjk.push(r);
        } else if r.is_alphanumeric() {
            flush_cjk(&mut cjk, &mut out);
            word.push(r.to_ascii_lowercase());
        } else {
            flush_word(&mut word, &mut out);
            flush_cjk(&mut cjk, &mut out);
        }
    }
    flush_word(&mut word, &mut out);
    flush_cjk(&mut cjk, &mut out);
    out
}

/// 单篇文档的词频与长度（按分词后词条计）。
#[derive(Debug, Clone)]
struct Doc {
    tf: HashMap<String, u32>,
    len: usize,
}

/// BM25 倒排索引（纯内存，确定性；线程外构建）。
#[derive(Debug, Clone)]
pub struct Bm25Index {
    docs: Vec<Doc>,
    /// 词条 → 文档数（df）。
    df: HashMap<String, u32>,
    avg_len: f64,
    n: usize,
}

impl Bm25Index {
    /// 从记录集构建索引。检索文本纳入 text / why / tags / kind（上游 `search.go:172-187`）。
    pub fn build(records: &[MemoryRecord]) -> Self {
        let mut docs: Vec<Doc> = Vec::with_capacity(records.len());
        let mut df: HashMap<String, u32> = HashMap::new();

        for m in records {
            let mut text = m.text.clone();
            if let Some(why) = &m.why {
                text.push(' ');
                text.push_str(why);
            }
            if let Some(tags) = &m.tags {
                for t in tags {
                    text.push(' ');
                    text.push_str(t);
                }
            }
            text.push(' ');
            text.push_str(&m.kind);

            let tokens = tokenize(&text);
            let mut tf: HashMap<String, u32> = HashMap::new();
            for w in &tokens {
                *tf.entry(w.clone()).or_insert(0) += 1;
            }
            let len = tokens.len();
            for w in tf.keys() {
                *df.entry(w.clone()).or_insert(0) += 1;
            }
            docs.push(Doc { tf, len });
        }

        let n = docs.len();
        let total: usize = docs.iter().map(|d| d.len).sum();
        let avg_len = if n == 0 { 0.0 } else { total as f64 / n as f64 };
        Self { docs, df, avg_len, n }
    }

    /// 上游 IDF：`1 + ln((N+1)/(df+1))`（`search.go:276`）；未出现词条 IDF 为 0。
    fn idf(&self, term: &str) -> f64 {
        match self.df.get(term) {
            Some(&df) => 1.0 + ((self.n as f64 + 1.0) / (df as f64 + 1.0)).ln(),
            None => 0.0,
        }
    }

    /// 计算第 `doc` 篇文档对查询词袋的 BM25 分。
    pub fn score_doc(&self, query: &[String], doc: usize) -> f64 {
        let Some(doc) = self.docs.get(doc) else { return 0.0 };
        if query.is_empty() || doc.tf.is_empty() {
            return 0.0;
        }
        let q_uniq: HashSet<&String> = query.iter().collect();
        let mut score = 0.0;
        let len_norm = if self.avg_len > 0.0 {
            1.0 - BM25_B + BM25_B * (doc.len as f64 / self.avg_len)
        } else {
            1.0
        };
        for term in q_uniq {
            let Some(&tf) = doc.tf.get(term) else { continue };
            let idf = self.idf(term);
            let tf_f = tf as f64;
            let numerator = tf_f * (BM25_K1 + 1.0);
            let denominator = tf_f + BM25_K1 * len_norm;
            score += idf * numerator / denominator;
        }
        score
    }

    /// 对查询分词并返回每个文档的分数（与记录下标对齐，0 分也保留）。
    pub fn score_query(&self, query: &str) -> Vec<f64> {
        let q = tokenize(query);
        (0..self.docs.len()).map(|i| self.score_doc(&q, i)).collect()
    }

    /// 索引内文档数。
    pub fn len(&self) -> usize {
        self.n
    }

    /// 索引是否为空。
    pub fn is_empty(&self) -> bool {
        self.n == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenize_ascii_lowercases_words() {
        let t = tokenize("Hello World, 123!");
        assert!(t.contains(&"hello".to_string()));
        assert!(t.contains(&"world".to_string()));
        assert!(t.contains(&"123".to_string()));
    }

    #[test]
    fn tokenize_cjk_single_and_bigram() {
        let t = tokenize("深度学习");
        // 单字
        assert!(t.contains(&"深".to_string()));
        assert!(t.contains(&"度".to_string()));
        assert!(t.contains(&"学".to_string()));
        assert!(t.contains(&"习".to_string()));
        // 双字
        assert!(t.contains(&"深度".to_string()));
        assert!(t.contains(&"度学".to_string()));
        assert!(t.contains(&"学习".to_string()));
    }

    #[test]
    fn tokenize_mixed_ascii_cjk() {
        let t = tokenize("BM25 检索算法");
        assert!(t.contains(&"bm25".to_string()));
        assert!(t.contains(&"检索".to_string()));
    }
}
