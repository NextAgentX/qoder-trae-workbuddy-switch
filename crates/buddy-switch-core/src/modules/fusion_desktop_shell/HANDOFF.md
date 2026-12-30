# H2 · COMP-30 交接手册（桌面壳事故防御契约 + 品牌图标生成器）

> 轨道：Wave 4 / H2。模块目录：`crates/buddy-switch-core/src/modules/fusion_desktop_shell/`
> 父级 `core/src/modules/mod.rs` 已由主 Agent 预注册 `pub mod fusion_desktop_shell;`，本模块只在自己 `mod.rs` 内声明子模块，未改父级。
> 上游只读基准：Magpie 固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`；cc-switch 固定 SHA `c4c6674d53fcbe511d9880bd089f2ee062ab169a`。
> 模型事实库：`<AW>/analysis/fp-model-v2.json`（COMP-30，fp=25，days=9.0，cc_ids=[CC-SYS-19, CC-SYS-23]，mg_ids=[MG-23-04, MG-21-03]）。

## 1. 文件清单与行数

| 文件 | 行数 | 职责 |
|:--|--:|:--|
| `mod.rs` | 29 | 模块 doc、7 个子模块声明、两个入口 `pub use` 再导出 |
| `native.rs` | 128 | Windows 裸 FFI 封装（kernel32/user32/gdi32 分 link 块）+ 非 Windows 空实现 |
| `display_shell.rs` | 554 | 单槽位显示回调注册表、实时工作区最大化帧、进程资源/GDI 泄漏基线监视器 |
| `hook_lifecycle.rs` | 336 | 退出序列钩子注销状态机（失败不阻断、二次幂等、Arc 上下文释放核对） |
| `power_mode.rs` | 312 | Power Throttling 状态机、16 组合规则、受控 FFI 封装 |
| `clipboard_linux.rs` | 414 | Linux PRIMARY→CLIPBOARD 顺序契约、回读 501 语义、三级回退计划与推进状态机 |
| `brand_icons.rs` | 790 | 原创几何交换带徽记、CRC32、纯 Rust PNG/ICO 编码器、SHA-256、manifest 生成 |
| `audit.rs` | 372 | 跨模块自检汇总与图标预览报告入口（两个跨层入口函数） |

合计 2 935 行（8 个 `.rs`）。独立 harness：`target/agent-coord/verify-h2/`（package `wbs_verify_h2`；`Cargo.toml`、`Cargo.lock`、`.cargo/config.toml`、`src/lib.rs`、`src/modules/mod.rs`；辅助脚本 `extract_model.py` 仅为模型事实库对账用，不参与编译）。

## 2. 公开 API 签名（从源码复制）

### 2.1 `native.rs`

```rust
pub const GR_GDIOBJECTS: u32 = 0;
pub const GR_USEROBJECTS: u32 = 1;

// #[cfg(windows)] 实现；非 Windows 平台返回 0 / None / false
pub fn brush_create(color: u32) -> isize;
pub fn brush_delete(handle: isize) -> bool;
pub fn process_handle_count() -> Option<u32>;
pub fn gdi_objects() -> Option<u32>;
pub fn user_objects() -> Option<u32>;
```

### 2.2 `display_shell.rs`

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
impl Rect {
    pub fn width(&self) -> i32;
    pub fn height(&self) -> i32;
    pub fn is_valid(&self) -> bool;
    pub fn contains(&self, other: &Rect) -> bool;
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorSnapshot {
    pub monitor: Rect,
    pub work: Rect,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallbackRegistration {
    pub generation: u64,
    pub display_change_count: u64,
    pub setting_change_count: u64,
    pub static_monitor_snapshot: MonitorSnapshot,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistrationToken {
    pub hwnd_id: String,
    pub generation: u64,
}

#[derive(Debug, Default)]
pub struct DisplayCallbackRegistry;
impl DisplayCallbackRegistry {
    pub fn new() -> Self;
    pub fn register_window(&mut self, hwnd_id: &str) -> RegistrationToken;
    pub fn unregister_window(&mut self, hwnd_id: &str);
    pub fn active_callback_slots(&self) -> usize;
    pub fn on_wm_displaychange(&mut self, hwnd_id: &str, snapshot: MonitorSnapshot) -> bool;
    pub fn on_wm_settingchange(&mut self, hwnd_id: &str, snapshot: MonitorSnapshot) -> bool;
    pub fn snapshot(&self, hwnd_id: &str) -> Option<&MonitorSnapshot>;
    pub fn refresh_count(&self) -> u64;
    pub fn simulate_display_change_burst(&mut self, count: usize) -> BurstReport;
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BurstReport {
    pub messages: usize,
    pub callbacks_processed: u64,
    pub stale_messages_skipped: u64,
    pub refresh_count: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaximizeFrame {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub width: i32,
    pub height: i32,
    pub client_left: i32,
    pub client_top: i32,
}

pub fn maximized_frame_for_work_area(monitor: Rect, work: Rect) -> MaximizeFrame;
pub fn frame_fits_work_area(frame: &MaximizeFrame, work: Rect) -> bool;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellResourceAudit {
    pub before_handles: Option<u32>,
    pub after_handles: Option<u32>,
    pub before_gdi: Option<u32>,
    pub after_gdi: Option<u32>,
    pub before_user: Option<u32>,
    pub after_user: Option<u32>,
    pub callbacks_registered: usize,
    pub refresh_count: u64,
    pub gateway_healthy: bool,
}

#[derive(Clone, Debug)]
pub struct GdiLeakMonitor;
impl GdiLeakMonitor {
    pub fn capture_baseline(gdi_tolerance: i64, handle_tolerance: i64) -> Self;
    pub fn assert_within_baseline(&self) -> LeakDecision;
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeakDecision {
    pub handles_delta: Option<i64>,
    pub gdi_delta: Option<i64>,
    pub user_delta: Option<i64>,
    pub within_baseline: bool,
    pub reasons: Vec<String>,
}
```

### 2.3 `hook_lifecycle.rs`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HookKind {
    Cbt,
    KeyboardLowLevel,
    MouseLowLevel,
    CallWndProc,
}
impl HookKind {
    pub const fn native_id(self) -> u32; // 5 / 13 / 14 / 4
}

#[derive(Debug, Default)]
pub struct HookContext {
    pub label: String,
}

pub struct HookEntry {
    pub hook_id: u32,
    pub kind: HookKind,
    pub native_handle_token: u64,
    pub active: bool,
    pub installed_via: String,
    // context: Option<Arc<HookContext>> 私有
}

pub trait UnhookExecutor {
    fn unhook(&mut self, hook_id: u32, token: u64) -> Result<(), String>;
}

pub struct ClosureUnhook<F>
where F: FnMut(u32, u64) -> Result<(), String> {
    pub f: F,
}
impl<F> UnhookExecutor for ClosureUnhook<F> where F: FnMut(u32, u64) -> Result<(), String> { … }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CallbackDisposition { ForwardActive, IgnoreStale }

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShutdownReport {
    pub unhooked: Vec<(u32, u64)>,
    pub failed_tokens: Vec<u64>,
    pub shutdown_completed: bool,
    pub already_completed: bool,
    pub call_count: usize, // executor 总尝试次数（含失败）
}

pub struct HookLifecycleManager;
impl HookLifecycleManager {
    pub fn new(executor: Box<dyn UnhookExecutor>) -> Self;
    pub fn register(
        &mut self,
        hook_id: u32,
        kind: HookKind,
        native_handle_token: u64,
        installed_via: String,
        context: Option<Arc<HookContext>>,
    );
    pub fn active_count(&self) -> usize;
    pub fn shutdown_sequence(&mut self) -> ShutdownReport;
    pub fn callback_disposition(&self, token: u64) -> CallbackDisposition;
    pub fn context_strong_count(&self) -> usize;
}
```

### 2.4 `power_mode.rs`

```rust
pub const PROCESS_POWER_THROTTLING: u32 = 4;
pub const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
pub const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PowerMode { FullSpeed, PowerThrottled }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerModeInput {
    pub on_ac_power: bool,
    pub energy_saver_mode: bool,
    pub window_foreground: bool,
    pub window_visible: bool,
    pub window_minimized: bool,
}
impl PowerModeInput {
    pub fn is_background(&self) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerAction {
    pub apply_throttling: bool,
    pub win32_flag: u32,
    pub previous_mode: PowerMode,
    pub current_mode: PowerMode,
    pub changed: bool,
    pub child_priority_change: Option<String>, // 恒为 None
    pub immediate_restore: bool,
}

pub fn should_throttle(input: &PowerModeInput) -> bool;

#[derive(Clone, Debug)]
pub struct PowerModeController;
impl PowerModeController {
    pub fn new() -> Self;
    pub fn current_mode(&self) -> PowerMode;
    pub fn last_action(&self) -> Option<PowerAction>;
    pub fn transition(&mut self, input: &PowerModeInput) -> PowerAction;
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ProcessPowerThrottlingState {
    pub version: u32,
    pub control_mask: u32,
    pub state_mask: u32,
}

pub fn apply_power_throttling_to_process(
    process_handle: *mut c_void,
    enable: bool,
) -> Result<(), String>;
```

### 2.5 `clipboard_linux.rs`

```rust
pub const HTTP_STATUS_CLIPBOARD_UNVERIFIED: u16 = 501;
pub const HTTP_STATUS_OK: u16 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipboardTarget { Primary, Clipboard }

pub trait ClipboardBackend {
    fn write_primary(&mut self, text: &str) -> Result<(), String>;
    fn write_clipboard(&mut self, text: &str) -> Result<(), String>;
    fn read_clipboard(&mut self) -> Result<String, String>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardOutcome {
    pub status: u16,
    pub verified: bool,
    pub error_code: Option<String>,
    pub order_trace: Vec<String>,
}

pub fn copy_with_linux_contract<B: ClipboardBackend>(
    backend: &mut B,
    text: &str,
) -> ClipboardOutcome;

pub const FALLBACK_CLIPBOARD_API: &str = "clipboard_api";
pub const FALLBACK_SYSTEM_COMMAND: &str = "system_command";
pub const FALLBACK_MANUAL_COPY_DIALOG: &str = "manual_copy_dialog";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardFallbackPlan {
    pub needed: bool,
    pub steps: Vec<String>,
}

pub fn plan_clipboard_fallback(
    readback_status: u16,
    has_clipboard_api: bool,
    has_system_clipboard_cmd: bool,
) -> ClipboardFallbackPlan;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FallbackAdvance {
    SucceededAt { step: String },
    Next { next_index: usize },
    ManualFallback { step: String },
}

pub fn advance_clipboard_fallback(
    plan: &ClipboardFallbackPlan,
    current_index: usize,
    step_succeeded: bool,
) -> FallbackAdvance;

#[derive(Clone, Debug, Default)]
pub struct MockClipboardBackend;
impl MockClipboardBackend {
    pub fn new() -> Self;
    pub fn fail_at(&mut self, stage: &str);
    pub fn set_readback(&mut self, value: Result<String, String>);
    pub fn tamper_readback(&mut self);
    pub fn write_order(&self) -> &[String];
}
```

### 2.6 `brand_icons.rs`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba { pub r: u8, pub g: u8, pub b: u8, pub a: u8 }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum IconState { Normal, Switching, Warning, Error }
impl IconState {
    pub const ALL: [IconState; 4];
    pub fn glyph_color(self) -> Rgba;
    pub fn as_str(self) -> &'static str;
}
pub fn icon_state_from_str(s: &str) -> Option<IconState>;

pub const PNG_SIZES: [u32; 11] = [16, 20, 24, 32, 40, 48, 64, 128, 256, 512, 1024];
pub const ICO_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

pub fn crc32(data: &[u8]) -> u32;
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String>;

#[derive(Clone, Debug)]
pub struct PngImage { pub width: u32, pub height: u32, pub rgba: Vec<u8> }
pub fn parse_png(bytes: &[u8]) -> Result<PngImage, String>;

#[derive(Clone, Debug)]
pub struct IcoEntry {
    pub width_byte: u8,
    pub height_byte: u8,
    pub bytes_in_res: u32,
    pub image_offset: u32,
    pub png: Vec<u8>,
}
pub fn encode_ico(sizes: &[u32], state: IconState) -> Result<Vec<u8>, String>;
pub fn parse_ico(bytes: &[u8]) -> Result<(u16, Vec<IcoEntry>), String>;

pub fn sha256_hex(data: &[u8]) -> String;
pub fn generate_icon_png(size: u32, state: IconState) -> Result<Vec<u8>, String>;
pub fn generate_icon_ico(sizes: &[u32], state: IconState) -> Result<Vec<u8>, String>;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct IconManifestEntry {
    pub file: String,
    pub state: String,
    pub size: u32,
    pub sha256: String,
    pub byte_len: usize,
}
pub fn generate_brand_icon_set(out_dir: &Path) -> Result<Vec<PathBuf>, String>;
```

视觉规格（本仓原创，不复制上游鸟形素材）：底板 `#0F172A`；Normal 徽记 `#10B981`、Switching `#38BDF8`、Warning `#F59E0B`、Error `#EF4444`；图形为双横向错位交换带 + 圆角 squircle 底板，Warning/Error 右上几何圆点角标。

## 3. 推荐给 MainAgent 跨层包装的 2 个入口函数（纯计算、无网络副作用）

```rust
pub fn run_desktop_shell_audit(simulate_ticks: Option<i64>) -> serde_json::Value
pub fn generate_brand_icons_report(state: Option<String>) -> Result<serde_json::Value, String>
```

- `run_desktop_shell_audit(Some(500))` / `None`（默认 3 000，钳制 1..=10 000）：内部跑显示回调幂等、消息压测、迟到消息忽略、四方位/负坐标最大化、电源 16 组合、钩子注销幂等、剪贴板 501 与三级回退自检，外加本机回环 TCP 探活。返回 JSON 形状：

  ```json
  {
    "ok": bool,
    "display": { "idempotentSlots": bool, "burst": BurstReport, "lateMessagesSkipped": u64 },
    "taskbarFourEdgesOk": bool,
    "taskbarNegativeMonitorOk": bool,
    "powerMatrixOk": bool,
    "hookCleanupOk": bool,
    "clipboard501FallbackOk": bool,
    "gatewayHealthy": bool,
    "failures": [String]
  }
  ```

  建议接线：Tauri command `fusion_desktop_shell_audit(ticks: Option<i64>)`；server `POST /api/fusion-desktop-shell/audit`。函数内无阻塞 IO，可直接在请求线程调用。

- `generate_brand_icons_report(Some("warning"))` / `None`（未知状态回落 `normal`）：纯内存生成，不落盘。返回 JSON 形状：

  ```json
  {
    "state": "normal|switching|warning|error",
    "pngs": [ { "size": u32, "width": u32, "height": u32, "sha256": String, "byteLen": usize, "pngBase64"?: String } ],
    "icoSha256": String,
    "icoByteLen": usize,
    "icoSizes": [16, 24, 32, 48, 64, 128, 256],
    "icoBase64": String
  }
  ```

  小尺寸（≤64）PNG 才带 `pngBase64`；ICO 始终带完整 `icoBase64` 预览。建议接线：Tauri command `fusion_brand_icons_preview(state: Option<String>)`；server `GET /api/fusion-desktop-shell/icons`。

> 落盘全套图标 + manifest 的函数为 `generate_brand_icon_set(out_dir: &Path) -> Result<Vec<PathBuf>, String>`（有文件 IO，MainAgent 若在网关调用请放进 `spawn_blocking`）。

## 4. 测试命令、通过数、exit code 与日志（均已亲自打开 `.out.log` 核对）

### 4.1 独立 `#[path]` harness（`target/agent-coord/verify-h2`）

命令：

```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs 'test --offline --lib -- --test-threads=2' `
  -WorkDir 'D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\verify-h2' `
  -LockTimeoutSec 2400 -MinFreeMemMB 1100
```

- 结果：**`test result: ok. 46 passed; 0 ignored; 0 measured; 0 filtered out; finished in 1.12s`**，wrapper 记录 `cargo exited with code 0`。
- 自有文件 0 warning、0 error。
- 日志（out）：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-18416-20261230-092133-216.out.log`
- 配套 err：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-18416-20261230-092133-216.err.log`（仅测试二进制启动行，无告警）。

### 4.2 正式 crate 过滤测试（`buddy-switch-core --lib`）

命令：

```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs 'test --offline -p buddy-switch-core --lib fusion_desktop_shell -- --test-threads=2' `
  -LockTimeoutSec 2400 -MinFreeMemMB 1100
```

- 结果：**`test result: ok. 46 passed; 0 ignored; 0 measured; 4297 filtered out; finished in 1.49s`**，exit code 0。
- 日志（out）：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-53348-20261230-091422-315.out.log`
- 配套 err：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-53348-20261230-091422-315.err.log`。
- 本模块 0 warning / 0 error；err 内仅有的 2 条警告均**非本轨道**：`usage_stats_peak.rs` 的 `has_peak_hours` dead_code（其他轨道文件），以及 openssl 静态库 `LNK4099` 未找到 `ossl_static.pdb` 的第三方链接器提示。

### 4.3 测试分布（共 46）

| 子模块 | 测试数 | 覆盖要点 |
|:--|--:|:--|
| `audit.rs` | 4 | 汇总报告 ok/failures 为空、默认 ticks=3000、图标报告状态与 SHA-256 往返、未知状态回落 normal |
| `brand_icons.rs` | 10 | CRC32 标准向量 `0xCBF43926`、四状态哈希两两不同、ICO 偏移落在 PNG 魔数上且不重叠、确定性逐字节复现、PNG 签名/IHDR→IDAT→IEND/CRC 重算/解压尺寸/filter 字节、不含上游吉祥物常量、全尺寸族解码非透明、tempdir 写盘 manifest 回读一致 |
| `clipboard_linux.rs` | 12 | PRIMARY→CLIPBOARD→readback 顺序、三路失败各自 501 与错误码、回读 Err/篡改均 501、200 仅在回读一致时、三级计划顺序与可用性裁剪、推进状态机（成功停止 / 失败前进 / 全失败落手动框） |
| `display_shell.rs` | 9 | 100 次重复注册槽位恒 1、3 000 压测 + 注销后 3 000 迟到消息全忽略、四方位/负坐标/退化矩形回退、审计结构序列化、Windows 下 3 000 次画刷配对释放回基线、故意泄漏 10 画刷被检测器抓出（对照组） |
| `hook_lifecycle.rs` | 6 | 原生钩子 ID 匹配 SDK、活跃钩子各注销一次、单项失败不阻断其余、二次退出幂等 spy 次数不变、迟到回调被忽略、Arc 上下文强引用释放无残留 |
| `power_mode.rs` | 5 | 电池后台→节流、插 AC 立即恢复、回前台立即恢复、16 组合矩阵、子进程优先级零改动（序列化 JSON 不含 `SetPriorityClass`/`childPriority`）、同态不重复迁移 |

## 5. CC / MG / COMP 对账表

### 5.1 CC 编号对账

| 编号 | 模型描述（fp-model-v2.json） | 本轨道落地情况 |
|:--|:--|:--|
| CC-SYS-19 | 窗口状态记忆：`tauri-plugin-window-state` 持久化 size/position/maximized，启动恢复 | **[ ] 不在本模块实现**。模型 evidence 标注「♻️ 本仓有等价或更强替代」：`crates/buddy-switch-core/src/modules/window_state.rs`（不引插件，几何存 `window-geometry.json`，500ms 防抖落盘，退出补落盘）。本模块不碰窗口几何持久化。 |
| CC-SYS-23 | 更新检查频率：首检延迟 60s、间隔 6h；enabled 且平台支持时后台静默下载 | **[ ] 不在本模块实现**。evidence 为「🟡 部分移植」，承接在 `crates/buddy-switch-core/src/modules/update.rs`（版本比对/拉取段）；调度频率由前端/后台触发，本模块不涉及。 |

### 5.2 MG 编号对账

| 编号 | 模型描述（fp-model-v2.json `mg_desc`） | 本轨道落地情况 |
|:--|:--|:--|
| MG-23-04 | 轻量模式与内存画像：`ramuse` 内存分布、cc-switch `lightweight.rs` 销毁 WebView/托盘面板、释放空闲连接、SQLite 收缩等 | **[ ] 非本轨道交付**。本模块不做 RSS/工作集画像、不做 WebView 销毁或托盘面板释放；属于 MG-23 托盘与轻量模式基础预算。 |
| MG-21-03 | 终端 UI（TUI/Bubble Tea 全屏终端）+ 终端辅助；主题字体跟随（`MAGPIE_OMARCHY_THEME/OMARCHY_FONT`） | **部分核对，大部分 [ ] 不在本模块**：本仓无独立全屏 TUI；**Omarchy 主题色/字体读取按 spec-h2 明确由 MainAgent 在网关侧独立实现**（避免并发耦合），本模块不写 Omarchy 读取、不读 `MAGPIE_OMARCHY_*` 环境变量。 |

### 5.3 COMP-30 卡片 acceptance 四句逐条对账

卡片 acceptance 原文：「模拟 3,000 次 WM_DISPLAYCHANGE 后进程句柄/GDI 对象无增长且网关正常；任务栏移至顶部/换边后无边框最大化不遮挡；电池供电切后台后进程 Power Throttling 生效、插 AC 立即恢复；Linux 剪贴板回读失败返回 501 且前端触发回退链。」

| # | acceptance 句 | 状态 | 本机已验证内容 | 外部/未挂载边界 |
|:--|:--|:--|:--|:--|
| 1 | 3 000 次 WM_DISPLAYCHANGE 后句柄/GDI 无增长且网关正常 | **[x] 逻辑 + 本机资源测量通过** | 注册表压测 3 000 条；`#[cfg(windows)]` 测试经 kernel32 `GetProcessHandleCount`、user32 `GetGuiResources` 读真实句柄/GDI/User 对象；3 000 次 `CreateSolidBrush`/`DeleteObject` 配对后回基线（GDI 容差 ±2、句柄容差 2）；故意泄漏 10 画刷的对照组被 `GdiLeakMonitor` 判 `within_baseline=false` 并在 reasons 命中 GDI 项；注销后 3 000 迟到消息全部忽略、槽位归零；自检含本机 127.0.0.1:0 回环 TCP 探活 | 真机托盘/真实窗口生命周期、真实 WM_DISPLAYCHANGE/WM_SETTINGCHANGE 消息装配由宿主层验证；`gatewayHealthy` 是本机回环探针，不是真实网关健康判定；非交互桌面若 `CreateSolidBrush` 返回 0，GDI 测试走 skip 分支（已在测试内判定） |
| 2 | 任务栏移顶/换边后无边框最大化不遮挡 | **[x] 纯函数通过** | 1920×1080 显示器下底部 `bottom=1040`、顶部 `top=40`、左侧 `left=68`、右侧 `right=1860`；同一实例先底部后顶部实时刷新 `top` 立刻变 40；副屏负坐标 `(-1920,0,0,1080)` 帧落在工作区内；退化/零矩形回退 monitor，不返回负宽高 | 真实 `WM_NCCALCSIZE` 消息接入与无边框窗口装配由 Tauri/窗口宿主层完成；本模块只给帧矩形计算契约 |
| 3 | 电池后台 Power Throttling 生效、插 AC 立即恢复 | **[x] 状态机通过** | 16 组合矩阵：`!on_ac_power && background` 才节流；插 AC（仍后台）立即回 FullSpeed、`immediate_restore=true`；回前台立即恢复；重复同态不产生迁移动作；所有动作 `child_priority_change.is_none()`，序列化 JSON 不含 `SetPriorityClass`/`childPriority` | `apply_power_throttling_to_process` 是受控 FFI 封装（`SetProcessInformation`，`PROCESS_POWER_THROTTLING=4`）；单测未对测试进程自身改电源节流以免影响宿主；真实进程节流由装配层在合适时机调用 |
| 4 | Linux 剪贴板回读失败返回 501 且前端触发回退链 | **[x] 契约状态机通过** | `write_primary`→`write_clipboard`→`read_clipboard` 严格顺序；primary 写失败、clipboard 写失败、回读 Err、回读篡改均 501 并带明确错误码；仅回读逐字节一致才 200；三级计划固定 `clipboard_api → system_command → manual_copy_dialog`，不可用自动级被裁剪、手动框恒留末尾；`advance_clipboard_fallback` 覆盖成功停止、失败前进、耗尽落手动框 | 真机 X11/Wayland PRIMARY/CLIPBOARD 选择器行为、GTK 后端实现、前端 TS 回退 UI 与 `navigator.clipboard` 调用属外部环境，由装配层/前端验证；本模块只提供契约、501 语义与回退计划 |

### 5.4 COMP-30 三个 tasks 对账

| Task | 状态 | 说明 |
|:--|:--|:--|
| 1. Windows 壳四大事故防御（单回调读屏、实时工作区重算、退出显式注销钩子、电池 Efficiency Mode） | **[x] 纯逻辑完成，未挂真实 Win32 消息/钩子** | 注册表、最大化帧、钩子生命周期管理器、电源状态机均交付；真实钩子安装/卸载、消息泵装配在宿主层。 |
| 2. Linux PRIMARY→CLIPBOARD 顺序、回读 501 与三级回退 + 上游等价测试 | **[x] 纯逻辑完成，未接真实系统后端** | `ClipboardBackend` trait 可注入；`MockClipboardBackend` 覆盖全部失败路径。 |
| 3. Omarchy 主题联动 + 本仓品牌托盘/多尺寸状态帧图标 | **品牌图标 [x]；Omarchy [ ]** | 原创 PNG/ICO 生成器、四状态帧、manifest 已交付并测试；Omarchy 主题色/字体读取由 MainAgent 网关侧承接，本模块不做。 |

### 5.5 上游证据对照（只读基准）

| 上游文件（Magpie SHA `1161d7fa…`） | 行号/常量 | 对应本模块 |
|:--|:--|:--|
| `internal/gui/screens_windows.go` | :17-22 回调泄漏背景（Discord 1111_13879，超约 2 000 回调拖死应用与网关）；:43 仅 `WM_DISPLAYCHANGE` / `WM_SETTINGCHANGE`+`SPI_SETWORKAREA`；:64 `allScreens()`；:89/:93 `freshWorkArea` 实时工作区；:147-148 回调只建一次 | `display_shell.rs` 单槽位注册表 + 实时工作区帧 |
| `internal/gui/noactivate_windows.go` | :34 `hcbtActivate = 5`；:48 钩子句柄原子量；:51-79 `hookNoActivate` / `unhookNoActivate`；:68 退出前不 unhook 会在 `LdrShutdownProcess` 死锁（#6705）；:86 HCBT_ACTIVATE 分支 | `hook_lifecycle.rs` 退出注销状态机 |
| `internal/proc/efficiency_windows.go` | :10 `processPowerThrottling = 4`；:11 current version = 1；:12 execution speed = 1；:33 kernel32 `SetProcessInformation`；:57 调用点 | `power_mode.rs` 常量与 FFI 封装；不调整子进程优先级 |
| `internal/gui/clipboard_gtk3.go` | :19 PRIMARY 选择器缺失（#1881，见 `clipboard_gtk3.h`）；501 与三级回退见模型 evidence `copy-fallback.test.cjs` | `clipboard_linux.rs` 顺序契约、501、回退计划 |
| `build/icon/gen.go` | :14-17 托盘/应用/ICO 出图命令；:104-159 鸟形尺寸与绘制规则 | `brand_icons.rs` 为**完全不同的原创几何交换带设计**，未复制上游绘图内容、鸟类形状或素材数据 |

## 6. 未完成边界与给 MainAgent 的接线建议

### 6.1 未完成 / 未挂载边界（诚实声明）

1. **未挂载任何 Tauri command / server `/api` / 前端 TS wrapper / demo**：本模块只交付 core 纯逻辑、可注入 trait 与受控 FFI 封装；命令路由、请求解码、响应序列化由 MainAgent 统一接线。
2. **未接真实 Win32 显示消息与钩子**：`DisplayCallbackRegistry` 不监听消息；`HookLifecycleManager` 不安装真实 `SetWindowsHookEx`，`UnhookExecutor` 由装配层包真实 `UnhookWindowsHookEx`。
3. **电源节流 FFI 未在单测中作用于测试进程自身**：`apply_power_throttling_to_process` 仅做参数校验与 `SetProcessInformation` 封装；装配层拿到真实进程句柄后调用。
4. **剪贴板未接 GTK/X11/Wayland 后端**：`ClipboardBackend` 为注入点；真实 PRIMARY/CLIPBOARD 选择器与回读由装配层实现。
5. **Omarchy 主题色/字体读取不在本模块**：按 spec-h2 由 MainAgent 网关侧独立实现；本模块不读 `MAGPIE_OMARCHY_*`。
6. **网关探活为本地回环探针**：`loopback_probe_healthy` 只 bind 127.0.0.1:0 并 connect 成功；真实网关健康状态（端口、进程、可达性）由装配层替换为真实探针。
7. **真机环境限制**：真机 Windows 任务栏托盘交互、真机 Linux 桌面粘贴板行为属外部环境；本机测试在 Windows 跑通全部 46 项，非 Windows 平台下 GDI/句柄读数返回 `None` 并由调用方标注「平台不可测量」。
8. **未新增任何 Cargo 依赖**；未改任何 `Cargo.toml`/`Cargo.lock`/`lib.rs`/`src-tauri`/server/gateway/前端/`docs`/`scripts`；未执行任何 git 写操作。

### 6.2 接线建议

1. **审计端点**：装配层构造外壳上下文后调 `run_desktop_shell_audit(None)`；把 `failures` 非空映射为非 2xx 响应，`gatewayHealthy` 建议替换为真实网关探针结果。
2. **图标预览端点**：`generate_brand_icons_report(state)` 直接返回 JSON；前端按 `pngs[].pngBase64` 与 `icoBase64` 渲染预览；需要落盘全套时再用 `generate_brand_icon_set(dir)`（放 `spawn_blocking`）。
3. **电源节流接线**：装配层在进入后台/电池供电时取 `PowerModeController` 产出的 `PowerAction`，`apply_throttling=true` 时调 `apply_power_throttling_to_process(handle, true)`，回前台或插 AC 时调 `..., false`；不要把 `child_priority_change` 接到任何优先级 API。
4. **钩子注销接线**：应用退出序列里把每个已安装钩子的 `(hook_id, native_handle_token)` 经 `UnhookExecutor` 闭包接入 `HookLifecycleManager`；退出前调 `shutdown_sequence()`，失败钩子记入日志但不阻断其余注销。
5. **剪贴板接线**：Linux 后端实现 `ClipboardBackend` 注入 `copy_with_linux_contract`；前端收到 501 后用 `plan_clipboard_fallback(status, has_api, has_cmd)` 取步骤序列，逐步用 `advance_clipboard_fallback` 推进，最终兜底为手动复制对话框。
6. **并发**：本模块公开方法不持有跨线程锁；装配层跨线程共享状态机/注册表时在外层加锁，持锁回调内不要再调用会重入的公开方法。
