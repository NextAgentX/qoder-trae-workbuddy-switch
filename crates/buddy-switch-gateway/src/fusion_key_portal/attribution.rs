//! COMP-19 子项 2/2：Key/UA 前缀隐式归因（`magpie-<app-id>`）与客户端/WSL 双生去重。
//!
//! 上游固定 SHA `1161d7fa4dfa3d31a90e4dc7499d3f1f9aef5618` 语义依据：
//! - `internal/gateway/gateway.go:60-65`：`Token = "magpie"`，`TokenFor(agent) = Token + "-" + agent`
//!   → 即 `magpie-<agent-id>` 形式的接入 key；
//! - `internal/gateway/gateway.go:74-88` `keyNamed(r)`：`strings.CutPrefix(callerKey(r), Token+"-")`，
//!   并要求 `id != ""` 且非 `claude#<folder>` 配置目录标识（`claude#launch` 也不当归因名）；
//! - `internal/gateway/gateway.go:89-106` `agentOf`：`keyNamed` 命中则返回 `usage.AgentOf(id)`，
//!   否则回退到 User-Agent 首段（`usage.AgentOf` 以 `/` 与空格分割取产品名）；非持久建 Key；
//! - `internal/agent/agents.go:406-412` `ClientsIn`：过滤条件为 `a.WSL == "" && !a.Nested` ——
//!   只统计本机（WSL 空）且非嵌套 profile（非 Hermes Nested）的客户端适配器；
//! - 内部归因头：上游 `internal/gateway/remote_magpie.go:35` 的 `AgentHeader = "X-Magpie-Agent"`。
//!   该头在网关内部传递规范 agent id，不污染请求体原始 `model` 字段名。
//!
//! 默认关闭（`enabled = false` 时所有函数不产出隐式归因，保证存量归因零变化）。

use axum::http::{HeaderMap, HeaderValue};

/// 上游 `Token` 常量与 `TokenFor` 前缀（`gateway.go:60`）。
pub const MAGPIE_KEY_PREFIX: &str = "magpie-";
/// 上游 `AgentHeader`（`internal/gateway/remote_magpie.go:35`）。
pub const UPSTREAM_AGENT_HEADER: &str = "X-Magpie-Agent";
/// 归因标签最大长度（截断保护）。
pub const MAX_ATTRIBUTION_TAG_LEN: usize = 64;
/// `model_attribution_tag` 生成的内部网关归因头名（与上游 `AgentHeader` 一致）。
pub const ATTRIBUTION_HEADER_NAME: &str = UPSTREAM_AGENT_HEADER;

/// `model_attribution_tag(client_id, enabled)`：
/// - `enabled == false` 返回 `None`（默认关闭）；
/// - 开启时生成上游 `magpie-<id>` 格式归因标签：只保留 `[a-zA-Z0-9_-]` 字符（其余非法字符丢弃或替换——
///   此处直接丢弃非白名单字符以防分隔符/头注入），截断到 `MAX_ATTRIBUTION_TAG_LEN`；清洗后为空返回 `None`。
pub fn model_attribution_tag(client_id: &str, enabled: bool) -> Option<String> {
    if !enabled {
        return None;
    }
    let raw = client_id
        .trim()
        .strip_prefix(MAGPIE_KEY_PREFIX)
        .unwrap_or(client_id.trim());
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(MAX_ATTRIBUTION_TAG_LEN)
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    Some(format!("{MAGPIE_KEY_PREFIX}{cleaned}"))
}

/// 从请求头中提取调用方提交的网关凭据：优先 `Authorization: Bearer <token>`（大小写不敏感 scheme），
/// 其次 `x-api-key: <token>`。
pub fn extract_caller_key_from_headers(headers: &HeaderMap) -> Option<String> {
    if let Some(auth) = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        let auth = auth.trim();
        if auth.len() > 7
            && auth[..6].eq_ignore_ascii_case("bearer")
            && auth.as_bytes()[6].is_ascii_whitespace()
        {
            let tok = auth[7..].trim();
            if !tok.is_empty() {
                return Some(tok.to_string());
            }
        }
    }
    if let Some(xk) = headers.get("x-api-key").and_then(|v| v.to_str().ok()) {
        let tok = xk.trim();
        if !tok.is_empty() {
            return Some(tok.to_string());
        }
    }
    None
}

/// `keyNamed`（上游 `gateway.go:74-88`）等价纯函数：
/// - 默认关闭时返回 `None`；
/// - 提取 `magpie-` 前缀后的 `id`：必须非空、不以空白开头/结尾，且非 `claude#...` 配置目录孪生 id
///   （上游 `claude#<name>` 归入 `claude` 本身而不是以 `<name>` 为独立应用归因）；
/// - 合法 id 返回 `Some(id)`。
pub fn key_named_id(plaintext_key: &str, enabled: bool) -> Option<String> {
    if !enabled {
        return None;
    }
    let id = plaintext_key.trim().strip_prefix(MAGPIE_KEY_PREFIX)?.trim();
    if id.is_empty() || id.starts_with("claude#") {
        return None;
    }
    Some(id.to_string())
}

/// 上游 `usage.AgentOf` 核心规则（`gateway.go` `agentOf` 在 `keyNamed` 分支调用 `usage.AgentOf(id)`）：
/// 以 `/` 或空格分割取首段产品名并去掉首尾空白。
pub fn agent_name_of(input: &str) -> String {
    let trimmed = input.trim();
    let end = trimmed
        .find(|c: char| c == '/' || c.is_whitespace())
        .unwrap_or(trimmed.len());
    trimmed[..end].to_string()
}

/// 完整归因解析（对应上游 `agentOf` 优先级）：
/// 1. `enabled` 且 `caller_key` 命中 `magpie-<id>`（非 `claude#`）→ 返回 `usage.AgentOf(id)` 归一后的 agent 名；
/// 2. 若 `caller_key` 是 `claude#<name>`（非 `launch` 且 name 非空），按上游语义归为 Claude 客户端 `"claude"`；
/// 3. 否则回退到 User-Agent（若开启兼容模式且有 UA）：取 UA 首个产品 token 的小写/原样段，非空则返回；
/// 4. 都不可得返回 `None`。
pub fn resolve_implicit_agent(
    caller_key: Option<&str>,
    user_agent: Option<&str>,
    enabled: bool,
) -> Option<String> {
    if !enabled {
        return None;
    }
    if let Some(key) = caller_key {
        if let Some(id) = key_named_id(key, true) {
            let name = agent_name_of(&id);
            if !name.is_empty() {
                return Some(name);
            }
        }
        if let Some(rest) = key.trim().strip_prefix("magpie-claude#") {
            // claude#<folder> 是 Claude Code 的配置目录 id，归为 claude（`claudeFolderID` 规则）
            if !rest.trim().is_empty() {
                return Some("claude".to_string());
            }
        }
    }
    if let Some(ua) = user_agent {
        let head = agent_name_of(ua);
        if !head.is_empty() {
            return Some(head);
        }
    }
    None
}

/// 将归因写到网关内部请求头（不修改 JSON body 中的 `model` 字段）。
///
/// 写入上游 `AgentHeader`（`X-Magpie-Agent`）的值为规范 agent id；若需要 `magpie-` 前缀的完整 token
/// 标签，可用 [`model_attribution_tag`] 另行获取。`enabled == false` 时不写入任何头并返回 `false`。
pub fn apply_attribution_header(headers: &mut HeaderMap, client_id: &str, enabled: bool) -> bool {
    if !enabled {
        return false;
    }
    let Some(tag) = model_attribution_tag(client_id, true) else {
        return false;
    };
    // tag 去掉 `magpie-` 前缀即为规范 agent id（与上游 `X-Magpie-Agent` 传递 agent 名一致）。
    let agent_id = tag.strip_prefix(MAGPIE_KEY_PREFIX).unwrap_or(&tag);
    match HeaderValue::from_str(agent_id) {
        Ok(val) => {
            headers.insert(ATTRIBUTION_HEADER_NAME, val);
            true
        }
        Err(_) => false,
    }
}

/// 客户端适配器视图（对应上游 `agent.Agent` 中与 `ClientsIn` 相关的 `WSL` / `Nested` 字段）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientAdapterView<'a> {
    pub id: &'a str,
    /// 非空表示该客户端运行于 WSL 发行版内（如 `"Ubuntu"`）；宿主侧为 `""`。
    pub wsl: &'a str,
    /// 嵌套 profile（如 Hermes profile），不计为独立客户端（上游 `Agent.Nested`）。
    pub nested: bool,
}

/// `ClientsIn`（上游 `internal/agent/agents.go:406-412`）精确移植：
/// 只保留 `wsl.is_empty() && !nested` 的客户端 id。
pub fn clients_in<'a>(all: &[ClientAdapterView<'a>]) -> Vec<&'a str> {
    all.iter()
        .filter(|c| c.wsl.is_empty() && !c.nested)
        .map(|c| c.id)
        .collect()
}

/// 从 WSL 共享宿主 UA 场景下去重活跃客户端数：将 WSL 进程名归一到其宿主客户端身份。
pub fn dedup_active_client_keys<'a, I>(agent_names: I) -> usize
where
    I: IntoIterator<Item = &'a str>,
{
    let mut set = std::collections::BTreeSet::new();
    for name in agent_names {
        // 取 `/` 前的产品段并去掉大小写、空格与 `-`/`_` 分隔差异，使 `Claude Code/1.0` 与 `claude-code` 归一。
        let head = name.trim().split('/').next().unwrap_or("");
        let canon: String = head
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if !canon.is_empty() {
            set.insert(canon);
        }
    }
    set.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn attribution_tag_default_off_and_charset_truncation() {
        assert_eq!(model_attribution_tag("acme", false), None);
        assert_eq!(
            model_attribution_tag("acme", true).as_deref(),
            Some("magpie-acme")
        );
        // 非法字符被清洗掉（空格、引号、斜杠、CRLF 注入全部去除）
        assert_eq!(
            model_attribution_tag("a c/me\r\nInject: 1!@#", true).as_deref(),
            Some("magpie-acmeInject1")
        );
        // 已经带 magpie- 前缀的不会重复叠加
        assert_eq!(
            model_attribution_tag("magpie-acme", true).as_deref(),
            Some("magpie-acme")
        );
        // 空清洗结果返回 None
        assert_eq!(model_attribution_tag("!!!***", true), None);
        // 截断保护
        let long = "x".repeat(500);
        let tag = model_attribution_tag(&long, true).unwrap();
        assert_eq!(tag.len(), "magpie-".len() + MAX_ATTRIBUTION_TAG_LEN);
    }

    #[test]
    fn key_named_attribution_rules_and_wildcard_compat() {
        assert_eq!(key_named_id("magpie-acme", false), None);
        assert_eq!(key_named_id("magpie-acme", true).as_deref(), Some("acme"));
        assert_eq!(key_named_id("magpie-", true), None);
        assert_eq!(key_named_id("magpie", true), None);
        assert_eq!(key_named_id("sk-wb-regular", true), None);
        // claude#<folder> 配置目录 id 不作为独立 app 归因名
        assert_eq!(key_named_id("magpie-claude#work", true), None);

        assert_eq!(
            resolve_implicit_agent(Some("magpie-my-app"), Some("OtherUA/1.0"), true).as_deref(),
            Some("my-app")
        );
        assert_eq!(
            resolve_implicit_agent(Some("magpie-claude#work"), Some("Claude-Code/2.0"), true)
                .as_deref(),
            Some("claude")
        );
        assert_eq!(
            resolve_implicit_agent(Some("sk-wb-regular"), Some("MyClient/2.1 (darwin)"), true)
                .as_deref(),
            Some("MyClient")
        );
        assert_eq!(
            resolve_implicit_agent(Some("magpie-acme"), None, false),
            None
        );

        // 请求头 Bearer / x-api-key 提取（大小写不敏感 Bearer）
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::AUTHORIZATION,
            HeaderValue::from_static("bearer magpie-acme"),
        );
        assert_eq!(
            extract_caller_key_from_headers(&headers).as_deref(),
            Some("magpie-acme")
        );
        headers.insert("x-api-key", HeaderValue::from_static("sk-other"));
        // Authorization 优先于 x-api-key
        assert_eq!(
            extract_caller_key_from_headers(&headers).as_deref(),
            Some("magpie-acme")
        );
        headers.remove(axum::http::header::AUTHORIZATION);
        assert_eq!(
            extract_caller_key_from_headers(&headers).as_deref(),
            Some("sk-other")
        );
    }

    #[test]
    fn attribution_header_does_not_touch_model_and_is_gated() {
        let mut headers = HeaderMap::new();
        assert!(!apply_attribution_header(&mut headers, "acme", false));
        assert!(headers.get(ATTRIBUTION_HEADER_NAME).is_none());
        assert!(apply_attribution_header(&mut headers, "acme", true));
        assert_eq!(
            headers
                .get(ATTRIBUTION_HEADER_NAME)
                .unwrap()
                .to_str()
                .unwrap(),
            "acme"
        );
        assert_eq!(ATTRIBUTION_HEADER_NAME, "X-Magpie-Agent");
    }

    #[test]
    fn wsl_twin_and_nested_clients_not_double_counted() {
        let all = [
            ClientAdapterView {
                id: "claude",
                wsl: "",
                nested: false,
            },
            ClientAdapterView {
                id: "claude",
                wsl: "Ubuntu-22.04",
                nested: false,
            }, // WSL 内同名孪生
            ClientAdapterView {
                id: "codex",
                wsl: "",
                nested: false,
            },
            ClientAdapterView {
                id: "hermes",
                wsl: "",
                nested: true,
            }, // Hermes Nested profile
        ];
        assert_eq!(clients_in(&all), vec!["claude", "codex"]);

        // UA 客户端去重：WSL 与宿主共享 UA 名归一后只计 1 个
        assert_eq!(
            dedup_active_client_keys(["Claude Code/1.0", "claude-code", "Codex CLI/2.0"]),
            2
        );
    }
}
