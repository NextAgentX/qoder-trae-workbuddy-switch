//! CC-PRX-33 请求体大小上限对齐：有界读取与 413 信封（纯逻辑层，不含异步 body 抽取）。
//!
//! 上游基准：cc-switch `c4c6674d` `src-tauri/src/proxy/handlers.rs:71`
//! `MAX_REQUEST_BODY_BYTES = 200 * 1024 * 1024`（200 MiB，与路由层
//! `DefaultBodyLimit` 一致）；窄端点（搜索/目录/外部透传层）16 MiB 层对齐本仓
//! gateway `external.rs:445`。本模块只给上限常量、端点归类与超限判定，宿主在读取
//! 请求体时按同一上限截断。

/// 代理请求体默认上限：200 MiB（对齐 cc-switch `MAX_REQUEST_BODY_BYTES`）。
pub const MAX_REQUEST_BODY_BYTES: usize = 200 * 1024 * 1024;

/// 窄端点（搜索、模型目录、外部透传层）上限：16 MiB。
pub const NARROW_ENDPOINT_BODY_BYTES: usize = 16 * 1024 * 1024;

/// 按端点路径归类体上限。
///
/// 窄端点：`/search`、`/codex/models`、`/models`、`/embeddings`、`/count_tokens`；
/// 其余代理对话/原生透传端点走默认 200 MiB。
pub fn body_limit_for(endpoint: &str) -> usize {
    let ep = endpoint.to_ascii_lowercase();
    let narrow = [
        "/search",
        "/codex/models",
        "/models",
        "/embeddings",
        "/count_tokens",
    ];
    if narrow.iter().any(|n| ep.contains(n)) {
        NARROW_ENDPOINT_BODY_BYTES
    } else {
        MAX_REQUEST_BODY_BYTES
    }
}

/// 超限错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BodyLimitError {
    pub limit: usize,
    pub actual: usize,
}

impl std::fmt::Display for BodyLimitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "request body {} bytes exceeds limit {} bytes",
            self.actual, self.limit
        )
    }
}

impl std::error::Error for BodyLimitError {}

/// 判定已读取字节数是否在上限内。
pub fn check_body_size(actual: usize, limit: usize) -> Result<(), BodyLimitError> {
    if actual > limit {
        return Err(BodyLimitError { limit, actual });
    }
    Ok(())
}

/// 413 错误信封（OpenAI 形状，与本仓 `body_limit_envelope` 一致）。
pub fn body_limit_envelope(limit: usize, actual: usize) -> serde_json::Value {
    serde_json::json!({
        "error": {
            "message": format!("request body exceeds the {limit} byte limit (received {actual})"),
            "type": "request_too_large",
            "code": "body_too_large",
            "limit": limit,
            "received": actual,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_limit_is_200mib() {
        assert_eq!(MAX_REQUEST_BODY_BYTES, 200 * 1024 * 1024);
        assert_eq!(body_limit_for("/v1/chat/completions"), MAX_REQUEST_BODY_BYTES);
        assert_eq!(body_limit_for("/v1/magpie/native/openai/chat/completions"), MAX_REQUEST_BODY_BYTES);
    }

    #[test]
    fn narrow_endpoints_use_16mib() {
        for ep in ["/v1/search", "/v1/codex/models", "/v1/models", "/v1/embeddings"] {
            assert_eq!(body_limit_for(ep), NARROW_ENDPOINT_BODY_BYTES, "{ep}");
        }
    }

    #[test]
    fn oversized_body_rejected() {
        assert!(check_body_size(NARROW_ENDPOINT_BODY_BYTES, NARROW_ENDPOINT_BODY_BYTES).is_ok());
        let err = check_body_size(NARROW_ENDPOINT_BODY_BYTES + 1, NARROW_ENDPOINT_BODY_BYTES).unwrap_err();
        assert_eq!(err.limit, NARROW_ENDPOINT_BODY_BYTES);
        assert!(body_limit_envelope(err.limit, err.actual)["error"]["code"] == "body_too_large");
    }
}
