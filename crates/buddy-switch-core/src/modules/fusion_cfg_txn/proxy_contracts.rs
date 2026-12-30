//! COMP-14 代理契约收口（CC-PRX-01 / CC-PRX-10 / CC-PRX-14 / CC-PRX-29 纯函数）。
//!
//! 本模块不启动服务、不发网络请求，只提供：
//! - 策略名 / 参数归一化（CC-PRX-14）；
//! - 代理服务生命周期状态机（CC-PRX-01）；
//! - 聚合网关模型 id 前缀合并（CC-PRX-10）；
//! - 本机管理端口回环 SSRF 判定（CC-PRX-29）。

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::modules::fusion_proxy_hardening::ip::{classify, parse_host_literal, AddressClass};

// ---------------------------------------------------------------------------
// CC-PRX-14 策略命名 / 参数映射
// ---------------------------------------------------------------------------

/// 归一化上游 / 外部传入的策略别名到本仓网关规范策略名。
///
/// 规范名与 `crates/buddy-switch-gateway/src/sources/routing.rs` 解析表对齐：
/// `order` / `rotate` / `usage` / `pace` / `weight` / `fast` / `cheap` / `drain` /
/// `pace_drain`。未识别别名返回 `None`（调用方按默认 `order` 处理，不要静默猜错）。
pub fn map_proxy_strategy_name(input: &str) -> Option<&'static str> {
    let normalized = input.trim().to_lowercase();
    match normalized.as_str() {
        "" => None,
        "order" | "ordered" | "顺序" => Some("order"),
        "rotate" | "round-robin" | "round_robin" | "rr" | "roundrobin" | "轮询" => Some("rotate"),
        "usage" | "least-used" | "least_used" | "lru" | "least-recently-used" => Some("usage"),
        "pace" => Some("pace"),
        "weight" | "weighted" | "weighted-rotation" | "加权" => Some("weight"),
        "fast" | "fastest" | "latency" => Some("fast"),
        "cheap" | "cheapest" | "cheap-price" => Some("cheap"),
        "drain" => Some("drain"),
        "pace-drain" | "pace_drain" => Some("pace_drain"),
        _ => None,
    }
}

/// 归一化策略参数：保留受支持的数值字段（`weight` / `pace`），剔除未知字段。
///
/// - `weight`：u32，默认 1，夹在 `1..=100`；
/// - `pace`：f64，非负；
/// - 其他键一律丢弃，避免外部未受信参数透传到选号器。
pub fn normalize_strategy_params(params: &Value) -> Value {
    let obj = match params.as_object() {
        Some(o) => o,
        None => return serde_json::json!({}),
    };

    let mut out = serde_json::Map::new();
    if let Some(weight) = obj.get("weight").and_then(|w| w.as_u64().or_else(|| w.as_f64().map(|f| f as u64))) {
        let w = weight.clamp(1, 100) as u64;
        out.insert("weight".to_string(), Value::from(w));
    }
    if let Some(pace) = obj.get("pace").and_then(|p| p.as_f64()) {
        if pace >= 0.0 {
            out.insert("pace".to_string(), Value::from(pace));
        }
    }
    Value::Object(out)
}

// ---------------------------------------------------------------------------
// CC-PRX-01 服务生命周期状态机
// ---------------------------------------------------------------------------

/// 代理服务生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServeState {
    /// 未运行。
    Stopped,
    /// 启动中。
    Starting,
    /// 运行中。
    Running,
    /// 重载配置中。
    Reloading,
    /// 停止中。
    Stopping,
    /// 启动 / 重载失败。
    Failed,
}

/// 生命周期事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServeEvent {
    /// 请求启动。
    Start,
    /// 启动完成（监听就绪）。
    Started,
    /// 请求重载配置。
    Reload,
    /// 重载成功（激活配置版本 +1）。
    ReloadSucceeded,
    /// 重载失败（激活配置版本保持不变）。
    ReloadFailed,
    /// 请求停止。
    Stop,
    /// 已停止。
    Stopped,
    /// 启动失败，携带脱敏原因。
    StartFailed(String),
}

/// 状态机非法转移错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServeFsmError {
    pub code: &'static str,
    pub message: String,
}

impl ServeFsmError {
    fn illegal(state: ServeState, event: &str) -> Self {
        Self {
            code: "illegal_transition",
            message: format!("状态 {:?} 不能接受事件 {event}", state),
        }
    }
}

impl std::fmt::Display for ServeFsmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}]: {}", self.code, self.message)
    }
}

impl std::error::Error for ServeFsmError {}

/// 服务生命周期 FSM。纯内存状态，不持有锁；调用方在自己的同步域内调用。
#[derive(Debug, Clone)]
pub struct ServeLifecycleFsm {
    state: ServeState,
    active_config_revision: u64,
    last_error: Option<String>,
}

impl Default for ServeLifecycleFsm {
    fn default() -> Self {
        Self::new()
    }
}

impl ServeLifecycleFsm {
    pub fn new() -> Self {
        Self {
            state: ServeState::Stopped,
            active_config_revision: 0,
            last_error: None,
        }
    }

    pub fn state(&self) -> ServeState {
        self.state
    }

    /// 当前激活的配置版本号（仅在重载成功时递增）。
    pub fn active_config_revision(&self) -> u64 {
        self.active_config_revision
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// 应用一个事件；非法转移不修改当前状态。
    pub fn apply(&mut self, event: ServeEvent) -> Result<(), ServeFsmError> {
        let next = match (self.state, &event) {
            (ServeState::Stopped, ServeEvent::Start) => ServeState::Starting,
            (ServeState::Starting, ServeEvent::Started) => ServeState::Running,
            (ServeState::Starting, ServeEvent::StartFailed(_)) => ServeState::Failed,
            (ServeState::Starting, ServeEvent::Stop) => ServeState::Stopping,
            (ServeState::Running, ServeEvent::Reload) => ServeState::Reloading,
            (ServeState::Running, ServeEvent::Stop) => ServeState::Stopping,
            (ServeState::Reloading, ServeEvent::ReloadSucceeded) => ServeState::Running,
            (ServeState::Reloading, ServeEvent::ReloadFailed) => ServeState::Running,
            (ServeState::Reloading, ServeEvent::Stop) => ServeState::Stopping,
            (ServeState::Stopping, ServeEvent::Stopped) => ServeState::Stopped,
            (ServeState::Failed, ServeEvent::Start) => ServeState::Starting,
            (state, ev) => return Err(ServeFsmError::illegal(state, event_name(ev))),
        };

        match event {
            ServeEvent::ReloadSucceeded => self.active_config_revision = self.active_config_revision.saturating_add(1),
            ServeEvent::ReloadFailed | ServeEvent::Reload => {}
            ServeEvent::StartFailed(reason) => self.last_error = Some(reason),
            _ => self.last_error = None,
        }
        self.state = next;
        Ok(())
    }
}

fn event_name(ev: &ServeEvent) -> &'static str {
    match ev {
        ServeEvent::Start => "Start",
        ServeEvent::Started => "Started",
        ServeEvent::Reload => "Reload",
        ServeEvent::ReloadSucceeded => "ReloadSucceeded",
        ServeEvent::ReloadFailed => "ReloadFailed",
        ServeEvent::Stop => "Stop",
        ServeEvent::Stopped => "Stopped",
        ServeEvent::StartFailed(_) => "StartFailed",
    }
}

// ---------------------------------------------------------------------------
// CC-PRX-10 聚合模型 id 前缀合并
// ---------------------------------------------------------------------------

/// 聚合网关成员。
#[derive(Debug, Clone)]
pub struct AggMember {
    /// 成员标识（参与前缀编码）。
    pub member_id: String,
    /// 是否启用；禁用成员的模型不进入聚合结果。
    pub enabled: bool,
    /// 成员名下的模型记录（至少含 `id` / `name`）。
    pub models: Vec<Value>,
}

/// 聚合合并回执。
#[derive(Debug, Clone, Default)]
pub struct AggregateReport {
    /// 合并后的模型记录（按成员、按原顺序）。
    pub models: Vec<Value>,
    /// 成员 → 其模型 id 前缀。
    pub member_prefixes: BTreeMap<String, String>,
    /// id 冲突数（保留先出现的条目）。
    pub conflicts: usize,
    /// 被跳过的禁用成员数。
    pub disabled_skipped: usize,
}

/// 合并多成员模型到聚合列表。
///
/// 前缀规则（对齐上游 4.6 聚合手册）：
/// - `default_member` 成员的模型保留**无前缀** id；
/// - 其他启用成员的模型 id 编码为 `ccs-<member>/<model>`；
///   `agy_separator = true` 时使用 AGY 风格 `ccs-<member>--<model>`；
/// - 禁用成员不贡献模型，计入 `disabled_skipped`；
/// - 前缀 id 冲突时保留先出现的条目，`conflicts` 计数。
pub fn merge_aggregate_models(
    members: &[AggMember],
    default_member: Option<&str>,
    agy_separator: bool,
) -> AggregateReport {
    let mut report = AggregateReport::default();
    let mut seen: BTreeSet<String> = BTreeSet::new();

    for member in members {
        if !member.enabled {
            report.disabled_skipped += 1;
            continue;
        }
        let is_default = default_member == Some(member.member_id.as_str());
        let separator = if agy_separator { "--" } else { "/" };
        let prefix = if is_default {
            String::new()
        } else {
            format!("ccs-{}{}", member.member_id, separator)
        };
        if !prefix.is_empty() {
            report
                .member_prefixes
                .insert(member.member_id.clone(), prefix.clone());
        }

        for model in &member.models {
            let upstream_id = model.get("id").and_then(Value::as_str).unwrap_or_default();
            let prefixed = if is_default {
                upstream_id.to_string()
            } else {
                format!("{prefix}{upstream_id}")
            };

            if !seen.insert(prefixed.clone()) {
                report.conflicts += 1;
                continue;
            }

            let mut entry = model.clone();
            if let Some(obj) = entry.as_object_mut() {
                obj.insert("id".to_string(), Value::from(prefixed));
                obj.insert("member".to_string(), Value::from(member.member_id.clone()));
                if !upstream_id.is_empty() {
                    obj.insert("upstream_id".to_string(), Value::from(upstream_id));
                }
            }
            report.models.push(entry);
        }
    }

    report
}

// ---------------------------------------------------------------------------
// CC-PRX-29 本机管理端口回环守卫
// ---------------------------------------------------------------------------

/// 判断目标是否为「未鉴权请求不得转发到的本机管理端口回环目标」。
///
/// 返回 `true` 表示应当拒绝转发。规则：
/// - 调用方已鉴权 → 放行（返回 `false`）；
/// - 目标不是回环地址（localhost / 127.x / ::1 / ::ffff:127.0.0.1）→ 放行；
/// - 目标端口不在 `mgmt_ports` 内 → 放行；
/// - 其余（回环 + 管理端口 + 未鉴权）→ 拒绝。
pub fn is_management_loopback_target(
    target_host: &str,
    target_port: u16,
    mgmt_ports: &[u16],
    caller_authenticated: bool,
) -> bool {
    if caller_authenticated {
        return false;
    }
    if !is_loopback_host(target_host) {
        return false;
    }
    mgmt_ports.contains(&target_port)
}

fn is_loopback_host(host: &str) -> bool {
    let lower = host.trim().to_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") {
        return true;
    }
    match parse_host_literal(&lower) {
        Some(ip) => classify(&ip) == AddressClass::Loopback,
        None => false,
    }
}

/// 聚合合并 JSON 入口：供 Tauri / server 包装层调用。
///
/// - `members_json`：`[{ "member_id" | "id", "enabled", "models" }]` JSON 字符串。
/// - `opts_json`：可选选项 `{ "default_member": str, "agy_separator": bool }`。
pub fn merge_aggregate_models_json(
    members_json: Option<String>,
    opts_json: Option<String>,
) -> Result<Value, String> {
    let raw = members_json.ok_or_else(|| "缺少 members_json".to_string())?;
    let members_value: Value =
        serde_json::from_str(&raw).map_err(|e| format!("成员 JSON 解析失败: {e}"))?;
    let arr = members_value
        .as_array()
        .ok_or_else(|| "members_json 必须是数组".to_string())?;

    let mut members = Vec::with_capacity(arr.len());
    for item in arr {
        let member_id = item
            .get("member_id")
            .or_else(|| item.get("id"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let enabled = item
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let models = item
            .get("models")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        members.push(AggMember {
            member_id,
            enabled,
            models,
        });
    }

    let mut default_member: Option<String> = None;
    let mut agy_separator = false;
    if let Some(opts_raw) = opts_json {
        if !opts_raw.trim().is_empty() {
            let opts: Value =
                serde_json::from_str(&opts_raw).map_err(|e| format!("选项 JSON 解析失败: {e}"))?;
            default_member = opts
                .get("default_member")
                .and_then(Value::as_str)
                .map(str::to_string);
            agy_separator = opts
                .get("agy_separator")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        }
    }

    let report = merge_aggregate_models(&members, default_member.as_deref(), agy_separator);
    Ok(serde_json::json!({
        "models": report.models,
        "memberPrefixes": report.member_prefixes,
        "conflicts": report.conflicts,
        "disabledSkipped": report.disabled_skipped,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // ---- CC-PRX-14 策略命名 / 参数 ----

    #[test]
    fn strategy_name_mapping_aliases() {
        let cases = [
            ("order", Some("order")),
            ("ROUND-robin", Some("rotate")),
            ("round_robin", Some("rotate")),
            ("least-used", Some("usage")),
            ("lru", Some("usage")),
            ("pace", Some("pace")),
            ("weight", Some("weight")),
            ("weighted", Some("weight")),
            ("fastest", Some("fast")),
            ("latency", Some("fast")),
            ("cheapest", Some("cheap")),
            ("drain", Some("drain")),
            ("pace-drain", Some("pace_drain")),
            ("unknown-strategy", None),
            ("", None),
        ];
        for (input, expected) in cases {
            assert_eq!(map_proxy_strategy_name(input), expected, "输入: {input}");
        }
    }

    #[test]
    fn params_normalize_drops_unknown_fields() {
        let out = normalize_strategy_params(&json!({
            "weight": 60, "pace": 3.0, "noise": "x", "unrelated": 1
        }));
        assert_eq!(out["weight"], json!(60));
        assert_eq!(out["pace"], json!(3.0));
        assert!(out.get("noise").is_none());
        assert!(out.get("unrelated").is_none());

        let clamped = normalize_strategy_params(&json!({ "weight": 999 }));
        assert_eq!(clamped["weight"], json!(100));
    }

    // ---- CC-PRX-01 生命周期 FSM ----

    #[test]
    fn fsm_happy_path_and_revision_bump() {
        let mut fsm = ServeLifecycleFsm::new();
        assert_eq!(fsm.state(), ServeState::Stopped);
        fsm.apply(ServeEvent::Start).unwrap();
        assert_eq!(fsm.state(), ServeState::Starting);
        fsm.apply(ServeEvent::Started).unwrap();
        assert_eq!(fsm.state(), ServeState::Running);
        assert_eq!(fsm.active_config_revision(), 0);

        fsm.apply(ServeEvent::Reload).unwrap();
        assert_eq!(fsm.state(), ServeState::Reloading);
        fsm.apply(ServeEvent::ReloadSucceeded).unwrap();
        assert_eq!(fsm.state(), ServeState::Running);
        assert_eq!(fsm.active_config_revision(), 1);

        fsm.apply(ServeEvent::Reload).unwrap();
        fsm.apply(ServeEvent::ReloadFailed).unwrap();
        assert_eq!(fsm.state(), ServeState::Running);
        assert_eq!(fsm.active_config_revision(), 1);

        fsm.apply(ServeEvent::Stop).unwrap();
        assert_eq!(fsm.state(), ServeState::Stopping);
        fsm.apply(ServeEvent::Stopped).unwrap();
        assert_eq!(fsm.state(), ServeState::Stopped);
    }

    #[test]
    fn fsm_rejects_illegal_transitions_without_mutation() {
        let mut fsm = ServeLifecycleFsm::new();
        assert!(fsm.apply(ServeEvent::Started).is_err());
        assert_eq!(fsm.state(), ServeState::Stopped);
        assert!(fsm.apply(ServeEvent::Reload).is_err());
        assert!(fsm.apply(ServeEvent::Stop).is_err());

        fsm.apply(ServeEvent::Start).unwrap();
        assert!(fsm.apply(ServeEvent::Reload).is_err());

        fsm.apply(ServeEvent::StartFailed("boot".to_string())).unwrap();
        assert_eq!(fsm.state(), ServeState::Failed);
        assert_eq!(fsm.last_error(), Some("boot"));
        assert!(fsm.apply(ServeEvent::Reload).is_err());

        fsm.apply(ServeEvent::Start).unwrap();
        assert_eq!(fsm.state(), ServeState::Starting);
    }

    // ---- CC-PRX-10 聚合前缀 ----

    #[test]
    fn aggregate_prefixes_non_default_members() {
        let members = vec![
            AggMember {
                member_id: "m1".to_string(),
                enabled: true,
                models: vec![json!({"id": "a"}), json!({"id": "b"})],
            },
            AggMember {
                member_id: "m2".to_string(),
                enabled: true,
                models: vec![json!({"id": "c"})],
            },
            AggMember {
                member_id: "m3".to_string(),
                enabled: false,
                models: vec![json!({"id": "z"})],
            },
        ];
        let report = merge_aggregate_models(&members, Some("m1"), false);
        assert_eq!(report.models.len(), 3);
        assert_eq!(report.disabled_skipped, 1);
        let ids: Vec<&str> = report
            .models
            .iter()
            .filter_map(|m| m["id"].as_str())
            .collect();
        assert!(ids.contains(&"a"));
        assert!(ids.contains(&"b"));
        assert!(ids.contains(&"ccs-m2/c"));
        assert!(!ids.contains(&"z"));
    }

    #[test]
    fn aggregate_agy_separator_and_conflicts() {
        let members = vec![
            AggMember {
                member_id: "m2".to_string(),
                enabled: true,
                models: vec![json!({"id": "c"}), json!({"id": "c"})],
            },
        ];
        let report = merge_aggregate_models(&members, None, true);
        assert_eq!(report.models.len(), 1);
        assert_eq!(report.conflicts, 1);
        assert_eq!(report.models[0]["id"], json!("ccs-m2--c"));
    }

    // ---- CC-PRX-29 回环管理端口守卫 ----

    #[test]
    fn loopback_management_port_guard_matrix() {
        let mgmt = [9300u16];
        // 已鉴权放行。
        assert!(!is_management_loopback_target("127.0.0.1", 9300, &mgmt, true));
        // 公网放行。
        assert!(!is_management_loopback_target("8.8.8.8", 9300, &mgmt, false));
        // 回环但非管理端口放行。
        assert!(!is_management_loopback_target("127.0.0.1", 8080, &mgmt, false));
        // 未鉴权回环 + 管理端口拒绝。
        assert!(is_management_loopback_target("127.0.0.1", 9300, &mgmt, false));
        assert!(is_management_loopback_target("localhost", 9300, &mgmt, false));
        assert!(is_management_loopback_target("::1", 9300, &mgmt, false));
    }
}
