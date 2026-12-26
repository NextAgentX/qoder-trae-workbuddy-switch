//! `accounts_overview` 统一投影：账号页三视图 / 授权中心 / 供应商订阅卡 / 网关池共用的唯一数据源。
//!
//! 一账号：所有账号都来自同一 `upstream_accounts` 账本，按 Agent 分组输出
//! `AgentAccountsView { agentId, capacity, sections: { platform, external, ledger, auth }, accounts: AccountView[] }`；
//! `AccountView` 经过脱敏（见 [`AccountRecord::view`]），**绝不含** credential / refresh / secretEnvelope。

use serde_json::{json, Value};

use super::super::upstream_accounts::{self, AccountRecord};
use super::super::upstream_providers::{self, UpstreamProviderMeta};

fn is_auth_kind(record: &AccountRecord) -> bool {
    matches!(record.credential_kind_or_default(), "oauth" | "snapshot")
}

fn project_agent(meta: &UpstreamProviderMeta, accounts: &[AccountRecord]) -> Value {
    let mut own: Vec<&AccountRecord> = accounts
        .iter()
        .filter(|record| record.agent_id == meta.id)
        .collect();
    // 默认账号置顶，其余保持台账顺序（稳定可预期）。
    own.sort_by_key(|record| if record.is_default { 0 } else { 1 });

    let total = own.len();
    let enabled = own.iter().filter(|record| record.enabled).count();
    let needs_relogin = own.iter().filter(|record| record.needs_relogin).count();
    let default_account_id = own
        .iter()
        .find(|record| record.is_default)
        .map(|record| record.id.clone());
    let auth_count = own.iter().filter(|record| is_auth_kind(record)).count();
    let ledger_count = total.saturating_sub(auth_count);

    let views: Vec<Value> = own.iter().map(|record| record.view()).collect();

    let auth_section = match &meta.auth {
        Some(auth) => json!({
            "available": true,
            "count": auth_count,
            "credentialOwner": auth.credential_owner,
            "quotaKind": auth.quota.kind,
            "gateway": auth.gateway.is_some(),
            "login": auth.login,
        }),
        None => json!({
            "available": false,
            "count": auth_count,
        }),
    };
    let platform_section = json!({
        "available": meta.api2,
        "api2Status": meta.api2_status,
        "scopes": meta.account_scopes,
    });
    let external_section = json!({
        "available": false,
        "count": 0,
    });
    let ledger_section = json!({
        "available": true,
        "count": ledger_count,
    });

    json!({
        "agentId": meta.id,
        "capacity": {
            "total": total,
            "enabled": enabled,
            "needsRelogin": needs_relogin,
            "defaultAccountId": default_account_id,
        },
        "sections": {
            "platform": platform_section,
            "external": external_section,
            "ledger": ledger_section,
            "auth": auth_section,
        },
        "accounts": views,
    })
}

/// `accounts_overview({ agentId? })` → `{ agents: AgentAccountsView[] }`。
pub fn build(payload: &Value) -> Result<Value, String> {
    let filter_agent = payload
        .get("agentId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty());

    let registry = upstream_providers::registry();
    let records = upstream_accounts::account_records();

    if let Some(agent_id) = filter_agent {
        let Some(meta) = registry.iter().find(|meta| meta.id == agent_id) else {
            return Err(format!("未知 Agent: {agent_id}"));
        };
        if meta.auth.is_none() && !records.iter().any(|record| record.agent_id == agent_id) {
            return Err(format!("该 Agent 未接入授权中心: {agent_id}"));
        }
        let view = project_agent(meta, &records);
        return Ok(json!({ "agents": [view] }));
    }

    // 有 auth 能力块的 10 家（按 order 升序）+ 其余在账本里有账号的 Agent（保持注册表顺序）。
    let mut ordered: Vec<&UpstreamProviderMeta> = registry
        .iter()
        .filter(|meta| meta.auth.is_some())
        .collect();
    ordered.sort_by_key(|meta| meta.auth.as_ref().map(|auth| auth.order).unwrap_or(u8::MAX));
    let has_accounts: Vec<&UpstreamProviderMeta> = registry
        .iter()
        .filter(|meta| {
            meta.auth.is_none() && records.iter().any(|record| record.agent_id == meta.id)
        })
        .collect();
    ordered.extend(has_accounts);

    let agents: Vec<Value> = ordered
        .into_iter()
        .map(|meta| project_agent(meta, &records))
        .collect();
    Ok(json!({ "agents": agents }))
}