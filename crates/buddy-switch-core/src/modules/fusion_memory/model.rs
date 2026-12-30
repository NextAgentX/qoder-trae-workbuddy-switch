//! 记忆记录模型、校验、枚举词表与过滤条件。
//!
//! ## 上游锚点（Magpie 固定快照 `1161d7fa`，只读）
//!
//! - 类型词表（7 种 kind，按摘要顺序）：`internal/memory/memory.go:30-37`，
//!   摘要顺序 `Kinds` 见 `internal/memory/memory.go:40`。
//! - 来源 origin：`user / agent / imported / inferred`，`internal/memory/memory.go:44-48`。
//! - 状态生命周期：`active / candidate / archived / superseded`，
//!   `internal/memory/memory.go:52-56`。
//! - 作用域：`global`、`project:<key>`、`agent:<id>`，
//!   校验规则 `internal/memory/memory.go:394-404`。
//! - 正文上限 `MaxText = 2000`：`internal/memory/memory.go:79`。
//! - 「用户手写或 pinned 永不自动改写/过期」：`internal/memory/tidy.go:61`（`Fixed`）。
//! - 重复确认阈值 `Confirms = 2`：`internal/memory/memory.go:564`。
//! - 归一化比较 `norm`（大小写、空白、句末标点剔除）：`internal/memory/memory.go:449-452`。
//!
//! 本模块为纯 Rust 移植：字段 JSON 名与上游对齐（camelCase），新增的
//! `importance / confidence / embedding / content_hash` 为移植扩展字段，
//! 缺失时按缺省处理，不影响与上游 JSON 的往返。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 手写 RFC3339 时间序列化（core 的 chrono 未开 serde 特性，禁改 Cargo.toml，故不依赖该特性）。
mod ts {
    use super::{DateTime, Utc};
    use serde::de::Error as DeError;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &DateTime<Utc>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&v.to_rfc3339())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<DateTime<Utc>, D::Error> {
        let s = String::deserialize(d)?;
        let t = DateTime::parse_from_rfc3339(&s).map_err(DeError::custom)?;
        Ok(t.with_timezone(&Utc))
    }
}

mod ts_opt {
    use super::{DateTime, Utc};
    use serde::de::Error as DeError;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        v: &Option<DateTime<Utc>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match v {
            Some(t) => s.serialize_str(&t.to_rfc3339()),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<DateTime<Utc>>, D::Error> {
        let Some(s) = Option::<String>::deserialize(d)? else {
            return Ok(None);
        };
        let t = DateTime::parse_from_rfc3339(&s).map_err(DeError::custom)?;
        Ok(Some(t.with_timezone(&Utc)))
    }
}

// ────────────────────────────────────────────────────────────────────────────
// 枚举词表（与上游常量逐字对齐）
// ────────────────────────────────────────────────────────────────────────────

/// 画像：用户是谁（角色、语言、已知技能）。上游 `memory.Profile`。
pub const KIND_PROFILE: &str = "profile";
/// 偏好：用户希望事情怎么完成。上游 `memory.Preference`。
pub const KIND_PREFERENCE: &str = "preference";
/// 规则：从纠正中学到的规则及其原因。上游 `memory.Rule`。
pub const KIND_RULE: &str = "rule";
/// 事实：代码未写明的、关于项目的真实情况。上游 `memory.Fact`。
pub const KIND_FACT: &str = "fact";
/// 参考：某物在哪里（主机、看板、URL）。上游 `memory.Reference`。
pub const KIND_REFERENCE: &str = "reference";
/// 流程：可行的步骤。上游 `memory.Procedure`。
pub const KIND_PROCEDURE: &str = "procedure";
/// 片段：发生过什么、决定过什么、何时。上游 `memory.Episode`。
pub const KIND_EPISODE: &str = "episode";

/// 全部 kind，按上游摘要顺序（`internal/memory/memory.go:40`）。
pub const KINDS: [&str; 7] = [
    KIND_PROFILE,
    KIND_PREFERENCE,
    KIND_RULE,
    KIND_REFERENCE,
    KIND_FACT,
    KIND_PROCEDURE,
    KIND_EPISODE,
];

/// 用户手写/编辑。上游 `memory.FromUser`。
pub const ORIGIN_USER: &str = "user";
/// Agent 通过 MCP 保存。上游 `memory.FromAgent`。
pub const ORIGIN_AGENT: &str = "agent";
/// 从其它记忆工具导入。上游 `memory.FromImported`。
pub const ORIGIN_IMPORTED: &str = "imported";
/// 从会话蒸馏得到。上游 `memory.FromInferred`。
pub const ORIGIN_INFERRED: &str = "inferred";

/// 全部 origin。
pub const ORIGINS: [&str; 4] = [ORIGIN_USER, ORIGIN_AGENT, ORIGIN_IMPORTED, ORIGIN_INFERRED];

/// 生效中。上游 `memory.Active`。
pub const STATUS_ACTIVE: &str = "active";
/// 待用户审阅。上游 `memory.Candidate`。
pub const STATUS_CANDIDATE: &str = "candidate";
/// 已搁置（退出检索与摘要，保留可恢复）。上游 `memory.Archived`。
pub const STATUS_ARCHIVED: &str = "archived";
/// 已被更新记忆取代。上游 `memory.Superseded`。
pub const STATUS_SUPERSEDED: &str = "superseded";

/// 全部状态。
pub const STATUSES: [&str; 4] = [
    STATUS_ACTIVE,
    STATUS_CANDIDATE,
    STATUS_ARCHIVED,
    STATUS_SUPERSEDED,
];

/// 全局作用域。上游 `memory.Global`。
pub const SCOPE_GLOBAL: &str = "global";
/// 项目作用域前缀。上游 `internal/memory/memory.go:398`。
pub const SCOPE_PROJECT_PREFIX: &str = "project:";
/// Agent 作用域前缀。上游 `internal/memory/memory.go:398`。
pub const SCOPE_AGENT_PREFIX: &str = "agent:";

/// 正文最长字符数（上游 `MaxText`，`memory.go:79`）。
pub const MAX_TEXT: usize = 2000;
/// 向量维度上限（移植校验上限；上游向量维度由内嵌 BERT 引擎固定，此处仅防非法值）。
pub const MAX_EMBED_DIM: usize = 1024;
/// 标签单条字符上限（上游 `CleanTags`，`memory.go:413`）。
pub const MAX_TAG_LEN: usize = 40;
/// 单条记忆保留的来源条数上限（上游 `keepSources`，`memory.go:601-606`）。
pub const MAX_SOURCES: usize = 20;

// ────────────────────────────────────────────────────────────────────────────
// 错误类型
// ────────────────────────────────────────────────────────────────────────────

/// 记忆域类型化错误（持久化 / 导入格式错误在 `store.rs` 扩展同一枚举）。
#[derive(Debug)]
pub enum MemoryError {
    /// 正文为空或全空白。
    InvalidText,
    /// 正文超过 [`MAX_TEXT`] 字符。
    TooLong { got: usize, max: usize },
    /// kind 不在 [`KINDS`] 内。
    InvalidKind(String),
    /// 作用域不合法（非 global / project: / agent:）。
    InvalidScope(String),
    /// 状态不在 [`STATUSES`] 内。
    InvalidStatus(String),
    /// 来源不在 [`ORIGINS`] 内。
    InvalidOrigin(String),
    /// `importance` 不在 `[0.0, 1.0]`。
    InvalidImportance(f64),
    /// `confidence` 不在 `[0.0, 1.0]`。
    InvalidConfidence(f64),
    /// 向量含非有限值（NaN / Inf）或维度超限。
    InvalidEmbedding { reason: String },
    /// 记录不存在。
    NotFound(String),
    /// 序列化失败。
    Serialize(String),
    /// 持久化 IO 失败。
    Io(String),
    /// JSONL/JSON 文件损坏（fail-closed，未清空原数据）。
    Corrupt { path: String, detail: String },
    /// 导入文本格式无法识别。
    ImportFormat(String),
    /// 导入第 `row` 行记录校验失败。
    ImportRow { row: usize, source: Box<MemoryError> },
}

// 注：core 无 thiserror 依赖，这里手写 Display/Error（见模块底）。

// ────────────────────────────────────────────────────────────────────────────
// 结构定义
// ────────────────────────────────────────────────────────────────────────────

/// 记忆来源（上游 `memory.Source`，`memory.go:117-133`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
    /// 写出这些话的程序（非用户）；空串表示用户或未知。上游 `Source.By`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(with = "ts")]
    pub at: DateTime<Utc>,
}

/// 一条长期记忆。JSON 字段名与上游 `memory.Memory` 对齐（`memory.go:82-114`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRecord {
    /// 稳定 ID，`m_` + 12 位十六进制（上游 `newID`，`memory.go:339-343`）。
    pub id: String,
    /// 记忆正文（一个事实，不是一篇文档）。
    pub text: String,
    /// 见 [`KINDS`]。
    pub kind: String,
    /// 见 [`SCOPE_GLOBAL`] / `project:<key>` / `agent:<id>`。
    pub scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sources: Option<Vec<SourceRecord>>,
    #[serde(with = "ts")]
    pub created: DateTime<Utc>,
    #[serde(with = "ts")]
    pub updated: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "ts_opt")]
    pub edited: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "ts_opt")]
    pub used: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uses: Option<u32>,
    /// 本地日期（`YYYY-MM-DD`）强化记录，每天至多一条。上游 `Reinforced`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reinforced: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "ts_opt")]
    pub prior_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,

    // ── 移植扩展字段 ──
    /// 可选语义向量（缺省 None：检索诚实回退纯词法，绝不伪造外部模型调用）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding: Option<Vec<f32>>,
    /// 重要度 `[0,1]`，缺省按 kind 与强化次数推算。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub importance: Option<f32>,
    /// 置信度 `[0,1]`，缺省 1.0。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f32>,
    /// 规范化正文的 SHA-256 十六进制，用于去重与内容变更检测。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
}

impl MemoryRecord {
    /// 校验记录字段，返回第一条不合法原因（fail-closed，不静默补全）。
    pub fn validate(&self) -> Result<(), MemoryError> {
        let trimmed = self.text.trim();
        if trimmed.is_empty() {
            return Err(MemoryError::InvalidText);
        }
        let runes = trimmed.chars().count();
        if runes > MAX_TEXT {
            return Err(MemoryError::TooLong { got: runes, max: MAX_TEXT });
        }
        if !KINDS.contains(&self.kind.as_str()) {
            return Err(MemoryError::InvalidKind(self.kind.clone()));
        }
        if !valid_scope(&self.scope) {
            return Err(MemoryError::InvalidScope(self.scope.clone()));
        }
        if let Some(status) = &self.status {
            if !STATUSES.contains(&status.as_str()) {
                return Err(MemoryError::InvalidStatus(status.clone()));
            }
        }
        if let Some(origin) = &self.origin {
            if !ORIGINS.contains(&origin.as_str()) {
                return Err(MemoryError::InvalidOrigin(origin.clone()));
            }
        }
        if let Some(importance) = self.importance {
            if !(0.0..=1.0).contains(&importance) {
                return Err(MemoryError::InvalidImportance(importance as f64));
            }
        }
        if let Some(confidence) = self.confidence {
            if !(0.0..=1.0).contains(&confidence) {
                return Err(MemoryError::InvalidConfidence(confidence as f64));
            }
        }
        if let Some(v) = &self.embedding {
            if v.len() > MAX_EMBED_DIM {
                return Err(MemoryError::InvalidEmbedding {
                    reason: format!("dim {} > {MAX_EMBED_DIM}", v.len()),
                });
            }
            if v.iter().any(|x| !x.is_finite()) {
                return Err(MemoryError::InvalidEmbedding {
                    reason: "non-finite value (NaN/Inf)".to_string(),
                });
            }
        }
        Ok(())
    }

    /// 用户手写或 pinned：Dreaming / 整理永不自动改写或过期（上游 `Fixed`，`tidy.go:61`）。
    pub fn is_fixed(&self) -> bool {
        self.pinned == Some(true) || self.origin.as_deref() == Some(ORIGIN_USER)
    }

    /// 仍在使用中（active / candidate）。上游 `live`，`tidy.go:63`。
    pub fn is_live(&self) -> bool {
        matches!(
            self.status.as_deref(),
            Some(STATUS_ACTIVE) | Some(STATUS_CANDIDATE)
        )
    }

    /// 规范化正文（比较同一用）。
    pub fn normalized_text(&self) -> String {
        norm(&self.text)
    }

    /// 标签规范化结果（不改写 `self`）。
    pub fn clean_tags(tags: &[String]) -> Vec<String> {
        clean_tags(tags)
    }

    /// 重算并写入 `content_hash`（基于规范化正文）。
    pub fn recompute_hash(&mut self) {
        self.content_hash = Some(content_hash_of(&self.text));
    }

    /// 解析时补齐缺省字段（status / origin / hash），返回校验后的记录。
    pub fn finalize(mut self) -> Result<Self, MemoryError> {
        if self.status.is_none() {
            self.status = Some(STATUS_ACTIVE.to_string());
        }
        if self.origin.is_none() {
            self.origin = Some(ORIGIN_INFERRED.to_string());
        }
        if self.content_hash.is_none() {
            self.content_hash = Some(content_hash_of(&self.text));
        }
        self.validate()?;
        Ok(self)
    }
}

// ────────────────────────────────────────────────────────────────────────────
// 纯函数工具
// ────────────────────────────────────────────────────────────────────────────

/// 作用域合法性（上游 `validScope`，`memory.go:394-404`）。
pub fn valid_scope(s: &str) -> bool {
    if s == SCOPE_GLOBAL {
        return true;
    }
    for prefix in [SCOPE_PROJECT_PREFIX, SCOPE_AGENT_PREFIX] {
        if let Some(rest) = s.strip_prefix(prefix) {
            let rest = rest.trim();
            return !rest.is_empty() && !rest.contains(&['\n', '\r'][..]);
        }
    }
    false
}

/// 标签规范化：去 `#`、小写、去空白、空白折成 `-`、去重、限长（上游 `CleanTags`，`memory.go:408-418`）。
pub fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        let trimmed = t.trim().trim_start_matches('#').trim();
        let lowered = trimmed.to_lowercase();
        let joined = lowered.split_whitespace().collect::<Vec<_>>().join("-");
        if !joined.is_empty() && joined.chars().count() <= MAX_TAG_LEN && !out.contains(&joined) {
            out.push(joined);
        }
    }
    out
}

/// 正文归一化：小写、空白折一、去句末 `.。!！ `（上游 `norm`，`memory.go:449-452`）。
pub fn norm(s: &str) -> String {
    let folded = s
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    folded.trim_end_matches(&['.', '。', '!', '！', ' '][..]).to_string()
}

/// 规范化正文的 SHA-256 十六进制（32 字符）。
pub fn content_hash_of(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(norm(text).as_bytes());
    let digest = hasher.finalize();
    hex_encode(&digest)
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// 生成新记忆 ID：`m_` + 6 字节随机十六进制（上游 `newID`，`memory.go:339-343`）。
pub fn new_id() -> String {
    let bytes = uuid::Uuid::new_v4();
    let raw = &bytes.as_bytes()[..6];
    let mut out = String::from("m_");
    out.push_str(&hex_encode(raw));
    out
}

// ────────────────────────────────────────────────────────────────────────────
// 过滤条件
// ────────────────────────────────────────────────────────────────────────────

/// 检索 / 列出时的过滤条件（上游 `memory.Query`，`search.go:15-22`）。
#[derive(Debug, Clone, Default)]
pub struct MemoryFilter {
    /// 限定作用域；空表示全部。
    pub scopes: Vec<String>,
    /// 限定 kind；空表示全部。
    pub kinds: Vec<String>,
    /// 必须同时包含的标签。
    pub tags: Vec<String>,
    /// 状态；缺省 [`STATUS_ACTIVE`]（上游 `search.go:100-102`）。
    pub status: Option<String>,
    /// 限定来源；空表示全部。
    pub origins: Vec<String>,
}

impl MemoryFilter {
    /// 记录是否命中过滤条件。
    pub fn matches(&self, m: &MemoryRecord) -> bool {
        let status = self.status.clone().unwrap_or_else(|| STATUS_ACTIVE.to_string());
        if m.status.as_deref() != Some(status.as_str()) {
            return false;
        }
        if !self.scopes.is_empty() && !self.scopes.contains(&m.scope) {
            return false;
        }
        if !self.kinds.is_empty() && !self.kinds.contains(&m.kind) {
            return false;
        }
        if !self.origins.is_empty()
            && !self
                .origins
                .iter()
                .any(|o| o.as_str() == m.origin.as_deref().unwrap_or(""))
        {
            return false;
        }
        if !self.tags.is_empty() {
            let tags = m.tags.as_deref().unwrap_or(&[]);
            for t in &self.tags {
                if !tags.contains(t) {
                    return false;
                }
            }
        }
        true
    }
}

// ────────────────────────────────────────────────────────────────────────────
// 手写 Error/Display（core 无 thiserror 依赖）
// ────────────────────────────────────────────────────────────────────────────

impl std::fmt::Display for MemoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MemoryError::InvalidText => write!(f, "记忆正文不能为空"),
            MemoryError::TooLong { got, max } => {
                write!(f, "记忆正文超长：{got} 字符（上限 {max}）")
            }
            MemoryError::InvalidKind(k) => write!(f, "不合法的 kind：{k:?}"),
            MemoryError::InvalidScope(s) => write!(f, "不合法的作用域：{s:?}"),
            MemoryError::InvalidStatus(s) => write!(f, "不合法的状态：{s:?}"),
            MemoryError::InvalidOrigin(s) => write!(f, "不合法的来源：{s:?}"),
            MemoryError::InvalidImportance(v) => write!(f, "importance 越界：{v}"),
            MemoryError::InvalidConfidence(v) => write!(f, "confidence 越界：{v}"),
            MemoryError::InvalidEmbedding { reason } => write!(f, "向量非法：{reason}"),
            MemoryError::NotFound(id) => write!(f, "记忆不存在：{id}"),
            MemoryError::Serialize(e) => write!(f, "序列化失败：{e}"),
            MemoryError::Io(e) => write!(f, "持久化 IO 失败：{e}"),
            MemoryError::Corrupt { path, detail } => {
                write!(f, "记忆文件损坏（{path}）：{detail}")
            }
            MemoryError::ImportFormat(e) => write!(f, "导入格式无法识别：{e}"),
            MemoryError::ImportRow { row, source } => {
                write!(f, "导入第 {row} 行失败：{source}")
            }
        }
    }
}

impl std::error::Error for MemoryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

impl From<std::io::Error> for MemoryError {
    fn from(e: std::io::Error) -> Self {
        MemoryError::Io(e.to_string())
    }
}

impl From<serde_json::Error> for MemoryError {
    fn from(e: serde_json::Error) -> Self {
        MemoryError::Serialize(e.to_string())
    }
}
