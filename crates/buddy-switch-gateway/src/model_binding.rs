//! 单把 API Key 的「模型绑定」判定（D3 / R2-1）。
//!
//! ## 职责边界
//!
//! 每把 Key 可绑定：
//! - `client`：预留给哪个 Agent 客户端（`claude-code` / `codex` / `opencode` / `dsh`）；
//! - `model_plan`：`primary`（主用）/ `backup`（备用）/ `default`（跟随默认）；
//! - `models`：该 Key 可用的模型清单（**空 = 不限**）。
//!
//! 本模块只提供**纯判定**：
//! - [`model_allowed`]：某模型是否落在该 Key 的 `models` 清单内；
//! - [`ModelPlan`]：`model_plan` 字符串到主/备偏好的归一。
//!
//! 清单在 `/v1/models` 出口过滤、在请求侧拒绝越权模型，两个出口都必须调这里，
//! 禁止在中继 / 路由里复制另一份匹配逻辑（与 `disabled_models` 同一原则）。
//!
//! ## 匹配口径
//!
//! 与 [`crate::disabled_models::is_disabled_in`] 一致：**大小写不敏感**（`eq_ignore_ascii_case`），
//! 模型名先 `trim()`；空白 / 空 id 在清单非空时判为不允许，在清单为空（不限）时放行。
//!
//! ## P5 匹配优先级（`models` + `model_patterns` + `aliases`）
//!
//! 1. **别名（alias）**：请求入口先做别名改写（[`resolve_model_alias`]，精确键命中）；
//!    别名只改写 `{sourceId}/{model}`，改写后仍要重新做 2–4 的授权匹配。
//! 2. **精确**：`models` 精确清单（大小写不敏感，整名相等）。
//! 3. **通配**：`model_patterns` 中 `*` / `?` 模式（`{sourceId}/` 限定来源；无前缀匹配裸名或完整名）。
//! 4. **正则**：`model_patterns` 中 `re:<正则>`（对裸名匹配）或 `{sourceId}/re:<正则>`
//!    （限定来源后对裸名匹配）；大小写不敏感，保存时由 `validate_model_patterns` 编译校验。
//!    未带来源前缀的 `re:<表达式>` 对完整 `{sourceId}/{bare}` 匹配，便于按来源+模型一起约束。
//!
//! 同一层内任意一条命中即放行；`models` 与 `model_patterns` 都空 = 不限。

/// 单把 Key 的模型方案偏好（`model_plan` 归一结果）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModelPlan {
    /// 主用模型。
    Primary,
    /// 备用模型。
    Backup,
    /// 跟随默认（未绑定 / 取值无法识别）。
    #[default]
    Default,
}

/// 归一 `model_plan` 字符串。
///
/// `None`、空串或无法识别的取值都回落 [`ModelPlan::Default`]；写入侧的合法性校验
/// 在 `unified::apikey::validate_client_binding` 把关，这里只做宽松归一，避免脏数据 panic。
pub fn plan(plan: Option<&str>) -> ModelPlan {
    match plan.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "primary" => ModelPlan::Primary,
        "backup" => ModelPlan::Backup,
        _ => ModelPlan::Default,
    }
}

/// 某模型是否被该 Key 的 `models` 清单允许。
///
/// - 清单**为空**（不限）⇒ 任意模型放行；
/// - 清单**非空** ⇒ 大小写不敏感精确命中才算允许；空白 / 空 id 不允许；
/// - 清单条目本身带空白时按 trim 后比较。
pub fn model_allowed(allowlist: &[String], model_id: &str) -> bool {
    let id = model_id.trim();
    if allowlist.is_empty() {
        return !id.is_empty();
    }
    if id.is_empty() {
        return false;
    }
    allowlist
        .iter()
        .any(|entry| entry.trim().eq_ignore_ascii_case(id))
}

/// P5：通配匹配（大小写不敏感；`*` 任意长度，`?` 单字符）。
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.trim().to_lowercase().chars().collect();
    let t: Vec<char> = text.trim().to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = pi;
            mark = ti;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// P5：正则匹配（大小写不敏感；调用方保证表达式已通过校验）。
fn regex_match(expr: &str, text: &str) -> bool {
    regex::RegexBuilder::new(expr)
        .case_insensitive(true)
        .build()
        .map(|re| re.is_match(text.trim()))
        .unwrap_or(false)
}

/// P5：单条模型模式是否放行。
///
/// 语法：`*`；`{sourceId}/{model}` / `{sourceId}/*`；裸 `model`（支持 `*` / `?`）；
/// `re:<regex>`（匹配完整 `{sourceId}/{bare}` 与裸名）；`{sourceId}/re:<regex>`（限定来源后匹配裸名）。
pub fn model_pattern_allowed(pattern: &str, source_id: &str, bare: &str) -> bool {
    let pattern = pattern.trim();
    let bare = bare.trim();
    if pattern.is_empty() || bare.is_empty() {
        return false;
    }
    if pattern == "*" {
        return true;
    }
    let full = format!("{source_id}/{bare}");
    // 裸 `re:` 前缀（表达式里可能含 `/`，必须先于 split_once 判断）。
    if let Some(expr) = pattern.strip_prefix("re:") {
        return regex_match(expr, bare) || regex_match(expr, &full);
    }
    if let Some((source, model)) = pattern.split_once('/') {
        if source.eq_ignore_ascii_case(source_id) {
            if let Some(expr) = model.trim().strip_prefix("re:") {
                return regex_match(expr, bare);
            }
            wildcard_match(model.trim(), bare)
        } else if let Some(expr) = model.trim().strip_prefix("re:") {
            // 其他来源的 `src/re:` 不可能命中当前来源。
            let _ = expr;
            false
        } else {
            wildcard_match(pattern, &full)
        }
    } else {
        wildcard_match(pattern, bare)
    }
}

/// P5：校验模型模式的正则语法（保存前调用，避免运行期 ReDoS / 无效表达式）。
pub fn validate_model_pattern_regex(pattern: &str) -> Result<(), String> {
    let pattern = pattern.trim();
    let expr = if let Some(rest) = pattern.strip_prefix("re:") {
        rest
    } else if let Some((_, model)) = pattern.split_once('/') {
        match model.trim().strip_prefix("re:") {
            Some(rest) => rest,
            None => return Ok(()),
        }
    } else {
        return Ok(());
    };
    if expr.trim().is_empty() {
        return Err(format!("模型正则 `{pattern}` 缺少表达式"));
    }
    if expr.len() > 512 {
        return Err(format!("模型正则 `{pattern}` 过长（上限 512 字符）"));
    }
    regex::RegexBuilder::new(expr)
        .case_insensitive(true)
        .size_limit(1 << 20)
        .build()
        .map(|_| ())
        .map_err(|error| format!("模型正则 `{pattern}` 非法：{error}"))
}

/// P5：`models` 精确清单与 `model_patterns` 模式化授权取并集；两者都空 = 不限。
pub fn model_allowed_extended(
    allowlist: &[String],
    patterns: &[String],
    source_id: &str,
    bare: &str,
) -> bool {
    let id = bare.trim();
    if allowlist.is_empty() && patterns.is_empty() {
        return !id.is_empty();
    }
    if id.is_empty() {
        return false;
    }
    model_allowed(allowlist, id)
        || patterns
            .iter()
            .any(|pattern| model_pattern_allowed(pattern, source_id, id))
}

/// P5：解析模型别名 —— 完整匹配优先；`{source}/{alias}` 命中时保留来源前缀。
pub fn resolve_model_alias(
    aliases: &std::collections::BTreeMap<String, String>,
    requested: &str,
) -> String {
    let req = requested.trim();
    if aliases.is_empty() {
        return req.to_string();
    }
    if let Some(target) = aliases.get(req) {
        return target.clone();
    }
    if let Some((source, bare)) = req.split_once('/') {
        if let Some(target) = aliases.get(bare.trim()) {
            return if target.contains('/') {
                target.clone()
            } else {
                format!("{source}/{target}")
            };
        }
    }
    req.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_allowlist_allows_any_non_empty_model() {
        let allowlist: Vec<String> = vec![];
        assert!(model_allowed(&allowlist, "GLM-5.3"));
        assert!(model_allowed(&allowlist, "deepseek-v4-flash"));
    }

    #[test]
    fn non_empty_allowlist_rejects_unknown_model() {
        let allowlist = vec!["glm-5.3".to_string(), "kimi-k2".to_string()];
        assert!(!model_allowed(&allowlist, "deepseek-v4-flash"));
    }

    #[test]
    fn allowlist_match_is_case_insensitive_and_trims() {
        let allowlist = vec!["  GLM-5.3  ".to_string()];
        assert!(model_allowed(&allowlist, "glm-5.3"));
        assert!(model_allowed(&allowlist, "GLM-5.3"));
    }

    #[test]
    fn blank_model_is_rejected_when_allowlist_is_limited() {
        let allowlist = vec!["glm-5.3".to_string()];
        assert!(!model_allowed(&allowlist, "   "));
        assert!(!model_allowed(&allowlist, ""));
    }

    #[test]
    fn p5_patterns_wildcards_and_aliases() {
        assert!(wildcard_match("glm-*", "GLM-5.3"));
        assert!(wildcard_match("*flash*", "deepseek-v4-flash"));
        assert!(!wildcard_match("glm-?", "glm-5.3"));
        assert!(model_pattern_allowed("wb-cn/*", "wb-cn", "glm-5.3"));
        assert!(model_pattern_allowed("wb-cn/glm-*", "wb-cn", "GLM-5.3"));
        assert!(!model_pattern_allowed("trae-cn/*", "wb-cn", "glm-5.3"));
        let allow = vec!["wb-cn:exact".to_string()];
        assert!(model_allowed_extended(&allow, &[], "wb-cn", "wb-cn:exact"));
        assert!(!model_allowed_extended(&allow, &[], "wb-cn", "other"));
        assert!(model_allowed_extended(&[], &["wb-cn/*".into()], "wb-cn", "x"));
        let mut aliases = std::collections::BTreeMap::new();
        aliases.insert("fast".into(), "wb-cn/glm-5.3".into());
        assert_eq!(resolve_model_alias(&aliases, "fast"), "wb-cn/glm-5.3");
        assert_eq!(resolve_model_alias(&aliases, "trae-cn/fast"), "wb-cn/glm-5.3");
        assert_eq!(resolve_model_alias(&aliases, "other"), "other");
    }

    #[test]
    fn plan_normalizes_known_values_and_falls_back_to_default() {
        assert_eq!(plan(Some("primary")), ModelPlan::Primary);
        assert_eq!(plan(Some("backup")), ModelPlan::Backup);
        assert_eq!(plan(Some("PRIMARY")), ModelPlan::Primary);
        assert_eq!(plan(None), ModelPlan::Default);
        assert_eq!(plan(Some("nope")), ModelPlan::Default);
        assert_eq!(plan(Some("")), ModelPlan::Default);
    }
}
