//! Qoder 桌面客户端**已装版本**的 best-effort 探测（R5）。
//!
//! ## 诚实边界
//!
//! 本模块只回答「本机当前装的客户端是哪个版本号」；**读不到就返回 `None`**，
//! 由上层回退 `Unknown` —— 不拿工具内置的协议兜底常量（`campaign.rs` 的
//! `DESKTOP_CLIENT_VERSION`、`cosy.rs` 的 `COSY_VERSION`）冒充实测版本。
//!
//! ## 候选来源（按优先级，任一成功即返回；全部失败 ⇒ `None`）
//!
//! 1. CLI：`qoder --version` 输出里的首个语义化版本号；
//! 2. 安装目录 `resources/app/package.json` 的 `version`（Electron 形态，与 Trae 同源口径）；
//! 3. macOS：`/Applications/Qoder.app/Contents/Info.plist` 的 `CFBundleShortVersionString`。
//!
//! 注册表卸载项（Windows `DisplayVersion`）未接线：仓内未验证其键名 / 输出格式，
//! 去解析未验证的注册表形状属于编造协议；留待真机取证后补。
//!
//! ## 纪律
//!
//! - **纯解析函数**（输出 / 字节 → `Option<String>`）与**探测编排**分开：解析可喂 fixture 单测，
//!   不碰磁盘 / 进程；编排只做 best-effort 兜底，永不 panic、永不阻塞主流程。
//! - 所有文件读取 / 进程调用失败都静默继续到下一候选，不向上抛错误。

use std::path::PathBuf;

use serde_json::Value;

use crate::modules::process::run_cmd_timeout_full;
use crate::modules::qoder::region::QoderRegion;

/// CLI 单次调用超时（`--version` 应秒回；给足余量但必须有上界）。
const CLI_TIMEOUT_SECS: u64 = 5;

/// 从一段任意文本里提取**首个**语义化版本号（`x.y.z`，允许 `-rc.1` 类预发布后缀）。
///
/// 纯函数：可测。找不到合规形态返回 `None` —— 不把年份 / 端口号 / 错误文案里的数字
/// 硬凑成版本。
pub fn parse_semver_token(text: &str) -> Option<String> {
    for token in text.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '.' && ch != '-') {
        if let Some(version) = clean_semver(token) {
            return Some(version);
        }
    }
    None
}

/// 校验单个 token 是否为 `major.minor.patch`（预发布后缀可选）。
fn clean_semver(token: &str) -> Option<String> {
    let (core, pre) = token.split_once('-').unwrap_or((token, ""));
    let mut parts = core.split('.');
    let major = parts.next()?;
    let minor = parts.next()?;
    let patch = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    for digit in [major, minor, patch] {
        if digit.is_empty() || !digit.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    let version = if pre.is_empty() {
        core.to_string()
    } else {
        format!("{core}-{pre}")
    };
    Some(version)
}

/// 从 `package.json` 字节里取 `version` 字段；缺失 / 空串 / 非对象 ⇒ `None`。
pub fn parse_package_json_version(bytes: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    value
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

/// 从 `Info.plist` 字节里取 `CFBundleShortVersionString`；解析失败 ⇒ `None`。
///
/// 纯函数：只做最小 XML 键值定位（键后跟的第一个 `<string>…</string>`），不引 plist 解析器。
pub fn parse_plist_version(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let key = text.find("CFBundleShortVersionString")?;
    let after = &text[key..];
    let value_open = after.find("<string>")?;
    let rest = &after[value_open + "<string>".len()..];
    let value_close = rest.find("</string>")?;
    let value = rest[..value_close].trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

/// 探测本机已装客户端版本；任何来源都读不到 ⇒ `None`（上层显示 Unknown）。
pub fn probe_client_version(region: QoderRegion) -> Option<String> {
    // 1. CLI `qoder --version`。
    if let Some(output) =
        run_cmd_timeout_full("qoder", &["--version"], None, None, CLI_TIMEOUT_SECS)
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if let Some(version) = parse_semver_token(&stdout).or_else(|| parse_semver_token(&stderr)) {
            return Some(version);
        }
    }

    // 2. 安装目录 `resources/app/package.json`（Windows 候选目录；其它平台形态另列）。
    for dir in install_dir_candidates(region) {
        let package = dir.join("resources").join("app").join("package.json");
        if let Ok(bytes) = std::fs::read(&package) {
            if let Some(version) = parse_package_json_version(&bytes) {
                return Some(version);
            }
        }
    }

    // 3. macOS `.app` Info.plist。
    #[cfg(target_os = "macos")]
    {
        let plist = PathBuf::from("/Applications/Qoder.app/Contents/Info.plist");
        if let Ok(bytes) = std::fs::read(&plist) {
            if let Some(version) = parse_plist_version(&bytes) {
                return Some(version);
            }
        }
    }

    None
}

/// 安装目录候选（best-effort，不存在就跳过；不猜路径之外的位置）。
fn install_dir_candidates(region: QoderRegion) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let local_appdata = match std::env::var("LOCALAPPDATA") {
        Ok(value) if !value.trim().is_empty() => Some(PathBuf::from(value)),
        _ => dirs::home_dir().map(|home| home.join("AppData").join("Local")),
    };

    if let Some(base) = local_appdata {
        for name in launcher_dir_names(region) {
            candidates.push(base.join("Programs").join(name));
            candidates.push(base.join(name));
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join(".config").join("Qoder"));
        }
    }

    candidates
}

/// launcher 目录名候选（国内版带 `CN` 形态；国际版只有 `Qoder`），与 `native.rs` 同口径。
fn launcher_dir_names(region: QoderRegion) -> &'static [&'static str] {
    match region {
        QoderRegion::Cn => &["Qoder CN", "QoderCN", "Qoder"],
        QoderRegion::Global => &["Qoder"],
    }
}

/// 探测编排可注入的替身签名：便于在单测里钉住「CLI / 文件」两条来源，不真起进程 / 读盘。
pub trait VersionProbe {
    fn cli_version(&self) -> Option<String>;
    fn package_json_version(&self, dir: &std::path::Path) -> Option<String>;
}

/// 真实编排（进程 + 文件系统）。
pub struct RealProbe;

impl VersionProbe for RealProbe {
    fn cli_version(&self) -> Option<String> {
        let output = run_cmd_timeout_full("qoder", &["--version"], None, None, CLI_TIMEOUT_SECS)?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        parse_semver_token(&stdout).or_else(|| parse_semver_token(&stderr))
    }

    fn package_json_version(&self, dir: &std::path::Path) -> Option<String> {
        let package = dir.join("resources").join("app").join("package.json");
        let bytes = std::fs::read(package).ok()?;
        parse_package_json_version(&bytes)
    }
}

/// 按候选顺序取版本；`probe` 可替换为测试替身。
pub fn probe_with<P: VersionProbe>(probe: &P, region: QoderRegion) -> Option<String> {
    if let Some(version) = probe.cli_version() {
        return Some(version);
    }
    for dir in install_dir_candidates(region) {
        if let Some(version) = probe.package_json_version(&dir) {
            return Some(version);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_extracts_first_valid_token() {
        assert_eq!(
            parse_semver_token("qoder 0.4.3 (stable)"),
            Some("0.4.3".to_string())
        );
        assert_eq!(
            parse_semver_token("version=1.1.69-rc.2"),
            Some("1.1.69-rc.2".to_string())
        );
        assert_eq!(parse_semver_token("  2.0.10 "), Some("2.0.10".to_string()));
    }

    #[test]
    fn semver_rejects_ports_years_and_partial_forms() {
        assert_eq!(parse_semver_token("listen on 127.0.0.1:7890"), None);
        assert_eq!(parse_semver_token("built 2026-12-17"), None);
        assert_eq!(parse_semver_token("0.4"), None);
        assert_eq!(parse_semver_token(""), None);
        assert_eq!(parse_semver_token("no version here"), None);
    }

    #[test]
    fn package_json_version_reads_and_validates() {
        assert_eq!(
            parse_package_json_version(br#"{"name":"qoder","version":"1.2.3"}"#),
            Some("1.2.3".to_string())
        );
        assert_eq!(parse_package_json_version(b"{}"), None);
        assert_eq!(parse_package_json_version(br#"{"version":"  "}"#), None);
        assert_eq!(parse_package_json_version(br#"{"version":42}"#), None);
        assert_eq!(parse_package_json_version(b"not json"), None);
    }

    #[test]
    fn plist_version_reads_string_value() {
        let plist = br#"<?xml version="1.0"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN">
<dict>
  <key>CFBundleName</key><string>Qoder</string>
  <key>CFBundleShortVersionString</key><string>1.3.0</string>
</dict>"#;
        assert_eq!(parse_plist_version(plist), Some("1.3.0".to_string()));
        assert_eq!(parse_plist_version(b"<dict></dict>"), None);
        assert_eq!(
            parse_plist_version(br#"<key>CFBundleShortVersionString</key><string>  </string>"#),
            None
        );
    }

    /// 测试替身：CLI 优先；CLI 空 ⇒ 回退安装目录 package.json；都空 ⇒ None。
    struct StubProbe {
        cli: Option<String>,
        files: Vec<(String, Option<String>)>,
    }

    impl VersionProbe for StubProbe {
        fn cli_version(&self) -> Option<String> {
            self.cli.clone()
        }
        fn package_json_version(&self, dir: &std::path::Path) -> Option<String> {
            let key = dir.to_string_lossy().into_owned();
            self.files
                .iter()
                .find(|(path, _)| path == &key)
                .and_then(|(_, v)| v.clone())
        }
    }

    #[test]
    fn probe_prefers_cli_over_files() {
        let cli_first = StubProbe {
            cli: Some("0.4.3".to_string()),
            files: vec![("any-dir".to_string(), Some("1.2.3".to_string()))],
        };
        assert_eq!(
            probe_with(&cli_first, QoderRegion::Global),
            Some("0.4.3".to_string())
        );
    }

    #[test]
    fn no_source_returns_none() {
        let stub = StubProbe {
            cli: None,
            files: vec![],
        };
        assert_eq!(probe_with(&stub, QoderRegion::Cn), None);
    }

    #[test]
    fn launcher_dir_names_match_region() {
        assert!(launcher_dir_names(QoderRegion::Cn).contains(&"Qoder CN"));
        assert_eq!(launcher_dir_names(QoderRegion::Global), &["Qoder"]);
    }
}
