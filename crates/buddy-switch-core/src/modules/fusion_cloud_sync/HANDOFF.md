# W5-C 交付交接：`fusion_cloud_sync`（五后端云同步基础内核）

> 状态：**本层基础实现已完成并通过离线绿测**。纯 Rust 同步内核 + 存储 / HTTP trait 注入，
> 测试在内存 Mock 远端上执行，**未发任何真实外网请求**。
> 上游只读锚点 `<MG> = /home/user/Doubao/chats/38412532716016421/work/fusion-w5-upstream/magpie-1161d7fa77716470b9113980abd2404f0cfa0b2b`，
> 移植自其 `internal/davsync/` 目录。

## 1. 文件清单（staging 独占目录）

目录：`/home/user/Doubao/chats/38412532716016421/work/wave5-drop/crates/buddy-switch-core/src/modules/fusion_cloud_sync/`

| 文件 | 职责 |
|:--|:--|
| `mod.rs` | 模块入口：`pub mod` 声明 + 公开 re-export；主仓挂载一行 `pub mod fusion_cloud_sync;` |
| `types.rs` | 数据模型：`FileEntry` / `SyncManifest` / `LocalBaseline` / `PlanAction` / `PlanItem` / `PutCondition` / `VersionTag` / `ParkInfo` / `RemoteError` |
| `digest.rs` | SHA-256 小写十六进制、自带 hex 编解码、长度+摘要复核、逻辑路径安全校验、manifest 主版本门 |
| `plan.rs` | 三路（base/local/remote）比对矩阵 → 逐条目 `PlanItem`；条件写推导 `condition_for` |
| `backends.rs` | 五后端 URL / 对象键 / 查询 / 条件头 / GitHub Contents body 纯函数构造 |
| `remote.rs` | `RemoteStore` trait + 内存 `InMemoryRemoteStore`（版本强制执行、半截写武装、412 故障注入）；状态码映射 |
| `lock.rs` | `LockStore` trait + 锁记录 TTL 判定 + 内存 `InMemoryLockKeeper`（含 `Rc<RefCell<..>>` 共享包装） |
| `notbackup.rs` | 远端应答体分类（empty/cut/page/xml/format/json/other）与本地排除谓词 |
| `engine.rs` | 同步编排：取锁 → 三路计划 → 条件写 → 回读复核 → 推进基线；join 拉取；restore 严格校验；损坏远端愈合 |

harness（本人边界内）：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w5-c/`
（`src/lib.rs` 经 `#[path]` 指向 staging `mod.rs`；`Cargo.toml` 仅依赖白名单 crate）。

## 2. 主仓挂载方式

主仓 `buddy-switch-core` 模块声明处加一行：

```rust
pub mod fusion_cloud_sync;
```

无需新增 Cargo.toml 依赖（用到的 `serde` / `serde_json` / `sha2` / `base64` / `urlencoding` 均在主仓既有白名单内）。

## 3. 公开 API 签名（从源码原样复制）

### 3.1 数据模型（`types.rs`）

```rust
pub struct VersionTag { pub tag: String }
impl VersionTag {
    pub fn new(tag: impl Into<String>) -> Self;
    pub fn is_empty(&self) -> bool;
}

pub enum PutCondition {
    CreateOnly,
    IfVersionMatch(String),
    Unconditional,
}

pub struct ParkInfo {
    pub reason: String,
    pub local_digest: String,
    pub remote_digest: String,
    pub at_ms: u64,
}

pub struct FileEntry {
    pub key: String,
    pub digest: String,
    pub size: u64,
    pub version: Option<VersionTag>,
    pub owner_device: String,
    pub deleted: bool,
    pub deleted_at_ms: Option<u64>,
    pub modified_at_ms: u64,
    pub park: Option<ParkInfo>,
}
impl FileEntry {
    pub fn new(key: impl Into<String>, digest: impl Into<String>, size: u64,
               owner_device: impl Into<String>, modified_at_ms: u64) -> Self;
    pub fn tombstone(key: impl Into<String>, owner_device: impl Into<String>, deleted_at_ms: u64) -> Self;
    pub fn is_present(&self) -> bool;
    pub fn validate(&self) -> Result<(), KeyError>;
}

pub enum PlanAction {
    Keep, PushLocal, PullRemote, DeleteRemote, DeleteLocal,
    ConflictPreserveBoth, ConflictDeleteModify,
}

pub struct PlanItem {
    pub key: String,
    pub action: PlanAction,
    pub local: Option<FileEntry>,
    pub remote: Option<FileEntry>,
    pub note: String,
}
impl PlanItem {
    pub fn new(key: impl Into<String>, action: PlanAction, note: impl Into<String>) -> Self;
}

pub struct SyncManifest {
    pub version: u32,
    pub device_id: String,
    pub seq: u64,
    pub entries: BTreeMap<String, FileEntry>,
}
impl SyncManifest {
    pub fn new(device_id: impl Into<String>) -> Self;
    pub fn validate(&self) -> Result<(), String>;
}

pub struct LocalBaseline { pub device_id: String, pub entries: BTreeMap<String, FileEntry> }
impl LocalBaseline { pub fn new(device_id: impl Into<String>) -> Self; }

pub enum RemoteError { NotFound, PreconditionFailed, Locked, Other(String) }
```

### 3.2 摘要与路径校验（`digest.rs`）

```rust
pub const MANIFEST_VERSION: u32;
pub const MAX_KEY_LEN: usize;
pub enum KeyError { Empty, Dot, ParentSegment, LeadingSlash, Backslash, DriveLetter, NulByte, TooLong }
pub enum BodyMismatch { Length { actual: u64, expected: u64 }, Digest { actual: String, expected: String } }

pub fn sha256_hex(data: &[u8]) -> String;
pub fn hex_lower(bytes: &[u8]) -> String;
pub fn hex_decode(s: &str) -> Result<Vec<u8>, String>;
pub fn verify_body(bytes: &[u8], expected_digest: &str, expected_size: u64) -> Result<(), BodyMismatch>;
pub fn validate_key(key: &str) -> Result<(), KeyError>;
pub fn validate_manifest_version(version: u32) -> Result<(), String>;
```

### 3.3 三路比对计划（`plan.rs`）

```rust
pub fn plan(
    base: &BTreeMap<String, FileEntry>,
    local: &BTreeMap<String, FileEntry>,
    remote: &BTreeMap<String, FileEntry>,
) -> Vec<PlanItem>;

pub fn keys_with<'a>(plan: &'a [PlanItem], action: &PlanAction) -> Vec<&'a str>;

pub fn condition_for(remote_version: Option<&str>) -> PutCondition;
```

### 3.4 存储 / 锁抽象（`remote.rs` / `lock.rs`）

```rust
pub trait RemoteStore {
    fn get(&self, key: &str) -> Result<Option<RemoteObject>, RemoteError>;
    fn put_conditional(&mut self, key: &str, bytes: &[u8], cond: PutCondition)
        -> Result<VersionTag, RemoteError>;
    fn delete_conditional(&mut self, key: &str, cond: PutCondition) -> Result<(), RemoteError>;
    fn list(&self, prefix: &str) -> Result<Vec<RemoteObject>, RemoteError>;
}

pub struct RemoteObject {
    pub key: String, pub bytes: Vec<u8>,
    pub version: VersionTag, pub digest: String, pub size: u64,
}

pub fn status_to_error(status: u16) -> RemoteError;

pub struct InMemoryRemoteStore { /* 故障注入：arm_next_precondition / arm_half_put / disarm_half_put / refused_count / last_put */ }

pub trait LockStore {
    fn try_acquire(&mut self, holder: &str, token: &str, ttl_ms: u64, now_ms: u64)
        -> Result<(), RemoteError>;
    fn release(&mut self, holder: &str, token: &str) -> Result<(), RemoteError>;
    fn current(&self) -> Option<&RemoteLock>;
}

pub struct RemoteLock { /* holder / token / issued_at_ms / ttl_ms */ }
impl RemoteLock {
    pub fn new(holder: impl Into<String>, token: impl Into<String>, issued_at_ms: u64, ttl_ms: u64) -> Self;
    pub fn is_stale(&self, now_ms: u64) -> bool;
    pub fn remaining_ms(&self, now_ms: u64) -> u64;
    pub fn matches(&self, token: &str) -> bool;
}
pub struct InMemoryLockKeeper { /* new / 内部 try_acquire / release / current */ }
```

### 3.5 五后端寻址与条件契约（`backends.rs`）

```rust
pub enum BackendKind { WebDav, S3, GoogleDrive, AzureBlob, GitHub }
pub enum BackendError { BadEndpoint(String), BadName(String), Unsupported(String) }
pub struct BackendEndpoint {
    pub kind: BackendKind, pub endpoint: String,
    pub bucket: String, pub prefix: String, pub branch: String,
}
impl BackendEndpoint {
    pub fn new(kind: BackendKind, endpoint: &str, bucket: &str, prefix: &str, branch: &str) -> Self;
}

pub const BACKUP_FOLDER: &str;   // "magpie"
pub const BACKUP_FILE: &str;      // "magpie.magpie-backup"
pub const AZURE_API_VERSION: &str;     // "2021-08-06"
pub const GITHUB_API_VERSION: &str;    // "2022-11-28"
pub const GDRIVE_FIELDS: &str;

pub fn backup_key(prefix: &str) -> String;
pub fn object_url(ep: &BackendEndpoint) -> Result<String, BackendError>;
pub fn s3_object_url(ep: &BackendEndpoint, key: &str) -> Result<String, BackendError>;
pub fn s3_bucket_url(ep: &BackendEndpoint) -> Result<String, BackendError>;
pub fn drive_query(file_name: &str, folder_id: &str) -> String;
pub fn drive_meta_url(file_id: &str) -> String;
pub fn drive_download_url(file_id: &str) -> String;
pub fn drive_update_url(file_id: &str) -> String;
pub fn drive_create_url() -> String;
pub fn github_read_query(branch: &str) -> Vec<(String, String)>;
pub fn conditional_headers(kind: BackendKind, cond: &PutCondition) -> Vec<(String, String)>;
pub fn github_condition_body(cond: &PutCondition) -> serde_json::Value;
pub fn github_contents_body(message: &str, content: &[u8], branch: &str,
                            cond: &PutCondition, remove: bool) -> serde_json::Value;
pub fn azure_write_headers(cond: &PutCondition) -> Vec<(String, String)>;
pub fn s3_content_sha256(body: &[u8]) -> (String, String);
pub fn list_prefix(ep: &BackendEndpoint) -> String;
```

### 3.6 编排引擎（`engine.rs`）

```rust
pub const MANIFEST_OBJECT_KEY: &str;   // "magpie/sync-manifest.json"

pub enum EngineError {
    Remote(RemoteError),
    HalfUpload { key: String, actual: u64, expected: u64 },
    CorruptManifest(String),
    Conflict(String),
}

pub struct SyncOutcome {
    pub plan: Vec<PlanItem>,
    pub pushed: Vec<String>, pub pulled: Vec<String>,
    pub deleted_remote: Vec<String>, pub deleted_local: Vec<String>,
    pub conflicts: Vec<String>,
    pub baseline: LocalBaseline,
    pub remote_version: Option<VersionTag>,
    pub remote_damaged: bool,
    pub advanced: bool,
}

pub struct SyncEngine<S: RemoteStore, L: LockStore>;
impl<S: RemoteStore, L: LockStore> SyncEngine<S, L> {
    pub fn new(store: S, locks: L, device_id: impl Into<String>, now_ms: u64, ttl_ms: u64) -> Self;
    pub fn set_now(&mut self, now_ms: u64);
    pub fn fetch_remote_manifest(&self) -> Result<Option<(SyncManifest, VersionTag)>, EngineError>;
    pub fn restore_remote(&self) -> Result<SyncManifest, EngineError>;
    pub fn sync(&mut self, local: &BTreeMap<String, FileEntry>, baseline: &LocalBaseline)
        -> Result<SyncOutcome, EngineError>;
}

pub fn parse_manifest(bytes: &[u8]) -> Result<Option<SyncManifest>, EngineError>;
pub fn restore_manifest(bytes: &[u8]) -> Result<SyncManifest, EngineError>;
```

### 3.7 排除与分类（`notbackup.rs`）

```rust
pub enum BodyKind { Empty, Cut, Page, Xml, Format, Json, Other }
pub struct BodyClass { pub kind: BodyKind, pub size: usize, pub format: Option<String> }
pub const MANIFEST_HEAD_PREFIX: &str;
pub fn classify_body(data: &[u8]) -> BodyClass;
pub fn is_excluded(key: &str) -> bool;
```

## 4. 已实现语义（含上游依据）

### 4.1 三路比对与冲突保护（`plan.rs`，上游 `internal/davsync/plan.go`、`join.go`、`davsync.go`）
- 仅本地新增 → `PushLocal`；仅远端新增 → `PullRemote`；单边改动 → 推 / 拉；同摘要收敛 `Keep`。
- 双侧自基线后都改且内容不同 → `ConflictPreserveBoth`，引擎侧生成 `<key>.conflict.<device>` 副本入本地基线，**不静默丢数据**。
- 一端删除、另一端修改 → `ConflictDeleteModify`：保留修改侧，墓碑挂起待裁决，禁止静默删除改动内容。
- 删除传播：一端删除另一端未改 → `DeleteRemote` / `DeleteLocal`；双侧删除收敛。
- 空基线首同步不误删：base 为空时不产生清理性删除（`first_sync_local_nonempty_remote_empty_pushes_everything` 等）。
- 计划按键排序（确定性输出，`BTreeMap` + 排序去重）。

### 4.2 摘要与完整性（`digest.rs`，上游 `digest.go` `sum` 行 1166-1169；`dav.go` `check` 行 706-726）
- SHA-256 小写十六进制；写入前先验长度再验摘要，长度 / 摘要任一不符即 `BodyMismatch` 拒绝。
- 路径安全：拒绝空键、`.`、`..` 段、前导 `/`、反斜杠、盘符绝对路径、NUL 字节、超长键（`MAX_KEY_LEN=1024`）。
- manifest 主版本门：不支持版本号拒绝解析。

### 4.3 条件写防并发覆盖（`remote.rs` / `engine.rs`，上游 `dav.go` 681-682、`s3.go` 271-323、`azblob.go` 430-440、`github.go` 771-772）
- `CreateOnly` → 远端已存在拒绝（`If-None-Match: *` / GitHub 不带 `sha`）；`IfVersionMatch(v)` → 版本不符返回 `PreconditionFailed`；`Unconditional` 不做前置。
- 409 / 412 统一映射 `PreconditionFailed`，404 → `NotFound`；条件写被拒后重拉仍按旧版本写 → 上报 `EngineError::Conflict`，**绝不盲覆盖**。

### 4.4 半截上传检测与恢复（`engine.rs`，上游 `cut_put_test.go` 173-194、`cut_upload_test.go`；`dav.go` `check`）
- 写后回读长度 + 摘要复核；不符 → `HalfUpload`，**不推进本地基线**；下次同步完整重推。
- 远端残留损坏 / 截断信封时，同步流程 tolerant 读取（`remote_damaged=true`）由本写入方无条件愈合写回；`restore_remote` 仍严格拒绝损坏 / 另一应用信封。

### 4.5 远端锁（`lock.rs`，上游 `lock.go` 行 13-14）
- 锁记录含 holder / token / 签发时刻 / TTL；`now_ms` 显式注入；活跃持锁他方获取返回 `Locked`，不写远端；过期锁可被接管；释放需令牌匹配，重复释放幂等。

### 4.6 五后端寻址与条件契约（`backends.rs`，上游 `dav.go` / `s3.go` / `gdrive.go` / `azblob.go` / `github.go`）
- WebDAV（坚果云）：`magpie/magpie.magpie-backup` 路径拼接 + 段级 percent-encoding；`If-Match` / `If-None-Match` 头。
- S3：路径式 `/bucket/key` 与虚拟主机式 `bucket.endpoint/key`；IP 地址 / 无点主机 / 桶名含点强制路径式（剥离端口后判定）；`X-Amz-Content-Sha256` 头。
- Google Drive：multipart 新建 URL、media 更新 URL、meta / 下载 URL、`name = '...' and '...' in parents and trashed = false` 查询（含引号转义）。
- Azure Blob：`endpoint/container/key`；`x-ms-version: 2021-08-06`、`x-ms-blob-type: BlockBlob` + 条件头。
- GitHub：`/repos/<owner>/<repo>/contents/<key>`、`ref=<branch>` 查询；Contents body `message` / `content`(base64 标准编码) / `branch` / 条件 `sha`（仅更新带）；删除不带 `content`。

### 4.7 排除规则（`notbackup.rs`，上游 `notbackup.go` `whatIs` 行 156-201、`backupHead` 行 204-213；`dav.go` 488-492）
- 应答体分类：empty / cut（截断信封）/ page（HTML 登录页）/ xml / format（其它应用 `format` 字段）/ json / other；BOM 剥离。
- 本地排除：`.tmp` / `.part` 后缀、`sync.lock`。

## 5. 测试证据

### 5.1 测试命令（必须经加锁脚本，禁止裸 cargo）

```bash
bash /home/user/Doubao/chats/38412532716016421/work/w5-coord/cargo-locked.sh \
  /home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w5-c w5-c check --lib

bash /home/user/Doubao/chats/38412532716016421/work/w5-coord/cargo-locked.sh \
  /home/user/Doubao/chats/38412532716016421/work/w5-coord/harnesses/w5-c w5-c test -- --test-threads=2
```

### 5.2 结果（最终一轮，源码与 manifest 均已定型）

- check 日志：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w5-c-20261230-113208-18608.log`
  - 末行原文：`[cargo-locked] cargo exited with code 0 in 1s`（无 warning / error）。
- test 日志：`/home/user/Doubao/chats/38412532716016421/work/w5-coord/logs/cargo-w5-c-20261230-113209-18634.log`
  - 结果原文：`test result: ok. 110 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s`
  - 末行原文：`[cargo-locked] cargo exited with code 0 in 1s`
  - 无 `warning` / `panicked` / `FAILED`；staging 自有 `.rs` 文件 0 warning。

### 5.3 测试分布（共 110 个 `#[test]`，全部为真实断言）

| 文件 | 测试数 | 覆盖要点 |
|:--|--:|:--|
| `plan.rs` | 25 | 三路矩阵、双向删除、删改互撞、空基线保护、排序、快照携带、条件映射 |
| `backends.rs` | 21 | 五后端 URL / 路径式判定 / 条件头 / Drive 查询转义 / GitHub body 与 base64 往返 |
| `engine.rs` | 17 | 首推 / 拉取 / 冲突副本 / 412 上报冲突 / 半截上传不推进基线 / 损坏远端愈合 / restore 拒绝 / 锁互斥 / 序号递增 |
| `digest.rs` | 13 | 已知 SHA-256 向量、hex 往返与非法输入、长度 / 摘要不符、路径错误变体、版本门 |
| `remote.rs` | 12 | CreateOnly / 版本匹配 / 无条件覆盖 / 条件删除 / 半截写 / 状态码映射 / 故障注入计数 |
| `notbackup.rs` | 9 | 七类体分类、BOM、空对象 JSON、排除后缀与嵌套锁文件 |
| `types.rs` | 8 | 条目 / 墓碑 / 清单校验、条件变体、版本令牌、错误文案 |
| `lock.rs` | 5 | TTL 过期、他方持锁拒绝、过期接管、同方重入、令牌匹配释放 |

## 6. 与 `fusion_backup_sec` 衔接

- 本层传输与比对的对象是**字节 blob + 逻辑条目摘要**；**不在本层做内容加密**。
- 上游衔接姿势：备份 / 同步内容在进入本层 `RemoteStore.put_conditional` 之前，由 `fusion_backup_sec` 一侧先完成加密（信封字节），本层只把加密后字节作为不透明 blob 上传、回读复核长度与 SHA-256、按摘要比对。
- `FileEntry.digest` 对该 blob 字节计算 SHA-256；墓碑条目 `digest` 为空、`size=0`。
- 本层 manifest 自身 JSON 不含用户明文；真实业务内容加密契约沿用 `fusion_backup_sec`，本层不重复实现。

## 7. 边界与未完成项（诚实标注，不夸大）

### 7.1 本层已完成并测试
- 三路计划矩阵、冲突保留双方 / 挂起、删改互撞保护、摘要与路径安全校验、三态条件写防覆盖、半截上传检测不推进基线、锁 TTL 与释放、新设备 join 拉取、快照恢复严格校验、五后端 URL / 键 / 条件头 / body 纯函数构造、离线内存 Mock 全量并发 / 故障语义。

### 7.2 尚未接入（留给上层 / 后续波次）
- **真实网络与凭据**：未实现任何 HTTP / SDK 客户端、OAuth / token 注入、TLS 传输、签名（S3 SigV4 等）；`RemoteStore` / `LockStore` 目前只接内存 Mock。五后端真实请求方法、鉴权头、重试与限流由上层网关实现。
- **GitHub Git Data 大文件路径**：本层仅覆盖 Contents API body 构造；上游 `git/trees` / `git/commits` / `git/refs/heads/<branch>`（含 fast-forward 422 → errBehind）链路未在本层编排。
- **owner 归属路由**：`FileEntry.owner_device` 字段已携带，但尚未按归属方做推 / 拉或裁决路由（上游 `own.go` / `locals.go` 归属判定的细化策略未移植）。
- **临时对象 / 服务端复制提交**：半截上传采用“写后长度 + 摘要复核、失败不推进基线、下次完整重推”策略；上游先写临时对象再条件复制提交的两段式未落地。
- **UI / 落盘 / 配置持久化**：本层无界面、无本地配置落盘、无设备注册表持久化；基线与 manifest 均以注入数据结构流转。
- **冲突副本持久化裁决**：冲突副本以 `.conflict.<device>` 条目进入基线；上层需要提供用户裁决 / 合并回写入口。
- spec-w5-c 未挂显式 COMP / MG 编号；本层上游依据为 `<MG> internal/davsync/` 上述各文件，未映射到具体方案编号。

### 7.3 依赖与约束合规
- 仅使用白名单 crate：`serde`、`serde_json`、`sha2`、`base64`、`urlencoding`；未引入 `hex` / `tempfile` / `regex` / `tokio` / `reqwest` / `chrono` / `uuid` 等。
- 时间戳一律 `now_ms: u64` 注入；无 `todo!()` / `unimplemented!()` / 空断言假测试。
- 未触碰其它 staging 目录、未执行任何 git 写操作、未访问本机 `D:\`。
