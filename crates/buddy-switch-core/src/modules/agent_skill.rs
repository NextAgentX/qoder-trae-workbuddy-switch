//! Skills 中心（完整移植 cc-switch Skills 页）。
//!
//! 能力对照 cc-switch `services/skill/*` + `commands/skill.rs`：
//!
//! * **单一主副本**：`<store_dir>/agent-skills/store/<directory>/` 保存 Skill 文件；
//!   `<store_dir>/agent-skills/skills.json` 保存安装记录（含逐客户端启用矩阵 `apps`）。
//! * **逐客户端投影**：启用的客户端会在其 `skills/<directory>` 生成符号链接（失败或同步方式为
//!   `copy` 时复制整目录）；关闭 / 卸载 / 重新同步时相应地移除或重写。
//! * **仓库发现**：仓库列表（GitHub `owner/repo`）→ GitHub Trees API 找 `SKILL.md` →
//!   读取 frontmatter（name / description）得到可安装 Skill；结果短时缓存。
//! * **skills.sh 搜索**：`https://skills.sh/api/search`，结果同样可安装。
//! * **更新检查**：对比远端 `SKILL.md` 的 blob sha 与安装时记下的 `remoteSha`；更新即重新下载。
//! * **ZIP 安装 / 未管理 Skill 导入**：从 ZIP 或各客户端现已存在的 Skill 目录纳入本库。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::config::{atomic_write, home_dir, store_dir};
use super::mcp_center::{McpApp, McpApps};

// ---------------------------------------------------------------------------
// 数据模型
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SkillSettings {
    /// `copy` | `symlink`
    pub sync_method: String,
    /// `cc_switch`（本应用数据目录）| `unified`（`~/.agents/skills`）
    pub storage_location: String,
}

impl Default for SkillSettings {
    fn default() -> Self {
        Self {
            sync_method: if cfg!(windows) { "copy".into() } else { "symlink".into() },
            storage_location: "cc_switch".into(),
        }
    }
}

/// 已安装的 Skill（与 cc-switch `InstalledSkill` 同名字段）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSkill {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub directory: String,
    #[serde(default)]
    pub repo_host: Option<String>,
    #[serde(default)]
    pub repo_owner: Option<String>,
    #[serde(default)]
    pub repo_name: Option<String>,
    #[serde(default)]
    pub repo_branch: Option<String>,
    /// Skill 在仓库里的目录路径（例如 `skills/pdf`），下载 / 更新时的定位依据。
    #[serde(default)]
    pub source_path: Option<String>,
    #[serde(default)]
    pub readme_url: Option<String>,
    #[serde(default)]
    pub apps: McpApps,
    #[serde(default)]
    pub installed_at: u64,
    #[serde(default)]
    pub updated_at: Option<u64>,
    #[serde(default)]
    pub content_hash: Option<String>,
    #[serde(default)]
    pub remote_sha: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SkillRepo {
    #[serde(default)]
    pub host: Option<String>,
    pub owner: String,
    pub name: String,
    #[serde(default = "default_branch")]
    pub branch: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_branch() -> String {
    "main".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnmanagedSkill {
    pub directory: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub found_in: Vec<String>,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverableSkill {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub directory: String,
    #[serde(default)]
    pub source_path: Option<String>,
    #[serde(default)]
    pub readme_url: Option<String>,
    #[serde(default)]
    pub repo_host: Option<String>,
    pub repo_owner: String,
    pub repo_name: String,
    pub repo_branch: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRepoFailure {
    pub owner: String,
    pub name: String,
    pub branch: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillDiscoveryResult {
    pub skills: Vec<DiscoverableSkill>,
    pub failures: Vec<SkillRepoFailure>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillUpdateInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub current_hash: Option<String>,
    pub remote_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillUpdateCheckResult {
    pub updates: Vec<SkillUpdateInfo>,
    pub failures: Vec<SkillRepoFailure>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillFailedSkill {
    pub directory: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillAppSyncOutcome {
    pub app: String,
    pub label: String,
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub failed_skills: Vec<SkillFailedSkill>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZipSkippedSkill {
    pub directory: String,
    pub existing_id: String,
    pub existing_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZipInstallResult {
    pub installed: Vec<AgentSkill>,
    pub skipped: Vec<ZipSkippedSkill>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSkillSelection {
    pub directory: String,
    #[serde(default)]
    pub apps: McpApps,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillCenterView {
    pub skills: Vec<AgentSkill>,
    pub unmanaged: Vec<UnmanagedSkill>,
    pub settings: SkillSettings,
    pub store_dir: String,
    pub app_infos: Vec<SkillAppInfo>,
    /// 已配置的发现仓库列表（随主视图一起返回，前端无需单独拉取）。
    pub repos: Vec<SkillRepo>,
}

/// 存储位置迁移结果（对应 cc-switch `MigrationResult`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationResult {
    pub migrated_count: usize,
    pub skipped_count: usize,
    pub errors: Vec<String>,
}

/// 卸载备份条目（对应 cc-switch `SkillBackupEntry`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillBackupEntry {
    pub backup_id: String,
    pub backup_path: String,
    pub created_at: u64,
    pub skill: AgentSkill,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SkillBackupMetadata {
    skill: AgentSkill,
    backup_created_at: u64,
    #[serde(default)]
    source_path: String,
}

/// 设置了访问令牌的主机清单（不含令牌本身，对应 cc-switch `RepoTokenList`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RepoTokenList {
    pub hosts: Vec<String>,
    pub secure_storage: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillAppInfo {
    pub app: String,
    pub label: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillsShSkill {
    pub key: String,
    pub name: String,
    pub directory: String,
    pub repo_owner: String,
    pub repo_name: String,
    pub repo_branch: String,
    #[serde(default)]
    pub installs: u64,
    #[serde(default)]
    pub readme_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillsShSearchResult {
    pub skills: Vec<SkillsShSkill>,
    pub total_count: u64,
    pub query: String,
}

// ---------------------------------------------------------------------------
// 路径与基础读写
// ---------------------------------------------------------------------------

fn skills_root() -> PathBuf {
    store_dir().join("agent-skills")
}
/// Skill 主副本目录：默认 `<数据目录>/agent-skills/store`，设为统一存储后是 `~/.agents/skills`。
fn store_root() -> PathBuf {
    if load_settings().storage_location == "unified" {
        home_dir().join(".agents").join("skills")
    } else {
        skills_root().join("store")
    }
}
fn backup_root() -> PathBuf {
    skills_root().join("skill-backups")
}
fn repo_tokens_file() -> PathBuf {
    skills_root().join("repo-tokens.json")
}
fn skills_file() -> PathBuf {
    skills_root().join("skills.json")
}
fn repos_file() -> PathBuf {
    skills_root().join("repos.json")
}
fn settings_file() -> PathBuf {
    skills_root().join("settings.json")
}
fn discovered_cache_file() -> PathBuf {
    skills_root().join("discovered.json")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录 {} 失败：{e}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    atomic_write(path, &text).map_err(|e| format!("写入 {} 失败：{e}", path.display()))
}

fn load_skills() -> Vec<AgentSkill> {
    let Ok(text) = fs::read_to_string(skills_file()) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    value
        .get("skills")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| serde_json::from_value::<AgentSkill>(item.clone()).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn save_skills(skills: &[AgentSkill]) -> Result<(), String> {
    let mut sorted: Vec<&AgentSkill> = skills.iter().collect();
    sorted.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    let value = serde_json::json!({
        "version": 1,
        "skills": sorted,
    });
    write_json(&skills_file(), &value)
}

fn load_settings() -> SkillSettings {
    fs::read_to_string(settings_file())
        .ok()
        .and_then(|text| serde_json::from_str::<SkillSettings>(&text).ok())
        .unwrap_or_default()
}

fn save_settings(settings: &SkillSettings) -> Result<(), String> {
    write_json(&settings_file(), settings)
}

fn load_repos() -> Vec<SkillRepo> {
    let Ok(text) = fs::read_to_string(repos_file()) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    value
        .get("repos")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| serde_json::from_value::<SkillRepo>(item.clone()).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn save_repos(repos: &[SkillRepo]) -> Result<(), String> {
    let mut sorted: Vec<&SkillRepo> = repos.iter().collect();
    sorted.sort_by(|a, b| a.owner.cmp(&b.owner).then_with(|| a.name.cmp(&b.name)));
    let mut list: Vec<SkillRepo> = sorted.into_iter().cloned().collect();
    for repo in &mut list {
        repo.branch = normalize_branch(&repo.branch);
    }
    write_json(&repos_file(), &serde_json::json!({"version": 1, "repos": list}))
}

fn normalize_branch(branch: &str) -> String {
    let trimmed = branch.trim();
    if trimmed.is_empty() {
        "main".to_string()
    } else {
        trimmed.to_string()
    }
}

// ---------------------------------------------------------------------------
// 客户端 skills 目录
// ---------------------------------------------------------------------------

/// 某客户端读取 Skill 的目录（cc-switch `get_app_skills_dir` 的本仓 13 客户端口径）。
pub fn app_skills_dir(app: McpApp) -> PathBuf {
    let home = home_dir();
    match app {
        McpApp::Claude => home.join(".claude").join("skills"),
        McpApp::Codex => home.join(".codex").join("skills"),
        McpApp::Gemini => home.join(".gemini").join("skills"),
        McpApp::GrokBuild => home.join(".grok").join("skills"),
        McpApp::OpenCode => home.join(".config").join("opencode").join("skills"),
        McpApp::Agy => home.join(".gemini").join("config").join("skills"),
        McpApp::Copilot => std::env::var_os("COPILOT_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".copilot"))
            .join("skills"),
        McpApp::Kimi => home.join(".kimi-code").join("skills"),
        McpApp::Codebuddy => home.join(".codebuddy").join("skills"),
        McpApp::Mcode => home.join(".minimax").join("skills"),
        McpApp::Pi => home.join(".pi").join("agent").join("skills"),
        McpApp::Omp => home.join(".omp").join("agent").join("skills"),
        McpApp::Zcode => home.join(".zcode").join("skills"),
        McpApp::Dsh => home.join(".dsh").join("skills"),
        McpApp::Hermes => PathBuf::from(super::mcp_center_apps::app_config_path(McpApp::Hermes))
            .parent()
            .map(|p| p.join("skills"))
            .unwrap_or_else(|| home.join(".hermes").join("skills")),
        McpApp::WorkBuddy => PathBuf::from(super::mcp_center_apps::app_config_path(McpApp::WorkBuddy))
            .parent()
            .map(|p| p.join("skills"))
            .unwrap_or_else(|| home.join(".workbuddy").join("skills")),
        McpApp::Qoder => PathBuf::from(super::mcp_center_apps::app_config_path(McpApp::Qoder))
            .parent()
            .map(|p| p.join("skills"))
            .unwrap_or_else(|| home.join(".qoder").join("skills")),
    }
}

fn app_infos() -> Vec<SkillAppInfo> {
    McpApp::SUPPORTED
        .iter()
        .map(|app| SkillAppInfo {
            app: app.as_str().into(),
            label: app.label().into(),
            path: app_skills_dir(*app).to_string_lossy().into_owned(),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 文件工具
// ---------------------------------------------------------------------------

fn remove_path(path: &Path) -> Result<(), String> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        fs::remove_file(path).map_err(|e| format!("删除 {} 失败：{e}", path.display()))
    } else {
        fs::remove_dir_all(path).map_err(|e| format!("删除 {} 失败：{e}", path.display()))
    }
}

fn copy_dir_all(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("创建目录 {} 失败：{e}", dst.display()))?;
    let entries = fs::read_dir(src).map_err(|e| format!("读取 {} 失败：{e}", src.display()))?;
    for entry in entries.flatten() {
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let meta = fs::symlink_metadata(&from).map_err(|e| format!("读取 {} 失败：{e}", from.display()))?;
        if meta.file_type().is_symlink() {
            // 跟随符号链接内容（复制其目标文件/目录）
            let target_meta = match fs::metadata(&from) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if target_meta.is_dir() {
                copy_dir_all(&from, &to)?;
            } else {
                fs::copy(&from, &to).map_err(|e| format!("复制 {} 失败：{e}", from.display()))?;
            }
        } else if meta.is_dir() {
            copy_dir_all(&from, &to)?;
        } else {
            fs::copy(&from, &to).map_err(|e| format!("复制 {} 失败：{e}", from.display()))?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn symlink_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(src, dst)
}

#[cfg(windows)]
fn symlink_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_dir(src, dst)
}

/// 把主副本投影到某客户端的 skills 目录；符号链接失败时回退为复制。
fn project_skill(src: &Path, dst: &Path, method: &str) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录 {} 失败：{e}", parent.display()))?;
    }
    remove_path(dst)?;
    if method == "symlink" {
        if symlink_dir(src, dst).is_ok() {
            return Ok(());
        }
    }
    copy_dir_all(src, dst)
}

fn hash_dir(dir: &Path) -> Result<String, String> {
    fn collect(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
        let entries = fs::read_dir(dir).map_err(|e| format!("读取 {} 失败：{e}", dir.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if meta.is_dir() {
                collect(base, &path, out)?;
            } else if meta.is_file() {
                let rel = path
                    .strip_prefix(base)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                out.push((rel, path));
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    collect(dir, dir, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = Sha256::new();
    for (rel, path) in files {
        hasher.update(rel.as_bytes());
        hasher.update([0u8]);
        let bytes = fs::read(&path).map_err(|e| e.to_string())?;
        hasher.update(&bytes);
        hasher.update([0u8]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// 极简 frontmatter 解析：取 `name` / `description`。
fn parse_skill_md(text: &str) -> (String, String) {
    let mut name = String::new();
    let mut description = String::new();
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    let mut body_lines: Vec<&str> = Vec::new();
    let mut after_frontmatter = true;
    if let Some(rest) = trimmed.strip_prefix("---") {
        let mut lines = rest.lines();
        let mut closed = false;
        let mut desc_block = false;
        for line in lines.by_ref() {
            if line.trim() == "---" {
                closed = true;
                break;
            }
            if desc_block {
                if line.starts_with(' ') || line.starts_with('\t') {
                    let piece = line.trim();
                    if !piece.is_empty() {
                        if !description.is_empty() {
                            description.push(' ');
                        }
                        description.push_str(piece);
                    }
                    continue;
                }
                desc_block = false;
            }
            if let Some(value) = line.strip_prefix("name:") {
                name = strip_yaml_scalar(value);
            } else if let Some(value) = line.strip_prefix("description:") {
                let cleaned = value.trim();
                if cleaned == ">" || cleaned == "|" || cleaned == ">-" || cleaned == "|-" || cleaned.is_empty() {
                    desc_block = true;
                } else {
                    description = strip_yaml_scalar(value);
                }
            }
        }
        if closed {
            after_frontmatter = false;
        }
    }
    if after_frontmatter {
        body_lines = trimmed.lines().collect();
    }
    if description.is_empty() {
        for line in body_lines {
            let t = line.trim();
            if !t.is_empty() && !t.starts_with('#') {
                description = t.chars().take(200).collect();
                break;
            }
        }
    }
    (name, description)
}

fn strip_yaml_scalar(value: &str) -> String {
    let v = value.trim();
    let v = v
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| v.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        .unwrap_or(v);
    v.trim().to_string()
}

fn read_skill_md(dir: &Path) -> Result<(String, String), String> {
    let text = fs::read_to_string(dir.join("SKILL.md"))
        .map_err(|e| format!("读取 {} 失败：{e}", dir.join("SKILL.md").display()))?;
    Ok(parse_skill_md(&text))
}

fn slugify_dir(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if ch == '-' || ch == '_' || ch == '.' || ch.is_whitespace() || !ch.is_ascii() {
            if !last_dash && !out.is_empty() {
                out.push('-');
                last_dash = true;
            }
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "skill".to_string()
    } else {
        trimmed
    }
}

fn valid_segment(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && value != "."
        && value != ".."
}

// ---------------------------------------------------------------------------
// 视图
// ---------------------------------------------------------------------------

fn scan_unmanaged(skills: &[AgentSkill]) -> Vec<UnmanagedSkill> {
    let installed_dirs: BTreeSet<&str> = skills.iter().map(|s| s.directory.as_str()).collect();
    let mut found: BTreeMap<String, UnmanagedSkill> = BTreeMap::new();
    for app in McpApp::SUPPORTED {
        let root = app_skills_dir(app);
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().map(|t| t.is_symlink()).unwrap_or(false) {
                continue;
            }
            if !path.is_dir() {
                continue;
            }
            let directory = entry.file_name().to_string_lossy().to_string();
            if installed_dirs.contains(directory.as_str()) {
                continue;
            }
            if !path.join("SKILL.md").is_file() {
                continue;
            }
            let (name, description) = read_skill_md(&path).unwrap_or_default();
            let item = found.entry(directory.clone()).or_insert_with(|| UnmanagedSkill {
                directory: directory.clone(),
                name: if name.is_empty() { directory.clone() } else { name },
                description: if description.is_empty() { None } else { Some(description) },
                found_in: Vec::new(),
                path: path.to_string_lossy().into_owned(),
            });
            item.found_in.push(app.as_str().to_string());
        }
    }
    found.into_values().collect()
}

/// 面板首屏 / 刷新。
pub fn list_view() -> SkillCenterView {
    let mut skills = load_skills();
    skills.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    let unmanaged = scan_unmanaged(&skills);
    let settings = load_settings();
    SkillCenterView {
        skills,
        unmanaged,
        settings,
        store_dir: store_root().to_string_lossy().into_owned(),
        app_infos: app_infos(),
        repos: get_repos(),
    }
}

// ---------------------------------------------------------------------------
// 投影 / 开关 / 删除 / 重新同步
// ---------------------------------------------------------------------------

fn sync_skill(skill: &AgentSkill, app: McpApp, method: &str) -> Result<(), String> {
    let src = store_root().join(&skill.directory);
    if !src.is_dir() {
        return Err(format!("主副本不存在：{}", src.display()));
    }
    let dst = app_skills_dir(app).join(&skill.directory);
    project_skill(&src, &dst, method)
}

fn unsync_skill(skill: &AgentSkill, app: McpApp) -> Result<(), String> {
    let dst = app_skills_dir(app).join(&skill.directory);
    remove_path(&dst)
}

pub fn toggle_app(skill_id: &str, app_key: &str, enabled: bool) -> Result<AgentSkill, String> {
    let app = McpApp::parse(app_key).ok_or_else(|| format!("未知客户端：{app_key}"))?;
    if !McpApp::SUPPORTED.contains(&app) {
        return Err(format!("{} 不支持 Skill 同步", app.label()));
    }
    let mut skills = load_skills();
    let index = skills
        .iter()
        .position(|s| s.id == skill_id)
        .ok_or_else(|| format!("未找到 Skill：{skill_id}"))?;
    let settings = load_settings();
    let skill = skills[index].clone();
    if enabled {
        if !store_root().join(&skill.directory).is_dir() {
            return Err(format!("主副本不存在：{}", store_root().join(&skill.directory).display()));
        }
        sync_skill(&skill, app, &settings.sync_method)
            .map_err(|e| format!("{}：{e}", app.label()))?;
    } else {
        unsync_skill(&skill, app).map_err(|e| format!("{}：{e}", app.label()))?;
    }
    skills[index].apps.set(app, enabled);
    save_skills(&skills)?;
    Ok(skills[index].clone())
}

/// 卸载：移除所有客户端投影 → 备份主副本 → 删除主副本 → 删除记录。
pub fn delete_skill(skill_id: &str) -> Result<(), String> {
    let mut skills = load_skills();
    let index = skills
        .iter()
        .position(|s| s.id == skill_id)
        .ok_or_else(|| format!("未找到 Skill：{skill_id}"))?;
    let skill = skills[index].clone();
    let mut failures = Vec::new();
    for app in McpApp::SUPPORTED {
        if skill.apps.get(app) {
            if let Err(err) = unsync_skill(&skill, app) {
                failures.push(format!("{}：{err}", app.label()));
            }
        }
    }
    if !failures.is_empty() {
        return Err(format!("移除客户端副本失败：{}", failures.join("；")));
    }
    // 卸载前把主副本复制进备份目录（保留最近 N 份），失败则中止卸载。
    let store_path = store_root().join(&skill.directory);
    create_uninstall_backup(&skill, &store_path)?;
    remove_path(&store_path)?;
    skills.remove(index);
    save_skills(&skills)
}

/// 立即重新同步：按开关与当前同步方式重写每个客户端目录。
pub fn resync() -> Vec<SkillAppSyncOutcome> {
    let skills = load_skills();
    let settings = load_settings();
    let mut outcomes = Vec::new();
    for app in McpApp::SUPPORTED {
        let mut failed_skills = Vec::new();
        for skill in &skills {
            let result = if skill.apps.get(app) {
                sync_skill(skill, app, &settings.sync_method)
            } else {
                unsync_skill(skill, app)
            };
            if let Err(error) = result {
                failed_skills.push(SkillFailedSkill {
                    directory: skill.directory.clone(),
                    error,
                });
            }
        }
        let ok = failed_skills.is_empty();
        outcomes.push(SkillAppSyncOutcome {
            app: app.as_str().into(),
            label: app.label().into(),
            ok,
            error: if ok { None } else { Some("部分 Skill 同步失败".into()) },
            failed_skills,
        });
    }
    outcomes
}

/// 保存同步方式设置；若方式变化则立即重投影全部 Skill。
pub fn set_sync_method(method: &str) -> Result<SkillSettings, String> {
    if method != "copy" && method != "symlink" {
        return Err("同步方式只能是 copy 或 symlink".into());
    }
    let mut settings = load_settings();
    let changed = settings.sync_method != method;
    settings.sync_method = method.to_string();
    save_settings(&settings)?;
    if changed {
        let _ = resync();
    }
    Ok(settings)
}

// ---------------------------------------------------------------------------
// GitHub 访问
// ---------------------------------------------------------------------------

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("buddy-switch")
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败：{e}"))
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubTreeEntry {
    path: String,
    #[serde(rename = "type")]
    kind: String,
    sha: String,
}

#[derive(Debug, Deserialize)]
struct GitHubTreeResponse {
    tree: Vec<GitHubTreeEntry>,
}

fn encode_path(path: &str) -> String {
    path.split('/')
        .map(|segment| urlencoding::encode(segment).into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

async fn fetch_tree(owner: &str, repo: &str, branch: &str) -> Result<Vec<GitHubTreeEntry>, String> {
    let client = http_client()?;
    let url = format!(
        "https://api.github.com/repos/{}/{}/git/trees/{}?recursive=1",
        urlencoding::encode(owner),
        urlencoding::encode(repo),
        urlencoding::encode(branch)
    );
    let mut request = client
        .get(&url)
        .header("Accept", "application/vnd.github+json");
    if let Some(token) = github_auth_token() {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let resp = request
        .send()
        .await
        .map_err(|e| format!("连接 GitHub 失败：{e}"))?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(format!(
            "仓库或分支不存在（{owner}/{repo}@{branch}）；若是私有仓库，请先在仓库管理里为 github.com 设置访问令牌"
        ));
    }
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err("GitHub API 触发限流，请稍后再试".into());
    }
    if !status.is_success() {
        return Err(format!("GitHub API 返回 HTTP {status}"));
    }
    let parsed: GitHubTreeResponse = resp
        .json()
        .await
        .map_err(|e| format!("解析 GitHub 响应失败：{e}"))?;
    Ok(parsed.tree)
}

/// 分支不存在时回退 `master`（仅当配置的分支是 `main` / 空）。
async fn fetch_tree_with_fallback(owner: &str, repo: &str, branch: &str) -> Result<(Vec<GitHubTreeEntry>, String), String> {
    match fetch_tree(owner, repo, branch).await {
        Ok(tree) => Ok((tree, branch.to_string())),
        Err(err) if branch == "main" => match fetch_tree(owner, repo, "master").await {
            Ok(tree) => Ok((tree, "master".to_string())),
            Err(_) => Err(err),
        },
        Err(err) => Err(err),
    }
}

async fn fetch_raw(
    client: &reqwest::Client,
    owner: &str,
    repo: &str,
    branch: &str,
    path: &str,
    token: Option<&str>,
) -> Result<Vec<u8>, String> {
    let (url, accept) = match token {
        // 私有仓库：raw.githubusercontent.com 不认令牌，走 GitHub API 的内容接口
        Some(_) => (
            format!(
                "https://api.github.com/repos/{}/{}/contents/{}?ref={}",
                urlencoding::encode(owner),
                urlencoding::encode(repo),
                encode_path(path),
                urlencoding::encode(branch)
            ),
            "application/vnd.github.raw",
        ),
        None => (
            format!(
                "https://raw.githubusercontent.com/{}/{}/{}/{}",
                urlencoding::encode(owner),
                urlencoding::encode(repo),
                urlencoding::encode(branch),
                encode_path(path)
            ),
            "application/vnd.github+json",
        ),
    };
    let mut request = client.get(&url).header("Accept", accept);
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let resp = request
        .send()
        .await
        .map_err(|e| format!("下载 {} 失败：{e}", path))?;
    if !resp.status().is_success() {
        return Err(format!("下载 {} 失败：HTTP {}", path, resp.status()));
    }
    Ok(resp.bytes().await.map_err(|e| e.to_string())?.to_vec())
}

fn github_auth_token() -> Option<String> {
    get_repo_token(GITHUB_HOST)
}

// ---------------------------------------------------------------------------
// GitLab 访问（cc-switch 的 GitLab 仓库支持：host 非 github.com 即按 GitLab API v4）
// ---------------------------------------------------------------------------

/// 未写 host 时按 github.com 处理（与 cc-switch `repo.host` 语义一致）。
fn effective_repo_host(host: Option<&str>) -> String {
    match host.map(str::trim).filter(|h| !h.is_empty()) {
        Some(h) => h.to_ascii_lowercase(),
        None => GITHUB_HOST.to_string(),
    }
}

/// GitLab 实例主机名：可带端口（`gitlab.com`、`git.example.com:8443`），不能是 github.com。
fn is_valid_gitlab_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host != GITHUB_HOST
        && host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.')
        && !host.starts_with('-')
        && !host.ends_with('-')
        && !host.contains("..")
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
}

/// GitLab 分组路径：`group` 或 `group/subgroup/...`，每段与 GitLab 自身规则一致。
fn valid_gitlab_namespace(owner: &str) -> bool {
    !owner.is_empty() && owner.split('/').all(valid_segment)
}

fn repo_coords_ok_for(host: &str, owner: &str, name: &str) -> bool {
    if host == GITHUB_HOST {
        repo_coords_ok(owner, name)
    } else {
        is_valid_gitlab_host(host) && valid_gitlab_namespace(owner) && valid_segment(name)
    }
}

fn repo_web_url(host: &str, owner: &str, name: &str) -> String {
    format!("https://{host}/{owner}/{name}")
}

fn repo_auth_token(host: &str) -> Option<String> {
    get_repo_token(host)
}

fn gitlab_project_id(owner: &str, repo: &str) -> String {
    urlencoding::encode(&format!("{owner}/{repo}")).into_owned()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

async fn gitlab_fetch_tree(
    host: &str,
    owner: &str,
    repo: &str,
    branch: &str,
) -> Result<Vec<GitHubTreeEntry>, String> {
    let client = http_client()?;
    let project = gitlab_project_id(owner, repo);
    let token = repo_auth_token(host);
    let mut out = Vec::new();
    for page in 1..=20 {
        let url = format!(
            "https://{host}/api/v4/projects/{project}/repository/tree?ref={}&recursive=true&per_page=100&page={page}",
            urlencoding::encode(branch)
        );
        let mut request = client.get(&url).header("Accept", "application/json");
        if let Some(token) = &token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let resp = request
            .send()
            .await
            .map_err(|e| format!("连接 {host} 失败：{e}"))?;
        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(format!(
                "仓库或分支不存在（{owner}/{repo}@{branch}）；若是私有仓库，请先在仓库管理里为 {host} 设置访问令牌"
            ));
        }
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(format!(
                "访问 {host} 被拒绝（HTTP {}）：请检查仓库是否私有以及访问令牌是否正确",
                status.as_u16()
            ));
        }
        if !status.is_success() {
            return Err(format!("{host} API 返回 HTTP {}", status.as_u16()));
        }
        let items: Vec<Value> = resp
            .json()
            .await
            .map_err(|e| format!("解析 {host} 响应失败：{e}"))?;
        if items.is_empty() {
            break;
        }
        for item in &items {
            let Some(path) = item.get("path").and_then(Value::as_str) else {
                continue;
            };
            let kind = item.get("type").and_then(Value::as_str).unwrap_or("blob");
            out.push(GitHubTreeEntry {
                path: path.to_string(),
                kind: if kind == "tree" { "tree".into() } else { "blob".into() },
                sha: String::new(),
            });
        }
        if items.len() < 100 {
            break;
        }
    }
    Ok(out)
}

async fn fetch_repo_tree(
    host: &str,
    owner: &str,
    repo: &str,
    branch: &str,
) -> Result<Vec<GitHubTreeEntry>, String> {
    if host == GITHUB_HOST {
        fetch_tree(owner, repo, branch).await
    } else {
        gitlab_fetch_tree(host, owner, repo, branch).await
    }
}

/// 分支不存在时回退 `master`（仅当配置的分支是 `main` / 空）。
async fn fetch_repo_tree_with_fallback(
    host: &str,
    owner: &str,
    repo: &str,
    branch: &str,
) -> Result<(Vec<GitHubTreeEntry>, String), String> {
    if host == GITHUB_HOST {
        return fetch_tree_with_fallback(owner, repo, branch).await;
    }
    match fetch_repo_tree(host, owner, repo, branch).await {
        Ok(tree) => Ok((tree, branch.to_string())),
        Err(err) if branch == "main" => match fetch_repo_tree(host, owner, repo, "master").await {
            Ok(tree) => Ok((tree, "master".to_string())),
            Err(_) => Err(err),
        },
        Err(err) => Err(err),
    }
}

/// 按主机读取仓库内单个文件：GitHub 走 raw / contents 接口，GitLab 走 files/raw 接口。
async fn fetch_repo_raw(
    client: &reqwest::Client,
    host: &str,
    owner: &str,
    repo: &str,
    branch: &str,
    path: &str,
) -> Result<Vec<u8>, String> {
    if host == GITHUB_HOST {
        let token = repo_auth_token(GITHUB_HOST);
        return fetch_raw(client, owner, repo, branch, path, token.as_deref()).await;
    }
    let token = repo_auth_token(host);
    let url = format!(
        "https://{host}/api/v4/projects/{}/repository/files/{}/raw?ref={}",
        gitlab_project_id(owner, repo),
        urlencoding::encode(path).into_owned(),
        urlencoding::encode(branch)
    );
    let mut request = client.get(&url);
    if let Some(token) = &token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let resp = request
        .send()
        .await
        .map_err(|e| format!("下载 {path} 失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载 {path} 失败：HTTP {}", resp.status().as_u16()));
    }
    Ok(resp.bytes().await.map_err(|e| e.to_string())?.to_vec())
}

fn skill_md_path(source_path: &str) -> String {
    let trimmed = source_path.trim().trim_matches('/');
    if trimmed.is_empty() {
        "SKILL.md".to_string()
    } else {
        format!("{trimmed}/SKILL.md")
    }
}

/// GitLab 树接口不给 blob sha：用远端 `SKILL.md` 内容的 sha256 作为可比较的远端版本指纹。
async fn remote_md_sha256(
    client: &reqwest::Client,
    host: &str,
    owner: &str,
    repo: &str,
    branch: &str,
    source_path: &str,
) -> Option<String> {
    let md_path = skill_md_path(source_path);
    fetch_repo_raw(client, host, owner, repo, branch, &md_path)
        .await
        .ok()
        .map(|bytes| format!("sha256:{}", sha256_hex(&bytes)))
}

/// 找到仓库里所有的 `SKILL.md`（返回 (目录全路径, 目录名, blob sha)）。
fn find_skill_md_entries(tree: &[GitHubTreeEntry]) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for entry in tree {
        if entry.kind != "blob" {
            continue;
        }
        let Some(fname) = entry.path.rsplit('/').next() else {
            continue;
        };
        if fname != "SKILL.md" {
            continue;
        }
        let parent = match entry.path.rsplit_once('/') {
            Some((p, _)) => p.to_string(),
            None => String::new(),
        };
        let dir = parent.rsplit('/').next().unwrap_or("").to_string();
        if dir.is_empty() {
            continue;
        }
        out.push((parent, dir, entry.sha.clone()));
    }
    out
}

fn repo_coords_ok(owner: &str, name: &str) -> bool {
    valid_segment(owner) && valid_segment(name)
}

// ---------------------------------------------------------------------------
// 发现
// ---------------------------------------------------------------------------

async fn discover_repo(host: &str, owner: &str, name: &str, branch: &str) -> Result<Vec<DiscoverableSkill>, String> {
    let (tree, branch) = fetch_repo_tree_with_fallback(host, owner, name, branch).await?;
    let entries = find_skill_md_entries(&tree);
    let client = http_client()?;
    let mut skills = Vec::new();
    let web_url = repo_web_url(host, owner, name);
    let stored_host = (host != GITHUB_HOST).then(|| host.to_string());
    for chunk in entries.iter().take(120).collect::<Vec<_>>().chunks(6) {
        let jobs = chunk.iter().map(|(parent, dir, _sha)| {
            let client = client.clone();
            let host = host.to_string();
            let owner = owner.to_string();
            let name = name.to_string();
            let branch = branch.clone();
            let parent = parent.clone();
            let dir = dir.clone();
            let web_url = web_url.clone();
            let stored_host = stored_host.clone();
            async move {
                let md_path = if parent.is_empty() {
                    "SKILL.md".to_string()
                } else {
                    format!("{parent}/SKILL.md")
                };
                let raw = fetch_repo_raw(&client, &host, &owner, &name, &branch, &md_path)
                    .await
                    .ok();
                let (parsed_name, description) = raw
                    .as_ref()
                    .map(|bytes| parse_skill_md(&String::from_utf8_lossy(bytes)))
                    .unwrap_or_default();
                DiscoverableSkill {
                    key: format!("{owner}:{name}:{dir}"),
                    name: if parsed_name.is_empty() { dir.clone() } else { parsed_name },
                    description,
                    directory: dir,
                    source_path: Some(parent),
                    readme_url: Some(web_url),
                    repo_host: stored_host,
                    repo_owner: owner,
                    repo_name: name,
                    repo_branch: branch,
                }
            }
        });
        let mut results = join_all(jobs).await;
        skills.append(&mut results);
    }
    Ok(skills)
}

/// 发现可安装的 Skills（从已启用仓库）；`force_refresh` 绕过 5 分钟缓存。
pub async fn discover(force_refresh: bool) -> SkillDiscoveryResult {
    if !force_refresh {
        if let Ok(text) = fs::read_to_string(discovered_cache_file()) {
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                let fresh = value
                    .get("fetchedAt")
                    .and_then(Value::as_u64)
                    .map(|ts| now_secs().saturating_sub(ts) < 300)
                    .unwrap_or(false);
                if fresh {
                    if let Ok(cached) = serde_json::from_value::<SkillDiscoveryResult>(value) {
                        return cached;
                    }
                }
            }
        }
    }
    let mut skills = Vec::new();
    let mut failures = Vec::new();
    for repo in load_repos().into_iter().filter(|r| r.enabled) {
        let branch = normalize_branch(&repo.branch);
        let host = effective_repo_host(repo.host.as_deref());
        match discover_repo(&host, &repo.owner, &repo.name, &branch).await {
            Ok(mut list) => skills.append(&mut list),
            Err(error) => failures.push(SkillRepoFailure {
                owner: repo.owner.clone(),
                name: repo.name.clone(),
                branch,
                error,
            }),
        }
    }
    let result = SkillDiscoveryResult { skills, failures };
    let mut cache = serde_json::to_value(&result).unwrap_or(Value::Null);
    if let Some(obj) = cache.as_object_mut() {
        obj.insert("fetchedAt".into(), Value::from(now_secs()));
    }
    let _ = write_json(&discovered_cache_file(), &cache);
    result
}

/// 只发现单个已保存仓库（cc-switch `discover_repo_skills`）：仓库未保存或已停用返回空结果。
pub async fn discover_single_repo(owner: &str, name: &str) -> SkillDiscoveryResult {
    let Some(repo) = load_repos()
        .into_iter()
        .find(|r| r.enabled && r.owner == owner && r.name == name)
    else {
        return SkillDiscoveryResult {
            skills: Vec::new(),
            failures: Vec::new(),
        };
    };
    let branch = normalize_branch(&repo.branch);
    let host = effective_repo_host(repo.host.as_deref());
    match discover_repo(&host, &repo.owner, &repo.name, &branch).await {
        Ok(skills) => SkillDiscoveryResult {
            skills,
            failures: Vec::new(),
        },
        Err(error) => SkillDiscoveryResult {
            skills: Vec::new(),
            failures: vec![SkillRepoFailure {
                owner: repo.owner,
                name: repo.name,
                branch,
                error,
            }],
        },
    }
}

// ---------------------------------------------------------------------------
// 仓库管理
// ---------------------------------------------------------------------------

pub fn get_repos() -> Vec<SkillRepo> {
    load_repos()
}

/// 解析仓库来源：`owner/repo`、`owner/repo@branch`、`github.com/owner/repo`、或任意
/// `https://<host>/<path>[@branch]`（host 非 github.com 时按 GitLab 处理，owner 可为 `group/subgroup`）。
fn parse_repo_source(source: &str) -> Result<(String, String, String, Option<String>), String> {
    let raw = source.trim();
    if raw.is_empty() {
        return Err("请填写仓库地址，例如 owner/repo 或 https://gitlab.com/group/repo".into());
    }
    // 去掉协议头；scp 形式不处理（安全边界：仅接受普通 URL）。
    let lower = raw.to_ascii_lowercase();
    let stripped = if lower.starts_with("https://") {
        &raw[8..]
    } else if lower.starts_with("http://") {
        &raw[7..]
    } else {
        raw
    };
    let stripped = stripped.trim_end_matches('/');
    let (repo_part, branch_inline) = match stripped.split_once('@') {
        Some((repo, branch)) if !branch.contains('/') => (repo, Some(branch.to_string())),
        _ => (stripped, None),
    };
    let cleaned = repo_part.trim_end_matches(".git").trim_end_matches('/');
    let mut parts: Vec<&str> = cleaned.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() < 2 {
        return Err("仓库格式应为 owner/repo（GitHub）或 https://<gitlab-host>/group/repo（GitLab）".into());
    }
    let first = parts[0];
    let looks_like_host = first.contains('.') || first.contains(':') || first.eq_ignore_ascii_case("localhost");
    let host = if looks_like_host {
        parts.remove(0).to_ascii_lowercase()
    } else {
        GITHUB_HOST.to_string()
    };
    let name = parts[parts.len() - 1].to_string();
    let owner = parts[..parts.len() - 1].join("/");
    if host == GITHUB_HOST {
        if parts.len() != 2 || !repo_coords_ok(&owner, &name) {
            return Err("仓库格式应为 owner/repo（例如 anthropics/skills）或 GitHub 链接".into());
        }
    } else if !is_valid_gitlab_host(&host) || !valid_gitlab_namespace(&owner) || !valid_segment(&name) {
        return Err(format!(
            "GitLab 仓库格式应为 https://<实例域名>/<group>[/<subgroup>]/<repo>（当前主机：{host}）"
        ));
    }
    Ok((host, owner, name, branch_inline))
}

/// 添加仓库：接受 GitHub `owner/repo` / 链接，以及 GitLab 实例完整 URL（可带 `group/subgroup`）。
pub fn add_repo(source: &str, branch: Option<&str>) -> Result<Vec<SkillRepo>, String> {
    let (host, owner, name, branch_inline) = parse_repo_source(source)?;
    let branch = normalize_branch(
        branch
            .map(str::to_string)
            .or(branch_inline)
            .as_deref()
            .unwrap_or("main"),
    );
    if !branch.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/')) {
        return Err("分支名包含非法字符".into());
    }
    let mut repos = load_repos();
    if repos.iter().any(|r| {
        effective_repo_host(r.host.as_deref()) == host && r.owner == owner && r.name == name
    }) {
        return Err(format!("仓库 {owner}/{name} 已存在"));
    }
    repos.push(SkillRepo {
        host: (host != GITHUB_HOST).then(|| host.clone()),
        owner,
        name,
        branch,
        enabled: true,
    });
    save_repos(&repos)?;
    Ok(load_repos())
}

pub fn remove_repo(owner: &str, name: &str) -> Result<Vec<SkillRepo>, String> {
    let mut repos = load_repos();
    let before = repos.len();
    repos.retain(|r| !(r.owner == owner && r.name == name));
    if repos.len() == before {
        return Err(format!("仓库 {owner}/{name} 不存在"));
    }
    save_repos(&repos)?;
    Ok(load_repos())
}

pub fn toggle_repo(owner: &str, name: &str, enabled: bool) -> Result<Vec<SkillRepo>, String> {
    let mut repos = load_repos();
    let mut found = false;
    for repo in &mut repos {
        if repo.owner == owner && repo.name == name {
            repo.enabled = enabled;
            found = true;
        }
    }
    if !found {
        return Err(format!("仓库 {owner}/{name} 不存在"));
    }
    save_repos(&repos)?;
    Ok(load_repos())
}

// ---------------------------------------------------------------------------
// 下载 / 安装 / 更新
// ---------------------------------------------------------------------------

async fn download_to_temp(
    host: &str,
    owner: &str,
    repo: &str,
    branch: &str,
    source_path: &str,
) -> Result<(PathBuf, String), String> {
    let tree = fetch_repo_tree(host, owner, repo, branch).await?;
    let prefix = if source_path.trim().is_empty() {
        String::new()
    } else {
        format!("{}/", source_path.trim().trim_matches('/'))
    };
    let files: Vec<&GitHubTreeEntry> = tree
        .iter()
        .filter(|e| e.kind == "blob" && e.path.starts_with(&prefix))
        .collect();
    if files.is_empty() {
        return Err(format!("未在仓库 {owner}/{repo}@{branch} 中找到目录 {source_path}"));
    }
    if files.len() > 400 {
        return Err("Skill 目录文件过多（超过 400 个），已拒绝下载".into());
    }
    fs::create_dir_all(store_root()).map_err(|e| format!("创建 Skill 存储目录失败：{e}"))?;
    let tmp = store_root().join(format!(".tmp-{}", uuid::Uuid::new_v4().simple()));
    let client = http_client()?;
    let result: Result<(), String> = async {
        for entry in &files {
            let rel = &entry.path[prefix.len()..];
            if rel.is_empty() || rel.split('/').any(|seg| seg == ".." || seg.is_empty()) {
                continue;
            }
            let bytes = fetch_repo_raw(&client, host, owner, repo, branch, &entry.path).await?;
            let target = tmp.join(rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::write(&target, &bytes).map_err(|e| format!("写入 {} 失败：{e}", target.display()))?;
        }
        if !tmp.join("SKILL.md").is_file() {
            return Err("该目录缺少 SKILL.md，不是有效的 Skill".into());
        }
        Ok(())
    }
    .await;
    if let Err(err) = result {
        let _ = fs::remove_dir_all(&tmp);
        return Err(err);
    }
    let hash = hash_dir(&tmp)?;
    Ok((tmp, hash))
}

fn front_matter_sha(tree: &[GitHubTreeEntry], source_path: &str, directory: &str) -> Option<(String, String)> {
    let md_path = if source_path.trim().is_empty() {
        "SKILL.md".to_string()
    } else {
        format!("{}/SKILL.md", source_path.trim().trim_matches('/'))
    };
    if let Some(entry) = tree
        .iter()
        .find(|e| e.kind == "blob" && e.path == md_path)
    {
        return Some((entry.sha.clone(), source_path.trim().to_string()));
    }
    // 兜底：按目录名匹配任意 SKILL.md
    for entry in tree {
        if entry.kind == "blob" && entry.path.ends_with("/SKILL.md") {
            let parent = entry.path.trim_end_matches("/SKILL.md");
            let dir = parent.rsplit('/').next().unwrap_or("");
            if dir == directory {
                return Some((entry.sha.clone(), parent.to_string()));
            }
        }
    }
    None
}

fn replace_store_dir(tmp: &Path, directory: &str) -> Result<(), String> {
    let target = store_root().join(directory);
    remove_path(&target)?;
    fs::rename(tmp, &target).map_err(|e| format!("写入 Skill 主副本失败：{e}"))
}

/// 安装仓库里发现的 Skill（`app` 给出时同时对该客户端启用）。
pub async fn install_skill(skill: DiscoverableSkill, app: Option<String>) -> Result<AgentSkill, String> {
    let host = effective_repo_host(skill.repo_host.as_deref());
    if !repo_coords_ok_for(&host, &skill.repo_owner, &skill.repo_name) {
        return Err("仓库坐标不合法".into());
    }
    let directory = skill.directory.trim().trim_matches('/').to_string();
    if !valid_segment(&directory) {
        return Err("Skill 目录名不合法".into());
    }
    let branch = normalize_branch(&skill.repo_branch);
    let mut source_path = skill.source_path.clone().unwrap_or_default();
    let tree = fetch_repo_tree(&host, &skill.repo_owner, &skill.repo_name, &branch).await?;
    if source_path.trim().is_empty() {
        // 没有目录路径（如 skills.sh 结果）：先查树定位
        let Some((_, parent)) = front_matter_sha(&tree, "", &directory) else {
            return Err(format!(
                "未在 {}/{}@{branch} 中找到目录 {directory}",
                skill.repo_owner, skill.repo_name
            ));
        };
        source_path = parent;
    }
    // GitHub 用 SKILL.md 的 blob sha；GitLab 等无 blob sha 的主机用内容 sha256 指纹。
    let remote_sha = if host == GITHUB_HOST {
        front_matter_sha(&tree, &source_path, &directory).map(|(sha, _)| sha)
    } else {
        let client = http_client()?;
        remote_md_sha256(&client, &host, &skill.repo_owner, &skill.repo_name, &branch, &source_path).await
    };
    let (tmp, hash) =
        download_to_temp(&host, &skill.repo_owner, &skill.repo_name, &branch, &source_path).await?;

    let mut skills = load_skills();
    let id = format!("{}:{}:{}", skill.repo_owner, skill.repo_name, directory);
    if let Some(other) = skills.iter().find(|s| s.directory == directory && s.id != id) {
        let _ = fs::remove_dir_all(&tmp);
        return Err(format!("目录名 {directory} 已被 Skill「{}」占用", other.name));
    }
    replace_store_dir(&tmp, &directory)?;
    let (parsed_name, description) = read_skill_md(&store_root().join(&directory)).unwrap_or_default();
    let mut apps = McpApps::default();
    if let Some(app_key) = app.as_deref().and_then(McpApp::parse) {
        if McpApp::SUPPORTED.contains(&app_key) {
            apps.set(app_key, true);
        }
    }
    let now = now_secs();
    let record = AgentSkill {
        id,
        name: if skill.name.trim().is_empty() || parsed_name.is_empty() {
            if !parsed_name.is_empty() { parsed_name } else if skill.name.trim().is_empty() { directory.clone() } else { skill.name.clone() }
        } else {
            skill.name.clone()
        },
        description,
        directory: directory.clone(),
        repo_host: (host != GITHUB_HOST).then(|| host.clone()),
        repo_owner: Some(skill.repo_owner.clone()),
        repo_name: Some(skill.repo_name.clone()),
        repo_branch: Some(branch.clone()),
        source_path: Some(source_path.clone()),
        readme_url: skill
            .readme_url
            .clone()
            .or_else(|| Some(repo_web_url(&host, &skill.repo_owner, &skill.repo_name))),
        apps,
        installed_at: now,
        updated_at: None,
        content_hash: Some(hash),
        remote_sha,
    };
    let mut record_for_return = record.clone();
    if let Some(index) = skills.iter().position(|s| s.id == record.id) {
        skills[index] = record;
        record_for_return = skills[index].clone();
    } else {
        skills.push(record);
    }
    save_skills(&skills)?;
    // 已启用客户端立即投影
    let settings = load_settings();
    for app_key in McpApp::SUPPORTED.iter().copied() {
        if record_for_return.apps.get(app_key) {
            if let Err(err) = sync_skill(&record_for_return, app_key, &settings.sync_method) {
                return Err(format!("已安装，但同步到 {} 失败：{err}", app_key.label()));
            }
        }
    }
    Ok(record_for_return)
}

/// 安装 skills.sh 搜索到的 Skill。
pub async fn install_sh_skill(skill: SkillsShSkill, app: Option<String>) -> Result<AgentSkill, String> {
    if !repo_coords_ok(&skill.repo_owner, &skill.repo_name) {
        return Err("skills.sh 返回的仓库坐标不合法".into());
    }
    let directory = skill.directory.trim().trim_matches('/').to_string();
    if !valid_segment(&directory) {
        return Err("Skill 目录名不合法".into());
    }
    let discover = DiscoverableSkill {
        key: skill.key.clone(),
        name: skill.name.clone(),
        description: String::new(),
        directory: directory.clone(),
        source_path: None,
        readme_url: skill
            .readme_url
            .clone()
            .or_else(|| Some(format!("https://github.com/{}/{}", skill.repo_owner, skill.repo_name))),
        repo_host: None,
        repo_owner: skill.repo_owner.clone(),
        repo_name: skill.repo_name.clone(),
        repo_branch: normalize_branch(&skill.repo_branch),
    };
    install_skill(discover, app).await
}

/// 检查全部已安装 Skill 的更新（对比远端 `SKILL.md` blob sha）。
pub async fn check_updates() -> SkillUpdateCheckResult {
    let skills = load_skills();
    let mut by_repo: BTreeMap<(String, String, String, String), Vec<AgentSkill>> = BTreeMap::new();
    for skill in skills {
        let (Some(owner), Some(name)) = (skill.repo_owner.clone(), skill.repo_name.clone()) else {
            continue;
        };
        if skill.remote_sha.is_none() {
            continue;
        }
        let branch = normalize_branch(skill.repo_branch.as_deref().unwrap_or("main"));
        let host = effective_repo_host(skill.repo_host.as_deref());
        by_repo.entry((host, owner, name, branch)).or_default().push(skill);
    }
    let client = http_client().ok();
    let mut updates = Vec::new();
    let mut failures = Vec::new();
    for ((host, owner, name, branch), repo_skills) in by_repo {
        match fetch_repo_tree_with_fallback(&host, &owner, &name, &branch).await {
            Ok((tree, _)) => {
                for skill in repo_skills {
                    let source_path = skill.source_path.clone().unwrap_or_default();
                    let remote_sha = if host == GITHUB_HOST {
                        front_matter_sha(&tree, &source_path, &skill.directory).map(|(sha, _)| sha)
                    } else {
                        let Some(client) = client.as_ref() else { continue };
                        remote_md_sha256(client, &host, &owner, &name, &branch, &source_path).await
                    };
                    let Some(remote_sha) = remote_sha else {
                        continue;
                    };
                    if skill.remote_sha.as_deref() != Some(remote_sha.as_str()) {
                        updates.push(SkillUpdateInfo {
                            id: skill.id.clone(),
                            name: skill.name.clone(),
                            current_hash: skill.remote_sha.clone(),
                            remote_hash: remote_sha,
                        });
                    }
                }
            }
            Err(error) => failures.push(SkillRepoFailure {
                owner,
                name,
                branch,
                error,
            }),
        }
    }
    SkillUpdateCheckResult { updates, failures }
}

/// 更新单个 Skill 到远端最新内容。
pub async fn update_skill(skill_id: &str) -> Result<AgentSkill, String> {
    let mut skills = load_skills();
    let index = skills
        .iter()
        .position(|s| s.id == skill_id)
        .ok_or_else(|| format!("未找到 Skill：{skill_id}"))?;
    let skill = skills[index].clone();
    let (Some(owner), Some(name)) = (skill.repo_owner.clone(), skill.repo_name.clone()) else {
        return Err("该 Skill 没有仓库来源，无法检查更新".into());
    };
    let branch = normalize_branch(skill.repo_branch.as_deref().unwrap_or("main"));
    let host = effective_repo_host(skill.repo_host.as_deref());
    let tree = fetch_repo_tree(&host, &owner, &name, &branch).await?;
    let source_path = match skill.source_path.clone() {
        Some(path) if !path.trim().is_empty() => path,
        _ => front_matter_sha(&tree, "", &skill.directory)
            .map(|(_, parent)| parent)
            .ok_or_else(|| format!("未在 {owner}/{name}@{branch} 中找到目录 {}", skill.directory))?,
    };
    let remote_sha = if host == GITHUB_HOST {
        front_matter_sha(&tree, &source_path, &skill.directory).map(|(sha, _)| sha)
    } else {
        let client = http_client()?;
        remote_md_sha256(&client, &host, &owner, &name, &branch, &source_path).await
    };
    let (tmp, hash) = download_to_temp(&host, &owner, &name, &branch, &source_path).await?;
    replace_store_dir(&tmp, &skill.directory)?;
    let (parsed_name, description) = read_skill_md(&store_root().join(&skill.directory)).unwrap_or_default();
    let updated = &mut skills[index];
    if !parsed_name.is_empty() {
        updated.name = parsed_name;
    }
    updated.description = description;
    updated.source_path = Some(source_path);
    updated.content_hash = Some(hash);
    updated.remote_sha = remote_sha;
    updated.updated_at = Some(now_secs());
    let updated = updated.clone();
    save_skills(&skills)?;
    let settings = load_settings();
    for app in McpApp::SUPPORTED {
        if updated.apps.get(app) {
            let _ = sync_skill(&updated, app, &settings.sync_method);
        }
    }
    Ok(updated)
}

// ---------------------------------------------------------------------------
// ZIP 安装 / 未管理 Skill 导入
// ---------------------------------------------------------------------------

/// 从 ZIP 安装 Skill：每个含 `SKILL.md` 的目录视为一个 Skill。
pub fn install_from_zip(file_path: &str, app: Option<String>) -> Result<ZipInstallResult, String> {
    let file = fs::File::open(file_path).map_err(|e| format!("打开 ZIP 失败：{e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("解析 ZIP 失败：{e}"))?;
    let mut entries: Vec<(String, bool)> = Vec::new();
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| format!("读取 ZIP 条目失败：{e}"))?;
        let name = entry.name().replace('\\', "/");
        entries.push((name, entry.is_dir()));
    }
    // 找所有 SKILL.md
    let mut roots: Vec<String> = Vec::new();
    for (name, is_dir) in &entries {
        if *is_dir {
            continue;
        }
        let Some(fname) = name.rsplit('/').next() else { continue };
        if fname != "SKILL.md" {
            continue;
        }
        let parent = match name.rsplit_once('/') {
            Some((p, _)) => p.to_string(),
            None => String::new(),
        };
        if !roots.contains(&parent) {
            roots.push(parent);
        }
    }
    if roots.is_empty() {
        return Err("ZIP 里没有找到 SKILL.md".into());
    }
    let mut installed = Vec::new();
    let mut skipped = Vec::new();
    let mut skills = load_skills();
    let settings = load_settings();
    for root in roots.into_iter().take(20) {
        let prefix = if root.is_empty() { String::new() } else { format!("{root}/") };
        fs::create_dir_all(store_root()).map_err(|e| format!("创建 Skill 存储目录失败：{e}"))?;
        let tmp = store_root().join(format!(".tmp-{}", uuid::Uuid::new_v4().simple()));
        let extract_result: Result<(), String> = (|| {
            for i in 0..archive.len() {
                let mut entry = archive.by_index(i).map_err(|e| format!("读取 ZIP 条目失败：{e}"))?;
                if entry.is_dir() {
                    continue;
                }
                let name = entry.name().replace('\\', "/");
                if !name.starts_with(&prefix) {
                    continue;
                }
                let rel = &name[prefix.len()..];
                if rel.is_empty() || rel.split('/').any(|seg| seg == ".." || seg.is_empty()) {
                    continue;
                }
                let target = tmp.join(rel);
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes).map_err(|e| format!("解压 {name} 失败：{e}"))?;
                fs::write(&target, &bytes).map_err(|e| format!("写入 {} 失败：{e}", target.display()))?;
            }
            if !tmp.join("SKILL.md").is_file() {
                return Err("目录缺少 SKILL.md".into());
            }
            Ok(())
        })();
        if let Err(err) = extract_result {
            let _ = fs::remove_dir_all(&tmp);
            return Err(err);
        }
        let (parsed_name, description) = read_skill_md(&tmp).unwrap_or_default();
        let mut directory = root.rsplit('/').next().unwrap_or("").to_string();
        if directory.is_empty() || !valid_segment(&directory) {
            directory = slugify_dir(&parsed_name);
        }
        let id = format!("local:{directory}");
        if let Some(existing) = skills.iter().find(|s| s.directory == directory) {
            let _ = fs::remove_dir_all(&tmp);
            skipped.push(ZipSkippedSkill {
                directory: directory.clone(),
                existing_id: existing.id.clone(),
                existing_name: existing.name.clone(),
            });
            continue;
        }
        replace_store_dir(&tmp, &directory)?;
        let hash = hash_dir(&store_root().join(&directory)).ok();
        let mut apps = McpApps::default();
        if let Some(app_key) = app.as_deref().and_then(McpApp::parse) {
            if McpApp::SUPPORTED.contains(&app_key) {
                apps.set(app_key, true);
            }
        }
        let record = AgentSkill {
            id,
            name: if parsed_name.is_empty() { directory.clone() } else { parsed_name },
            description,
            directory: directory.clone(),
            repo_host: None,
            repo_owner: None,
            repo_name: None,
            repo_branch: None,
            source_path: None,
            readme_url: None,
            apps,
            installed_at: now_secs(),
            updated_at: None,
            content_hash: hash,
            remote_sha: None,
        };
        if let Some(app_key) = app.as_deref().and_then(McpApp::parse) {
            let _ = sync_skill(&record, app_key, &settings.sync_method);
        }
        skills.push(record.clone());
        installed.push(record);
    }
    save_skills(&skills)?;
    Ok(ZipInstallResult { installed, skipped })
}

/// 把客户端目录里未管理的 Skill 纳入本库（主副本为复制）。
pub fn import_unmanaged(imports: Vec<ImportSkillSelection>) -> Result<Vec<AgentSkill>, String> {
    let existing = load_skills();
    let unmanaged = scan_unmanaged(&existing);
    let lookup: BTreeMap<String, PathBuf> = unmanaged
        .iter()
        .map(|u| (u.directory.clone(), PathBuf::from(&u.path)))
        .collect();
    let mut skills = existing;
    let settings = load_settings();
    let mut created = Vec::new();
    for selection in imports {
        let directory = selection.directory.trim().to_string();
        if !valid_segment(&directory) {
            return Err(format!("目录名不合法：{directory}"));
        }
        let Some(source) = lookup.get(&directory) else {
            return Err(format!("未找到未管理的 Skill：{directory}"));
        };
        if skills.iter().any(|s| s.directory == directory) {
            return Err(format!("Skill 目录 {directory} 已在库中"));
        }
        fs::create_dir_all(store_root()).map_err(|e| format!("创建 Skill 存储目录失败：{e}"))?;
        let target = store_root().join(&directory);
        remove_path(&target)?;
        copy_dir_all(source, &target)?;
        let (parsed_name, description) = read_skill_md(&target).unwrap_or_default();
        let record = AgentSkill {
            id: format!("local:{directory}"),
            name: if parsed_name.is_empty() { directory.clone() } else { parsed_name },
            description,
            directory: directory.clone(),
            repo_host: None,
            repo_owner: None,
            repo_name: None,
            repo_branch: None,
            source_path: None,
            readme_url: None,
            apps: selection.apps.clone(),
            installed_at: now_secs(),
            updated_at: None,
            content_hash: hash_dir(&target).ok(),
            remote_sha: None,
        };
        for app in McpApp::SUPPORTED {
            if record.apps.get(app) {
                let _ = sync_skill(&record, app, &settings.sync_method);
            }
        }
        skills.push(record.clone());
        created.push(record);
    }
    save_skills(&skills)?;
    Ok(created)
}

// ---------------------------------------------------------------------------
// skills.sh 搜索
// ---------------------------------------------------------------------------

pub async fn search_skills_sh(query: &str, limit: usize, offset: usize) -> Result<SkillsShSearchResult, String> {
    let client = http_client()?;
    let resp = client
        .get("https://skills.sh/api/search")
        .query(&[
            ("q", query.to_string()),
            ("limit", limit.max(1).min(50).to_string()),
            ("offset", offset.to_string()),
        ])
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .map_err(|e| format!("连接 skills.sh 失败：{e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("skills.sh 返回 HTTP {status}"));
    }
    let value: Value = resp.json().await.map_err(|e| format!("解析 skills.sh 响应失败：{e}"))?;
    let mut skills = Vec::new();
    if let Some(items) = value.get("skills").and_then(Value::as_array) {
        for item in items {
            let source = item.get("source").and_then(Value::as_str).unwrap_or("");
            let Some((owner, repo)) = source.split_once('/') else {
                continue;
            };
            if !repo_coords_ok(owner, repo) {
                continue;
            }
            let id = item.get("id").and_then(Value::as_str).unwrap_or(owner).to_string();
            let name = item.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
            let directory = item
                .get("skillId")
                .and_then(Value::as_str)
                .unwrap_or(&name)
                .to_string();
            if directory.is_empty() {
                continue;
            }
            skills.push(SkillsShSkill {
                key: id,
                name,
                directory,
                repo_owner: owner.to_string(),
                repo_name: repo.to_string(),
                repo_branch: "main".to_string(),
                installs: item.get("installs").and_then(Value::as_u64).unwrap_or(0),
                readme_url: Some(format!("https://github.com/{owner}/{repo}")),
            });
        }
    }
    Ok(SkillsShSearchResult {
        skills,
        total_count: value.get("count").and_then(Value::as_u64).unwrap_or(0),
        query: value
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or(query)
            .to_string(),
    })
}

// ---------------------------------------------------------------------------
// 仓库访问令牌（按主机存，只在本机；对应 cc-switch `skill_repo_tokens`）
// ---------------------------------------------------------------------------

const GITHUB_HOST: &str = "github.com";
const REPO_TOKEN_MAX_LEN: usize = 1024;

fn normalize_token_host(host: &str) -> Result<String, String> {
    let normalized = host.trim().to_ascii_lowercase();
    if normalized == GITHUB_HOST || is_valid_gitlab_host(&normalized) {
        Ok(normalized)
    } else {
        Err(format!(
            "不支持的仓库主机：{host}（支持 {GITHUB_HOST} 或 GitLab 实例域名，例如 gitlab.com、git.example.com:8443）"
        ))
    }
}

fn validate_repo_token(token: &str) -> Result<String, String> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err("访问令牌不能为空".into());
    }
    if trimmed.len() > REPO_TOKEN_MAX_LEN {
        return Err(format!("访问令牌过长（最多 {REPO_TOKEN_MAX_LEN} 字符）"));
    }
    // 令牌会进 HTTP 头：只收可见 ASCII，引号、反斜杠、空白一律拒绝。
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_graphic() && c != '"' && c != '\'' && c != '\\')
    {
        return Err("访问令牌包含不支持的字符（引号、反斜杠或空白）".into());
    }
    Ok(trimmed.to_string())
}

fn load_repo_token_map() -> BTreeMap<String, String> {
    let Ok(text) = fs::read_to_string(repo_tokens_file()) else {
        return BTreeMap::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return BTreeMap::new();
    };
    value
        .get("hosts")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(host, entry)| {
                    entry
                        .get("token")
                        .and_then(Value::as_str)
                        .map(|token| (host.clone(), token.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn save_repo_token_map(map: &BTreeMap<String, String>) -> Result<(), String> {
    let mut hosts = serde_json::Map::new();
    for (host, token) in map {
        hosts.insert(host.clone(), serde_json::json!({ "token": token }));
    }
    let path = repo_tokens_file();
    write_json(&path, &serde_json::json!({ "hosts": hosts }))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn invalidate_discovery_cache() {
    let _ = fs::remove_file(discovered_cache_file());
}

/// 这台主机的访问令牌；没设置时返回 `None`。
pub fn get_repo_token(host: &str) -> Option<String> {
    let host = normalize_token_host(host).ok()?;
    load_repo_token_map().get(&host).cloned()
}

pub fn repo_token_list() -> RepoTokenList {
    RepoTokenList {
        hosts: load_repo_token_map().into_keys().collect(),
        secure_storage: false,
    }
}

/// 保存（覆盖）一台主机的访问令牌，返回规范化后的主机名。
pub fn set_repo_token(host: &str, token: &str) -> Result<String, String> {
    let host = normalize_token_host(host)?;
    let token = validate_repo_token(token)?;
    let mut map = load_repo_token_map();
    map.insert(host.clone(), token);
    save_repo_token_map(&map)?;
    invalidate_discovery_cache();
    Ok(host)
}

/// 删除一台主机的访问令牌，返回规范化后的主机名。
pub fn delete_repo_token(host: &str) -> Result<String, String> {
    let host = normalize_token_host(host)?;
    let mut map = load_repo_token_map();
    if map.remove(&host).is_some() {
        save_repo_token_map(&map)?;
    }
    invalidate_discovery_cache();
    Ok(host)
}

// ---------------------------------------------------------------------------
// 卸载备份（对应 cc-switch `services/skill/backup.rs`）
// ---------------------------------------------------------------------------

const SKILL_BACKUP_RETAIN_COUNT: usize = 20;

fn sanitize_backup_segment(segment: &str) -> String {
    let sanitized: String = segment
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' => c,
            _ => '-',
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    if sanitized.is_empty() {
        "skill".to_string()
    } else {
        sanitized
    }
}

fn backup_path_for_id(backup_id: &str) -> Result<PathBuf, String> {
    if backup_id.trim().is_empty()
        || backup_id.contains("..")
        || backup_id.contains('/')
        || backup_id.contains('\\')
    {
        return Err(format!("备份 ID 不合法：{backup_id}"));
    }
    Ok(backup_root().join(backup_id))
}

fn cleanup_old_skill_backups() -> Result<(), String> {
    let dir = backup_root();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Ok(());
    };
    let mut dirs: Vec<(PathBuf, SystemTime)> = entries
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            if !meta.is_dir() {
                return None;
            }
            Some((entry.path(), meta.modified().unwrap_or(UNIX_EPOCH)))
        })
        .collect();
    if dirs.len() <= SKILL_BACKUP_RETAIN_COUNT {
        return Ok(());
    }
    dirs.sort_by_key(|(_, modified)| *modified);
    let remove_count = dirs.len() - SKILL_BACKUP_RETAIN_COUNT;
    for (path, _) in dirs.into_iter().take(remove_count) {
        let _ = remove_path(&path);
    }
    Ok(())
}

/// 卸载前把主副本整目录复制进备份目录并写 `meta.json`；主副本不存在时不备份。
fn create_uninstall_backup(skill: &AgentSkill, source: &Path) -> Result<Option<PathBuf>, String> {
    if !source.is_dir() {
        return Ok(None);
    }
    let root = backup_root();
    fs::create_dir_all(&root).map_err(|e| format!("创建备份目录失败：{e}"))?;
    let stamp = now_secs();
    let slug = sanitize_backup_segment(&skill.directory);
    let mut backup_path = root.join(format!("{stamp}_{slug}"));
    let mut counter = 1;
    while backup_path.exists() {
        backup_path = root.join(format!("{stamp}_{slug}_{counter}"));
        counter += 1;
    }
    let write = || -> Result<(), String> {
        copy_dir_all(source, &backup_path.join("skill"))?;
        let metadata = SkillBackupMetadata {
            skill: skill.clone(),
            backup_created_at: now_secs(),
            source_path: source.to_string_lossy().into_owned(),
        };
        let text = serde_json::to_string_pretty(&metadata).map_err(|e| e.to_string())?;
        fs::write(backup_path.join("meta.json"), text).map_err(|e| format!("写入备份元数据失败：{e}"))
    };
    if let Err(err) = write() {
        let _ = remove_path(&backup_path);
        return Err(err);
    }
    let _ = cleanup_old_skill_backups();
    Ok(Some(backup_path))
}

fn read_backup_metadata(backup_path: &Path) -> Result<SkillBackupMetadata, String> {
    let text = fs::read_to_string(backup_path.join("meta.json"))
        .map_err(|e| format!("读取备份元数据失败：{e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("解析备份元数据失败：{e}"))
}

/// 列出全部卸载备份（新的在前）。
pub fn list_backups() -> Result<Vec<SkillBackupEntry>, String> {
    let root = backup_root();
    let mut entries = Vec::new();
    let Ok(read_dir) = fs::read_dir(&root) else {
        return Ok(entries);
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let backup_id = entry.file_name().to_string_lossy().to_string();
        match read_backup_metadata(&path) {
            Ok(metadata) => entries.push(SkillBackupEntry {
                backup_id,
                backup_path: path.to_string_lossy().into_owned(),
                created_at: metadata.backup_created_at,
                skill: metadata.skill,
            }),
            Err(_) => continue,
        }
    }
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.created_at));
    Ok(entries)
}

pub fn delete_backup(backup_id: &str) -> Result<bool, String> {
    let path = backup_path_for_id(backup_id)?;
    let meta = fs::symlink_metadata(&path).map_err(|e| format!("备份不存在：{e}"))?;
    if !meta.is_dir() {
        return Err(format!("备份不是目录：{}", path.display()));
    }
    fs::remove_dir_all(&path).map_err(|e| format!("删除备份失败：{e}"))?;
    Ok(true)
}

/// 从卸载备份恢复一个 Skill（`app` 给出时同时对该客户端启用）。
pub fn restore_backup(backup_id: &str, app: Option<String>) -> Result<AgentSkill, String> {
    let path = backup_path_for_id(backup_id)?;
    let metadata = read_backup_metadata(&path)?;
    let backup_skill_dir = path.join("skill");
    if !backup_skill_dir.join("SKILL.md").is_file() {
        return Err(format!(
            "备份无效或缺少 SKILL.md：{}",
            backup_skill_dir.display()
        ));
    }
    let mut skills = load_skills();
    if skills.iter().any(|s| s.id == metadata.skill.id)
        || skills
            .iter()
            .any(|s| s.directory.eq_ignore_ascii_case(&metadata.skill.directory))
    {
        return Err(format!(
            "同名 Skill 已存在，请先卸载当前版本：{}",
            metadata.skill.directory
        ));
    }
    let directory = metadata.skill.directory.trim().trim_matches('/').to_string();
    if !valid_segment(&directory) {
        return Err(format!("Skill 目录名不合法：{}", metadata.skill.directory));
    }
    let restore_path = store_root().join(&directory);
    if restore_path.exists() || fs::symlink_metadata(&restore_path).is_ok() {
        return Err(format!("恢复目标已存在：{}", restore_path.display()));
    }
    let selected_app = match app.as_deref() {
        Some(key) => Some(
            McpApp::parse(key)
                .filter(|a| McpApp::SUPPORTED.contains(a))
                .ok_or_else(|| format!("未知客户端：{key}"))?,
        ),
        None => None,
    };
    fs::create_dir_all(store_root()).map_err(|e| format!("创建 Skill 存储目录失败：{e}"))?;
    copy_dir_all(&backup_skill_dir, &restore_path)?;

    let mut restored = metadata.skill;
    restored.directory = directory;
    restored.installed_at = now_secs();
    restored.updated_at = None;
    restored.content_hash = hash_dir(&restore_path).ok();
    restored.apps = McpApps::default();
    if let Some(app) = selected_app {
        if let Err(err) = sync_skill(&restored, app, &load_settings().sync_method) {
            let _ = remove_path(&restore_path);
            return Err(format!("{}：{err}", app.label()));
        }
        restored.apps.set(app, true);
    }
    skills.push(restored.clone());
    if let Err(err) = save_skills(&skills) {
        if let Some(app) = selected_app {
            let _ = unsync_skill(&restored, app);
        }
        let _ = remove_path(&restore_path);
        return Err(err);
    }
    Ok(restored)
}

// ---------------------------------------------------------------------------
// 缺失记录清理 / 本地元数据刷新 / 存储位置迁移
// ---------------------------------------------------------------------------

fn main_copy_missing(skill: &AgentSkill) -> bool {
    let dir = skill.directory.trim();
    if !valid_segment(dir) {
        return true;
    }
    !store_root().join(dir).is_dir()
}

/// 列出主副本已经不在的 Skill ID。
pub fn list_missing() -> Vec<String> {
    load_skills()
        .into_iter()
        .filter(main_copy_missing)
        .map(|s| s.id)
        .collect()
}

/// 只移除主副本已经不在的 Skill 记录（以及指向主副本的失效符号链接），返回实际移除的 ID。
pub fn remove_missing(ids: &[String]) -> Vec<String> {
    let mut skills = load_skills();
    let mut removed = Vec::new();
    let store = store_root();
    let mut kept = Vec::with_capacity(skills.len());
    for skill in skills.drain(..) {
        if !ids.iter().any(|id| id == &skill.id) || !main_copy_missing(&skill) {
            kept.push(skill);
            continue;
        }
        let source = store.join(&skill.directory);
        for app in McpApp::SUPPORTED {
            let destination = app_skills_dir(app).join(&skill.directory);
            if destination == source {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&destination) else {
                continue;
            };
            if !meta.file_type().is_symlink() {
                continue;
            }
            // 只清理指向已缺失主副本的链接；指向别处的链接是用户自己的，保留。
            let target = fs::read_link(&destination).ok();
            let points_to_store = target.is_some_and(|t| {
                let resolved = if t.is_absolute() {
                    t
                } else {
                    destination
                        .parent()
                        .map(|p| p.join(&t))
                        .unwrap_or(t)
                };
                resolved == source || resolved.starts_with(&store)
            });
            if points_to_store {
                let _ = remove_path(&destination);
            }
        }
        removed.push(skill.id.clone());
    }
    if !removed.is_empty() && save_skills(&kept).is_ok() {
        return removed;
    }
    if removed.is_empty() {
        return removed;
    }
    Vec::new()
}

/// 刷新本地（非仓库安装）Skill 的元数据：手动改了 SKILL.md 后同步名称/描述/哈希。
/// 返回实际更新的条数。
pub fn refresh_local_skill_metadata() -> usize {
    let mut skills = load_skills();
    let store = store_root();
    let mut refreshed = 0;
    for skill in skills.iter_mut() {
        if skill.repo_owner.is_some() {
            continue;
        }
        let dir = skill.directory.trim();
        if !valid_segment(dir) {
            continue;
        }
        let local_dir = store.join(dir);
        if !local_dir.join("SKILL.md").is_file() {
            continue;
        }
        let Ok(new_hash) = hash_dir(&local_dir) else {
            continue;
        };
        if skill.content_hash.as_deref() == Some(new_hash.as_str()) {
            continue;
        }
        if let Ok((name, description)) = read_skill_md(&local_dir) {
            if !name.is_empty() {
                skill.name = name;
            }
            skill.description = description;
        }
        skill.content_hash = Some(new_hash);
        refreshed += 1;
    }
    if refreshed > 0 {
        let _ = save_skills(&skills);
    }
    refreshed
}

fn normalize_storage_location(target: &str) -> Result<String, String> {
    match target {
        "cc_switch" | "unified" => Ok(target.to_string()),
        _ => Err("存储位置只能是 cc_switch 或 unified".into()),
    }
}

/// 迁移 Skill 主副本存储位置（本应用数据目录 ↔ `~/.agents/skills`）。
/// 安全策略：先移文件，后改设置；软错误逐条收集不中断。
pub fn migrate_storage(target: &str) -> Result<MigrationResult, String> {
    let target = normalize_storage_location(target)?;
    let mut settings = load_settings();
    let current = normalize_storage_location(&settings.storage_location)?;
    let mut result = MigrationResult {
        migrated_count: 0,
        skipped_count: 0,
        errors: Vec::new(),
    };
    if current == target {
        return Ok(result);
    }
    let old_dir = if current == "unified" {
        home_dir().join(".agents").join("skills")
    } else {
        skills_root().join("store")
    };
    let new_dir = if target == "unified" {
        home_dir().join(".agents").join("skills")
    } else {
        skills_root().join("store")
    };
    fs::create_dir_all(&new_dir).map_err(|e| format!("创建目标目录失败：{e}"))?;
    // 目标目录是符号链接或两个目录互为别名时，搬移会变成自我覆盖
    if fs::symlink_metadata(&new_dir)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(format!("目标存储目录是符号链接，已拒绝：{}", new_dir.display()));
    }
    if let (Ok(old_canon), Ok(new_canon)) = (fs::canonicalize(&old_dir), fs::canonicalize(&new_dir)) {
        if old_canon == new_canon {
            return Err("目标存储目录与当前目录相同（可能是符号链接），已拒绝".into());
        }
    }
    if new_dir.starts_with(&old_dir) || old_dir.starts_with(&new_dir) {
        return Err("目标存储目录不能嵌套在当前存储目录内".into());
    }

    let skills = load_skills();
    for skill in &skills {
        let directory = skill.directory.trim();
        if !valid_segment(directory) {
            result
                .errors
                .push(format!("{}: 目录名不合法，已跳过", skill.directory));
            continue;
        }
        let src = old_dir.join(directory);
        let dst = new_dir.join(directory);
        if !src.exists() {
            result.skipped_count += 1;
            continue;
        }
        if dst.exists() {
            result.skipped_count += 1;
            continue;
        }
        let moved = match fs::rename(&src, &dst) {
            Ok(()) => Ok(()),
            Err(_) => copy_dir_all(&src, &dst).and_then(|()| remove_path(&src)),
        };
        match moved {
            Ok(()) => result.migrated_count += 1,
            Err(err) => {
                let _ = remove_path(&dst);
                result.errors.push(format!("{directory}: {err}"));
            }
        }
    }

    settings.storage_location = target;
    save_settings(&settings)?;

    // 符号链接投影指向旧目录：逐个改指向新位置；复制出来的副本不受影响。
    if settings.sync_method == "symlink" {
        for skill in &skills {
            for app in McpApp::SUPPORTED {
                if !skill.apps.get(app) {
                    continue;
                }
                let dst = app_skills_dir(app).join(&skill.directory);
                let is_link = fs::symlink_metadata(&dst)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false);
                if is_link {
                    if let Err(err) = sync_skill(skill, app, "symlink") {
                        result.errors.push(format!("{} / {}: {err}", app.label(), skill.directory));
                    }
                }
            }
        }
    }
    Ok(result)
}

/// 在系统文件管理器中打开目录（cc-switch `open_cc_switch_skills_dir` / `open_skill_dir`）。
/// `target`：`store`（Skill 主副本根）、`skills_root`（agent-skills 根）或 `skill`（配合 `directory`）。
pub fn open_dir(target: &str, directory: Option<&str>) -> Result<(), String> {
    let path = match target {
        "store" => store_root(),
        "skills_root" => skills_root(),
        "skill" => {
            let dir = directory
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .ok_or("缺少 Skill 目录名")?;
            if !valid_segment(dir) {
                return Err("Skill 目录名不合法".into());
            }
            store_root().join(dir)
        }
        _ => return Err("未知的打开目标".into()),
    };
    if !path.is_dir() {
        return Err(format!("目录不存在：{}", path.display()));
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("打开目录失败：{e}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("打开目录失败：{e}"))?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("打开目录失败：{e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frontmatter_name_and_description() {
        let text = "---\nname: pdf-tools\ndescription: >\n  Work with PDF files\n  safely.\n---\n# Heading\nbody";
        let (name, desc) = parse_skill_md(text);
        assert_eq!(name, "pdf-tools");
        assert_eq!(desc, "Work with PDF files safely.");
    }

    #[test]
    fn parses_plain_skill_md_fallback() {
        let text = "# My Skill\nDoes something useful.";
        let (name, desc) = parse_skill_md(text);
        assert!(name.is_empty());
        assert_eq!(desc, "Does something useful.");
    }

    #[test]
    fn slugify_handles_cjk_and_spaces() {
        assert_eq!(slugify_dir("My Cool Skill!"), "my-cool-skill");
        assert_eq!(slugify_dir("中文 Skill"), "skill");
        assert_eq!(slugify_dir("  "), "skill");
    }

    #[test]
    fn finds_skill_md_entries_in_tree() {
        let tree = vec![
            GitHubTreeEntry { path: "skills/pdf/SKILL.md".into(), kind: "blob".into(), sha: "a".into() },
            GitHubTreeEntry { path: "skills/pdf/ref.md".into(), kind: "blob".into(), sha: "b".into() },
            GitHubTreeEntry { path: "README.md".into(), kind: "blob".into(), sha: "c".into() },
        ];
        let entries = find_skill_md_entries(&tree);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, "skills/pdf");
        assert_eq!(entries[0].1, "pdf");
    }

    #[test]
    fn parse_repo_source_supports_github_and_gitlab_forms() {
        let (host, owner, name, branch) = parse_repo_source("anthropics/skills").unwrap();
        assert_eq!((host.as_str(), owner.as_str(), name.as_str(), branch), (GITHUB_HOST, "anthropics", "skills", None));
        let (host, owner, name, branch) = parse_repo_source("https://github.com/foo/bar.git@dev").unwrap();
        assert_eq!((host.as_str(), owner.as_str(), name.as_str(), branch.as_deref()), (GITHUB_HOST, "foo", "bar", Some("dev")));
        let (host, owner, name, _) = parse_repo_source("https://gitlab.com/group/sub/repo").unwrap();
        assert_eq!((host.as_str(), owner.as_str(), name.as_str()), ("gitlab.com", "group/sub", "repo"));
        let (host, owner, name, _) = parse_repo_source("git.example.com:8443/team/agent-skills").unwrap();
        assert_eq!((host.as_str(), owner.as_str(), name.as_str()), ("git.example.com:8443", "team", "agent-skills"));
        // 非 github 的三段裸路径按 group/sub/repo 的 GitLab 解析会因主机校验失败被拒。
        assert!(parse_repo_source("gitlab.com/repo").is_err());
        assert!(parse_repo_source("a/b/c").is_err());
        assert!(parse_repo_source("").is_err());
    }

    #[test]
    fn repo_host_validation_rules() {
        assert!(is_valid_gitlab_host("gitlab.com"));
        assert!(is_valid_gitlab_host("git.example.com:8443"));
        assert!(!is_valid_gitlab_host("github.com"));
        assert!(!is_valid_gitlab_host("https://gitlab.com"));
        assert!(!is_valid_gitlab_host("gitlab.com/group"));
        assert!(!is_valid_gitlab_host("localhost"));
        assert!(!is_valid_gitlab_host("-bad.com"));
        assert!(valid_gitlab_namespace("group/sub"));
        assert!(!valid_gitlab_namespace("group//sub"));
        assert!(!valid_gitlab_namespace("group/.."));
        assert!(repo_coords_ok_for("gitlab.com", "group/sub", "repo"));
        assert!(!repo_coords_ok_for("gitlab.com", "a/b", "bad name"));
        assert_eq!(effective_repo_host(None), GITHUB_HOST);
        assert_eq!(effective_repo_host(Some("  GitLab.COM ")), "gitlab.com");
        assert!(normalize_token_host("gitlab.com").is_ok());
        assert!(normalize_token_host("git.corp.example:8443").is_ok());
        assert!(normalize_token_host("github.com").is_ok());
        assert!(normalize_token_host("not a host").is_err());
        assert!(normalize_token_host("https://gitlab.com").is_err());
        assert_eq!(
            skill_md_path("skills/pdf"),
            "skills/pdf/SKILL.md"
        );
        assert_eq!(skill_md_path(""), "SKILL.md");
        assert_eq!(sha256_hex(b"abc").len(), 64);
    }
}