//! CC Switch 上游固定 DDL 表元数据与 `app_type` 归一。
//!
//! 表清单、主键、列名与顺序逐字摘自上游固定 SHA
//! `c4c6674d53fcbe511d9880bd089f2ee062ab169a` 的
//! `src-tauri/src/database/schema.rs`（`create_tables_on_conn_unbatched` 内 17 张
//! `CREATE TABLE IF NOT EXISTS`），golden 对照文件见 `data/cc_tables_ddl.json`。

use serde::{Deserialize, Serialize};

/// 一张上游表的结构化元数据。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableSpec {
    /// 表名（与 DDL 完全一致）。
    pub name: &'static str,
    /// 主键列（按 DDL `PRIMARY KEY (...)` 顺序）。
    pub primary_key: &'static [&'static str],
    /// 业务列（按 DDL 列定义顺序）。
    pub columns: &'static [&'static str],
}

/// 上游 `schema.rs` 基础建表函数实际创建的全部常驻表（共 17 张）。
///
/// 注：`backup.rs` 的 `SYNC_SKIP_TABLES` / `SYNC_PRESERVE_TABLES` 是 WebDAV 同步
/// 维度的跳过/保留子集，不是完整迁移清单；完整清单以 `schema.rs` 的建表语句为准。
pub const TABLE_SPECS: &[TableSpec] = &[
    TableSpec {
        name: "providers",
        primary_key: &["id", "app_type"],
        columns: &[
            "id",
            "app_type",
            "name",
            "settings_config",
            "website_url",
            "category",
            "created_at",
            "sort_index",
            "notes",
            "icon",
            "icon_color",
            "meta",
            "is_current",
            "in_failover_queue",
        ],
    },
    TableSpec {
        name: "provider_endpoints",
        primary_key: &["id"],
        columns: &["id", "provider_id", "app_type", "url", "added_at"],
    },
    TableSpec {
        name: "mcp_servers",
        primary_key: &["id"],
        columns: &[
            "id",
            "name",
            "server_config",
            "description",
            "homepage",
            "docs",
            "tags",
            "enabled_claude",
            "enabled_codex",
            "enabled_gemini",
            "enabled_grokbuild",
            "enabled_opencode",
            "enabled_mcode",
            "enabled_agy",
            "enabled_kimi",
            "enabled_dsh",
            "enabled_copilot",
            "enabled_workbuddy",
            "enabled_codebuddy",
            "enabled_hermes",
            "enabled_pi",
            "enabled_omp",
            "enabled_zcode",
            "enabled_qoder",
            "enabled_stepcode",
        ],
    },
    TableSpec {
        name: "prompts",
        primary_key: &["id", "app_type"],
        columns: &[
            "id",
            "app_type",
            "name",
            "content",
            "description",
            "enabled",
            "created_at",
            "updated_at",
        ],
    },
    TableSpec {
        name: "skills",
        primary_key: &["id"],
        columns: &[
            "id",
            "name",
            "description",
            "directory",
            "repo_owner",
            "repo_name",
            "repo_branch",
            "readme_url",
            "enabled_claude",
            "enabled_codex",
            "enabled_gemini",
            "enabled_grokbuild",
            "enabled_opencode",
            "enabled_mcode",
            "enabled_agy",
            "enabled_kimi",
            "enabled_dsh",
            "enabled_copilot",
            "enabled_workbuddy",
            "enabled_codebuddy",
            "enabled_zcode",
            "enabled_qoder",
            "enabled_stepcode",
            "enabled_hermes",
            "installed_at",
            "content_hash",
            "updated_at",
            "repo_host",
        ],
    },
    TableSpec {
        name: "skill_repos",
        primary_key: &["owner", "name"],
        columns: &["owner", "name", "branch", "enabled", "host"],
    },
    TableSpec {
        name: "settings",
        primary_key: &["key"],
        columns: &["key", "value"],
    },
    TableSpec {
        name: "proxy_config",
        primary_key: &["app_type"],
        columns: &[
            "app_type",
            "proxy_enabled",
            "listen_address",
            "listen_port",
            "enable_logging",
            "enabled",
            "auto_failover_enabled",
            "max_retries",
            "streaming_first_byte_timeout",
            "streaming_idle_timeout",
            "non_streaming_timeout",
            "circuit_failure_threshold",
            "circuit_success_threshold",
            "circuit_timeout_seconds",
            "circuit_error_rate_threshold",
            "circuit_min_requests",
            "default_cost_multiplier",
            "pricing_model_source",
            "created_at",
            "updated_at",
        ],
    },
    TableSpec {
        name: "provider_health",
        primary_key: &["provider_id", "app_type"],
        columns: &[
            "provider_id",
            "app_type",
            "is_healthy",
            "consecutive_failures",
            "last_success_at",
            "last_failure_at",
            "last_error",
            "updated_at",
        ],
    },
    TableSpec {
        name: "proxy_request_logs",
        primary_key: &["request_id"],
        columns: &[
            "request_id",
            "provider_id",
            "app_type",
            "model",
            "request_model",
            "pricing_model",
            "reasoning_effort",
            "pricing_tier",
            "input_tokens",
            "output_tokens",
            "cache_read_tokens",
            "cache_creation_tokens",
            "input_token_semantics",
            "input_cost_usd",
            "output_cost_usd",
            "cache_read_cost_usd",
            "cache_creation_cost_usd",
            "total_cost_usd",
            "latency_ms",
            "first_token_ms",
            "duration_ms",
            "status_code",
            "error_message",
            "session_id",
            "provider_type",
            "is_streaming",
            "cost_multiplier",
            "created_at",
            "data_source",
        ],
    },
    TableSpec {
        name: "model_pricing",
        primary_key: &["model_id"],
        columns: &[
            "model_id",
            "display_name",
            "input_cost_per_million",
            "output_cost_per_million",
            "cache_read_cost_per_million",
            "cache_creation_cost_per_million",
        ],
    },
    TableSpec {
        name: "stream_check_logs",
        primary_key: &["id"],
        columns: &[
            "id",
            "provider_id",
            "provider_name",
            "app_type",
            "status",
            "success",
            "message",
            "response_time_ms",
            "http_status",
            "model_used",
            "retry_count",
            "tested_at",
        ],
    },
    TableSpec {
        name: "proxy_live_backup",
        primary_key: &["app_type"],
        columns: &["app_type", "original_config", "backed_up_at"],
    },
    TableSpec {
        name: "usage_daily_rollups",
        primary_key: &["date", "app_type", "provider_id", "model", "request_model", "pricing_model"],
        columns: &[
            "date",
            "app_type",
            "provider_id",
            "model",
            "request_model",
            "pricing_model",
            "request_count",
            "success_count",
            "input_tokens",
            "output_tokens",
            "cache_read_tokens",
            "cache_creation_tokens",
            "input_token_semantics",
            "total_cost_usd",
            "avg_latency_ms",
        ],
    },
    TableSpec {
        name: "session_log_sync",
        primary_key: &["file_path"],
        columns: &[
            "file_path",
            "last_modified",
            "last_line_offset",
            "last_synced_at",
            "last_byte_offset",
            "last_tail_fingerprint",
            "parser_state",
            "reasoning_effort_synced",
        ],
    },
    TableSpec {
        name: "session_usage_dedup",
        primary_key: &["data_source", "request_id"],
        columns: &["data_source", "request_id", "semantic_id", "has_entry_id"],
    },
    TableSpec {
        name: "profiles",
        primary_key: &["id"],
        columns: &["id", "name", "payload", "sort_order", "created_at", "updated_at"],
    },
];

/// `TABLE_SPECS.len()`：上游基础建表函数创建的常驻表数量（以源码为准，17 张）。
pub const MIGRATED_TABLE_COUNT: usize = TABLE_SPECS.len();

/// 按表名查元数据。
pub fn spec_for(table: &str) -> Option<&'static TableSpec> {
    TABLE_SPECS.iter().find(|s| s.name == table)
}

/// 上游 `AppType` 的 20 个规范 ID（摘自 `app_config.rs` `AppType::ALL` / `spec().id`）。
pub const APP_TYPE_IDS: &[&str] = &[
    "claude",
    "claude-desktop",
    "codex",
    "gemini",
    "grokbuild",
    "opencode",
    "openclaw",
    "hermes",
    "pi",
    "mcode",
    "kimi",
    "dsh",
    "agy",
    "omp",
    "copilot",
    "workbuddy",
    "codebuddy",
    "zcode",
    "qoder",
    "stepcode",
];

/// 别名 → 规范 ID，别名表与上游 `impl FromStr for AppType`（`app_config.rs:659-693`）
/// 逐字一致；解析前统一 `trim().to_lowercase()`。
const APP_TYPE_ALIASES: &[(&str, &str)] = &[
    ("claude-desktop", "claude-desktop"),
    ("claude_desktop", "claude-desktop"),
    ("claudedesktop", "claude-desktop"),
    ("codex", "codex"),
    ("gemini", "gemini"),
    ("grokbuild", "grokbuild"),
    ("grok-build", "grokbuild"),
    ("grok_build", "grokbuild"),
    ("grok", "grokbuild"),
    ("opencode", "opencode"),
    ("openclaw", "openclaw"),
    ("hermes", "hermes"),
    ("pi", "pi"),
    ("mcode", "mcode"),
    ("kimi", "kimi"),
    ("kimi-code", "kimi"),
    ("dsh", "dsh"),
    ("deepseek-harness", "dsh"),
    ("agy", "agy"),
    ("antigravity", "agy"),
    ("antigravity-cli", "agy"),
    ("omp", "omp"),
    ("oh-my-pi", "omp"),
    ("oh_my_pi", "omp"),
    ("ohmypi", "omp"),
    ("copilot", "copilot"),
    ("copilot-cli", "copilot"),
    ("github-copilot", "copilot"),
    ("github-copilot-cli", "copilot"),
    ("workbuddy", "workbuddy"),
    ("work-buddy", "workbuddy"),
    ("work_buddy", "workbuddy"),
    ("codebuddy", "codebuddy"),
    ("codebuddy-code", "codebuddy"),
    ("codebuddy_code", "codebuddy"),
    ("zcode", "zcode"),
    ("z-code", "zcode"),
    ("z_code", "zcode"),
    ("qoder", "qoder"),
    ("qoder-cli", "qoder"),
    ("qodercli", "qoder"),
    ("stepcode", "stepcode"),
    ("step-code", "stepcode"),
    ("step_code", "stepcode"),
];

/// 把任意 `app_type` 输入归一为上游规范 ID；未知值返回明确错误。
///
/// 规则来源：上游 `FromStr for AppType`——先 `trim` 再小写，再匹配规范 ID 或别名表。
pub fn normalize_app_type(raw: &str) -> Result<&'static str, String> {
    let normalized = raw.trim().to_lowercase();
    if normalized.is_empty() {
        return Err("empty app_type".to_string());
    }
    if APP_TYPE_IDS.contains(&normalized.as_str()) {
        return Ok(APP_TYPE_IDS
            .iter()
            .copied()
            .find(|id| *id == normalized.as_str())
            .expect("id present"));
    }
    for (alias, canonical) in APP_TYPE_ALIASES {
        if *alias == normalized.as_str() {
            return Ok(canonical);
        }
    }
    Err(format!("unsupported app_type: '{raw}'"))
}

/// 用于 JSON 台账持久化的辅助：把 `Value` 序列化为字符串（失败返回空串）。
pub fn value_to_string(v: &serde_json::Value) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

/// 让 schema 元数据可被序列化落盘（测试/报告场景）。
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PortableTableSpec {
    pub name: String,
    pub primary_key: Vec<String>,
    pub columns: Vec<String>,
}

impl PortableTableSpec {
    pub fn from_static(spec: &TableSpec) -> Self {
        Self {
            name: spec.name.to_string(),
            primary_key: spec.primary_key.iter().map(|s| s.to_string()).collect(),
            columns: spec.columns.iter().map(|s| s.to_string()).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const GOLDEN: &str = include_str!("data/cc_tables_ddl.json");

    #[test]
    fn table_specs_match_golden_ddl_excerpt() {
        let golden: Value = serde_json::from_str(GOLDEN).expect("golden JSON parses");
        let tables = golden["tables"].as_array().expect("tables array");
        assert_eq!(tables.len(), TABLE_SPECS.len(), "table count drift");
        for (golden_table, spec) in tables.iter().zip(TABLE_SPECS.iter()) {
            assert_eq!(golden_table["name"], Value::String(spec.name.to_string()));
            let gpk: Vec<String> = golden_table["primary_key"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_string())
                .collect();
            let spk: Vec<String> = spec.primary_key.iter().map(|s| s.to_string()).collect();
            assert_eq!(gpk, spk, "PK mismatch for {}", spec.name);
            let gcols: Vec<String> = golden_table["columns"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_string())
                .collect();
            let scols: Vec<String> = spec.columns.iter().map(|s| s.to_string()).collect();
            assert_eq!(gcols, scols, "columns drift for {}", spec.name);
        }
    }

    #[test]
    fn migrated_table_count_is_seventeen() {
        assert_eq!(MIGRATED_TABLE_COUNT, 17);
        assert_eq!(TABLE_SPECS.len(), 17);
    }

    #[test]
    fn normalize_app_type_accepts_canonical_and_aliases() {
        assert_eq!(normalize_app_type("Claude").unwrap(), "claude");
        assert_eq!(normalize_app_type("CLAUDE").unwrap(), "claude");
        assert_eq!(normalize_app_type("claude ").unwrap(), "claude");
        assert_eq!(normalize_app_type("claude-desktop").unwrap(), "claude-desktop");
        assert_eq!(normalize_app_type("claude_desktop").unwrap(), "claude-desktop");
        assert_eq!(normalize_app_type("claudedesktop").unwrap(), "claude-desktop");
        assert_eq!(normalize_app_type("grok").unwrap(), "grokbuild");
        assert_eq!(normalize_app_type("GROK-BUILD").unwrap(), "grokbuild");
        assert_eq!(normalize_app_type("antigravity-cli").unwrap(), "agy");
        assert_eq!(normalize_app_type("oh_my_pi").unwrap(), "omp");
        assert_eq!(normalize_app_type("github-copilot-cli").unwrap(), "copilot");
        assert_eq!(normalize_app_type("work_buddy").unwrap(), "workbuddy");
        assert_eq!(normalize_app_type("step-code").unwrap(), "stepcode");
        assert!(normalize_app_type("not-a-client").is_err());
        assert!(normalize_app_type("").is_err());
    }

    #[test]
    fn app_type_ids_match_upstream_all() {
    assert_eq!(APP_TYPE_IDS.len(), 20);
        for id in APP_TYPE_IDS {
            assert_eq!(normalize_app_type(id).unwrap(), *id);
        }
    }
}
