//! 模型名前缀路由（`cn:` / `global:`）。
//!
//! # 与参考实现的关系（**注意这里有一处有意的安全取舍**）
//!
//! 参考实现允许客户端用模型名前缀覆盖路由，并把「Key 绑定 region」与「前缀路由」并存。
//! 本项目默认**只**按 API Key 绑定的 region 路由——这是刻意保留的安全属性：Key 的
//! region 与账号库的 region 强校验（安全红线 F），客户端无法自行把请求导向另一个域。
//!
//! 因此这里把前缀路由实现为**默认关闭的显式开关**（`allow_model_region_prefix`）：
//! - 开关关闭（默认）时，**同域前缀**仍然被剥离（纯归一化，不改路由，无安全影响）；
//!   但**跨域前缀**会被**明确拒绝**并给出可诊断的 400，而不是静默改名后让上游报
//!   「模型不存在」——后者会让人误以为是模型名写错，排查成本极高。
//! - 开关开启时，跨域前缀按前缀路由，并由既有的 region 校验兜底（选出的账号仍必须
//!   属于目标域，否则报 `region_mismatch`）。
//!
//! 这样「能力可用」与「默认安全」两者可以同时成立。

use serde_json::Value;

use buddy_switch_core::modules::region::Region;

/// 模型名解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRoute {
    /// 前缀声明的 region；`None` 表示无前缀。
    pub prefix_region: Option<Region>,
    /// 剥离前缀后的模型名。
    pub bare_model: String,
}

/// 解析模型名里的 region 前缀。
///
/// 规则（对照参考实现 `resolve_model.go`，**大小写敏感**）：
/// 取**第一个** `:`，当且仅当它前面的整段精确等于 `cn` 或 `global` 时剥离并返回该域；
/// 否则视为无前缀，模型名原样保留（例如 `GPT:x` / `gpt:x` / `deepseek-v4-pro`）。
pub fn split_model_prefix(model: &str) -> ModelRoute {
    match model.split_once(':') {
        Some((head, tail)) => {
            let prefix_region = match head {
                "cn" => Some(Region::Cn),
                "global" => Some(Region::Global),
                _ => None,
            };
            match prefix_region {
                Some(region) => ModelRoute {
                    prefix_region: Some(region),
                    bare_model: tail.to_string(),
                },
                None => ModelRoute {
                    prefix_region: None,
                    bare_model: model.to_string(),
                },
            }
        }
        None => ModelRoute {
            prefix_region: None,
            bare_model: model.to_string(),
        },
    }
}

/// 前缀的处置结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrefixDecision {
    /// 无前缀：按 Key 绑定的 region 处理，模型名不变。
    NoPrefix,
    /// 同域前缀：仅剥离前缀（不改路由），**无需开关**。
    StripOnly,
    /// 跨域前缀且开关已开启：按前缀路由。
    Reroute(Region),
    /// 跨域前缀但开关关闭：拒绝，并附上可诊断的原因。
    Rejected {
        /// 前缀声明的域。
        requested: Region,
        /// Key 绑定的域。
        key_region: Region,
    },
}

/// 按「Key 绑定的 region + 开关」决定前缀如何处置。
pub fn decide(key_region: Region, allow_reroute: bool, route: &ModelRoute) -> PrefixDecision {
    match route.prefix_region {
        None => PrefixDecision::NoPrefix,
        Some(requested) if requested == key_region => PrefixDecision::StripOnly,
        Some(requested) if allow_reroute => PrefixDecision::Reroute(requested),
        Some(requested) => PrefixDecision::Rejected {
            requested,
            key_region,
        },
    }
}

/// 把请求体顶层的 `model` 字段改写为剥离前缀后的名字。
///
/// 不可解析 / 非对象 / 无 `model` 字段时**原样返回**——归一化不该成为新的失败点。
pub fn rewrite_body_model(raw: &str, bare_model: &str) -> String {
    let Ok(mut body) = serde_json::from_str::<Value>(raw) else {
        return raw.to_string();
    };
    let Some(obj) = body.as_object_mut() else {
        return raw.to_string();
    };
    if !obj.contains_key("model") {
        return raw.to_string();
    }
    obj.insert("model".to_string(), Value::String(bare_model.to_string()));
    serde_json::to_string(&body).unwrap_or_else(|_| raw.to_string())
}

/// 请求体里**有没有**顶层 `model` 字段。
///
/// 降级要改写 body 的模型名；body 缺这个字段时 [`rewrite_body_model`] 是 no-op，
/// 而中继会用它自己的默认值（配置默认模型 / 清单第一条）发请求 —— 我们**不知道**那是哪个。
/// ⇒ 这种情况下**不能降级**，否则每跳实际发同一个模型，却告诉客户端「降到了备选」。
pub fn body_has_model(raw: &str) -> bool {
    let Ok(body) = serde_json::from_str::<Value>(raw) else {
        return false;
    };
    body.get("model").is_some()
}

/// 拒绝跨域前缀时的对外文案。
///
/// 刻意**同时说明原因与出路**：只报「不支持」会让人反复试错。
pub fn rejection_message(requested: Region, key_region: Region) -> String {
    format!(
        "该 API Key 绑定的是{}，不能通过模型名前缀 `{}:` 请求{}。\
         如需访问{}，请在「API 服务」页为该版本单独创建一个 Key；\
         或由管理员在网关配置中显式开启 `allow_model_region_prefix` 后重试。",
        buddy_switch_core::modules::region::region_display(key_region),
        region_prefix(requested),
        buddy_switch_core::modules::region::region_display(requested),
        buddy_switch_core::modules::region::region_display(requested),
    )
}

/// 某 region 的前缀字面量。
pub fn region_prefix(region: Region) -> &'static str {
    match region {
        Region::Cn => "cn",
        Region::Global => "global",
    }
}

// ── 模型别名映射（方向 C6）──────────────────────────────────────────
//
// 别名（`haiku` / `sonnet` / `opus` 这类档位昵称）→ 目录内真实模型名。
// 解析引擎在这里；**真实目标模型由目录 / 用户配置给出**，本模块不臆造上游型号：
// 内置表默认空，未命中的名字原样透传（不新增 400 路径，也不改「裸模型名校验」规则）。

/// 一条别名映射：`alias`（档位昵称）→ `target`（目录内真实模型名）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelAlias {
    /// 档位别名（大小写不敏感匹配）。
    pub alias: String,
    /// 真实模型名。
    pub target: String,
}

/// 内置别名表。目标模型必须落在模型目录内；目录未收录的档位别名不落表，
/// 避免把请求导向一个不存在的上游型号。
pub fn builtin_aliases() -> Vec<ModelAlias> {
    Vec::new()
}

/// 在别名表中查目标；精确、大小写不敏感、忽略首尾空白。未命中返回 `None`。
pub fn alias_target<'a>(name: &str, aliases: &'a [ModelAlias]) -> Option<&'a str> {
    let needle = name.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return None;
    }
    aliases
        .iter()
        .find(|entry| entry.alias.trim().to_ascii_lowercase() == needle)
        .map(|entry| entry.target.as_str())
}

/// 解析别名：命中返回真实模型名；未命中原样返回 `name`（含前缀由调用方先剥离）。
pub fn resolve_alias(name: &str, aliases: &[ModelAlias]) -> String {
    alias_target(name, aliases).unwrap_or(name).to_string()
}

/// 把请求模型名过一遍**内置别名表**（档位昵称 → 目录内真实模型名）。
///
/// 内置表默认空（真实目标由目录 / 用户配置给出，不在代码里臆造上游型号）；
/// 未命中原样透传，也不新增 400 路径，不改「裸模型名一律校验」的既有规则。
pub fn resolve_request_model(name: &str) -> String {
    resolve_alias(name, &builtin_aliases())
}

// ── 用户可配置别名表（C6）──────────────────────────────────────────

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// 进程内别名表记忆化：按文件修改时间命中缓存，避免每请求重读 + 重解析 JSON。
/// 文件未变 ⇒ 复用内存副本；mtime 变化或缺失 ⇒ 回落重读。
static ALIAS_CACHE: Mutex<Option<(SystemTime, Vec<ModelAlias>)>> = Mutex::new(None);

pub fn load_aliases_cached(path: &Path) -> Vec<ModelAlias> {
    let mtime = std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok();
    let mut guard = ALIAS_CACHE
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    match (&mtime, guard.as_ref()) {
        (Some(mtime), Some((cached_mtime, aliases))) if cached_mtime == mtime => aliases.clone(),
        _ => {
            let aliases = load_aliases_from_file(path);
            *guard = mtime.map(|time| (time, aliases.clone()));
            aliases
        }
    }
}

/// 别名配置文件：`~/.buddy-switch/<scope>/model_aliases.json`，
/// 形状 `{ "sonnet": "deepseek-v4-pro", "opus": "glm-5.2" }`。
pub fn alias_config_file() -> PathBuf {
    buddy_switch_core::modules::region::gateway_config_file().with_file_name("model_aliases.json")
}

/// 从 JSON 对象解析别名表；**缺失 / 损坏 / 非对象 / 条目非字符串**一律回落空表，
/// 不阻断请求（别名是能力增量，不是准入闸）。
pub fn load_aliases_from_str(text: &str) -> Vec<ModelAlias> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let Some(object) = value.as_object() else {
        return Vec::new();
    };
    object
        .iter()
        .filter_map(|(alias, target)| {
            let target = target.as_str()?.trim().to_string();
            let alias = alias.trim().to_string();
            if alias.is_empty() || target.is_empty() {
                None
            } else {
                Some(ModelAlias { alias, target })
            }
        })
        .collect()
}

/// 从配置文件读别名表；文件缺失 / 损坏回落空表。
pub fn load_aliases_from_file(path: &Path) -> Vec<ModelAlias> {
    match std::fs::read_to_string(path) {
        Ok(text) => load_aliases_from_str(&text),
        Err(_) => Vec::new(),
    }
}

/// 仅保留目标模型落在 `known`（目录内真实模型名集合）内的别名；
/// 目录未收录的档位别名**不落表**，避免把请求导向一个不存在的上游型号。
pub fn filter_known(aliases: &[ModelAlias], known: &HashSet<String>) -> Vec<ModelAlias> {
    aliases
        .iter()
        .filter(|entry| known.contains(entry.target.as_str()))
        .cloned()
        .collect()
}

/// 解析别名：目标在已知目录内才改写，否则原样透传（不新增 400 路径）。
pub fn resolve_known(name: &str, aliases: &[ModelAlias], known: &HashSet<String>) -> String {
    match alias_target(name, aliases) {
        Some(target) if known.contains(target) => target.to_string(),
        _ => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_recognizes_both_prefixes_case_sensitively() {
        assert_eq!(
            split_model_prefix("global:glm-5.2"),
            ModelRoute {
                prefix_region: Some(Region::Global),
                bare_model: "glm-5.2".to_string(),
            }
        );
        assert_eq!(
            split_model_prefix("cn:deepseek-v4-pro"),
            ModelRoute {
                prefix_region: Some(Region::Cn),
                bare_model: "deepseek-v4-pro".to_string(),
            }
        );
    }

    #[test]
    fn split_ignores_non_region_heads_and_case_variants() {
        // 大小写敏感：`GPT` / `gpt` 都不是合法前缀，整串保留
        for model in ["GPT:x", "gpt:x", "Global:x", "CN:x", "deepseek-v4-pro"] {
            assert_eq!(
                split_model_prefix(model),
                ModelRoute {
                    prefix_region: None,
                    bare_model: model.to_string(),
                },
                "{model} 不应被识别为前缀"
            );
        }
    }

    #[test]
    fn split_takes_only_the_first_colon() {
        // 前段是 cn → 剥离第一段，其余冒号原样保留在模型名里
        assert_eq!(
            split_model_prefix("cn:vendor:model"),
            ModelRoute {
                prefix_region: Some(Region::Cn),
                bare_model: "vendor:model".to_string(),
            }
        );
        // 前段不是 cn/global → 整串保留（含后续冒号）
        assert_eq!(
            split_model_prefix("vendor:cn:model"),
            ModelRoute {
                prefix_region: None,
                bare_model: "vendor:cn:model".to_string(),
            }
        );
    }

    #[test]
    fn split_handles_empty_prefix_and_empty_tail() {
        assert_eq!(
            split_model_prefix("cn:"),
            ModelRoute {
                prefix_region: Some(Region::Cn),
                bare_model: String::new(),
            }
        );
        assert_eq!(
            split_model_prefix(""),
            ModelRoute {
                prefix_region: None,
                bare_model: String::new()
            }
        );
        assert_eq!(
            split_model_prefix(":x"),
            ModelRoute {
                prefix_region: None,
                bare_model: ":x".to_string()
            }
        );
    }

    #[test]
    fn same_region_prefix_is_stripped_without_reroute() {
        let route = split_model_prefix("cn:glm-5.2");
        assert_eq!(
            decide(Region::Cn, false, &route),
            PrefixDecision::StripOnly,
            "同域前缀即使开关关闭也应剥离（不改路由，无安全影响）"
        );
    }

    #[test]
    fn cross_region_prefix_is_rejected_by_default() {
        let route = split_model_prefix("global:glm-5.2");
        assert_eq!(
            decide(Region::Cn, false, &route),
            PrefixDecision::Rejected {
                requested: Region::Global,
                key_region: Region::Cn,
            },
            "跨域前缀在开关关闭时必须拒绝，而不是静默改名"
        );
    }

    #[test]
    fn cross_region_prefix_reroutes_only_when_enabled() {
        let route = split_model_prefix("global:glm-5.2");
        assert_eq!(
            decide(Region::Cn, true, &route),
            PrefixDecision::Reroute(Region::Global)
        );
    }

    #[test]
    fn no_prefix_keeps_key_region() {
        let route = split_model_prefix("glm-5.2");
        assert_eq!(decide(Region::Cn, false, &route), PrefixDecision::NoPrefix);
        assert_eq!(
            decide(Region::Global, true, &route),
            PrefixDecision::NoPrefix
        );
    }

    #[test]
    fn rewrite_replaces_top_level_model_only() {
        let raw = r#"{"model":"global:glm-5.2","messages":[{"role":"user","content":"keep"}]}"#;
        let rewritten: Value = serde_json::from_str(&rewrite_body_model(raw, "glm-5.2")).unwrap();
        assert_eq!(rewritten["model"], "glm-5.2");
        assert_eq!(
            rewritten["messages"][0]["content"], "keep",
            "其它字段必须原样保留"
        );
    }

    #[test]
    fn rewrite_is_noop_for_unusable_input() {
        assert_eq!(rewrite_body_model("not json", "x"), "not json");
        assert_eq!(rewrite_body_model("[1,2]", "x"), "[1,2]");
        // 无 model 字段：不改写，也不需要新增字段
        assert_eq!(rewrite_body_model(r#"{"a":1}"#, "x"), r#"{"a":1}"#);
    }

    #[test]
    fn rejection_message_names_both_regions_and_the_flag() {
        let message = rejection_message(Region::Global, Region::Cn);
        assert!(message.contains("global:"), "应回显被请求的前缀: {message}");
        assert!(
            message.contains("allow_model_region_prefix"),
            "应指出开关名: {message}"
        );
    }

    #[test]
    fn region_prefix_round_trips_with_split() {
        for region in [Region::Cn, Region::Global] {
            let model = format!("{}:glm-5.2", region_prefix(region));
            assert_eq!(
                split_model_prefix(&model).prefix_region,
                Some(region),
                "{model} 应解析回 {region:?}"
            );
        }
    }

    // ── C6 别名映射 ────────────────────────────────────────────────

    #[test]
    fn alias_resolves_case_insensitively_and_trims_whitespace() {
        let aliases = vec![
            ModelAlias {
                alias: "sonnet".into(),
                target: "deepseek-v4-pro".into(),
            },
            ModelAlias {
                alias: "opus".into(),
                target: "glm-5.2".into(),
            },
        ];
        assert_eq!(alias_target("Sonnet", &aliases), Some("deepseek-v4-pro"));
        assert_eq!(alias_target("  opus ", &aliases), Some("glm-5.2"));
        assert_eq!(resolve_alias("SONNET", &aliases), "deepseek-v4-pro");
    }

    #[test]
    fn unknown_alias_passes_through_unchanged() {
        let aliases = vec![ModelAlias {
            alias: "haiku".into(),
            target: "glm-5.2".into(),
        }];
        assert_eq!(alias_target("sonnet", &aliases), None);
        assert_eq!(
            resolve_alias("deepseek-v4-pro", &aliases),
            "deepseek-v4-pro"
        );
        assert_eq!(resolve_alias("", &aliases), "");
    }

    #[test]
    fn resolve_request_model_passes_through_builtin_empty_table() {
        // 内置表默认空 ⇒ 不臆造型号，请求模型名原样透传，也不新增 400 路径。
        assert_eq!(resolve_request_model("deepseek-v4-pro"), "deepseek-v4-pro");
        assert_eq!(resolve_request_model("haiku"), "haiku");
    }

    #[test]
    fn builtin_alias_table_is_empty_by_default_no_fabricated_targets() {
        // 内置表默认空：真实目标由目录 / 用户配置给出，不在代码里臆造上游型号。
        assert!(builtin_aliases().is_empty());
    }

    #[test]
    fn load_aliases_parses_map_and_falls_back_on_bad_shape() {
        let aliases =
            load_aliases_from_str(r#"{ "sonnet": "deepseek-v4-pro", "opus": " glm-5.2 " }"#);
        assert_eq!(aliases.len(), 2);
        let target = |alias: &str| {
            aliases
                .iter()
                .find(|entry| entry.alias == alias)
                .map(|entry| entry.target.as_str())
        };
        assert_eq!(target("sonnet"), Some("deepseek-v4-pro"));
        assert_eq!(target("opus"), Some("glm-5.2"));

        // 非对象、条目非字符串、损坏 JSON ⇒ 空表，不阻断请求。
        assert!(load_aliases_from_str("[1,2,3]").is_empty());
        assert!(load_aliases_from_str(r#"{ "sonnet": 123 }"#).is_empty());
        assert!(load_aliases_from_str("not-json").is_empty());
        assert!(load_aliases_from_str("").is_empty());
    }

    #[test]
    fn filter_known_drops_targets_absent_from_catalog() {
        let aliases = vec![
            ModelAlias {
                alias: "sonnet".into(),
                target: "deepseek-v4-pro".into(),
            },
            ModelAlias {
                alias: "ghost".into(),
                target: "does-not-exist".into(),
            },
        ];
        let known: HashSet<String> = ["deepseek-v4-pro".to_string()].into_iter().collect();
        let filtered = filter_known(&aliases, &known);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].alias, "sonnet");

        // 目标不在目录内 ⇒ 别名解析原样透传，不把请求导向不存在的型号。
        assert_eq!(resolve_known("ghost", &aliases, &known), "ghost");
        assert_eq!(resolve_known("sonnet", &aliases, &known), "deepseek-v4-pro");
    }

    #[test]
    fn alias_file_round_trip_and_missing_file_falls_back() {
        let dir = std::env::temp_dir().join("bs-alias-route-test");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("model_aliases.json");
        std::fs::write(
            &file,
            r#"{ "sonnet": "deepseek-v4-pro", "opus": "glm-5.2" }"#,
        )
        .unwrap();

        let aliases = load_aliases_from_file(&file);
        assert_eq!(aliases.len(), 2);

        // 缺失文件 ⇒ 空表回落，不报错。
        let missing = dir.join("absent.json");
        assert!(load_aliases_from_file(&missing).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cached_alias_loader_reuses_copy_without_reread() {
        let dir = std::env::temp_dir().join("bs-alias-cache-test");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("model_aliases.json");
        std::fs::write(&file, r#"{ "sonnet": "deepseek-v4-pro" }"#).unwrap();

        let first = load_aliases_cached(&file);
        let second = load_aliases_cached(&file);
        assert_eq!(first, second);
        assert!(first.iter().any(|alias| alias.alias == "sonnet"));

        // 缺失文件 ⇒ 缓存回落空表，不报错。
        let missing = dir.join("absent.json");
        assert!(load_aliases_cached(&missing).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
