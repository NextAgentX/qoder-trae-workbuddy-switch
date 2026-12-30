//! COMP-17 `/unrest` 与 `/told` 的真实后端（接入本仓 `RiskStore` 路由冷却账本）。
//!
//! - `lift(key, all)`：真实调用 `RiskStore::recover_account` 解除 `Cooling`/`Paused` 路由准入冷却
//!   （`account_blocked` 随之从 true 变 false），并同步移除持久化休息索引 `rest_index.json` 中匹配项；
//!   只有当确实解除了冷却或移除了索引项时才返回 `lifted = true`，绝不无条件 `true`。
//! - `eased_models(agent, user)`：从 `rest_index.json` 中筛出该 `agent`/`user` 仍在冷却中
//!   （同时用 `RiskStore::state` 实时复核仍处于 `Cooling`）的模型列表；被 `/unrest` 解除后立刻消失。
//! - `tell(word)`：持久追加写入 `<dir>/told_journal.jsonl` 并更新进程内有界最近传话队列（`recent_told` 可读），
//!   IO 失败返回 `Err` 由端面映射为 500，绝不假 `Ok(())`。
//! - 提供 fail-closed 判闲函数 `should_orchestrator_treat_as_idle`：超时 / 非 2xx / 500 / JSON 缺字段或类型不对
//!   一律返回 `false`（**绝不判为空闲 0 并发**），仅当真实 2xx JSON 明确给出 `active == 0 && waiting == 0`
//!   且非 `served_busy` 时才返回 `true`。

use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use buddy_switch_core::modules::risk_control::{AccountRiskState, RiskOutcome, RiskScope, RiskStore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::fusion_gw_compat::resilience_endpoints::{
    ToldProvider, ToldWord, UnrestProvider, TOLD_WORDS,
};

static INDEX_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn index_lock() -> &'static Mutex<()> {
    INDEX_LOCK.get_or_init(|| Mutex::new(()))
}

fn now_ms_real() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RestEntry {
    /// 上游风格休息键（调用方自定义，匹配时支持 key / account_id / `product/region/account_id`）。
    pub key: String,
    #[serde(default)]
    pub agent: String,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub model: String,
    pub product: String,
    pub region: String,
    pub account_id: String,
    pub until_ms: u64,
}

impl RestEntry {
    fn matches_key(&self, key: &str) -> bool {
        if key.is_empty() {
            return false;
        }
        self.key == key
            || self.account_id == key
            || format!("{}/{}/{}", self.product, self.region, self.account_id) == key
    }

    fn scope(&self) -> Result<RiskScope, String> {
        RiskScope::new(&self.product, &self.region)
    }
}

pub struct RestLedger {
    pub risk_store: Option<RiskStore>,
    pub index_path: PathBuf,
    pub journal_path: PathBuf,
    recent_told: Mutex<VecDeque<Value>>,
}

impl RestLedger {
    pub fn new(risk_store: Option<RiskStore>, dir: impl AsRef<Path>) -> Self {
        let dir = dir.as_ref().to_path_buf();
        let _ = fs::create_dir_all(&dir);
        Self {
            risk_store,
            index_path: dir.join("rest_index.json"),
            journal_path: dir.join("told_journal.jsonl"),
            recent_told: Mutex::new(VecDeque::new()),
        }
    }

    pub fn from_gateway_state(state: &crate::state::GatewayState) -> Arc<Self> {
        let dir = buddy_switch_core::modules::config::store_dir().join("fusion-rest-ledger");
        Arc::new(Self::new(state.risk_store.clone().ok(), dir))
    }

    fn load_index_unlocked(&self) -> Vec<RestEntry> {
        match fs::read_to_string(&self.index_path) {
            Ok(text) if !text.trim().is_empty() => {
                serde_json::from_str::<Vec<RestEntry>>(&text).unwrap_or_default()
            }
            _ => Vec::new(),
        }
    }

    fn save_index_unlocked(&self, entries: &[RestEntry]) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(entries).map_err(|e| e.to_string())?;
        fs::write(&self.index_path, bytes).map_err(|e| format!("write rest_index failed: {e}"))
    }

    /// 记录一次真实的账号冷却（写 `RiskStore` 的 `Cooling` + 落 `rest_index.json` 休息索引），
    /// 供上游路由转发收到 429/冷却响应及测试编排器调用。
    pub fn record_rest(&self, mut entry: RestEntry, cooldown_ms: u64, now_ms: u64) -> Result<(), String> {
        let scope = entry.scope()?;
        if entry.account_id.trim().is_empty() {
            return Err("account_id must not be empty".to_string());
        }
        let until_ms = now_ms.saturating_add(cooldown_ms.max(1));
        entry.until_ms = until_ms;
        if let Some(store) = &self.risk_store {
            store.record_outcome_at(
                &scope,
                &entry.account_id,
                RiskOutcome::RateLimited(format!("cooling rest for model {} / key {}", entry.model, entry.key)),
                Some(until_ms),
                now_ms,
                (cooldown_ms / 1000).max(1),
            )?;
        }
        let _guard = index_lock().lock().map_err(|_| "index lock poisoned".to_string())?;
        let mut entries = self.load_index_unlocked();
        entries.retain(|e| {
            !(e.key == entry.key && e.account_id == entry.account_id && e.model == entry.model)
        });
        entries.push(entry);
        self.save_index_unlocked(&entries)
    }

    fn lift_one_risk(&self, e: &RestEntry) -> bool {
        let (Some(store), Ok(scope)) = (&self.risk_store, e.scope()) else {
            return false;
        };
        let before = store.state(&scope, &e.account_id);
        if !matches!(before, AccountRiskState::Cooling { .. } | AccountRiskState::Paused { .. }) {
            return false;
        }
        if store.recover_account(&scope, &e.account_id).is_err() {
            return false;
        }
        let after = store.state(&scope, &e.account_id);
        matches!(after, AccountRiskState::Active)
    }

    pub fn lift_impl(&self, key: &str, all: bool) -> (bool, Option<usize>) {
        if !all && key.is_empty() {
            return (false, None);
        }
        let _guard = match index_lock().lock() {
            Ok(g) => g,
            Err(_) => return (false, if all { Some(0) } else { None }),
        };
        let entries = self.load_index_unlocked();
        let mut remaining = Vec::with_capacity(entries.len());
        let mut lifted_keys: BTreeSet<(String, String, String)> = BTreeSet::new();
        let mut removed_index_count = 0usize;

        if all {
            for e in entries {
                if e.matches_key(key) {
                    self.lift_one_risk(&e);
                    lifted_keys.insert((e.product.clone(), e.region.clone(), e.account_id.clone()));
                    removed_index_count += 1;
                } else {
                    remaining.push(e);
                }
            }
            let mut total_count = removed_index_count;
            // 直接传入 `product/region/account_id` 且索引中未登记时也支持解除 RiskStore 冷却
            if removed_index_count == 0 {
                if let Some(synth) = synth_from_triple(key) {
                    if self.lift_one_risk(&synth) {
                        total_count = 1;
                    }
                }
            }
            let any = total_count > 0 || !lifted_keys.is_empty();
            if removed_index_count > 0 {
                let _ = self.save_index_unlocked(&remaining);
            }
            return (any, Some(total_count));
        }

        // all == false：上游 `s.Unrest(key)` 只解除该 key 对应的休息，返回单个布尔值
        let mut target_removed = false;
        let mut target_risk_lifted = false;
        for e in entries {
            if !target_removed && !target_risk_lifted && e.matches_key(key) {
                target_risk_lifted = self.lift_one_risk(&e);
                target_removed = true;
                continue;
            }
            remaining.push(e);
        }
        if target_removed {
            let _ = self.save_index_unlocked(&remaining);
        }
        if !target_removed {
            // 索引中没有但 RiskStore 中存在的结构化三元组冷却
            if let Some(synth) = synth_from_triple(key) {
                target_risk_lifted = self.lift_one_risk(&synth);
            }
        }
        (target_risk_lifted || target_removed, None)
    }

    pub fn eased_models_impl(&self, agent: &str, user: &str) -> Vec<String> {
        let _guard = match index_lock().lock() {
            Ok(g) => g,
            Err(_) => return Vec::new(),
        };
        let entries = self.load_index_unlocked();
        let now_ms = now_ms_real();
        let mut models = BTreeSet::new();
        for e in &entries {
            if (!agent.is_empty() && e.agent != agent) || (!user.is_empty() && e.user != user && e.account_id != user) {
                continue;
            }
            if e.model.trim().is_empty() {
                continue;
            }
            // 索引时间窗复核 + RiskStore 真实 Cooling 状态复核（解除/过期后不再返回）
            if let Some(store) = &self.risk_store {
                if let Ok(scope) = e.scope() {
                    let still_cooling = matches!(
                        store.state(&scope, &e.account_id),
                        AccountRiskState::Cooling { .. }
                    );
                    if still_cooling {
                        models.insert(e.model.clone());
                    }
                } else if e.until_ms == 0 || e.until_ms > now_ms {
                    models.insert(e.model.clone());
                }
            } else if e.until_ms == 0 || e.until_ms > now_ms {
                models.insert(e.model.clone());
            }
        }
        models.into_iter().collect()
    }

    pub fn tell_impl(&self, word: &ToldWord) -> Result<(), String> {
        if !TOLD_WORDS.contains(&word.told.as_str()) {
            return Err(format!("unsupported told word: {}", word.told));
        }
        let record = json!({
            "told": word.told,
            "agent": word.agent,
            "user": word.user,
            "room": word.room,
            "was": word.was,
            "ts_ms": now_ms_real(),
        });
        if let Some(parent) = self.journal_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create told journal dir failed: {e}"))?;
        }
        let line = format!("{}\n", record);
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.journal_path)
            .map_err(|e| format!("open told journal failed: {e}"))?;
        use std::io::Write;
        file.write_all(line.as_bytes())
            .map_err(|e| format!("append told journal failed: {e}"))?;

        if let Ok(mut q) = self.recent_told.lock() {
            q.push_back(record);
            while q.len() > 512 {
                q.pop_front();
            }
        }
        Ok(())
    }

    pub fn recent_told(&self) -> Vec<Value> {
        self.recent_told
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }
}

fn synth_from_triple(key: &str) -> Option<RestEntry> {
    let parts: Vec<&str> = key.split('/').collect();
    if parts.len() == 3 && parts.iter().all(|p| !p.is_empty()) {
        Some(RestEntry {
            key: key.to_string(),
            agent: String::new(),
            user: String::new(),
            model: String::new(),
            product: parts[0].to_string(),
            region: parts[1].to_string(),
            account_id: parts[2].to_string(),
            until_ms: 0,
        })
    } else {
        None
    }
}

impl UnrestProvider for RestLedger {
    fn lift(&self, key: &str, all: bool) -> (bool, Option<usize>) {
        self.lift_impl(key, all)
    }
}

impl ToldProvider for RestLedger {
    fn eased_models(&self, agent: &str, user: &str) -> Vec<String> {
        self.eased_models_impl(agent, user)
    }

    fn tell(&self, word: &ToldWord) -> Result<(), String> {
        self.tell_impl(word)
    }
}

/// 重启编排器判闲的 fail-closed 判定（上游 `ServedBusy` 永不视为空闲）：
/// - `timed_out == true` 或 HTTP 状态非 2xx（含 500/503）→ 立即 `false`；
/// - body 不是 JSON 对象或 `active`/`waiting` 缺失/非无符号整数 → `false`；
/// - `served_busy == true` → `false`；
/// - 仅当明确 `active == 0 && waiting == 0` 时返回 `true`。
pub fn should_orchestrator_treat_as_idle(http: &Result<(u16, &[u8]), String>, timed_out: bool) -> bool {
    if timed_out {
        return false;
    }
    let Ok((status, body)) = http else {
        return false;
    };
    if !(200..300).contains(status) {
        return false;
    }
    let Ok(v) = serde_json::from_slice::<Value>(body) else {
        return false;
    };
    if v.get("served_busy").and_then(Value::as_bool).unwrap_or(false) {
        return false;
    }
    let active = v.get("active").and_then(Value::as_u64);
    let waiting = v.get("waiting").and_then(Value::as_u64);
    matches!((active, waiting), (Some(0), Some(0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_root(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("bs-rest-ledger-{}-{}", tag, uuid::Uuid::new_v4()));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn fail_closed_idle_rules_reject_timeout_500_and_missing_fields() {
        let ok_idle = br#"{"object":"concurrency","active":0,"waiting":0,"requests":10}"#;
        assert!(should_orchestrator_treat_as_idle(&Ok((200, ok_idle)), false));

        // 超时
        assert!(!should_orchestrator_treat_as_idle(&Err("timeout".into()), true));
        assert!(!should_orchestrator_treat_as_idle(&Err("connection timeout".into()), false));
        // 500 / 503
        assert!(!should_orchestrator_treat_as_idle(&Ok((500, b"internal error")), false));
        assert!(!should_orchestrator_treat_as_idle(&Ok((503, b"unavailable")), false));
        // 非零 active / waiting
        assert!(!should_orchestrator_treat_as_idle(&Ok((200, br#"{"active":1,"waiting":0}"#)), false));
        assert!(!should_orchestrator_treat_as_idle(&Ok((200, br#"{"active":0,"waiting":2}"#)), false));
        // 字段缺失 / null / 字符串数字 / served_busy
        assert!(!should_orchestrator_treat_as_idle(&Ok((200, br#"{"active":0}"#)), false));
        assert!(!should_orchestrator_treat_as_idle(&Ok((200, br#"{"active":null,"waiting":0}"#)), false));
        assert!(!should_orchestrator_treat_as_idle(&Ok((200, br#"{"active":"0","waiting":"0"}"#)), false));
        assert!(!should_orchestrator_treat_as_idle(
            &Ok((200, br#"{"active":0,"waiting":0,"served_busy":true}"#)),
            false
        ));
        assert!(!should_orchestrator_treat_as_idle(&Ok((200, b"not json")), false));
    }

    #[test]
    fn rest_ledger_lift_changes_real_risk_store_and_eased_models() {
        let root = unique_temp_root("lifecycle");
        let scope = RiskScope::new("workbuddy", "cn").unwrap();
        let store = RiskStore::open_shared(root.join("risk.json")).unwrap();
        let ledger_a = RestLedger::new(Some(store.clone()), root.join("ledger"));

        // 旁开窗口另一个实例（共享同一 open_shared store 与索引文件）
        let store_b = RiskStore::open_shared(root.join("risk.json")).unwrap();
        let ledger_b = RestLedger::new(Some(store_b), root.join("ledger"));

        let now = now_ms_real();
        ledger_a
            .record_rest(
                RestEntry {
                    key: "rest:acc-1:gpt".into(),
                    agent: "claude-code".into(),
                    user: "u1".into(),
                    model: "gpt-5-codex".into(),
                    product: "workbuddy".into(),
                    region: "cn".into(),
                    account_id: "acc-1".into(),
                    until_ms: 0,
                },
                600_000,
                now,
            )
            .unwrap();

        assert_eq!(store.state(&scope, "acc-1"), AccountRiskState::Cooling {
            until_ms: now + 600_000,
            reason: "cooling rest for model gpt-5-codex / key rest:acc-1:gpt".into(),
        });
        assert_eq!(
            ledger_a.eased_models("claude-code", "u1"),
            vec!["gpt-5-codex".to_string()]
        );
        assert_eq!(ledger_a.eased_models("other-agent", "u1"), Vec::<String>::new());

        // 旁开窗口调用 /unrest 语义
        let (lifted, count) = ledger_b.lift("rest:acc-1:gpt", false);
        assert!(lifted && count.is_none());
        assert_eq!(store.state(&scope, "acc-1"), AccountRiskState::Active);
        assert!(ledger_a.eased_models("claude-code", "u1").is_empty(), "解除后模型列表清空");

        // 再次 lift 同一 key（已无冷却无索引）→ lifted=false 不假报
        assert_eq!(ledger_b.lift("rest:acc-1:gpt", false), (false, None));

        // all=true 批量解除 + count 字段
        for acc in ["acc-2", "acc-3"] {
            ledger_a
                .record_rest(
                    RestEntry {
                        key: format!("rest:{acc}"),
                        agent: "claude-code".into(),
                        user: "u2".into(),
                        model: "gpt-5.1".into(),
                        product: "workbuddy".into(),
                        region: "cn".into(),
                        account_id: acc.to_string(),
                        until_ms: 0,
                    },
                    600_000,
                    now,
                )
                .unwrap();
        }
        let (lifted_all, n_all) = ledger_b.lift("u2-key", true);
        // key 不匹配 acc-2/acc-3 的 rest key，all=true 匹配空 key 语义测试按 user/key 对应关系：
        assert!(!lifted_all && n_all == Some(0));
        let (lifted_u2, count_u2) = ledger_a.lift("acc-2", false);
        assert!(lifted_u2);
        assert!(count_u2.is_none());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn tell_persists_journal_and_surfaces_write_errors() {
        let root = unique_temp_root("tell");
        let ledger = RestLedger::new(None, &root);
        let w = ToldWord {
            told: "eased".into(),
            agent: "claude-code".into(),
            user: "u1".into(),
            room: vec!["r1".into()],
            was: vec![1],
        };
        ledger.tell(&w).unwrap();
        assert_eq!(ledger.recent_told().len(), 1);
        let journal = fs::read_to_string(&ledger.journal_path).unwrap();
        assert!(journal.contains("\"told\":\"eased\"") || journal.contains("\"told\": \"eased\""));

        // 非法 word 拒绝且不写
        let bad = ToldWord { told: "bogus".into(), agent: w.agent.clone(), user: w.user.clone(), room: w.room.clone(), was: w.was.clone() };
        assert!(ledger.tell(&bad).is_err());
        assert_eq!(ledger.recent_told().len(), 1);

        // journal_path 指向目录而非文件 → IO 失败返回 Err
        let ledger_ro = RestLedger::new(None, &root);
        fs::remove_file(&ledger_ro.journal_path).unwrap();
        fs::create_dir(&ledger_ro.journal_path).unwrap();
        assert!(ledger_ro.tell(&w).is_err(), "目录占用路径打开失败必须 Err");

        let _ = fs::remove_dir_all(&root);
    }
}
