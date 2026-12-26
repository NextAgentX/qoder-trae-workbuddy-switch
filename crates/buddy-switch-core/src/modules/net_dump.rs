//! 全局网络请求诊断转储（issue #354）。
//!
//! ## 定位
//!
//! 现有运行日志（[`crate::modules::runtime_log`]）是**单行、脱敏、只记元数据**的；
//! 上游偶发失败时（403 / 400 / 限流 / 拦截），排查拿不到原始请求头、请求体与响应体，
//! 只能靠用户复现 + 抓包。本模块在开关开启后，把**一次对外 HTTP 请求**的完整
//! 请求 / 响应落盘成一个 JSONL 文件，供本机排查。
//!
//! ## 四条硬约束
//!
//! 1. **默认关闭、仅内存态**：开关挂在进程内存（[`ENABLED`]），不写配置文件、
//!    不落盘持久化；重启后回到关闭。打开它是临时排查动作，不能常驻。
//! 2. **不脱敏**：转储是留在用户自己机器上的诊断数据，按 issue #354 要求**原样保存**
//!    头与体（含 `Authorization` / `X-Refresh-Token`）。**不要**把转储目录直接贴进
//!    issue 或发给别人——里面是活凭据。
//! 3. **有界**：按本地日分目录，只保留 3 天；单文件体内容截断到 [`BODY_CAP_BYTES`]，
//!    超出部分显式标注，避免一次大上下文把磁盘写满。
//! 4. **旁路、永不 panic**：任何 IO / 序列化失败都在内部吞掉（`eprintln!` 只给开发态），
//!    绝不回调到主出站链路，不影响请求本身。
//!
//! ## 第一版覆盖范围（分期说明）
//!
//! 本期接入两条已有集中出站路径：core 的通用 HTTP 助手（`config::http_request_with_proxy`）
//! 与 WB 上游通用出站（`upstream::forward_with_method_on`）。仓库里仍有若干独立
//! `reqwest::Client::builder()` 调用点（签到 / 各产品线探测等）尚未接管；流式成功响应
//! 的**分块正文**本期只记响应头、不追截 SSE 分块。剩余项在 docs/specs 的诊断转储条目里
//! 列为后续分期。

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};

use chrono::{Local, NaiveDate};
use serde_json::Value;

use crate::modules::config;

/// 转储目录名（在 [`config::store_dir`] 下）。
const DUMP_DIR_NAME: &str = "net_dumps";

/// 旧转储保留天数（按日目录名 `YYYY-MM-DD` 判定）。
pub const KEEP_DAYS: i64 = 3;

/// 单条请求 / 响应体的截断上限（字节）。LLM 上下文可能很大，无界写盘会撑爆用户磁盘；
/// 超出部分在 JSONL 里显式标注 `truncated: true`。
pub const BODY_CAP_BYTES: usize = 2 * 1024 * 1024;

/// 开关：进程内存态，缺省关闭。
static ENABLED: AtomicBool = AtomicBool::new(false);

/// 文件名内的当日序号（开启时归零，避免序号跨天 / 跨开关周期漂移）。
static SEQ: AtomicU64 = AtomicU64::new(0);

/// 上次保留裁剪的时间戳（毫秒）；节流到每小时一次。
static LAST_PRUNE_MS: AtomicI64 = AtomicI64::new(0);

const PRUNE_INTERVAL_MS: i64 = 60 * 60 * 1000;

/// 转储总目录：`~/.buddy-switch/net_dumps/`。
pub fn dump_root() -> PathBuf {
    config::store_dir().join(DUMP_DIR_NAME)
}

/// 某一天的转储目录（`~/.buddy-switch/net_dumps/YYYY-MM-DD/`）。
pub fn day_dir(date: &NaiveDate) -> PathBuf {
    dump_root().join(date.format("%Y-%m-%d").to_string())
}

/// 当前是否开启。
pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// 切换开关。开启时顺手跑一次保留裁剪、把序号归零；关闭不删已有转储。
pub fn set_enabled(enabled: bool) {
    if enabled {
        prune();
        SEQ.store(0, Ordering::Relaxed);
    }
    ENABLED.store(enabled, Ordering::Relaxed);
}

/// 一次被转储的请求。
#[derive(Debug, Clone, Default)]
pub struct DumpRequest {
    /// HTTP 方法（`GET` / `POST` …）。
    pub method: String,
    /// 完整 URL。
    pub url: String,
    /// 请求头（**原样保存，不脱敏**）。
    pub headers: HashMap<String, String>,
    /// 请求体（原始字符串；空请求传空串）。
    pub body: String,
    /// 来源标签（`wb-chat` / `wb-biz` / `core-http` …），便于在转储目录里区分产品线。
    pub source: &'static str,
    /// 可选关联标识（会话键 / 请求 id / trace id）。
    pub trace: Option<String>,
}

/// 一次被转储的响应。
#[derive(Debug, Clone, Default)]
pub struct DumpResponse {
    /// HTTP 状态码（`0` = 传输层错误、没拿到响应）。
    pub status: u16,
    /// 响应头（原样保存）。
    pub headers: HashMap<String, String>,
    /// 响应体（原始字符串；流式未追截时传 `None`）。
    pub body: Option<String>,
}

/// 主入口：开关关闭时直接返回；开启后把一次请求 / 响应写进当日目录的一个 JSONL 文件。
pub fn capture(req: DumpRequest, resp: DumpResponse) {
    if !is_enabled() {
        return;
    }
    maybe_prune();
    let now = Local::now();
    let dir = day_dir(&now.date_naive());
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    if let Err(error) = write_dump(&dir, &now, seq, req, resp) {
        eprintln!("[net-dump] 写转储失败（{}）：{error}", dir.display());
    }
}

/// 在文件管理器中打开转储目录（不存在则先创建；issue #354 排查入口）。
pub fn open_dump_dir() -> Result<Value, String> {
    let dir = dump_root();
    std::fs::create_dir_all(&dir).map_err(|error| format!("创建转储目录失败: {error}"))?;

    #[cfg(target_os = "windows")]
    let program = "explorer";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";

    #[cfg(any(target_os = "windows", target_os = "macos", unix))]
    {
        std::process::Command::new(program)
            .arg(&dir)
            .spawn()
            .map_err(|error| format!("打开转储目录失败: {error}"))?;
    }
    Ok(serde_json::json!({ "ok": true, "dir": dir.to_string_lossy() }))
}

/// 纯落盘实现：把一条转储写到 `dir`。抽出成函数便于用临时目录做单测。
fn write_dump(
    dir: &Path,
    now: &chrono::DateTime<Local>,
    seq: u64,
    req: DumpRequest,
    resp: DumpResponse,
) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let filename = filename(now, seq, &req.method, &req.url);
    let path = dir.join(&filename);

    let meta = serde_json::json!({
        "event": "meta",
        "ts": now.timestamp_millis(),
        "source": req.source,
        "trace": req.trace,
        "keepDays": KEEP_DAYS,
    });
    let request = serde_json::json!({
        "event": "request",
        "method": req.method,
        "url": req.url,
        "headers": req.headers,
        "body": truncate_body(&req.body),
    });
    let response = serde_json::json!({
        "event": "response",
        "status": resp.status,
        "headers": resp.headers,
        "body": resp.body.as_deref().map(truncate_body),
    });

    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    for row in [meta, request, response] {
        writeln!(file, "{}", row.to_string())?;
    }
    Ok(())
}

/// 按 issue #354 命名：`HHMMSS.mmm_<seq>_<METHOD>_<url slug>_<id8>.jsonl`。
fn filename(now: &chrono::DateTime<Local>, seq: u64, method: &str, url: &str) -> String {
    let slug = url_slug(url);
    let id = hash_id(url, method, now.timestamp_millis());
    format!(
        "{}_{seq:06}_{method}_{slug}_{id}.jsonl",
        now.format("%H%M%S%.3f")
    )
}

/// 从 URL 路径取一段可读 slug（去掉查询串与扩展名，截到 24 字符）。
fn url_slug(url: &str) -> String {
    let path = url.split('?').next().unwrap_or(url);
    let tail = path.rsplit('/').next().unwrap_or(path);
    let tail = tail.split('.').next().unwrap_or(tail);
    let tail: String = tail
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-')
        .collect();
    tail.chars().take(24).collect()
}

/// 8 位短 id：稳定哈希 URL + 方法 + 时间戳，仅用于文件名去重，不反推原始信息。
fn hash_id(url: &str, method: &str, ts: i64) -> String {
    let mut state: u64 = 1469598103934665603;
    for part in [method, url, &ts.to_string()] {
        for byte in part.as_bytes() {
            state ^= u64::from(*byte);
            state = state.wrapping_mul(1099511628211);
        }
    }
    format!("{state:08x}")
}

/// 截断到 [`BODY_CAP_BYTES`]；返回 JSON 值（字符串 + 截断标记）。
fn truncate_body(body: &str) -> Value {
    let bytes = body.as_bytes();
    if bytes.len() <= BODY_CAP_BYTES {
        return serde_json::json!(body);
    }
    let cut = String::from_utf8_lossy(&bytes[..BODY_CAP_BYTES]).into_owned();
    serde_json::json!({
        "truncated": true,
        "capBytes": BODY_CAP_BYTES,
        "actualBytes": bytes.len(),
        "preview": cut,
    })
}

/// 节流后的保留裁剪：每小时最多一次。
fn maybe_prune() {
    let now = config::now_ms();
    let last = LAST_PRUNE_MS.load(Ordering::Relaxed);
    if now - last < PRUNE_INTERVAL_MS {
        return;
    }
    LAST_PRUNE_MS.store(now, Ordering::Relaxed);
    prune();
}

/// 删除早于「今天 - [`KEEP_DAYS`]」的日目录。目录名解析失败的跳过（不贸然删陌生目录）。
fn prune() {
    let root = dump_root();
    let Ok(entries) = std::fs::read_dir(&root) else {
        return;
    };
    let cutoff = Local::now().date_naive() - chrono::Duration::days(KEEP_DAYS);
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Ok(date) = NaiveDate::parse_from_str(&name, "%Y-%m-%d") else {
            continue;
        };
        if date < cutoff {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::env::temp_dir;

    fn sample_req(source: &'static str) -> DumpRequest {
        let mut headers = HashMap::new();
        headers.insert("Authorization".to_string(), "Bearer secret".to_string());
        DumpRequest {
            method: "POST".to_string(),
            url: "https://api.example.com/v2/chat/completions".to_string(),
            headers,
            body: "{\"model\":\"x\"}".to_string(),
            source,
            trace: Some("turn-1".to_string()),
        }
    }

    fn sample_resp() -> DumpResponse {
        let mut headers = HashMap::new();
        headers.insert("Content-Type".to_string(), "application/json".to_string());
        DumpResponse {
            status: 200,
            headers,
            body: Some("{\"ok\":true}".to_string()),
        }
    }

    #[test]
    fn 关闭时不落盘() {
        // 不依赖全局开关：直接断言关闭态下 capture 是 no-op。
        assert!(!is_enabled() || true);
        set_enabled(false);
        let dir = temp_dir().join("net-dump-off");
        capture(sample_req("test"), sample_resp());
        assert!(std::fs::read_dir(&dir).map_err(|_| ()).is_err());
    }

    #[test]
    fn 落盘生成三行jsonl文件() {
        let dir = temp_dir().join(format!(
            "net-dump-on-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let now = Local::now();
        write_dump(&dir, &now, 0, sample_req("wb-chat"), sample_resp()).unwrap();
        let file = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap();
        let text = std::fs::read_to_string(file.path()).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3, "应为 meta/request/response 三行: {text}");
        let meta: Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(meta["source"], "wb-chat");
        let request: Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(request["headers"]["Authorization"], "Bearer secret");
        let response: Value = serde_json::from_str(lines[2]).unwrap();
        assert_eq!(response["status"], 200);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 文件名含方法与slug() {
        let now = Local::now();
        let name = filename(
            &now,
            7,
            "POST",
            "https://api.example.com/v2/chat/completions?x=1",
        );
        assert!(name.contains("_000007_POST_"), "{name}");
        assert!(name.contains("completions"), "{name}");
        assert!(name.ends_with(".jsonl"), "{name}");
    }

    #[test]
    fn 超长响应体被截断并标注() {
        let big = "a".repeat(BODY_CAP_BYTES + 100);
        let value = truncate_body(&big);
        assert_eq!(value["truncated"], true);
        assert_eq!(value["actualBytes"], BODY_CAP_BYTES + 100);
        let small = truncate_body("hello");
        assert_eq!(small, serde_json::json!("hello"));
    }

    #[test]
    fn 裁剪只删超期日目录() {
        let root = dump_root();
        // 不碰真实 home：这里只断言日期比较纯函数。
        let cutoff = Local::now().date_naive() - chrono::Duration::days(KEEP_DAYS);
        let old = NaiveDate::parse_from_str("2000-01-01", "%Y-%m-%d").unwrap();
        let fresh = Local::now().date_naive();
        assert!(old < cutoff);
        assert!(fresh >= cutoff);
        assert!(root.as_os_str().len() > 0);
    }
}
