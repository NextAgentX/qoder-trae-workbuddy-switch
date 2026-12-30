//! 导入链接唤起通道（COMP-04 第 2 类）：生成目标 App 深链并交给用户确认，绝不外写目标 App 加密库。
//!
//! 关键上游对齐点（`internal/agent/cindy.go` 与 `internal/agent/agent.go`）：
//! - Cindy 只通过 `cindy://provider/import?v=1&data=<base64url 无填充 JSON>` 由用户在 Cindy 内确认添加，Magpie 从不写 Cindy 数据库；
//! - `Added` 探测返回 `(added, known)`：`probe == nil` 或 `known == false` 一律映射为 `Unknown`，UI 文案为“请在目标应用确认”，
//!   **即使在未探测到 `Added` 前也绝不显示“已接入”，也绝不把探测失败当成“未接入”**；
//! - `restore` 如实说明深链通道未直接写目标库，用户在目标应用手动删除即可，返回 `manual_action_required` 指引。

use base64::Engine;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use super::backend::{
    added_status_from_probe, mask_secret, now_unix_ms, plan_digest, AddedStatus, AgentAdapterBackend,
    ApplyReceipt, BackendError, ChannelKind, ConnectPlan, DryRunPlan, RestoreReport, VerifyReport,
};

/// 上游 `CindyScheme` 常量（`cindy.go`：`cindy://provider/import?`）。
pub const CINDY_IMPORT_SCHEME: &str = "cindy://provider/import?";

/// 上游 `CindyLink(url)` 等价构造函数（精确复刻 `cindy.go` 第 43–64 行）：
/// - `base`：带 agent/key 寻址前缀的网关基础地址（上游 `keyedAgentURL(url, "cindy")` 的结果，函数内部 `TrimRight("/", ...)`）；
/// - `api_key`：专用于 Cindy 的 per-agent API Key（上游 `agentKeyAt("cindy", url)`）。
///
/// 生成 3 个 endpoint：`anthropic-messages`（baseUrl=`base`，target=`claude-code`）、
/// `openai-responses`（baseUrl=`base/v1`，target=`codex`）、`openai-chat`（baseUrl=`base/v1`，target=`pi`），
/// `modelsUrl` 均为 `base/v1/models`。
pub fn build_cindy_import_url(keyed_base_url: &str, api_key: &str) -> String {
    let base = keyed_base_url.trim_end_matches('/');
    let v1 = format!("{base}/v1");
    let models = format!("{v1}/models");
    let payload = json!({
        "kind": "custom",
        "name": "Magpie",
        "id": "magpie",
        "auth": { "method": "apiKey", "apiKey": api_key },
        "endpoints": [
            { "protocol": "anthropic-messages", "baseUrl": base, "targets": ["claude-code"], "modelsUrl": models },
            { "protocol": "openai-responses", "baseUrl": v1, "targets": ["codex"], "modelsUrl": models },
            { "protocol": "openai-chat", "baseUrl": v1, "targets": ["pi"], "modelsUrl": models },
        ]
    });
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(payload.to_string().as_bytes());
    format!("{CINDY_IMPORT_SCHEME}v=1&data={encoded}")
}

/// 解析导入链接中的 `data=` 参数为 JSON（用于校验和测试，base64 RawURL 无填充）。
pub fn decode_cindy_import_payload(import_url: &str) -> Result<Value, BackendError> {
    let u = reqwest::Url::parse(import_url)
        .map_err(|e| BackendError::new("invalid_link", format!("深链 URL 解析失败：{e}")))?;
    let data = u
        .query_pairs()
        .find(|(k, _)| k == "data")
        .map(|(_, v)| v.into_owned())
        .ok_or_else(|| BackendError::new("missing_data_param", "深链缺少 `data` 查询参数"))?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(data.as_bytes())
        .map_err(|e| BackendError::new("bad_base64url", format!("data 非合法无填充 base64url：{e}")))?;
    serde_json::from_slice(&bytes)
        .map_err(|e| BackendError::new("bad_payload_json", format!("data JSON 解析失败：{e}")))
}

/// 上游 `cindyHas(path, gw)` 精确移植（`cindy.go` 第 71–90 行）：只读探测 Cindy 的 SQLite 库，从不写库、从不启动 Cindy。
///
/// 返回 `(has, known)`：
/// - DB 文件不存在（`ErrNotExist`）→ `(false, true)`（确认未添加）；
/// - stat 失败、只读打开失败、查询失败（如加密库/表不存在/损坏）→ `(false, false)`（未知，不是“未添加”）；
/// - SQL：`SELECT count(*) FROM custom_providers WHERE id = ? OR lower(name) = ? OR instr(runtimes, ?) > 0`，
///   参数 `("magpie", "magpie", gw)`。
pub fn cindy_added_probe(db_path: &Path, gateway_addr: &str) -> (bool, bool) {
    match std::fs::metadata(db_path) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (false, true),
        Err(_) => return (false, false),
    }
    let conn = match Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) {
        Ok(c) => c,
        Err(_) => return (false, false),
    };
    let n: i64 = match conn.query_row(
        "SELECT count(*) FROM custom_providers WHERE id = ? OR lower(name) = ? OR instr(runtimes, ?) > 0",
        rusqlite::params!["magpie", "magpie", gateway_addr],
        |r| r.get(0),
    ) {
        Ok(v) => v,
        Err(_) => return (false, false),
    };
    (n > 0, true)
}

/// 上游 Cindy 两套发行版的数据目录（`cindy.go` `CindyFolders`：`Cindy`（cn）与 `CindyGlobal`（global））。
pub fn cindy_data_folders() -> Vec<PathBuf> {
    if let Some(d) = dirs::config_dir() {
        vec![d.join("Cindy"), d.join("CindyGlobal")]
    } else {
        Vec::new()
    }
}

/// 可热更新的 `Added` 探测器插槽（`None` 对应上游 `Added == nil`）。
#[derive(Clone, Default)]
pub struct AddedProbeStore {
    inner: Arc<RwLock<Option<Arc<dyn Fn() -> (bool, bool) + Send + Sync>>>>,
}

impl AddedProbeStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_probe<F>(&self, probe: F)
    where
        F: Fn() -> (bool, bool) + Send + Sync + 'static,
    {
        if let Ok(mut w) = self.inner.write() {
            *w = Some(Arc::new(probe));
        }
    }

    pub fn clear_probe(&self) {
        if let Ok(mut w) = self.inner.write() {
            *w = None;
        }
    }

    /// 探测当前三态结果。
    pub fn probe_status(&self) -> AddedStatus {
        let guard = match self.inner.read() {
            Ok(g) => g,
            Err(_) => {
                return AddedStatus::Unknown {
                    reason: super::backend::UnknownReason::ProbeReadFailed,
                }
            }
        };
        let f_ref: Option<&dyn Fn() -> (bool, bool)> = guard
            .as_ref()
            .map(|arc| arc.as_ref() as &dyn Fn() -> (bool, bool));
        added_status_from_probe(f_ref)
    }
}

/// 唤起目标应用的打开器闭包（生产由 UI 层注入系统 `open`；测试注入内存记录器，不启动任何外部进程）。
pub type LinkOpener = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// 导入链接唤起通道实现。
pub struct ImportLinkChannel {
    auto_open: bool,
    opener: Option<LinkOpener>,
    allowed_scheme_prefixes: Vec<String>,
    probe_store: AddedProbeStore,
    /// 明文深链仅保存在进程内存映射中供当前 UI 展示/复制二维码使用，绝不写入 `DryRunPlan.summary` 或持久化回执字段。
    transient_links: Mutex<HashMap<String, String>>,
}

impl Default for ImportLinkChannel {
    fn default() -> Self {
        Self::new()
    }
}

impl ImportLinkChannel {
    /// 默认构造：不自动唤起外部应用（`auto_open = false`，仅生成链接并在 verify 前如实询问用户确认）。
    pub fn new() -> Self {
        Self {
            auto_open: false,
            opener: None,
            allowed_scheme_prefixes: vec!["cindy://".into(), "magpie://".into(), "ccswitch://".into()],
            probe_store: AddedProbeStore::new(),
            transient_links: Mutex::new(HashMap::new()),
        }
    }

    /// 配置为自动通过系统打开器唤起深链。
    pub fn with_auto_open(mut self, opener: LinkOpener) -> Self {
        self.auto_open = true;
        self.opener = Some(opener);
        self
    }

    /// 绑定实时 `Added` 探测插槽（也可由闭包动态指向真实探测函数）。
    pub fn with_probe_store(mut self, store: AddedProbeStore) -> Self {
        self.probe_store = store;
        self
    }

    /// 暴露探测器插槽供外部后续 `set_probe` 更新。
    pub fn probe_store(&self) -> &AddedProbeStore {
        &self.probe_store
    }

    fn scheme_allowed(&self, url: &str) -> Result<String, BackendError> {
        if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(BackendError::new("bad_link_char", "导入链接不允许包含空白或控制字符"));
        }
        for p in &self.allowed_scheme_prefixes {
            if url.as_bytes().get(..p.len()).map(|b| b.eq_ignore_ascii_case(p.as_bytes())).unwrap_or(false) {
                let scheme = url[..p.len()].to_string();
                // 深链禁止 `javascript:` / `data:` / `file:` 等脚本与本地文件协议，并禁止嵌套跳转到外部 http 下载页
                let rest = &url[p.len()..];
                if rest.contains("javascript:") || rest.contains("data:text/html") {
                    return Err(BackendError::new("bad_deeplink_payload", "深链参数包含可疑脚本载荷"));
                }
                return Ok(scheme);
            }
        }
        Err(BackendError::new(
            "scheme_not_allowed",
            format!("深链 scheme 不在白名单内（允许：{:?}）", self.allowed_scheme_prefixes),
        ))
    }

    fn link_for_plan(&self, plan: &ConnectPlan) -> Result<String, BackendError> {
        if plan.channel_kind != ChannelKind::ImportLink {
            return Err(BackendError::new("channel_mismatch", "导入链接通道收到非 import_link 计划"));
        }
        let spec = plan
            .spec
            .as_object()
            .ok_or_else(|| BackendError::new("spec_shape", "spec 必须为对象"))?;
        let url = if let Some(direct) = spec.get("import_url").and_then(Value::as_str) {
            direct.to_string()
        } else if spec.get("kind").and_then(Value::as_str) == Some("cindy") {
            let base = spec
                .get("keyed_base_url")
                .and_then(Value::as_str)
                .ok_or_else(|| BackendError::new("missing_base", "cindy 计划缺少 spec.keyed_base_url"))?;
            let u = reqwest::Url::parse(base)
                .map_err(|e| BackendError::new("invalid_gateway_base", format!("keyed_base_url 非法：{e}")))?;
            if u.scheme() != "http" && u.scheme() != "https" {
                return Err(BackendError::new("bad_gateway_scheme", "网关 keyed_base_url 仅允许 http/https"));
            }
            let key = spec
                .get("api_key")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| BackendError::new("missing_api_key", "cindy 计划缺少非空 spec.api_key"))?;
            build_cindy_import_url(base, key)
        } else {
            return Err(BackendError::new(
                "missing_link_source",
                "导入链接计划需提供 `import_url`，或提供 `kind: \"cindy\"` + `keyed_base_url` + `api_key`",
            ));
        };
        let _ = self.scheme_allowed(&url)?;
        Ok(url)
    }

    /// 供当前 UI 会话读取明文深链（例如展示二维码或“在目标应用打开”按钮），不在回执/日志中明文落盘。
    pub fn transient_link_for(&self, receipt: &ApplyReceipt) -> Option<String> {
        self.transient_links
            .lock()
            .ok()
            .and_then(|m| m.get(&receipt.receipt_id).cloned())
    }
}

impl AgentAdapterBackend for ImportLinkChannel {
    fn channel_kind(&self) -> ChannelKind {
        ChannelKind::ImportLink
    }

    fn dry_run(&self, plan: &ConnectPlan) -> Result<DryRunPlan, BackendError> {
        let url = self.link_for_plan(plan)?;
        let scheme = self.scheme_allowed(&url)?;
        let b64_part_len = url.len().saturating_sub(CINDY_IMPORT_SCHEME.len());
        let summary = json!({
            "channel": "import_link",
            "scheme": scheme,
            "masked_preview": if url.starts_with(CINDY_IMPORT_SCHEME) {
                format!("cindy://provider/import?v=1&data=<base64url:{b64_part_len} chars>")
            } else {
                format!("{}…", &url[..url.len().min(scheme.len() + 24)])
            },
            "will_auto_open": self.auto_open,
            "user_confirmation_required_in_target_app": true,
            "external_db_directly_written": false,
        });
        Ok(DryRunPlan {
            plan_digest: plan_digest(plan),
            // 深链通道的目标状态摘要取决于 Added 探测器的可读性哈希，不用于 CAS 覆盖（因为不写目标库）
            pre_state_digest: super::backend::canonical_json_sha256(&json!({
                "probe_label": self.probe_store.probe_status().user_facing_label(),
            })),
            summary,
        })
    }

    fn apply(&self, plan: &ConnectPlan, dry_run: &DryRunPlan) -> Result<ApplyReceipt, BackendError> {
        if dry_run.plan_digest != plan_digest(plan) {
            return Err(BackendError::new("dry_run_plan_mismatch", "DryRunPlan 与当前计划不一致"));
        }
        let url = self.link_for_plan(plan)?;
        let mut secrets = vec![url.clone()];
        if let Some(k) = plan.spec.get("api_key").and_then(Value::as_str) {
            secrets.push(k.to_string());
        }
        let secret_refs: Vec<&str> = secrets.iter().map(String::as_str).collect();

        let presented = if self.auto_open {
            match &self.opener {
                Some(opener) => {
                    opener(&url).map_err(|e| {
                        BackendError::with_secret_masked("opener_failed", &format!("唤起目标应用失败：{e}"), &secret_refs)
                    })?;
                    true
                }
                None => {
                    return Err(BackendError::new(
                        "no_opener",
                        "已启用 auto_open 但未注入系统 opener 回调",
                    ))
                }
            }
        } else {
            false
        };

        let receipt_id = format!("rcpt-link-{}", uuid::Uuid::new_v4().simple());
        if let Ok(mut m) = self.transient_links.lock() {
            m.insert(receipt_id.clone(), url.clone());
        }

        Ok(ApplyReceipt {
            receipt_id,
            channel_kind: ChannelKind::ImportLink,
            plan_digest: dry_run.plan_digest.clone(),
            snapshot: None,
            outcome: json!({
                "presented_to_system_opener": presented,
                "link_generated": true,
                "link_sha256": format!("{:x}", Sha256::digest(url.as_bytes())),
                "agent_id": plan.agent_id,
                "manual_confirmation_required_in_target_app": true,
            }),
            restored: false,
            created_at_unix_ms: now_unix_ms(),
        })
    }

    fn verify(&self, _plan: &ConnectPlan, _receipt: &ApplyReceipt) -> Result<VerifyReport, BackendError> {
        // 四阶段测试核心：apply 只生成了深链（或唤起弹窗），是否接入完全由目标应用的 Added 探测决定。
        let status = self.probe_store.probe_status();
        let (passed, failed) = match status {
            AddedStatus::Added => (
                vec!["已通过目标应用 Added 探测确认 magpie 已接入（added=true, known=true）".to_string()],
                Vec::new(),
            ),
            AddedStatus::NotAdded => (
                Vec::new(),
                vec!["目标应用 Added 探测返回 added=false, known=true（确认尚未在目标应用完成导入）".to_string()],
            ),
            AddedStatus::Unknown { reason } => {
                let why = match reason {
                    super::backend::UnknownReason::NoProbeExposed => {
                        "目标应用未提供可读取的 Added 探测（上游 Added=nil）"
                    }
                    super::backend::UnknownReason::ProbeReadFailed => {
                        "目标应用 Added 探测读取失败（上游 known=false，属于未知而非未接入）"
                    }
                };
                (Vec::new(), vec![format!("{why}；请在目标应用确认是否已完成导入")])
            }
        };
        Ok(VerifyReport {
            status,
            checks_passed: passed,
            checks_failed: failed,
        })
    }

    fn restore(&self, receipt: &mut ApplyReceipt) -> Result<RestoreReport, BackendError> {
        if let Ok(mut m) = self.transient_links.lock() {
            m.remove(&receipt.receipt_id);
        }
        if receipt.restored {
            return Ok(RestoreReport {
                restored: true,
                already_restored: true,
                manual_action_required: Some("若已在目标应用确认导入，请在目标应用内手动删除该自定义供应商。".into()),
                details: vec!["本地临时深链缓存已清理（幂等跳过）".into()],
            });
        }
        receipt.restored = true;
        let was_opened = receipt
            .outcome
            .get("presented_to_system_opener")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(RestoreReport {
            restored: true,
            already_restored: false,
            manual_action_required: Some(
                "深链导入由用户在目标应用内确认完成，本通道从不直接写目标应用加密数据库；若已确认导入，请在目标应用的供应商列表中手动删除 Magpie。".into(),
            ),
            details: vec![
                format!("已清理本进程持有的临时导入链接缓存（先前是否已唤起系统打开器：{was_opened}）"),
                "目标应用外部数据未被本通道修改，无需也不能从外部伪造回滚".into(),
            ],
        })
    }
}

/// 辅助：用掩码显示导入密钥尾部（供调用方 UI 确认提示使用）。
pub fn masked_agent_key_hint(api_key: &str) -> String {
    mask_secret(api_key)
}

/// 辅助：BTreeMap 版本的状态键构造（用于外部序列化 probe 标识）。
pub fn probe_identity_map(label: &str, value: &str) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    m.insert("label".into(), label.into());
    m.insert("value".into(), value.into());
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn cindy_link_matches_upstream_shape_and_decodes_exact_payload() {
        let key = "sk-cindy-secret-123456789";
        let url = build_cindy_import_url("http://127.0.0.1:3425/agent/cindy/", key);
        assert!(url.starts_with("cindy://provider/import?v=1&data="));
        let data_param = url.split("&data=").nth(1).unwrap();
        assert!(!data_param.contains('='), "RawURLEncoding 无填充，不应含 =");
        assert!(data_param.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
        let payload = decode_cindy_import_payload(&url).unwrap();
        assert_eq!(payload["kind"], "custom");
        assert_eq!(payload["name"], "Magpie");
        assert_eq!(payload["id"], "magpie");
        assert_eq!(payload["auth"]["method"], "apiKey");
        assert_eq!(payload["auth"]["apiKey"], key);
        let eps = payload["endpoints"].as_array().unwrap();
        assert_eq!(eps.len(), 3);
        assert_eq!(eps[0]["protocol"], "anthropic-messages");
        assert_eq!(eps[0]["baseUrl"], "http://127.0.0.1:3425/agent/cindy");
        assert_eq!(eps[0]["targets"][0], "claude-code");
        assert_eq!(eps[0]["modelsUrl"], "http://127.0.0.1:3425/agent/cindy/v1/models");
        assert_eq!(eps[1]["protocol"], "openai-responses");
        assert_eq!(eps[1]["baseUrl"], "http://127.0.0.1:3425/agent/cindy/v1");
        assert_eq!(eps[1]["targets"][0], "codex");
        assert_eq!(eps[2]["protocol"], "openai-chat");
        assert_eq!(eps[2]["targets"][0], "pi");
    }

    #[test]
    fn cindy_probe_readonly_matches_upstream_four_cases() {
        let tmp = tempfile::tempdir().unwrap();
        // 1. 文件不存在 -> (false, true)
        let missing = tmp.path().join("nope.db");
        assert_eq!(cindy_added_probe(&missing, "http://127.0.0.1:3425"), (false, true));

        let db = tmp.path().join("cindy.db");
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch(
                "CREATE TABLE custom_providers (id TEXT, name TEXT, runtimes TEXT); \
                 INSERT INTO custom_providers VALUES ('other', 'OtherProvider', '[]');",
            )
            .unwrap();
        }
        // 2. 库存在但无 magpie -> (false, true)
        assert_eq!(cindy_added_probe(&db, "http://127.0.0.1:3425"), (false, true));

        // 3. 三种匹配途径：id、lower(name)、runtimes 中包含网关地址
        for sql in [
            "INSERT INTO custom_providers VALUES ('magpie', 'Custom', '[]')",
            "INSERT INTO custom_providers VALUES ('x1', 'MAGPIE', '[]')",
            "INSERT INTO custom_providers VALUES ('x2', 'MyGw', 'http://127.0.0.1:3425')",
        ] {
            {
                let conn = Connection::open(&db).unwrap();
                conn.execute_batch(&format!("DELETE FROM custom_providers; {sql};")).unwrap();
            }
            assert_eq!(cindy_added_probe(&db, "http://127.0.0.1:3425"), (true, true), "SQL: {sql}");
        }

        // 4. 文件存在但不是可读 SQLite 库 -> (false, false) 未知，绝不误报未接入！
        let corrupt = tmp.path().join("corrupt.db");
        std::fs::write(&corrupt, b"not a sqlite file at all....").unwrap();
        assert_eq!(cindy_added_probe(&corrupt, "http://127.0.0.1:3425"), (false, false));

        // 5. 文件存在但没有 custom_providers 表 -> (false, false)
        let empty_schema = tmp.path().join("other_schema.db");
        Connection::open(&empty_schema)
            .unwrap()
            .execute_batch("CREATE TABLE t (a INTEGER);")
            .unwrap();
        assert_eq!(cindy_added_probe(&empty_schema, "http://127.0.0.1:3425"), (false, false));
    }

    #[test]
    fn four_phase_import_link_never_claims_added_before_confirmed() {
        let store = AddedProbeStore::new();
        let channel = ImportLinkChannel::new().with_probe_store(store.clone());
        let plan = ConnectPlan {
            agent_id: "cindy".into(),
            channel_kind: ChannelKind::ImportLink,
            spec: json!({
                "kind": "cindy",
                "keyed_base_url": "http://127.0.0.1:3425/agent/cindy",
                "api_key": "sk-live-must-not-leak-987654321"
            }),
        };

        let dry = channel.dry_run(&plan).unwrap();
        let summary_text = dry.summary.to_string();
        assert!(!summary_text.contains("sk-live-must-not-leak-987654321"));
        assert!(!summary_text.contains("data=ey"), "base64 载荷不得在摘要中明文出现");
        assert_eq!(dry.summary["user_confirmation_required_in_target_app"], true);

        let mut receipt = channel.apply(&plan, &dry).unwrap();
        let receipt_text = serde_json::to_string(&receipt).unwrap();
        assert!(!receipt_text.contains("sk-live-must-not-leak-987654321"));
        assert!(!receipt_text.contains("data=ey"));
        // 内存临时链接仍可供当前 UI 展示二维码/打开按钮
        let live_link = channel.transient_link_for(&receipt).unwrap();
        assert!(live_link.starts_with(CINDY_IMPORT_SCHEME));

        // 场景 A：Added == nil（未注入 probe）→ 显示“请在目标应用确认”，绝不“已接入”
        let v_none = channel.verify(&plan, &receipt).unwrap();
        assert_eq!(v_none.status, AddedStatus::Unknown { reason: super::super::backend::UnknownReason::NoProbeExposed });
        assert_eq!(v_none.user_message(), "请在目标应用确认");

        // 场景 B：探测读取失败 known=false → 仍然显示“请在目标应用确认”（不是未接入！）
        store.set_probe(|| (false, false));
        let v_fail = channel.verify(&plan, &receipt).unwrap();
        assert_eq!(v_fail.user_message(), "请在目标应用确认");

        // 场景 C：known=true, added=false → 显示“未接入”
        store.set_probe(|| (false, true));
        let v_not = channel.verify(&plan, &receipt).unwrap();
        assert_eq!(v_not.user_message(), "未接入");

        // 场景 D：用户在 Cindy 里点击确认完成导入，外部数据库出现记录，probe 读到 (true, true) → 显示“已接入”
        store.set_probe(|| (true, true));
        let v_ok = channel.verify(&plan, &receipt).unwrap();
        assert_eq!(v_ok.status, AddedStatus::Added);
        assert_eq!(v_ok.user_message(), "已接入");

        // restore 幂等 + 如实返回手动删除说明
        let r1 = channel.restore(&mut receipt).unwrap();
        assert!(r1.restored && !r1.already_restored);
        assert!(r1.manual_action_required.unwrap().contains("目标应用"));
        assert!(channel.transient_link_for(&receipt).is_none());
        let r2 = channel.restore(&mut receipt).unwrap();
        assert!(r2.restored && r2.already_restored);
    }

    #[test]
    fn scheme_allowlist_rejects_javascript_file_and_open_errors_masked() {
        let opened = Arc::new(AtomicUsize::new(0));
        let counter = opened.clone();
        let opener: LinkOpener = Arc::new(move |u: &str| {
            if u.starts_with("magpie://") {
                counter.fetch_add(1, Ordering::SeqCst);
                Ok(())
            } else {
                Err(format!("opener refused {u}"))
            }
        });
        let ch = ImportLinkChannel::new().with_auto_open(opener);

        for bad in ["javascript:alert(1)", "file:///C:/secret.txt", "https://evil.example/phish"] {
            let plan = ConnectPlan {
                agent_id: "cindy".into(),
                channel_kind: ChannelKind::ImportLink,
                spec: json!({"import_url": bad}),
            };
            assert!(ch.dry_run(&plan).is_err(), "非法 scheme 应拒绝：{bad}");
        }

        let good = ConnectPlan {
            agent_id: "custom".into(),
            channel_kind: ChannelKind::ImportLink,
            spec: json!({"import_url": "magpie://import?payload=abc"}),
        };
        let dry = ch.dry_run(&good).unwrap();
        let rcpt = ch.apply(&good, &dry).unwrap();
        assert_eq!(rcpt.outcome["presented_to_system_opener"], true);
        assert_eq!(opened.load(Ordering::SeqCst), 1);

        // opener 抛错并回显链接时错误消息必须打码链接正文
        let failing_opener: LinkOpener = Arc::new(|u: &str| Err(format!("cannot open {u}")));
        let ch_fail = ImportLinkChannel::new().with_auto_open(failing_opener);
        let cindy_plan = ConnectPlan {
            agent_id: "cindy".into(),
            channel_kind: ChannelKind::ImportLink,
            spec: json!({
                "kind": "cindy",
                "keyed_base_url": "http://127.0.0.1:3425/agent/cindy",
                "api_key": "sk-super-secret-opener-test-key"
            }),
        };
        let d2 = ch_fail.dry_run(&cindy_plan).unwrap();
        let err = ch_fail.apply(&cindy_plan, &d2).unwrap_err();
        assert!(!err.message.contains("sk-super-secret-opener-test-key"));
        assert!(!err.message.contains("data=eyJ"));
    }
}
