//! P3 · 供应商能力域：capability manifest / 有效值解析 `ProviderRecord::resolve()` / 扩展字段校验。
//!
//! 设计依据：`docs/specs/AUTH-CENTER-MAGPIE-PROVIDER-PORT-2026-12.md` §5.5（原地扩展，无 `*V2`）
//! 与 §5.6（每个字段必须有「表单控件 → 网关执行点 → 测试名」）。本模块是唯一登记处：
//! - `manifest()`：capability manifest（`scripts/check-capabilities.cjs` 与前端 `ProviderField` 都读它）；
//! - `ProviderRecord::resolve()`：优先级 `provider.<field>` → `gateway_unified.<全局>` → 内置默认；
//! - `validate_provider_extensions()`：保存时的范围 / 枚举 / URL / 掩码校验。
//!
//! 阶段：`P3` = 立即生效（`resolve()` / `resolve_catalog()` 已消费）；`P4` = 网关执行（下一波挂到
//! §5.6 的落点）；`P5` = 额度 / 余额 / 预算 / 签到 / 预热；`P6` = key/endpoint/topUp 成本倍率、
//! DNS 固定（resolve）与备用根 URL（addresses）——同样在网关执行。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::providers::{
    apply_model_filters, coded_error, is_masked_secret, GlobalDefaults, ProviderRecord,
};

/// capability manifest 的一条登记：表单控件 → 网关执行点 → 测试名。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityField {
    /// 点路径（`limits.maxConcurrency` / `keys.caps.maxRpm` / `quota.balanceProbe.url`）。
    pub key: &'static str,
    /// 表单 5 段中的归属：`identity` / `catalog` / `keys` / `accountPool` / `routing`。
    pub group: &'static str,
    /// 能力域（= JSON 子对象名；`keys` 表示 `keys[]` 原地扩字段）。
    pub domain: &'static str,
    pub label: &'static str,
    /// 控件：`switch` / `number` / `text` / `url` / `tags` / `keyValue` / `select`。
    pub control: &'static str,
    /// 作用域提示（生效预览里「全局 → 本供应商」）。
    pub scope: &'static str,
    /// 网关 / core 执行点（`None` 仅允许用于 `phase = P3` 的立即生效字段）。
    pub gateway_hook: Option<&'static str>,
    /// `P3` | `P4` | `P5` | `P6`。
    pub phase: &'static str,
    /// 覆盖该字段行为的测试函数名（必须在本 crate 测试源码里真实存在）。
    pub test_name: &'static str,
}

const T_ROUNDTRIP: &str = "provider_record_extension_roundtrip_and_v1_compat";
const T_RESOLVE: &str = "provider_record_resolve_prefers_provider_over_global";
const T_CATALOG: &str = "provider_record_resolve_catalog_merges_old_fields";
const T_P6_ROUNDTRIP: &str = "provider_record_p6_pricing_and_transport_roundtrip";
const T_P6_VALIDATE: &str = "provider_record_p6_value_validation_accepts_and_rejects";
const T_VALIDATE: &str = "provider_record_extension_validation_rejects_bad_values";
const T_MASK: &str = "provider_record_extension_secrets_are_masked";
const T_KEYS: &str = "provider_keys_extension_fields_roundtrip";

macro_rules! cap {
    ($key:expr, $group:expr, $domain:expr, $label:expr, $control:expr, $scope:expr, $hook:expr, $phase:expr, $test:expr) => {
        CapabilityField {
            key: $key,
            group: $group,
            domain: $domain,
            label: $label,
            control: $control,
            scope: $scope,
            gateway_hook: $hook,
            phase: $phase,
            test_name: $test,
        }
    };
}

/// 全部扩展字段的 capability manifest（顺序 = 表单 5 段顺序）。
pub fn manifest() -> Vec<CapabilityField> {
    vec![
        // ── ① 基础与身份：meta.*（B1，P3 立即生效）────────────────────────────
        cap!("meta.website", "identity", "meta", "官网", "url", "仅展示与元数据", Some("src/v4/features/providers/provider-capabilities.ts::resolveProviderMetaLinks（官网链接解析与 http(s) 校验）"), "P3", T_CATALOG),
        cap!("meta.keysUrl", "identity", "meta", "获取密钥链接", "url", "仅展示与元数据", Some("src/v4/features/providers/provider-capabilities.ts::resolveProviderMetaLinks（密钥页链接解析与 http(s) 校验）"), "P3", T_ROUNDTRIP),
        cap!("meta.iconFrom", "identity", "meta", "图标来源", "text", "仅展示与元数据", Some("src/v4/features/providers/provider-capabilities.ts::resolveProviderMetaLinks（图标来源字符串归一）"), "P3", T_ROUNDTRIP),
        cap!("meta.hidden", "identity", "meta", "在供应商列表隐藏（不删除）", "switch", "仅列表投影", Some("src/v4/features/providers/provider-capabilities.ts::filterHiddenProviders（供应商列表投影隐藏过滤）"), "P3", T_ROUNDTRIP),
        cap!("meta.gave", "identity", "meta", "改名去向", "tags", "与 was 合并为改名链", Some("provider_capabilities::resolve"), "P3", T_CATALOG),
        cap!("meta.peakPricing", "identity", "meta", "峰谷计价开关", "switch", "None=按供应商默认，true/false 强制开关", Some("usage_stats_peak::schedule_of_record（core 会话峰谷计价判定）"), "P3", "provider_record_schedule_uses_address_and_explicit_switch"),
        // ── ② 模型与目录：catalog.*（B8，P3 立即生效）──────────────────────────
        cap!("catalog.listOff", "catalog", "catalog", "关闭自动拉取模型", "switch", "目录解析", Some("provider_capabilities::resolve_catalog"), "P3", T_CATALOG),
        cap!("catalog.unlisted", "catalog", "catalog", "隐藏的模型", "tags", "目录解析", Some("provider_capabilities::resolve_catalog"), "P3", T_CATALOG),
        cap!("catalog.picked", "catalog", "catalog", "保留的模型（白名单）", "tags", "目录解析", Some("provider_capabilities::resolve_catalog"), "P3", T_CATALOG),
        cap!("catalog.delisted", "catalog", "catalog", "已下架模型", "tags", "目录解析", Some("provider_capabilities::resolve_catalog"), "P3", T_CATALOG),
        cap!("catalog.refreshEverySec", "catalog", "catalog", "目录刷新间隔（秒）", "number", "目录解析", Some("provider_capabilities::resolve_catalog"), "P3", T_CATALOG),
        cap!("catalog.freeOnly", "catalog", "catalog", "只看免费模型", "switch", "目录解析", Some("provider_capabilities::resolve_catalog"), "P3", T_CATALOG),
        cap!("catalog.bestInFamily", "catalog", "catalog", "每家族只留最强", "switch", "目录解析", Some("provider_capabilities::resolve_catalog"), "P3", T_CATALOG),
        cap!("catalog.contexts", "catalog", "catalog", "上下文窗口覆盖", "keyValue", "目录解析", Some("provider_capabilities::resolve_catalog"), "P3", T_CATALOG),
        cap!("catalog.families", "catalog", "catalog", "模型家族", "keyValue", "目录解析", Some("provider_capabilities::resolve_catalog"), "P3", T_CATALOG),
        cap!("catalog.aliases", "catalog", "catalog", "模型别名", "keyValue", "目录解析", Some("provider_capabilities::resolve_catalog + sources/provider.rs::resolve_model"), "P3", T_CATALOG),
        cap!("catalog.effortOverrides", "catalog", "catalog", "思考档覆盖", "keyValue", "目录解析", Some("provider_capabilities::resolve_catalog + provider_policy::apply_effort_override"), "P3", T_CATALOG),
        cap!("catalog.priceOverrides", "catalog", "catalog", "价格倍率覆盖", "keyValue", "目录解析", Some("provider_capabilities::resolve_catalog + sources/provider.rs::effective_price_rate"), "P3", T_CATALOG),
        // ── ⑤ 路由：failover.*（B5，P4 网关执行）──────────────────────────────
        cap!("failover.fallback", "routing", "failover", "显式降级链", "tags", "覆盖全局降级链", Some("unified/routes.rs::primary_failover + expand_source_pattern"), "P4", T_RESOLVE),
        cap!("failover.sink", "routing", "failover", "兜底来源", "text", "覆盖全局", Some("unified/routes.rs::append_chain_fallbacks"), "P4", T_RESOLVE),
        cap!("failover.useFirst", "routing", "failover", "优先第一个可用", "switch", "覆盖全局", Some("unified/routes.rs::sort_use_first"), "P4", T_RESOLVE),
        cap!("failover.noStandIn", "routing", "failover", "不替代（严格来源）", "switch", "覆盖全局", Some("unified/routes.rs::candidate_stand_in_allowed"), "P4", T_RESOLVE),
        cap!("failover.affinityTtlMs", "routing", "failover", "会话粘性有效期（毫秒）", "number", "全局 1800000 → 本供应商", Some("provider_policy::effective_affinity_ttl_ms + sources/provider.rs::relay_runtime（provider_sticky）"), "P4", T_RESOLVE),
        cap!("failover.patienceMs", "routing", "failover", "换号耐心（毫秒）", "number", "覆盖全局", Some("provider_policy::patience_deadline_ms + sources/provider.rs::relay_runtime"), "P4", T_RESOLVE),
        cap!("failover.firstTokenTimeoutMs", "routing", "failover", "首字超时（毫秒）", "number", "未设 = 不设全局超时", Some("provider_policy::effective_first_token_timeout_ms + sources/provider.rs::relay_runtime"), "P4", T_RESOLVE),
        // ── ⑤ 路由：limits.*（B6，P4 网关执行）────────────────────────────────
        cap!("limits.maxConcurrency", "routing", "limits", "最大并发", "number", "全局 8 → 本供应商", Some("provider_policy::effective_limits_with_failover + sources/throttle.rs::acquire_bounded"), "P4", T_RESOLVE),
        cap!("limits.maxAccounts", "routing", "limits", "最多同时用几个账号", "number", "覆盖全局", Some("sources/key_pool.rs::candidates_for_request_limited + sources/provider.rs::select_key_candidates_for_request"), "P4", T_RESOLVE),
        cap!("limits.accountConcurrency", "routing", "limits", "单账号最大并发", "number", "全局 4 → 本供应商", Some("provider_policy::effective_limits_with_failover + sources/throttle.rs::acquire_bounded"), "P4", T_RESOLVE),
        cap!("limits.queueLimit", "routing", "limits", "排队上限", "number", "覆盖全局", Some("sources/throttle.rs::acquire_bounded"), "P4", T_RESOLVE),
        cap!("limits.queueWaitMs", "routing", "limits", "排队最长等待（毫秒）", "number", "全局 30000 → 本供应商", Some("provider_policy::effective_limits_with_failover + sources/throttle.rs::acquire_bounded"), "P4", T_RESOLVE),
        cap!("limits.maxRpm", "routing", "limits", "每分钟请求上限", "number", "全局 0（不限）→ 本供应商", Some("sources/throttle.rs::acquire_bounded"), "P4", T_RESOLVE),
        cap!("limits.maxSessions", "routing", "limits", "最大会话数", "number", "覆盖全局", Some("sticky.rs::bind_with_limit + sources/provider.rs::relay_runtime"), "P4", T_RESOLVE),
        cap!("limits.maxImages", "routing", "limits", "单请求图片上限", "number", "覆盖全局", Some("provider_policy::count_request_images + sources/provider.rs::relay_runtime"), "P4", T_ROUNDTRIP),
        cap!("limits.quotaRestSec", "routing", "limits", "额度耗尽冷却（秒）", "number", "覆盖全局", Some("provider_policy::failure_rest_until_ms + sources/key_pool.rs::note_failure_with_policy"), "P4", T_ROUNDTRIP),
        cap!("limits.quotaResetAt", "routing", "limits", "额度重置时间（毫秒）", "number", "覆盖全局", Some("provider_policy::failure_rest_until_ms + sources/key_pool.rs::note_failure_with_policy"), "P4", T_ROUNDTRIP),
        cap!("limits.restCap", "routing", "limits", "冷却上限（次）", "number", "覆盖全局", Some("provider_policy::rest_cap_reached + sources/key_pool.rs::note_failure_with_policy"), "P4", T_ROUNDTRIP),
        cap!("limits.limitRestOff", "routing", "limits", "关闭 429 冷却", "switch", "覆盖全局", Some("provider_policy::effective_limits_with_failover + sources/key_pool.rs::RestPolicy"), "P4", T_ROUNDTRIP),
        // ── ⑤ 路由：pricing.*（B9，P4 计费执行）────────────────────────────────
        cap!("pricing.priceRate", "routing", "pricing", "价格倍率", "number", "usage 成本乘入", Some("provider_policy::price_multiplier + sources/provider.rs::effective_price_rate"), "P4", T_ROUNDTRIP),
        cap!("pricing.countFree", "routing", "pricing", "免费模型计入用量", "switch", "usage 成本", Some("sources/provider.rs::effective_price_rate（倍率 0，token 仍记账）"), "P4", T_ROUNDTRIP),
        cap!("pricing.billing", "routing", "pricing", "计费模式", "select", "plan / payg", Some("sources/mod.rs::bill_after_provider_response（billing:{provider}:{mode}）"), "P4", T_ROUNDTRIP),
        cap!("pricing.rateWindows", "routing", "pricing", "分时倍率窗口", "keyValue", "usage 成本", Some("provider_policy::rate_window_at + price_multiplier_with + sources/provider.rs::effective_price_rate"), "P4", T_ROUNDTRIP),
        // ── ⑤ 路由：pricing.*（P6 key/endpoint/topUp 成本倍率，网关计费执行）─────
        cap!("pricing.topUpRate", "routing", "pricing", "充值倍率", "number", "topUpRate × keyRateFactors[key]", Some("provider_policy::base_price_rate + price_multiplier_with + sources/provider.rs::effective_price_rate"), "P6", T_P6_VALIDATE),
        cap!("pricing.keyPriceRates", "routing", "pricing", "Key 固定价格倍率", "keyValue", "最高优先（按最终成功 Key 的 key_ref）", Some("provider_policy::base_price_rate + sources/provider.rs::effective_price_rate（used_key_ref）"), "P6", T_P6_VALIDATE),
        cap!("pricing.keyRateFactors", "routing", "pricing", "Key 费率因子", "keyValue", "与 topUpRate 相乘（缺省 1）", Some("provider_policy::base_price_rate + sources/provider.rs::effective_price_rate（used_key_ref）"), "P6", T_P6_VALIDATE),
        cap!("pricing.endpointPriceRates", "routing", "pricing", "端点价格倍率", "keyValue", "按请求 API（chat/responses/anthropic/gemini）", Some("provider_policy::base_price_rate + sources/provider.rs::effective_price_rate（plan.upstream → upstream_wire_api）"), "P6", T_P6_VALIDATE),
        // ── ⑤ 路由：request.*（B10，P4 出站执行）───────────────────────────────
        cap!("request.extraBody", "routing", "request", "附加请求体字段", "keyValue", "叠加在出站请求体", Some("provider_policy::apply_extra_body + sources/provider.rs::relay_runtime"), "P4", T_ROUNDTRIP),
        cap!("request.replyHeaders", "routing", "request", "回写响应头", "keyValue", "出站响应", Some("sources/provider.rs::relay_runtime（response.headers_mut 追加）"), "P4", T_ROUNDTRIP),
        cap!("request.passHeaders", "routing", "request", "透传请求头", "tags", "出站请求头", Some("sources/provider.rs::relay_runtime（pass_headers 白名单过滤透传）"), "P4", T_ROUNDTRIP),
        cap!("request.passErrors", "routing", "request", "透传上游错误", "switch", "出站错误", Some("error.rs::provider_passthrough_response + unified/routes.rs::primary_passthrough_errors"), "P4", T_ROUNDTRIP),
        cap!("request.streamOff", "routing", "request", "强制非流式", "switch", "出站协议", Some("provider_policy::effective_stream + sources/provider.rs::relay_runtime"), "P4", T_ROUNDTRIP),
        cap!("request.searches", "routing", "request", "启用搜索工具", "switch", "出站协议", Some("provider_request.rs::apply_searches_tools + sources/provider.rs::relay_runtime"), "P4", T_ROUNDTRIP),
        cap!("request.codexAsSent", "routing", "request", "Codex 原样发送", "switch", "出站协议", Some("provider_request.rs::codex_as_sent_body + sources/provider.rs::relay_runtime"), "P4", T_ROUNDTRIP),
        cap!("request.flex", "routing", "request", "Flex 档", "switch", "出站协议", Some("provider_policy::apply_flex_tier + sources/provider.rs::apply_catalog_and_tool_overrides"), "P4", T_ROUNDTRIP),
        cap!("request.promptAsWritten", "routing", "request", "系统提示词原样", "switch", "出站协议", Some("provider_request.rs::apply_prompt_sanitize + sources/provider.rs::relay_runtime"), "P4", T_ROUNDTRIP),
        cap!("request.additionalTools", "routing", "request", "附加工具", "keyValue", "出站协议", Some("provider_policy::apply_additional_tools + sources/provider.rs::apply_catalog_and_tool_overrides"), "P4", T_ROUNDTRIP),
        cap!("request.nativeCompaction", "routing", "request", "原生压缩", "switch", "出站协议", Some("provider_request.rs::apply_native_compaction + sources/provider.rs::relay_runtime"), "P4", T_ROUNDTRIP),
        cap!("request.pinUpstream", "routing", "request", "固定上游", "switch", "出站协议", Some("provider_request.rs::pin_upstream_enabled + sources/provider.rs::relay_runtime"), "P4", T_ROUNDTRIP),
        cap!("request.imageFilesOff", "routing", "request", "关闭图片文件", "switch", "出站协议", Some("provider_request.rs::apply_image_files_off + sources/provider.rs::relay_runtime"), "P4", T_ROUNDTRIP),
        cap!("request.unredacted", "routing", "request", "关闭脱敏", "switch", "出站协议", Some("provider_request.rs::model_provider_unredacted + privacy_mask/mod.rs"), "P4", T_ROUNDTRIP),
        // ── ③ 密钥与代理：transport.*（B11，P4 转发执行；proxy 立即生效于 resolve）─
        cap!("transport.proxy", "keys", "transport", "转发代理", "text", "未设时回落 proxyUrl", Some("sources/http_client.rs"), "P4", T_RESOLVE),
        cap!("transport.insecureTls", "keys", "transport", "跳过 TLS 校验", "switch", "出站连接", Some("provider_policy::transport_flags + sources/http_client.rs::client_with_options"), "P4", T_ROUNDTRIP),
        cap!("transport.http1", "keys", "transport", "强制 HTTP/1.1", "switch", "出站连接", Some("sources/http_client.rs"), "P4", T_ROUNDTRIP),
        cap!("transport.clientCert", "keys", "transport", "客户端证书", "text", "出站连接", Some("sources/http_client.rs::client_with_options（与 clientKey 成对 PEM）"), "P4", T_ROUNDTRIP),
        cap!("transport.clientKey", "keys", "transport", "客户端私钥", "text", "secret（掩码下发）", Some("sources/http_client.rs::client_with_options（与 clientCert 成对 PEM）"), "P4", T_MASK),
        cap!("transport.serverCa", "keys", "transport", "自定义 CA", "text", "出站连接", Some("sources/http_client.rs::client_with_options（PEM 追加信任根）"), "P4", T_ROUNDTRIP),
        cap!("transport.serverPin", "keys", "transport", "证书指纹 pin", "text", "出站连接", Some("upstream_tls.rs::parse_server_pin + check_response_server_pin + sources/provider.rs::relay_runtime"), "P4", T_ROUNDTRIP),
        // ── ③ 密钥与代理：transport.*（P6 DNS 解析固定 / 备用根 URL 回退）────────
        cap!("transport.resolve", "keys", "transport", "自定义 DNS 解析", "keyValue", "host → IP[:port] / dns:<name>（仅无显式代理）", Some("sources/http_client.rs::client_with_options（StaticResolver 实现 reqwest::dns::Resolve）+ sources/provider.rs::build_client_with_proxy"), "P6", T_P6_ROUNDTRIP),
        cap!("transport.addresses", "keys", "transport", "备用根 URL", "tags", "主 base 连接失败时按序回退", Some("sources/provider.rs::replace_base_prefix + relay_runtime（send 连接失败遍历备用根 URL）"), "P6", T_P6_ROUNDTRIP),
        // ── ④ 账号池：accountPool.*（B4，P4 选号执行）──────────────────────────
        cap!("accountPool.agentId", "accountPool", "accountPool", "引用哪个 Agent 的账号池", "select", "引用账号不复制", Some("sources/upstream.rs::relay_provider_pool + sources/provider.rs::relay_runtime"), "P4", T_ROUNDTRIP),
        cap!("accountPool.scopes", "accountPool", "accountPool", "只取这些作用域", "tags", "账号池筛选", Some("account_strategy.rs::pool_account_eligible + sources/upstream.rs::relay_provider_pool"), "P4", T_ROUNDTRIP),
        cap!("accountPool.accountIds", "accountPool", "accountPool", "只取这些账号", "tags", "账号池筛选", Some("account_strategy.rs::pool_account_eligible + sources/upstream.rs::relay_provider_pool"), "P4", T_ROUNDTRIP),
        cap!("accountPool.accountCaps", "accountPool", "accountPool", "账号并发封顶", "keyValue", "账号池限额", Some("account_strategy.rs::pool_account_concurrency + sources/upstream.rs::relay_provider_pool"), "P4", T_ROUNDTRIP),
        cap!("accountPool.windowCaps", "accountPool", "accountPool", "账号窗口封顶", "keyValue", "账号池限额", Some("key_budget.rs::account_pool_within_caps + sources/upstream.rs::relay_provider_pool"), "P4", T_ROUNDTRIP),
        cap!("accountPool.amounts", "accountPool", "accountPool", "账号金额封顶", "keyValue", "账号池限额", Some("key_budget.rs::account_pool_within_caps + record_account_pool_usage + sources/upstream.rs::relay_provider_pool"), "P4", T_ROUNDTRIP),
        cap!("accountPool.accountModels", "accountPool", "accountPool", "账号模型限定", "keyValue", "账号池路由", Some("account_strategy.rs::pool_account_eligible + model_pattern_matches"), "P4", T_ROUNDTRIP),
        cap!("accountPool.accountProxies", "accountPool", "accountPool", "账号独立代理", "keyValue", "账号池转发", Some("account_strategy.rs::pool_account_proxy + sources/upstream.rs::pool_client_for"), "P4", T_ROUNDTRIP),
        cap!("accountPool.autoSwitch", "accountPool", "accountPool", "账号耗尽自动切换", "switch", "账号池切换", Some("account_strategy.rs::pool_auto_switch_off + sources/upstream.rs::relay_provider_pool"), "P4", T_ROUNDTRIP),
        cap!("accountPool.keepLogin", "accountPool", "accountPool", "保持登录态", "switch", "授权账号续期", Some("account_strategy.rs::pool_needs_refresh + sources/upstream.rs::relay_provider_pool（codex/xai 刷新）"), "P4", T_ROUNDTRIP),
        // ── ⑤ 路由：quota.*（B7，P5 余额 / 预算 / 签到 / 预热）───────────────────
        cap!("quota.balanceProbe.url", "routing", "quota", "余额探测 URL", "url", "P5 额度探针", Some("providers_quota.rs::balance_probe_with（build_probe_url）"), "P5", T_ROUNDTRIP),
        cap!("quota.balanceProbe.path", "routing", "quota", "余额探测路径", "text", "P5 额度探针", Some("providers_quota.rs::balance_probe_with（build_probe_url）"), "P5", T_ROUNDTRIP),
        cap!("quota.balanceProbe.method", "routing", "quota", "余额探测方法", "select", "GET / POST", Some("providers_quota.rs::balance_probe_with（probe_balance_one）"), "P5", T_ROUNDTRIP),
        cap!("quota.balanceProbe.token", "routing", "quota", "余额探测令牌", "text", "secret（掩码下发）", Some("providers_quota.rs::balance_probe_with（apply_probe_auth）"), "P5", T_MASK),
        cap!("quota.balanceProbe.auth", "routing", "quota", "余额探测鉴权方式", "text", "P5 额度探针", Some("providers_quota.rs::balance_probe_with（apply_probe_auth）"), "P5", T_ROUNDTRIP),
        cap!("quota.balanceProbe.keyOwnBalances", "routing", "quota", "按 Key 分别查余额", "switch", "P5 额度探针", Some("providers_quota.rs::balance_probe_with（balance_targets）"), "P5", T_ROUNDTRIP),
        cap!("quota.budget", "routing", "quota", "预算上限", "number", "P5 预算封顶", Some("providers_quota.rs::budget_status_with + sources/provider.rs::relay_runtime（月度预算前检）"), "P5", T_VALIDATE),
        cap!("quota.keySpendCaps", "routing", "quota", "Key 级累计封顶", "keyValue", "P5 预算封顶", Some("providers_quota.rs::budget_status_with + sources/provider.rs::relay_runtime（Key 级前检）"), "P5", T_VALIDATE),
        cap!("quota.alerts", "routing", "quota", "额度告警阈值", "keyValue", "P5 额度告警", Some("providers_quota.rs::plan_alert_notifications → notify.rs::EVENT_QUOTA_ALERT（派发；同 provider+阈值+本地日去重）"), "P5", T_VALIDATE),
        cap!("quota.warmupDaily", "routing", "quota", "每日预热", "switch", "P5 定时任务", Some("providers_quota.rs::run_daily_due + warmup_now_with（宿主 GatewayUsageRecord 周期循环每日一次）"), "P5", T_ROUNDTRIP),
        cap!("quota.checkin", "routing", "quota", "自动签到", "switch", "P5 签到编排", Some("providers_quota.rs::run_daily_due + checkin_with（mcode 两步协议 / trae::checkin::run_checkin / qoder::checkin::run_cycle_for）"), "P5", T_ROUNDTRIP),
        // ── ③ 密钥与代理：keys[] 原地扩字段（B3，P4 key_budget / pool/pick 执行）──
        cap!("keys.id", "keys", "keys", "Key 标识", "text", "Key 池归因", Some("sources/key_pool.rs::key_attribution_id + sources/mod.rs::bill_after_provider_response"), "P4", T_KEYS),
        cap!("keys.name", "keys", "keys", "Key 名称", "text", "Key 池展示", Some("providers.rs"), "P4", T_KEYS),
        cap!("keys.protocol", "keys", "keys", "Key 协议槽位", "select", "chat / responses / anthropic / gemini", Some("sources/key_pool.rs::candidates_for_request + sources/provider.rs::select_key_candidates"), "P4", T_KEYS),
        cap!("keys.plan", "keys", "keys", "Key 套餐", "text", "Key 池计费", Some("sources/key_pool.rs::key_plan + key_budget.rs::record_provider_key_plan"), "P4", T_KEYS),
        cap!("keys.models", "keys", "keys", "Key 限定模型", "tags", "Key 池路由", Some("sources/key_pool.rs::candidates_for_request + sources/provider.rs::select_key_candidates"), "P4", T_KEYS),
        cap!("keys.proxy", "keys", "keys", "Key 独立代理", "text", "Key 级转发代理", Some("sources/key_pool.rs::key_proxy + sources/provider.rs::build_client_with_proxy"), "P4", T_KEYS),
        cap!("keys.caps.maxConcurrency", "keys", "keys", "Key 最大并发", "number", "Key 级限额", Some("sources/key_pool.rs::key_caps + sources/provider.rs::relay_runtime（per-key throttle）"), "P4", T_KEYS),
        cap!("keys.caps.maxRpm", "keys", "keys", "Key 每分钟上限", "number", "Key 级限额", Some("sources/key_pool.rs::key_caps + sources/provider.rs::relay_runtime（per-key throttle）"), "P4", T_KEYS),
        cap!("keys.caps.dailyAmount", "keys", "keys", "Key 每日金额封顶", "number", "Key 级限额", Some("sources/key_pool.rs::key_spend_caps + key_budget.rs::provider_key_within_caps / record_provider_key_usage"), "P4", T_KEYS),
        cap!("keys.caps.monthlyAmount", "keys", "keys", "Key 每月金额封顶", "number", "Key 级限额", Some("sources/key_pool.rs::key_spend_caps + key_budget.rs::provider_key_within_caps / record_provider_key_usage"), "P4", T_KEYS),
        cap!("keys.spendCap", "keys", "keys", "Key 累计消费封顶", "number", "Key 级限额", Some("sources/key_pool.rs::key_spend_caps + key_budget.rs::provider_key_within_caps / record_provider_key_usage"), "P4", T_KEYS),
    ]
}

/// 某个阶段是否已由 core 立即消费（P3）。P4 / P5 字段在网关执行落地前不得进入可编辑表单。
pub fn is_effective_in_core(phase: &str) -> bool {
    phase == "P3"
}

// ---------------------------------------------------------------------------
// 校验（保存时调用；范围 / 枚举 / URL / 掩码）
// ---------------------------------------------------------------------------

fn validate_http_url(field: &str, code: &str, value: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let lower = trimmed.to_ascii_lowercase();
    let ok = (lower.starts_with("https://") || lower.starts_with("http://"))
        && !trimmed.chars().any(|c| c.is_whitespace());
    if ok {
        Ok(())
    } else {
        Err(coded_error(code, format!("{field} 必须是 http(s) URL")))
    }
}

fn check_range_u32(field: &str, code: &str, value: Option<u32>, min: u32, max: u32) -> Result<(), String> {
    if let Some(v) = value {
        if v < min || v > max {
            return Err(coded_error(code, format!("{field} 必须在 {min}..={max}（当前 {v}）")));
        }
    }
    Ok(())
}

fn check_range_u64(field: &str, code: &str, value: Option<u64>, min: u64, max: u64) -> Result<(), String> {
    if let Some(v) = value {
        if v < min || v > max {
            return Err(coded_error(code, format!("{field} 必须在 {min}..={max}（当前 {v}）")));
        }
    }
    Ok(())
}

fn check_positive(field: &str, code: &str, value: Option<f64>, max: f64) -> Result<(), String> {
    if let Some(v) = value {
        if !v.is_finite() || v <= 0.0 || v > max {
            return Err(coded_error(code, format!("{field} 必须在 (0, {max}] 内（当前 {v}）")));
        }
    }
    Ok(())
}

/// 数值小数位是否不超过 `places` 位（容差同 magpie `PriceRateOK`：1e-6）。
fn decimal_places_within(value: f64, places: i32) -> bool {
    let scaled = value * 10f64.powi(places);
    (scaled - scaled.round()).abs() <= 1e-6
}

/// 严格 `HH:MM` → 当天分钟数（小时 0..=23、分钟 0..=59）。
fn parse_hhmm_strict(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    let (hour, minute) = trimmed.split_once(':')?;
    if minute.contains(':') || hour.is_empty() || minute.is_empty() {
        return None;
    }
    if hour.len() > 2 || minute.len() > 2 {
        return None;
    }
    if !hour.bytes().all(|b| b.is_ascii_digit()) || !minute.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hh: u32 = hour.parse().ok()?;
    let mm: u32 = minute.parse().ok()?;
    if hh > 23 || mm > 59 {
        return None;
    }
    Some(hh * 60 + mm)
}

/// 粗略校验 PEM 块形态：`-----BEGIN <label 以 label_suffix 结尾>-----` 且有对应 END。
fn has_pem_block(text: &str, label_suffix: &str) -> bool {
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("-----BEGIN ") {
            if let Some(label) = rest.strip_suffix("-----") {
                if label.ends_with(label_suffix) && text.contains(&format!("-----END {label}-----")) {
                    return true;
                }
            }
        }
    }
    false
}

/// `transport.serverPin`：`sha256:<64hex>` / 裸 64 位 hex / 冒号分隔 hex。
fn valid_server_pin(raw: &str) -> bool {
    let trimmed = raw.trim();
    let body = match trimmed.split_once(':') {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("sha256") => rest,
        _ => trimmed,
    };
    let joined: String = body.chars().filter(|c| *c != ':').collect();
    joined.len() == 64 && joined.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 近似域名 / 主机名（不含 scheme、端口与路径）。
fn valid_resolve_host(raw: &str) -> bool {
    let host = raw.trim();
    if host.is_empty() || host.len() > 253 || host != raw {
        return false;
    }
    if host.starts_with('.') || host.ends_with('.') || host.starts_with('-') || host.ends_with('-') {
        return false;
    }
    host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
}

fn valid_port(raw: &str) -> bool {
    !raw.is_empty() && raw.len() <= 5 && raw.bytes().all(|b| b.is_ascii_digit())
        && raw.parse::<u16>().map(|p| p > 0).unwrap_or(false)
}

/// `transport.resolve` 的地址项：`IP` / `IP:port`（含 `[IPv6]:port`）或 `dns:<name>`。
fn valid_resolve_address(raw: &str) -> bool {
    let addr = raw.trim();
    if addr.is_empty() || addr != raw {
        return false;
    }
    if let Some(name) = addr.strip_prefix("dns:") {
        return valid_resolve_host(name);
    }
    if addr.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    if let Some((host, port)) = addr.rsplit_once(':') {
        if host.parse::<std::net::Ipv4Addr>().is_ok() && valid_port(port) {
            return true;
        }
        if let Some(inner) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
            if inner.parse::<std::net::Ipv6Addr>().is_ok() && valid_port(port) {
                return true;
            }
        }
    }
    false
}

/// 严格 http(s) URL：scheme 为 http/https 且 host 非空、无空白。
fn valid_http_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    match reqwest::Url::parse(trimmed) {
        Ok(parsed) => matches!(parsed.scheme(), "http" | "https")
            && parsed.host_str().is_some_and(|host| !host.is_empty()),
        Err(_) => false,
    }
}

/// 保存时对扩展字段做全量校验；`Err` 为 `[code] 中文文案`（沿用既有 coded_error 约定）。
pub fn validate_provider_extensions(record: &ProviderRecord) -> Result<(), String> {
    let code_of = |domain: &str, field: &str| format!("provider_{domain}_{field}_invalid");

    if let Some(meta) = &record.meta {
        if let Some(url) = &meta.website {
            validate_http_url("meta.website", &code_of("meta", "website"), url)?;
        }
        if let Some(url) = &meta.keys_url {
            validate_http_url("meta.keysUrl", &code_of("meta", "keys_url"), url)?;
        }
    }
    if let Some(catalog) = &record.catalog {
        let code = code_of("catalog", "range");
        check_range_u64("catalog.refreshEverySec", &code, catalog.refresh_every_sec, 0, 7 * 86_400)?;
        for (model, ctx) in &catalog.contexts {
            if *ctx == 0 || *ctx > 100_000_000 {
                return Err(coded_error(&code, format!("catalog.contexts[{model}] 超出 1..=100000000")));
            }
        }
        for (model, rate) in &catalog.price_overrides {
            if !rate.is_finite() || *rate < 0.0 || *rate > 100.0 {
                return Err(coded_error(&code, format!("catalog.priceOverrides[{model}] 必须在 0..=100")));
            }
        }
    }
    if let Some(failover) = &record.failover {
        let code = code_of("failover", "range");
        check_range_u64("failover.affinityTtlMs", &code, failover.affinity_ttl_ms, 1_000, 86_400_000)?;
        check_range_u64("failover.patienceMs", &code, failover.patience_ms, 0, 600_000)?;
        check_range_u64("failover.firstTokenTimeoutMs", &code, failover.first_token_timeout_ms, 100, 600_000)?;
    }
    if let Some(limits) = &record.limits {
        let code = code_of("limits", "range");
        check_range_u32("limits.maxConcurrency", &code, limits.max_concurrency, 1, 10_000)?;
        check_range_u32("limits.maxAccounts", &code, limits.max_accounts, 1, 10_000)?;
        check_range_u32("limits.accountConcurrency", &code, limits.account_concurrency, 1, 10_000)?;
        check_range_u32("limits.queueLimit", &code, limits.queue_limit, 0, 100_000)?;
        check_range_u64("limits.queueWaitMs", &code, limits.queue_wait_ms, 0, 600_000)?;
        check_range_u32("limits.maxRpm", &code, limits.max_rpm, 0, 1_000_000)?;
        check_range_u32("limits.maxSessions", &code, limits.max_sessions, 0, 100_000)?;
        check_range_u32("limits.maxImages", &code, limits.max_images, 0, 10_000)?;
        check_range_u64("limits.quotaRestSec", &code, limits.quota_rest_sec, 0, 30 * 86_400)?;
        check_range_u32("limits.restCap", &code, limits.rest_cap, 0, 10_000)?;
    }
    if let Some(quota) = &record.quota {
        let code = code_of("quota", "range");
        check_positive("quota.budget", &code, quota.budget, 1_000_000_000.0)?;
        for (key, cap) in &quota.key_spend_caps {
            check_positive(&format!("quota.keySpendCaps[{key}]"), &code, Some(*cap), 1_000_000_000.0)?;
        }
        for (idx, alert) in quota.alerts.iter().enumerate() {
            if !alert.at_pct.is_finite() || alert.at_pct <= 0.0 || alert.at_pct > 100.0 {
                return Err(coded_error(&code, format!("quota.alerts[{idx}].atPct 必须在 (0, 100]")));
            }
        }
        if let Some(probe) = &quota.balance_probe {
            if let Some(url) = &probe.url {
                validate_http_url("quota.balanceProbe.url", &code_of("quota", "url"), url)?;
            }
            if let Some(method) = &probe.method {
                let upper = method.trim().to_ascii_uppercase();
                if !upper.is_empty() && upper != "GET" && upper != "POST" {
                    return Err(coded_error(&code, "quota.balanceProbe.method 仅支持 GET / POST"));
                }
            }
            if let Some(token) = &probe.token {
                if is_masked_secret(token) {
                    return Err(coded_error(
                        "provider_quota_token_masked",
                        "quota.balanceProbe.token 收到脱敏值；请省略保留旧值或提交新明文",
                    ));
                }
            }
        }
    }
    if let Some(pricing) = &record.pricing {
        let code = code_of("pricing", "range");
        if let Some(rate) = pricing.price_rate {
            if !rate.is_finite() || rate < 0.0 || rate > 1000.0 {
                return Err(coded_error(&code, "pricing.priceRate 必须在 0..=1000"));
            }
            if !decimal_places_within(rate, 3) {
                return Err(coded_error(&code, "pricing.priceRate 最多 3 位小数"));
            }
        }
        if let Some(rate) = pricing.top_up_rate {
            if !rate.is_finite() || rate < 0.0 || rate > 1000.0 {
                return Err(coded_error(&code, "pricing.topUpRate 必须在 0..=1000"));
            }
            if !decimal_places_within(rate, 4) {
                return Err(coded_error(&code, "pricing.topUpRate 最多 4 位小数"));
            }
        }
        let check_rate_map = |field: &str,
                              map: &std::collections::BTreeMap<String, f64>,
                              places: i32,
                              error: &str|
         -> Result<(), String> {
            for (key, value) in map {
                if key.trim().is_empty() {
                    return Err(coded_error(&code, format!("pricing.{field} 的 key 不能为空")));
                }
                if !value.is_finite() || *value <= 0.0 || *value > 1000.0 {
                    return Err(coded_error(
                        &code,
                        format!("pricing.{field}[{key}] 必须在 (0, 1000]"),
                    ));
                }
                if !decimal_places_within(*value, places) {
                    return Err(coded_error(
                        &code,
                        format!("{error}（pricing.{field}[{key}] 最多 {places} 位小数）"),
                    ));
                }
            }
            Ok(())
        };
        check_rate_map("keyPriceRates", &pricing.key_price_rates, 3, "pricing.keyPriceRates")?;
        check_rate_map("keyRateFactors", &pricing.key_rate_factors, 4, "pricing.keyRateFactors")?;
        for (key, value) in &pricing.endpoint_price_rates {
            let endpoint = key.trim().to_ascii_lowercase();
            if endpoint.is_empty() {
                return Err(coded_error(&code, "pricing.endpointPriceRates 的 key 不能为空"));
            }
            if !matches!(endpoint.as_str(), "chat" | "responses" | "anthropic" | "gemini") {
                return Err(coded_error(
                    &code,
                    format!("pricing.endpointPriceRates[{key}] 仅支持 chat / responses / anthropic / gemini"),
                ));
            }
            if !value.is_finite() || *value <= 0.0 || *value > 1000.0 {
                return Err(coded_error(
                    &code,
                    format!("pricing.endpointPriceRates[{key}] 必须在 (0, 1000]"),
                ));
            }
            if !decimal_places_within(*value, 3) {
                return Err(coded_error(
                    &code,
                    format!("pricing.endpointPriceRates[{key}] 最多 3 位小数"),
                ));
            }
        }
        if let Some(billing) = &pricing.billing {
            let b = billing.trim().to_ascii_lowercase();
            if !b.is_empty() && b != "plan" && b != "payg" {
                return Err(coded_error(&code, "pricing.billing 仅支持 plan / payg"));
            }
        }
        if pricing.rate_windows.len() > 24 {
            return Err(coded_error(&code, format!("pricing.rateWindows 最多 24 个（当前 {}）", pricing.rate_windows.len())));
        }
        for (idx, window) in pricing.rate_windows.iter().enumerate() {
            if !window.rate.is_finite() || window.rate < 0.0 || window.rate > 100.0 {
                return Err(coded_error(&code, "pricing.rateWindows[].rate 必须在 0..=100"));
            }
            let Some(start) = parse_hhmm_strict(&window.start) else {
                return Err(coded_error(&code, format!("pricing.rateWindows[{idx}].start 必须是合法 HH:MM")));
            };
            let Some(end) = parse_hhmm_strict(&window.end) else {
                return Err(coded_error(&code, format!("pricing.rateWindows[{idx}].end 必须是合法 HH:MM")));
            };
            if start == end {
                return Err(coded_error(&code, format!("pricing.rateWindows[{idx}] 的起止时间不能相同")));
            }
        }
    }
    if let Some(transport) = &record.transport {
        if let Some(proxy) = &transport.proxy {
            let trimmed = proxy.trim();
            if !trimmed.is_empty()
                && !trimmed.eq_ignore_ascii_case("direct")
                && !trimmed.eq_ignore_ascii_case("global")
            {
                super::providers::validate_proxy_url_for_extension(trimmed)
                    .map_err(|e| coded_error("provider_transport_proxy_invalid", format!("transport.proxy 非法：{e}")))?;
            }
        }
        if let Some(key) = &transport.client_key {
            if is_masked_secret(key) {
                return Err(coded_error(
                    "provider_transport_client_key_masked",
                    "transport.clientKey 收到脱敏值；请省略保留旧值或提交新明文",
                ));
            }
        }
        let cert = transport
            .client_cert
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty());
        let client_key = transport
            .client_key
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty());
        match (cert, client_key) {
            (Some(_), None) | (None, Some(_)) => {
                return Err(coded_error(
                    "provider_transport_client_pair_invalid",
                    "transport.clientCert 与 transport.clientKey 必须成对配置",
                ));
            }
            (Some(cert), Some(key)) => {
                if !has_pem_block(cert, "CERTIFICATE") {
                    return Err(coded_error(
                        "provider_transport_client_cert_invalid",
                        "transport.clientCert 必须包含 PEM 证书块（-----BEGIN CERTIFICATE-----）",
                    ));
                }
                if !has_pem_block(key, "PRIVATE KEY") {
                    return Err(coded_error(
                        "provider_transport_client_key_invalid",
                        "transport.clientKey 必须包含 PEM 私钥块（-----BEGIN PRIVATE KEY-----）",
                    ));
                }
            }
            (None, None) => {}
        }
        if let Some(ca) = transport
            .server_ca
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            if !has_pem_block(ca, "CERTIFICATE") {
                return Err(coded_error(
                    "provider_transport_server_ca_invalid",
                    "transport.serverCa 必须包含 PEM 证书块（-----BEGIN CERTIFICATE-----）",
                ));
            }
        }
        if let Some(pin) = transport
            .server_pin
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            if !valid_server_pin(pin) {
                return Err(coded_error(
                    "provider_transport_server_pin_invalid",
                    "transport.serverPin 格式非法（需 sha256:<64hex>、裸 64 位 hex 或冒号分隔 hex）",
                ));
            }
        }
        for (host, addrs) in &transport.resolve {
            if !valid_resolve_host(host) {
                return Err(coded_error(
                    "provider_transport_resolve_invalid",
                    format!("transport.resolve 的 host 非法：{host:?}"),
                ));
            }
            for addr in addrs {
                if !valid_resolve_address(addr) {
                    return Err(coded_error(
                        "provider_transport_resolve_invalid",
                        format!("transport.resolve[{host}] 地址非法：{addr:?}（仅支持 IP[:port] 或 dns:<name>）"),
                    ));
                }
            }
        }
        for (idx, addr) in transport.addresses.iter().enumerate() {
            if !valid_http_url(addr) {
                return Err(coded_error(
                    "provider_transport_addresses_invalid",
                    format!("transport.addresses[{idx}] 必须是 http(s) URL"),
                ));
            }
        }
    }
    if let Some(key) = record.keys.iter().find(|k| k.spend_cap.is_some()) {
        if let Some(cap) = key.spend_cap {
            check_positive("keys[].spendCap", &code_of("keys", "spend_cap"), Some(cap), 1_000_000_000.0)?;
        }
    }
    for key in &record.keys {
        if let Some(protocol) = &key.protocol {
            let p = protocol.trim().to_ascii_lowercase();
            if !p.is_empty() && !matches!(p.as_str(), "chat" | "responses" | "anthropic" | "gemini" | "openai-chat") {
                return Err(coded_error(&code_of("keys", "protocol"), "keys[].protocol 仅支持 chat / responses / anthropic / gemini"));
            }
        }
        if let Some(caps) = &key.caps {
            let code = code_of("keys", "caps");
            check_range_u32("keys[].caps.maxConcurrency", &code, caps.max_concurrency, 1, 10_000)?;
            check_range_u32("keys[].caps.maxRpm", &code, caps.max_rpm, 0, 1_000_000)?;
            check_positive("keys[].caps.dailyAmount", &code, caps.daily_amount, 1_000_000_000.0)?;
            check_positive("keys[].caps.monthlyAmount", &code, caps.monthly_amount, 1_000_000_000.0)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 有效值解析：ProviderRecord::resolve()（P3 已消费：limits 的有效值 / catalog / transport / 改名链）
// ---------------------------------------------------------------------------

/// `limits` 的生效值（每个字段都带来源：`provider` 覆盖 或 `global` 继承）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedLimits {
    pub max_concurrency: u32,
    pub max_rpm: u32,
    pub account_concurrency: u32,
    pub account_max_rpm: u32,
    pub queue_wait_ms: u64,
    pub sticky_ttl_ms: u64,
    pub first_token_timeout_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_accounts: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_sessions: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_images: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quota_rest_sec: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quota_reset_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rest_cap: Option<u32>,
    pub limit_rest_off: bool,
    /// 被供应商覆盖的字段名（其余来自全局 / 内置默认）——「生效预览」用。
    pub overridden: Vec<String>,
}

/// `failover` 的生效值。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedFailover {
    pub fallback: Vec<String>,
    pub sink: Option<String>,
    pub use_first: bool,
    pub no_stand_in: bool,
    pub affinity_ttl_ms: u64,
    pub patience_ms: Option<u64>,
    pub first_token_timeout_ms: Option<u64>,
}

/// `catalog` 的生效值（旧 `models / modelFilters` 与 `catalog.*` 合并解析；UI / 目录接口只读这一份）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedCatalog {
    pub list_off: bool,
    pub models: Vec<String>,
    pub unlisted: Vec<String>,
    pub picked: Vec<String>,
    pub delisted: Vec<String>,
    pub free_only: bool,
    pub best_in_family: bool,
    pub aliases: BTreeMap<String, String>,
    pub contexts: BTreeMap<String, u64>,
    pub families: BTreeMap<String, String>,
    pub effort_overrides: BTreeMap<String, String>,
    pub price_overrides: BTreeMap<String, f64>,
}

impl ResolvedCatalog {
    /// 把别名解析成真实模型 id（不是别名则原样返回）。
    pub fn resolve_alias(&self, name: &str) -> String {
        self.aliases.get(name).cloned().unwrap_or_else(|| name.to_string())
    }
}

/// `ProviderRecord::resolve()` 的输出（gateway / UI / 校验共用同一结果）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedProvider {
    pub limits: ResolvedLimits,
    pub failover: ResolvedFailover,
    pub catalog: ResolvedCatalog,
    /// 转发代理：`transport.proxy` → 旧 `proxyUrl` → `None`。
    pub proxy: Option<String>,
    /// 改名链：旧 `was` + `meta.gave` 去重（不含当前 id）。
    pub rename_chain: Vec<String>,
    /// 账号池引用的 Agent id（未设 = 不引用）。
    pub account_pool_agent_id: Option<String>,
}

impl ProviderRecord {
    /// 同名同义唯一解析入口（优先级：provider → gateway_unified 全局 → 内置默认）。
    pub fn resolve(&self, global: &GlobalDefaults) -> ResolvedProvider {
        let mut overridden: Vec<String> = Vec::new();
        let limits = self.limits.as_ref();
        let failover = self.failover.as_ref();

        let pick_u32 = |name: &str, provider_value: Option<u32>, global_value: u32, out: &mut Vec<String>| -> u32 {
            match provider_value {
                Some(v) => {
                    out.push(name.to_string());
                    v
                }
                None => global_value,
            }
        };
        let max_concurrency = pick_u32("maxConcurrency", limits.and_then(|l| l.max_concurrency), global.max_concurrency, &mut overridden);
        let max_rpm = pick_u32("maxRpm", limits.and_then(|l| l.max_rpm), global.max_rpm, &mut overridden);
        let account_concurrency = pick_u32(
            "accountConcurrency",
            limits.and_then(|l| l.account_concurrency),
            global.account_concurrency,
            &mut overridden,
        );
        let queue_wait_ms = match limits.and_then(|l| l.queue_wait_ms) {
            Some(v) => {
                overridden.push("queueWaitMs".to_string());
                v
            }
            None => global.queue_wait_ms,
        };
        let sticky_ttl_ms = match failover.and_then(|f| f.affinity_ttl_ms) {
            Some(v) => {
                overridden.push("affinityTtlMs".to_string());
                v
            }
            None => global.sticky_ttl_ms,
        };
        let first_token_timeout_ms = match failover.and_then(|f| f.first_token_timeout_ms) {
            Some(v) => {
                overridden.push("firstTokenTimeoutMs".to_string());
                v.into()
            }
            None => global.first_token_timeout_ms,
        };
        for (name, present) in [
            ("maxAccounts", limits.and_then(|l| l.max_accounts).is_some()),
            ("queueLimit", limits.and_then(|l| l.queue_limit).is_some()),
            ("maxSessions", limits.and_then(|l| l.max_sessions).is_some()),
            ("maxImages", limits.and_then(|l| l.max_images).is_some()),
            ("quotaRestSec", limits.and_then(|l| l.quota_rest_sec).is_some()),
            ("quotaResetAt", limits.and_then(|l| l.quota_reset_at).is_some()),
            ("restCap", limits.and_then(|l| l.rest_cap).is_some()),
            ("limitRestOff", limits.and_then(|l| l.limit_rest_off).is_some()),
        ] {
            if present {
                overridden.push(name.to_string());
            }
        }

        let resolved_limits = ResolvedLimits {
            max_concurrency,
            max_rpm,
            account_concurrency,
            account_max_rpm: global.account_max_rpm,
            queue_wait_ms,
            sticky_ttl_ms,
            first_token_timeout_ms,
            max_accounts: limits.and_then(|l| l.max_accounts),
            queue_limit: limits.and_then(|l| l.queue_limit),
            max_sessions: limits.and_then(|l| l.max_sessions),
            max_images: limits.and_then(|l| l.max_images),
            quota_rest_sec: limits.and_then(|l| l.quota_rest_sec),
            quota_reset_at: limits.and_then(|l| l.quota_reset_at),
            rest_cap: limits.and_then(|l| l.rest_cap),
            limit_rest_off: limits.and_then(|l| l.limit_rest_off).unwrap_or(false),
            overridden,
        };

        let resolved_failover = ResolvedFailover {
            fallback: failover.map(|f| f.fallback.clone()).unwrap_or_default(),
            sink: failover.and_then(|f| f.sink.clone()),
            use_first: failover.and_then(|f| f.use_first).unwrap_or(false),
            no_stand_in: failover.and_then(|f| f.no_stand_in).unwrap_or(false),
            affinity_ttl_ms: resolved_limits.sticky_ttl_ms,
            patience_ms: failover.and_then(|f| f.patience_ms),
            first_token_timeout_ms: resolved_limits.first_token_timeout_ms,
        };

        let proxy = self
            .transport
            .as_ref()
            .and_then(|t| t.proxy.clone())
            .filter(|p| !p.trim().is_empty())
            .or_else(|| self.proxy_url.clone().filter(|p| !p.trim().is_empty()));

        ResolvedProvider {
            limits: resolved_limits,
            failover: resolved_failover,
            catalog: resolve_catalog(self),
            proxy,
            rename_chain: rename_chain(self),
            account_pool_agent_id: self.account_pool.as_ref().and_then(|p| p.agent_id.clone()),
        }
    }
}

/// 改名链：旧 `was` + `meta.gave` 去重（不含当前 id）。
pub fn rename_chain(record: &ProviderRecord) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let gave = record.meta.as_ref().map(|m| m.gave.clone()).unwrap_or_default();
    for id in record.was.iter().chain(gave.iter()) {
        let trimmed = id.trim();
        if !trimmed.is_empty() && trimmed != record.id && !out.iter().any(|x| x == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

/// 统一收尾：去掉 `delisted` / `unlisted`（通配）并保序去重。
fn finish_catalog_models(catalog: &super::providers::ProviderCatalog, base: Vec<String>) -> Vec<String> {
    let mut models: Vec<String> = Vec::new();
    for model in base {
        if catalog.delisted.iter().any(|pattern| super::providers::glob_match(pattern, &model)) {
            continue;
        }
        if catalog.unlisted.iter().any(|pattern| super::providers::glob_match(pattern, &model)) {
            continue;
        }
        if !models.iter().any(|m| m == &model) {
            models.push(model);
        }
    }
    models
}

/// 目录合并解析（保存后的记录）：`catalog.picked`（非空白名单）或旧 `models` → 旧 `modelFilters` → 去 `delisted` → 去 `unlisted`。
pub fn resolve_catalog(record: &ProviderRecord) -> ResolvedCatalog {
    let catalog = record.catalog.clone().unwrap_or_default();
    let base: Vec<String> = if !catalog.picked.is_empty() {
        catalog.picked.clone()
    } else {
        apply_model_filters(&record.models, record.model_filters.as_ref())
    };
    let models = finish_catalog_models(&catalog, base);
    ResolvedCatalog {
        list_off: catalog.list_off.unwrap_or(false),
        models,
        unlisted: catalog.unlisted,
        picked: catalog.picked,
        delisted: catalog.delisted,
        free_only: catalog.free_only.unwrap_or(false),
        best_in_family: catalog.best_in_family.unwrap_or(false),
        aliases: catalog.aliases,
        contexts: catalog.contexts,
        families: catalog.families,
        effort_overrides: catalog.effort_overrides,
        price_overrides: catalog.price_overrides,
    }
}

/// 拉取结果上的目录规则（`providers.models` 在拉取到上游模型列表后调用；P3 立即生效）：
/// 有 `picked` 白名单 → 只留命中的；否则先过旧 `modelFilters`；最后去 `delisted` / `unlisted` 并保序去重。
pub fn apply_catalog_to_models(record: &ProviderRecord, fetched: &[String]) -> Vec<String> {
    let Some(catalog) = record.catalog.as_ref() else {
        return apply_model_filters(fetched, record.model_filters.as_ref());
    };
    let base: Vec<String> = if catalog.picked.is_empty() {
        apply_model_filters(fetched, record.model_filters.as_ref())
    } else {
        fetched
            .iter()
            .filter(|model| {
                catalog
                    .picked
                    .iter()
                    .any(|pattern| pattern == *model || super::providers::glob_match(pattern, model))
            })
            .cloned()
            .collect()
    };
    finish_catalog_models(catalog, base)
}

/// 按 id 取完整台账记录（含扩展字段与明文；仅本机进程内消费方使用，不下发前端）。
pub fn record_for_gateway(id: &str) -> Option<ProviderRecord> {
    super::providers::get_record(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use super::super::providers::{ProviderPricing, ProviderRateWindow, ProviderTransport};

    fn sample_record(v: serde_json::Value) -> ProviderRecord {
        serde_json::from_value(v).expect("fixture 反序列化")
    }

    #[test]
    fn provider_capabilities_manifest_covers_all_new_fields() {
        let fields = manifest();
        let mut keys: Vec<&str> = fields.iter().map(|f| f.key).collect();
        keys.sort_unstable();
        let before = keys.len();
        keys.dedup();
        assert_eq!(before, keys.len(), "manifest key 不得重复");
        assert!(fields.len() >= 80, "manifest 应覆盖 9 个能力域的全部扩展字段，当前 {}", fields.len());
        for field in &fields {
            assert!(!field.group.is_empty() && !field.label.is_empty() && !field.control.is_empty());
            assert!(
                matches!(field.phase, "P3" | "P4" | "P5" | "P6"),
                "未知阶段 {}",
                field.phase
            );
            assert!(
                field.gateway_hook.is_some() || is_effective_in_core(field.phase),
                "{} 缺执行点且非 P3",
                field.key
            );
        }
    }

    #[test]
    fn provider_record_extension_roundtrip_and_v1_compat() {
        // v1 旧样本（无任何扩展字段）：反序列化 → 序列化 → 读回无损。
        let v1 = json!({
            "id": "p1", "name": "老供应商", "baseUrl": "https://api.example.com/v1", "apiKey": "sk-old",
            "apiFormat": "openai-chat", "models": ["gpt-4o"], "enabled": true,
            "was": ["p0"], "proxyUrl": "http://127.0.0.1:7890", "routing": "rotate"
        });
        let record: ProviderRecord = serde_json::from_value(v1.clone()).unwrap();
        assert!(record.meta.is_none() && record.limits.is_none() && record.account_pool.is_none());
        let back = serde_json::to_value(&record).unwrap();
        assert_eq!(back["name"], "老供应商");
        assert_eq!(back["was"], json!(["p0"]));
        assert!(back.get("limits").is_none(), "未设置的扩展域不应出现在 JSON 里");

        // 全量扩展字段 roundtrip：9 个子对象 + keys 扩字段。
        let ext = json!({
            "id": "p2", "name": "扩展供应商", "baseUrl": "https://api.example.com/v1", "apiKey": "sk-new",
            "meta": { "website": "https://example.com", "keysUrl": "https://example.com/keys", "hidden": true, "gave": ["p-old"] },
            "catalog": { "listOff": true, "unlisted": ["gpt-3*"], "picked": ["gpt-4o"], "refreshEverySec": 3600, "freeOnly": true, "aliases": {"4o": "gpt-4o"} },
            "failover": { "fallback": ["backup/gpt-4o"], "affinityTtlMs": 60000, "firstTokenTimeoutMs": 15000 },
            "limits": { "maxConcurrency": 2, "maxRpm": 60, "queueWaitMs": 5000, "accountConcurrency": 1 },
            "quota": { "balanceProbe": { "url": "https://example.com/balance", "method": "GET", "token": "tok-secret" }, "budget": 100.0, "alerts": [{ "atPct": 80.0 }] },
            "pricing": { "priceRate": 1.5, "billing": "payg", "rateWindows": [{ "start": "22:00", "end": "08:00", "rate": 0.8 }] },
            "request": { "extraBody": { "temperature": 0 }, "passHeaders": ["x-trace"], "streamOff": true },
            "transport": { "proxy": "http://127.0.0.1:7890", "insecureTls": false, "clientCert": "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----", "clientKey": "-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----" },
            "accountPool": { "agentId": "codex", "scopes": ["default"], "accountCaps": { "a1": 2.0 }, "autoSwitch": true },
            "keys": [{ "apiKey": "sk-k1", "id": "k1", "name": "主 Key", "protocol": "chat", "plan": "pro", "models": ["gpt-4o"], "spendCap": 50.0, "caps": { "maxConcurrency": 2, "maxRpm": 30 } }]
        });
        let record: ProviderRecord = serde_json::from_value(ext).unwrap();
        validate_provider_extensions(&record).unwrap();
        let back = serde_json::to_value(&record).unwrap();
        assert_eq!(back["limits"]["maxConcurrency"], 2);
        assert_eq!(back["failover"]["firstTokenTimeoutMs"], 15000);
        assert_eq!(back["accountPool"]["agentId"], "codex");
        assert_eq!(back["keys"][0]["spendCap"], 50.0);
        assert_eq!(back["keys"][0]["caps"]["maxRpm"], 30);
        assert_eq!(back["pricing"]["rateWindows"][0]["rate"], 0.8);
        let again: ProviderRecord = serde_json::from_value(back).unwrap();
        assert_eq!(serde_json::to_value(&again).unwrap(), serde_json::to_value(&record).unwrap());
    }

    #[test]
    fn provider_record_p6_pricing_and_transport_roundtrip() {
        use std::collections::BTreeMap;
        // P6：pricing 的 key/endpoint/topUp 倍率与 transport 的 resolve/addresses 走 camelCase 无损 roundtrip。
        let raw = json!({
            "id": "p6", "name": "P6 供应商", "baseUrl": "https://api.example.com/v1",
            "pricing": {
                "priceRate": 1.25,
                "topUpRate": 2.0,
                "keyPriceRates": { "k1": 0.75 },
                "keyRateFactors": { "k1": 0.5, "k2": 1.5 },
                "endpointPriceRates": { "chat": 1.1, "responses": 0.9, "anthropic": 1.2, "gemini": 0.8 }
            },
            "transport": {
                "resolve": { "api.example.com": ["1.2.3.4", "1.2.3.4:8443", "dns:api.example.com"] },
                "addresses": ["https://backup1.example.com/v1", "https://backup2.example.com/v1"]
            }
        });
        let record: ProviderRecord = serde_json::from_value(raw).unwrap();
        validate_provider_extensions(&record).unwrap();
        let pricing = record.pricing.as_ref().unwrap();
        assert_eq!(pricing.top_up_rate, Some(2.0));
        assert_eq!(pricing.key_price_rates, BTreeMap::from([("k1".to_string(), 0.75)]));
        assert_eq!(pricing.key_rate_factors.get("k2"), Some(&1.5));
        assert_eq!(pricing.endpoint_price_rates.get("anthropic"), Some(&1.2));
        let transport = record.transport.as_ref().unwrap();
        assert_eq!(transport.resolve.get("api.example.com").map(Vec::len), Some(3));
        assert_eq!(transport.addresses.len(), 2);

        let back = serde_json::to_value(&record).unwrap();
        assert_eq!(back["pricing"]["topUpRate"], 2.0);
        assert_eq!(back["pricing"]["keyPriceRates"]["k1"], 0.75);
        assert_eq!(back["pricing"]["keyRateFactors"]["k1"], 0.5);
        assert_eq!(back["pricing"]["endpointPriceRates"]["chat"], 1.1);
        assert_eq!(back["transport"]["resolve"]["api.example.com"][1], "1.2.3.4:8443");
        assert_eq!(back["transport"]["addresses"][0], "https://backup1.example.com/v1");
        let again: ProviderRecord = serde_json::from_value(serde_json::to_value(&record).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(&again).unwrap(), serde_json::to_value(&record).unwrap());

        // 旧数据（无新字段）：反序列化得到空默认，序列化不冒出空对象/空数组。
        let legacy: ProviderRecord = serde_json::from_value(json!({
            "id": "old", "name": "旧记录", "baseUrl": "https://api.example.com/v1",
            "pricing": { "priceRate": 1.5 }, "transport": { "proxy": "direct" }
        }))
        .unwrap();
        let legacy_pricing = legacy.pricing.as_ref().unwrap();
        assert_eq!(legacy_pricing.top_up_rate, None);
        assert!(legacy_pricing.key_price_rates.is_empty());
        assert!(legacy_pricing.key_rate_factors.is_empty());
        assert!(legacy_pricing.endpoint_price_rates.is_empty());
        let legacy_transport = legacy.transport.as_ref().unwrap();
        assert!(legacy_transport.resolve.is_empty());
        assert!(legacy_transport.addresses.is_empty());
        let legacy_back = serde_json::to_value(&legacy).unwrap();
        assert!(legacy_back["pricing"].get("topUpRate").is_none());
        assert!(legacy_back["pricing"].get("keyPriceRates").is_none());
        assert!(legacy_back["transport"].get("resolve").is_none());
        assert!(legacy_back["transport"].get("addresses").is_none());
    }

    #[test]
    fn provider_record_resolve_prefers_provider_over_global() {
        let global = GlobalDefaults::default();
        // 未设 limits / failover：全部继承全局（8 / 0 / 4 / 30000 / 1800000）。
        let bare = sample_record(json!({ "id": "p1", "name": "n", "baseUrl": "https://a.example.com" }));
        let r = bare.resolve(&global);
        assert_eq!(r.limits.max_concurrency, 8);
        assert_eq!(r.limits.max_rpm, 0);
        assert_eq!(r.limits.account_concurrency, 4);
        assert_eq!(r.limits.queue_wait_ms, 30_000);
        assert_eq!(r.limits.sticky_ttl_ms, 1_800_000);
        assert_eq!(r.limits.first_token_timeout_ms, None);
        assert!(r.limits.overridden.is_empty());
        assert_eq!(r.proxy, None);

        // 供应商覆盖：limits / failover / transport / proxyUrl 兜底 / 改名链 / 账号池。
        let custom = sample_record(json!({
            "id": "p2", "name": "n", "baseUrl": "https://a.example.com",
            "proxyUrl": "http://127.0.0.1:7890",
            "was": ["old-a"],
            "meta": { "gave": ["old-b", "old-a"] },
            "failover": { "affinityTtlMs": 60000, "firstTokenTimeoutMs": 15000 },
            "limits": { "maxConcurrency": 2, "maxRpm": 60, "accountConcurrency": 1 },
            "transport": { "proxy": "socks5://127.0.0.1:1080" },
            "accountPool": { "agentId": "codex" }
        }));
        let r = custom.resolve(&global);
        assert_eq!(r.limits.max_concurrency, 2);
        assert_eq!(r.limits.max_rpm, 60);
        assert_eq!(r.limits.account_concurrency, 1);
        assert_eq!(r.limits.queue_wait_ms, 30_000, "未覆盖字段仍继承全局");
        assert_eq!(r.limits.sticky_ttl_ms, 60_000);
        assert_eq!(r.limits.first_token_timeout_ms, Some(15_000));
        assert!(r.limits.overridden.contains(&"maxConcurrency".to_string()));
        assert!(!r.limits.overridden.contains(&"queueWaitMs".to_string()));
        assert_eq!(r.proxy.as_deref(), Some("socks5://127.0.0.1:1080"));
        assert_eq!(r.rename_chain, vec!["old-a".to_string(), "old-b".to_string()]);
        assert_eq!(r.account_pool_agent_id.as_deref(), Some("codex"));

        // transport.proxy 未设 → 回落旧 proxyUrl（旧字段兼容）。
        let old_proxy = sample_record(json!({ "id": "p3", "name": "n", "baseUrl": "https://a.example.com", "proxyUrl": "http://127.0.0.1:7890" }));
        assert_eq!(old_proxy.resolve(&global).proxy.as_deref(), Some("http://127.0.0.1:7890"));
    }

    #[test]
    fn provider_record_resolve_catalog_merges_old_fields() {
        let record = sample_record(json!({
            "id": "p1", "name": "n", "baseUrl": "https://a.example.com",
            "models": ["gpt-4o", "gpt-3.5", "o3-mini", "claude-3"],
            "modelFilters": { "include": ["gpt-*", "o3-*", "claude-*", "deepseek-*"], "exclude": ["*-mini"] },
            "catalog": { "delisted": ["claude-*"], "unlisted": ["gpt-3*"], "aliases": {"4o": "gpt-4o"}, "contexts": {"gpt-4o": 128000} }
        }));
        let catalog = record.resolve(&GlobalDefaults::default()).catalog;
        assert_eq!(catalog.models, vec!["gpt-4o".to_string()]);
        assert_eq!(catalog.resolve_alias("4o"), "gpt-4o");
        assert_eq!(catalog.resolve_alias("o3"), "o3");
        assert_eq!(catalog.contexts.get("gpt-4o"), Some(&128000));

        // picked 非空 → 白名单优先于旧 models。
        let picked = sample_record(json!({
            "id": "p2", "name": "n", "baseUrl": "https://a.example.com",
            "models": ["gpt-4o"],
            "catalog": { "picked": ["o3-mini", "gpt-4o"], "unlisted": ["o3-*"] }
        }));
        let catalog = picked.resolve(&GlobalDefaults::default()).catalog;
        assert_eq!(catalog.models, vec!["gpt-4o".to_string()]);

        // 拉取结果上的目录规则（providers.models）：picked 白名单 ∩ 上游实际可用 → 去 delisted / unlisted。
        let fetched = vec![
            "gpt-4o".to_string(),
            "gpt-4o-mini".to_string(),
            "o3-mini".to_string(),
            "claude-3".to_string(),
        ];
        assert_eq!(apply_catalog_to_models(&picked, &fetched), vec!["gpt-4o".to_string()]);
        // 无 picked 时走旧 modelFilters + delisted/unlisted。
        assert_eq!(apply_catalog_to_models(&record, &fetched), vec!["gpt-4o".to_string()]);
        // 无 catalog 的旧记录：行为与旧 apply_model_filters 完全一致（不回归）。
        let legacy = sample_record(json!({
            "id": "p3", "name": "n", "baseUrl": "https://a.example.com", "models": ["a"],
            "modelFilters": { "exclude": ["*-mini"] }
        }));
        assert_eq!(
            apply_catalog_to_models(&legacy, &fetched),
            vec!["gpt-4o".to_string(), "claude-3".to_string()]
        );

        // 全局默认读自 gateway_unified.json 的 snake_case 字段（缺省回落内置默认）。
        let cfg = json!({ "source_max_concurrency": 12, "source_max_rpm": 240, "sticky_ttl_ms": 600000, "first_token_timeout_ms": 25000 });
        let global = GlobalDefaults::from_unified_config(&cfg);
        assert_eq!(global.max_concurrency, 12);
        assert_eq!(global.max_rpm, 240);
        assert_eq!(global.sticky_ttl_ms, 600_000);
        assert_eq!(global.account_concurrency, 4, "未配置项回落内置默认");
        assert_eq!(global.first_token_timeout_ms, Some(25_000));
        assert_eq!(GlobalDefaults::from_unified_config(&json!({})), GlobalDefaults::default());
    }

    #[test]
    fn provider_record_extension_validation_rejects_bad_values() {
        let mut record = sample_record(json!({ "id": "p1", "name": "n", "baseUrl": "https://a.example.com" }));
        record.limits = Some(super::super::providers::ProviderLimits { max_concurrency: Some(0), ..Default::default() });
        let err = validate_provider_extensions(&record).unwrap_err();
        assert!(err.contains("provider_limits_range") && err.contains("maxConcurrency"), "{err}");

        record.limits = Some(super::super::providers::ProviderLimits { max_concurrency: Some(4), ..Default::default() });
        record.failover = Some(super::super::providers::ProviderFailover { first_token_timeout_ms: Some(50), ..Default::default() });
        assert!(validate_provider_extensions(&record).unwrap_err().contains("firstTokenTimeoutMs"));

        record.failover = None;
        record.pricing = Some(super::super::providers::ProviderPricing { price_rate: Some(-1.0), ..Default::default() });
        assert!(validate_provider_extensions(&record).unwrap_err().contains("priceRate"));

        record.pricing = Some(super::super::providers::ProviderPricing { billing: Some("weird".into()), ..Default::default() });
        assert!(validate_provider_extensions(&record).unwrap_err().contains("billing"));

        record.pricing = None;
        record.meta = Some(super::super::providers::ProviderMeta { website: Some("ftp://example.com".into()), ..Default::default() });
        assert!(validate_provider_extensions(&record).unwrap_err().contains("website"));

        record.meta = None;
        record.quota = Some(super::super::providers::ProviderQuota { alerts: vec![super::super::providers::ProviderQuotaAlert { at_pct: 120.0, ..Default::default() }], ..Default::default() });
        assert!(validate_provider_extensions(&record).unwrap_err().contains("atPct"));

        record.quota = Some(super::super::providers::ProviderQuota {
            balance_probe: Some(super::super::providers::ProviderBalanceProbe { token: Some("sk-••••1234".into()), ..Default::default() }),
            ..Default::default()
        });
        assert!(validate_provider_extensions(&record).unwrap_err().contains("provider_quota_token_masked"));

        record.quota = None;
        record.transport = Some(super::super::providers::ProviderTransport { proxy: Some("not a url".into()), ..Default::default() });
        assert!(validate_provider_extensions(&record).unwrap_err().contains("provider_transport_proxy_invalid"));
    }

    #[test]
    fn provider_record_p6_value_validation_accepts_and_rejects() {
        let base = || sample_record(json!({ "id": "p6v", "name": "n", "baseUrl": "https://a.example.com" }));
        let check = |record: &ProviderRecord| validate_provider_extensions(record);

        // ── pricing.priceRate：0..=1000、最多 3 位小数（对齐 magpie PriceRateOK）──
        let mut r = base();
        r.pricing = Some(ProviderPricing { price_rate: Some(1.234), ..Default::default() });
        check(&r).expect("3 位小数合法");

        let mut r = base();
        r.pricing = Some(ProviderPricing { price_rate: Some(1000.0), ..Default::default() });
        check(&r).expect("priceRate=1000 合法");

        let mut r = base();
        r.pricing = Some(ProviderPricing { price_rate: Some(1.2345), ..Default::default() });
        let err = check(&r).unwrap_err();
        assert!(err.contains("priceRate") && err.contains("3 位小数"), "{err}");

        let mut r = base();
        r.pricing = Some(ProviderPricing { price_rate: Some(f64::INFINITY), ..Default::default() });
        assert!(check(&r).unwrap_err().contains("priceRate"));

        let mut r = base();
        r.pricing = Some(ProviderPricing { price_rate: Some(1000.001), ..Default::default() });
        assert!(check(&r).unwrap_err().contains("priceRate"));

        // ── pricing.topUpRate：有限 0..=1000、最多 4 位小数（对齐 magpie TopUpRateOK）──
        let mut r = base();
        r.pricing = Some(ProviderPricing { top_up_rate: Some(0.0), ..Default::default() });
        check(&r).expect("topUpRate=0 合法");
        let mut r = base();
        r.pricing = Some(ProviderPricing { top_up_rate: Some(1000.0), ..Default::default() });
        check(&r).expect("topUpRate=1000 合法");
        let mut r = base();
        r.pricing = Some(ProviderPricing { top_up_rate: Some(0.0714), ..Default::default() });
        check(&r).expect("topUpRate 4 位小数合法");
        let mut r = base();
        r.pricing = Some(ProviderPricing { top_up_rate: Some(0.07145), ..Default::default() });
        let err = check(&r).unwrap_err();
        assert!(err.contains("topUpRate") && err.contains("4 位小数"), "{err}");
        for bad in [-0.01, 1000.01, f64::NAN, f64::INFINITY] {
            let mut r = base();
            r.pricing = Some(ProviderPricing { top_up_rate: Some(bad), ..Default::default() });
            let err = check(&r).unwrap_err();
            assert!(err.contains("topUpRate"), "{bad}: {err}");
        }

        // ── pricing 三张 map：key 非空；keyPriceRates / endpointPriceRates >0 <=1000 且 3 位小数；
        //    keyRateFactors (0,1000] 且 4 位小数；endpoint key 白名单 ──
        let mut r = base();
        r.pricing = Some(ProviderPricing {
            key_price_rates: std::collections::BTreeMap::from([("k1".into(), 0.75), ("k2".into(), 1000.0)]),
            key_rate_factors: std::collections::BTreeMap::from([("k1".into(), 0.5), ("".into(), 1.0)]),
            ..Default::default()
        });
        let err = check(&r).unwrap_err();
        assert!(err.contains("keyRateFactors") && err.contains("key 不能为空"), "{err}");

        let mut r = base();
        r.pricing = Some(ProviderPricing {
            key_price_rates: std::collections::BTreeMap::from([("".into(), 1.0)]),
            ..Default::default()
        });
        assert!(check(&r).unwrap_err().contains("keyPriceRates"));

        let mut r = base();
        r.pricing = Some(ProviderPricing {
            key_price_rates: std::collections::BTreeMap::from([("k1".into(), 0.0)]),
            ..Default::default()
        });
        assert!(check(&r).unwrap_err().contains("keyPriceRates"));

        let mut r = base();
        r.pricing = Some(ProviderPricing {
            key_price_rates: std::collections::BTreeMap::from([("k1".into(), 1.2345)]),
            ..Default::default()
        });
        assert!(check(&r).unwrap_err().contains("keyPriceRates"));

        let mut r = base();
        r.pricing = Some(ProviderPricing {
            key_rate_factors: std::collections::BTreeMap::from([("k1".into(), 0.0)]),
            ..Default::default()
        });
        assert!(check(&r).unwrap_err().contains("keyRateFactors"));

        let mut r = base();
        r.pricing = Some(ProviderPricing {
            key_rate_factors: std::collections::BTreeMap::from([("k1".into(), 1000.5)]),
            ..Default::default()
        });
        assert!(check(&r).unwrap_err().contains("keyRateFactors"));

        let mut r = base();
        r.pricing = Some(ProviderPricing {
            key_rate_factors: std::collections::BTreeMap::from([("k1".into(), 1.23456)]),
            ..Default::default()
        });
        assert!(check(&r).unwrap_err().contains("keyRateFactors"));

        let mut r = base();
        r.pricing = Some(ProviderPricing {
            endpoint_price_rates: std::collections::BTreeMap::from([
                ("chat".into(), 1.1),
                ("responses".into(), 0.9),
                ("anthropic".into(), 1.2),
                ("gemini".into(), 0.8),
            ]),
            ..Default::default()
        });
        check(&r).expect("四种白名单 endpoint 合法");

        let mut r = base();
        r.pricing = Some(ProviderPricing {
            endpoint_price_rates: std::collections::BTreeMap::from([("embeddings".into(), 1.0)]),
            ..Default::default()
        });
        assert!(check(&r).unwrap_err().contains("endpointPriceRates"));

        let mut r = base();
        r.pricing = Some(ProviderPricing {
            endpoint_price_rates: std::collections::BTreeMap::from([("".into(), 1.0)]),
            ..Default::default()
        });
        assert!(check(&r).unwrap_err().contains("endpointPriceRates"));

        let mut r = base();
        r.pricing = Some(ProviderPricing {
            endpoint_price_rates: std::collections::BTreeMap::from([("chat".into(), 0.0)]),
            ..Default::default()
        });
        assert!(check(&r).unwrap_err().contains("endpointPriceRates"));

        let mut r = base();
        r.pricing = Some(ProviderPricing {
            endpoint_price_rates: std::collections::BTreeMap::from([("chat".into(), 1000.1)]),
            ..Default::default()
        });
        assert!(check(&r).unwrap_err().contains("endpointPriceRates"));

        // ── billing 仅 plan|payg ──
        for ok in ["plan", "payg", "PAYG", ""] {
            let mut r = base();
            r.pricing = Some(ProviderPricing { billing: Some(ok.into()), ..Default::default() });
            check(&r).unwrap_or_else(|e| panic!("billing {ok:?} 应合法：{e}"));
        }
        let mut r = base();
        r.pricing = Some(ProviderPricing { billing: Some("subscription".into()), ..Default::default() });
        assert!(check(&r).unwrap_err().contains("billing"));

        // ── rateWindows：HH:MM 合法且不同、rate 0..=100、最多 24 个 ──
        let window = |start: &str, end: &str, rate: f64| ProviderRateWindow { start: start.into(), end: end.into(), rate };
        let mut r = base();
        r.pricing = Some(ProviderPricing { rate_windows: vec![window("00:00", "23:59", 1.0), window("22:00", "06:00", 0.0)], ..Default::default() });
        check(&r).expect("合法窗口合法");

        for bad in [window("24:00", "06:00", 1.0), window("09:60", "10:00", 1.0), window("", "10:00", 1.0), window("09:00", "9点", 1.0)] {
            let mut r = base();
            r.pricing = Some(ProviderPricing { rate_windows: vec![bad], ..Default::default() });
            let err = check(&r).unwrap_err();
            assert!(err.contains("rateWindows") && err.contains("HH:MM"), "{err}");
        }
        let mut r = base();
        r.pricing = Some(ProviderPricing { rate_windows: vec![window("09:00", "09:00", 1.0)], ..Default::default() });
        assert!(check(&r).unwrap_err().contains("不能相同"));
        let mut r = base();
        r.pricing = Some(ProviderPricing { rate_windows: vec![window("09:00", "10:00", 100.1)], ..Default::default() });
        assert!(check(&r).unwrap_err().contains("rateWindows"));
        let mut r = base();
        r.pricing = Some(ProviderPricing {
            rate_windows: (0..25).map(|_| window("09:00", "10:00", 1.0)).collect(),
            ..Default::default()
        });
        assert!(check(&r).unwrap_err().contains("最多 24"));

        // ── transport.proxy：direct / global / http(s)/socks5(h) URL 且 host 非空 ──
        for ok in ["", "direct", "DIRECT", "global", "http://127.0.0.1:7890", "https://proxy.example.com:443", "socks5://127.0.0.1:1080", "socks5h://127.0.0.1:1080"] {
            let mut r = base();
            r.transport = Some(ProviderTransport { proxy: Some(ok.into()), ..Default::default() });
            check(&r).unwrap_or_else(|e| panic!("proxy {ok:?} 应合法：{e}"));
        }
        for bad in ["not a url", "ftp://127.0.0.1:21", "http://", "socks5://", "system"] {
            let mut r = base();
            r.transport = Some(ProviderTransport { proxy: Some(bad.into()), ..Default::default() });
            let err = check(&r).unwrap_err();
            assert!(err.contains("provider_transport_proxy_invalid"), "{bad}: {err}");
        }

        // ── transport.clientCert / clientKey：成对 + PEM 块 ──
        let cert_pem = "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----";
        let key_pem = "-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----";
        let rsa_key_pem = "-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----";
        for key in [key_pem, rsa_key_pem] {
            let mut r = base();
            r.transport = Some(ProviderTransport {
                client_cert: Some(cert_pem.into()),
                client_key: Some(key.into()),
                ..Default::default()
            });
            check(&r).expect("成对 PEM 合法");
        }
        let mut r = base();
        r.transport = Some(ProviderTransport { client_cert: Some(cert_pem.into()), ..Default::default() });
        let err = check(&r).unwrap_err();
        assert!(err.contains("provider_transport_client_pair_invalid") && err.contains("成对"), "{err}");

        let mut r = base();
        r.transport = Some(ProviderTransport { client_key: Some(key_pem.into()), ..Default::default() });
        let err = check(&r).unwrap_err();
        assert!(err.contains("provider_transport_client_pair_invalid"), "{err}");

        let mut r = base();
        r.transport = Some(ProviderTransport { client_cert: Some("not a pem".into()), client_key: Some(key_pem.into()), ..Default::default() });
        let err = check(&r).unwrap_err();
        assert!(err.contains("provider_transport_client_cert_invalid"), "{err}");

        let mut r = base();
        r.transport = Some(ProviderTransport { client_cert: Some(cert_pem.into()), client_key: Some("not a key".into()), ..Default::default() });
        let err = check(&r).unwrap_err();
        assert!(err.contains("provider_transport_client_key_invalid"), "{err}");

        // ── transport.serverCa：含 CERTIFICATE 块 ──
        let mut r = base();
        r.transport = Some(ProviderTransport { server_ca: Some(cert_pem.into()), ..Default::default() });
        check(&r).expect("serverCa 合法");
        let mut r = base();
        r.transport = Some(ProviderTransport { server_ca: Some("not a pem".into()), ..Default::default() });
        assert!(check(&r).unwrap_err().contains("provider_transport_server_ca_invalid"));

        // ── transport.serverPin：sha256:<64hex> / 裸 hex / 冒号 hex ──
        let hex = "ab".repeat(32);
        let colon = (0..32).map(|_| "ab".to_string()).collect::<Vec<_>>().join(":");
        for ok in [format!("sha256:{hex}"), format!("SHA256:{hex}"), hex.clone(), colon, "  ".to_string()] {
            let mut r = base();
            r.transport = Some(ProviderTransport { server_pin: Some(ok.clone()), ..Default::default() });
            check(&r).unwrap_or_else(|e| panic!("serverPin {ok:?} 应合法：{e}"));
        }
        for bad in ["not-a-fingerprint", "sha256:abcd", &"zz".repeat(32)] {
            let mut r = base();
            r.transport = Some(ProviderTransport { server_pin: Some(bad.to_string()), ..Default::default() });
            let err = check(&r).unwrap_err();
            assert!(err.contains("provider_transport_server_pin_invalid"), "{bad}: {err}");
        }

        // ── transport.resolve：host / 地址格式 ──
        let mut r = base();
        r.transport = Some(ProviderTransport {
            resolve: std::collections::BTreeMap::from([(
                "api.example.com".to_string(),
                vec!["127.0.0.1".into(), "127.0.0.1:8443".into(), "::1".into(), "[::1]:443".into(), "dns:api.example.com".into()],
            )]),
            ..Default::default()
        });
        check(&r).expect("resolve 合法");

        for (host, addr) in [
            ("", "127.0.0.1"),
            ("http://api.example.com", "127.0.0.1"),
            ("api.example.com:443", "127.0.0.1"),
            ("api example.com", "127.0.0.1"),
            ("api.example.com", "not-an-ip"),
            ("api.example.com", "127.0.0.1:0"),
            ("api.example.com", "127.0.0.1:70000"),
            ("api.example.com", "dns:"),
            ("api.example.com", ""),
        ] {
            let mut r = base();
            r.transport = Some(ProviderTransport {
                resolve: std::collections::BTreeMap::from([(host.to_string(), vec![addr.to_string()])]),
                ..Default::default()
            });
            let err = check(&r).unwrap_err();
            assert!(err.contains("provider_transport_resolve_invalid"), "{host:?}/{addr:?}: {err}");
        }

        // ── transport.addresses：http(s) URL ──
        let mut r = base();
        r.transport = Some(ProviderTransport {
            addresses: vec!["https://backup1.example.com/v1".into(), "http://backup2.example.com:8080".into()],
            ..Default::default()
        });
        check(&r).expect("addresses 合法");
        for bad in ["", "ftp://backup.example.com", "backup.example.com", "http://", "https://bad host/v1"] {
            let mut r = base();
            r.transport = Some(ProviderTransport { addresses: vec![bad.to_string()], ..Default::default() });
            let err = check(&r).unwrap_err();
            assert!(err.contains("provider_transport_addresses_invalid"), "{bad:?}: {err}");
        }

        // NaN（不可由 JSON 表达）：struct 直构也要拦住。
        let mut r = base();
        r.pricing = Some(ProviderPricing {
            key_price_rates: std::collections::BTreeMap::from([("k1".into(), f64::NAN)]),
            ..Default::default()
        });
        assert!(check(&r).unwrap_err().contains("keyPriceRates"));
    }

    #[test]
    fn provider_record_extension_secrets_are_masked() {
        // 走 save() 的掩码路径：quota.balanceProbe.token 与 transport.clientKey 在列表里掩码。
        let record = sample_record(json!({
            "id": "p-mask", "name": "掩码", "baseUrl": "https://a.example.com",
            "quota": { "balanceProbe": { "token": "tok-secret-123456" } },
            "transport": { "clientKey": "PEM-SECRET-KEY-ABCDEF" }
        }));
        let value = super::super::providers::masked_record_value_for_test(&record);
        let token = value["quota"]["balanceProbe"]["token"].as_str().unwrap();
        let client_key = value["transport"]["clientKey"].as_str().unwrap();
        assert_ne!(token, "tok-secret-123456");
        assert_ne!(client_key, "PEM-SECRET-KEY-ABCDEF");
        assert!(token.contains("••••") || token.chars().all(|c| c == '•'));
        assert!(client_key.contains("••••"));
    }

    #[test]
    fn provider_keys_extension_fields_roundtrip() {
        let record = sample_record(json!({
            "id": "p-keys", "name": "多 Key", "baseUrl": "https://a.example.com",
            "keys": [
                { "apiKey": "sk-1", "weight": 3, "enabled": true },
                { "apiKey": "sk-2", "id": "k2", "name": "备用", "protocol": "anthropic", "plan": "team",
                  "models": ["claude-3"], "proxy": "http://127.0.0.1:7890", "spendCap": 20.0,
                  "caps": { "maxConcurrency": 1, "maxRpm": 10, "dailyAmount": 5.0, "monthlyAmount": 30.0 } }
            ]
        }));
        validate_provider_extensions(&record).unwrap();
        let back = serde_json::to_value(&record).unwrap();
        // 旧 Key（只有 3 个字段）不带扩展键（skip_serializing_if）。
        assert!(back["keys"][0].get("spendCap").is_none());
        assert_eq!(back["keys"][1]["name"], "备用");
        assert_eq!(back["keys"][1]["caps"]["dailyAmount"], 5.0);
        // 掩码：keys[].apiKey 不回传明文（由 masked_record_value 负责，见 T_MASK 测试）。
        let parsed: ProviderRecord = serde_json::from_value(back).unwrap();
        assert_eq!(parsed.keys[1].caps.as_ref().unwrap().monthly_amount, Some(30.0));
    }
}