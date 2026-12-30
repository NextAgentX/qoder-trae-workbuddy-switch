# Wave 6 轨道 F `fusion_txn_recovery` 交接文档

## 1. 交付边界与文件清单

模块根目录：`crates/buddy-switch-core/src/modules/fusion_txn_recovery/`（自包含，不引用任何其它 `fusion_*` 模块）。
零新增 Cargo 依赖：仅用主仓 core 已有的 `serde` / `serde_json` / `sha2` + 标准库；**未使用** `tempfile` / `fs2` / `hex` / `regex` / `tokio` / `reqwest` / `uuid` / `rand` / `hmac` / `base64` / `urlencoding`（后三者在 harness 默认清单中存在但本模块未用，其 unused-dependency manifest warning 属允许项，不算源码 warning）。

| 文件 | 职责 |
|:--|:--|
| `mod.rs` | 模块入口、re-export、跨层自检入口 `txn_journal_selftest_report()`、真实子进程硬杀父进程测试模块 |
| `util.rs` | SHA-256、自写 hex 编码、RAII `TempDir`（Drop 清理）、原子写（tmp→sync_all→rename）、路径词法归一化 / 祖先判定、8 KiB 流式拷贝、有界退避重试包装 |
| `txn.rs` | §9.1 多文件批事务：begin / commit / 崩溃恢复状态机、CAS 前置哈希校验、before-image 备份、manifest、逆序回滚、损坏隔离 |
| `data_move.rs` | COMP-06 跨盘 data move 搬迁事务（precheck→staging_copy→verify→switch_pointer→archive_or_keep）、启动恢复、`.portable` 便携模式纯函数解析 |
| `crash.rs` | 真实子进程硬杀测试共享 harness：固定布局构造、子进程入口、父进程 `current_exe()` 拉起 |

harness 目录：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w6-f/`（`#[path]` 引用本模块 `mod.rs`，未追加 codec 依赖）。
临时工作目录：`/tmp/w6-f/`。

## 2. 公开 API 签名

### `txn` 子模块
```rust
pub enum BeforeState { Missing, PresentWithSha(String) }

pub struct TxOp {
    pub target: PathBuf,
    pub content: Vec<u8>,
    pub expected_before_sha256: Option<String>, // Some 时 CAS 校验；None 不校验前置哈希
}

pub struct TxOpRecord {
    pub target: String,
    pub backup_file: Option<String>,
    pub before_sha256: Option<String>,
    pub before_existed: bool,
    pub was_readonly: bool,
    pub new_tmp_path: String,
    pub after_sha256: String,
}

pub enum TxnErrorKind { Io, CasMismatch, BadManifest, InvalidArg, StorageFull }
pub struct TxnError { pub kind: TxnErrorKind, pub message: String }

pub struct FaultInjection {
    pub fail_before_op_index: Option<usize>,
    pub simulate_hard_crash: bool, // true => std::process::exit(137)，不跑 Drop
}

pub struct ActiveTxn { /* txn_root / txn_dir / txn_id / ops */ }
impl ActiveTxn {
    pub fn with_sleeper(self, sleeper: Rc<dyn Fn(Duration)>) -> Self;
    pub fn with_retry(self, max_retries: u32, backoff: Duration) -> Self;
}

pub fn begin_txn(txn_root: &Path, ops: Vec<TxOp>, txn_id: &str) -> Result<ActiveTxn, TxnError>
pub fn commit_txn(txn: ActiveTxn, fault: Option<FaultInjection>) -> Result<(), TxnError>
pub fn recover_txn_root(txn_root: &Path) -> Result<RecoveryReport, TxnError>

pub struct RecoveryReport {
    pub rolled_back: usize,
    pub committed_cleaned: usize,
    pub corrupt_quarantined: usize,
    pub details: Vec<String>,
}
```

### `data_move` 子模块
```rust
pub struct DataMoveConfig {
    pub source_dir: PathBuf,
    pub dest_dir: PathBuf,
    pub pointer_file: PathBuf,
    pub archive_source: bool,
    pub max_retries: u32,
    pub txn_id: String,
}

pub enum MoveFault {
    None,
    SimulatedDiskFull { max_bytes: u64 },
    CrashAtFile(usize),
}

pub struct DataMoveReport {
    pub rolled_back: usize,
    pub completed_after_crash: usize,
    pub pointer_repaired: bool,
    pub cleaned_staging: bool,
    pub source_archived: bool,
    pub archive_warning: Option<String>,
    pub details: Vec<String>,
}

pub fn run_data_move(cfg: &DataMoveConfig, fault: MoveFault) -> Result<DataMoveReport, TxnError>
pub fn recover_data_move(journal_dir: &Path, pointer_file: &Path) -> Result<DataMoveReport, TxnError>

pub struct DataRootResolution {
    pub path: PathBuf,
    pub mode: String, // "env" | "portable_marker" | "portable_data_dir" | "default"
    pub marker_found: bool,
}
pub fn resolve_data_root(exe_dir: &Path, env_data_dir: Option<&str>, marker: &str) -> DataRootResolution
pub fn data_move_precheck_preview(source: String, dest: String) -> serde_json::Value
```

### 模块根
```rust
pub fn txn_journal_selftest_report() -> serde_json::Value
// 返回 { ok, committedBytes, rollbackRestored, leftoverTempFiles }
```

## 3. 测试证据（vm 独立 `#[path]` harness）

- 测试命令（均经共享互斥脚本，禁裸 cargo）：
  - `bash /home/user/Doubao/chats/38412532716016421/work/w5-coord/cargo-locked.sh /home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w6-f w6-f test -- --test-threads=2`
  - `bash /home/user/Doubao/chats/38412532716016421/work/w5-coord/cargo-locked.sh /home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w6-f w6-f check --lib`
- 结果：Linux 上 **54 个测试全部通过，0 failed，0 ignored**；`check --lib` 自有源码 0 error / 0 warning。
- 最新测试日志：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w6-f-20261230-115635-53207.log`（`test result: ok. 54 passed; 0 failed`，`cargo exited with code 0`）
- 最新 check 日志：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w6-f-20261230-115631-53028.log`（`Finished dev profile`，exit 0）

### 测试分布（54，Linux；另有 1 个 `#[cfg(windows)]` Junction 测试在 Windows 上合入后才编译运行）
- `util` 6：空串 SHA-256 已知向量、路径归一化、祖先判定、TempDir RAII、重试成功计数、重试超限放弃。
- `txn` 15：多文件中文目录提交、新文件创建、只读目标提交、CAS 不符拒绝且字节未变、空 ops 幂等、2 MiB 二进制往返、committed 幂等清理、进程内故障在 0/1/2/4 位回滚、损坏 manifest 隔离不碰目标、prepared 崩溃恢复、missing-root 空报告、committed 前保留 manifest、缺失目标带预期哈希拒绝、新旧混合回滚、sleeper 计数。
- `data_move` 22：成功搬迁哈希一致、归档源目录 intact、磁盘满后指针/源完整、precheck/嵌套/反向嵌套/自指拒绝、指针 CAS 不符拒绝、指针缺失拒绝、switch 后崩溃幂等完成、损坏指针修复、precheck 崩溃清理 staging、磁盘满恢复幂等、Unix symlink 落点解析防逃逸、6 个 `.portable` 解析、预检预览无副作用、env 模式 marker_found 标记。
- `crash_tests` 12：10 个真实子进程硬杀恢复（6 批事务 + 4 搬迁）、自检演练、预检预览纯函数。

### 真实硬杀恢复测试（10，全部真实子进程 `exit(137)`）
- 干净模式（spec-w6-f §4）：每个父进程测试函数自身是真实断言测试；开头检测环境变量 `WBSTXN_CRASH_CHILD`，存在则扮演 worker 执行事务并 `std::process::exit(137)`，正常父进程运行时执行全部断言。**没有空凑数测试。**
- 父进程用 `std::env::current_exe()` 拉起测试二进制，传唯一叶子测试名作为 filter、`--nocapture`，并注入 `WBSTXN_TMP` / `CRASH_MODE` / `CRASH_AT` 环境变量。
- 断言：子进程退出码必须为 `Some(137)`（被强杀）→ `recover_txn_root` / `recover_data_move` → 所有目标文件 SHA-256 与事务前 100% 相等（搬迁场景指针仍指向完整源目录、源目录字节未变、staging 半成品被清理）→ 第二次 recover 幂等（rolled_back=0）。
- 覆盖崩溃点：批事务在 op 0/1/2/3/4 前、以及全部 rename 完成但 committed 标记落盘前；搬迁在第 0/1/2/3 个文件复制中途。

## 4. 上游锚点与逐项对账

### `.portable` 便携标记（CC Switch 固定 SHA `c4c6674d53fcbe511d9880bd089f2ee062ab169a`）
- 上游源码：`src-tauri/src/app_update.rs:59` `is_portable()` —— 判断 exe 旁 **`portable.ini` 文件存在**即视为便携版；**只看存在性，文件内容被忽略**，上游未用标记内容改写数据目录路径。
- 本模块对齐结论：
  - 优先级：显式 env 数据目录 > 便携标记（exe 旁 `data/`）> 默认 exe 旁 `data/`。
  - 标记内容同样忽略（即使 `.portable` 内写了自定义路径文本，仍固定解析到 `data/`），与上游一致。
  - **差异说明**：上游标记文件名是 `portable.ini`；本模块按 COMP-06 验收卡片使用可配置标记名（默认 `.portable`），由 `resolve_data_root(..., marker: &str)` 的 `marker` 参数传入，便于对接主仓命名。上游便携标记只影响自更新能力，本身不映射数据目录；本模块的 exe 旁 `data/` 落点是按方案 §9.1 / COMP-06 契约新增。

### 跨盘 data move 事务
- 全仓 grep 上游 CC（`data_dir` / `move_data` / `migration` / `EXDEV` / `rename`）与 Magpie（Go 侧 transaction/manifest）：**上游未提供完整跨盘搬迁事务或文件系统事务 manifest 实现**。
- 因此本轨道的多文件事务内核与跨盘搬迁事务为**按方案 DUAL-UPSTREAM-FUSION-ARCH §9.1 与 COMP-06 验收卡片新实现**，非上游逐行移植。T4 台账 §7 第 2 条提到的「句柄占用释放重试、Windows Junction 兼容、旧目录归档命名、中断后半搬迁端到端恢复」在本模块内核层均已实现；`CC-ENV-04` 生产设置入口接线属宿主层，见第 6 节边界。

## 5. COMP-06 / §9.1 覆盖对照

### §9.1 跨进程多文件事务与崩溃恢复
- ✅ begin：预检 CAS（前置哈希不符或目标状态不符 → 不写任何目标、清理临时事务目录返回错误）；before-image 原字节备份 + `sync_all`；记录只读位；原子写 prepared manifest（tmp→sync→rename）；新内容写同目录同卷唯一临时文件并 sync。
- ✅ commit：applying → 逐 op 同卷原子 rename；只读位临时清除→rename→恢复；句柄占用/共享冲突有界退避重试（默认 5 次、30 ms，sleeper 可注入）；committed manifest 落盘 fsync。
- ✅ 进程内故障注入：失败后逆序回滚已 rename 前缀（存在者从备份还原并校验哈希，缺失者删除半成品），清理残留 tmp。
- ✅ 启动恢复 `recover_txn_root`：prepared/applying 逆序回滚；committed 逐文件核对 after_sha256 幂等确认后清理；损坏 JSON 隔离为 `manifest.corrupt`（**绝不删除目标文件**）；第二次调用 rolled_back=0、哈希不变。
- ✅ 极端边界：committed 后个别目标未落盘，若同卷临时文件仍在则从临时文件重做提交（注释标注该边界策略）。

### COMP-06 跨盘 data move
- ✅ 不变量：staging 只读复制（8 KiB 流式、逐文件双端 SHA-256），复制阶段源目录字节、指针文件一律不动；双向清单 + 哈希校验通过后才推进 journal 阶段；目标完整就位后最后一步才原子切指针；指针切换前源目录绝不移动/删除。
- ✅ 预检：自指 / 子目录嵌套 / 反向嵌套拒绝（canonicalize 后祖先前缀判定）；指针 CAS 必须等于源目录。
- ✅ 故障：`SimulatedDiskFull{max_bytes}` 累计配额耗尽返回 `StorageFull`；`CrashAtFile(k)` 子进程硬杀。
- ✅  promote：目标目录非空（剔除 `.staging-` 前缀）拒绝；跨文件系统 EXDEV 回退为复制 + 逐文件校验。
- ✅ 收尾：`archive_source=true` 源目录改名 `<源名>.moved-<unix_ms>`；归档失败只记 `archive_warning`，指针与目标不受破坏。
- ✅ 启动恢复 `recover_data_move`：指针未切换 → 清理 staging 半成品、源保持原样；指针已切换 → 核对目标清单与哈希后完成归档收尾（幂等）；指针损坏 → 从 journal 修复到最近确认完好的指向。
- ✅ `.portable` 纯函数解析（不读系统 HOME，路径全部参数传入）。

## 6. 未接线边界（诚实标注）

- **未挂载主网关 / Tauri / UI**：本模块是纯内核逻辑 + 真实文件系统读写；尚未接入主仓配置读写层、Tauri command、前端设置入口。COMP-06 台账所述 `CC-ENV-04` 生产设置入口接线属宿主层工作，不在本模块内。
- **未做真机跨盘 / 外部活体验证**：跨文件系统 EXDEV 回退路径由代码实现并有同卷场景测试覆盖；未在真实两块物理盘上跑端到端。
- **Windows Junction / reparse point 测试**：`#[cfg(windows)]` 真实 `mklink /J` + `FILE_ATTRIBUTE_REPARSE_POINT(0x400)` 识别测试已写入，仅在 Windows 合入后编译运行；Linux 侧用 `#[cfg(unix)]` symlink 落点解析测试替代。句柄占用重试的真实 Windows `ERROR_SHARING_VIOLATION(32)` 由重试包装与错误码判断覆盖，未在真实占用句柄环境压测。
- **全局单进程恢复语义**：跨进程互斥锁采用文件系统事务目录本身（无额外 `fcntl`/`lock` crate）；多进程同时 begin 同一 `txn_id` 会因事务目录已存在返回 InvalidArg。
- 指针文件格式为 JSON `{"root": "<path>"}`；主仓既有指针格式若不同，接线时需在宿主层做映射。

## 7. 诚实差异说明

- 上游 CC 便携标记为 `portable.ini` 且内容忽略；本模块默认标记名 `.portable`、内容同样忽略（见第 4 节）。
- 上游无跨盘搬迁事务实现；本搬迁事务为方案契约新实现，归档命名采用 `<源名>.moved-<unix_ms>`（spec 中亦提到 `.old-<unix_ms>` 备选，实现选择 `.moved-` 前缀）。
- committed 事务在恢复扫描幂等确认后整目录清理（GC）；备份 manifest 不会永久驻留。
