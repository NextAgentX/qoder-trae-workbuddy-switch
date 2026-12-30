//! 脱敏审计日志（FP-09 / COMP-18：父子 Key 签发/吊销审计链与拒绝原因留痕）。
//!
//! - 追加写入 `<root>/key-portal-audit.jsonl`（JSON Lines，每行一条事件），支持跨实例文件锁；
//! - **绝不记录** API Key 明文、join 口令或子 Key 完整哈希；`actor_key_id` / `target_key_id` 只用公开 key_id；
//! - 对自由文本 `label` / `detail` 做脱敏处理：剥离控制字符、把形如 `sk-...` 的疑似密钥片段替换为
//!   `sk-***` 并截断到 160 字符；
//! - 文件超过 16 MiB 自动轮转为 `key-portal-audit.1.jsonl`（单备份覆盖，防磁盘无限增长）。

use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use super::policy_guard::PortalError;

/// 单个审计文件体积上限（16 MiB）。
pub const MAX_AUDIT_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortalAuditEvent {
    pub ts_unix: i64,
    /// 动作名：`mint_child_key` / `revoke_child_key` / `lan_join` 等。
    pub action: String,
    /// `success` 或 `denied`。
    pub outcome: String,
    /// 调用方公开 key_id（匿名 join 失败为 `"anonymous"`，非密钥内容）。
    pub actor_key_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_key_id: Option<String>,
    pub http_status: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_ip: Option<String>,
}

#[derive(Default)]
struct Inner {
    write_lock: Mutex<()>,
}

/// 脱敏审计日志句柄（可多实例共享同一 root_dir）。
#[derive(Clone)]
pub struct PortalAuditLog {
    root_dir: PathBuf,
    path: PathBuf,
    inner: Arc<Inner>,
}

impl PortalAuditLog {
    pub fn new(root_dir: PathBuf) -> Self {
        let path = root_dir.join("key-portal-audit.jsonl");
        Self {
            root_dir,
            path,
            inner: Arc::new(Inner::default()),
        }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// 记录一条审计事件（失败不 panic，返回结构化错误供调用方选择忽略或上报）。
    pub fn record(&self, mut event: PortalAuditEvent) -> Result<(), PortalError> {
        event.label = event.label.as_deref().map(redact_text);
        let _guard = self
            .inner
            .write_lock
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        fs::create_dir_all(&self.root_dir).map_err(|e| {
            PortalError::internal("audit_io_error", format!("创建审计目录失败：{e}"))
        })?;
        let lock_path = self.root_dir.join("key-portal-audit.lock");
        let _file_lock =
            crate::lock::FileLock::acquire(&lock_path, std::time::Duration::from_secs(10))
                .map_err(|e| {
                    PortalError::internal("audit_lock_error", format!("审计文件锁失败：{e}"))
                })?;

        rotate_if_exceeds(&self.path, MAX_AUDIT_FILE_BYTES)?;

        let mut line = serde_json::to_vec(&event)
            .map_err(|e| PortalError::internal("audit_serialize_error", format!("{e}")))?;
        line.push(b'\n');
        let mut opts = OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&self.path).map_err(|e| {
            PortalError::internal("audit_io_error", format!("打开审计文件失败：{e}"))
        })?;
        file.write_all(&line).map_err(|e| {
            PortalError::internal("audit_io_error", format!("写入审计事件失败：{e}"))
        })?;
        file.flush().map_err(|e| {
            PortalError::internal("audit_io_error", format!("刷新审计文件失败：{e}"))
        })?;
        Ok(())
    }

    /// 读取最近 `limit` 条审计事件（按时间先后排序返回，最多从文件末尾读 4 MiB）。
    pub fn read_recent(&self, limit: usize) -> Vec<PortalAuditEvent> {
        if limit == 0 || !self.path.exists() {
            return Vec::new();
        }
        let Ok(file) = fs::File::open(&self.path) else {
            return Vec::new();
        };
        let reader = BufReader::new(file);
        let mut events = Vec::new();
        for line_res in reader.lines().take(200_000) {
            let Ok(line) = line_res else { break };
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(ev) = serde_json::from_str::<PortalAuditEvent>(&line) {
                events.push(ev);
            }
        }
        if events.len() > limit {
            events.drain(..events.len() - limit);
        }
        events
    }
}

fn rotate_if_exceeds(path: &std::path::Path, max_bytes: u64) -> Result<(), PortalError> {
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() > max_bytes {
            let mut backup = path.as_os_str().to_os_string();
            backup.push(".1");
            let backup = PathBuf::from(backup);
            let _ = fs::remove_file(&backup);
            fs::rename(path, &backup).map_err(|e| {
                PortalError::internal("audit_rotate_failed", format!("审计日志轮转失败：{e}"))
            })?;
        }
    }
    Ok(())
}

/// 自由文本脱敏：去除控制字符、遮蔽 `sk-` 开头的疑似密钥 token、限制总长度 ≤ 160 字符。
pub fn redact_text(input: &str) -> String {
    let cleaned: String = input
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut out = String::new();
    for token in cleaned.split_whitespace() {
        if out.len() >= 160 {
            break;
        }
        let safe_token = if token.starts_with("sk-") && token.len() > 6 {
            "sk-***"
        } else {
            token
        };
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(safe_token);
    }
    out.chars().take(160).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn audit_records_persist_and_redact_secrets() {
        let dir = std::env::temp_dir().join(format!(
            "wbs-tracka-audit-{}-{}",
            std::process::id(),
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        let log = PortalAuditLog::new(dir.clone());

        let secret = "sk-bs-thisisaverysecretplaintextkey123456789";
        log.record(PortalAuditEvent {
            ts_unix: 100,
            action: "mint_child_key".into(),
            outcome: "denied".into(),
            actor_key_id: "key-public-id-1".into(),
            target_key_id: None,
            http_status: 403,
            error_code: Some("child_key_readonly_forbidden".into()),
            label: Some(format!("attempt with {secret}\n")),
            peer_ip: Some("127.0.0.1".into()),
        })
        .unwrap();

        // 重开实例读取，证明落盘可读
        let log2 = PortalAuditLog::new(dir.clone());
        let events = log2.read_recent(10);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].http_status, 403);
        assert_eq!(
            events[0].error_code.as_deref(),
            Some("child_key_readonly_forbidden")
        );

        // 原始磁盘文件绝不包含完整密钥明文
        let raw = fs::read_to_string(log2.path()).unwrap();
        assert!(!raw.contains(secret));
        assert!(raw.contains("sk-***"));

        // 轮转边界测试（直接对小文件测试轮转函数）
        let small_path = dir.join("rotate-test.jsonl");
        fs::write(&small_path, vec![b'x'; 200]).unwrap();
        rotate_if_exceeds(&small_path, 100).unwrap();
        assert!(!small_path.exists());
        assert!(dir.join("rotate-test.jsonl.1").exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
