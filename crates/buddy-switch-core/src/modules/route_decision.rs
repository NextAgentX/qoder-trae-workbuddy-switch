//! 路由决策可解释台账（方向 C2）。
//!
//! 每次网关选号落一条 [`RouteDecision`]：traceId、模型、策略名、是否粘性、
//! 最终选中账号、候选快照（权重 / 是否排除 / 排除原因）、是否 failover。
//! 这样事后任意一条请求都能回答「为什么是这个号 / 为什么没用上那个号」，
//! #286 一类问题可以一眼归因。
//!
//! ## 落盘形状（已冻结，跨 lane 不得改名）
//!
//! 文件：`~/.buddy-switch/<scope>/route_decisions.jsonl`，每行一条 JSON：
//!
//! ```json
//! {
//!   "traceId": "…",
//!   "ts": 1781388000000,
//!   "model": "glm-5.2",
//!   "policy": "weighted",
//!   "sticky": true,
//!   "chosen": "cn-1",
//!   "candidates": [
//!     {"uid": "cn-1", "weight": 12.4, "excluded": false, "reason": null},
//!     {"uid": "cn-2", "weight": 8.1,  "excluded": true,  "reason": "cooling"}
//!   ],
//!   "failover": false
//! }
//! ```
//!
//! ## 环形保留
//!
//! 环形上限默认 [`DEFAULT_ROUTE_LOG_KEEP`]（200 条），设置键 `route_log_keep`
//! 由调用方从配置解析后传入；超限只保留最新的 `keep` 条。文件损坏的行读取时
//! 跳过，绝不让坏文件让整轮决策记录消失。
//!
//! ## 凭据红线
//!
//! 本模块只记录选号元数据（uid / 权重 / 原因），不接触凭据；任何诊断导出
//! 仍走 `backup::{CREDENTIAL_KEYS, contains_credential_key}` 剥除口径。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::modules::config as core_config;

/// 环形保留条数默认值。
pub const DEFAULT_ROUTE_LOG_KEEP: usize = 200;

/// 决策日志文件名。
pub const ROUTE_LOG_FILE_NAME: &str = "route_decisions.jsonl";

/// 排除 / 落选原因（机器可读码；文案由前端按当前语言渲染）。
///
/// 与既有 `pool/gate` / `exclusions` 的判定一一对应，新增原因必须在这里补一条，
/// 不要在调用方拼中文字符串落盘。
pub mod reason {
    /// 账号已不在账号库（删除残留）。
    pub const NOT_IN_STORE: &str = "not_in_store";
    /// 需重新登录（凭据失效 / 刷新失败）。
    pub const NEEDS_RELOGIN: &str = "needs_relogin";
    /// 账号级不健康（健康台账判定不可服务）。
    pub const UNHEALTHY: &str = "unhealthy";
    /// 该模型上有未到期的模型级冷却。
    pub const COOLING: &str = "cooling";
    /// 在途已满（并发闸上限）。
    pub const IN_FLIGHT_FULL: &str = "in_flight_full";
    /// 用户显式排除的账号。
    pub const EXCLUDED: &str = "excluded";
    /// 不在本 Key 的允许名单内。
    pub const ALLOWLIST_EXCLUDED: &str = "allowlist_excluded";
    /// 该账号不支持请求模型（无该模型能力）。
    pub const NO_MODEL: &str = "no_model";
    /// 域不匹配（Key 绑定域与账号域不同）。
    pub const REALM_MISMATCH: &str = "realm_mismatch";
}

/// 候选快照：一次选号中每个候选账号的可解释信息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionCandidate {
    /// 账号 uid。
    pub uid: String,
    /// 计算出的权重（与 `pool::pick::weight_of_model` 同口径）。
    pub weight: f64,
    /// 是否被硬约束排除（不可选）。
    pub excluded: bool,
    /// 排除原因（[`reason`] 常量之一）；`excluded == false` 时为 `None`（序列化为 `null`）。
    #[serde(default)]
    pub reason: Option<String>,
}

/// D3：模型主备回落记录（primary 遇可重试上游失败后改用 backup 的那一次回落）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFallback {
    /// 回落前的模型（裸名）；`None` = 未记录。
    #[serde(default)]
    pub from: Option<String>,
    /// 回落到的模型（裸名）。
    pub to: String,
    /// 触发原因：`status_<code>`（如 `status_503`）或 `transport`（连接 / 超时 / EOF 类传输错误）。
    pub reason: String,
}

/// C2：确定性规则命中记录（按 order 首条命中；未命中不产生条目）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleHit {
    /// 规则 id（`route_rules.json` 内声明）。
    pub id: String,
    /// 规则优先级（`order`）。
    pub order: i32,
}

/// WP-A：中间件链审计记录（只记字段路径，**不记值**）。
///
/// 形状对应 spec §3.1 `middleware: [{id, hook, ms, fields}]`；`fields` 为字段路径
/// （如 `messages[3].content`），不含任何正文 / 取值。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MiddlewareRecord {
    /// 中间件 id（kebab-case）。
    pub id: String,
    /// 钩子：`on_request` / `on_event` / `on_response`。
    pub hook: String,
    /// 本次调用耗时（毫秒）。
    pub ms: u64,
    /// 触达 / 改写的字段路径（不记值）。
    pub fields: Vec<String>,
}

/// WP-E：结构化故障转移事件（主号失败 → 换号 / 回落的一次尝试）。
///
/// 旧台账的布尔 `failover` 字段保留兼容；本结构承载逐次事件的明细。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailoverEvent {
    /// 转移前的目标（账号 uid / 模型裸名）；`None` = 未记录。
    #[serde(default)]
    pub from: Option<String>,
    /// 转移后的目标（账号 uid / 模型裸名）；`None` = 未记录。
    #[serde(default)]
    pub to: Option<String>,
    /// 触发原因：机器可读码（如 `quota_exhausted` / `rate_limited` / `auth` / `model_not_found`）。
    pub reason: String,
}

/// 一条路由决策记录（冻结结构，见模块头）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteDecision {
    /// 链路追踪 id（每次请求一个，uuid v4 或调用方生成）。
    pub trace_id: String,
    /// 决策时刻（毫秒，unix 时间戳）。
    pub ts: i64,
    /// 请求模型名（剥离 region 前缀后的裸名）。
    pub model: String,
    /// 选号策略名（`weighted` / `max_credits` / `random` / `sequential` / `pinned`）。
    pub policy: String,
    /// 是否命中会话粘性绑定。
    pub sticky: bool,
    /// 最终选中的账号 uid；选不出号时为 `None`（序列化为 `null`）。
    #[serde(default)]
    pub chosen: Option<String>,
    /// 候选快照（含被排除者，便于归因「为什么没用上」）。
    pub candidates: Vec<DecisionCandidate>,
    /// 是否触发了故障自动切换（failover）。
    ///
    /// 兼容契约：旧 bool 字段保留，wire key 仍为 `failover`；结构化明细走
    /// [`Self::failover_events`]（wire key `failoverEvents`）。两者**不互相覆盖**——
    /// 旧台账只有 `failover` 时 `failover_events` 读为空数组；新台账同时带两个键。
    pub failover: bool,
    /// 接入客户端绑定（统一网关 Key 上的 `client`，如 `claude-code` / `dsh`）；
    /// 无绑定或非统一入口为 `None`。`#[serde(default)]` ⇒ 旧台账缺字段按 `None` 读入。
    #[serde(default)]
    pub client: Option<String>,
    /// D3：本次决策是否发生了模型主备回落；`None` = 未回落。`#[serde(default)]` ⇒ 旧台账兼容。
    #[serde(default)]
    pub model_fallback: Option<ModelFallback>,
    /// C5：路由组 id（`route_groups.json` 解析命中）；未命中 = `None`。
    /// `#[serde(default)]` ⇒ 旧台账读入为 `None`；无值时序列化省略。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// C2：确定性规则命中（按 order 首条命中；未命中 = 空数组）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<RuleHit>,
    /// WP-A：中间件链审计记录（只记字段路径，不记值；未运行中间件 = 空数组）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub middleware: Vec<MiddlewareRecord>,
    /// C3：粘性原因（`cache-worth` / `cache-not-worth` / `ttl` / `unavailable`）；未记录 = `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sticky_reason: Option<String>,
    /// WP-B：隐私遮罩命中数；未运行遮罩 = `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub privacy_masked: Option<u32>,
    /// WP-E：结构化故障转移事件明细；未发生 = 空数组。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failover_events: Vec<FailoverEvent>,
}

/// 校验并规范化 scope 段，杜绝路径穿越（`..` / 绝对路径 / 分隔符）。
///
/// 合法段仅允许字母数字、`-`、`_`；其余一律回落 `default`，不把脏输入拼进路径。
fn sanitize_scope(scope: &str) -> &str {
    let ok = !scope.is_empty()
        && !scope.contains('/')
        && !scope.contains('\\')
        && !scope.contains("..")
        && scope
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then_some(scope).unwrap_or("default")
}

/// 解析决策日志文件路径：`~/.buddy-switch/<scope>/route_decisions.jsonl`。
pub fn decision_file(home: &Path, scope: &str) -> PathBuf {
    home.join(sanitize_scope(scope)).join(ROUTE_LOG_FILE_NAME)
}

/// 解析决策日志文件路径（默认 home 目录）。
pub fn decision_file_default(scope: &str) -> PathBuf {
    decision_file(&core_config::home_dir(), scope)
}

/// 环形保留条数解析：`override` 为空 / 0 时回落默认 [`DEFAULT_ROUTE_LOG_KEEP`]。
pub fn resolve_keep(override_keep: Option<usize>) -> usize {
    match override_keep {
        Some(keep) if keep > 0 => keep,
        _ => DEFAULT_ROUTE_LOG_KEEP,
    }
}

/// 路由决策环形台账（按 scope 一份文件，追加 + 环形裁剪）。
pub struct RouteDecisionLog {
    path: PathBuf,
    keep: usize,
}

impl RouteDecisionLog {
    /// 打开（或新建）指定路径的台账；`keep <= 0` 回落默认。
    pub fn new(path: PathBuf, keep: usize) -> Self {
        Self {
            path,
            keep: resolve_keep(Some(keep)),
        }
    }

    /// 默认 home + 默认保留条数。
    pub fn default_for_scope(scope: &str) -> Self {
        Self::new(decision_file_default(scope), DEFAULT_ROUTE_LOG_KEEP)
    }

    /// 台账文件路径。
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 环形保留条数。
    pub fn keep(&self) -> usize {
        self.keep
    }

    /// 读取台账内全部有效记录（按文件顺序，旧 → 新）。损坏行跳过。
    pub fn entries(&self) -> Vec<RouteDecision> {
        read_entries(&self.path)
    }

    /// 读取最近 `n` 条记录（旧 → 新；`n <= 0` 视为取全部）。
    pub fn read_last(&self, n: usize) -> Vec<RouteDecision> {
        let mut entries = self.entries();
        if n > 0 && entries.len() > n {
            entries.drain(..entries.len() - n);
        }
        entries
    }

    /// 追加一条决策并做环形裁剪。
    ///
    /// 写入纪律：先读现有有效行 → 追加 → 截断到 `keep` → 原子落盘；
    /// 目录缺失时先建目录。任何一步失败只返回 `Err`，不写半截文件。
    pub fn append(&self, record: RouteDecision) -> Result<(), String> {
        let mut entries = self.entries();
        entries.push(record);
        if entries.len() > self.keep {
            let drop = entries.len() - self.keep;
            entries.drain(..drop);
        }
        let mut lines = String::new();
        for entry in &entries {
            let line = serde_json::to_string(entry).map_err(|error| error.to_string())?;
            lines.push_str(&line);
            lines.push('\n');
        }
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        core_config::atomic_write(&self.path, &lines).map_err(|error| error.to_string())
    }
}

/// 从文件读取有效记录（损坏行跳过；文件不存在返回空）。
pub fn read_entries(path: &Path) -> Vec<RouteDecision> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str::<RouteDecision>(line).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// 测试互斥锁：本模块所有用例都写临时目录，互不影响；保留一把锁兜底，
    /// 避免未来用例误读同一文件。
    static LOCK: Mutex<()> = Mutex::new(());

    fn sample(trace: &str, chosen: Option<&str>) -> RouteDecision {
        RouteDecision {
            trace_id: trace.to_string(),
            ts: 1_781_388_000_000,
            model: "glm-5.2".to_string(),
            policy: "weighted".to_string(),
            sticky: true,
            chosen: chosen.map(str::to_string),
            candidates: vec![
                DecisionCandidate {
                    uid: "cn-1".to_string(),
                    weight: 12.4,
                    excluded: false,
                    reason: None,
                },
                DecisionCandidate {
                    uid: "cn-2".to_string(),
                    weight: 8.1,
                    excluded: true,
                    reason: Some(reason::COOLING.to_string()),
                },
            ],
            failover: false,
            client: None,
            model_fallback: None,
            group: None,
            rules: Vec::new(),
            middleware: Vec::new(),
            sticky_reason: None,
            privacy_masked: None,
            failover_events: Vec::new(),
        }
    }

    fn temp_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "buddy-switch-route-decision-{}-{}.jsonl",
            tag,
            uuid::Uuid::new_v4().simple()
        ))
    }

    #[test]
    fn record_round_trips_through_json() {
        let record = sample("trace-1", Some("cn-1"));
        let line = serde_json::to_string(&record).expect("serialize");
        let back: RouteDecision = serde_json::from_str(&line).expect("deserialize");
        assert_eq!(back, record);
        // 冻结字段名（camelCase）必须存在。
        let value: serde_json::Value = serde_json::from_str(&line).expect("value");
        for key in [
            "traceId",
            "ts",
            "model",
            "policy",
            "sticky",
            "chosen",
            "candidates",
            "failover",
        ] {
            assert!(value.get(key).is_some(), "缺冻结字段 {key}");
        }
        let cand = &value["candidates"][0];
        for key in ["uid", "weight", "excluded", "reason"] {
            assert!(cand.get(key).is_some(), "候选缺字段 {key}");
        }
    }

    #[test]
    fn append_then_read_last_returns_record() {
        let _guard = LOCK.lock().unwrap();
        let path = temp_path("append");
        let log = RouteDecisionLog::new(path.clone(), 200);
        log.append(sample("trace-a", Some("cn-1"))).expect("append");
        log.append(sample("trace-b", Some("cn-2"))).expect("append");

        let entries = log.read_last(10);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].trace_id, "trace-a");
        assert_eq!(entries[1].trace_id, "trace-b");

        let last = log.read_last(1);
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].trace_id, "trace-b");
    }

    #[test]
    fn ring_keeps_only_latest_keep_entries() {
        let _guard = LOCK.lock().unwrap();
        let path = temp_path("ring");
        let log = RouteDecisionLog::new(path.clone(), 3);
        for index in 1..=5 {
            log.append(sample(&format!("trace-{index}"), Some("cn-1")))
                .expect("append");
        }
        let entries = log.entries();
        assert_eq!(entries.len(), 3, "环形上限 3 ⇒ 只留最新 3 条");
        assert_eq!(entries[0].trace_id, "trace-3");
        assert_eq!(entries[1].trace_id, "trace-4");
        assert_eq!(entries[2].trace_id, "trace-5");
    }

    #[test]
    fn corrupt_lines_are_skipped_not_fatal() {
        let _guard = LOCK.lock().unwrap();
        let path = temp_path("corrupt");
        std::fs::write(
            &path,
            "not-json\n{\"traceId\":\"ok\",\"ts\":1,\"model\":\"m\",\"policy\":\"w\",\"sticky\":false,\
             \"chosen\":null,\"candidates\":[],\"failover\":false}\n{broken",
        )
        .expect("write seed");
        let entries = read_entries(&path);
        assert_eq!(entries.len(), 1, "损坏行跳过，有效行保留");
        assert_eq!(entries[0].trace_id, "ok");
    }

    #[test]
    fn missing_file_reads_empty() {
        let path = temp_path("missing");
        let entries = read_entries(&path);
        assert!(entries.is_empty());
    }

    #[test]
    fn scope_traversal_is_rejected() {
        let home = std::env::temp_dir().join("buddy-switch-route-home");
        for bad in ["../etc", "..", "a/b", "..\\win", "/absolute"] {
            let path = decision_file(&home, bad);
            let sanitized = path.parent().unwrap().file_name().unwrap();
            assert_eq!(sanitized, "default", "脏 scope `{bad}` 必须回落 default");
        }
        let good = decision_file(&home, "cn");
        assert_eq!(good.parent().unwrap().file_name().unwrap(), "cn");
    }

    #[test]
    fn resolve_keep_falls_back_to_default() {
        assert_eq!(resolve_keep(None), DEFAULT_ROUTE_LOG_KEEP);
        assert_eq!(resolve_keep(Some(0)), DEFAULT_ROUTE_LOG_KEEP);
        assert_eq!(resolve_keep(Some(42)), 42);
    }

    #[test]
    fn excluded_candidate_carries_reason() {
        let record = sample("trace-reason", None);
        let excluded = &record.candidates[1];
        assert!(excluded.excluded);
        assert_eq!(excluded.reason.as_deref(), Some(reason::COOLING));
    }

    /// 旧台账行（无 S0 新增字段）必须照常读入：新字段回落 `None` / 空数组，不报错。
    #[test]
    fn legacy_line_without_new_fields_reads_defaults() {
        let old_line = serde_json::json!({
            "traceId": "trace-old",
            "ts": 1_781_388_000_000i64,
            "model": "glm-5.2",
            "policy": "weighted",
            "sticky": false,
            "chosen": "cn-1",
            "candidates": [],
            "failover": false,
            "client": "claude-code"
        })
        .to_string();

        let record: RouteDecision = serde_json::from_str(&old_line).expect("旧台账应兼容读入");
        assert_eq!(record.trace_id, "trace-old");
        assert!(record.group.is_none());
        assert!(record.rules.is_empty());
        assert!(record.middleware.is_empty());
        assert!(record.sticky_reason.is_none());
        assert!(record.privacy_masked.is_none());
        assert!(record.failover_events.is_empty());
    }

    /// 兼容契约：旧 bool `failover` 与新数组 `failoverEvents` 并存、互不覆盖；
    /// 旧行（只有 `failover`）解析不得失败，新行序列化两个键都在。
    #[test]
    fn failover_bool_and_events_coexist_without_overwrite() {
        // 旧行：只有 bool。
        let old_line = serde_json::json!({
            "traceId": "trace-coexist",
            "ts": 1_700_000_000_000_i64,
            "model": "glm-5.2",
            "policy": "weighted",
            "sticky": false,
            "chosen": null,
            "candidates": [],
            "failover": true,
        })
        .to_string();
        let old: RouteDecision = serde_json::from_str(&old_line).expect("旧台账必须兼容读入");
        assert!(old.failover);
        assert!(old.failover_events.is_empty());

        // 新行：bool + 数组同时存在。
        let mut record = sample("trace-coexist", Some("cn-1"));
        record.failover = true;
        record.failover_events = vec![FailoverEvent {
            from: Some("cn-1".to_string()),
            to: Some("cn-2".to_string()),
            reason: "quota_exhausted".to_string(),
        }];
        let line = serde_json::to_string(&record).expect("serialize");
        let value: serde_json::Value = serde_json::from_str(&line).expect("value");
        assert_eq!(value["failover"], true);
        assert_eq!(value["failoverEvents"][0]["to"], "cn-2");

        let back: RouteDecision = serde_json::from_str(&line).expect("往返一致");
        assert_eq!(back.failover, record.failover);
        assert_eq!(back.failover_events, record.failover_events);
    }

    /// 新字段往返一致；空值在序列化时省略（不写出 `null` / `[]`）。
    #[test]
    fn new_fields_round_trip_and_omit_when_empty() {
        let mut record = sample("trace-new", Some("cn-1"));
        record.group = Some("coding".to_string());
        record.rules = vec![RuleHit {
            id: "long-context".to_string(),
            order: 20,
        }];
        record.middleware = vec![MiddlewareRecord {
            id: "mw-history-trim".to_string(),
            hook: "on_request".to_string(),
            ms: 3,
            fields: vec!["messages[3].content".to_string()],
        }];
        record.sticky_reason = Some("cache-worth".to_string());
        record.privacy_masked = Some(2);
        record.failover_events = vec![FailoverEvent {
            from: Some("cn-1".to_string()),
            to: Some("cn-2".to_string()),
            reason: "quota_exhausted".to_string(),
        }];

        let line = serde_json::to_string(&record).expect("serialize");
        let back: RouteDecision = serde_json::from_str(&line).expect("deserialize");
        assert_eq!(back, record);

        let value: serde_json::Value = serde_json::from_str(&line).expect("value");
        assert_eq!(value["group"], "coding");
        assert_eq!(value["rules"][0]["id"], "long-context");
        assert_eq!(value["middleware"][0]["fields"][0], "messages[3].content");
        assert_eq!(value["stickyReason"], "cache-worth");
        assert_eq!(value["privacyMasked"], 2);
        assert_eq!(value["failoverEvents"][0]["reason"], "quota_exhausted");

        // 空值省略：sample() 的新字段全为空，序列化文本不得出现这些键。
        let empty_line = serde_json::to_string(&sample("trace-empty", None)).expect("serialize");
        for omitted in [
            "group",
            "rules",
            "middleware",
            "stickyReason",
            "privacyMasked",
            "failoverEvents",
        ] {
            assert!(
                !empty_line.contains(omitted),
                "空值字段 `{omitted}` 应在序列化时省略"
            );
        }
    }

    /// 中间件审计记录只含字段路径，不含正文 / 敏感值。
    #[test]
    fn middleware_record_keeps_only_field_paths() {
        const SECRET: &str = "sk-live-secret-9876543210";
        let record = MiddlewareRecord {
            id: "mw-privacy-mask".to_string(),
            hook: "on_event".to_string(),
            ms: 1,
            fields: vec!["messages[0].content".to_string()],
        };
        let text = serde_json::to_string(&record).expect("serialize");
        assert!(!text.contains(SECRET), "审计记录不得携带正文 / 取值");
        assert!(text.contains("messages[0].content"));
    }
}
