//! 双上游融合 · COMP-04 导入链接通道 Added 三态只读验证预览逻辑层。
//!
//! 直接复用 core `fusion_nonfile` 的 `ImportLinkChannel` 与 `AgentAdapterBackend::verify`：
//! - 不调用 `apply`、不写任何磁盘配置、不启动外部进程、不自动唤起深链；
//! - `probe=None`（上游 `Added == nil`）与 `known=false`（探测读取失败）都返回 `Unknown`，
//!   用户可见文案严格为 `请在目标应用确认`，绝不谎报“已接入”或“未接入”；
//! - 只有上游 `(added=true, known=true)` 探测确认为 `Added` 时才返回“已接入”。
//!
//! 不依赖 `tauri` crate，供 Tauri 命令与 server HTTP handler 共用。

use std::path::Path;

use buddy_switch_core::modules::fusion_nonfile::backend::UnknownReason;
use buddy_switch_core::modules::fusion_nonfile::import_link_channel::{
    build_cindy_import_url, cindy_added_probe, decode_cindy_import_payload, ImportLinkChannel,
    CINDY_IMPORT_SCHEME,
};
use buddy_switch_core::modules::fusion_nonfile::{
    AddedStatus, AgentAdapterBackend, ApplyReceipt, ChannelKind, ConnectPlan,
};
use serde_json::{json, Value};

fn build_preview_plan() -> (ConnectPlan, ApplyReceipt) {
    let plan = ConnectPlan {
        agent_id: "cindy".to_string(),
        channel_kind: ChannelKind::ImportLink,
        spec: json!({ "source": "fusion_nonfile_link_verify_preview" }),
    };
    let receipt = ApplyReceipt {
        receipt_id: "preview-only-no-apply".to_string(),
        channel_kind: ChannelKind::ImportLink,
        plan_digest: "preview-only".to_string(),
        snapshot: None,
        outcome: json!({ "preview": true }),
        restored: false,
        created_at_unix_ms: 0,
    };
    (plan, receipt)
}

/// 纯只读 Added 三态验证预览。
///
/// - `probe_mode`：`None`/`"none"`（默认无探测器，刚唤起链接待确认）、`"read_failed"`/`"unknown"`
///   （`known=false`）、`"not_added"`（`added=false, known=true`）、`"added"`（`added=true, known=true`）、
///   `"sqlite_probe"`（对 `probe_db_path` 运行 core 真实只读 SQL `cindy_added_probe`）。
/// - `api_key`：仅用于在内存中构造真实 `cindy://` 载荷并用 `decode_cindy_import_payload` 解码校验，
///   返回前强制把 `auth.apiKey` 替换为 `"***"`，绝不回显明文密钥或含密钥的 base64 字符串。
pub fn run_fusion_nonfile_link_verify_preview(
    probe_mode: Option<String>,
    gateway_base_url: Option<String>,
    api_key: Option<String>,
    probe_db_path: Option<String>,
) -> Result<Value, String> {
    let raw_base = gateway_base_url.unwrap_or_else(|| "http://127.0.0.1:57891".to_string());
    let base_url = raw_base.trim().trim_end_matches('/').to_string();
    let base_url = if base_url.is_empty() {
        "http://127.0.0.1:57891".to_string()
    } else {
        base_url
    };
    if base_url.len() > 512 || base_url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("gatewayBaseUrl 含非法空白/控制字符或超过 512 字节".to_string());
    }

    let mode = probe_mode.unwrap_or_else(|| "none".to_string());
    let channel = ImportLinkChannel::new();

    match mode.as_str() {
        "none" => {
            // ImportLinkChannel::new() 默认 probe=None，对应上游 Added == nil（未提供探测）。
        }
        "read_failed" | "unknown" => {
            channel.probe_store().set_probe(|| (false, false));
        }
        "not_added" => {
            channel.probe_store().set_probe(|| (false, true));
        }
        "added" => {
            channel.probe_store().set_probe(|| (true, true));
        }
        "sqlite_probe" => {
            let db = probe_db_path
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "probeMode=sqlite_probe 时必须提供非空 probeDbPath".to_string())?;
            let gw = base_url.clone();
            channel
                .probe_store()
                .set_probe(move || cindy_added_probe(Path::new(&db), &gw));
        }
        other => {
            return Err(format!(
                "未知 probeMode `{other}`（允许：none / read_failed / not_added / added / sqlite_probe）"
            ));
        }
    }

    let (plan, receipt) = build_preview_plan();
    let report = channel.verify(&plan, &receipt).map_err(|e| e.to_string())?;

    // 安全兜底不变量：未确认 Added 时绝不允许返回“已接入”文案。
    if !report.status.is_confirmed_added() && report.user_message() == "已接入" {
        return Err("内部安全不变量触发：未确认 Added 却返回了已接入文案".to_string());
    }

    let (status_kind, unknown_reason): (&str, Option<&str>) = match report.status {
        AddedStatus::Added => ("added", None),
        AddedStatus::NotAdded => ("not_added", None),
        AddedStatus::Unknown { reason } => {
            let r = match reason {
                UnknownReason::NoProbeExposed => "no_probe_exposed",
                UnknownReason::ProbeReadFailed => "probe_read_failed",
            };
            ("unknown", Some(r))
        }
    };

    let key_for_link = api_key.unwrap_or_default();
    let raw_link = build_cindy_import_url(&base_url, &key_for_link);
    let mut masked_payload = decode_cindy_import_payload(&raw_link).map_err(|e| e.to_string())?;
    if let Some(obj) = masked_payload.get_mut("auth").and_then(Value::as_object_mut) {
        if obj.get("apiKey").and_then(Value::as_str).map(|s| !s.is_empty()).unwrap_or(false) {
            obj.insert("apiKey".to_string(), json!("***"));
        }
    }
    let endpoints_count = masked_payload
        .get("endpoints")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);

    Ok(json!({
        "ok": true,
        "channelKind": "import_link",
        "statusKind": status_kind,
        "unknownReason": unknown_reason,
        "userFacingLabel": report.user_message(),
        "isConfirmedAdded": report.status.is_confirmed_added(),
        "checksPassed": report.checks_passed,
        "checksFailed": report.checks_failed,
        "linkPreview": {
            "scheme": CINDY_IMPORT_SCHEME,
            "maskedPayload": masked_payload,
            "endpointsCount": endpoints_count,
        },
        "readOnly": true,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_no_probe_is_confirm_prompt_and_never_added() {
        let v = run_fusion_nonfile_link_verify_preview(None, None, None, None).unwrap();
        assert_eq!(v["statusKind"], json!("unknown"));
        assert_eq!(v["unknownReason"], json!("no_probe_exposed"));
        assert_eq!(v["userFacingLabel"], json!("请在目标应用确认"));
        assert_eq!(v["isConfirmedAdded"], json!(false));
        assert_ne!(v["userFacingLabel"], json!("未接入"));
    }

    #[test]
    fn read_failed_probe_is_confirm_prompt_not_not_added() {
        for m in ["read_failed", "unknown"] {
            let v = run_fusion_nonfile_link_verify_preview(Some(m.into()), None, None, None).unwrap();
            assert_eq!(v["statusKind"], json!("unknown"));
            assert_eq!(v["unknownReason"], json!("probe_read_failed"));
            assert_eq!(v["userFacingLabel"], json!("请在目标应用确认"));
            assert_ne!(v["userFacingLabel"], json!("未接入"), "known=false 绝不可当成未接入");
            assert_ne!(v["userFacingLabel"], json!("已接入"));
        }
    }

    #[test]
    fn explicit_not_added_shows_not_added() {
        let v =
            run_fusion_nonfile_link_verify_preview(Some("not_added".into()), None, None, None).unwrap();
        assert_eq!(v["statusKind"], json!("not_added"));
        assert_eq!(v["userFacingLabel"], json!("未接入"));
        assert_eq!(v["isConfirmedAdded"], json!(false));
    }

    #[test]
    fn confirmed_added_shows_added_only_when_known_true() {
        let v = run_fusion_nonfile_link_verify_preview(Some("added".into()), None, None, None).unwrap();
        assert_eq!(v["statusKind"], json!("added"));
        assert_eq!(v["userFacingLabel"], json!("已接入"));
        assert_eq!(v["isConfirmedAdded"], json!(true));
        assert!(v["checksFailed"].as_array().unwrap().is_empty());
    }

    #[test]
    fn api_key_is_masked_and_never_leaks_in_response_json() {
        let secret = "sk-cindy-verysecret-9876543210abcdef";
        let v = run_fusion_nonfile_link_verify_preview(
            Some("none".into()),
            Some("http://127.0.0.1:3456/".into()),
            Some(secret.into()),
            None,
        )
        .unwrap();
        let s = v.to_string();
        assert!(!s.contains(secret), "响应 JSON 绝不能泄露明文 apiKey: {s}");
        assert_eq!(v["linkPreview"]["maskedPayload"]["auth"]["apiKey"], json!("***"));
        assert_eq!(v["linkPreview"]["scheme"], json!("cindy://provider/import?"));
        assert_eq!(v["linkPreview"]["endpointsCount"], json!(3));
        assert_eq!(
            v["linkPreview"]["maskedPayload"]["endpoints"][0]["baseUrl"],
            json!("http://127.0.0.1:3456")
        );
    }

    #[test]
    fn real_sqlite_probe_missing_file_reports_known_not_added() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("cindy-missing.db");
        let v = run_fusion_nonfile_link_verify_preview(
            Some("sqlite_probe".into()),
            Some("http://127.0.0.1:3456".into()),
            None,
            Some(missing.to_string_lossy().into_owned()),
        )
        .unwrap();
        // core `cindy_added_probe` 对 DB 文件不存在返回 (false, true) → NotAdded。
        assert_eq!(v["statusKind"], json!("not_added"));
        assert_eq!(v["userFacingLabel"], json!("未接入"));
    }

    #[test]
    fn real_sqlite_probe_corrupt_db_returns_confirm_prompt_via_real_sql_read() {
        let tmp = tempfile::tempdir().unwrap();
        let bad = tmp.path().join("cindy-corrupt.db");
        std::fs::write(&bad, b"not a sqlite database header at all ...").unwrap();
        let v = run_fusion_nonfile_link_verify_preview(
            Some("sqlite_probe".into()),
            Some("http://127.0.0.1:3456".into()),
            None,
            Some(bad.to_string_lossy().into_owned()),
        )
        .unwrap();
        // 真实 SQLite 只读连接后 SELECT 查询失败 → (false, false) → Unknown{ProbeReadFailed}。
        assert_eq!(v["statusKind"], json!("unknown"));
        assert_eq!(v["unknownReason"], json!("probe_read_failed"));
        assert_eq!(v["userFacingLabel"], json!("请在目标应用确认"));
        // 确认文件内容未被只读探测篡改。
        assert_eq!(
            std::fs::read(&bad).unwrap(),
            b"not a sqlite database header at all ...".to_vec()
        );
    }

    #[test]
    fn unknown_probe_mode_is_rejected() {
        assert!(run_fusion_nonfile_link_verify_preview(
            Some("bogus".into()),
            None,
            None,
            None
        )
        .is_err());
    }

    #[test]
    fn sqlite_probe_without_path_is_rejected() {
        assert!(run_fusion_nonfile_link_verify_preview(
            Some("sqlite_probe".into()),
            None,
            None,
            Some("   ".into())
        )
        .is_err());
    }

    #[test]
    fn invalid_gateway_base_url_with_whitespace_rejected() {
        assert!(run_fusion_nonfile_link_verify_preview(
            None,
            Some("http://127.0.0.1:3456 bad host".into()),
            None,
            None
        )
        .is_err());
    }
}
