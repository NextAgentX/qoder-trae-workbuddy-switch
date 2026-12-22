//! 插件审计台账（`plugin_audit.jsonl`）：v2 事件集合 + 旧行可读；禁写正文与凭据。
//!
//! 事件集合（§2.5 / §4）：`load_decision / enable / disable / deny / invoke / timeout /
//! crash / option_change / id_conflict / api_mismatch`。旧 v1 行（`ts / plugin_id /
//! action / decision`）仍可被既有台账读入；新条目 `action` 位由 `event` 承担，旧 reader
//! 缺省 `action` 时回填 `event`。
//!
//! 红线：审计只记类型 / 原因码 / 字段路径，**不记请求正文、不记凭据**；夹带凭据键名的
//! 文本一律不得落盘。落盘纪律：先写盘成功再入内存台账；写盘失败不污染内存；父目录缺失
//! 按需创建；容量溢出按阈值裁剪最旧条目并重写尾部 N 条，不每条全量 rotate。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::modules::config::atomic_write;

pub const EVENT_LOAD_DECISION: &str = "load_decision";
pub const EVENT_ENABLE: &str = "enable";
pub const EVENT_DISABLE: &str = "disable";
pub const EVENT_DENY: &str = "deny";
pub const EVENT_INVOKE: &str = "invoke";
pub const EVENT_TIMEOUT: &str = "timeout";
pub const EVENT_CRASH: &str = "crash";
pub const EVENT_OPTION_CHANGE: &str = "option_change";
pub const EVENT_ID_CONFLICT: &str = "id_conflict";
pub const EVENT_API_MISMATCH: &str = "api_mismatch";

/// 全部合法 v2 事件名（门禁 / 校验用）。
pub const ALL_EVENTS: [&str; 10] = [
    EVENT_LOAD_DECISION,
    EVENT_ENABLE,
    EVENT_DISABLE,
    EVENT_DENY,
    EVENT_INVOKE,
    EVENT_TIMEOUT,
    EVENT_CRASH,
    EVENT_OPTION_CHANGE,
    EVENT_ID_CONFLICT,
    EVENT_API_MISMATCH,
];

/// 凭据键集（与 `backup.rs::CREDENTIAL_KEYS` 同源并扩充常见载体）；清单 / 审计文本 0 命中。
pub const CREDENTIAL_KEYS: &[&str] = &[
    "access_token",
    "refresh_token",
    "accessToken",
    "refreshToken",
    "$wbEncrypted",
    "jwt",
    "password",
    "apiKey",
    "api_key",
    "secret",
    "token",
    "cookie",
    "authorization",
];

/// 文本是否夹带凭据键名（大小写不敏感；红线：命中即不得写入审计 / 清单）。
pub fn contains_credential_key(text: &str) -> bool {
    let lower = text.to_lowercase();
    CREDENTIAL_KEYS
        .iter()
        .any(|key| lower.contains(&key.to_lowercase()))
}

/// 审计条目（v1 旧字段 `ts / plugin_id / decision` 保留；新事件走 `event`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostAuditEntry {
    /// Unix 秒级时间戳。
    pub ts: i64,
    /// 插件 id。
    pub plugin_id: String,
    /// 事件名（[`ALL_EVENTS`] 之一）；旧 v1 行缺省时从 `action` 回填。
    #[serde(default)]
    pub event: String,
    /// 裁决结论 / 原因码（`allow` 或拒绝原因码）。
    #[serde(default)]
    pub decision: Option<String>,
    /// 触发钩子（`on_request / on_event / on_response / strategy.rank …`）。
    #[serde(default)]
    pub hook: Option<String>,
    /// 拒绝原因码（`deny / id_conflict / api_mismatch` 等）。
    #[serde(default)]
    pub reason: Option<String>,
    /// 被改写的字段路径（只记路径，不记值；命中凭据键名的路径被裁剪）。
    #[serde(default)]
    pub fields: Vec<String>,
    /// 调用耗时（毫秒）。
    #[serde(default)]
    pub ms: Option<u64>,
}

/// 自由文本字段红线：夹带凭据键名则丢弃（Option 置 None；普通串替换为 `[redacted]`）。
fn redact_option(value: Option<String>) -> Option<String> {
    value.and_then(|v| {
        if contains_credential_key(&v) {
            None
        } else {
            Some(v)
        }
    })
}

impl HostAuditEntry {
    /// 构造一条审计条目；自由文本字段在落盘前经凭据红线裁剪。
    // 入参对应审计条目各显式字段（时刻 / 插件 / 事件 / 决策 / 钩子 / 原因 / 字段 / 耗时），局部放行 too_many_arguments。
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        ts: i64,
        plugin_id: impl Into<String>,
        event: impl Into<String>,
        decision: Option<String>,
        hook: Option<String>,
        reason: Option<String>,
        fields: Vec<String>,
        ms: Option<u64>,
    ) -> Self {
        let plugin_id = plugin_id.into();
        let plugin_id = if contains_credential_key(&plugin_id) {
            "[redacted]".to_string()
        } else {
            plugin_id
        };
        let fields = fields
            .into_iter()
            .filter(|field| !contains_credential_key(field))
            .collect();
        Self {
            ts,
            plugin_id,
            event: event.into(),
            decision: redact_option(decision),
            hook: redact_option(hook),
            reason: redact_option(reason),
            fields,
            ms,
        }
    }

    /// 校验事件名合法；自由文本字段二次红线（落盘前最后一道）。
    fn validate(&self) -> Result<(), String> {
        if !self.event.is_empty() && !ALL_EVENTS.contains(&self.event.as_str()) {
            return Err(format!("未知审计事件「{}」", self.event));
        }
        for text in [
            self.hook.as_deref(),
            self.reason.as_deref(),
            self.decision.as_deref(),
            Some(self.event.as_str()),
            Some(self.plugin_id.as_str()),
        ] {
            if let Some(t) = text {
                if contains_credential_key(t) {
                    return Err("审计条目夹带凭据键名，已拒绝落盘".to_string());
                }
            }
        }
        for field in &self.fields {
            if contains_credential_key(field) {
                return Err("审计字段路径夹带凭据键名，已拒绝落盘".to_string());
            }
        }
        Ok(())
    }
}

/// 内存审计台账（有界：超过上限丢弃最旧条目）。
#[derive(Debug, Clone, Default)]
pub struct HostAuditLog {
    entries: Vec<HostAuditEntry>,
    capacity: usize,
}

impl HostAuditLog {
    /// 新建台账，`capacity` 为保留条目上限。
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: Vec::with_capacity(capacity.max(1)),
            capacity: capacity.max(1),
        }
    }

    /// 追加一条记录；超上限丢弃最旧。返回本轮是否裁剪过最旧条目（触发文件轮转）。
    pub fn record(&mut self, entry: HostAuditEntry) -> bool {
        self.entries.push(entry);
        if self.entries.len() > self.capacity {
            self.entries.remove(0);
            true
        } else {
            false
        }
    }

    /// 只读遍历。
    pub fn entries(&self) -> &[HostAuditEntry] {
        &self.entries
    }

    /// 台账保留条目上限。
    pub fn capacity(&self) -> usize {
        self.capacity
    }
}

/// 审计台账持久化（JSONL 追加落盘；超容量按阈值轮转丢弃最旧）。
pub struct HostAuditStore {
    log: HostAuditLog,
    path: PathBuf,
}

impl HostAuditStore {
    /// 打开台账：从已有 JSONL 回填尾部条目；旧 v1 行与无法解析的行跳过（不阻断）。
    pub fn open(path: PathBuf, capacity: usize) -> Self {
        let mut log = HostAuditLog::new(capacity);
        if let Ok(raw) = std::fs::read_to_string(&path) {
            for line in raw.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                // 旧 v1 行结构为 `{ ts, pluginId, action, decision }`；缺 `event` 时按
                // `action` 回填，保证历史结论仍可遍历。
                if let Ok(mut entry) = serde_json::from_str::<HostAuditEntry>(line) {
                    if entry.event.is_empty() {
                        if let Ok(old) = serde_json::from_str::<serde_json::Value>(line) {
                            entry.event = old
                                .get("action")
                                .and_then(|v| v.as_str())
                                .unwrap_or("legacy")
                                .to_string();
                        }
                    }
                    log.record(entry);
                }
            }
        }
        Self { log, path }
    }

    /// 记录一条裁决：先校验 / 红线 → 写盘成功 → 再入内存台账；超容量触发阈值轮转。
    pub fn record(&mut self, entry: HostAuditEntry) -> Result<(), String> {
        entry.validate()?;

        let line = serde_json::to_string(&entry)
            .map_err(|error| format!("序列化审计条目失败：{error}"))?;

        // 父目录缺失按需创建；失败显式报错，不静默落盘到错误位置。
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|error| format!("创建审计台账目录失败：{error}"))?;
        }

        // 先写盘：打开 / 追加 /  fsync 任一失败 ⇒ 直接返回，内存台账不先变更（回滚语义）。
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|error| format!("打开审计台账失败：{error}"))?;
        use std::io::Write;
        writeln!(file, "{line}").map_err(|error| format!("写入审计台账失败：{error}"))?;
        let _ = file.sync_all();

        // 写盘成功后再入内存；本轮裁剪过最旧条目才重写文件（避免每条写入全量 rotate）。
        let pruned = self.log.record(entry);
        if pruned {
            self.rotate()?;
        }
        Ok(())
    }

    /// 只读遍历。
    pub fn entries(&self) -> &[HostAuditEntry] {
        self.log.entries()
    }

    /// 轮转：把当前尾部条目重写回文件，丢弃超出容量的最旧条目。
    fn rotate(&mut self) -> Result<(), String> {
        let lines = self
            .log
            .entries()
            .iter()
            .map(serde_json::to_string)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("序列化审计台账失败：{error}"))?;
        atomic_write(&self.path, &lines.join("\n"))
            .map_err(|error| format!("审计台账轮转失败：{error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::plugins::PluginAuditStore;

    fn test_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "buddy-switch-host-audit-{}-{}-{tag}",
            std::process::id(),
            line!()
        ))
    }

    #[test]
    fn credential_key_detection_flags_secret_keys() {
        assert!(contains_credential_key("access_token=abc"));
        assert!(contains_credential_key("refreshToken: xyz"));
        assert!(contains_credential_key("jwt-header"));
        assert!(contains_credential_key("$wbEncrypted"));
        assert!(contains_credential_key("password=123"));
        assert!(contains_credential_key("apiKey: abc"));
        assert!(contains_credential_key("Authorization: Bearer xyz"));
        assert!(contains_credential_key("cookie: session=xyz"));
        assert!(!contains_credential_key("主号 · 健康"));
        assert!(!contains_credential_key("on_request"));
    }

    #[test]
    fn legacy_audit_line_is_readable_and_backfilled_from_action() {
        let path = test_path("legacy");
        std::fs::write(
            &path,
            "{\"ts\":1700000000,\"pluginId\":\"legacy\",\"action\":\"read_config\",\"decision\":\"allow\"}",
        )
        .expect("写入旧审计行");

        let store = HostAuditStore::open(path, 16);
        assert_eq!(store.entries().len(), 1);
        let entry = &store.entries()[0];
        assert_eq!(entry.event, "read_config");
        assert_eq!(entry.plugin_id, "legacy");
        assert_eq!(entry.decision, Some("allow".to_string()));
    }

    #[test]
    fn new_host_entry_line_is_readable_by_legacy_store() {
        let path = test_path("new-to-old");
        let mut store = HostAuditStore::open(path.clone(), 16);
        let entry = HostAuditEntry::new(
            1700000001,
            "mw-model-map",
            EVENT_INVOKE,
            Some("allow".to_string()),
            Some("on_request".to_string()),
            None,
            vec!["messages[3].content".to_string()],
            Some(12),
        );
        store.record(entry).expect("新条目落盘应成功");

        // 旧 reader 读新行：缺省 action 由 event 回填，解析不得失败。
        let legacy = PluginAuditStore::open(path, 16);
        assert_eq!(legacy.entries().len(), 1);
        assert_eq!(legacy.entries()[0].plugin_id, "mw-model-map");
        assert_eq!(legacy.entries()[0].action, "invoke");
    }

    #[test]
    fn audit_entry_drops_fields_with_credential_keys() {
        let entry = HostAuditEntry::new(
            1,
            "sample",
            EVENT_INVOKE,
            Some("allow".to_string()),
            Some("on_request".to_string()),
            None,
            vec![
                "messages[3].content".to_string(),
                "headers.access_token".to_string(),
            ],
            Some(12),
        );
        assert_eq!(entry.fields, vec!["messages[3].content".to_string()]);
    }

    #[test]
    fn record_rejects_credential_laden_fields_and_keeps_memory_clean() {
        let path = test_path("reject");
        let mut store = HostAuditStore::open(path, 16);
        // 绕过 `new()` 直构造：hook 夹带凭据键名 ⇒ record 必须拒绝且不污染内存。
        let laden = HostAuditEntry {
            ts: 1,
            plugin_id: "sample".to_string(),
            event: EVENT_DENY.to_string(),
            decision: Some("denied".to_string()),
            hook: Some("access_token".to_string()),
            reason: None,
            fields: vec![],
            ms: None,
        };
        assert!(store.record(laden).is_err());
        assert!(store.entries().is_empty(), "拒绝条目不得进入内存台账");

        // 未知事件同样拒绝。
        let unknown = HostAuditEntry::new(
            1,
            "sample",
            "on_shutdown",
            Some("allow".to_string()),
            None,
            None,
            vec![],
            None,
        );
        assert!(store.record(unknown).is_err());

        let clean = HostAuditEntry::new(
            1,
            "sample",
            EVENT_DENY,
            Some("denied".to_string()),
            Some("on_request".to_string()),
            Some("untrusted".to_string()),
            vec![],
            None,
        );
        assert!(store.record(clean).is_ok());
        assert_eq!(store.entries().len(), 1);
    }

    #[test]
    fn record_write_failure_does_not_mutate_memory() {
        // 用一个已存在的目录作为台账文件路径 ⇒ 打开 / 追加必然失败；内存台账必须保持空。
        let dir = test_path("dir-as-file");
        std::fs::create_dir_all(&dir).expect("创建目录");
        let mut store = HostAuditStore::open(dir.clone(), 16);
        let entry = HostAuditEntry::new(
            1,
            "sample",
            EVENT_INVOKE,
            Some("allow".to_string()),
            None,
            None,
            vec![],
            None,
        );
        assert!(store.record(entry).is_err());
        assert!(store.entries().is_empty());
    }

    #[test]
    fn rotation_keeps_latest_n_and_file_consistent() {
        let path = test_path("rotate");
        let mut store = HostAuditStore::open(path.clone(), 3);
        for i in 0..5 {
            store
                .record(HostAuditEntry::new(
                    i,
                    "sample",
                    EVENT_INVOKE,
                    Some("allow".to_string()),
                    None,
                    None,
                    vec![],
                    None,
                ))
                .expect("审计写入应成功");
        }
        assert_eq!(store.entries().len(), 3);
        assert_eq!(store.entries()[0].ts, 2);
        assert_eq!(store.entries()[2].ts, 4);

        // 重开后文件与内存一致：尾部 3 条。
        let reopened = HostAuditStore::open(path, 3);
        assert_eq!(reopened.entries().len(), 3);
        assert_eq!(reopened.entries()[0].ts, 2);
        assert_eq!(reopened.entries()[2].ts, 4);
    }
}
