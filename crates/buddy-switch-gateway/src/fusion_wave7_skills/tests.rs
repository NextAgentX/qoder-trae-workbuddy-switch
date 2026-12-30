//! Wave 7 P4 端面验收：隔离 home 下 oneshot 真实路由，核验准入矩阵、归档字节、
//! 超限清单 / 响应头、Host 注入防护与主路由 merge 不 panic。
//!
//! 所有用例通过 [`crate::test_env::HomeEnvGuard`] 把 `BUDDY_SWITCH_HOME` 指向唯一临时
//! 目录并持锁还原，绝不污染真实 `~/.buddy-switch`。

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::http::Request;
use axum::Router;
use tower::ServiceExt;
use buddy_switch_core::modules::fusion_skills_pull::{
    parse_archive, SkillInput, SKILLS_ARCHIVE_PATH, SKILLS_LIST_FILE, SKILLS_PULL_PATH,
};
use buddy_switch_core::modules::region::Region;

use crate::apikey::{KeyPolicy, QuotaMode, QuotaPeriod, QuotaUnit, ScopeMode};
use crate::state::{GatewayConfig, GatewayState};
use crate::test_env::HomeEnvGuard;

use super::{skills_router_with, MockSkillsSource};

const THERE: &str = "192.0.2.7:4000";
const HERE: &str = "127.0.0.1:3425";
const HOST: &str = "nas.local:3425";
const VALID_KEY: &str = "sk-wb-p4-valid-key-0001";

fn remote_peer() -> SocketAddr {
    THERE.parse().unwrap()
}

fn local_peer() -> SocketAddr {
    HERE.parse().unwrap()
}

fn iso_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "wbs-wave7-p4-{}-{}",
        tag,
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct Harness {
    _guard: HomeEnvGuard,
    state: GatewayState,
    router: Router,
}

fn setup(shared: bool, skills: Vec<SkillInput>, max: Option<u64>) -> Harness {
    let guard = HomeEnvGuard::set(iso_home("setup"));
    let state = GatewayState::new(GatewayConfig::default());
    let source = Arc::new(MockSkillsSource {
        shared,
        skills,
        max_total_bytes: max,
        read_error: None,
    });
    let router = skills_router_with(state.clone(), source);
    Harness {
        _guard: guard,
        state,
        router,
    }
}

fn seed_valid_key(h: &mut Harness) {
    h.state
        .keys
        .create_with_key("p4".into(), Region::Cn, Some(VALID_KEY.to_string()))
        .unwrap();
}

fn seed_held_key(h: &mut Harness) {
    let (rec, _) = h
        .state
        .keys
        .create_with_key("p4-held".into(), Region::Cn, Some(VALID_KEY.to_string()))
        .unwrap();
    let policy = KeyPolicy {
        quota_mode: QuotaMode::Limited,
        quota_limit: 1,
        quota_unit: QuotaUnit::Token,
        quota_period: QuotaPeriod::None,
        scope_mode: ScopeMode::All,
        scope_accounts: Vec::new(),
        scope_groups: Vec::new(),
        budget_usd_daily: None,
        budget_usd_monthly: None,
        concurrency: None,
        budget_windows: Vec::new(),
    };
    h.state.keys.update_policy(&rec.id, policy).unwrap();
}

fn bearer<'a>(key: &'a str) -> [(&'a str, &'a str); 1] {
    [("Authorization", key)]
}

async fn call(
    router: &Router,
    method: Method,
    uri: &str,
    headers: &[(&str, &str)],
    peer: Option<SocketAddr>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(axum::http::header::HOST, HOST);
    for (k, v) in headers {
        builder = builder.header(*k, *v);
    }
    let mut req = builder.body(Body::empty()).unwrap();
    if let Some(p) = peer {
        req.extensions_mut().insert(ConnectInfo(p));
    }
    let resp = router.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let hdrs = resp.headers().clone();
    let body = to_bytes(resp.into_body(), 32 * 1024 * 1024)
        .await
        .unwrap()
        .to_vec();
    (status, hdrs, body)
}

fn sample_skills() -> Vec<SkillInput> {
    let mut a: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    a.insert(
        "SKILL.md".into(),
        b"---\nname: deploy\n---\nRun scripts/ship.sh.\n".to_vec(),
    );
    a.insert("scripts/ship.sh".into(), b"#!/bin/sh\necho shipped\n".to_vec());
    let mut b: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    b.insert("SKILL.md".into(), b"Notes.\n".to_vec());
    vec![
        SkillInput {
            name: "deploy".into(),
            files: a,
            exec: vec!["scripts/ship.sh".into()],
            missing: false,
        },
        SkillInput {
            name: "release-notes".into(),
            files: b,
            exec: vec![],
            missing: false,
        },
    ]
}

fn body_text(body: &[u8]) -> String {
    String::from_utf8_lossy(body).into_owned()
}

// ---------------------------------------------------------------------------
// 准入矩阵：无 Key / 错 Key
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_no_key_remote_401() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let (status, _, body) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &[], Some(remote_peer())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body_text(&body).contains("no API key was sent"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_wrong_key_401() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let headers = bearer("Bearer sk-wb-wrong-key-9999");
    let (status, _, body) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body_text(&body).contains("not an enabled"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_no_key_remote_401() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let (status, _, body) = call(&h.router, Method::GET, SKILLS_PULL_PATH, &[], Some(remote_peer())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body_text(&body).contains("no API key was sent"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_wrong_key_401() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let headers = bearer("Bearer sk-wb-wrong-key-9999");
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_PULL_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

// ---------------------------------------------------------------------------
// 准入矩阵：本机回环 / 网页来源 / 路由器头
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_refused_local_loopback_with_key() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let headers = bearer("Bearer sk-wb-p4-valid-key-0001");
    let (status, _, body) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(local_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body_text(&body).contains("this computer's agents"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_refused_local_loopback_with_key() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let headers = bearer("Bearer sk-wb-p4-valid-key-0001");
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_PULL_PATH, &headers, Some(local_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_refused_origin_null() {
    let h = setup(true, sample_skills(), None);
    let headers = [("Origin", "null"), ("Sec-Fetch-Site", "cross-site")];
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_refused_origin_foreign() {
    let h = setup(true, sample_skills(), None);
    let headers = [("Origin", "https://evil.example"), ("Sec-Fetch-Site", "cross-site")];
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_refused_origin_chrome_ext() {
    let h = setup(true, sample_skills(), None);
    let headers = [("Origin", "chrome-extension://abcdefghijklmnop"), ("Sec-Fetch-Site", "cross-site")];
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_refused_origin_file() {
    let h = setup(true, sample_skills(), None);
    let headers = [("Origin", "file://"), ("Sec-Fetch-Site", "cross-site")];
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_refused_origin_with_key() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let mut headers = vec![("Origin", "http://192.0.2.7:3430"), ("Sec-Fetch-Site", "same-origin")];
    headers.push(("Authorization", "Bearer sk-wb-p4-valid-key-0001"));
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_refused_sec_fetch_site() {
    let h = setup(true, sample_skills(), None);
    let headers = [("Sec-Fetch-Site", "same-origin")];
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_refused_mozilla_ua() {
    let h = setup(true, sample_skills(), None);
    let headers = [("User-Agent", "Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 Safari/605.1.15")];
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_refused_router_header() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let headers = [("X-Magpie-Router", "1"), ("Authorization", "Bearer sk-wb-p4-valid-key-0001")];
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_refused_router_header() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let headers = [("X-Magpie-Router", "1"), ("Authorization", "Bearer sk-wb-p4-valid-key-0001")];
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_PULL_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_refused_browser_origin_with_key() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let headers = [
        ("User-Agent", "Mozilla/5.0"),
        ("Authorization", "Bearer sk-wb-p4-valid-key-0001"),
    ];
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

// ---------------------------------------------------------------------------
// 准入矩阵：受限 Key / 共享开关 / 吊销 Key
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_held_key_403() {
    let mut h = setup(true, sample_skills(), None);
    seed_held_key(&mut h);
    let headers = bearer("Bearer sk-wb-p4-valid-key-0001");
    let (status, _, body) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body_text(&body).contains("is held to"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_held_key_403() {
    let mut h = setup(true, sample_skills(), None);
    seed_held_key(&mut h);
    let headers = bearer("Bearer sk-wb-p4-valid-key-0001");
    let (status, _, body) = call(&h.router, Method::GET, SKILLS_PULL_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body_text(&body).contains("is held to"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_share_off_remote_refused() {
    let mut h = setup(false, sample_skills(), None);
    seed_valid_key(&mut h);
    let headers = bearer("Bearer sk-wb-p4-valid-key-0001");
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_x_api_key_accepted_200() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let headers = [("x-api-key", "sk-wb-p4-valid-key-0001")];
    let (status, hdrs, body) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hdrs.get("content-type").unwrap(), "application/gzip");
    assert!(!body.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_revoked_key_401() {
    let h = setup(true, sample_skills(), None);
    let (rec, _) = h
        .state
        .keys
        .create_with_key("p4-rev".into(), Region::Cn, Some(VALID_KEY.to_string()))
        .unwrap();
    h.state.keys.revoke(&rec.id).unwrap();
    let headers = bearer("Bearer sk-wb-p4-valid-key-0001");
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

// ---------------------------------------------------------------------------
// 归档 / 脚本 happy path
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_ok_parses_roundtrip_and_bytes_match() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let headers = bearer("Bearer sk-wb-p4-valid-key-0001");
    let (status, hdrs, body) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hdrs.get("content-type").unwrap(), "application/gzip");
    assert_eq!(hdrs.get("cache-control").unwrap(), "no-store");

    let entries = parse_archive(&body).unwrap();
    let md = entries.iter().find(|e| e.name == "deploy/SKILL.md").unwrap();
    assert_eq!(md.data, b"---\nname: deploy\n---\nRun scripts/ship.sh.\n");
    let ship = entries.iter().find(|e| e.name == "deploy/scripts/ship.sh").unwrap();
    assert_eq!(ship.data, b"#!/bin/sh\necho shipped\n");
    let list = entries.iter().find(|e| e.name == SKILLS_LIST_FILE).unwrap();
    assert_eq!(list.data, b"deploy\nrelease-notes\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_ok_contains_base() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let headers = bearer("Bearer sk-wb-p4-valid-key-0001");
    let (status, hdrs, body) = call(&h.router, Method::GET, SKILLS_PULL_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hdrs.get("content-type").unwrap(), "text/x-shellscript; charset=utf-8");
    let text = body_text(&body);
    assert!(text.contains("base='http://nas.local:3425'"));
    assert!(!text.contains("@BASE@"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_oversize_left_header_and_list() {
    let mut h = setup(true, sample_skills(), Some(40));
    seed_valid_key(&mut h);
    let headers = bearer("Bearer sk-wb-p4-valid-key-0001");
    let (status, hdrs, body) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::OK);
    // deploy 超限进清单、不进归档；release-notes 进归档。
    assert_eq!(hdrs.get("x-magpie-skills-left").unwrap(), "deploy");
    let entries = parse_archive(&body).unwrap();
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert!(!names.iter().any(|n| n.starts_with("deploy/")));
    assert!(names.iter().any(|n| *n == "release-notes/SKILL.md"));
    let list = entries.iter().find(|e| e.name == SKILLS_LIST_FILE).unwrap();
    let list_text = body_text(&list.data);
    assert!(list_text.contains("deploy\n"));
    assert!(list_text.contains("release-notes\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_missing_skill_503() {
    let mut skills = sample_skills();
    skills[0].missing = true;
    let mut h = setup(true, skills, None);
    seed_valid_key(&mut h);
    let headers = bearer("Bearer sk-wb-p4-valid-key-0001");
    let (status, _, body) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(body_text(&body).contains("couldn't read the skill"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn library_read_error_503() {
    let mut source = MockSkillsSource::new(true, sample_skills());
    source.read_error = Some("library.json: unexpected end of JSON input".into());
    let guard = HomeEnvGuard::set(iso_home("read-error"));
    let state = GatewayState::new(GatewayConfig::default());
    state
        .keys
        .create_with_key("p4".into(), Region::Cn, Some(VALID_KEY.to_string()))
        .unwrap();
    let router = skills_router_with(state.clone(), Arc::new(source));
    let headers = bearer("Bearer sk-wb-p4-valid-key-0001");
    let (status, _, body) = call(&router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(body_text(&body).contains("couldn't read its Library"));
    drop(guard);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_deterministic_same_bytes() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let headers = bearer("Bearer sk-wb-p4-valid-key-0001");
    let (_, _, first) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    let (_, _, second) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(first, second);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_unsafe_paths_filtered() {
    let mut evil: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    evil.insert("../escape.sh".into(), b"x".to_vec());
    evil.insert("/etc/passwd".into(), b"x".to_vec());
    evil.insert("a/../../b".into(), b"x".to_vec());
    evil.insert(".magpie-pulled".into(), b"from=http://elsewhere\n".to_vec());
    evil.insert("ok.md".into(), b"fine\n".to_vec());
    let skills = vec![SkillInput {
        name: "evil".into(),
        files: evil,
        exec: vec![],
        missing: false,
    }];
    let mut h = setup(true, skills, None);
    seed_valid_key(&mut h);
    let headers = bearer("Bearer sk-wb-p4-valid-key-0001");
    let (status, _, body) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::OK);
    let entries = parse_archive(&body).unwrap();
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert!(names.iter().any(|n| *n == "evil/ok.md"));
    for n in &names {
        assert!(!n.contains(".."));
        assert!(!n.contains('\\'));
        assert!(!n.ends_with(".magpie-pulled"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_base_strips_trailing_slash() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let mut request = Request::builder()
        .method(Method::GET)
        .uri(SKILLS_PULL_PATH)
        .header(axum::http::header::HOST, "nas.local:3425/")
        .header("Authorization", "Bearer sk-wb-p4-valid-key-0001")
        .body(Body::empty())
        .unwrap();
    request.extensions_mut().insert(ConnectInfo(remote_peer()));
    let resp = h.router.clone().oneshot(request).await.unwrap();
    let status = resp.status();
    let body = to_bytes(resp.into_body(), 32 * 1024 * 1024).await.unwrap().to_vec();
    assert_eq!(status, StatusCode::OK);
    assert!(body_text(&body).contains("base='http://nas.local:3425'"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_empty_library_200_with_list_only() {
    let mut h = setup(true, vec![], None);
    seed_valid_key(&mut h);
    let headers = bearer("Bearer sk-wb-p4-valid-key-0001");
    let (status, _, body) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(remote_peer())).await;
    assert_eq!(status, StatusCode::OK);
    let entries = parse_archive(&body).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, SKILLS_LIST_FILE);
    assert!(entries[0].data.is_empty());
}

// ---------------------------------------------------------------------------
// Host 注入防护
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_bad_host_injection_400_no_reflect() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    let mut request = Request::builder()
        .method(Method::GET)
        .uri(SKILLS_PULL_PATH)
        .header(axum::http::header::HOST, "nas.local:3425'$(id)")
        .header("Authorization", "Bearer sk-wb-p4-valid-key-0001")
        .body(Body::empty())
        .unwrap();
    request.extensions_mut().insert(ConnectInfo(remote_peer()));
    let resp = h.router.clone().oneshot(request).await.unwrap();
    let status = resp.status();
    let body = to_bytes(resp.into_body(), 32 * 1024 * 1024).await.unwrap().to_vec();
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // 固定错误文案：非法 Host 不回显，响应体任何位置都不含注入字符。
    let text = body_text(&body);
    assert!(!text.contains("$(id)"));
    assert!(!text.contains("text/x-shellscript"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_bad_host_backtick_semicolon_400() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    for host in ["nas.local:3425`whoami`", "nas.local:3425;id"] {
        let mut request = Request::builder()
            .method(Method::GET)
            .uri(SKILLS_PULL_PATH)
            .header(axum::http::header::HOST, host)
            .header("Authorization", "Bearer sk-wb-p4-valid-key-0001")
            .body(Body::empty())
            .unwrap();
        request.extensions_mut().insert(ConnectInfo(remote_peer()));
        let resp = h.router.clone().oneshot(request).await.unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "host={host}");
    }
}

// ---------------------------------------------------------------------------
// 主路由 merge 自检：两路径存在且不 404
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn main_router_both_paths_non_404() {
    let _guard = HomeEnvGuard::set(iso_home("main-router"));
    let state = GatewayState::new(GatewayConfig::default());
    let app = crate::router(state);
    for path in [SKILLS_ARCHIVE_PATH, SKILLS_PULL_PATH] {
        let (status, _, _) = call(&app, Method::GET, path, &[], Some(remote_peer())).await;
        assert_ne!(status, StatusCode::NOT_FOUND, "{path} 不应 404（merge 未挂上）");
        assert!(
            status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN,
            "{path} 准入拒绝状态异常: {status}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn proxied_loopback_treated_as_remote() {
    let mut h = setup(true, sample_skills(), None);
    seed_valid_key(&mut h);
    // 回环对端但带转发头：本机放行不适用；无 Key → 401（对齐上游 proxied）。
    let headers = [("X-Forwarded-For", "203.0.113.9")];
    let (status, _, _) = call(&h.router, Method::GET, SKILLS_ARCHIVE_PATH, &headers, Some(local_peer())).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
