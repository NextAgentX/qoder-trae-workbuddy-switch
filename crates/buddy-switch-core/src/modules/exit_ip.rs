//! 出口 IP 诊断（按需观测）—— 移植自 cc-switch `services/ip_diagnostics.rs`。
//!
//! ## 它回答什么
//!
//! 用户点一次「开始检测」，本模块并发向两个公共回显地址询问「你看到的来源 IP 是什么」，
//! 再用 ipwho.is 按**观测到的那个 IP** 反查归属地 / ISP / ASN，给出一份结构化报告。
//! 仅此而已：两个样本一致只能说明这两条请求走了同一个出口，**不能证明流量隔离**。
//!
//! ## 红线
//!
//! - **默认 0 出站**：没有任何后台任务 / 定时器调用本模块，只有显式命令才会联网；
//! - **不跟随重定向**（`Policy::none`）：避免被 302 引到内网 / 元数据地址；
//! - **代理地址不落日志、不回显**：非法代理只返回 `"invalidProxy"`，绝不把带凭据的 URL 带进错误；
//! - 显式代理不可达时**不回落直连**（reqwest 显式 proxy 会关闭系统代理自动检测）；
//! - 响应体上限 64 KiB，超限即判 `invalidResponse`（防止被恶意大响应拖死）。

use std::net::IpAddr;
use std::time::{Duration, Instant};

use reqwest::Client;
use serde::{Deserialize, Serialize};

/// (来源标签, 回显地址) —— 并发采样。
type ExitSources<'a> = [(&'static str, &'a str); 2];

/// 两个独立的 IPv4 回显源（先到先查归属地，另一个做交叉验证）。
const EXIT_SOURCES: ExitSources<'static> = [
    ("icanhazip.com", "https://ipv4.icanhazip.com/"),
    ("ipify.org", "https://api.ipify.org/"),
];

/// 归属地查询基址（后面直接拼观测到的 IP 字面量）。
const LOCATION_URL: &str = "https://ipwho.is/";

/// 出口区域自检（移植 magpie `internal/egress`）：询问 Cloudflare 在 Claude 自己的 API 主机上
/// 提供的 trace 页（与 Claude 订阅请求同主机，规则代理会把它一起送到同一出口节点）。
///
/// 该页不带账号、不触达 Anthropic API；仍只在用户显式点击诊断时请求（默认 0 出站）。
const EGRESS_TRACE_URL: &str = "https://api.anthropic.com/cdn-cgi/trace";

/// 单个响应体最大字节数。
const MAX_RESPONSE_BYTES: usize = 64 * 1024;

/// 单次诊断的失败分类（前端据此展示原因，不暴露底层错误细节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiagnosticError {
    /// 连接失败 / 超时 / 响应体截断。
    Network,
    /// HTTP 非 2xx（含被重定向策略拦下的 3xx）。
    Http,
    /// 响应体不是预期形状（非 IP、字段类型不对、IP 与观测值不一致）。
    InvalidResponse,
    /// 上游可响应但明确表示不可用（如 ipwho.is `success:false`）。
    Unavailable,
}

/// 单个回显源的采样结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExitSample {
    pub source: String,
    pub ip: Option<IpAddr>,
    pub latency_ms: u64,
    pub error: Option<DiagnosticError>,
}

/// ASN / ISP / 组织信息（ipwho.is `connection` 段）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connection {
    pub asn: Option<u32>,
    pub isp: Option<String>,
    pub org: Option<String>,
}

/// 出口侧时区（ipwho.is `timezone` 段）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timezone {
    pub id: Option<String>,
    pub utc: Option<String>,
}

/// 观测 IP 的归属地信息（字段缺失保持 `None`，不臆造）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpLocation {
    pub ip: IpAddr,
    pub country: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
    pub connection: Option<Connection>,
    pub timezone: Option<Timezone>,
}

/// 一次出口 IP 诊断报告（序列化给前端 `ExitIpReport`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpReport {
    pub samples: Vec<ExitSample>,
    pub location: Option<IpLocation>,
    pub location_error: Option<DiagnosticError>,
    /// 出口区域自检结果（移植 magpie `internal/egress`）；老调用 / 单测构造缺字段按 `None`。
    #[serde(default)]
    pub egress: Option<EgressReport>,
}

/// 出口区域自检状态（对齐 magpie `egress` 的 `ok` / `unsupported` / `unknown`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EgressState {
    /// 位于受支持区域（Anthropic 列表，或用户允许的出口清单）。
    Ok,
    /// 能确定位于不受支持的区域。
    Unsupported,
    /// 未查到 / 查询失败：不告警、不拦截。
    Unknown,
}

/// 一次出口区域自检结果（不含请求正文 / 代理凭据）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EgressReport {
    pub state: EgressState,
    /// ISO 3166-1 两位地区码（Cloudflare `loc=`，大写；未知时 `None`）。
    pub loc: Option<String>,
    /// 该次查询观测到的来源 IP。
    pub ip: Option<IpAddr>,
    /// 判定来自用户给的允许出口清单（而不是 Anthropic 列表）。
    pub mine: bool,
    /// 查询失败原因（`state == Unknown` 时可能非空）。
    pub error: Option<DiagnosticError>,
    /// 失败细化原因（`network` 之外的语义原因，例如 `"no-region"`），不暴露底层错误细节。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Anthropic 受支持区域（2026-11-12 生效版本，同 magpie `egress/regions.go` 的 `Supported`）。
pub const SUPPORTED_REGIONS: &[(&str, &str)] = &[
    ("AL", "Albania"), ("DZ", "Algeria"), ("AD", "Andorra"), ("AO", "Angola"),
    ("AG", "Antigua and Barbuda"), ("AR", "Argentina"), ("AM", "Armenia"),
    ("AU", "Australia"), ("AT", "Austria"), ("AZ", "Azerbaijan"), ("BS", "Bahamas"),
    ("BH", "Bahrain"), ("BD", "Bangladesh"), ("BB", "Barbados"), ("BE", "Belgium"),
    ("BZ", "Belize"), ("BJ", "Benin"), ("BT", "Bhutan"), ("BO", "Bolivia"),
    ("BA", "Bosnia and Herzegovina"), ("BW", "Botswana"), ("BR", "Brazil"),
    ("BN", "Brunei"), ("BG", "Bulgaria"), ("BF", "Burkina Faso"), ("BI", "Burundi"),
    ("CV", "Cabo Verde"), ("KH", "Cambodia"), ("CM", "Cameroon"), ("CA", "Canada"),
    ("CF", "Central African Republic"), ("TD", "Chad"), ("CL", "Chile"),
    ("CO", "Colombia"), ("KM", "Comoros"), ("CG", "Congo (Brazzaville)"),
    ("CD", "Congo, Democratic Republic of (DRC)"), ("CR", "Costa Rica"),
    ("CI", "Côte d'Ivoire"), ("HR", "Croatia"), ("CY", "Cyprus"),
    ("CZ", "Czechia (Czech Republic)"), ("DK", "Denmark"), ("DJ", "Djibouti"),
    ("DM", "Dominica"), ("DO", "Dominican Republic"), ("EC", "Ecuador"),
    ("EG", "Egypt"), ("SV", "El Salvador"), ("GQ", "Equatorial Guinea"),
    ("ER", "Eritrea"), ("EE", "Estonia"), ("SZ", "Eswatini"), ("ET", "Ethiopia"),
    ("FJ", "Fiji"), ("FI", "Finland"), ("FR", "France"), ("GA", "Gabon"),
    ("GM", "Gambia"), ("GE", "Georgia"), ("DE", "Germany"), ("GH", "Ghana"),
    ("GR", "Greece"), ("GD", "Grenada"), ("GT", "Guatemala"), ("GN", "Guinea"),
    ("GW", "Guinea-Bissau"), ("GY", "Guyana"), ("HT", "Haiti"), ("HN", "Honduras"),
    ("HU", "Hungary"), ("IS", "Iceland"), ("IN", "India"), ("ID", "Indonesia"),
    ("IQ", "Iraq"), ("IE", "Ireland"), ("IL", "Israel"), ("IT", "Italy"),
    ("JM", "Jamaica"), ("JP", "Japan"), ("JO", "Jordan"), ("KZ", "Kazakhstan"),
    ("KE", "Kenya"), ("KI", "Kiribati"), ("KW", "Kuwait"), ("KG", "Kyrgyzstan"),
    ("LA", "Laos"), ("LV", "Latvia"), ("LB", "Lebanon"), ("LS", "Lesotho"),
    ("LR", "Liberia"), ("LY", "Libya"), ("LI", "Liechtenstein"), ("LT", "Lithuania"),
    ("LU", "Luxembourg"), ("MG", "Madagascar"), ("MW", "Malawi"), ("MY", "Malaysia"),
    ("MV", "Maldives"), ("ML", "Mali"), ("MT", "Malta"), ("MH", "Marshall Islands"),
    ("MR", "Mauritania"), ("MU", "Mauritius"), ("MX", "Mexico"),
    ("FM", "Micronesia"), ("MD", "Moldova"), ("MC", "Monaco"), ("MN", "Mongolia"),
    ("ME", "Montenegro"), ("MA", "Morocco"), ("MZ", "Mozambique"), ("NA", "Namibia"),
    ("NR", "Nauru"), ("NP", "Nepal"), ("NL", "Netherlands"), ("NZ", "New Zealand"),
    ("NI", "Nicaragua"), ("NE", "Niger"), ("NG", "Nigeria"),
    ("MK", "North Macedonia"), ("NO", "Norway"), ("OM", "Oman"), ("PK", "Pakistan"),
    ("PW", "Palau"), ("PS", "Palestine"), ("PA", "Panama"),
    ("PG", "Papua New Guinea"), ("PY", "Paraguay"), ("PE", "Peru"),
    ("PH", "Philippines"), ("PL", "Poland"), ("PT", "Portugal"), ("QA", "Qatar"),
    ("RO", "Romania"), ("RW", "Rwanda"), ("KN", "Saint Kitts and Nevis"),
    ("LC", "Saint Lucia"), ("VC", "Saint Vincent and the Grenadines"),
    ("WS", "Samoa"), ("SM", "San Marino"), ("ST", "São Tomé and Príncipe"),
    ("SA", "Saudi Arabia"), ("SN", "Senegal"), ("RS", "Serbia"),
    ("SC", "Seychelles"), ("SL", "Sierra Leone"), ("SG", "Singapore"),
    ("SK", "Slovakia"), ("SI", "Slovenia"), ("SO", "Somalia"),
    ("SB", "Solomon Islands"), ("ZA", "South Africa"), ("KR", "South Korea"),
    ("SS", "South Sudan"), ("ES", "Spain"), ("LK", "Sri Lanka"), ("SD", "Sudan"),
    ("SR", "Suriname"), ("SE", "Sweden"), ("CH", "Switzerland"), ("TW", "Taiwan"),
    ("TJ", "Tajikistan"), ("TZ", "Tanzania"), ("TH", "Thailand"),
    ("TL", "Timor-Leste"), ("TG", "Togo"), ("TO", "Tonga"),
    ("TT", "Trinidad and Tobago"), ("TN", "Tunisia"), ("TR", "Türkiye (Turkey)"),
    ("TM", "Turkmenistan"), ("TV", "Tuvalu"), ("UG", "Uganda"),
    ("UA", "Ukraine (except Crimea, Donetsk, Kherson, Luhansk, and Zaporizhzhia regions)"),
    ("AE", "United Arab Emirates"), ("GB", "United Kingdom"),
    ("US", "United States of America"), ("UY", "Uruguay"), ("UZ", "Uzbekistan"),
    ("VU", "Vanuatu"), ("VA", "Vatican City"), ("VN", "Vietnam"), ("ZM", "Zambia"),
    ("ZW", "Zimbabwe"),
];

/// 受支持国家的属地 / 附属地（香港、澳门属于中国，中国不在列表内）。
const TERRITORIES: &[(&str, &str)] = &[
    ("PR", "US"), ("GU", "US"), ("VI", "US"), ("AS", "US"), ("MP", "US"), ("UM", "US"),
    ("GI", "GB"), ("BM", "GB"), ("KY", "GB"), ("VG", "GB"), ("AI", "GB"), ("MS", "GB"),
    ("TC", "GB"), ("FK", "GB"), ("IO", "GB"), ("SH", "GB"), ("PN", "GB"), ("GS", "GB"),
    ("GG", "GB"), ("JE", "GB"), ("IM", "GB"),
    ("GF", "FR"), ("GP", "FR"), ("MQ", "FR"), ("RE", "FR"), ("YT", "FR"), ("PM", "FR"),
    ("BL", "FR"), ("MF", "FR"), ("PF", "FR"), ("NC", "FR"), ("WF", "FR"), ("TF", "FR"),
    ("AW", "NL"), ("CW", "NL"), ("SX", "NL"), ("BQ", "NL"),
    ("GL", "DK"), ("FO", "DK"), ("SJ", "NO"), ("BV", "NO"), ("AX", "FI"),
    ("CX", "AU"), ("CC", "AU"), ("NF", "AU"), ("HM", "AU"), ("TK", "NZ"), ("CK", "NZ"),
    ("NU", "NZ"),
];

/// 该两位地区码是否在 Anthropic 受支持区域列表（含属地）。
pub fn is_supported_region(loc: &str) -> bool {
    if SUPPORTED_REGIONS.iter().any(|(code, _)| *code == loc) {
        return true;
    }
    TERRITORIES
        .iter()
        .any(|(territory, parent)| *territory == loc
            && SUPPORTED_REGIONS.iter().any(|(code, _)| code == parent))
}

/// 执行一次出口 IP 诊断（含出口区域自检，不给允许出口清单）。
pub async fn diagnose(proxy_url: &str) -> Result<IpReport, String> {
    diagnose_with_ways(proxy_url, &[]).await
}

/// 执行一次出口 IP 诊断 + 出口区域自检。
///
/// - `allowed_ways`：用户允许的出口清单（两位地区码 / 单个 IP / CIDR）；非空时按它判定，
///   为空时按 Anthropic 受支持区域列表判定；
/// - 仍只在显式调用时联网，且不跟随重定向、响应体上限与主诊断一致。
pub async fn diagnose_with_ways(proxy_url: &str, allowed_ways: &[String]) -> Result<IpReport, String> {
    let client = diagnostic_client(proxy_url)?;
    let (mut report, egress) = tokio::join!(
        observe(&client, EXIT_SOURCES, LOCATION_URL),
        check_egress(&client, EGRESS_TRACE_URL, allowed_ways),
    );
    report.egress = Some(egress);
    Ok(report)
}

/// 构造诊断客户端：10s 总超时 / 5s 连接超时 / 不跟随重定向；显式代理 fail-closed。
fn diagnostic_client(proxy_url: &str) -> Result<Client, String> {
    let trimmed = proxy_url.trim();
    let mut builder = Client::builder()
        .timeout(Duration::from_secs(10))
        .connect_timeout(Duration::from_secs(5))
        .user_agent("buddy-switch-exit-ip/1.0")
        .redirect(reqwest::redirect::Policy::none());
    if !trimmed.is_empty() {
        let parsed = reqwest::Url::parse(trimmed).map_err(|_| "invalidProxy".to_string())?;
        match parsed.scheme() {
            "http" | "https" | "socks5" | "socks5h" => {}
            _ => return Err("invalidProxy".to_string()),
        }
        if parsed.host_str().is_none() {
            return Err("invalidProxy".to_string());
        }
        let proxy = reqwest::Proxy::all(parsed).map_err(|_| "invalidProxy".to_string())?;
        builder = builder.proxy(proxy);
    }
    builder.build().map_err(|_| "invalidProxy".to_string())
}

/// 读取完整响应体（流式累计，超过上限直接判非法响应）。
async fn read_response(client: &Client, url: &str) -> Result<Vec<u8>, DiagnosticError> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| DiagnosticError::Network)?;
    if !response.status().is_success() {
        return Err(DiagnosticError::Http);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| DiagnosticError::Network)?
    {
        if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(DiagnosticError::InvalidResponse);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// 采样单个回显源：解析出 IP 或给出失败分类，并记录耗时。
async fn sample(client: &Client, source: &'static str, url: &str) -> ExitSample {
    let start = Instant::now();
    let result = read_response(client, url)
        .await
        .and_then(|body| parse_ip(&body));
    ExitSample {
        source: source.to_string(),
        ip: result.as_ref().ok().copied(),
        latency_ms: start.elapsed().as_millis() as u64,
        error: result.err(),
    }
}

/// 解析纯文本回显地址：trim 后必须是一个完整 IP（不允许多余 token）。
fn parse_ip(body: &[u8]) -> Result<IpAddr, DiagnosticError> {
    std::str::from_utf8(body)
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .ok_or(DiagnosticError::InvalidResponse)
}

/// 解析 ipwho.is 响应，并校验其中的 `ip` 与本次观测到的 IP 完全一致。
fn parse_location(body: &[u8], expected_ip: IpAddr) -> Result<IpLocation, DiagnosticError> {
    #[derive(Deserialize)]
    struct Response {
        success: bool,
        #[serde(flatten)]
        data: serde_json::Value,
    }
    let response: Response =
        serde_json::from_slice(body).map_err(|_| DiagnosticError::InvalidResponse)?;
    if !response.success {
        return Err(DiagnosticError::Unavailable);
    }
    let location: IpLocation =
        serde_json::from_value(response.data).map_err(|_| DiagnosticError::InvalidResponse)?;
    if location.ip != expected_ip {
        return Err(DiagnosticError::InvalidResponse);
    }
    Ok(location)
}

/// 按观测到的 IP 查归属地（显式拼 IP，防止轮换代理把别的连接归属到本次样本）。
async fn locate(
    client: &Client,
    location_url: &str,
    ip: Option<IpAddr>,
) -> Option<Result<IpLocation, DiagnosticError>> {
    let ip = ip?;
    Some(
        read_response(client, &format!("{location_url}{ip}"))
            .await
            .and_then(|body| parse_location(&body, ip)),
    )
}

/// 并发采样两个回显源，并在主源到达后立刻查归属地；主源失败才回退次源。
async fn observe(client: &Client, sources: ExitSources<'_>, location_url: &str) -> IpReport {
    let [(primary_source, primary_url), (secondary_source, secondary_url)] = sources;
    let ((primary, lookup), secondary) = tokio::join!(
        async {
            let primary = sample(client, primary_source, primary_url).await;
            let lookup = locate(client, location_url, primary.ip).await;
            (primary, lookup)
        },
        sample(client, secondary_source, secondary_url),
    );
    let lookup = match lookup {
        Some(lookup) => Some(lookup),
        None => locate(client, location_url, secondary.ip).await,
    };
    let (location, location_error) = match lookup {
        Some(Ok(location)) => (Some(location), None),
        Some(Err(error)) => (None, Some(error)),
        None => (None, None),
    };
    IpReport {
        samples: vec![primary, secondary],
        location,
        location_error,
        egress: None,
    }
}

/// 出口区域自检：请求 Cloudflare trace 页并判定当前出口是否在受支持区域。
async fn check_egress(client: &Client, trace_url: &str, allowed_ways: &[String]) -> EgressReport {
    let body = match read_response(client, trace_url).await {
        Ok(body) => body,
        Err(error) => {
            return EgressReport {
                state: EgressState::Unknown,
                loc: None,
                ip: None,
                mine: false,
                error: Some(error),
                reason: None,
            }
        }
    };
    let (loc, ip) = parse_trace(&body);
    judge_egress(loc.as_deref().unwrap_or(""), ip, allowed_ways)
}

/// 解析 Cloudflare `cdn-cgi/trace` 的 `key=value` 行（只取 `loc` 与 `ip`）。
fn parse_trace(body: &[u8]) -> (Option<String>, Option<IpAddr>) {
    let text = String::from_utf8_lossy(body);
    let mut loc = None;
    let mut ip = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "loc" => {
                let value = value.trim().to_ascii_uppercase();
                if !value.is_empty() {
                    loc = Some(value);
                }
            }
            "ip" => {
                ip = value.trim().parse::<IpAddr>().ok();
            }
            _ => {}
        }
    }
    (loc, ip)
}

fn valid_loc(loc: &str) -> bool {
    let bytes = loc.as_bytes();
    bytes.len() == 2
        && bytes[0].is_ascii_uppercase()
        && bytes[1].is_ascii_uppercase()
        && loc != "XX"
}

/// 判断一次 trace 观测（loc + ip）在给定允许出口清单下处于哪一态。
///
/// 语义对齐 magpie `egress.judge`：
/// - 清单为空 ⇒ 按 Anthropic 受支持区域列表判定（`XX` / 非法地区码 ⇒ Unknown）；
/// - 清单非空 ⇒ 地区码或地址任一命中 ⇒ Ok（`mine = true`）；地址匹配但响应里没有可比对的
///   地址 / 地区时 Unknown；其余可确定 ⇒ Unsupported。
pub fn judge_egress(loc: &str, ip: Option<IpAddr>, allowed_ways: &[String]) -> EgressReport {
    let loc_valid = valid_loc(loc);
    let ways: Vec<String> = allowed_ways
        .iter()
        .map(|w| w.trim().to_string())
        .filter(|w| !w.is_empty())
        .collect();
    if ways.is_empty() {
        if !loc_valid {
            return EgressReport {
                state: EgressState::Unknown,
                loc: (!loc.is_empty()).then(|| loc.to_string()),
                ip,
                mine: false,
                error: None,
                reason: Some("no-region".to_string()),
            };
        }
        return EgressReport {
            state: if is_supported_region(loc) {
                EgressState::Ok
            } else {
                EgressState::Unsupported
            },
            loc: Some(loc.to_string()),
            ip,
            mine: false,
            error: None,
            reason: None,
        };
    }
    let mut regions = false;
    let mut addrs = false;
    for way in &ways {
        if way.len() == 2 && way.bytes().all(|b| b.is_ascii_alphabetic()) {
            regions = true;
            let upper = way.to_ascii_uppercase();
            if loc_valid && upper == loc {
                return EgressReport {
                    state: EgressState::Ok,
                    loc: Some(loc.to_string()),
                    ip,
                    mine: true,
                    error: None,
                    reason: None,
                };
            }
            continue;
        }
        addrs = true;
        if way_matches_ip(way, ip) {
            return EgressReport {
                state: EgressState::Ok,
                loc: (!loc.is_empty()).then(|| loc.to_string()),
                ip,
                mine: true,
                error: None,
                reason: None,
            };
        }
    }
    if (regions && !loc_valid) || (addrs && ip.is_none()) {
        return EgressReport {
            state: EgressState::Unknown,
            loc: (!loc.is_empty()).then(|| loc.to_string()),
            ip,
            mine: true,
            error: None,
            reason: Some("no-region".to_string()),
        };
    }
    EgressReport {
        state: EgressState::Unsupported,
        loc: (!loc.is_empty()).then(|| loc.to_string()),
        ip,
        mine: true,
        error: None,
        reason: None,
    }
}

/// 单个允许出口条目（IP 或 CIDR）是否命中观测 IP。
fn way_matches_ip(way: &str, ip: Option<IpAddr>) -> bool {
    let Some(ip) = ip else { return false };
    if let Some((base, bits)) = way.split_once('/') {
        let Ok(base) = base.trim().parse::<IpAddr>() else {
            return false;
        };
        let Ok(bits) = bits.trim().parse::<u32>() else {
            return false;
        };
        return cidr_contains(base, bits, ip);
    }
    way.parse::<IpAddr>().map(|parsed| parsed == ip).unwrap_or(false)
}

fn cidr_contains(base: IpAddr, bits: u32, ip: IpAddr) -> bool {
    match (base, ip) {
        (IpAddr::V4(base), IpAddr::V4(ip)) => {
            if bits > 32 {
                return false;
            }
            let mask = if bits == 0 { 0 } else { u32::MAX << (32 - bits) };
            u32::from(base) & mask == u32::from(ip) & mask
        }
        (IpAddr::V6(base), IpAddr::V6(ip)) => {
            if bits > 128 {
                return false;
            }
            let mask = if bits == 0 { 0 } else { u128::MAX << (128 - bits) };
            u128::from(base) & mask == u128::from(ip) & mask
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use axum::routing::get;
    use axum::Router;

    const LOCATION: &str = r#"{"success":true,"ip":"203.0.113.10","country":"Example","region":"Region","city":"City","connection":{"asn":64500,"isp":"Example ISP","org":"Example Org"},"timezone":{"id":"Etc/UTC","utc":"+00:00"}}"#;

    struct TestServer {
        url: String,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    async fn server() -> TestServer {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .route("/primary", get(|| async { "203.0.113.10\n" }))
            .route("/secondary", get(|| async { "203.0.113.11" }))
            .route("/invalid", get(|| async { "<html>not an IP</html>" }))
            .route("/limited", get(|| async { StatusCode::TOO_MANY_REQUESTS }))
            .route(
                "/large",
                get(|| async { "x".repeat(MAX_RESPONSE_BYTES + 1) }),
            )
            .route("/geo/203.0.113.10", get(|| async { LOCATION }))
            .route(
                "/invalid-geo/203.0.113.10",
                get(|| async { r#"{"success":true,"ip":"203.0.113.11"}"# }),
            )
            .route(
                "/redirect",
                get(|| async { axum::response::Redirect::temporary("/primary") }),
            )
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    "203.0.113.10"
                }),
            );
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        TestServer { url, task }
    }

    fn client() -> Client {
        Client::builder()
            .no_proxy()
            .timeout(Duration::from_millis(500))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    }

    #[test]
    fn parses_ip_addresses_and_rejects_invalid_samples() {
        for value in [" 203.0.113.10\n", "2001:db8::1"] {
            assert_eq!(
                parse_ip(value.as_bytes()).unwrap(),
                value.trim().parse::<IpAddr>().unwrap()
            );
        }
        for value in [b"".as_slice(), b"not an IP", &[0xff], b"203.0.113.10 extra"] {
            assert_eq!(parse_ip(value), Err(DiagnosticError::InvalidResponse));
        }
    }

    #[test]
    fn location_is_bound_to_observed_ip_and_preserves_missing_fields() {
        let ip = "203.0.113.10".parse().unwrap();
        let location = parse_location(LOCATION.as_bytes(), ip).unwrap();
        assert_eq!(location.connection.unwrap().asn, Some(64500));
        assert_eq!(location.timezone.unwrap().id.as_deref(), Some("Etc/UTC"));
        let minimal = parse_location(br#"{"success":true,"ip":"203.0.113.10"}"#, ip).unwrap();
        assert!(minimal.country.is_none());
        assert!(minimal.connection.is_none());
        for body in [
            b"invalid".as_slice(),
            br#"{"ip":"203.0.113.10"}"#,
            br#"{"success":true,"ip":"bad"}"#,
            br#"{"success":true,"ip":"203.0.113.11"}"#,
            br#"{"success":true,"ip":"203.0.113.10","connection":{"asn":"bad"}}"#,
        ] {
            assert_eq!(
                parse_location(body, ip).unwrap_err(),
                DiagnosticError::InvalidResponse
            );
        }
        assert_eq!(
            parse_location(br#"{"success":false,"message":"reserved range"}"#, ip).unwrap_err(),
            DiagnosticError::Unavailable
        );
    }

    #[tokio::test]
    async fn reports_both_samples_and_looks_up_the_first_observed_ip() {
        let server = server().await;
        let report = observe(
            &client(),
            [
                ("primary", &format!("{}/primary", server.url)),
                ("secondary", &format!("{}/secondary", server.url)),
            ],
            &format!("{}/geo/", server.url),
        )
        .await;
        assert_eq!(report.samples[0].ip.unwrap().to_string(), "203.0.113.10");
        assert_eq!(report.samples[1].ip.unwrap().to_string(), "203.0.113.11");
        assert!(report.samples.iter().all(|sample| sample.error.is_none()));
        assert_eq!(
            report.location.as_ref().unwrap().ip,
            report.samples[0].ip.unwrap()
        );
        assert!(report.location_error.is_none());
        let json = serde_json::to_value(&report).unwrap();
        assert!(json["samples"][0]["latencyMs"].is_number());
        assert!(json["locationError"].is_null());
    }

    #[tokio::test]
    async fn preserves_partial_success_and_skips_location_without_an_ip() {
        let server = server().await;
        let bad = format!("{}/invalid", server.url);
        let good = format!("{}/primary", server.url);
        let geo = format!("{}/geo/", server.url);
        let report = observe(&client(), [("a", &bad), ("b", &good)], &geo).await;
        assert_eq!(
            report.samples[0].error,
            Some(DiagnosticError::InvalidResponse)
        );
        assert!(report.location.is_some());
        let report = observe(&client(), [("a", &bad), ("b", &bad)], "invalid URL").await;
        assert!(report.samples.iter().all(|sample| sample.ip.is_none()));
        assert!(report.location.is_none());
        assert!(report.location_error.is_none());
        let report = observe(
            &client(),
            [("a", &good), ("b", &good)],
            &format!("{}/missing/", server.url),
        )
        .await;
        assert!(report.samples.iter().all(|sample| sample.ip.is_some()));
        assert_eq!(report.location_error, Some(DiagnosticError::Http));
        let report = observe(
            &client(),
            [("a", &good), ("b", &good)],
            &format!("{}/invalid-geo/", server.url),
        )
        .await;
        assert!(report.location.is_none());
        assert_eq!(
            report.location_error,
            Some(DiagnosticError::InvalidResponse)
        );
    }

    #[tokio::test]
    async fn handles_http_errors_redirects_timeout_and_oversized_bodies() {
        let server = server().await;
        for (path, expected) in [
            ("limited", DiagnosticError::Http),
            ("redirect", DiagnosticError::Http),
            ("large", DiagnosticError::InvalidResponse),
            ("slow", DiagnosticError::Network),
        ] {
            assert_eq!(
                read_response(&client(), &format!("{}/{path}", server.url))
                    .await
                    .unwrap_err(),
                expected
            );
        }
        assert_eq!(
            read_response(&client(), "invalid URL").await.unwrap_err(),
            DiagnosticError::Network
        );
    }

    #[tokio::test]
    async fn rejects_truncated_response_body() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            let read = socket.read(&mut request).await.unwrap();
            assert!(read > 0, "client sent no request");
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nx")
                .await
                .unwrap();
        });
        assert_eq!(
            read_response(&client(), &url).await.unwrap_err(),
            DiagnosticError::Network
        );
        task.await.unwrap();
    }

    #[tokio::test]
    async fn rejects_invalid_proxy_without_exposing_credentials() {
        assert_eq!(
            diagnose("ftp://user:secret@example.com").await.unwrap_err(),
            "invalidProxy"
        );
        assert_eq!(
            diagnose("http://user:secret@").await.unwrap_err(),
            "invalidProxy"
        );
    }

    #[tokio::test]
    async fn failed_explicit_proxy_does_not_fall_back_to_direct_connection() {
        let server = server().await;
        let blocked = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap();
        let proxy = format!("http://user:secret@{}", blocked.local_addr().unwrap());
        drop(blocked);
        let client = diagnostic_client(&proxy).unwrap();
        let sample = sample(&client, "test", &format!("{}/primary", server.url)).await;
        assert_eq!(sample.error, Some(DiagnosticError::Network));
        assert!(sample.ip.is_none());
        assert!(!serde_json::to_string(&sample).unwrap().contains("secret"));
    }

    /// 出口区域列表与属地映射（对齐 magpie `egress/regions.go`）。
    #[test]
    fn supported_regions_include_countries_and_territories() {
        for code in ["US", "JP", "SG", "DE", "PR", "GI", "RE", "GL", "CX", "NU"] {
            assert!(is_supported_region(code), "{code} 应受支持");
        }
        for code in ["CN", "HK", "MO", "RU", "IR", "XX", "T1", ""] {
            assert!(!is_supported_region(code), "{code} 不应受支持");
        }
    }

    #[test]
    fn parses_trace_loc_and_ip() {
        let body = b"fl=123f\nh=api.anthropic.com\nip=203.0.113.10\nloc=us\n";
        let (loc, ip) = parse_trace(body);
        assert_eq!(loc.as_deref(), Some("US"));
        assert_eq!(ip.unwrap().to_string(), "203.0.113.10");
        let (loc, ip) = parse_trace(b"loc=XX\nip=not-an-ip\n");
        assert_eq!(loc.as_deref(), Some("XX"));
        assert!(ip.is_none());
    }

    #[test]
    fn judges_egress_by_anthropic_list_or_user_ways() {
        let ip: IpAddr = "203.0.113.10".parse().unwrap();
        // 无允许清单：按 Anthropic 列表。
        let ok = judge_egress("US", Some(ip), &[]);
        assert_eq!(ok.state, EgressState::Ok);
        assert!(!ok.mine);
        let bad = judge_egress("CN", Some(ip), &[]);
        assert_eq!(bad.state, EgressState::Unsupported);
        assert_eq!(judge_egress("XX", Some(ip), &[]).state, EgressState::Unknown);
        // 用户允许出口：地区码 / 单个 IP / CIDR（v4 + v6）。
        let ways = vec![" cn ".to_string()];
        let mine = judge_egress("CN", Some(ip), &ways);
        assert_eq!(mine.state, EgressState::Ok);
        assert!(mine.mine);
        let by_ip = judge_egress("CN", Some(ip), &["203.0.113.10".to_string()]);
        assert_eq!(by_ip.state, EgressState::Ok);
        let by_cidr = judge_egress("CN", Some(ip), &["203.0.113.0/24".to_string()]);
        assert_eq!(by_cidr.state, EgressState::Ok);
        let out = judge_egress("CN", Some(ip), &["198.51.100.0/24".to_string()]);
        assert_eq!(out.state, EgressState::Unsupported);
        assert!(out.mine);
        let v6: IpAddr = "2001:db8::1".parse().unwrap();
        assert_eq!(
            judge_egress("CN", Some(v6), &["2001:db8::/32".to_string()]).state,
            EgressState::Ok
        );
        // 地址条目但 trace 没给可比对地址 ⇒ Unknown（不误判 Unsupported）。
        let unknown = judge_egress("CN", None, &["203.0.113.0/24".to_string()]);
        assert_eq!(unknown.state, EgressState::Unknown);
        assert_eq!(unknown.reason.as_deref(), Some("no-region"));
    }

    #[tokio::test]
    async fn check_egress_reads_trace_through_http_client() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .route(
                "/ok",
                get(|| async { "ip=203.0.113.10\nloc=jp\n" }),
            )
            .route("/bad", get(|| async { "loc=CN\nip=203.0.113.10\n" }))
            .route("/err", get(|| async { StatusCode::INTERNAL_SERVER_ERROR }));
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = client();
        let ok = check_egress(&client, &format!("{url}/ok"), &[]).await;
        assert_eq!(ok.state, EgressState::Ok);
        assert_eq!(ok.loc.as_deref(), Some("JP"));
        let bad = check_egress(&client, &format!("{url}/bad"), &[]).await;
        assert_eq!(bad.state, EgressState::Unsupported);
        let err = check_egress(&client, &format!("{url}/err"), &[]).await;
        assert_eq!(err.state, EgressState::Unknown);
        assert_eq!(err.error, Some(DiagnosticError::Http));
        let down = check_egress(&client, "http://127.0.0.1:1/trace", &[]).await;
        assert_eq!(down.state, EgressState::Unknown);
        assert_eq!(down.error, Some(DiagnosticError::Network));
        task.abort();
    }
}
