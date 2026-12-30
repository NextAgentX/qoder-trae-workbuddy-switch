//! 双上游融合 Wave 4 跨层闭环命令（批次 1：纯计算/只读预览，共 10 个）。
//!
//! 严格遵循 A4-03 约定：`pub async fn` 命令体内不直接执行同步阻塞工作，统一经
//! `tauri::async_runtime::spawn_blocking` 执行后取回 `Result<Value, String>`。
//! 所有形参均为 `Option<...>`，与前端 camelCase 顶层键一一对应（Tauri v2 默认映射）。

use serde_json::{json, Value};

#[tauri::command]
pub async fn fusion_strategy_pick_preview(
    strategy: Option<String>,
    candidates_json: Option<String>,
    count: Option<i64>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::fusion_routing_netproxy::strategy_pick_preview(
            strategy,
            candidates_json,
            count,
        )
    })
    .await
    .map_err(|e| format!("fusion_strategy_pick_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_netproxy_decide_preview(
    target_url: Option<String>,
    rules_json: Option<String>,
    no_proxy: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::fusion_routing_netproxy::netproxy_decide_preview(
            target_url,
            rules_json,
            no_proxy,
        )
    })
    .await
    .map_err(|e| format!("fusion_netproxy_decide_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_region_alias_resolve(
    preset: Option<String>,
    alias: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = preset.unwrap_or_default();
        let a = alias.unwrap_or_default();
        let normalized = buddy_switch_core::modules::fusion_routing_netproxy::normalize_region_alias(&p, &a);
        Ok(json!({
            "preset": p,
            "input": a,
            "normalized": normalized,
            "aliasCount": buddy_switch_core::modules::fusion_routing_netproxy::region_aliases::region_alias_count(),
            "movedEndpointCount": buddy_switch_core::modules::fusion_routing_netproxy::region_aliases::moved_endpoint_count(),
        }))
    })
    .await
    .map_err(|e| format!("fusion_region_alias_resolve join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_config_apply_preview(
    client_id: Option<String>,
    provider_json: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::fusion_cfg_txn::apply_config_preview(client_id, provider_json, None)
    })
    .await
    .map_err(|e| format!("fusion_config_apply_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_merge_aggregate_models(
    members_json: Option<String>,
    opts_json: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::fusion_cfg_txn::merge_aggregate_models_json(members_json, opts_json)
    })
    .await
    .map_err(|e| format!("fusion_merge_aggregate_models join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_provider_schema_describe(
    app_type: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || match app_type.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => {
            let schema = buddy_switch_core::modules::fusion_provider_schema::schema_for_str(s)
                .map_err(|e| e.to_string())?;
            serde_json::to_value(&schema).map_err(|e| e.to_string())
        }
        _ => Ok(buddy_switch_core::modules::fusion_provider_schema::describe_all()),
    })
    .await
    .map_err(|e| format!("fusion_provider_schema_describe join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_provider_schema_validate(
    app_type: Option<String>,
    values_json: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let key = app_type.unwrap_or_default();
        let schema = buddy_switch_core::modules::fusion_provider_schema::schema_for_str(&key)
            .map_err(|e| e.to_string())?;
        let values_text = values_json.unwrap_or_else(|| "{}".to_string());
        let values: Value = serde_json::from_str(&values_text).map_err(|e| format!("valuesJson 不是合法 JSON：{e}"))?;
        let issues = buddy_switch_core::modules::fusion_provider_schema::validate_provider_schema(&schema, &values);
        let arr: Vec<Value> = issues
            .into_iter()
            .map(|i| json!({"field": i.field, "message": i.message}))
            .collect();
        Ok(json!({"appType": key, "valid": arr.is_empty(), "issueCount": arr.len(), "issues": arr}))
    })
    .await
    .map_err(|e| format!("fusion_provider_schema_validate join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_deeplink_import_preview(
    url: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let raw = url.unwrap_or_default();
        let parsed = buddy_switch_core::modules::fusion_deeplink::parse(&raw).map_err(|e| e.to_string())?;
        let pv = buddy_switch_core::modules::fusion_deeplink::preview(&parsed);
        serde_json::to_value(&pv).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("fusion_deeplink_import_preview join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_skill_security_scan(
    file: Option<String>,
    content: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let fname = file.unwrap_or_else(|| "SKILL.md".to_string());
        let text = content.unwrap_or_default();
        let findings = buddy_switch_core::modules::fusion_library_sec::scan_text(&fname, &text);
        let fm_issues = buddy_switch_core::modules::fusion_library_sec::parse_frontmatter(&text)
            .map(|fm| buddy_switch_core::modules::fusion_library_sec::validate_frontmatter(&fm))
            .unwrap_or_default();
        Ok(json!({
            "file": fname,
            "findingCount": findings.len(),
            "findings": findings,
            "frontmatterIssues": fm_issues,
        }))
    })
    .await
    .map_err(|e| format!("fusion_skill_security_scan join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_compression_preview(
    text: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use buddy_switch_core::modules::fusion_compression::{decode_one, encode_one, ContentCoding, DecodeLimits};
        let input = text.unwrap_or_default();
        let plain = input.as_bytes();
        let gz = encode_one(ContentCoding::Gzip, plain).map_err(|e| e.to_string())?;
        let decoded = decode_one(ContentCoding::Gzip, &gz, &DecodeLimits::default()).map_err(|e| e.to_string())?;
        let roundtrip_ok = decoded == plain;
        Ok(json!({
            "plainBytes": plain.len(),
            "gzipBytes": gz.len(),
            "roundtripOk": roundtrip_ok,
        }))
    })
    .await
    .map_err(|e| format!("fusion_compression_preview join failed: {e}"))?
}

// ---- 批次 2：H2/H5/C 纯计算与 golden 检索跨层闭环（9 个）----


#[tauri::command]
pub async fn fusion_desktop_shell_audit(simulate_ticks: Option<i64>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        Ok(buddy_switch_core::modules::fusion_desktop_shell::run_desktop_shell_audit(simulate_ticks))
    })
    .await
    .map_err(|e| format!("fusion_desktop_shell_audit join failed: {e}"))?
}


#[tauri::command]
pub async fn fusion_brand_icons_report(icon_state: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        buddy_switch_core::modules::fusion_desktop_shell::generate_brand_icons_report(icon_state)
    })
    .await
    .map_err(|e| format!("fusion_brand_icons_report join failed: {e}"))?
}


#[tauri::command]
pub async fn fusion_schema_safety_check(schema_json: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        Ok(buddy_switch_core::modules::fusion_security_closeout::schema_safety_check(schema_json))
    })
    .await
    .map_err(|e| format!("fusion_schema_safety_check join failed: {e}"))?
}


#[tauri::command]
pub async fn fusion_yaml_merge_preview(yaml_text: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        Ok(buddy_switch_core::modules::fusion_security_closeout::yaml_merge_expand_preview(yaml_text))
    })
    .await
    .map_err(|e| format!("fusion_yaml_merge_preview join failed: {e}"))?
}


#[tauri::command]
pub async fn fusion_balance_dsl_eval(reply_json: Option<String>, expr: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        let text = reply_json.unwrap_or_else(|| "{}".to_string());
                let reply: Value = serde_json::from_str(&text).map_err(|e| format!("replyJson 不是合法 JSON：{e}"))?;
                let expr_text = expr.unwrap_or_default();
                let amt = buddy_switch_core::modules::fusion_supply_auth::balance_expr::eval_amount(&reply, &expr_text)
                    .map_err(|e| format!("{e:?}"))?;
                Ok(json!({"expr": expr_text, "amount": amt}))
    })
    .await
    .map_err(|e| format!("fusion_balance_dsl_eval join failed: {e}"))?
}


#[tauri::command]
pub async fn fusion_vendor_balance_parse(vendor: Option<String>, reply_json: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        let text = reply_json.unwrap_or_else(|| "{}".to_string());
                let reply: Value = serde_json::from_str(&text).map_err(|e| format!("replyJson 不是合法 JSON：{e}"))?;
                let v_name = vendor.unwrap_or_default();
                let s = buddy_switch_core::modules::fusion_supply_auth::balance_providers::parse_vendor_balance(&v_name, &reply)
                    .map_err(|e| format!("{e:?}"))?;
                Ok(json!({
                    "vendor": v_name,
                    "totalBalance": s.total_balance,
                    "grantedBalance": s.granted_balance,
                    "toppedUpBalance": s.topped_up_balance,
                    "usedBalance": s.used_balance,
                    "currency": s.currency,
                    "planName": s.plan_name,
                    "isAvailable": s.is_available,
                }))
    })
    .await
    .map_err(|e| format!("fusion_vendor_balance_parse join failed: {e}"))?
}


#[tauri::command]
pub async fn fusion_presets_search(app_id: Option<String>, name: Option<String>, limit: Option<i64>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        use buddy_switch_core::modules::fusion_supply_auth::presets::{
                    find_preset_by_name, presets_for_app, verify_golden_sha256,
                };
                let found: Vec<&serde_json::Value> = match (name.as_deref().map(str::trim), app_id.as_deref().map(str::trim)) {
                    (Some(n), _) if !n.is_empty() => find_preset_by_name(n),
                    (_, Some(a)) if !a.is_empty() => presets_for_app(a).map(|slice| slice.iter().collect()).unwrap_or_default(),
                    _ => return Err("请提供 appId 或 name 之一".to_string()),
                };
                let total = found.len();
                let cap = limit.unwrap_or(50).clamp(1, 200) as usize;
                let items: Vec<serde_json::Value> = found.into_iter().take(cap).cloned().collect();
                let golden_ok = verify_golden_sha256().is_ok();
                Ok(json!({
                    "totalMatches": total,
                    "returned": items.len(),
                    "goldenVerified": golden_ok,
                    "items": items,
                }))
    })
    .await
    .map_err(|e| format!("fusion_presets_search join failed: {e}"))?
}


#[tauri::command]
pub async fn fusion_search_standin_plan(body_json: Option<String>, native_supported: Option<bool>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        let text = body_json.unwrap_or_else(|| "{}".to_string());
                let body_val: Value = serde_json::from_str(&text).map_err(|e| format!("bodyJson 不是合法 JSON：{e}"))?;
                let p = buddy_switch_core::modules::fusion_security_closeout::standins::plan_search_stand_in(
                    &body_val,
                    native_supported.unwrap_or(false),
                );
                Ok(json!({
                    "enabled": p.enabled,
                    "injectedTools": p.injected_tools,
                    "rewrittenBody": p.rewritten_body,
                }))
    })
    .await
    .map_err(|e| format!("fusion_search_standin_plan join failed: {e}"))?
}


#[tauri::command]
pub async fn fusion_fork_audit_validate(note: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        let _ = note;
        buddy_switch_core::modules::fusion_security_closeout::audit_records_check::validate_audit_records()?;
                Ok(json!({"ok": true, "recordsValid": true}))
    })
    .await
    .map_err(|e| format!("fusion_fork_audit_validate join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_delta_plan_upgrade(
    manifest_json: Option<String>,
    asset: Option<String>,
    current_sha256: Option<String>,
    manifest_version: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::fusion_delta_patch::updater::plan_delta_upgrade(
            manifest_json,
            asset,
            current_sha256,
            manifest_version,
        )
    })
    .await
    .map_err(|e| format!("fusion_delta_plan_upgrade join failed: {e}"))?
}

#[tauri::command]
pub async fn fusion_delta_verify_patch(
    base_hex: Option<String>,
    patch_hex: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        buddy_switch_core::modules::fusion_delta_patch::updater::verify_patch_bytes_report(
            base_hex,
            patch_hex,
        )
    })
    .await
    .map_err(|e| format!("fusion_delta_verify_patch join failed: {e}"))?
}
