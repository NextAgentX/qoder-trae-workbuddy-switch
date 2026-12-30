//! 插件 settings 的配置 schema 与字段校验（移植上游 `internal/pluginrt/schema.go`）。
//!
//! 上游用 Go 反射读取 settings 结构体标签；Rust 侧以 `Schema`/`Property` 数据模型承载
//! 同样的类型、枚举、上下界与默认值，校验规则逐字对齐上游 `Property.value`。
//! 未在上游 schema 中建模的关键字（如嵌套对象引用、依赖条件）不在本子集内，见 HANDOFF。

use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

fn default_object() -> String {
    "object".to_string()
}

/// 一个 setting 的类型（对应上游 `Property.Type`）。
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub enum ValueKind {
    #[serde(rename = "boolean")]
    Boolean,
    #[serde(rename = "integer")]
    Integer,
    #[serde(rename = "number")]
    Number,
    #[serde(rename = "string")]
    String,
}

impl ValueKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ValueKind::Boolean => "boolean",
            ValueKind::Integer => "integer",
            ValueKind::Number => "number",
            ValueKind::String => "string",
        }
    }
}

/// 一个 setting 声明（对应上游 `Property`）。
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Property {
    #[serde(rename = "type")]
    pub kind: ValueKind,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, rename = "enum")]
    pub enum_: Vec<Value>,
    #[serde(default)]
    pub minimum: Option<f64>,
    #[serde(default)]
    pub maximum: Option<f64>,
    #[serde(default)]
    pub default: Option<Value>,
}

/// settings 的对象 schema（对应上游 `Schema`）。
#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct Schema {
    #[serde(rename = "type", default = "default_object")]
    pub typ: String,
    #[serde(default)]
    pub properties: BTreeMap<String, Property>,
    #[serde(default, rename = "x-order")]
    pub order: Vec<String>,
}

impl Schema {
    /// 校验并把 `config` 转成 schema 声明的类型；返回规范化后的 map。
    ///
    /// 未知 key、类型不符、越界、整数出现小数、枚举不匹配都返回带 key 路径的错误，
    /// 与上游 `Schema.Validate` / `Property.value` 一致。
    pub fn validate(&self, config: &Map<String, Value>) -> Result<Map<String, Value>, String> {
        let mut out: Map<String, Value> = Map::new();
        for (k, v) in config {
            let prop = self
                .properties
                .get(k)
                .ok_or_else(|| format!("no setting {k:?}"))?;
            let coerced = prop.value(v).map_err(|e| format!("{k}: {e}"))?;
            out.insert(k.clone(), coerced);
        }
        Ok(out)
    }
}

impl Property {
    /// 把输入值规范化为该 setting 的类型（对应上游 `Property.value`）。
    pub fn value(&self, v: &Value) -> Result<Value, String> {
        let out: Value = match self.kind {
            ValueKind::Boolean => match v {
                Value::Bool(b) => Value::Bool(*b),
                other => return Err(format!("{other} is not true or false")),
            },
            ValueKind::String => match v {
                Value::String(s) => Value::String(s.clone()),
                other => return Err(format!("{other} is not text")),
            },
            ValueKind::Integer | ValueKind::Number => {
                let f = match number_as_f64(v) {
                    Some(f) => f,
                    None => return Err(format!("{v} is not a number")),
                };
                if !f.is_finite() {
                    return Err(format!("{v} is not a number"));
                }
                if let Some(min) = self.minimum {
                    if f < min {
                        return Err(format!("{v} is out of range"));
                    }
                }
                if let Some(max) = self.maximum {
                    if f > max {
                        return Err(format!("{v} is out of range"));
                    }
                }
                if self.kind == ValueKind::Integer {
                    if (f.fract()).abs() != 0.0 {
                        return Err(format!("{v} is not a whole number"));
                    }
                    Value::from(f as i64)
                } else {
                    Value::from(f)
                }
            }
        };
        if !self.enum_.is_empty() && !self.enum_.contains(&out) {
            return Err(format!("{v} is not one of {:?}", self.enum_));
        }
        Ok(out)
    }
}

fn number_as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Schema {
        Schema {
            typ: "object".into(),
            properties: BTreeMap::from([
                (
                    "page".into(),
                    Property {
                        kind: ValueKind::Integer,
                        title: "Rows at a time".into(),
                        description: String::new(),
                        enum_: vec![json!(10), json!(20), json!(50)],
                        minimum: None,
                        maximum: None,
                        default: Some(json!(20)),
                    },
                ),
                (
                    "ratio".into(),
                    Property {
                        kind: ValueKind::Number,
                        title: "Ratio".into(),
                        description: String::new(),
                        enum_: vec![],
                        minimum: Some(0.0),
                        maximum: Some(1.0),
                        default: Some(json!(0.5)),
                    },
                ),
                (
                    "shown".into(),
                    Property {
                        kind: ValueKind::Boolean,
                        title: "Shown".into(),
                        description: String::new(),
                        enum_: vec![],
                        minimum: None,
                        maximum: None,
                        default: Some(json!(false)),
                    },
                ),
                (
                    "name".into(),
                    Property {
                        kind: ValueKind::String,
                        title: "Name".into(),
                        description: String::new(),
                        enum_: vec![],
                        minimum: None,
                        maximum: None,
                        default: Some(json!("x")),
                    },
                ),
            ]),
            order: vec!["page".into(), "ratio".into(), "shown".into(), "name".into()],
        }
    }

    #[test]
    fn good_values_coerced() {
        let s = sample();
        let mut cfg = Map::new();
        cfg.insert("page".into(), json!(50));
        cfg.insert("ratio".into(), json!(1));
        cfg.insert("shown".into(), json!(true));
        cfg.insert("name".into(), json!("y"));
        let out = s.validate(&cfg).expect("good config");
        assert_eq!(out.get("page"), Some(&json!(50)));
        assert_eq!(out.get("ratio"), Some(&json!(1.0)));
        assert_eq!(out.get("shown"), Some(&json!(true)));
        assert_eq!(out.get("name"), Some(&json!("y")));
    }

    #[test]
    fn rejects_unknown_key() {
        let s = sample();
        let mut cfg = Map::new();
        cfg.insert("other".into(), json!(1));
        let err = s.validate(&cfg).expect_err("unknown key refused");
        assert!(err.contains("no setting"));
    }

    #[test]
    fn rejects_integer_decimal() {
        let s = sample();
        let mut cfg = Map::new();
        cfg.insert("page".into(), json!(20.5));
        let err = s.validate(&cfg).expect_err("decimal integer refused");
        assert!(err.contains("whole number"));
    }

    #[test]
    fn rejects_enum_violation() {
        let s = sample();
        let mut cfg = Map::new();
        cfg.insert("page".into(), json!(30));
        let err = s.validate(&cfg).expect_err("enum refused");
        assert!(err.contains("not one of"));
    }

    #[test]
    fn rejects_out_of_range() {
        let s = sample();
        let mut cfg = Map::new();
        cfg.insert("ratio".into(), json!(2.0));
        let err = s.validate(&cfg).expect_err("range refused");
        assert!(err.contains("out of range"));
    }

    #[test]
    fn rejects_wrong_type() {
        let s = sample();
        let cases: Vec<(&str, Value)> = vec![
            ("page", json!("20")),
            ("ratio", json!("high")),
            ("shown", json!("yes")),
            ("name", json!(1)),
        ];
        for (k, v) in cases {
            let mut cfg = Map::new();
            cfg.insert(k.into(), v);
            assert!(s.validate(&cfg).is_err(), "{k} should be refused");
        }
    }

    #[test]
    fn rejects_non_finite_number() {
        let s = sample();
        // serde_json 无法直接表达 NaN；字符串无法解析为有限数也应拒绝
        let mut cfg = Map::new();
        cfg.insert("ratio".into(), json!("not-a-number"));
        assert!(s.validate(&cfg).is_err());
    }

    #[test]
    fn empty_config_validates_empty() {
        let s = sample();
        let out = s.validate(&Map::new()).expect("empty ok");
        assert!(out.is_empty());
    }

    #[test]
    fn number_accepts_float() {
        let s = sample();
        let mut cfg = Map::new();
        cfg.insert("ratio".into(), json!(0.25));
        let out = s.validate(&cfg).expect("float ok");
        assert_eq!(out.get("ratio"), Some(&json!(0.25)));
    }

    #[test]
    fn min_max_boundaries_are_inclusive() {
        let s = sample();
        for edge in [json!(0.0), json!(1.0)] {
            let mut cfg = Map::new();
            cfg.insert("ratio".into(), edge.clone());
            assert!(s.validate(&cfg).is_ok(), "boundary {edge} accepted");
        }
    }

    #[test]
    fn boolean_rejects_number() {
        let s = sample();
        let mut cfg = Map::new();
        cfg.insert("shown".into(), json!(1));
        assert!(s.validate(&cfg).is_err());
    }

    #[test]
    fn string_rejects_number() {
        let s = sample();
        let mut cfg = Map::new();
        cfg.insert("name".into(), json!(42));
        assert!(s.validate(&cfg).is_err());
    }

    #[test]
    fn enum_string_match() {
        let p = Property {
            kind: ValueKind::String,
            title: "pick".into(),
            description: String::new(),
            enum_: vec![json!("a"), json!("b")],
            minimum: None,
            maximum: None,
            default: None,
        };
        assert!(p.value(&json!("a")).is_ok());
        assert!(p.value(&json!("c")).is_err());
        assert!(p.value(&json!(1)).is_err());
    }

    #[test]
    fn missing_optional_key_is_ok() {
        let s = sample();
        let mut cfg = Map::new();
        cfg.insert("name".into(), json!("only"));
        let out = s.validate(&cfg).expect("one key ok");
        assert_eq!(out.len(), 1);
    }
}
