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
    fn plan_normalizes_known_values_and_falls_back_to_default() {
        assert_eq!(plan(Some("primary")), ModelPlan::Primary);
        assert_eq!(plan(Some("backup")), ModelPlan::Backup);
        assert_eq!(plan(Some("PRIMARY")), ModelPlan::Primary);
        assert_eq!(plan(None), ModelPlan::Default);
        assert_eq!(plan(Some("nope")), ModelPlan::Default);
        assert_eq!(plan(Some("")), ModelPlan::Default);
    }
}
