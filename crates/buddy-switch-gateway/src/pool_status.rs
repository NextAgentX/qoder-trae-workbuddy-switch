//! 账号卡片池状态（issue #342）。
//!
//! 主账号列表（WorkBuddy / Trae / Qoder）的卡片需要展示网关侧的两个**只读**治理态：
//!
//! - **已排除**：用户在网关账号池里显式排除（`gateway_pool_exclusions.json`）；
//! - **风控暂停**：风控 Store 把该账号置为 `Paused`（`risk_control.json`）。
//!
//! 这两个读口都是 **fail-open**：状态文件缺失 / 损坏 / 打不开 ⇒ 按「未排除、未暂停」
//! 降级，绝不因为风控或排除表的小故障让账号列表报错。
//!
//! ## 边界
//!
//! 本模块只做「只读查询 + 把四个字段写进账号视图 JSON」，不触发选号、不写风控状态、
//! 也不改动排除表。字段名走 camelCase，与前端 `AccountMeta` / Trae / Qoder 视图对齐。

use buddy_switch_core::modules::qoder::region::QoderRegion;
use buddy_switch_core::modules::region::Region;
use buddy_switch_core::modules::risk_control;
use buddy_switch_core::modules::trae::{region::TraeRegion, variant::TraeVariant};
use serde_json::{json, Value};

use crate::pool::exclusions;

/// 单个账号的池治理态（只读）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PoolAccountStatus {
    /// 是否被显式排除出网关账号池。
    pub excluded: bool,
    /// 排除备注（空串归一为 `None`）。
    pub excluded_note: Option<String>,
    /// 是否处于风控暂停。
    pub risk_paused: bool,
    /// 风控暂停原因（空串归一为 `None`）。
    pub risk_paused_reason: Option<String>,
}

/// 空串 / 纯空白归一为 `None`。
fn non_empty(value: Option<String>) -> Option<String> {
    match value {
        Some(text) if text.trim().is_empty() => None,
        Some(text) => Some(text),
        None => None,
    }
}

/// 纯计算：把「是否排除 / 排除备注 / 风控原因」换算成最终态（不碰文件，便于单测）。
fn build_status(
    excluded: bool,
    excluded_note: Option<String>,
    risk_paused_reason: Option<String>,
) -> PoolAccountStatus {
    let risk_paused = risk_paused_reason.is_some();
    PoolAccountStatus {
        excluded,
        excluded_note: non_empty(excluded_note),
        risk_paused,
        risk_paused_reason: non_empty(risk_paused_reason),
    }
}

/// 读排除表 + 风控暂停态。`uid` 为空时直接返回默认态。
fn read_status(product: &str, region: &str, exclusion_scope: &str, uid: &str) -> PoolAccountStatus {
    let uid = uid.trim();
    if uid.is_empty() {
        return PoolAccountStatus::default();
    }

    let excluded_map = exclusions::load_for(exclusion_scope);
    let excluded = excluded_map.contains_key(uid);
    let excluded_note = excluded_map.get(uid).cloned();

    let risk_paused_reason = risk_control::risk_paused_reason(product, region, uid);
    build_status(excluded, excluded_note, risk_paused_reason)
}

/// 把四个 camelCase 字段写进账号视图对象；视图不是对象时静默跳过（不 panic）。
fn write_view(meta: &mut Value, status: &PoolAccountStatus) {
    let Some(object) = meta.as_object_mut() else {
        return;
    };
    object.insert("excluded".to_owned(), json!(status.excluded));
    object.insert("excludedNote".to_owned(), json!(status.excluded_note));
    object.insert("riskPaused".to_owned(), json!(status.risk_paused));
    object.insert(
        "riskPausedReason".to_owned(),
        json!(status.risk_paused_reason),
    );
}

/// 给 WorkBuddy 账号视图附加池状态。
pub fn annotate_wb(meta: &mut Value, region: Region, uid: &str) {
    let scope = format!("wb:{}", region.as_str());
    let status = read_status("workbuddy", region.as_str(), &scope, uid);
    write_view(meta, &status);
}

/// 给 Trae 账号视图附加池状态（排除作用域按程序位变体，风控区域按所在国内/国际区域）。
pub fn annotate_trae(meta: &mut Value, variant: TraeVariant, region: TraeRegion, uid: &str) {
    let scope = format!("trae:{}", variant.as_str());
    let status = read_status("trae", region.as_str(), &scope, uid);
    write_view(meta, &status);
}

/// 给 Qoder 账号视图附加池状态。
pub fn annotate_qoder(meta: &mut Value, region: QoderRegion, uid: &str) {
    let scope = format!("qoder:{}", region.as_str());
    let status = read_status("qoder", region.as_str(), &scope, uid);
    write_view(meta, &status);
}

/// 给整张 Trae 账号总览（`{ "accounts": [...] }`）批量附加池状态。
///
/// Trae 视图的账号 id 字段是 `userId`；缺失/空串 ⇒ 跳过该账号（不写默认态）。
pub fn annotate_trae_overview(overview: &mut Value, variant: TraeVariant) {
    let Some(accounts) = overview.get_mut("accounts").and_then(|v| v.as_array_mut()) else {
        return;
    };
    let region = variant.region();
    let scope = format!("trae:{}", variant.as_str());
    for account in accounts.iter_mut() {
        let uid = account.get("userId").and_then(|v| v.as_str()).unwrap_or("");
        let status = read_status("trae", region.as_str(), &scope, uid);
        write_view(account, &status);
    }
}

/// 给整张 Qoder 账号总览（`{ "accounts": [...] }`）批量附加池状态。
pub fn annotate_qoder_overview(overview: &mut Value, region: QoderRegion) {
    let Some(accounts) = overview.get_mut("accounts").and_then(|v| v.as_array_mut()) else {
        return;
    };
    let scope = format!("qoder:{}", region.as_str());
    for account in accounts.iter_mut() {
        let uid = account.get("uid").and_then(|v| v.as_str()).unwrap_or("");
        let status = read_status("qoder", region.as_str(), &scope, uid);
        write_view(account, &status);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use buddy_switch_core::modules::qoder::region::QoderRegion;

    #[test]
    fn build_status_keeps_exclusion_and_risk_state() {
        let status = build_status(
            true,
            Some("留给客户端".to_owned()),
            Some("命中限流".to_owned()),
        );
        assert!(status.excluded);
        assert_eq!(status.excluded_note.as_deref(), Some("留给客户端"));
        assert!(status.risk_paused);
        assert_eq!(status.risk_paused_reason.as_deref(), Some("命中限流"));
    }

    #[test]
    fn build_status_defaults_when_no_state() {
        let status = build_status(false, None, None);
        assert!(!status.excluded);
        assert!(status.excluded_note.is_none());
        assert!(!status.risk_paused);
        assert!(status.risk_paused_reason.is_none());
    }

    #[test]
    fn build_status_normalizes_blank_notes_to_none() {
        let status = build_status(true, Some("   ".to_owned()), Some("".to_owned()));
        assert!(status.excluded);
        assert!(status.excluded_note.is_none());
        assert!(status.risk_paused);
        assert!(status.risk_paused_reason.is_none());
    }

    #[test]
    fn write_view_writes_four_camelcase_fields_on_object() {
        let mut meta = json!({ "uid": "u1" });
        write_view(
            &mut meta,
            &PoolAccountStatus {
                excluded: true,
                excluded_note: Some("备注".to_owned()),
                risk_paused: true,
                risk_paused_reason: Some("原因".to_owned()),
            },
        );
        assert_eq!(meta["excluded"], json!(true));
        assert_eq!(meta["excludedNote"], json!("备注"));
        assert_eq!(meta["riskPaused"], json!(true));
        assert_eq!(meta["riskPausedReason"], json!("原因"));
    }

    #[test]
    fn write_view_skips_non_object_without_panic() {
        let mut arr: Value = json!([1, 2, 3]);
        write_view(&mut arr, &PoolAccountStatus::default());
        assert_eq!(arr, json!([1, 2, 3]));

        let mut null: Value = Value::Null;
        write_view(&mut null, &PoolAccountStatus::default());
        assert!(null.is_null());
    }

    #[test]
    fn annotate_wb_empty_uid_writes_defaults_and_non_object_is_left_alone() {
        let mut meta = json!({ "uid": "" });
        annotate_wb(&mut meta, Region::Cn, "");
        assert_eq!(meta["excluded"], json!(false));
        assert_eq!(meta["riskPaused"], json!(false));
        assert!(meta["excludedNote"].is_null());
        assert!(meta["riskPausedReason"].is_null());

        let mut non_object: Value = json!("not-an-object");
        annotate_wb(&mut non_object, Region::Global, "");
        assert_eq!(non_object, json!("not-an-object"));
    }

    #[test]
    fn annotate_qoder_overview_is_fail_open_on_missing_or_empty_accounts() {
        // 无 accounts 键 / 非数组 / null —— 都不得 panic
        let mut missing: Value = json!({});
        annotate_qoder_overview(&mut missing, QoderRegion::Cn);

        let mut null: Value = Value::Null;
        annotate_qoder_overview(&mut null, QoderRegion::Global);

        let mut accounts: Value = json!({ "accounts": [ { "uid": "" }, { "uid": "  " } ] });
        annotate_qoder_overview(&mut accounts, QoderRegion::Cn);
        let first = &accounts["accounts"][0];
        assert_eq!(first["excluded"], json!(false));
        assert_eq!(first["riskPaused"], json!(false));
    }
}
