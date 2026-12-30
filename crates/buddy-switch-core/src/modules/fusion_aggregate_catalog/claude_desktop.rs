//! Claude Desktop 聚合槽位路由 id 生成、借用防撞名与发布规则内核。
//!
//! 忠实移植上游固定 SHA `c4c6674d53fcbe511d9880bd089f2ee062ab169a`：
//! - `src-tauri/src/claude_desktop_config.rs`：安全模型 id 判定、默认槽位路由、角色排序、
//!   `published_route_id`、`next_catalog_safe_route_id`、Haiku 旧版判定；
//! - `src-tauri/src/live/project/claude.rs`：小版本目录 id 表 `POINT_RELEASE_CLIENT_IDS` 与匹配；
//! - `src-tauri/src/mode/stack.rs`：Desktop 网关 token 的 `ccs-` 前缀形态（上游 token 为 uuid simple，
//!   本内核用注入式 / sha256 确定性生成替代 uuid crate）。

use std::collections::HashSet;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::one_m::strip_one_m_suffix;

/// Claude Desktop 模型菜单识别的 route id 前缀。
pub const CLAUDE_ROUTE_PREFIX: &str = "claude-";
/// 替代前缀（与前端 `ANTHROPIC_CLAUDE_ROUTE_PREFIX` 一致）。
pub const ANTHROPIC_CLAUDE_ROUTE_PREFIX: &str = "anthropic/claude-";

const CURRENT_OPUS_ROUTE_ID: &str = "claude-opus-5";
const LEGACY_HAIKU_ROUTE_ID: &str = "claude-haiku-4-5";
const CURRENT_HAIKU_ROUTE_ID: &str = "claude-haiku-5-5";

/// 默认槽位路由（对齐上游 `DEFAULT_PROXY_ROUTES`，物理顺序 sonnet→opus→haiku→fable）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeDesktopDefaultRoute {
    pub route_id: &'static str,
    pub env_key: &'static str,
    #[serde(rename = "supports1m")]
    pub supports_1m: bool,
}

/// 上游 `DEFAULT_PROXY_ROUTES`。
pub const DEFAULT_PROXY_ROUTES: &[ClaudeDesktopDefaultRoute] = &[
    ClaudeDesktopDefaultRoute {
        route_id: "claude-sonnet-5",
        env_key: "ANTHROPIC_DEFAULT_SONNET_MODEL",
        supports_1m: true,
    },
    ClaudeDesktopDefaultRoute {
        route_id: CURRENT_OPUS_ROUTE_ID,
        env_key: "ANTHROPIC_DEFAULT_OPUS_MODEL",
        supports_1m: true,
    },
    ClaudeDesktopDefaultRoute {
        route_id: LEGACY_HAIKU_ROUTE_ID,
        env_key: "ANTHROPIC_DEFAULT_HAIKU_MODEL",
        supports_1m: true,
    },
    ClaudeDesktopDefaultRoute {
        route_id: "claude-fable-5",
        env_key: "ANTHROPIC_DEFAULT_FABLE_MODEL",
        supports_1m: true,
    },
];

/// 已解析的一条 Claude Desktop 路由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeRoute {
    pub route_id: String,
    pub upstream_model: String,
    pub label_override: Option<String>,
    pub supports_1m: bool,
}

/// 判断模型名是否是 Claude Desktop 可安全写入的角色槽位名。
/// 对齐上游 `is_claude_safe_model_id`：带 `[1m]` 标记的一律不安全；必须是
/// `claude-` 或 `anthropic/claude-` 前缀，且角色词（sonnet/opus/haiku/fable-）后还有实际标识。
pub fn is_safe_model_id(model: &str) -> bool {
    let normalized = model.trim().to_ascii_lowercase();
    if normalized.contains(super::one_m::ONE_M_MARKER) {
        return false;
    }

    let Some(route_tail) = normalized
        .strip_prefix(ANTHROPIC_CLAUDE_ROUTE_PREFIX)
        .or_else(|| normalized.strip_prefix(CLAUDE_ROUTE_PREFIX))
    else {
        return false;
    };

    ["sonnet-", "opus-", "haiku-", "fable-"]
        .iter()
        .any(|prefix| {
            route_tail
                .strip_prefix(prefix)
                .is_some_and(|rest| !rest.is_empty())
        })
}

/// 角色关键词（上游 `claude_role_keyword` 的判定顺序：opus → haiku → fable → sonnet）。
fn role_keyword(model: &str) -> Option<&'static str> {
    let normalized = model.to_ascii_lowercase();
    if normalized.contains("opus") {
        Some("opus")
    } else if normalized.contains("haiku") {
        Some("haiku")
    } else if normalized.contains("fable") {
        Some("fable")
    } else if normalized.contains("sonnet") {
        Some("sonnet")
    } else {
        None
    }
}

/// 角色输出顺序：sonnet 0 → opus 1 → fable 2 → haiku 3，未命中排最后。
pub fn role_rank(model: &str) -> usize {
    match role_keyword(model) {
        Some("sonnet") => 0,
        Some("opus") => 1,
        Some("fable") => 2,
        Some("haiku") => 3,
        _ => 4,
    }
}

/// 小版本目录 id 表：(代际别名, 家族前缀, 小版本号, 目录 id)。
/// 对齐上游 `POINT_RELEASE_CLIENT_IDS`。
const POINT_RELEASE_CLIENT_IDS: &[(&str, &str, &str, &str)] = &[
    (CURRENT_OPUS_ROUTE_ID, "opus-5", "6", "claude-opus-5-6"),
    (CURRENT_OPUS_ROUTE_ID, "opus-5", "5", "claude-opus-5-5"),
    ("claude-sonnet-5", "sonnet-5", "6", "claude-sonnet-5-6"),
    ("claude-sonnet-5", "sonnet-5", "5", "claude-sonnet-5-5"),
    ("claude-fable-5", "fable-5", "2", "claude-fable-5-2"),
    ("claude-fable-5", "fable-5", "1", "claude-fable-5-1"),
];

/// 上游是比代际别名更新的小版本（Opus/Sonnet 5.5/5.6、Fable 5.1/5.2）时，目录里对应的客户端 id。
/// 对齐上游 `point_release_client_id`。
pub fn point_release_client_id(family_alias: &str, upstream: &str) -> Option<&'static str> {
    let id = strip_one_m_suffix(upstream).trim().to_ascii_lowercase();
    POINT_RELEASE_CLIENT_IDS
        .iter()
        .filter(|(alias, _, _, _)| *alias == family_alias)
        .find(|(_, stem, minor, _)| {
            ['.', '-'].iter().any(|sep| {
                let needle = format!("{stem}{sep}{minor}");
                id.find(&needle).is_some_and(|at| {
                    let rest = &id[at + needle.len()..];
                    !rest.starts_with(|c: char| c.is_ascii_digit() || c == '.')
                })
            })
        })
        .map(|(_, _, _, client)| *client)
}

/// 上游是 Haiku 5 之前的 Claude Haiku（`claude-haiku-4-5-20251001`、`claude-3-5-haiku` 等）。
/// 对齐上游 `is_pre_5_claude_haiku`。
pub fn is_pre_5_haiku(upstream_model: &str) -> bool {
    let id = upstream_model.to_ascii_lowercase();
    [
        "haiku-4",
        "haiku-3",
        "-3-haiku",
        "-3-5-haiku",
        "-3.5-haiku",
    ]
    .iter()
    .any(|old| id.contains(old))
}

/// 发布给 Desktop 的模型名：命中小版本目录 id 或 Haiku 新版回退时换名；
/// 换出的名若被用户自己的键占用（reserved）则保留原键。对齐上游 `published_route_id`。
pub fn published_route_id(
    route_id: &str,
    upstream_model: &str,
    reserved: &HashSet<String>,
) -> String {
    point_release_client_id(route_id, upstream_model)
        .or_else(|| {
            (route_id == LEGACY_HAIKU_ROUTE_ID
                && reserved.contains(LEGACY_HAIKU_ROUTE_ID)
                && !is_pre_5_haiku(upstream_model))
            .then_some(CURRENT_HAIKU_ROUTE_ID)
        })
        .filter(|catalog_id| !reserved.contains(*catalog_id))
        .map_or_else(|| route_id.to_string(), str::to_string)
}

/// 给非安全品牌 route 借一个合法角色槽位名；已被 reserved 或既有条目占用（含小版本换名）时跳过。
/// 对齐上游 `next_catalog_safe_route_id`。
pub fn next_catalog_safe_route_id(
    existing: &[ClaudeRoute],
    reserved: &HashSet<String>,
) -> String {
    if let Some(default_route) = DEFAULT_PROXY_ROUTES
        .iter()
        .map(|route| route.route_id)
        .find(|route_id| {
            !reserved.contains(*route_id)
                && !existing.iter().any(|route| {
                    route.route_id == *route_id
                        || point_release_client_id(route_id, &route.upstream_model)
                            == Some(route.route_id.as_str())
                })
        })
    {
        return default_route.to_string();
    }

    let mut index = 2usize;
    loop {
        let route_id = format!("{}-r{index}", DEFAULT_PROXY_ROUTES[0].route_id);
        if !reserved.contains(&route_id) && !existing.iter().any(|route| route.route_id == route_id) {
            return route_id;
        }
        index += 1;
    }
}

/// 由上游模型列表构造默认 reserved 集合（用户显式配置过的安全槽位键）。
pub fn reserved_from_keys(route_ids: &[String]) -> HashSet<String> {
    route_ids
        .iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty() && is_safe_model_id(id))
        .collect()
}

/// 把上游请求模型映射到既有路由：先精确匹配，再按角色关键词回落；
/// fable 请求在没有 fable 槽位时回落 opus 档。对齐上游 `map_proxy_request_model` 的回落顺序。
pub fn resolve_requested_route<'a>(
    routes: &'a [ClaudeRoute],
    requested: &str,
) -> Option<&'a ClaudeRoute> {
    let normalized = strip_one_m_suffix(requested).trim().to_string();

    // 1. 精确匹配（按 route_id 或上游模型名）。
    if let Some(route) = routes
        .iter()
        .find(|r| r.route_id == normalized || r.upstream_model == normalized)
    {
        return Some(route);
    }

    // 2. fable → opus 兜底：没有 fable 槽位时回落 opus 档。
    if role_keyword(&normalized) == Some("fable") {
        if let Some(route) = routes.iter().find(|r| role_keyword(&r.route_id) == Some("opus")) {
            return Some(route);
        }
    }

    // 3. 角色关键词回落（含日期后缀的完整官方名，如 claude-haiku-4-5-20251001）。
    let requested_keyword = role_keyword(&normalized)?;
    routes
        .iter()
        .find(|r| role_keyword(&r.route_id) == Some(requested_keyword))
}

/// 网关 token：上游为 `ccs-<uuid simple>`（32 个十六进制字符）。本内核禁用 uuid crate，
/// 提供确定性的 sha256 派生替代；测试可注入固定 token 序列。
pub const GATEWAY_TOKEN_PREFIX: &str = "ccs-";

/// 用熵串派生 `ccs-<32 位小写 hex>` token（sha256 前 32 个 hex 字符）。
pub fn derive_gateway_token(entropy: &str) -> String {
    let digest = Sha256::digest(entropy.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{:02x}", b)).collect();
    format!("{GATEWAY_TOKEN_PREFIX}{}", &hex[..32])
}

/// 校验 token 形态：`ccs-` 前缀 + 32 位小写十六进制。
pub fn is_gateway_token(token: &str) -> bool {
    let Some(rest) = token.strip_prefix(GATEWAY_TOKEN_PREFIX) else {
        return false;
    };
    rest.len() == 32 && rest.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 解析待写入的网关 token：显式提供且形态合法就采用；否则调用注入式生成闭包
/// （测试传入固定序列；非测试默认闭包走 sha256 熵派生）。
pub fn resolve_gateway_token(
    proposed: Option<String>,
    generator: &mut dyn FnMut() -> String,
) -> String {
    match proposed {
        Some(token) if is_gateway_token(&token) => token,
        _ => generator(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_model_id_accepts_known_role_slots() {
        assert!(is_safe_model_id("claude-sonnet-4-6"));
        assert!(is_safe_model_id("claude-opus-4-3"));
        assert!(is_safe_model_id("claude-fable-1-0"));
        assert!(is_safe_model_id("claude-haiku-4-5"));
        assert!(is_safe_model_id("anthropic/claude-sonnet-4-6"));
    }

    #[test]
    fn safe_model_id_rejects_degenerate_and_non_claude() {
        assert!(!is_safe_model_id("claude-sonnet-"));
        assert!(!is_safe_model_id("kimi-k3"));
        assert!(!is_safe_model_id("glm-5.2"));
        assert!(!is_safe_model_id("gpt-5.5"));
        assert!(!is_safe_model_id("claude-fable-5[1m]"));
        assert!(!is_safe_model_id(""));
    }

    #[test]
    fn role_rank_orders_sonnet_opus_fable_haiku() {
        assert_eq!(role_rank("claude-sonnet-4-6"), 0);
        assert_eq!(role_rank("claude-opus-4-3"), 1);
        assert_eq!(role_rank("claude-fable-1-0"), 2);
        assert_eq!(role_rank("claude-haiku-4-5"), 3);
        assert_eq!(role_rank("gpt-5"), 4);
    }

    #[test]
    fn point_release_matches_known_minor_versions() {
        assert_eq!(
            point_release_client_id("claude-opus-5", "claude-opus-5.5"),
            Some("claude-opus-5-5")
        );
        assert_eq!(
            point_release_client_id("claude-opus-5", "anthropic/claude-opus-5-6"),
            Some("claude-opus-5-6")
        );
        assert_eq!(
            point_release_client_id("claude-sonnet-5", "anthropic/claude-sonnet-5-5-20261001"),
            Some("claude-sonnet-5-5")
        );
        assert_eq!(
            point_release_client_id("claude-fable-5", "claude-fable-5.2"),
            Some("claude-fable-5-2")
        );
        assert_eq!(
            point_release_client_id("claude-fable-5", "claude-fable-5.1"),
            Some("claude-fable-5-1")
        );
        assert_eq!(
            point_release_client_id("claude-opus-5", "claude-opus-4-8"),
            None
        );
    }

    #[test]
    fn point_release_does_not_match_partial_digit_prefix() {
        // 匹配后剩余片段以数字开头时不算命中（避免 5.2 被 5.2026 之类继续吃掉）。
        assert_eq!(
            point_release_client_id("claude-fable-5", "claude-fable-5.2026"),
            None
        );
    }

    #[test]
    fn pre_5_haiku_detects_legacy_families() {
        assert!(is_pre_5_haiku("claude-haiku-4-5-20251001"));
        assert!(is_pre_5_haiku("claude-3-5-haiku-20241022"));
        assert!(is_pre_5_haiku("anthropic/claude-haiku-4.5"));
        assert!(!is_pre_5_haiku("glm-5"));
        assert!(!is_pre_5_haiku("claude-haiku-5-5"));
    }

    #[test]
    fn published_route_id_publishes_point_release() {
        let reserved = HashSet::new();
        assert_eq!(
            published_route_id("claude-opus-5", "claude-opus-5.5", &reserved),
            "claude-opus-5-5"
        );
        assert_eq!(
            published_route_id("claude-fable-5", "claude-fable-5.2", &reserved),
            "claude-fable-5-2"
        );
    }

    #[test]
    fn published_route_id_keeps_original_when_reserved() {
        let mut reserved = HashSet::new();
        reserved.insert("claude-opus-5-5".to_string());
        assert_eq!(
            published_route_id("claude-opus-5", "claude-opus-5.5", &reserved),
            "claude-opus-5"
        );
    }

    #[test]
    fn published_haiku_upgrades_to_current_unless_legacy_target() {
        let mut reserved = HashSet::new();
        reserved.insert("claude-haiku-4-5".to_string());
        // 目标不是旧 Haiku → 发布 claude-haiku-5-5。
        assert_eq!(
            published_route_id("claude-haiku-4-5", "glm-5", &reserved),
            "claude-haiku-5-5"
        );
        // 目标是旧 Haiku → 照旧 claude-haiku-4-5。
        assert_eq!(
            published_route_id("claude-haiku-4-5", "claude-haiku-4-5-20251001", &reserved),
            "claude-haiku-4-5"
        );
    }

    #[test]
    fn next_safe_route_id_picks_free_default_slot() {
        let existing: Vec<ClaudeRoute> = vec![];
        let reserved = HashSet::new();
        assert_eq!(
            next_catalog_safe_route_id(&existing, &reserved),
            "claude-sonnet-5"
        );
    }

    #[test]
    fn next_safe_route_id_skips_reserved_and_existing() {
        let existing = vec![ClaudeRoute {
            route_id: "claude-sonnet-5".to_string(),
            upstream_model: "glm-5".to_string(),
            label_override: None,
            supports_1m: false,
        }];
        let mut reserved = HashSet::new();
        reserved.insert("claude-opus-5".to_string());
        assert_eq!(
            next_catalog_safe_route_id(&existing, &reserved),
            "claude-haiku-4-5"
        );
    }

    #[test]
    fn next_safe_route_id_falls_back_to_r_suffix() {
        let existing = DEFAULT_PROXY_ROUTES
            .iter()
            .map(|r| ClaudeRoute {
                route_id: r.route_id.to_string(),
                upstream_model: format!("upstream-{}", r.route_id),
                label_override: None,
                supports_1m: false,
            })
            .collect::<Vec<_>>();
        let reserved = HashSet::new();
        assert_eq!(
            next_catalog_safe_route_id(&existing, &reserved),
            "claude-sonnet-5-r2"
        );
    }

    #[test]
    fn resolve_exact_route_by_id_or_upstream() {
        let routes = vec![ClaudeRoute {
            route_id: "claude-sonnet-4-6".to_string(),
            upstream_model: "deepseek-v4-pro".to_string(),
            label_override: None,
            supports_1m: true,
        }];
        assert_eq!(
            resolve_requested_route(&routes, "claude-sonnet-4-6"),
            Some(&routes[0])
        );
        assert_eq!(
            resolve_requested_route(&routes, "deepseek-v4-pro"),
            Some(&routes[0])
        );
    }

    #[test]
    fn resolve_fable_falls_back_to_opus_tier() {
        let routes = vec![
            ClaudeRoute {
                route_id: "claude-opus-4-8".to_string(),
                upstream_model: "upstream-opus".to_string(),
                label_override: None,
                supports_1m: true,
            },
            ClaudeRoute {
                route_id: "claude-sonnet-4-6".to_string(),
                upstream_model: "upstream-sonnet".to_string(),
                label_override: None,
                supports_1m: true,
            },
        ];
        let hit = resolve_requested_route(&routes, "claude-fable-5").expect("fable falls back");
        assert_eq!(hit.upstream_model, "upstream-opus");
        let hit_one_m = resolve_requested_route(&routes, "claude-fable-5[1m]").expect("one_m");
        assert_eq!(hit_one_m.upstream_model, "upstream-opus");
        let hit_dated =
            resolve_requested_route(&routes, "claude-fable-5-20260609").expect("dated");
        assert_eq!(hit_dated.upstream_model, "upstream-opus");
    }

    #[test]
    fn resolve_keyword_match_for_dated_alias() {
        let routes = vec![ClaudeRoute {
            route_id: "claude-haiku-4-5".to_string(),
            upstream_model: "deepseek-v4-flash".to_string(),
            label_override: None,
            supports_1m: true,
        }];
        let hit = resolve_requested_route(&routes, "claude-haiku-4-5-20251001").expect("dated");
        assert_eq!(hit.upstream_model, "deepseek-v4-flash");
    }

    #[test]
    fn resolve_unknown_without_keyword_errors_out() {
        let routes = vec![ClaudeRoute {
            route_id: "claude-sonnet-4-6".to_string(),
            upstream_model: "deepseek-v4-pro".to_string(),
            label_override: None,
            supports_1m: true,
        }];
        assert!(resolve_requested_route(&routes, "gpt-5").is_none());
    }

    #[test]
    fn gateway_token_is_ccs_prefix_plus_32_hex() {
        let token = derive_gateway_token("entropy-42");
        assert!(is_gateway_token(&token));
        assert!(token.starts_with("ccs-"));
        assert_eq!(token.len(), GATEWAY_TOKEN_PREFIX.len() + 32);
        // 确定性：同熵串复现。
        assert_eq!(token, derive_gateway_token("entropy-42"));
        assert_ne!(token, derive_gateway_token("entropy-43"));
    }

    #[test]
    fn injected_token_generator_used_when_proposed_invalid_or_absent() {
        use std::cell::Cell;
        let fixed = "ccs-11112222333344445555666677778888".to_string();
        let calls = Cell::new(0usize);
        let mut generator = || {
            calls.set(calls.get() + 1);
            fixed.clone()
        };
        // 显式合法 token 直接采用，不调闭包。
        let proposed = Some("ccs-aaaabbbbccccddddeeeeffff00001111".to_string());
        assert_eq!(
            resolve_gateway_token(proposed, &mut generator),
            "ccs-aaaabbbbccccddddeeeeffff00001111"
        );
        assert_eq!(calls.get(), 0);
        // 显式非法形态回退到闭包。
        assert_eq!(
            resolve_gateway_token(Some("bad-token".to_string()), &mut generator),
            fixed
        );
        assert_eq!(calls.get(), 1);
        // 未提供 token 走闭包。
        assert_eq!(resolve_gateway_token(None, &mut generator), fixed);
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn gateway_token_validation_rejects_bad_shapes() {
        assert!(!is_gateway_token("ccs-123"));
        assert!(!is_gateway_token("ccs-" ));
        assert!(!is_gateway_token("uuid-12345678901234567890123456789012"));
        assert!(!is_gateway_token(""));
    }

    #[test]
    fn reserved_from_keys_keeps_safe_only() {
        let keys = vec![
            "claude-sonnet-4-6".to_string(),
            "kimi-k3".to_string(),
            "  ".to_string(),
            "claude-fable-1-0".to_string(),
        ];
        let reserved = reserved_from_keys(&keys);
        assert!(reserved.contains("claude-sonnet-4-6"));
        assert!(reserved.contains("claude-fable-1-0"));
        assert!(!reserved.contains("kimi-k3"));
    }

    #[test]
    fn default_routes_physical_order_matches_upstream() {
        let ids: Vec<&str> = DEFAULT_PROXY_ROUTES.iter().map(|r| r.route_id).collect();
        assert_eq!(
            ids,
            vec!["claude-sonnet-5", "claude-opus-5", "claude-haiku-4-5", "claude-fable-5"]
        );
    }
}
