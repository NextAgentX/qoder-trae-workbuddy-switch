//! 本地运行 API 通道（COMP-04 第 3 类）：Alma `localhost:23001` REST API 与 Shelley Unix socket HTTP API。
//!
//! 上游精确依据（`internal/agent/alma.go`、`internal/agent/shelley.go`）：
//! - Alma 默认 `http://localhost:23001`（仅回环 `http://` 地址），超时 `1500ms`；操作前先 `GET /api/health`
//!   确认 `status` 非空确为 Alma 应答；不在运行错误文案 `errAlmaDown = "Alma isn't running — open Alma and try again"`，
//!   且预检（dry_run）读到未运行不报错，verify 读到不可达返回未知（“请在目标应用确认”）而非“未接入”。
//! - `almaSide.magpie(ps)` 两趟查找：先找 `name == "magpie"` 且 `type` 为 `openai`/`custom` 且指向本网关的 provider，
//!   再找 `type` 为 `openai`/`custom` 且 host:port 与网关 `/v1` 一致的 provider（用户预先在 Alma 里配好的 Magpie 预设）。
//! - `wire()` 新建时 `body = {"name":"magpie","type":"openai","apiKey":...,"baseURL":<gw>/v1,"enabled":true,"icon":"magpie"}`，
//!   仅当现有 providers 里没有 `id == "magpie"` 时才在 POST body 中带 `"id":"magpie"`（避免覆盖用户已占用的 `magpie` 预设 ID）。
//!   `repoint`（改 `baseURL` 或重新 `enabled:true`）后必须立即重放 `PUT /api/providers/:id/models`，因为 Alma 改 baseURL 会清模型列表；
//!   仅更新 `apiKey` 时只发 `{"apiKey": ...}` 不带 `baseURL`（避免丢模型）。`/api/settings` 为整对象 PUT（先读后局部改保留其它键）。
//! - 恢复（上游 `off()` 第 1110–1179 行）：若 `chat.defaultModel` / `imageGen.model` / `memory.embeddingModel` 属于该 provider，清为 `""`；
//!   若 `almaMade(p)`（即 `p.name == "magpie"`，由 magpie 自建）则 `DELETE /api/providers/<id>`；若为用户自己的 Magpie 预设（`name == "Magpie"`），
//!   **永不删除该 provider**，仅当它先前是关闭状态且被我们打开（`alma.wasoff`）时发 `PUT {"enabled": false}` 关回。Alma 不在运行时按上游
//!   `alma.takeout` 记录延迟清理标记（不谎报已恢复），后续可调用 [`LocalApiChannel::sync_pending_cleanup`] 或在 Alma 内手动清理。
//! - Shelley：候选 socket 顺序 `$SHELLEY_SOCKET`（非空则仅此一个）或 `$XDG_CONFIG_HOME/shelley` / `~/.config/shelley` 下
//!   `shelley.sock`、`shelley-2.sock`…`shelley-5.sock` 共 5 个；HTTP 请求走 Unix socket，`Host: shelley`，超时 3s，响应体上限 16 MiB；
//!   `errShelleyDown = "Shelley isn't running — start it (shelley serve) and try again"`。自定义模型接口 `GET/POST /api/custom-models`、
//!   `PUT/DELETE /api/custom-models/<id>`；默认 profile 通过 `GET /api/profiles` 找 `default:true` 的完整对象，`PUT /api/profiles/<url.PathEscape(name)>`
//!   整对象写回，`model` 字段设为模型 `id`，非推理模型清空 `thinking_level`；首次写入前把原 `model`/`thinking_level` 存进 stash 键
//!   `"shelley.default"`，管理的模型 ID JSON 列表存进 `"shelley.models"`，`restore` 恢复 `model`/`thinking_level`（原模型不再 `ready` 则置空）
//!   并 `DELETE` 所有自建模型；Shelley 不在运行时记 `"shelley.takeout" = "1"` 供稍后 `sync_pending_cleanup` 清理。

use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::backend::{
    canonical_json_sha256, ensure_loopback_http_base_url, now_unix_ms, percent_encode_path_segment,
    plan_digest, write_marker_file_atomic, AddedStatus, AgentAdapterBackend, ApplyReceipt, BackendError,
    ChannelKind, ConnectPlan, DryRunPlan, RestoreReport, UnknownReason, VerifyReport,
};

/// 上游 `almaAPI` 默认值。
pub const ALMA_DEFAULT_BASE_URL: &str = "http://localhost:23001";
/// 上游 Alma 客户端超时（1.5 秒）。
pub const ALMA_TIMEOUT: Duration = Duration::from_millis(1500);
/// 上游 `almaPresetID` 与 magpie 自建 provider 的 name 常量。
pub const ALMA_PRESET_ID: &str = "magpie";
/// 上游 `errAlmaDown` 原文。
pub const ERR_ALMA_DOWN: &str = "Alma isn't running — open Alma and try again";

/// 上游 `errShelleyDown` 原文。
pub const ERR_SHELLEY_DOWN: &str = "Shelley isn't running — start it (shelley serve) and try again";
/// 上游 Shelley 客户端超时（3 秒）。
pub const SHELLEY_TIMEOUT: Duration = Duration::from_secs(3);
/// 上游 `http://shelley` 请求使用的 Host 头。
pub const SHELLEY_HOST_HEADER: &str = "shelley";
/// 上游 `shelleyBodyLimit` 16 MiB。
pub const SHELLEY_MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
/// 本地 HTTP 最大请求/响应头字节数（防恶意对端发超大头撑爆内存）。
const MAX_HEADER_BYTES: usize = 65_536;

// 上游 stash 键名（从 `alma.go`/`shelley.go` 源码逐字提取）。
pub const STASH_ALMA_WAS_OFF: &str = "alma.wasoff";
pub const STASH_ALMA_TAKE_OUT: &str = "alma.takeout";
pub const STASH_SHELLEY_MODELS: &str = "shelley.models";
pub const STASH_SHELLEY_DEFAULT: &str = "shelley.default";
pub const STASH_SHELLEY_TAKE_OUT: &str = "shelley.takeout";

/// HTTP 传输层失败（区分目标进程未在监听 `is_connect_down = true` 与请求/协议错误）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportFailure {
    pub is_connect_down: bool,
    pub message: String,
}

/// HTTP 应答。
#[derive(Debug, Clone, PartialEq)]
pub struct HttpReply {
    pub status: u16,
    pub body: Value,
}

/// 可插拔 HTTP 传输层（生产默认 `LoopbackHttpTransport` 走原生 `TcpStream`/Unix socket 直连回环，不经系统代理、零外网跳转；
/// 测试注入内存状态机 Fake 服务，验证完整 HTTP 方法序列与载荷而不启动真实进程）。
pub trait HttpTransport: Send + Sync {
    fn send(
        &self,
        method: &str,
        authority_base: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<HttpReply, TransportFailure>;
}

/// 默认原生 HTTP/1.1 回环与 Unix socket 传输层。
pub struct LoopbackHttpTransport;

impl LoopbackHttpTransport {
    pub fn new() -> Self {
        Self
    }
}

impl Default for LoopbackHttpTransport {
    fn default() -> Self {
        Self::new()
    }
}

fn parse_http_reply<S: Read + Write>(
    stream: &mut S,
    initial: Vec<u8>,
    max_body: usize,
) -> Result<HttpReply, TransportFailure> {
    let mut buf = initial;
    // 1. 读取直到头部结束标记 \r\n\r\n（上限 64 KiB）
    let header_end = loop {
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err(TransportFailure {
                is_connect_down: false,
                message: "HTTP 响应头超过 64 KiB 上限".into(),
            });
        }
        let mut chunk = [0u8; 8192];
        let n = stream.read(&mut chunk).map_err(|e| TransportFailure {
            is_connect_down: false,
            message: format!("读取响应头失败：{e}"),
        })?;
        if n == 0 {
            return Err(TransportFailure {
                is_connect_down: false,
                message: "响应在头部结束标记前被关闭".into(),
            });
        }
        buf.extend_from_slice(&chunk[..n]);
    };

    let header_text = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut lines = header_text.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| TransportFailure {
            is_connect_down: false,
            message: format!("非法 HTTP 状态行：{status_line}"),
        })?;
    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let mut body_buf: Vec<u8> = buf[header_end + 4..].to_vec();
    let te = headers.get("transfer-encoding").map(|s| s.to_ascii_lowercase()).unwrap_or_default();
    if te.contains("chunked") {
        body_buf = read_chunked_body(stream, body_buf, max_body)?;
    } else if let Some(cl) = headers.get("content-length") {
        let n: usize = cl.parse().map_err(|_| TransportFailure {
            is_connect_down: false,
            message: format!("非法 Content-Length：{cl}"),
        })?;
        if n > max_body {
            return Err(TransportFailure {
                is_connect_down: false,
                message: format!("响应体超过大小上限 {max_body} 字节"),
            });
        }
        while body_buf.len() < n {
            let mut tmp = [0u8; 8192];
            let want = (n - body_buf.len()).min(tmp.len());
            let r = stream.read(&mut tmp[..want]).map_err(|e| TransportFailure {
                is_connect_down: false,
                message: format!("读取响应体失败：{e}"),
            })?;
            if r == 0 {
                break;
            }
            body_buf.extend_from_slice(&tmp[..r]);
        }
        body_buf.truncate(n);
    } else if status != 204 && status != 304 {
        // Connection: close 读取直到 EOF（受 max_body 保护）
        while body_buf.len() <= max_body {
            let mut tmp = [0u8; 8192];
            let r = stream.read(&mut tmp).map_err(|e| TransportFailure {
                is_connect_down: false,
                message: format!("读取至 EOF 失败：{e}"),
            })?;
            if r == 0 {
                break;
            }
            body_buf.extend_from_slice(&tmp[..r]);
        }
        if body_buf.len() > max_body {
            return Err(TransportFailure {
                is_connect_down: false,
                message: format!("响应体超过大小上限 {max_body} 字节"),
            });
        }
    }

    let trimmed = trim_ascii(&body_buf);
    let body = if trimmed.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(trimmed)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(trimmed).into_owned()))
    };
    Ok(HttpReply { status, body })
}

fn trim_ascii(b: &[u8]) -> &[u8] {
    let mut s = 0usize;
    let mut e = b.len();
    while s < e && b[s].is_ascii_whitespace() {
        s += 1;
    }
    while e > s && b[e - 1].is_ascii_whitespace() {
        e -= 1;
    }
    &b[s..e]
}

fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

fn read_chunked_body<S: Read + Write>(
    stream: &mut S,
    mut pending: Vec<u8>,
    max_body: usize,
) -> Result<Vec<u8>, TransportFailure> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    loop {
        // 找 chunk-size 行结束 CRLF
        let line_end = loop {
            if let Some(rel) = find_subslice(&pending[cursor..], b"\r\n") {
                break cursor + rel;
            }
            if pending.len() > max_body * 2 + MAX_HEADER_BYTES {
                return Err(TransportFailure {
                    is_connect_down: false,
                    message: "chunked 流超限".into(),
                });
            }
            let mut tmp = [0u8; 8192];
            let n = stream.read(&mut tmp).map_err(|e| TransportFailure {
                is_connect_down: false,
                message: format!("读取 chunk size 失败：{e}"),
            })?;
            if n == 0 {
                return Err(TransportFailure {
                    is_connect_down: false,
                    message: "chunked 流意外结束".into(),
                });
            }
            pending.extend_from_slice(&tmp[..n]);
        };
        let size_line = String::from_utf8_lossy(&pending[cursor..line_end]).into_owned();
        let hex_part = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(hex_part, 16).map_err(|_| TransportFailure {
            is_connect_down: false,
            message: format!("非法 chunk size：{size_line}"),
        })?;
        cursor = line_end + 2;
        if size == 0 {
            // 消费 trailer 直到空行（若连接直接关闭也正常返回）
            loop {
                while find_subslice(&pending[cursor..], b"\r\n").is_none() {
                    let mut tmp = [0u8; 1024];
                    match stream.read(&mut tmp) {
                        Ok(0) => return Ok(out),
                        Ok(n) => pending.extend_from_slice(&tmp[..n]),
                        Err(_) => return Ok(out),
                    }
                }
                let rel = find_subslice(&pending[cursor..], b"\r\n").unwrap();
                cursor += rel + 2;
                if rel == 0 {
                    return Ok(out);
                }
            }
        }
        // 确保 size + 2 (CRLF) 可读
        while pending.len() < cursor + size + 2 {
            if pending.len() > max_body * 2 + MAX_HEADER_BYTES {
                return Err(TransportFailure {
                    is_connect_down: false,
                    message: "chunked 流总大小超限".into(),
                });
            }
            let mut tmp = [0u8; 8192];
            let n = stream.read(&mut tmp).map_err(|e| TransportFailure {
                is_connect_down: false,
                message: format!("读取 chunk data 失败：{e}"),
            })?;
            if n == 0 {
                return Err(TransportFailure {
                    is_connect_down: false,
                    message: "chunk data 不完整".into(),
                });
            }
            pending.extend_from_slice(&tmp[..n]);
        }
        if out.len().saturating_add(size) > max_body {
            return Err(TransportFailure {
                is_connect_down: false,
                message: "解压/解码后响应体超过大小上限".into(),
            });
        }
        out.extend_from_slice(&pending[cursor..cursor + size]);
        cursor += size + 2; // 跳过尾部 CRLF
        if cursor > 65_536 {
            // 压缩已消费前缀避免内存无限增长
            pending.drain(..cursor);
            cursor = 0;
        }
    }
}

fn build_http_request(method: &str, host_header: &str, path: &str, body: Option<&Value>) -> Result<Vec<u8>, TransportFailure> {
    let payload = match body {
        Some(v) => serde_json::to_vec(v).map_err(|e| TransportFailure {
            is_connect_down: false,
            message: format!("序列化请求体失败：{e}"),
        })?,
        None => Vec::new(),
    };
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host_header}\r\nAccept: application/json\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    let mut out = head.into_bytes();
    out.extend_from_slice(&payload);
    Ok(out)
}

fn send_on_stream<S: Read + Write>(
    stream: &mut S,
    timeout: Duration,
    method: &str,
    host_header: &str,
    path: &str,
    body: Option<&Value>,
    max_body: usize,
) -> Result<HttpReply, TransportFailure> {
    let req = build_http_request(method, host_header, path, body)?;
    stream.write_all(&req).map_err(|e| TransportFailure {
        is_connect_down: false,
        message: format!("发送本地 HTTP 请求失败：{e}"),
    })?;
    stream.flush().map_err(|e| TransportFailure {
        is_connect_down: false,
        message: format!("flush 本地请求失败：{e}"),
    })?;
    let _ = timeout;
    let mut first = Vec::new();
    let mut tmp = [0u8; 8192];
    let n = stream.read(&mut tmp).map_err(|e| TransportFailure {
        is_connect_down: false,
        message: format!("读取响应失败：{e}"),
    })?;
    first.extend_from_slice(&tmp[..n]);
    if n == 0 {
        return Err(TransportFailure {
            is_connect_down: false,
            message: "对端在响应前关闭了连接".into(),
        });
    }
    parse_http_reply(stream, first, max_body)
}

impl HttpTransport for LoopbackHttpTransport {
    fn send(
        &self,
        method: &str,
        authority_base: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<HttpReply, TransportFailure> {
        if let Some(sock_path) = authority_base.strip_prefix("unix://") {
            #[cfg(unix)]
            {
                use std::os::unix::net::UnixStream;
                let mut s = UnixStream::connect(sock_path).map_err(|e| TransportFailure {
                    is_connect_down: true,
                    message: format!("连接 Unix socket 失败：{e}"),
                })?;
                let _ = s.set_read_timeout(Some(timeout));
                let _ = s.set_write_timeout(Some(timeout));
                return send_on_stream(&mut s, timeout, method, SHELLEY_HOST_HEADER, path, body, SHELLEY_MAX_BODY_BYTES);
            }
            #[cfg(not(unix))]
            {
                let _ = (sock_path, timeout, method, path, body);
                return Err(TransportFailure {
                    is_connect_down: false,
                    message: "当前平台不支持 Unix domain socket（Shelley socket 通道仅限 Unix）".into(),
                });
            }
        }

        let clean_base = ensure_loopback_http_base_url(authority_base).map_err(|e| TransportFailure {
            is_connect_down: false,
            message: e.message,
        })?;
        let u = reqwest::Url::parse(&clean_base).map_err(|e| TransportFailure {
            is_connect_down: false,
            message: e.to_string(),
        })?;
        let host = u.host_str().unwrap_or("127.0.0.1").to_string();
        let port = u.port_or_known_default().unwrap_or(80);
        let clean_host = host.trim_start_matches('[').trim_end_matches(']').to_string();
        let addrs: Vec<SocketAddr> = (clean_host.as_str(), port)
            .to_socket_addrs()
            .map_err(|e| TransportFailure {
                is_connect_down: true,
                message: format!("解析回环主机失败：{e}"),
            })?
            .filter(|sa| sa.ip().is_loopback()) // 只连接回环 IP，双重防止 DNS rebinding / hosts 劫持
            .collect();
        let mut last_err: Option<std::io::Error> = None;
        let mut connected: Option<TcpStream> = None;
        for addr in addrs {
            match TcpStream::connect_timeout(&addr, timeout) {
                Ok(s) => {
                    connected = Some(s);
                    break;
                }
                Err(e) => last_err = Some(e),
            }
        }
        let mut stream = connected.ok_or_else(|| TransportFailure {
            is_connect_down: true,
            message: format!("回环连接失败：{}", last_err.map(|e| e.to_string()).unwrap_or_else(|| "无可用回环地址".into())),
        })?;
        stream.set_read_timeout(Some(timeout)).ok();
        stream.set_write_timeout(Some(timeout)).ok();
        stream.set_nodelay(true).ok();
        let host_header = u.host_str().map(|h| {
            if h.contains(':') {
                format!("[{h}]:{port}")
            } else {
                format!("{h}:{port}")
            }
        }).unwrap_or_else(|| format!("127.0.0.1:{port}"));
        send_on_stream(&mut stream, timeout, method, &host_header, path, body, SHELLEY_MAX_BODY_BYTES)
    }
}

/// 上游 Shelley 候选 socket 路径列表（精确对齐 `shelleySockets` / `shelleyDir`）。
pub fn shelley_socket_candidates(
    env_socket: Option<&str>,
    xdg_config_home: Option<&str>,
    home: &Path,
) -> Vec<PathBuf> {
    if let Some(s) = env_socket.filter(|s| !s.is_empty()) {
        return vec![PathBuf::from(s)];
    }
    let dir = match xdg_config_home.filter(|s| !s.is_empty()) {
        Some(x) => PathBuf::from(x).join("shelley"),
        None => home.join(".config").join("shelley"),
    };
    let mut out = vec![dir.join("shelley.sock")];
    for i in 2..=5 {
        out.push(dir.join(format!("shelley-{i}.sock")));
    }
    out
}

fn shelley_production_candidates() -> Vec<PathBuf> {
    let env_s = std::env::var("SHELLEY_SOCKET").ok();
    let xdg = std::env::var("XDG_CONFIG_HOME").ok();
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    shelley_socket_candidates(env_s.as_deref(), xdg.as_deref(), &home)
}

fn unix_authority(sock: &Path) -> String {
    format!("unix://{}", sock.to_string_lossy())
}

/// 提取 Alma `models` 数组里的 ID（上游 `almaModelIDs.UnmarshalJSON`：兼容字符串元素或 `{"id":...}` 对象元素）。
pub fn extract_alma_model_ids(models: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(arr) = models.as_array() {
        for el in arr {
            if let Some(s) = el.as_str() {
                if !s.is_empty() {
                    out.push(s.to_string());
                }
            } else if let Some(obj) = el.as_object() {
                if let Some(id) = obj.get("id") {
                    if let Some(s) = id.as_str() {
                        out.push(s.to_string());
                    } else if id.is_number() {
                        out.push(id.to_string());
                    }
                }
            }
        }
    }
    out
}

/// 上游 `almaProvider` 字段读取视图。
#[derive(Debug, Clone, PartialEq)]
pub struct AlmaProvider {
    pub id: String,
    pub name: String,
    pub provider_type: String,
    pub base_url: String,
    pub api_key: String,
    pub enabled: bool,
    pub models: Vec<String>,
    pub known: Vec<Value>,
}

impl AlmaProvider {
    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let id = obj.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        if id.is_empty() {
            return None;
        }
        let known = obj
            .get("availableModels")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter(|x| x.is_object()).cloned().collect())
            .unwrap_or_default();
        Some(Self {
            id,
            name: obj.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            provider_type: obj.get("type").and_then(Value::as_str).unwrap_or("").to_string(),
            base_url: obj.get("baseURL").and_then(Value::as_str).unwrap_or("").to_string(),
            api_key: obj.get("apiKey").and_then(Value::as_str).unwrap_or("").to_string(),
            enabled: obj.get("enabled").and_then(Value::as_bool).unwrap_or(false),
            models: extract_alma_model_ids(obj.get("models").unwrap_or(&Value::Null)),
            known,
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "type": self.provider_type,
            "baseURL": self.base_url,
            "apiKey": self.api_key,
            "enabled": self.enabled,
            "models": self.models,
            "availableModels": self.known,
        })
    }

    /// 上游 `almaMade(p)` = `p.Name == "magpie"`（区分 magpie 自建的 provider 与用户自己的预设 `Magpie`）。
    pub fn is_made_by_magpie(&self) -> bool {
        self.name == ALMA_PRESET_ID
    }
}

fn same_host_port(a: &str, b: &str) -> bool {
    let ua = reqwest::Url::parse(a);
    let ub = reqwest::Url::parse(b);
    match (ua, ub) {
        (Ok(x), Ok(y)) => {
            let ha = x.host_str().unwrap_or("").to_ascii_lowercase();
            let hb = y.host_str().unwrap_or("").to_ascii_lowercase();
            ha == hb && x.port_or_known_default() == y.port_or_known_default()
        }
        _ => false,
    }
}

/// 上游 `almaUserFirst` 之外的默认合并策略参数（可通过计划 `user_first_keys` 覆盖）。
fn default_user_first_keys() -> Vec<String> {
    vec!["tools".to_string()]
}

fn normalize_models_known(spec_models: Option<&Value>) -> (Vec<String>, Vec<Value>) {
    let mut ids = Vec::new();
    let mut known = Vec::new();
    if let Some(arr) = spec_models.and_then(Value::as_array) {
        for item in arr {
            let (id, name) = if let Some(s) = item.as_str() {
                (s.to_string(), s.to_string())
            } else if let Some(obj) = item.as_object() {
                let id = obj.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                let name = obj.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
                (id, name)
            } else {
                continue;
            };
            if !id.is_empty() && !ids.contains(&id) {
                ids.push(id.clone());
                known.push(json!({
                    "id": id,
                    "name": name,
                    "capabilityOverrides": { "functionCalling": true },
                }));
            }
        }
    }
    (ids, known)
}

/// 上游 `almaWithOverrides`：保留用户在 `availableModels` 中的覆盖项；`user_first_keys` 中的字段若用户已设置则保留用户值。
pub fn merge_available_models_overrides(
    provider: &AlmaProvider,
    desired_known: &[Value],
    user_first_keys: &[String],
) -> Vec<Value> {
    desired_known
        .iter()
        .map(|k| {
            let mut kk = k.clone();
            let kid = kk.get("id").cloned().unwrap_or(Value::Null);
            let existing = provider.known.iter().find(|o| o.get("id") == Some(&kid));
            let mut merged = Map::new();
            if let Some(o) = existing {
                if let Some(over) = o.get("capabilityOverrides").and_then(Value::as_object) {
                    for (ok, ov) in over {
                        merged.insert(ok.clone(), ov.clone());
                    }
                }
            }
            if let Some(mine) = k.get("capabilityOverrides").and_then(Value::as_object) {
                for (mk, mv) in mine {
                    if user_first_keys.contains(mk)
                        && existing
                            .and_then(|o| o.get("capabilityOverrides"))
                            .and_then(|m| m.get(mk))
                            .is_some()
                    {
                        continue;
                    }
                    merged.insert(mk.clone(), mv.clone());
                }
            }
            if let Some(obj) = kk.as_object_mut() {
                obj.insert("capabilityOverrides".into(), Value::Object(merged));
            }
            kk
        })
        .collect()
}

fn same_models(p: &AlmaProvider, ids: &[String], known: &[Value], user_first: &[String]) -> bool {
    if &p.models != ids {
        return false;
    }
    let expected_known = merge_available_models_overrides(p, known, user_first);
    if p.known.len() != expected_known.len() {
        return false;
    }
    for (a, b) in p.known.iter().zip(expected_known.iter()) {
        if a.get("id") != b.get("id") || a.get("name") != b.get("name") {
            return false;
        }
    }
    true
}

/// 本地运行 API 通道（支持 `runtime = "alma"` 与 `runtime = "shelley"`）。
pub struct LocalApiChannel {
    transport: Arc<dyn HttpTransport>,
    state_dir: PathBuf,
    shelley_sockets_override: Option<Vec<PathBuf>>,
    alma_base_url_override: Option<String>,
    io_mutex: Mutex<()>,
}

impl LocalApiChannel {
    pub fn new(transport: Arc<dyn HttpTransport>, state_dir: impl Into<PathBuf>) -> Self {
        Self {
            transport,
            state_dir: state_dir.into(),
            shelley_sockets_override: None,
            alma_base_url_override: None,
            io_mutex: Mutex::new(()),
        }
    }

    pub fn with_default_transport(state_dir: impl Into<PathBuf>) -> Self {
        Self::new(Arc::new(LoopbackHttpTransport::new()), state_dir)
    }

    /// 指定测试/显式配置使用的 Shelley socket 列表（避免测试中误触本机真实 Shelley）。
    pub fn with_shelley_sockets(mut self, sockets: Vec<PathBuf>) -> Self {
        self.shelley_sockets_override = Some(sockets);
        self
    }

    pub fn with_alma_base_url(mut self, base_url: &str) -> Self {
        self.alma_base_url_override = Some(base_url.to_string());
        self
    }

    fn shelley_candidates(&self) -> Vec<PathBuf> {
        self.shelley_sockets_override
            .clone()
            .unwrap_or_else(shelley_production_candidates)
    }

    // ---------- 本地 stash 持久化（对应上游 `stashShared()` 的 map[string]string） ----------

    fn stash_file(&self) -> PathBuf {
        self.state_dir.join("fusion_local_api_stash.json")
    }

    pub fn read_stash(&self) -> BTreeMap<String, String> {
        let p = self.stash_file();
        std::fs::read(&p)
            .ok()
            .and_then(|b| serde_json::from_slice::<BTreeMap<String, String>>(&b).ok())
            .unwrap_or_default()
    }

    fn write_stash(&self, stash: &BTreeMap<String, String>) -> Result<(), BackendError> {
        let bytes = serde_json::to_vec_pretty(stash)
            .map_err(|e| BackendError::new("stash_serialize_error", e.to_string()))?;
        write_marker_file_atomic(&self.stash_file(), &bytes)
    }

    fn set_stash_key(&self, key: &str, val: Option<&str>) -> Result<(), BackendError> {
        let mut s = self.read_stash();
        match val {
            Some(v) => {
                s.insert(key.to_string(), v.to_string());
            }
            None => {
                s.remove(key);
            }
        }
        self.write_stash(&s)
    }

    // ---------- Alma 请求与操作辅助 ----------

    fn alma_base_from_plan(&self, plan: &ConnectPlan) -> Result<String, BackendError> {
        let raw = self
            .alma_base_url_override
            .as_deref()
            .or_else(|| plan.spec.get("alma_base_url").and_then(Value::as_str))
            .unwrap_or(ALMA_DEFAULT_BASE_URL);
        ensure_loopback_http_base_url(raw)
    }

    fn alma_health_ok(&self, base_url: &str) -> bool {
        match self.transport.send("GET", base_url, "/api/health", None, ALMA_TIMEOUT) {
            Ok(r) if r.status == 200 => r
                .body
                .get("status")
                .and_then(Value::as_str)
                .map(|s| !s.is_empty())
                .unwrap_or(false),
            _ => false,
        }
    }

    fn alma_get_providers(&self, base_url: &str) -> Result<Vec<AlmaProvider>, BackendError> {
        let r = self
            .transport
            .send("GET", base_url, "/api/providers", None, ALMA_TIMEOUT)
            .map_err(|f| {
                if f.is_connect_down {
                    BackendError::new("target_not_running", ERR_ALMA_DOWN)
                } else {
                    BackendError::new("transport_error", f.message)
                }
            })?;
        if r.status != 200 {
            return Err(BackendError::new("api_status_error", format!("Alma GET /api/providers 返回 HTTP {}", r.status)));
        }
        let arr = r
            .body
            .as_array()
            .ok_or_else(|| BackendError::new("api_shape", "Alma /api/providers 响应不是数组"))?;
        Ok(arr.iter().filter_map(AlmaProvider::from_json).collect())
    }

    fn alma_ours(&self, base: &str, gw_v1: &str) -> bool {
        let b = base.trim_end_matches('/').to_ascii_lowercase();
        let g = gw_v1.trim_end_matches('/').to_ascii_lowercase();
        b == g
    }

    /// 上游 `s.magpie(ps)`（`alma.go` 第 502–515 行两趟匹配）。
    fn alma_find_magpie<'a>(&self, ps: &'a [AlmaProvider], gw_v1: &str) -> Option<&'a AlmaProvider> {
        // Pass 1: name == "magpie" 且 type 为 openai/custom 且指向本网关
        if let Some(p) = ps.iter().find(|p| {
            p.name == ALMA_PRESET_ID
                && (p.provider_type == "openai" || p.provider_type == "custom")
                && self.alma_ours(&p.base_url, gw_v1)
        }) {
            return Some(p);
        }
        // Pass 2: 用户自己的 Magpie 预设或其它指向本网关 host:port 的 provider
        ps.iter().find(|p| {
            (p.provider_type == "openai" || p.provider_type == "custom")
                && !p.base_url.is_empty()
                && same_host_port(&p.base_url, gw_v1)
        })
    }

    fn alma_settings_get(&self, base_url: &str) -> Result<Value, BackendError> {
        let r = self
            .transport
            .send("GET", base_url, "/api/settings", None, ALMA_TIMEOUT)
            .map_err(|f| {
                if f.is_connect_down {
                    BackendError::new("target_not_running", ERR_ALMA_DOWN)
                } else {
                    BackendError::new("transport_error", f.message)
                }
            })?;
        if r.status != 200 {
            return Err(BackendError::new("api_status_error", format!("Alma GET /api/settings 返回 HTTP {}", r.status)));
        }
        if r.body.is_null() {
            return Ok(json!({}));
        }
        if !r.body.is_object() {
            return Err(BackendError::new("api_shape", "Alma /api/settings 响应不是对象"));
        }
        Ok(r.body)
    }

    fn alma_settings_put(&self, base_url: &str, settings: &Value, secret: &str) -> Result<(), BackendError> {
        let r = self
            .transport
            .send("PUT", base_url, "/api/settings", Some(settings), ALMA_TIMEOUT)
            .map_err(|f| {
                BackendError::with_secret_masked("transport_error", &f.message, &[secret])
            })?;
        if !(200..300).contains(&r.status) {
            return Err(BackendError::new(
                "api_status_error",
                format!("Alma PUT /api/settings 返回 HTTP {}", r.status),
            ));
        }
        Ok(())
    }

    fn alma_set_default_model(&self, base_url: &str, want: &str, secret: &str) -> Result<(), BackendError> {
        let mut m = self.alma_settings_get(base_url)?;
        let cur = m
            .get("chat")
            .and_then(|c| c.get("defaultModel"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if cur == want {
            return Ok(());
        }
        {
            let obj = m.as_object_mut().unwrap();
            let chat = obj.entry("chat".to_string()).or_insert_with(|| json!({}));
            if !chat.is_object() {
                *chat = json!({});
            }
            chat.as_object_mut().unwrap().insert("defaultModel".into(), json!(want));
        }
        self.alma_settings_put(base_url, &m, secret)
    }

    fn alma_put_models(
        &self,
        base_url: &str,
        p: &AlmaProvider,
        ids: &[String],
        known: &[Value],
        user_first: &[String],
        secret: &str,
    ) -> Result<(), BackendError> {
        let avail = merge_available_models_overrides(p, known, user_first);
        let body = json!({ "models": ids, "availableModels": avail });
        let path = format!("/api/providers/{}/models", percent_encode_path_segment(&p.id));
        let r = self
            .transport
            .send("PUT", base_url, &path, Some(&body), ALMA_TIMEOUT)
            .map_err(|f| BackendError::with_secret_masked("transport_error", &f.message, &[secret]))?;
        if !(200..300).contains(&r.status) {
            return Err(BackendError::new(
                "api_status_error",
                format!("Alma PUT /api/providers/{}/models 返回 HTTP {}", p.id, r.status),
            ));
        }
        Ok(())
    }

    /// 上游 `wire()`（`alma.go` 第 826–868 行）：保证 Alma 有指向本网关的启用 provider 和模型列表，返回 `(pid, was_off)`。
    fn alma_wire(
        &self,
        base_url: &str,
        gw_v1: &str,
        api_key: &str,
        ids: &[String],
        known: &[Value],
        user_first: &[String],
    ) -> Result<(String, bool), BackendError> {
        let mut was_off = false;
        let ps = self.alma_get_providers(base_url)?;
        let found = self.alma_find_magpie(&ps, gw_v1).cloned();

        let pid: String = match found {
            None => {
                let mut body = json!({
                    "name": ALMA_PRESET_ID,
                    "type": "openai",
                    "apiKey": api_key,
                    "baseURL": gw_v1,
                    "enabled": true,
                    "icon": ALMA_PRESET_ID,
                });
                // 若已有 provider 占用 `magpie` id（如用户自己在别地址的 Magpie 预设），不强行指定 id，让 Alma 分配新 id
                if !ps.iter().any(|o| o.id == ALMA_PRESET_ID) {
                    body.as_object_mut().unwrap().insert("id".into(), json!(ALMA_PRESET_ID));
                }
                let r = self
                    .transport
                    .send("POST", base_url, "/api/providers", Some(&body), ALMA_TIMEOUT)
                    .map_err(|f| {
                        if f.is_connect_down {
                            BackendError::new("target_not_running", ERR_ALMA_DOWN)
                        } else {
                            BackendError::with_secret_masked("transport_error", &f.message, &[api_key])
                        }
                    })?;
                if !(200..300).contains(&r.status) {
                    return Err(BackendError::new(
                        "api_status_error",
                        format!("Alma POST /api/providers 返回 HTTP {}", r.status),
                    ));
                }
                let mut made = AlmaProvider::from_json(&r.body);
                if made.as_ref().map(|m| m.id.is_empty()).unwrap_or(true) {
                    // 上游兜底：POST 响应未带完整 provider 时重新读取列表找 magpie
                    let ps2 = self.alma_get_providers(base_url)?;
                    made = self.alma_find_magpie(&ps2, gw_v1).cloned();
                    if made.is_none() {
                        // 兜底再按本次创建的 baseURL 匹配刚建的项（兼容自定义代理前缀）
                        made = ps2.into_iter().rev().find(|p| p.is_made_by_magpie() && !p.base_url.is_empty());
                    }
                }
                let made = made.ok_or_else(|| BackendError::new("wire_failed", "Alma didn't keep magpie's provider"))?;
                // 新 provider 创建后确保模型列表同步（POST 可能未带模型）
                if !made.models.is_empty() || !ids.is_empty() {
                    self.alma_put_models(base_url, &made, ids, known, user_first, api_key)?;
                }
                made.id
            }
            Some(mut p) => {
                let target_base = gw_v1.trim_end_matches('/').to_string();
                if p.base_url.trim_end_matches('/') != target_base || !p.enabled {
                    if !p.enabled && !p.is_made_by_magpie() {
                        // 用户自己的 Magpie 先前是关闭的：记录 alma.wasoff 供 off 时关回（`alma.go` 第 858–861 行）
                        self.set_stash_key(STASH_ALMA_WAS_OFF, Some(&p.id))?;
                        was_off = true;
                    }
                    // repoint：先 PUT baseURL/apiKey/enabled，再立即重放 putModels（因为 Alma 改 baseURL 会清空模型）
                    let repoint_body = json!({
                        "baseURL": target_base,
                        "apiKey": api_key,
                        "enabled": true,
                    });
                    let put_path = format!("/api/providers/{}", percent_encode_path_segment(&p.id));
                    let rr = self
                        .transport
                        .send("PUT", base_url, &put_path, Some(&repoint_body), ALMA_TIMEOUT)
                        .map_err(|f| BackendError::with_secret_masked("transport_error", &f.message, &[api_key]))?;
                    if !(200..300).contains(&rr.status) {
                        return Err(BackendError::new(
                            "api_status_error",
                            format!("Alma repoint PUT 返回 HTTP {}", rr.status),
                        ));
                    }
                    p.base_url = target_base;
                    p.api_key = api_key.to_string();
                    p.enabled = true;
                    self.alma_put_models(base_url, &p, ids, known, user_first, api_key)?;
                } else {
                    // keyed：仅更新 apiKey 时只发 {"apiKey": ...}，绝不带 baseURL（上游注释：带了会让 Alma 丢模型）
                    if p.api_key != api_key && !api_key.is_empty() {
                        let put_path = format!("/api/providers/{}", percent_encode_path_segment(&p.id));
                        let body = json!({ "apiKey": api_key });
                        let rr = self
                            .transport
                            .send("PUT", base_url, &put_path, Some(&body), ALMA_TIMEOUT)
                            .map_err(|f| BackendError::with_secret_masked("transport_error", &f.message, &[api_key]))?;
                        if !(200..300).contains(&rr.status) {
                            return Err(BackendError::new("api_status_error", format!("Alma keyed PUT 返回 HTTP {}", rr.status)));
                        }
                        p.api_key = api_key.to_string();
                    }
                    // syncModels：模型集合未变则跳过 PUT（幂等）
                    if !same_models(&p, ids, known, user_first) {
                        self.alma_put_models(base_url, &p, ids, known, user_first, api_key)?;
                    }
                }
                p.id
            }
        };
        Ok((pid, was_off))
    }

    /// 上游 `off()`（`alma.go` 第 1110–1179 行）：把默认/图像/嵌入模型若属于 magpie 清回，自建 provider 删除，用户预设保留并按 `wasoff` 关回。
    fn alma_off(&self, base_url: &str, gw_v1: &str) -> Result<String, BackendError> {
        let mut m = self.alma_settings_get(base_url)?;
        let ps = self.alma_get_providers(base_url)?;
        let p = match self.alma_find_magpie(&ps, gw_v1).cloned() {
            Some(p) => p,
            None => return Ok("Alma 中已无本通道关联的 provider（已处于关闭状态）".into()),
        };

        let mut settings_changed = false;
        let belongs_to_p = |v: &str| v.split_once(':').map(|(prefix, _)| prefix == p.id).unwrap_or(false);
        if let Some(obj) = m.as_object_mut() {
            if let Some(chat) = obj.get_mut("chat").and_then(Value::as_object_mut) {
                if let Some(dm) = chat.get("defaultModel").and_then(Value::as_str) {
                    if belongs_to_p(dm) {
                        chat.insert("defaultModel".into(), json!(""));
                        settings_changed = true;
                    }
                }
            }
            if let Some(ig) = obj.get_mut("imageGen").and_then(Value::as_object_mut) {
                if let Some(im) = ig.get("model").and_then(Value::as_str) {
                    if belongs_to_p(im) {
                        ig.insert("model".into(), json!(""));
                        settings_changed = true;
                    }
                }
            }
            if let Some(mem) = obj.get_mut("memory").and_then(Value::as_object_mut) {
                if let Some(em) = mem.get("embeddingModel").and_then(Value::as_str) {
                    if belongs_to_p(em) {
                        mem.insert("embeddingModel".into(), json!(""));
                        settings_changed = true;
                    }
                }
            }
        }
        if settings_changed {
            self.alma_settings_put(base_url, &m, "")?;
        }

        let was_off_id = self.read_stash().get(STASH_ALMA_WAS_OFF).cloned();
        if !p.is_made_by_magpie() {
            // 用户自己的 Magpie 预设：保留 provider 不删；仅当先前是我们替它打开（alma.wasoff）时关回 enabled:false
            if was_off_id.as_deref() == Some(p.id.as_str()) {
                let path = format!("/api/providers/{}", percent_encode_path_segment(&p.id));
                let r = self
                    .transport
                    .send("PUT", base_url, &path, Some(&json!({ "enabled": false })), ALMA_TIMEOUT)
                    .map_err(|f| BackendError::new("transport_error", f.message))?;
                if !(200..300).contains(&r.status) {
                    return Err(BackendError::new("api_status_error", format!("关闭用户预设 provider 失败 HTTP {}", r.status)));
                }
                self.set_stash_key(STASH_ALMA_WAS_OFF, None)?;
            }
            Ok(format!("已保留用户自己的 Alma Magpie provider（id={}）未删除，并清理了引用它的默认/图像/嵌入模型设置", p.id))
        } else {
            // magpie 自建的 provider（name == "magpie"）：从 Alma 删除
            let path = format!("/api/providers/{}", percent_encode_path_segment(&p.id));
            let r = self
                .transport
                .send("DELETE", base_url, &path, None, ALMA_TIMEOUT)
                .map_err(|f| BackendError::new("transport_error", f.message))?;
            if !(200..300).contains(&r.status) && r.status != 404 {
                return Err(BackendError::new("api_status_error", format!("Alma DELETE /api/providers/{} 返回 HTTP {}", p.id, r.status)));
            }
            self.set_stash_key(STASH_ALMA_WAS_OFF, None)?;
            Ok(format!("已清理引用 magpie 的默认/图像/嵌入模型并删除自建 provider（id={}）", p.id))
        }
    }

    // ---------- Shelley 请求与操作辅助 ----------

    /// 找到第一个应答 Shelley 的 socket 路径并返回其 unix:// authority（上游 `shelleyCall` 依次尝试 `shelleySockets`）。
    fn shelley_find_socket(&self) -> Result<String, BackendError> {
        let cands = self.shelley_candidates();
        for sock in &cands {
            let auth = unix_authority(sock);
            if let Ok(r) = self.transport.send("GET", &auth, "/api/custom-models", None, SHELLEY_TIMEOUT) {
                if r.status == 200 {
                    return Ok(auth);
                }
            }
        }
        Err(BackendError::new("target_not_running", ERR_SHELLEY_DOWN))
    }

    fn shelley_call(&self, auth: &str, method: &str, path: &str, body: Option<&Value>, api_key: &str) -> Result<Value, BackendError> {
        let r = self
            .transport
            .send(method, auth, path, body, SHELLEY_TIMEOUT)
            .map_err(|f| {
                if f.is_connect_down {
                    BackendError::new("target_not_running", ERR_SHELLEY_DOWN)
                } else {
                    BackendError::with_secret_masked("transport_error", &f.message, &[api_key])
                }
            })?;
        if !(200..300).contains(&r.status) {
            return Err(BackendError::new(
                "api_status_error",
                format!("Shelley {method} {path} 返回 HTTP {}", r.status),
            ));
        }
        Ok(r.body)
    }

    fn shelley_default_profile(&self, auth: &str) -> Result<Value, BackendError> {
        let ps = self.shelley_call(auth, "GET", "/api/profiles", None, "")?;
        let arr = ps
            .as_array()
            .ok_or_else(|| BackendError::new("api_shape", "Shelley /api/profiles 响应不是数组"))?;
        arr.iter()
            .find(|p| p.get("default").and_then(Value::as_bool) == Some(true))
            .cloned()
            .ok_or_else(|| BackendError::new("no_default_profile", "Shelley has no default profile"))
    }

    fn shelley_put_default_profile(&self, auth: &str, profile: &Value) -> Result<(), BackendError> {
        let name = profile.get("name").and_then(Value::as_str).unwrap_or("");
        let path = format!("/api/profiles/{}", percent_encode_path_segment(name));
        self.shelley_call(auth, "PUT", &path, Some(profile), "")?;
        Ok(())
    }

    fn shelley_custom_models(&self, auth: &str) -> Result<Vec<Value>, BackendError> {
        let v = self.shelley_call(auth, "GET", "/api/custom-models", None, "")?;
        Ok(v.as_array().cloned().unwrap_or_default())
    }

    fn shelley_ours_ids(&self) -> Vec<String> {
        self.read_stash()
            .get(STASH_SHELLEY_MODELS)
            .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
            .unwrap_or_default()
    }

    fn shelley_keep_ours(&self, ids: &[String]) -> Result<(), BackendError> {
        if ids.is_empty() {
            self.set_stash_key(STASH_SHELLEY_MODELS, None)
        } else {
            let s = serde_json::to_string(ids).unwrap_or_else(|_| "[]".into());
            self.set_stash_key(STASH_SHELLEY_MODELS, Some(&s))
        }
    }

    /// 上游 `shelleyOff`（`shelley.go` 第 353–387 行）：恢复默认 profile 的原模型与 thinking_level，删除管理的 custom-models。
    fn shelley_off(&self, auth: &str) -> Result<Vec<String>, BackendError> {
        let mut details = Vec::new();
        let p = self.shelley_default_profile(auth)?;
        let ms = self.shelley_custom_models(auth)?;
        let ours_ids = self.shelley_ours_ids();
        let mine: Vec<&Value> = ms
            .iter()
            .filter(|m| {
                m.get("model_id")
                    .or_else(|| m.get("id"))
                    .and_then(Value::as_str)
                    .map(|id| ours_ids.iter().any(|o| o == id))
                    .unwrap_or(false)
            })
            .collect();

        let cur_model = p.get("model").and_then(Value::as_str).unwrap_or("").to_string();
        let on_mine = mine.iter().any(|m| {
            m.get("model_id").or_else(|| m.get("id")).and_then(Value::as_str) == Some(cur_model.as_str())
        });

        let mut updated = p.clone();
        let mut changed = false;
        if on_mine {
            let was_str = self.read_stash().get(STASH_SHELLEY_DEFAULT).cloned();
            let was: Option<Value> = was_str.and_then(|s| serde_json::from_str(&s).ok());
            let target_model = was
                .as_ref()
                .and_then(|w| w.get("model"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let resolved_model = if !target_model.is_empty() {
                // 上游 `shelleyReady`：原模型若已不存在或 `ready == false` 则置空（交给服务器默认）
                self.shelley_model_ready(auth, &target_model)
            } else {
                true
            };
            let next_model = if resolved_model { target_model } else { String::new() };
            updated["model"] = json!(next_model);
            changed = true;
            let cur_tl = updated.get("thinking_level").and_then(Value::as_str).unwrap_or("").to_string();
            if cur_tl.is_empty() {
                if let Some(tl) = was.as_ref().and_then(|w| w.get("thinking_level")).and_then(Value::as_str) {
                    if !tl.is_empty() {
                        updated["thinking_level"] = json!(tl);
                    }
                }
            }
        }

        if changed {
            self.shelley_put_default_profile(auth, &updated)?;
            details.push(format!("已将 Shelley 默认 profile 的 model 从 {cur_model} 恢复原设置"));
        }

        for m in &mine {
            let id = m.get("model_id").or_else(|| m.get("id")).and_then(Value::as_str).unwrap_or("");
            if !id.is_empty() {
                let path = format!("/api/custom-models/{}", percent_encode_path_segment(id));
                self.shelley_call(auth, "DELETE", &path, None, "")?;
            }
        }
        details.push(format!("已删除 {} 个 magpie 自建的 Shelley 自定义模型", mine.len()));

        let mut st = self.read_stash();
        st.remove(STASH_SHELLEY_MODELS);
        st.remove(STASH_SHELLEY_DEFAULT);
        st.remove(STASH_SHELLEY_TAKE_OUT);
        self.write_stash(&st)?;
        Ok(details)
    }

    fn shelley_model_ready(&self, auth: &str, model_id: &str) -> bool {
        match self.shelley_call(auth, "GET", "/api/models", None, "") {
            Ok(v) => {
                let arr = v.as_array();
                match arr {
                    None => true,
                    Some(list) => list
                        .iter()
                        .find(|m| m.get("id").and_then(Value::as_str) == Some(model_id))
                        .map(|m| m.get("ready").and_then(Value::as_bool).unwrap_or(true))
                        .unwrap_or(false), // 找到 id 且 ready=true 才可；若列表非空但找不到该 id 视为不可用
                }
            }
            Err(_) => true, // 上游注释：读不到列表（Not known）按 ready 处理，由 Shelley 自己拒绝不可用模型
        }
    }

    /// 待目标应用恢复运行后执行延迟清理（消费 `alma.takeout` 或 `shelley.takeout` 标记）。
    pub fn sync_pending_cleanup(&self, alma_gw_v1_hint: Option<&str>) -> Result<bool, BackendError> {
        let _guard = self.io_mutex.lock().unwrap_or_else(|e| e.into_inner());
        let mut did = false;
        let stash = self.read_stash();
        if stash.get(STASH_ALMA_TAKE_OUT).map(|s| s.as_str()) == Some("1") {
            let base = self
                .alma_base_url_override
                .as_deref()
                .unwrap_or(ALMA_DEFAULT_BASE_URL);
            let base = ensure_loopback_http_base_url(base)?;
            if self.alma_health_ok(&base) {
                let gw_v1 = alma_gw_v1_hint.unwrap_or("http://127.0.0.1:3425/v1");
                self.alma_off(&base, gw_v1)?;
                self.set_stash_key(STASH_ALMA_TAKE_OUT, None)?;
                did = true;
            }
        }
        let stash2 = self.read_stash();
        if stash2.get(STASH_SHELLEY_TAKE_OUT).map(|s| s.as_str()) == Some("1") {
            if let Ok(auth) = self.shelley_find_socket() {
                self.shelley_off(&auth)?;
                did = true;
            }
        }
        Ok(did)
    }
}

impl AgentAdapterBackend for LocalApiChannel {
    fn channel_kind(&self) -> ChannelKind {
        ChannelKind::LocalApi
    }

    fn dry_run(&self, plan: &ConnectPlan) -> Result<DryRunPlan, BackendError> {
        if plan.channel_kind != ChannelKind::LocalApi {
            return Err(BackendError::new("channel_mismatch", "本地 API 通道收到非 local_api 计划"));
        }
        let runtime = plan.spec.get("runtime").and_then(Value::as_str).unwrap_or("alma");
        match runtime {
            "alma" => {
                let base_url = self.alma_base_from_plan(plan)?;
                // 预检参数合法性与当前状态（纯 GET，不写任何外部状态）
                let api_key = plan.spec.get("api_key").and_then(Value::as_str).unwrap_or("");
                let gw_v1 = plan
                    .spec
                    .get("gateway_v1_base")
                    .and_then(Value::as_str)
                    .unwrap_or("http://127.0.0.1:3425/v1")
                    .trim_end_matches('/')
                    .to_string();
                if !gw_v1.starts_with("http://") && !gw_v1.starts_with("https://") {
                    return Err(BackendError::new("bad_gw_v1", "gateway_v1_base 必须以 http:// 或 https:// 开头"));
                }
                match self.alma_get_providers(&base_url) {
                    Ok(ps) => {
                        let found = self.alma_find_magpie(&ps, &gw_v1);
                        // 计算摘要时剥离 apiKey 字段，避免密钥哈希信息泄露
                        let mut safe_ps: Vec<Value> = Vec::new();
                        for p in &ps {
                            let mut j = p.to_json();
                            if let Some(o) = j.as_object_mut() {
                                o.remove("apiKey");
                            }
                            safe_ps.push(j);
                        }
                        let summary = json!({
                            "runtime": "alma",
                            "reachable": self.alma_health_ok(&base_url),
                            "will_create_provider": found.is_none(),
                            "will_reuse_existing_provider": found.is_some(),
                            "existing_provider_was_disabled": found.map(|p| !p.enabled).unwrap_or(false),
                            "provider_count": ps.len(),
                            "api_key_supplied_nonempty": !api_key.is_empty(),
                            "gateway_v1": gw_v1,
                        });
                        Ok(DryRunPlan {
                            plan_digest: plan_digest(plan),
                            pre_state_digest: canonical_json_sha256(&json!(safe_ps)),
                            summary,
                        })
                    }
                    Err(e) if e.code == "target_not_running" => {
                        Ok(DryRunPlan {
                            plan_digest: plan_digest(plan),
                            pre_state_digest: canonical_json_sha256(&json!({"reachable": false, "runtime": "alma"})),
                            summary: json!({
                                "runtime": "alma",
                                "reachable": false,
                                "note": ERR_ALMA_DOWN,
                                "upstream_rule": "Alma not running is no error in read-only probes; apply 需要 Alma 运行",
                            }),
                        })
                    }
                    Err(e) => Err(e),
                }
            }
            "shelley" => {
                match self.shelley_find_socket() {
                    Ok(auth) => {
                        let ms = self.shelley_custom_models(&auth).unwrap_or_default();
                        let prof = self.shelley_default_profile(&auth).ok();
                        let summary = json!({
                            "runtime": "shelley",
                            "reachable": true,
                            "active_socket": auth,
                            "existing_custom_models_count": ms.len(),
                            "default_profile_model": prof.as_ref().and_then(|p| p.get("model")).cloned().unwrap_or(Value::Null),
                        });
                        Ok(DryRunPlan {
                            plan_digest: plan_digest(plan),
                            pre_state_digest: canonical_json_sha256(&json!({"ms_count": ms.len(), "prof": prof})),
                            summary,
                        })
                    }
                    Err(e) if e.code == "target_not_running" => Ok(DryRunPlan {
                        plan_digest: plan_digest(plan),
                        pre_state_digest: canonical_json_sha256(&json!({"reachable": false, "runtime": "shelley"})),
                        summary: json!({
                            "runtime": "shelley",
                            "reachable": false,
                            "note": ERR_SHELLEY_DOWN,
                        }),
                    }),
                    Err(e) => Err(e),
                }
            }
            other => Err(BackendError::new(
                "unknown_runtime",
                format!("不支持的 runtime `{other}`，仅支持 `\"alma\"` 或 `\"shelley\"`"),
            )),
        }
    }

    fn apply(&self, plan: &ConnectPlan, dry_run: &DryRunPlan) -> Result<ApplyReceipt, BackendError> {
        let _guard = self.io_mutex.lock().unwrap_or_else(|e| e.into_inner());
        if dry_run.plan_digest != plan_digest(plan) {
            return Err(BackendError::new("dry_run_plan_mismatch", "DryRunPlan 与当前 ConnectPlan 摘要不符"));
        }
        let runtime = plan.spec.get("runtime").and_then(Value::as_str).unwrap_or("alma");
        match runtime {
            "alma" => {
                let base_url = self.alma_base_from_plan(plan)?;
                if !self.alma_health_ok(&base_url) {
                    return Err(BackendError::new("target_not_running", ERR_ALMA_DOWN));
                }
                let api_key = plan
                    .spec
                    .get("api_key")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| BackendError::new("missing_api_key", "Alma 计划需要非空 spec.api_key"))?
                    .to_string();
                let gw_v1 = plan
                    .spec
                    .get("gateway_v1_base")
                    .and_then(Value::as_str)
                    .unwrap_or("http://127.0.0.1:3425/v1")
                    .trim_end_matches('/')
                    .to_string();
                let model_ref = plan
                    .spec
                    .get("model_ref")
                    .or_else(|| plan.spec.get("model"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let (mut ids, mut known) = normalize_models_known(plan.spec.get("models"));
                if ids.is_empty() && !model_ref.is_empty() {
                    ids = vec![model_ref.clone()];
                    known = vec![json!({"id": model_ref, "name": model_ref, "capabilityOverrides": {"functionCalling": true}})];
                }
                if ids.is_empty() {
                    return Err(BackendError::new("empty_models", "Alma 计划需指定非空 model_ref 或 models 列表"));
                }
                let user_first: Vec<String> = plan
                    .spec
                    .get("user_first_keys")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(Value::as_str).map(String::from).collect())
                    .unwrap_or_else(default_user_first_keys);

                let (pid, was_off) = self.alma_wire(&base_url, &gw_v1, &api_key, &ids, &known, &user_first)?;
                let set_default = plan.spec.get("set_default").and_then(Value::as_bool).unwrap_or(!model_ref.is_empty());
                let mut default_model_set = String::new();
                if set_default && !model_ref.is_empty() {
                    default_model_set = format!("{pid}:{model_ref}");
                    self.alma_set_default_model(&base_url, &default_model_set, &api_key)?;
                }
                // 可选 imageGen.model 设置（对齐 `setImage`：用户已选非本 provider 的模型时不覆盖）
                if let Some(img) = plan.spec.get("image_model").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    let mut m = self.alma_settings_get(&base_url)?;
                    let cur = m
                        .get("imageGen")
                        .and_then(|ig| ig.get("model"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let want = format!("{pid}:{img}");
                    let user_owns_other = !cur.is_empty() && !cur.starts_with(&format!("{pid}:"));
                    if cur != want && !user_owns_other {
                        if let Some(ig) = m.get_mut("imageGen").and_then(Value::as_object_mut) {
                            ig.insert("model".into(), json!(want));
                        } else if let Some(obj) = m.as_object_mut() {
                            obj.insert("imageGen".into(), json!({"model": want}));
                        }
                        self.alma_settings_put(&base_url, &m, &api_key)?;
                    }
                }

                Ok(ApplyReceipt {
                    receipt_id: format!("rcpt-api-{}", uuid::Uuid::new_v4().simple()),
                    channel_kind: ChannelKind::LocalApi,
                    plan_digest: dry_run.plan_digest.clone(),
                    snapshot: None, // 本地运行 API 采用上游外科式 off() 逆操作恢复，不用静态快照覆盖用户并发修改
                    outcome: json!({
                        "runtime": "alma",
                        "base_url": base_url,
                        "provider_id": pid,
                        "was_off_recorded": was_off,
                        "default_model_set": default_model_set,
                    }),
                    restored: false,
                    created_at_unix_ms: now_unix_ms(),
                })
            }
            "shelley" => {
                let api_key = plan
                    .spec
                    .get("api_key")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let ref_name = plan
                    .spec
                    .get("model_ref")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| BackendError::new("missing_model_ref", "Shelley 计划需要非空 spec.model_ref"))?
                    .to_string();
                let gw_v1 = plan
                    .spec
                    .get("gateway_v1_base")
                    .and_then(Value::as_str)
                    .unwrap_or("http://127.0.0.1:3425/v1")
                    .trim_end_matches('/')
                    .to_string();

                let auth = self.shelley_find_socket()?;
                let mut p = self.shelley_default_profile(&auth)?;
                let ms = self.shelley_custom_models(&auth)?;

                // 找到或创建目标自定义模型（对齐 `shelleySet`：在 mine 里找 model_name == ref，否则 POST 创建）
                let existing_id = ms.iter().find_map(|m| {
                    if m.get("model_name").and_then(Value::as_str) == Some(ref_name.as_str()) {
                        m.get("model_id").or_else(|| m.get("id")).and_then(Value::as_str).map(String::from)
                    } else {
                        None
                    }
                });

                let mut body = json!({
                    "display_name": format!("{ref_name} (magpie)"),
                    "provider_type": "openai",
                    "endpoint": gw_v1,
                    "api_key": api_key,
                    "model_name": ref_name,
                });
                if let Some(r) = plan.spec.get("reasoning").and_then(Value::as_bool) {
                    body["reasoning_support"] = json!(if r { "yes" } else { "no" });
                }
                if let Some(im) = plan.spec.get("image_support").and_then(Value::as_bool) {
                    body["image_support"] = json!(if im { "yes" } else { "no" });
                }
                if let Some(mt) = plan.spec.get("max_tokens").and_then(Value::as_u64).filter(|n| *n > 0) {
                    body["max_tokens"] = json!(mt);
                }

                let model_id = match existing_id {
                    Some(id) => {
                        let path = format!("/api/custom-models/{}", percent_encode_path_segment(&id));
                        self.shelley_call(&auth, "PUT", &path, Some(&body), &api_key)?;
                        id
                    }
                    None => {
                        let made = self.shelley_call(&auth, "POST", "/api/custom-models", Some(&body), &api_key)?;
                        made.get("model_id")
                            .or_else(|| made.get("id"))
                            .and_then(Value::as_str)
                            .map(String::from)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| BackendError::new("shelley_no_id", "Shelley made the model but gave no id for it"))?
                    }
                };

                let mut ours = self.shelley_ours_ids();
                if !ours.contains(&model_id) {
                    ours.push(model_id.clone());
                }
                self.shelley_keep_ours(&ours)?;

                // 首次接入前保存默认 profile 原 model / thinking_level（上游 shelleyWasKey，仅当 stash 中尚不存在时写入）
                let has_was = self.read_stash().contains_key(STASH_SHELLEY_DEFAULT);
                if !has_was {
                    let was = json!({
                        "model": p.get("model").and_then(Value::as_str).unwrap_or(""),
                        "thinking_level": p.get("thinking_level").and_then(Value::as_str).unwrap_or(""),
                    });
                    self.set_stash_key(STASH_SHELLEY_DEFAULT, Some(&was.to_string()))?;
                }

                p["model"] = json!(model_id);
                if plan.spec.get("reasoning").and_then(Value::as_bool) == Some(false) {
                    p["thinking_level"] = json!("");
                }
                self.shelley_put_default_profile(&auth, &p)?;

                Ok(ApplyReceipt {
                    receipt_id: format!("rcpt-shelley-{}", uuid::Uuid::new_v4().simple()),
                    channel_kind: ChannelKind::LocalApi,
                    plan_digest: dry_run.plan_digest.clone(),
                    snapshot: None,
                    outcome: json!({
                        "runtime": "shelley",
                        "model_id": model_id,
                        "socket_authority": auth,
                    }),
                    restored: false,
                    created_at_unix_ms: now_unix_ms(),
                })
            }
            other => Err(BackendError::new("unknown_runtime", format!("未知 runtime `{other}`"))),
        }
    }

    fn verify(&self, plan: &ConnectPlan, receipt: &ApplyReceipt) -> Result<VerifyReport, BackendError> {
        let _guard = self.io_mutex.lock().unwrap_or_else(|e| e.into_inner());
        let runtime = plan
            .spec
            .get("runtime")
            .and_then(Value::as_str)
            .or_else(|| receipt.outcome.get("runtime").and_then(Value::as_str))
            .unwrap_or("alma");
        match runtime {
            "alma" => {
                let base_url = match self.alma_base_from_plan(plan) {
                    Ok(b) => b,
                    Err(_) => receipt
                        .outcome
                        .get("base_url")
                        .and_then(Value::as_str)
                        .unwrap_or(ALMA_DEFAULT_BASE_URL)
                        .to_string(),
                };
                let gw_v1 = plan
                    .spec
                    .get("gateway_v1_base")
                    .and_then(Value::as_str)
                    .unwrap_or("http://127.0.0.1:3425/v1")
                    .trim_end_matches('/')
                    .to_string();
                let model_ref = plan
                    .spec
                    .get("model_ref")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let ps = match self.alma_get_providers(&base_url) {
                    Ok(ps) => ps,
                    Err(_) => {
                        return Ok(VerifyReport {
                            status: AddedStatus::Unknown { reason: UnknownReason::ProbeReadFailed },
                            checks_passed: Vec::new(),
                            checks_failed: vec![format!("无法读取 Alma 运行状态（{ERR_ALMA_DOWN}），请在目标应用确认")],
                        })
                    }
                };
                let p = self.alma_find_magpie(&ps, &gw_v1);
                match p {
                    Some(p) if p.enabled && (model_ref.is_empty() || p.models.iter().any(|m| m == &model_ref)) => {
                        let mut passed = vec![format!("Alma provider `{}` 已启用并指向网关", p.id)];
                        if !model_ref.is_empty() {
                            passed.push(format!("模型 `{model_ref}` 在 provider.models 列表中"));
                        }
                        Ok(VerifyReport { status: AddedStatus::Added, checks_passed: passed, checks_failed: Vec::new() })
                    }
                    Some(p) => Ok(VerifyReport {
                        status: AddedStatus::NotAdded,
                        checks_passed: Vec::new(),
                        checks_failed: vec![format!(
                            "找到 Alma provider `{}` 但 enabled={} 或目标模型 `{}` 未在列表中",
                            p.id, p.enabled, model_ref
                        )],
                    }),
                    None => Ok(VerifyReport {
                        status: AddedStatus::NotAdded,
                        checks_passed: Vec::new(),
                        checks_failed: vec!["Alma 当前 provider 列表中没有指向网关的 Magpie provider".into()],
                    }),
                }
            }
            "shelley" => {
                let model_id_hint = receipt
                    .outcome
                    .get("model_id")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let auth = match self.shelley_find_socket() {
                    Ok(a) => a,
                    Err(_) => {
                        return Ok(VerifyReport {
                            status: AddedStatus::Unknown { reason: UnknownReason::ProbeReadFailed },
                            checks_passed: Vec::new(),
                            checks_failed: vec![format!("Shelley 当前未响应（{ERR_SHELLEY_DOWN}），请在目标应用确认")],
                        });
                    }
                };
                let prof = match self.shelley_default_profile(&auth) {
                    Ok(p) => p,
                    Err(e) => {
                        return Ok(VerifyReport {
                            status: AddedStatus::Unknown { reason: UnknownReason::ProbeReadFailed },
                            checks_passed: Vec::new(),
                            checks_failed: vec![format!("读取 Shelley 默认 profile 失败：{}，请在目标应用确认", e.message)],
                        });
                    }
                };
                let cur_model = prof.get("model").and_then(Value::as_str).unwrap_or("");
                if !cur_model.is_empty() && (cur_model == model_id_hint || model_id_hint.is_empty() || self.shelley_ours_ids().contains(&cur_model.to_string())) {
                    Ok(VerifyReport {
                        status: AddedStatus::Added,
                        checks_passed: vec![format!("Shelley 默认 profile `model` 指向自定义模型 `{cur_model}`")],
                        checks_failed: Vec::new(),
                    })
                } else {
                    Ok(VerifyReport {
                        status: AddedStatus::NotAdded,
                        checks_passed: Vec::new(),
                        checks_failed: vec![format!("Shelley 默认 profile 当前 model=`{cur_model}`，未指向本次接入的自定义模型")],
                    })
                }
            }
            _ => Err(BackendError::new("unknown_runtime", "未知 runtime")),
        }
    }

    fn restore(&self, receipt: &mut ApplyReceipt) -> Result<RestoreReport, BackendError> {
        let _guard = self.io_mutex.lock().unwrap_or_else(|e| e.into_inner());
        if receipt.restored {
            return Ok(RestoreReport {
                restored: true,
                already_restored: true,
                manual_action_required: None,
                details: vec!["本地 API 通道此前已完成恢复（幂等跳过）".into()],
            });
        }
        let runtime = receipt.outcome.get("runtime").and_then(Value::as_str).unwrap_or("alma");
        match runtime {
            "alma" => {
                let base_url = receipt
                    .outcome
                    .get("base_url")
                    .and_then(Value::as_str)
                    .unwrap_or(ALMA_DEFAULT_BASE_URL)
                    .to_string();
                if !self.alma_health_ok(&base_url) {
                    // 上游 `alma.takeout`：Alma 未运行时标记延迟清理，绝不谎报外部已恢复
                    self.set_stash_key(STASH_ALMA_TAKE_OUT, Some("1"))?;
                    return Ok(RestoreReport {
                        restored: false,
                        already_restored: false,
                        manual_action_required: Some(
                            "Alma 当前未运行：已按上游 alma.takeout 记录延迟清理标记。待 Alma 启动后调用 sync_pending_cleanup() 自动清理，或在 Alma 的 Providers 设置中手动删除 Magpie 供应商并将默认模型改回。".into(),
                        ),
                        details: vec!["本地 alma.takeout=1 已持久化，外部 Alma 状态尚未改变（restored=false 如实反映）".into()],
                    });
                }
                let detail = self.alma_off(&base_url, "http://127.0.0.1:3425/v1")?;
                self.set_stash_key(STASH_ALMA_TAKE_OUT, None)?;
                receipt.restored = true;
                Ok(RestoreReport {
                    restored: true,
                    already_restored: false,
                    manual_action_required: None,
                    details: vec![detail],
                })
            }
            "shelley" => {
                match self.shelley_find_socket() {
                    Ok(auth) => {
                        let details = self.shelley_off(&auth)?;
                        receipt.restored = true;
                        Ok(RestoreReport {
                            restored: true,
                            already_restored: false,
                            manual_action_required: None,
                            details,
                        })
                    }
                    Err(_) => {
                        self.set_stash_key(STASH_SHELLEY_TAKE_OUT, Some("1"))?;
                        Ok(RestoreReport {
                            restored: false,
                            already_restored: false,
                            manual_action_required: Some(
                                "Shelley 当前未运行：已按上游 shelley.takeout 记录延迟清理标记。待 Shelley 启动后调用 sync_pending_cleanup() 自动清理，或在 Shelley 中手动删除 (magpie) 自定义模型。".into(),
                            ),
                            details: vec!["本地 shelley.takeout=1 已持久化，外部 Shelley 状态尚未改变（restored=false 如实反映）".into()],
                        })
                    }
                }
            }
            _ => Err(BackendError::new("unknown_runtime", "未知 runtime")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;

    // ---------------- 真实回环 TCP 客户端解析测试（Content-Length 与 chunked） ----------------

    #[test]
    fn real_tcp_transport_parses_content_length_and_chunked_and_rejects_non_loopback() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = thread::spawn(move || {
            for i in 0..2 {
                let (mut s, _) = listener.accept().unwrap();
                let mut head = Vec::new();
                let mut b = [0u8; 1];
                while find_subslice(&head, b"\r\n\r\n").is_none() {
                    if s.read(&mut b).unwrap() == 0 {
                        break;
                    }
                    head.push(b[0]);
                }
                if i == 0 {
                    let body = br#"{"ok":true,"via":"cl"}"#;
                    let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    s.write_all(resp.as_bytes()).unwrap();
                    s.write_all(body).unwrap();
                } else {
                    let body = "{\"ok\":true,\"via\":\"chunked\"}";
                    let split_at = 10;
                    let part1 = &body[..split_at];
                    let part2 = &body[split_at..];
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{}\r\n{:x}\r\n{}\r\n0\r\nX-Trailer: done\r\n\r\n",
                        part1.len(), part1, part2.len(), part2
                    );
                    s.write_all(resp.as_bytes()).unwrap();
                }
            }
        });

        let t = LoopbackHttpTransport::new();
        let base = format!("http://127.0.0.1:{port}");
        let r1 = t.send("GET", &base, "/api/health", None, Duration::from_secs(3)).unwrap();
        assert_eq!(r1.status, 200);
        assert_eq!(r1.body["via"], "cl");

        let r2 = t.send("GET", &base, "/api/chunked", None, Duration::from_secs(3)).unwrap();
        assert_eq!(r2.status, 200);
        assert_eq!(r2.body["via"], "chunked");
        srv.join().unwrap();

        // 非回环主机在建立连接前即被拒绝
        let err = t.send("GET", "http://192.168.1.20:23001", "/api/health", None, Duration::from_millis(200)).unwrap_err();
        assert!(!err.is_connect_down);
        assert!(err.message.contains("非回环"));
    }

    // ---------------- 有状态的 Fake Alma 服务器（精确模拟 Alma REST 语义与改 baseURL 丢模型行为） ----------------

    struct AlmaState {
        providers: Vec<Value>,
        settings: Value,
        next_auto_id: usize,
    }

    struct FakeAlma {
        state: Mutex<AlmaState>,
        requests: Mutex<Vec<(String, String, Option<Value>)>>,
        down: AtomicBool,
        drop_models_on_baseurl_put: AtomicBool,
        omit_id_on_post_response: AtomicBool,
    }

    impl FakeAlma {
        fn new(providers: Vec<Value>, settings: Value) -> Arc<Self> {
            Arc::new(Self {
                state: Mutex::new(AlmaState { providers, settings, next_auto_id: 1 }),
                requests: Mutex::new(Vec::new()),
                down: AtomicBool::new(false),
                drop_models_on_baseurl_put: AtomicBool::new(true), // 默认开启 Alma 的真实“改 baseURL 清空模型”坑
                omit_id_on_post_response: AtomicBool::new(false),
            })
        }

        fn non_get_requests(&self) -> Vec<(String, String, Option<Value>)> {
            self.requests
                .lock()
                .unwrap()
                .iter()
                .filter(|(m, _, _)| m != "GET")
                .cloned()
                .collect()
        }
    }

    impl HttpTransport for FakeAlma {
        fn send(&self, method: &str, _auth: &str, path: &str, body: Option<&Value>, _t: Duration) -> Result<HttpReply, TransportFailure> {
            if self.down.load(Ordering::SeqCst) {
                return Err(TransportFailure { is_connect_down: true, message: "connection refused".into() });
            }
            self.requests.lock().unwrap().push((method.to_string(), path.to_string(), body.cloned()));
            let mut st = self.state.lock().unwrap();
            if path == "/api/health" && method == "GET" {
                return Ok(HttpReply { status: 200, body: json!({"status": "ok", "deviceId": "fake-dev", "uid": 1000}) });
            }
            if path == "/api/providers" {
                if method == "GET" {
                    return Ok(HttpReply { status: 200, body: Value::Array(st.providers.clone()) });
                }
                if method == "POST" {
                    let mut obj = match body.cloned().and_then(|b| b.as_object().cloned()) {
                        Some(o) => o,
                        None => return Ok(HttpReply { status: 400, body: Value::Null }),
                    };
                    if obj.get("id").and_then(Value::as_str).map(|s| st.providers.iter().any(|p| p.get("id").and_then(Value::as_str) == Some(s))).unwrap_or(false) {
                        return Ok(HttpReply { status: 409, body: json!({"error":"id conflict"}) });
                    }
                    if !obj.contains_key("id") {
                        obj.insert("id".into(), json!(format!("auto-prov-{}", st.next_auto_id)));
                        st.next_auto_id += 1;
                    }
                    obj.entry("models").or_insert_with(|| json!([]));
                    obj.entry("availableModels").or_insert_with(|| json!([]));
                    let created = Value::Object(obj);
                    st.providers.push(created.clone());
                    let reply_body = if self.omit_id_on_post_response.load(Ordering::SeqCst) {
                        let mut stripped = created.clone();
                        stripped.as_object_mut().unwrap().remove("id");
                        stripped
                    } else {
                        created
                    };
                    return Ok(HttpReply { status: 201, body: reply_body });
                }
            }
            if let Some(rest) = path.strip_prefix("/api/providers/") {
                if let Some(id) = rest.strip_suffix("/models") {
                    if method == "PUT" {
                        let b = body.cloned().unwrap_or(Value::Null);
                        if let Some(p) = st.providers.iter_mut().find(|p| p.get("id").and_then(Value::as_str) == Some(id)) {
                            p["models"] = b.get("models").cloned().unwrap_or_else(|| json!([]));
                            p["availableModels"] = b.get("availableModels").cloned().unwrap_or_else(|| json!([]));
                            return Ok(HttpReply { status: 200, body: p.clone() });
                        }
                        return Ok(HttpReply { status: 404, body: Value::Null });
                    }
                } else {
                    let id = rest;
                    if method == "PUT" {
                        let b = body.cloned().unwrap_or(Value::Null);
                        let drop_models = self.drop_models_on_baseurl_put.load(Ordering::SeqCst)
                            && b.as_object().map(|o| o.contains_key("baseURL")).unwrap_or(false);
                        if let Some(p) = st.providers.iter_mut().find(|p| p.get("id").and_then(Value::as_str) == Some(id)) {
                            if let (Some(po), Some(bo)) = (p.as_object_mut(), b.as_object()) {
                                for (k, v) in bo {
                                    po.insert(k.clone(), v.clone());
                                }
                            }
                            if drop_models {
                                p["models"] = json!([]);
                                p["availableModels"] = json!([]);
                            }
                            return Ok(HttpReply { status: 200, body: p.clone() });
                        }
                        return Ok(HttpReply { status: 404, body: Value::Null });
                    }
                    if method == "DELETE" {
                        st.providers.retain(|p| p.get("id").and_then(Value::as_str) != Some(id));
                        return Ok(HttpReply { status: 200, body: Value::Null });
                    }
                }
            }
            if path == "/api/settings" {
                if method == "GET" {
                    return Ok(HttpReply { status: 200, body: st.settings.clone() });
                }
                if method == "PUT" {
                    if !body.map(|b| b.is_object()).unwrap_or(false) {
                        return Ok(HttpReply { status: 400, body: Value::Null });
                    }
                    st.settings = body.cloned().unwrap();
                    return Ok(HttpReply { status: 200, body: Value::Null });
                }
            }
            Ok(HttpReply { status: 404, body: json!({"unhandled": path}) })
        }
    }

    fn alma_plan(spec_extra: Value) -> ConnectPlan {
        let mut base = json!({
            "runtime": "alma",
            "gateway_v1_base": "http://127.0.0.1:3425/v1",
            "api_key": "sk-alma-gateway-key-abcdef123456",
            "model_ref": "gpt-fusion",
            "models": [
                {"id": "gpt-fusion", "name": "GPT Fusion"},
                {"id": "claude-fusion", "name": "Claude Fusion"}
            ]
        });
        let bo = base.as_object_mut().unwrap();
        if let Some(ex) = spec_extra.as_object() {
            for (k, v) in ex {
                bo.insert(k.clone(), v.clone());
            }
        }
        ConnectPlan { agent_id: "alma".into(), channel_kind: ChannelKind::LocalApi, spec: base }
    }

    #[test]
    fn alma_full_lifecycle_fresh_create_default_set_verify_and_off_restore() {
        let srv = FakeAlma::new(
            Vec::new(),
            json!({"chat": {"defaultModel": "other:old-model", "stream": true}, "theme": "dark", "customUnknownKey": {"x": 1}}),
        );
        let tmp = tempfile::tempdir().unwrap();
        let ch = LocalApiChannel::new(srv.clone(), tmp.path());
        let plan = alma_plan(json!({}));

        // 1. dry_run：只允许 GET 请求，无任何非 GET 写请求
        let dry = ch.dry_run(&plan).unwrap();
        assert_eq!(dry.summary["reachable"], true);
        assert_eq!(dry.summary["will_create_provider"], true);
        assert_eq!(srv.non_get_requests().len(), 0, "dry_run 不得发出任何非 GET 请求");
        assert!(!dry.summary.to_string().contains("sk-alma-gateway-key"));

        // 2. apply：自建 id=magpie、name=magpie、icon=magpie，设置 chat.defaultModel 且保留 settings 其它键
        let mut rcpt = ch.apply(&plan, &dry).unwrap();
        let ser_rcpt = serde_json::to_string(&rcpt).unwrap();
        assert!(!ser_rcpt.contains("sk-alma-gateway-key"), "回执序列化不得包含 API Key");

        let st = srv.state.lock().unwrap();
        assert_eq!(st.providers.len(), 1);
        assert_eq!(st.providers[0]["id"], "magpie");
        assert_eq!(st.providers[0]["name"], "magpie");
        assert_eq!(st.providers[0]["type"], "openai");
        assert_eq!(st.providers[0]["icon"], "magpie");
        assert_eq!(st.providers[0]["baseURL"], "http://127.0.0.1:3425/v1");
        assert_eq!(st.providers[0]["models"], json!(["gpt-fusion", "claude-fusion"]));
        assert_eq!(st.settings["chat"]["defaultModel"], "magpie:gpt-fusion");
        assert_eq!(st.settings["chat"]["stream"], true);
        assert_eq!(st.settings["theme"], "dark");
        assert_eq!(st.settings["customUnknownKey"]["x"], 1, "整对象 PUT 也必须保留所有其它键");
        drop(st);

        // 3. verify：确认已接入（用户可见“已接入”）
        let v = ch.verify(&plan, &rcpt).unwrap();
        assert_eq!(v.status, AddedStatus::Added);
        assert_eq!(v.user_message(), "已接入");

        // 幂等重放 apply：因为已 same_models 且 apiKey/baseURL 一致，不应发出多余 PUT
        srv.requests.lock().unwrap().clear();
        ch.apply(&plan, &dry).unwrap();
        assert_eq!(srv.non_get_requests().len(), 0, "状态完全一致的二次 apply 应为零写请求幂等操作");

        // 4. restore：删除自建 provider（name == magpie），把属于它的默认模型清回 ""，其它设置保留
        let r1 = ch.restore(&mut rcpt).unwrap();
        assert!(r1.restored && !r1.already_restored);
        let st = srv.state.lock().unwrap();
        assert!(st.providers.is_empty(), "magpie 自建的 provider 在 restore 时必须删除");
        assert_eq!(st.settings["chat"]["defaultModel"], "");
        assert_eq!(st.settings["customUnknownKey"]["x"], 1);
        drop(st);
        let r2 = ch.restore(&mut rcpt).unwrap();
        assert!(r2.already_restored, "第二次 restore 必须幂等短路");
    }

    #[test]
    fn alma_preserves_user_preset_and_restores_was_off_state() {
        // 用户在 Alma 里预先配置了自己的 Magpie 预设（id=magpie，name=Magpie），处于关闭状态
        let preset = json!({
            "id": "magpie", "name": "Magpie", "type": "custom", "apiFormat": "openai-chat", "icon": "magpie",
            "apiKey": "user-own-alma-key", "baseURL": "http://127.0.0.1:3425/v1", "enabled": false,
            "models": ["user-m1"], "availableModels": [{"id": "user-m1", "name": "User M1"}]
        });
        let srv = FakeAlma::new(vec![preset], json!({"chat": {"defaultModel": ""}}));
        let tmp = tempfile::tempdir().unwrap();
        let ch = LocalApiChannel::new(srv.clone(), tmp.path());
        let plan = alma_plan(json!({}));
        let dry = ch.dry_run(&plan).unwrap();
        assert_eq!(dry.summary["will_reuse_existing_provider"], true);

        let mut rcpt = ch.apply(&plan, &dry).unwrap();
        assert_eq!(rcpt.outcome["was_off_recorded"], true, "先前关闭的用户预设被我们开启必须记录 was_off");
        assert_eq!(ch.read_stash().get(STASH_ALMA_WAS_OFF).map(String::as_str), Some("magpie"));

        // 核对调用了 PUT /models 来恢复重指向后的模型，而不是只发 baseURL PUT
        let req_log = srv.requests.lock().unwrap();
        assert!(req_log.iter().any(|(m, p, _)| m == "PUT" && p == "/api/providers/magpie/models"), "repoint 后必须立即重放 /models 防丢模型");
        drop(req_log);

        let v = ch.verify(&plan, &rcpt).unwrap();
        assert_eq!(v.status, AddedStatus::Added);

        // restore：用户的预设绝不能被删除，并且因为它先前是关的（was_off）必须被关回 enabled:false
        let r = ch.restore(&mut rcpt).unwrap();
        assert!(r.restored);
        let st = srv.state.lock().unwrap();
        assert_eq!(st.providers.len(), 1, "用户自己的 Magpie 预设必须保留，绝不删除");
        assert_eq!(st.providers[0]["id"], "magpie");
        assert_eq!(st.providers[0]["name"], "Magpie");
        assert_eq!(st.providers[0]["enabled"], false, "被我们打开的先前关闭预设必须恢复为关闭");
        let deletes: Vec<_> = srv.requests.lock().unwrap().iter().filter(|(m, _, _)| m == "DELETE").cloned().collect();
        assert!(deletes.is_empty(), "对用户预设绝不能发出 DELETE 请求");
        assert!(ch.read_stash().get(STASH_ALMA_WAS_OFF).is_none(), "消费完 alma.wasoff 后应清理该 stash 键");
    }

    #[test]
    fn alma_id_magpie_taken_at_other_address_allocates_new_id_and_keeps_user_preset_intact() {
        // 用户把 id=magpie 用在了另一台机器的网关地址（上游 alma.go 第 838-842 行注释场景）
        let user_remote = json!({
            "id": "magpie", "name": "Magpie", "type": "custom", "apiKey": "remote-key",
            "baseURL": "http://127.0.0.1:9999/v1", "enabled": true, "models": ["remote-model"]
        });
        let srv = FakeAlma::new(vec![user_remote], json!({"chat": {"defaultModel": "magpie:remote-model"}}));
        let tmp = tempfile::tempdir().unwrap();
        let ch = LocalApiChannel::new(srv.clone(), tmp.path());
        let plan = alma_plan(json!({}));
        let dry = ch.dry_run(&plan).unwrap();
        let mut rcpt = ch.apply(&plan, &dry).unwrap();

        let st = srv.state.lock().unwrap();
        assert_eq!(st.providers.len(), 2, "不应与已有 id=magpie 冲突，而应新建独立 provider");
        assert_eq!(st.providers[0]["id"], "magpie");
        assert_eq!(st.providers[0]["baseURL"], "http://127.0.0.1:9999/v1");
        assert_eq!(st.providers[0]["apiKey"], "remote-key");
        let our_pid = st.providers[1]["id"].as_str().unwrap().to_string();
        assert_ne!(our_pid, "magpie");
        drop(st);

        // restore：只删掉我们新建的 provider，用户原有的 id=magpie 远端预设及其默认模型完全不动
        let r = ch.restore(&mut rcpt).unwrap();
        assert!(r.restored);
        let st = srv.state.lock().unwrap();
        assert_eq!(st.providers.len(), 1);
        assert_eq!(st.providers[0]["id"], "magpie");
        assert_eq!(st.providers[0]["baseURL"], "http://127.0.0.1:9999/v1");
        assert_eq!(st.settings["chat"]["defaultModel"], "", "上游 alma.go off() 语义：把属于本次已删 provider 的默认模型置空交还 Alma 自选，不留死引用");
    }

    #[test]
    fn alma_down_handling_and_takeout_deferred_cleanup_and_model_objects() {
        let srv = FakeAlma::new(
            vec![json!({"id":"magpie","name":"magpie","type":"openai","baseURL":"http://127.0.0.1:3425/v1","enabled":true,"apiKey":"old","models":[{"id":"gpt-fusion","name":"Obj"}]})],
            json!({"chat": {"defaultModel": "magpie:gpt-fusion"}}),
        );
        let tmp = tempfile::tempdir().unwrap();
        let ch = LocalApiChannel::new(srv.clone(), tmp.path()).with_alma_base_url("http://127.0.0.1:23001");
        let plan = alma_plan(json!({}));

        // models 为对象数组时 from_json 正确解析（上游 almaModelIDs.UnmarshalJSON 兼容规则）
        let parsed = AlmaProvider::from_json(&srv.state.lock().unwrap().providers[0]).unwrap();
        assert_eq!(parsed.models, vec!["gpt-fusion".to_string()]);

        // Alma 未运行时：dry_run 成功并如实报告 reachable=false；apply 报错含上游原文；verify 返回 Unknown“请在目标应用确认”
        srv.down.store(true, Ordering::SeqCst);
        let dry_down = ch.dry_run(&plan).unwrap();
        assert_eq!(dry_down.summary["reachable"], false);
        assert_eq!(dry_down.summary["note"], ERR_ALMA_DOWN);
        let err = ch.apply(&plan, &dry_down).unwrap_err();
        assert_eq!(err.code, "target_not_running");
        assert_eq!(err.message, ERR_ALMA_DOWN);

        let dummy_receipt = ApplyReceipt {
            receipt_id: "r".into(), channel_kind: ChannelKind::LocalApi, plan_digest: plan_digest(&plan),
            snapshot: None, outcome: json!({"runtime": "alma", "base_url": "http://127.0.0.1:23001"}), restored: false, created_at_unix_ms: 0,
        };
        let v_down = ch.verify(&plan, &dummy_receipt).unwrap();
        assert_eq!(v_down.status, AddedStatus::Unknown { reason: UnknownReason::ProbeReadFailed });
        assert_eq!(v_down.user_message(), "请在目标应用确认");

        // 先在线 apply 成功 → 关掉 Alma → restore 返回 restored=false 并写入 alma.takeout → 重开 Alma 后 sync_pending_cleanup 完成清理
        srv.down.store(false, Ordering::SeqCst);
        let dry = ch.dry_run(&plan).unwrap();
        let mut rcpt = ch.apply(&plan, &dry).unwrap();
        srv.down.store(true, Ordering::SeqCst);
        let r_offline = ch.restore(&mut rcpt).unwrap();
        assert!(!r_offline.restored, "外部未恢复时绝不能谎报 restored=true");
        assert_eq!(ch.read_stash().get(STASH_ALMA_TAKE_OUT).map(String::as_str), Some("1"));
        srv.down.store(false, Ordering::SeqCst);
        assert!(ch.sync_pending_cleanup(Some("http://127.0.0.1:3425/v1")).unwrap());
        assert!(ch.read_stash().get(STASH_ALMA_TAKE_OUT).is_none());
        assert!(srv.state.lock().unwrap().providers.is_empty(), "延迟清理应在 Alma 恢复运行后移除自建 provider");
    }

    // ---------------- Fake Shelley（按 Unix socket 路径隔离状态） ----------------

    struct FakeShelley {
        /// key = socket 文件名（如 shelley.sock / shelley-2.sock）
        by_sock: Mutex<BTreeMap<String, (Vec<Value>, Vec<Value>)>>, // (custom_models, profiles) + models_catalog
        catalog_models: Mutex<Vec<Value>>,
        requests: Mutex<Vec<(String, String, String, Option<Value>)>>,
    }

    impl FakeShelley {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                by_sock: Mutex::new(BTreeMap::new()),
                catalog_models: Mutex::new(vec![
                    json!({"id":"m-keep","display_name":"Keep","ready":true}),
                    json!({"id":"m-not-ready","display_name":"OldGone","ready":false}),
                ]),
                requests: Mutex::new(Vec::new()),
            })
        }

        fn start_socket(&self, sock_file: &str, default_model: &str, thinking_level: &str) {
            self.by_sock.lock().unwrap().insert(
                sock_file.to_string(),
                (
                    Vec::new(),
                    vec![json!({"name": "default", "default": true, "model": default_model, "thinking_level": thinking_level, "system_prompt": "keep-me"})],
                ),
            );
        }
    }

    impl HttpTransport for FakeShelley {
        fn send(&self, method: &str, auth: &str, path: &str, body: Option<&Value>, _t: Duration) -> Result<HttpReply, TransportFailure> {
            let sock_file = auth.strip_prefix("unix://").unwrap_or(auth).replace('\\', "/").rsplit('/').next().unwrap_or("").to_string();
            self.requests.lock().unwrap().push((sock_file.clone(), method.to_string(), path.to_string(), body.cloned()));
            let mut map = self.by_sock.lock().unwrap();
            let (cms, profiles) = match map.get_mut(&sock_file) {
                Some(v) => v,
                None => return Err(TransportFailure { is_connect_down: true, message: format!("No such socket {sock_file}") }),
            };
            if path == "/api/custom-models" {
                if method == "GET" {
                    return Ok(HttpReply { status: 200, body: Value::Array(cms.clone()) });
                }
                if method == "POST" {
                    let mut obj = body.cloned().and_then(|b| b.as_object().cloned()).unwrap_or_default();
                    let mid = format!("cm-{}", cms.len() + 1);
                    obj.insert("model_id".into(), json!(mid));
                    obj.insert("id".into(), json!(mid));
                    let v = Value::Object(obj);
                    cms.push(v.clone());
                    return Ok(HttpReply { status: 200, body: v });
                }
            }
            if let Some(id_part) = path.strip_prefix("/api/custom-models/") {
                // URL 解码回原始 id
                let id = reqwest::Url::parse(&format!("http://x{x}", x = format!("/{id_part}"))).ok()
                    .and_then(|u| u.path_segments().map(|mut s| s.next().unwrap_or("").to_string()))
                    .unwrap_or_else(|| id_part.to_string());
                if method == "DELETE" {
                    cms.retain(|m| m.get("model_id").and_then(Value::as_str) != Some(id.as_str()));
                    return Ok(HttpReply { status: 200, body: Value::Null });
                }
                if method == "PUT" {
                    if let Some(m) = cms.iter_mut().find(|m| m.get("model_id").and_then(Value::as_str) == Some(id.as_str())) {
                        if let (Some(mo), Some(bo)) = (m.as_object_mut(), body.and_then(Value::as_object)) {
                            for (k, v) in bo {
                                mo.insert(k.clone(), v.clone());
                            }
                        }
                        return Ok(HttpReply { status: 200, body: m.clone() });
                    }
                    return Ok(HttpReply { status: 404, body: Value::Null });
                }
            }
            if path == "/api/profiles" && method == "GET" {
                return Ok(HttpReply { status: 200, body: Value::Array(profiles.clone()) });
            }
            if let Some(name_enc) = path.strip_prefix("/api/profiles/") {
                if method == "PUT" {
                    let b = body.cloned().unwrap_or(Value::Null);
                    // 验证收到的是包含全部字段的完整对象（shelleyPutDefault 要求）
                    if !b.get("system_prompt").is_some() || b.get("name").is_none() {
                        return Ok(HttpReply { status: 400, body: json!({"err":"partial profile rejected"}) });
                    }
                    let mut found = false;
                    for p in profiles.iter_mut() {
                        if p.get("name").and_then(Value::as_str).map(|n| name_enc == n || name_enc == percent_encode_path_segment(n)).unwrap_or(false) {
                            *p = b.clone();
                            found = true;
                        }
                    }
                    return Ok(HttpReply { status: if found { 200 } else { 404 }, body: Value::Null });
                }
            }
            if path == "/api/models" && method == "GET" {
                return Ok(HttpReply { status: 200, body: Value::Array(self.catalog_models.lock().unwrap().clone()) });
            }
            Ok(HttpReply { status: 404, body: Value::Null })
        }
    }

    #[test]
    fn shelley_socket_candidate_rules_exact_upstream() {
        let home = PathBuf::from("/home/alice");
        // SHELLEY_SOCKET 覆盖
        assert_eq!(
            shelley_socket_candidates(Some("/run/user/1000/custom.sock"), Some("/xdg"), &home),
            vec![PathBuf::from("/run/user/1000/custom.sock")]
        );
        // XDG_CONFIG_HOME 路径 5 候选
        let via_xdg = shelley_socket_candidates(None, Some("/xdg"), &home);
        assert_eq!(via_xdg.len(), 5);
        assert!(via_xdg[0].ends_with("xdg/shelley/shelley.sock") || via_xdg[0].ends_with("shelley.sock"));
        assert!(via_xdg[0].to_string_lossy().contains("xdg"));
        assert!(via_xdg[1].file_name().unwrap().to_string_lossy() == "shelley-2.sock");
        assert!(via_xdg[4].file_name().unwrap().to_string_lossy() == "shelley-5.sock");
        // 默认 ~/.config/shelley（在 Mac 上也是 ~/.config 而不是 Library）
        let via_home = shelley_socket_candidates(None, None, &home);
        assert_eq!(via_home[0], home.join(".config").join("shelley").join("shelley.sock"));
    }

    #[test]
    fn shelley_full_lifecycle_skips_dead_sockets_and_restores_prior_profile_and_models() {
        let srv = FakeShelley::new();
        // 第一个候选 socket 不存在（Shelley 实例未在那个 socket 上），第二个 shelley-2.sock 存活
        srv.start_socket("shelley-2.sock", "m-keep", "high");
        let tmp = tempfile::tempdir().unwrap();
        let candidates = vec![
            PathBuf::from("/run/shelley/shelley.sock"),
            PathBuf::from("/run/shelley/shelley-2.sock"),
        ];
        let ch = LocalApiChannel::new(srv.clone(), tmp.path()).with_shelley_sockets(candidates);

        let plan = ConnectPlan {
            agent_id: "shelley".into(),
            channel_kind: ChannelKind::LocalApi,
            spec: json!({
                "runtime": "shelley",
                "model_ref": "gpt-4.1-fusion",
                "gateway_v1_base": "http://127.0.0.1:3425/v1",
                "api_key": "sk-shelley-key-000111222",
                "reasoning": false
            }),
        };

        let dry = ch.dry_run(&plan).unwrap();
        assert_eq!(dry.summary["reachable"], true);
        assert!(dry.summary["active_socket"].as_str().unwrap().contains("shelley-2.sock"));
        assert!(ch.read_stash().is_empty(), "dry_run 绝不写 stash");

        let mut rcpt = ch.apply(&plan, &dry).unwrap();
        assert_eq!(rcpt.outcome["model_id"], "cm-1");
        // 验证 shelley.default stash 保存了原 profile 的 model 和 thinking_level
        let was_raw = ch.read_stash().get(STASH_SHELLEY_DEFAULT).cloned().unwrap();
        let was: Value = serde_json::from_str(&was_raw).unwrap();
        assert_eq!(was["model"], "m-keep");
        assert_eq!(was["thinking_level"], "high");
        // 密钥不写入 stash 文件
        let stash_disk = std::fs::read_to_string(ch.stash_file()).unwrap();
        assert!(!stash_disk.contains("sk-shelley-key-000111222"));

        // 在目标 socket 里验证：非推理模型 thinking_level 被清空、model=cm-1、system_prompt 保留
        {
            let map = srv.by_sock.lock().unwrap();
            let (_, profs) = map.get("shelley-2.sock").unwrap();
            assert_eq!(profs[0]["model"], "cm-1");
            assert_eq!(profs[0]["thinking_level"], "");
            assert_eq!(profs[0]["system_prompt"], "keep-me");
        }

        let v = ch.verify(&plan, &rcpt).unwrap();
        assert_eq!(v.status, AddedStatus::Added);
        assert_eq!(v.user_message(), "已接入");

        // restore：恢复原 model=m-keep 与 thinking_level=high，删除自建 cm-1，清空 stash
        let r1 = ch.restore(&mut rcpt).unwrap();
        assert!(r1.restored && !r1.already_restored);
        {
            let map = srv.by_sock.lock().unwrap();
            let (cms, profs) = map.get("shelley-2.sock").unwrap();
            assert!(cms.is_empty(), "自建 custom model 已被 DELETE 移除");
            assert_eq!(profs[0]["model"], "m-keep");
            assert_eq!(profs[0]["thinking_level"], "high");
        }
        let st2 = ch.read_stash();
        assert!(!st2.contains_key(STASH_SHELLEY_MODELS));
        assert!(!st2.contains_key(STASH_SHELLEY_DEFAULT));

        let r2 = ch.restore(&mut rcpt).unwrap();
        assert!(r2.already_restored);

        // 验证原模型 ready=false 时恢复置空逻辑：重新接入后把 catalog 中 m-keep ready 改为 false
        srv.start_socket("shelley-2.sock", "m-not-ready", "");
        let mut rcpt2 = ch.apply(&plan, &dry).unwrap();
        let _ = ch.restore(&mut rcpt2).unwrap();
        {
            let map = srv.by_sock.lock().unwrap();
            let (_, profs) = map.get("shelley-2.sock").unwrap();
            // 原 profile 在 start_socket("m-not-ready") 后记录 was.model = m-not-ready，而 ready=false → 恢复为 ""
            assert_eq!(profs[0]["model"], "");
        }
    }

    #[test]
    fn shelley_down_restore_records_takeout_and_cleanup_after_restart() {
        let srv = FakeShelley::new();
        srv.start_socket("shelley.sock", "m-keep", "low");
        let tmp = tempfile::tempdir().unwrap();
        let ch = LocalApiChannel::new(
            srv.clone(),
            tmp.path(),
        ).with_shelley_sockets(vec![PathBuf::from("/run/shelley/shelley.sock")]);

        let plan = ConnectPlan {
            agent_id: "shelley".into(),
            channel_kind: ChannelKind::LocalApi,
            spec: json!({"runtime": "shelley", "model_ref": "m-ref", "api_key": "k-123456"}),
        };
        let dry = ch.dry_run(&plan).unwrap();
        let mut rcpt = ch.apply(&plan, &dry).unwrap();

        // 模拟 Shelley 退出：临时把 by_sock 里的 socket 移除
        let saved = srv.by_sock.lock().unwrap().remove("shelley.sock").unwrap();
        let r_down = ch.restore(&mut rcpt).unwrap();
        assert!(!r_down.restored, "Shelley 未运行时不能谎报外部已恢复");
        assert!(r_down.manual_action_required.unwrap().contains("shelley.takeout") || r_down.details[0].contains("shelley.takeout"));
        assert_eq!(ch.read_stash().get(STASH_SHELLEY_TAKE_OUT).map(String::as_str), Some("1"));

        // 重启 Shelley（数据目录仍在，因此之前的 cm-1 仍在里面）→ sync_pending_cleanup 清掉自建模型并还原 profile
        srv.by_sock.lock().unwrap().insert("shelley.sock".into(), saved);
        assert!(ch.sync_pending_cleanup(None).unwrap());
        {
            let map = srv.by_sock.lock().unwrap();
            let (cms, profs) = map.get("shelley.sock").unwrap();
            assert!(cms.is_empty(), "延迟清理移除了 magpie 模型");
            assert_eq!(profs[0]["model"], "m-keep");
            assert_eq!(profs[0]["thinking_level"], "low");
        }
        assert!(ch.read_stash().get(STASH_SHELLEY_TAKE_OUT).is_none());
    }
}
