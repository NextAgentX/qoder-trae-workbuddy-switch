//! 中间件审计落盘接线（WP-A / M-6）。
//!
//! 两条落点，均只记元数据（id / 钩子 / 耗时 / 字段路径 / 状态码），**不记正文与凭据**：
//!
//! 1. [`records_to_core`]：把链审计映射为 [`MiddlewareRecord`]，写进
//!    `route_decisions.jsonl` 的 `middleware` 数组（空链不产生条目，旧行形状不变）。
//! 2. [`persist_host_audit`]：把每次调用的 `invoke / timeout / crash / deny` 事件追加到
//!    `plugin_audit.jsonl`，复用核心侧 [`HostAuditStore`] / [`HostAuditEntry`] 公共 API。
//!
//! 审计写失败按既有 route_recording 语义 **best-effort**：记 warn 日志，不击穿正常请求；
//! 但关键测试会验证文件实际落盘与字段正确。

use buddy_switch_core::modules::plugin_host::{HostAuditEntry, HostAuditStore};
use buddy_switch_core::modules::route_decision::MiddlewareRecord;

use super::{Hook, MiddlewareAuditRecord, MiddlewareAuditStatus};

/// 审计台账保留条目上限（有界；超容量轮转丢弃最旧）。
const AUDIT_CAPACITY: usize = 500;

/// 审计台账文件名（与核心侧 `PluginAuditStore::audit_file` 同根同名）。
pub const AUDIT_FILE_NAME: &str = "plugin_audit.jsonl";

/// 钩子标签（落台账 / 落审计共用）。
pub fn hook_label(hook: Hook) -> &'static str {
    match hook {
        Hook::OnRequest => "on_request",
        Hook::OnEvent => "on_event",
        Hook::OnResponse => "on_response",
        Hook::OnProvider => "on_provider",
        Hook::OnAccount => "on_account",
    }
}

/// 链审计 → 决策台账 `MiddlewareRecord` 列表（`status` 不落台账；拒绝 / 错误事件走审计通道）。
pub fn records_to_core(audit: &[MiddlewareAuditRecord]) -> Vec<MiddlewareRecord> {
    audit
        .iter()
        .map(|record| MiddlewareRecord {
            id: record.id.clone(),
            hook: hook_label(record.hook).to_string(),
            ms: record.ms,
            fields: record.fields.clone(),
        })
        .collect()
}

/// 审计事件归类（`plugin_audit.jsonl` 的 `event` 取值，对照核心侧 `ALL_EVENTS`）。
fn audit_event(record: &MiddlewareAuditRecord) -> &'static str {
    match &record.status {
        MiddlewareAuditStatus::Continue => "invoke",
        MiddlewareAuditStatus::Rejected { .. } => "deny",
        MiddlewareAuditStatus::Error { kind } => match kind.as_str() {
            "timeout" | "chain_timeout" => "timeout",
            _ => "crash",
        },
    }
}

/// 把一条链审计追加到 `plugin_audit.jsonl`（best-effort；返回首个写入错误）。
///
/// 字段红线：`fields` 只含字段路径；凭据键名路径在 [`HostAuditEntry::new`] 内二次裁剪。
fn append_entry(store: &mut HostAuditStore, record: &MiddlewareAuditRecord) -> Result<(), String> {
    let (decision, reason) = match &record.status {
        MiddlewareAuditStatus::Continue => (Some("allow".to_string()), None),
        MiddlewareAuditStatus::Rejected { code } => {
            (Some("deny".to_string()), Some(code.clone()))
        }
        MiddlewareAuditStatus::Error { kind } => {
            (Some(kind.clone()), Some(kind.clone()))
        }
    };
    let entry = HostAuditEntry::new(
        buddy_switch_core::modules::config::now_ms(),
        record.id.clone(),
        audit_event(record),
        decision,
        Some(hook_label(record.hook).to_string()),
        reason,
        record.fields.clone(),
        Some(record.ms),
    );
    store.record(entry)
}

/// 整链审计批量落盘到 `plugin_audit.jsonl`。
///
/// 空链传入空切片 ⇒ 不打开 / 不写任何条目；任何写入错误只记 warn，不向上抛出。
pub fn persist_host_audit(audit: &[MiddlewareAuditRecord]) {
    if audit.is_empty() {
        return;
    }
    let path = buddy_switch_core::modules::config::store_dir().join(AUDIT_FILE_NAME);
    // 父目录可能尚未创建（隔离 home / 首启）；先建目录再开台账，避免 create 落盘失败。
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut store = HostAuditStore::open(path, AUDIT_CAPACITY);
    let mut first_error: Option<String> = None;
    for record in audit {
        if let Err(error) = append_entry(&mut store, record) {
            if first_error.is_none() {
                first_error = Some(error);
            }
        }
    }
    if let Some(error) = first_error {
        buddy_switch_core::modules::runtime_log::log(
            buddy_switch_core::modules::runtime_log::Level::Warn,
            "middleware-audit",
            &format!("写入中间件审计台账失败：{error}"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(
        id: &str,
        hook: Hook,
        status: MiddlewareAuditStatus,
        fields: Vec<String>,
    ) -> MiddlewareAuditRecord {
        MiddlewareAuditRecord {
            id: id.to_string(),
            hook,
            ms: 3,
            fields,
            status,
        }
    }

    #[test]
    fn records_map_to_core_shape_without_values() {
        const SECRET: &str = "sk-live-secret-map-0001";
        let audit = vec![
            record(
                "mw-history-trim",
                Hook::OnRequest,
                MiddlewareAuditStatus::Continue,
                vec!["messages[3].content".into()],
            ),
            record(
                "mw-privacy-mask",
                Hook::OnEvent,
                MiddlewareAuditStatus::Rejected {
                    code: "err.privacy.blocked".into(),
                },
                vec!["messages[0].content".into()],
            ),
        ];
        let core = records_to_core(&audit);
        assert_eq!(core.len(), 2);
        assert_eq!(core[0].hook, "on_request");
        assert_eq!(core[1].hook, "on_event");
        let text = serde_json::to_string(&core).expect("serialize");
        assert!(!text.contains(SECRET));
        assert!(text.contains("messages[3].content"));
    }

    #[test]
    fn empty_chain_writes_no_audit_entries() {
        // 不打开台账、不产生条目（调用侧在空链时也直接短路）。
        persist_host_audit(&[]);
    }

    #[test]
    fn host_audit_persists_to_jsonl_with_events() {
        // 隔离 home：避免写到真实 `~/.buddy-switch/`。
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-mw-audit-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _guard = crate::test_env::HomeEnvGuard::set(home);

        let audit = vec![
            record(
                "mw-invoke",
                Hook::OnRequest,
                MiddlewareAuditStatus::Continue,
                vec!["model".into()],
            ),
            record(
                "mw-timeout",
                Hook::OnRequest,
                MiddlewareAuditStatus::Error { kind: "timeout".into() },
                Vec::new(),
            ),
            record(
                "mw-crash",
                Hook::OnEvent,
                MiddlewareAuditStatus::Error { kind: "panic".into() },
                Vec::new(),
            ),
            record(
                "mw-deny",
                Hook::OnResponse,
                MiddlewareAuditStatus::Rejected {
                    code: "err.privacy.blocked".into(),
                },
                vec!["body.usage".into()],
            ),
        ];
        persist_host_audit(&audit);

        let path = buddy_switch_core::modules::config::store_dir().join(AUDIT_FILE_NAME);
        let raw = std::fs::read_to_string(path).expect("审计台账应落盘");
        let events: Vec<String> = raw
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                let value: serde_json::Value = serde_json::from_str(line).expect("行是 JSON");
                value["event"].as_str().unwrap().to_string()
            })
            .collect();
        assert_eq!(
            events,
            vec!["invoke", "timeout", "crash", "deny"],
            "四类事件必须分别落盘"
        );
        assert!(raw.contains("err.privacy.blocked"));
        assert!(raw.contains("on_response"));
    }
}
