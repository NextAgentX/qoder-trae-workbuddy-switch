//! P4 技能清单来源抽象：生产实现读本机 Library，测试用注入 mock。
//!
//! 对应上游 Magpie `HubRemoteSkills` 接口（`hub_skills.go:49`）：归档端点通过该接口
//! 取技能名与文件；接口读失败按上游语义返回 503（绝不回落到「空清单」，否则 pull.sh
//! 会把本机已拉取的技能当作已在 Library 消失而误删）。

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use buddy_switch_core::modules::fusion_skills_pull::SkillInput;
use buddy_switch_core::modules::region::Region;

use crate::state::GatewayState;

/// 技能清单来源。生产实现 [`GatewaySkillsSource`] 读本机 skills 目录；测试用
/// [`MockSkillsSource`] 注入固定清单 / 开关 / 预算 / 读错误。
pub trait SkillsSource: Send + Sync {
    /// 网关是否已在局域网共享（上游 `sharedWith`）。本仓无独立 LAN 共享字段，
    /// 映射到 [`GatewayConfig::allow_non_loopback`](crate::state::GatewayConfig)：
    /// 仅当允许非回环监听时，远程对端才被视为「经共享调用」。
    fn shared(&self) -> bool;

    /// 待归档技能；`Err` 对应上游「Library 读不到」→ 503。
    fn skills(&self) -> Result<Vec<SkillInput>, String>;

    /// 归档总量预算（字节）；`None` 用上游默认 `SKILLS_ARCHIVE_MAX`。
    fn max_total_bytes(&self) -> Option<u64> {
        None
    }
}

/// 生产来源：扫描 CN / Global 两个用户级 skills 目录。
pub struct GatewaySkillsSource {
    gateway: Arc<GatewayState>,
}

impl GatewaySkillsSource {
    pub fn new(gateway: Arc<GatewayState>) -> Self {
        Self { gateway }
    }
}

impl SkillsSource for GatewaySkillsSource {
    fn shared(&self) -> bool {
        self.gateway
            .config
            .try_read()
            .map(|cfg| cfg.allow_non_loopback)
            .unwrap_or(false)
    }

    fn skills(&self) -> Result<Vec<SkillInput>, String> {
        let mut out = Vec::new();
        for region in [Region::Cn, Region::Global] {
            let dir = buddy_switch_core::modules::skill::skills_dir_for(region);
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if !buddy_switch_core::modules::fusion_skills_pull::skill_name_allowed(&name) {
                    continue;
                }
                let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
                let missing = collect_files(&path, &mut files).is_err();
                out.push(SkillInput {
                    name,
                    files,
                    exec: Vec::new(),
                    missing,
                });
            }
        }
        Ok(out)
    }
}

/// 递归收集技能目录下的普通文件；相对路径统一用 `/`。任一文件读不到即 `Err`
/// （对齐上游：在册技能此刻读不到是错误，不静默剔除）。
fn collect_files(dir: &Path, files: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let rel = path
            .strip_prefix(dir)
            .map_err(|e| e.to_string())?
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if path.is_dir() {
            collect_files(&path, files)?;
        } else if path.is_file() {
            let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
            files.insert(rel, bytes);
        }
    }
    Ok(())
}

/// 测试注入来源。
pub struct MockSkillsSource {
    pub shared: bool,
    pub skills: Vec<SkillInput>,
    pub max_total_bytes: Option<u64>,
    /// `Some` 时 [`skills`](SkillsSource::skills) 直接返回该错误 → 503。
    pub read_error: Option<String>,
}

impl MockSkillsSource {
    pub fn new(shared: bool, skills: Vec<SkillInput>) -> Self {
        Self {
            shared,
            skills,
            max_total_bytes: None,
            read_error: None,
        }
    }
}

impl SkillsSource for MockSkillsSource {
    fn shared(&self) -> bool {
        self.shared
    }

    fn skills(&self) -> Result<Vec<SkillInput>, String> {
        match &self.read_error {
            Some(err) => Err(err.clone()),
            None => Ok(self.skills.clone()),
        }
    }

    fn max_total_bytes(&self) -> Option<u64> {
        self.max_total_bytes
    }
}
