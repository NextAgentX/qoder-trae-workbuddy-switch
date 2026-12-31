//! 上游出站 HTTP 客户端的**重定向安全策略**（WS-4：网关上游重定向限制）。
//!
//! ## 为什么需要它
//!
//! 网关把用户请求（含 `Authorization: Bearer ...`、上游账号凭据以及完整请求体）转发给
//! WorkBuddy / Trae / Qoder 上游。reqwest 默认 `Policy::limited(10)` 会**无条件跟随**
//! 任意 3xx 跳转：若上游（或被劫持的上游响应）返回一个指向**其他主机**的 `Location`，
//! reqwest 会把同一套敏感头与请求体继续发往该主机 —— 这是典型的 **SSRF / 凭据泄露**面。
//! 重定向本身**不是业务需求**：三个上游的正式 API 都不依赖跨主机跳转。
//!
//! 本模块给 WB 主 upstream、Trae、Qoder 三处客户端统一挂上自定义策略：
//! 1. **同主机才跟随**：仅当目标 URL 的 host 与上一跳 URL 的 host 相同才允许继续；
//! 1b. **禁止 HTTPS 降级明文跳转**：`https` 跳 `http` 一律停止（防 `x-api-key` 等 reqwest 默认剥离名单之外的
//!     自定义鉴权头在明文链路上外泄）；`http` → `https` 同主机安全升级允许；
//! 2. **跳数上限 3**：超过 3 次重定向即停止；
//! 3. 命中拒绝时调用 [`reqwest::redirect::Attempt::stop`]：reqwest 语义下 `stop()`
//!    会**停止跟踪并把最后一个 3xx 响应作为 `Ok` 返回**给调用方（不向目标 URL 发请求，
//!    因而敏感头 / 请求体不会被带过去）；`Attempt::error(..)` 才是返回错误，按本任务要求
//!    统一使用 `stop()`（原响应）语义。
//!
//! 注意：本策略只约束**重定向跟随**，不改变超时 / 代理 / 连接池等其他客户端行为。

use reqwest::redirect::Policy;

/// 允许的最大重定向跳数（不含初始请求）。
///
/// `Attempt::previous()` 是已访问 URL 链（含初始请求）；第 N 次重定向检查时其长度为 N，
/// 故 `previous.len() <= 3` 表示最多跟随 3 跳，第 4 次跳转检查被拒。
pub const MAX_UPSTREAM_REDIRECT_HOPS: usize = 3;

/// 跳数闸门：已发生的重定向次数（= `previous.len()`）未超过上限才允许。
fn within_hop_limit(previous_len: usize) -> bool {
    previous_len <= MAX_UPSTREAM_REDIRECT_HOPS
}

/// 主机闸门：待跳转目标的 host 必须与**上一跳** URL（`previous` 末元素）的 host 相同。
///
/// 只比较 host（不含端口；`url::Url::host_str()` 对 http/https 已小写化，另做一次
/// `eq_ignore_ascii_case` 兜底）；任一方没有 host（如 `file://`）一律拒绝。
fn same_host_as_previous(previous: &[reqwest::Url], next: &reqwest::Url) -> bool {
    let Some(previous_url) = previous.last() else {
        return false;
    };
    match (next.host_str(), previous_url.host_str()) {
        (Some(next_host), Some(previous_host)) => next_host.eq_ignore_ascii_case(previous_host),
        _ => false,
    }
}

/// HTTPS 降级闸门：上一跳是 `https` 而目标是任何非 `https` scheme（典型为 `http`）时拒绝。
/// 背景：reqwest 的重定向敏感头剥离名单只含 Authorization/Cookie 等，不含 `x-api-key` / `x-goog-api-key`；
/// 若允许同主机 `https://...` 302 跳 `http://...`，这些头会随明文 HTTP 请求一起发出。
fn is_https_downgrade(previous: &[reqwest::Url], next: &reqwest::Url) -> bool {
    match previous.last() {
        Some(previous_url) => previous_url.scheme() == "https" && next.scheme() != "https",
        None => false,
    }
}

/// 纯谓词：综合「跳数上限」「同主机」「非 HTTPS 明文降级」三道闸门，决定是否允许跟随本次重定向。
///
/// 抽成不依赖 `reqwest::redirect::Attempt`（其字段不公开）的纯函数，便于单测直接覆盖。
pub(crate) fn redirect_allowed(previous: &[reqwest::Url], next: &reqwest::Url) -> bool {
    within_hop_limit(previous.len())
        && same_host_as_previous(previous, next)
        && !is_https_downgrade(previous, next)
}

/// 构造三处上游客户端共用的重定向安全策略。
///
/// 用法：
/// ```ignore
/// reqwest::Client::builder()
///     .redirect(crate::upstream_http::upstream_redirect_policy())
///     .build()
/// ```
/// 注意 reqwest 0.12 的 builder 方法名是 [`reqwest::ClientBuilder::redirect`]
/// （`redirect_policy` 只是内部配置字段名，builder 上并无该方法）。
pub fn upstream_redirect_policy() -> Policy {
    Policy::custom(|attempt| {
        if redirect_allowed(attempt.previous(), attempt.url()) {
            attempt.follow()
        } else {
            // 跨主机或超跳数：停止跟踪。stop() 让 reqwest 把当前 3xx 响应原样返回，
            // 不再向 attempt.url() 发起请求（Authorization/Bearer 头与请求体因此不会外泄）。
            attempt.stop()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    fn url(s: &str) -> reqwest::Url {
        reqwest::Url::parse(s).expect("valid url")
    }

    #[test]
    fn same_host_redirect_is_allowed() {
        let previous = vec![url("https://api.example.com/v1/chat/completions")];
        let next = url("https://api.example.com/v1/models");
        assert!(redirect_allowed(&previous, &next));
    }

    #[test]
    fn cross_host_redirect_is_denied() {
        let previous = vec![url("https://api.example.com/v1/chat/completions")];
        let next = url("https://evil.example.net/steal-bearer");
        assert!(!redirect_allowed(&previous, &next));
    }

    #[test]
    fn host_comparison_is_case_insensitive_and_ignores_port() {
        // 需求只要求 host 相同：同主机不同端口不拦截；大小写不敏感。
        let previous = vec![url("https://API.Example.COM:8443/v1/chat")];
        let next = url("https://api.example.com:9443/v1/models");
        assert!(redirect_allowed(&previous, &next));
    }

    #[test]
    fn https_to_http_downgrade_is_denied_even_on_same_host() {
        let previous = vec![url("https://api.example.com/v1/chat")];
        assert!(!redirect_allowed(&previous, &url("http://api.example.com/v1/chat")));
        assert!(!redirect_allowed(&previous, &url("http://api.example.com:80/v1/chat")));
    }

    #[test]
    fn http_to_https_upgrade_on_same_host_is_allowed() {
        let previous = vec![url("http://api.example.com/v1/chat")];
        assert!(redirect_allowed(&previous, &url("https://api.example.com/v1/chat")));
    }

    #[tokio::test]
    async fn cross_host_redirect_never_delivers_x_api_key() {
        // 真实回环 socket 验证：携带 `x-api-key` 的请求遇到跨主机 302 时，
        // 策略必须在发起第二次 TCP 连接前停止，陷阱目标路径一次都不会被访问。
        let (base, seen) = spawn_redirect_server(vec![
            (
                "/start".to_string(),
                302,
                Some("http://localhost:{port}/elsewhere".to_string()),
            ),
            ("/elsewhere".to_string(), 200, None),
        ]);
        let response = test_client()
            .get(format!("{base}/start"))
            .header("x-api-key", "sk-g71-redteam-secret-x-key")
            .send()
            .await
            .expect("send");
        assert_eq!(response.status(), 302);
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        let paths = seen.lock().unwrap().clone();
        assert_eq!(paths, vec!["/start".to_string()], "携带 x-api-key 的请求绝不能被重定向送到跨主机目标");
    }

    #[test]
    fn hop_limit_allows_three_and_denies_fourth() {
        let chain = |n: usize| -> Vec<reqwest::Url> {
            (0..n)
                .map(|i| url(&format!("https://api.example.com/h{i}")))
                .collect()
        };
        // 第 3 次重定向检查时 previous.len()==3，仍在 3 跳上限内 ⇒ 允许。
        assert!(redirect_allowed(
            &chain(3),
            &url("https://api.example.com/h3")
        ));
        // 第 4 次重定向检查时 previous.len()==4 ⇒ 拒绝。
        assert!(!redirect_allowed(
            &chain(4),
            &url("https://api.example.com/h4")
        ));
    }

    #[test]
    fn empty_previous_or_missing_host_is_denied() {
        let next = url("https://api.example.com/x");
        assert!(!redirect_allowed(&[], &next), "无上一跳 URL 时不得放行");
        let previous = vec![url("file:///etc/passwd")];
        assert!(
            !redirect_allowed(&previous, &next),
            "无 host 的 scheme 不得放行"
        );
    }

    /// 起一个按 `(路径前缀, 状态码, Location)` 应答的本机 HTTP 服务（阻塞线程，
    /// 与 `routes/relay.rs` 既有回环测试同范式，不新增 dev-deps）。
    /// 返回 `(base_url, 服务端实际收到的请求路径列表)`。
    fn spawn_redirect_server(
        routes: Vec<(String, u16, Option<String>)>,
    ) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
        let addr = listener.local_addr().expect("local_addr");
        let port = addr.port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_thread = seen.clone();
        std::thread::spawn(move || {
            // 最多处理 32 条连接后线程自行退出；测试客户端请求数远小于此。
            for _ in 0..32 {
                let Ok((mut socket, _)) = listener.accept() else {
                    break;
                };
                let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                let mut raw = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    match socket.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            raw.extend_from_slice(&chunk[..n]);
                            if raw.windows(4).any(|w| w == b"\r\n\r\n") || raw.len() > 64 * 1024 {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let text = String::from_utf8_lossy(&raw);
                let path = text
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_string();
                seen_thread.lock().unwrap().push(path.clone());

                let matched = routes
                    .iter()
                    .find(|(prefix, _, _)| path.starts_with(prefix));
                let (status, location) = match matched {
                    Some((_, status, location)) => (*status, location.clone()),
                    None => (404, None),
                };
                let reason = match status {
                    200 => "OK",
                    301 => "Moved Permanently",
                    302 => "Found",
                    307 => "Temporary Redirect",
                    308 => "Permanent Redirect",
                    _ => "Not Found",
                };
                let mut response = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Length: 0\r\nConnection: close\r\n"
                );
                if let Some(location) = location {
                    // 允许 Location 里写 `{port}` 占位符（测试在 bind 前不知道临时端口）。
                    let location = location.replace("{port}", &port.to_string());
                    response.push_str(&format!("Location: {location}\r\n"));
                }
                response.push_str("\r\n");
                let _ = socket.write_all(response.as_bytes());
                let _ = socket.flush();
            }
        });
        (format!("http://{addr}"), seen)
    }

    fn test_client() -> reqwest::Client {
        reqwest::Client::builder()
            .redirect(upstream_redirect_policy())
            .build()
            .expect("构建带重定向策略的测试 client")
    }

    #[tokio::test]
    async fn loopback_same_host_redirect_is_followed() {
        let (base, seen) = spawn_redirect_server(vec![
            ("/start".to_string(), 302, Some("/landed".to_string())),
            ("/landed".to_string(), 200, None),
        ]);
        let response = test_client()
            .get(format!("{base}/start"))
            .send()
            .await
            .expect("send");
        assert_eq!(response.status(), 200, "同主机相对跳转应被跟随到 /landed");
        let paths = seen.lock().unwrap().clone();
        assert_eq!(paths, vec!["/start", "/landed"]);
    }

    #[tokio::test]
    async fn loopback_cross_host_redirect_is_stopped() {
        // 服务绑在 127.0.0.1，却把 Location 指到 localhost（同一台机、同一端口，
        // 但 host 字符串不同）⇒ 策略必须在发起第二次连接前停止。
        let (base, seen) = spawn_redirect_server(vec![
            (
                "/start".to_string(),
                302,
                Some("http://localhost:{port}/elsewhere".to_string()),
            ),
            ("/elsewhere".to_string(), 200, None),
        ]);
        let response = test_client()
            .get(format!("{base}/start"))
            .send()
            .await
            .expect("send");
        // stop() 语义：不跟随，把 302 原响应返回。
        assert_eq!(response.status(), 302, "跨主机跳转必须被停止并返回原 302");
        assert!(
            response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(|v| v.contains("localhost"))
                .unwrap_or(false),
            "应保留原始 Location 头"
        );
        let paths = seen.lock().unwrap().clone();
        assert_eq!(paths, vec!["/start"], "绝不能向跨主机目标发起请求");
    }

    #[tokio::test]
    async fn loopback_too_many_redirects_are_stopped_at_three_hops() {
        let routes = vec![
            ("/hop0".to_string(), 302, Some("/hop1".to_string())),
            ("/hop1".to_string(), 302, Some("/hop2".to_string())),
            ("/hop2".to_string(), 302, Some("/hop3".to_string())),
            ("/hop3".to_string(), 302, Some("/hop4".to_string())),
            ("/hop4".to_string(), 200, None),
        ];
        let (base, seen) = spawn_redirect_server(routes);
        let response = test_client()
            .get(format!("{base}/hop0"))
            .send()
            .await
            .expect("send");
        // 已跟随 3 跳（hop0→hop1→hop2→hop3），第 4 个 302（/hop3→/hop4）被 stop。
        assert_eq!(
            response.status(),
            302,
            "超过 3 跳必须停止并返回最后一个 302"
        );
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert_eq!(location, "/hop4");
        let paths = seen.lock().unwrap().clone();
        assert_eq!(
            paths,
            vec!["/hop0", "/hop1", "/hop2", "/hop3"],
            "第 4 跳目标 /hop4 不得被请求"
        );
    }
}
