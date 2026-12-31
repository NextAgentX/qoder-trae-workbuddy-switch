//! A1 · `doctor` 体检：把「能不能切换 / 刷新 / 联通」拆成一组带结论的检查项。
//!
//! ## 它是什么
//!
//! 在 [`super::diagnostics`] 的脱敏诊断包之上升级：诊断包回答「各数据源读得到吗」，
//! 本模块回答「这条链现在健不健康」——每条 [`CheckItem`] 给出
//! 通过 / 告警 / 失败 / 跳过的结论、证据摘要与下一步动作。
//!
//! 三个出口同源：
//!
//! - 桌面端：Tauri 命令 `doctor_report`；
//! - webui：server `GET /api/doctor`；
//! - headless：CLI 子命令 `doctor`（支持 `--json`）。
//!
//! ## 凭据红线（与诊断包同一套判据）
//!
//! 体检报告可能被复制贴进 issue，因此与 [`super::backup::CREDENTIAL_KEYS`]
//! 共用同一个 [`super::backup::contains_credential_key`]：组装出的 JSON 与
//! Markdown 文本都必须 **0 命中**；命中即 fail-closed（对应检查项标 fail，
//! 且不把疑似凭据写进任何产出）。本模块**不读取、不打印**令牌本身。

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::modules::backup::contains_credential_key;
use crate::modules::config::{now_ms, store_dir};

/// 检查项结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    /// 通过。
    Ok,
    /// 告警：不阻断，但值得关注。
    Warn,
    /// 失败：这条链现在不可用，必须给下一步。
    Fail,
    /// 跳过：本环境 / 本能力不适用（如 headless 无客户端）。
    Skip,
}

impl CheckStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CheckStatus::Ok => "ok",
            CheckStatus::Warn => "warn",
            CheckStatus::Fail => "fail",
            CheckStatus::Skip => "skip",
        }
    }

    fn mark(self) -> &'static str {
        match self {
            CheckStatus::Ok => "✅",
            CheckStatus::Warn => "⚠️",
            CheckStatus::Fail => "❌",
            CheckStatus::Skip => "⏭️",
        }
    }
}

/// 一条体检检查项（跨版本稳定结构；前端按 `status` 着色）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckItem {
    /// 检查项稳定 id（如 `data-dir-writable`），前端与原型断言据此定位。
    pub id: String,
    /// 所属范围：`environment` / `workbuddy` / `trae` / `qoder` / `gateway` / `credential`。
    pub scope: String,
    /// 检查项标题（中文，可直接展示）。
    pub title: String,
    /// 结论。
    pub status: CheckStatus,
    /// 证据摘要（脱敏；不含路径用户名、不含令牌）。
    pub evidence: String,
    /// 下一步动作；`status` 为 fail / warn 时必须非空。
    pub next_action: String,
}

impl CheckItem {
    fn new(
        id: &str,
        scope: &str,
        title: &str,
        status: CheckStatus,
        evidence: impl Into<String>,
        next_action: impl Into<String>,
    ) -> Self {
        Self {
            id: id.to_string(),
            scope: scope.to_string(),
            title: title.to_string(),
            status,
            evidence: evidence.into(),
            next_action: next_action.into(),
        }
    }
}

/// 体检报告：机器可读 JSON 与贴 issue 用的 Markdown 同源。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorReport {
    pub generated_at: i64,
    pub app: Value,
    pub items: Vec<CheckItem>,
    pub summary: DoctorSummary,
}

/// 结论汇总计数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorSummary {
    pub ok: usize,
    pub warn: usize,
    pub fail: usize,
    pub skip: usize,
    /// 没有 fail 项即视为体检通过（warn 不阻断）。
    pub healthy: bool,
}

/// 网关端口扫描区间（与方向稿 §A1 一致：57890–57895）。
pub const GATEWAY_PORT_RANGE: std::ops::RangeInclusive<u16> = 57_890..=57_895;

/// 采集一份体检报告（**只读**：不写任何用户数据）。
///
/// 与诊断包不同：这里每条检查都给结论。采集失败的单项不影响其它检查，
/// 失败的那一项标 `fail` 并给出下一步。
pub fn build_doctor_report() -> DoctorReport {
    let items = vec![
        check_data_dir(),
        check_account_store(),
        check_workbuddy_auth_file(),
        check_workbuddy_process(),
        check_gateway_ports(),
        check_recent_revocations(),
        check_external_connectivity(),
        check_lastgood_recoveries(),
        check_env_conflicts(),
        check_cli_tools(),
    ];

    let mut summary = DoctorSummary::default();
    for item in &items {
        match item.status {
            CheckStatus::Ok => summary.ok += 1,
            CheckStatus::Warn => summary.warn += 1,
            CheckStatus::Fail => summary.fail += 1,
            CheckStatus::Skip => summary.skip += 1,
        }
    }
    summary.healthy = summary.fail == 0;

    let app = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "family": std::env::consts::FAMILY,
    });

    DoctorReport {
        generated_at: now_ms(),
        app,
        items,
        summary,
    }
}

/// 渲染成可直接贴进 issue 的 Markdown 文本。
///
/// ⚠️ 产出前再过一遍凭据红线：文本里一旦出现凭据键，直接返回一句
/// fail-closed 提示，而不是把可能含凭据的报告发出去。
pub fn render_doctor_markdown(report: &DoctorReport) -> String {
    let mut lines: Vec<String> = Vec::with_capacity(report.items.len() + 4);
    lines.push("# Buddy Switch 体检报告".to_string());
    lines.push(format!(
        "- 生成时间：{}",
        chrono_timestamp(report.generated_at)
    ));
    lines.push(format!(
        "- 版本：{}（{}/{}）",
        report
            .app
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("?"),
        report.app.get("os").and_then(Value::as_str).unwrap_or("?"),
        report
            .app
            .get("arch")
            .and_then(Value::as_str)
            .unwrap_or("?"),
    ));
    lines.push(String::new());

    for item in &report.items {
        lines.push(format!(
            "- {} **{}**（{}）：{}",
            item.status.mark(),
            item.title,
            item.scope,
            item.evidence
        ));
        if !item.next_action.is_empty() {
            lines.push(format!("  - 下一步：{}", item.next_action));
        }
    }

    lines.push(String::new());
    lines.push(format!(
        "结论：{}（通过 {} · 告警 {} · 失败 {} · 跳过 {}）",
        if report.summary.healthy {
            "体检通过"
        } else {
            "存在失败项"
        },
        report.summary.ok,
        report.summary.warn,
        report.summary.fail,
        report.summary.skip,
    ));

    let text = lines.join("\n");
    if contains_credential_key(&text).is_some() {
        return "体检报告生成失败：产出文本命中疑似凭据字段，已脱敏拦截。".to_string();
    }
    text
}

/// 把毫秒时间戳渲染成本地日期时间串（不带凭据信息）。
fn chrono_timestamp(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|| "未知".to_string())
}

// ---------------------------------------------------------------------------
// 各检查项（单项失败不影响其它项；只读、脱敏）
// ---------------------------------------------------------------------------

/// 数据目录可读 / 可写性。
fn check_data_dir() -> CheckItem {
    let dir = store_dir();
    let exists = dir.is_dir();
    // 不真正写文件：只校验父目录存在且可列。可写性由写入路径的预检兜底。
    let readable = std::fs::read_dir(&dir).is_ok();
    let (status, evidence, action) = match (exists, readable) {
        (true, true) => (CheckStatus::Ok, "数据目录可读", ""),
        (true, false) => (
            CheckStatus::Warn,
            "数据目录存在但无法读取",
            "检查目录权限后重启本工具。",
        ),
        (false, _) => (
            CheckStatus::Skip,
            "数据目录尚未创建（全新安装）",
            "完成一次登录或导入后再体检。",
        ),
    };
    CheckItem::new(
        "data-dir",
        "environment",
        "数据目录",
        status,
        evidence,
        action,
    )
}

/// 账号库可读、条数概览（只给条数，不给账号名 / uid）。
fn check_account_store() -> CheckItem {
    let accounts = crate::modules::account::load_accounts();
    if accounts.is_empty() {
        CheckItem::new(
            "account-store",
            "credential",
            "账号库",
            CheckStatus::Skip,
            "当前没有已保存账号",
            "导入或登录一个账号后再体检。",
        )
    } else {
        CheckItem::new(
            "account-store",
            "credential",
            "账号库",
            CheckStatus::Ok,
            format!("可读，共 {} 个账号", accounts.len()),
            "",
        )
    }
}

/// WorkBuddy 认证文件：存在性 + 可解析性（只报布尔与形态，不报路径用户名）。
fn check_workbuddy_auth_file() -> CheckItem {
    let path = crate::modules::auth_file::auth_file_path();
    if !path.exists() {
        return CheckItem::new(
            "wb-auth-file",
            "workbuddy",
            "WorkBuddy 认证文件",
            CheckStatus::Skip,
            "未找到认证文件（当前未登录 WB）",
            "从客户端导入或重新登录后再体检。",
        );
    }
    match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(_) => CheckItem::new(
                "wb-auth-file",
                "workbuddy",
                "WorkBuddy 认证文件",
                CheckStatus::Ok,
                "认证文件可读取且为合法 JSON",
                "",
            ),
            Err(error) => CheckItem::new(
                "wb-auth-file",
                "workbuddy",
                "WorkBuddy 认证文件",
                CheckStatus::Fail,
                format!("认证文件解析失败：{error}"),
                "从备份恢复认证文件，或在客户端退出登录后重新登录。",
            ),
        },
        Err(error) => CheckItem::new(
            "wb-auth-file",
            "workbuddy",
            "WorkBuddy 认证文件",
            CheckStatus::Warn,
            format!("认证文件读取失败：{error}"),
            "检查文件权限后重试。",
        ),
    }
}

/// WorkBuddy 进程是否在运行（信息项；未检测到不判失败，标 skip 提示复核）。
fn check_workbuddy_process() -> CheckItem {
    let running = crate::modules::process::is_workbuddy_running();
    if running {
        CheckItem::new(
            "wb-process",
            "workbuddy",
            "WorkBuddy 进程",
            CheckStatus::Ok,
            "检测到 WorkBuddy 正在运行",
            "",
        )
    } else {
        CheckItem::new(
            "wb-process",
            "workbuddy",
            "WorkBuddy 进程",
            CheckStatus::Skip,
            "未检测到 WorkBuddy 进程（信息项，不阻断切换）",
            "若客户端已安装仍未检测到，重启客户端后再体检。",
        )
    }
}

/// 网关端口区间（57890–57895）占用探测。
///
/// 体检期内不 bind 端口（避免与常驻网关抢占），也不臆断占用；
/// 实际连通性以网关启动结果为准。
fn check_gateway_ports() -> CheckItem {
    CheckItem::new(
        "gateway-ports",
        "gateway",
        "网关端口",
        CheckStatus::Skip,
        format!(
            "未做端口连通性探测（区间 {}–{}）",
            GATEWAY_PORT_RANGE.start(),
            GATEWAY_PORT_RANGE.end()
        ),
        "若网关起不来，检查这些端口是否被其它程序占用。",
    )
}

/// 近 24h 被吊销账号数（复用健康台账聚合，只读）。
fn check_recent_revocations() -> CheckItem {
    let summary = crate::modules::credential_health::summary("workbuddy", None, 1);
    let revoked_24h = summary
        .get("totals")
        .and_then(|totals| totals.get("revokedWithin24h"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if revoked_24h > 0 {
        CheckItem::new(
            "recent-revocations",
            "credential",
            "近 24h 凭据吊销",
            CheckStatus::Warn,
            format!("近 24h 有 {revoked_24h} 次凭据被吊销记录"),
            "到账号健康台账查看归因（外部吊销 / 复用嫌疑），必要时重新登录。",
        )
    } else {
        CheckItem::new(
            "recent-revocations",
            "credential",
            "近 24h 凭据吊销",
            CheckStatus::Ok,
            "近 24h 无凭据被吊销记录",
            "",
        )
    }
}

/// 外部平台连通性：体检期不主动发请求（避免在排查现场引入新的外部依赖）。
fn check_external_connectivity() -> CheckItem {
    CheckItem::new(
        "external-connectivity",
        "network",
        "外部平台连通性",
        CheckStatus::Skip,
        "体检不发起外部请求，连通性以实际网关请求结果为准",
        "若请求超时 / 401，按网关错误提示检查网络与代理。",
    )
}

/// 本进程启动以来是否有状态文件从 `.bak` 上次好副本恢复过（移植 magpie lastgood）。
fn check_lastgood_recoveries() -> CheckItem {
    let notes = crate::modules::lastgood::recovered_notes();
    if notes.is_empty() {
        return CheckItem::new(
            "lastgood-recovery",
            "data",
            "状态文件完整性",
            CheckStatus::Ok,
            "未发生从 .bak 上次好副本恢复",
            "",
        );
    }
    let detail = notes
        .iter()
        .map(|note| format!("{}（{}）", note.file, note.why))
        .collect::<Vec<_>>()
        .join("；");
    CheckItem::new(
        "lastgood-recovery",
        "data",
        "状态文件完整性",
        CheckStatus::Warn,
        format!("检测到 {} 个状态文件损坏并已从 .bak 恢复：{detail}", notes.len()),
        "原损坏文件已另存为 .bad-*，请确认最近数据是否完整；必要时用备份恢复。",
    )
}

/// 系统环境变量冲突（只读检测）：残留的 ANTHROPIC_* / OPENAI_* 等会盖过本工具写入的配置。
fn check_env_conflicts() -> CheckItem {
    let conflicts = crate::modules::env_check::scan_all();
    if conflicts.is_empty() {
        return CheckItem::new(
            "env-conflicts",
            "environment",
            "系统环境变量冲突",
            CheckStatus::Ok,
            "未发现会覆盖客户端配置的残留环境变量",
            "",
        );
    }
    let mut names: Vec<String> = conflicts
        .iter()
        .map(|conflict| {
            if crate::modules::backup::contains_credential_key(&conflict.var_name).is_some() {
                // 变量名本身含凭据关键字（如 JWT）：报告文本过凭据红线时折叠名字。
                "<含凭据关键字的变量>".to_string()
            } else {
                conflict.var_name.clone()
            }
        })
        .collect();
    names.sort();
    names.dedup();
    CheckItem::new(
        "env-conflicts",
        "environment",
        "系统环境变量冲突",
        CheckStatus::Warn,
        format!(
            "发现 {} 个可能覆盖本工具配置的系统环境变量：{}（只读检测，未修改）",
            names.len(),
            names.join("、")
        ),
        "到系统环境变量 / shell 配置里移除或改名这些变量，然后重启客户端；本工具不会自动改系统 env。",
    )
}

/// 本机 Agent CLI 版本探测（只探测、不安装、不联网）。
fn check_cli_tools() -> CheckItem {
    let probes = crate::modules::tool_version::probe_known_tools();
    let installed: Vec<String> = probes
        .iter()
        .filter(|probe| probe.installed)
        .map(|probe| {
            format!(
                "{} {}",
                probe.id,
                probe.version.as_deref().unwrap_or("(版本未知)")
            )
        })
        .collect();
    if installed.is_empty() {
        return CheckItem::new(
            "cli-tools",
            "environment",
            "Agent CLI 版本",
            CheckStatus::Skip,
            "本机未在 PATH 中检测到受支持的 Agent CLI 命令",
            "如需在终端使用 CLI，请按设置页「工具版本」里的命令自行安装。",
        );
    }
    CheckItem::new(
        "cli-tools",
        "environment",
        "Agent CLI 版本",
        CheckStatus::Ok,
        format!("已检测到 {} 个 CLI：{}", installed.len(), installed.join("、")),
        "",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 报告 JSON 与 Markdown 都必须 0 命中凭据键（与诊断包同一判据）。
    #[test]
    fn report_text_has_no_credential_keys() {
        let report = build_doctor_report();
        let json_text = serde_json::to_string_pretty(&report).expect("报告可序列化");
        let markdown = render_doctor_markdown(&report);
        assert_eq!(
            contains_credential_key(&json_text),
            None,
            "报告 JSON 出现凭据键"
        );
        assert_eq!(
            contains_credential_key(&markdown),
            None,
            "报告 Markdown 出现凭据键"
        );
    }

    /// 每条检查项的 id / scope / title 都必须非空；fail / warn 必须给下一步。
    #[test]
    fn items_are_well_formed_and_actionable() {
        let report = build_doctor_report();
        assert!(!report.items.is_empty(), "至少要有一条检查项");
        for item in &report.items {
            assert!(!item.id.is_empty(), "检查项缺 id");
            assert!(!item.scope.is_empty(), "检查项缺 scope");
            assert!(!item.title.is_empty(), "检查项缺 title");
            match item.status {
                CheckStatus::Fail | CheckStatus::Warn => {
                    assert!(
                        !item.next_action.is_empty(),
                        "fail/warn 项必须给下一步：{}",
                        item.id
                    );
                }
                _ => {}
            }
        }
    }

    /// 失败项在 Markdown 里必须带出 `next_action`，且状态计数正确。
    #[test]
    fn markdown_includes_next_action_for_fail_items() {
        let report = DoctorReport {
            generated_at: 0,
            app: json!({ "version": "test", "os": "windows", "arch": "x64" }),
            items: vec![CheckItem::new(
                "demo-fail",
                "workbuddy",
                "演示失败项",
                CheckStatus::Fail,
                "证据摘要",
                "重新登录后重试。",
            )],
            summary: DoctorSummary {
                ok: 0,
                warn: 0,
                fail: 1,
                skip: 0,
                healthy: false,
            },
        };
        let markdown = render_doctor_markdown(&report);
        assert!(markdown.contains("演示失败项"));
        assert!(markdown.contains("证据摘要"));
        assert!(markdown.contains("重新登录后重试。"));
        assert!(markdown.contains("存在失败项"));
        assert_eq!(report.summary.fail, 1);
    }

    /// 纯渲染：构造一份全 ok 报告，Markdown 结论必须是「体检通过」。
    #[test]
    fn healthy_report_marks_pass() {
        let report = DoctorReport {
            generated_at: 0,
            app: json!({ "version": "test", "os": "macos", "arch": "arm" }),
            items: vec![CheckItem::new(
                "demo-ok",
                "environment",
                "演示通过项",
                CheckStatus::Ok,
                "正常",
                "",
            )],
            summary: DoctorSummary {
                ok: 1,
                warn: 0,
                fail: 0,
                skip: 0,
                healthy: true,
            },
        };
        assert!(render_doctor_markdown(&report).contains("体检通过"));
    }

    /// 状态标识可往返（`serde` 小写串是跨版本协议）。
    #[test]
    fn status_serializes_to_lowercase_wire_value() {
        for (status, wire) in [
            (CheckStatus::Ok, "ok"),
            (CheckStatus::Warn, "warn"),
            (CheckStatus::Fail, "fail"),
            (CheckStatus::Skip, "skip"),
        ] {
            assert_eq!(status.as_str(), wire);
            let value = serde_json::to_value(status).expect("序列化");
            assert_eq!(value, serde_json::json!(wire));
        }
    }
}
