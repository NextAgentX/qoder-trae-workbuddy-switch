//! fusion_memory 测试套件（按子模块拆分；确定性时钟与本地替身，无外部模型调用）。

pub mod dreaming;
pub mod lexical;
pub mod model;
pub mod store;
pub mod vector;

use chrono::Utc;

use super::model::{MemoryRecord, STATUS_ACTIVE};

/// 测试夹具：一条已 finalize 的记录。
pub fn fixture_record(id: &str, text: &str, kind: &str, scope: &str) -> MemoryRecord {
    let now = Utc::now();
    let rec = MemoryRecord {
        id: id.to_string(),
        text: text.to_string(),
        kind: kind.to_string(),
        scope: scope.to_string(),
        tags: None,
        why: None,
        origin: Some(super::model::ORIGIN_INFERRED.to_string()),
        status: Some(STATUS_ACTIVE.to_string()),
        superseded_by: None,
        pinned: Some(false),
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
        content_hash: None,
    };
    rec.finalize().expect("夹具记录应通过校验")
}

/// 测试夹具：跳过 finalize 校验（用于构造非法值后再调 `validate()` 的用例）。
pub fn raw_record(id: &str, text: &str, kind: &str, scope: &str) -> MemoryRecord {
    let now = Utc::now();
    MemoryRecord {
        id: id.to_string(),
        text: text.to_string(),
        kind: kind.to_string(),
        scope: scope.to_string(),
        tags: None,
        why: None,
        origin: Some(super::model::ORIGIN_INFERRED.to_string()),
        status: Some(STATUS_ACTIVE.to_string()),
        superseded_by: None,
        pinned: Some(false),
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
        content_hash: None,
    }
}
