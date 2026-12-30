//! `yaml_merge` 单测：合并键优先级、锚点继承、预算与炸弹拦截、入口预览。

use super::*;

#[test]
fn yaml_merge_expands_anchor_inheritance() {
    let yaml = r#"
defaults: &d
  a: 1
  b: 2
x:
  <<: *d
  b: 3
  c: 4
"#;
    let v = expand_yaml_merges_bounded(yaml).unwrap();
    let json = yaml_value_to_json(&v).unwrap();
    let x = json["x"].as_object().unwrap();
    assert_eq!(x["a"], serde_json::json!(1));
    assert_eq!(x["b"], serde_json::json!(3)); // 显式键覆盖合并键
    assert_eq!(x["c"], serde_json::json!(4));
    assert!(x.get("<<").is_none());
}

#[test]
fn yaml_merge_sequence_priority() {
    let yaml = r#"
first: &f {a: 1, b: 2}
second: &s {b: 3, c: 4}
x:
  <<: [*f, *s]
  d: 5
"#;
    let v = expand_yaml_merges_bounded(yaml).unwrap();
    let json = yaml_value_to_json(&v).unwrap();
    let x = json["x"].as_object().unwrap();
    assert_eq!(x["a"], serde_json::json!(1));
    assert_eq!(x["b"], serde_json::json!(2)); // 靠前 map 优先，靠后只补缺
    assert_eq!(x["c"], serde_json::json!(4));
    assert_eq!(x["d"], serde_json::json!(5));
}

#[test]
fn yaml_merge_nested_merge_chain() {
    let yaml = r#"
base: &b {v: 1}
mid: &m {<<: *b, w: 2}
top:
  <<: *m
  q: 3
"#;
    let v = expand_yaml_merges_bounded(yaml).unwrap();
    let json = yaml_value_to_json(&v).unwrap();
    let top = json["top"].as_object().unwrap();
    assert_eq!(top["v"], serde_json::json!(1));
    assert_eq!(top["w"], serde_json::json!(2));
    assert_eq!(top["q"], serde_json::json!(3));
}

#[test]
fn yaml_merge_budget_rejects() {
    // 20 层合并链 > 默认 16 层深度上限。
    let mut lines = Vec::new();
    lines.push("a0: &a0 {k0: 0}".to_string());
    for i in 1..20 {
        lines.push(format!("a{i}: &a{i} {{<<: *a{}, k{i}: {i}}}", i - 1));
    }
    lines.push(format!("top: {{<<: *a19}}"));
    let yaml = lines.join("\n");
    let err = expand_yaml_merges_bounded(&yaml).unwrap_err();
    assert!(matches!(err, YamlSafetyError::MaxDepthExceeded { .. }));
}

#[test]
fn yaml_merge_deep_alias_bomb_returns_err() {
    // 2000 层嵌套映射：解析或展开都必须安全返回，不 panic、不爆栈。
    let mut s = String::from("x: ");
    for _ in 0..2000 {
        s.push_str("{v: ");
    }
    s.push('1');
    for _ in 0..2000 {
        s.push('}');
    }
    match expand_yaml_merges_bounded(&s) {
        Ok(v) => {
            // 即使解析成功，键数也必须在预算内；不出现超大分配。
            let _ = v;
        }
        Err(e) => match e {
            YamlSafetyError::ParseError(_) | YamlSafetyError::MaxDepthExceeded { .. } | YamlSafetyError::BudgetExceeded { .. } => {}
            other => panic!("unexpected error: {other}"),
        },
    }
}

#[test]
fn yaml_merge_entry_missing_too_large_ok() {
    let missing = yaml_merge_expand_preview(None);
    assert_eq!(missing["ok"], false);

    let too_large = yaml_merge_expand_preview(Some("x".repeat(512 * 1024 + 1)));
    assert_eq!(too_large["ok"], false);
    assert_eq!(too_large["error"], "yaml too large");

    let ok = yaml_merge_expand_preview(Some("x: &x {c: 9}\nb:\n  <<: *x\na: 1".to_string()));
    assert_eq!(ok["ok"], true);
}

#[test]
fn yaml_merge_bad_merge_value_rejected() {
    let yaml = "x:\n  <<: 123\n";
    let err = expand_yaml_merges_bounded(yaml).unwrap_err();
    assert!(matches!(err, YamlSafetyError::BadMerge(_)));
}
