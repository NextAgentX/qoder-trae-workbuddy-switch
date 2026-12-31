//! 文件事务的短期确认凭据。只保留计划摘要，不缓存配置明文。
use crate::modules::fusion_config_io::{
    plan_config_write, write_config_transactional, ConfigIoOptions, WriteItem,
};
use crate::modules::fusion_txn_recovery::util::sha256_hex;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

static PLANS: Mutex<VecDeque<(String, Instant, String)>> = Mutex::new(VecDeque::new());
const STALE: &str = "配置计划已失效或文件已变化，请重新预览";

pub fn validate_relative(path: &str) -> Result<(), String> {
    if path.split('/').any(|s| {
        s.is_empty()
            || s.trim() != s
            || s.ends_with('.')
            || s.contains(['\\', ':'])
            || s.chars().any(char::is_control)
    }) {
        return Err("path escapes store dir or is invalid".into());
    }
    Ok(())
}

// 不创建 store；拒绝软链（包括悬空链）和 Windows junction。
fn check_path(home: &Path, path: &Path) -> Result<(), String> {
    let mut current = home.to_owned();
    let relative = path.strip_prefix(home).map_err(|_| STALE)?;
    for part in std::iter::once(std::ffi::OsStr::new("")).chain(relative.iter()) {
        if !part.is_empty() {
            current.push(part);
        }
        let meta = match current.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(_) => return Err("无法检查配置目标".into()),
        };
        #[cfg(windows)]
        if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
            return Err("配置路径不得包含重解析点".into());
        }
        if !(meta.is_dir() || (current == path && meta.is_file() && meta.len() <= 4 << 20)) {
            return Err("配置路径类型或文件大小不受支持".into());
        }
    }
    Ok(())
}

fn field_diff(before: Option<&[u8]>, after: &[u8]) -> Option<Value> {
    type Fields = serde_json::Map<String, Value>;
    let old: Fields = serde_json::from_slice(before.unwrap_or(b"{}")).ok()?;
    let new: Fields = serde_json::from_slice(after).ok()?;
    // 任意键名也可能携带秘密，只展示顶层字段变动数。
    Some(json!({
        "added": new.keys().filter(|k| !old.contains_key(*k)).count(),
        "removed": old.keys().filter(|k| !new.contains_key(*k)).count(),
        "changed": new.iter().filter(|(k,v)| old.get(*k).is_some_and(|o| o != *v)).count(),
    }))
}

pub fn execute(
    home: &Path,
    root: &str,
    raw: &str,
    mut items: Vec<WriteItem>,
    confirm: bool,
    id: Option<String>,
) -> Result<Value, String> {
    let expected = if confirm {
        let id = id.as_deref().ok_or(STALE)?;
        let mut plans = PLANS.lock().map_err(|_| STALE)?;
        let i = plans.iter().position(|p| p.0 == id).ok_or(STALE)?;
        let (_, created, digest) = plans.remove(i).ok_or(STALE)?;
        if created.elapsed() > Duration::from_secs(300) {
            return Err(STALE.into());
        }
        Some(digest)
    } else {
        None
    };
    let txn = home.join("txn-journal/fusion-exec-config");
    check_path(home, &txn.join(".config-io.lock"))?;
    for item in &items {
        check_path(home, &item.path)?;
    }
    let opts = ConfigIoOptions::default();
    let plan = plan_config_write(&items, &opts)
        .map_err(|_| "配置预检失败，请检查格式与目标版本并重新预览")?;
    let digest = sha256_hex(
        &serde_json::to_vec(&(root, sha256_hex(raw.as_bytes()), &plan.targets))
            .map_err(|_| STALE)?,
    );
    if let Some(expected) = expected {
        if digest != expected {
            return Err(STALE.into());
        }
    }
    let mut files = Vec::new();
    for (item, target) in items.iter_mut().zip(&plan.targets) {
        if item.path != target.resolved_target {
            return Err(STALE.into());
        }
        let before = if target.before_existed {
            let bytes = std::fs::read(&item.path).map_err(|_| STALE)?;
            if Some(sha256_hex(&bytes)) != target.before_sha256 {
                return Err(STALE.into());
            }
            Some(bytes)
        } else {
            None
        };
        item.expected_before_sha256 = Some(
            target
                .before_sha256
                .clone()
                .unwrap_or_else(|| "missing".into()),
        );
        files.push(json!({
            "path": item.path.strip_prefix(home.join(root)).map_err(|_| STALE)?.to_string_lossy().replace('\\', "/"),
            "action": target.action, "bytes": target.bytes_len,
            "beforeSha256": target.before_sha256, "afterSha256": target.after_sha256,
            "fields": field_diff(before.as_deref(), &item.content),
        }));
    }
    if !confirm {
        let id = uuid::Uuid::new_v4().to_string();
        let mut plans = PLANS.lock().map_err(|_| STALE)?;
        if plans.len() >= 128 {
            plans.pop_front();
        }
        plans.push_back((id.clone(), Instant::now(), digest));
        return Ok(json!({"ok":true,"confirmed":false,"applied":false,
            "preview":{"targetRoot":root,"planId":id,"files":files}}));
    }
    let outcome = write_config_transactional(&txn, &items, &opts)
        .map_err(|_| "事务未完成，请核对文件状态并重新预览")?;
    for (item, file) in items.iter().zip(&mut files) {
        check_path(home, &item.path)?;
        let bytes = std::fs::read(&item.path).map_err(|_| "写后回读失败，请检查目标文件")?;
        if bytes != item.content {
            return Err("写后回读不一致，请检查目标文件".into());
        }
        file["readbackSha256"] = json!(sha256_hex(&bytes));
    }
    Ok(
        json!({"ok":true,"confirmed":true,"applied":true,"targetRoot":root,"planId":id,
        "writtenCount":files.iter().filter(|f| f["action"] != "noop").count(),"files":files,
        "txn":{"committed":outcome.committed,"recoveredRolledBack":outcome.recovered_rolled_back}}),
    )
}
