//! 按 AppType 分治的 FieldSpec 表单 Schema 数据模型。
//!
//! 上游锚点：
//! - cc-switch `c4c6674d` 前端 `src/lib/schemas/provider.ts`（name/websiteUrl/notes/settingsConfig）；
//! - `src/components/providers/forms/`（CustomUserAgentField / UpstreamStreamModeField /
//!   ClaudeReasoningEffortField / RequestHeadersEditor / FetchedModelPicker 等共享字段）；
//! - `src-tauri/src/provider.rs:409`（apiKey/baseUrl/accessToken/accessKeyId/secretAccessKey 等
//!   配置键，camelCase 序列化）。
//!
//! 本模块只描述**后端 Schema 节点**：字段类型、必填、secret 标记、条件显隐、校验规则、
//! 脱敏默认值；不挂载前端表单页面，也不接 HTTP 路由。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 上游约束常量（对齐 `src-tauri/src/services/model_fetch.rs:146-148`）。
pub const MAX_REQUEST_HEADERS: usize = 64;
pub const MAX_HEADER_NAME_BYTES: usize = 256;
pub const MAX_HEADER_VALUE_BYTES: usize = 16 * 1024;
/// 模型列表条目上限（后端护栏，前端选择器可再收敛）。
pub const MAX_MODEL_LIST_ITEMS: usize = 512;

/// 字段值类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    /// 自由文本串。
    String,
    /// http/https 地址。
    Url,
    /// 密钥 / token：序列化进 Schema 时带 `secret: true`，值回显必须脱敏。
    Secret,
    /// 整数（i64）。
    Integer,
    /// 浮点（f64）。
    Float,
    /// 布尔开关。
    Boolean,
    /// 枚举单选（取值见 `choices`）。
    Enum,
    /// 请求头名值对数组：`[{ "name": "...", "value": "..." }]`。
    HeaderMap,
    /// 模型 ID 字符串数组（模型选择器候选）。
    ModelList,
    /// 环境变量 / 注入配置映射：`{ "KEY": "value" }`。
    EnvMap,
    /// 透传 JSON 配置（对象或可解析 JSON 字符串）。
    JsonConfig,
}

/// 字段条件显隐：仅当 `depends_on` 字段满足条件时本字段可见 / 必填。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldCondition {
    /// 依赖的字段键。
    pub depends_on: String,
    /// 等于指定值时条件成立（与 `not_empty` / `empty` 二选一）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub equals: Option<Value>,
    /// 依赖字段非空时条件成立。
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub not_empty: bool,
    /// 依赖字段为空时条件成立（如未填 apiKey 时才显示 apiKeyEnv）。
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub empty: bool,
}

/// 字段输入校验规则（纯字符 / 数值约束，等价于上游 zod 规则；core 无 regex crate，
/// 不做正则匹配）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldValidation {
    /// 必须是合法 http/https URL。
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub url: bool,
    /// 不允许控制字符（换行 / 制表 / C0 / DEL）。
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub no_control_chars: bool,
    /// 头名必须是 HTTP token 字符集。
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub header_name: bool,
    /// 头值不允许控制字符。
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub header_value: bool,
    /// 字符串最小长度（字符数）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_length: Option<usize>,
    /// 字符串最大长度（字符数）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    /// 数组 / 映射最大条目数。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_items: Option<usize>,
}

/// 单个字段的 Schema 节点。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldSpec {
    /// 字段键（camelCase，与前端表单 / 上游配置 JSON 键一致）。
    pub key: String,
    /// 字段展示名（中文产品名，不翻译）。
    pub label: String,
    pub kind: FieldKind,
    /// 是否必填。
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub required: bool,
    /// 是否为密钥字段：`true` 时值禁止回显，默认值不得携带真实密钥。
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub secret: bool,
    /// 默认值（脱敏：secret 字段只能为 `null` 或空串）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_value: Option<Value>,
    /// 占位提示文本。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// 字段说明（help tip 文本）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// 枚举候选项（`kind = Enum` 时使用）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<String>>,
    /// 数值下界（整数 / 浮点）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<Value>,
    /// 数值上界（整数 / 浮点）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<Value>,
    /// 条件显隐 / 条件必填。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition: Option<FieldCondition>,
    /// 输入校验规则。
    #[serde(default)]
    pub validation: FieldValidation,
    /// 分组名（基础信息 / 凭据 / 路由 / 模型 / 高级）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

impl FieldSpec {
    /// 构造一个字段（最少必填项）。
    pub fn new(key: impl Into<String>, label: impl Into<String>, kind: FieldKind) -> Self {
        FieldSpec {
            key: key.into(),
            label: label.into(),
            kind,
            required: false,
            secret: false,
            default_value: None,
            placeholder: None,
            description: None,
            choices: None,
            min: None,
            max: None,
            condition: None,
            validation: FieldValidation::default(),
            group: None,
        }
    }

    /// 标记必填。
    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    /// 标记 secret。
    pub fn secret(mut self, secret: bool) -> Self {
        self.secret = secret;
        self
    }

    /// 设置分组。
    pub fn group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// 设置条件。
    pub fn condition(mut self, condition: FieldCondition) -> Self {
        self.condition = Some(condition);
        self
    }

    /// 设置校验规则。
    pub fn validation(mut self, validation: FieldValidation) -> Self {
        self.validation = validation;
        self
    }

    /// 设置枚举候选项。
    pub fn choices(mut self, choices: Vec<String>) -> Self {
        self.choices = Some(choices);
        self
    }

    /// 设置默认值。
    pub fn default_value(mut self, value: Value) -> Self {
        self.default_value = Some(value);
        self
    }
}

/// 单个 AppType 的完整表单 Schema。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProviderSchema {
    /// AppType ID（`AppType::as_str`）。
    pub app_type: String,
    /// 产品全称。
    pub display_name: String,
    /// 功能表元数据（累加 / 本地路由 / 桌面端等）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spec: Option<super::app_type::AppSpecMeta>,
    /// 字段节点列表。
    pub fields: Vec<FieldSpec>,
    /// 表单备注（协议形态、专属字段说明等）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

impl ProviderSchema {
    /// 按字段键索引。
    pub fn field_index(&self) -> std::collections::BTreeMap<&str, &FieldSpec> {
        self.fields.iter().map(|f| (f.key.as_str(), f)).collect()
    }

    /// 所有 secret 字段。
    pub fn secret_fields(&self) -> Vec<&FieldSpec> {
        self.fields.iter().filter(|f| f.secret).collect()
    }
}

// ---- 共享字段预设（上游真实键名 / 校验口径） ----

const GROUP_BASIC: &str = "基础信息";
const GROUP_CREDENTIAL: &str = "凭据";
const GROUP_ROUTE: &str = "路由";
const GROUP_MODEL: &str = "模型";
const GROUP_ADVANCED: &str = "高级";

/// 显示名（必填，上游 zod 由各表单 nameIssues 校验）。
pub fn name_field() -> FieldSpec {
    let mut f = FieldSpec::new("name", "名称", FieldKind::String);
    f.required = true;
    f.group = Some(GROUP_BASIC.into());
    f.validation = FieldValidation {
        min_length: Some(1),
        max_length: Some(120),
        no_control_chars: true,
        ..Default::default()
    };
    f
}

/// 官网地址（可选 URL）。
pub fn website_url_field() -> FieldSpec {
    let mut f = FieldSpec::new("websiteUrl", "官网地址", FieldKind::Url);
    f.group = Some(GROUP_BASIC.into());
    f.validation = FieldValidation {
        url: true,
        no_control_chars: true,
        ..Default::default()
    };
    f
}

/// 备注（可选文本）。
pub fn notes_field() -> FieldSpec {
    let mut f = FieldSpec::new("notes", "备注", FieldKind::String);
    f.group = Some(GROUP_BASIC.into());
    f.validation = FieldValidation {
        max_length: Some(500),
        no_control_chars: true,
        ..Default::default()
    };
    f
}

/// 接口 Base URL（OpenAI 兼容 / Anthropic 兼容端点）。
pub fn base_url_field(required: bool) -> FieldSpec {
    let mut f = FieldSpec::new("baseUrl", "接口地址", FieldKind::Url);
    f.required = required;
    f.group = Some(GROUP_ROUTE.into());
    f.validation = FieldValidation {
        url: true,
        no_control_chars: true,
        max_length: Some(2048),
        ..Default::default()
    };
    f
}

/// API Key（secret）。
pub fn api_key_field() -> FieldSpec {
    let mut f = FieldSpec::new("apiKey", "API Key", FieldKind::Secret);
    f.secret = true;
    f.group = Some(GROUP_CREDENTIAL.into());
    f.validation = FieldValidation {
        no_control_chars: true,
        max_length: Some(4096),
        ..Default::default()
    };
    f
}

/// OAuth / 订阅访问令牌（secret）。
pub fn access_token_field() -> FieldSpec {
    let mut f = FieldSpec::new("accessToken", "访问令牌", FieldKind::Secret);
    f.secret = true;
    f.group = Some(GROUP_CREDENTIAL.into());
    f.description = Some("OAuth 登录或订阅账号下发的访问令牌；不落明文到 Schema 默认值。".to_string());
    f.validation = FieldValidation {
        no_control_chars: true,
        max_length: Some(8192),
        ..Default::default()
    };
    f
}

/// 访问密钥 ID（非 secret，如火山方舟 AccessKey ID）。
pub fn access_key_id_field() -> FieldSpec {
    let mut f = FieldSpec::new("accessKeyId", "AccessKey ID", FieldKind::String);
    f.group = Some(GROUP_CREDENTIAL.into());
    f.validation = FieldValidation {
        no_control_chars: true,
        max_length: Some(256),
        ..Default::default()
    };
    f
}

/// 访问密钥 Secret（secret）。
pub fn secret_access_key_field() -> FieldSpec {
    let mut f = FieldSpec::new("secretAccessKey", "Secret AccessKey", FieldKind::Secret);
    f.secret = true;
    f.group = Some(GROUP_CREDENTIAL.into());
    f.validation = FieldValidation {
        no_control_chars: true,
        max_length: Some(4096),
        ..Default::default()
    };
    f
}

/// 自定义请求头名值对数组。
pub fn request_headers_field() -> FieldSpec {
    let mut f = FieldSpec::new("requestHeaders", "自定义请求头", FieldKind::HeaderMap);
    f.group = Some(GROUP_ADVANCED.into());
    f.validation = FieldValidation {
        max_items: Some(MAX_REQUEST_HEADERS),
        ..Default::default()
    };
    f
}

/// 模型列表（模型选择器候选 ID）。
pub fn models_field() -> FieldSpec {
    let mut f = FieldSpec::new("models", "模型列表", FieldKind::ModelList);
    f.group = Some(GROUP_MODEL.into());
    f.validation = FieldValidation {
        max_items: Some(MAX_MODEL_LIST_ITEMS),
        ..Default::default()
    };
    f
}

/// 自定义 User-Agent（上游 `parse_custom_user_agent` 口径：不含控制字符）。
pub fn custom_user_agent_field() -> FieldSpec {
    let mut f = FieldSpec::new("customUserAgent", "自定义 User-Agent", FieldKind::String);
    f.group = Some(GROUP_ADVANCED.into());
    f.description = Some("只在路由 / 聚合模式下生效；含控制字符（如换行）将被忽略。".to_string());
    f.validation = FieldValidation {
        no_control_chars: true,
        max_length: Some(512),
        ..Default::default()
    };
    f
}

/// 上游流式模式（上游 `UpstreamStreamModeField`：auto/stream/nonStream）。
pub fn upstream_stream_mode_field() -> FieldSpec {
    let mut f = FieldSpec::new("upstreamStreamMode", "上游流式", FieldKind::Enum);
    f.group = Some(GROUP_ADVANCED.into());
    f.choices = Some(vec![
        "auto".to_string(),
        "stream".to_string(),
        "nonStream".to_string(),
    ]);
    f.default_value = Some(Value::String("auto".to_string()));
    f
}

/// 思考档位（上游 `ClaudeReasoningEffortField`：auto/passthrough/off）。
pub fn reasoning_effort_field() -> FieldSpec {
    let mut f = FieldSpec::new("reasoningEffort", "思考档位", FieldKind::Enum);
    f.group = Some(GROUP_ADVANCED.into());
    f.choices = Some(vec![
        "auto".to_string(),
        "passthrough".to_string(),
        "off".to_string(),
    ]);
    f.default_value = Some(Value::String("auto".to_string()));
    f
}

/// 环境变量 / 注入配置映射。
pub fn env_vars_field() -> FieldSpec {
    let mut f = FieldSpec::new("envVars", "环境变量", FieldKind::EnvMap);
    f.group = Some(GROUP_ADVANCED.into());
    f.validation = FieldValidation {
        max_items: Some(128),
        ..Default::default()
    };
    f
}

/// 团队 / 组织 ID（非 secret，请求头投影用）。
pub fn team_organization_id_field() -> FieldSpec {
    let mut f = FieldSpec::new("teamOrganizationId", "组织 ID", FieldKind::String);
    f.group = Some(GROUP_CREDENTIAL.into());
    f.validation = FieldValidation {
        no_control_chars: true,
        max_length: Some(256),
        ..Default::default()
    };
    f
}

/// 团队 / 项目 ID（非 secret）。
pub fn team_project_id_field() -> FieldSpec {
    let mut f = FieldSpec::new("teamProjectId", "项目 ID", FieldKind::String);
    f.group = Some(GROUP_CREDENTIAL.into());
    f.validation = FieldValidation {
        no_control_chars: true,
        max_length: Some(256),
        ..Default::default()
    };
    f
}

/// 套餐供应商标识（如 kimi / zhipu / minimax）。
pub fn coding_plan_provider_field() -> FieldSpec {
    let mut f = FieldSpec::new("codingPlanProvider", "套餐供应商标识", FieldKind::String);
    f.group = Some(GROUP_CREDENTIAL.into());
    f.validation = FieldValidation {
        no_control_chars: true,
        max_length: Some(64),
        ..Default::default()
    };
    f
}

/// 用户 ID（非 secret）。
pub fn user_id_field() -> FieldSpec {
    let mut f = FieldSpec::new("userId", "用户 ID", FieldKind::String);
    f.group = Some(GROUP_CREDENTIAL.into());
    f.validation = FieldValidation {
        no_control_chars: true,
        max_length: Some(256),
        ..Default::default()
    };
    f
}

/// 默认模型 ID。
pub fn default_model_field() -> FieldSpec {
    let mut f = FieldSpec::new("defaultModel", "默认模型", FieldKind::String);
    f.group = Some(GROUP_MODEL.into());
    f.validation = FieldValidation {
        no_control_chars: true,
        max_length: Some(256),
        ..Default::default()
    };
    f
}

/// 账号 ID（Qoder / CodeBuddy 等账号绑定标识）。
pub fn account_id_field() -> FieldSpec {
    let mut f = FieldSpec::new("accountId", "账号 ID", FieldKind::String);
    f.group = Some(GROUP_CREDENTIAL.into());
    f.validation = FieldValidation {
        no_control_chars: true,
        max_length: Some(256),
        ..Default::default()
    };
    f
}
