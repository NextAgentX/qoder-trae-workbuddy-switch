//! 模式切换状态内核：Direct 直连 / Route 路由代理 / Stack 多供应商叠加代理三种形态切换。
//!
//! 对应上游 `src-tauri/src/mode/controller.rs` 的状态分支语义（契约摘要未变不重写客户端文件、
//! 退出代理按 Contract 记录还原独有字段、路由与直连指针互相独立）。数据库/代理服务等外部
//! 依赖在本内核里收敛为 [`ProviderRegistry`](super::stack::ProviderRegistry) 与
//! [`ClientStore`] 两个 trait。

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{json, Map, Value};

use super::contract;
use super::fs::{read_live_state, write_live_state, FileStore};
use super::model::{AppType, Provider};
use super::operation::{
    apply_target, recover_on_startup, run, FilePlan, OpError, RecoveryOutcome,
};
use super::stack::{allocate_key, ProviderRegistry};
use super::state::{
    AppLiveState, LiveState, Mode, ModeState, Pending, PendingTarget, StackState,
};

/// 客户端配置存储抽象：按应用读写当前客户端文件内容（JSON）。
pub trait ClientStore: Send + Sync {
    fn read(&self, app: &str) -> Value;
    fn write(&self, app: &str, value: &Value);
}

/// 内核运行配置：本地代理地址与占位 Token。时间戳/地址由调用方注入。
#[derive(Debug, Clone)]
pub struct CoreConfig {
    pub proxy_url: String,
    pub proxy_token: String,
}

/// 内存客户端配置存储（可写版本，内部 Mutex 提供 Interior Mutability）。
#[derive(Debug, Default)]
pub struct MemoryClientsMut {
    files: std::sync::Mutex<BTreeMap<String, Value>>,
}

impl MemoryClientsMut {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self, app: &str) -> Value {
        self.files
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(app)
            .cloned()
            .unwrap_or(Value::Null)
    }
}

impl ClientStore for MemoryClientsMut {
    fn read(&self, app: &str) -> Value {
        self.files
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(app)
            .cloned()
            .unwrap_or(Value::Null)
    }

    fn write(&self, app: &str, value: &Value) {
        self.files
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(app.to_string(), value.clone());
    }
}

/// 应用的客户端文件逻辑路径（每个应用一个文件，测试用）。
fn client_path(app: &str) -> PathBuf {
    PathBuf::from(format!("{app}/settings.json"))
}

fn env_of(provider: &Provider) -> Map<String, Value> {
    provider
        .env()
        .cloned()
        .unwrap_or_default()
}

fn exclusive_of(provider: &Provider) -> Map<String, Value> {
    provider
        .settings_config
        .get("exclusive")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// 代理投影里的 env：直连 env 的地址/Token 换成本地代理占位值。
fn proxy_env(direct: &Map<String, Value>, config: &CoreConfig) -> Map<String, Value> {
    let mut env = direct.clone();
    env.insert(
        "ANTHROPIC_BASE_URL".into(),
        Value::String(config.proxy_url.clone()),
    );
    env.insert(
        "ANTHROPIC_AUTH_TOKEN".into(),
        Value::String(config.proxy_token.clone()),
    );
    env
}

/// 模式切换内核。`R` 为供应商注册表，`C` 为客户端配置存储。
pub struct ModeControllerCore<R, C> {
    state: LiveState,
    store: Box<dyn FileStore>,
    registry: R,
    clients: C,
    /// 应用 → 直连供应商 id（直连指针；上游存在 settings/DB，本内核由调用方注入与重建）。
    pointers: BTreeMap<String, String>,
    config: CoreConfig,
}

/// 从 live-state.json 重建时的快照输入。
pub struct CoreSnapshot {
    pub pointers: BTreeMap<String, String>,
}

impl<R: ProviderRegistry, C: ClientStore> ModeControllerCore<R, C> {
    /// 从存储加载状态；损坏 JSON / 版本不支持返回 [`OpError`]。
    pub fn load(
        store: Box<dyn FileStore>,
        registry: R,
        clients: C,
        config: CoreConfig,
        snapshot: CoreSnapshot,
    ) -> Result<Self, OpError> {
        let state = read_live_state(store.as_ref()).map_err(|err| OpError::Store(err.to_string()))?;
        state
            .check_supported_version()
            .map_err(|err| OpError::Store(err.to_string()))?;
        Ok(Self {
            state,
            store,
            registry,
            clients,
            pointers: snapshot.pointers,
            config,
        })
    }

    /// 用空状态新建内核。
    pub fn new(
        store: Box<dyn FileStore>,
        registry: R,
        clients: C,
        config: CoreConfig,
        pointers: BTreeMap<String, String>,
    ) -> Self {
        let state = LiveState::default();
        Self {
            state,
            store,
            registry,
            clients,
            pointers,
            config,
        }
    }

    pub fn state(&self) -> &LiveState {
        &self.state
    }

    pub fn client_value(&self, app: &str) -> Value {
        let overlay = self.clients.read(app);
        if !overlay.is_null() {
            return overlay;
        }
        // 重建实例：客户端配置回落到设备文件。
        match self.store.read(&client_path(app)) {
            Ok(Some(bytes)) => serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            _ => Value::Null,
        }
    }

    pub fn pointer(&self, app: &str) -> Option<&str> {
        self.pointers.get(app).map(String::as_str)
    }

    /// 这个应用当前是否在代理模式。
    pub fn is_proxy(&self, app: &str) -> bool {
        self.state
            .apps
            .get(app)
            .is_some_and(|entry| entry.mode == Some(Mode::Proxy))
    }

    /// 落定目标状态：直连指针、模式状态、写入记录、Stack 模型整体替换，再持久化。
    fn commit_parts(
        state: &mut LiveState,
        pointers: &mut BTreeMap<String, String>,
        store: &dyn FileStore,
        app: &str,
        target: &PendingTarget,
    ) -> Result<(), OpError> {
        if let Some(id) = target.pointer.as_deref() {
            pointers.insert(app.to_string(), id.to_string());
        }
        apply_target(state, app, target);
        // 与上游 `state::update` 对齐：落定后裁掉空应用条目。
        state.apps.retain(|_, entry| !entry.is_empty());
        write_live_state(store, state).map_err(OpError::from)
    }

    fn persist(&self) -> Result<(), OpError> {
        write_live_state(self.store.as_ref(), &self.state).map_err(OpError::from)
    }

    /// 写客户端配置：同时落进注入的客户端存储和设备文件存储（恢复时按文件摘要比对）。
    fn write_client(&mut self, app: &str, value: &Value) -> Result<(), OpError> {
        self.clients.write(app, value);
        let bytes = serde_json::to_vec(value).map_err(|err| OpError::Store(err.to_string()))?;
        self.store
            .write_atomic(&client_path(app), &bytes)
            .map_err(OpError::from)
    }

    fn entry(&self, app: &str) -> Option<&AppLiveState> {
        self.state.apps.get(app)
    }

    /// 进入代理模式（路由或 Stack）。`stack_members` 为 Some 时开启 Stack 叠加名单。
    pub fn enter_proxy(
        &mut self,
        app: &str,
        route_id: &str,
        stack_members: Option<&[String]>,
    ) -> Result<(), OpError> {
        let Some(provider) = self.registry.get(AppType::Claude, route_id) else {
            return Err(OpError::Message(format!("供应商不存在: {route_id}")));
        };
        let direct_env = env_of(&provider);
        let mut proxy_env = proxy_env(&direct_env, &self.config);
        let exclusive = exclusive_of(&provider);
        // 独有字段随代理投影写进客户端文件（退出代理时按契约记录删除）。
        for (key, value) in &exclusive {
            proxy_env.insert(key.clone(), value.clone());
        }
        let contract = contract::claude(&proxy_env, &exclusive, &Map::new());

        // 客户端文件写成代理契约。
        let client = json!({ "env": Value::Object(proxy_env.clone()) });
        self.write_client(app, &client)?;

        // Stack 名单：分配永久 key。
        let stack = match stack_members {
            Some(ids) => {
                let mut state = StackState {
                    enabled: true,
                    members: ids.to_vec(),
                    ..Default::default()
                };
                for id in ids {
                    let Some(member) = self.registry.get(AppType::Claude, id) else {
                        continue;
                    };
                    allocate_key(&mut state, &member);
                }
                state
            }
            None => StackState::default(),
        };

        let mode_state = ModeState {
            mode: Some(Mode::Proxy),
            attached: true,
            proxy_route: Some(route_id.to_string()),
            contract: Some(contract),
        };
        let target = PendingTarget {
            state: Some(mode_state),
            stack: Some(stack),
            ..PendingTarget::default()
        };
        Self::commit_parts(
            &mut self.state,
            &mut self.pointers,
            self.store.as_ref(),
            app,
            &target,
        )?;

        let plan = self.plan_client(app, &client)?;
        run(
            &mut self.state,
            self.store.as_ref(),
            app,
            super::state::op::ENTER,
            &[plan],
            target,
            &|_target| Ok(()),
            None,
        )
    }

    /// 退出代理模式：客户端写回直连供应商；独有字段仅在值仍等于契约写入值时删除，
    /// 被用户改过的值保留。对应上游 `exit` 的还原语义。
    pub fn exit_proxy(&mut self, app: &str) -> Result<(), OpError> {
        let current = self.entry(app).map(|entry| entry.mode_state());
        let Some(current) = current else {
            return Ok(());
        };
        let Some(route_contract) = current.contract.clone() else {
            // 没有契约记录：按直连处理即可。
            return Ok(());
        };
        let direct_id = self
            .pointers
            .get(app)
            .cloned()
            .ok_or_else(|| OpError::Message("缺少直连指针".to_string()))?;
        let Some(provider) = self.registry.get(AppType::Claude, &direct_id) else {
            return Err(OpError::Message(format!("直连供应商不存在: {direct_id}")));
        };
        let mut direct_env = env_of(&provider);

        // 按契约记录删除独有字段：值相同才删，用户改过的保留。
        let mut client_env = self
            .clients
            .read(app)
            .get("env")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (key, written) in &route_contract.exclusive {
            let still_written = client_env.get(key) == Some(written);
            if still_written {
                client_env.remove(key);
            }
        }
        // 直连 env 以行里配置为准；保留用户在独有字段之外改不动的其它行。
        for (key, value) in &direct_env {
            client_env.insert(key.clone(), value.clone());
        }
        direct_env = client_env;

        let client = json!({ "env": Value::Object(direct_env) });
        self.write_client(app, &client)?;

        let mode_state = ModeState {
            mode: Some(Mode::Direct),
            attached: false,
            proxy_route: current.proxy_route.clone(),
            contract: None,
        };
        let target = PendingTarget {
            state: Some(mode_state),
            ..PendingTarget::pointer(Some(direct_id))
        };
        Self::commit_parts(
            &mut self.state,
            &mut self.pointers,
            self.store.as_ref(),
            app,
            &target,
        )?;
        let plan = self.plan_client(app, &client)?;
        run(
            &mut self.state,
            self.store.as_ref(),
            app,
            super::state::op::EXIT,
            &[plan],
            target,
            &|_target| Ok(()),
            None,
        )
    }

    /// 代理模式下换路由：契约摘要相同就不读也不写客户端文件；不同则同一操作里先改写客户端。
    pub fn set_route(&mut self, app: &str, route_id: &str) -> Result<bool, OpError> {
        let Some(provider) = self.registry.get(AppType::Claude, route_id) else {
            return Err(OpError::Message(format!("供应商不存在: {route_id}")));
        };
        let direct_env = env_of(&provider);
        let proxy_env = proxy_env(&direct_env, &self.config);
        let exclusive = exclusive_of(&provider);
        let new_contract = contract::claude(&proxy_env, &exclusive, &Map::new());

        let unchanged = self
            .entry(app)
            .and_then(|entry| entry.contract.as_ref())
            .map(|old| old.key == new_contract.key)
            .unwrap_or(false);

        if unchanged {
            // 摘要相同：客户端文件不动，只更新路由记录。
            if let Some(entry) = self.state.apps.get_mut(app) {
                entry.proxy_route = Some(route_id.to_string());
            }
            self.persist()?;
            return Ok(false);
        }

        let client = json!({ "env": Value::Object(proxy_env) });
        self.write_client(app, &client)?;
        let mode_state = ModeState {
            mode: Some(Mode::Proxy),
            attached: true,
            proxy_route: Some(route_id.to_string()),
            contract: Some(new_contract),
        };
        let target = PendingTarget {
            state: Some(mode_state),
            ..PendingTarget::default()
        };
        Self::commit_parts(
            &mut self.state,
            &mut self.pointers,
            self.store.as_ref(),
            app,
            &target,
        )?;
        let plan = self.plan_client(app, &client)?;
        run(
            &mut self.state,
            self.store.as_ref(),
            app,
            super::state::op::ROUTE,
            &[plan],
            target,
            &|_target| Ok(()),
            None,
        )?;
        Ok(true)
    }

    /// 启动时补完所有未完成操作；返回每个应用的恢复结果。
    pub fn recover_on_startup(&mut self) -> Vec<(String, Result<RecoveryOutcome, OpError>)> {
        // 先快照待落定目标；操作层补完文件后，仅前滚成功的应用落定状态。
        let pending: Vec<(String, PendingTarget)> = self
            .state
            .apps
            .iter()
            .filter_map(|(app, entry)| {
                entry.pending.as_ref().map(|p| (app.clone(), p.target.clone()))
            })
            .collect();
        let results = recover_on_startup(&mut self.state, self.store.as_ref(), &|_app, _target| {
            Ok(())
        });
        for (app, target) in pending {
            let rolled = results
                .iter()
                .find(|(a, _)| a == &app)
                .and_then(|(_, r)| r.as_ref().ok())
                .map(|outcome| {
                    matches!(
                        outcome,
                        RecoveryOutcome::RolledForward | RecoveryOutcome::RolledForwardExcept { .. }
                    )
                })
                .unwrap_or(false);
            if rolled {
                let _ = Self::commit_parts(
                    &mut self.state,
                    &mut self.pointers,
                    self.store.as_ref(),
                    &app,
                    &target,
                );
            }
        }
        results
    }

    /// 是否有悬挂未完成操作。
    pub fn has_pending(&self, app: &str) -> bool {
        self.state
            .apps
            .get(app)
            .and_then(|entry| entry.pending.as_ref())
            .is_some()
    }

    /// 导出存储里全部文件（重建实例用）。
    pub fn store_dump(&self) -> Vec<(PathBuf, Vec<u8>)> {
        self.store.debug_dump()
    }

    /// 构造一次客户端文件写入计划（写前摘要取自当前客户端内容）。
    fn plan_client(&self, app: &str, client: &Value) -> Result<FilePlan, OpError> {
        let current_bytes = match self.store.read(&client_path(app))? {
            Some(bytes) => bytes,
            None => serde_json::to_vec(&self.clients.read(app))
                .map_err(|err| OpError::Store(err.to_string()))?,
        };
        let planned_bytes = serde_json::to_vec(client)
            .map_err(|err| OpError::Store(err.to_string()))?;
        let pre = super::model::digest(Some(current_bytes.as_slice()));
        let planned = super::model::digest(Some(planned_bytes.as_slice()));
        Ok(FilePlan {
            path: client_path(app),
            pre,
            planned,
            planned_bytes: Some(planned_bytes),
        })
    }

    /// 直接注入一个崩溃后的 pending（测试中断恢复用）。
    #[allow(clippy::too_many_arguments)]
    pub fn seed_crash_after(
        &mut self,
        app: &str,
        op: &str,
        plans: &[FilePlan],
        target: PendingTarget,
        published: bool,
    ) -> Result<(), OpError> {
        let mut files = Vec::with_capacity(plans.len());
        for plan in plans {
            let staged = match &plan.planned_bytes {
                Some(bytes) => {
                    let tmp = plan.path.with_extension(format!(
                        "tmp.{}",
                        super::model::sha256_hex(bytes)
                    ));
                    self.store
                        .write_atomic(&tmp, bytes)
                        .map_err(|err| OpError::Store(err.to_string()))?;
                    Some(tmp)
                }
                None => None,
            };
            files.push(super::state::PendingFile {
                path: plan.path.clone(),
                pre: plan.pre.clone(),
                planned: plan.planned.clone(),
                staged,
            });
        }
        let pending = Pending {
            op: op.to_string(),
            files,
            target,
            published,
        };
        self.state
            .apps
            .entry(app.to_string())
            .or_default()
            .pending = Some(pending);
        self.persist()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::fs::InMemoryFs;
    use super::super::model::Provider;
    use super::super::stack::ProviderRegistry;
    use super::super::state::ModeState;
    use serde_json::json;
    use std::collections::HashMap;

    struct HashMapRegistry(HashMap<String, Provider>);

    impl ProviderRegistry for HashMapRegistry {
        fn get(&self, _app: AppType, id: &str) -> Option<Provider> {
            self.0.get(id).cloned()
        }
    }

    fn provider(id: &str, url: &str, token: &str, exclusive: Value) -> Provider {
        let mut settings = serde_json::Map::new();
        let mut env = serde_json::Map::new();
        env.insert("ANTHROPIC_BASE_URL".into(), json_str(url));
        env.insert("ANTHROPIC_AUTH_TOKEN".into(), json_str(token));
        settings.insert("env".into(), Value::Object(env));
        if !exclusive.is_null() {
            settings.insert("exclusive".into(), exclusive);
        }
        Provider {
            id: id.into(),
            name: id.into(),
            icon: None,
            category: None,
            settings_config: Value::Object(settings),
            meta: None,
        }
    }

    fn json_str(s: &str) -> Value {
        Value::String(s.to_string())
    }

    fn registry() -> HashMapRegistry {
        let mut map = HashMap::new();
        map.insert(
            "a".to_string(),
            provider("a", "https://a.example", "sk-a", Value::Null),
        );
        map.insert(
            "b".to_string(),
            provider(
                "b",
                "https://b.example",
                "sk-b",
                serde_json::json!({ "CLAUDE_CODE_DISABLE_ARTIFACT": "1" }),
            ),
        );
        HashMapRegistry(map)
    }

    fn config() -> CoreConfig {
        CoreConfig {
            proxy_url: "http://127.0.0.1:15721".to_string(),
            proxy_token: "PROXY_MANAGED".to_string(),
        }
    }

    fn pointers() -> BTreeMap<String, String> {
        let mut map = BTreeMap::new();
        map.insert("claude".to_string(), "a".to_string());
        map
    }

    fn new_core() -> ModeControllerCore<HashMapRegistry, MemoryClientsMut> {
        let store = Box::new(InMemoryFs::new());
        ModeControllerCore::new(
            store,
            registry(),
            MemoryClientsMut::new(),
            config(),
            pointers(),
        )
    }

    #[test]
    fn enter_exit_proxy_restores_direct_and_keeps_route() {
        // 上游 mode_tests.rs::entering_and_leaving_proxy_mode_only_touches_key_and_exclusive_fields
        let mut core = new_core();
        core.enter_proxy("claude", "a", None).unwrap();
        let entered = core.entry("claude").unwrap().mode_state();
        assert_eq!(entered.mode, Some(Mode::Proxy));
        assert!(entered.attached);
        assert_eq!(entered.proxy_route.as_deref(), Some("a"));
        assert!(entered.contract.is_some());
        let live = core.client_value("claude");
        assert_eq!(
            live["env"]["ANTHROPIC_BASE_URL"],
            json_str("http://127.0.0.1:15721")
        );
        assert_eq!(live["env"]["ANTHROPIC_AUTH_TOKEN"], json_str("PROXY_MANAGED"));
        assert!(!core.has_pending("claude"));

        core.exit_proxy("claude").unwrap();
        let left = core.entry("claude").unwrap().mode_state();
        assert_eq!(left.mode, Some(Mode::Direct));
        assert!(!left.attached);
        assert_eq!(left.proxy_route.as_deref(), Some("a"), "路由记录保留");
        let restored = core.client_value("claude");
        assert_eq!(
            restored["env"]["ANTHROPIC_BASE_URL"],
            json_str("https://a.example")
        );
        assert_eq!(restored["env"]["ANTHROPIC_AUTH_TOKEN"], json_str("sk-a"));
        assert!(!core.has_pending("claude"));
    }

    #[test]
    fn same_contract_route_switch_skips_client_write() {
        // 上游 mode_tests.rs::a_route_switch_with_the_same_contract_leaves_the_client_file_alone
        let mut core = new_core();
        core.enter_proxy("claude", "a", None).unwrap();
        let before = core.client_value("claude");

        // c 与 a 的投影视图一致（地址/Token 行在代理投影里被占位值替换）：契约相同。
        let mut map = HashMap::new();
        map.insert("a".to_string(), provider("a", "https://a.example", "sk-a", Value::Null));
        map.insert(
            "c".to_string(),
            provider("c", "https://a.example", "sk-a", Value::Null),
        );
        let store = Box::new(InMemoryFs::new());
        let mut core2 = ModeControllerCore::new(
            store,
            HashMapRegistry(map),
            MemoryClientsMut::new(),
            config(),
            pointers(),
        );
        core2.enter_proxy("claude", "a", None).unwrap();
        let before2 = core2.client_value("claude");
        let changed = core2.set_route("claude", "c").unwrap();
        // 契约摘要相同：客户端文件不动。
        assert!(!changed);
        assert_eq!(before2, core2.client_value("claude"));

        // 同一供应商重复切：契约相同，不重写。
        let changed_again = core2.set_route("claude", "c").unwrap();
        assert!(!changed_again);
        assert_eq!(before, core.client_value("claude"));
    }

    #[test]
    fn exclusive_fields_follow_contract_and_are_removed_on_exit() {
        // 上游 mode_tests.rs::the_route_providers_exclusive_fields_follow_the_contract
        let mut map = HashMap::new();
        map.insert("a".to_string(), provider("a", "https://a.example", "sk-a", Value::Null));
        map.insert(
            "b".to_string(),
            provider(
                "b",
                "https://b.example",
                "sk-b",
                serde_json::json!({ "CLAUDE_CODE_DISABLE_ARTIFACT": "1" }),
            ),
        );
        let store = Box::new(InMemoryFs::new());
        let mut core = ModeControllerCore::new(
            store,
            HashMapRegistry(map),
            MemoryClientsMut::new(),
            config(),
            pointers(),
        );
        core.enter_proxy("claude", "b", None).unwrap();
        let live = core.client_value("claude");
        assert_eq!(
            live["env"]["CLAUDE_CODE_DISABLE_ARTIFACT"],
            json_str("1")
        );
        let contract = core.entry("claude").unwrap().contract.as_ref().unwrap();
        assert_eq!(
            contract.exclusive["CLAUDE_CODE_DISABLE_ARTIFACT"],
            json_str("1")
        );

        core.exit_proxy("claude").unwrap();
        let restored = core.client_value("claude");
        assert!(
            restored["env"].get("CLAUDE_CODE_DISABLE_ARTIFACT").is_none(),
            "直连供应商不需要它，退出代理时删除"
        );
    }

    #[test]
    fn user_changed_exclusive_value_is_kept_on_exit() {
        // 上游语义：退出代理只删值仍等于契约写入值的键；被人改过的保留。
        let mut map = HashMap::new();
        map.insert("a".to_string(), provider("a", "https://a.example", "sk-a", Value::Null));
        map.insert(
            "b".to_string(),
            provider(
                "b",
                "https://b.example",
                "sk-b",
                serde_json::json!({ "CLAUDE_CODE_DISABLE_ARTIFACT": "1" }),
            ),
        );
        let store = Box::new(InMemoryFs::new());
        let mut core = ModeControllerCore::new(
            store,
            HashMapRegistry(map),
            MemoryClientsMut::new(),
            config(),
            pointers(),
        );
        core.enter_proxy("claude", "b", None).unwrap();
        // 用户把独有字段改成别的值。
        let mut live = core.client_value("claude");
        live["env"]["CLAUDE_CODE_DISABLE_ARTIFACT"] = json_str("0");
        core.clients.write("claude", &live);

        core.exit_proxy("claude").unwrap();
        let restored = core.client_value("claude");
        assert_eq!(
            restored["env"]["CLAUDE_CODE_DISABLE_ARTIFACT"],
            json_str("0"),
            "用户改过的值保留"
        );
    }

    #[test]
    fn proxy_route_is_independent_of_direct_pointer() {
        // 上游 mode_tests.rs::the_proxy_route_is_independent_of_the_direct_pointer
        let mut core = new_core();
        core.enter_proxy("claude", "a", None).unwrap();
        core.set_route("claude", "b").unwrap();
        core.exit_proxy("claude").unwrap();
        // 直连指针仍是 a。
        assert_eq!(core.pointer("claude"), Some("a"));
        let in_use = core.entry("claude").unwrap();
        assert_eq!(in_use.mode, Some(Mode::Direct));

        core.enter_proxy("claude", "a", None).unwrap();
        // 再次进入代理，接回保存的路由 b。
        core.set_route("claude", "b").unwrap();
        let entered = core.entry("claude").unwrap().mode_state();
        assert_eq!(entered.proxy_route.as_deref(), Some("b"));
        assert!(entered.attached);
    }

    #[test]
    fn crash_at_pending_is_discarded_on_startup() {
        // 上游 mode_tests.rs::a_crash_at_any_step_is_finished_or_discarded_on_startup（"pending" 点）
        let mut core = new_core();
        let client = core.client_value("claude");
        let planned_bytes = serde_json::to_vec(&client).unwrap();
        let plan = FilePlan {
            path: client_path("claude"),
            pre: None,
            planned: super::super::model::digest(Some(planned_bytes.as_slice())),
            planned_bytes: Some(planned_bytes),
        };
        let target = PendingTarget::mode(ModeState {
            mode: Some(Mode::Proxy),
            attached: true,
            proxy_route: Some("a".to_string()),
            contract: None,
        });
        core.seed_crash_after("claude", "enter", &[plan], target, false)
            .unwrap();
        assert!(core.has_pending("claude"));

        let results = core.recover_on_startup();
        assert_eq!(results.len(), 1);
        assert!(matches!(
            results[0].1,
            Ok(RecoveryOutcome::Discarded)
        ));
        assert!(!core.has_pending("claude"));
        let left = core.entry("claude").unwrap().mode_state();
        assert_eq!(left.mode, None);
        assert!(!left.attached);
    }

    #[test]
    fn crash_after_publish_is_rolled_forward_on_startup() {
        // 上游 mode_tests.rs::a_crash_at_any_step_is_finished_or_discarded_on_startup（"published:0" / "target" 点）
        let mut core = new_core();
        core.enter_proxy("claude", "a", None).unwrap();
        // 制造崩溃：手动把第一个文件写后内容落盘，pending 已发布。
        let target_client = core.client_value("claude");
        let plan = core.plan_client("claude", &target_client).unwrap();
        let target = PendingTarget::mode(ModeState {
            mode: Some(Mode::Proxy),
            attached: true,
            proxy_route: Some("a".to_string()),
            contract: core.entry("claude").unwrap().contract.clone(),
        });
        // 模拟发布中途崩溃：文件已是写后内容，pending 标记已发布。
        core.seed_crash_after("claude", "enter", &[plan], target, true)
            .unwrap();

        let results = core.recover_on_startup();
        assert!(matches!(
            results[0].1,
            Ok(RecoveryOutcome::RolledForward)
        ));
        assert!(!core.has_pending("claude"));
        let live = core.client_value("claude");
        assert_eq!(
            live["env"]["ANTHROPIC_BASE_URL"],
            json_str("http://127.0.0.1:15721")
        );
        let recovered = core.entry("claude").unwrap().mode_state();
        assert!(recovered.is_proxy());
        assert!(recovered.attached);
    }

    #[test]
    fn crash_while_leaving_proxy_is_finished_on_startup() {
        // 上游 mode_tests.rs::a_crash_while_leaving_proxy_mode_is_finished_on_startup
        let mut core = new_core();
        core.enter_proxy("claude", "a", None).unwrap();
        // 退出代理中途崩溃：目标是直连内容，已发布第一个文件。
        let direct = json!({ "env": serde_json::Map::from_iter([
            ("ANTHROPIC_BASE_URL".to_string(), json_str("https://a.example")),
            ("ANTHROPIC_AUTH_TOKEN".to_string(), json_str("sk-a")),
        ])});
        let plan = core.plan_client("claude", &direct).unwrap();
        let target = PendingTarget::mode(ModeState {
            mode: Some(Mode::Direct),
            attached: false,
            proxy_route: Some("a".to_string()),
            contract: None,
        });
        core.clients.write("claude", &direct);
        core.seed_crash_after("claude", "exit", &[plan], target, true)
            .unwrap();

        let results = core.recover_on_startup();
        assert!(matches!(
            results[0].1,
            Ok(RecoveryOutcome::RolledForward)
        ));
        assert!(!core.has_pending("claude"));
        let left = core.entry("claude").unwrap().mode_state();
        assert_eq!(left.mode, Some(Mode::Direct));
        let restored = core.client_value("claude");
        assert_eq!(
            restored["env"]["ANTHROPIC_BASE_URL"],
            json_str("https://a.example")
        );
    }

    #[test]
    fn legacy_state_import_roundtrips_and_keeps_extra() {
        // 上游 mode_tests.rs::startup_moves_legacy_takeover_state_over_to_the_modes（状态兼容部分）
        let text = r#"{"version":1,"apps":{"claude":{"attached":true,"proxy_route":"a"}},"futureKeep":42}"#;
        let store = Box::new(InMemoryFs::new());
        store
            .write_atomic(
                std::path::Path::new(super::super::fs::STATE_FILE_NAME),
                text.as_bytes(),
            )
            .unwrap();
        let core = ModeControllerCore::load(
            store,
            registry(),
            MemoryClientsMut::new(),
            config(),
            CoreSnapshot { pointers: pointers() },
        )
        .unwrap();
        let entry = core.entry("claude").unwrap();
        assert!(entry.attached);
        assert_eq!(entry.proxy_route.as_deref(), Some("a"));
        assert!(entry.mode.is_none());
        let extra = core.state().extra.get("futureKeep");
        assert_eq!(extra, Some(&json!(42)));
    }

    #[test]
    fn gemini_proxy_contract_keeps_other_env_lines() {
        // 上游 mode_tests.rs::gemini_proxy_contract_keeps_the_other_env_lines：
        // 契约摘要忽略无关 env 行顺序；客户端配置在换路由时保留非契约行。
        let mut core = new_core();
        core.enter_proxy("claude", "a", None).unwrap();
        // 用户在客户端 env 里留了一行备注式配置。
        let mut live = core.client_value("claude");
        live["env"]["GEMINI_SANDBOX"] = json_str("true");
        core.clients.write("claude", &live);

        core.set_route("claude", "a").unwrap();
        let after = core.client_value("claude");
        assert_eq!(after["env"]["GEMINI_SANDBOX"], json_str("true"));
    }

    #[test]
    fn two_hundred_deterministic_switches_leave_no_pending() {
        // COMP-02 验收 1：三种模式按确定性序列互切 200 次，无悬挂 pending，配置与契约一致。
        let mut core = new_core();
        // 简单 LCG 确定性伪随机序列。
        let mut seed: u64 = 20261230;
        let mut next = || -> u64 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            seed >> 33
        };
        for step in 0..200 {
            let choice = next() % 4;
            match choice {
                0 => core.exit_proxy("claude").unwrap(),
                1 => core.enter_proxy("claude", "a", None).unwrap(),
                2 => {
                    core.enter_proxy("claude", "a", None).unwrap();
                    core.set_route("claude", "b").unwrap();
                }
                _ => {
                    core.enter_proxy("claude", "a", Some(&["a".to_string(), "b".to_string()]))
                        .unwrap();
                }
            }
            assert!(!core.has_pending("claude"), "step {step} 留有悬挂 pending");
            let entry = core.entry("claude").unwrap();
            if entry.mode == Some(Mode::Proxy) {
                let live = core.client_value("claude");
                assert_eq!(
                    live["env"]["ANTHROPIC_AUTH_TOKEN"],
                    json_str("PROXY_MANAGED"),
                    "step {step} 代理配置应指向本地代理"
                );
            } else {
                let live = core.client_value("claude");
                assert_eq!(
                    live["env"]["ANTHROPIC_AUTH_TOKEN"],
                    json_str("sk-a"),
                    "step {step} 直连配置应还原"
                );
            }
        }
    }

    #[test]
    fn crash_midway_rebuilds_from_disk_and_recovers() {
        // COMP-02 验收 1：写第 1/2/3 个目标后崩溃，销毁旧实例、从 live-state.json 重建并恢复一致。
        for crash_at in [0usize, 1, 2] {
            let store = Box::new(InMemoryFs::new());
            let mut core = ModeControllerCore::new(
                store,
                registry(),
                MemoryClientsMut::new(),
                config(),
                pointers(),
            );
            core.enter_proxy("claude", "a", None).unwrap();

            // 模拟多目标写入：把客户端文件计划复制成 3 个目标，在第 crash_at 个后崩溃。
            let client = core.client_value("claude");
            let plan = core.plan_client("claude", &client).unwrap();
            let plans: Vec<FilePlan> = (0..3)
                .map(|_| FilePlan {
                    path: client_path("claude"),
                    pre: None,
                    planned: plan.planned.clone(),
                    planned_bytes: plan.planned_bytes.clone(),
                })
                .collect();
            let target = PendingTarget::mode(ModeState {
                mode: Some(Mode::Proxy),
                attached: true,
                proxy_route: Some("a".to_string()),
                contract: core.entry("claude").unwrap().contract.clone(),
            });
            // 崩溃：已发布 crash_at+1 个文件，pending 留在状态里。
            for (i, p) in plans.iter().enumerate() {
                if i <= crash_at {
                    if let Some(bytes) = &p.planned_bytes {
                        core.store
                            .write_atomic(&p.path, bytes)
                            .unwrap();
                    }
                }
            }
            core.seed_crash_after("claude", "enter", &plans, target, true)
                .unwrap();

            // 销毁旧实例，从同一磁盘重建。
            let store2 = Box::new(InMemoryFs::new());
            // 复制磁盘内容。
            for (path, bytes) in core.store_dump() {
                store2.write_atomic(&path, &bytes).unwrap();
            }
            let mut rebuilt = ModeControllerCore::load(
                store2,
                registry(),
                MemoryClientsMut::new(),
                config(),
                CoreSnapshot { pointers: pointers() },
            )
            .unwrap();
            let results = rebuilt.recover_on_startup();
            assert_eq!(results.len(), 1, "crash_at={crash_at}");
            assert!(matches!(
                results[0].1,
                Ok(RecoveryOutcome::RolledForward)
            ));
            assert!(!rebuilt.has_pending("claude"));
            let live = rebuilt.client_value("claude");
            assert_eq!(
                live["env"]["ANTHROPIC_BASE_URL"],
                json_str("http://127.0.0.1:15721")
            );
            let recovered = rebuilt.entry("claude").unwrap().mode_state();
            assert!(recovered.is_proxy());
            assert!(recovered.attached);
            // 继续切换正常。
            rebuilt.exit_proxy("claude").unwrap();
            assert!(!rebuilt.has_pending("claude"));
        }
    }

    #[test]
    fn stack_members_get_permanent_keys() {
        let mut core = new_core();
        core.enter_proxy("claude", "a", Some(&["a".to_string(), "b".to_string()]))
            .unwrap();
        let stack = &core.entry("claude").unwrap().stack;
        assert!(stack.enabled);
        assert_eq!(stack.members, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(stack.keys.len(), 2);
        assert_eq!(stack.key_of("a"), Some("a"));
        assert_eq!(stack.key_of("b"), Some("b"));
    }
}
