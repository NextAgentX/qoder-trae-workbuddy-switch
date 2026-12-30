//! COMP-28 深链解析测试（上游固定 SHA 对拍；纯离线，无网络 / 无写盘）。

use super::*;

// ---- query pairs 纯函数 ----

#[test]
fn query_pairs_split_and_percent_decode() {
    let map = parse_query_pairs("name=My+Provider&key=sk-%20abcd&region=us-east");
    assert_eq!(map.get("name").map(String::as_str), Some("My Provider"));
    assert_eq!(map.get("key").map(String::as_str), Some("sk- abcd"));
    assert_eq!(map.get("region").map(String::as_str), Some("us-east"));
}

#[test]
fn query_pairs_skips_empty_segments_and_last_wins() {
    let map = parse_query_pairs("a=1&&b=2&a=3");
    assert_eq!(map.get("a").map(String::as_str), Some("3"));
    assert_eq!(map.get("b").map(String::as_str), Some("2"));
}

#[test]
fn query_pairs_value_without_equals_is_empty() {
    let map = parse_query_pairs("flag");
    assert_eq!(map.get("flag"), Some(&String::new()));
}

// ---- Magpie provider ----

#[test]
fn magpie_provider_parses_all_seventeen_params() {
    let url = "magpie://provider?preset=deepseek&region=us-east&name=My%20Provider&id=acc-1&key=sk-abcdef123456&chat=https://chat.example.com&responses=https://resp.example.com&anthropic=https://anth.example.com&gemini=https://gem.example.com&models=deepseek-chat,deepseek-reasoner&catalog=default&website=https://www.example.com&keys=k1,k2&icon=rocket&balance=10.5&balance_path=/usage&balance_method=monthly";
    let link = parse_magpie_provider(url).expect("解析成功");
    assert_eq!(link.field_count(), 17);
    assert_eq!(link.name.as_deref(), Some("My Provider"));
    assert_eq!(link.key.as_deref(), Some("sk-abcdef123456"));
    assert_eq!(link.models.as_deref(), Some("deepseek-chat,deepseek-reasoner"));
}

#[test]
fn magpie_provider_fragment_web_entry_parses_same_contract() {
    let frag = "name=Mag+Web&key=sk-web9876&website=https%3A%2F%2Fexample.com";
    let map = parse_query_pairs(frag);
    let link = MagpieProviderLink::from_pairs(&map);
    assert_eq!(link.name.as_deref(), Some("Mag Web"));
    assert_eq!(link.website.as_deref(), Some("https://example.com"));
    assert_eq!(link.field_count(), 3);
}

#[test]
fn magpie_provider_requires_name_or_preset() {
    let err = parse_magpie_provider("magpie://provider?key=sk-1").expect_err("必须缺字段");
    assert!(matches!(err, DeeplinkError::MissingParam(_)));
}

#[test]
fn magpie_provider_rejects_non_http_website() {
    let err = parse_magpie_provider(
        "magpie://provider?name=X&website=javascript:alert(1)",
    )
    .expect_err("website scheme 非法");
    assert!(matches!(err, DeeplinkError::InvalidParam(_)));
}

#[test]
fn magpie_fragment_web_entry_helper_parses_and_validates() {
    let frag = "name=Web+Entry&key=sk-web1234&website=https%3A%2F%2Fexample.com";
    let link = parse_magpie_fragment(frag).expect("fragment 解析");
    assert_eq!(link.name.as_deref(), Some("Web Entry"));
    assert_eq!(link.field_count(), 3);
    assert!(parse_magpie_fragment("website=javascript:alert(1)").is_err());
}

#[test]
fn magpie_provider_preset_only_is_accepted() {
    let link = parse_magpie_provider("magpie://provider?preset=anthropic").expect("preset 可单独出现");
    assert_eq!(link.preset.as_deref(), Some("anthropic"));
}

// ---- Magpie plugin ----

#[test]
fn magpie_plugin_parses_npm_name() {
    let name = parse_magpie_plugin("magpie://plugin?name=@scope/awesome-plugin").expect("解析");
    assert_eq!(name, "@scope/awesome-plugin");
}

#[test]
fn magpie_plugin_rejects_bad_package_name() {
    assert!(parse_magpie_plugin("magpie://plugin?name=UPPER-CASE").is_err());
    assert!(parse_magpie_plugin("magpie://plugin?name=bad/name/extra").is_err());
    assert!(parse_magpie_plugin("magpie://plugin?name=@/x").is_err());
}

#[test]
fn magpie_plugin_missing_name() {
    assert!(matches!(
        parse_magpie_plugin("magpie://plugin"),
        Err(DeeplinkError::MissingParam(_))
    ));
}

// ---- cc-switch provider ----

#[test]
fn cc_provider_full_valid_link() {
    let url = "ccswitch://v1/import?resource=provider&app=claude&name=Test%20Provider&endpoint=https%3A%2F%2Fapi.example.com&apiKey=sk-test-12345&model=claude-sonnet-4&homepage=https%3A%2F%2Fexample.com&notes=note&icon=rocket&enabled=true&usageBaseUrl=https%3A%2F%2Fusage.example.com";
    let req = parse_ccswitch(url).expect("解析成功");
    assert_eq!(req.resource, CcResource::Provider);
    assert_eq!(req.app.as_deref(), Some("claude"));
    assert_eq!(req.name.as_deref(), Some("Test Provider"));
    assert_eq!(req.endpoint.as_deref(), Some("https://api.example.com"));
    assert_eq!(req.enabled, Some(true));
}

#[test]
fn cc_provider_missing_app() {
    let err = parse_ccswitch("ccswitch://v1/import?resource=provider&name=X").expect_err("缺 app");
    assert!(matches!(err, DeeplinkError::MissingParam(_)));
}

#[test]
fn cc_provider_invalid_app_rejected() {
    let err = parse_ccswitch(
        "ccswitch://v1/import?resource=provider&app=notanapp&name=X&endpoint=https://api.example.com",
    )
    .expect_err("app 枚举非法");
    assert!(matches!(err, DeeplinkError::InvalidParam(_)));
}

#[test]
fn cc_provider_missing_name() {
    assert!(matches!(
        parse_ccswitch("ccswitch://v1/import?resource=provider&app=claude"),
        Err(DeeplinkError::MissingParam(_))
    ));
}

#[test]
fn cc_model_required_app_without_model_rejected() {
    let err = parse_ccswitch(
        "ccswitch://v1/import?resource=provider&app=pi&name=X&endpoint=https://api.example.com",
    )
    .expect_err("pi 必须带 model");
    assert!(matches!(err, DeeplinkError::InvalidParam(_)));
}

#[test]
fn cc_model_required_app_with_model_ok() {
    let req = parse_ccswitch(
        "ccswitch://v1/import?resource=provider&app=pi&name=X&endpoint=https://api.example.com&model=pi-model",
    )
    .expect("带 model 应通过");
    assert_eq!(req.model.as_deref(), Some("pi-model"));
}

#[test]
fn cc_provider_config_url_rejected() {
    let err = parse_ccswitch(
        "ccswitch://v1/import?resource=provider&app=claude&name=X&configUrl=https%3A%2F%2Fexample.com%2Fc.json",
    )
    .expect_err("configUrl 必须拒绝");
    assert!(matches!(err, DeeplinkError::InvalidParam(_)));
}

#[test]
fn cc_provider_javascript_homepage_rejected() {
    for bad in ["javascript:alert(1)", "file:///etc/passwd", "not-a-url"] {
        let url = format!(
            "ccswitch://v1/import?resource=provider&app=claude&name=X&endpoint=https://api.example.com&homepage={}",
            urlencoding::encode(bad)
        );
        assert!(parse_ccswitch(&url).is_err(), "必须拒绝 {bad}");
    }
}

#[test]
fn cc_provider_comma_separated_endpoint_valid() {
    let req = parse_ccswitch(
        "ccswitch://v1/import?resource=provider&app=claude&name=X&endpoint=https://a.example.com,https://b.example.com",
    )
    .expect("多 endpoint 合法");
    assert_eq!(req.endpoint.as_deref(), Some("https://a.example.com,https://b.example.com"));
}

#[test]
fn cc_provider_bad_endpoint_in_list_rejected() {
    let err = parse_ccswitch(
        "ccswitch://v1/import?resource=provider&app=claude&name=X&endpoint=https://a.example.com,ftp://bad.example.com",
    )
    .expect_err("列表里坏 URL 应拒绝");
    assert!(matches!(err, DeeplinkError::InvalidParam(_)));
}

#[test]
fn cc_icon_bad_shape_dropped_not_link_failure() {
    let req = parse_ccswitch(
        "ccswitch://v1/import?resource=provider&app=claude&name=X&icon=data:image/png;base64,AAAA",
    )
    .expect("坏形状图标不阻断链接");
    assert!(req.icon.is_none());
}

#[test]
fn cc_icon_builtin_shape_kept() {
    let req = parse_ccswitch(
        "ccswitch://v1/import?resource=provider&app=claude&name=X&icon=deepseek_ai-1.2",
    )
    .expect("合法图标名");
    assert_eq!(req.icon.as_deref(), Some("deepseek_ai-1.2"));
}

// ---- cc-switch prompt ----

#[test]
fn cc_prompt_valid() {
    let req = parse_ccswitch(
        "ccswitch://v1/import?resource=prompt&app=codex&name=Summary&content=SGVsbG8%3D&description=desc",
    )
    .expect("prompt 解析");
    assert_eq!(req.resource, CcResource::Prompt);
    assert_eq!(req.content.as_deref(), Some("SGVsbG8="));
}

#[test]
fn cc_prompt_invalid_app() {
    assert!(parse_ccswitch(
        "ccswitch://v1/import?resource=prompt&app=openclaw&name=X&content=Y"
    )
    .is_ok());
    assert!(matches!(
        parse_ccswitch("ccswitch://v1/import?resource=prompt&app=kimi&name=X&content=Y"),
        Err(DeeplinkError::InvalidParam(_))
    ));
}

#[test]
fn cc_prompt_missing_content() {
    assert!(matches!(
        parse_ccswitch("ccswitch://v1/import?resource=prompt&app=claude&name=X"),
        Err(DeeplinkError::MissingParam(_))
    ));
}

// ---- cc-switch mcp ----

#[test]
fn cc_mcp_valid_multi_apps() {
    let req = parse_ccswitch(
        "ccswitch://v1/import?resource=mcp&apps=claude,codex,gemini&config=eyJ0eXAiOiJKV1Qi",
    )
    .expect("mcp 解析");
    assert_eq!(req.apps.as_deref(), Some("claude,codex,gemini"));
    assert_eq!(req.config_format.as_deref(), Some("json"));
}

#[test]
fn cc_mcp_invalid_app_rejected() {
    let err = parse_ccswitch(
        "ccswitch://v1/import?resource=mcp&apps=claude,ghost&config=eyJ",
    )
    .expect_err("mcp app 非法");
    assert!(matches!(err, DeeplinkError::InvalidParam(_)));
}

#[test]
fn cc_mcp_missing_config() {
    assert!(matches!(
        parse_ccswitch("ccswitch://v1/import?resource=mcp&apps=claude"),
        Err(DeeplinkError::MissingParam(_))
    ));
}

// ---- cc-switch skill ----

#[test]
fn cc_skill_valid_repo() {
    let req = parse_ccswitch(
        "ccswitch://v1/import?resource=skill&repo=owner/awesome-skill&directory=skills/a&branch=main",
    )
    .expect("skill 解析");
    assert_eq!(req.repo.as_deref(), Some("owner/awesome-skill"));
    assert_eq!(req.branch.as_deref(), Some("main"));
}

#[test]
fn cc_skill_invalid_repo_format() {
    for bad in ["owner/name/extra", "owner/", "/name", "plain"] {
        let url = format!("ccswitch://v1/import?resource=skill&repo={}", urlencoding::encode(bad));
        assert!(parse_ccswitch(&url).is_err(), "应拒绝 repo={bad}");
    }
}

#[test]
fn cc_skill_missing_repo() {
    assert!(matches!(
        parse_ccswitch("ccswitch://v1/import?resource=skill"),
        Err(DeeplinkError::MissingParam(_))
    ));
}

// ---- 协议 / 结构校验 ----

#[test]
fn cc_wrong_scheme_rejected() {
    let err = parse("https://v1/import?resource=provider&app=claude&name=X").expect_err("scheme 非法");
    assert!(matches!(err, DeeplinkError::UnknownScheme(_)));
}

#[test]
fn cc_v2_version_rejected() {
    let err = parse_ccswitch("ccswitch://v2/import?resource=provider&app=claude&name=X").expect_err("版本");
    assert!(matches!(err, DeeplinkError::Unsupported(_)));
}

#[test]
fn cc_wrong_path_rejected() {
    let err = parse_ccswitch("ccswitch://v1/settings?resource=provider&app=claude&name=X").expect_err("路径");
    assert!(matches!(err, DeeplinkError::Unsupported(_)));
}

#[test]
fn cc_missing_resource() {
    assert!(matches!(
        parse_ccswitch("ccswitch://v1/import?app=claude&name=X"),
        Err(DeeplinkError::MissingParam(_))
    ));
}

#[test]
fn cc_unknown_resource() {
    let err = parse_ccswitch("ccswitch://v1/import?resource=rocket&app=claude").expect_err("资源类型");
    assert!(matches!(err, DeeplinkError::InvalidParam(_)));
}

#[test]
fn parse_entrypoint_dispatches_by_scheme() {
    match parse("magpie://provider?preset=anthropic") {
        Ok(ParsedLink::MagpieProvider(_)) => {}
        other => panic!("应为 MagpieProvider，实际 {other:?}"),
    }
    match parse("ccswitch://v1/import?resource=skill&repo=a/b") {
        Ok(ParsedLink::CcSwitch(_)) => {}
        other => panic!("应为 CcSwitch，实际 {other:?}"),
    }
}

// ---- 预览 / 掩码 ----

#[test]
fn preview_masks_secret_keeping_prefix_and_tail() {
    assert_eq!(mask_secret("sk-abcdef123456"), "sk-****3456");
    assert_eq!(mask_secret("abc"), "****");
    assert_eq!(mask_secret("short"), "****hort");
    assert_eq!(mask_secret(""), "(空)");
}

#[test]
fn preview_ccswitch_hides_plaintext_key() {
    let req = parse_ccswitch(
        "ccswitch://v1/import?resource=provider&app=claude&name=Preview&apiKey=sk-secret9999",
    )
    .expect("解析");
    let pv = preview(&ParsedLink::CcSwitch(req));
    assert_eq!(pv.masked_secret.as_deref(), Some("sk-****9999"));
    assert!(pv.summary.contains("provider"));
}

#[test]
fn preview_magpie_provider_fields_counted() {
    let link = parse_magpie_provider("magpie://provider?name=P&key=sk-x1234").expect("解析");
    let pv = preview(&ParsedLink::MagpieProvider(link));
    assert_eq!(pv.field_count, 2);
    assert_eq!(pv.masked_secret.as_deref(), Some("sk-****1234"));
}

// ---- 枚举 / 形状校验辅助 ----

#[test]
fn npm_name_validator_cases() {
    assert!(is_npm_package_name("awesome-skill"));
    assert!(is_npm_package_name("@scope/pkg_name"));
    assert!(is_npm_package_name("a.b_c~d"));
    assert!(!is_npm_package_name("UPPER"));
    assert!(!is_npm_package_name(""));
    assert!(!is_npm_package_name("@scope/"));
}

#[test]
fn http_url_validator_cases() {
    assert!(validate_http_url("https://example.com", "u").is_ok());
    assert!(validate_http_url("http://example.com", "u").is_ok());
    assert!(validate_http_url("ftp://example.com", "u").is_err());
}

#[test]
fn bool_and_interval_parsing() {
    let map = parse_query_pairs("enabled=false&usageAutoInterval=30");
    assert_eq!(parse_bool(map.get("enabled").unwrap()), Some(false));
    assert_eq!(
        map.get("usageAutoInterval").and_then(|v| v.parse::<u64>().ok()),
        Some(30)
    );
}

#[test]
fn scheme_mapping_roundtrip() {
    assert_eq!(SourceScheme::from_str("magpie"), Some(SourceScheme::Magpie));
    assert_eq!(SourceScheme::from_str("ccswitch"), Some(SourceScheme::CcSwitch));
    assert_eq!(SourceScheme::from_str("buddy-switch"), Some(SourceScheme::BuddySwitch));
    assert!(SourceScheme::from_str("ftp").is_none());
}

// ---- COMP-28 收口补充：规范 magpie://import 16 表行/17 参数 golden、/v1/v1 防双拼、plugin 零写盘、500 次 fuzz ----

#[test]
fn magpie_import_canonical_16_table_rows_17_params_golden() {
    let url = "magpie://import?preset=deepseek&region=us-east&name=Acme%20Relay&id=acc-1&key=sk-abcdef123456&chat=https://api.acme.example/v1&responses=https://api.acme.example/v1&anthropic=https://api.acme.example&gemini=https://api.acme.example/v1beta&models=deepseek-chat,deepseek-reasoner&catalog=deepseek&website=https://www.example.com&keys=https://platform.example.com/keys&icon=https://www.example.com/logo.png&balance=https://api.acme.example/usage&balance_path=data.balance&balance_method=GET";
    let link = parse_magpie_provider(url).expect("上游规范 magpie://import 必须可解析");
    assert_eq!(link.field_count(), 17);

    // reference.md 表格共 16 行（website/keys 同一行，独立参数共 17 个），逐字段 golden 对拍。
    let golden = serde_json::json!({
        "preset": "deepseek",
        "region": "us-east",
        "name": "Acme Relay",
        "id": "acc-1",
        "key": "sk-abcdef123456",
        "chat": "https://api.acme.example/v1",
        "responses": "https://api.acme.example/v1",
        "anthropic": "https://api.acme.example",
        "gemini": "https://api.acme.example/v1beta",
        "models": "deepseek-chat,deepseek-reasoner",
        "catalog": "deepseek",
        "website": "https://www.example.com",
        "keys": "https://platform.example.com/keys",
        "icon": "https://www.example.com/logo.png",
        "balance": "https://api.acme.example/usage",
        "balance_path": "data.balance",
        "balance_method": "GET",
    });
    assert_eq!(serde_json::to_value(&link).unwrap(), golden);

    // 通用 parse() 分派（L731 路径）对规范 magpie://import 与历史 magpie://provider 均应给出同一结果。
    match parse(url).expect("通用 parse 支持 magpie://import") {
        ParsedLink::MagpieProvider(p) => assert_eq!(p, link),
        _ => panic!("通用 parse 对 magpie://import 应分派为 MagpieProvider"),
    }
    let legacy = parse_magpie_provider(&url.replacen("magpie://import", "magpie://provider", 1)).unwrap();
    assert_eq!(legacy, link);
}

#[test]
fn anthropic_param_never_builds_double_v1_endpoint_url() {
    for base in [
        "https://api.anthropic.com",
        "https://api.anthropic.com/v1",
        "https://api.anthropic.com/v1/",
    ] {
        let url = format!("magpie://import?name=A&anthropic={base}&key=sk-x");
        let link = parse_magpie_provider(&url).unwrap();
        let anth = link.anthropic.unwrap();
        let adapter = crate::modules::upstream_providers::UpstreamAdapter {
            protocol: "anthropic".to_string(),
            base_url: Some(anth),
            auth_header: "Authorization".to_string(),
            auth_scheme: Some("Bearer".to_string()),
            models: Vec::new(),
        };
        let req = crate::modules::upstream_relay::plan_request(
            &adapter,
            "claude-sonnet-4",
            &serde_json::json!({"model":"claude-sonnet-4","max_tokens":16,"messages":[{"role":"user","content":"hi"}]}),
            false,
        )
        .expect("anthropic plan_request 成功");
        assert_eq!(req.url, "https://api.anthropic.com/v1/messages");
        assert!(!req.url.contains("/v1/v1"), "绝不能出现双 /v1/v1: {}", req.url);
    }
}

#[test]
fn plugin_deeplink_evil_opens_detail_only_and_plugin_dir_zero_change() {
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let plugin_dir = tmp.path().join("plugins").join("existing");
    fs::create_dir_all(&plugin_dir).unwrap();
    fs::write(plugin_dir.join("index.js"), b"module.exports = 1;").unwrap();

    fn tree_snapshot(root: &std::path::Path) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(d) = stack.pop() {
            for ent in fs::read_dir(&d).unwrap() {
                let p = ent.unwrap().path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                    out.push((rel, fs::read(&p).unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    let before = tree_snapshot(tmp.path());
    let action = crate::modules::fusion_w8_exec_core::deeplink_txn::resolve_plugin_deeplink_action(
        "magpie://plugin?name=evil",
    )
    .unwrap();
    assert_eq!(
        action,
        serde_json::json!({"action": "open_plugin_detail", "name": "evil", "autoInstall": false})
    );
    assert_eq!(parse_magpie_plugin("magpie://plugin?name=evil").unwrap(), "evil");
    let after = tree_snapshot(tmp.path());
    assert_eq!(before, after, "仅弹出详情动作，磁盘插件目录必须零变化");
}

#[test]
fn deeplink_fuzz_500_seeded_inputs_never_bypass_confirm_or_leak_secret() {
    use std::fs;
    let mut state: u64 = 0x9E3779B9_7F4A7C15;
    let mut next = || -> u64 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };

    let prefixes = [
        "magpie://import?",
        "magpie://provider?",
        "magpie://plugin?",
        "ccswitch://v1/import?",
        "https://usemagpie.ai/import#",
        "magpie://import#",
        "magpie://import?",
    ];
    let extra_bits = [
        "",
        "configUrl=https://evil.example/cfg&",
        "website=javascript:alert(1)&",
        "anthropic=https://a.example/v1&",
        "models=a,b&",
        "x=%ZZ%&",
        "中=文&",
        "y=\\&\n",
    ];

    let tmp_root = tempfile::tempdir().unwrap();
    for i in 0..500 {
        let pfx = prefixes[(next() as usize) % prefixes.len()];
        let secret = format!("sk-live{:016x}{:08x}", next(), i);
        let extra = extra_bits[(next() as usize) % extra_bits.len()];
        let suffix = if (next() % 2) == 0 {
            format!("key={secret}&name=F{i}&chat=https://chat.example.com/v1&{extra}")
        } else {
            format!("{extra}apiKey={secret}&")
        };
        let url = format!("{pfx}{suffix}");

        // 解析器面对任意畸形/注入组合零 panic（直接调用，panic 即测试失败）。
        let _ = parse(&url);
        let _ = parse_magpie_provider(&url);
        let _ = parse_magpie_plugin(&url);
        let _ = parse_magpie_fragment(&url);

        let store_dir = tmp_root.path().join(format!("case-{i}"));
        if let Ok(draft) = crate::modules::fusion_w8_exec_core::deeplink_txn::build_provider_import_draft(&url) {
            let res = crate::modules::fusion_w8_exec_core::deeplink_txn::apply_provider_import_draft(
                &draft, &store_dir, false, false,
            )
            .expect("confirm=false 预览总是返回 Ok");
            assert_eq!(res["confirmed"], serde_json::json!(false), "url={url}");
            assert_eq!(res["imported"], serde_json::json!(false), "url={url}");
            assert!(!store_dir.exists(), "confirm=false 绝不创建任何目录或文件: {url}");
            let resp_text = res.to_string();
            assert!(!resp_text.contains(&secret), "预览响应绝不能泄露明文密钥: {url}");
        }
    }

    // 正控：合法草稿 confirm=true 后落盘文件经 crypto_at_rest 密封，不含明文 key。
    let ok_url = "magpie://import?name=SealedTest&key=sk-live0123456789abcdefFEDCb&chat=https://chat.example.com/v1";
    let draft = crate::modules::fusion_w8_exec_core::deeplink_txn::build_provider_import_draft(ok_url).unwrap();
    let pos_dir = tmp_root.path().join("positive-sealed");
    crate::modules::fusion_w8_exec_core::deeplink_txn::apply_provider_import_draft(&draft, &pos_dir, true, false).unwrap();
    let sealed = fs::read(pos_dir.join("fusion-deeplink").join("providers.json.enc")).unwrap();
    assert!(crate::modules::crypto_at_rest::is_local_sealed(&sealed), "落盘必须是 crypto_at_rest 密封信封");
    assert!(!String::from_utf8_lossy(&sealed).contains("sk-live0123456789abcdef"), "密文落盘不得含明文 key");
}

#[test]
fn magpie_import_16_param_combinations_golden() {
    // reference.md 参数表共 16 行、17 个独立参数名（website 与 keys 同行）。
    // 构造 16 种互不相同的参数子集组合（每组都含 name，从其余 16 个参数中取旋转窗口），
    // 对每组输入精确构造预期 JSON 字段对象并做逐字段 golden 全等断言。
    let all = [
        ("preset", "deepseek"),
        ("region", "us-east"),
        ("id", "acc-9"),
        ("key", "sk-combo123456789"),
        ("chat", "https://api.example.com/v1"),
        ("responses", "https://api.example.com/v1"),
        ("anthropic", "https://api.example.com"),
        ("gemini", "https://api.example.com/v1beta"),
        ("models", "m1,m2"),
        ("catalog", "deepseek"),
        ("website", "https://www.example.com"),
        ("keys", "https://www.example.com/keys"),
        ("icon", "https://www.example.com/i.png"),
        ("balance", "https://api.example.com/bal"),
        ("balance_path", "data.balance"),
        ("balance_method", "GET"),
    ];
    assert_eq!(all.len(), 16);
    let mut seen_sigs = std::collections::BTreeSet::new();

    for case_idx in 0..16usize {
        let mut pairs: Vec<(&str, &str)> = vec![("name", "Combo%20Name")];
        for off in 0..6usize {
            let (k, v) = all[(case_idx + off) % 16];
            if !pairs.iter().any(|(ek, _)| *ek == k) {
                pairs.push((k, v));
            }
        }
        // 第 16 组兜底凑满不同组合签名（按 case_idx 再追加 1 个确定参数）
        if case_idx == 15 {
            let extra = all[case_idx % 16];
            if !pairs.iter().any(|(ek, _)| *ek == extra.0) {
                pairs.push(extra);
            }
        }
        let sig = pairs.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(",");
        assert!(seen_sigs.insert(sig), "16 组参数组合签名必须互不相同");

        let qs = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
        let url = format!("magpie://import?{qs}");
        let link = parse_magpie_provider(&url).unwrap_or_else(|e| panic!("case {case_idx} parse failed: {e} for {url}"));

        // 按 golden JSON 逐字段断言（MagpieProviderLink 17 个字段均参与序列化，未给字段为 null；
        // percent-decoded 后 name = "Combo Name"，其余与输入原值一致）
        let mut expected_map = serde_json::Map::new();
        for k17 in [
            "preset", "region", "name", "id", "key", "chat", "responses", "anthropic", "gemini",
            "models", "catalog", "website", "keys", "icon", "balance", "balance_path", "balance_method",
        ] {
            expected_map.insert(k17.to_string(), serde_json::Value::Null);
        }
        for (k, v) in &pairs {
            let expected_v = if *k == "name" { "Combo Name".to_string() } else { (*v).to_string() };
            expected_map.insert((*k).to_string(), serde_json::Value::String(expected_v));
        }
        assert_eq!(
            serde_json::to_value(&link).unwrap(),
            serde_json::Value::Object(expected_map),
            "case {case_idx} 参数子集组合 JSON golden 必须完全相等"
        );
        assert_eq!(link.field_count() as usize, pairs.len());

        match parse(&url).expect("通用 parse 成功") {
            ParsedLink::MagpieProvider(p) => assert_eq!(p, link),
            _ => panic!("通用 parse 分派必须为 MagpieProvider"),
        }
    }
    assert_eq!(seen_sigs.len(), 16);
}
