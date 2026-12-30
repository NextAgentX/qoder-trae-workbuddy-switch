# HANDOFF — Wave 4 / 轨道 H1：`fusion_delta_patch`（COMP-31 二进制差分更新）

> 状态：core 模块实现完成；独立 `#[path]` harness 全绿；正式 core `--lib` 复核全绿。
> 上游只读基准（固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`）：
> `internal/update/delta/delta.go`、`internal/update/patch.go`、`internal/update/signed.go`、`build/delta/main.go`。

## 1. 文件清单与行数

独占源码目录：`crates/buddy-switch-core/src/modules/fusion_delta_patch/`

| 文件 | 行数 | 职责 |
|:--|--:|:--|
| `mod.rs` | 24 | 模块文档、子模块声明、`pub use DeltaError` |
| `error.rs` | 63 | `DeltaError` 枚举（Malformed/Io/Verify/Codec/NotAllowed/Budget） |
| `codec.rs` | 600 | RFC 8878 zstd raw-dict 差分帧编解码 + SHA-256 + 解压预算 |
| `manifest.rs` | 137 | `Manifest` / `Patch` / `MANIFEST_NAME` / `file_name` / `find` |
| `tree.rs` | 506 | macOS app Tree 打包（dir/zip）与解包（路径逃逸拒绝） |
| `verify.rs` | 213 | `SHA256SUMS` 解析、验签器 trait、平台签名检查抽象 |
| `updater.rs` | 1312 | 客户端升级编排、失败安全回退整包、两个跨层纯内存入口 |
| `ci.rs` | 206 | CI 差分发布物生成、自回放校验、来源接力守卫 |

独立 harness（只读引用源码，不链接 core）：`target/agent-coord/verify-h1/`
（`Cargo.toml`、`Cargo.lock`、`.cargo/config.toml`、`src/lib.rs`、`src/modules/mod.rs`）。

## 2. 公开 API 签名（从源码逐字复制）

### 2.1 `error.rs`

```rust
#[derive(Clone, Debug)]
pub enum DeltaError {
    Malformed(String),
    Io(String),
    Verify(String),
    Codec(String),
    NotAllowed(String),
    Budget(String),
}

impl DeltaError {
    pub fn codec(reason: impl Into<String>) -> Self;
    pub fn verify(reason: impl Into<String>) -> Self;
    pub fn malformed(reason: impl Into<String>) -> Self;
}
```

### 2.2 `manifest.rs`

```rust
pub const MANIFEST_NAME: &str = "DELTAS.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "patches")]
    pub patches: Vec<Patch>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Patch {
    #[serde(rename = "asset")]
    pub asset: String,
    #[serde(rename = "from")]
    pub from: String,
    #[serde(rename = "file")]
    pub file: String,
    #[serde(rename = "base")]
    pub base: String,
    #[serde(rename = "target")]
    pub target: String,
    #[serde(rename = "size")]
    pub size: i64,
    #[serde(default, rename = "tree", skip_serializing_if = "is_false")]
    pub tree: bool,
}

pub fn file_name(asset: &str, from: &str) -> String;

impl Manifest {
    pub fn find(&self, asset: &str, base_sha256_hex: &str) -> Option<&Patch>;
}
```

### 2.3 `codec.rs`

```rust
pub const MAX_WINDOW: u32 = 1 << 30;
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 2 * 1024 * 1024 * 1024;

pub fn sha256_hex(bytes: &[u8]) -> String;

pub fn apply_patch(
    base: &[u8],
    patch: &[u8],
    max_output_bytes: usize,
) -> Result<Vec<u8>, String>;

pub fn decode_plain_frame(frame: &[u8], max_output_bytes: usize) -> Result<Vec<u8>, String>;

pub fn create_patch_from(base: &[u8], target: &[u8]) -> Result<Vec<u8>, String>;

pub fn apply_patch_checked(
    base: &[u8],
    patch: &[u8],
    expected_target_sha256: &str,
    max_output_bytes: usize,
) -> Result<Vec<u8>, DeltaError>;
```

### 2.4 `tree.rs`

```rust
pub const TREE_HEADER: &str = "magpie tree 1\n";
pub const TREE_MAX: usize = 4096;

pub fn tree_of_dir(dir: &Path) -> Result<Vec<u8>, DeltaError>;
pub fn tree_of_zip(zip_path: &Path) -> Result<Vec<u8>, DeltaError>;
pub fn unpack_tree<R: Read>(reader: R, dest_dir: &Path) -> Result<(), DeltaError>;
```

### 2.5 `verify.rs`

```rust
#[derive(Debug, Clone, Default)]
pub struct Sha256Sums { entries: Vec<(String, String)> }

impl Sha256Sums {
    pub fn parse(text: &str) -> Result<Self, DeltaError>;
    pub fn lookup(&self, name: &str) -> Option<&str>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn render(entries: &[(String, String)]) -> String;
    pub fn push_entry(entries: &mut Vec<(String, String)>, name: String, bytes: &[u8]);
}

pub trait ManifestSignatureVerifier: Send + Sync {
    fn verify(&self, message: &[u8], signature: &[u8]) -> Result<(), String>;
}

pub struct HmacSha256Verifier { key: Vec<u8> }
impl HmacSha256Verifier {
    pub fn new(key: Vec<u8>) -> Result<Self, String>;
}
impl ManifestSignatureVerifier for HmacSha256Verifier { ... }

pub struct P256EcdsaVerifier { verifying_key: p256::ecdsa::VerifyingKey }
impl P256EcdsaVerifier {
    pub fn new(public_key: &[u8]) -> Result<Self, String>;
}
impl ManifestSignatureVerifier for P256EcdsaVerifier { ... }

pub trait PlatformSignatureCheck: Send + Sync {
    fn check_app(&self, app_dir: &Path) -> Result<(), String>;
}

pub struct DenyByDefaultPlatformCheck;
impl PlatformSignatureCheck for DenyByDefaultPlatformCheck { ... }
```

### 2.6 `updater.rs`

```rust
pub trait AssetFetcher: Send + Sync {
    fn fetch(&self, official_base_url: &str, asset_name: &str) -> Result<FetchReply, String>;
}

pub struct FetchReply {
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct ReleaseAsset {
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct ReleaseInfo {
    pub version: String,
    pub official_base_url: String,
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct StepRecord {
    pub stage: String,
    pub outcome: String,
    pub reason: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct UpgradeReport {
    pub version: String,
    pub asset: String,
    pub used_patch: bool,
    pub upgraded: bool,
    pub steps: Vec<StepRecord>,
}

pub struct DeltaUpgradeInput {
    pub current_exe: Option<PathBuf>,
    pub base_bytes: Option<Vec<u8>>,
    pub release: ReleaseInfo,
    pub asset: String,
    pub sums_bytes: Vec<u8>,
    pub signature_bytes: Vec<u8>,
    pub out_path: PathBuf,
    pub tree_mode: bool,
    pub app_dir: Option<PathBuf>,
}

pub struct DeltaUpdater { ... }

impl DeltaUpdater {
    pub fn new(
        allowed_official_hosts: Vec<String>,
        fetcher: Box<dyn AssetFetcher>,
        verifier: Option<Box<dyn ManifestSignatureVerifier>>,
        platform_check: Option<Box<dyn PlatformSignatureCheck>>,
        max_output_bytes: usize,
    ) -> Self;

    pub fn upgrade_with_delta(&self, input: DeltaUpgradeInput) -> UpgradeReport;
}

pub struct HttpAssetFetcher;
impl AssetFetcher for HttpAssetFetcher { ... }

pub struct MockFetcher {
    pub body: std::collections::HashMap<String, Vec<u8>>,
    pub requested: Mutex<Vec<String>>,
}
impl MockFetcher {
    pub fn new() -> Self;
    pub fn put(&mut self, name: &str, body: Vec<u8>);
    pub fn requested_urls(&self) -> Vec<String>;
}

// 跨层纯内存入口（无副作用，可直接 spawn_blocking 包装）
pub fn plan_delta_upgrade(
    manifest_json: Option<String>,
    asset: Option<String>,
    current_sha256: Option<String>,
    manifest_version: Option<String>,
) -> Result<serde_json::Value, String>;

pub fn verify_patch_bytes_report(
    base_hex: Option<String>,
    patch_hex: Option<String>,
) -> Result<serde_json::Value, String>;
```

### 2.7 `ci.rs`

```rust
#[derive(Debug, Clone, serde::Serialize)]
pub struct ProvenanceRecord {
    pub asset: String,
    pub from_version: String,
    pub base_sha256: String,
    pub target_sha256: String,
    pub generator: String,
    pub replay_ok: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct CiDeltaOutput {
    pub manifest_json: Vec<u8>,
    pub patches: Vec<(String, Vec<u8>)>,
    pub sums_text: String,
    pub provenance: Vec<ProvenanceRecord>,
}

pub fn generate_release_deltas(
    prev_version: &str,
    prev_assets: &[(String, Vec<u8>)],
    new_version: &str,
    new_assets: &[(String, Vec<u8>)],
) -> Result<CiDeltaOutput, DeltaError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOrigin {
    OfficialZip,
    DeltaPatched,
    LocalCleanInstall,
}

pub fn can_relay_zip(origin: UpdateOrigin) -> bool;
```

## 3. 推荐 MainAgent 跨层包装的 2 个纯函数入口

两个函数均为纯内存计算、无文件 IO、无网络；返回 JSON 可直接序列化。建议：

- Tauri 命令 `fusion_delta_plan_upgrade` ↔ server `POST /api/fusion-delta/plan`
  ```rust
  pub fn plan_delta_upgrade(
      manifest_json: Option<String>,
      asset: Option<String>,
      current_sha256: Option<String>,
      manifest_version: Option<String>,
  ) -> Result<serde_json::Value, String>;
  ```
  返回 `{found, action: "patch"|"whole", file, reason, base, target, tree}`；缺信息按整包处理。

- 自检命令 `fusion_delta_verify_patch` ↔ server `POST /api/fusion-delta/verify-patch`
  ```rust
  pub fn verify_patch_bytes_report(
      base_hex: Option<String>,
      patch_hex: Option<String>,
  ) -> Result<serde_json::Value, String>;
  ```
  hex 解码后内部试跑一次 `apply_patch`；入参字节上限 2 MB；返回 `{ok, decodedSize, sha256, error}`。

> 若后续跨层需要落盘/拉网，建议包装 `DeltaUpdater::upgrade_with_delta`（其 `AssetFetcher` / 验签器 / 平台检查器均为可注入 trait），IO 部分放进 `spawn_blocking`。

## 4. 测试命令与日志核对（已亲自打开 `.out.log` 核实）

### 4.1 独立 `#[path]` harness

命令（走全局互斥锁脚本）：

```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs 'test --offline -- --test-threads=2' `
  -WorkDir 'D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\verify-h1' `
  -LockTimeoutSec 2400 -MinFreeMemMB 1100
```

- 日志绝对路径：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-53268-20261230-093322-697.out.log`
- 日志原文：`test result: ok. 37 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.25s`
- 进程 exit code：`0`。

### 4.2 正式 core 复核

命令：

```powershell
pwsh -NoProfile -File D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\cargo-locked.ps1 `
  -CargoArgs 'test --offline -p buddy-switch-core --lib fusion_delta_patch -- --test-threads=2' `
  -LockTimeoutSec 2400 -MinFreeMemMB 1100
```

- 日志绝对路径：`D:\_03_WorkBuddy\workbuddy-switch\target\agent-coord\logs\cargo-32004-20261230-093518-065.out.log`
- 日志原文：`test result: ok. 37 passed; 0 failed; 0 ignored; 0 measured; 4312 filtered out; finished in 0.38s`
- 进程 exit code：`0`。
- `cargo check --offline -p buddy-switch-core --lib` exit 0；自有文件 0 warning（日志中仅有的 2 个 dead_code warning 属于 `usage_stats_pricing.rs` / `usage_stats_peak.rs`，非本模块）。

### 4.3 测试分布（37 个）

| 子模块 | 数量 | 覆盖要点 |
|:--|--:|:--|
| `codec` | 8 | 空基/小改/大二进制 roundtrip、超长纯字面量间隙拆块、自引用复制、损坏补丁拒绝、解压炸弹预算、普通 zstd 帧兼容解码 |
| `manifest` | 4 | serde 往返、`find` base 忽略大小写、空 `file` 不匹配、`tree=false` 省略序列化 |
| `tree` | 6 | 目录 Tree 往返、重复路径拒绝、已存在目标目录拒绝、`../` 穿越拒绝、截断流拒绝、真实 zip 单顶层 `.app/` 解析 |
| `verify` | 3 | `SHA256SUMS` 解析/查表/渲染往返、HMAC 正签通过/篡改拒绝、P-256 ECDSA 正签/错签拒绝 |
| `updater` | 13 | 签名拒绝、404 回退整包、补丁哈希不符回退、本地基线被改 1 字节回退、版本不符回退、`../` 路径穿越拒绝、非官方 host 不调 fetcher、差分成功路径、真实 localhost HTTP 拉取、Tree 模式解包成功、Tree 模式平台检查拒绝清半成品、两个纯函数往返 |
| `ci` | 3 | 4 资产批量生成且逐条回放 SHA-256 相等、缺配对资产拒绝、`can_relay_zip` 正反向 |

## 5. CC / MG / COMP 与卡片 acceptance 对账

卡片：`COMP-31`（FP-24，`mg_ids=['MG-23-03']`，`cc_ids=[]`）。

### 5.1 卡片验收原文对账

| # | 验收原文 | 状态 | 依据（测试 / 上游锚点） |
|:--|:--|:--:|:--|
| 1 | 「客户端在补丁 404、补丁字节损坏、源二进制被本地改过一个字节三种场景下均记录原因并成功自动回退整包完成升级」 | [x] 已完成并测试通过 | `patch_404_falls_back_to_whole_package`（404）、`tampered_patch_hash_falls_back_to_whole_package`（补丁字节被改、清单哈希不符拦截）、`tampered_local_base_has_no_patch_and_falls_back_whole`（本地基线被改 1 字节、`find` 不匹配回退）；回退整包字节经 release 条目哈希 + 签名清单双重校验。上游 `internal/update/patch.go` `patchFor`/`patchTo`/`patchedBinary`。 |
| 2 | 「CI 生成的每个差分补丁在干净环境回放结果 SHA-256 与目标整包 100% 相等。」 | [x] 已完成并测试通过 | `generate_deltas_replays_every_patch_to_target_hash`：4 个同名资产逐条 `apply_patch` 回放并断言 SHA-256 == 目标整包；`generate_release_deltas` 内部对每个补丁做同样回放，不等即返回 Err 不产出。上游 `build/delta/main.go` 回放段（`delta.Apply` 后 `sum(got) != p.Target`）。 |

### 5.2 tasks 对账

| Task | 状态 | 说明 / 缺口 |
|:--|:--:|:--|
| 差分补丁客户端：纯官方更新源、先验签名与来源证明再 patch、应用后校验目标 SHA-256 / Tree 哈希、失败安全回退整包、半补丁绝不执行 | [x] 逻辑完成并端到端测试；[partial] 真机 macOS codesign 未在 Windows/Linux 验证 | 流程：签名 fail-closed（`forged_signature_is_refused`，未注入验签器直接拒绝）→ 拉 `DELTAS.json`（哈希先过签名清单）→ 版本比对 → `find` 选补丁 → 补丁文件路径穿越拒绝 → 补丁字节哈希比对 → `apply_patch_checked` 比对目标 SHA-256 → 失败即删半成品产物回退整包。host 白名单：非官方 host 直接拒绝且不调用 fetcher（`unauthorized_host_is_refused_without_calling_fetcher`）。Tree 模式：解包后经注入的 `PlatformSignatureCheck` 校验，未注入走 `DenyByDefaultPlatformCheck` 拒绝并清目录。上游 `patch.go` `patchedApp` / `unpackTree`。 |
| CI Release 差分生成流水线：`zstd --patch-from` + `DELTAS.json`、纳入 `SHA256SUMS` 与 provenance、发布前自解码回环验证、差分实例不向外接力原 zip | [x] 二进制补丁链路完成；[partial] macOS zip Tree 差分在 CI 生成端未接线 | `generate_release_deltas` 产出清单 JSON + 补丁字节 + 覆盖整包/清单/补丁的 `SHA256SUMS` + 每补丁 provenance 记录；回放断言内置。`can_relay_zip(DeltaPatched)=false`，`OfficialZip`/`LocalCleanInstall=true`。**缺口**：上游 `build/delta/main.go` 对 `.zip` 资产先 `TreeOfZip` 再做 Tree 差分（`p.Tree=true`）；本模块 `tree.rs` 已实现 `tree_of_zip`/`unpack_tree` 并单测，但 `ci.rs` 当前生成条目固定 `tree: false`，CI 端 zip→Tree 差分分支未接。 |

### 5.3 规格第五节测试矩阵对账

| 规格子项 | 状态 | 测试 / 说明 |
|:--|:--:|:--|
| Manifest serde 往返 / `find` 忽略大小写 / 空 `file` / `FileName` 格式 | [x] | manifest 4 个测试；上游 `delta.go` `Find`/`FileName`。 |
| 字典回引用占比高时补丁体积 < 目标 5%（1 MB+） | [ ] 未做 | 现有大二进制夹具为 64 KB，未加体积比例断言。 |
| 省略 dictID 的 raw 字典帧经 `init`+`force_dict` 解码成功 | [ ] 未做独立夹具 | 解码器按已验证原型实现 `init` 后紧接 `force_dict`，兼容省略 dictID；暂无独立输入帧夹具。 |
| 带 dictID 帧解码成功 | [x] | 编码器产出帧 roundtrip（`small_changed_file_roundtrip_hash_matches` 等）。 |
| `ruzstd::encoding` 普通 zstd 帧无字典兼容解码 | [x] | `plain_frame_is_not_treated_as_dict_patch`。 |
| 窗口超过 `MaxWindow` 的帧被拒 | [ ] 未做 | 未构造超窗口帧夹具；`MAX_WINDOW = 1 << 30` 已对齐上游。 |
| 解压炸弹超输出预算中止 | [x] | `output_budget_exceeded_is_rejected`；`DEFAULT_MAX_OUTPUT_BYTES = 2 GiB`。 |
| 20 MB 级二进制 diff 性能 | [ ] 未做 | 未压测；编码器为单线程贪心匹配，滑动哈希表 O(n²) 优化未实现（见第 6 节）。 |
| Tree 目录往返 / 条目顺序确定 / zip 资源叉拒绝 / 穿越 `../` `\` `:` 空段超长 / symlink 父目录穿透 / 已存在目标目录 / 截断流 | [x] | tree 6 个测试；`tree_of_dir` 按路径字典序排序、重复路径报错；symlink 祖先集合防穿透；O_EXCL 写文件。上游 `delta.go` `TreeOf`/`TreeOfZip`/`Unpack`。 |
| 签名：清单/补丁篡改 → 哈希或验签失败回退整包；HMAC 与 P-256 正签通过、错签拒绝 | [x] | verify 3 个测试 + updater `forged_signature_is_refused` / `tampered_patch_hash...`。 |
| 回退场景 ① 补丁 404 | [x] | `patch_404_falls_back_to_whole_package`。 |
| 回退场景 ② 补丁字节损坏（未重签清单哈希 / 重签后内容坏两子场景） | [partial] | 未重签：`tampered_patch_hash_falls_back_to_whole_package` 拦截于补丁哈希比对。重签后内容坏：由 `apply_patch_checked` 在目标 SHA-256 不符时拒绝（codec `corrupted_patch_is_rejected` 覆盖）；updater 该路径未单独夹具。 |
| 回退场景 ③ 源二进制本地改 1 字节 | [x] | `tampered_local_base_has_no_patch_and_falls_back_whole`（`find` 不匹配直接整包）。 |
| 回退场景 ④ `DELTAS.json` 版本与 release 不符 | [x] | `manifest_version_mismatch_falls_back_whole`。 |
| 回退场景 ⑤ `p.file` 含 `../` 路径穿越被拒 | [x] | `patch_file_traversal_is_refused`（上游 `filepath.Base(p.File) != p.File` 等价）。 |
| 回退场景 ⑥ 非官方 host 被白名单拒绝且 MockFetcher 未被调用 | [x] | `unauthorized_host_is_refused_without_calling_fetcher`。 |
| 回退场景 ⑦ 差分成功路径产物 SHA-256 == 目标且 `used_patch == true` | [x] | `happy_path_patch_upgrade_uses_delta`、`real_http_fetch_serves_patch_happy_path`（真实 127.0.0.1 HTTP）。 |
| 回退场景 ⑧ macOS `tree=true` 解包成功 / codesign 拒绝回退并清半成品 | [x] | `tree_mode_unpacks_target_when_platform_check_passes`（注入通过的检查器）、`tree_mode_platform_check_rejection_cleans_up_staging`（未注入 → DenyByDefault 拒绝，半成品目录清掉后回退整包）。 |
| CI 批量 ≥4 资产回放哈希相等、`SHA256SUMS` 自洽、`can_relay_zip(DeltaPatched)==false` | [x] | `generate_deltas_replays_every_patch_to_target_hash`（4 资产）、`relay_policy_blocks_delta_patched_only`。 |

## 6. 未完成边界与给 MainAgent 的接线建议

### 6.1 本模块未挂载的部分（由主 Agent 统一接线，本目录未碰）

- Tauri 命令（`src-tauri/commands/`）、server `/api` 路由（`crates/buddy-switch-server/`）、前端 TS/TSX wrapper（`src/`）、demo 页面：全部未触碰，待主 Agent 在 core API 交付后接线。
- 正式更新源 host 白名单取值、线上验签公钥注入方式：由宿主配置传入 `DeltaUpdater::new` 的 `allowed_official_hosts` / `verifier` / `platform_check`。

### 6.2 已知缺口（如实标注，未夸大）

1. **签名算法差异**：上游 `internal/update/signed.go` 使用 ed25519；本仓 core 可用依赖未提供 ed25519，本模块按规格提供 HMAC-SHA256 与 P-256 ECDSA 两种可注入验签器，`ManifestSignatureVerifier` trait 已抽象，后续可在接线侧替换实现。消息格式对齐上游：`"magpie release <version>\n" + sums`。
2. **CI 端 macOS zip Tree 差分未接线**：`ci.rs::generate_release_deltas` 当前全部产出 `tree: false` 的二进制补丁；上游对 `.zip` 资产先 `TreeOfZip` 再做 Tree 差分。Tree 编解码能力已在 `tree.rs` 就绪并单测，接线时在 `ci.rs` 对 `.zip` 资产补 `tree_of_zip` 基线/目标与 `tree: true` 条目即可。
3. **编码器性能**：LZ77 为单线程贪心匹配；规格建议的滑动哈希表（`HashMap<u32, Vec<u32>>` 前缀索引、候选上限）未实现；10–20 MB 级文件 diff 性能未压测。
4. **codec 测试缺口**：补丁体积 <5% 比例断言、省略 dictID 独立帧夹具、超 `MaxWindow` 帧拒绝、20 MB 性能用例尚未补齐。
5. **平台 codesign 真机校验**：`PlatformSignatureCheck` 为 trait 抽象；真机 `codesign --verify --deep --strict` 属外部平台命令，本模块在 Windows/Linux 未运行该命令，仅保证未注入时 fail-closed 拒绝 Tree 补丁。

### 6.3 复用与边界说明

- zstd 编解码实现复用主 Agent 已验证原型 `target/agent-coord/verify-zstd-patch/src/lib.rs`（只读，未修改该目录）；解码器保留 `init` + `force_dict` 循环（不二次 `new_with_decoder`），字典模板含 magic、dictID、FSE/Huffman NCount、rep 偏移 `[1,4,8]`，随后覆盖 `dict_content=base`、`offset_hist=[1,4,8]`。
- 未使用 `regex`、未用 `reqwest::blocking`、未用 tokio `rt-multi-thread`；测试 runtime 为 current-thread builder；测试临时目录全部使用 `tempfile::tempdir()`，无真实用户家目录路径。
- Git：本会话未执行任何 `git add/commit/checkout/restore/reset/clean/stash/switch`。

---

## Wave 7 P3 补充：Tree 差分 CI/升级/回退闭环

> 状态：Wave 7 轨道 P3 已交付；详细交接见 `target/agent-coord/wave7/HANDOFF-P3.md`。
> 本轮在本目录内补全 H1 `fusion_delta_patch` 的 Tree（macOS `.app` 目录树）差分端到端链路；原 Wave 4 H1 的二进制补丁链路、公开 API 与既有 37 个测试保持不变。

### 改动范围（仅本目录）
- `ci.rs`：新增 `pub fn generate_release_tree_deltas(prev_version, prev_zip_assets: &[(String, Vec<u8>)], new_version, new_zip_assets: &[(String, Vec<u8>)]) -> Result<CiDeltaOutput, DeltaError>`。原 `generate_release_deltas` 签名与行为未动。
- `updater.rs`：Tree 基线读取 `app_dir` → `tree_of_dir`；`select_patch` 增加 `patch.tree == input.tree_mode` 类型护栏；Tree 模式整包回退 `fallback_whole_tree` 安全解包 `.zip` 到 staging、过平台签名检查后替换 `out_path` 为目录。非 Tree 写文件路径未动。
- `mod.rs`：仅追加 `#[cfg(test)] mod tree_e2e_tests;`。
- 新增 `tree_e2e_tests.rs`：22 个新 E2E 用例。

### 关键语义
- Tree 补丁的 `base` / `target` 为 Tree 流字节 SHA-256（非 zip 字节哈希）；`Patch.asset` 保留上游资产原名，`file` 走 `file_name(asset, from)`。
- CI 强制干净基线自回放：解码哈希比对 + 解到干净目录后 `tree_of_dir` 哈希比对 + 两目录逐字节比对，不匹配即 `Err` 不产出。
- 整包回退 zip 防护：条目 ≤ 4096、解压 ≤ 1 GiB；拒绝绝对路径 / 盘符冒号 / 反斜杠 / `..` 穿越 / `__MACOSX` / `._` 资源叉 / Unix symlink 条目；平台检查 fail-closed，不留半成品。

### 验收（加锁 cargo，offline）
- `test --offline -p buddy-switch-core --lib fusion_delta_patch -- --test-threads=2`：**59 passed / 0 failed**（原 37 + 新增 22）。
- `test --offline -p buddy-switch-core --lib fusion_release_crypto -- --test-threads=2`：**30 passed / 0 failed**（未触碰该模块）。
- `check --offline -p buddy-switch-core --lib`：exit 0，本目录自有源码 0 warning（check 中 2 条 `dead_code` 属 `usage_stats_*`，非本模块）。

### 上游核对
基准 Magpie 固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`：`build/delta/main.go:136-201`（`.zip` → `TreeOfZip` → Tree 差分 + 自回放解包回环）、`internal/update/patch.go:146-183`（`patchedApp` 基线 `TreeOf` + `unpackTree`）。层级语义以本仓 `tree.rs` `tree_of_zip`/`unpack_tree` 往返自洽为准；详细差异记录见 HANDOFF-P3.md 第 3 节。

