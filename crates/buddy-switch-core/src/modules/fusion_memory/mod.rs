//! Wave 2 FP-15：统一记忆系统核心（长期记忆、Dreaming 蒸馏规划、混合检索与导入）。
//!
//! 纯 Rust core 逻辑层移植；外部 embedding / LLM 经 trait 注入，缺省诚实回退纯词法，
//! 不伪造外部模型调用。上游锚点见各子模块模块头注释。
//!
//! ## 子模块
//!
//! - [`model`]：记录模型、枚举词表、校验、过滤条件。
//! - [`lexical`]：中英混合分词 + BM25 词法检索。
//! - [`vector`]：余弦相似度、RRF 融合、混合检索管线、近重复审计。
//! - [`dreaming`]：聚类、冲突检测、蒸馏/淘汰计划、幂等 apply/undo、导入导出。
//! - [`store`]：JSONL 原子持久化与损坏 fail-closed。

pub mod dreaming;
pub mod lexical;
pub mod model;
pub mod store;
pub mod vector;

pub use dreaming::{
    apply_distill_plan, build_plan, claudemem_id, claudemem_kind, claudemem_observation_text,
    detect_conflicts, export_json, export_jsonl, parse_import, prune, undo_plan, ChangeRecord,
    ConflictKind, ConflictPair, DistillPlan, DistillSynthesizer, MergeDraft, MergePlan,
    PrunedStats, StalePlan,
};
pub use lexical::{tokenize, Bm25Index, BM25_B, BM25_K1};
pub use model::{
    clean_tags, content_hash_of, new_id, norm, valid_scope, KINDS, MAX_EMBED_DIM, MAX_TEXT,
    MemoryError, MemoryFilter, MemoryRecord, ORIGINS, ORIGIN_AGENT, ORIGIN_IMPORTED,
    ORIGIN_INFERRED, ORIGIN_USER, SCOPE_AGENT_PREFIX, SCOPE_GLOBAL, SCOPE_PROJECT_PREFIX,
    SourceRecord, STATUSES, STATUS_ACTIVE, STATUS_ARCHIVED, STATUS_CANDIDATE, STATUS_SUPERSEDED,
};
pub use store::MemoryStore;
pub use vector::{
    cosine, dedup_candidates, jaccard, rrf_fuse, EmbeddingProvider, NearDupGroup, ScoredHit,
    SearchEngine, SearchQuery,
};

#[cfg(test)]
mod tests;
