//! 四网关宿主注册表（P3 / 单网关内核）。
//!
//! 背景：四个宿主（WorkBuddy 57891 / Trae 57894 / Qoder 57895 / 统一网关 57892）
//! 各自持有一个 `GatewayHost<P>`，生命周期逻辑已经由网关 crate 的泛型收敛；
//! 本模块再收敛一层 Tauri 侧托管：
//! - [`HostRuntime<P>`]：四宿主共用的泛型独立监听句柄（锁策略 / 锁外 `await`）；
//! - `apply_all`：按固定顺序应用四个宿主；单个失败只记该宿主，不阻断其他；
//! - `snapshots`：返回四宿主的运行状态（namespace / running / addr），供启动日志与管理面使用。
//!
//! 各宿主模块用类型别名保留既有名字（`GatewayRuntime` / `TraeGatewayRuntime` /
//! `QoderGatewayRuntime` / `UnifiedGatewayRuntime`），命令层 `State<'_, ...>` 零改动。
//!
//! 不合并 Router / State / Key 库（同路径 merge 会 panic；命名空间隔离是安全边界）。

use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

use buddy_switch_gateway::qoder::QoderGateway;
use buddy_switch_gateway::trae::TraeGateway;
use buddy_switch_gateway::unified::UnifiedGateway;
use buddy_switch_gateway::{GatewayHost, GatewayProduct, WbGateway};
use tauri::{AppHandle, Manager};

/// 四宿主共用的泛型「独立监听生命周期」句柄（Tauri managed state）。
///
/// ## 为什么用 `std::sync::Mutex`（而非 `tokio::sync::Mutex`）
///
/// 状态查询命令是**同步**命令，需要同步读 `is_running` / `addr`。为不跨 `await`
/// 持有 std 锁，`apply` 先把 [`GatewayHost`] 整体取出（`mem::take`），在锁外
/// `await` 之后再放回。
pub struct HostRuntime<P: GatewayProduct> {
    host: Mutex<GatewayHost<P>>,
}

impl<P: GatewayProduct> Default for HostRuntime<P> {
    fn default() -> Self {
        Self {
            host: Mutex::new(GatewayHost::new()),
        }
    }
}

impl<P: GatewayProduct> HostRuntime<P> {
    /// 新建（未启动）。
    pub fn new() -> Self {
        Self::default()
    }

    /// 按当前配置启动 / 重启独立监听。返回实际监听地址；未启用时返回 `None`。
    pub async fn apply(&self) -> Result<Option<String>, String> {
        let mut host = self.take_host();
        let result = host.start().await;
        self.put_host(host);
        result
    }

    /// 是否运行中。
    pub fn is_running(&self) -> bool {
        self.host.lock().unwrap().is_running()
    }

    /// 运行中的监听地址。
    pub fn addr(&self) -> Option<String> {
        self.host.lock().unwrap().addr()
    }

    /// 取出宿主（在**锁外** `await` 用；[`GatewayHost`] 实现了 `Default`）。
    fn take_host(&self) -> GatewayHost<P> {
        std::mem::take(&mut *self.host.lock().unwrap())
    }

    /// 放回宿主（与 [`HostRuntime::take_host`] 配对）。
    fn put_host(&self, host: GatewayHost<P>) {
        *self.host.lock().unwrap() = host;
    }
}

/// 注册表内部的对象安全视图：用同一循环采集四宿主，不暴露给命令层。
trait HostOps: Sync {
    fn apply_boxed(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<String>, String>> + Send + '_>>;
    fn running(&self) -> bool;
    fn addr_text(&self) -> Option<String>;
}

impl<P: GatewayProduct> HostOps for HostRuntime<P> {
    fn apply_boxed(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Option<String>, String>> + Send + '_>> {
        Box::pin(self.apply())
    }

    fn running(&self) -> bool {
        self.is_running()
    }

    fn addr_text(&self) -> Option<String> {
        self.addr()
    }
}

/// 单个宿主的运行快照。
#[derive(Debug, Clone, serde::Serialize)]
pub struct HostSnapshot {
    pub namespace: &'static str,
    pub running: bool,
    pub addr: Option<String>,
}

/// 单个宿主的 apply 结果（`log_tag` 复用既有启动日志分类）。
pub struct HostApplyResult {
    pub log_tag: &'static str,
    pub result: Result<Option<String>, String>,
}

/// 应用四个宿主的监听配置。
///
/// 顺序固定为 wb → trae → qoder → unified；每个宿主独立返回 Result，
/// 因此某个端口被占 / 配置损坏不会阻断其余宿主。
pub async fn apply_all(app: &AppHandle) -> Vec<HostApplyResult> {
    let wb = app.state::<HostRuntime<WbGateway>>();
    let trae = app.state::<HostRuntime<TraeGateway>>();
    let qoder = app.state::<HostRuntime<QoderGateway>>();
    let unified = app.state::<HostRuntime<UnifiedGateway>>();
    let hosts: [(&'static str, &'static str, &dyn HostOps); 4] = [
        ("gateway", "wb", &*wb),
        ("trae-gateway", "trae", &*trae),
        ("qoder-gateway", "qoder", &*qoder),
        ("unified-gateway", "unified", &*unified),
    ];
    let mut results = Vec::with_capacity(4);
    for (log_tag, _namespace, ops) in hosts {
        results.push(HostApplyResult {
            log_tag,
            result: ops.apply_boxed().await,
        });
    }
    results
}

/// 四宿主的当前运行快照（顺序与 `apply_all` 一致）。
pub fn snapshots(app: &AppHandle) -> Vec<HostSnapshot> {
    let wb = app.state::<HostRuntime<WbGateway>>();
    let trae = app.state::<HostRuntime<TraeGateway>>();
    let qoder = app.state::<HostRuntime<QoderGateway>>();
    let unified = app.state::<HostRuntime<UnifiedGateway>>();
    let hosts: [(&'static str, &dyn HostOps); 4] = [
        ("wb", &*wb),
        ("trae", &*trae),
        ("qoder", &*qoder),
        ("unified", &*unified),
    ];
    hosts
        .into_iter()
        .map(|(namespace, ops)| HostSnapshot {
            namespace,
            running: ops.running(),
            addr: ops.addr_text(),
        })
        .collect()
}
