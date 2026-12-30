//! 向量余弦、RRF 混合融合与可解释混合检索管线。
//!
//! ## 上游锚点（Magpie 固定快照 `1161d7fa`，只读）
//!
//! - 语义门槛：`Near = 0.30`、`Within = 0.15`（距最近命中的余量），
//!   `internal/memory/search.go:43-46`。
//! - RRF 常数 `rrfK = 20`：每个榜单给命中 `1/(rrfK+rank)`，
//!   `internal/memory/search.go:48-50,402-409`。
//! - pinned 加权 ×1.2、非全局作用域加权 ×1.1：`internal/memory/search.go:297-302,413-418`。
//! - 强度半衰期 `halfLife = 30 天`，指数衰减 `2^(-age/halfLife)`：
//!   `internal/memory/reinforce.go:20-25,90-96`。
//! - 向量模型 `paraphrase-multilingual-MiniLM-L12-v2`（Apache-2.0），固定 revision
//!   `2c4055b12046f11709e9df2c122e59ffbdc2f900`：`internal/memembed/memembed.go:41`。
//!
//! 外部 embedding 能力走 [`EmbeddingProvider`] 注入；缺省（`None`）或提供者返回
//! `None` 时诚实回退纯词法检索，绝不伪造外部模型调用。

use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet};

use super::lexical::Bm25Index;
use super::model::{MemoryFilter, MemoryRecord, SCOPE_GLOBAL, MAX_TEXT};

/// RRF 常数（上游 `rrfK`，`search.go:50`）。
pub const RRF_K: f64 = 20.0;
/// 语义命中门槛（上游 `Near`，`search.go:44`）。
pub const NEAR: f64 = 0.30;
/// 相对最近命中的余量（上游 `Within`，`search.go:45`）。
pub const WITHIN: f64 = 0.15;
/// 强度半衰期（天，上游 `halfLife`，`reinforce.go:25`）。
pub const HALF_LIFE_DAYS: f64 = 30.0;
/// pinned 加权（上游，`search.go:298`）。
pub const PINNED_BOOST: f64 = 1.2;
/// 非全局作用域加权（上游，`search.go:301`）。
pub const SCOPE_BOOST: f64 = 1.1;
/// 上游默认返回条数（`search.go:116`）。
pub const DEFAULT_LIMIT: usize = 20;

/// 外部语义向量提供者抽象（测试注入确定性本地替身）。
pub trait EmbeddingProvider: Send + Sync {
    /// 返回文本向量；提供者不可用或失败时返回 `None`（检索回退纯词法）。
    fn embed(&self, text: &str) -> Option<Vec<f32>>;
}

/// 余弦相似度；零向量、空向量或维度不一致返回 0.0（安全处理）。
pub fn cosine(a: &[f32], b: &[f32]) -> f64 {
    if a.is_empty() || b.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0_f64;
    let mut na = 0.0_f64;
    let mut nb = 0.0_f64;
    for i in 0..a.len() {
        let x = a[i] as f64;
        let y = b[i] as f64;
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        return 0.0;
    }
    dot / (na.sqrt() * nb.sqrt())
}

/// RRF 融合：多个榜单（已按相关性从高到低）按权重加权，`1/(k+rank+1)`。
pub fn rrf_fuse(
    rankings: &[Vec<String>],
    weights: &[f64],
    k: f64,
) -> HashMap<String, f64> {
    let mut score: HashMap<String, f64> = HashMap::new();
    for (idx, ranking) in rankings.iter().enumerate() {
        let weight = weights.get(idx).copied().unwrap_or(1.0);
        for (rank, id) in ranking.iter().enumerate() {
            let entry = score.entry(id.clone()).or_insert(0.0);
            *entry += weight / (k + (rank + 1) as f64);
        }
    }
    score
}

/// 单条命中的可解释分量拆解。
#[derive(Debug, Clone)]
pub struct ScoredHit {
    /// 命中记录本体。
    pub record: MemoryRecord,
    /// 纯词法 BM25 分（未融合前）。
    pub lexical_score: f64,
    /// 纯语义余弦分（无向量时为 0.0）。
    pub vector_score: f64,
    /// RRF 融合分（未加衰减/加权前）。
    pub rrf_score: f64,
    /// 最终排序分（融合 × 加权 × 时间衰减 × 置信/重要度）。
    pub final_score: f64,
    /// 词法榜名次（0 起）。
    pub lexical_rank: Option<usize>,
    /// 语义榜名次（0 起）。
    pub vector_rank: Option<usize>,
    /// 查询中命中的词项。
    pub matched_terms: Vec<String>,
}

/// 检索查询。
#[derive(Debug, Clone)]
pub struct SearchQuery {
    pub text: String,
    pub limit: usize,
    /// 最终分截断阈值；`None` 不截断。
    pub min_score: Option<f64>,
}

impl Default for SearchQuery {
    fn default() -> Self {
        Self {
            text: String::new(),
            limit: DEFAULT_LIMIT,
            min_score: None,
        }
    }
}

/// 混合检索引擎（纯确定性：时钟可注入；外部提供者可注入）。
pub struct SearchEngine {
    provider: Option<Box<dyn EmbeddingProvider>>,
    now: DateTime<Utc>,
}

impl SearchEngine {
    /// 构造引擎；`provider` 为 `None` 时仅词法检索。
    pub fn new(provider: Option<Box<dyn EmbeddingProvider>>, now: DateTime<Utc>) -> Self {
        Self { provider, now }
    }

    /// 纯词法检索入口（便于测试与无向量场景）。
    pub fn lexical_ranking(&self, pool: &[MemoryRecord], query: &str) -> Vec<(usize, f64)> {
        let index = Bm25Index::build(pool);
        let scores = index.score_query(query);
        let mut ranked: Vec<(usize, f64)> = scores
            .into_iter()
            .enumerate()
            .filter(|(_, s)| *s > 0.0)
            .collect();
        ranked.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| pool[a.0].id.cmp(&pool[b.0].id))
        });
        ranked
    }

    /// 混合检索主管线：filter → BM25 召回 → 可选向量召回 → RRF 融合 → 衰减/加权 → 稳定排序 → 截断。
    pub fn search(
        &self,
        records: &[MemoryRecord],
        filter: &MemoryFilter,
        query: &SearchQuery,
    ) -> Vec<ScoredHit> {
        let pool: Vec<&MemoryRecord> = records.iter().filter(|m| filter.matches(m)).collect();
        let text = query.text.trim().to_string();

        if text.is_empty() {
            return self.list_by_default(&pool, query.limit);
        }

        // ── 词法召回 ──
        let lexical = self.lexical_ranking(&pool.iter().copied().cloned().collect::<Vec<_>>(), &text);
        let lex_ids: Vec<String> = lexical.iter().map(|(i, _)| pool[*i].id.clone()).collect();
        let lex_score: HashMap<String, f64> = lexical
            .iter()
            .map(|(i, s)| (pool[*i].id.clone(), *s))
            .collect();

        // ── 语义召回（提供者不可用则跳过，纯词法回退）──
        let mut vector_ids: Vec<String> = Vec::new();
        let mut vec_score: HashMap<String, f64> = HashMap::new();
        let mut query_vec: Option<Vec<f32>> = None;
        if let Some(provider) = &self.provider {
            query_vec = provider.embed(&text);
        }
        if let Some(qv) = &query_vec {
            let mut sims: Vec<(usize, f64)> = Vec::new();
            for (i, m) in pool.iter().enumerate() {
                if let Some(emb) = &m.embedding {
                    let s = cosine(qv, emb);
                    if s > 0.0 {
                        sims.push((i, s));
                    }
                }
            }
            // 相对门槛：max(Near, 最高余弦 - Within)（上游 `fuse`，`search.go:381-389`）。
            let bar = match sims.iter().map(|(_, s)| *s).fold(None, |a, b| {
                Some(a.map_or(b, |x: f64| x.max(b)))
            }) {
                Some(max) => NEAR.max(max - WITHIN),
                None => NEAR,
            };
            sims.retain(|(_, s)| *s >= bar);
            sims.sort_by(|a, b| {
                b.1.partial_cmp(&a.1)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| pool[a.0].id.cmp(&pool[b.0].id))
            });
            for (i, s) in &sims {
                vector_ids.push(pool[*i].id.clone());
                vec_score.insert(pool[*i].id.clone(), *s);
            }
        }

        // ── RRF 融合 ──
        let weights = if vector_ids.is_empty() { vec![1.0] } else { vec![1.0, 1.0] };
        let rankings: Vec<Vec<String>> = if vector_ids.is_empty() {
            vec![lex_ids.clone()]
        } else {
            vec![lex_ids.clone(), vector_ids.clone()]
        };
        let fused = rrf_fuse(&rankings, &weights, RRF_K);

        let lex_rank: HashMap<String, usize> = lex_ids
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i))
            .collect();
        let vec_rank: HashMap<String, usize> = vector_ids
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i))
            .collect();

        let q_tokens: HashSet<String> = super::lexical::tokenize(&text).into_iter().collect();
        let mut hits: Vec<ScoredHit> = Vec::new();
        for (id, rrf) in fused {
            let Some(pos) = pool.iter().position(|m| m.id == id) else { continue };
            let m = pool[pos];
            let lexical_score = lex_score.get(&id).copied().unwrap_or(0.0);
            let vector_score = vec_score.get(&id).copied().unwrap_or(0.0);

            let mut boost = 1.0;
            if m.pinned == Some(true) {
                boost *= PINNED_BOOST;
            }
            if m.scope != SCOPE_GLOBAL {
                boost *= SCOPE_BOOST;
            }
            let decay = self.recency_decay(m);
            let importance = m.importance.unwrap_or(0.5) as f64;
            let confidence = m.confidence.unwrap_or(1.0) as f64;
            let importance_w = 0.5 + 0.5 * importance.clamp(0.0, 1.0);
            let final_score = rrf * boost * decay * importance_w * confidence;

            let matched_terms: Vec<String> = q_tokens
                .iter()
                .filter(|t| {
                    let hay = format!("{} {}", m.text, m.why.clone().unwrap_or_default());
                    super::lexical::tokenize(&hay).contains(&(**t).clone())
                })
                .map(|t| t.to_string())
                .collect();

            hits.push(ScoredHit {
                record: (*m).clone(),
                lexical_score,
                vector_score,
                rrf_score: rrf,
                final_score,
                lexical_rank: lex_rank.get(&id).copied(),
                vector_rank: vec_rank.get(&id).copied(),
                matched_terms,
            });
        }

        // 稳定确定性排序：最终分 ↓ → 语义分 ↓ → 更新时间 ↓ → id ↑（上游 `fuse` 排序，`search.go:421-438`）。
        hits.sort_by(|a, b| {
            b.final_score
                .partial_cmp(&a.final_score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    b.vector_score
                        .partial_cmp(&a.vector_score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| b.record.updated.cmp(&a.record.updated))
                .then_with(|| a.record.id.cmp(&b.record.id))
        });

        if let Some(min) = query.min_score {
            hits.retain(|h| h.final_score >= min);
        }
        hits.truncate(query.limit);
        hits
    }

    /// 无查询词时的默认排序：pinned 优先 → kind 摘要顺序 → 更新时间 ↓（上游 `search.go:120-131`）。
    fn list_by_default(&self, pool: &[&MemoryRecord], limit: usize) -> Vec<ScoredHit> {
        let mut ordered: Vec<&MemoryRecord> = pool.to_vec();
        ordered.sort_by(|a, b| {
            let pa = a.pinned == Some(true);
            let pb = b.pinned == Some(true);
            match pb.cmp(&pa) {
                std::cmp::Ordering::Equal => {}
                other => return other,
            }
            let ka = kind_rank(&a.kind);
            let kb = kind_rank(&b.kind);
            match ka.cmp(&kb) {
                std::cmp::Ordering::Equal => {}
                other => return other,
            }
            b.updated.cmp(&a.updated)
        });
        ordered
            .into_iter()
            .take(limit)
            .map(|m| ScoredHit {
                record: m.clone(),
                lexical_score: 0.0,
                vector_score: 0.0,
                rrf_score: 0.0,
                final_score: 0.0,
                lexical_rank: None,
                vector_rank: None,
                matched_terms: Vec::new(),
            })
            .collect()
    }

    /// 时间衰减：`2^(-age_days/halfLife)`（上游 `weigh`，`reinforce.go:90-96`）。
    fn recency_decay(&self, m: &MemoryRecord) -> f64 {
        let age_days = (self.now - m.updated).num_seconds() as f64 / 86_400.0;
        let age = age_days.max(0.0);
        2.0_f64.powf(-age / HALF_LIFE_DAYS)
    }
}

fn kind_rank(k: &str) -> usize {
    super::model::KINDS
        .iter()
        .position(|x| *x == k)
        .unwrap_or(super::model::KINDS.len())
}

// ────────────────────────────────────────────────────────────────────────────
// 近重复合并候选（审计视图，不直接改写记录）
// ────────────────────────────────────────────────────────────────────────────

/// 一组近重复记忆的合并审计结果。
#[derive(Debug, Clone)]
pub struct NearDupGroup {
    /// 组成员 ID（含保留者）。
    pub ids: Vec<String>,
    /// 保留下来的记录 ID（pinned 优先，否则重要度最高）。
    pub kept: String,
    /// 合并后的标签并集。
    pub merged_tags: Vec<String>,
    /// 相似度依据（`jaccard` / `cosine`）。
    pub reason: String,
    /// 组内最高相似度。
    pub similarity: f64,
}

/// 词项集合 Jaccard 相似度。
pub fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count();
    let union = a.union(b).count();
    if union == 0 {
        return 0.0;
    }
    inter as f64 / union as f64
}

fn token_set(m: &MemoryRecord) -> HashSet<String> {
    super::lexical::tokenize(&m.text)
        .into_iter()
        .collect()
}

/// 近重复分组：词法 Jaccard ≥ `jaccard_threshold` 或向量余弦 ≥ `cosine_threshold`。
/// 分组为审计结果；调用方在 Dreaming 计划中决定是否合并。
pub fn dedup_candidates(
    records: &[MemoryRecord],
    jaccard_threshold: f64,
    cosine_threshold: f64,
) -> Vec<NearDupGroup> {
    let sets: Vec<HashSet<String>> = records.iter().map(token_set).collect();
    let mut groups: Vec<NearDupGroup> = Vec::new();

    for i in 0..records.len() {
        let mut member_ids = vec![records[i].id.clone()];
        let mut best_sim = 0.0_f64;
        let mut reason = String::new();
        for j in (i + 1)..records.len() {
            let jac = jaccard(&sets[i], &sets[j]);
            let cos = match (&records[i].embedding, &records[j].embedding) {
                (Some(a), Some(b)) => cosine(a, b),
                _ => 0.0,
            };
            let sim = jac.max(cos);
            if jac >= jaccard_threshold || cos >= cosine_threshold {
                member_ids.push(records[j].id.clone());
                if sim > best_sim {
                    best_sim = sim;
                    reason = if cos >= cosine_threshold { "cosine" } else { "jaccard" }.to_string();
                }
            }
        }
        if member_ids.len() > 1 {
            let kept = pick_kept(records, &member_ids);
            let merged_tags = merge_tags(records, &member_ids);
            groups.push(NearDupGroup {
                ids: member_ids,
                kept,
                merged_tags,
                reason,
                similarity: best_sim,
            });
        }
    }
    groups
}

fn pick_kept(records: &[MemoryRecord], ids: &[String]) -> String {
    records
        .iter()
        .filter(|m| ids.contains(&m.id))
        .max_by(|a, b| {
            let af = a.is_fixed();
            let bf = b.is_fixed();
            match af.cmp(&bf) {
                std::cmp::Ordering::Equal => {}
                other => return other,
            }
            let ai = a.importance.unwrap_or(0.5);
            let bi = b.importance.unwrap_or(0.5);
            ai.partial_cmp(&bi).unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|m| m.id.clone())
        .unwrap_or_else(|| ids[0].clone())
}

fn merge_tags(records: &[MemoryRecord], ids: &[String]) -> Vec<String> {
    let mut out: HashSet<String> = HashSet::new();
    for m in records.iter().filter(|m| ids.contains(&m.id)) {
        if let Some(tags) = &m.tags {
            for t in tags {
                out.insert(t.clone());
            }
        }
    }
    let mut v: Vec<String> = out.into_iter().collect();
    v.sort();
    v
}

/// 记录正文长度守卫（供导入/导出复用，避免超长记录进入检索）。
pub fn assert_within_limit(text: &str) -> Result<(), super::model::MemoryError> {
    if text.chars().count() > MAX_TEXT {
        Err(super::model::MemoryError::TooLong {
            got: text.chars().count(),
            max: MAX_TEXT,
        })
    } else {
        Ok(())
    }
}
