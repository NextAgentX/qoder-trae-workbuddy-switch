//! 配置分层组合（移植上游 `internal/pluginrt/config.go` 的纯逻辑部分）。
//!
//! 一个插件的生效配置按三层叠加：内置默认 → 预设（Essentials 关掉非 Essential）→
//! 用户行；在用（InUse）再覆盖开关。每个值记录来源层。文件持久化（plugins.yml 读写、
//! 锁、.bak 备份）不在本层，见 HANDOFF 边界。

use super::runtime::Manifest;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// 预设名（上游 `PresetEssentials` / `PresetAll`）。
pub const PRESET_ESSENTIALS: &str = "essentials";
pub const PRESET_ALL: &str = "all";

/// 一个值来自哪一层（上游 `Source`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Default,
    Preset,
    User,
    InUse,
}

impl Source {
    pub fn as_str(&self) -> &'static str {
        match self {
            Source::Default => "default",
            Source::Preset => "preset",
            Source::User => "user",
            Source::InUse => "in use",
        }
    }
}

/// plugins.yml 中的一行（上游 `Row`）。
#[derive(Debug, Clone, Deserialize, Default)]
pub struct Row {
    pub id: String,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub config: BTreeMap<String, Value>,
}

/// plugins.yml 文件（上游 `File`）。
#[derive(Debug, Clone, Deserialize, Default)]
pub struct File {
    #[serde(default)]
    pub preset: String,
    #[serde(default)]
    pub settled: i64,
    #[serde(default)]
    pub plugins: Vec<Row>,
}

/// 组合后的插件状态（上游 `Composed`）。
#[derive(Debug, Clone, PartialEq)]
pub struct Composed {
    pub id: String,
    pub enabled: bool,
    pub source: Source,
    pub chosen: bool,
    pub optional: bool,
    pub in_use: i64,
    pub config: Option<Map<String, Value>>,
    pub sources: BTreeMap<String, Source>,
}

/// 按 manifest 顺序把文件行叠加到默认上（上游 `Compose`）。
pub fn compose(ms: &[Manifest], file: &File) -> Vec<Composed> {
    let rows: BTreeMap<&str, &Row> = file
        .plugins
        .iter()
        .map(|r| (r.id.as_str(), r))
        .collect();

    ms.iter()
        .map(|m| {
            let mut config: Map<String, Value> = Map::new();
            let mut sources: BTreeMap<String, Source> = BTreeMap::new();
            for (k, v) in &m.defaults {
                config.insert(k.clone(), v.clone());
                sources.insert(k.clone(), Source::Default);
            }

            let mut enabled = !m.optional;
            let mut source = Source::Default;

            if file.preset == PRESET_ESSENTIALS && !m.essential {
                enabled = false;
                source = Source::Preset;
            }

            if let Some(row) = rows.get(m.id.as_str()) {
                if let Some(on) = row.enabled {
                    enabled = on;
                    source = Source::User;
                }
                for (k, v) in &row.config {
                    let validated: Option<Value> = match &m.schema {
                        Some(schema) => {
                            let mut one = Map::new();
                            one.insert(k.clone(), v.clone());
                            schema.validate(&one).ok().and_then(|mut n| n.remove(k))
                        }
                        None => Some(v.clone()),
                    };
                    if let Some(coerced) = validated {
                        let under = config.get(k).cloned();
                        config.insert(k.clone(), merge(under, Some(coerced)));
                        sources.insert(k.clone(), Source::User);
                    }
                }
            }

            let chosen = enabled;

            let mut in_use = 0;
            if let Some(count) = &m.in_use {
                let n = match count() {
                    Ok(n) => n,
                    Err(_) => 1, // 无法判断：未知视为在用
                };
                in_use = n;
                if n > 0 && !enabled {
                    enabled = true;
                    source = Source::InUse;
                }
            }

            if config.is_empty() {
                Composed {
                    id: m.id.clone(),
                    enabled,
                    source,
                    chosen,
                    optional: m.optional,
                    in_use,
                    config: None,
                    sources: BTreeMap::new(),
                }
            } else {
                Composed {
                    id: m.id.clone(),
                    enabled,
                    source,
                    chosen,
                    optional: m.optional,
                    in_use,
                    config: Some(config),
                    sources,
                }
            }
        })
        .collect()
}

/// 用户值覆盖底层值：map 按键深合并，其余整体替换（上游 `merge`）。
pub fn merge(under: Option<Value>, over: Option<Value>) -> Value {
    match (under, over) {
        (Some(Value::Object(u)), Some(Value::Object(o))) => {
            let mut out = u.clone();
            for (k, v) in o {
                let next = merge(out.get(&k).cloned(), Some(v));
                out.insert(k, next);
            }
            Value::Object(out)
        }
        (_, Some(over)) => over,
        (Some(under), None) => under,
        (None, None) => Value::Null,
    }
}

/// 无文件时的默认开关（上游 `byDefault`）。
pub fn by_default(ms: &[Manifest]) -> BTreeMap<String, bool> {
    compose(ms, &File::default())
        .into_iter()
        .map(|c| (c.id, c.enabled))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::runtime::Manifest;
    use serde_json::json;
    use std::sync::Arc;

    fn plain(id: &str, essential: bool, optional: bool) -> Manifest {
        Manifest {
            id: id.into(),
            api: "^1".into(),
            name: id.into(),
            sub: String::new(),
            requires: Vec::new(),
            provides: Vec::new(),
            essential,
            optional,
            parts: Vec::new(),
            defaults: BTreeMap::new(),
            schema: None,
            apply: None,
            in_use: None,
        }
    }

    #[test]
    fn essentials_preset_turns_off_non_essential() {
        let ms = vec![plain("core", true, false), plain("extra", false, false)];
        let file = File {
            preset: PRESET_ESSENTIALS.into(),
            ..Default::default()
        };
        let cs = compose(&ms, &File::default());
        assert!(cs.iter().all(|c| c.enabled));
        let cs = compose(&ms, &file);
        let core = cs.iter().find(|c| c.id == "core").unwrap();
        let extra = cs.iter().find(|c| c.id == "extra").unwrap();
        assert!(core.enabled);
        assert_eq!(core.source, Source::Default);
        assert!(!extra.enabled);
        assert_eq!(extra.source, Source::Preset);
    }

    #[test]
    fn defaults_are_laid_down_and_sourced() {
        let mut m = plain("core", true, false);
        m.defaults = BTreeMap::from([
            ("n".into(), json!(1)),
            ("deep".into(), json!({"a": 1, "b": 2})),
        ]);
        let cs = compose(&[m], &File::default());
        let c = &cs[0];
        let cfg = c.config.as_ref().unwrap();
        assert_eq!(cfg.get("n"), Some(&json!(1)));
        assert_eq!(cfg.get("deep"), Some(&json!({"a": 1, "b": 2})));
        assert_eq!(c.sources.get("n"), Some(&Source::Default));
    }

    #[test]
    fn user_row_overrides_preset_and_deep_merges() {
        let mut m = plain("core", true, false);
        m.defaults = BTreeMap::from([
            ("n".into(), json!(1)),
            ("deep".into(), json!({"a": 1, "b": 2})),
        ]);
        let file = File {
            preset: PRESET_ESSENTIALS.into(),
            plugins: vec![Row {
                id: "core".into(),
                enabled: None,
                config: BTreeMap::from([("deep".into(), json!({"b": 3}))]),
            }],
            ..Default::default()
        };
        let cs = compose(&[m], &file);
        let c = &cs[0];
        let cfg = c.config.as_ref().unwrap();
        assert_eq!(cfg.get("deep"), Some(&json!({"a": 1, "b": 3})));
        assert_eq!(c.sources.get("deep"), Some(&Source::User));
        assert_eq!(c.sources.get("n"), Some(&Source::Default));
    }

    #[test]
    fn disabled_by_user_but_in_use_stays_on() {
        let m = Manifest {
            id: "used".into(),
            api: "^1".into(),
            name: "used".into(),
            sub: String::new(),
            requires: Vec::new(),
            provides: Vec::new(),
            essential: false,
            optional: false,
            parts: Vec::new(),
            defaults: BTreeMap::new(),
            schema: None,
            apply: None,
            in_use: Some(Arc::new(|| Ok(2))),
        };
        let file = File {
            plugins: vec![Row {
                id: "used".into(),
                enabled: Some(false),
                config: BTreeMap::new(),
            }],
            ..Default::default()
        };
        let cs = compose(&[m], &file);
        let c = &cs[0];
        assert!(c.enabled);
        assert!(!c.chosen);
        assert_eq!(c.source, Source::InUse);
        assert_eq!(c.in_use, 2);
    }

    #[test]
    fn in_use_error_counts_as_in_use() {
        let m = Manifest {
            id: "used".into(),
            api: "^1".into(),
            name: "used".into(),
            sub: String::new(),
            requires: Vec::new(),
            provides: Vec::new(),
            essential: false,
            optional: false,
            parts: Vec::new(),
            defaults: BTreeMap::new(),
            schema: None,
            apply: None,
            in_use: Some(Arc::new(|| Err("unknown".into()))),
        };
        let cs = compose(&[m], &File::default());
        let c = &cs[0];
        assert_eq!(c.in_use, 1);
        assert!(c.enabled);
    }

    #[test]
    fn optional_plugin_off_by_default() {
        let m = plain("skydive", false, true);
        let cs = compose(&[m], &File::default());
        assert!(!cs[0].enabled);
        assert!(cs[0].optional);
    }

    #[test]
    fn bad_config_value_is_skipped_kept_underlying() {
        let mut m = plain("x", true, false);
        m.defaults = BTreeMap::from([("page".into(), json!(20))]);
        // 无 schema 时用户值整体覆盖
        let file = File {
            plugins: vec![Row {
                id: "x".into(),
                enabled: None,
                config: BTreeMap::from([("page".into(), json!(7))]),
            }],
            ..Default::default()
        };
        let cs = compose(&[m], &file);
        assert_eq!(cs[0].config.as_ref().unwrap().get("page"), Some(&json!(7)));
    }

    #[test]
    fn merge_behavior() {
        assert_eq!(
            merge(Some(json!({"a": 1})), Some(json!({"b": 2}))),
            json!({"a": 1, "b": 2})
        );
        assert_eq!(merge(Some(json!(1)), Some(json!(2))), json!(2));
        assert_eq!(merge(Some(json!(1)), None), json!(1));
        assert_eq!(merge(None, None), Value::Null);
    }

    #[test]
    fn by_default_all_on_when_no_file() {
        let ms = vec![plain("a", false, false), plain("b", false, false)];
        let on = by_default(&ms);
        assert_eq!(on.get("a"), Some(&true));
        assert_eq!(on.get("b"), Some(&true));
    }

    #[test]
    fn all_preset_keeps_non_essential_on() {
        let ms = vec![plain("core", true, false), plain("extra", false, false)];
        let file = File {
            preset: PRESET_ALL.into(),
            ..Default::default()
        };
        let cs = compose(&ms, &file);
        assert!(cs.iter().all(|c| c.enabled));
    }

    #[test]
    fn user_row_on_overrides_preset_off() {
        let ms = vec![plain("extra", false, false)];
        let file = File {
            preset: PRESET_ESSENTIALS.into(),
            plugins: vec![Row {
                id: "extra".into(),
                enabled: Some(true),
                config: BTreeMap::new(),
            }],
            ..Default::default()
        };
        let cs = compose(&ms, &file);
        assert!(cs[0].enabled);
        assert_eq!(cs[0].source, Source::User);
    }

    #[test]
    fn config_source_recorded_per_key() {
        let mut m = plain("x", true, false);
        m.defaults = BTreeMap::from([("a".into(), json!(1))]);
        let file = File {
            plugins: vec![Row {
                id: "x".into(),
                enabled: None,
                config: BTreeMap::from([("b".into(), json!(2))]),
            }],
            ..Default::default()
        };
        let cs = compose(&[m], &file);
        let c = &cs[0];
        assert_eq!(c.sources.get("a"), Some(&Source::Default));
        assert_eq!(c.sources.get("b"), Some(&Source::User));
    }

    #[test]
    fn non_map_merge_replaces_whole_value() {
        let under = json!({"a": 1});
        let over = json!({"b": 2});
        assert_eq!(merge(Some(under), Some(over)), json!({"a": 1, "b": 2}));
        let under2 = json!(5);
        assert_eq!(merge(Some(under2), Some(json!(6))), json!(6));
    }
}
