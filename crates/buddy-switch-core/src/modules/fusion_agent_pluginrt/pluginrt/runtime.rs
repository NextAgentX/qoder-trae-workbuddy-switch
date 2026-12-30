//! 插件运行时内核：生命周期状态机、服务/扩展点注册表、有序回调与 panic 隔离。
//!
//! 忠实移植上游 `internal/pluginrt/pluginrt.go`：状态机 `off / pending / active /
//! failed / disposed`；插件通过 [`Ctx`] 提供服务、贡献窗口部件、登记清理回调；
//! 卸载时按登记逆序精确撤销该插件自己的注册项，不影响其他仍活跃插件；单个 Apply
//! panic 被 `catch_unwind` 隔离，仅标记本插件 `failed` 并撤销其注册项。

use super::schema::Schema;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

/// 主机自带的核心服务，插件可以 Require 而不必由另一个插件提供（上游 `Core`）。
pub const CORE: [&str; 4] = ["settings", "providers", "gateway", "window"];

/// 主机 API 版本（上游 `API = "1.0"`）。
pub const HOST_API: &str = "1.0";

/// 插件 Apply 回调类型：拿到作用域句柄，注册部件 / 服务 / 清理回调。
pub type ApplyFn = Arc<dyn Fn(&mut Ctx<'_>) -> Result<(), String> + Send + Sync>;

/// 生命周期状态（上游 `State`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    Off,
    Pending,
    Active,
    Failed,
    Disposed,
}

impl State {
    pub fn as_str(&self) -> &'static str {
        match self {
            State::Off => "off",
            State::Pending => "pending",
            State::Active => "active",
            State::Failed => "failed",
            State::Disposed => "disposed",
        }
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 一个窗口部件（上游 `Part`）：槽位 + 槽内键。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub slot: String,
    pub key: String,
}

/// 插件清单（上游 `Manifest` 的内核相关字段）。
#[derive(Clone)]
pub struct Manifest {
    pub id: String,
    pub api: String,
    pub name: String,
    pub sub: String,
    pub requires: Vec<String>,
    pub provides: Vec<String>,
    pub essential: bool,
    pub optional: bool,
    pub parts: Vec<Part>,
    pub defaults: BTreeMap<String, Value>,
    pub schema: Option<Schema>,
    pub apply: Option<ApplyFn>,
    /// 统计用户在用的实例数（上游 `Manifest.InUse`）；错误视为未知（计为在用）。
    pub in_use: Option<Arc<dyn Fn() -> Result<i64, String> + Send + Sync>>,
}

impl Manifest {
    /// 构造一个仅声明元数据、无 Apply 回调的清单（纯部件 / 声明型插件）。
    pub fn new_declaration(id: impl Into<String>, api: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            api: api.into(),
            name: String::new(),
            sub: String::new(),
            requires: Vec::new(),
            provides: Vec::new(),
            essential: false,
            optional: false,
            parts: Vec::new(),
            defaults: BTreeMap::new(),
            schema: None,
            apply: None,
            in_use: None,
        }
    }
}

/// 插件 Apply 拿到的作用域句柄（上游 `Ctx`）。
///
/// 所有通过它登记的内容都会在插件被撤销时一并移除。
pub struct Ctx<'a> {
    pub id: String,
    pub config: Option<Value>,
    services: &'a mut BTreeMap<String, Value>,
    scope: &'a mut Scope,
}

impl<'a> Ctx<'a> {
    /// 提供一个其他插件可以 Require 的服务；插件卸载时自动撤销（上游 `Provide`）。
    pub fn provide(&mut self, name: impl Into<String>, value: Value) {
        let name = name.into();
        self.services.insert(name.clone(), value);
        self.scope.provided.push(name);
    }

    /// 取一个已提供的服务（上游 `Service`）。
    pub fn service(&self, name: &str) -> Option<&Value> {
        self.services.get(name)
    }

    /// 登记卸载时运行的清理回调（上游 `OnDispose`）。
    pub fn on_dispose(&mut self, f: impl FnOnce() + Send + 'static) {
        self.scope.disposes.push(Box::new(f));
    }

    /// 贡献一个窗口部件（上游 `Contribute`）。
    pub fn contribute(&mut self, slot: impl Into<String>, key: impl Into<String>) {
        self.scope.parts.push(Part {
            slot: slot.into(),
            key: key.into(),
        });
    }
}

#[derive(Default)]
struct Scope {
    provided: Vec<String>,
    disposes: Vec<Box<dyn FnOnce() + Send>>,
    parts: Vec<Part>,
}

// Running carries closures; Debug is derived manually below if needed.
struct Running {
    manifest: Manifest,
    state: State,
    why: String,
    wanted: bool,
    scope: Option<Scope>,
}

#[derive(Default)]
struct Inner {
    plugins: BTreeMap<String, Running>,
    order: Vec<String>,
    services: BTreeMap<String, Value>,
}

/// 运行时：应用开启的插件，并保留各自登记的内容（上游 `Runtime`）。
#[derive(Default)]
pub struct Runtime {
    inner: Mutex<Inner>,
}

impl Runtime {
    /// 新建一个运行时：核心服务就位，所有插件处于 `off`。
    pub fn new(ms: Vec<Manifest>) -> Self {
        let mut inner = Inner::default();
        for core in CORE {
            inner.services.insert(core.to_string(), Value::Object(Default::default()));
        }
        for m in ms {
            inner.plugins.insert(
                m.id.clone(),
                Running {
                    manifest: m,
                    state: State::Off,
                    why: String::new(),
                    wanted: false,
                    scope: None,
                },
            );
        }
        Self {
            inner: Mutex::new(inner),
        }
    }

    ///  brings 运行时到目标状态：需要的插件在依赖满足后应用，不再需要的及其依赖者撤销。
    pub fn reconcile(&self, on: &BTreeMap<String, bool>, config: &BTreeMap<String, Value>) {
        let mut inner = self.inner.lock().expect("runtime lock poisoned");
        for p in inner.plugins.values_mut() {
            p.wanted = on.get(&p.manifest.id).copied().unwrap_or(false);
        }

        // 先下线：不再需要、或依赖了即将下线插件所提供服务的插件，最新的先撤。
        let mut going: BTreeMap<String, bool> = BTreeMap::new();
        loop {
            let mut more = false;
            for id in inner.order.clone() {
                if going.contains_key(&id) {
                    continue;
                }
                let p = inner.plugins.get(&id).expect("plugin in order");
                if !p.wanted || needs_going(&inner, &p.manifest.requires, &going) {
                    going.insert(id, true);
                    more = true;
                }
            }
            if !more {
                break;
            }
        }
        for i in (0..inner.order.len()).rev() {
            let id = inner.order[i].clone();
            if going.contains_key(&id) {
                dispose(&mut inner, &id);
            }
        }

        // 再上线：只要还能再应用一个就继续轮询。
        let mut ids: Vec<String> = inner.plugins.keys().cloned().collect();
        ids.sort();
        loop {
            let mut applied = false;
            for id in &ids {
                let snapshot = inner
                    .plugins
                    .get(id)
                    .map(|p| (p.wanted, p.state, p.manifest.api.clone(), p.manifest.requires.clone()));
                let Some((wanted, state, api, requires)) = snapshot else {
                    continue;
                };
                if !wanted || state == State::Active || state == State::Failed {
                    continue;
                }
                if !compatible(&api) {
                    let p = inner.plugins.get_mut(id).expect("plugin");
                    p.state = State::Failed;
                    p.why = format!("written for host API {}, this is {HOST_API}", api);
                    continue;
                }
                let missing = missing_services(&inner, &requires);
                if !missing.is_empty() {
                    let p = inner.plugins.get_mut(id).expect("plugin");
                    p.state = State::Pending;
                    p.why = format!("waiting for {}", missing.join(", "));
                    continue;
                }
                let cfg = config.get(id).cloned();
                apply(&mut inner, id, cfg);
                applied |= inner
                    .plugins
                    .get(id)
                    .map(|p| p.state == State::Active)
                    .unwrap_or(false);
            }
            if !applied {
                break;
            }
        }

        for p in inner.plugins.values_mut() {
            if !p.wanted && p.state != State::Disposed {
                p.state = State::Off;
                p.why = String::new();
            }
        }
    }

    /// 下线所有活跃插件，最新的先撤（上游 `Stop`）。
    pub fn stop(&self) {
        let mut inner = self.inner.lock().expect("runtime lock poisoned");
        while !inner.order.is_empty() {
            let last = inner.order[inner.order.len() - 1].clone();
            dispose(&mut inner, &last);
        }
    }

    /// 插件当前是否已应用（上游 `Active`）。
    pub fn active(&self, id: &str) -> bool {
        let inner = self.inner.lock().expect("runtime lock poisoned");
        inner
            .plugins
            .get(id)
            .map(|p| p.state == State::Active)
            .unwrap_or(false)
    }

    /// 服务表快照（含核心服务），用于测试断言零残留。
    pub fn services_snapshot(&self) -> BTreeMap<String, Value> {
        let inner = self.inner.lock().expect("runtime lock poisoned");
        inner.services.clone()
    }

    /// 当前应用顺序（上游 `order` 的只读视图）。
    pub fn applied_order(&self) -> Vec<String> {
        let inner = self.inner.lock().expect("runtime lock poisoned");
        inner.order.clone()
    }

    /// 各插件状态（上游 `Statuses`），按 id 排序。
    pub fn statuses(&self) -> Vec<Status> {
        let inner = self.inner.lock().expect("runtime lock poisoned");
        let mut out: Vec<Status> = inner
            .plugins
            .values()
            .map(|p| Status {
                id: p.manifest.id.clone(),
                state: p.state,
                why: p.why.clone(),
                parts: p.scope.as_ref().map(|s| s.parts.clone()).unwrap_or_default(),
            })
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    /// 读取某插件的状态。
    pub fn status(&self, id: &str) -> Option<Status> {
        let inner = self.inner.lock().expect("runtime lock poisoned");
        inner.plugins.get(id).map(|p| Status {
            id: p.manifest.id.clone(),
            state: p.state,
            why: p.why.clone(),
            parts: p.scope.as_ref().map(|s| s.parts.clone()).unwrap_or_default(),
        })
    }
}

/// 单个插件的运行状态快照（上游 `Status`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub id: String,
    pub state: State,
    pub why: String,
    pub parts: Vec<Part>,
}

fn missing_services(inner: &Inner, requires: &[String]) -> Vec<String> {
    requires
        .iter()
        .filter(|s| !inner.services.contains_key(*s))
        .cloned()
        .collect()
}

fn needs_going(inner: &Inner, requires: &[String], going: &BTreeMap<String, bool>) -> bool {
    for id in going.keys() {
        let Some(q) = inner.plugins.get(id) else { continue };
        let Some(scope) = &q.scope else { continue };
        if scope.provided.iter().any(|s| requires.contains(s)) {
            return true;
        }
    }
    false
}

fn apply(inner: &mut Inner, id: &str, config: Option<Value>) {
    let apply = inner
        .plugins
        .get(id)
        .and_then(|p| p.manifest.apply.clone());
    let mut scope = Scope::default();

    let result: Result<(), String> = match apply {
        Some(apply) => {
            let outcome = {
                let mut ctx = Ctx {
                    id: id.to_string(),
                    config,
                    services: &mut inner.services,
                    scope: &mut scope,
                };
                catch_unwind(AssertUnwindSafe(|| apply(&mut ctx)))
            };
            match outcome {
                Ok(Ok(())) => Ok(()),
                Ok(Err(e)) => Err(e),
                Err(panic) => Err(format!("panic: {panic:?}")),
            }
        }
        None => Ok(()),
    };

    match result {
        Ok(()) => {
            let p = inner.plugins.get_mut(id).expect("plugin");
            p.state = State::Active;
            p.why = String::new();
            p.scope = Some(scope);
            inner.order.push(id.to_string());
        }
        Err(e) => {
            undo_scope(inner, scope);
            let p = inner.plugins.get_mut(id).expect("plugin");
            p.state = State::Failed;
            p.why = e;
            p.scope = None;
        }
    }
}

fn dispose(inner: &mut Inner, id: &str) {
    let scope = inner
        .plugins
        .get_mut(id)
        .expect("plugin")
        .scope
        .take();
    if let Some(scope) = scope {
        undo_scope(inner, scope);
    }
    let p = inner.plugins.get_mut(id).expect("plugin");
    p.scope = None;
    p.state = State::Disposed;
    p.why = String::new();
    inner.order.retain(|x| x != id);
}

fn undo_scope(inner: &mut Inner, scope: Scope) {
    // 清理回调逆序运行，单个回调 panic 不拖垮其余撤销（上游 `undo`）。
    for f in scope.disposes.into_iter().rev() {
        let _ = catch_unwind(AssertUnwindSafe(f));
    }
    for name in scope.provided {
        inner.services.remove(&name);
    }
}

/// 宿主 API 兼容判定（上游 `compatible`）。空 range 视为 `"^1"`。
pub fn compatible(want: &str) -> bool {
    let want = if want.is_empty() { "^1" } else { want };
    let Some(rest) = want.strip_prefix('^') else {
        return false;
    };
    let Some((w_maj, w_min)) = parse_version(rest) else {
        return false;
    };
    let Some((h_maj, h_min)) = parse_version(HOST_API) else {
        return false;
    };
    w_maj == h_maj && w_min <= h_min
}

fn parse_version(v: &str) -> Option<(i64, i64)> {
    let (maj, rest) = match v.split_once('.') {
        Some(x) => x,
        None => return Some((v.parse().ok()?, 0)),
    };
    let w_maj: i64 = maj.parse().ok()?;
    let w_min = match rest.split('.').next() {
        Some("") => 0,
        Some(m) => m.parse().ok()?,
        None => 0,
    };
    Some((w_maj, w_min))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn manifest(id: &str, requires: &[&str], provides: &[&str]) -> Manifest {
        Manifest {
            id: id.into(),
            api: "^1".into(),
            name: id.into(),
            sub: String::new(),
            requires: requires.iter().map(|s| s.to_string()).collect(),
            provides: provides.iter().map(|s| s.to_string()).collect(),
            essential: false,
            optional: false,
            parts: Vec::new(),
            defaults: BTreeMap::new(),
            schema: None,
            apply: None,
            in_use: None,
        }
    }

    #[test]
    fn api_compatible_rules() {
        assert!(compatible(""));
        assert!(compatible("^1"));
        assert!(compatible("^1.0"));
        assert!(!compatible("^1.1"));
        assert!(!compatible("^2"));
        assert!(!compatible("1"));
        assert!(!compatible("^x"));
    }

    #[test]
    fn new_runtime_starts_all_off() {
        let rt = Runtime::new(vec![manifest("a", &[], &[])]);
        let status = rt.status("a").expect("a");
        assert_eq!(status.state, State::Off);
    }

    #[test]
    fn active_plugin_applies() {
        let applied = Arc::new(AtomicUsize::new(0));
        let a = applied.clone();
        let mut m = manifest("a", &[], &[]);
        m.apply = Some(Arc::new(move |_ctx| {
            a.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }));
        let rt = Runtime::new(vec![m]);
        let mut on = BTreeMap::new();
        on.insert("a".into(), true);
        rt.reconcile(&on, &BTreeMap::new());
        assert!(rt.active("a"));
        assert_eq!(applied.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn pending_waits_for_missing_service() {
        let rt = Runtime::new(vec![manifest("wait", &["svc.none"], &[])]);
        let mut on = BTreeMap::new();
        on.insert("wait".into(), true);
        rt.reconcile(&on, &BTreeMap::new());
        let s = rt.status("wait").expect("wait");
        assert_eq!(s.state, State::Pending);
        assert!(s.why.contains("svc.none"));
    }

    #[test]
    fn provider_enables_dependent_after_reconcile() {
        let b_provides = Arc::new(AtomicUsize::new(0));
        let b = b_provides.clone();
        let mut mb = manifest("b", &[], &["svc.b"]);
        mb.apply = Some(Arc::new(move |ctx| {
            b.fetch_add(1, Ordering::SeqCst);
            ctx.provide("svc.b", Value::from("b"));
            Ok(())
        }));
        let ma = manifest("a", &["svc.b"], &[]);
        let rt = Runtime::new(vec![ma, mb]);
        let mut on = BTreeMap::new();
        on.insert("a".into(), true);
        on.insert("b".into(), true);
        rt.reconcile(&on, &BTreeMap::new());
        assert!(rt.active("a"));
        assert!(rt.active("b"));
        assert_eq!(rt.services_snapshot().get("svc.b"), Some(&Value::from("b")));
    }

    #[test]
    fn apply_error_marks_failed_and_undoes() {
        let undone = Arc::new(AtomicUsize::new(0));
        let u = undone.clone();
        let mut m = manifest("bad", &[], &[]);
        m.apply = Some(Arc::new(move |ctx| {
            ctx.on_dispose({
                let u = u.clone();
                move || {
                    u.fetch_add(1, Ordering::SeqCst);
                }
            });
            Err("no".to_string())
        }));
        let rt = Runtime::new(vec![m]);
        let mut on = BTreeMap::new();
        on.insert("bad".into(), true);
        rt.reconcile(&on, &BTreeMap::new());
        let s = rt.status("bad").expect("bad");
        assert_eq!(s.state, State::Failed);
        assert_eq!(s.why, "no");
        assert_eq!(undone.load(Ordering::SeqCst), 1, "failed plugin's disposes undone");
    }

    #[test]
    fn panic_is_isolated_to_one_plugin() {
        let undone = Arc::new(AtomicUsize::new(0));
        let u = undone.clone();
        let mut boom = manifest("boom", &[], &[]);
        boom.apply = Some(Arc::new(move |ctx| {
            ctx.on_dispose({
                let u = u.clone();
                move || {
                    u.fetch_add(1, Ordering::SeqCst);
                }
            });
            panic!("boom");
        }));
        let good = manifest("good", &[], &[]);
        let rt = Runtime::new(vec![boom, good]);
        let mut on = BTreeMap::new();
        on.insert("boom".into(), true);
        on.insert("good".into(), true);
        rt.reconcile(&on, &BTreeMap::new());
        assert_eq!(rt.status("boom").unwrap().state, State::Failed);
        assert!(rt.active("good"), "good plugin unaffected by boom panic");
        assert_eq!(undone.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn dispose_removes_only_own_services() {
        let mut mb = manifest("b", &[], &["svc.b"]);
        mb.apply = Some(Arc::new(|ctx| {
            ctx.provide("svc.b", Value::from("b"));
            Ok(())
        }));
        let mut mc = manifest("c", &[], &["svc.c"]);
        mc.apply = Some(Arc::new(|ctx| {
            ctx.provide("svc.c", Value::from("c"));
            Ok(())
        }));
        let rt = Runtime::new(vec![mb, mc]);
        let mut on = BTreeMap::new();
        on.insert("b".into(), true);
        on.insert("c".into(), true);
        rt.reconcile(&on, &BTreeMap::new());
        assert!(rt.services_snapshot().contains_key("svc.b"));
        assert!(rt.services_snapshot().contains_key("svc.c"));

        // 关掉 b：只撤 svc.b，svc.c 保留
        let mut off = BTreeMap::new();
        off.insert("b".into(), false);
        off.insert("c".into(), true);
        rt.reconcile(&off, &BTreeMap::new());
        assert!(!rt.services_snapshot().contains_key("svc.b"));
        assert!(rt.services_snapshot().contains_key("svc.c"));
    }

    #[test]
    fn dependent_goes_when_provider_goes() {
        let mut mb = manifest("b", &[], &["svc.b"]);
        mb.apply = Some(Arc::new(|ctx| {
            ctx.provide("svc.b", Value::from("b"));
            Ok(())
        }));
        let ma = manifest("a", &["svc.b"], &[]);
        let rt = Runtime::new(vec![ma, mb]);
        let mut on = BTreeMap::new();
        on.insert("a".into(), true);
        on.insert("b".into(), true);
        rt.reconcile(&on, &BTreeMap::new());
        assert!(rt.active("a"));
        assert!(rt.active("b"));

        let mut off = BTreeMap::new();
        off.insert("a".into(), true);
        off.insert("b".into(), false);
        rt.reconcile(&off, &BTreeMap::new());
        assert!(!rt.active("a"), "a went with its provider b");
        assert!(!rt.active("b"));
    }

    #[test]
    fn stop_disposes_everything_reverse() {
        let order = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let mk = |id: &str| {
            let o = order.clone();
            let id_owned = id.to_string();
            let mut m = manifest(id, &[], &[]);
            m.apply = Some(Arc::new(move |ctx| {
                let o2 = o.clone();
                let id2 = id_owned.clone();
                ctx.on_dispose(move || {
                    o2.lock().expect("lock").push(id2);
                });
                Ok(())
            }));
            m
        };
        let rt = Runtime::new(vec![mk("a"), mk("b"), mk("c")]);
        let mut on = BTreeMap::new();
        for id in ["a", "b", "c"] {
            on.insert(id.into(), true);
        }
        rt.reconcile(&on, &BTreeMap::new());
        rt.stop();
        let disposed = order.lock().expect("lock").clone();
        assert_eq!(disposed, vec!["c", "b", "a"], "disposed newest first");
        assert!(rt.applied_order().is_empty());
    }

    #[test]
    fn stop_leaves_only_core_services() {
        let mut m = manifest("x", &[], &["svc.x"]);
        m.apply = Some(Arc::new(|ctx| {
            ctx.provide("svc.x", Value::from(1));
            Ok(())
        }));
        let rt = Runtime::new(vec![m]);
        let mut on = BTreeMap::new();
        on.insert("x".into(), true);
        rt.reconcile(&on, &BTreeMap::new());
        rt.stop();
        let snap = rt.services_snapshot();
        assert!(!snap.contains_key("svc.x"));
        for core in CORE {
            assert!(snap.contains_key(core));
        }
    }

    #[test]
    fn unknown_plugin_status_none() {
        let rt = Runtime::new(vec![]);
        assert!(rt.status("nope").is_none());
        assert!(!rt.active("nope"));
    }

    #[test]
    fn incompatible_api_fails() {
        let mut m = manifest("old", &[], &[]);
        m.api = "^2".into();
        let rt = Runtime::new(vec![m]);
        let mut on = BTreeMap::new();
        on.insert("old".into(), true);
        rt.reconcile(&on, &BTreeMap::new());
        assert_eq!(rt.status("old").unwrap().state, State::Failed);
    }

    #[test]
    fn parts_contributed_by_plugin() {
        let mut m = manifest("ui", &[], &[]);
        m.apply = Some(Arc::new(|ctx| {
            ctx.contribute("nav.page", "ui");
            Ok(())
        }));
        let rt = Runtime::new(vec![m]);
        let mut on = BTreeMap::new();
        on.insert("ui".into(), true);
        rt.reconcile(&on, &BTreeMap::new());
        let s = rt.status("ui").expect("ui");
        assert_eq!(s.parts, vec![Part { slot: "nav.page".into(), key: "ui".into() }]);
    }

    #[test]
    fn concurrent_registration_from_multiple_threads() {
        use std::sync::Arc as SyncArc;
        const N: usize = 16;
        let mut manifests = Vec::new();
        for i in 0..N {
            let id = format!("plugin{i}");
            manifests.push(manifest(&id, &[], &[]));
        }
        let rt = SyncArc::new(Runtime::new(manifests));
        let mut full_on = BTreeMap::new();
        for i in 0..N {
            full_on.insert(format!("plugin{i}"), true);
        }
        let mut handles = Vec::new();
        for _ in 0..N {
            let rt = rt.clone();
            let on = full_on.clone();
            handles.push(std::thread::spawn(move || {
                rt.reconcile(&on, &BTreeMap::new());
            }));
        }
        for h in handles {
            h.join().expect("worker joined");
        }
        for i in 0..N {
            assert!(rt.active(&format!("plugin{i}")), "plugin{i} active under concurrency");
        }
        assert_eq!(rt.applied_order().len(), N);
    }

    #[test]
    fn core_services_are_requireable_without_provider() {
        let m = manifest("needs-core", &["window", "settings"], &[]);
        let rt = Runtime::new(vec![m]);
        let mut on = BTreeMap::new();
        on.insert("needs-core".into(), true);
        rt.reconcile(&on, &BTreeMap::new());
        assert!(rt.active("needs-core"));
    }

    #[test]
    fn ctx_service_reads_already_provided() {
        let mut m = manifest("x", &[], &[]);
        m.apply = Some(Arc::new(|ctx| {
            ctx.provide("svc.x", Value::from(7));
            let seen = ctx.service("svc.x").cloned();
            assert_eq!(seen, Some(Value::from(7)));
            Ok(())
        }));
        let rt = Runtime::new(vec![m]);
        let mut on = BTreeMap::new();
        on.insert("x".into(), true);
        rt.reconcile(&on, &BTreeMap::new());
        assert!(rt.active("x"));
    }

    #[test]
    fn contribute_multiple_parts() {
        let mut m = manifest("dash", &[], &[]);
        m.apply = Some(Arc::new(|ctx| {
            ctx.contribute("nav.page", "a");
            ctx.contribute("nav.status", "b");
            Ok(())
        }));
        let rt = Runtime::new(vec![m]);
        let mut on = BTreeMap::new();
        on.insert("dash".into(), true);
        rt.reconcile(&on, &BTreeMap::new());
        let s = rt.status("dash").expect("dash");
        assert_eq!(s.parts.len(), 2);
    }

    #[test]
    fn apply_receives_config_value() {
        let mut m = manifest("cfg", &[], &[]);
        m.apply = Some(Arc::new(|ctx| {
            let cfg = ctx.config.as_ref().expect("config passed");
            assert_eq!(cfg.get("k"), Some(&Value::from("v")));
            Ok(())
        }));
        let rt = Runtime::new(vec![m]);
        let mut on = BTreeMap::new();
        on.insert("cfg".into(), true);
        let mut cfg = BTreeMap::new();
        cfg.insert("cfg".into(), json!({"k": "v"}));
        rt.reconcile(&on, &cfg);
        assert!(rt.active("cfg"));
    }

    #[test]
    fn repeated_reconcile_is_idempotent() {
        let counter = Arc::new(AtomicUsize::new(0));
        let c = counter.clone();
        let mut m = manifest("idle", &[], &[]);
        m.apply = Some(Arc::new(move |_ctx| {
            c.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }));
        let rt = Runtime::new(vec![m]);
        let mut on = BTreeMap::new();
        on.insert("idle".into(), true);
        for _ in 0..3 {
            rt.reconcile(&on, &BTreeMap::new());
        }
        assert!(rt.active("idle"));
        assert_eq!(counter.load(Ordering::SeqCst), 1, "apply runs once despite repeated reconcile");
    }

    #[test]
    fn stop_empty_runtime_is_safe() {
        let rt = Runtime::new(vec![]);
        rt.stop();
        assert!(rt.applied_order().is_empty());
        assert_eq!(rt.services_snapshot().len(), CORE.len());
    }

    #[test]
    fn statuses_are_sorted_by_id() {
        let rt = Runtime::new(vec![
            manifest("zeta", &[], &[]),
            manifest("alpha", &[], &[]),
            manifest("mid", &[], &[]),
        ]);
        let ids: Vec<String> = rt.statuses().into_iter().map(|s| s.id).collect();
        assert_eq!(ids, vec!["alpha", "mid", "zeta"]);
    }
}
