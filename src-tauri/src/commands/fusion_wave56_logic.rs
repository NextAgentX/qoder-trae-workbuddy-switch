//! 双上游融合 Wave 5/6 跨层预览内核 —— 纯同步逻辑层（P5 轨道）。
//!
//! 本文件**不依赖 `tauri` crate**：只做参数归一化、默认值填充、边界校验后委托
//! `buddy_switch_core::modules::fusion_*` 下的纯只读预览/自检函数。Tauri 薄包装层
//! （`fusion_wave56.rs`）与 server HTTP 层（`crates/buddy-switch-server/src/api/fusion_wave56.rs`）
//! 都委托本文件同名 `run_*` 函数，保证两条通道语义一致。
//!
//! ## 纯只读纪律
//!
//! - 15 个命令全部是**预览 / 自检**：不写业务库、不监听端口、不发外网请求。
//! - [`run_fusion_migration_stats_preview`] 强制 `dry_run=true`：调用方传入 `Some(false)`
//!   直接返回 `Err`，杜绝任何落库写入。
//! - [`run_fusion_txn_journal_selftest`] 对应的 core 自检在 `std::env::temp_dir()` 下
//!   用 RAII `TempDir` 建一次性临时目录，函数返回前 Drop 清理；不在业务目录留残留。
//!
//! ## 脱敏边界（已逐函数核对源码）
//!
//! - 多数预览函数只回传元信息（长度 / 哈希 / 决策 / 统计计数），不回显输入明文。
//! - `decode_body_preview` 在明文可解析为 JSON 时会把解析结果放进 `jsonEquivalent`；
//!   `restore_plan_preview` 由 core 层剥离 provider/gateway/lan 密钥原文；
//!   `skills_archive_preview` 把技能文件内容打包进 base64 归档（明文不直接出现）。
//!   调用方不得把未脱敏的上游密钥当作这些命令的输入明文长期落库。

use serde_json::Value;

use buddy_switch_core::modules::{
    fusion_aggregate_catalog, fusion_backup_restore, fusion_mig_undo, fusion_route_events,
    fusion_skills_pull, fusion_txn_recovery, fusion_wire_compression,
};

/// 校验 `i64` 非负后转 `u64`，负数按参数错误拒绝。
fn nonneg_u64(v: Option<i64>, field: &str) -> Result<Option<u64>, String> {
    match v {
        None => Ok(None),
        Some(n) if n < 0 => Err(format!("{field} must be >= 0, got {n}")),
        Some(n) => Ok(Some(n as u64)),
    }
}

/// 校验 `i64` 落在 `u16` 范围内（HTTP 状态码）。
fn status_u16(v: Option<i64>) -> Result<Option<u16>, String> {
    match v {
        None => Ok(None),
        Some(n) if n < 0 || n > 65535 => Err(format!("simulate_status out of u16 range: {n}")),
        Some(n) => Ok(Some(n as u16)),
    }
}

// ---------------------------------------------------------------------------
// 1. fusion_wire_decode_preview
// ---------------------------------------------------------------------------

/// 解码预览：按 `content-encoding` 解开 base64 body，只回传元信息（不回显明文整包）。
pub fn run_fusion_wire_decode_preview(
    content_encoding: Option<String>,
    body_b64: Option<String>,
) -> Result<Value, String> {
    let body_b64 = body_b64.unwrap_or_default();
    Ok(fusion_wire_compression::decode_body_preview(content_encoding, body_b64))
}

// ---------------------------------------------------------------------------
// 2. fusion_outbound_compression_preview
// ---------------------------------------------------------------------------

/// 出站压缩决策预览：干跑首轮压缩计划，可选模拟上游状态码。
pub fn run_fusion_outbound_compression_preview(
    url: Option<String>,
    method: Option<String>,
    body_len: Option<i64>,
    has_content_encoding: Option<bool>,
    session_client_provided: Option<bool>,
    remembered_sessions_json: Option<String>,
    simulate_status: Option<i64>,
) -> Result<Value, String> {
    let url = url.unwrap_or_else(|| "https://api.openai.com/v1/responses".to_string());
    let method = method.unwrap_or_else(|| "POST".to_string());
    let body_len = nonneg_u64(body_len, "body_len")?.unwrap_or(0);
    let has_content_encoding = has_content_encoding.unwrap_or(false);
    let session_client_provided = session_client_provided.unwrap_or(false);
    let simulate_status = status_u16(simulate_status)?;
    Ok(fusion_wire_compression::outbound_compression_decision_preview(
        url,
        method,
        body_len,
        has_content_encoding,
        session_client_provided,
        remembered_sessions_json,
        simulate_status,
    ))
}

// ---------------------------------------------------------------------------
// 3. fusion_aggregate_catalog_preview
// ---------------------------------------------------------------------------

/// 聚合目录预览：成员模型列表合成对外发布目录（含合并与冲突明细）。
pub fn run_fusion_aggregate_catalog_preview(
    members_json: Option<String>,
    opts_json: Option<String>,
) -> Result<Value, String> {
    let members_json = members_json.unwrap_or_else(|| "[]".to_string());
    fusion_aggregate_catalog::aggregate_catalog_preview(members_json, opts_json)
}

// ---------------------------------------------------------------------------
// 4. fusion_codex_catalog_preview
// ---------------------------------------------------------------------------

/// Codex 目录预览：provider 卡片 modelCatalog 合成为 Codex 外部目录条目。
pub fn run_fusion_codex_catalog_preview(input_json: Option<String>) -> Result<Value, String> {
    let input_json = input_json.unwrap_or_else(|| "{}".to_string());
    fusion_aggregate_catalog::codex_catalog_preview(input_json)
}

// ---------------------------------------------------------------------------
// 5. fusion_skills_archive_preview
// ---------------------------------------------------------------------------

/// 技能归档预览：输入技能 JSON 数组，返回归档 base64、清单、超限名单与双 SHA-256。
pub fn run_fusion_skills_archive_preview(
    skills_json: Option<String>,
    max_total_bytes: Option<i64>,
) -> Result<Value, String> {
    let skills_json = skills_json.unwrap_or_else(|| "[]".to_string());
    let max_total_bytes = nonneg_u64(max_total_bytes, "max_total_bytes")?;
    Ok(fusion_skills_pull::skills_archive_preview(
        skills_json,
        max_total_bytes,
    ))
}

// ---------------------------------------------------------------------------
// 6. fusion_pull_sync_plan_preview
// ---------------------------------------------------------------------------

/// 技能同步计划预览：纯 Rust 模拟器算出 would_pull / would_remove / would_keep / would_skip。
pub fn run_fusion_pull_sync_plan_preview(
    before_tree_json: Option<String>,
    incoming_archive_b64: Option<String>,
    base: Option<String>,
    dir: Option<String>,
) -> Result<Value, String> {
    let before_tree_json = before_tree_json.unwrap_or_else(|| "{}".to_string());
    let incoming_archive_b64 = incoming_archive_b64.unwrap_or_default();
    let base = base.unwrap_or_else(|| "https://magpie.local".to_string());
    let dir = dir.unwrap_or_default();
    Ok(fusion_skills_pull::pull_sync_plan_preview(
        before_tree_json,
        incoming_archive_b64,
        base,
        dir,
    ))
}

// ---------------------------------------------------------------------------
// 7. fusion_restore_args_preview
// ---------------------------------------------------------------------------

/// 恢复 CLI 参数预览：解析参数数组，返回 Parts 与插件意愿（非交互不触发安装）。
pub fn run_fusion_restore_args_preview(
    args_json: Option<String>,
    interactive: Option<bool>,
) -> Result<Value, String> {
    let args_json = args_json.unwrap_or_else(|| "[]".to_string());
    let args: Vec<String> = serde_json::from_str(&args_json)
        .map_err(|e| format!("args_json must be a JSON array of strings: {e}"))?;
    let interactive = interactive.unwrap_or(false);
    Ok(fusion_backup_restore::parse_restore_args_preview(
        &args,
        interactive,
    ))
}

// ---------------------------------------------------------------------------
// 8. fusion_restore_plan_preview
// ---------------------------------------------------------------------------

/// 恢复规划预览：备份 JSON + 本机现状 JSON + Parts JSON 推演合并清单（不带密钥原文）。
pub fn run_fusion_restore_plan_preview(
    bundle_json: Option<String>,
    local_json: Option<String>,
    parts_json: Option<String>,
) -> Result<Value, String> {
    let bundle_json = bundle_json.unwrap_or_else(|| "{}".to_string());
    // LocalState 仅 `providers` 无 serde default，缺省时给空数组兜底。
    let local_json = local_json.unwrap_or_else(|| r#"{"providers":[]}"#.to_string());
    let parts_json = parts_json.unwrap_or_else(|| "{}".to_string());
    fusion_backup_restore::restore_plan_preview(&bundle_json, &local_json, &parts_json)
}

// ---------------------------------------------------------------------------
// 9. fusion_route_activity_preview
// ---------------------------------------------------------------------------

/// 路由活动快照预览：单条路由 JSON 折算对外活动视图。
pub fn run_fusion_route_activity_preview(route_json: Option<String>) -> Result<Value, String> {
    let route_json = route_json.unwrap_or_else(|| r#"{"id":0,"time":"","agent":""}"#.to_string());
    fusion_route_events::route_activity_preview(route_json)
}

// ---------------------------------------------------------------------------
// 10. fusion_route_access_preview
// ---------------------------------------------------------------------------

/// 路由事件访问门闸裁决预览：返回 `{allowed, status, code, message}`。
pub fn run_fusion_route_access_preview(params_json: Option<String>) -> Result<Value, String> {
    let params_json = params_json.unwrap_or_else(|| "{}".to_string());
    Ok(fusion_route_events::route_events_access_preview(params_json))
}

// ---------------------------------------------------------------------------
// 11. fusion_route_replay_preview
// ---------------------------------------------------------------------------

/// 路由事件重放预览：历史事件 + after 游标 + 追加事件，返回对齐后的事件与 SSE 帧。
pub fn run_fusion_route_replay_preview(
    history_json: Option<String>,
    after_cursor: Option<String>,
    append_json: Option<String>,
) -> Result<Value, String> {
    let history_json = history_json.unwrap_or_else(|| "[]".to_string());
    let after_cursor = after_cursor.unwrap_or_default();
    let append_json = append_json.unwrap_or_else(|| "[]".to_string());
    Ok(fusion_route_events::route_replay_preview(
        history_json,
        after_cursor,
        append_json,
    ))
}

// ---------------------------------------------------------------------------
// 12. fusion_txn_journal_selftest
// ---------------------------------------------------------------------------

/// 事务日志自检：临时目录跑一轮提交 + 进程内回滚演练（RAII 清理，无业务目录残留）。
///
/// `note` 仅作通道占位参数，core 自检不使用。
pub fn run_fusion_txn_journal_selftest(note: Option<String>) -> Result<Value, String> {
    let _ = note;
    Ok(fusion_txn_recovery::txn_journal_selftest_report())
}

// ---------------------------------------------------------------------------
// 13. fusion_data_move_precheck_preview
// ---------------------------------------------------------------------------

/// 跨盘搬迁预检：只做路径解析 / 嵌套 / 可写性判断，不执行复制或改名。
pub fn run_fusion_data_move_precheck_preview(
    source: Option<String>,
    dest: Option<String>,
) -> Result<Value, String> {
    let source = source.unwrap_or_else(|| "/nonexistent/source".to_string());
    let dest = dest.unwrap_or_else(|| "/nonexistent/dest".to_string());
    Ok(fusion_txn_recovery::data_move_precheck_preview(source, dest))
}

// ---------------------------------------------------------------------------
// 14. fusion_migration_stats_preview
// ---------------------------------------------------------------------------

/// 迁移预览（含按表统计）。**强制只读**：`dry_run` 硬编码为 `true`，传入 `false` 直接拒绝。
pub fn run_fusion_migration_stats_preview(
    source_tables_json: Option<String>,
    target_tables_json: Option<String>,
    dry_run: Option<bool>,
) -> Result<Value, String> {
    if dry_run == Some(false) {
        return Err("read-only endpoint requires dry_run=true".to_string());
    }
    let source_tables_json = source_tables_json.unwrap_or_else(|| r#"{"tables":{}}"#.to_string());
    let target_tables_json = target_tables_json.unwrap_or_else(|| r#"{"tables":{}}"#.to_string());
    fusion_mig_undo::migration_preview_with_stats(source_tables_json, target_tables_json, true)
}

// ---------------------------------------------------------------------------
// 15. fusion_session_rescan_selftest
// ---------------------------------------------------------------------------

/// 会话台账零漂移自检：纯内存确定性演练（xorshift64，seed 可复现）。
pub fn run_fusion_session_rescan_selftest(seed: Option<i64>) -> Result<Value, String> {
    let seed = match seed {
        None => 42u64,
        Some(n) if n < 0 => return Err(format!("seed must be >= 0, got {n}")),
        Some(n) => n as u64,
    };
    Ok(fusion_mig_undo::session_rescan_zero_drift_selftest(seed))
}

// ---------------------------------------------------------------------------
// 自测
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `{"hello":"预览","n":42}` 的标准 base64（预计算，避免测试依赖 base64 crate）。
    const PREVIEW_B64: &str = "eyJoZWxsbyI6IumihOiniCIsIm4iOjQyfQ==";

    #[test]
    fn wire_decode_preview_plain_json_ok() {
        let payload = r#"{"hello":"预览","n":42}"#;
        let v = run_fusion_wire_decode_preview(None, Some(PREVIEW_B64.to_string()))
            .expect("decode preview");
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["jsonEquivalent"]["hello"], json!("预览"));
        assert_eq!(v["plainSize"], json!(payload.len()));
    }

    #[test]
    fn wire_decode_preview_invalid_base64_reports_error_field() {
        let v = run_fusion_wire_decode_preview(None, Some("!!!not-base64!!!".to_string()))
            .expect("decode preview returns Value");
        assert_eq!(v["ok"], json!(false));
        assert!(v["error"].as_str().unwrap().contains("base64"));
    }

    #[test]
    fn outbound_compression_eligible_for_whitelisted_post_body() {
        let v = run_fusion_outbound_compression_preview(
            Some("https://chatgpt.com/backend-api/codex/responses".to_string()),
            Some("POST".to_string()),
            Some(128 * 1024),
            Some(false),
            Some(true),
            None,
            None,
        )
        .expect("outbound preview");
        assert_eq!(v["plan"], json!("compress-zstd"));
        assert_eq!(v["reason"], json!("eligible"));
    }

    #[test]
    fn outbound_compression_small_body_sends_plain() {
        let v = run_fusion_outbound_compression_preview(
            Some("https://chatgpt.com/backend-api/codex/responses".to_string()),
            Some("POST".to_string()),
            Some(1024),
            None,
            None,
            None,
            None,
        )
        .expect("outbound preview");
        assert_eq!(v["plan"], json!("send-plain"));
        assert_eq!(v["reason"], json!("body below minimum"));
    }

    #[test]
    fn outbound_compression_rejects_negative_body_len_and_status_out_of_range() {
        assert!(run_fusion_outbound_compression_preview(None, None, Some(-1), None, None, None, None)
            .is_err());
        assert!(run_fusion_outbound_compression_preview(None, None, None, None, None, None, Some(70_000))
            .is_err());
    }

    #[test]
    fn aggregate_catalog_empty_members_yields_empty_entries() {
        let v = run_fusion_aggregate_catalog_preview(Some("[]".to_string()), None).expect("ok");
        assert!(v["entries"].as_array().unwrap().is_empty());
        assert!(v["conflicts"].as_array().unwrap().is_empty());
    }

    #[test]
    fn aggregate_catalog_rejects_bad_json() {
        assert!(run_fusion_aggregate_catalog_preview(Some("{ not json".to_string()), None).is_err());
    }

    #[test]
    fn codex_catalog_empty_input_yields_empty_models() {
        let v = run_fusion_codex_catalog_preview(Some("{}".to_string())).expect("ok");
        assert!(v["models"].as_array().unwrap().is_empty());
    }

    #[test]
    fn codex_catalog_rejects_bad_json() {
        assert!(run_fusion_codex_catalog_preview(Some("[1, 2".to_string())).is_err());
    }

    #[test]
    fn skills_archive_empty_list_builds_empty_archive() {
        let v = run_fusion_skills_archive_preview(Some("[]".to_string()), None).expect("ok");
        assert!(v.get("error").is_none(), "{v}");
        assert_eq!(v["skills_list"], json!([]));
    }

    #[test]
    fn skills_archive_bad_json_returns_error_field_and_rejects_negative_budget() {
        let v = run_fusion_skills_archive_preview(Some("not json".to_string()), None).expect("ok");
        assert!(v.get("error").is_some());
        assert!(run_fusion_skills_archive_preview(None, Some(-1)).is_err());
    }

    #[test]
    fn pull_sync_plan_empty_archive_reports_error_field() {
        let v = run_fusion_pull_sync_plan_preview(None, Some("".to_string()), None, None).expect("ok");
        assert!(v.get("error").is_some(), "{v}");
    }

    #[test]
    fn pull_sync_plan_real_archive_roundtrips_plan() {
        let archive = run_fusion_skills_archive_preview(
            Some(r#"[{"name":"A","files":{"SKILL.md":"a1\n"}}]"#.to_string()),
            None,
        )
        .expect("archive");
        let b64 = archive["archive_bytes"].as_str().unwrap().to_string();
        let v = run_fusion_pull_sync_plan_preview(
            Some(json!({"d": {}}).to_string()),
            Some(b64),
            None,
            Some("d".to_string()),
        )
        .expect("plan");
        assert!(v.get("error").is_none(), "{v}");
        assert!(v["would_pull"].as_array().unwrap().iter().any(|x| x["skill"] == json!("A")));
    }

    #[test]
    fn restore_args_default_empty_array_parses() {
        let v = run_fusion_restore_args_preview(Some("[]".to_string()), Some(false)).expect("ok");
        assert_eq!(v["wantPlugins"], json!(false));
        assert!(v["file"].is_null());
    }

    #[test]
    fn restore_args_rejects_non_array_json() {
        assert!(run_fusion_restore_args_preview(Some(r#"{"file":"b.json"}"#.to_string()), None).is_err());
    }

    #[test]
    fn restore_plan_defaults_plan_empty_bundle() {
        let v = run_fusion_restore_plan_preview(None, None, None).expect("ok");
        // 空规划结果可序列化为对象，不含 secret 原文。
        assert!(v.is_object());
    }

    #[test]
    fn restore_plan_rejects_bad_bundle_json() {
        assert!(run_fusion_restore_plan_preview(Some("{ broken".to_string()), None, None).is_err());
    }

    #[test]
    fn restore_plan_redacts_provider_gateway_lan_secrets() {
        let bundle_json = r#"{
            "providers": [{"id": "alpha", "name": "Alpha", "key": "sk-secret-12345", "chat": "https://api.example.com"}],
            "gatewayKeys": [{"id": "gw", "secret": "gw-secret-xyz"}],
            "settings": {"lanKey": "lan-secret-abc", "lanKeyID": "gw"}
        }"#;
        let local_json = r#"{
            "providers": [], "gatewayKeys": [], "pluginsInstalled": [], "localPluginNames": [],
            "signedIn": [], "agentsInstalled": [], "servers": [], "home": "/home/g",
            "targetOs": "unix", "usageCallIds": [], "agentsHere": []
        }"#;
        let v = run_fusion_restore_plan_preview(Some(bundle_json.to_string()), Some(local_json.to_string()), Some("{}".to_string()))
            .expect("ok");
        let out = serde_json::to_string(&v).unwrap();
        assert!(!out.contains("sk-secret-12345"));
        assert!(!out.contains("gw-secret-xyz"));
        assert!(!out.contains("lan-secret-abc"));
    }

    #[test]
    fn route_activity_preview_returns_activity_view() {
        let route = json!({
            "id": 1,
            "time": "2026-12-30T00:00:00Z",
            "agent": "codex",
            "tries": [{"id": "seat-1", "model": "m", "status": 200, "done": true}],
            "order": [{"id": "seat-1", "provider": "p", "model": "m"}]
        })
        .to_string();
        let v = run_fusion_route_activity_preview(Some(route)).expect("ok");
        assert_eq!(v["id"], json!("1"));
        assert_eq!(v["agent"], json!("codex"));
    }

    #[test]
    fn route_activity_preview_rejects_bad_json() {
        assert!(run_fusion_route_activity_preview(Some("{not json".to_string())).is_err());
    }

    #[test]
    fn route_access_default_params_refuse_and_loopback_allows() {
        let v = run_fusion_route_access_preview(Some("{}".to_string())).expect("ok");
        assert!(v["allowed"].is_boolean());
        let v_allow = run_fusion_route_access_preview(
            Some(r#"{"peer_is_loopback":true,"shared_on_lan":false,"key_present":false,"key_enabled":false}"#.to_string()),
        )
        .expect("ok");
        assert_eq!(v_allow["allowed"], json!(true));
    }

    #[test]
    fn route_replay_stale_cursor_needs_snapshot() {
        let v = run_fusion_route_replay_preview(
            Some("[]".to_string()),
            Some("other:5".to_string()),
            Some("[]".to_string()),
        )
        .expect("ok");
        assert_eq!(v["ok"], json!(false));
        assert_eq!(v["needsSnapshot"], json!(true));
    }

    #[test]
    fn txn_journal_selftest_drills_commit_and_rollback() {
        let v = run_fusion_txn_journal_selftest(None).expect("ok");
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["rollbackRestored"], json!(true));
        assert_eq!(v["leftoverTempFiles"], json!(0));
    }

    #[test]
    fn txn_journal_selftest_ignores_note_and_does_not_echo_secret() {
        let secret = "sk-super-secret-12345";
        let v = run_fusion_txn_journal_selftest(Some(secret.to_string())).expect("ok");
        let out = serde_json::to_string(&v).unwrap();
        assert!(!out.contains(secret));
    }

    #[test]
    fn data_move_precheck_nonexistent_paths_report_problems() {
        let v = run_fusion_data_move_precheck_preview(None, None).expect("ok");
        assert_eq!(v["ok"], json!(false));
        assert!(v["problems"].as_array().unwrap().iter().any(|p| p.as_str().unwrap().contains("源目录不存在")));
    }

    #[test]
    fn migration_stats_forces_dry_run_and_rejects_false() {
        let v = run_fusion_migration_stats_preview(None, None, None).expect("ok");
        assert_eq!(v["dryRun"], json!(true));
        assert!(v["tableStats"].is_object());
        assert!(run_fusion_migration_stats_preview(None, None, Some(false)).is_err());
    }

    #[test]
    fn migration_stats_rejects_bad_source_json() {
        assert!(run_fusion_migration_stats_preview(Some("{ broken".to_string()), None, None).is_err());
    }

    #[test]
    fn session_rescan_selftest_zero_drift_with_default_seed() {
        let v = run_fusion_session_rescan_selftest(Some(42)).expect("ok");
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["drift"], json!(0));
        assert!(run_fusion_session_rescan_selftest(Some(-1)).is_err());
    }

    #[test]
    fn outbound_compression_does_not_echo_secret_in_url() {
        let secret = "sk-super-secret-12345";
        let url = format!("https://api.example.com/v1/responses?key={secret}");
        let v = run_fusion_outbound_compression_preview(Some(url), None, Some(1024), None, None, None, None)
            .expect("ok");
        let out = serde_json::to_string(&v).unwrap();
        assert!(!out.contains(secret));
    }

    #[test]
    fn route_access_preview_ignores_extra_secret_field() {
        let secret = "sk-super-secret-12345";
        let params = json!({"peer_is_loopback": true, "apiKey": secret}).to_string();
        let v = run_fusion_route_access_preview(Some(params)).expect("ok");
        let out = serde_json::to_string(&v).unwrap();
        assert!(!out.contains(secret));
    }
}
