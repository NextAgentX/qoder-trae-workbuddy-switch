//! 账号选择策略（`current` / `pinned` / `max_credits`；P0-8）。

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use buddy_switch_core::modules::account;
use buddy_switch_core::modules::auth_file;
use buddy_switch_core::modules::config as core_config;
use buddy_switch_core::modules::credits;
use buddy_switch_core::modules::providers::ProviderAccountPool;
use buddy_switch_core::modules::region::{self, Region, RegionMismatch};
use buddy_switch_core::modules::upstream_accounts::AccountRuntime;

use crate::error::{GatewayError, NoCredentialCause};

/// 账号选择策略（按 region 各自独立配置）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AccountStrategy {
    /// 读该 region 认证文件指向的账号（跟随桌面端登录态）。
    ///
    /// 这是「不指定（自动择优）」档：池非空时按权重选号（+ 会话粘性），池为空时
    /// 退化为跟随登录态。**不是**未配置时的默认档 —— 默认是
    /// [`AccountStrategy::Sequential`]（见该变体的说明）。
    Current,
    /// 固定账号：账号库按 id 选择。
    Pinned { account_id: String },
    /// 积分最多：在账号库中选剩余积分最高者。
    MaxCredits,
    /// 随机：在**合格候选**内均匀抽签（不看权重）。
    ///
    /// ## 与「自动择优」的区别（为什么这不是重复功能）
    ///
    /// 自动择优 = 六因子权重 + 加权抽签 —— 它是**有偏**的：积分多、闲置久的号更容易被选中，
    /// 长期跑下来会把某几个号抽干，而其它号几乎不动。
    /// 用户要「把额度平均分摊到几个号」时，只有**均匀**抽签满足得了。
    ///
    /// ## 硬约束一条不少
    ///
    /// 排除 / 禁用 / 冷却 / 模型冷却 / 在途满 / 成本分层**照样生效** ——
    /// 「随机」只影响「在合格候选里挑谁」，不改变「谁合格」。
    Random,
    /// 顺序：**粘住当前账号**，只有它不可用时才换下一个（issue #102）。
    ///
    /// ★ **未配置时的默认档**（2026-12-15 起）：新装 / 从未保存过策略时用它，
    /// 目的是复用上游前缀缓存、降低 token 消耗（与 `Random` 正好相反）。
    /// 已显式保存过别的档位的用户**不受影响** —— 默认只覆盖「没有选择」的情形。
    ///
    /// ## 为什么需要它（与 `Random` 的目的正好相反）
    ///
    /// `Random` 每轮都可能换号 ⇒ 同一段对话的上下文落在不同账号上，上游侧的
    /// 前缀缓存（KV cache）命中率归零，**同样的上下文被反复按输入计价**。
    /// 用户体感就是「token 消耗快得离谱」。
    ///
    /// 本档把「一个号用到不能再用」显式表达出来：健康就一直用它，被限流 / 冷却 /
    /// 排除 / 占满在途才换下一个。语义与「指定账号」的区别是**它自己会换**，
    /// 与「自动择优」的区别是**它不按权重重新抽签**。
    ///
    /// ## 硬约束同样一条不少
    ///
    /// 与 `Random` 一致：本档只决定「在合格候选里挑谁」，不改变「谁合格」。
    #[default]
    Sequential,
}

/// 以严格大于选择积分最高账号；并列时保留先出现者。
fn select_max_credit_candidate<I>(candidates: I) -> Option<Value>
where
    I: IntoIterator<Item = (f64, Value)>,
{
    let mut best: Option<(f64, Value)> = None;
    for (remaining, account) in candidates {
        if best
            .as_ref()
            .map(|(current, _)| remaining > *current)
            .unwrap_or(true)
        {
            best = Some((remaining, account));
        }
    }
    best.map(|(_, account)| account)
}

/// 账号选择器。
pub struct AccountSelector;

impl AccountSelector {
    /// 返回该 region 选中的账号（含 `access_token` / `domain` / `uid`）。
    ///
    /// 选中的账号会做**安全红线 F** 校验：`region_of(domain)` 必须等于目标
    /// region，否则返回 [`GatewayError::RegionMismatch`]（含修复指引）。
    pub async fn select(
        &self,
        region: Region,
        strategy: &AccountStrategy,
    ) -> Result<Value, GatewayError> {
        let account = match strategy {
            // 「顺序」在**池为空**时与「跟随登录态」同义：池里没有任何治理信息
            // （健康 / 冷却 / 在途全都不知道），此时唯一能保证「稳定用同一个号」的
            // 就是客户端当前登录的那个 —— 也正是用户此刻在用的号。
            //
            // ★ 不要在这里改成「账号库第一个」：账号库是**备份**，它可能早就失效
            //   （401 三振之后仍留在库里），而登录态是活的那一个。
            AccountStrategy::Current | AccountStrategy::Sequential => {
                // 安全红线 F：先用 core 的校验读取（region 不符 → RegionMismatch，
                // 且不发起任何上游请求），再导入账号并二次防御校验。
                auth_file::read_auth_file_checked_for(region)
                    .map_err(GatewayError::RegionMismatch)?;
                // 认证文件缺失 / 存在但读不出凭据 ⇒ 这一档**确实**该让人去登录，
                // 文案保留桌面端指引（并补 headless 的替代做法）。
                let account = auth_file::import_from_auth_file_for(region).ok_or(
                    GatewayError::NoCredential {
                        region,
                        cause: NoCredentialCause::AuthFileMissing,
                    },
                )?;
                ensure_region(&account, region)?;
                Ok(account)
            }
            AccountStrategy::Pinned { account_id } => {
                // 「指定的账号不在库里」与「没登录」是两回事：登录救不了被删的账号，
                // 该做的是重新指定或改回自动择优。
                let account = account::find_account_for(region, account_id).ok_or(
                    GatewayError::NoCredential {
                        region,
                        cause: NoCredentialCause::PinnedMissing,
                    },
                )?;
                ensure_region(&account, region)?;
                Ok(account)
            }
            AccountStrategy::MaxCredits => {
                let accounts = account::load_accounts_for(region);
                if accounts.is_empty() {
                    return Err(GatewayError::NoCredential {
                        region,
                        cause: NoCredentialCause::StoreEmpty,
                    });
                }
                let mut candidates = Vec::with_capacity(accounts.len());
                for account in accounts {
                    let credits_value = credits::get_credit_expiry(&account).await;
                    let remaining = credits_value
                        .get("totalRemaining")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    candidates.push((remaining, account));
                }
                let account =
                    select_max_credit_candidate(candidates).expect("accounts is non-empty");
                ensure_region(&account, region)?;
                Ok(account)
            }
            AccountStrategy::Random => {
                // 兜底路径（池为空时才会走到）：从账号库里**均匀**抽一个。
                //
                // 为什么这里用系统时间做种子而不是可复现的种子：兜底路径没有任何
                // 「本轮已试过」的上下文，抽重了也只影响一次请求；而可复现的种子
                // 会让「随机」在每次重启后都抽到同一个号 —— 与功能意图相反。
                let accounts = account::load_accounts_for(region);
                if accounts.is_empty() {
                    return Err(GatewayError::NoCredential {
                        region,
                        cause: NoCredentialCause::StoreEmpty,
                    });
                }
                let seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.subsec_nanos() as usize)
                    .unwrap_or(0);
                let account = accounts[seed % accounts.len()].clone();
                ensure_region(&account, region)?;
                Ok(account)
            }
        }?;

        // 加密信封凭据不得送进网关：`build_chat_headers` 会把信封折成**空 `Bearer`**，
        // 上游只会回 401，而用户看到的是网关的 HTML 错误页。
        //
        // ★ 这条是「本机导入接受信封」（core `imported_account_from_root` 的
        //   `plain_text_or_envelope` 改造）的**必要配套**：改造之前 `Current` 策略会因
        //   导入失败而报 `NoCredential`（响亮、可行动），改造之后就会静默发出空 Bearer。
        //   三种策略都可能选出信封账号（`Pinned` / `MaxCredits` 走账号库，而库里在
        //   明文过期后也会被信封接管），故拦在 match 之后而不是各分支里。
        if account::is_envelope(&account, "access_token") {
            return Err(GatewayError::EncryptedCredential { region });
        }
        Ok(account)
    }
}

/// 构造某 region 的策略展示对象：`{ region, strategy, selected, error?, note? }`。
///
/// `selected` 只做**本地**解析（`current` 读认证文件 / `pinned` 查账号库），
/// 因此该接口恒定快速、无网络请求。`max_credits` 需要按实时积分对**全部**账号
/// 逐个发起请求择优，不适合在管理页轮询时预取，故返回 `selected: null` 并附
/// `note` 说明，由前端提示「每次请求时实时择优」。
pub async fn describe_strategy(region: Region, strategy: &AccountStrategy) -> Value {
    let mut described = serde_json::json!({
        "region": region,
        "strategy": serde_json::to_value(strategy).unwrap_or(Value::Null),
        "selected": Value::Null,
    });
    match strategy {
        AccountStrategy::MaxCredits => {
            described["note"] = serde_json::json!(
                "max_credits 在每次请求时按实时积分择优，此处不预取（避免 N 次网络请求）"
            );
        }
        _ => match AccountSelector.select(region, strategy).await {
            Ok(account) => {
                // account_meta 已剥离 token，可直接下发前端。
                described["selected"] = account::account_meta(&account);
            }
            Err(error) => {
                described["error"] = serde_json::json!(error.message());
            }
        },
    }
    described
}

/// 校验凭据 domain 所属 region 与目标 region 一致（安全红线 F）。
pub fn ensure_region(account: &Value, region: Region) -> Result<(), GatewayError> {
    let domain = account
        .get("domain")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let actual = region::region_of(&domain);
    if actual == region {
        return Ok(());
    }
    let spec = region::region_spec(region);
    Err(GatewayError::RegionMismatch(RegionMismatch {
        actual_domain: domain,
        expected_file: spec.auth_filename.to_string(),
        env_var: spec.auth_env.to_string(),
        actual_region: actual,
        expected_region: region,
    }))
}

/// 策略持久化文件（与 `gateway_config.json` 同目录）。
pub fn strategy_file() -> PathBuf {
    region::gateway_config_file().with_file_name("gateway_strategy.json")
}

/// 读取各 region 策略（缺失回落空表 → 各处默认 [`AccountStrategy::Sequential`]）。
pub fn load_strategies() -> HashMap<Region, AccountStrategy> {
    let file = strategy_file();
    if let Ok(text) = std::fs::read_to_string(&file) {
        if let Ok(map) = serde_json::from_str::<HashMap<Region, AccountStrategy>>(&text) {
            return map;
        }
    }
    HashMap::new()
}

/// 保存各 region 策略。
pub fn save_strategies(map: &HashMap<Region, AccountStrategy>) -> Result<(), String> {
    let file = strategy_file();
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let content = serde_json::to_string_pretty(map).map_err(|error| error.to_string())?;
    core_config::atomic_write(&file, &content).map_err(|error| error.to_string())
}

// ─────────────────────────── P4 账号池（`accountPool.*`）纯函数 ───────────────────────────

/// `keepLogin` 凭据临近过期的默认阈值（毫秒）：`expires_at` 距当前不足该值即视为待续期。
pub const KEEP_LOGIN_REFRESH_THRESHOLD_MS: i64 = 120_000;

/// 模型通配匹配：`*` 全匹配；`前缀*` 前缀匹配；其余按模型 id 精确匹配（忽略大小写）。
pub fn model_pattern_matches(pattern: &str, model: &str) -> bool {
    let pattern = pattern.trim();
    let model = model.trim();
    if pattern.is_empty() || pattern == "*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        let prefix = prefix.to_ascii_lowercase();
        return model.to_ascii_lowercase().starts_with(&prefix);
    }
    model.eq_ignore_ascii_case(pattern)
}

/// 账号是否通过账号池静态筛选（`scopes` / `account_ids` / `account_models`）。
///
/// - `scopes` 非空：账号 `scope` 必须命中其一；
/// - `account_ids` 非空：账号 `id` 必须命中其一；
/// - `account_models`：账号在 map 中时，请求模型必须匹配其任一通配模式；不在 map 中 = 不限制。
pub fn pool_account_eligible(
    account: &AccountRuntime,
    pool: &ProviderAccountPool,
    model: &str,
) -> bool {
    if !pool.scopes.is_empty() && !pool.scopes.iter().any(|scope| scope == &account.scope) {
        return false;
    }
    if !pool.account_ids.is_empty() && !pool.account_ids.iter().any(|id| id == &account.id) {
        return false;
    }
    if let Some(patterns) = pool.account_models.get(&account.id) {
        if !patterns.iter().any(|pattern| model_pattern_matches(pattern, model)) {
            return false;
        }
    }
    true
}

/// 按静态约束过滤账号列表（保持原顺序）。
pub fn filter_pool_accounts(
    accounts: &[AccountRuntime],
    pool: &ProviderAccountPool,
    model: &str,
) -> Vec<AccountRuntime> {
    accounts
        .iter()
        .filter(|account| pool_account_eligible(account, pool, model))
        .cloned()
        .collect()
}

/// `account_caps`：账号并发上限；缺省 / 非正数回落全局默认。
pub fn pool_account_concurrency(
    pool: &ProviderAccountPool,
    account_id: &str,
    default: usize,
) -> usize {
    pool.account_caps
        .get(account_id)
        .copied()
        .filter(|cap| *cap > 0.0)
        .map(|cap| cap as usize)
        .unwrap_or(default)
}

/// `auto_switch == Some(false)` ⇒ 不自动换号（仅尝试首个选中账号）；`None` / `Some(true)` 沿用轮换。
pub fn pool_auto_switch_off(pool: &ProviderAccountPool) -> bool {
    pool.auto_switch == Some(false)
}

/// `account_proxies`：账号专属代理 URL（缺省 `None` = 跟随全局上游代理）。
pub fn pool_account_proxy(pool: &ProviderAccountPool, account_id: &str) -> Option<String> {
    pool.account_proxies
        .get(account_id)
        .map(String::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// `keep_login`：账号凭据是否临近/已过期且具备刷新凭据。
///
/// `expires_at` 缺失 → 无法判断，不续期；`refresh_credential` 为空 → 无可刷新令牌，不续期。
pub fn pool_needs_refresh(account: &AccountRuntime, now_ms: i64, threshold_ms: i64) -> bool {
    if account.refresh_credential.trim().is_empty() {
        return false;
    }
    match account.expires_at {
        Some(expires) => expires - now_ms <= threshold_ms,
        None => false,
    }
}

/// 账号池转发约束：relay 内部携带供应商维度 + 池配置（`accountPool.*`）。
#[derive(Debug, Clone)]
pub struct PoolRelayConstraint {
    /// 供应商 id（记账 / 封顶作用域 `pool:{provider_id}`）。
    pub provider_id: String,
    /// 账号池原始配置（来自 `ProviderRuntime.account_pool`）。
    pub pool: ProviderAccountPool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn max_credits_selection_keeps_first_tie_and_uses_zero_for_missing_values() {
        let candidates = vec![
            (10.0, json!({"id": "first"})),
            (10.0, json!({"id": "tie"})),
            (0.0, json!({"id": "missing"})),
        ];
        let selected = select_max_credit_candidate(candidates).unwrap();
        assert_eq!(selected["id"], "first");

        let empty: Vec<(f64, Value)> = Vec::new();
        assert!(select_max_credit_candidate(empty.into_iter()).is_none());
    }

    #[test]
    fn default_strategy_is_sequential() {
        // 未配置（`gateway_strategy.json` 里没有该 region）时默认「顺序」：
        // 固定一个号、限流才换 —— 让同一段对话稳定落在一个账号上，复用上游前缀缓存。
        assert!(
            matches!(AccountStrategy::default(), AccountStrategy::Sequential),
            "未配置策略时的默认档必须是顺序（sequential）"
        );
    }

    #[test]
    fn strategy_serde_roundtrip() {
        assert_eq!(
            serde_json::to_value(AccountStrategy::Current).unwrap(),
            json!({"kind": "current"})
        );
        assert_eq!(
            serde_json::to_value(AccountStrategy::Pinned {
                account_id: "a1".into()
            })
            .unwrap(),
            json!({"kind": "pinned", "account_id": "a1"})
        );
        assert_eq!(
            serde_json::to_value(AccountStrategy::MaxCredits).unwrap(),
            json!({"kind": "max_credits"})
        );

        let parsed: AccountStrategy =
            serde_json::from_value(json!({"kind": "pinned", "account_id": "x"})).unwrap();
        assert!(matches!(parsed, AccountStrategy::Pinned { account_id } if account_id == "x"));
    }

    #[test]
    fn ensure_region_documents_legacy_missing_domain_behavior() {
        // CN defaults unknown/legacy records for backward compatibility;
        // Global remains fail-closed because an absent domain is not global evidence.
        let legacy = json!({"access_token": "t"});
        assert!(ensure_region(&legacy, Region::Cn).is_ok());
        let err = ensure_region(&legacy, Region::Global).unwrap_err();
        assert_eq!(err.status(), 401);
        assert_eq!(err.type_name(), "region_mismatch");
    }

    #[test]
    fn ensure_region_accepts_matching_and_rejects_mismatch() {
        let cn = json!({"domain": "www.codebuddy.cn", "access_token": "t"});
        assert!(ensure_region(&cn, Region::Cn).is_ok());

        let global = json!({"domain": "www.workbuddy.ai", "access_token": "t"});
        assert!(ensure_region(&global, Region::Global).is_ok());

        // 国际凭据出现在国内 region → 拒绝
        let err = ensure_region(&global, Region::Cn).unwrap_err();
        assert_eq!(err.status(), 401);
        assert_eq!(err.type_name(), "region_mismatch");
        let message = err.message();
        assert!(message.contains("workbuddy.ai"), "含实际 domain: {message}");
        // core 的 RegionMismatch::message() 由「实际 region 展示名 / 期望 region 展示名 /
        // 实际 domain / 环境变量名 / 期望 region 展示名」构成，不直接含认证文件名。
        assert!(
            message.contains(region::region_display(Region::Cn)),
            "含期望 region 展示名: {message}"
        );
        assert!(
            message.contains("WORKBUDDY_AUTH_FILE"),
            "含环境变量名: {message}"
        );
    }

    // ── P4 账号池纯函数 ──

    fn pool_account(id: &str, scope: &str) -> AccountRuntime {
        AccountRuntime {
            id: id.to_string(),
            agent_id: "agent-test".to_string(),
            scope: scope.to_string(),
            credential: "tok".to_string(),
            ..AccountRuntime::default()
        }
    }

    #[test]
    fn pool_model_pattern_matches_wildcard_prefix_and_exact() {
        assert!(model_pattern_matches("*", "gpt-5-codex"));
        assert!(model_pattern_matches("", "gpt-5-codex"));
        assert!(model_pattern_matches("gpt-*", "gpt-5-codex"));
        assert!(model_pattern_matches("GPT-*", "gpt-5-codex"), "前缀匹配忽略大小写");
        assert!(!model_pattern_matches("claude-*", "gpt-5-codex"));
        assert!(model_pattern_matches("gpt-5-codex", "GPT-5-Codex"), "精确匹配忽略大小写");
        assert!(!model_pattern_matches("gpt-4", "gpt-5-codex"));
    }

    #[test]
    fn pool_filter_scopes_and_account_ids() {
        let alice = pool_account("alice", "cn");
        let bob = pool_account("bob", "global");

        let pool = ProviderAccountPool {
            scopes: vec!["cn".to_string()],
            account_ids: Vec::new(),
            ..Default::default()
        };
        let eligible = filter_pool_accounts(&[alice.clone(), bob.clone()], &pool, "m");
        assert_eq!(eligible.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec!["alice"]);

        let pool = ProviderAccountPool {
            account_ids: vec!["bob".to_string()],
            ..Default::default()
        };
        let eligible = filter_pool_accounts(&[alice, bob], &pool, "m");
        assert_eq!(eligible.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec!["bob"]);

        // 空约束不过滤。
        let empty = ProviderAccountPool::default();
        assert_eq!(filter_pool_accounts(&[pool_account("x", "cn")], &empty, "m").len(), 1);
    }

    #[test]
    fn pool_filter_account_models_restricts_only_listed_accounts() {
        let mut models = std::collections::BTreeMap::new();
        models.insert("alice".to_string(), vec!["gpt-*".to_string()]);
        let pool = ProviderAccountPool {
            account_models: models,
            ..Default::default()
        };
        let alice = pool_account("alice", "cn");
        let bob = pool_account("bob", "cn");
        assert!(pool_account_eligible(&alice, &pool, "gpt-5"));
        assert!(!pool_account_eligible(&alice, &pool, "claude-3"));
        // 账号不在 map 中 = 不限制模型。
        assert!(pool_account_eligible(&bob, &pool, "claude-3"));
    }

    #[test]
    fn pool_account_concurrency_falls_back_to_default() {
        let mut caps = std::collections::BTreeMap::new();
        caps.insert("alice".to_string(), 3.0);
        caps.insert("bob".to_string(), 0.0);
        let pool = ProviderAccountPool {
            account_caps: caps,
            ..Default::default()
        };
        assert_eq!(pool_account_concurrency(&pool, "alice", 4), 3);
        assert_eq!(pool_account_concurrency(&pool, "bob", 4), 4, "0 视为未设");
        assert_eq!(pool_account_concurrency(&pool, "missing", 4), 4);
    }

    #[test]
    fn pool_auto_switch_off_only_when_explicitly_false() {
        assert!(pool_auto_switch_off(&ProviderAccountPool {
            auto_switch: Some(false),
            ..Default::default()
        }));
        assert!(!pool_auto_switch_off(&ProviderAccountPool {
            auto_switch: Some(true),
            ..Default::default()
        }));
        assert!(!pool_auto_switch_off(&ProviderAccountPool::default()));
    }

    #[test]
    fn pool_account_proxy_passthrough_and_blank() {
        let mut proxies = std::collections::BTreeMap::new();
        proxies.insert("alice".to_string(), "socks5h://127.0.0.1:1080".to_string());
        proxies.insert("bob".to_string(), "   ".to_string());
        let pool = ProviderAccountPool {
            account_proxies: proxies,
            ..Default::default()
        };
        assert_eq!(
            pool_account_proxy(&pool, "alice").as_deref(),
            Some("socks5h://127.0.0.1:1080")
        );
        assert_eq!(pool_account_proxy(&pool, "bob"), None);
        assert_eq!(pool_account_proxy(&pool, "missing"), None);
    }

    #[test]
    fn pool_needs_refresh_requires_expiry_and_refresh_token() {
        let now = 100_000;
        let mut account = pool_account("alice", "cn");
        account.refresh_credential = "rt-1".to_string();

        // 临近过期（阈值内）⇒ 需要续期。
        account.expires_at = Some(now + 60_000);
        assert!(pool_needs_refresh(&account, now, KEEP_LOGIN_REFRESH_THRESHOLD_MS));
        // 已过期 ⇒ 需要续期。
        account.expires_at = Some(now - 1);
        assert!(pool_needs_refresh(&account, now, KEEP_LOGIN_REFRESH_THRESHOLD_MS));
        // 仍在有效期内且超出阈值 ⇒ 不续期。
        account.expires_at = Some(now + 10 * 60_000);
        assert!(!pool_needs_refresh(&account, now, KEEP_LOGIN_REFRESH_THRESHOLD_MS));
        // 无刷新凭据 ⇒ 不续期。
        account.refresh_credential = String::new();
        assert!(!pool_needs_refresh(&account, now, KEEP_LOGIN_REFRESH_THRESHOLD_MS));
        // 无过期时间 ⇒ 无法判断，不续期。
        account.refresh_credential = "rt-1".to_string();
        account.expires_at = None;
        assert!(!pool_needs_refresh(&account, now, KEEP_LOGIN_REFRESH_THRESHOLD_MS));
    }
}
