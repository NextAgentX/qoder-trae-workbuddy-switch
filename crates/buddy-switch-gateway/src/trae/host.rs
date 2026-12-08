//! Trae 网关**出站 agent host** 的区域选择（issue #154 C01）。
//!
//! ## 为什么集中在这一个文件
//!
//! 审计（`docs/history/trae-plugin-audit-2026-12-07.md` §C01）记录第三方插件按登录回调的
//! `AIRegion` 在 Global 内选 US/SG 主机（`coreva-normal.trae.ai` / `coresg-normal.trae.ai`）。
//! 本仓**从未登记**这两台主机，也未对真实上游跑通过，因此：
//!
//! 1. 选路表只存在于本文件，调用点（`routes.rs` / `pool.rs` 等）**不写任何区域分支**；
//! 2. 国际 host **只取仓库已登记的值** —— core `variant` 端点表里的
//!    `GLOBAL_ENDPOINTS.agent_host`（`https://core-normal.trae.ai`，国际版客户端自述值）；
//!    若该登记缺失（`None`），US/SG 也**回落 CN**，绝不凭空拼出 `coreva-*` / `coresg-*`；
//! 3. **未知 / 缺失 / 显式 CN 一律保持现状**（[`super::TRAE_AGENT_HOST`]），
//!    与「未真机验证前不启用」一致。
//!
//! ## kill switch（默认关）
//!
//! ```text
//! BUDDY_SWITCH_TRAE_AIR_REGION_HOST=1   # 1 / on / true / yes
//! ```
//!
//! 默认关闭时 [`select_agent_host`] 恒返回 CN 常量，生产行为与改造前逐字一致；
//! 真机验证 US/SG 国际 host 后再经环境变量打开。开关只控制「是否允许按 `AIRegion` 选路」，
//! 不改变 CN 兜底与「国际 host 未登记则回落 CN」。

use buddy_switch_core::modules::trae::variant::{variant_spec, AirRegion, TraeVariant};

use super::TRAE_AGENT_HOST;

/// 打开 AIRegion 出站选路的环境变量（默认关，理由见模块头）。
pub const ENV_AIR_REGION_HOST: &str = "BUDDY_SWITCH_TRAE_AIR_REGION_HOST";

/// 仓库已登记的国际 agent host（唯一来源：core `variant` 端点表）。
///
/// 三条 CN 区域变体（`TraeWork` / `Trae` / `TraeMerged`）的 `global_endpoints` 都指向同一个
/// `GLOBAL_ENDPOINTS`，取哪一条都一样；这里取当前默认变体 [`TraeVariant::TraeMerged`]。
/// 返回 `None` 表示登记缺失 —— 调用方必须回落 CN，不得自行补主机名。
fn registered_international_agent_host() -> Option<&'static str> {
    variant_spec(TraeVariant::TraeMerged)
        .global_endpoints
        .map(|endpoints| endpoints.agent_host)
}

/// 解析 kill switch 原始值（`1` / `on` / `true` / `yes`，大小写与空白容错）。
///
/// `None`（未设置）/ 空串 / 任何其它值都按**关**处理 —— 默认关是本模块最重要的契约。
fn parse_switch(raw: Option<&str>) -> bool {
    matches!(
        raw.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("1" | "on" | "true" | "yes")
    )
}

/// kill switch 是否打开（读 [`ENV_AIR_REGION_HOST`]，默认关）。
pub fn air_region_host_enabled() -> bool {
    parse_switch(std::env::var(ENV_AIR_REGION_HOST).ok().as_deref())
}

/// 纯选路：给定已解析区域与**已登记**国际 host，返回出站 host。
///
/// - `Some(Us)` / `Some(Sg)`：国际 host 已登记 ⇒ 用它；未登记（`None`）⇒ 回落 CN；
/// - `Some(Cn)` / `None`（未知、缺失、空串）⇒ 恒为 CN 现状。
///
/// 不读环境变量、不查全局表，便于单测直接覆盖三条区域与回落分支。
pub fn host_for_region(
    region: Option<AirRegion>,
    international_host: Option<&'static str>,
) -> &'static str {
    match region {
        Some(AirRegion::Us) | Some(AirRegion::Sg) => international_host.unwrap_or(TRAE_AGENT_HOST),
        // 显式 CN、未知（parse 返回 None）、缺失：全部保持 CN 现状。
        Some(AirRegion::Cn) | None => TRAE_AGENT_HOST,
    }
}

/// 带 kill switch 的纯入口：`enabled = false` 时**任何区域都返回 CN**（开关关闭即现状）。
pub fn select_agent_host_with(air_region: Option<&str>, enabled: bool) -> &'static str {
    if !enabled {
        return TRAE_AGENT_HOST;
    }
    let region = air_region.and_then(AirRegion::parse);
    host_for_region(region, registered_international_agent_host())
}

/// 生产入口：读 kill switch 与回调原始 `AIRegion`，选出站 agent host。
///
/// 调用点只传回调里的原始字符串（`CallbackInfo.air_region.as_deref()`），
/// **不在调用点写区域分支**；所有查表与兜底都收敛在本模块。
pub fn select_agent_host(air_region: Option<&str>) -> &'static str {
    select_agent_host_with(air_region, air_region_host_enabled())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 已登记国际 host 的测试替身（与 core 表逐字同值，仅用于纯函数断言）。
    const REGISTERED_GLOBAL: &str = "https://core-normal.trae.ai";

    /// ★ 明确 US/SG（含大小写 / 别名）⇒ 选仓库已登记的国际 host。
    #[test]
    fn us_and_sg_select_registered_international_host() {
        for raw in [
            "US",
            "us",
            "Us",
            "USA",
            "us-east-1",
            "SG",
            "sg",
            "Singapore",
            "sgp",
        ] {
            let host = select_agent_host_with(Some(raw), true);
            assert_eq!(
                host, REGISTERED_GLOBAL,
                "明确 US/SG（{raw:?}）应选已登记国际 host"
            );
        }
    }

    /// ★ 未知 / 缺失 / 空串 ⇒ 保持 CN 现状（不猜区域、不切 host）。
    #[test]
    fn unknown_or_missing_keeps_cn() {
        for raw in [
            None,
            Some(""),
            Some("  "),
            Some("XX"),
            Some("eu-west-1"),
            // 审计里插件自用、但本仓未登记的主机名：不能被当成已登记值。
            Some("coreva-normal"),
        ] {
            let host = select_agent_host_with(raw, true);
            assert_eq!(
                host, TRAE_AGENT_HOST,
                "未知/缺失（{raw:?}）必须保持 CN 现状"
            );
        }
    }

    /// 显式 CN ⇒ 同样保持 CN（与缺失同向，避免无谓切换）。
    #[test]
    fn explicit_cn_keeps_cn() {
        for raw in ["CN", "cn", "China"] {
            assert_eq!(select_agent_host_with(Some(raw), true), TRAE_AGENT_HOST);
        }
    }

    /// ★ kill switch 默认关：即使明确 US/SG，也不得切国际 host（未真机验证前不启用）。
    #[test]
    fn kill_switch_off_always_keeps_cn() {
        for raw in [Some("US"), Some("SG"), Some("us-east-1"), None] {
            assert_eq!(
                select_agent_host_with(raw, false),
                TRAE_AGENT_HOST,
                "kill switch 关闭时必须恒为 CN：{raw:?}"
            );
        }
    }

    /// 国际 host **未登记**（`None`）时，US/SG 也回落 CN，绝不凭空造主机名。
    #[test]
    fn unregistered_international_host_falls_back_to_cn() {
        assert_eq!(host_for_region(Some(AirRegion::Us), None), TRAE_AGENT_HOST);
        assert_eq!(host_for_region(Some(AirRegion::Sg), None), TRAE_AGENT_HOST);
        // 已登记时 US/SG 才走国际值。
        assert_eq!(
            host_for_region(Some(AirRegion::Us), Some(REGISTERED_GLOBAL)),
            REGISTERED_GLOBAL
        );
        assert_eq!(
            host_for_region(Some(AirRegion::Sg), Some(REGISTERED_GLOBAL)),
            REGISTERED_GLOBAL
        );
        // CN / 未知不看国际登记。
        assert_eq!(
            host_for_region(Some(AirRegion::Cn), Some(REGISTERED_GLOBAL)),
            TRAE_AGENT_HOST
        );
        assert_eq!(
            host_for_region(None, Some(REGISTERED_GLOBAL)),
            TRAE_AGENT_HOST
        );
    }

    /// 生产查表必须真的读到 core 已登记的国际 agent host（不是本文件另写的字面量）。
    #[test]
    fn registered_value_comes_from_core_variant_table() {
        assert_eq!(
            registered_international_agent_host(),
            Some("https://core-normal.trae.ai")
        );
        // 且它与 CN agent host 不同（否则「切国际」无意义）。
        assert_ne!(TRAE_AGENT_HOST, "https://core-normal.trae.ai");
    }

    /// kill switch 解析：未设置 / 假值一律关，`1/on/true/yes`（含空白大小写）为开。
    #[test]
    fn switch_parser_defaults_off() {
        assert!(!parse_switch(None));
        assert!(!parse_switch(Some("")));
        assert!(!parse_switch(Some("0")));
        assert!(!parse_switch(Some("false")));
        assert!(!parse_switch(Some("no")));
        for on in ["1", "on", "true", "yes", " TRUE ", "Yes"] {
            assert!(parse_switch(Some(on)), "应识别为开：{on:?}");
        }
    }

    /// 环境变量未设置时，生产入口默认关（与 `effort.rs` 同款：仅在确实未设置时断言，
    /// 避免并行测试或开发者环境里已设置该变量造成误报）。
    #[test]
    fn env_switch_is_off_when_unset() {
        if std::env::var(ENV_AIR_REGION_HOST).is_err() {
            assert!(!air_region_host_enabled());
            // 默认关：即使回调明确给 US/SG，生产入口也必须恒返回 CN 现状。
            assert_eq!(select_agent_host(Some("US")), TRAE_AGENT_HOST);
            assert_eq!(select_agent_host(Some("SG")), TRAE_AGENT_HOST);
            assert_eq!(select_agent_host(None), TRAE_AGENT_HOST);
        }
    }
}
