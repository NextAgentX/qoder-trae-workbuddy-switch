//! Trae **客户端版本常量**（issue #154 C03）。
//!
//! ## 为什么集中到一处
//!
//! 改造前这些版本号散在四个文件里、各写各的字面量：
//!
//! | 位置 | 用途 | 改造前取值 |
//! |:--|:--|:--|
//! | 网关 `trae/mod.rs` | chat / catalog 的 `x-ide-version`、`app-version`、请求体 | `0.1.50` / `20260811` |
//! | `trae/model_list_upstream.rs` | 清单拉取的同类头 | `3.4.4` / `20260924` |
//! | `trae/mod.rs`（`TRAE_APP_VERSION`） | 签到 / 额度 | `0.1.45` |
//!
//! 三处口径**本来就不一致**（网关 `0.1.50` vs 清单 `3.4.4`）：没有证据表明哪一种
//! 更「正确」，但把不一致摊在多处写死，后续真机对照就无从下手。
//!
//! ## 本模块的边界（重要）
//!
//! **只做收敛 + 可覆盖，不改默认值、不追插件版本**：
//!
//! - 每个默认值**逐字沿用**改造前各自的实际取值（见 [`DEFAULT_*`]）——
//!   统一到「插件最新版本」需要真机验证，不在本轮范围；
//! - 需要试探别的版本时**走环境变量**，不改代码、不重编译：
//!   `BUDDY_SWITCH_TRAE_IDE_VERSION`、`BUDDY_SWITCH_TRAE_IDE_VERSION_CODE`、
//!   `BUDDY_SWITCH_TRAE_LIST_IDE_VERSION`、`BUDDY_SWITCH_TRAE_LIST_IDE_VERSION_CODE`、
//!   `BUDDY_SWITCH_TRAE_APP_VERSION`；
//! - 空值 / 纯空白一律回落默认值 —— 环境变量写错不该把请求头发成空串。
//!
//! 用法：真正发请求的调用点用 [`ide_version`] / [`list_ide_version`] /
//! [`app_version`] 等**函数**（带覆盖），`DEFAULT_*` 常量只给「展示/断言默认值」用。

use std::sync::OnceLock;

/// 网关 chat / catalog 的 IDE 版本（`x-ide-version`、`app-version`、请求体 `ide_version`）。
pub const DEFAULT_IDE_VERSION: &str = "0.1.50";
/// 与 [`DEFAULT_IDE_VERSION`] 配套的版本号（`x-app-version-code`、`x-ide-version-code`）。
pub const DEFAULT_IDE_VERSION_CODE: &str = "20260811";
/// 清单拉取（`model_list_upstream`）用的默认 IDE 版本。
pub const DEFAULT_LIST_IDE_VERSION: &str = "3.4.4";
/// 清单拉取用的默认版本号。
pub const DEFAULT_LIST_IDE_VERSION_CODE: &str = "20260924";
/// 签到 / 额度接口的 `app-version`。
pub const DEFAULT_APP_VERSION: &str = "0.1.45";
/// agent v3（`create_agent_task`）出站 IDE 版本回落常量（issue #347 第三轮）。
pub const DEFAULT_V3_IDE_VERSION: &str = "3.4.38";
/// agent v3 出站配套版本码回落常量。
pub const DEFAULT_V3_IDE_VERSION_CODE: &str = "20261124";

/// 环境变量名：网关 chat / catalog 的 IDE 版本。
pub const ENV_IDE_VERSION: &str = "BUDDY_SWITCH_TRAE_IDE_VERSION";
/// 环境变量名：网关 chat / catalog 的 IDE 版本号。
pub const ENV_IDE_VERSION_CODE: &str = "BUDDY_SWITCH_TRAE_IDE_VERSION_CODE";
/// 环境变量名：清单拉取的 IDE 版本。
pub const ENV_LIST_IDE_VERSION: &str = "BUDDY_SWITCH_TRAE_LIST_IDE_VERSION";
/// 环境变量名：清单拉取的 IDE 版本号。
pub const ENV_LIST_IDE_VERSION_CODE: &str = "BUDDY_SWITCH_TRAE_LIST_IDE_VERSION_CODE";
/// 环境变量名：签到 / 额度的 `app-version`。
pub const ENV_APP_VERSION: &str = "BUDDY_SWITCH_TRAE_APP_VERSION";
/// 环境变量名：agent v3 出站 IDE 版本。
pub const ENV_V3_IDE_VERSION: &str = "BUDDY_SWITCH_TRAE_V3_IDE_VERSION";
/// 环境变量名：agent v3 出站 IDE 版本号。
pub const ENV_V3_IDE_VERSION_CODE: &str = "BUDDY_SWITCH_TRAE_V3_IDE_VERSION_CODE";

/// Parse `"3.4.4"` / `"v3.5.0-beta.1"` into `(major, minor, patch)`.
pub(crate) fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim();
    let trimmed = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let core = trimmed.split(['-', '+']).next()?.trim();
    let mut parts = core.split('.');
    let maj = parts.next()?.parse::<u64>().ok()?;
    let min = parts.next()?.parse::<u64>().ok()?;
    let pat = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((maj, min, pat))
}

/// Parse an 8-digit `YYYYMMDD` code (plausible date range `20200101..=20991231`).
pub(crate) fn parse_yyyymmdd(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if trimmed.len() != 8 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year: u32 = trimmed[0..4].parse().ok()?;
    let month: u32 = trimmed[4..6].parse().ok()?;
    let day: u32 = trimmed[6..8].parse().ok()?;
    if !(2020..=2099).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    trimmed.parse::<u32>().ok()
}

/// Resolve `x-ide-version` with precedence: `ENV > detected local (>= default) > default`.
///
/// Anti-downgrade guard: a locally detected version on a different numbering stream
/// (e.g. `0.1.69` launcher version or `1.107.1` Electron base) or older than `default`
/// never replaces the fallback constant.
fn resolve_ide_version(env: Option<&str>, detected: Option<&str>, default: &str) -> String {
    if let Some(value) = env.map(str::trim).filter(|s| !s.is_empty()) {
        return value.to_string();
    }
    let default_tuple = parse_semver_tuple(default).expect("valid default semver");
    if let Some(candidate) = detected.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(tuple) = parse_semver_tuple(candidate) {
            if tuple >= default_tuple {
                return candidate
                    .strip_prefix('v')
                    .or_else(|| candidate.strip_prefix('V'))
                    .unwrap_or(candidate)
                    .to_string();
            }
        }
    }
    default.to_string()
}

/// Resolve `x-ide-version-code` with precedence: `ENV > detected local (>= default) > default`.
fn resolve_ide_version_code(env: Option<&str>, detected: Option<&str>, default: &str) -> String {
    if let Some(value) = env.map(str::trim).filter(|s| !s.is_empty()) {
        return value.to_string();
    }
    let default_code = parse_yyyymmdd(default).expect("valid default code");
    if let Some(candidate) = detected.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(code) = parse_yyyymmdd(candidate) {
            if code >= default_code {
                return candidate.to_string();
            }
        }
    }
    default.to_string()
}

fn detected_local() -> &'static (Option<String>, Option<String>) {
    static DETECTED: OnceLock<(Option<String>, Option<String>)> = OnceLock::new();
    DETECTED.get_or_init(super::platform::detected_cn_client_versions)
}

/// 读环境变量覆盖，空值 / 纯空白回落默认值。
fn env_or(name: &str, fallback: &'static str) -> String {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => value.trim().to_string(),
        _ => fallback.to_string(),
    }
}

/// 网关 chat / catalog 的出站 IDE 版本（可被 [`ENV_IDE_VERSION`] 覆盖）。
pub fn ide_version() -> String {
    env_or(ENV_IDE_VERSION, DEFAULT_IDE_VERSION)
}

/// 网关 chat / catalog 的出站 IDE 版本号（可被 [`ENV_IDE_VERSION_CODE`] 覆盖）。
pub fn ide_version_code() -> String {
    env_or(ENV_IDE_VERSION_CODE, DEFAULT_IDE_VERSION_CODE)
}

/// 清单拉取解析器（仅测试使用，故 `cfg(test)` 不进 lib 产物、不产生 dead_code 告警）。
#[cfg(test)]
pub(crate) fn resolve_list_ide_version(env: Option<&str>, detected: Option<&str>) -> String {
    resolve_ide_version(env, detected, DEFAULT_LIST_IDE_VERSION)
}

/// 清单拉取版本码解析器（仅测试使用）。
#[cfg(test)]
pub(crate) fn resolve_list_ide_version_code(env: Option<&str>, detected: Option<&str>) -> String {
    resolve_ide_version_code(env, detected, DEFAULT_LIST_IDE_VERSION_CODE)
}

/// 清单拉取的出站 IDE 版本（优先级：环境变量 > 本机客户端探测 >= 默认值 > 默认值）。
pub fn list_ide_version() -> String {
    let env = std::env::var(ENV_LIST_IDE_VERSION).ok();
    let (detected_ver, _) = detected_local();
    resolve_ide_version(
        env.as_deref(),
        detected_ver.as_deref(),
        DEFAULT_LIST_IDE_VERSION,
    )
}

/// 清单拉取的出站 IDE 版本号（优先级：环境变量 > 本机客户端探测 >= 默认值 > 默认值）。
pub fn list_ide_version_code() -> String {
    let env = std::env::var(ENV_LIST_IDE_VERSION_CODE).ok();
    let (_, detected_code) = detected_local();
    resolve_ide_version_code(
        env.as_deref(),
        detected_code.as_deref(),
        DEFAULT_LIST_IDE_VERSION_CODE,
    )
}

/// agent v3（`create_agent_task`）出站 IDE 版本（优先级：环境变量 > 本机客户端探测
/// >= 回落常量 > 回落常量；issue #347 第三轮）。
///
/// 此前 v3 通道把 `3.4.38` / `20261124` 写死，比用户本机真实客户端旧；上游若按版本
/// 灰度会把旧版本判成过期客户端。这里与清单拉取同口径：优先读本机已安装客户端的
/// manifest / product.json 版本，探测不到或版本更旧才回落常量。
pub fn v3_ide_version() -> String {
    let env = std::env::var(ENV_V3_IDE_VERSION).ok();
    let (detected_ver, _) = detected_local();
    resolve_ide_version(
        env.as_deref(),
        detected_ver.as_deref(),
        DEFAULT_V3_IDE_VERSION,
    )
}

/// agent v3 出站配套版本码（优先级与 [`v3_ide_version`] 同口径）。
pub fn v3_ide_version_code() -> String {
    let env = std::env::var(ENV_V3_IDE_VERSION_CODE).ok();
    let (_, detected_code) = detected_local();
    resolve_ide_version_code(
        env.as_deref(),
        detected_code.as_deref(),
        DEFAULT_V3_IDE_VERSION_CODE,
    )
}

/// 签到 / 额度的 `app-version`（可被 [`ENV_APP_VERSION`] 覆盖）。
pub fn app_version() -> String {
    env_or(ENV_APP_VERSION, DEFAULT_APP_VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_pre_refactor_literals() {
        assert_eq!(DEFAULT_IDE_VERSION, "0.1.50");
        assert_eq!(DEFAULT_IDE_VERSION_CODE, "20260811");
        assert_eq!(DEFAULT_LIST_IDE_VERSION, "3.4.4");
        assert_eq!(DEFAULT_LIST_IDE_VERSION_CODE, "20260924");
        assert_eq!(DEFAULT_APP_VERSION, "0.1.45");
    }

    #[test]
    fn getters_fall_back_to_defaults_without_env() {
        assert_eq!(ide_version(), DEFAULT_IDE_VERSION);
        assert_eq!(ide_version_code(), DEFAULT_IDE_VERSION_CODE);
        assert_eq!(
            resolve_list_ide_version(None, None),
            DEFAULT_LIST_IDE_VERSION
        );
        assert_eq!(
            resolve_list_ide_version_code(None, None),
            DEFAULT_LIST_IDE_VERSION_CODE
        );
        // On machines with a newer local client installed, list_ide_version* must never downgrade.
        let active_ver = list_ide_version();
        assert!(
            parse_semver_tuple(&active_ver).unwrap()
                >= parse_semver_tuple(DEFAULT_LIST_IDE_VERSION).unwrap()
        );
        let active_code = list_ide_version_code();
        assert!(
            parse_yyyymmdd(&active_code).unwrap()
                >= parse_yyyymmdd(DEFAULT_LIST_IDE_VERSION_CODE).unwrap()
        );
        assert_eq!(app_version(), DEFAULT_APP_VERSION);
    }

    #[test]
    fn blank_env_value_falls_back_instead_of_sending() {
        let name = "BUDDY_SWITCH_TRAE_TEST_BLANK";
        std::env::set_var(name, "   ");
        assert_eq!(env_or(name, "fallback"), "fallback");
        std::env::set_var(name, "");
        assert_eq!(env_or(name, "fallback"), "fallback");
        std::env::set_var(name, " custom ");
        assert_eq!(env_or(name, "fallback"), "custom", "去首尾空白后采用");
        std::env::remove_var(name);
    }

    #[test]
    fn resolver_enforces_priority_and_anti_downgrade_guard() {
        // ENV beats detected and default (even custom strings for experimentation).
        assert_eq!(
            resolve_list_ide_version(Some(" 3.9.0 "), Some("3.6.0")),
            "3.9.0"
        );
        assert_eq!(
            resolve_list_ide_version_code(Some("20270101"), Some("20261201")),
            "20270101"
        );
        // Valid newer detected client upgrades the default cleanly.
        assert_eq!(resolve_list_ide_version(None, Some("v3.6.2")), "3.6.2");
        assert_eq!(
            resolve_list_ide_version_code(Some("   "), Some("20261201")),
            "20261201"
        );
        // Anti-downgrade: older stream / Electron version / malformed strings never downgrade.
        for low in ["0.1.69", "1.107.1", "3.4.3", "not-a-semver", "2.3.87413.1"] {
            assert_eq!(
                resolve_list_ide_version(None, Some(low)),
                DEFAULT_LIST_IDE_VERSION,
                "{low} must not downgrade {DEFAULT_LIST_IDE_VERSION}"
            );
        }
        for bad_code in ["20260811", "20260923", "2026-12-01", "12345", "99999999"] {
            assert_eq!(
                resolve_list_ide_version_code(None, Some(bad_code)),
                DEFAULT_LIST_IDE_VERSION_CODE,
                "{bad_code} must not downgrade {DEFAULT_LIST_IDE_VERSION_CODE}"
            );
        }
    }

    #[test]
    fn v3_resolver_falls_back_to_constants_and_anti_downgrades() {
        assert_eq!(
            resolve_ide_version(None, None, DEFAULT_V3_IDE_VERSION),
            DEFAULT_V3_IDE_VERSION
        );
        assert_eq!(
            resolve_ide_version_code(None, None, DEFAULT_V3_IDE_VERSION_CODE),
            DEFAULT_V3_IDE_VERSION_CODE
        );
        // 本机探测到更新的真实客户端时采用探测值；更旧 / 其他编号流则回落常量。
        assert_eq!(
            resolve_ide_version(None, Some("3.4.42"), DEFAULT_V3_IDE_VERSION),
            "3.4.42"
        );
        for low in ["3.4.37", "0.1.69", "1.107.1", "not-a-semver"] {
            assert_eq!(
                resolve_ide_version(None, Some(low), DEFAULT_V3_IDE_VERSION),
                DEFAULT_V3_IDE_VERSION,
                "{low} must not downgrade {DEFAULT_V3_IDE_VERSION}"
            );
        }
        assert_eq!(
            resolve_ide_version_code(None, Some("20261224"), DEFAULT_V3_IDE_VERSION_CODE),
            "20261224"
        );
        for bad in ["20261123", "2026-12-01", "12345"] {
            assert_eq!(
                resolve_ide_version_code(None, Some(bad), DEFAULT_V3_IDE_VERSION_CODE),
                DEFAULT_V3_IDE_VERSION_CODE,
                "{bad} must not downgrade {DEFAULT_V3_IDE_VERSION_CODE}"
            );
        }
    }
}
