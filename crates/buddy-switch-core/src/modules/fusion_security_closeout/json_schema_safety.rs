//! JSON Schema draft 方言与循环 `$ref` 防护（COMP-07 验收第 2 条）。
//!
//! 移植对齐上游 Magpie fork `third_party/jsonschema`（santhosh-tekuri/jsonschema/v6 v6.0.3）的
//! `$ref` 解析语义，但在上游 Go 编译器之外提供**有界、防栈溢出/防内存膨胀**的纯 Rust 实现：
//!
//! - [`resolve_schema_bounded`]：内部 RFC 6901 指针展开，引用链 / 树深 / 步数 / 输出节点四重预算；
//! - [`check_schema_safety`]：只做安全分析（是否存在循环引用、闭包规模、最大引用深度），不展开炸弹；
//! - [`validate_instance_bounded`]：对带循环 `$ref` 的递归 Schema 直接校验有限 JSON 实例，
//!   实例树有限则自然终止，纯自环不动点按无约束 vacuously 通过，绝不死循环/爆栈。
//!
//! 外部（非 `#` 开头）`$ref` URL 默认拒绝，不发起任何网络请求（杜绝 SSRF 与不可控外部循环）。

use serde_json::Value;
use std::collections::HashSet;
use std::fmt;

/// 安全分析 / 有界校验过程中的错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaSafetyError {
    /// 同一规范指针在尚未展开完成的路径上再次出现（纯引用链成环）。
    CycleDetected { pointer: String },
    /// 递归深度超过硬上限（保护 Rust 调用栈）。
    MaxDepthExceeded { limit: usize },
    /// 解析 / 校验步数或输出节点预算耗尽（防指数级 DAG 炸弹与 OOM）。
    NodeBudgetExceeded { budget: usize },
    /// RFC 6901 指针无法定位到节点（越界下标 / 缺失键）。
    BadPointer { pointer: String },
    /// 外部 `$ref`（非本地 `#` 指针）：默认拒绝，不联网解析。
    IoOrRefusedExternal { reference: String },
    /// 实例未通过某条关键字约束。
    ValidationFailed { instance_path: String, rule: String },
}

impl fmt::Display for SchemaSafetyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SchemaSafetyError::CycleDetected { pointer } => {
                write!(f, "schema $ref cycle detected at pointer: {pointer}")
            }
            SchemaSafetyError::MaxDepthExceeded { limit } => {
                write!(f, "schema recursion depth exceeds hard limit {limit}")
            }
            SchemaSafetyError::NodeBudgetExceeded { budget } => {
                write!(f, "schema budget exhausted (limit {budget})")
            }
            SchemaSafetyError::BadPointer { pointer } => {
                write!(f, "bad JSON pointer: {pointer}")
            }
            SchemaSafetyError::IoOrRefusedExternal { reference } => {
                write!(f, "external $ref refused (offline): {reference}")
            }
            SchemaSafetyError::ValidationFailed { instance_path, rule } => {
                write!(f, "instance at {instance_path} failed rule: {rule}")
            }
        }
    }
}

impl std::error::Error for SchemaSafetyError {}

/// 有界解析 / 校验的预算上限。所有默认值保证恶意样本毫秒级返回、不爆栈、不吃大内存。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemaSafetyPolicy {
    /// 单条 `$ref` 引用链最大深度。
    pub max_ref_chain_depth: usize,
    /// Schema 树递归深度硬上限（64 层普通栈帧远低于 8MB 栈空间）。
    pub max_recursive_depth: usize,
    /// 解析访问的总步数预算。
    pub max_node_steps: usize,
    /// 展开结果 JSON 节点总数上限（防指数级 DAG 展开内存膨胀）。
    pub max_output_nodes: usize,
    /// 实例校验步数预算。
    pub max_validation_steps: usize,
}

impl Default for SchemaSafetyPolicy {
    fn default() -> Self {
        Self {
            max_ref_chain_depth: 32,
            max_recursive_depth: 64,
            max_node_steps: 20_000,
            max_output_nodes: 4_096,
            max_validation_steps: 50_000,
        }
    }
}

/// 安全分析报告（供跨层入口序列化为 JSON）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct SchemaSafetyReport {
    pub has_ref_cycle: bool,
    pub cycle_pointers: Vec<String>,
    pub max_ref_depth: usize,
    pub estimated_expanded_nodes: usize,
    pub safe: bool,
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------
// RFC 6901 本地指针解析
// ---------------------------------------------------------------------------

fn unescape_segment(seg: &str) -> String {
    // RFC 6901：先解 ~1 → /，再解 ~0 → ~（顺序不可反）。
    seg.replace("~1", "/").replace("~0", "~")
}

/// 解析本地 JSON Pointer（`""`、`#/a/b`、`~0`/`~1`、数组下标）。
/// 非 `#` 开头视为外部引用，返回 [`SchemaSafetyError::IoOrRefusedExternal`]。
pub fn resolve_pointer<'a>(
    root: &'a Value,
    pointer: &str,
) -> Result<Option<&'a Value>, SchemaSafetyError> {
    let Some(local) = pointer.strip_prefix('#') else {
        return Err(SchemaSafetyError::IoOrRefusedExternal {
            reference: pointer.to_string(),
        });
    };
    if local.is_empty() {
        return Ok(Some(root));
    }
    let mut cur = root;
    for seg in local.split('/').skip(1) {
        let key = unescape_segment(seg);
        match cur {
            Value::Object(map) => {
                cur = match map.get(&key) {
                    Some(v) => v,
                    None => return Ok(None),
                };
            }
            Value::Array(items) => {
                let idx: usize = match key.parse() {
                    Ok(i) => i,
                    Err(_) => return Err(SchemaSafetyError::BadPointer { pointer: pointer.to_string() }),
                };
                cur = match items.get(idx) {
                    Some(v) => v,
                    None => return Ok(None),
                };
            }
            _ => return Ok(None),
        }
    }
    Ok(Some(cur))
}

// ---------------------------------------------------------------------------
// 安全分析：循环引用 / 闭包规模 / 最大引用深度（不展开炸弹）
// ---------------------------------------------------------------------------

struct AnalyzeCtx {
    policy: SchemaSafetyPolicy,
    visited: HashSet<String>,
    active: Vec<String>,
    cycles: Vec<String>,
    max_ref_depth: usize,
    steps: usize,
}

fn analyze(
    schema: &Value,
    root: &Value,
    pointer: &str,
    depth: usize,
    ctx: &mut AnalyzeCtx,
) -> Result<usize, SchemaSafetyError> {
    ctx.steps += 1;
    if ctx.steps > ctx.policy.max_node_steps {
        return Err(SchemaSafetyError::NodeBudgetExceeded {
            budget: ctx.policy.max_node_steps,
        });
    }
    if depth > ctx.policy.max_recursive_depth {
        return Err(SchemaSafetyError::MaxDepthExceeded {
            limit: ctx.policy.max_recursive_depth,
        });
    }

    let Some(obj) = schema.as_object() else {
        return Ok(1);
    };

    // 环检测必须在 visited 去重短路之前完成（自环/互环要能被识别）。
    if let Some(r#ref) = obj.get("$ref").and_then(|v| v.as_str()) {
        let depth_now = ctx.active.len();
        ctx.max_ref_depth = ctx.max_ref_depth.max(depth_now);
        if depth_now >= ctx.policy.max_ref_chain_depth {
            return Err(SchemaSafetyError::CycleDetected {
                pointer: r#ref.to_string(),
            });
        }
        if ctx.active.iter().any(|p| p == r#ref) {
            if !ctx.cycles.iter().any(|p| p == r#ref) {
                ctx.cycles.push(r#ref.to_string());
            }
            return Ok(1);
        }
        let target = match resolve_pointer(root, r#ref)? {
            Some(v) => v,
            None => {
                return Err(SchemaSafetyError::BadPointer {
                    pointer: r#ref.to_string(),
                })
            }
        };
        ctx.active.push(r#ref.to_string());
        let n = analyze(target, root, r#ref, depth + 1, ctx);
        ctx.active.pop();
        return n;
    }

    if !ctx.visited.insert(pointer.to_string()) {
        return Ok(1);
    }

    let mut total = 1usize;
    for (_k, v) in obj {
        total += analyze(v, root, &format!("{pointer}/{_k}"), depth + 1, ctx)?;
    }
    Ok(total)
}

/// 对 Schema 做纯内存安全分析：循环引用、引用链深度、闭包节点估计。
/// 不做实例校验，不展开 `$ref` 图，保证对任意输入快速返回。
pub fn check_schema_safety_raw(
    schema: &Value,
    policy: SchemaSafetyPolicy,
) -> Result<SchemaSafetyReport, SchemaSafetyError> {
    let mut ctx = AnalyzeCtx {
        policy,
        visited: HashSet::new(),
        active: Vec::new(),
        cycles: Vec::new(),
        max_ref_depth: 0,
        steps: 0,
    };
    let nodes = analyze(schema, schema, "#", 0, &mut ctx)?;
    let safe = ctx.cycles.is_empty();
    Ok(SchemaSafetyReport {
        has_ref_cycle: !ctx.cycles.is_empty(),
        cycle_pointers: ctx.cycles,
        max_ref_depth: ctx.max_ref_depth,
        estimated_expanded_nodes: nodes,
        safe,
        error: None,
    })
}

// ---------------------------------------------------------------------------
// 有界 `$ref` 展开（带节点预算的克隆展开）
// ---------------------------------------------------------------------------

/// 把 Schema 内的本地 `$ref` 有界展开为克隆 Value；循环引用 / 预算超限返回错误。
pub fn resolve_schema_bounded(
    schema: &Value,
    policy: SchemaSafetyPolicy,
) -> Result<Value, SchemaSafetyError> {
    let mut steps = 0usize;
    let mut out_nodes = 0usize;
    let mut active: Vec<String> = Vec::new();

    fn expand(
        schema: &Value,
        root: &Value,
        policy: &SchemaSafetyPolicy,
        active: &mut Vec<String>,
        steps: &mut usize,
        out_nodes: &mut usize,
    ) -> Result<Value, SchemaSafetyError> {
        *steps += 1;
        if *steps > policy.max_node_steps {
            return Err(SchemaSafetyError::NodeBudgetExceeded {
                budget: policy.max_node_steps,
            });
        }
        *out_nodes += 1;
        if *out_nodes > policy.max_output_nodes {
            return Err(SchemaSafetyError::NodeBudgetExceeded {
                budget: policy.max_output_nodes,
            });
        }
        let Some(obj) = schema.as_object() else {
            return Ok(schema.clone());
        };
        if let Some(r#ref) = obj.get("$ref").and_then(|v| v.as_str()) {
            if active.iter().any(|p| p == r#ref) {
                return Err(SchemaSafetyError::CycleDetected {
                    pointer: r#ref.to_string(),
                });
            }
            let target = match resolve_pointer(root, r#ref)? {
                Some(v) => v,
                None => {
                    return Err(SchemaSafetyError::BadPointer {
                        pointer: r#ref.to_string(),
                    })
                }
            };
            active.push(r#ref.to_string());
            let out = expand(target, root, policy, active, steps, out_nodes);
            active.pop();
            return out;
        }
        let mut map = serde_json::Map::new();
        for (k, v) in obj {
            map.insert(k.clone(), expand(v, root, policy, active, steps, out_nodes)?);
        }
        Ok(Value::Object(map))
    }

    expand(schema, schema, &policy, &mut active, &mut steps, &mut out_nodes)
}

// ---------------------------------------------------------------------------
// 实例有界校验（递归 Schema 合法 + 炸弹拦截）
// ---------------------------------------------------------------------------

fn as_integer(n: &serde_json::Number) -> Option<i64> {
    if let Some(i) = n.as_i64() {
        return Some(i);
    }
    if let Some(u) = n.as_u64() {
        return i64::try_from(u).ok();
    }
    let f = n.as_f64()?;
    if f.fract() == 0.0 {
        Some(f as i64)
    } else {
        None
    }
}

fn type_matches(expected: &str, instance: &Value) -> bool {
    match expected {
        "object" => instance.is_object(),
        "array" => instance.is_array(),
        "string" => instance.is_string(),
        "number" => instance.is_number(),
        "integer" => instance.as_number().and_then(as_integer).is_some(),
        "boolean" => instance.is_boolean(),
        "null" => instance.is_null(),
        _ => true,
    }
}

struct ValidateCtx {
    policy: SchemaSafetyPolicy,
    steps: usize,
    memo: HashSet<(String, String)>,
    active_refs: Vec<String>,
}

fn fail(inst_path: &str, rule: &str) -> Result<(), SchemaSafetyError> {
    Err(SchemaSafetyError::ValidationFailed {
        instance_path: inst_path.to_string(),
        rule: rule.to_string(),
    })
}

fn validate(
    schema: &Value,
    root: &Value,
    instance: &Value,
    schema_ptr: &str,
    inst_ptr: &str,
    depth: usize,
    ctx: &mut ValidateCtx,
) -> Result<(), SchemaSafetyError> {
    ctx.steps += 1;
    if ctx.steps > ctx.policy.max_validation_steps {
        return Err(SchemaSafetyError::NodeBudgetExceeded {
            budget: ctx.policy.max_validation_steps,
        });
    }
    if depth > ctx.policy.max_recursive_depth {
        return Err(SchemaSafetyError::MaxDepthExceeded {
            limit: ctx.policy.max_recursive_depth,
        });
    }
    let memo_key = (schema_ptr.to_string(), inst_ptr.to_string());
    if !ctx.memo.insert(memo_key) {
        return Ok(());
    }

    let Some(obj) = schema.as_object() else {
        return Ok(());
    };

    // $ref：递归 Schema 合法展开；纯自环（实例位置未推进）按无约束通过。
    if let Some(r#ref) = obj.get("$ref").and_then(|v| v.as_str()) {
        let target = match resolve_pointer(root, r#ref)? {
            Some(v) => v,
            None => {
                return Err(SchemaSafetyError::BadPointer {
                    pointer: r#ref.to_string(),
                })
            }
        };
        if let Some(prev) = ctx.active_refs.iter().position(|p| p == r#ref) {
            // 同一条引用链上再次进入：若实例位置没有推进，视为不动点（vacuously true）。
            if ctx.active_refs.len() - prev > 1 || instance.is_null() {
                return Ok(());
            }
        }
        ctx.active_refs.push(r#ref.to_string());
        let r = validate(target, root, instance, r#ref, inst_ptr, depth + 1, ctx);
        ctx.active_refs.pop();
        return r;
    }

    if let Some(types) = obj.get("type") {
        let ok = match types {
            Value::String(t) => type_matches(t, instance),
            Value::Array(arr) => arr.iter().any(|t| t.as_str().map(|s| type_matches(s, instance)).unwrap_or(true)),
            _ => true,
        };
        if !ok {
            return fail(inst_ptr, "type");
        }
    }

    if let Some(vals) = obj.get("enum") {
        let in_enum = vals.as_array().map(|arr| arr.iter().any(|v| v == instance)).unwrap_or(false);
        if !in_enum {
            return fail(inst_ptr, "enum");
        }
    }

    if let Some(props) = obj.get("properties").and_then(|v| v.as_object()) {
        if let Some(map) = instance.as_object() {
            for (key, subschema) in props {
                if let Some(child) = map.get(key) {
                    let child_ptr = format!("{inst_ptr}/{key}");
                    validate(subschema, root, child, &format!("{schema_ptr}/properties/{key}"), &child_ptr, depth + 1, ctx)?;
                }
            }
        }
    }

    if let Some(required) = obj.get("required").and_then(|v| v.as_array()) {
        if let Some(map) = instance.as_object() {
            for key in required.iter().filter_map(|k| k.as_str()) {
                if !map.contains_key(key) {
                    return fail(inst_ptr, "required");
                }
            }
        }
    }

    if let Some(items) = obj.get("items") {
        if let Some(arr) = instance.as_array() {
            if items.is_object() {
                for (i, child) in arr.iter().enumerate() {
                    let child_ptr = format!("{inst_ptr}/{i}");
                    validate(items, root, child, &format!("{schema_ptr}/items"), &child_ptr, depth + 1, ctx)?;
                }
            } else if let Some(tuple) = items.as_array() {
                for (i, child) in arr.iter().enumerate() {
                    let subschema = tuple.get(i).cloned().unwrap_or(Value::Object(Default::default()));
                    let child_ptr = format!("{inst_ptr}/{i}");
                    validate(&subschema, root, child, &format!("{schema_ptr}/items/{i}"), &child_ptr, depth + 1, ctx)?;
                }
            }
        }
    }

    if let Some(addl) = obj.get("additionalProperties") {
        if let Some(map) = instance.as_object() {
            let props: HashSet<&str> = obj
                .get("properties")
                .and_then(|v| v.as_object())
                .map(|p| p.keys().map(|k| k.as_str()).collect())
                .unwrap_or_default();
            for (key, child) in map {
                if props.contains(key.as_str()) {
                    continue;
                }
                let child_ptr = format!("{inst_ptr}/{key}");
                match addl {
                    Value::Bool(false) => return fail(&child_ptr, "additionalProperties"),
                    Value::Object(_) => {
                        validate(addl, root, child, &format!("{schema_ptr}/additionalProperties"), &child_ptr, depth + 1, ctx)?;
                    }
                    _ => {}
                }
            }
        }
    }

    for key in ["allOf", "anyOf", "oneOf"] {
        if let Some(branches) = obj.get(key).and_then(|v| v.as_array()) {
            match key {
                "allOf" => {
                    for (i, b) in branches.iter().enumerate() {
                        validate(b, root, instance, &format!("{schema_ptr}/{key}/{i}"), inst_ptr, depth + 1, ctx)?;
                    }
                }
                "anyOf" => {
                    let mut one_ok = false;
                    for (i, b) in branches.iter().enumerate() {
                        if validate(b, root, instance, &format!("{schema_ptr}/{key}/{i}"), inst_ptr, depth + 1, ctx).is_ok() {
                            one_ok = true;
                            break;
                        }
                    }
                    if !one_ok {
                        return fail(inst_ptr, "anyOf");
                    }
                }
                "oneOf" => {
                    let mut ok_count = 0;
                    for (i, b) in branches.iter().enumerate() {
                        if validate(b, root, instance, &format!("{schema_ptr}/{key}/{i}"), inst_ptr, depth + 1, ctx).is_ok() {
                            ok_count += 1;
                        }
                    }
                    if ok_count != 1 {
                        return fail(inst_ptr, "oneOf");
                    }
                }
                _ => unreachable!(),
            }
        }
    }

    if let Some(min) = obj.get("minimum").and_then(|v| v.as_f64()) {
        if let Some(n) = instance.as_f64() {
            if n < min {
                return fail(inst_ptr, "minimum");
            }
        }
    }
    if let Some(max) = obj.get("maximum").and_then(|v| v.as_f64()) {
        if let Some(n) = instance.as_f64() {
            if n > max {
                return fail(inst_ptr, "maximum");
            }
        }
    }
    if let Some(min_len) = obj.get("minLength").and_then(|v| v.as_u64()) {
        if let Some(s) = instance.as_str() {
            if s.chars().count() < min_len as usize {
                return fail(inst_ptr, "minLength");
            }
        }
    }
    if let Some(max_len) = obj.get("maxLength").and_then(|v| v.as_u64()) {
        if let Some(s) = instance.as_str() {
            if s.chars().count() > max_len as usize {
                return fail(inst_ptr, "maxLength");
            }
        }
    }

    Ok(())
}

/// 对有限 JSON 实例跑有界校验；递归 Schema 合法，炸弹被预算拦截。
pub fn validate_instance_bounded(
    schema: &Value,
    instance: &Value,
    policy: SchemaSafetyPolicy,
) -> Result<(), SchemaSafetyError> {
    let mut ctx = ValidateCtx {
        policy,
        steps: 0,
        memo: HashSet::new(),
        active_refs: Vec::new(),
    };
    validate(schema, schema, instance, "#", "", 0, &mut ctx)
}

// ---------------------------------------------------------------------------
// 跨层入口纯函数（MainAgent 包装 Tauri / server `/api`）
// ---------------------------------------------------------------------------

const MAX_SCHEMA_INPUT_BYTES: usize = 2 * 1024 * 1024;

/// 跨层入口：输入 JSON Schema 字符串（≤2MB），返回安全分析 JSON。纯内存、零 IO、默认预算毫秒级返回。
///
/// 返回字段：`ok`、`hasRefCycle`、`cyclePointers`、`maxRefDepth`、`estimatedExpandedNodes`、
/// `safe`、`error`。
pub fn schema_safety_check(schema_json: Option<String>) -> serde_json::Value {
    let Some(raw) = schema_json.filter(|s| !s.is_empty()) else {
        return serde_json::json!({"ok": false, "error": "schema input missing"});
    };
    if raw.len() > MAX_SCHEMA_INPUT_BYTES {
        return serde_json::json!({"ok": false, "error": "schema too large"});
    }
    let schema: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => return serde_json::json!({"ok": false, "error": format!("invalid json: {e}")}),
    };
    match check_schema_safety_raw(&schema, SchemaSafetyPolicy::default()) {
        Ok(report) => serde_json::json!({
            "ok": true,
            "hasRefCycle": report.has_ref_cycle,
            "cyclePointers": report.cycle_pointers,
            "maxRefDepth": report.max_ref_depth,
            "estimatedExpandedNodes": report.estimated_expanded_nodes,
            "safe": report.safe,
            "error": report.error,
        }),
        Err(e) => serde_json::json!({
            "ok": false,
            "hasRefCycle": matches!(e, SchemaSafetyError::CycleDetected { .. }),
            "cyclePointers": Vec::<String>::new(),
            "maxRefDepth": 0,
            "estimatedExpandedNodes": 0,
            "safe": false,
            "error": e.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests;
