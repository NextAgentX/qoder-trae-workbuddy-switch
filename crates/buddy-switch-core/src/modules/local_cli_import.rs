//! 本机 CLI 配置 opt-in 导入为普通 Provider（第六轮 R6-4）。
//!
//! ## 合规口径（红线）
//! - **opt-in**：仅用户在界面显式点击「预览」/「导入」时才读取对应来源；启动不扫描、
//!   不后台自动扩池，也不读取任何未被用户选中的来源。
//! - **只读**：只 `read_to_string` 源配置文件，绝不写回 / 修改任何 CLI 文件。
//! - **脱敏**：预览 / 导入响应 / 错误信息只回掩码 key；明文凭据不进清单、日志、审计。
//! - **失败降级**：单源缺失 / 损坏不影响其他源；单候选缺地址 / 密钥时跳过并记原因，
//!   不拖累同一来源的其它候选。
//!
//! 受合规红线阻断的来源（agy / Antigravity）**不读取任何本机登录态**，预览直接返回
//! `blocked` + 规则出处 + 替代路径；导入调用直接返回带码错误。

use crate::modules::{config, providers, jsonutil};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const SOURCE_CODEBUDDY: &str = "codebuddy";
pub const SOURCE_OMP: &str = "omp";
pub const SOURCE_GROKBUILD: &str = "grokbuild";
pub const SOURCE_AGY: &str = "agy";

/// 受阻断来源的规则出处（与 `docs/specs/NEXT-DIRECTIONS-2026-12.md` /
/// `docs/specs/NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md` 行号一一对应）。
const AGY_EVIDENCE: [&str; 4] = [
    "docs/specs/NEXT-DIRECTIONS-2026-12.md:226",
    "docs/specs/NEXT-DIRECTIONS-2026-12.md:292",
    "docs/specs/NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md:29",
    "docs/specs/NEXT-DIRECTIONS-PHASE2-PLATFORM-2026-12.md:36",
];

/// 可注入的本机 CLI 路径 / 环境覆盖。生产走 [`LocalCliEnv::from_env`]，
/// 测试用 [`LocalCliEnv::new`] 指向临时目录，避免读真实用户目录、避免并发污染环境变量。
#[derive(Debug, Clone, Default)]
pub struct LocalCliEnv {
    home: PathBuf,
    codebuddy_dir: Option<String>,
    grok_home: Option<String>,
    omp_root: Option<String>,
    omp_profile: Option<String>,
    omp_agent_dir: Option<String>,
}

impl LocalCliEnv {
    /// 从真实进程环境解析（home 取 [`config::home_dir`]；各 CLI 目录优先读环境变量）。
    pub fn from_env() -> Self {
        Self {
            home: config::home_dir(),
            codebuddy_dir: env_opt("CODEBUDDY_CONFIG_DIR"),
            grok_home: env_opt("GROK_HOME"),
            omp_root: env_opt("PI_CONFIG_DIR"),
            omp_profile: env_opt("OMP_PROFILE").or_else(|| env_opt("PI_PROFILE")),
            omp_agent_dir: env_opt("PI_CODING_AGENT_DIR"),
        }
    }

    /// 测试 / 注入专用：所有 CLI 目录回落 `home` 下的默认相对位置。
    pub fn new(home: PathBuf) -> Self {
        Self {
            home,
            codebuddy_dir: None,
            grok_home: None,
            omp_root: None,
            omp_profile: None,
            omp_agent_dir: None,
        }
    }
}

fn env_opt(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn codebuddy_dir(e: &LocalCliEnv) -> PathBuf {
    e.codebuddy_dir
        .clone()
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| e.home.join(".codebuddy"))
}

fn grok_dir(e: &LocalCliEnv) -> PathBuf {
    e.grok_home
        .clone()
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| e.home.join(".grok"))
}

fn omp_root(e: &LocalCliEnv) -> PathBuf {
    match &e.omp_root {
        Some(d) if !d.is_empty() => e.home.join(d),
        _ => e.home.join(".omp"),
    }
}

fn omp_agent_dir(e: &LocalCliEnv) -> PathBuf {
    // 对齐 magpie `internal/agent/omp.go`：profile 优先；否则绝对 PI_CODING_AGENT_DIR；
    // 否则 root/agent。
    if let Some(profile) = e.omp_profile.as_deref().filter(|p| is_valid_profile(p)) {
        return omp_root(e).join("profiles").join(profile).join("agent");
    }
    if let Some(d) = e.omp_agent_dir.as_deref() {
        if Path::new(d).is_absolute() {
            return PathBuf::from(d);
        }
    }
    omp_root(e).join("agent")
}

fn is_valid_profile(p: &str) -> bool {
    !p.is_empty() && p != "default"
}

fn source_path(e: &LocalCliEnv, source: &str) -> PathBuf {
    match source {
        SOURCE_CODEBUDDY => codebuddy_dir(e).join("models.json"),
        SOURCE_OMP => omp_agent_dir(e).join("models.yml"),
        SOURCE_GROKBUILD => grok_dir(e).join("config.toml"),
        _ => PathBuf::new(),
    }
}

fn label_of(source: &str) -> &'static str {
    match source {
        SOURCE_CODEBUDDY => "CodeBuddy CLI",
        SOURCE_OMP => "omp",
        SOURCE_GROKBUILD => "Grok Build",
        SOURCE_AGY => "Antigravity",
        _ => "未知",
    }
}

/// 剥掉完整端点后缀（`/chat/completions` / `/messages` / `/responses`），
/// 与 core `providers_http::normalize_base_url` 同口径；本地内联以避免依赖私有模块。
fn normalize_base_url(input: &str) -> String {
    let trimmed = input.trim().trim_end_matches('/');
    let stripped = trimmed
        .strip_suffix("/chat/completions")
        .or_else(|| trimmed.strip_suffix("/messages"))
        .or_else(|| trimmed.strip_suffix("/responses"))
        .unwrap_or(trimmed);
    stripped.to_string()
}

fn display_path(e: &LocalCliEnv, abs: &Path) -> String {
    abs.strip_prefix(&e.home)
        .map(|p| format!("~/{}", p.display()))
        .unwrap_or_else(|_| abs.display().to_string())
}

/// 解析后的内部候选；明文 key 仅在内存中保留到落库，对外一律走 [`ParsedCandidate::preview_value`]。
#[derive(Debug, Clone)]
struct ParsedCandidate {
    source: String,
    raw_id: String,
    name: String,
    base_url: String,
    api_format: String,
    key: String,
    models: Vec<String>,
}

/// 单源解析结果：可导入候选 + 被明确跳过的条目（带原因，供预览只读展示，不进入导入白名单）。
#[derive(Debug, Clone, Default)]
pub(crate) struct ParseOutcome {
    candidates: Vec<ParsedCandidate>,
    pub(crate) skipped: Vec<Value>,
}

impl ParseOutcome {
    fn push_skipped(&mut self, name: &str, reason: String) {
        self.skipped.push(json!({ "name": name, "reason": reason }));
    }

    pub(crate) fn skipped(&self) -> &[Value] {
        &self.skipped
    }
}

impl ParsedCandidate {
    fn provider_id(&self) -> String {
        stable_id(&self.source, &self.raw_id, &self.base_url)
    }

    /// 预览 / 导入对外输出：key 只给掩码，绝不回明文。
    fn preview_value(&self) -> Value {
        json!({
            "id": self.provider_id(),
            "name": self.name,
            "baseUrl": self.base_url,
            "apiFormat": self.api_format,
            "apiKeyMasked": providers::mask_secret(&self.key),
            "models": self.models,
        })
    }
}

/// FNV-1a 64 → 12 位十六进制：同来源 / 同原始 id / 同地址得到稳定 id，
/// 重复导入更新同一台账条目；`local-<source>-<hash>` 不与内置保留命名空间冲突。
fn stable_id(source: &str, raw_id: &str, base_url: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in format!("{source}\0{raw_id}\0{base_url}").bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("local-{source}-{hash:012x}")
}

/// 预览条目尾部可选字段（错误 / 合规出处 / 替代路径），打包成结构避免 `entry` 参数过多。
#[derive(Default)]
struct EntryTail {
    error: Option<String>,
    evidence: Option<Value>,
    alternative: Option<String>,
}

fn entry(
    source: &str,
    path: String,
    status: &str,
    candidates: Vec<Value>,
    skipped: Vec<Value>,
    tail: &EntryTail,
) -> Value {
    json!({
        "source": source,
        "label": label_of(source),
        "status": status,
        "path": path,
        "candidates": candidates,
        "skipped": skipped,
        "error": tail.error,
        "evidence": tail.evidence,
        "alternative": tail.alternative,
    })
}

fn blocked_agy() -> Value {
    json!({
        "source": SOURCE_AGY,
        "label": label_of(SOURCE_AGY),
        "status": "blocked",
        "path": Value::Null,
        "candidates": Vec::<Value>::new(),
        "skipped": Vec::<Value>::new(),
        "error": "Antigravity / agy 登录态属合规红线：不读取、不复用本机凭据，也不模拟桌面客户端协议 / 指纹。",
        "evidence": AGY_EVIDENCE,
        "alternative": "如需接入 Antigravity，请走本机官方 agy CLI 驱动（既有 agy-cli adapter 路径）：由官方 CLI 自行完成鉴权，本应用不读取 / 复用其登录态，不做桌面客户端伪装。",
    })
}

fn read_text(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("读取文件失败：{e}"))
}

fn model_id(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| jsonutil::opt_str(v, "id"))
}

// ---------------------------------------------------------------------------
// 各来源解析（纯函数；文本 / 共享 key 注入，便于单测）
// ---------------------------------------------------------------------------

fn parse_codebuddy(text: &str) -> Result<ParseOutcome, String> {
    let v: Value =
        serde_json::from_str(text).map_err(|e| format!("models.json JSON 解析失败：{e}"))?;
    let arr = v
        .get("models")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out = ParseOutcome::default();
    for item in &arr {
        let Some(raw_id) = jsonutil::opt_str(item, "id") else { continue };
        let Some(url) = jsonutil::opt_str(item, "url") else { continue };
        let Some(key) = jsonutil::opt_str(item, "apiKey").filter(|k| !k.is_empty()) else { continue };
        let base_url = normalize_base_url(&url);
        if base_url.is_empty() {
            continue;
        }
        let name = jsonutil::opt_str(item, "name").unwrap_or_else(|| raw_id.clone());
        out.candidates.push(ParsedCandidate {
            source: SOURCE_CODEBUDDY.to_string(),
            raw_id: raw_id.clone(),
            name: format!("CodeBuddy · {name}"),
            base_url,
            api_format: "openai-chat".to_string(),
            key,
            models: vec![raw_id],
        });
    }
    Ok(out)
}

/// 已知 omp `api` 类型 → core 支持的 apiFormat；未知类型返回 `None`（显式跳过，不静默回落 openai-chat）。
fn map_omp_api(raw: &str) -> Option<&'static str> {
    match raw.to_ascii_lowercase().as_str() {
        "openai-completions" | "openai-chat" | "chat_completions" => Some("openai-chat"),
        "openai-responses" | "responses" => Some("openai-responses"),
        "anthropic" | "anthropic-messages" | "messages" | "claude" => Some("anthropic"),
        "google-generative-ai" | "gemini" | "google" => Some("gemini"),
        _ => None,
    }
}

fn parse_omp(text: &str) -> Result<ParseOutcome, String> {
    let v: Value =
        serde_yaml::from_str(text).map_err(|e| format!("models.yml YAML 解析失败：{e}"))?;
    let Some(map) = v.get("providers").and_then(Value::as_object) else {
        return Ok(ParseOutcome::default());
    };
    let mut out = ParseOutcome::default();
    for (name, entry) in map {
        let Some(base_url) = jsonutil::opt_str(entry, "baseUrl")
            .filter(|u| !u.is_empty())
            .map(|u| normalize_base_url(&u))
        else {
            continue;
        };
        // magpie 注入的 keyless 回环 provider（auth: none）不导入为本机 key。
        let auth = jsonutil::opt_str(entry, "auth").unwrap_or_default();
        if auth == "none" {
            continue;
        }
        let Some(key) = jsonutil::opt_str(entry, "apiKey").filter(|k| !k.is_empty()) else {
            continue;
        };
        let api = jsonutil::opt_str(entry, "api").unwrap_or_default();
        let Some(api_format) = map_omp_api(&api) else {
            out.push_skipped(name, format!("unsupported_omp_api:{api}"));
            continue;
        };
        let models = entry
            .get("models")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(model_id).collect())
            .unwrap_or_default();
        out.candidates.push(ParsedCandidate {
            source: SOURCE_OMP.to_string(),
            raw_id: name.clone(),
            name: format!("omp · {name}"),
            base_url,
            api_format: api_format.to_string(),
            key,
            models,
        });
    }
    Ok(out)
}

fn map_grok_backend(raw: &str) -> &'static str {
    match raw.to_ascii_lowercase().trim() {
        "responses" => "openai-responses",
        "messages" | "anthropic" => "anthropic",
        _ => "openai-chat",
    }
}

/// 解析 grokbuild `config.toml`。
///
/// 收紧策略（R7）：**只导入模型条目自带非空 `api_key` 的模型**；缺自带 key 的条目显式跳过，
/// 不再回退 `auth.json` 共享登录态 key（避免把同一登录态凭据复制到多条台账）。本函数不读取
/// `auth.json`。
fn parse_grokbuild(text: &str) -> Result<ParseOutcome, String> {
    let doc = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| format!("config.toml TOML 解析失败：{e}"))?;
    let Some(model_table) = doc.get("model").and_then(|m| m.as_table()) else {
        return Ok(ParseOutcome::default());
    };
    let mut out = ParseOutcome::default();
    for (id, entry) in model_table.iter() {
        let id_str = id.to_string();
        let Some(base_url) = entry
            .get("base_url")
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(normalize_base_url)
        else {
            continue;
        };
        let Some(key) = entry
            .get("api_key")
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
        else {
            out.push_skipped(id_str.as_str(), "grokbuild_missing_api_key".to_string());
            continue;
        };
        let model = entry
            .get("model")
            .and_then(|x| x.as_str())
            .unwrap_or(id_str.as_str())
            .trim()
            .to_string();
        let name = entry
            .get("name")
            .and_then(|x| x.as_str())
            .unwrap_or(model.as_str())
            .trim()
            .to_string();
        let backend = entry
            .get("api_backend")
            .and_then(|x| x.as_str())
            .unwrap_or("chat_completions");
        out.candidates.push(ParsedCandidate {
            source: SOURCE_GROKBUILD.to_string(),
            raw_id: id_str,
            name: format!("Grok Build · {name}"),
            base_url,
            api_format: map_grok_backend(backend).to_string(),
            key,
            models: vec![model],
        });
    }
    Ok(out)
}

fn load_parsed(e: &LocalCliEnv, source: &str) -> Result<ParseOutcome, String> {
    match source {
        SOURCE_CODEBUDDY => {
            let text = read_text(&source_path(e, source))?;
            parse_codebuddy(&text)
        }
        SOURCE_OMP => {
            let text = read_text(&source_path(e, source))?;
            parse_omp(&text)
        }
        SOURCE_GROKBUILD => {
            let text = read_text(&grok_dir(e).join("config.toml"))?;
            parse_grokbuild(&text)
        }
        other => Err(providers::coded_error(
            "local_cli_unknown_source",
            format!("未知的本机 CLI 来源：{other}"),
        )),
    }
}

/// 后台自动同步复用：解析指定来源（不读 agy / auth.json）。错误口径与预览一致。
pub(crate) fn parse_source(e: &LocalCliEnv, source: &str) -> Result<ParseOutcome, String> {
    load_parsed(e, source)
}

/// 后台自动同步复用：来源对应的配置文件绝对路径（不存在时路径仍返回，供指纹判定）。
pub(crate) fn source_file(e: &LocalCliEnv, source: &str) -> PathBuf {
    match source {
        SOURCE_GROKBUILD => grok_dir(e).join("config.toml"),
        _ => source_path(e, source),
    }
}

/// 后台自动同步复用：来源文件的展示路径（相对 home，`~/...`）。
pub(crate) fn display_source_path(e: &LocalCliEnv, source: &str) -> String {
    display_path(e, &source_file(e, source))
}

// ---------------------------------------------------------------------------
// 对外入口
// ---------------------------------------------------------------------------

/// 预览全部可导入来源。**永不因单源失败整体报错**：缺失 / 损坏 / 空 / 阻断各自降级。
pub fn preview_local_cli_providers() -> Value {
    preview_with_env(&LocalCliEnv::from_env())
}

/// 注入路径版预览（测试 / 复用）。
pub fn preview_with_env(e: &LocalCliEnv) -> Value {
    let sources: Vec<Value> = [
        SOURCE_CODEBUDDY,
        SOURCE_OMP,
        SOURCE_GROKBUILD,
        SOURCE_AGY,
    ]
    .iter()
    .map(|s| preview_source(e, s))
    .collect();
    json!({ "sources": sources })
}

fn preview_source(e: &LocalCliEnv, source: &str) -> Value {
    if source == SOURCE_AGY {
        return blocked_agy();
    }
    let path = source_path(e, source);
    if !path.exists() {
        return entry(
            source,
            display_path(e, &path),
            "not_found",
            Vec::new(),
            Vec::new(),
            &EntryTail::default(),
        );
    }
    match load_parsed(e, source) {
        Ok(outcome) if outcome.candidates.is_empty() => entry(
            source,
            display_path(e, &path),
            "empty",
            Vec::new(),
            outcome.skipped,
            &EntryTail::default(),
        ),
        Ok(outcome) => entry(
            source,
            display_path(e, &path),
            "ok",
            outcome.candidates.iter().map(|c| c.preview_value()).collect(),
            outcome.skipped,
            &EntryTail::default(),
        ),
        Err(err) => entry(
            source,
            display_path(e, &path),
            "parse_error",
            Vec::new(),
            Vec::new(),
            &EntryTail { error: Some(err), ..Default::default() },
        ),
    }
}

/// 把选中候选导入既有 Provider 台账。`candidate_ids` 为预览候选 id 白名单；
/// `None` 表示全部（前端始终显式传选中 id）。响应不回明文 key。
pub fn import_local_cli_providers(
    source: &str,
    candidate_ids: Option<&[String]>,
) -> Result<Value, String> {
    import_with_env(&LocalCliEnv::from_env(), source, candidate_ids)
}

/// 注入路径版导入（测试 / 复用）。
pub fn import_with_env(
    e: &LocalCliEnv,
    source: &str,
    candidate_ids: Option<&[String]>,
) -> Result<Value, String> {
    if source == SOURCE_AGY {
        return Err(providers::coded_error(
            "local_cli_source_blocked",
            "Antigravity / agy 登录态属合规红线，不读取 / 不复用本机凭据；替代见本机官方 agy CLI 驱动。",
        ));
    }
    let parsed = load_parsed(e, source).map_err(|err| {
        providers::coded_error("local_cli_parse_error", err)
    })?;
    let selected: Vec<&ParsedCandidate> = match candidate_ids {
        Some(ids) => parsed
            .candidates
            .iter()
            .filter(|c| ids.iter().any(|x| x == &c.provider_id()))
            .collect(),
        None => parsed.candidates.iter().collect(),
    };
    if selected.is_empty() {
        return Ok(json!({
            "ok": true,
            "source": source,
            "imported": Vec::<Value>::new(),
            "skipped": [{ "reason": "未选中任何候选（或候选在当前配置下不可用）" }],
        }));
    }

    let mut imported = Vec::new();
    let mut skipped = Vec::new();
    for cand in selected {
        let payload = json!({
            "id": cand.provider_id(),
            "name": cand.name,
            "baseUrl": cand.base_url,
            "apiKey": cand.key,
            "apiFormat": cand.api_format,
            "models": cand.models,
            "enabled": true,
            "notes": format!("由本机 {label} CLI 配置 opt-in 导入；导入过程只读，未修改 CLI 文件。", label = label_of(source)),
        });
        match providers::save(payload) {
            Ok(saved) => imported.push(json!({
                "id": saved.get("id").and_then(Value::as_str).unwrap_or(&cand.provider_id()),
                "name": saved.get("name").and_then(Value::as_str).unwrap_or(&cand.name),
                "baseUrl": saved.get("baseUrl").and_then(Value::as_str).unwrap_or(&cand.base_url),
                "apiKeyMasked": providers::mask_secret(&cand.key),
            })),
            Err(err) => skipped.push(json!({
                "id": cand.provider_id(),
                "reason": redact(&err, &cand.key),
            })),
        }
    }
    Ok(json!({ "ok": true, "source": source, "imported": imported, "skipped": skipped }))
}

/// 错误信息兜底脱敏：即便上游错误意外夹带明文 key，也替换掉。
fn redact(message: &str, secret: &str) -> String {
    if secret.is_empty() {
        return message.to_string();
    }
    message.replace(secret, "<redacted>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture_home() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(path, content).expect("write fixture");
    }

    #[test]
    fn codebuddy_parse_success_and_masked() {
        let home = fixture_home();
        let env = LocalCliEnv::new(home.path().to_path_buf());
        write(
            &codebuddy_dir(&env).join("models.json"),
            r#"{
              "models": [
                {
                  "id": "deepseek-chat",
                  "name": "DeepSeek",
                  "vendor": "deepseek",
                  "apiKey": "sk-codebuddy-secret-1234567890",
                  "url": "https://api.example.com/v1/chat/completions",
                  "maxInputTokens": 64000
                },
                { "id": "missing-url", "apiKey": "sk-x" }
              ],
              "availableModels": []
            }"#,
        );
        let preview = preview_with_env(&env);
        let source = preview["sources"]
            .as_array()
            .and_then(|a| a.iter().find(|s| s["source"] == SOURCE_CODEBUDDY))
            .expect("codebuddy source");
        assert_eq!(source["status"], "ok");
        let candidates = source["candidates"].as_array().expect("candidates");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0]["baseUrl"], "https://api.example.com/v1");
        assert_eq!(candidates[0]["apiFormat"], "openai-chat");
        assert_eq!(candidates[0]["models"], json!(["deepseek-chat"]));
        // 明文 key 不得出现在预览 JSON 字符串中。
        let text = preview.to_string();
        assert!(!text.contains("sk-codebuddy-secret-1234567890"));
        assert!(candidates[0]["apiKeyMasked"].as_str().unwrap().contains("•"));
    }

    #[test]
    fn omp_parse_success_and_skips_keyless_none() {
        let home = fixture_home();
        let env = LocalCliEnv::new(home.path().to_path_buf());
        write(
            &omp_agent_dir(&env).join("models.yml"),
            r#"providers:
  my-openai:
    baseUrl: https://omp.example.com/v1
    api: openai-responses
    auth: apiKey
    apiKey: omp-key-secret-abcdef
    models:
      - id: gpt-4o
        name: GPT-4o
  magpie-loopback:
    baseUrl: http://127.0.0.1:31234/v1
    api: openai-completions
    auth: none
"#,
        );
        let preview = preview_with_env(&env);
        let source = preview["sources"]
            .as_array()
            .and_then(|a| a.iter().find(|s| s["source"] == SOURCE_OMP))
            .expect("omp source");
        assert_eq!(source["status"], "ok");
        let candidates = source["candidates"].as_array().expect("candidates");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0]["apiFormat"], "openai-responses");
        assert_eq!(candidates[0]["models"], json!(["gpt-4o"]));
        assert!(!preview.to_string().contains("omp-key-secret-abcdef"));
    }

    #[test]
    fn omp_skips_unknown_api_with_reason_and_keeps_known() {
        let home = fixture_home();
        fs::create_dir_all(home.path().join(".buddy-switch")).expect("store dir");
        let _guard = config::HomeOverrideGuard::set(home.path());
        let env = LocalCliEnv::new(home.path().to_path_buf());
        write(
            &omp_agent_dir(&env).join("models.yml"),
            r#"providers:
  known-openai:
    baseUrl: https://known.example.com/v1
    api: openai-completions
    auth: apiKey
    apiKey: known-key-111111
    models:
      - id: k-1
  weird-provider:
    baseUrl: https://weird.example.com/v1
    api: cosmic-vortex
    auth: apiKey
    apiKey: weird-key-222222
"#,
        );
        let preview = preview_with_env(&env);
        let source = preview["sources"]
            .as_array()
            .and_then(|a| a.iter().find(|s| s["source"] == SOURCE_OMP))
            .expect("omp source");
        assert_eq!(source["status"], "ok");
        let candidates = source["candidates"].as_array().expect("candidates");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0]["name"], "omp · known-openai");
        assert_eq!(candidates[0]["apiFormat"], "openai-chat");
        let skipped = source["skipped"].as_array().expect("skipped");
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0]["name"], "weird-provider");
        assert_eq!(skipped[0]["reason"], "unsupported_omp_api:cosmic-vortex");
        assert!(!preview.to_string().contains("weird-key-222222"));

        // 导入只落已知候选；未知 api 条目不在白名单、不落库。
        let ids: Vec<String> = candidates
            .iter()
            .map(|c| c["id"].as_str().unwrap().to_string())
            .collect();
        let imported = import_with_env(&env, SOURCE_OMP, Some(&ids)).expect("import 成功");
        assert_eq!(imported["imported"].as_array().unwrap().len(), 1);
        assert_eq!(imported["skipped"].as_array().unwrap().len(), 0);
        let list = providers::list(json!({})).expect("list");
        let saved = list["providers"].as_array().unwrap();
        assert_eq!(saved.len(), 1);
        assert!(saved[0]["name"].as_str().unwrap().contains("known-openai"));
    }

    #[test]
    fn grokbuild_requires_own_api_key_and_skips_keyless_models() {
        let home = fixture_home();
        let env = LocalCliEnv::new(home.path().to_path_buf());
        // 共享登录态 key 仍在本机 auth.json，但收紧策略下默认路径不读取、不回落。
        write(
            &grok_dir(&env).join("auth.json"),
            r#"{ "signed-in": { "key": "grok-shared-key-0987654321", "email": "u@example.com" } }"#,
        );
        write(
            &grok_dir(&env).join("config.toml"),
            r#"[model."grok-2"]
model = "grok-2"
name = "Grok 2"
base_url = "https://grok.example.com/v1"
api_key = "grok-own-key-22222222"
api_backend = "responses"

[model."grok-keyless"]
model = "grok-keyless"
name = "Grok Keyless"
base_url = "https://keyless.example.com/v1"
"#,
        );
        let preview = preview_with_env(&env);
        let source = preview["sources"]
            .as_array()
            .and_then(|a| a.iter().find(|s| s["source"] == SOURCE_GROKBUILD))
            .expect("grok source");
        assert_eq!(source["status"], "ok");
        let candidates = source["candidates"].as_array().expect("candidates");
        // 仅自带 api_key 的 grok-2 成为候选；缺 key 的 grok-keyless 被跳过。
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0]["name"], "Grok Build · Grok 2");
        assert_eq!(candidates[0]["apiFormat"], "openai-responses");
        let skipped = source["skipped"].as_array().expect("skipped");
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0]["name"], "grok-keyless");
        assert_eq!(skipped[0]["reason"], "grokbuild_missing_api_key");
        // 共享登录态 key 与自带 key 都不得出现在预览文本中。
        let text = preview.to_string();
        assert!(!text.contains("grok-shared-key-0987654321"));
    }

    #[test]
    fn missing_file_is_not_found() {
        let home = fixture_home();
        let env = LocalCliEnv::new(home.path().to_path_buf());
        let preview = preview_with_env(&env);
        for s in preview["sources"].as_array().unwrap() {
            if s["source"] == SOURCE_AGY {
                assert_eq!(s["status"], "blocked");
                continue;
            }
            assert_eq!(s["status"], "not_found", "{} 应为 not_found", s["source"]);
            assert!(s["candidates"].as_array().unwrap().is_empty());
        }
    }

    #[test]
    fn corrupt_file_is_parse_error_and_does_not_touch_other_sources() {
        let home = fixture_home();
        let env = LocalCliEnv::new(home.path().to_path_buf());
        write(&codebuddy_dir(&env).join("models.json"), "{ not json");
        // omp / grok 目录缺失，应各自 not_found，而不是整体报错。
        let preview = preview_with_env(&env);
        let sources = preview["sources"].as_array().unwrap();
        let cb = sources
            .iter()
            .find(|s| s["source"] == SOURCE_CODEBUDDY)
            .expect("codebuddy");
        assert_eq!(cb["status"], "parse_error");
        assert!(cb["error"].as_str().unwrap().contains("JSON"));
        let omp = sources
            .iter()
            .find(|s| s["source"] == SOURCE_OMP)
            .expect("omp");
        assert_eq!(omp["status"], "not_found");
    }

    #[test]
    fn agy_is_blocked_and_never_read() {
        let home = fixture_home();
        let env = LocalCliEnv::new(home.path().to_path_buf());
        let preview = preview_with_env(&env);
        let agy = preview["sources"]
            .as_array()
            .and_then(|a| a.iter().find(|s| s["source"] == SOURCE_AGY))
            .expect("agy");
        assert_eq!(agy["status"], "blocked");
        assert!(agy["evidence"].as_array().unwrap().len() == 4);
        assert!(agy["alternative"].as_str().unwrap().contains("agy CLI"));
        // 导入 agy 必须被拒绝，且不读任何本机登录态。
        let err = import_with_env(&env, SOURCE_AGY, None).expect_err("agy 应被阻断");
        assert!(err.contains("local_cli_source_blocked"));
    }

    #[test]
    fn import_selected_writes_provider_and_is_idempotent() {
        let home = fixture_home();
        // providers::save 落到隔离的 store 目录，避免污染真实数据。
        fs::create_dir_all(home.path().join(".buddy-switch")).expect("store dir");
        let _guard = config::HomeOverrideGuard::set(home.path());
        let env = LocalCliEnv::new(home.path().to_path_buf());
        write(
            &codebuddy_dir(&env).join("models.json"),
            r#"{"models":[
              {"id":"m-a","name":"模型 A","apiKey":"import-key-aaaaaaaa","url":"https://a.example.com/chat/completions"},
              {"id":"m-b","name":"模型 B","apiKey":"import-key-bbbbbbbb","url":"https://b.example.com/chat/completions"}
            ]}"#,
        );
        let preview = preview_with_env(&env);
        let cb = preview["sources"]
            .as_array()
            .and_then(|a| a.iter().find(|s| s["source"] == SOURCE_CODEBUDDY))
            .expect("cb");
        let ids: Vec<String> = cb["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .take(1)
            .map(|c| c["id"].as_str().unwrap().to_string())
            .collect();

        let first = import_with_env(&env, SOURCE_CODEBUDDY, Some(&ids)).expect("import 成功");
        assert_eq!(first["imported"].as_array().unwrap().len(), 1);
        assert_eq!(first["skipped"].as_array().unwrap().len(), 0);
        assert!(!first.to_string().contains("import-key-aaaaaaaa"));

        // 重复导入同一 id：命中同一台账条目，不产生第二条。
        let second = import_with_env(&env, SOURCE_CODEBUDDY, Some(&ids)).expect("重复导入");
        assert_eq!(second["imported"].as_array().unwrap().len(), 1);
        let list = providers::list(json!({})).expect("list");
        let saved = list["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"].as_str().unwrap() == ids[0]);
        assert!(saved.is_some(), "台账应存在导入条目");
        assert_eq!(saved.unwrap()["enabled"], json!(true));
    }

    #[test]
    fn env_override_dirs_are_respected() {
        let home = fixture_home();
        let custom = home.path().join("custom-codebuddy");
        let env = LocalCliEnv {
            home: home.path().to_path_buf(),
            codebuddy_dir: Some(custom.to_string_lossy().to_string()),
            grok_home: None,
            omp_root: None,
            omp_profile: None,
            omp_agent_dir: None,
        };
        write(
            &custom.join("models.json"),
            r#"{"models":[{"id":"x","apiKey":"env-override-key","url":"https://x.example.com/chat/completions"}]}"#,
        );
        let preview = preview_with_env(&env);
        let cb = preview["sources"]
            .as_array()
            .and_then(|a| a.iter().find(|s| s["source"] == SOURCE_CODEBUDDY))
            .expect("cb");
        assert_eq!(cb["status"], "ok");
        assert!(cb["path"].as_str().unwrap().contains("custom-codebuddy"));
    }
}
