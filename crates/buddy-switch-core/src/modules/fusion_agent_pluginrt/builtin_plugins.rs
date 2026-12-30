//! 15 个内置插件清单 golden（MG-10-01 配套）。
//!
//! golden 由 `scripts/extract_builtin_plugins.py` 从上游 `plugins/all/all.go` 聚合顺序
//! 与各插件 `pluginrt.Manifest{...}` 抽取。Rust 侧 `include_str!` 内嵌加载；端到端测试把
//! 15 个描述逐个注册进 [`crate::pluginrt::Runtime`]，再逆序卸载，断言注册表零残留。

use super::pluginrt::runtime::{Manifest, Part};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

const GOLDEN_JSON: &str = include_str!("data/builtin_plugins_golden.json");

static DOC: OnceLock<PluginDoc> = OnceLock::new();

/// 一个 setting 声明（来自上游插件 `Settings` 结构体标签）。
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct PluginSetting {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, rename = "enum")]
    pub enum_: Vec<String>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub default: Option<Value>,
}

/// 一个窗口部件声明。
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct PluginPart {
    pub slot: String,
    pub key: String,
}

/// 内置插件描述符。
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct PluginDescriptor {
    pub id: String,
    pub api: String,
    pub name: String,
    pub sub: String,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub one: String,
    #[serde(default)]
    pub many: String,
    #[serde(default)]
    pub opens: Option<String>,
    #[serde(default)]
    pub set_at: Option<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub provides: Vec<String>,
    #[serde(default)]
    pub essential: bool,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub parts: Vec<PluginPart>,
    #[serde(default)]
    pub client: Vec<String>,
    #[serde(default, rename = "has_apply")]
    pub has_apply: bool,
    #[serde(default, rename = "has_inuse")]
    pub has_inuse: bool,
    #[serde(default, rename = "has_leave")]
    pub has_leave: bool,
    #[serde(default)]
    pub settings: Vec<PluginSetting>,
}

#[derive(Debug, Deserialize)]
struct PluginManifest {
    order: Vec<String>,
    plugin_count: usize,
    missing: Vec<String>,
    extra: Vec<String>,
    manifest_sha256: String,
}

#[derive(Debug, Deserialize)]
struct PluginDoc {
    manifest: PluginManifest,
    plugins: Vec<PluginDescriptor>,
}

fn doc() -> &'static PluginDoc {
    DOC.get_or_init(|| {
        serde_json::from_str(GOLDEN_JSON).expect("builtin plugins golden malformed")
    })
}

/// 全部插件描述符（golden 顺序 = `plugins/all/all.go` 聚合顺序）。
pub fn all_plugins() -> &'static [PluginDescriptor] {
    &doc().plugins
}

/// 上游聚合顺序。
pub fn expected_order() -> &'static [String] {
    &doc().manifest.order
}

/// 插件 id 集合。
pub fn expected_ids() -> HashSet<String> {
    doc().plugins.iter().map(|p| p.id.clone()).collect()
}

/// 按 id 取插件描述符。
pub fn by_id(id: &str) -> Option<&'static PluginDescriptor> {
    doc().plugins.iter().find(|p| p.id == id)
}

/// golden 声明的插件总数。
pub fn plugin_count() -> usize {
    doc().manifest.plugin_count
}

/// golden 中上游缺失的插件名（应为空）。
pub fn missing_plugins() -> Vec<String> {
    doc().manifest.missing.clone()
}

/// golden 中额外出现的插件名（应为空）。
pub fn extra_plugins() -> Vec<String> {
    doc().manifest.extra.clone()
}

/// 内嵌 golden 的 manifest SHA-256（hex）。
pub fn golden_sha256() -> String {
    doc().manifest.manifest_sha256.clone()
}

/// 把描述符转成运行时清单：Apply 回调登记该插件声明的部件（模拟其扩展点键集）。
pub fn to_manifests() -> Vec<Manifest> {
    doc()
        .plugins
        .iter()
        .map(|p| {
            let parts: Vec<Part> = p
                .parts
                .iter()
                .map(|pt| Part {
                    slot: pt.slot.clone(),
                    key: pt.key.clone(),
                })
                .collect();
            let part_clone = parts.clone();
            Manifest {
                id: p.id.clone(),
                api: p.api.clone(),
                name: p.name.clone(),
                sub: p.sub.clone(),
                requires: p.requires.clone(),
                provides: p.provides.clone(),
                essential: p.essential,
                optional: p.optional,
                parts: parts,
                defaults: BTreeMap::new(),
                schema: None,
                apply: Some(std::sync::Arc::new(move |ctx| {
                    for pt in &part_clone {
                        ctx.contribute(pt.slot.clone(), pt.key.clone());
                    }
                    Ok(())
                })),
                in_use: None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::pluginrt::runtime::{CORE, Runtime};

    const EXPECTED_IDS: [&str; 15] = [
        "budget", "gateway", "groups", "library", "middleware", "otel", "redact",
        "rotation", "routing", "search", "sessions", "skydive", "tools", "usage",
        "warmups",
    ];

    #[test]
    fn golden_has_exactly_fifteen_plugins() {
        assert_eq!(all_plugins().len(), 15);
        assert_eq!(doc().manifest.plugin_count, 15);
        assert!(doc().manifest.missing.is_empty());
        assert!(doc().manifest.extra.is_empty());
    }

    #[test]
    fn ids_match_expected_set() {
        let ids = expected_ids();
        for id in EXPECTED_IDS {
            assert!(ids.contains(id), "{id} missing");
        }
        assert_eq!(ids.len(), 15);
    }

    #[test]
    fn order_matches_all_go_aggregation() {
        assert_eq!(expected_order(), &EXPECTED_IDS.map(|s| s.to_string()));
    }

    #[test]
    fn descriptors_have_required_fields() {
        for p in all_plugins() {
            assert!(!p.id.is_empty());
            assert!(!p.api.is_empty());
            assert!(!p.name.is_empty());
        }
    }

    #[test]
    fn known_requires_match_source() {
        let gateway = by_id("gateway").expect("gateway");
        assert_eq!(gateway.requires, vec!["window", "gateway"]);
        assert!(gateway.essential);
        assert_eq!(
            gateway.parts,
            vec![PluginPart {
                slot: "nav.page".into(),
                key: "gateway".into()
            }]
        );

        let skydive = by_id("skydive").expect("skydive");
        assert!(skydive.optional);
        assert!(skydive.has_leave);
        assert_eq!(skydive.requires, vec!["window", "settings", "gateway"]);

        let budget = by_id("budget").expect("budget");
        assert_eq!(budget.requires, vec!["settings", "gateway"]);
        assert!(budget.has_apply);
    }

    #[test]
    fn gateway_settings_declared() {
        let gateway = by_id("gateway").expect("gateway");
        let calls = gateway.settings.iter().find(|s| s.key == "callsPage").expect("callsPage");
        assert_eq!(calls.kind, "integer");
        assert_eq!(calls.enum_, vec!["10", "20", "50", "100"]);
        assert_eq!(calls.default, Some(Value::from(20)));
    }

    #[test]
    fn end_to_end_register_all_then_reverse_unload_zero_residue() {
        let manifests = to_manifests();
        let rt = Runtime::new(manifests);
        let initial = rt.services_snapshot();
        for core in CORE {
            assert!(initial.contains_key(core));
        }

        let mut on: BTreeMap<String, bool> = BTreeMap::new();
        for p in all_plugins() {
            on.insert(p.id.clone(), true);
        }
        rt.reconcile(&on, &BTreeMap::new());

        // 全部应用成功
        for p in all_plugins() {
            assert!(rt.active(&p.id), "{} should be active", p.id);
        }
        // 模拟注册没有提供额外服务，部件已登记
        let statuses = rt.statuses();
        assert_eq!(statuses.len(), 15);
        assert!(rt.applied_order().len() == 15);

        // 逆序卸载
        rt.stop();
        assert!(rt.applied_order().is_empty());
        let after = rt.services_snapshot();
        assert_eq!(
            after.len(),
            initial.len(),
            "no orphan services after stop"
        );
        for core in CORE {
            assert_eq!(after.get(core), initial.get(core));
        }
        for s in rt.statuses() {
            assert!(
                s.parts.is_empty(),
                "no orphan parts left for {}",
                s.id
            );
        }
    }

    #[test]
    fn reverse_reconcile_unload_leaves_no_orphan() {
        let manifests = to_manifests();
        let rt = Runtime::new(manifests);
        let initial = rt.services_snapshot();

        let mut on: BTreeMap<String, bool> = BTreeMap::new();
        for p in all_plugins() {
            on.insert(p.id.clone(), true);
        }
        rt.reconcile(&on, &BTreeMap::new());
        assert_eq!(rt.applied_order().len(), 15);

        // 按 golden 逆序逐个下线
        let mut off: BTreeMap<String, bool> = on.clone();
        for id in expected_order().iter().rev() {
            off.insert(id.clone(), false);
            rt.reconcile(&off, &BTreeMap::new());
        }
        assert!(rt.applied_order().is_empty());
        let after = rt.services_snapshot();
        assert_eq!(after, initial);
    }

    #[test]
    fn optional_plugin_not_on_by_default() {
        let skydive = by_id("skydive").expect("skydive");
        assert!(skydive.optional);
        assert!(!skydive.essential);
    }

    #[test]
    fn all_declare_host_api() {
        for p in all_plugins() {
            assert_eq!(p.api, "^1");
        }
    }

    #[test]
    fn all_requires_resolve_to_core_services() {
        let core: std::collections::HashSet<&str> = CORE.iter().copied().collect();
        for p in all_plugins() {
            for req in &p.requires {
                assert!(core.contains(req.as_str()), "{} requires unknown {req}", p.id);
            }
        }
    }

    #[test]
    fn declared_settings_count() {
        let total: usize = all_plugins().iter().map(|p| p.settings.len()).sum();
        assert_eq!(total, 2, "gateway callsPage + library hide");
    }

    #[test]
    fn to_manifests_preserve_count_and_order() {
        let manifests = to_manifests();
        assert_eq!(manifests.len(), 15);
        for (m, expected) in manifests.iter().zip(expected_order().iter()) {
            assert_eq!(&m.id, expected);
        }
    }

    #[test]
    fn manifest_accessors_empty_gap() {
        assert_eq!(plugin_count(), 15);
        assert!(missing_plugins().is_empty());
        assert!(extra_plugins().is_empty());
        assert!(!golden_sha256().is_empty());
    }
}
