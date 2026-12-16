//! A2 · 写前预检：在切号 / 保活 / 任何写入之前，先校验「预期路径、进程名、字段、
//! 版本区间」是否仍成立。不符则返回 `err.upstream.changed` 结构化错误，**预检失败
//! 0 写入**（见方向稿 §A2 验收口径）。
//!
//! ## 边界
//!
//! - 预检是**纯决策**：不读客户端安装包、不提取凭据；只比对账号 / 文件 / 进程快照。
//! - 任何预检失败都必须在写入路径之前返回；本模块不提供任何写文件函数。
//! - 错误证据含：期望值、实际值、客户端版本、路径或进程名（前端据此给下一步）。

use serde_json::Value;

use super::error_code::{AppError, ErrorCode};
use super::platform_manifest;

/// 预检检查项种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreconditionKind {
    /// 认证文件所在路径可定位（上游把目录搬走时不成立）。
    AuthFileAccessible,
    /// 运行进程名与预期匹配（上游改进程名时不成立）。
    ProcessMatches,
    /// 账号 / 认证信封里必备字段齐全（上游改字段名时不成立）。
    FieldPresent,
    /// 客户端版本落在已验证区间内。
    VersionRange,
}

impl PreconditionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PreconditionKind::AuthFileAccessible => "auth_file_accessible",
            PreconditionKind::ProcessMatches => "process_matches",
            PreconditionKind::FieldPresent => "field_present",
            PreconditionKind::VersionRange => "version_range",
        }
    }
}

/// 一条预检失败记录（结构化证据，可下发前端渲染）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreconditionFailure {
    pub kind: PreconditionKind,
    /// 期望值（清单 / 旧路径 / 预期进程名等）。
    pub expected: String,
    /// 实际探测到的值。
    pub actual: String,
    /// 出问题的文件路径或进程名（脱敏：不含用户目录之外的敏感段）。
    pub location: String,
}

impl PreconditionFailure {
    pub fn new(
        kind: PreconditionKind,
        expected: impl Into<String>,
        actual: impl Into<String>,
        location: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            expected: expected.into(),
            actual: actual.into(),
            location: location.into(),
        }
    }
}

/// 各平台账号记录里写入前必须齐全的字段。
///
/// 数据源是 `platforms/<id>/manifest.json` 的 `authFile` 段：先按 manifest 声明的信封
/// `kind` 对齐到本仓账号记录键，再按平台分流 —— 新增平台先在 manifest 声明 `authFile`，
/// 再在这里补对应记录键，不把 WorkBuddy 信封形状硬编码进通用预检。
///
/// manifest 的 `authFile.fields` 描述上游信封字段（`session-credential` /
/// `refresh-credential`），与账号库记录键不同名；本表是 kind → 记录键的对齐映射。
/// manifest 读不到 / kind 未知时回落通用清单（保守：宁可多查一个字段，也不漏预检）。
fn required_fields_for(product: &str) -> &'static [&'static str] {
    let kind = platform_manifest::load_manifest(&platform_manifest::repo_root(), product)
        .ok()
        .and_then(|manifest| manifest.auth_file)
        .map(|auth_file| auth_file.kind);
    match kind.as_deref() {
        // Trae 记录键为 `UserID`（serde rename）/ `jwt` / `refresh_token`。
        Some("trae-cloud-ide") => &["UserID", "jwt", "refresh_token"],
        // `workbuddy-session` / `qoder-cosy` / 未知 kind 走通用记录键清单。
        _ => &["uid", "access_token", "refresh_token"],
    }
}

/// 校验账号对象必备字段是否齐全；返回缺失项列表（空 = 通过）。
///
/// `product` 为平台稳定标识（`workbuddy` / `trae` / `qoder` …），决定按哪份清单预检。
pub fn missing_required_fields_for(product: &str, account: &Value) -> Vec<PreconditionFailure> {
    let mut failures = Vec::new();
    for field in required_fields_for(product) {
        // 加密信封是对象（`$wbEncrypted`）：视为在场，交给下游信封分支判定；
        // 只有真缺失 / 空串才判预检失败，避免把「已加密」误报成「缺字段」。
        let present = match account.get(*field) {
            Some(Value::String(value)) => !value.trim().is_empty(),
            Some(Value::Object(_)) => true,
            _ => false,
        };
        if !present {
            failures.push(PreconditionFailure::new(
                PreconditionKind::FieldPresent,
                format!("字段 `{field}` 非空"),
                "字段缺失或为空",
                format!("account.{field}"),
            ));
        }
    }
    failures
}

/// 校验 WorkBuddy 账号必备字段（兼容旧调用方的薄包装）。
pub fn missing_required_fields(account: &Value) -> Vec<PreconditionFailure> {
    missing_required_fields_for("workbuddy", account)
}

/// 进程名比对：实际进程名（去掉 `.exe` / `.app` / `.bin` 后缀）必须落在预期 stem
/// 列表里（大小写不敏感）。
pub fn process_name_matches(expected_stems: &[&str], actual: &str) -> bool {
    let actual = actual.trim().to_ascii_lowercase();
    if actual.is_empty() {
        return false;
    }
    let stem = actual
        .split_once('.')
        .map(|(name, _)| name)
        .unwrap_or(actual.as_str());
    expected_stems
        .iter()
        .any(|expected| stem == expected.to_ascii_lowercase())
}

/// 构造 `err.upstream.changed` 的带码错误字符串（wire 编码）。
///
/// 证据参数逐项带上：期望 / 实际 / 客户端版本 / 路径或进程名；前端认码后按当前
/// 语言重渲染，认不出时仍显示中文兜底句。
pub fn encode_upstream_changed(failures: &[PreconditionFailure]) -> String {
    let primary = failures.first();
    let text = match primary {
        Some(failure) => format!(
            "上游客户端状态已变化（{}）：期望 {}，实际 {}。为避免写入半生效状态，本次操作已中止。",
            failure.kind.as_str(),
            failure.expected,
            failure.actual,
        ),
        None => "上游客户端状态已变化，本次操作已中止。".to_string(),
    };
    let mut error = AppError::new(ErrorCode::UpstreamChanged, text);
    if let Some(failure) = primary {
        error = error
            .with("expected", failure.expected.as_str())
            .with("actual", failure.actual.as_str())
            .with("pathOrProcess", failure.location.as_str());
    }
    // 客户端版本由调用方在已知时补进参数；预检层读不到就留空。
    error.to_wire()
}

/// 按平台做写前预检：该平台必备字段齐全才允许继续。
///
/// 返回 `Ok(())` 表示预检通过；`Err` 是带 `err.upstream.changed` 码的 wire 字符串。
/// 调用方必须在任何文件写入之前调用本函数；失败时不得落盘。
pub fn check_account_for(product: &str, account: &Value) -> Result<(), String> {
    let failures = missing_required_fields_for(product, account);
    if failures.is_empty() {
        return Ok(());
    }
    Err(encode_upstream_changed(&failures))
}

/// 切号写前预检（WorkBuddy，兼容旧调用方）。
pub fn check_switch_target(account: &Value) -> Result<(), String> {
    check_account_for("workbuddy", account)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::error_code::{decode_wire, ErrorCode};
    use serde_json::json;

    /// 字段缺失 ⇒ 预检失败，且错误带 `err.upstream.changed` 码与证据参数。
    #[test]
    fn missing_fields_fail_precondition_with_upstream_code() {
        let account = json!({ "uid": "uid-1", "refresh_token": "rt-1" });
        let failures = missing_required_fields(&account);
        assert!(failures
            .iter()
            .any(|f| f.location == "account.access_token"));

        let wire = encode_upstream_changed(&failures);
        let decoded = decode_wire(&wire);
        assert_eq!(decoded.code, Some(ErrorCode::UpstreamChanged));
        // 证据参数必须带上期望 / 实际 / 位置。
        let params: Vec<&str> = decoded.params.iter().map(|(k, _)| k.as_str()).collect();
        assert!(params.contains(&"expected"));
        assert!(params.contains(&"actual"));
        assert!(params.contains(&"pathOrProcess"));
        // 可见文本是纯中文（不带结构尾）。
        assert!(!decoded.text.contains(super::super::error_code::WIRE_SEP));
    }

    /// 字段齐全 ⇒ 预检放行。
    #[test]
    fn complete_account_passes_precondition() {
        let account = json!({
            "uid": "uid-1",
            "access_token": "at-1",
            "refresh_token": "rt-1",
        });
        assert!(check_switch_target(&account).is_ok());
        assert!(missing_required_fields(&account).is_empty());
    }

    /// 各平台必备字段清单与 manifest 对齐：缺 `refresh_token` 时三平台都判不通过；
    /// 各平台完整记录按其账号库真实键构造，预检放行。
    #[test]
    fn per_platform_required_fields_are_manifest_aligned() {
        // WB / Qoder 记录键：`uid` / `access_token` / `refresh_token`。
        let partial = json!({"uid": "u", "access_token": "a"});
        for product in ["workbuddy", "qoder"] {
            assert!(
                missing_required_fields_for(product, &partial)
                    .iter()
                    .any(|f| f.location == "account.refresh_token"),
                "{product} 缺 refresh_token 必须预检失败"
            );
        }
        let wb_complete = json!({"uid": "u", "access_token": "a", "refresh_token": "r"});
        assert!(missing_required_fields_for("workbuddy", &wb_complete).is_empty());
        assert!(check_account_for("qoder", &wb_complete).is_ok());

        // Trae 记录键：`UserID` / `jwt` / `refresh_token`。
        let trae_partial = json!({"UserID": "u", "jwt": "j"});
        assert!(
            missing_required_fields_for("trae", &trae_partial)
                .iter()
                .any(|f| f.location == "account.refresh_token"),
            "trae 缺 refresh_token 必须预检失败"
        );
        let trae_complete = json!({"UserID": "u", "jwt": "j", "refresh_token": "r"});
        assert!(missing_required_fields_for("trae", &trae_complete).is_empty());
        assert!(check_account_for("trae", &trae_complete).is_ok());
    }

    /// Trae 缺会话凭据（`jwt`）时预检必须拦下，且错误带 `err.upstream.changed` 码。
    #[test]
    fn trae_missing_session_credential_is_rejected() {
        let account = json!({"UserID": "u", "refresh_token": "r"});
        let failures = missing_required_fields_for("trae", &account);
        assert!(failures.iter().any(|f| f.location == "account.jwt"));
        let wire = encode_upstream_changed(&failures);
        assert_eq!(
            decode_wire(&wire).code,
            Some(ErrorCode::UpstreamChanged)
        );
    }

    /// 进程名比对：stem 命中即放行，空名 / 改名都判不匹配。
    #[test]
    fn process_name_matching_is_case_insensitive_and_rejects_rename() {
        let expected = &["workbuddy", "WorkBuddy"];
        assert!(process_name_matches(expected, "WorkBuddy.exe"));
        assert!(process_name_matches(expected, "workbuddy"));
        assert!(!process_name_matches(expected, "renamed-client.exe"));
        assert!(!process_name_matches(expected, ""));
    }
}
