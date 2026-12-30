//! 深链导入草稿事务与网页 fragment 导入桥（COMP-28 尾款）。
//!
//! - 草稿构造复用 `fusion_deeplink` 的真实解析器（不重复造解析器，避免白名单漂移）；
//! - 落盘走 `crypto_at_rest` 本机密封信封（`providers.json.enc`），回读校验一致；
//! - 预览/返回值绝不携带明文 `api_key`；插件深链只产出动作描述，不写盘、不安装。

use base64::engine::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

use crate::modules::crypto_at_rest;
use crate::modules::fusion_deeplink::{self, ParsedLink};

/// 解码后 payload 大小上限：256 KiB。
const MAX_PAYLOAD_BYTES: usize = 256 * 1024;
/// 预览 / 审计中视为敏感的键名。
const SECRET_KEYS: &[&str] = &[
    "apiKey",
    "api_key",
    "token",
    "access_token",
    "secret",
    "keys",
    "usageApiKey",
    "usageAccessToken",
];

/// 提供商导入草稿（内部落盘时整体密封；预览经 `redacted_preview_json` 脱敏）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderImportDraft {
    pub name: String,
    pub client: String,
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: Option<String>,
    pub extra: Value,
}

fn query_part(deeplink: &str) -> &str {
    let after_q = deeplink.split_once('?').map(|(_, q)| q).unwrap_or(deeplink);
    after_q.split_once('#').map(|(q, _)| q).unwrap_or(after_q)
}

/// 构造提供商导入草稿。远程 `configUrl` 直接拒绝；MCP 类标记 `kind: mcp`。
pub fn build_provider_import_draft(deeplink: &str) -> Result<ProviderImportDraft, String> {
    let pairs = fusion_deeplink::parse_query_pairs(query_part(deeplink));
    if pairs.contains_key("configUrl") {
        return Err(
            "unsupported_config_url: 远程 configUrl 尚未支持，请使用内联配置（Base64）".to_string(),
        );
    }

    let link = fusion_deeplink::parse(deeplink).map_err(|e| e.to_string())?;
    match link {
        ParsedLink::MagpieProvider(p) => {
            let name = p
                .name
                .clone()
                .or(p.preset.clone())
                .ok_or_else(|| "缺少 name（或 preset）".to_string())?;
            let extra = json!({
                "preset": p.preset,
                "region": p.region,
                "responses": p.responses,
                "anthropic": p.anthropic,
                "gemini": p.gemini,
                "website": p.website,
                "catalog": p.catalog,
                "icon": p.icon,
                "balance": p.balance,
                "balance_path": p.balance_path,
                "balance_method": p.balance_method,
            });
            Ok(ProviderImportDraft {
                name,
                client: "magpie".to_string(),
                base_url: p.chat.or(p.website).unwrap_or_default(),
                api_key: p.key,
                model: p.models,
                extra,
            })
        }
        ParsedLink::CcSwitch(req) => match req.resource {
            fusion_deeplink::CcResource::Mcp => Ok(ProviderImportDraft {
                name: req.apps.clone().unwrap_or_else(|| "mcp".to_string()),
                client: "mcp".to_string(),
                base_url: String::new(),
                api_key: None,
                model: None,
                extra: json!({
                    "kind": "mcp",
                    "config": req.config,
                    "config_format": req.config_format,
                    "dangerousCommand": true,
                }),
            }),
            fusion_deeplink::CcResource::Provider => {
                let name = req.name.clone().ok_or_else(|| "缺少 name".to_string())?;
                let extra = json!({
                    "resource": "provider",
                    "notes": req.notes,
                    "haikuModel": req.haiku_model,
                    "sonnetModel": req.sonnet_model,
                    "opusModel": req.opus_model,
                    "fableModel": req.fable_model,
                    "apiFormat": req.api_format,
                    "icon": req.icon,
                    "usageEnabled": req.usage_enabled,
                    "usageBaseUrl": req.usage_base_url,
                });
                Ok(ProviderImportDraft {
                    name,
                    client: req.app.clone().unwrap_or_else(|| "ccswitch".to_string()),
                    base_url: req.homepage.or(req.endpoint).unwrap_or_default(),
                    api_key: req.api_key,
                    model: req.model,
                    extra,
                })
            }
            other => Err(format!(
                "unsupported_resource: cc-switch 资源类型 {:?} 暂不支持导入",
                other
            )),
        },
        ParsedLink::MagpiePlugin(_) => Err(
            "plugin 深链请走 resolve_plugin_deeplink_action，不进入提供商导入".to_string(),
        ),
    }
}

fn redact_value(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, val) in map {
                if SECRET_KEYS.contains(&k.as_str()) {
                    out.insert(k.clone(), json!("***"));
                } else {
                    out.insert(k.clone(), redact_value(val));
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(redact_value).collect()),
        _ => v.clone(),
    }
}

fn extra_has_secret(v: &Value) -> bool {
    match v {
        Value::Object(map) => map.iter().any(|(k, val)| {
            SECRET_KEYS.contains(&k.as_str())
                && val.as_str().map(|s| !s.is_empty()).unwrap_or(false)
                || extra_has_secret(val)
        }),
        Value::Array(arr) => arr.iter().any(extra_has_secret),
        _ => false,
    }
}

impl ProviderImportDraft {
    /// 脱敏预览 JSON：`api_key` 替换为 `"***"`（无密钥为 null），`extra` 内敏感键一并脱敏。
    pub fn redacted_preview_json(&self) -> Value {
        json!({
            "name": self.name,
            "client": self.client,
            "base_url": self.base_url,
            "model": self.model,
            "api_key": match &self.api_key {
                Some(k) if !k.is_empty() => json!("***"),
                _ => Value::Null,
            },
            "extra": redact_value(&self.extra),
        })
    }

    /// 审计：草稿（含 extra）中是否仍含明文密钥原文。
    pub fn contains_plaintext_secret_json(&self) -> bool {
        self.api_key.as_ref().map(|k| !k.is_empty()).unwrap_or(false) || extra_has_secret(&self.extra)
    }
}

fn providers_file(store_dir: &Path) -> PathBuf {
    store_dir.join("fusion-deeplink").join("providers.json.enc")
}

/// 应用草稿到本地密封存储。
///
/// - `confirm=false`：不写盘，返回脱敏预览（磁盘文件不变）；
/// - `confirm=true`：按 `(name, base_url)` 幂等去重写入 `providers.json.enc`；
///   `overwrite=false` 已存在则报错，`overwrite=true` 更新；回读校验一致后返回。
///   返回值不含明文 `api_key`。
pub fn apply_provider_import_draft(
    draft: &ProviderImportDraft,
    store_dir: &Path,
    confirm: bool,
    overwrite: bool,
) -> Result<Value, String> {
    let file = providers_file(store_dir);

    if !confirm {
        return Ok(json!({
            "ok": true,
            "confirmed": false,
            "imported": false,
            "preview": draft.redacted_preview_json(),
        }));
    }

    let parent = file
        .parent()
        .ok_or_else(|| "存储路径无父目录".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;

    let mut list: Vec<Value> = match crypto_at_rest::open_file_checked(&file)
        .map_err(|e| format!("读取密封存储: {e}"))?
    {
        Some(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("解析存储 JSON: {e}"))?,
        None => Vec::new(),
    };

    let key = (draft.name.clone(), draft.base_url.clone());
    let existing = list.iter().position(|entry| {
        entry.get("name").and_then(|n| n.as_str()) == Some(&key.0)
            && entry.get("base_url").and_then(|b| b.as_str()) == Some(&key.1)
    });

    if let Some(idx) = existing {
        if !overwrite {
            return Err(format!(
                "provider_exists: 提供商「{}」已存在（overwrite=false）",
                draft.name
            ));
        }
        list[idx] = serde_json::to_value(draft).map_err(|e| e.to_string())?;
    } else {
        list.push(serde_json::to_value(draft).map_err(|e| e.to_string())?);
    }

    let plaintext = serde_json::to_vec(&list).map_err(|e| e.to_string())?;
    crypto_at_rest::seal_file(&file, &plaintext).map_err(|e| format!("密封落盘: {e}"))?;

    // 回读校验：条目存在且 api_key 与草稿一致（信封内密文，不落明文到返回值）。
    let read_back: Vec<Value> = crypto_at_rest::open_file_checked(&file)
        .map_err(|e| format!("回读密封存储: {e}"))?
        .ok_or_else(|| "回读为空".to_string())
        .and_then(|b| serde_json::from_slice(&b).map_err(|e| format!("回读 JSON: {e}")))?;
    let found = read_back.iter().find(|entry| {
        entry.get("name").and_then(|n| n.as_str()) == Some(draft.name.as_str())
            && entry.get("base_url").and_then(|b| b.as_str()) == Some(draft.base_url.as_str())
    });
    match found {
        Some(entry) => {
            let stored_key = entry.get("api_key").and_then(|k| k.as_str());
            if stored_key != draft.api_key.as_deref() {
                return Err("回读校验失败：api_key 不一致".to_string());
            }
        }
        None => return Err("回读校验失败：条目未找到".to_string()),
    }

    Ok(json!({
        "ok": true,
        "confirmed": true,
        "imported": true,
        "providerName": draft.name,
        "path": file.to_string_lossy().into_owned(),
    }))
}

/// 插件深链跳转保护：只产出 `open_plugin_detail` 动作描述，绝不写盘 / 安装。
pub fn resolve_plugin_deeplink_action(deeplink: &str) -> Result<Value, String> {
    let name = fusion_deeplink::parse_magpie_plugin(deeplink).map_err(|e| e.to_string())?;
    Ok(json!({
        "action": "open_plugin_detail",
        "name": name,
        "autoInstall": false,
    }))
}

fn decode_b64(s: &str) -> Result<Vec<u8>, String> {
    use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
    for eng in [URL_SAFE_NO_PAD, URL_SAFE, STANDARD] {
        if let Ok(b) = eng.decode(s) {
            return Ok(b);
        }
    }
    Err("base64 解码失败（非法字符或长度）".to_string())
}

/// 网页 fragment 导入桥：支持完整 URL（`https://.../import#...`）或裸 `#fragment`。
///
/// 提取 `resource=` / `config=`（base64url 或 base64 JSON）或 `data=`（内联 JSON），
/// 校验解码后 JSON 结构与大小（≤256 KiB）；fragment 中出现未编码明文
/// `apiKey=` / `token=` 等键时标记 `requiresExplicitConfirm: true` 并脱敏回显。
pub fn parse_web_import_fragment(input: &str) -> Result<Value, String> {
    let trimmed = input.trim();
    let fragment = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let idx = trimmed
            .rfind('#')
            .ok_or_else(|| "远程 URL 缺少内联 fragment（#…），拒绝远程拉取".to_string())?;
        &trimmed[idx + 1..]
    } else {
        trimmed.strip_prefix('#').unwrap_or(trimmed)
    };

    let pairs = fusion_deeplink::parse_query_pairs(fragment);
    let encoded = pairs
        .get("resource")
        .or_else(|| pairs.get("config"))
        .cloned();
    let raw_data = pairs.get("data").cloned();

    let decoded_bytes: Vec<u8>;
    let payload: Value;
    if let Some(b64) = encoded.clone() {
        decoded_bytes = decode_b64(&b64)?;
        if decoded_bytes.len() > MAX_PAYLOAD_BYTES {
            return Err("payload 超过 256 KiB 上限".to_string());
        }
        payload = serde_json::from_slice(&decoded_bytes)
            .map_err(|e| format!("解码后内容不是合法 JSON: {e}"))?;
    } else if let Some(data) = raw_data {
        payload = serde_json::from_str(&data).map_err(|e| format!("data 不是合法 JSON: {e}"))?;
        decoded_bytes = data.into_bytes();
        if decoded_bytes.len() > MAX_PAYLOAD_BYTES {
            return Err("payload 超过 256 KiB 上限".to_string());
        }
    } else {
        return Err("fragment 缺少 resource / config / data 参数".to_string());
    }

    // 明文密钥参数扫描（未编码键名出现在 fragment 中）。
    let secret_keys: Vec<&str> = pairs
        .keys()
        .filter(|k| SECRET_KEYS.contains(&k.as_str()))
        .map(|k| k.as_str())
        .collect();
    let requires_explicit_confirm = !secret_keys.is_empty();

    let dangerous_command = payload
        .get("mcpServers")
        .is_some()
        || payload.get("kind").and_then(|v| v.as_str()) == Some("mcp")
        || pairs.get("resource").map(|r| r == "mcp").unwrap_or(false);

    let preview = if requires_explicit_confirm {
        redact_value(&payload)
    } else {
        payload.clone()
    };

    let raw_inline_base64 = if requires_explicit_confirm {
        Value::Null
    } else {
        match encoded {
            Some(s) => json!(s),
            None => Value::Null,
        }
    };

    Ok(json!({
        "ok": true,
        "payload": preview,
        "rawInlineBase64": raw_inline_base64,
        "requiresExplicitConfirm": requires_explicit_confirm,
        "dangerousCommand": dangerous_command,
    }))
}
