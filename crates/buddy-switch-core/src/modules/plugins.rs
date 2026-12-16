//! E2 / E3 / E4 · 插件骨架（声明式优先，默认保守）。
//!
//! ## 范围与边界（方向稿 E2 / E3 / E4）
//!
//! - **三类插件**：出口插件（账号源 → 网关）、入口插件（客户端 → 网关）、平台插件
//!   （账号库 + 签到 + 切号）。本骨架只固化**清单形状与裁决规则**，不执行任何脚本插件。
//! - **外部插件默认不加载**：`~/.buddy-switch/plugins/<id>/manifest.json` 即便存在，
//!   也必须用户在设置里显式启用；未信任一律不执行。
//! - **信任模型**：显式信任 → SHA-256 钉扎 → 权限声明 → 审计记录。脚本插件
//!   （subprocess / daemon）推迟到威胁模型拍板后开放，且仅出口方向。
//! - 本阶段**不做**：插件市场、沙箱、运行期启停 / 排序状态持久化（I3 接线点，见 spec）。
//!
//! ## 红线
//!
//! 插件清单不得承载凭据；裁决失败时不产生任何写操作。跨号池严格隔离 —— 插件不允许
//! 读写 `~/.buddy-switch/` 下其他作用域的账号库（E 风险与边界）。

use serde::Deserialize;

/// 插件种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    /// 出口插件：账号源 → 网关。
    Export,
    /// 入口插件：客户端 → 网关。
    Entry,
    /// 平台插件：账号库 + 签到 + 切号。
    Platform,
}

/// 平台 / 插件成熟度分级（E4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginLevel {
    /// 官方（随仓发布）。
    Official,
    /// 社区（外部贡献，已评审）。
    Community,
    /// 实验（默认隐藏 / 不加载，验证后升级）。
    Experimental,
}

/// 插件权限声明（最小权限；未声明即拒绝对应动作）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginPermissions {
    /// 读配置。
    #[serde(default)]
    pub read_config: bool,
    /// 写配置。
    #[serde(default)]
    pub write_config: bool,
    /// 切换账号。
    #[serde(default)]
    pub switch_account: bool,
    /// 签到。
    #[serde(default)]
    pub checkin: bool,
}

/// 信任策略（E3）：未信任不执行；哈希钉扎不符拒绝。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TrustPolicy {
    /// 是否显式信任。
    #[serde(default)]
    pub trusted: bool,
    /// 钉扎的 SHA-256（十六进制）；`None` 表示暂无钉扎。
    #[serde(default)]
    pub sha256: Option<String>,
}

impl Default for TrustPolicy {
    fn default() -> Self {
        Self {
            trusted: false,
            sha256: None,
        }
    }
}

/// 插件清单（`plugins/<id>/manifest.json` 的解析形状）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    /// 插件稳定标识。
    pub id: String,
    /// 展示名。
    pub name: String,
    pub kind: PluginKind,
    pub level: PluginLevel,
    /// 用户是否已启用；外部插件默认 `false`（默认保守）。
    #[serde(default)]
    pub enabled: bool,
    pub permissions: PluginPermissions,
    #[serde(default)]
    pub trust: TrustPolicy,
    /// 允许访问的端点白名单（声明式优先；空 = 不允许外联）。
    #[serde(default)]
    pub endpoints: Vec<String>,
    /// 备注（不进 UI 主流程文案）。
    #[serde(default)]
    pub note: Option<String>,
}

/// 一次插件动作的授权裁决结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadDecision {
    /// 允许加载 / 执行。
    Allow,
    /// 未启用（外部插件默认不加载）。
    DisabledByDefault,
    /// 未显式信任。
    Untrusted,
    /// 钉扎哈希与实际产物不符。
    HashMismatch,
    /// 写类动作未在权限清单中声明。
    WritePermissionUndeclared,
}

/// 插件动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginAction {
    ReadConfig,
    WriteConfig,
    SwitchAccount,
    Checkin,
}

impl PluginAction {
    /// 该动作是否属于写类动作（需要显式声明对应权限）。
    fn is_write(self) -> bool {
        matches!(
            self,
            PluginAction::WriteConfig | PluginAction::SwitchAccount
        )
    }
}

/// 加载前置裁决：清单本身能否被加载。
///
/// 顺序：启用 → 信任 → 哈希钉扎。任一不满足即 fail-closed，不继续往下走。
pub fn evaluate_load(manifest: &PluginManifest, expected_sha256: Option<&str>) -> LoadDecision {
    if !manifest.enabled {
        return LoadDecision::DisabledByDefault;
    }
    if !manifest.trust.trusted {
        return LoadDecision::Untrusted;
    }
    if let Some(expected) = expected_sha256 {
        match &manifest.trust.sha256 {
            Some(pinned) if pinned.eq_ignore_ascii_case(expected) => {}
            _ => return LoadDecision::HashMismatch,
        }
    }
    LoadDecision::Allow
}

/// 动作授权裁决：信任通过后，再校验对应权限是否显式声明。
///
/// 写类动作（写配置 / 切号）未声明 ⇒ [`LoadDecision::WritePermissionUndeclared`]。
pub fn authorize(manifest: &PluginManifest, action: PluginAction) -> Result<(), LoadDecision> {
    match evaluate_load(manifest, None) {
        LoadDecision::Allow => {}
        other => return Err(other),
    }
    let permitted = match action {
        PluginAction::ReadConfig => manifest.permissions.read_config,
        PluginAction::WriteConfig => manifest.permissions.write_config,
        PluginAction::SwitchAccount => manifest.permissions.switch_account,
        PluginAction::Checkin => manifest.permissions.checkin,
    };
    if action.is_write() && !permitted {
        return Err(LoadDecision::WritePermissionUndeclared);
    }
    if !permitted {
        return Err(LoadDecision::WritePermissionUndeclared);
    }
    Ok(())
}

/// 审计记录骨架（E3：每次调用留痕）。
///
/// I2 阶段只保存在内存；持久化到运行日志 / 台账由后续接线完成（见
/// `docs/specs/PLATFORM-PLUGIN-MANIFEST.md` 开放问题）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginAuditEntry {
    /// Unix 秒级时间戳。
    pub ts: i64,
    /// 插件 id。
    pub plugin_id: String,
    /// 动作描述。
    pub action: String,
    /// 裁决结论（[`LoadDecision`] 的可读名）。
    pub decision: String,
}

/// 内存审计台账（有界：超过上限丢弃最旧条目）。
#[derive(Debug, Clone, Default)]
pub struct PluginAuditLog {
    entries: Vec<PluginAuditEntry>,
    capacity: usize,
}

impl PluginAuditLog {
    /// 新建台账，`capacity` 为保留条目上限。
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: Vec::new(),
            capacity: capacity.max(1),
        }
    }

    /// 追加一条记录（超上限丢弃最旧）。
    pub fn record(&mut self, entry: PluginAuditEntry) {
        self.entries.push(entry);
        if self.entries.len() > self.capacity {
            self.entries.remove(0);
        }
    }

    /// 只读遍历。
    pub fn entries(&self) -> &[PluginAuditEntry] {
        &self.entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_manifest() -> PluginManifest {
        PluginManifest {
            id: "sample".to_string(),
            name: "样本插件".to_string(),
            kind: PluginKind::Platform,
            level: PluginLevel::Community,
            enabled: true,
            permissions: PluginPermissions::default(),
            trust: TrustPolicy::default(),
            endpoints: vec![],
            note: None,
        }
    }

    /// 未启用 ⇒ DisabledByDefault（外部插件默认不加载）。
    #[test]
    fn disabled_plugin_is_rejected_as_disabled_by_default() {
        let mut manifest = sample_manifest();
        manifest.enabled = false;
        assert_eq!(
            evaluate_load(&manifest, None),
            LoadDecision::DisabledByDefault
        );
    }

    /// 已启用但未信任 ⇒ Untrusted（未信任插件不执行）。
    #[test]
    fn untrusted_plugin_is_rejected() {
        let manifest = sample_manifest();
        assert_eq!(evaluate_load(&manifest, None), LoadDecision::Untrusted);
    }

    /// 信任通过但钉扎哈希不符 ⇒ HashMismatch。
    #[test]
    fn hash_mismatch_is_rejected() {
        let mut manifest = sample_manifest();
        manifest.trust.trusted = true;
        manifest.trust.sha256 = Some("deadbeef".to_string());
        assert_eq!(
            evaluate_load(&manifest, Some("cafebabe")),
            LoadDecision::HashMismatch
        );
        assert_eq!(
            evaluate_load(&manifest, Some("deadbeef")),
            LoadDecision::Allow
        );
    }

    /// 写类动作未声明权限 ⇒ WritePermissionUndeclared（默认拒绝）。
    #[test]
    fn undeclared_write_permission_is_rejected() {
        let mut manifest = sample_manifest();
        manifest.enabled = true;
        manifest.trust.trusted = true;
        // 连读权限都没给：读也拒绝。
        assert_eq!(
            authorize(&manifest, PluginAction::ReadConfig),
            Err(LoadDecision::WritePermissionUndeclared)
        );
        // 只声明读：写配置 / 切号仍拒绝。
        manifest.permissions.read_config = true;
        assert!(authorize(&manifest, PluginAction::ReadConfig).is_ok());
        assert_eq!(
            authorize(&manifest, PluginAction::WriteConfig),
            Err(LoadDecision::WritePermissionUndeclared)
        );
        assert_eq!(
            authorize(&manifest, PluginAction::SwitchAccount),
            Err(LoadDecision::WritePermissionUndeclared)
        );

        // 声明写权限后放行。
        manifest.permissions.write_config = true;
        assert!(authorize(&manifest, PluginAction::WriteConfig).is_ok());
    }

    /// 实验级插件默认不可加载（level 不参与裁决，但清单形状要可往返解析）。
    #[test]
    fn experimental_manifest_round_trips_from_json() {
        let raw = r#"{
            "id": "minimax-code",
            "name": "MiniMax Code",
            "kind": "platform",
            "level": "experimental",
            "enabled": false,
            "permissions": { "readConfig": false, "writeConfig": false, "switchAccount": false, "checkin": false },
            "trust": { "trusted": false, "sha256": null },
            "endpoints": []
        }"#;
        let manifest: PluginManifest = serde_json::from_str(raw).expect("样本 JSON 应可解析");
        assert_eq!(manifest.level, PluginLevel::Experimental);
        assert!(!manifest.enabled);
        assert_eq!(
            evaluate_load(&manifest, None),
            LoadDecision::DisabledByDefault
        );
    }

    /// 审计台账有界：超上限丢弃最旧条目。
    #[test]
    fn audit_log_is_bounded() {
        let mut log = PluginAuditLog::new(3);
        for i in 0..5 {
            log.record(PluginAuditEntry {
                ts: i,
                plugin_id: "sample".into(),
                action: "read".into(),
                decision: "Allow".into(),
            });
        }
        assert_eq!(log.entries().len(), 3);
        assert_eq!(log.entries()[0].ts, 2);
    }
}
