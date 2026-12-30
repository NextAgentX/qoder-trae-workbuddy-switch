//! 本机自检聚合器（Rust 等价上游 Magpie `internal/gateway/doctor.go`）。
//!
//! 上游对齐（只读固定 SHA `1161d7fa`）：
//! - 端点 `GET /v1/magpie/doctor`（`DoctorPath`），响应头 `X-Magpie-Doctor: 1`
//!   （`doctorHeader` / `DoctorAnswered`）；响应 JSON 形状 `{"object":"list",
//!   "data":[Finding…], "pid":…, "serves":…}`；
//! - `Finding` 字段 `check / about / name / state / why / until / accounts`，
//!   状态机 `ok`（`DoctorOK`）/ `problem`（`DoctorProblem`）/ `unknown`
//!   （`DoctorUnknown`）；账号级 `FindingAccount` 的 `can` 为 `yes / no / unknown`；
//! - 单项检查 panic 隔离（上游 `contained("a doctor's try")`），聚合时
//!   「一个能服务的优先于未知，未知优先于不能服务」（`seatState.or`）。
//!
//! 本模块只做纯逻辑聚合：检查项由宿主层通过 [`CheckSpec`] 注入，
//! core 不直连供应商、不读配置文件。

use serde::{Deserialize, Serialize};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// 状态：一切可服务。
pub const STATE_OK: &str = "ok";
/// 状态：有明确不可用项。
pub const STATE_PROBLEM: &str = "problem";
/// 状态：信息不足，无法判定（上游约定「unknown 从不算作 fine」）。
pub const STATE_UNKNOWN: &str = "unknown";

/// 账号级可服务性：可服务。
pub const CAN_YES: &str = "yes";
/// 账号级可服务性：不可服务。
pub const CAN_NO: &str = "no";
/// 账号级可服务性：未知。
pub const CAN_UNKNOWN: &str = "unknown";

/// doctor 自身响应头名（上游 `doctorHeader`）。
pub const DOCTOR_HEADER: &str = "X-Magpie-Doctor";
/// doctor 响应头固定值（上游 `DoctorAnswered` 判 `== "1"`）。
pub const DOCTOR_HEADER_VALUE: &str = "1";

/// 单项检查的一条账号/钥匙结论。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FindingAccount {
    /// 账号定位，形如 `<provider>/<id>`。
    pub account: String,
    /// 用户可见名（请求命名时给出）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `yes / no / unknown`。
    pub can: String,
    /// 一句话原因；可服务项可为备注。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// 自行恢复的截止时刻（unix 秒），未知为 `None`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
}

/// 一条检查结论（对齐上游 `Finding`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Finding {
    /// 检查类别：`gateway / reach / accounts / models / agents / effort / usage / config`。
    pub check: String,
    /// 供应商 / 模型 / 分组 / agent 的 id。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// 用户可见名。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `ok / problem / unknown`。
    pub state: String,
    /// 一句话原因；可服务项可为备注。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// 自行恢复的截止时刻（unix 秒），未知为 `None`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    /// 账号级明细（类别为 `accounts` 时填充）。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub accounts: Vec<FindingAccount>,
}

impl Finding {
    /// 构造一条结论；`state` 非法时归一为 `unknown`。
    pub fn new(check: impl Into<String>, state: impl Into<String>) -> Self {
        let raw: String = state.into();
        let state = match raw.as_str() {
            STATE_OK | STATE_PROBLEM | STATE_UNKNOWN => raw,
            _ => STATE_UNKNOWN.to_string(),
        };
        Self {
            check: check.into(),
            about: None,
            name: None,
            state,
            why: None,
            until: None,
            accounts: Vec::new(),
        }
    }

    /// 追加账号明细。
    pub fn with_account(mut self, account: FindingAccount) -> Self {
        self.accounts.push(account);
        self
    }
}

/// `can`（yes/no/unknown）映射到结论状态（上游 `seatState.state()`）。
pub fn state_of_can(can: &str) -> &'static str {
    match can {
        CAN_YES => STATE_OK,
        CAN_UNKNOWN => STATE_UNKNOWN,
        _ => STATE_PROBLEM,
    }
}

fn rank(state: &str) -> u8 {
    match state {
        STATE_OK => 2,
        STATE_UNKNOWN => 1,
        _ => 0,
    }
}

/// 取两个状态中更可服务的一个（上游 `seatState.or`：yes > unknown > no）。
pub fn better_state(a: &str, b: &str) -> String {
    if rank(b) > rank(a) {
        b.to_string()
    } else {
        a.to_string()
    }
}

/// 取两个状态中更差的一个（报告级汇总：任一 problem 即 problem）。
pub fn worst_state(a: &str, b: &str) -> String {
    if rank(b) < rank(a) {
        b.to_string()
    } else {
        a.to_string()
    }
}

/// 检查项运行上下文（宿主层可在此挂Provider/目录读取结果；纯逻辑传递载体）。
#[derive(Debug, Clone, Default)]
pub struct DoctorContext {
    /// 是否返回账号名（上游 `?accounts=1`）。
    pub named: bool,
    /// 额外键值备注（预留，避免检查项闭包再去读全局状态）。
    pub notes: Vec<(String, String)>,
}

/// 一条可注入的检查项：名字用于 panic 隔离与报告归类，闭包产出结论列表。
pub struct CheckSpec {
    pub name: String,
    pub run: Box<dyn Fn(&DoctorContext) -> Vec<Finding> + Send + Sync>,
}

impl CheckSpec {
    pub fn new(
        name: impl Into<String>,
        run: impl Fn(&DoctorContext) -> Vec<Finding> + Send + Sync + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            run: Box::new(run),
        }
    }
}

/// 汇总计数。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ReportSummary {
    pub state: String,
    pub ok: usize,
    pub problems: usize,
    pub unknown: usize,
}

/// doctor 聚合报告（JSON 形状对齐上游 `Server.doctor` 的 `map[string]any`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DoctorReport {
    /// 固定 `"list"`（上游 `object`）。
    pub object: String,
    pub data: Vec<Finding>,
    pub pid: u32,
    /// 启动本进程的命令（上游 `Serves`）。
    pub serves: String,
    pub summary: ReportSummary,
}

/// 聚合器：逐项运行检查、隔离单项 panic、汇总状态机。
pub struct DoctorAggregator {
    pid: u32,
    serves: String,
}

impl DoctorAggregator {
    pub fn new(pid: u32, serves: impl Into<String>) -> Self {
        Self {
            pid,
            serves: serves.into(),
        }
    }

    /// 运行全部检查项。单项 panic 被 `catch_unwind` 隔离为一条 `unknown` 结论，
    /// 其余检查继续执行（等价上游 `contained` 保护）。
    pub fn run(&self, checks: Vec<CheckSpec>, ctx: &DoctorContext) -> DoctorReport {
        let mut data: Vec<Finding> = Vec::with_capacity(checks.len());
        for check in &checks {
            let result = catch_unwind(AssertUnwindSafe(|| (check.run)(ctx)));
            match result {
                Ok(findings) => data.extend(findings),
                Err(panic_payload) => {
                    let why = describe_panic(panic_payload);
                    let mut f = Finding::new(&check.name, STATE_UNKNOWN);
                    f.why = Some(format!("check panicked: {why}"));
                    data.push(f);
                }
            }
        }

        let mut summary = ReportSummary::default();
        let mut overall: Option<String> = None;
        for f in &data {
            match f.state.as_str() {
                STATE_OK => summary.ok += 1,
                STATE_PROBLEM => summary.problems += 1,
                _ => summary.unknown += 1,
            }
            overall = Some(match overall {
                Some(prev) => worst_state(&prev, &f.state),
                None => f.state.clone(),
            });
        }
        summary.state = overall.unwrap_or_else(|| STATE_OK.to_string());

        DoctorReport {
            object: "list".to_string(),
            data,
            pid: self.pid,
            serves: self.serves.clone(),
            summary,
        }
    }
}

/// 把 panic 载荷转成可读短串（不展开敏感栈帧）。
fn describe_panic(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "non-string panic".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(check: &str, state: &str) -> Finding {
        Finding::new(check, state)
    }

    #[test]
    fn finding_json_keeps_state_and_check() {
        let f = finding("accounts", STATE_PROBLEM);
        let v: serde_json::Value = serde_json::to_value(&f).unwrap();
        assert_eq!(v["check"], "accounts");
        assert_eq!(v["state"], "problem");
        assert!(v.get("about").is_none());
        assert!(v.get("why").is_none());
        assert!(v.get("until").is_none());
        assert!(v.get("accounts").is_none());
    }

    #[test]
    fn finding_account_serializes_optional_fields() {
        let acc = FindingAccount {
            account: "claude/acct-1".to_string(),
            name: Some("work".to_string()),
            can: CAN_NO.to_string(),
            why: Some("signed out: sign in to it again".to_string()),
            until: Some(1735689600),
        };
        let v: serde_json::Value = serde_json::to_value(&acc).unwrap();
        assert_eq!(v["account"], "claude/acct-1");
        assert_eq!(v["can"], "no");
        assert_eq!(v["until"], 1735689600);

        let acc2 = FindingAccount {
            account: "openai/k1".to_string(),
            name: None,
            can: CAN_UNKNOWN.to_string(),
            why: None,
            until: None,
        };
        let v2: serde_json::Value = serde_json::to_value(&acc2).unwrap();
        assert!(v2.get("name").is_none());
        assert!(v2.get("why").is_none());
        assert!(v2.get("until").is_none());
    }

    #[test]
    fn state_of_can_maps_yes_no_unknown() {
        assert_eq!(state_of_can(CAN_YES), STATE_OK);
        assert_eq!(state_of_can(CAN_NO), STATE_PROBLEM);
        assert_eq!(state_of_can(CAN_UNKNOWN), STATE_UNKNOWN);
    }

    #[test]
    fn better_state_prefers_ok_then_unknown_then_no() {
        assert_eq!(better_state(STATE_PROBLEM, STATE_OK), STATE_OK);
        assert_eq!(better_state(STATE_PROBLEM, STATE_UNKNOWN), STATE_UNKNOWN);
        assert_eq!(better_state(STATE_UNKNOWN, STATE_PROBLEM), STATE_UNKNOWN);
        assert_eq!(better_state(STATE_OK, STATE_PROBLEM), STATE_OK);
    }

    #[test]
    fn aggregate_all_ok_reports_ok() {
        let agg = DoctorAggregator::new(1234, "magpie serve");
        let checks = vec![
            CheckSpec::new("gateway", |_| vec![finding("gateway", STATE_OK)]),
            CheckSpec::new("reach", |_| vec![finding("reach", STATE_OK)]),
        ];
        let report = agg.run(checks, &DoctorContext::default());
        assert_eq!(report.summary.state, STATE_OK);
        assert_eq!(report.summary.ok, 2);
        assert_eq!(report.object, "list");
        assert_eq!(report.pid, 1234);
        assert_eq!(report.serves, "magpie serve");
    }

    #[test]
    fn aggregate_one_problem_reports_problem() {
        let agg = DoctorAggregator::new(1, "magpie");
        let checks = vec![
            CheckSpec::new("models", |_| vec![finding("models", STATE_OK)]),
            CheckSpec::new("accounts", |_| vec![finding("accounts", STATE_PROBLEM)]),
        ];
        let report = agg.run(checks, &DoctorContext::default());
        assert_eq!(report.summary.state, STATE_PROBLEM);
        assert_eq!(report.summary.problems, 1);
        assert_eq!(report.summary.ok, 1);
    }

    #[test]
    fn aggregate_only_unknown_reports_unknown() {
        let agg = DoctorAggregator::new(1, "magpie");
        let checks = vec![CheckSpec::new(
            "reach",
            |_| vec![finding("reach", STATE_UNKNOWN)],
        )];
        let report = agg.run(checks, &DoctorContext::default());
        assert_eq!(report.summary.state, STATE_UNKNOWN);
        assert_eq!(report.summary.unknown, 1);
    }

    #[test]
    fn panicking_check_is_isolated_and_other_checks_keep_running() {
        let agg = DoctorAggregator::new(1, "magpie");
        let checks = vec![
            CheckSpec::new("boom", |_| panic!("boom in check")),
            CheckSpec::new("alive", |_| vec![finding("alive", STATE_OK)]),
        ];
        let report = agg.run(checks, &DoctorContext::default());
        assert_eq!(report.data.len(), 2);
        let boom = report.data.iter().find(|f| f.check == "boom").unwrap();
        assert_eq!(boom.state, STATE_UNKNOWN);
        assert!(boom.why.as_ref().unwrap().contains("boom in check"));
        let alive = report.data.iter().find(|f| f.check == "alive").unwrap();
        assert_eq!(alive.state, STATE_OK);
    }

    #[test]
    fn panicking_check_string_payload_is_captured() {
        let agg = DoctorAggregator::new(1, "magpie");
        let checks = vec![CheckSpec::new("x", |_| panic!("literal"))];
        let report = agg.run(checks, &DoctorContext::default());
        assert!(report.data[0].why.as_ref().unwrap().contains("literal"));
    }

    #[test]
    fn report_json_shape_matches_upstream() {
        let agg = DoctorAggregator::new(4242, "magpie web");
        let report = agg.run(Vec::new(), &DoctorContext::default());
        let v: serde_json::Value = serde_json::to_value(&report).unwrap();
        assert_eq!(v["object"], "list");
        assert!(v["data"].is_array());
        assert_eq!(v["pid"], 4242);
        assert_eq!(v["serves"], "magpie web");
    }

    #[test]
    fn invalid_state_normalizes_to_unknown() {
        let f = Finding::new("effort", "garbage");
        assert_eq!(f.state, STATE_UNKNOWN);
    }

    #[test]
    fn account_finding_collects_seats() {
        let f = Finding::new("accounts", STATE_PROBLEM)
            .with_account(FindingAccount {
                account: "p/a".to_string(),
                name: None,
                can: CAN_NO.to_string(),
                why: Some("resting".to_string()),
                until: None,
            })
            .with_account(FindingAccount {
                account: "p/b".to_string(),
                name: None,
                can: CAN_YES.to_string(),
                why: None,
                until: None,
            });
        assert_eq!(f.accounts.len(), 2);
        let v: serde_json::Value = serde_json::to_value(&f).unwrap();
        assert_eq!(v["accounts"][1]["can"], "yes");
    }
}
