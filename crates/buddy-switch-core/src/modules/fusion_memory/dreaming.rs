//! Dreaming 巩固/蒸馏规划器：聚类、冲突检测、淘汰计划与幂等 apply/undo。
//!
//! ## 上游锚点（Magpie 固定快照 `1161d7fa`，只读）
//!
//! - 夜间整理触发：`DreamHour = 3`、`Unreviewed = 30 天`、`nightAsks = 20`、
//!   `perAsk = 120`：`internal/memdistill/dream.go:30-42`。
//! - 分组复用周期 `again = 30 天`：`internal/memdistill/dream.go:313`。
//! - 近重复聚类：`dupShare = 0.5`（Jaccard）、`dupWords = 4`、`dupNear = 0.75`（余弦）、
//!   `MaxGroup = 20`：`internal/memory/alike.go:25-30`。
//! - 保留期 `Keep = 30 天`：`internal/memory/prune.go:19`。
//! - 整理规则（fixed 保护、跨 scope 不合并、候选不越级生效、合并者取代状态）：
//!   `internal/memory/tidy.go:68-180`；撤销 `Untidy`：`tidy.go:188-221`。
//! - 蒸馏模型抽象：上游由 `complete` 回调接 LLM；本端口抽象为 [`DistillSynthesizer`]，
//!   缺省走确定性抽取式草稿，不伪造外部 LLM 调用。
//! - claude-mem 类型映射：`internal/claudemem/memories.go:22-34`；稳定 ID：
//!   `internal/claudemem/memories.go:188-191`。

use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet};

use super::lexical::tokenize;
use super::model::{
    clean_tags, content_hash_of, MemoryError, MemoryRecord, MAX_SOURCES, ORIGIN_INFERRED,
    ORIGIN_IMPORTED, STATUS_ACTIVE, STATUS_ARCHIVED, STATUS_CANDIDATE, STATUS_SUPERSEDED,
};
use super::vector::{cosine, jaccard, EmbeddingProvider};
use sha2::Digest;

// ────────────────────────────────────────────────────────────────────────────
// 常数
// ────────────────────────────────────────────────────────────────────────────

/// 蒸馏候选未审到期天数（上游 `Unreviewed`，`dream.go:35`）。
pub const UNREVIEWED_DAYS: i64 = 30;
/// 保留期：候选搁置 / 归档清除天数（上游 `Keep`，`prune.go:19`）。
pub const RETENTION_DAYS: i64 = 30;
/// 聚类 Jaccard 门槛（上游 `dupShare`，`alike.go:25`）。
pub const DUP_SHARE: f64 = 0.5;
/// 聚类最少共享词项数（上游 `dupWords`，`alike.go:26`）。
pub const DUP_WORDS: usize = 4;
/// 聚类比余弦门槛（上游 `dupNear`，`alike.go:27`）。
pub const DUP_NEAR: f64 = 0.75;
/// 单簇人数上限（上游 `MaxGroup`，`alike.go:30`）。
pub const MAX_GROUP: usize = 20;

/// 整理动作：合并。
pub const CHANGE_MERGE: &str = "merge";
/// 整理动作：搁置（归档）。
pub const CHANGE_ASIDE: &str = "aside";

// ────────────────────────────────────────────────────────────────────────────
// 可注入抽象
// ────────────────────────────────────────────────────────────────────────────

/// 蒸馏草稿合成器：由注入方接外部 LLM；缺省走抽取式兜底。
pub trait DistillSynthesizer: Send + Sync {
    /// 为一组近重复成员生成合并草稿；无法生成时返回 `None`。
    fn draft_merge(&self, members: &[MemoryRecord]) -> Option<MergeDraft>;
}

/// 合并草稿（合成器输出）。
#[derive(Debug, Clone, PartialEq)]
pub struct MergeDraft {
    pub text: String,
    pub kind: String,
}

// ────────────────────────────────────────────────────────────────────────────
// 计划与冲突
// ────────────────────────────────────────────────────────────────────────────

/// 一条合并计划。
#[derive(Debug, Clone, PartialEq)]
pub struct MergePlan {
    pub ids: Vec<String>,
    pub text: String,
    pub kind: String,
}

/// 一条搁置计划。
#[derive(Debug, Clone, PartialEq)]
pub struct StalePlan {
    pub id: String,
    pub why: String,
}

/// 冲突类别（移植扩展：上游由模型判断矛盾，本端口做确定性极性/数值冲突检测）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictKind {
    /// 否定极性冲突（一方否定、一方肯定）。
    Negation,
    /// 同主语不同数值冲突。
    ContradictoryFact,
}

/// 一对冲突记忆：进人工确认，绝不盲覆盖。
#[derive(Debug, Clone, PartialEq)]
pub struct ConflictPair {
    pub a: String,
    pub b: String,
    pub kind: ConflictKind,
    pub reason: String,
}

/// 一次 Dreaming 计划（合并 + 搁置 + 冲突清单）。
#[derive(Debug, Clone, Default)]
pub struct DistillPlan {
    pub merges: Vec<MergePlan>,
    pub stale: Vec<StalePlan>,
    /// 未审截止时刻；早于它的候选被搁置（上游 `Plan.Before`，`tidy.go:32-36`）。
    pub before: Option<DateTime<Utc>>,
    pub conflicts: Vec<ConflictPair>,
}

/// 一次整理产生的变更（可撤销）。
#[derive(Debug, Clone, PartialEq)]
pub struct ChangeRecord {
    pub action: String,
    pub into: Option<String>,
    pub new: bool,
    pub ids: Vec<String>,
    pub was: Vec<String>,
    pub text: String,
    pub why: Option<String>,
}

// ────────────────────────────────────────────────────────────────────────────
// 聚类（并查集，上游 `Alike`，`alike.go:47-122`）
// ────────────────────────────────────────────────────────────────────────────

struct UnionFind {
    parent: Vec<usize>,
    size: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
            size: vec![1; n],
        }
    }
    fn root(&mut self, mut i: usize) -> usize {
        while self.parent[i] != i {
            self.parent[i] = self.parent[self.parent[i]];
            i = self.parent[i];
        }
        i
    }
    fn union(&mut self, a: usize, b: usize, cap: usize) -> bool {
        let ra = self.root(a);
        let rb = self.root(b);
        if ra == rb {
            return false;
        }
        if self.size[ra] + self.size[rb] > cap {
            return false;
        }
        let (lo, hi) = if self.size[ra] < self.size[rb] { (ra, rb) } else { (rb, ra) };
        self.parent[lo] = hi;
        self.size[hi] += self.size[lo];
        true
    }
}

/// 对记录聚类：词法 Jaccard ≥ [`DUP_SHARE`] 且共享 ≥ [`DUP_WORDS`] 词项，或余弦 ≥ [`DUP_NEAR`]。
/// 返回簇内记录下标（按首次出现顺序）。
pub fn cluster(records: &[MemoryRecord]) -> Vec<Vec<usize>> {
    let sets: Vec<HashSet<String>> = records.iter().map(|m| token_set(m)).collect();
    let n = records.len();
    let mut uf = UnionFind::new(n);

    for i in 0..n {
        for j in (i + 1)..n {
            let jac = jaccard(&sets[i], &sets[j]);
            let shared = sets[i].intersection(&sets[j]).count();
            let cos = match (&records[i].embedding, &records[j].embedding) {
                (Some(a), Some(b)) => cosine(a, b),
                _ => 0.0,
            };
            let lex = jac >= DUP_SHARE && shared >= DUP_WORDS;
            let sem = cos >= DUP_NEAR;
            if lex || sem {
                uf.union(i, j, MAX_GROUP);
            }
        }
    }

    let mut by_root: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..n {
        let r = uf.root(i);
        by_root.entry(r).or_default().push(i);
    }
    let mut groups: Vec<Vec<usize>> = by_root.into_values().collect();
    groups.sort_by(|a, b| a[0].cmp(&b[0]));
    groups
}

fn token_set(m: &MemoryRecord) -> HashSet<String> {
    tokenize(&m.text).into_iter().collect()
}

// ────────────────────────────────────────────────────────────────────────────
// 冲突检测（确定性，移植扩展）
// ────────────────────────────────────────────────────────────────────────────

const NEGATION_CUES: [&str; 8] = [
    "不", "没", "无", "未", "非", "勿", "别", "never",
];

fn has_negation(text: &str) -> bool {
    let lower = text.to_lowercase();
    NEGATION_CUES.iter().any(|c| lower.contains(c))
}

fn numbers(text: &str) -> HashSet<String> {
    tokenize(text)
        .into_iter()
        .filter(|t| t.chars().all(|c| c.is_ascii_digit()))
        .collect()
}

/// 检测候选记录间的极性/数值冲突；冲突对不进入自动合并。
pub fn detect_conflicts(records: &[MemoryRecord]) -> Vec<ConflictPair> {
    let mut out: Vec<ConflictPair> = Vec::new();
    let n = records.len();
    for i in 0..n {
        for j in (i + 1)..n {
            let a = &records[i];
            let b = &records[j];
            let sa = token_set(a);
            let sb = token_set(b);
            let shared = sa.intersection(&sb).count();
            if shared == 0 {
                continue;
            }
            let neg_a = has_negation(&a.text);
            let neg_b = has_negation(&b.text);
            if neg_a != neg_b {
                out.push(ConflictPair {
                    a: a.id.clone(),
                    b: b.id.clone(),
                    kind: ConflictKind::Negation,
                    reason: "一方为否定极性，另一方为肯定极性".to_string(),
                });
                continue;
            }
            let na = numbers(&a.text);
            let nb = numbers(&b.text);
            if !na.is_empty() && !nb.is_empty() && na != nb {
                out.push(ConflictPair {
                    a: a.id.clone(),
                    b: b.id.clone(),
                    kind: ConflictKind::ContradictoryFact,
                    reason: "共享主题词但数值不一致".to_string(),
                });
            }
        }
    }
    out
}

// ────────────────────────────────────────────────────────────────────────────
// 计划构建
// ────────────────────────────────────────────────────────────────────────────

/// 构建 Dreaming 计划：聚类 → 冲突剔除 → 合成/抽取草稿 → 未审候选搁置。
pub fn build_plan(
    records: &[MemoryRecord],
    synth: Option<&dyn DistillSynthesizer>,
    now: DateTime<Utc>,
) -> DistillPlan {
    let live: Vec<&MemoryRecord> = records.iter().filter(|m| m.is_live()).collect();
    let live_idx: Vec<usize> = records
        .iter()
        .enumerate()
        .filter(|(_, m)| m.is_live())
        .map(|(i, _)| i)
        .collect();

    let conflicts = detect_conflicts(records);
    let conflict_ids: HashSet<String> = conflicts
        .iter()
        .flat_map(|c| [c.a.clone(), c.b.clone()])
        .collect();

    let groups = cluster(records);
    let mut merges: Vec<MergePlan> = Vec::new();

    for group in groups {
        if group.len() < 2 {
            continue;
        }
        let members: Vec<&MemoryRecord> = group.iter().map(|&i| &records[i]).collect();
        let ids: Vec<String> = members.iter().map(|m| m.id.clone()).collect();
        if ids.iter().any(|id| conflict_ids.contains(id)) {
            continue;
        }
        let draft = synth
            .and_then(|s| s.draft_merge(&members.iter().map(|m| (*m).clone()).collect::<Vec<_>>()))
            .unwrap_or_else(|| extractive_draft(&members));
        merges.push(MergePlan {
            ids,
            text: draft.text,
            kind: draft.kind,
        });
    }

    let before = now - chrono::Duration::days(UNREVIEWED_DAYS);
    let mut stale: Vec<StalePlan> = Vec::new();
    for m in live.iter() {
        if m.origin.as_deref() == Some(ORIGIN_INFERRED)
            && m.status.as_deref() == Some(STATUS_CANDIDATE)
            && !m.is_fixed()
            && m.updated < before
        {
            stale.push(StalePlan {
                id: m.id.clone(),
                why: "unreviewed".to_string(),
            });
        }
    }

    let _ = live_idx;
    DistillPlan {
        merges,
        stale,
        before: Some(before),
        conflicts,
    }
}

/// 抽取式兜底：取最长成员正文，kind 取组内多数。
fn extractive_draft(members: &[&MemoryRecord]) -> MergeDraft {
    let longest = members
        .iter()
        .max_by(|a, b| a.text.len().cmp(&b.text.len()))
        .copied()
        .unwrap_or(members[0]);
    let mut kind_count: HashMap<&str, usize> = HashMap::new();
    for m in members {
        *kind_count.entry(m.kind.as_str()).or_insert(0) += 1;
    }
    let kind = kind_count
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1))
        .map(|(k, _)| k.to_string())
        .unwrap_or_else(|| longest.kind.clone());
    MergeDraft {
        text: longest.text.clone(),
        kind,
    }
}

// ────────────────────────────────────────────────────────────────────────────
// 幂等 apply 与 undo
// ────────────────────────────────────────────────────────────────────────────

/// 应用计划到记录集；返回变更列表（供撤销）与未处理冲突。幂等：已被取代的成员跳过，不产生重复合并。
pub fn apply_distill_plan(
    records: &mut Vec<MemoryRecord>,
    plan: &DistillPlan,
    now: DateTime<Utc>,
) -> (Vec<ChangeRecord>, Vec<ConflictPair>) {
    let mut changes: Vec<ChangeRecord> = Vec::new();

    for merge in &plan.merges {
        let members: Vec<usize> = records
            .iter()
            .enumerate()
            .filter(|(_, m)| merge.ids.contains(&m.id))
            .map(|(i, _)| i)
            .collect();
        // 仍在使用中、同 scope 的成员；不足 2 不合并（上游 `tidy.go:76-83`）。
        let live: Vec<usize> = members
            .iter()
            .copied()
            .filter(|&i| records[i].is_live())
            .collect();
        if live.len() < 2 {
            continue;
        }
        let scope = records[live[0]].scope.clone();
        if live.iter().any(|&i| records[i].scope != scope) {
            continue;
        }
        let fixed: Vec<usize> = live.iter().copied().filter(|&i| records[i].is_fixed()).collect();
        if fixed.len() > 1 {
            continue;
        }
        // 无 fixed 成员时，候选不越级进入生效态（上游 `tidy.go:93-101`）。
        let mut eligible: Vec<usize> = live.clone();
        if fixed.is_empty() {
            eligible.retain(|&i| records[i].status.as_deref() != Some(STATUS_CANDIDATE));
            if eligible.len() < 2 {
                continue;
            }
        }

        let into: usize;
        let mut new_record = false;
        if fixed.len() == 1 {
            into = fixed[0];
        } else {
            let text = merge.text.trim().to_string();
            if text.is_empty() || text.chars().count() > super::model::MAX_TEXT {
                continue;
            }
            let kind = if super::model::KINDS.contains(&merge.kind.as_str()) {
                merge.kind.clone()
            } else {
                records[eligible[0]].kind.clone()
            };
            let mut created = records[eligible[0]].created;
            let mut tags: HashSet<String> = HashSet::new();
            let mut sources: Vec<super::model::SourceRecord> = Vec::new();
            let mut has_active = false;
            for &i in &eligible {
                let m = &records[i];
                if m.created < created {
                    created = m.created;
                }
                if let Some(ts) = &m.tags {
                    for t in ts {
                        tags.insert(t.clone());
                    }
                }
                if let Some(ss) = &m.sources {
                    sources.extend(ss.iter().cloned());
                }
                if m.status.as_deref() == Some(STATUS_ACTIVE) {
                    has_active = true;
                }
            }
            sources.truncate(MAX_SOURCES);
            let tags: Vec<String> = {
                let mut v: Vec<String> = tags.into_iter().collect();
                v.sort();
                v
            };
            let merged = MemoryRecord {
                id: super::model::new_id(),
                text,
                kind,
                scope: scope.clone(),
                tags: Some(tags),
                why: None,
                origin: Some(ORIGIN_INFERRED.to_string()),
                status: Some(if has_active { STATUS_ACTIVE } else { STATUS_CANDIDATE }.to_string()),
                superseded_by: None,
                pinned: Some(false),
                sources: Some(sources),
                created,
                updated: now,
                edited: None,
                used: None,
                uses: None,
                reinforced: None,
                prior: None,
                prior_at: None,
                skill: None,
                embedding: None,
                importance: None,
                confidence: None,
                content_hash: Some(content_hash_of(&merge.text)),
            };
            let merged = match merged.finalize() {
                Ok(m) => m,
                Err(_) => continue,
            };
            records.push(merged);
            into = records.len() - 1;
            new_record = true;
        }

        let mut ids: Vec<String> = Vec::new();
        let mut was: Vec<String> = Vec::new();
        for &i in &eligible {
            if i == into {
                continue;
            }
            was.push(records[i].status.clone().unwrap_or_default());
            ids.push(records[i].id.clone());
            records[i].status = Some(STATUS_SUPERSEDED.to_string());
            records[i].superseded_by = Some(records[into].id.clone());
            records[i].updated = now;
        }
        if !ids.is_empty() {
            changes.push(ChangeRecord {
                action: CHANGE_MERGE.to_string(),
                into: Some(records[into].id.clone()),
                new: new_record,
                ids,
                was,
                text: records[into].text.clone(),
                why: None,
            });
        }
    }

    // ── 搁置（显式 stale 计划）──
    for stale in &plan.stale {
        let Some(pos) = records.iter().position(|m| m.id == stale.id) else {
            continue;
        };
        if !records[pos].is_live() || records[pos].is_fixed() {
            continue;
        }
        let was = records[pos].status.clone().unwrap_or_default();
        records[pos].status = Some(STATUS_ARCHIVED.to_string());
        records[pos].updated = now;
        changes.push(ChangeRecord {
            action: CHANGE_ASIDE.to_string(),
            into: None,
            new: false,
            ids: vec![records[pos].id.clone()],
            was: vec![was],
            text: records[pos].text.clone(),
            why: Some(stale.why.clone()),
        });
    }

    // ── 未审到期候选（上游 `tidy.go:164-170`）──
    if let Some(before) = plan.before {
        let mut aside: Vec<ChangeRecord> = Vec::new();
        for m in records.iter_mut() {
            if m.status.as_deref() == Some(STATUS_CANDIDATE)
                && m.origin.as_deref() == Some(ORIGIN_INFERRED)
                && !m.is_fixed()
                && m.updated < before
            {
                let was = m.status.clone().unwrap_or_default();
                m.status = Some(STATUS_ARCHIVED.to_string());
                m.updated = now;
                aside.push(ChangeRecord {
                    action: CHANGE_ASIDE.to_string(),
                    into: None,
                    new: false,
                    ids: vec![m.id.clone()],
                    was: vec![was],
                    text: m.text.clone(),
                    why: Some("unreviewed".to_string()),
                });
            }
        }
        changes.extend(aside);
    }

    (changes, plan.conflicts.clone())
}

/// 撤销变更：恢复被取代/搁置的记录；删除新建的合并记录（fixed 保留）。返回恢复条数。
pub fn undo_plan(records: &mut Vec<MemoryRecord>, changes: &[ChangeRecord]) -> usize {
    let mut restored = 0;
    for change in changes.iter().rev() {
        for (k, id) in change.ids.iter().enumerate() {
            let Some(pos) = records.iter().position(|m| &m.id == id) else {
                continue;
            };
            let was = change.was.get(k).cloned().unwrap_or(STATUS_CANDIDATE.to_string());
            let m = &mut records[pos];
            let should_restore = match change.action.as_str() {
                CHANGE_MERGE => m.status.as_deref() == Some(STATUS_SUPERSEDED)
                    && m.superseded_by.as_deref() == change.into.as_deref(),
                CHANGE_ASIDE => m.status.as_deref() == Some(STATUS_ARCHIVED),
                _ => false,
            };
            if should_restore {
                m.status = Some(was);
                m.superseded_by = None;
                restored += 1;
            }
        }
        if change.new {
            if let Some(into) = &change.into {
                records.retain(|m| !(m.id == *into && !m.is_fixed()));
            }
        }
    }
    restored
}

// ────────────────────────────────────────────────────────────────────────────
// 保留期淘汰（上游 `Prune`，`prune.go:28-59`）
// ────────────────────────────────────────────────────────────────────────────

/// 淘汰统计。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrunedStats {
    pub archived: usize,
    pub removed: usize,
}

/// 按保留期清理：过期候选归档；归档/取代超期者删除；fixed 与导入待审受保护。
pub fn prune(records: &mut Vec<MemoryRecord>, now: DateTime<Utc>) -> PrunedStats {
    let cutoff = now - chrono::Duration::days(RETENTION_DAYS);
    let mut stats = PrunedStats::default();

    let mut keep: Vec<MemoryRecord> = Vec::with_capacity(records.len());
    for m in records.drain(..) {
        let waiting = m.origin.as_deref() == Some(ORIGIN_IMPORTED)
            && m.status.as_deref() == Some(STATUS_CANDIDATE);
        if m.is_fixed() || waiting || m.updated >= cutoff {
            keep.push(m);
            continue;
        }
        match m.status.as_deref() {
            Some(STATUS_CANDIDATE) => {
                let mut m = m;
                m.status = Some(STATUS_ARCHIVED.to_string());
                m.updated = now;
                stats.archived += 1;
                keep.push(m);
            }
            Some(STATUS_ARCHIVED) | Some(STATUS_SUPERSEDED) => {
                stats.removed += 1;
            }
            _ => keep.push(m),
        }
    }
    *records = keep;
    stats
}

// ────────────────────────────────────────────────────────────────────────────
// 导入 / 导出（JSON / JSONL / Markdown）
// ────────────────────────────────────────────────────────────────────────────

/// 导出为 JSON 数组（紧凑）。
pub fn export_json(records: &[MemoryRecord]) -> Result<String, MemoryError> {
    let v: Vec<serde_json::Value> = records
        .iter()
        .map(|m| serde_json::to_value(m))
        .collect::<Result<_, _>>()?;
    Ok(serde_json::to_string(&v)?)
}

/// 导出为 JSONL（每行一条）。
pub fn export_jsonl(records: &[MemoryRecord]) -> Result<String, MemoryError> {
    let mut out = String::new();
    for m in records {
        let line = serde_json::to_string(m)?;
        out.push_str(&line);
        out.push('\n');
    }
    Ok(out)
}

/// 解析上游风格记忆导入：JSON 数组 / 单对象 / JSONL / Markdown frontmatter。
/// 每条记录都经过 [`MemoryRecord::finalize`] 校验；任一行非法即 fail-closed 返回类型化错误。
pub fn parse_import(input: &str) -> Result<Vec<MemoryRecord>, MemoryError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(MemoryError::ImportFormat("空输入".to_string()));
    }

    // JSON 数组 / 单对象
    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        let value: serde_json::Value = serde_json::from_str(trimmed)?;
        let arr = match value {
            serde_json::Value::Array(a) => a,
            other => vec![other],
        };
        return arr
            .into_iter()
            .enumerate()
            .map(|(row, v)| {
                let rec: MemoryRecord = serde_json::from_value(v)?;
                rec.finalize().map_err(|e| MemoryError::ImportRow {
                    row: row + 1,
                    source: Box::new(e),
                })
            })
            .collect();
    }

    // JSONL：逐行解析；任一行不像 JSON 则回退 Markdown 解析（不把 frontmatter 当 JSONL 报错）。
    let mut parsed: Vec<MemoryRecord> = Vec::new();
    let mut jsonl_ok = true;
    let mut jsonl_lines = 0;
    for (row, line) in trimmed.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        jsonl_lines += 1;
        let rec: MemoryRecord = match serde_json::from_str(line) {
            Ok(r) => r,
            Err(_) => {
                jsonl_ok = false;
                break;
            }
        };
        let rec = match rec.finalize() {
            Ok(r) => r,
            Err(e) => {
                return Err(MemoryError::ImportRow {
                    row: row + 1,
                    source: Box::new(e),
                })
            }
        };
        parsed.push(rec);
    }
    if jsonl_ok && jsonl_lines > 0 {
        return Ok(parsed);
    }

    // Markdown：`---` frontmatter + 正文
    parse_markdown(trimmed)
}

fn parse_markdown(input: &str) -> Result<Vec<MemoryRecord>, MemoryError> {
    let lines: Vec<&str> = input.lines().collect();
    let mut meta: HashMap<String, String> = HashMap::new();
    let mut body_start = 0;
    let has_frontmatter = lines.first().map(|f| f.trim() == "---").unwrap_or(false);
    if has_frontmatter {
        let mut end = None;
        for (i, line) in lines.iter().enumerate().skip(1) {
            if line.trim() == "---" {
                end = Some(i);
                break;
            }
            if let Some((k, v)) = line.split_once(':') {
                meta.insert(k.trim().to_lowercase(), v.trim().to_string());
            }
        }
        let end = end.ok_or_else(|| {
            MemoryError::ImportFormat("Markdown frontmatter 未闭合".to_string())
        })?;
        body_start = end + 1;
    }
    let body = lines[body_start..].join("\n").trim().to_string();
    if body.is_empty() {
        return Err(MemoryError::ImportFormat("Markdown 正文为空".to_string()));
    }

    let tags: Vec<String> = meta
        .get("tags")
        .map(|t| t.split(',').map(|s| s.trim().to_string()).collect())
        .unwrap_or_default();
    let tags = clean_tags(&tags);
    let kind = meta.get("kind").cloned().unwrap_or_else(|| super::model::KIND_FACT.to_string());
    let scope = meta
        .get("scope")
        .cloned()
        .unwrap_or_else(|| super::model::SCOPE_GLOBAL.to_string());
    let origin = meta.get("origin").cloned();
    let status = meta.get("status").cloned();
    let why = meta.get("why").cloned();
    let pinned = meta.get("pinned").map(|p| p == "true" || p == "1");

    let now = Utc::now();
    let rec = MemoryRecord {
        id: super::model::new_id(),
        text: body.clone(),
        kind,
        scope,
        tags: Some(tags),
        why,
        origin,
        status,
        superseded_by: None,
        pinned,
        sources: None,
        created: now,
        updated: now,
        edited: None,
        used: None,
        uses: None,
        reinforced: None,
        prior: None,
        prior_at: None,
        skill: None,
        embedding: None,
        importance: None,
        confidence: None,
        content_hash: Some(content_hash_of(&body)),
    };
    let rec = rec.finalize()?;
    Ok(vec![rec])
}

// ────────────────────────────────────────────────────────────────────────────
// claude-mem 导入适配（类型映射 + 稳定 ID）
// ────────────────────────────────────────────────────────────────────────────

/// claude-mem observation type → 本系统 kind（上游 `memories.go:22-34`）。
pub fn claudemem_kind(ty: &str) -> &'static str {
    match ty.to_lowercase().as_str() {
        "decision" | "bugfix" | "feature" | "change" | "refactor" => super::model::KIND_EPISODE,
        "discovery" | "gotcha" | "pattern" | "security_alert" | "security_note"
        | "sensitive" => super::model::KIND_FACT,
        _ => super::model::KIND_FACT,
    }
}

/// claude-mem 观察行正文合成（上游 `observationText`，`memories.go:142-162`）。
pub fn claudemem_observation_text(
    title: &str,
    narrative: &str,
    facts: &[String],
    subtitle: &str,
    fallback: &str,
) -> String {
    let title = title.trim();
    let body = if !narrative.trim().is_empty() {
        narrative.trim().to_string()
    } else if !facts.is_empty() {
        facts.iter().map(|f| format!("- {f}")).collect::<Vec<_>>().join("\n")
    } else if !subtitle.trim().is_empty() && subtitle.trim() != title {
        subtitle.trim().to_string()
    } else {
        String::new()
    };
    match (title.is_empty(), body.is_empty()) {
        (true, true) => fallback.to_string(),
        (true, false) => body,
        (false, true) => title.to_string(),
        _ => format!("{title}\n{body}"),
    }
}

/// claude-mem 稳定 ID：`m_cm` + SHA-256("claude-mem\0key\0text") 前 8 字节（上游 `memories.go:188-191`）。
pub fn claudemem_id(key: &str, text: &str) -> String {
    let mut hasher = sha2::Sha256::new();
    hasher.update(b"claude-mem\x00");
    hasher.update(key.as_bytes());
    hasher.update(b"\x00");
    hasher.update(text.as_bytes());
    let digest = hasher.finalize();
    let hex: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("m_cm{hex}")
}

/// 供测试/宿主复用：判断提供者是否为「无向量回退」状态（占位，保持 trait 边界稳定）。
pub fn provider_available(provider: &Option<Box<dyn EmbeddingProvider>>) -> bool {
    provider.is_some()
}
