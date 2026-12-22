//! A2 §13.5 独立端口（dedicated port）的**纯规划 / 冲突分类助手**。
//!
//! ## 边界（诚实声明）
//! 本模块**不启动监听、不构造 axum router、不做 relay/配额**。规格 §13.5 的运行时
//! `DedicatedPortManager`（起停、bind 失败隔离、裸模型名 router、统一 Key 鉴权、
//! 共用同一 relay/配额）跨 `buddy-switch-gateway` 与宿主（src-tauri / server）生命周期，
//! 由 B2 在宿主层接线；core 侧字段 + 校验见 `buddy_switch_core::modules::providers`。
//! 这里只放两边都能复用、且无副作用的端口知识与选号算法。

/// 本机已知网关 / 代理监听端口（与 `unified/config.rs` 模块头、`state.rs` 平台端口一致）。
///
/// - 57890 界面本体网关；57891 WorkBuddy 网关；57892 统一网关（默认）；
/// - 57893 hook 接收；57894 Trae 网关；57895 Qoder 网关；8899 Trae 登录代理。
pub const KNOWN_GATEWAY_PORTS: &[u16] = &[57890, 57891, 57892, 57893, 57894, 57895, 8899];

/// 独立端口首选扫描区间（规格 §13.5：5791–5899）。
pub const PREFERRED_RANGE: std::ops::RangeInclusive<u16> = 5791..=5899;

/// 兜底扫描区间（规格允许的 1024–65535）。
pub const FALLBACK_RANGE: std::ops::RangeInclusive<u16> = 1024..=65535;

/// 端口是否属于已知网关 / 代理保留端口。
pub fn is_reserved_port(port: u16) -> bool {
    KNOWN_GATEWAY_PORTS.contains(&port)
}

/// 已知端口对应的服务名（用于 B2 报错文案）；非保留端口返回 `None`。
pub fn known_service_name(port: u16) -> Option<&'static str> {
    match port {
        57890 => Some("界面本体网关"),
        57891 => Some("WorkBuddy 网关"),
        57892 => Some("统一网关"),
        57893 => Some("hook 接收端口"),
        57894 => Some("Trae 网关"),
        57895 => Some("Qoder 网关"),
        8899 => Some("Trae 登录代理"),
        _ => None,
    }
}

/// 从 `preferred`（`None`/0 表示从首选区间起点）起，在首选区间找第一个既未被
/// `occupied` 占用、也非已知保留的端口；首选区间耗尽后再扫兜底区间。
/// 全部不可用返回 `None`（调用方应提示用户手动指定，而不是静默占用）。
pub fn first_free_port(preferred: Option<u16>, occupied: &[u16]) -> Option<u16> {
    let preferred_start = preferred.filter(|p| *p != 0).unwrap_or(*PREFERRED_RANGE.start());
    let scan = |start: u16, end: u16| -> Option<u16> {
        let mut port = start;
        while port <= end {
            if !occupied.contains(&port) && !is_reserved_port(port) {
                return Some(port);
            }
            port = port.saturating_add(1);
        }
        None
    };
    // 首选区间内从 preferred 起扫到末尾；若 preferred 落在区间外，先扫整个首选区间。
    if PREFERRED_RANGE.contains(&preferred_start) {
        if let Some(found) = scan(preferred_start, *PREFERRED_RANGE.end()) {
            return Some(found);
        }
        scan(*PREFERRED_RANGE.start(), *PREFERRED_RANGE.end())
    } else {
        scan(*PREFERRED_RANGE.start(), *PREFERRED_RANGE.end())
    }
    .or_else(|| scan(*FALLBACK_RANGE.start(), *FALLBACK_RANGE.end()))
}

/// 冲突分类：端口被已知服务占用 → `Some("reserved")`；在 `occupied` 中 → `Some("occupied")`；
/// 否则 `None`。B2 可据此生成稳定错误码 / 文案。
pub fn conflict_kind(port: u16, occupied: &[u16]) -> Option<&'static str> {
    if is_reserved_port(port) {
        Some("reserved")
    } else if occupied.contains(&port) {
        Some("occupied")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_ports_are_classified() {
        assert_eq!(known_service_name(57892), Some("统一网关"));
        assert!(is_reserved_port(8899));
        assert!(!is_reserved_port(5801));
        assert_eq!(conflict_kind(57892, &[]), Some("reserved"));
        assert_eq!(conflict_kind(5801, &[5801]), Some("occupied"));
        assert_eq!(conflict_kind(5802, &[]), None);
    }

    #[test]
    fn first_free_port_skips_occupied_and_reserved() {
        // 从 5791 起，5791 被占 → 5792 空闲（5792 非保留）。
        assert_eq!(first_free_port(Some(5791), &[5791]), Some(5792));
        // 保留端口 57892 不在首选区间（5791+），不影响；5791 起正常。
        assert_eq!(first_free_port(None, &[]), Some(5791));
        // 起点本身被占且连续占用，跳到第一个空位。
        assert_eq!(first_free_port(Some(5791), &[5791, 5792, 5793]), Some(5794));
        // 首选区间全被占（含保留）→ 兜底区间 1024 起。
        let occupied: Vec<u16> = (5791..=5899).collect();
        assert_eq!(first_free_port(Some(5791), &occupied), Some(1024));
    }
}
