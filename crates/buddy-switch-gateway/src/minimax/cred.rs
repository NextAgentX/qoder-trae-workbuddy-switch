//! MiniMax web 凭据读取：复用 checkin-all secrets 的同一份长期 JWT，不存第二份。
//!
//! 路径解析与 checkin-all `lib/paths.js` 同构：`$CHECKIN_ALL_HOME`（可空）
//! → `~/.local/share/checkin-all/secrets.json`。

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct MinimaxWebCred {
    pub token: String,
    pub uuid: String,
    pub device_id: String,
    pub user_id: String,
}

#[derive(Debug)]
pub enum CredError {
    /// secrets 文件不存在。
    Missing(PathBuf),
    /// secrets 里没有 `checkin.manual.minimaxWeb` 或字段不全。
    NoEntry(PathBuf),
    /// secrets 解析失败。
    Parse(String),
}

impl std::fmt::Display for CredError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CredError::Missing(path) => write!(f, "secrets 文件不存在: {}", path.display()),
            CredError::NoEntry(path) => write!(
                f,
                "secrets 里没有 checkin.manual.minimaxWeb（{}）",
                path.display()
            ),
            CredError::Parse(why) => write!(f, "secrets 解析失败: {why}"),
        }
    }
}

impl std::error::Error for CredError {}

impl MinimaxWebCred {
    /// 读 checkin-all secrets 的 `checkin.manual.minimaxWeb`。
    pub fn load() -> Result<Self, CredError> {
        let path = secrets_path();
        let text = std::fs::read_to_string(&path).map_err(|_| CredError::Missing(path.clone()))?;
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| CredError::Parse(error.to_string()))?;
        let entry = &value["checkin"]["manual"]["minimaxWeb"];
        let get = |key: &str| entry[key].as_str().unwrap_or_default().trim().to_owned();
        let cred = Self {
            token: get("token"),
            uuid: get("uuid"),
            device_id: get("deviceId"),
            user_id: get("userId"),
        };
        if cred.token.is_empty() || cred.uuid.is_empty() || cred.device_id.is_empty() {
            return Err(CredError::NoEntry(path));
        }
        Ok(cred)
    }
}

fn secrets_path() -> PathBuf {
    if let Ok(home) = std::env::var("CHECKIN_ALL_HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home).join("secrets.json");
        }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join(".local/share/checkin-all/secrets.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_or_missing_entry() {
        let dir = std::env::temp_dir().join(format!("mm-cred-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("secrets.json");
        std::fs::write(&file, r#"{"checkin":{"manual":{}}}"#).unwrap();
        unsafe { std::env::set_var("CHECKIN_ALL_HOME", &dir) };
        let error = MinimaxWebCred::load().err().expect("应报 NoEntry");
        unsafe { std::env::remove_var("CHECKIN_ALL_HOME") };
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(matches!(error, CredError::NoEntry(_)), "实际: {error}");
    }
}
