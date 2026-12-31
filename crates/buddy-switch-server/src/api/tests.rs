//! tests（A4-07b 从 api.rs 抽出；经 mod.rs 的 `#[cfg(test)] mod tests;` 挂载）。

// 测试串行锁（`test_guard()`）故意持有到用例结束：它防的是多个用例同时改进程级
    // 状态（env / 全局配置 / 端口）。`#[tokio::test]` 默认 current-thread ⇒ 无误报风险。
    #![allow(clippy::await_holding_lock)]

    use super::{
        api_routes, cache_control_for, checkin_status_item, json_err_in, parse_region,
        parse_region_filter, query_flag_enabled, query_value, refresh_fx_rates_at, router,
        Assets,
    };
    use axum::body::{to_bytes, Body};
    use axum::http::{Method, Request, StatusCode};
    use axum::response::IntoResponse;
    use buddy_switch_core::modules::config::BUDDY_SWITCH_HOME_ENV;
    use buddy_switch_core::modules::region::{Region, RegionFilter};
    use serde_json::{json, Value};
    use std::collections::BTreeSet;
    use std::sync::{Mutex, MutexGuard, OnceLock};
    use tower::ServiceExt;

    // -----------------------------------------------------------------------
    // 路由级测试脚手架
    //
    // 本 crate 是**二进制 crate**（`[[bin]]`，无 lib target），集成测试无法 import
    // `api_routes()`，故路由级测试放在此处的单元测试里（可访问私有 `api_routes`）。
    //
    // 关键：`gateway_host::shared_state()` 是进程级 `OnceLock`，且 `GatewayConfig::load()`
    // 每次实时读取 `home_dir()`。因此必须在**任何**触及 home 的调用之前，把
    // `BUDDY_SWITCH_HOME` 指向隔离目录——否则会读写真实 `~/.buddy-switch/`。
    // -----------------------------------------------------------------------

    /// 串行化所有路由测试：既避免并行修改进程级环境变量，也避免多个写操作测试
    /// 争抢同一份共享网关状态（Key 文件 / 配置）。
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    /// 进程内唯一的隔离 home（首次调用时创建并把 `BUDDY_SWITCH_HOME` 指向它）。
    static ISOLATED_HOME: OnceLock<std::path::PathBuf> = OnceLock::new();

    /// 同时持有 api 路由测试锁与 dedicated_port 价格覆盖测试的进程级 home 锁，
    /// 保证 `BUDDY_SWITCH_HOME` 这类进程全局 env 在整个用例期间不被并行用例改写。
    fn test_guard() -> (MutexGuard<'static, ()>, MutexGuard<'static, ()>) {
        let api = TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let home = crate::dedicated_port::SERVER_TEST_HOME_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (api, home)
    }

    /// 返回隔离的 home 目录。必须作为每个测试的**第一步**调用。
    fn isolated_home() -> &'static std::path::Path {
        ISOLATED_HOME
            .get_or_init(|| {
                let dir = std::env::temp_dir().join(format!(
                    "buddy-switch-server-api-{}-{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0)
                ));
                std::fs::create_dir_all(&dir).expect("create isolated home");
                // OnceLock 保证恰好设置一次，且对并发调用串行化。
                std::env::set_var(BUDDY_SWITCH_HOME_ENV, &dir);
                // 第四轮任务③：api_guard 的进程级 POLICY 是 OnceLock（首次 `router()`
                // 时读 env 初始化）。这里在任何 router() 调用前放行 remote_readonly
                // 路由级测试用的非回环 Host；只列测试专用主机，既有 api_guard 用例的
                // attacker.com / evil.example 仍会被 Host / Origin 判据拒绝。
                std::env::set_var(
                    crate::api_guard::ALLOWED_HOSTS_ENV,
                    "192.168.1.50:57891,127.0.0.1:57890,localhost:57890",
                );
                dir
            })
            .as_path()
    }

    /// 在 `/api/gateway/keys` 的响应里按 **id** 取一条记录。
    ///
    /// ★ 为什么按 id 而不是按位置：网关 Key 库是**共享**的（`WB_SHARED_STATE`
    /// 进程级单例），同一进程里跑多个测试时列表里会有别的用例留下的记录。
    /// `keys[0]` 会随执行顺序漂到**别的**记录上，失败信息也就指不到真因。
    fn key_by_id<'a>(body: &'a Value, id: &str) -> &'a Value {
        body["keys"]
            .as_array()
            .expect("keys must be an array")
            .iter()
            .find(|record| record["id"] == json!(id))
            .unwrap_or_else(|| panic!("找不到 id={id} 的 Key 记录: {body}"))
    }

    fn exact_keys(value: &Value) -> BTreeSet<String> {
        value
            .as_object()
            .expect("value must be a JSON object")
            .keys()
            .cloned()
            .collect()
    }

    fn set_of(keys: &[&str]) -> BTreeSet<String> {
        keys.iter().map(|key| key.to_string()).collect()
    }

    fn assert_has_keys(value: &Value, keys: &[&str]) {
        let actual = exact_keys(value);
        for key in keys {
            assert!(
                actual.contains(*key),
                "response is missing key `{key}`: {actual:?}"
            );
        }
    }

    /// 是否含有连续 `minimum` 个十六进制字符的片段（用于抓 64 位 sha256 摘要）。
    fn contains_hex_run(text: &str, minimum: usize) -> bool {
        let mut run = 0usize;
        for ch in text.chars() {
            if ch.is_ascii_hexdigit() {
                run += 1;
                if run >= minimum {
                    return true;
                }
            } else {
                run = 0;
            }
        }
        false
    }

    /// 驱动 `api_routes()`（**不含 fallback**）并返回 (状态码, JSON)。
    async fn call_api(method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let request = match body {
            Some(value) => Request::builder()
                .method(method)
                .uri(uri)
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&value).unwrap()))
                .unwrap(),
            None => Request::builder()
                .method(method)
                .uri(uri)
                .body(Body::empty())
                .unwrap(),
        };
        let response = api_routes().oneshot(request).await.expect("router call");
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("read body");
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, value)
    }

    /// 驱动完整 `router()`（含静态 fallback），返回 (状态码, content-type, body 文本)。
    async fn call_full(method: Method, uri: &str) -> (StatusCode, String, String) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "127.0.0.1:57890")
            .body(Body::empty())
            .unwrap();
        let response = router().oneshot(request).await.expect("router call");
        let status = response.status();
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string();
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("read body");
        (
            status,
            content_type,
            String::from_utf8_lossy(&bytes).to_string(),
        )
    }

    /// 驱动**完整** `router()`（含 `api_guard` 中间件），只回状态码。
    ///
    /// 三个 header 分别对应 guard 的三条判据，`None` 表示该头**不发送**。
    async fn status_with_headers(
        method: Method,
        uri: &str,
        host: Option<&str>,
        origin: Option<&str>,
        sec_fetch_site: Option<&str>,
        content_type: Option<&str>,
    ) -> StatusCode {
        let mut builder = Request::builder().method(method).uri(uri);
        for (name, value) in [
            ("host", host),
            ("origin", origin),
            ("sec-fetch-site", sec_fetch_site),
            ("content-type", content_type),
        ] {
            if let Some(value) = value {
                builder = builder.header(name, value);
            }
        }
        router()
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .expect("router call")
            .status()
    }

    /// ★★ 安全审计 P0-1：**`api_guard` 必须真的挂在 `router()` 上**。
    ///
    /// 这条是「中间件写好了但没接线」的唯一防线 —— `api_guard` 自己的单测只能证明
    /// `judge()` 判得对，证明不了它被装进了管理面。变异验证：把 `router()` 里的
    /// `.layer(...)` 去掉，本用例立刻红。
    #[tokio::test]
    async fn management_surface_rejects_foreign_host_and_cross_site_requests() {
        let _home = isolated_home();

        // ① 正常同源访问 ⇒ 放行。
        assert_ne!(
            status_with_headers(
                Method::GET,
                "/api/status",
                Some("127.0.0.1:57890"),
                None,
                None,
                None
            )
            .await,
            StatusCode::FORBIDDEN,
            "回环 Host 必须放行"
        );

        // ② DNS rebinding 形态：Host 与 Origin **同源**，但主机名是攻击者的。
        assert_eq!(
            status_with_headers(
                Method::GET,
                "/api/status",
                Some("attacker.com:57890"),
                Some("http://attacker.com:57890"),
                None,
                None,
            )
            .await,
            StatusCode::FORBIDDEN,
            "同源 Origin 不是防线，Host 必须是回环"
        );

        // ③ 普通跨站（Host 是回环、Origin 是别人的）⇒ 也拒。
        assert_eq!(
            status_with_headers(
                Method::GET,
                "/api/status",
                Some("127.0.0.1:57890"),
                Some("http://evil.example"),
                None,
                None,
            )
            .await,
            StatusCode::FORBIDDEN
        );

        // ④ 完全没有 Host（HTTP/1.0 / 伪造）⇒ 拒。
        assert_eq!(
            status_with_headers(Method::GET, "/api/status", None, None, None, None).await,
            StatusCode::FORBIDDEN
        );

        // ⑤ 写接口必须是 JSON —— 挡「`text/plain` 简单请求绕过预检」的 CSRF。
        assert_eq!(
            status_with_headers(
                Method::POST,
                "/api/accounts/remark",
                Some("127.0.0.1:57890"),
                None,
                None,
                Some("text/plain"),
            )
            .await,
            StatusCode::UNSUPPORTED_MEDIA_TYPE
        );

        // ⑥ 静态资源（fallback）**不受**管理面校验影响：公开可读，且 GET 没有 Content-Type。
        let (status, _, _) = call_full(Method::GET, "/").await;
        assert_ne!(
            status,
            StatusCode::FORBIDDEN,
            "SPA 首页不能被管理面校验拦掉（它不在 /api/* 上）"
        );
    }

    /// 取响应的 `Cache-Control`（无该头时返回空串）。
    async fn call_cache_control(uri: &str) -> (StatusCode, String) {
        let request = Request::builder()
            .method(Method::GET)
            .uri(uri)
            .header("host", "127.0.0.1:57890")
            .body(Body::empty())
            .unwrap();
        let response = router().oneshot(request).await.expect("router call");
        let status = response.status();
        let value = response
            .headers()
            .get("cache-control")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string();
        (status, value)
    }

    // -----------------------------------------------------------------------
    // 纯函数
    // -----------------------------------------------------------------------

    #[test]
    fn parse_region_defaults_to_cn_and_binds_known_values() {
        assert_eq!(
            parse_region(None),
            Region::Cn,
            "missing region must default to CN"
        );
        assert_eq!(parse_region(Some("cn")), Region::Cn);
        assert_eq!(parse_region(Some("global")), Region::Global);
        assert_eq!(parse_region(Some("ai")), Region::Global);
        assert_eq!(parse_region(Some("GLOBAL")), Region::Global);
        // 未知 / 空值回落到 CN（保证旧行为）。
        assert_eq!(parse_region(Some("")), Region::Cn);
        assert_eq!(parse_region(Some("xx")), Region::Cn);
        assert_ne!(parse_region(None), Region::Global);
    }

    #[test]
    fn parse_region_filter_supports_all_and_keeps_legacy_bindings() {
        // 与既有 `parse_region` 绑定规则一致。
        assert_eq!(parse_region_filter(None), RegionFilter::Cn);
        assert_eq!(parse_region_filter(Some("")), RegionFilter::Cn);
        assert_eq!(parse_region_filter(Some("xx")), RegionFilter::Cn);
        assert_eq!(parse_region_filter(Some("cn")), RegionFilter::Cn);
        assert_eq!(parse_region_filter(Some("ai")), RegionFilter::Global);
        assert_eq!(parse_region_filter(Some("GLOBAL")), RegionFilter::Global);
        // 新增：合并视图。
        assert_eq!(parse_region_filter(Some("all")), RegionFilter::All);
        assert_eq!(parse_region_filter(Some("ALL")), RegionFilter::All);
        assert_eq!(parse_region_filter(Some("合并")), RegionFilter::All);
    }

    #[test]
    fn query_value_reads_first_match_and_handles_missing() {
        assert_eq!(
            query_value(Some("region=global"), "region").as_deref(),
            Some("global")
        );
        assert_eq!(
            query_value(Some("a=1&region=global&b=2"), "region").as_deref(),
            Some("global")
        );
        assert_eq!(query_value(Some("a=1"), "region"), None);
        assert_eq!(query_value(None, "region"), None);
        assert_eq!(query_value(Some("flag"), "flag").as_deref(), Some(""));
        assert_eq!(query_value(Some("x=1&x=2"), "x").as_deref(), Some("1"));
    }

    /// GET 参数必须解码：Windows 路径经 `URLSearchParams` 编码后要能还原。
    ///
    /// 这条是 2026-10-28 的缺陷回归测试：不解码时 `path=D%3A%5Cx` 会原样传给后端，
    /// 桌面端（IPC）却正常 —— 两个通道语义分叉，且只在「传路径」时暴露。
    #[test]
    fn query_value_decodes_percent_and_plus() {
        assert_eq!(
            query_value(Some("path=D%3A%5Ctrae-plain%5Cdatabase.db"), "path").as_deref(),
            Some(r"D:\trae-plain\database.db")
        );
        // `URLSearchParams` 把空格编码成 `+`（不是 `%20`），必须还原。
        assert_eq!(
            query_value(Some("path=C%3A%5CProgram+Files%5Cx.db"), "path").as_deref(),
            Some(r"C:\Program Files\x.db")
        );
        // 非法的 `%` 序列原样保留（不静默丢字符）。
        assert_eq!(
            query_value(Some("q=100%ZZ"), "q").as_deref(),
            Some("100%ZZ")
        );
        // 中文路径（多字节 UTF-8）也要能还原。
        assert_eq!(
            query_value(Some("path=%E6%A1%8C%E9%9D%A2%5Cx.db"), "path").as_deref(),
            Some("桌面\\x.db")
        );
    }

    #[test]
    fn query_flag_enabled_matches_truthy_forms() {
        assert!(query_flag_enabled(Some("refresh"), "refresh"));
        assert!(query_flag_enabled(Some("refresh="), "refresh"));
        assert!(query_flag_enabled(Some("refresh=1"), "refresh"));
        assert!(query_flag_enabled(Some("refresh=true"), "refresh"));
        assert!(query_flag_enabled(Some("refresh=yes"), "refresh"));
        assert!(!query_flag_enabled(Some("refresh=false"), "refresh"));
        assert!(!query_flag_enabled(Some("refresh=0"), "refresh"));
        assert!(!query_flag_enabled(Some("refresh=no"), "refresh"));
        assert!(!query_flag_enabled(Some("other=1"), "refresh"));
        assert!(!query_flag_enabled(None, "refresh"));
        assert!(query_flag_enabled(Some("a=1&refresh=yes"), "refresh"));
    }

    // -----------------------------------------------------------------------
    // 只读路由
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn core_read_only_routes_return_expected_shapes() {
        let _guard = test_guard();
        isolated_home();

        let (status, body) = call_api(Method::GET, "/api/status", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_has_keys(
            &body,
            &[
                "running",
                "region",
                "authFile",
                "current",
                "appPath",
                "version",
                "installed",
                "regionMismatch",
            ],
        );
        assert_eq!(body["region"], json!("cn"));
        // E3.3：契约必须产出 `installed` / `regionMismatch` 两个字段（前端读点）。
        assert!(
            body["installed"].is_boolean(),
            "status.installed 必须是布尔：{body}"
        );
        assert!(
            body["regionMismatch"].is_null(),
            "隔离 home 无认证文件，regionMismatch 必须为 null：{body}"
        );

        let (status, body) = call_api(Method::GET, "/api/accounts", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_has_keys(&body, &["region", "accounts", "current"]);
        assert_eq!(body["region"], json!("cn"));
        // 空库上的 `== []` 无法证伪「账号映射」是否真的生效（数据层回归不可见），
        // 故此处仅断言形状；内容映射由
        // `accounts_route_returns_seeded_account_contents` 播种后精确断言。
        assert!(
            body["accounts"].is_array(),
            "accounts must be a JSON array: {body}"
        );
        assert_eq!(body["current"], Value::Null);

        let (status, body) = call_api(Method::GET, "/api/sessions", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_has_keys(&body, &["sessions", "current"]);
        // 空库上的 `== []` 无法证伪「uid → sessions 表 → 响应」这条链路，
        // 故此处仅断言形状；内容映射由
        // `sessions_route_returns_seeded_session_rows` 播种真实 workbuddy.db 后精确断言。
        assert!(
            body["sessions"].is_array(),
            "sessions must be a JSON array: {body}"
        );

        let (status, body) = call_api(Method::GET, "/api/checkin/status", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(exact_keys(&body), set_of(&["accounts"]));
        // 空库上的 `== []` 无法证伪「账号 → 条目」的映射（`checkin_status_item` 拼的
        // `accountId` / `email` 两个字段此前完全没被断言过），故此处仅断言形状；
        // 映射由 `checkin_status_route_maps_seeded_account_identity` 播种账号后精确断言。
        assert!(
            body["accounts"].is_array(),
            "checkin accounts must be a JSON array: {body}"
        );

        let (status, body) = call_api(Method::GET, "/api/switch/progress", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(exact_keys(&body), set_of(&["running", "progress"]));
        assert_eq!(body["running"], json!(false));
    }

    /// Q1 修复：`/api/accounts` 的「账号库 → 响应」映射必须在**有数据**时断言，
    /// 否则空隔离库上的 `== []` 恒真、无法发现数据层回归。此处播种 1 条 CN 账号，
    /// 断言返回**恰好该条**且具体字段正确；断言前清理，保持其它用例的空库前置
    /// （否则 `/api/checkin/status` 会因此对播种账号发起真实网络请求）。
    #[tokio::test]
    async fn accounts_route_returns_seeded_account_contents() {
        let _guard = test_guard();
        let home = isolated_home();

        let accounts_file = home.join(".buddy-switch").join("accounts.json");
        std::fs::create_dir_all(accounts_file.parent().unwrap()).expect("create store dir");
        std::fs::write(
            &accounts_file,
            r#"[{"id":"seeded-cn-1","uid":"uid-seeded","nickname":"Seeded CN","email":"seeded@example.com"}]"#,
        )
        .expect("seed accounts");

        let (status, body) = call_api(Method::GET, "/api/accounts", None).await;
        // 先清理，避免种子泄漏到其它用例（即便断言随后失败也不会污染后续用例）。
        std::fs::remove_file(&accounts_file).expect("remove seeded accounts");

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["region"], json!("cn"));
        let accounts = body["accounts"].as_array().expect("accounts array");
        assert_eq!(
            accounts.len(),
            1,
            "a seeded store must surface exactly one account: {body}"
        );
        assert_eq!(accounts[0]["id"], json!("seeded-cn-1"));
        assert_eq!(accounts[0]["uid"], json!("uid-seeded"));
        assert_eq!(accounts[0]["email"], json!("seeded@example.com"));
        assert_eq!(accounts[0]["nickname"], json!("Seeded CN"));
        assert_eq!(accounts[0]["needsRelogin"], json!(false));
    }

    /// 替换 `/api/checkin/status` 的空态断言：播种一个账号，断言**真实的映射**。
    ///
    /// ## 为什么用 Global 区域
    ///
    /// `checkin::get_checkin_status_for` 对 Global 是**不联网的短路分支**（直接返回
    /// Unsupported）⇒ 既能断言「账号 → 条目」的映射，又**不会打真实上游**。
    /// 这正是原注释里「播种会触发真实网络请求」的死结的出口：CN 才需要联网。
    ///
    /// 修前该用例无法存在（原断言是空库上的 `accounts == []`，恒真）——
    /// `checkin_status_item` 拼的 `accountId` / `email` 两个字段此前**没有任何断言**，
    /// 把它删掉也不会有测试变红。
    #[tokio::test]
    async fn checkin_status_route_maps_seeded_account_identity() {
        let _guard = test_guard();
        isolated_home();

        seed_accounts(
            Region::Global,
            json!([{
                "id": "global-checkin-1",
                "uid": "uid-global-checkin",
                "email": "gc@example.com"
            }]),
        );

        let (status, body) = call_api(Method::GET, "/api/checkin/status?region=global", None).await;
        // 先清理再断言：即便断言失败也不把种子留给后续用例。
        clear_accounts(Region::Global);

        assert_eq!(status, StatusCode::OK);
        let items = body["accounts"].as_array().expect("accounts array");
        assert_eq!(items.len(), 1, "播种一个账号必须恰好回一条：{body}");

        // `checkin_status_item` 的两个映射字段（`accountId` ← 账号 id、`email` ← 展示名）
        assert_eq!(
            items[0]["accountId"],
            json!("global-checkin-1"),
            "accountId 必须来自账号 id：{body}"
        );
        assert_eq!(
            items[0]["email"],
            json!("gc@example.com"),
            "email 必须来自 account_display_name（email 优先）：{body}"
        );

        // Global 的短路分支必须**明确报不支持**，而不是伪造一个「已签到」。
        assert_eq!(items[0]["ok"], json!(false), "Global 不得伪造成功：{body}");
        assert!(
            items[0]["error"].is_string(),
            "Global 必须带明确错误文案：{body}"
        );
    }

    /// 替换 `/api/gateway/logs` 的空态断言：写入一条日志，断言它能被读回。
    ///
    /// 原断言是空日志上的 `logs == []`（恒真）——把 `list()` 换成 `Vec::new()`、
    /// 甚至把整个 handler 写死空数组，都不会有任何测试变红。
    #[tokio::test]
    async fn gateway_logs_route_returns_recorded_entries() {
        let _guard = test_guard();
        isolated_home();

        let state = crate::gateway_host::shared_state();
        // 共享状态是进程级 `OnceLock`，先清空避免受其它用例残留影响。
        state.log.clear();
        state.log.record(json!({
            "ts": 1_700_000_000_000i64,
            "endpoint": "/v1/chat/completions",
            "method": "POST",
            "region": "cn",
            "account": "seeded-account",
            "model": "hy4-preview",
            "status": 200,
            "latencyMs": 42,
            "promptTokens": 7,
            "completionTokens": 9,
            "stream": false,
        }));

        let (status, body) = call_api(Method::GET, "/api/gateway/logs", None).await;
        state.log.clear();

        assert_eq!(status, StatusCode::OK);
        let logs = body["logs"].as_array().expect("logs array");
        assert_eq!(logs.len(), 1, "写入一条就必须读回一条：{body}");
        assert_eq!(logs[0]["endpoint"], json!("/v1/chat/completions"));
        assert_eq!(logs[0]["model"], json!("hy4-preview"));
        assert_eq!(logs[0]["status"], json!(200));
        assert_eq!(logs[0]["promptTokens"], json!(7));
    }

    /// 端到端证明「池治理状态确实会落盘」——补上此前**完全缺失**的那条路径。
    ///
    /// ## 回归背景（2026-09-28 实测发现）
    ///
    /// `Pool::flush_if_dirty` 存在、类型全对、单测全绿，但**生产上没有任何调用点**：
    /// 唯一的包装 `GatewayState::persist_pool` 自身零调用者。而 `Pool::load` 在启动时
    /// 读的正是它写的那个文件 ⇒ **文件永远是旧的**，冷却 / 熔断 / 成功率 EMA /
    /// 余额读数 / `credits_refreshed_ms` 每次重启全部静默归零。
    ///
    /// 这与注册表文档里记的 `set_credits` 事故是**同一类**（「函数存在但没人调用」）。
    /// 本用例走的就是后台 `BackgroundTask::PoolPersist` 循环调用的那条路：
    /// 改池 → `persist_pool()` → 文件里真的出现该账号。
    #[tokio::test]
    async fn persist_pool_writes_governance_state_to_disk() {
        let _guard = test_guard();
        isolated_home();

        let state = crate::gateway_host::shared_state();
        let state_file = buddy_switch_gateway::state::gateway_state_file();
        let _ = std::fs::remove_file(&state_file);

        {
            let mut pool = state.pool.write().await;
            pool.sync_accounts(
                &[json!({
                    "uid": "persist-probe",
                    "email": "persist@example.com",
                    "jwt": "jwt-persist-probe"
                })],
                None,
            );
            // 制造一次真实治理改动（`apply_upstream_error` 会置 `dirty`）。
            pool.apply_upstream_error(
                "persist-probe",
                "hy4-preview",
                &buddy_switch_gateway::pool::UpstreamEvent::SoftRate {
                    reset_at_ms: None,
                    model_scoped: false,
                },
                1_700_000_000_000,
            );
        }

        state.persist_pool().await;

        let text = std::fs::read_to_string(&state_file)
            .unwrap_or_else(|error| panic!("落盘后 {state_file:?} 必须存在: {error}"));
        assert!(
            text.contains("persist-probe"),
            "状态文件必须含被治理过的账号（否则 `Pool::load` 读到的永远是旧内容）：{text}"
        );

        let _ = std::fs::remove_file(&state_file);
    }

    /// 回归护栏（issue #2 / win11）：**展示字段若不是字符串，接口不得原样透出**。
    ///
    /// 现场：CN `workbuddy-desktop.info` 的 `account.nickname` 不是字符串（对象）⇒
    /// ① 区域 Tab 用模板串拼出「已登录: [object Object]」；
    /// ② 「当前账号：{name}」把同一个值当 **React 子节点**渲染 ⇒ React 抛
    ///    「Objects are not valid as a React child」⇒ 没有 ErrorBoundary ⇒ 整棵树
    ///    卸载 ⇒ 窗口一片白（用户看到的现象）。
    ///
    /// 这里钉的是**形状不变量**而不是某个具体字段：`current` 的每个展示字段
    /// 只能是字符串或 null。三种非字符串形态（对象 / 数组 / 数字）一起覆盖，
    /// 因为「后端某天把数字写进 nickname」与「对象」对前端是同一类事故
    /// （前者会 `[object Object]` 之外还让 `{name}.trim()` 之类直接抛错）。
    #[tokio::test]
    async fn status_current_never_leaks_non_string_display_fields() {
        let _guard = test_guard();
        isolated_home();

        // 凭据域留空 ⇒ `region_of("")` 判定为 Cn（与真实 CN 认证文件同 region），
        // 否则会被安全红线 F 拦成 regionMismatch、`current` 直接为 null，用例恒真。
        let auth_file = buddy_switch_core::modules::auth_file::auth_file_path_for(Region::Cn);
        std::fs::create_dir_all(auth_file.parent().unwrap()).expect("create auth dir");

        // ---- 第一段：非字符串形态（对象 / 数组）不得透出 ----
        std::fs::write(
            &auth_file,
            r#"{"account":{"uid":{"nested":true},"nickname":{"zh":"小明"},"email":["a@b.c"]},"auth":{"accessToken":"tok"}}"#,
        )
        .expect("seed auth file");

        let (status, body) = call_api(Method::GET, "/api/status?region=cn", None).await;
        assert_eq!(status, StatusCode::OK);
        let current = &body["current"];
        assert!(
            current.is_object(),
            "认证文件存在且域匹配时 current 必须是对象：{body}"
        );
        for key in ["uid", "nickname", "email"] {
            let value = &current[key];
            assert!(
                value.is_null() || value.is_string(),
                "status.current.{key} 必须是字符串或 null，实际透出了 {value}：{body}"
            );
        }

        // ---- 第二段（阳性对照）：合法值不得被归一误伤 ----
        // 纯数字昵称是**合法数据**（有人昵称就是数字），必须保留成字符串。
        // 没有这一段的话，「无脑全置 null」的偷懒实现也能让上面的断言全绿。
        std::fs::write(
            &auth_file,
            r#"{"account":{"uid":"u-1","nickname":12345,"email":"a@b.c"},"auth":{"accessToken":"tok"}}"#,
        )
        .expect("reseed auth file");

        let (status, body) = call_api(Method::GET, "/api/status?region=cn", None).await;
        // 最后再清理，避免种子泄漏到其它用例。
        let _ = std::fs::remove_file(&auth_file);

        assert_eq!(status, StatusCode::OK);
        let current = &body["current"];
        assert_eq!(
            current["uid"],
            json!("u-1"),
            "字符串字段必须原样保留：{body}"
        );
        assert_eq!(
            current["nickname"],
            json!("12345"),
            "数字昵称必须归一成字符串、而不是被丢掉：{body}"
        );
        assert_eq!(
            current["email"],
            json!("a@b.c"),
            "字符串字段必须原样保留：{body}"
        );
    }

    /// ★ 新版客户端的加密昵称：`/api/status` 的 `current.nickname` 必须回落**账号库**。
    ///
    /// 现场（2026-09-24 用户截图）：认证文件里 `account.nickname` 是
    /// `{"$wbEncrypted":1,"envelope":"…"}` ⇒ `display_str` 给 `null` ⇒
    /// 区域页签拼出「已登录: 31da0a95-6637-4f5e-adee-f7f08a6f86fd」（一串 UUID）。
    /// 账号库里本来就有同一个 uid 的昵称，按 uid 取回来即可。
    ///
    /// **阳性对照**（第 3 段）是这条用例的关键：它排「无条件覆盖」的偷懒实现 ——
    /// 老客户端明文昵称必须压过账号库里的（可能是过期的）名字。
    #[tokio::test]
    async fn status_current_nickname_falls_back_to_account_library() {
        let _guard = test_guard();
        isolated_home();

        let auth_file = buddy_switch_core::modules::auth_file::auth_file_path_for(Region::Cn);
        std::fs::create_dir_all(auth_file.parent().unwrap()).expect("create auth dir");

        // ---- 第一段：认证文件读不到昵称（加密信封）⇒ 用账号库里的名字 ----
        seed_accounts(
            Region::Cn,
            json!([{
                "id": "seeded-cn-1", "uid": "uid-encrypted", "nickname": "Jackey",
                "access_token": "AT",
            }]),
        );
        std::fs::write(
            &auth_file,
            r#"{"account":{"uid":"uid-encrypted","nickname":{"$wbEncrypted":1,"envelope":"eyJzdWl0ZSI6MX0="}},"auth":{"accessToken":"tok"}}"#,
        )
        .expect("seed auth file");

        let (status, body) = call_api(Method::GET, "/api/status?region=cn", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body["current"]["nickname"],
            json!("Jackey"),
            "读不到认证文件昵称时必须回落账号库，否则界面只能显示 uid：{body}"
        );
        assert_eq!(body["current"]["uid"], json!("uid-encrypted"));

        // ---- 第二段：账号库里也没有该 uid ⇒ 如实落 null，把回落链留给前端 ----
        std::fs::write(
            &auth_file,
            r#"{"account":{"uid":"uid-unknown","nickname":{"$wbEncrypted":1}},"auth":{"accessToken":"tok"}}"#,
        )
        .expect("reseed auth file");
        let (status, body) = call_api(Method::GET, "/api/status?region=cn", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body["current"]["nickname"],
            Value::Null,
            "库里没有该账号时不得凭空造名字：{body}"
        );

        // ---- 第三段（阳性对照）：认证文件有明文昵称 ⇒ 必须原样用，不被库覆盖 ----
        std::fs::write(
            &auth_file,
            r#"{"account":{"uid":"uid-encrypted","nickname":"认证文件里的名字"},"auth":{"accessToken":"tok"}}"#,
        )
        .expect("reseed auth file");
        let (status, body) = call_api(Method::GET, "/api/status?region=cn", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body["current"]["nickname"],
            json!("认证文件里的名字"),
            "认证文件读得到昵称时不得被账号库覆盖：{body}"
        );

        // 清理，避免种子泄漏到其它用例。
        let _ = std::fs::remove_file(&auth_file);
        clear_accounts(Region::Cn);
    }

    /// 同一条不变量的**账号库**版本：`account_meta` 是脱敏白名单，白名单里的展示
    /// 字段同样只能是字符串或 null。`/api/accounts` 与 Tauri `get_accounts` 共用它，
    /// 所以这里断言的就是桌面端账号卡片拿到的东西。
    ///
    /// 现场对照：卡片用 `const name = account.nickname || account.uid || "未命名账号"`
    /// 直接渲染 `{name}`，对象会走与上面完全相同的崩溃路径；
    /// `account.email.split("@")`、`account.remark?.trim()` 则会直接抛 TypeError。
    #[tokio::test]
    async fn account_meta_never_leaks_non_string_display_fields() {
        let _guard = test_guard();
        let home = isolated_home();

        let accounts_file = home.join(".buddy-switch").join("accounts.json");
        std::fs::create_dir_all(accounts_file.parent().unwrap()).expect("create store dir");

        // ---- 第一段：白名单里每个展示字段都喂脏值（`id` 也要覆盖 ——
        // 导入文件可以自带 `id`，见 `export_import::merge_import_record`）----
        std::fs::write(
            &accounts_file,
            r#"[{"id":{"nested":true},"uid":{"nested":true},"nickname":{"zh":"小明"},"email":["a@b.c"],
                "enterpriseName":{"name":"某公司"},"needs_relogin_reason":{"code":1},"remark":{"text":"备注"}}]"#,
        )
        .expect("seed accounts");

        let (status, body) = call_api(Method::GET, "/api/accounts", None).await;
        assert_eq!(status, StatusCode::OK);
        let account = &body["accounts"][0];
        for key in [
            "id",
            "uid",
            "nickname",
            "email",
            "enterpriseName",
            "needsReloginReason",
            "remark",
        ] {
            let value = &account[key];
            assert!(
                value.is_null() || value.is_string(),
                "accounts[0].{key} 必须是字符串或 null，实际透出了 {value}：{body}"
            );
        }

        // ---- 第二段（阳性对照）：干净数据必须逐字不变，且**时间戳不得被字符串化** ----
        // `expiresAt` 必须保持数字，否则 `account-card.tsx` 的
        // `typeof account.expiresAt === "number"` 会静默失效（过期提示再也不出现）。
        std::fs::write(
            &accounts_file,
            r#"[{"id":"a1","uid":"u1","nickname":12345,"email":"x@y.z","enterpriseName":"某公司",
                "needs_relogin":true,"needs_relogin_reason":"刷新失败","remark":"备注","expiresAt":123456}]"#,
        )
        .expect("reseed accounts");

        let (status, body) = call_api(Method::GET, "/api/accounts", None).await;
        let _ = std::fs::remove_file(&accounts_file);

        assert_eq!(status, StatusCode::OK);
        let account = &body["accounts"][0];
        assert_eq!(account["id"], json!("a1"), "字符串 id 必须原样保留：{body}");
        assert_eq!(
            account["uid"],
            json!("u1"),
            "字符串 uid 必须原样保留：{body}"
        );
        assert_eq!(
            account["nickname"],
            json!("12345"),
            "数字昵称必须归一成字符串、而不是被丢掉：{body}"
        );
        assert_eq!(account["email"], json!("x@y.z"));
        assert_eq!(account["enterpriseName"], json!("某公司"));
        assert_eq!(account["needsRelogin"], json!(true));
        assert_eq!(account["needsReloginReason"], json!("刷新失败"));
        assert_eq!(account["remark"], json!("备注"));
        assert_eq!(
            account["expiresAt"],
            json!(123456),
            "时间戳必须保持数字（前端按 number 判定过期）：{body}"
        );
    }

    /// 修复 `/api/sessions` 的空态断言（原 `sessions == []` 跑在「没有 workbuddy.db」的
    /// 隔离 home 上，**恒真、打不红**，无法发现「认证 uid → sessions 表 → 响应」这条
    /// 链路上的任何回归）。此处播种一个真实的 `workbuddy.db` 与认证文件，断言**恰好**
    /// 返回应返回的两条及其字段值，并覆盖 4 类必须被过滤 / 跳过的行。
    #[tokio::test]
    async fn sessions_route_returns_seeded_session_rows() {
        const UID: &str = "uid-sessions-seeded";

        let _guard = test_guard();
        let home = isolated_home();

        // 1) 播种 CN 会话库 `<home>/.workbuddy/workbuddy.db`。
        let data_dir = home.join(".workbuddy");
        let project_dir = data_dir.join("projects").join("ws-beta");
        std::fs::create_dir_all(&project_dir).expect("create projects dir");

        let db_path = data_dir.join("workbuddy.db");
        {
            let conn = rusqlite::Connection::open(&db_path).expect("open seeded db");
            conn.execute_batch(
                "CREATE TABLE sessions (
                    id TEXT, user_id TEXT, cwd TEXT, title TEXT, custom_title TEXT,
                    updated_at INTEGER, deleted_at INTEGER, is_playground INTEGER
                 );",
            )
            .expect("create sessions table");
            let insert = "INSERT INTO sessions \
                 (id, user_id, cwd, title, custom_title, updated_at, deleted_at, is_playground) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";
            let seed = |id: &str,
                        uid: &str,
                        cwd: &str,
                        title: &str,
                        custom: Option<&str>,
                        updated_at: i64,
                        deleted_at: Option<i64>,
                        playground: i64| {
                conn.execute(
                    insert,
                    rusqlite::params![
                        id, uid, cwd, title, custom, updated_at, deleted_at, playground
                    ],
                )
                .expect("insert seeded session");
            };
            // 可见 1：普通会话，无 custom_title；无正文 jsonl → hasHistory=false。
            seed(
                "cid-alpha",
                UID,
                "/home/u/ws-alpha",
                "Alpha 原标题",
                None,
                2_000,
                None,
                0,
            );
            // 可见 2：custom_title 应**覆盖** title；is_playground=1 → isPlayground=true。
            seed(
                "cid-beta",
                UID,
                "/home/u/ws-beta",
                "Beta 原标题",
                Some("Beta 自定义名"),
                3_000,
                None,
                1,
            );
            // 过滤 3：已软删除（updated_at 最新，若漏过滤会排在首位，最易被发现）。
            seed(
                "cid-deleted",
                UID,
                "/home/u/ws-alpha",
                "已删除",
                None,
                4_000,
                Some(1_000),
                0,
            );
            // 过滤 4：属于其它账号。
            seed(
                "cid-otheruser",
                "uid-other",
                "/home/u/ws-alpha",
                "别人的",
                None,
                5_000,
                None,
                0,
            );
            // 跳过 5：claw 工作区（账号绑定 IM 渠道，换账号后不可用）。
            seed(
                "cid-claw",
                UID,
                "/home/u/claw",
                "Claw",
                None,
                6_000,
                None,
                0,
            );
        }
        // cid-beta 有正文 jsonl → hasHistory=true；cid-alpha 没有 → false。
        std::fs::write(
            project_dir.join("cid-beta.jsonl"),
            "{\"sessionId\":\"cid-beta\"}\n",
        )
        .expect("seed session jsonl");

        // 2) 播种 CN 认证文件：`current_user_uid()` 正是从这里取 uid。
        let auth_file = buddy_switch_core::modules::auth_file::auth_file_path_for(Region::Cn);
        std::fs::create_dir_all(auth_file.parent().unwrap()).expect("create auth dir");
        std::fs::write(&auth_file, format!(r#"{{"account":{{"uid":"{UID}"}}}}"#))
            .expect("seed auth file");

        // 3) 驱动路由，然后**先清理**再断言——即便断言失败也不污染后续用例
        //    （`core_read_only_routes_return_expected_shapes` 仍以空库为前提）。
        let (status, body) = call_api(Method::GET, "/api/sessions", None).await;
        let _ = std::fs::remove_dir_all(&data_dir);
        let _ = std::fs::remove_file(&auth_file);

        assert_eq!(status, StatusCode::OK);
        // `source` / `warning` 由 `list_sessions_with_fallback_for` 透传：db 可读时为
        // `source:"db"`、`warning:null`（降级扫描时 warning 才为非空文本）。
        assert_eq!(
            exact_keys(&body),
            set_of(&["sessions", "current", "source", "warning"])
        );
        assert_eq!(
            body["current"],
            json!(UID),
            "current must come from the seeded auth file"
        );
        assert_eq!(body["source"], json!("db"), "db 可读时应标 source=db");

        let sessions = body["sessions"].as_array().expect("sessions array");
        let ids: Vec<&str> = sessions.iter().filter_map(|s| s["id"].as_str()).collect();
        // 恰好两条：软删除 / 其它账号被过滤，claw 被跳过。
        assert_eq!(
            ids,
            vec!["cid-beta", "cid-alpha"],
            "must return exactly the visible, non-claw sessions ordered by updated_at DESC: {body}"
        );

        let beta = &sessions[0];
        assert_eq!(
            exact_keys(beta),
            set_of(&[
                "id",
                "title",
                "cwd",
                "updatedAt",
                "hasHistory",
                "isPlayground",
                // core session 列表新增的会话体积字段（camelCase）。
                "sizeBytes",
            ]),
            "session item key set must be pinned"
        );
        assert_eq!(
            beta["title"],
            json!("Beta 自定义名"),
            "custom_title must win over title"
        );
        assert_eq!(beta["cwd"], json!("/home/u/ws-beta"));
        assert_eq!(beta["updatedAt"], json!(3_000));
        assert_eq!(
            beta["hasHistory"],
            json!(true),
            "cid-beta has a project jsonl"
        );
        assert_eq!(beta["isPlayground"], json!(true));

        let alpha = &sessions[1];
        assert_eq!(
            alpha["title"],
            json!("Alpha 原标题"),
            "no custom_title → fall back to title"
        );
        assert_eq!(alpha["updatedAt"], json!(2_000));
        assert_eq!(
            alpha["hasHistory"],
            json!(false),
            "cid-alpha has no project jsonl"
        );
        assert_eq!(alpha["isPlayground"], json!(false));
    }

    #[tokio::test]
    async fn gateway_read_only_routes_expose_pinned_contracts() {
        let _guard = test_guard();
        isolated_home();

        // status：键集合精确匹配（E3 契约，snake_case）。
        let (status, body) = call_api(Method::GET, "/api/gateway/status", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            exact_keys(&body),
            set_of(&[
                "enabled",
                "running",
                "addr",
                "base_url",
                "bind_addr",
                "port",
                "allow_non_loopback",
                "allow_ips",
                "version",
                // 账号池视图 + 最近失败原因（与 Trae 侧 `trae_gateway_status` 对位）。
                "pools",
                "accounts",
                "diagnose",
                "last_error",
            ]),
            "gateway_status key set must be pinned (snake_case)"
        );
        // 前端归一化读取 base_url；不得再出现 camelCase 键。
        assert!(
            body["base_url"].is_string(),
            "base_url must be present for the frontend"
        );
        assert!(!body.as_object().unwrap().contains_key("baseUrl"));
        assert_eq!(body["allow_ips"], json!([]));
        // `pools` 的两个版本键**恒定存在**：空池不是「未知」，前端据此直接渲染两张卡。
        assert_eq!(
            exact_keys(&body["pools"]),
            set_of(&["cn", "global"]),
            "pools 必须恒含 cn / global 两个键"
        );
        assert!(body["accounts"].is_array(), "accounts 必须是数组（可为空）");
        assert!(body["diagnose"].is_array(), "diagnose 必须是数组（可为空）");

        // config：snake_case 键集合。
        let (status, body) = call_api(Method::GET, "/api/gateway/config", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            exact_keys(&body),
            set_of(&[
                "enabled",
                "bind_addr",
                "port",
                "allow_non_loopback",
                "allow_ips",
                "log_keep",
                "log_bodies",
                "per_key_rate_limit",
                "max_rotate",
                "sanitize_fingerprints",
                "prompt_mode",
                "prompt_file",
                "sticky_ttl_ms",
                "pool",
                "allow_model_region_prefix",
                "max_body_mb",
                "max_context",
                // WorkBuddy 上游代理方式（#199）与按模型默认思考档（#200）。
                "upstream_via_proxy",
                // 上游 TLS 自定义 CA 路径（gateway 配置新增字段，随 B1 core/gateway 落地）。
                "upstream_ca_path",
                "model_efforts",
                // ★ issue #129：账号故障时自动切换（WB / Trae / Qoder 三份配置同名）。
                "auto_failover",
                // ★ C2：路由决策台账环形保留条数（`route_decisions.jsonl`）。
                "route_log_keep",
            ])
        );
        assert_eq!(body["allow_ips"], json!([]));

        // keys：仅 keys 键。
        //
        // ⚠️ 这里**不断言空列表**：Key 库是进程级共享的（`WB_SHARED_STATE`
        // 单例），同一进程里别的用例建的 Key 会留在这里。本用例的职责是
        // **只读路由的契约形状**（键集合 / 类型），不是「库是空的」——
        // 后者属于 Key 生命周期用例，且要靠「按 id 断言」而不是数条数。
        let (status, body) = call_api(Method::GET, "/api/gateway/keys", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(exact_keys(&body), set_of(&["keys"]));
        assert!(body["keys"].is_array(), "keys 必须是数组（可为空）");

        // models：CatalogSnapshot 顶层键。
        let (status, body) = call_api(Method::GET, "/api/gateway/models", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            exact_keys(&body),
            set_of(&[
                "region",
                "source",
                "fetched_at",
                "models",
                "note",
                // 目录变更可视：`revision`（模型条数）/ `updatedAt`（拉取时间），见 `routes/models.rs`。
                "revision",
                "updatedAt"
            ])
        );

        // logs
        let (status, body) = call_api(Method::GET, "/api/gateway/logs", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(exact_keys(&body), set_of(&["logs"]));
        // 空日志上的 `== []` 无法证伪「写入 → 读出」这条链路，故此处仅断言形状；
        // 内容由 `gateway_logs_route_returns_recorded_entries` 写入一条后精确断言。
        assert!(
            body["logs"].is_array(),
            "gateway logs must be a JSON array: {body}"
        );

        // strategy
        let (status, body) = call_api(Method::GET, "/api/gateway/strategy", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(exact_keys(&body), set_of(&["cn", "global"]));
    }

    #[tokio::test]
    async fn unknown_paths_fall_back_to_static_index() {
        let _guard = test_guard();
        isolated_home();

        // api_routes() 无 fallback：未知 /api 路径 → 404。
        let request = Request::builder()
            .method(Method::GET)
            .uri("/api/definitely-missing")
            .body(Body::empty())
            .unwrap();
        let response = api_routes().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        // router() 有静态 fallback：未知静态路径 → SPA 回退 index.html（F1 修复后
        // MIME 由**实际服务的资源**推导，未知路径也回退为 HTML）。
        let (status, content_type, body) = call_full(Method::GET, "/definitely-missing").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type, "text/html; charset=utf-8");
        assert!(
            body.to_lowercase().contains("<!doctype html"),
            "unknown static path should fall back to index.html"
        );

        // 未知 /api 路径在完整 router() 上同样回退到静态处理器（不是 JSON 404）。
        let (status, content_type, body) = call_full(Method::GET, "/api/definitely-missing").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type, "text/html; charset=utf-8");
        assert!(
            body.to_lowercase().contains("<!doctype html"),
            "unknown /api path should fall back to the static index, not a JSON 404"
        );

        // 命中 static_handler 的已知资源。
        let (status, content_type, body) = call_full(Method::GET, "/index.html").await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            content_type.contains("text/html"),
            "content-type: {content_type}"
        );
        assert!(body.to_lowercase().contains("<!doctype html"));

        let (status, content_type, _) = call_full(Method::GET, "/vite.svg").await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            content_type.contains("image/svg+xml"),
            "content-type: {content_type}"
        );
    }

    // -----------------------------------------------------------------------
    // F1 回归：静态资源的 Content-Type 必须由「**实际被服务的资源**」推导
    //
    // 生产 Bug：`static_handler` 曾用**请求路径**推导 MIME。SPA 深链（如 `/accounts`）
    // 在 embed 里落空 → 回退成 index.html 的**内容**，但 MIME 仍按无扩展名的请求路径
    // 计算，得到 `application/octet-stream`，浏览器把 HTML 当二进制**下载**而不是
    // 渲染应用（`App.tsx` 用的是 `BrowserRouter`，深链是常态）。
    // -----------------------------------------------------------------------

    /// F1：SPA 深链必须作为 HTML 返回——状态码 200、MIME 严格为 `text/html; charset=utf-8`、
    /// 且响应体确实是 index.html 的内容。
    #[tokio::test]
    async fn spa_deep_links_are_served_as_html_index() {
        let _guard = test_guard();
        isolated_home();

        // 基准：真实 index.html 的响应体，用来证明深链返回的是**同一份**内容。
        let (index_status, index_type, index_body) = call_full(Method::GET, "/index.html").await;
        assert_eq!(index_status, StatusCode::OK);
        assert_eq!(index_type, "text/html; charset=utf-8");
        assert!(index_body.to_lowercase().contains("<!doctype html"));

        for deep_link in ["/accounts", "/gateway", "/settings/nested/deep"] {
            let (status, content_type, body) = call_full(Method::GET, deep_link).await;
            assert_eq!(
                status,
                StatusCode::OK,
                "SPA deep link {deep_link} must be 200"
            );
            assert_eq!(
                content_type, "text/html; charset=utf-8",
                "SPA deep link {deep_link} must be served as HTML, not an octet-stream download"
            );
            assert_eq!(
                body, index_body,
                "SPA deep link {deep_link} must serve the exact index.html body"
            );
        }

        // 根路径同样回退 index.html，且是 HTML。
        let (status, content_type, body) = call_full(Method::GET, "/").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type, "text/html; charset=utf-8");
        assert_eq!(body, index_body);
    }

    /// F1：**真实存在的**静态资源 MIME 不受影响——仍由其自身扩展名推导。
    #[tokio::test]
    async fn real_static_asset_mime_is_derived_from_asset_name() {
        let _guard = test_guard();
        isolated_home();

        // 稳定的、非哈希命名资源。
        let (status, content_type, _) = call_full(Method::GET, "/vite.svg").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type, "image/svg+xml");

        let (status, content_type, _) = call_full(Method::GET, "/icon.png").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type, "image/png");

        let (status, content_type, _) = call_full(Method::GET, "/index.html").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type, "text/html; charset=utf-8");

        // 哈希命名的构建产物：从嵌入清单里取**真实**路径，避免硬编码哈希名失稳。
        let css = Assets::iter()
            .find(|path| path.ends_with(".css"))
            .expect("dist must embed a css asset");
        let (status, content_type, _) = call_full(Method::GET, &format!("/{css}")).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "embedded asset {css} must be served"
        );
        assert_eq!(content_type, "text/css", "asset {css} mime");

        let js = Assets::iter()
            .find(|path| path.ends_with(".js"))
            .expect("dist must embed a js asset");
        let (status, content_type, _) = call_full(Method::GET, &format!("/{js}")).await;
        assert_eq!(status, StatusCode::OK, "embedded asset {js} must be served");
        assert_eq!(content_type, "text/javascript", "asset {js} mime");
    }

    /// P0-5 护栏：**哈希产物可长缓存，`index.html` 必须回源校验**。
    ///
    /// 修前这条必红——所有静态响应都没有 `Cache-Control`（实测全仓零匹配）。
    ///
    /// 为什么两边都不能放松：
    /// - 若 `index.html` 也给了 `immutable`，用户会被钉在旧 HTML 上，而它引用的
    ///   旧哈希资源在新构建里已不存在 ⇒ **白屏**（正是 `embedded_index_html_*` 那条护栏的同族事故）。
    /// - 若 `assets/*` 不给长缓存，首屏 1.4 MB 每次刷新都重传（本地/局域网虽快，但纯属浪费）。
    #[tokio::test]
    async fn static_assets_are_immutable_but_index_must_revalidate() {
        let _guard = test_guard();
        isolated_home();

        // index.html：no-cache（且明确**不是** immutable）
        let (status, cache) = call_cache_control("/index.html").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(cache, "no-cache", "index.html 必须回源校验");

        // SPA 深链回退的也是 index.html ⇒ 同策略
        for deep_link in ["/accounts", "/gateway", "/settings/nested/deep", "/"] {
            let (status, cache) = call_cache_control(deep_link).await;
            assert_eq!(status, StatusCode::OK, "SPA 深链 {deep_link}");
            assert_eq!(
                cache, "no-cache",
                "SPA 深链 {deep_link} 回退 index.html，必须同策略"
            );
        }

        // 哈希产物：immutable 长缓存。从嵌入清单取**真实**路径，避免硬编码哈希名失稳。
        let hashed = Assets::iter()
            .find(|path| path.starts_with("assets/") && path.ends_with(".js"))
            .expect("dist must embed a hashed assets/*.js");
        let (status, cache) = call_cache_control(&format!("/{hashed}")).await;
        assert_eq!(status, StatusCode::OK, "embedded asset {hashed}");
        assert!(
            cache.contains("immutable") && cache.contains("max-age=31536000"),
            "哈希产物 {hashed} 必须长缓存，实际 Cache-Control = `{cache}`"
        );

        // 根目录下的**非**哈希文件（favicon 等）不得被当成不可变资源
        let (status, cache) = call_cache_control("/icon.png").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(cache, "no-cache", "非哈希根文件必须回源校验");
    }

    /// `cache_control_for` 的纯函数边界：只看前缀，`assets/` 之外的任何路径都必须 `no-cache`。
    #[test]
    fn cache_control_only_relaxes_inside_the_hashed_assets_dir() {
        assert!(cache_control_for("assets/index-abc123.js").contains("immutable"));
        assert!(cache_control_for("assets/x.woff2").contains("immutable"));
        assert_eq!(cache_control_for("index.html"), "no-cache");
        assert_eq!(cache_control_for("icon.png"), "no-cache");
        assert_eq!(cache_control_for("vite.svg"), "no-cache");
        // 形似但不在目录内的路径不得被误判（前缀必须带斜杠）
        assert_eq!(cache_control_for("assetsfoo/x.js"), "no-cache");
        assert_eq!(cache_control_for("assets"), "no-cache");
    }

    /// Q2 边界：SPA 回退 MIME 与请求**大小写 / query** 无关——`uri.path()` 已剥离 query，
    /// 大小写不同的深链同样「embed 落空 → index.html」回退，仍必须是 HTML。
    #[tokio::test]
    async fn spa_fallback_mime_is_case_and_query_insensitive() {
        let _guard = test_guard();
        isolated_home();

        let (_, _, index_body) = call_full(Method::GET, "/index.html").await;
        for uri in ["/Accounts", "/GATEWAY", "/accounts?tab=keys", "/settings/"] {
            let (status, content_type, body) = call_full(Method::GET, uri).await;
            assert_eq!(status, StatusCode::OK, "{uri} must be 200");
            assert_eq!(
                content_type, "text/html; charset=utf-8",
                "{uri} must be served as HTML regardless of case/query"
            );
            assert_eq!(
                body, index_body,
                "{uri} must serve the exact index.html body"
            );
        }
    }

    // -----------------------------------------------------------------------
    // 构建产物一致性护栏：`dist/` 只能装 WebUI 构建
    //
    // 背景（真实事故）：`npm run build`（Vite base `/`，供 rust-embed / Tauri
    // `frontendDist` / `scripts/fix-app.sh` 使用）与 `npm run build:demo`
    // （base `/trae-workbuddy-switch/`，仅供 GitHub Pages）**曾共同输出到 `dist/`**。
    // 若编译期 `dist/` 恰好是演示构建，`index.html` 会请求
    // `/trae-workbuddy-switch/assets/index-*.js`——该前缀在 embed 里不存在 →
    // `static_handler` 回退成 HTML → 浏览器模块脚本 MIME 校验失败：
    //   Failed to load module script: Expected a JavaScript-or-Wasm module script
    //   but the server responded with a MIME type of "text/html".
    // → **webui 与桌面端双双空白页**（实测 `#root` 子节点数为 0）。
    //
    // 该约定已由 `build:demo --outDir dist-demo` 保证，下面的测试是它的护栏：
    // 一旦有人把演示构建塞回 `dist/`，本测试立刻变红，而不是等到用户看到白屏。
    // -----------------------------------------------------------------------

    /// 取出 HTML 中所有**根绝对**资源引用（`src="/…"` / `href="/…"`）。
    ///
    /// 只收根绝对路径：跳过 `//cdn…`（协议相对）、`https://…`、`data:`、`#hash`。
    fn asset_refs_in(html: &str) -> Vec<String> {
        let mut refs: Vec<String> = Vec::new();
        for attr in ["src=\"", "href=\""] {
            let mut rest = html;
            while let Some(found) = rest.find(attr) {
                let tail = &rest[found + attr.len()..];
                let Some(end) = tail.find('"') else { break };
                let value = &tail[..end];
                if value.starts_with('/') && !value.starts_with("//") {
                    refs.push(value.to_string());
                }
                rest = &tail[end..];
            }
        }
        refs.sort();
        refs.dedup();
        refs
    }

    /// 取出 JS 产物里所有**引号包裹的** `assets/<name>.js|.css` 资源名。
    ///
    /// Vite 把「动态 import 的文件清单」放在入口 chunk 的 `__vite__mapDeps` 数组里，
    /// 形如 `["assets/AccountsPage-C5GdpMAe.js","assets/chart-DDcOHMGW.js",…]`。
    /// 这里只认「引号包起来、以 `assets/` 开头、以 `.js`/`.css` 结尾」的整串，
    /// 因此不会把恰好出现在字符串里的普通文本误判成资源名。
    fn quoted_asset_names_in(js: &str) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for quote in ['"', '\''] {
            let mut rest = js;
            while let Some(found) = rest.find(quote) {
                let tail = &rest[found + 1..];
                let Some(end) = tail.find(quote) else { break };
                let value = &tail[..end];
                if value.starts_with("assets/")
                    && (value.ends_with(".js") || value.ends_with(".css"))
                {
                    names.push(value.to_string());
                }
                rest = &tail[end..];
            }
        }
        names.sort();
        names.dedup();
        names
    }

    #[test]
    fn asset_refs_in_extracts_only_root_absolute_paths() {
        let html = concat!(
            r#"<link rel="icon" href="/icon.png">"#,
            r#"<script src="/assets/a.js"></script>"#,
            r#"<link href="//cdn.example.com/x.css">"#,
            r#"<img src="https://example.com/y.png">"#,
            "<a href=\"#top\">top</a>",
            r#"<a href="/relative-ok.css">css</a>"#,
        );
        assert_eq!(
            asset_refs_in(html),
            vec!["/assets/a.js", "/icon.png", "/relative-ok.css"]
        );
        assert!(asset_refs_in("<p>no refs</p>").is_empty());
    }

    /// 护栏：内嵌 `index.html` 引用的每个根绝对资源都必须能在 embed 中命中。
    ///
    /// 这条断言同时覆盖三类真实故障：① `dist/` 被演示构建覆盖（base 前缀不匹配）；
    /// ② 前端删了资源但 embed 未重编；③ `dist/` 与 embed 不同步。
    #[test]
    fn embedded_index_html_references_only_embedded_assets() {
        let index = Assets::get("index.html").expect("dist/index.html must be embedded");
        let html = String::from_utf8_lossy(&index.data).to_string();
        let refs = asset_refs_in(&html);
        assert!(
            !refs.is_empty(),
            "dist/index.html must reference at least one root-absolute asset: {html}"
        );
        for reference in &refs {
            let key = reference.trim_start_matches('/');
            assert!(
                Assets::get(key).is_some(),
                "dist/index.html references `{reference}` which is NOT embedded. \
                 `dist/` most likely holds a **demo** build (Vite base `/qoder-trae-workbuddy-switch/`). \
                 Run `npm run build` (NOT `npm run build:demo`) before compiling the server / Tauri app. \
                 Embedded paths: {:?}",
                Assets::iter().collect::<Vec<_>>()
            );
        }
    }

    /// 护栏的对照面：**正确**构建下，`index.html` 的脚本预加载同源路径也必须命中。
    /// （`/` 与 `/index.html` 两个入口都要能命中，避免只修一个出口。）
    #[test]
    fn embedded_index_html_is_servable_at_root_and_index() {
        assert!(
            Assets::get("index.html").is_some(),
            "dist/index.html must be embedded"
        );
        let files: Vec<String> = Assets::iter().map(|path| path.to_string()).collect();
        assert!(
            files.iter().any(|f| f.starts_with("assets/")),
            "dist must embed at least one assets/* file, got {files:?}"
        );
    }

    /// ★ 护栏（B2 路由懒加载配套）：入口 chunk 里列出的**每个动态 chunk** 都必须也在 embed 中。
    ///
    /// ## 为什么必须补这一条
    ///
    /// `embedded_index_html_references_only_embedded_assets` 只校验 `index.html` 里的
    /// **根绝对引用**。启用路由懒加载后，绝大多数资源改由**入口 JS** 动态 import
    /// （Vite 的 `__vite__mapDeps` 清单），`index.html` 里**根本看不见它们**
    /// ⇒ 那条护栏对懒加载 chunk **零覆盖**。
    ///
    /// ## 它防的是什么事故
    ///
    /// 与它守护的同一类：`dist/` 与 embed 不同步（改前端后未重编宿主），
    /// 或 `dist/` 被演示构建覆盖。症状比原来**更隐蔽** —— 首屏照常打开，
    /// 一点侧栏那个 chunk 就 404 ⇒ 页面**永久停在 `Suspense` 的 fallback 骨架**上，
    /// 用户看到的是「点了没反应」，而不是白屏。
    ///
    /// ## 不许空转
    ///
    /// 若提取器失效（比如 Vite 换了输出格式），`referenced` 会变成空集、
    /// 本测试就会恒真。故先断言它非空。
    #[test]
    fn embedded_entry_chunk_references_only_embedded_lazy_chunks() {
        let index = Assets::get("index.html").expect("dist/index.html must be embedded");
        let html = String::from_utf8_lossy(&index.data).to_string();
        let entry = asset_refs_in(&html)
            .into_iter()
            .find(|reference| reference.starts_with("/assets/") && reference.ends_with(".js"))
            .expect("index.html 必须引用一个入口脚本");
        let key = entry.trim_start_matches('/');
        let chunk = Assets::get(key).expect("入口脚本必须在 embed 中");
        let source = String::from_utf8_lossy(&chunk.data).to_string();

        let referenced = quoted_asset_names_in(&source);
        assert!(
            !referenced.is_empty(),
            "入口脚本 {key} 里没找到任何 assets/* 引用 —— 要么懒加载被移除、\
             要么提取器失效。本护栏**不得空转**：请先修提取器再放行。"
        );

        let embedded: Vec<String> = Assets::iter().map(|path| path.to_string()).collect();
        for name in &referenced {
            assert!(
                embedded.iter().any(|entry| entry == name),
                "入口脚本引用了 `{name}`，但它不在 embed 中。\
                 `dist/` 与 embed 不同步（改前端后未重编宿主），或 `dist/` 被演示构建覆盖。\n\
                 已嵌入的 assets/*：{:?}",
                embedded
                    .iter()
                    .filter(|entry| entry.starts_with("assets/"))
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn quoted_asset_names_in_extracts_only_real_bundle_names() {
        let js = concat!(
            r#"const d=["assets/AccountsPage-C5GdpMAe.js","assets/chart-DDcOHMGW.js"];"#,
            r#"import("./index-BOrx8Cn2.js");"#,
            r#"const note="assets/not-a-file.txt";"#,
            r#"const other="src/components/foo.js";"#,
            r#"const cdn="https://cdn.example.com/assets/x.js";"#,
        );
        assert_eq!(
            quoted_asset_names_in(js),
            vec![
                "assets/AccountsPage-C5GdpMAe.js",
                "assets/chart-DDcOHMGW.js"
            ],
            "只收「引号包裹 + assets/ 前缀 + .js/.css 结尾」的整串"
        );
        assert!(quoted_asset_names_in("no assets here").is_empty());
    }

    /// Q2 独立证明：F2 护栏要求覆盖目录**已存在**，否则 `set_var` 会被静默忽略
    /// 并回落真实 home。这里直接断言生产 `home_dir()` 解析到隔离临时目录——
    /// 若隔离失效则 `home_dir()` 会返回真实 home（不在 temp 下），本断言即变红。
    #[test]
    fn isolated_home_override_is_actually_effective() {
        let _guard = test_guard();
        let home = isolated_home();
        let resolved = buddy_switch_core::modules::config::home_dir();
        assert!(
            resolved.starts_with(std::env::temp_dir()),
            "home_dir() must resolve inside the temp dir, got {resolved:?}"
        );
        assert_eq!(
            resolved, home,
            "BUDDY_SWITCH_HOME override must resolve home_dir() to the isolated temp dir"
        );
    }

    #[tokio::test]
    async fn corrupt_mcp_library_is_not_an_empty_success() {
        use std::io::Write;
        let _guard = test_guard();
        let home = isolated_home();
        let dir = buddy_switch_core::modules::config::store_dir().join("mcp-center");
        assert!(dir.starts_with(home));
        std::fs::create_dir_all(&dir).unwrap();
        let mut fixture = tempfile::Builder::new()
            .prefix("servers.json")
            .rand_bytes(0)
            .tempfile_in(&dir)
            .unwrap();
        assert_eq!(fixture.path(), dir.join("servers.json"));
        fixture.write_all(b"{fixture-secret").unwrap();
        let _cleanup = fixture.into_temp_path();
        for uri in ["/api/center/mcp/list", "/api/center/mcp/check"] {
            let (status, body) = call_api(Method::POST, uri, Some(json!({"payload": {}}))).await;
            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(body["ok"], false);
            assert_eq!(body["code"], "center.internal_error");
            assert_eq!(body["error"], "MCP 中心库解析失败");
            assert!(!body.to_string().contains("fixture-secret"));
        }
    }

    // -----------------------------------------------------------------------
    // 写操作路由（隔离 home 下串行）
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn gateway_key_lifecycle_never_leaks_secrets_over_http() {
        let _guard = test_guard();
        isolated_home();

        // ★ 先建一把「常驻」Key。
        //
        // 本用例后面要验证「吊销 → 恢复 → 再吊销 → 删除」这条全链路。
        // 但管理面有一条**产品护栏**（`apikey.rs::would_lock_out`，c9f629f0 引入）：
        // 「最后一把启用中的 Key 不许吊销」—— 那是防止把用户锁在门外，不是缺陷。
        // 既然库里有这一条，用例就必须**造出「不是最后一把」的局面**：
        // 只建一把就吊销，护栏会（正确地）回 400，用例便红在一步与被测特性
        //（凭据不泄露）无关的断言上。这条是**用例未跟上产品**，不是回归。
        let (status, body) = call_api(
            Method::POST,
            "/api/gateway/keys",
            Some(json!({"name": "e2-keepalive", "region": "cn"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "seed keepalive key: {body}");
        let keepalive_id = body["record"]["id"]
            .as_str()
            .expect("keepalive record id")
            .to_string();

        // create：明文随创建响应返回（此刻**不落盘**，用户选「保存到本软件」后才随列表下发）。
        let (status, body) = call_api(
            Method::POST,
            "/api/gateway/keys",
            Some(json!({"name": "e2-lifecycle", "region": "cn"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["ok"], json!(true));
        let plaintext = body["key"]
            .as_str()
            .expect("create must return the plaintext of this key")
            .to_string();
        assert!(plaintext.starts_with("sk-wb-"), "plaintext: {plaintext}");
        assert_eq!(plaintext.len(), "sk-wb-".len() + 32);
        let record_id = body["record"]["id"]
            .as_str()
            .expect("create record id")
            .to_string();

        // list：掩码 + 可空明文字段；hash / sha256 摘要仍绝不下发。
        let (status, body) = call_api(Method::GET, "/api/gateway/keys", None).await;
        assert_eq!(status, StatusCode::OK);
        // ★ 按 **id** 取记录，不按位置（`keys[0]`）。
        //   本用例为了绕开「最后一把 Key 不许吊销」的护栏而多建了一把常驻 Key，
        //   于是被测 Key 不再一定是列表第一条。用位置索引会让断言指向**另一条**记录，
        //   而且失败信息会指向一个与被测特性无关的地方。
        let ours = key_by_id(&body, &record_id);
        assert_eq!(
            exact_keys(ours),
            set_of(&[
                "id",
                "name",
                "region",
                "prefix",
                // ⚠️ `suffix`（明文末 4 位）是 `apikey.rs` 的**显式白名单**成员
                // （E3 新增，用户靠它确认是哪一把）。本用例原先漏了这一格，
                // 于是 `suffix` 一加进来就变红 —— 属**用例未同步**，不是泄露。
                // 真正的红线在下面两条断言（无 hash / 无 sha256 摘要）。
                "suffix",
                "createdAt",
                "revokedAt",
                "revoked",
                "lastUsedAt",
                // ★ issue #76：策略七件套（`apikey.rs` 同款白名单已同步）。
                //   与 `suffix` 同一性质：**显式批准**才进列表视图；
                //   真正的红线是下面两条（无 hash / 无摘要）。
                "quotaMode",
                "quotaLimit",
                "quotaUnit",
                "quotaPeriod",
                "scopeMode",
                "scopeAccounts",
                "scopeGroups",
                // ★ 2026-11-04：明文随列表下发（前端眼睛显隐），旧记录为 null。
                "plaintext",
                // ★ C4：日 / 月美元预算与并发上限（策略字段，非 hash / 摘要）。
                "budgetUsdDaily",
                "budgetUsdMonthly",
                "concurrency",
            ]),
            "list record must be an explicit whitelist"
        );
        assert!(!ours.as_object().unwrap().contains_key("hash"));

        let serialized = serde_json::to_string(&body).unwrap();
        assert!(
            !serialized.contains("hash"),
            "list body must not contain a `hash` field"
        );
        // ★ 2026-11-04：创建时不落盘明文 ⇒ 列表默认是 null，用户选「保存到本软件」后才有值。
        assert!(ours["plaintext"].is_null(), "未保存前列表不得下发明文");
        assert!(
            !serialized.contains(&buddy_switch_gateway::apikey::sha256_hex(&plaintext)),
            "list body must not contain the sha256 digest"
        );
        assert!(
            !contains_hex_run(&serialized, 64),
            "list body must not contain any 64-char hex digest: {serialized}"
        );

        // 走「保存到本软件」那条 HTTP 路由 → 明文才落盘、列表才下发。
        let (status, body) = call_api(
            Method::POST,
            "/api/gateway/keys/plaintext",
            Some(json!({"id": record_id, "plaintext": plaintext})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "save plaintext: {body}");
        let (status, body) = call_api(Method::GET, "/api/gateway/keys", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            key_by_id(&body, &record_id)["plaintext"],
            json!(plaintext),
            "保存后明文应随列表下发"
        );
        // 传错值必须被拒（sha256 校验），不得写进一条「眼睛显示的值不能用」的记录。
        let (status, _) = call_api(
            Method::POST,
            "/api/gateway/keys/plaintext",
            Some(json!({"id": record_id, "plaintext": "sk-wb-ffffffffffffffffffffffffffffffff"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "已有明文时幂等成功，不改值");
        let (_, body) = call_api(Method::GET, "/api/gateway/keys", None).await;
        assert_eq!(
            key_by_id(&body, &record_id)["plaintext"],
            json!(plaintext),
            "幂等不覆盖"
        );

        // 未吊销直接删除 → 400 + 可读错误。
        let (status, body) = call_api(
            Method::POST,
            "/api/gateway/keys/delete",
            Some(json!({"id": record_id})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["ok"], json!(false));
        assert!(
            body["error"].as_str().unwrap_or("").contains("吊销"),
            "error should instruct to revoke first: {body}"
        );

        // 未吊销直接恢复 → 400 + 可读错误（恢复只对**已吊销**的 Key 有意义）。
        let (status, body) = call_api(
            Method::POST,
            "/api/gateway/keys/restore",
            Some(json!({"id": record_id})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["ok"], json!(false));
        assert!(
            body["error"].as_str().unwrap_or("").contains("未吊销"),
            "error should say the key is not revoked: {body}"
        );

        // 吊销 → 恢复 → 列表回到「启用」（两条出口都可用，故用户在吊销后**两个选择都在**）。
        let (status, body) = call_api(
            Method::POST,
            "/api/gateway/keys/revoke",
            Some(json!({"id": record_id})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["ok"], json!(true));

        let (_, body) = call_api(Method::GET, "/api/gateway/keys", None).await;
        assert_eq!(key_by_id(&body, &record_id)["revoked"], json!(true));
        assert!(
            key_by_id(&body, &record_id)["revokedAt"].as_i64().is_some(),
            "revokedAt 应落时间戳"
        );

        let (status, body) = call_api(
            Method::POST,
            "/api/gateway/keys/restore",
            Some(json!({"id": record_id})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["ok"], json!(true));

        let (_, body) = call_api(Method::GET, "/api/gateway/keys", None).await;
        assert_eq!(
            key_by_id(&body, &record_id)["revoked"],
            json!(false),
            "恢复后应回到启用"
        );
        assert!(
            key_by_id(&body, &record_id)["revokedAt"].is_null(),
            "恢复必须清空 revokedAt"
        );

        // 再吊销 → 删除成功 → 被测 Key 从列表消失
        //（吊销 → 恢复 → 再吊销 → 删除 全链路可反复）。
        let (status, _) = call_api(
            Method::POST,
            "/api/gateway/keys/revoke",
            Some(json!({"id": record_id})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, body) = call_api(
            Method::POST,
            "/api/gateway/keys/delete",
            Some(json!({"id": record_id})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["ok"], json!(true));

        // ★ 断言的是「**被测那把**已不在列表里」，不是「列表为空」——
        //   为绕开吊销护栏而建的那把常驻 Key 必须还在（它本来就该在）。
        let (_, body) = call_api(Method::GET, "/api/gateway/keys", None).await;
        let remaining = body["keys"].as_array().expect("keys array");
        assert!(
            !remaining
                .iter()
                .any(|record| record["id"] == json!(record_id)),
            "被删除的 Key 不应再出现在列表里: {body}"
        );
        assert!(
            remaining
                .iter()
                .any(|record| record["id"] == json!(keepalive_id)),
            "常驻 Key 必须保留（它没有被删除）: {body}"
        );
    }

    #[tokio::test]
    async fn gateway_save_config_rejects_invalid_and_persists_disabled() {
        let _guard = test_guard();
        isolated_home();

        // 端口类型错误 → 400（而非 500）。
        let (status, body) = call_api(
            Method::POST,
            "/api/gateway/config",
            Some(json!({"port": "not-a-number"})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["ok"], json!(false));
        assert!(
            body["error"]
                .as_str()
                .unwrap_or("")
                .contains("配置格式错误"),
            "error: {body}"
        );

        // 合法但禁用监听：不得真的绑定端口。
        let (status, body) = call_api(
            Method::POST,
            "/api/gateway/config",
            Some(json!({
                "enabled": false,
                "bind_addr": "127.0.0.1",
                "port": 57891,
                "allow_non_loopback": false,
                "log_keep": 50,
                "log_bodies": false
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["ok"], json!(true));
        assert_eq!(body["running"], json!(false));
        assert_eq!(body["addr"], Value::Null);

        // 配置必须落盘到隔离 home（证明读写未触碰真实用户目录）。
        let config_file = isolated_home()
            .join(".buddy-switch")
            .join("gateway_config.json");
        assert!(
            config_file.is_file(),
            "config must persist to the isolated home"
        );
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(&config_file).unwrap()).unwrap();
        assert_eq!(saved["enabled"], json!(false));
        assert_eq!(saved["log_keep"], json!(50));
    }

    #[test]
    fn web_checkin_status_keeps_account_identity() {
        let item = checkin_status_item(
            &json!({"id": "account-1", "email": "user@example.com"}),
            json!({"ok": true, "todayCheckedIn": true}),
        );

        assert_eq!(item["accountId"], "account-1");
        assert_eq!(item["email"], "user@example.com");
        assert_eq!(item["todayCheckedIn"], true);
    }

    #[test]
    fn web_checkin_status_preserves_failure_state() {
        let item = checkin_status_item(
            &json!({"id": "account-2"}),
            json!({"ok": false, "todayCheckedIn": false, "error": "status failed"}),
        );

        assert_eq!(item["accountId"], "account-2");
        assert_eq!(item["ok"], false);
        assert_eq!(item["error"], "status failed");
    }

    /// 排程配置路由：GET 输出新键 `*_times`；POST 校验非法时点、旧键仍被接受，
    /// 且错误指向 `*_enabled`。
    ///
    /// issue #27 起时点粒度到分钟（`"HH:MM"`）。路由层是**唯一**把配置直接交给客户端的
    /// 出口，因此这里要钉住三件事：① 响应只出新键（旧键留着会让两套字段长期并存）；
    /// ② 分钟值原样往返（被截成整点就等于功能没生效）；③ 老客户端提交的 `*_hours`
    /// 不会 400、也不会静默落默认。
    #[tokio::test]
    async fn schedule_config_route_validates_times() {
        let _guard = test_guard();
        isolated_home();

        let (status, body) = call_api(Method::GET, "/api/schedule/config", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["checkin_times"], json!(["09:00", "21:00"]));
        assert_eq!(body["activity_times"], json!(["10:00"]));
        assert_eq!(body["activity_report_count"], json!(5));
        assert_eq!(body["checkin_enabled"], json!(true));
        assert!(
            // 用 `contains_key` 而不是 `body.get("…")`：`check:api` 的 [naming] 规则要求
            // 服务端任何 `.get("snake_key")` 都必须带 camelCase 双读（前端发 camelCase），
            // 而这里要断言的恰恰是「旧键**不存在**」，双读语义完全不适用。
            !body
                .as_object()
                .is_some_and(|map| map.contains_key("checkin_hours")),
            "响应不得再输出旧键（新旧两套字段并存会让「哪份是真的」无从判断）：{body}"
        );

        // 分钟粒度必须原样往返。
        let (status, body) = call_api(
            Method::POST,
            "/api/schedule/config",
            Some(json!({"checkin_times": ["09:37"]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["checkin_times"], json!(["09:37"]));

        // 旧键（整点整数）仍可写：等价于 `hour:00`。
        let (status, body) = call_api(
            Method::POST,
            "/api/schedule/config",
            Some(json!({"travel_hours": [7, 19]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["travel_times"], json!(["07:00", "19:00"]));

        // 抖动幅度：默认 0（关闭）→ 可写 → 非法值 400。
        let (status, body) = call_api(Method::GET, "/api/schedule/config", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["checkin_jitter_minutes"], json!(0), "抖动默认必须关闭");

        let (status, body) = call_api(
            Method::POST,
            "/api/schedule/config",
            Some(json!({"checkin_jitter_minutes": 15})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["checkin_jitter_minutes"], json!(15));

        let (status, body) = call_api(
            Method::POST,
            "/api/schedule/config",
            Some(json!({"checkin_jitter_minutes": 61})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            body["error"]
                .as_str()
                .unwrap_or("")
                .contains("checkin_enabled"),
            "抖动越界的文案必须指向 *_enabled：{body}"
        );

        // 非法时点（分钟越界）→ 400，且文案指向开关。
        let (status, body) = call_api(
            Method::POST,
            "/api/schedule/config",
            Some(json!({"checkin_times": ["24:00"]})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["ok"], json!(false));
        assert!(
            body["error"]
                .as_str()
                .unwrap_or("")
                .contains("checkin_enabled"),
            "错误文案必须指向 *_enabled：{body}"
        );
    }

    // -----------------------------------------------------------------------
    // region 隔离（E1，可证伪断言）
    //
    // 目的：证明宿主**真的按请求里的 region 分派**到 core 的 `*_for(region, …)`
    // 变体，而不是忽略 region 恒按 CN。以下用例都是「改坏即变红」的形态：
    //   · 若把 `region` 从 args 里丢掉 / 恒按 CN 处理 → 断言立刻失败。
    // -----------------------------------------------------------------------

    /// 播种某 region 的账号库（`~/.buddy-switch/accounts.json` / `accounts.global.json`）。
    fn seed_accounts(region: Region, accounts: Value) {
        let file = buddy_switch_core::modules::region::accounts_file_for(region);
        std::fs::create_dir_all(file.parent().unwrap()).expect("create store dir");
        std::fs::write(&file, serde_json::to_string(&accounts).unwrap()).expect("seed accounts");
    }

    /// 清理某 region 的账号库，避免种子泄漏到其它用例。
    fn clear_accounts(region: Region) {
        let file = buddy_switch_core::modules::region::accounts_file_for(region);
        let _ = std::fs::remove_file(&file);
    }

    fn account_ids(body: &Value) -> Vec<String> {
        body["accounts"]
            .as_array()
            .expect("accounts array")
            .iter()
            .filter_map(|a| a["id"].as_str().map(String::from))
            .collect()
    }

    /// 两套独立账号库各自只对本 region 可见：`?region=cn` 只看得到 CN，
    /// `?region=global` 只看得到 Global；缺省 region 仍等价于 cn。
    #[tokio::test]
    async fn accounts_route_is_region_isolated() {
        let _guard = test_guard();
        isolated_home();

        seed_accounts(
            Region::Cn,
            json!([{"id": "cn-only", "uid": "uid-cn", "email": "cn@example.com"}]),
        );
        seed_accounts(
            Region::Global,
            json!([{"id": "global-only", "uid": "uid-global", "email": "global@example.com"}]),
        );

        let (status_cn, body_cn) = call_api(Method::GET, "/api/accounts?region=cn", None).await;
        let (status_global, body_global) =
            call_api(Method::GET, "/api/accounts?region=global", None).await;
        let (status_default, body_default) = call_api(Method::GET, "/api/accounts", None).await;

        // 先清理，再断言：即便断言失败也不会把种子留给后续用例。
        clear_accounts(Region::Cn);
        clear_accounts(Region::Global);

        assert_eq!(status_cn, StatusCode::OK);
        assert_eq!(status_global, StatusCode::OK);
        assert_eq!(status_default, StatusCode::OK);

        assert_eq!(body_cn["region"], json!("cn"));
        assert_eq!(
            account_ids(&body_cn),
            vec!["cn-only"],
            "region=cn 只能看到 CN 账号库：{body_cn}"
        );

        assert_eq!(body_global["region"], json!("global"));
        assert_eq!(
            account_ids(&body_global),
            vec!["global-only"],
            "region=global 只能看到 Global 账号库：{body_global}"
        );

        // 旧行为不破：缺省 region 等价于 cn。
        assert_eq!(body_default["region"], json!("cn"));
        assert_eq!(
            account_ids(&body_default),
            vec!["cn-only"],
            "缺省 region 必须等价于 cn：{body_default}"
        );
    }

    /// 对一个**只存在于 Global 库**的账号执行删除：`{region:"cn"}` 必须失败，
    /// `{region:"global"}` 必须成功。
    ///
    /// 这是「宿主真的按 region 分派」的可证伪断言——若宿主忽略 region、恒按 CN 删除，
    /// 则成功分支会因 CN 库里没有该 id 而 400，本用例必然变红。
    #[tokio::test]
    async fn delete_route_dispatches_by_region() {
        let _guard = test_guard();
        isolated_home();

        seed_accounts(Region::Cn, json!([]));
        seed_accounts(
            Region::Global,
            json!([{"id": "global-victim", "uid": "uid-g", "email": "g@example.com"}]),
        );

        // region=cn：该账号在 CN 库不存在 → 400，且不得影响 Global 库。
        let (status, body) = call_api(
            Method::POST,
            "/api/delete",
            Some(json!({"accountId": "global-victim", "region": "cn"})),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "CN 库不得删除 Global 账号：{body}"
        );
        assert_eq!(body["ok"], json!(false));

        let (_, still_there) = call_api(Method::GET, "/api/accounts?region=global", None).await;
        assert_eq!(
            account_ids(&still_there),
            vec!["global-victim"],
            "失败的删除不得改动 Global 库：{still_there}"
        );

        // region=global：命中 → 200 + ok。
        let (status, body) = call_api(
            Method::POST,
            "/api/delete",
            Some(json!({"accountId": "global-victim", "region": "global"})),
        )
        .await;
        let (_, emptied) = call_api(Method::GET, "/api/accounts?region=global", None).await;

        clear_accounts(Region::Cn);
        clear_accounts(Region::Global);

        assert_eq!(
            status,
            StatusCode::OK,
            "Global 必须能删除 Global 账号：{body}"
        );
        assert_eq!(body["ok"], json!(true));
        assert!(
            account_ids(&emptied).is_empty(),
            "删除后 Global 库应为空：{emptied}"
        );
    }

    /// P5 T03：参数化命令（导出 / 导入 / 积分）的 `scope` 必须 fail-closed（未知 / 空 / 缺 ⇒ 400）。
    ///
    /// 与 `src-tauri/src/commands.rs` 的 `parameterized_scope_tests` **互为镜像**
    /// （同款实现散落两 crate 是刻意不去重，见共享知识）。
    ///
    /// 可证伪：把某条 handler 的 `resolve_scope_param(...)` 换成 `unwrap_or(Scope::WbCn)`
    /// 式回落，第一条断言立即变红 —— 那正是「拼错 `trae-glboal` 静默读写 `wb-cn` 的库」的缺陷形态。
    #[tokio::test]
    async fn parameterized_account_commands_reject_unknown_scope() {
        let _guard = test_guard();
        isolated_home();

        for uri in [
            "/api/accounts/export",
            "/api/accounts/export-to-path",
            "/api/accounts/import",
            "/api/accounts/import-local",
            "/api/data-dir/open",
            "/api/credits/query",
            "/api/checkin/status/query",
        ] {
            // 未知 / 拼错的作用域 ⇒ 400（`resolve_scope_param` 在落盘之前失败）。
            let (status, body) = call_api(
                Method::POST,
                uri,
                Some(json!({ "scope": "trae-glboal", "accountIds": [] })),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}: {body}");
            assert_eq!(body["ok"], json!(false), "{uri}: {body}");
            assert!(
                body["error"].as_str().unwrap_or("").contains("wb-cn"),
                "{uri} 的错误文案必须列出合法作用域: {body}"
            );

            // 缺 scope 同样 400（scope 是必填维度，缺它无从判断该读哪个库）。
            let (status, body) = call_api(Method::POST, uri, Some(json!({}))).await;
            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "{uri} 缺 scope 必须 400: {body}"
            );
        }
    }

    // =======================================================================
    // 第四轮任务③：remote_readonly 路由级集成测试（真实 `router()` 两层）
    //
    // remote_readonly.rs 内的 8 个单测只覆盖纯函数 decide/escape_matches；
    // 这里经 `router().oneshot()` 走完整栈（api_guard + remote_readonly::guard），
    // 用临时 home 写 v4-policies.json 开启远程只读，断言：
    //   ① 非回环写 → 403 + code=policy.remote_readonly + 审计落盘；
    //   ② 回环写 → 进入 handler（非 403）；
    //   ③ X-Buddy-Remote-Admin 命中 pairingCode → 放行；错误凭证仍拦；
    //   ④ 只读 POST 白名单（forecast）非回环 → 放行；
    //   ⑤ enabled=false → 非回环写放行。
    // =======================================================================

    const RR_REMOTE_HOST: &str = "192.168.1.50:57891";
    const RR_LOCAL_HOST: &str = "127.0.0.1:57891";
    const RR_WRITE_PATH: &str = "/api/accounts/remark";
    const RR_READONLY_PATH: &str = "/api/usage-stats/forecast";
    const RR_PAIRING: &str = "pair-test-code-4f2a";

    /// 驱动完整 `router()`（含 api_guard + remote_readonly 两层），可带自定义头与 JSON body。
    async fn call_router_json(
        method: Method,
        uri: &str,
        host: Option<&str>,
        extra_headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(host) = host {
            builder = builder.header("host", host);
        }
        for (name, value) in extra_headers {
            builder = builder.header(*name, *value);
        }
        let request = match body {
            Some(value) => builder
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&value).unwrap()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let response = router().oneshot(request).await.expect("router call");
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("read body");
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, value)
    }

    /// 写 `v4-policies.json` 开启/关闭远程只读（pairingCode 可选）。
    fn write_remote_readonly_policy(enabled: bool, pairing_code: Option<&str>) {
        let dir = buddy_switch_core::modules::config::store_dir();
        std::fs::create_dir_all(&dir).expect("create store dir");
        let mut segment = serde_json::Map::new();
        segment.insert("enabled".to_string(), Value::Bool(enabled));
        if let Some(code) = pairing_code {
            segment.insert("pairingCode".to_string(), Value::String(code.to_string()));
        }
        let policy = serde_json::json!({ "remoteReadonly": segment });
        let path = dir.join(buddy_switch_core::modules::v4_policies::FILE_NAME);
        std::fs::write(path, serde_json::to_vec_pretty(&policy).unwrap())
            .expect("write v4-policies.json");
    }

    /// 读取隔离 home 下全部 runtime 日志，判断是否含某片段（审计落盘证据）。
    fn runtime_logs_contain(needle: &str) -> bool {
        let logs_dir = buddy_switch_core::modules::runtime_log::logs_dir();
        let Ok(entries) = std::fs::read_dir(&logs_dir) else {
            return false;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("log") {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(&path) {
                if text.contains(needle) {
                    return true;
                }
            }
        }
        false
    }

    #[tokio::test]
    async fn remote_readonly_router_layers_enforce_escape_whitelist_and_disable() {
        let _guard = test_guard();
        isolated_home();

        // 测试结束删除策略文件，避免 enabled=true 残留影响同进程后续路由用例。
        let policy_path = buddy_switch_core::modules::config::store_dir()
            .join(buddy_switch_core::modules::v4_policies::FILE_NAME);
        struct PolicyCleanup(std::path::PathBuf);
        impl Drop for PolicyCleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let _cleanup = PolicyCleanup(policy_path);

        let write_body = json!({ "scope": "wb", "id": "probe-nonexistent", "remark": "rr-test" });

        // ① 开启 + 非回环写：remote_readonly 必须在 HTTP 边界 403，code 稳定，且写审计。
        write_remote_readonly_policy(true, Some(RR_PAIRING));
        let (status, body) = call_router_json(
            Method::POST,
            RR_WRITE_PATH,
            Some(RR_REMOTE_HOST),
            &[],
            Some(write_body.clone()),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "① 非回环写应被远程只读拦截: {body}"
        );
        assert_eq!(body["code"], json!("policy.remote_readonly"), "① 稳定 code: {body}");
        assert_eq!(body["ok"], json!(false));
        assert!(
            runtime_logs_contain("remote-readonly"),
            "① 拦截必须写 runtime_log 审计行"
        );

        // ② 回环 Host 写：本机可信，守卫放行进入 handler（非 403、非 remote_readonly code）。
        let (status, body) = call_router_json(
            Method::POST,
            RR_WRITE_PATH,
            Some(RR_LOCAL_HOST),
            &[],
            Some(write_body.clone()),
        )
        .await;
        assert_ne!(status, StatusCode::FORBIDDEN, "② 回环写不应被拦: {body}");
        assert_ne!(
            body["code"].as_str(),
            Some("policy.remote_readonly"),
            "② 不应带拦截 code: {body}"
        );

        // ③ 非回环写 + 正确 pairingCode 逃生头：放行（api_guard 已由 ALLOWED_HOSTS 放行该 Host）。
        let (status, body) = call_router_json(
            Method::POST,
            RR_WRITE_PATH,
            Some(RR_REMOTE_HOST),
            &[("X-Buddy-Remote-Admin", RR_PAIRING)],
            Some(write_body.clone()),
        )
        .await;
        assert_ne!(status, StatusCode::FORBIDDEN, "③ pairingCode 逃生应放行: {body}");
        assert_ne!(
            body["code"].as_str(),
            Some("policy.remote_readonly"),
            "③ 不应带拦截 code: {body}"
        );

        // ③-bis 错误 pairingCode 不得逃生：仍 403。
        let (status, body) = call_router_json(
            Method::POST,
            RR_WRITE_PATH,
            Some(RR_REMOTE_HOST),
            &[("X-Buddy-Remote-Admin", "wrong-code")],
            Some(write_body.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "③-bis 错误凭证必须仍被拦: {body}");
        assert_eq!(body["code"], json!("policy.remote_readonly"));

        // ④ 只读 POST 白名单（forecast）非回环：放行。
        let (status, body) = call_router_json(
            Method::POST,
            RR_READONLY_PATH,
            Some(RR_REMOTE_HOST),
            &[],
            Some(json!({})),
        )
        .await;
        assert_ne!(status, StatusCode::FORBIDDEN, "④ 只读白名单 POST 应放行: {body}");
        assert_ne!(
            body["code"].as_str(),
            Some("policy.remote_readonly"),
            "④ 不应带拦截 code: {body}"
        );

        // ⑤ enabled=false：非回环写放行（守卫不读/不拦）。
        write_remote_readonly_policy(false, None);
        let (status, body) = call_router_json(
            Method::POST,
            RR_WRITE_PATH,
            Some(RR_REMOTE_HOST),
            &[],
            Some(write_body),
        )
        .await;
        assert_ne!(status, StatusCode::FORBIDDEN, "⑤ 关闭远程只读后应放行: {body}");
        assert_ne!(
            body["code"].as_str(),
            Some("policy.remote_readonly"),
            "⑤ 不应带拦截 code: {body}"
        );
    }

    // -----------------------------------------------------------------------
    // 第四轮任务①：json_err_in Response 级信封测试
    // 验证域码派生、error 文本与 HTTP 状态原样保留；精确 json_err_code 不被域码覆盖。
    // -----------------------------------------------------------------------
    #[tokio::test]
    async fn json_err_in_response_keeps_status_error_and_domain_code() {
        let resp = json_err_in(
            "gateway",
            "上游供应商返回 500".to_string(),
            StatusCode::INTERNAL_SERVER_ERROR,
        );
        assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["ok"], json!(false));
        assert_eq!(v["error"], json!("上游供应商返回 500"));
        assert_eq!(v["code"], json!("gateway.internal_error"));

        // 404 走 not_found 后缀；不同域前缀互不串味。
        let resp = json_err_in("trae", "会话不存在".to_string(), StatusCode::NOT_FOUND);
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["code"], json!("trae.not_found"));
        assert_eq!(v["error"], json!("会话不存在"));
    }

    #[tokio::test]
    async fn json_err_code_precise_code_is_not_overridden_by_domain() {
        // 显式精确码（如 policy.remote_readonly）走 json_err_code，不经过 json_err_in 域派生。
        let resp = crate::error_envelope::json_err_code(
            StatusCode::FORBIDDEN,
            "policy.remote_readonly",
            "远程只读已启用",
        )
        .into_response();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["code"], json!("policy.remote_readonly"));
        assert_eq!(v["error"], json!("远程只读已启用"));
    }

    // -----------------------------------------------------------------------
    // 第五轮任务⑤⑥：local-profile 读写路由 + FX 刷新路由/可注入 helper
    // -----------------------------------------------------------------------

    /// 测试内临时覆盖 `BUDDY_SWITCH_HOME`（须在 `test_guard()` 串行区内使用），drop 还原并清理。
    struct TempHome {
        dir: std::path::PathBuf,
        prev: Option<String>,
    }

    impl Drop for TempHome {
        fn drop(&mut self) {
            match &self.prev {
                Some(value) => std::env::set_var(BUDDY_SWITCH_HOME_ENV, value),
                None => std::env::remove_var(BUDDY_SWITCH_HOME_ENV),
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn temp_home(tag: &str) -> TempHome {
        let dir = std::env::temp_dir().join(format!(
            "server-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let prev = std::env::var(BUDDY_SWITCH_HOME_ENV).ok();
        std::env::set_var(BUDDY_SWITCH_HOME_ENV, &dir);
        TempHome { dir, prev }
    }

    /// 临时设置进程级 env，drop 还原（FX mock base 注入用）。
    struct EnvRestore {
        key: &'static str,
        prev: Option<String>,
    }

    impl Drop for EnvRestore {
        fn drop(&mut self) {
            match &self.prev {
                Some(value) => std::env::set_var(self.key, value),
                None => std::env::remove_var(self.key),
            }
        }
    }

    fn set_env_restore(key: &'static str, value: &str) -> EnvRestore {
        let prev = std::env::var(key).ok();
        std::env::set_var(key, value);
        EnvRestore { key, prev }
    }

    /// 本机 mock FX 上游：读请求头后回固定状态码/体；`delay_ms>0` 延迟响应（测超时）。
    async fn spawn_fx_mock(status: u16, body: &'static str, delay_ms: u64) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body_owned = body.to_string();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = tokio::io::AsyncReadExt::read(&mut stream, &mut buf).await;
            if delay_ms > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            }
            let response = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_owned}",
                body_owned.len()
            );
            use tokio::io::AsyncWriteExt;
            let _ = stream.write_all(response.as_bytes()).await;
        });
        format!("http://{addr}")
    }

    /// 第六轮§1：可记录请求次数、按序返回响应的 FX mock（每源一个实例）。
    /// `steps` 每项 `(status, body, delay_ms)`；请求数超过步数时重复最后一步。
    /// 返回 `(base_url, 请求计数)`；每次连接到达并被处理时计数 +1（每连接独立 task，避免慢响应阻塞 accept）。
    async fn spawn_fx_mock_seq(
        steps: Vec<(u16, &'static str, u64)>,
    ) -> (
        String,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = std::sync::Arc::new(AtomicUsize::new(0));
        let count_for_accept = count.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let n = count_for_accept.fetch_add(1, Ordering::SeqCst);
                let step = steps
                    .get(n)
                    .or_else(|| steps.last())
                    .cloned()
                    .expect("fx mock steps 非空");
                tokio::spawn(async move {
                    let (status, body, delay_ms) = step;
                    let mut buf = [0u8; 2048];
                    let _ = tokio::io::AsyncReadExt::read(&mut stream, &mut buf).await;
                    if delay_ms > 0 {
                        tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                    }
                    let response = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    use tokio::io::AsyncWriteExt;
                    let _ = stream.write_all(response.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}"), count)
    }

    /// 第五轮任务⑥（server 路由级）：local-profile 缺失 / 正常写 / 损坏 409 不覆盖 / force / 非法 400。
    #[tokio::test]
    async fn local_profile_routes_read_write_missing_corrupt_force() {
        let _guard = test_guard();
        let home = temp_home("local-profile");
        let profile_path = home.dir.join(".buddy-switch").join("profile.local.json");

        let (status, body) = call_api(Method::GET, "/api/config/local-profile", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["exists"], json!(false));
        assert_eq!(body["valid"], json!(true));

        let (status, body) = call_api(
            Method::POST,
            "/api/config/local-profile",
            Some(json!({ "content": "{\"a\":1}" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body={body}");
        assert_eq!(body["exists"], json!(true));
        assert_eq!(body["valid"], json!(true));
        assert_eq!(body["content"], json!("{\"a\":1}"));

        // 损坏文件 + 未 force → 409，且原文不被覆盖。
        std::fs::write(&profile_path, "{broken").unwrap();
        let (status, body) = call_api(
            Method::POST,
            "/api/config/local-profile",
            Some(json!({ "content": "{\"b\":2}" })),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "body={body}");
        assert!(body.to_string().contains("profile_local"), "body={body}");
        assert_eq!(std::fs::read_to_string(&profile_path).unwrap(), "{broken");

        // force=true → 200 覆盖损坏文件。
        let (status, body) = call_api(
            Method::POST,
            "/api/config/local-profile",
            Some(json!({ "content": "{\"b\":2}", "force": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body={body}");
        assert_eq!(body["valid"], json!(true));

        // 非 JSON 对象 → 400。
        let (status, _) = call_api(
            Method::POST,
            "/api/config/local-profile",
            Some(json!({ "content": "[1,2]" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    /// 第五轮 B2 补丁：webui `saveLocalProfile` wrapper 对齐 Tauri 单参 `payload: Value`，
    /// 经 `httpCall` 把 `{ payload: { content, force } }` 整体作为 POST body；服务端必须
    /// 解包 `payload`，否则 core 读不到 `content` 会永远 400 `invalid_json`。
    #[tokio::test]
    async fn local_profile_route_accepts_wrapped_payload_from_webui_httpcall() {
        let _guard = test_guard();
        let home = temp_home("local-profile-wrapped");
        let profile_path = home.dir.join(".buddy-switch").join("profile.local.json");

        // 包裹式 body（模拟 webui httpCall 原样发送 args）→ 200 且文件落盘。
        let (status, body) = call_api(
            Method::POST,
            "/api/config/local-profile",
            Some(json!({ "payload": { "content": "{\"c\":3}", "force": true } })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "包裹式 body 应 200，body={body}");
        assert_eq!(body["exists"], json!(true));
        assert_eq!(body["valid"], json!(true));
        assert_eq!(body["content"], json!("{\"c\":3}"));
        assert_eq!(
            std::fs::read_to_string(&profile_path).unwrap(),
            "{\"c\":3}"
        );

        // 平铺式 `{ content, force }` 仍兼容（仅当存在 payload 键时才解包）。
        let (status, body) = call_api(
            Method::POST,
            "/api/config/local-profile",
            Some(json!({ "content": "{\"d\":4}" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "平铺式 body 应 200，body={body}");
        assert_eq!(body["content"], json!("{\"d\":4}"));
        assert_eq!(
            std::fs::read_to_string(&profile_path).unwrap(),
            "{\"d\":4}"
        );
    }

    /// 第六轮§7（server 路由级）：项目级 profile 缺失读取 / 保存落盘 / 损坏 409 / 未知项目 404 / wrapped body。
    #[tokio::test]
    async fn project_local_profile_route_crud_and_error_status() {
        let _guard = test_guard();
        let home = temp_home("project-profile");
        // 临时项目目录（绝对路径），并写入 config.projects[]。
        let project_dir = std::env::temp_dir().join(format!(
            "server-proj-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&project_dir).unwrap();
        let project_id = "proj-1";
        buddy_switch_core::modules::v4_policies::save_v4_policies(&json!({
            "config": {"activeProject": project_id, "projects": [
                {"id": project_id, "name": "P1", "path": project_dir.to_string_lossy().to_string()}
            ]}
        }))
        .unwrap();
        let profile_path = project_dir.join(".buddy").join("profile.local.json");

        // 缺失读取 → 200 exists:false。
        let (status, body) = call_api(
            Method::GET,
            "/api/config/projects/local-profile?projectId=proj-1",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body={body}");
        assert_eq!(body["exists"], json!(false));
        assert_eq!(body["valid"], json!(true));
        assert_eq!(body["projectId"], json!("proj-1"));

        // 未知项目 → 404。
        let (status, body) = call_api(
            Method::GET,
            "/api/config/projects/local-profile?projectId=unknown",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "body={body}");
        assert!(body.to_string().contains("project_not_found"), "body={body}");

        // 缺少 projectId → 404。
        let (status, _) = call_api(Method::GET, "/api/config/projects/local-profile", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // 保存 → 200 且文件落盘。
        let (status, body) = call_api(
            Method::POST,
            "/api/config/projects/local-profile",
            Some(json!({"projectId": project_id, "content": "{\"a\":1}"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body={body}");
        assert_eq!(body["exists"], json!(true));
        assert_eq!(body["content"], json!("{\"a\":1}"));
        assert_eq!(std::fs::read_to_string(&profile_path).unwrap(), "{\"a\":1}");

        // 损坏且未 force → 409，文件不覆盖。
        std::fs::write(&profile_path, "{broken").unwrap();
        let (status, body) = call_api(
            Method::POST,
            "/api/config/projects/local-profile",
            Some(json!({"projectId": project_id, "content": "{\"b\":2}"})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "body={body}");
        assert!(body.to_string().contains("corrupt_existing"), "body={body}");
        assert_eq!(std::fs::read_to_string(&profile_path).unwrap(), "{broken");

        // wrapped body（webui httpCall）+ force → 200 覆盖。
        let (status, body) = call_api(
            Method::POST,
            "/api/config/projects/local-profile",
            Some(json!({"payload": {"projectId": project_id, "content": "{\"c\":3}", "force": true}})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body={body}");
        assert_eq!(body["content"], json!("{\"c\":3}"));
        assert_eq!(std::fs::read_to_string(&profile_path).unwrap(), "{\"c\":3}");

        // 非法 JSON 对象 → 400。
        let (status, _) = call_api(
            Method::POST,
            "/api/config/projects/local-profile",
            Some(json!({"projectId": project_id, "content": "[1,2]"})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let _ = std::fs::remove_dir_all(&project_dir);
        let _ = home;
    }

    /// 第六轮§1（server 路由级）：env 注入主/备源 → 成功写四字段；主源 500/坏 JSON 且备源也失败 → 502 旧值全保留。
    #[tokio::test]
    async fn fx_refresh_route_env_success_and_failure_preserve() {
        let _guard = test_guard();
        let _home = temp_home("fx-route");
        let seed_old = || {
            buddy_switch_core::modules::v4_policies::save_v4_policies(&json!({
                "finance": {
                    "baseCurrency": "USD",
                    "fxRates": {"EUR": 0.9},
                    "fetchedAt": "2020-01-01T00:00:00Z",
                    "fxFetchedAt": "2020-01-01T00:00:00Z",
                    "fxSource": "old.source"
                }
            }))
            .unwrap();
        };
        let ok_er = r#"{"result":"success","rates":{"EUR":0.92,"JPY":150.0}}"#;

        // 成功：主源 env mock 200（备源也指向本地 500 兜底，确保不触网）→ 200 + 四字段。
        seed_old();
        let primary = spawn_fx_mock(200, ok_er, 0).await;
        let backup = spawn_fx_mock(500, "{}", 0).await;
        let _e1 = set_env_restore("BUDDY_SWITCH_FX_API_BASE", &primary);
        let _e2 = set_env_restore("BUDDY_SWITCH_FX_BACKUP_BASE", &backup);
        let (status, body) = call_api(Method::POST, "/api/v4/finance/fx-rates/refresh", None).await;
        assert_eq!(status, StatusCode::OK, "body={body}");
        assert_eq!(body["ok"], json!(true));
        let fin = &body["policies"]["finance"];
        let eur = fin["fxRates"]["EUR"].as_f64().unwrap();
        assert!((eur - 1.086957).abs() < 1e-5, "EUR 应反转 1/0.92≈1.086957，实际 {eur}");
        assert_eq!(fin["fxSource"], json!("open.er-api.com"));
        for key in ["fetchedAt", "fxFetchedAt"] {
            let ts = fin[key].as_str().unwrap();
            assert_eq!(ts.len(), 20, "{key} 应为秒精度 RFC3339: {ts}");
            assert!(ts.ends_with('Z'), "{key} 应为 UTC Z: {ts}");
        }
        drop(_e1);
        drop(_e2);

        // 主源 500（重试耗尽）+ 备源 500 → 502，旧四字段全保留。
        seed_old();
        let p500 = spawn_fx_mock(500, "{}", 0).await;
        let b500 = spawn_fx_mock(500, "{}", 0).await;
        let _e1 = set_env_restore("BUDDY_SWITCH_FX_API_BASE", &p500);
        let _e2 = set_env_restore("BUDDY_SWITCH_FX_BACKUP_BASE", &b500);
        let (status, body) = call_api(Method::POST, "/api/v4/finance/fx-rates/refresh", None).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "body={body}");
        assert!(body.to_string().contains("全部汇率源均失败"), "body={body}");
        let reread = buddy_switch_core::modules::v4_policies::load_v4_policies();
        assert_eq!(reread["finance"]["fxRates"]["EUR"], json!(0.9));
        assert_eq!(reread["finance"]["fetchedAt"], json!("2020-01-01T00:00:00Z"));
        assert_eq!(reread["finance"]["fxFetchedAt"], json!("2020-01-01T00:00:00Z"));
        assert_eq!(reread["finance"]["fxSource"], json!("old.source"));
        drop(_e1);
        drop(_e2);

        // 主源坏 JSON（不重试）+ 备源 500 → 502，旧 fetchedAt/fxSource 保留。
        seed_old();
        let pbad = spawn_fx_mock(200, "not-json", 0).await;
        let b500 = spawn_fx_mock(500, "{}", 0).await;
        let _e1 = set_env_restore("BUDDY_SWITCH_FX_API_BASE", &pbad);
        let _e2 = set_env_restore("BUDDY_SWITCH_FX_BACKUP_BASE", &b500);
        let (status, _) = call_api(Method::POST, "/api/v4/finance/fx-rates/refresh", None).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        let reread = buddy_switch_core::modules::v4_policies::load_v4_policies();
        assert_eq!(reread["finance"]["fetchedAt"], json!("2020-01-01T00:00:00Z"));
        assert_eq!(reread["finance"]["fxSource"], json!("old.source"));
        drop(_e1);
        drop(_e2);
    }

    /// 第六轮§1（server 核心）：多源回退 + 每源 3 次尝试 + 重试分类 + 来源字段写出，5 场景。
    #[tokio::test]
    async fn fx_refresh_multi_source_retry_fallback_contract() {
        let _guard = test_guard();
        let _home = temp_home("fx-multi");
        use std::sync::atomic::Ordering;
        let er_ok = r#"{"result":"success","rates":{"EUR":0.92}}"#;
        let frank_ok = r#"{"base":"CNY","date":"2026-12-21","rates":{"EUR":0.92}}"#;
        let seed = |base: &str, old_source: &str| {
            buddy_switch_core::modules::v4_policies::save_v4_policies(&json!({
                "finance": {
                    "baseCurrency": base,
                    "fxRates": {"EUR": 0.9},
                    "fetchedAt": "2020-01-01T00:00:00Z",
                    "fxFetchedAt": "2020-01-01T00:00:00Z",
                    "fxSource": old_source
                }
            }))
            .unwrap();
        };
        let src = |id: &str, url: &str| (id.to_string(), url.to_string());
        let fast = std::time::Duration::from_millis(300);
        let no_backoff = std::time::Duration::from_millis(0);

        // 场景1：主源 503×2 后 200 → 重试成功，fxSource=主源，主源请求数 3，备源 0。
        seed("USD", "old.source");
        let (p1, c1) = spawn_fx_mock_seq(vec![(503, "{}", 0), (503, "{}", 0), (200, er_ok, 0)]).await;
        let (b1, cb1) = spawn_fx_mock_seq(vec![(200, frank_ok, 0)]).await;
        let sources = vec![src("open.er-api.com", &p1), src("api.frankfurter.app", &b1)];
        let ok = refresh_fx_rates_at(&sources, fast, no_backoff)
            .await
            .expect("主源重试后应成功");
        assert_eq!(ok["policies"]["finance"]["fxSource"], json!("open.er-api.com"));
        assert_eq!(c1.load(Ordering::SeqCst), 3, "主源应请求 3 次（首 + 2 重试）");
        assert_eq!(cb1.load(Ordering::SeqCst), 0, "主源成功不应触达备源");
        let eur = ok["policies"]["finance"]["fxRates"]["EUR"].as_f64().unwrap();
        assert!((eur - 1.086957).abs() < 1e-5);
        let f1 = ok["policies"]["finance"]["fetchedAt"].as_str().unwrap();
        let f2 = ok["policies"]["finance"]["fxFetchedAt"].as_str().unwrap();
        assert_eq!(f1, f2);
        assert_eq!(f1.len(), 20);
        assert!(f1.ends_with('Z'));

        // 场景2：主源 500 耗尽（3 次）→ 备源 frankfurter 无 result 形状 200 反转成功，fxSource=备源。
        seed("CNY", "old.source");
        let (p2, c2) = spawn_fx_mock_seq(vec![(500, "{}", 0)]).await;
        let (b2, cb2) = spawn_fx_mock_seq(vec![(200, frank_ok, 0)]).await;
        let sources = vec![src("open.er-api.com", &p2), src("api.frankfurter.app", &b2)];
        let ok = refresh_fx_rates_at(&sources, fast, no_backoff)
            .await
            .expect("备源应成功");
        assert_eq!(ok["policies"]["finance"]["fxSource"], json!("api.frankfurter.app"));
        assert_eq!(c2.load(Ordering::SeqCst), 3);
        assert_eq!(cb2.load(Ordering::SeqCst), 1);
        let eur = ok["policies"]["finance"]["fxRates"]["EUR"].as_f64().unwrap();
        assert!((eur - 1.086957).abs() < 1e-5);

        // 场景3：主源 429（重试 3 次）+ 备源超时 → Err，旧四字段全保留。
        seed("CNY", "old.source");
        let (p3, c3) = spawn_fx_mock_seq(vec![(429, "{}", 0)]).await;
        let (b3, cb3) = spawn_fx_mock_seq(vec![(200, frank_ok, 1000)]).await;
        let sources = vec![src("open.er-api.com", &p3), src("api.frankfurter.app", &b3)];
        let err = refresh_fx_rates_at(&sources, std::time::Duration::from_millis(150), no_backoff).await;
        assert!(err.is_err(), "主 429 + 备超时应全失败");
        let (msg, status) = err.unwrap_err();
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert!(msg.contains("全部汇率源均失败"), "msg={msg}");
        assert!(msg.contains("open.er-api.com") && msg.contains("api.frankfurter.app"), "msg={msg}");
        assert_eq!(c3.load(Ordering::SeqCst), 3);
        assert_eq!(cb3.load(Ordering::SeqCst), 3, "备源超时也应尝试 3 次");
        let reread = buddy_switch_core::modules::v4_policies::load_v4_policies();
        assert_eq!(reread["finance"]["fxRates"]["EUR"], json!(0.9));
        assert_eq!(reread["finance"]["fetchedAt"], json!("2020-01-01T00:00:00Z"));
        assert_eq!(reread["finance"]["fxFetchedAt"], json!("2020-01-01T00:00:00Z"));
        assert_eq!(reread["finance"]["fxSource"], json!("old.source"));

        // 场景4：主源坏 JSON（解析失败不重试，请求 1 次）→ 备源成功。
        seed("CNY", "old.source");
        let (p4, c4) = spawn_fx_mock_seq(vec![(200, "not-json", 0)]).await;
        let (b4, cb4) = spawn_fx_mock_seq(vec![(200, frank_ok, 0)]).await;
        let sources = vec![src("open.er-api.com", &p4), src("api.frankfurter.app", &b4)];
        let ok = refresh_fx_rates_at(&sources, fast, no_backoff)
            .await
            .expect("坏 JSON 主源应跳过、备源成功");
        assert_eq!(ok["policies"]["finance"]["fxSource"], json!("api.frankfurter.app"));
        assert_eq!(c4.load(Ordering::SeqCst), 1, "JSON 解析失败不应重试");
        assert_eq!(cb4.load(Ordering::SeqCst), 1);

        // 场景5：主源 400（非重试，请求 1 次）→ 备源成功。
        seed("CNY", "old.source");
        let (p5, c5) = spawn_fx_mock_seq(vec![(400, "{}", 0)]).await;
        let (b5, cb5) = spawn_fx_mock_seq(vec![(200, frank_ok, 0)]).await;
        let sources = vec![src("open.er-api.com", &p5), src("api.frankfurter.app", &b5)];
        let ok = refresh_fx_rates_at(&sources, fast, no_backoff)
            .await
            .expect("400 主源应跳过、备源成功");
        assert_eq!(ok["policies"]["finance"]["fxSource"], json!("api.frankfurter.app"));
        assert_eq!(c5.load(Ordering::SeqCst), 1, "400 不应重试");
        assert_eq!(cb5.load(Ordering::SeqCst), 1);
    }

    // =======================================================================
    // v17 后续：POST /api/agent-wiring/cleanup-legacy 路由级测试
    //
    // 走真实 `router()`（api_guard + remote_readonly 层）。只用**无副作用**输入：
    // 未知 target / 非 dsh target 都在 core 触碰文件系统之前被拒绝
    // （spec_by_id / dedicated_kind 校验），不写用户真实 `~/.dsh`。
    // =======================================================================

    const CLEANUP_LEGACY_TEST_HOST: &str = "127.0.0.1:57891";
    const CLEANUP_LEGACY_PATH: &str = "/api/agent-wiring/cleanup-legacy";

    #[tokio::test]
    async fn agent_wiring_cleanup_legacy_route_rejects_unknown_target() {
        let _guard = test_guard();
        isolated_home();

        // ① 路由已注册：POST 不再 404/405；未知 target 由 core 在写文件前拒绝 ⇒ 400。
        let (status, body) = call_router_json(
            Method::POST,
            CLEANUP_LEGACY_PATH,
            Some(CLEANUP_LEGACY_TEST_HOST),
            &[],
            Some(json!({
                "target": "no-such-target",
                "routes": false,
                "refs": false,
                "env": false
            })),
        )
        .await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "未知 target 应 400: {body}");
        assert_eq!(body["ok"], json!(false));
        let error = body["error"].as_str().unwrap_or("");
        assert!(
            error.contains("未知的接入目标"),
            "应透传 core 未知目标错误语义: {body}"
        );
    }

    #[tokio::test]
    async fn agent_wiring_cleanup_legacy_rejects_non_dsh_target() {
        let _guard = test_guard();
        isolated_home();

        // ② 非 dsh 目标（codex）：core 在任何文件写入前返回 agent.wiring.unsupported。
        let (status, body) = call_router_json(
            Method::POST,
            CLEANUP_LEGACY_PATH,
            Some(CLEANUP_LEGACY_TEST_HOST),
            &[],
            Some(json!({
                "target": "codex",
                "routes": false,
                "refs": false,
                "env": false
            })),
        )
        .await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "非 dsh 目标应 400: {body}");
        assert_eq!(body["ok"], json!(false));
        let error = body["error"].as_str().unwrap_or("");
        assert!(
            error.contains("agent.wiring.unsupported"),
            "非 dsh 目标应返回 unsupported 稳定码: {body}"
        );
        assert!(
            error.contains("不支持旧条目清理"),
            "应带 core 中文拒绝语义: {body}"
        );
    }

    #[tokio::test]
    async fn agent_wiring_cleanup_legacy_dsh_success_temp_home() {
        let _guard = test_guard();
        let isolated = isolated_home();

        // 独立 DSH_HOME（进程级 env，test_guard 串行保护），绝不触碰开发者真实 ~/.dsh。
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dsh_home = isolated.join(format!("dsh-cleanup-success-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&dsh_home).expect("create temp DSH_HOME");

        struct EnvRestore(Option<std::ffi::OsString>);
        impl Drop for EnvRestore {
            fn drop(&mut self) {
                match &self.0 {
                    Some(value) => std::env::set_var("DSH_HOME", value),
                    None => std::env::remove_var("DSH_HOME"),
                }
            }
        }
        struct DirCleanup(std::path::PathBuf);
        impl Drop for DirCleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _env_restore = EnvRestore(std::env::var_os("DSH_HOME"));
        std::env::set_var("DSH_HOME", &dsh_home);
        let _dir_cleanup = DirCleanup(dsh_home.clone());

        // 四个 profile 均预置旧 buddy 路由；web 额外带新 buddy-switch 并存节点。
        let old_route = |profile: &str, with_new: bool| {
            let path = dsh_home.join("profiles").join(profile).join("cordis.patch.yml");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut text = String::from(
                "- id: llm-pi-ai\n\
                 \x20\x20config:\n\
                 \x20\x20\x20\x20providers:\n\
                 \x20\x20\x20\x20\x20\x20buddy:\n\
                 \x20\x20\x20\x20\x20\x20\x20\x20displayName: Old Buddy\n\
                 \x20\x20\x20\x20\x20\x20\x20\x20apiKeyEnv: BUDDY_API_KEY\n\
                 \x20\x20\x20\x20\x20\x20\x20\x20baseURL: http://127.0.0.1:57892/v1\n\
                 \x20\x20\x20\x20\x20\x20\x20\x20api: openai-completions\n",
            );
            if with_new {
                text.push_str(
                    "      buddy-switch:\n\
                     \x20\x20\x20\x20\x20\x20\x20\x20displayName: BuddySwitch\n\
                     \x20\x20\x20\x20\x20\x20\x20\x20apiKeyEnv: BUDDY_SWITCH_DSH_KEY\n",
                );
            }
            std::fs::write(&path, text).unwrap();
            path
        };
        let web = old_route("web", true);
        let headless = old_route("headless", false);
        let acp = old_route("acp", false);
        let multica = old_route("multica", false);
        let multica_before = std::fs::read_to_string(&multica).unwrap();

        // .credentials.yaml：records OAuth grants + 旧 refs + 新 refs。
        let cred = dsh_home.join(".credentials.yaml");
        std::fs::write(
            &cred,
            "version: 1\n\
             records:\n\
             \x20\x20deepseek-account-platform/default:\n\
             \x20\x20\x20\x20kind: grant\n\
             \x20\x20\x20\x20payload:\n\
             \x20\x20\x20\x20\x20\x20token: secret-oauth-token\n\
             refs:\n\
             \x20\x20BUDDY_SWITCH_API_KEY: sk-legacy-old-key\n\
             \x20\x20BUDDY_API_KEY: sk-buddy-api-old\n\
             \x20\x20BUDDY_SWITCH_DSH_KEY: sk-new-key\n",
        )
        .unwrap();

        // .env：旧引用 + 新引用 + 无关变量。
        let env_file = dsh_home.join(".env");
        std::fs::write(
            &env_file,
            "BUDDY_SWITCH_API_KEY=old-env-key\n\
             BUDDY_API_KEY=old-buddy-env\n\
             BUDDY_SWITCH_DSH_KEY=sk-new-env\n\
             USER_KEEP=keep-me\n",
        )
        .unwrap();

        // 不传 routes/refs/env → 传输缺省全 true（对齐桌面命令 unwrap_or(true) 与
        // LegacyCleanupScope::all()；注意 core derive Default 机械 false 不是传输缺省）。
        let (status, body) = call_router_json(
            Method::POST,
            CLEANUP_LEGACY_PATH,
            Some(CLEANUP_LEGACY_TEST_HOST),
            &[],
            Some(json!({ "target": "dsh" })),
        )
        .await;

        assert_eq!(status, StatusCode::OK, "dsh 成功路径应 200: {body}");
        assert_eq!(body["cleaned"], json!(true));
        let removed_routes: Vec<&str> = body["removed"]["routes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(removed_routes.contains(&"web"), "{removed_routes:?}");
        assert!(removed_routes.contains(&"headless"), "{removed_routes:?}");
        assert!(removed_routes.contains(&"acp"), "{removed_routes:?}");
        assert!(
            !removed_routes.contains(&"multica"),
            "multica 不得被清理: {removed_routes:?}"
        );
        let removed_refs = body["removed"]["refs"].as_array().unwrap();
        assert!(removed_refs.iter().any(|v| v == "BUDDY_SWITCH_API_KEY"));
        assert!(removed_refs.iter().any(|v| v == "BUDDY_API_KEY"));
        let removed_env = body["removed"]["env"].as_array().unwrap();
        assert!(removed_env.iter().any(|v| v == "BUDDY_SWITCH_API_KEY"));
        assert!(removed_env.iter().any(|v| v == "BUDDY_API_KEY"));
        assert_eq!(body["removedCount"], json!(7), "3 routes + 2 refs + 2 env");

        // 落盘断言：白名单三处旧路由消失；web 新托管路由保留。
        let web_after = std::fs::read_to_string(&web).unwrap();
        assert!(web_after.contains("buddy-switch"), "新 buddy-switch 路由必须保留");
        assert!(!web_after.contains("buddy:"), "web 旧 buddy 路由必须移除");
        for path in [&headless, &acp] {
            let text = std::fs::read_to_string(path).unwrap();
            assert!(!text.contains("buddy:"), "白名单 profile 旧路由应清除: {path:?}");
        }
        // multica 字节级不变。
        assert_eq!(std::fs::read_to_string(&multica).unwrap(), multica_before);

        // credentials：records 与新 refs 保留，旧 refs 移除。
        let cred_after = std::fs::read_to_string(&cred).unwrap();
        assert!(cred_after.contains("secret-oauth-token"), "records: OAuth grants 必须保留");
        assert!(cred_after.contains("BUDDY_SWITCH_DSH_KEY: sk-new-key"));
        assert!(!cred_after.contains("BUDDY_SWITCH_API_KEY"));
        assert!(!cred_after.contains("BUDDY_API_KEY"));

        // .env：新引用与无关变量保留，旧引用移除。
        let env_after = std::fs::read_to_string(&env_file).unwrap();
        assert!(env_after.contains("BUDDY_SWITCH_DSH_KEY=sk-new-env"));
        assert!(env_after.contains("USER_KEEP=keep-me"));
        assert!(!env_after.contains("BUDDY_SWITCH_API_KEY"));
        assert!(!env_after.contains("BUDDY_API_KEY"));
    }
