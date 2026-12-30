//! 五后端寻址、对象键与条件写契约的纯函数构造。
//!
//! 上游锚点（只读核对）：
//! - WebDAV（坚果云）：`internal/davsync/dav.go` 行 22-25（`magpie/` 目录与文件名）、
//!   行 192-196（URL 拼接）、行 645-646（`If-Match`）、行 277-279（`If-None-Match: *`）。
//! - S3：`internal/davsync/s3.go` 行 71-74（key 拼接）、行 98-108（path-style / 虚拟主机式）、
//!   行 274-279（条件头）、行 141（`X-Amz-Content-Sha256`）。
//! - Google Drive：`internal/davsync/gdrive.go` 行 514/523/544/565/585/606（API 路径与
//!   按名 + parents 查询）、行 415（`q` 条件）。
//! - Azure Blob：`internal/davsync/azblob.go` 行 226-232（key）、行 239-246（URL）、
//!   行 430-436（条件头）、行 271（`x-ms-version`）。
//! - GitHub：`internal/davsync/github.go` 行 196（`api.github.com/repos/...`）、行 201-202
//!   （`ref` 查询）、行 752-770（Contents API body 与 `sha` 前置）、行 605-616（ref 更新）。
//!
//! 本模块只构造 URL / 键 / 头 / 查询 / body 字段，不发任何真实网络请求。

use base64::Engine as _;
use serde::Deserialize;
use serde::Serialize;
use urlencoding::encode;

use super::digest::sha256_hex;
use super::types::PutCondition;

/// 同步后端种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackendKind {
    /// WebDAV（含坚果云 `https://dav.jianguoyun.com/dav/`）。
    WebDav,
    /// S3 兼容（AWS S3 / R2 / B2 / MinIO / Garage / NAS）。
    S3,
    /// Google Drive。
    GoogleDrive,
    /// Azure Blob Storage。
    AzureBlob,
    /// GitHub Contents / Git Data API。
    GitHub,
}

/// 上游固定的备份目录与文件名（dav.go 行 22-25）。
pub const BACKUP_FOLDER: &str = "magpie";
pub const BACKUP_FILE: &str = "magpie.magpie-backup";

/// Azure Blob 服务 API 版本（azblob.go 行 48）。
pub const AZURE_API_VERSION: &str = "2021-08-06";
/// GitHub API 版本头（github.go 行 210）。
pub const GITHUB_API_VERSION: &str = "2022-11-28";
/// Drive 列出字段（gdrive.go 行 388）。
pub const GDRIVE_FIELDS: &str = "id,name,mimeType,headRevisionId,md5Checksum,createdTime,trashed";

/// 后端构造 / 寻址失败原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackendError {
    /// 端点 URL 非法（缺 scheme / host）。
    BadEndpoint(String),
    /// 桶 / 容器 / 仓库名非法。
    BadName(String),
    /// 后端种类不支持该操作。
    Unsupported(String),
}

impl std::fmt::Display for BackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BackendError::BadEndpoint(m) => write!(f, "bad endpoint: {m}"),
            BackendError::BadName(m) => write!(f, "bad name: {m}"),
            BackendError::Unsupported(m) => write!(f, "unsupported: {m}"),
        }
    }
}

impl std::error::Error for BackendError {}

/// 后端连接描述（纯数据，不含凭据）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendEndpoint {
    pub kind: BackendKind,
    /// 服务端点基础 URL（WebDAV/Azure/S3 的 scheme+host[+path]；Drive/GitHub 可留空用默认）。
    pub endpoint: String,
    /// S3 桶名 / Azure 容器名 / GitHub `owner/repo`。
    pub bucket: String,
    /// 对象键前缀（不含备份目录）。
    pub prefix: String,
    /// GitHub 分支（空表示默认分支）。
    pub branch: String,
}

impl BackendEndpoint {
    pub fn new(kind: BackendKind, endpoint: &str, bucket: &str, prefix: &str, branch: &str) -> Self {
        Self {
            kind,
            endpoint: endpoint.trim_end_matches('/').to_string(),
            bucket: bucket.to_string(),
            prefix: prefix.trim_matches('/').to_string(),
            branch: branch.to_string(),
        }
    }
}

/// 拼接备份对象键：`[prefix/]magpie/magpie.magpie-backup`。
pub fn backup_key(prefix: &str) -> String {
    let base = format!("{BACKUP_FOLDER}/{BACKUP_FILE}");
    match prefix {
        "" => base,
        p => format!("{}/{}", p.trim_matches('/'), base),
    }
}

fn join_path(parts: &[&str]) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .flat_map(|p| p.split('/'))
        .filter(|s| !s.is_empty())
        .map(|s| encode(s).into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// 构造对象读取 / 写入的完整 URL。
pub fn object_url(ep: &BackendEndpoint) -> Result<String, BackendError> {
    let key = backup_key(&ep.prefix);
    match ep.kind {
        BackendKind::WebDav => {
            let base = validate_http_url(&ep.endpoint)?;
            Ok(format!("{}/{}", base, join_path(&[&key])))
        }
        BackendKind::S3 => s3_object_url(ep, &key),
        BackendKind::AzureBlob => {
            let base = validate_http_url(&ep.endpoint)?;
            if ep.bucket.is_empty() {
                return Err(BackendError::BadName("azure container is empty".into()));
            }
            Ok(format!(
                "{}/{}/{}",
                base,
                encode(&ep.bucket),
                join_path(&[&key])
            ))
        }
        BackendKind::GoogleDrive => {
            // Drive 不按对象 URL 寻址：文件由 id 定位；这里返回媒体上传 / 更新基址。
            Ok(format!(
                "https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart"
            ))
        }
        BackendKind::GitHub => {
            let repo = validate_repo(&ep.bucket)?;
            Ok(format!(
                "https://api.github.com/repos/{}/contents/{}",
                repo,
                join_path(&[&key])
            ))
        }
    }
}

fn validate_http_url(u: &str) -> Result<String, BackendError> {
    let t = u.trim_end_matches('/');
    if t.is_empty() {
        return Err(BackendError::BadEndpoint("endpoint is empty".into()));
    }
    if !(t.starts_with("https://") || t.starts_with("http://")) {
        return Err(BackendError::BadEndpoint(format!("{u}: need https:// or http://")));
    }
    Ok(t.to_string())
}

fn validate_repo(bucket: &str) -> Result<&str, BackendError> {
    if bucket.is_empty() || !bucket.contains('/') {
        return Err(BackendError::BadName(
            "github repo must be owner/repo".into(),
        ));
    }
    Ok(bucket)
}

/// S3 对象 URL：路径式 `/bucket/key`，虚拟主机式 `bucket.endpoint/key`。
/// 移植 s3.go 行 98-108；路径式判定由调用方决定（IP / 无点主机 / 桶名含点强制路径式）。
pub fn s3_object_url(ep: &BackendEndpoint, key: &str) -> Result<String, BackendError> {
    let base = validate_http_url(&ep.endpoint)?;
    if ep.bucket.is_empty() {
        return Err(BackendError::BadName("s3 bucket is empty".into()));
    }
    let host: &str = base
        .strip_prefix("https://")
        .or_else(|| base.strip_prefix("http://"))
        .unwrap_or(&base);
    let host_only = host.split('/').next().unwrap_or(host).split(':').next().unwrap_or(host);
    let force_path_style = host_only.parse::<std::net::IpAddr>().is_ok()
        || !host_only.contains('.')
        || ep.bucket.contains('.');
    if force_path_style {
        Ok(format!("{}/{}/{}", base, encode(&ep.bucket), join_path(&[key])))
    } else {
        Ok(format!(
            "https://{}.{}/{}",
            encode(&ep.bucket),
            host_only,
            join_path(&[key])
        ))
    }
}

/// S3 桶列举 URL（s3.go 行 110-120）。
pub fn s3_bucket_url(ep: &BackendEndpoint) -> Result<String, BackendError> {
    let base = validate_http_url(&ep.endpoint)?;
    let host: &str = base
        .strip_prefix("https://")
        .or_else(|| base.strip_prefix("http://"))
        .unwrap_or(&base);
    let host_only = host.split('/').next().unwrap_or(host).split(':').next().unwrap_or(host);
    let force_path_style = host_only.parse::<std::net::IpAddr>().is_ok()
        || !host_only.contains('.')
        || ep.bucket.contains('.');
    if force_path_style {
        Ok(format!("{}/{}", base, encode(&ep.bucket)))
    } else {
        Ok(format!("https://{}.{}", encode(&ep.bucket), host_only))
    }
}

/// Drive 按名 + 父目录查询的 `q` 字符串（gdrive.go 行 415）。
pub fn drive_query(file_name: &str, folder_id: &str) -> String {
    format!(
        "name = '{}' and '{}' in parents and trashed = false",
        file_name.replace('\'', "\\'"),
        folder_id.replace('\'', "\\'")
    )
}

/// Drive 元数据读取 URL（gdrive.go 行 565）。
pub fn drive_meta_url(file_id: &str) -> String {
    format!(
        "https://www.googleapis.com/drive/v3/files/{}?fields={}",
        encode(file_id),
        encode(GDRIVE_FIELDS)
    )
}

/// Drive 内容下载 URL（gdrive.go 行 585）。
pub fn drive_download_url(file_id: &str) -> String {
    format!(
        "https://www.googleapis.com/drive/v3/files/{}?alt=media",
        encode(file_id)
    )
}

/// Drive 内容更新 URL（gdrive.go 行 544，`uploadType=media`）。
pub fn drive_update_url(file_id: &str) -> String {
    format!(
        "https://www.googleapis.com/upload/drive/v3/files/{}?uploadType=media&fields={}",
        encode(file_id),
        encode(GDRIVE_FIELDS)
    )
}

/// Drive 新建文件 multipart 上传 URL（gdrive.go 行 523）。
pub fn drive_create_url() -> String {
    "https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart".to_string()
}

/// GitHub Contents API 读取查询参数 `ref=<branch>`（github.go 行 201-202）。
pub fn github_read_query(branch: &str) -> Vec<(String, String)> {
    if branch.is_empty() {
        Vec::new()
    } else {
        vec![("ref".to_string(), branch.to_string())]
    }
}

/// 条件写映射为请求头。WebDAV / S3 / Azure 用 `If-Match` / `If-None-Match`；
/// GitHub / Drive 不通过头做条件（分别走 body `sha` / 读前 meta 比对）。
pub fn conditional_headers(kind: BackendKind, cond: &PutCondition) -> Vec<(String, String)> {
    match kind {
        BackendKind::WebDav | BackendKind::S3 | BackendKind::AzureBlob => match cond {
            PutCondition::CreateOnly => {
                vec![("If-None-Match".to_string(), "*".to_string())]
            }
            PutCondition::IfVersionMatch(v) => {
                vec![("If-Match".to_string(), v.clone())]
            }
            PutCondition::Unconditional => Vec::new(),
        },
        BackendKind::GitHub | BackendKind::GoogleDrive => Vec::new(),
    }
}

/// 条件写映射为 GitHub Contents API body 字段（github.go 行 761-766）：
/// 仅更新时带 `"sha"`；创建时不带 `sha` 字段。
pub fn github_condition_body(cond: &PutCondition) -> serde_json::Value {
    match cond {
        PutCondition::IfVersionMatch(v) => {
            serde_json::json!({ "sha": v })
        }
        PutCondition::CreateOnly | PutCondition::Unconditional => serde_json::json!({}),
    }
}

/// GitHub Contents API 请求体（github.go `contents` 行 752-766）：
/// `message` + `content`（base64 标准编码）+ 可选 `branch`；更新时按条件带 `sha`。
/// 删除（`remove=true`）不带 `content`，消息标注删除。
pub fn github_contents_body(
    message: &str,
    content: &[u8],
    branch: &str,
    cond: &PutCondition,
    remove: bool,
) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    map.insert("message".to_string(), serde_json::json!(message));
    if !remove {
        let encoded = base64::engine::general_purpose::STANDARD.encode(content);
        map.insert("content".to_string(), serde_json::json!(encoded));
    }
    if !branch.is_empty() {
        map.insert("branch".to_string(), serde_json::json!(branch));
    }
    match cond {
        PutCondition::IfVersionMatch(v) => {
            map.insert("sha".to_string(), serde_json::json!(v));
        }
        PutCondition::CreateOnly | PutCondition::Unconditional => {}
    }
    serde_json::Value::Object(map)
}

/// Azure 写必备请求头（azblob.go 行 271、430-431）。
pub fn azure_write_headers(cond: &PutCondition) -> Vec<(String, String)> {
    let mut h = vec![
        ("x-ms-version".to_string(), AZURE_API_VERSION.to_string()),
        ("x-ms-blob-type".to_string(), "BlockBlob".to_string()),
        ("Content-Type".to_string(), "application/octet-stream".to_string()),
    ];
    h.extend(conditional_headers(BackendKind::AzureBlob, cond));
    h
}

/// S3 上传时的 body 摘要头（s3.go 行 141：`X-Amz-Content-Sha256`，小写十六进制）。
pub fn s3_content_sha256(body: &[u8]) -> (String, String) {
    ("X-Amz-Content-Sha256".to_string(), sha256_hex(body))
}

/// 后端列举前缀键（用途与上游 usage 子目录同构：`<prefix>/magpie/`）。
pub fn list_prefix(ep: &BackendEndpoint) -> String {
    backup_key(&ep.prefix)
        .rsplit('/')
        .next()
        .map(|_| format!("{}/", BACKUP_FOLDER))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(kind: BackendKind) -> BackendEndpoint {
        match kind {
            BackendKind::WebDav => BackendEndpoint::new(
                BackendKind::WebDav,
                "https://dav.jianguoyun.com/dav/",
                "",
                "",
                "",
            ),
            BackendKind::S3 => BackendEndpoint::new(
                BackendKind::S3,
                "https://s3.us-east-1.amazonaws.com",
                "my-bucket",
                "backups",
                "",
            ),
            BackendKind::AzureBlob => BackendEndpoint::new(
                BackendKind::AzureBlob,
                "https://acct.blob.core.windows.net",
                "containr",
                "proj",
                "",
            ),
            BackendKind::GitHub => BackendEndpoint::new(
                BackendKind::GitHub,
                "",
                "owner/repo",
                "sync",
                "main",
            ),
            BackendKind::GoogleDrive => BackendEndpoint::new(BackendKind::GoogleDrive, "", "", "", ""),
        }
    }

    #[test]
    fn backup_key_shapes() {
        assert_eq!(backup_key(""), "magpie/magpie.magpie-backup");
        assert_eq!(
            backup_key("backups/prod"),
            "backups/prod/magpie/magpie.magpie-backup"
        );
        assert_eq!(backup_key("/a/"), "a/magpie/magpie.magpie-backup");
    }

    #[test]
    fn webdav_url_and_headers_nutstore() {
        let u = object_url(&ep(BackendKind::WebDav)).unwrap();
        assert_eq!(
            u,
            "https://dav.jianguoyun.com/dav/magpie/magpie.magpie-backup"
        );
        let h = conditional_headers(BackendKind::WebDav, &PutCondition::CreateOnly);
        assert_eq!(h, vec![("If-None-Match".into(), "*".into())]);
        let h = conditional_headers(
            BackendKind::WebDav,
            &PutCondition::IfVersionMatch("\"etag-1\"".into()),
        );
        assert_eq!(h, vec![("If-Match".into(), "\"etag-1\"".into())]);
        let h = conditional_headers(BackendKind::WebDav, &PutCondition::Unconditional);
        assert!(h.is_empty());
    }

    #[test]
    fn s3_path_style_for_dot_bucket() {
        let mut e = ep(BackendKind::S3);
        e.bucket = "my.bucket.example".to_string();
        let u = s3_object_url(&e, &backup_key("")).unwrap();
        assert!(u.starts_with("https://s3.us-east-1.amazonaws.com/my.bucket.example/"));
        assert!(u.contains("magpie/magpie.magpie-backup"));
    }

    #[test]
    fn s3_virtual_hosted_for_plain_bucket() {
        let e = ep(BackendKind::S3);
        let u = s3_object_url(&e, &backup_key("")).unwrap();
        assert!(u.starts_with("https://my-bucket.s3.us-east-1.amazonaws.com/"));
        assert!(u.ends_with("magpie/magpie.magpie-backup"));
    }

    #[test]
    fn s3_bucket_url_path_style() {
        let mut e = ep(BackendKind::S3);
        e.bucket = "1.2.3.4".to_string();
        let u = s3_bucket_url(&e).unwrap();
        assert_eq!(u, "https://s3.us-east-1.amazonaws.com/1.2.3.4");
    }

    #[test]
    fn s3_condition_headers_and_digest_header() {
        let h = conditional_headers(BackendKind::S3, &PutCondition::CreateOnly);
        assert_eq!(h, vec![("If-None-Match".into(), "*".into())]);
        let h = conditional_headers(
            BackendKind::S3,
            &PutCondition::IfVersionMatch("v9".into()),
        );
        assert_eq!(h, vec![("If-Match".into(), "v9".into())]);
        let (name, val) = s3_content_sha256(b"body");
        assert_eq!(name, "X-Amz-Content-Sha256");
        assert_eq!(val, sha256_hex(b"body"));
    }

    #[test]
    fn azure_url_headers() {
        let u = object_url(&ep(BackendKind::AzureBlob)).unwrap();
        assert_eq!(
            u,
            "https://acct.blob.core.windows.net/containr/proj/magpie/magpie.magpie-backup"
        );
        let h = azure_write_headers(&PutCondition::IfVersionMatch("az-etag".into()));
        assert!(h.contains(&("x-ms-version".into(), AZURE_API_VERSION.into())));
        assert!(h.contains(&("x-ms-blob-type".into(), "BlockBlob".into())));
        assert!(h.contains(&("If-Match".into(), "az-etag".into())));
    }

    #[test]
    fn azure_create_only_header() {
        let h = azure_write_headers(&PutCondition::CreateOnly);
        assert!(h.contains(&("If-None-Match".into(), "*".into())));
    }

    #[test]
    fn github_contents_url_ref_query_and_body() {
        let e = ep(BackendKind::GitHub);
        let u = object_url(&e).unwrap();
        assert_eq!(
            u,
            "https://api.github.com/repos/owner/repo/contents/sync/magpie/magpie.magpie-backup"
        );
        let q = github_read_query(&e.branch);
        assert_eq!(q, vec![("ref".into(), "main".into())]);
        let q_empty = github_read_query("");
        assert!(q_empty.is_empty());
        let body = github_condition_body(&PutCondition::IfVersionMatch("blob-sha".into()));
        assert_eq!(body, serde_json::json!({ "sha": "blob-sha" }));
        let body_create = github_condition_body(&PutCondition::CreateOnly);
        assert!(body_create.as_object().unwrap().is_empty());
    }

    #[test]
    fn github_repo_validation() {
        let mut e = ep(BackendKind::GitHub);
        e.bucket = "justowner".to_string();
        assert!(object_url(&e).is_err());
    }

    #[test]
    fn drive_urls_and_query() {
        assert_eq!(drive_create_url(), "https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart");
        assert!(drive_update_url("file-123").contains("/upload/drive/v3/files/file-123?uploadType=media"));
        assert!(drive_meta_url("file-123").starts_with("https://www.googleapis.com/drive/v3/files/file-123"));
        assert!(drive_download_url("file-123").contains("alt=media"));
        let q = drive_query("magpie.magpie-backup", "folder-9");
        assert!(q.contains("name = 'magpie.magpie-backup'"));
        assert!(q.contains("'folder-9' in parents"));
        assert!(q.contains("trashed = false"));
    }

    #[test]
    fn drive_and_github_use_no_conditional_headers() {
        assert!(conditional_headers(BackendKind::GoogleDrive, &PutCondition::CreateOnly).is_empty());
        assert!(conditional_headers(
            BackendKind::GitHub,
            &PutCondition::IfVersionMatch("x".into())
        )
        .is_empty());
    }

    #[test]
    fn endpoint_validation_rejects_bad_scheme() {
        let e = BackendEndpoint::new(BackendKind::WebDav, "ftp://x", "", "", "");
        assert!(object_url(&e).is_err());
        let e2 = BackendEndpoint::new(BackendKind::WebDav, "", "", "", "");
        assert!(object_url(&e2).is_err());
    }

    #[test]
    fn list_prefix_ends_with_slash() {
        let e = ep(BackendKind::S3);
        assert!(list_prefix(&e).ends_with('/'));
    }

    #[test]
    fn s3_ipv4_host_forces_path_style() {
        let mut e = ep(BackendKind::S3);
        e.endpoint = "https://127.0.0.1:9000".into();
        let u = s3_object_url(&e, &backup_key("")).unwrap();
        assert!(u.starts_with("https://127.0.0.1:9000/my-bucket/"));
        assert!(u.contains("magpie/magpie.magpie-backup"));
    }

    #[test]
    fn s3_no_dot_host_forces_path_style() {
        let mut e = ep(BackendKind::S3);
        e.endpoint = "https://localhost:9000".into();
        let u = s3_object_url(&e, &backup_key("")).unwrap();
        assert!(u.starts_with("https://localhost:9000/my-bucket/"));
    }

    #[test]
    fn azure_empty_container_rejected() {
        let mut e = ep(BackendKind::AzureBlob);
        e.bucket = String::new();
        assert!(object_url(&e).is_err());
    }

    #[test]
    fn github_unconditional_body_is_empty() {
        let body = github_condition_body(&PutCondition::Unconditional);
        assert!(body.as_object().unwrap().is_empty());
        let body_create = github_condition_body(&PutCondition::CreateOnly);
        assert!(body_create.as_object().unwrap().is_empty());
    }

    #[test]
    fn drive_query_escapes_apostrophes() {
        let q = drive_query("o'neil.json", "folder'x");
        assert!(q.contains("name = 'o\\'neil.json'"));
        assert!(q.contains("'folder\\'x' in parents"));
    }

    #[test]
    fn github_contents_body_encodes_content_and_conditional_sha() {
        let body = github_contents_body(
            "magpie: sync a.json",
            b"payload",
            "main",
            &PutCondition::IfVersionMatch("blob-sha".into()),
            false,
        );
        assert_eq!(body["message"], "magpie: sync a.json");
        assert_eq!(body["branch"], "main");
        assert_eq!(body["sha"], "blob-sha");
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(body["content"].as_str().unwrap())
            .unwrap();
        assert_eq!(decoded, b"payload");
    }

    #[test]
    fn github_contents_body_create_has_no_sha_and_delete_has_no_content() {
        let create = github_contents_body(
            "init",
            b"x",
            "",
            &PutCondition::CreateOnly,
            false,
        );
        assert!(create.get("sha").is_none());
        assert!(create.get("branch").is_none());
        let remove = github_contents_body(
            "magpie: remove a.json",
            b"",
            "main",
            &PutCondition::Unconditional,
            true,
        );
        assert!(remove.get("content").is_none());
        assert_eq!(remove["branch"], "main");
    }
}
