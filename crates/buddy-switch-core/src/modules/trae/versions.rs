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

/// 网关 chat / catalog 的 IDE 版本（`x-ide-version`、`app-version`、请求体 `ide_version`）。
pub const DEFAULT_IDE_VERSION: &str = "0.1.50";
/// 与 [`DEFAULT_IDE_VERSION`] 配套的版本号（`x-app-version-code`、`x-ide-version-code`）。
pub const DEFAULT_IDE_VERSION_CODE: &str = "20260811";
/// 清单拉取（`model_list_upstream`）用的 IDE 版本 —— **与网关不同口径，保持现状**。
pub const DEFAULT_LIST_IDE_VERSION: &str = "3.4.4";
/// 清单拉取用的版本号。
pub const DEFAULT_LIST_IDE_VERSION_CODE: &str = "20260924";
/// 签到 / 额度接口的 `app-version`。
pub const DEFAULT_APP_VERSION: &str = "0.1.45";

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

/// 清单拉取的出站 IDE 版本（可被 [`ENV_LIST_IDE_VERSION`] 覆盖）。
pub fn list_ide_version() -> String {
    env_or(ENV_LIST_IDE_VERSION, DEFAULT_LIST_IDE_VERSION)
}

/// 清单拉取的出站 IDE 版本号（可被 [`ENV_LIST_IDE_VERSION_CODE`] 覆盖）。
pub fn list_ide_version_code() -> String {
    env_or(ENV_LIST_IDE_VERSION_CODE, DEFAULT_LIST_IDE_VERSION_CODE)
}

/// 签到 / 额度的 `app-version`（可被 [`ENV_APP_VERSION`] 覆盖）。
pub fn app_version() -> String {
    env_or(ENV_APP_VERSION, DEFAULT_APP_VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 默认值必须**逐字**等于改造前各处写死的字面量 —— 本轮只收敛、不改行为。
    #[test]
    fn defaults_match_the_pre_refactor_literals() {
        assert_eq!(DEFAULT_IDE_VERSION, "0.1.50");
        assert_eq!(DEFAULT_IDE_VERSION_CODE, "20260811");
        assert_eq!(DEFAULT_LIST_IDE_VERSION, "3.4.4");
        assert_eq!(DEFAULT_LIST_IDE_VERSION_CODE, "20260924");
        assert_eq!(DEFAULT_APP_VERSION, "0.1.45");
    }

    /// 没有环境变量时，取值函数返回默认值（测试进程内未设置这些变量）。
    #[test]
    fn getters_fall_back_to_defaults_without_env() {
        assert_eq!(ide_version(), DEFAULT_IDE_VERSION);
        assert_eq!(ide_version_code(), DEFAULT_IDE_VERSION_CODE);
        assert_eq!(list_ide_version(), DEFAULT_LIST_IDE_VERSION);
        assert_eq!(list_ide_version_code(), DEFAULT_LIST_IDE_VERSION_CODE);
        assert_eq!(app_version(), DEFAULT_APP_VERSION);
    }

    /// ★ 空值 / 空白不得把请求头发成空串（环境变量写错是最容易发生的事故）。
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
}
