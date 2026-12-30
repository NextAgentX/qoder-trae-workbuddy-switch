//! 架构边界纯函数校验（上游 `TestPluginsImportOnlyCore` 精神）。
//!
//! 上游在测试里解析 Go 源码 import 列表，保证：核心包不 import 插件包，插件之间也不
//! 直接互相 import（只能通过 `Service` 通信）。本层把这条规则建模为对依赖边集合的纯函数，
//! 不读文件、不解析源码；输入边由调用方（或抽取脚本）从源码 import 表构造。

use std::collections::BTreeSet;

/// 一条依赖边：`source` 包引用了 `target` 包。包名约定：
/// - 核心包：`"core"`（或任何非 `plugins/` 前缀名）；
/// - 插件包：`"plugins/<name>"`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportEdge {
    pub source: String,
    pub target: String,
}

/// 一条边界违规。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub source: String,
    pub target: String,
    pub reason: &'static str,
}

const CORE_IMPORTS_PLUGIN: &str = "core never imports a plugin";
const PLUGIN_IMPORTS_PLUGIN: &str = "a plugin never imports another";

fn plugin_name(pkg: &str) -> Option<&str> {
    pkg.strip_prefix("plugins/")
}

/// 校验边集合，返回全部违规边（确定性排序）。
pub fn check_boundary(edges: &[ImportEdge]) -> Vec<Violation> {
    let mut violations: Vec<Violation> = Vec::new();
    for edge in edges {
        let Some(target_plugin) = plugin_name(&edge.target) else {
            continue; // 目标不是插件包，两条规则都不适用
        };
    match plugin_name(&edge.source) {
            None => violations.push(Violation {
                source: edge.source.clone(),
                target: edge.target.clone(),
                reason: CORE_IMPORTS_PLUGIN,
            }),
            Some(source_plugin) => {
                if source_plugin != target_plugin {
                    violations.push(Violation {
                        source: edge.source.clone(),
                        target: edge.target.clone(),
                        reason: PLUGIN_IMPORTS_PLUGIN,
                    });
                }
            }
        }
    }
    violations.sort_by(|a, b| {
        a.source
            .cmp(&b.source)
            .then(a.target.cmp(&b.target))
            .then(a.reason.cmp(&b.reason))
    });
    violations.dedup();
    violations
}

/// 聚合器（如 `plugins/all`）是否收集了全部插件：每个插件名都应出现在聚合引用集合中。
///
/// 返回未被聚合的插件名（排序）。
pub fn missing_in_aggregator(plugins: &[String], mentioned: &BTreeSet<String>) -> Vec<String> {
    plugins
        .iter()
        .filter(|p| !mentioned.contains(*p))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_importing_plugin_is_flagged() {
        let edges = vec![ImportEdge {
            source: "core".into(),
            target: "plugins/groups".into(),
        }];
        let v = check_boundary(&edges);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].reason, CORE_IMPORTS_PLUGIN);
    }

    #[test]
    fn plugin_importing_another_plugin_is_flagged() {
        let edges = vec![ImportEdge {
            source: "plugins/groups".into(),
            target: "plugins/otel".into(),
        }];
        let v = check_boundary(&edges);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].reason, PLUGIN_IMPORTS_PLUGIN);
    }

    #[test]
    fn self_import_is_allowed() {
        let edges = vec![ImportEdge {
            source: "plugins/groups".into(),
            target: "plugins/groups".into(),
        }];
        assert!(check_boundary(&edges).is_empty());
    }

    #[test]
    fn plugin_importing_core_is_allowed() {
        let edges = vec![ImportEdge {
            source: "plugins/groups".into(),
            target: "core".into(),
        }];
        assert!(check_boundary(&edges).is_empty());
    }

    #[test]
    fn core_importing_core_is_allowed() {
        let edges = vec![ImportEdge {
            source: "core/settings".into(),
            target: "core/gateway".into(),
        }];
        assert!(check_boundary(&edges).is_empty());
    }

    #[test]
    fn multiple_violations_collected_and_sorted() {
        let edges = vec![
            ImportEdge {
                source: "plugins/otel".into(),
                target: "plugins/groups".into(),
            },
            ImportEdge {
                source: "core".into(),
                target: "plugins/usage".into(),
            },
            ImportEdge {
                source: "plugins/groups".into(),
                target: "plugins/otel".into(),
            },
        ];
        let v = check_boundary(&edges);
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].source, "core");
        assert_eq!(v[1].source, "plugins/groups");
        assert_eq!(v[2].source, "plugins/otel");
    }

    #[test]
    fn duplicate_edges_are_deduplicated() {
        let edges = vec![
            ImportEdge {
                source: "core".into(),
                target: "plugins/x".into(),
            },
            ImportEdge {
                source: "core".into(),
                target: "plugins/x".into(),
            },
        ];
        assert_eq!(check_boundary(&edges).len(), 1);
    }

    #[test]
    fn aggregator_closure_reports_missing() {
        let plugins: Vec<String> = vec!["a".into(), "b".into(), "c".into()];
        let mut mentioned = BTreeSet::new();
        mentioned.insert("a".into());
        mentioned.insert("c".into());
        assert_eq!(missing_in_aggregator(&plugins, &mentioned), vec!["b".to_string()]);
    }

    #[test]
    fn core_importing_multiple_plugins_all_flagged() {
        let edges = vec![
            ImportEdge {
                source: "core".into(),
                target: "plugins/a".into(),
            },
            ImportEdge {
                source: "core".into(),
                target: "plugins/b".into(),
            },
        ];
        let v = check_boundary(&edges);
        assert_eq!(v.len(), 2);
        assert!(v.iter().all(|x| x.reason == CORE_IMPORTS_PLUGIN));
    }

    #[test]
    fn plugin_self_reference_does_not_leak_to_others() {
        let edges = vec![
            ImportEdge {
                source: "plugins/a".into(),
                target: "plugins/a".into(),
            },
            ImportEdge {
                source: "plugins/a".into(),
                target: "plugins/b".into(),
            },
        ];
        let v = check_boundary(&edges);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].target, "plugins/b");
    }
}
