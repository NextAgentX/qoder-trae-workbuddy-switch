//! 原值只留在已有写前备份。状态只追加首次备份定位、内容摘要和最后写入摘要。
use super::*;
use crate::modules::txn_write::{commit, TxnFile};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
struct FileVersion {
    path_hash: String,
    // 空字符串明确表示首次写入前没有文件；缺字段不是「不存在」。
    backup: String,
    original_hash: String,
    last_hash: String,
}

fn hash(text: &str) -> String {
    hex_encode(&Sha256::digest(text.as_bytes()))
}

fn conflict() -> String {
    "接入配置已修改或删除，或首次备份缺失、损坏。已停止操作，请核对配置与历史备份。".into()
}

pub(super) fn valid(spec: &AgentTargetSpec, state: &Value) -> bool {
    state["target"] == spec.id
        && state["managed"].is_object()
        && state["binding"].is_boolean()
        && state["baseline"].is_array()
        && state["fingerprint"] == fingerprint_of(&state["managed"])
        && state["baselineHash"]
            == fingerprint_of(&json!([
                spec.id,
                state["binding"],
                state["fingerprint"],
                state["baseline"]
            ]))
}

fn previous(
    spec: &AgentTargetSpec,
    base: Option<&Path>,
    binding: bool,
) -> Result<Option<(Value, Vec<FileVersion>)>, String> {
    let state = load_state(spec, base);
    let has_binding = base.is_none() && crate::modules::agent_bindings::has_binding(spec.id)?;
    if has_binding && (!binding || state.is_none()) {
        return Err("已有 Agent 绑定，请在绑定页核对接入记录和备份。".into());
    }
    let Some(state) = state else {
        if state_record_path(spec, base)
            .try_exists()
            .map_err(|_| conflict())?
        {
            return Err(conflict());
        }
        return Ok(None);
    };
    if !valid(spec, &state) {
        return Err(conflict());
    }
    if state["binding"] != binding {
        return Err("接入归属不同，请先从原入口（Agent 绑定或客户端接入）还原。".into());
    }
    let files = serde_json::from_value(state["baseline"].clone()).map_err(|_| conflict())?;
    Ok(Some((state, files)))
}

impl FileVersion {
    fn original(
        &self,
        spec: &AgentTargetSpec,
        base: Option<&Path>,
        path: &Path,
    ) -> Result<String, String> {
        if self.path_hash != hash(&path.to_string_lossy()) {
            return Err(conflict());
        }
        let text = if self.backup.is_empty() {
            String::new()
        } else {
            let id = uuid::Uuid::parse_str(&self.backup).map_err(|_| conflict())?;
            let file = backups_dir(spec, base)
                .join(id.simple().to_string())
                .join(path.file_name().ok_or_else(conflict)?);
            std::fs::read_to_string(file).map_err(|_| conflict())?
        };
        if hash(&text) != self.original_hash {
            return Err(conflict());
        }
        Ok(text)
    }
}

pub(super) fn prepare<'a>(
    spec: &AgentTargetSpec,
    base: Option<&Path>,
    binding: bool,
    files: impl ExactSizeIterator<Item = (&'a Path, &'a ExistingFile, &'a str)> + Clone,
) -> Result<(Value, Vec<String>), String> {
    let previous = previous(spec, base, binding)?;
    if previous
        .as_ref()
        .is_some_and(|(_, versions)| versions.len() != files.len())
    {
        return Err(conflict());
    }
    let mut versions = Vec::new();
    let mut ids = Vec::new();
    for (index, (path, old, rendered)) in files.clone().enumerate() {
        let mut version = if let Some((state, previous)) = &previous {
            let version = &previous[index];
            let original = version.original(spec, base, path)?;
            if !old.existed || hash(&old.text) != version.last_hash {
                if spec.id != "claude-code" {
                    return Err(conflict());
                }
                merge_json(spec.id, &original, &old.text, &state["managed"]["0"])?;
            }
            version.clone()
        } else {
            FileVersion {
                path_hash: hash(&path.to_string_lossy()),
                backup: String::new(),
                original_hash: hash(&old.text),
                last_hash: String::new(),
            }
        };
        if old.existed {
            let id = write_backup(spec, base, path, &old.text)?;
            if previous.is_none() {
                version.backup = id.clone();
            }
            ids.push(id);
        }
        version.last_hash = hash(rendered);
        versions.push(version);
    }
    for (path, old, _) in files {
        let live = read_existing(path).map_err(|_| conflict())?;
        if live.existed != old.existed || live.text != old.text {
            return Err(conflict());
        }
    }
    Ok((json!(versions), ids))
}

fn merge_json(id: &str, original: &str, current: &str, managed: &Value) -> Result<String, String> {
    let before: Value = if original.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(original).map_err(|_| conflict())?
    };
    let mut live: Value = serde_json::from_str(current).map_err(|_| conflict())?;
    match id {
        "claude-code" => {
            let env = live
                .get_mut("env")
                .and_then(Value::as_object_mut)
                .ok_or_else(conflict)?;
            let fields = managed.as_object().ok_or_else(conflict)?;
            for key in [
                "ANTHROPIC_BASE_URL",
                "ANTHROPIC_AUTH_TOKEN",
                "ANTHROPIC_MODEL",
            ] {
                if env.get(key) != Some(fields.get(key).ok_or_else(conflict)?) {
                    return Err(conflict());
                }
                if let Some(value) = before["env"].get(key) {
                    env.insert(key.into(), value.clone());
                } else {
                    env.remove(key);
                }
            }
            if !before["env"].is_object() {
                if !env.is_empty() && before.get("env").is_some() {
                    return Err(conflict());
                }
                if env.is_empty() {
                    live.as_object_mut().ok_or_else(conflict)?.remove("env");
                    if let Some(value) = before.get("env") {
                        live["env"] = value.clone();
                    }
                }
            }
        }
        "copilot" => {
            let providers = live
                .get_mut("providers")
                .and_then(Value::as_array_mut)
                .ok_or_else(conflict)?;
            let ours = |entry: &&Value| entry["name"] == MANAGED_ID;
            if providers
                .iter()
                .filter(ours)
                .ne(managed.as_array().ok_or_else(conflict)?.iter())
            {
                return Err(conflict());
            }
            providers.retain(|entry| !ours(&entry));
            if let Some(prior) = before.get("providers") {
                providers.extend(
                    prior
                        .as_array()
                        .ok_or_else(conflict)?
                        .iter()
                        .filter(ours)
                        .cloned(),
                );
            }
        }
        _ => return Err(conflict()),
    }
    Ok(format!(
        "{}\n",
        serde_json::to_string_pretty(&live).map_err(|_| conflict())?
    ))
}

pub(super) fn restore(
    spec: &AgentTargetSpec,
    base: Option<&Path>,
    binding: bool,
    paths: Vec<PathBuf>,
) -> Result<Value, String> {
    let (state, versions) = previous(spec, base, binding)?.ok_or_else(conflict)?;
    if versions.len() != paths.len() || paths.is_empty() {
        return Err(conflict());
    }
    let mut writes = Vec::new();
    let mut originals = Vec::new();
    for (path, version) in paths.iter().zip(versions) {
        let original = version.original(spec, base, path)?;
        let current = std::fs::read_to_string(path).map_err(|_| conflict())?;
        let restored = if hash(&current) != version.last_hash || spec.id == "claude-code" {
            merge_json(spec.id, &original, &current, &state["managed"]["0"])?
        } else if version.backup.is_empty() {
            match path.extension().and_then(|ext| ext.to_str()) {
                Some("json" | "jsonc") => "{}\n".into(),
                Some("yml") if spec.id == "dsh" => "[]\n".into(),
                _ => String::new(),
            }
        } else {
            original
        };
        writes.push(TxnFile {
            path: path.clone(),
            content: restored.into_bytes(),
        });
        originals.push(current);
    }
    let mut backups = Vec::new();
    for (path, text) in paths.iter().zip(&originals) {
        backups.push(write_backup(spec, base, path, text)?);
    }
    for (path, text) in paths.iter().zip(&originals) {
        if std::fs::read_to_string(path).map_err(|_| conflict())? != *text {
            return Err(conflict());
        }
    }
    commit(&writes, &state_dir(spec, base).join("txn")).map_err(|e| write_failed(&paths[0], &e))?;
    let state_path = state_record_path(spec, base);
    if writes
        .iter()
        .any(|file| std::fs::read(&file.path).ok().as_ref() != Some(&file.content))
        || load_state(spec, base).as_ref() != Some(&state)
        || std::fs::remove_file(&state_path).is_err()
    {
        for (file, old) in writes.iter().zip(originals).rev() {
            if std::fs::read(&file.path).ok().as_ref() == Some(&file.content) {
                atomic_write(&file.path, &old)
                    .map_err(|e| write_failed(&file.path, &e.to_string()))?;
            }
        }
        return Err(write_failed(
            &state_path,
            "还原回读或清理接入记录失败，请核对备份",
        ));
    }
    Ok(
        json!({"target": spec.id, "name": spec.name, "restored": true, "hadFile": true,
        "backupId": backups.first(), "path": paths[0], "removed": paths.len()}),
    )
}
