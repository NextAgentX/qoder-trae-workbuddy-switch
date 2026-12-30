//! `json_schema_safety` 单测：循环 $ref、指针、有界校验、内存/栈安全。

use super::*;
use serde_json::json;

#[cfg(windows)]
mod win_mem {
    use std::ffi::c_void;

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "psapi")]
    extern "system" {
        fn GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
    }

    pub fn read_ws_bytes() -> Option<u64> {
        let mut pmc = ProcessMemoryCounters {
            cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
            page_fault_count: 0,
            peak_working_set_size: 0,
            working_set_size: 0,
            quota_peak_paged_pool_usage: 0,
            quota_paged_pool_usage: 0,
            quota_peak_non_paged_pool_usage: 0,
            quota_non_paged_pool_usage: 0,
            pagefile_usage: 0,
            peak_pagefile_usage: 0,
        };
        let ok = unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut pmc,
                std::mem::size_of::<ProcessMemoryCounters>() as u32,
            )
        };
        if ok == 0 {
            None
        } else {
            Some(pmc.working_set_size as u64)
        }
    }
}

#[cfg(not(windows))]
fn read_ws_bytes() -> Option<u64> {
    None
}

#[cfg(windows)]
fn read_ws_bytes() -> Option<u64> {
    win_mem::read_ws_bytes()
}

#[test]
fn schema_self_ref_cycle_detected() {
    let schema = json!({"$ref": "#"});
    let report = check_schema_safety_raw(&schema, SchemaSafetyPolicy::default()).unwrap();
    assert!(report.has_ref_cycle);
    assert!(report.safe == false);
}

#[test]
fn schema_mutual_ref_cycle_detected() {
    let schema = json!({
        "$ref": "#/$defs/b",
        "$defs": {
            "a": {"$ref": "#/$defs/b"},
            "b": {"$ref": "#/$defs/a"}
        }
    });
    let report = check_schema_safety_raw(&schema, SchemaSafetyPolicy::default()).unwrap();
    assert!(report.has_ref_cycle);
    assert!(!report.cycle_pointers.is_empty());
}

#[test]
fn schema_external_ref_refused() {
    let schema = json!({"$ref": "https://example.com/schema.json"});
    let err = check_schema_safety_raw(&schema, SchemaSafetyPolicy::default()).unwrap_err();
    assert!(matches!(err, SchemaSafetyError::IoOrRefusedExternal { .. }));
}

#[test]
fn resolve_pointer_unescaped_segments() {
    let schema = json!({"a/b": {"c~d": 42}});
    let v = resolve_pointer(&schema, "#/a~1b/c~0d").unwrap().unwrap();
    assert_eq!(v, &json!(42));
    assert!(resolve_pointer(&schema, "#/missing").unwrap().is_none());
}

#[test]
fn validator_type_required_properties_ok() {
    let schema = json!({
        "type": "object",
        "properties": {"name": {"type": "string"}, "age": {"type": "integer"}},
        "required": ["name"]
    });
    let instance = json!({"name": "Ada", "age": 37});
    assert!(validate_instance_bounded(&schema, &instance, SchemaSafetyPolicy::default()).is_ok());
}

#[test]
fn validator_type_mismatch_fails() {
    let schema = json!({"type": "object", "properties": {"age": {"type": "integer"}}});
    let instance = json!({"age": "thirty"});
    let err = validate_instance_bounded(&schema, &instance, SchemaSafetyPolicy::default()).unwrap_err();
    match err {
        SchemaSafetyError::ValidationFailed { instance_path, rule } => {
            assert_eq!(instance_path, "/age");
            assert_eq!(rule, "type");
        }
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn validator_items_schema_array() {
    let schema = json!({"type": "array", "items": {"type": "integer"}});
    assert!(validate_instance_bounded(&schema, &json!([1, 2, 3]), SchemaSafetyPolicy::default()).is_ok());
    assert!(validate_instance_bounded(&schema, &json!([1, "x"]), SchemaSafetyPolicy::default()).is_err());
}

#[test]
fn validator_items_tuple() {
    let schema = json!({"items": [{"type": "string"}, {"type": "integer"}]});
    assert!(validate_instance_bounded(&schema, &json!(["a", 2]), SchemaSafetyPolicy::default()).is_ok());
    assert!(validate_instance_bounded(&schema, &json!([1, 2]), SchemaSafetyPolicy::default()).is_err());
}

#[test]
fn validator_additional_properties_false() {
    let schema = json!({
        "type": "object",
        "properties": {"a": {"type": "string"}},
        "additionalProperties": false
    });
    assert!(validate_instance_bounded(&schema, &json!({"a": "x"}), SchemaSafetyPolicy::default()).is_ok());
    assert!(validate_instance_bounded(&schema, &json!({"a": "x", "b": 1}), SchemaSafetyPolicy::default()).is_err());
}

#[test]
fn validator_all_of() {
    let schema = json!({"allOf": [{"type": "integer"}, {"minimum": 10}]});
    assert!(validate_instance_bounded(&schema, &json!(11), SchemaSafetyPolicy::default()).is_ok());
    assert!(validate_instance_bounded(&schema, &json!(5), SchemaSafetyPolicy::default()).is_err());
}

#[test]
fn validator_any_of() {
    let schema = json!({"anyOf": [{"type": "string"}, {"type": "integer"}]});
    assert!(validate_instance_bounded(&schema, &json!("s"), SchemaSafetyPolicy::default()).is_ok());
    assert!(validate_instance_bounded(&schema, &json!(true), SchemaSafetyPolicy::default()).is_err());
}

#[test]
fn validator_one_of() {
    let schema = json!({"oneOf": [{"type": "string"}, {"type": "integer"}]});
    assert!(validate_instance_bounded(&schema, &json!("s"), SchemaSafetyPolicy::default()).is_ok());
    // 同时匹配两个分支不合法：本实现类型互斥，布尔值不匹配任何一个。
    assert!(validate_instance_bounded(&schema, &json!(true), SchemaSafetyPolicy::default()).is_err());
}

#[test]
fn validator_enum() {
    let schema = json!({"enum": ["a", "b", 1]});
    assert!(validate_instance_bounded(&schema, &json!("b"), SchemaSafetyPolicy::default()).is_ok());
    assert!(validate_instance_bounded(&schema, &json!("z"), SchemaSafetyPolicy::default()).is_err());
}

#[test]
fn validator_length_bounds() {
    let schema = json!({"type": "string", "minLength": 2, "maxLength": 4});
    assert!(validate_instance_bounded(&schema, &json!("abc"), SchemaSafetyPolicy::default()).is_ok());
    assert!(validate_instance_bounded(&schema, &json!("a"), SchemaSafetyPolicy::default()).is_err());
    assert!(validate_instance_bounded(&schema, &json!("abcde"), SchemaSafetyPolicy::default()).is_err());
}

#[test]
fn validator_number_bounds() {
    let schema = json!({"type": "number", "minimum": 0, "maximum": 100});
    assert!(validate_instance_bounded(&schema, &json!(50.5), SchemaSafetyPolicy::default()).is_ok());
    assert!(validate_instance_bounded(&schema, &json!(-1), SchemaSafetyPolicy::default()).is_err());
}

#[test]
fn validator_recursive_link_schema_ok() {
    let schema = json!({
        "type": "object",
        "properties": {
            "value": {"type": "integer"},
            "next": {"$ref": "#"}
        },
        "required": ["value"]
    });
    let instance = json!({"value": 1, "next": {"value": 2, "next": {"value": 3}}});
    assert!(validate_instance_bounded(&schema, &instance, SchemaSafetyPolicy::default()).is_ok());
}

#[test]
fn validator_recursive_bad_leaf_reports_path() {
    let schema = json!({
        "type": "object",
        "properties": {
            "value": {"type": "integer"},
            "next": {"$ref": "#"}
        },
        "required": ["value"]
    });
    let instance = json!({"value": 1, "next": {"value": "not-an-int"}});
    let err = validate_instance_bounded(&schema, &instance, SchemaSafetyPolicy::default()).unwrap_err();
    match err {
        SchemaSafetyError::ValidationFailed { instance_path, rule } => {
            assert_eq!(instance_path, "/next/value");
            assert_eq!(rule, "type");
        }
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn validator_pure_self_ref_vacuous() {
    // 纯 $ref 自环、无任何兄弟约束：不动点按无约束通过，不死循环。
    let schema = json!({"$ref": "#"});
    let instance = json!({"anything": [1, 2, 3]});
    assert!(validate_instance_bounded(&schema, &instance, SchemaSafetyPolicy::default()).is_ok());
}

#[test]
fn resolve_schema_bounded_happy() {
    let schema = json!({
        "properties": {
            "id": {"type": "string"},
            "parent": {"$ref": "#/properties/id"}
        }
    });
    let out = resolve_schema_bounded(&schema, SchemaSafetyPolicy::default()).unwrap();
    assert!(out.get("properties").is_some());
}

#[test]
fn schema_dag_ref_budget_intercepted() {
    // 5000 个属性各自 ref 到同一共享子树：朴素逐点克隆会复制出上万节点；输出节点预算必须拦截。
    let shared = json!({"type": "object", "properties": {"a": {"type": "string"}, "b": {"type": "integer"}}});
    let mut props = serde_json::Map::new();
    for i in 0..5_000 {
        props.insert(format!("p{i}"), json!({"$ref": "#/defs/shared"}));
    }
    let schema = json!({"defs": {"shared": shared}, "properties": props});
    let err = resolve_schema_bounded(&schema, SchemaSafetyPolicy::default()).unwrap_err();
    assert!(matches!(err, SchemaSafetyError::NodeBudgetExceeded { .. }));
}

#[test]
fn schema_cycle_graph_20k_nodes() {
    // 20k 节点环图：递归深度被 64 帧硬上限结构化拦截，绝不栈溢出 / OOM。
    let n = 20_000usize;
    let mut defs = serde_json::Map::new();
    for i in 0..n {
        let next = if i + 1 < n { format!("#/$defs/n{}", i + 1) } else { "#/$defs/n0".to_string() };
        defs.insert(format!("n{i}"), json!({"$ref": next}));
    }
    let schema = json!({"$ref": "#/$defs/n0", "$defs": defs});
    match check_schema_safety_raw(&schema, SchemaSafetyPolicy::default()) {
        Ok(report) => assert!(report.has_ref_cycle),
        Err(SchemaSafetyError::MaxDepthExceeded { .. })
        | Err(SchemaSafetyError::CycleDetected { .. }) => {}
        Err(other) => panic!("unexpected bounded error: {other}"),
    }
}

#[test]
fn schema_safety_memory_delta_under_limit() {
    let baseline = read_ws_bytes();
    let start = std::time::Instant::now();

    let pure_self = json!({"$ref": "#"});
    let mutual = json!({
        "$ref": "#/$defs/b",
        "$defs": {"a": {"$ref": "#/$defs/b"}, "b": {"$ref": "#/$defs/a"}}
    });
    let mut defs = serde_json::Map::new();
    for i in 0..2_000usize {
        let next = if i + 1 < 2_000 { format!("#/$defs/n{}", i + 1) } else { "#/$defs/n0".to_string() };
        defs.insert(format!("n{i}"), json!({"$ref": next}));
    }
    let cycle_graph = json!({"$ref": "#/$defs/n0", "$defs": defs});

    for _ in 0..100 {
        let _ = check_schema_safety_raw(&pure_self, SchemaSafetyPolicy::default());
        let _ = check_schema_safety_raw(&mutual, SchemaSafetyPolicy::default());
        let _ = check_schema_safety_raw(&cycle_graph, SchemaSafetyPolicy::default());
        let _ = validate_instance_bounded(&pure_self, &json!(1), SchemaSafetyPolicy::default());
        let _ = resolve_schema_bounded(&pure_self, SchemaSafetyPolicy::default());
    }

    let elapsed = start.elapsed();
    if let Some(after) = read_ws_bytes() {
        if let Some(before) = baseline {
            let delta = after.saturating_sub(before);
            let delta_mb = delta as f64 / 1024.0 / 1024.0;
            println!(
                "memory probe: baseline={:.2} MiB after={:.2} MiB delta={:.2} MiB elapsed={:?}",
                before as f64 / 1024.0 / 1024.0,
                after as f64 / 1024.0 / 1024.0,
                delta_mb,
                elapsed
            );
            // 远低于验收的 5GB；这里断言 < 64 MiB。
            assert!(delta < 64 * 1024 * 1024, "memory delta {delta} bytes");
        }
    } else {
        println!("memory probe: WorkingSet 不可读（非 Windows），跳过 RSS 断言");
    }
    assert!(elapsed.as_secs() < 5, "elapsed {elapsed:?}");
}

#[test]
fn serde_json_deep_nesting_string_rejected() {
    // serde_json 默认 recursion limit 128：20 000 层嵌套字符串应解析失败，不会栈溢出。
    let mut s = String::from("{\"a\": ");
    for _ in 0..20_000 {
        s.push('[');
    }
    s.push_str("1");
    for _ in 0..20_000 {
        s.push(']');
    }
    s.push('}');
    let parsed: Result<Value, _> = serde_json::from_str(&s);
    assert!(parsed.is_err());
}

#[test]
fn schema_safety_check_entry_missing_invalid_too_large() {
    let missing = schema_safety_check(None);
    assert_eq!(missing["ok"], false);

    let invalid = schema_safety_check(Some("{not json".to_string()));
    assert_eq!(invalid["ok"], false);

    let too_large = schema_safety_check(Some("x".repeat(2 * 1024 * 1024 + 1)));
    assert_eq!(too_large["ok"], false);
    assert_eq!(too_large["error"], "schema too large");

    let cycle = schema_safety_check(Some(json!({"$ref": "#"}).to_string()));
    assert_eq!(cycle["ok"], true);
    assert_eq!(cycle["hasRefCycle"], true);
}
