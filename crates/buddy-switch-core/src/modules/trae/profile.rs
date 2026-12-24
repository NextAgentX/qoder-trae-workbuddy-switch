//! Trae 登录态快照与切换。
//!
//! ## 与参考实现的关键差异：不再依赖 PowerShell
//!
//! 参考实现用 `trae-switch-bridge.ps1`（30KB）做这件事，原因是它顺手把「6 层设备标识
//! 重置」「注册表 MachineGuid」也塞进了同一个脚本。但快照/恢复本身**只是文件复制**：
//!
//! ```text
//! 备份：<客户端 userData>/<核心文件>  →  ~/.buddy-switch/trae/profiles/<uid>/
//! 恢复：~/.buddy-switch/trae/profiles/<uid>/  →  <客户端 userData>/<核心文件>
//! ```
//!
//! 因此这里用原生 Rust 实现，三平台通用；仅「设备标识重置」里真正平台相关的部分
//! （注册表）留在 [`crate::modules::trae::platform`] 并明示不支持。
//!
//! ## 数据安全约定（不可绕过）
//!
//! 恢复目标账号快照会**覆盖用户当前登录态**。若当前登录态尚未保存，覆盖即永久丢失。
//! 因此切换流程固定为：
//!
//! 1. 保存当前登录态到 `last` 槽位（可回滚的兜底）；
//! 2. 若已知当前账号 uid，再保存一份到该账号自己的槽位；
//! 3. 才执行恢复到目标账号。
//!
//! 第 1 步是**强制的**，不提供开关：它只多占一份快照的空间，却能让任何一次误切换
//! 都可回滚。第 2 步依赖 `current_account.txt` 是否记录过当前账号。
//!
//! ## 快照只复制「核心文件」而非整目录
//!
//! Trae 的 userData 目录包含缓存、日志、扩展、崩溃转储等大量与登录态无关的内容，
//! 全量镜像会让每个快照膨胀到数百 MB 且显著拖慢切换。核心文件清单见 [`CORE_ENTRIES`]。

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::modules::trae::account;
use crate::modules::trae::icube;
use crate::modules::trae::jwt;
use crate::modules::trae::paths;
use crate::modules::trae::platform;
use crate::modules::trae::store;
use crate::modules::trae::variant::TraeVariant;

/// 核心文件/目录条目的类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// 单个文件。
    File,
    /// 目录（递归复制）。
    Dir,
}

/// 一个核心条目：相对客户端 userData 目录的路径。
#[derive(Debug, Clone, Copy)]
pub struct CoreEntry {
    /// 相对路径（用 `/` 分隔，由 [`CoreEntry::resolve`] 转成本地分隔符）。
    pub relative: &'static str,
    /// 类型。
    pub kind: EntryKind,
    /// 说明（用于 UI 与诊断）。
    pub label: &'static str,
}

/// 登录态核心文件清单。
///
/// 9 类，与参考实现 `Backup-CurrentProfile` 逐条对应。顺序无关紧要，
/// 但**每一条都要保留**：漏掉 `state.vscdb` 会丢令牌、漏掉 `Network/` 会丢 Cookie、
/// 漏掉 `machineid` 会让上游把恢复后的账号识别成新设备。
///
/// ## ★ 切换不变式（**加新条目/新来源前必读**）
///
/// > **切换完成后，任何「未参与本清单快照」的凭据来源，都不得残留上一账号的内容。**
///
/// 本清单是**白名单**，所以每漏一个凭据来源，切换就会把它留在原地、带进下一个账号。
/// 两类已知来源按不同方式满足这条不变式，**两条都不能省**：
///
/// 1. **本清单内的条目**：`restore_from_slot_for` 用 `copy_entry` 覆盖，
///    目录类条目还会先 `remove_dir_all`（见 [`copy_entry`]）—— 靠**覆盖**满足；
/// 2. **清单外的凭据来源**：`restore_from_slot_for` 逐个**主动清除** ——
///    见 [`RESTORE_PURGE_RELATIVES`]。目前有两项：
///    - `logs/`：`extract_local_jwt_for` 会扫
///      `logs/**/trae.ai-code-completion/completion.log` 里的明文 JWT。
///      不清 ⇒ 切到 A 之后导入仍读到 B 的 token，症状就是「切换后账号不变」。
///    - SQLite 的 `-wal` / `-shm` / `-journal`：不删会让 SQLite
///      下次打开时**回放旧事务**，把上一账号的页写回刚恢复的库里，症状同上。
///
/// ⚠️ **`-wal` / `-shm` 同时也在快照清单里**（见 [`CORE_ENTRIES`] 的 2b 两条）——
/// 两者不矛盾：先清掉客户端那一对**旧的**，再覆盖上快照里那一对**与主库配套的**。
/// 只做前者会让「强杀时还留在 WAL 里的最新登录写入」永久丢失（2026-09-29 实测症状：
/// 切换后客户端变成未登录）。`-journal` 只在清除侧 —— 快照不需要它。
///
/// **因此：新增任何凭据来源时，要么把它加进本清单，要么加进清除清单。**
pub const CORE_ENTRIES: &[CoreEntry] = &[
    CoreEntry {
        relative: "User/globalStorage/storage.json",
        kind: EntryKind::File,
        label: "存储（设备标识/遥测/认证）",
    },
    CoreEntry {
        relative: "User/globalStorage/state.vscdb",
        kind: EntryKind::File,
        label: "令牌数据库",
    },
    CoreEntry {
        relative: "User/globalStorage/state.vscdb.backup",
        kind: EntryKind::File,
        label: "令牌数据库备份",
    },
    // ★★ WAL / SHM 必须与主库**成对快照**（2026-09-29 对照参考实现补上）。
    //
    // 我们的关客户端是 `taskkill /F`（强杀），而 SQLite 的 WAL 在**强杀时不会
    // checkpoint 回主库** —— 最新的登录写入很可能只存在于 `-wal` 里。
    // 只拷主库 ⇒ 快照缺最新写入；恢复侧又会把客户端的 `-wal`/`-shm` 清掉（防回放旧事务）
    // ⇒ 最终客户端拿到的是一份**缺最新登录数据**的库 ⇒ 症状正是「切换后变成未登录」。
    // 顺序上「先清后覆盖」保证拿到的是**快照里那一对**（见 `restore_from_slot_in_dir`）。
    CoreEntry {
        relative: "User/globalStorage/state.vscdb-wal",
        kind: EntryKind::File,
        label: "令牌数据库 WAL（强杀后最新写入常在此）",
    },
    CoreEntry {
        relative: "User/globalStorage/state.vscdb-shm",
        kind: EntryKind::File,
        label: "令牌数据库 SHM（与 WAL 成对）",
    },
    CoreEntry {
        relative: "machineid",
        kind: EntryKind::File,
        label: "机器标识",
    },
    CoreEntry {
        relative: "aha",
        kind: EntryKind::Dir,
        label: "设备认证数据",
    },
    CoreEntry {
        relative: "Preferences",
        kind: EntryKind::File,
        label: "客户端偏好",
    },
    CoreEntry {
        relative: "Local State",
        kind: EntryKind::File,
        label: "本地状态",
    },
    CoreEntry {
        relative: "Local Storage/config.db",
        kind: EntryKind::File,
        label: "本地存储",
    },
    // ★ `Local Storage/leveldb` 是 **web 侧（icube webview）的登录/偏好 KV**。
    // 只快照 `config.db` 而不含 leveldb ⇒ 恢复后 webview 侧仍是上一账号的内容，
    // 与 `storage.json` / `state.vscdb` 对不上（2026-09-29 对照参考实现补上）。
    CoreEntry {
        relative: "Local Storage/leveldb",
        kind: EntryKind::Dir,
        label: "web 侧登录/偏好 KV",
    },
    CoreEntry {
        relative: "Session Storage",
        kind: EntryKind::Dir,
        label: "会话存储",
    },
    CoreEntry {
        relative: "Network",
        kind: EntryKind::Dir,
        label: "网络凭据（Cookie）",
    },
    CoreEntry {
        relative: "Partitions/trae-webview",
        kind: EntryKind::Dir,
        label: "WebView 分区站点数据",
    },
    CoreEntry {
        relative: "Partitions/icube-web-crawler",
        kind: EntryKind::Dir,
        label: "抓取器分区站点数据",
    },
];

/// 恢复快照前**主动清除**的「清单外的凭据来源」（相对 `<客户端 userData>`）。
///
/// 存在的唯一理由是 [`CORE_ENTRIES`] 的**切换不变式**：
/// 任何未参与快照的凭据来源都不得残留上一账号的内容。这些来源刻意**不进快照**
/// （体积与副作用都不划算），所以必须靠清除来满足不变式。
///
/// | 相对路径 | 为什么必须清 | 不清的后果 |
/// |:--|:--|:--|
/// | `logs` | [`extract_local_jwt_for`] 会扫其中的 `completion.log` 明文 JWT | 切到 A 后导入仍读到 B 的 token（症状：**切换后账号不变**） |
/// | `User/globalStorage/state.vscdb-wal` 等 | SQLite 会在下次打开时**回放**这些文件里的事务 | 旧事务把上一账号的页写回刚恢复的库（症状同上） |
///
/// 目录条目按「整目录删除」处理，文件条目按「单文件删除、不存在即跳过」处理。
const RESTORE_PURGE_RELATIVES: &[&str] = &[
    // ── 明文凭据来源：客户端扩展日志（跨账号累积，且不在快照内） ──
    "logs",
    // ── SQLite 边车文件：三件套都要清，缺一个就会回放 ──
    // ⚠️ `-wal` / `-shm` 清掉之后**会被快照里那一对覆盖回来**（它们在 `CORE_ENTRIES` 里）——
    //    清除的目的只是「别让客户端残留的旧 WAL 与快照主库错配」，不是「不要 WAL」。
    //    只清不补 = 丢掉强杀时尚未 checkpoint 的最新登录写入（2026-09-29 实测症状）。
    "User/globalStorage/state.vscdb-wal",
    "User/globalStorage/state.vscdb-shm",
    "User/globalStorage/state.vscdb-journal",
];

impl CoreEntry {
    /// 把相对路径解析到给定根目录下（同时支持 `/` 与平台分隔符）。
    pub fn resolve(&self, root: &Path) -> PathBuf {
        self.relative
            .split('/')
            .fold(root.to_path_buf(), |acc, part| acc.join(part))
    }
}

/// 从客户端登录态目录里提取当前登录账号的 JWT。
///
/// ## 语义已收敛为「TraeWork 限定」——**不再是全局选目录**
///
/// 本函数现在只是 [`extract_local_jwt_for`]`(TraeVariant::default())` 的兼容壳，
/// 而 `TraeVariant::default()` = [`TraeVariant::TraeWork`]。也就是说它**只读
/// TraeWork（`TRAE SOLO CN`）这一条产品线的目录**，绝不会横跨变体去挑最近活跃的目录。
///
/// 保留它只为兼容既有签名：**全仓库已无生产调用点**，仅定义行与测试引用它。
/// 新代码请直接调用 [`extract_local_jwt_for`] 并显式传入变体，不要再依赖此壳——
/// 否则会重新落入「用户在 A 分区操作、代码却读 B 产品线」的老坑（见下一函数的说明）。
///
/// ## 来源顺序（主来源 + 兜底）
///
/// **主来源**是 `storage.json` 里 `iCubeAuthInfo://icube.cloudide` 的 tc 信封
/// （见 [`icube_login_candidate`]）—— 它是**两条产品线都有**、且可解密的来源。
/// 下面描述的只是**兜底**那一半，**授权条件是「该目录没有信封键」**（R6，见
/// [`local_login_from_dir`]）：信封键存在却不可用（已过期 / 解不开）时不会走到这里。
///
/// ## 兜底扫哪些文件（两处，不能只扫第一处）
///
/// Trae 是 VSCode 系客户端，旧版登录凭据落在 `state.vscdb`（SQLite，键值表
/// `ItemTable`）与 `storage.json`（JSON）里，形态是 `Cloud-IDE-JWT <token>`。
/// 不同版本把 key 放在不同位置，因此这里**不按固定 key 取**，
/// 而是把文件当**文本**扫一遍、捞出 JWT 字面量 —— 这是对未知版布局的容错。
///
/// **但只扫这两个文件在 1.107.x 上必然失败**：实测该版本已把凭据改为加密存储
/// （`Local State` 里是 `os_crypt.encrypted_key`，即 Electron `safeStorage`），
/// 两个文件里已无 `Cloud-IDE-JWT` 明文。用户因此看到「明明登录了却识别不到」。
///
/// 真正的明文来源是客户端自己的**扩展日志**（见 [`collect_log_candidates`]）——
/// 实测 `exthost/trae.ai-code-completion/completion.log` 里有
/// `"Authorization":"Cloud-IDE-JWT eyJ…"` 的完整可用 token。
/// 因此本函数同时扫日志，并按 `exp` 取**最新那个**。
///
/// 只读、不改写客户端任何文件：导入失败时客户端登录态不受影响。
pub fn extract_local_jwt() -> Result<(String, String), String> {
    extract_local_jwt_for(TraeVariant::default())
}

/// 从本机客户端导入的一份登录态（**带来源自证**）。
///
/// ## 为什么不止 `(uid, header)` 两个值
///
/// 「导入本机账号」失败时，用户与支持者最需要知道的是**「读的到底是哪个目录、
/// 哪条来源」** —— 本模块恰恰有两个语义不同的目录选择器（见 [`extract_local_jwt_from_dir`]），
/// 「明明登录了却导入失败」几乎都是**读错了目录**。把 `source_dir` / `source`
/// 随返回值一起交出去，调用方才能在响应里让用户自证，而不是只能看到一句「没找到凭据」。
///
/// ## `device_id` 为什么是 `Option` 且**不回落**
///
/// 它取的是**同一个 `source_dir`** 里的设备身份（[`icube::device_identity_from_dir`]）。
/// 取不到就是 `None` —— **不得**退回去别的目录取：那会让「凭据来自 A、设备身份来自 B」，
/// 正是本项目反复栽的「校验的对象与操作的对象不同源」。宁可留空。
///
/// ## `Debug` 手写脱敏
///
/// `authorization` 是**完整请求头值（含令牌）**，`#[derive(Debug)]` 会让一次
/// `dbg!` / `{:?}` 就把它打进日志 —— 与 `icube::CloudideAuthInfo` 同守脱敏红线。
#[derive(Clone)]
pub struct LocalLogin {
    /// 账号 ID（`userId`，或从 JWT payload 解出）。
    pub user_id: String,
    /// **完整**请求头值，**恒含** `Cloud-IDE-JWT ` 前缀。
    pub authorization: String,
    /// 与该 JWT 同一封 iCube 信封内的 refresh token（明文来源不存在时为 `None`）。
    pub refresh_token: Option<String>,
    /// 服务端下发的昵称（信封里 `account.username`；明文来源没有这个信息）。
    ///
    /// 只用于「导入本机账号」新建记录时的展示名，**不影响**登录与续期。
    pub nickname: Option<String>,
    /// 同一 `source_dir` 里的设备身份（`icube-dc` 键内嵌）；取不到为 `None`。
    pub device_id: Option<String>,
    /// 实际读取的那个 userData 目录（给用户自证「读的是哪个目录」）。
    pub source_dir: PathBuf,
    /// 凭据来源（iCube 信封 / 登录态文件 / 令牌数据库 / 扩展日志）。
    pub source: &'static str,
}

impl std::fmt::Debug for LocalLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalLogin")
            .field("user_id", &self.user_id)
            .field("authorization", &"<redacted>")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<redacted>"),
            )
            .field("device_id", &self.device_id)
            .field("nickname", &self.nickname)
            .field("source_dir", &self.source_dir)
            .field("source", &self.source)
            .finish()
    }
}

/// 按**产品线变体**提取当前登录账号的 JWT（[`import_local_login_for`] 的兼容壳）。
///
/// 本函数**只保留签名**：全仓库的生产调用点是 `account.rs` 的「导入本机账号」，
/// 它要的就是这两个值。目录选择与来源判定已全部下沉到 [`import_local_login_for`]，
/// 那里会**先找「装着登录态的那个候选目录」**—— 这是修用户机器上「导入必然失败」的关键
/// （本机 `TRAE SOLO CN` 有登录态、更活跃的 `TRAE SOLO` 没有；旧实现只取活跃目录 ⇒ 必然读不到）。
///
/// ## 为什么必须带 `variant`（这是「导入报错说错产品线」的修复点）
///
/// 旧签名走 [`platform::detect_data_dir`]，它**横跨全部变体**挑最近活跃的目录。
/// 于是用户在 Trae Work 分区点「导入本机账号」时，若本机 `Trae CN` 更活跃，
/// 代码会去读 `Trae CN` 的目录 —— 报错文案也会跟着说成 Trae CN，把用户往错误
/// 的排障方向带。现在候选**严格限定在传入变体之内**，
/// 使「用户在哪个分区操作」真正进入代码。
///
/// ## 来源优先级（**顺序不可调换**）
///
/// | 序 | 来源 | 覆盖范围 | 授权条件 |
/// |:--|:--|:--|:--|
/// | 1 | `storage.json` 的 `iCubeAuthInfo://icube.cloudide` **tc 信封** | **两条产品线都有** | 恒为第一顺位 |
/// | 2 | `storage.json` / `state.vscdb` 明文 + 扩展日志 | 只有装了 `trae.ai-code-completion` 的产品线 | **仅当该目录没有信封键**（`storage_has_key`） |
///
/// **为什么主来源必须是 tc 信封**：`TRAE SOLO CN`（Trae Work）实测 355 个日志文件、
/// **0** 个 `completion.log`、0 处 `Cloud-IDE-JWT` —— 明文来源在它身上**根本不存在**，
/// 只扫明文等于「Trae Work 永远导入不了」，用户看到的是「明明登录了却识别不到」。
/// 而它的凭据一直都在，只是躺在加密信封里：**不是提不出，是找错了地方**。
///
/// **为什么 tc 优先于明文，而不是「两边取 `exp` 最大者」**：明文来源是**历史累积**的
/// （`logs/` 会跨账号留存，见 [`restore_from_slot_for`] 的不变式），tc 信封才是客户端
/// **当前**的登录态。若按 `exp` 取最大，切换账号后残留的上一账号日志可能胜出
/// ⇒ 导入到错账号，症状正是「切换后账号不变」。
///
/// ⚠️ **R6：兜底的授权条件是「该目录没有信封**键**」，不是「信封没给出可用凭据」**。
/// 两者只在「信封键存在但过期/解不开」时分叉 —— 而那一格正是上面那条不变式**唯一会被绕过**
/// 的地方：信封一过期就被整条丢弃，兜底于是捞到 `logs/` 里**上一账号仍然有效**的 token。
/// 收口按「键」这一个 bit 做（[`storage_has_key`]，不解密），理由见 [`local_login_from_dir`]。
///
/// ## 返回值的形态约定
///
/// `Ok((uid, header_value))` 的第二个值**恒为完整请求头值**（含 `Cloud-IDE-JWT ` 前缀），
/// 与 OAuth 路径落库的形态一致（`account.rs` 里的 `jwt::authorization_header`）。
/// 调用方**不得**再自行拼前缀，也**不得**把裸 token 当完整头值落库。
/// 需要 `device_id` / `source_dir`（给用户自证读的是哪个目录）时用
/// [`import_local_login_for`]，不要在这里加参数。
pub fn extract_local_jwt_for(variant: TraeVariant) -> Result<(String, String), String> {
    let login = import_local_login_for(variant)?;
    Ok((login.user_id, login.authorization))
}

/// 导入该变体本机的登录态（**先找「装着登录态」的目录，再回落「最近活跃」**）。
///
/// ## 目录选择顺序（**不可调换**）
///
/// | 序 | 目录 | 选择器 | 理由 |
/// |:--|:--|:--|:--|
/// | 1 | 该变体**装着登录态**的候选 | [`icube::login_state_dir_for`] | 登录态在哪，就该读哪 |
/// | 2 | 该变体**最近活跃**的候选 | [`platform::select_data_dir_for`] | 回落：至少有目录可读、可给出诊断 |
///
/// ⚠️ **不能反过来**。「最近活跃」只说明**用户最近在用**，不说明**那里有登录态** ——
/// 本机实测：`TRAE SOLO CN` 有登录态、更活跃的 `TRAE SOLO` 没有。只取活跃目录
/// ⇒ 读不到凭据 ⇒ 用户看到「明明登录了，导入却说找不到登录态」，且**必然复现**。
/// 回落分支存在的意义只是「给一个指向该变体的诊断」，不是「碰运气读到一个凭据」。
///
/// 一个候选目录都不存在时，给出**指向该变体**的错误（而不是含糊的「未检测到数据目录」）。
pub fn import_local_login_for(variant: TraeVariant) -> Result<LocalLogin, String> {
    // 目录选择：**先**「装着登录态的候选」，**取不到才**回落「最近活跃的候选」。
    // 顺序不可调换（理由见函数文档）。
    //
    // ⚠️ 这里刻意**不抽成函数**：只有一个调用点、一行逻辑；抽出去会让「唯一取值点」
    // 的命名空间（`*_dir_for`）多一个同形符号，误导静态检查（`check_round3.py` 的 R1-1
    // 正是按 `fn *_dir_for` 找取值点）与后来的读者。
    let data_dir = icube::login_state_dir_for(variant)
        .or_else(|| platform::select_data_dir_for(variant))
        // 与 OAuth 侧**共用同一条**「为什么读不到」的解释（区分「没装」/「装了但从没启动过」）。
        // 两个入口各拼一套说法，迟早会出现「一个说没装、另一个说没启动」的自相矛盾。
        .ok_or_else(|| platform::data_dir_missing_reason(variant))?;
    local_login_from_dir(&data_dir, variant)
}

/// 从**指定数据目录**读登录态（显式入参）—— 导入侧的**唯一实现**。
///
/// ## 为什么要有这个「显式目录」的形态
///
/// 本模块有**两个**目录选择器，语义不同，**在同一台机器上可能给出不同目录**：
///
/// | 选择器 | 语义 | 谁在用 |
/// |:--|:--|:--|
/// | [`platform::select_data_dir_for`] | **最近活跃**的候选 | 导入的**回落**分支、`variants_status` 展示 |
/// | [`platform::detect_data_dir_for`] | **首个存在**的候选 | 备份 / 恢复 / 守卫要守护的那个操作 |
///
/// 实测（Trae Work，本机）：`select` 给 `TRAE SOLO`（客户端启动过、**从未登录**），
/// `detect` 给 `TRAE SOLO CN`（**登录态在这里**）。于是「用 `select` 校验、
/// 用 `detect` 操作」会出现两种坏法：
///
/// 1. **假阴性**：`select` 那个目录没有凭据 ⇒ 校验拿不到 uid ⇒ 守卫 fail-open
///    **静默放行**，等于没有守卫；
/// 2. **假阳性**（更坏）：两个目录各有登录态且**属于不同账号** ⇒ 校验读到 A 判定「就是 A」
///    ⇒ 放行，而操作从 `detect` 目录拷的是 B 的状态存进 A 的槽位 ——
///    守卫不但没拦住，还**为一次错误的保存盖了章**。
///
/// 所以：**校验的对象与操作的对象必须用同一个目录**。本函数把「读哪个目录」
/// 变成调用方的显式入参，让两件事能锁定同一个目录。
///
/// ## 三个入口各取所需，**不要合并**
///
/// | 入口 | 读哪个目录 | 选择器 |
/// |:--|:--|:--|
/// | 导入（[`import_local_login_for`]） | 该变体**装着登录态**的候选；取不到才回落**最近活跃**的 | [`icube::login_state_dir_for`] → [`platform::select_data_dir_for`] |
/// | 备份 / 恢复 / 守卫 | 该变体**首个存在**的候选（写侧来源） | [`snapshot_data_dir_for`]，即 [`platform::detect_data_dir_for`] |
///
/// **导入为什么不能只读活跃目录**：本机实测 `TRAE SOLO CN` 有登录态、更活跃的
/// `TRAE SOLO` 没有 —— 只取活跃 ⇒ **必然**读不到凭据，用户看到「明明登录了却导入失败」。
/// 两个候选**都有**登录态时，[`icube::login_state_dir_for`] 取其中**最活跃**的那个
/// （遍历顺序即活跃度降序），所以「刚在活跃客户端里登录完就点导入」仍读到新那份。
///
/// 反之，备份 / 恢复 / 守卫必须读**写侧**目录 —— 那是「快照要读写哪个目录」的唯一来源，
/// 改它会动到切换行为。
///
/// ⚠️ **不要按「候选表首位」理解写侧**：R3 之后 [`platform::detect_data_dir_for`]
/// 取的是**首个存在的候选**，不再恒等于 `names[0]`。在只装了 `TRAE SOLO`
/// （没有 `TRAE SOLO CN`）的机器上，这两者**不是同一个目录** —— 正是 R3 修掉的缺陷。
/// 共用的是这个原语，不是目录选择器。
///
/// ## 明文兜底的**授权条件**（R6）
///
/// 「主来源没给出可用凭据」**不等于**「可以去看明文」。兜底只在
/// **该目录没有 `iCubeAuthInfo://icube.cloudide` 键**时才被授权
/// （[`storage_has_key`]，只看键名、不解密）；键存在却不可用（**已过期**或**解不开**）
/// 时一律 `Err`。
///
/// 理由：明文来源（`logs/` 里的 `Cloud-IDE-JWT`）是**跨账号留存**的 —— 客户端切换过账号
/// 之后，上一账号的 token 仍在日志里。信封一过期就被整条丢弃、转而扫明文，就会捞到
/// **上一账号仍然有效**的 token ⇒ **静默导入到另一个账号**。
/// 所以判据必须是「**键**存在与否」这一个 bit，而不是「是否过期」——
/// 「解不开」那一格同样可达、同样没有回落的正当性。
///
/// ## `Err` 的措辞约束（R6）
///
/// 本函数的 `Err` 会被**保存守卫**（[`ensure_save_target_matches_client`] 的出口②）
/// **逐字透传**给用户，因此这里**不得**出现「另一个账号」这类措辞 —— 那是守卫
/// **出口③**（读到登录态、但 uid 与目标不符）独有的语义。透传过来会让用户以为
/// 「客户端登录着别的账号」，而真实原因是**这个目录里没有可用登录态**。
/// 出口② 与出口③ 必须能靠文案区分开。
///
/// 约束落在**被约束的函数**上而不是只写在测试里：**测试是可以被改的**。
fn local_login_from_dir(data_dir: &Path, variant: TraeVariant) -> Result<LocalLogin, String> {
    // 设备身份取**同一个目录**的；取不到即 `None`，**不**回落去别的目录 ——
    // 否则「凭据来自 A、设备身份来自 B」，正是本项目反复栽的不同源。
    // 它只是附带信息，缺失不影响「导入本身是否可用」。
    let device_id = icube::device_identity_from_dir(data_dir, variant)
        .ok()
        .map(|identity| identity.device_id);
    let source_dir = data_dir.to_path_buf();

    // ── 主来源：iCube 登录态副本（tc 信封；Trae Work 唯一可用的来源） ──────────
    if let Some(candidate) = icube_login_candidate_from_dir(data_dir, variant)? {
        return Ok(LocalLogin {
            user_id: candidate.user_id,
            authorization: candidate.authorization,
            refresh_token: Some(candidate.refresh_token),
            nickname: candidate.nickname,
            device_id,
            source_dir,
            source: "iCube 登录态副本",
        });
    }

    // ── 兜底：明文来源（旧版 storage.json / state.vscdb，新版只剩扩展日志） ──
    //
    // 🔴 **兜底的授权条件 = 「该目录没有客户端写下的登录态信封」**（R6）。
    // 走到这里说明信封**没给出可用凭据**，但那有两种截然不同的情形：
    //   1. 信封**键不存在** ⇒ 该目录从未登录过（或版本太旧），明文是唯一来源 ⇒ 回落**正确**；
    //   2. 信封**键存在**但不可用（已过期 / 解不开）⇒ 客户端**当前**登录态就在信封里，
    //      只是用不了；此时回落明文是**错的**：`logs/` 是**跨账号留存**的，
    //      会捞到上一账号**仍然有效**的 token ⇒ **静默导入到另一个账号**。
    // 所以这里按「**键**存在与否」这一个 bit 收口，而不是按「是否过期」——
    // 「解不开」那一格同样可达，且语义上同样没有回落正当性。
    if storage_has_key(data_dir, icube::CLOUDIDE_KEY) {
        // ⚠️ 文案**刻意中性**（R6）：本函数的 `Err` 会被保存守卫**逐字透传**给用户
        // （见 `ensure_save_target_matches_client` 的出口②），而「客户端登录着另一个账号」
        // 是守卫**出口③** 独有的语义。这里若写「为避免导入到另一个账号」，守卫消息里就会
        // 出现只属于出口③ 的措辞，两条出口随之混淆。
        // 「为什么不再回落明文」留在上面那段注释里 —— 注释给人看，文案给用户看。
        // 保留「**找到了副本**」这个事实：它是与「该目录没有登录态」区分开的关键；
        // 也不得只写「已过期」—— 解不开时那句话是错的。
        return Err(format!(
            "在【{}】的数据目录（{}）里找到了 iCube 登录态副本，但它已过期或无法解密。\
             请在 Trae 中重新登录后重试；或改用「OAuth 网页登录」——\
             它不依赖本地文件，且能获得可自动续期的凭据。",
            variant.display_name(),
            data_dir.display()
        ));
    }

    let mut candidates: Vec<(PathBuf, &'static str)> = vec![
        (
            data_dir
                .join("User")
                .join("globalStorage")
                .join("storage.json"),
            "登录态文件",
        ),
        (
            data_dir
                .join("User")
                .join("globalStorage")
                .join("state.vscdb"),
            "令牌数据库",
        ),
    ];
    for path in collect_log_candidates(data_dir) {
        candidates.push((path, "扩展日志"));
    }

    let mut best: Option<(String, i64, &'static str)> = None;
    for (path, source) in candidates {
        if !path.is_file() {
            continue;
        }
        let Ok(raw) = read_capped(&path, LOG_SCAN_MAX_BYTES) else {
            continue;
        };
        // 二进制 SQLite 里 JWT 仍是可读 ASCII 串，按 lossy 解码即可扫描。
        let text = String::from_utf8_lossy(&raw);
        for token in scan_jwt_tokens(&text) {
            let exp = crate::modules::trae::jwt::parse(&token)
                .exp_timestamp
                .unwrap_or(0);
            if best
                .as_ref()
                .map(|(_, best_exp, _)| exp > *best_exp)
                .unwrap_or(true)
            {
                best = Some((token, exp, source));
            }
        }
    }

    let (token, exp, source) =
        best.ok_or_else(|| diagnose_missing_credential(data_dir, variant))?;
    if exp > 0 && exp < chrono::Utc::now().timestamp() {
        return Err(format!(
            "在{source}找到的登录凭据已过期，请先在 Trae 中重新登录后再导入；\
             或改用「OAuth 网页登录」自动获取可续期的凭据。"
        ));
    }
    let uid = crate::modules::trae::jwt::user_id_of(&token)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "解析到登录凭据但无法确定账号归属".to_string())?;
    // 统一形态：明文来源捞出的是**裸** token（`scan_jwt_tokens` 已剥前缀），
    // 落库前补成完整请求头值 —— 与主来源、与 OAuth 路径三者一致。
    Ok(LocalLogin {
        user_id: uid,
        authorization: crate::modules::trae::jwt::authorization_header(&token),
        refresh_token: None,
        // 明文来源（日志 / 旧版存储）没有可信昵称：宁可留空，也不从日志里猜。
        nickname: None,
        device_id,
        source_dir,
        source,
    })
}

/// 从**指定数据目录**读凭据（显式入参）—— [`local_login_from_dir`] 的兼容壳。
///
/// 只保留「两个字符串」的旧签名（守卫与既有测试用它）。需要 `device_id` /
/// `source_dir` / `source` 时用 [`local_login_from_dir`] 或 [`import_local_login_for`]。
fn extract_local_jwt_from_dir(
    data_dir: &Path,
    variant: TraeVariant,
) -> Result<(String, String), String> {
    let login = local_login_from_dir(data_dir, variant)?;
    Ok((login.user_id, login.authorization))
}

/// 主来源：iCube 登录态副本（`storage.json` 的 `iCubeAuthInfo://icube.cloudide` tc 信封）。
///
/// 客户端把当前登录态加密写进**与设备凭证同一个 `storage.json`** 的另一个键，
/// 信封格式与设备凭证完全相同（见 [`crate::modules::trae::icube::tc_decrypt`]），
/// 解出来是 `{token, refreshToken, host, userId, expiredAt, …}`。
///
/// 目录是**显式入参**，由调用方决定（理由见 [`extract_local_jwt_from_dir`]）。
///
/// ## 三态返回值
///
/// - `Ok(Some((uid, header_value)))` —— 拿到可用凭据，`header_value` **已含**
///   `Cloud-IDE-JWT ` 前缀（信封里存的是裸 token，补前缀是本函数的职责）；
/// - `Ok(None)` —— 这条来源不可用（目录/键缺失、信封解不开、或凭据已过期）。
///   **不在这里报错**：主来源缺失不代表导入该失败。⚠️ **R6**：调用方**不得**
///   无条件继续走明文兜底 —— 授权条件是「该目录没有信封**键**」（[`storage_has_key`]），
///   键存在却不可用时必须直接 `Err`，理由见 [`local_login_from_dir`]；
/// - `Err` —— 信封**可用**但归属解析不出。宁可报错，也不要往账号库落一条无主凭据。
///
/// ## 到期判定
///
/// 优先用信封的 `expiredAt`（客户端自己算好的 epoch 秒，比解 JWT 直接）；
/// 取不到时回落 JWT 的 `exp`；两者都没有时按「未知 = 可用」处理 ——
/// 与明文兜底路径的既有口径一致（只拦 `exp > 0 && exp < now`）。
/// iCube 信封给出的登录候选：uid / 完整请求头值 / refresh token / 昵称。
///
/// 用结构体而不是元组：四个字段里有三个是 `String`，元组顺序一旦写错
/// （`authorization` 与 `refresh_token` 互换）编译照样通过，运行时才会炸。
struct IcubeLoginCandidate {
    user_id: String,
    authorization: String,
    refresh_token: String,
    nickname: Option<String>,
}

/// 信封归属与令牌归属是否一致（issue #344 归属校验的纯函数判定）。
///
/// - 两者都存在、归一化（去空白）后不等 ⇒ 不一致（信封串号 / 损坏），调用方不得采用；
/// - 任一缺失 ⇒ 不构成冲突，沿用能取到的那个（既有回落口径，见 [`jwt::user_id_of`]）。
fn envelope_token_uid_consistent(envelope_uid: Option<&str>, token_uid: Option<&str>) -> bool {
    match (envelope_uid, token_uid) {
        (Some(envelope), Some(token)) => envelope.trim() == token.trim(),
        _ => true,
    }
}

fn icube_login_candidate_from_dir(
    data_dir: &Path,
    variant: TraeVariant,
) -> Result<Option<IcubeLoginCandidate>, String> {
    let Ok(info) = icube::cloudide_auth_info_from_dir(data_dir, variant) else {
        return Ok(None);
    };
    // 🔴 信封里是**裸** token（实测 1004 字符、三段、无前缀）。直接落库会让
    // 「账号库里的值」与 OAuth 路径落库的值形态不同，故此处统一补前缀。
    let header_value = jwt::authorization_header(&info.token);
    if jwt::normalize(&header_value).is_empty() {
        return Ok(None);
    }
    let exp = info
        .expired_at
        .or_else(|| jwt::parse(&header_value).exp_timestamp)
        .unwrap_or(0);
    if exp > 0 && exp < chrono::Utc::now().timestamp() {
        return Ok(None);
    }
    // 归属一致性校验（issue #344）：信封 `userId` 与 JWT 自身 `data.id` 都可取时必须一致。
    // 客户端切号后残留的半旧信封、或两套凭据拼在一起，会让「信封归属」与「令牌归属」分家；
    // 这份凭据一旦被采用，就会把账号 A 的凭据挂到账号 B 的记录上（或反之），属串号凭据，
    // 必须拒绝采用、也不回落到明文日志（由 `local_login_from_dir` 的 R6 收口决定回落）。
    let envelope_uid = info.user_id.filter(|value| !value.is_empty());
    let token_uid = jwt::user_id_of(&header_value);
    if !envelope_token_uid_consistent(envelope_uid.as_deref(), token_uid.as_deref()) {
        return Err(format!(
            "iCube 登录态副本的账号归属不一致（信封 {}，令牌 {}），已拒绝采用；请在 Trae 中重新登录后重试。",
            store::mask(&envelope_uid.unwrap_or_default()),
            store::mask(&token_uid.unwrap_or_default())
        ));
    }
    // `userId` 直接取（比从 JWT payload 猜更直接、且不依赖 payload 结构）；缺失时才解 token。
    let uid = envelope_uid
        .or(token_uid)
        .ok_or_else(|| "在 iCube 登录态副本中找到凭据，但无法确定账号归属".to_string())?;
    Ok(Some(IcubeLoginCandidate {
        user_id: uid,
        authorization: header_value,
        refresh_token: info.refresh_token,
        // 昵称只用于展示；解不出来不影响登录态可用性。
        nickname: info.account.and_then(|account| account.username),
    }))
}

/// 找不到凭据时，产出**可操作**的诊断信息（而不是一句笼统的"没找到"）。
///
/// ## 为什么需要它（2026-09-18 实测成因）
///
/// 本机装有两条产品线，**明文**来源的覆盖差异极大：
///
/// | 产品线 | `storage.json` 明文 | 扩展日志明文（`completion.log`） |
/// |:--|:--|:--|
/// | `Trae CN` | 无（`iCubeAuthInfo://*` 是 iCube 自有加密，非 DPAPI） | 有（`trae.ai-code-completion` 扩展写） |
/// | `TRAE SOLO CN` | 无 | **无** —— 该产品线**没装** `trae.ai-code-completion` 扩展 |
///
/// 但**主来源不是明文**：两条产品线的 `storage.json` 都有
/// `iCubeAuthInfo://icube.cloudide` 的 tc 信封，那是唯一对 Trae Work 也成立、
/// 且可解密的来源（见 [`icube_login_candidate`]）。
/// 因此本函数只负责**兜底那一半**：走到这里说明主来源也没给出可用凭据
/// （信封缺失 / 解不开 / 已过期），于是必须说清「哪条产品线、主来源什么状态、
/// 明文来源缺什么」，并给出可行替代路径（OAuth 网页登录）——
/// 否则用户会反复重试导入，甚至去重装客户端。
///
/// ## 标签取自**传入的变体**，不再全局探测
///
/// 旧实现调 [`platform::detected_variant`]，而它是无入参的全局探测（挑最近活跃的目录）。
/// 于是用户在 Trae Work 分区导入失败时，只要本机 `Trae CN` 更活跃，标签就会显示成
/// Trae CN —— 报错说错产品线，把用户往错误的排障方向带。现在标签严格等于
/// 调用方指定的变体，与实际读取的 `data_dir` 同源。
fn diagnose_missing_credential(data_dir: &Path, variant: TraeVariant) -> String {
    let label = variant.display_name();

    // 日志是可选的明文来源：有日志说明客户端写过请求、只是没写凭据；
    // 完全没有 logs/ 目录说明客户端可能从未在此 userData 下启动过。
    let has_logs = data_dir.join("logs").is_dir();
    let log_note = if has_logs {
        "客户端日志存在，但其中没有明文凭据 —— 该产品线未安装会记录 \
         Authorization 头的扩展（实测 `trae.ai-code-completion` 缺失时必然如此）。"
    } else {
        "客户端日志目录不存在 —— 请先启动一次该客户端并确认已登录。"
    };

    // 主来源（tc 信封）的状态。它才是 Trae Work 唯一可用的来源，所以「在不在、
    // 为什么用不上」必须出现在诊断里，否则用户会把「凭据过期」误判成「没登录」。
    // 只查键名、不解密，读的正是上面那个 `data_dir`，与 `device_note` 口径自洽。
    let envelope_note = if storage_has_key(data_dir, icube::CLOUDIDE_KEY) {
        "iCube 登录态副本键**存在**，但其中的凭据已过期或无法解密 —— \
         请在 Trae 中重新登录后重试。"
    } else {
        "storage.json 中没有 iCube 登录态副本键 —— 该客户端在此数据目录下可能从未登录过。"
    };

    // 设备身份（`icube-dc`）是**另一件事**：客户端首次启动就会写入，从未登录也存在。
    // 早先这里数的是全部 `iCubeAuthInfo://*` 键，于是「只有一个 `icube-dc`」被说成
    // 「该客户端确实已登录」—— 与上面那条 bullet 直接矛盾（真机 `TRAE SOLO` 实测如此）。
    // 现在它只陈述「客户端是否在此目录启动过」，不与登录态混为一谈。
    let device_note = if storage_device_entry_count(data_dir) > 0 {
        "检测到设备身份（`icube-dc`），说明客户端在此数据目录下启动过 —— \
         但**设备身份不代表登录过**，登录态请看上一条。"
    } else {
        "未检测到设备身份（`icube-dc`）—— 该客户端可能从未在此数据目录下启动过。"
    };

    format!(
        "未在【{label}】的数据目录（{}）中找到可用的登录凭据。\n\
         · {envelope_note}\n\
         · {log_note}\n\
         · {device_note}\n\
         请改用「OAuth 网页登录」——它不依赖本地文件，且能获得可自动续期的凭据。",
        data_dir.display()
    )
}

/// `storage.json` 里是否存在指定键（**只看键名，不解密**；读失败返回 `false`）。
///
/// 与 [`storage_device_entry_count`] 同源同风格：诊断专用，
/// 三种退化输入（文件缺失 / JSON 损坏 / 顶层非对象）一律返回 `false`，绝不 panic。
fn storage_has_key(data_dir: &Path, key: &str) -> bool {
    let path = data_dir
        .join("User")
        .join("globalStorage")
        .join("storage.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    value
        .as_object()
        .map(|map| map.contains_key(key))
        .unwrap_or(false)
}

/// 统计 `storage.json` 里 `iCubeAuthInfo://icube-dc:*` 条目数（仅用于诊断，读失败返回 0）。
///
/// 不解析内容：这些值由 iCube 自有格式加密，我们只关心「客户端是否在此目录启动过」。
///
/// **刻意不数** `iCubeAuthInfo://icube.cloudide`（登录态副本）—— 那是另一件事，
/// 由 [`storage_has_key`] 单独回答。两者混在一个计数里，就会出现
/// 「只有一个设备身份」被解读成「已经登录」的错误结论。
fn storage_device_entry_count(data_dir: &Path) -> usize {
    let path = data_dir
        .join("User")
        .join("globalStorage")
        .join("storage.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return 0;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return 0;
    };
    value
        .as_object()
        .map(|map| {
            map.keys()
                .filter(|key| key.starts_with(icube::ICUBE_DC_PREFIX))
                .count()
        })
        .unwrap_or(0)
}

/// 单次日志扫描允许读取的**单个文件**上限。
///
/// 客户端日志可能长到几十 MB（`renderer.log` 实测 400KB～数 MB），
/// 全读会白白吃内存。JWT 只会出现在请求头行里，读前 8MB 足够覆盖；
/// 真超出这一段的极旧日志，其 token 也早已过期。
const LOG_SCAN_MAX_BYTES: u64 = 8 * 1024 * 1024;

/// 单次日志扫描允许检查的**文件数**上限（按修改时间取最新的若干个）。
///
/// Trae 每启动一次就新建一个 `logs/<timestamp>/` 目录，长期使用会累积成百上千个。
/// 只取最近的在语义上也更对：明文 token 越新越可能仍然有效。
const LOG_SCAN_MAX_FILES: usize = 40;

/// 读取文件的前 `max_bytes` 字节（超出部分丢弃，不报错）。
fn read_capped(path: &Path, max_bytes: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    file.take(max_bytes).read_to_end(&mut buf)?;
    Ok(buf)
}

/// 收集客户端日志里「可能含明文凭据」的候选文件，按修改时间倒序、限量。
///
/// ## 为什么必须有这一条来源（实测依据，勿删）
///
/// Trae 1.107.x 起凭据为加密存储，`storage.json` / `state.vscdb` 里已无明文。
/// 而客户端扩展会把出站请求头原样打进自己的日志：
///
/// ```text
/// request: headers: {…,"Authorization":"Cloud-IDE-JWT eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9.…"}
/// ```
///
/// 本机实测 `logs/<ts>/window1/exthost/trae.ai-code-completion/completion.log`
/// 含完整 JWT（同一文件内 6 处）。这是当前唯一稳定的本地明文来源。
///
/// ## 为什么不必排除 `Cache/` 与 `CachedData/`
///
/// 那两个目录里也含 `Cloud-IDE-JWT` 字样，但内容是打包后的 JS 源码
/// （模板串 `` Authorization:`Cloud-IDE-JWT ${e}` ``），后面跟的不是 token。
/// [`scan_jwt_tokens`] 要求 base64url 且至少两个点，这类命中会得到空串被丢弃。
/// 本函数更是只走 `logs/`，根本不进那两个目录。
fn collect_log_candidates(data_dir: &Path) -> Vec<PathBuf> {
    let logs_root = data_dir.join("logs");
    if !logs_root.is_dir() {
        return Vec::new();
    }
    let mut files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    // 手写深度优先：只用 std，不引 walkdir；日志目录层级固定且不深。
    let mut stack = vec![logs_root];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(path);
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if !name.ends_with(".log") {
                continue;
            }
            let modified = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            files.push((path, modified));
        }
    }
    // 新的排前面：同时命中的多个 token 由调用方按 exp 取最新，但先扫新文件
    // 能让「确定性截断」发生在最不可能相关的那一批上。
    files.sort_by_key(|f| std::cmp::Reverse(f.1));
    files.truncate(LOG_SCAN_MAX_FILES);
    files.into_iter().map(|(path, _)| path).collect()
}

/// 从任意文本里扫出所有 `Cloud-IDE-JWT <token>` 形态的字面量（去重，保序）。
///
/// 纯函数，便于单测。token 的字符集按 JWT 规范限定为 base64url 与 `.`，
/// 这样在二进制 SQLite 内容里也不会把相邻的二进制字节吞进来。
pub fn scan_jwt_tokens(text: &str) -> Vec<String> {
    const PREFIX: &str = "Cloud-IDE-JWT ";
    let mut found: Vec<String> = Vec::new();
    let mut cursor = 0usize;
    while let Some(offset) = text[cursor..].find(PREFIX) {
        let start = cursor + offset + PREFIX.len();
        let token: String = text[start..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == '.')
            .collect();
        // JWT 至少是 `header.payload.signature` 三段；过滤掉半截匹配的噪声。
        if token.matches('.').count() >= 2 && !found.contains(&token) {
            found.push(token);
        }
        cursor = start;
    }
    found
}

/// 切换过程中的一步（线上形态 camelCase）。
#[derive(Debug, Clone)]
pub struct SwitchStep {
    /// 阶段标识，例 `precheck` / `stop` / `backup` / `restore` / `launch` / `done` / `fatal`。
    pub stage: &'static str,
    /// 状态：`ok` / `skip` / `fail`。
    pub status: &'static str,
    /// 人可读说明。
    pub message: String,
}

impl SwitchStep {
    /// 构造一步。
    pub fn new(stage: &'static str, status: &'static str, message: impl Into<String>) -> Self {
        Self {
            stage,
            status,
            message: message.into(),
        }
    }

    /// 线上形态。
    pub fn to_json(&self) -> Value {
        json!({
            "stage": self.stage,
            "status": self.status,
            "message": self.message,
            "time": store::now_iso(),
        })
    }
}

/// 切换选项。
#[derive(Debug, Clone, Default)]
pub struct SwitchOptions {
    /// 目标账号。
    pub user_id: String,
    /// 恢复后是否启动客户端。
    pub launch: bool,
    /// 若代理正在运行，启动时注入的端口。
    pub proxy_port: Option<u16>,
    /// 是否在恢复前重置设备标识。
    pub reset_device: bool,
    /// 产品线变体：决定读/写哪条产品线的快照目录与设备标识。
    ///
    /// 用 `#[derive(Default)]` 的零值即可得 `TraeWork`（枚举的 `Default` 实现），
    /// 因此既有的 `SwitchOptions { ..Default::default() }` 调用点不需要显式写这一项。
    pub variant: TraeVariant,
}

/// 切换结果。
#[derive(Debug, Clone, Default)]
pub struct SwitchOutcome {
    /// 是否成功。
    pub success: bool,
    /// 逐步骤记录。
    pub steps: Vec<SwitchStep>,
    /// 失败原因（成功时为 `None`）。
    pub error: Option<String>,
    /// 成功但需要提醒用户的非阻断告警（issue #304：同设备多账号令牌可能被上游吊销）。
    pub warnings: Vec<String>,
}

impl SwitchOutcome {
    /// 线上形态。
    pub fn to_json(&self) -> Value {
        json!({
            "success": self.success,
            "steps": self.steps.iter().map(SwitchStep::to_json).collect::<Vec<_>>(),
            "error": self.error,
            "warnings": self.warnings,
        })
    }
}

/// 快照信息（线上形态，见 [`list_profiles`]）。
#[derive(Debug, Clone)]
pub struct ProfileInfo {
    /// 槽位名（账号 uid，或 `last`）。
    pub slot: String,
    /// 总字节数。
    pub size_bytes: u64,
    /// 文件数。
    pub file_count: u64,
    /// 最近修改时间（`YYYY-MM-DD HH:MM:SS`）。
    pub last_modified: String,
}

impl ProfileInfo {
    /// 线上形态。
    pub fn to_json(&self) -> Value {
        json!({
            "slot": self.slot,
            "sizeBytes": self.size_bytes,
            "fileCount": self.file_count,
            "lastModified": self.last_modified,
            "sizeText": format_size(self.size_bytes),
        })
    }
}

/// 「最近一次切换前保存」的兜底槽位名。
pub const LAST_SLOT: &str = "last";

/// 记录「当前活跃账号 uid」的文件（位于该变体的 `profiles` 目录下）。
fn current_account_file_for(variant: TraeVariant) -> PathBuf {
    paths::profiles_dir_for(variant).join("current_account.txt")
}

/// 读取当前活跃账号 uid（默认变体，兼容壳）。
pub fn current_account() -> Option<String> {
    current_account_for(TraeVariant::default())
}

/// 读取当前活跃账号 uid（按变体分家）。
///
/// 「当前账号」是**每条产品线各自的事实**：Trae Work 与 Trae CN 有各自的客户端数据目录，
/// 可以同时登录不同账号。共用一份会让两条线在 UI 上互相冒充。
pub fn current_account_for(variant: TraeVariant) -> Option<String> {
    std::fs::read_to_string(current_account_file_for(variant))
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

/// 写入当前活跃账号 uid（默认变体，兼容壳）。
pub fn set_current_account(user_id: &str) -> Result<(), String> {
    set_current_account_for(TraeVariant::default(), user_id)
}

/// 写入当前活跃账号 uid（按变体分家）。
pub fn set_current_account_for(variant: TraeVariant, user_id: &str) -> Result<(), String> {
    if !paths::safe_slot_name(user_id) {
        return Err("非法的账号 ID".into());
    }
    store::atomic_write_text(&current_account_file_for(variant), user_id)
}

/// 客户端**此刻实际登录**的账号 uid —— 读客户端 userData，**不读**本应用的记账文件。
///
/// ## 为什么必须有它（用户报障：「TraeWork 登录了还显示未登录」）
///
/// [`current_account_for`] 读的是 `current_account.txt`，那是**本应用自己的记账**，
/// 全仓只有两条写入路径（[`switch_to_for`] 切换成功、[`save_current_login_for`] 保存登录态）。
/// 于是凡登录动作不经过这两条路 —— 用户在客户端里自己登录、或在应用里点
/// 「OAuth 网页登录」（`oauth::perform_login` **只落账号库**，不碰客户端）——
/// 展示端就只能看到「未登录」，**哪怕客户端明明登着人**。
///
/// 真机现场（2026-09-24）：CN 客户端 `storage.json` 有 `iCubeAuthInfo://icube.cloudide`、
/// `checkin_accounts.json` 里也有同一账号（JackDev），而 `profiles/current_account.txt`
/// **不存在** —— 状态条因此报「未登录」。
///
/// ## 目录选择与**导入侧**同源
///
/// 走 [`icube::login_state_dir_for`]（「登录态在哪个候选目录里」），与
/// [`import_local_login_for`] 同源。⚠️ **不是** [`snapshot_data_dir_for`]：那个是
/// **写**侧来源（首个存在的候选），在「登录态不在首个候选里」的机器上会读空
/// （本机就是：`TRAE SOLO CN` 有登录态）。
///
/// ## 只认 iCube 信封，**不走明文兜底**
///
/// [`local_login_from_dir`] 在「该目录没有信封**键**」时会去扫 `logs/` 里的明文 ——
/// 那是**跨账号留存**的，正是 R6 收口要防的东西。用于**展示**会直接产生谎报：
/// 客户端其实没登录，却因为上一账号的 token 还躺在日志里而被报成「已登录: 那个人」。
/// 故本函数只读客户端自己写下的登录态副本（信封）。
///
/// ## 刻意**不判过期**
///
/// token 过期 ≠ 客户端没登录着这个人（客户端会自己续期；`expiredAt` 只影响**续期**路径）。
/// 判过期会把「登录着、token 刚过期」错报成「未登录」—— 与本次要修的症状同类。
/// 反例见 `overview_reports_the_client_login_even_without_a_bookkeeping_file` 的姊妹用例。
///
/// 读不到（没装 / 没启动过 / 没登录 / 信封解不开）一律 `None`，由调用方决定回落 ——
/// 本函数**不报错**：状态条少一个账号，远好过整页报错。
///
/// `pub(crate)`：模型清单（[`super::model_list`]）也要用「客户端此刻登录的 uid」
/// 来在多份缓存之间选对那一份，且必须与它读取的目录**同源**。
pub(crate) fn client_login_uid_for(variant: TraeVariant) -> Option<String> {
    client_login_uid_in(&icube::login_state_dir_for(variant)?, variant)
}

/// 从**指定目录**读客户端此刻实际登录的账号（回落链与 [`client_login_uid_for`] **同序**）。
///
/// 存在的理由：`client_login_uid_for` 取的是**最近活跃**目录，而备份 / 恢复用的是
/// **写侧**目录（`snapshot_data_dir_for`）—— 真机上两者可以是不同目录（本仓踩过多次）。
/// 凡「读到的账号」要与「将要写的那个目录」配套时，必须用本函数，不能借道活跃目录。
pub(crate) fn client_login_uid_in(dir: &Path, variant: TraeVariant) -> Option<String> {
    let info = icube::cloudide_auth_info_from_dir(dir, variant).ok()?;
    // `userId` 直接取（信封自己写的，比解 JWT 更直接）；缺失时才解 token。
    info.user_id
        .filter(|uid| !uid.is_empty())
        .or_else(|| jwt::user_id_of(&jwt::authorization_header(&info.token)))
}

/// 人类可读的文件大小。
pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let bytes_f = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes_f < MB {
        format!("{:.1} KB", bytes_f / KB)
    } else if bytes_f < GB {
        format!("{:.1} MB", bytes_f / MB)
    } else {
        format!("{:.2} GB", bytes_f / GB)
    }
}

/// 递归统计目录的字节数与文件数。
fn dir_stats(path: &Path) -> (u64, u64) {
    let mut size = 0u64;
    let mut count = 0u64;
    let Ok(entries) = std::fs::read_dir(path) else {
        return (0, 0);
    };
    for entry in entries.flatten() {
        let child = entry.path();
        if child.is_dir() {
            let (child_size, child_count) = dir_stats(&child);
            size += child_size;
            count += child_count;
        } else {
            size += entry.metadata().map(|meta| meta.len()).unwrap_or(0);
            count += 1;
        }
    }
    (size, count)
}

/// 列出所有已保存的登录态快照，按最后修改时间倒序（默认变体，兼容壳）。
pub fn list_profiles() -> Vec<ProfileInfo> {
    list_profiles_for(TraeVariant::default())
}

/// 列出所有已保存的登录态快照，按最后修改时间倒序（按变体分家）。
pub fn list_profiles_for(variant: TraeVariant) -> Vec<ProfileInfo> {
    let dir = paths::profiles_dir_for(variant);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out: Vec<ProfileInfo> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| {
            let (size_bytes, file_count) = dir_stats(&entry.path());
            let last_modified = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .map(|time| {
                    let datetime: chrono::DateTime<chrono::Local> = time.into();
                    datetime.format("%Y-%m-%d %H:%M:%S").to_string()
                })
                .unwrap_or_else(|| "-".into());
            ProfileInfo {
                slot: entry.file_name().to_string_lossy().to_string(),
                size_bytes,
                file_count,
                last_modified,
            }
        })
        .collect();
    out.sort_by(|a, b| b.last_modified.cmp(&a.last_modified));
    out
}

/// 递归复制文件或目录。
///
/// `overwrite_dir` 为 `true` 时，若目标目录已存在会先整体删除再复制
/// （用于 `aha/` / `Network/` 这类「目录即身份」的数据：合并会留下目标账号的
/// 残留凭据，导致切换后仍是旧账号）。
fn copy_entry(source: &Path, target: &Path, kind: EntryKind) -> Result<u64, String> {
    match kind {
        EntryKind::File => {
            if !source.is_file() {
                return Ok(0);
            }
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
            }
            std::fs::copy(source, target).map_err(|e| {
                format!(
                    "复制 {} -> {} 失败: {e}",
                    source.display(),
                    target.display()
                )
            })?;
            Ok(1)
        }
        EntryKind::Dir => {
            if !source.is_dir() {
                return Ok(0);
            }
            if target.exists() {
                std::fs::remove_dir_all(target)
                    .map_err(|e| format!("清理目标目录 {} 失败: {e}", target.display()))?;
            }
            copy_dir_recursive(source, target)
        }
    }
}

/// 递归复制目录，返回复制的文件数。
///
/// `pub(crate)` 而不是私有：`snapshot_migrate` 也要用它（把遗留程序线的快照槽位
/// 搬进合并版槽位）。**刻意只有这一份实现** —— 再写一个「差不多的」递归复制，
/// 迟早出现「备份时跳过锁文件、搬运时却整目录失败」这类分叉。
pub(crate) fn copy_dir_recursive(source: &Path, target: &Path) -> Result<u64, String> {
    std::fs::create_dir_all(target).map_err(|e| format!("创建目录失败: {e}"))?;
    let mut copied = 0u64;
    for entry in std::fs::read_dir(source)
        .map_err(|e| format!("读取目录 {} 失败: {e}", source.display()))?
        .flatten()
    {
        let child_source = entry.path();
        let child_target = target.join(entry.file_name());
        if child_source.is_dir() {
            copied += copy_dir_recursive(&child_source, &child_target)?;
        } else {
            // 单个文件复制失败不中断整体：Trae 运行中会锁住某些 db 文件，
            // 为一个大体无关紧要的附属文件放弃整次快照得不偿失。
            if std::fs::copy(&child_source, &child_target).is_ok() {
                copied += 1;
            }
        }
    }
    Ok(copied)
}

/// 快照类操作（备份 / 恢复 / 保存守卫 / 恢复后复核）读取的**唯一取值点**。
///
/// ## 为什么必须唯一取值点（I-4 同源不变式）
///
/// 不变式：**校验的输入必须取自被校验操作将要作用的那个对象。**
/// 快照类操作的作用对象是「客户端 userData 目录」——`backup_to_slot_for` 从它复制、
/// `restore_from_slot_for` 向它写入、`ensure_save_target_matches_client` 从它取证。
/// 它们必须指向**同一个目录**。
///
/// 本模块有**两个**语义不同的目录选择器，同一台机器上可能给出不同目录：
///
/// | 选择器 | 语义 |
/// |:--|:--|
/// | [`platform::select_data_dir_for`] | 该变体候选里**最近活跃**的那个（**读 / 展示侧**） |
/// | [`platform::detect_data_dir_for`] | 该变体**首个存在**的候选（**写侧来源**） |
///
/// 若调用点各自去调选择器，任一处被换成另一个（例如 `select_data_dir_for`）
/// 都会产生「**校验读了 A、操作改了 B**」，且表现是**静默**的：守卫在真机上等于不存在
/// （假阴性），或复核把正常切换误报成失败（读错目录）。改动是局部的，评审时看不出来。
///
/// 收敛到这一个函数后，调用点只表达「我要快照目录」，
/// **选择器策略的变更只需改这一处**。调用点**不得**再各自调用 `detect_data_dir_for`。
///
/// ## 写侧的存在性判定必须**对称**（R3 附带）
///
/// 本函数只负责「取路径」，是否要求目录存在由**调用方显式声明**。但「写侧」的两个
/// 调用点（[`backup_to_slot_for`] 的源、[`switch_account`] 与 [`restore_from_slot_for`]
/// 的目标）**必须用同一个判定** —— 都要求 `is_dir()`：
///
/// - 若只有 backup 要求存在、restore 不要求，则 [`platform::detect_data_dir_for`] 在
///   「候选都不存在」时回落的**展示值** `names[0]` 会被 restore 的 `create_dir_all`
///   **凭空造出来**（本机形态就是造 `TRAE SOLO CN`），症状是「切换成功但账号没变」；
/// - 对称之后，这种情况会**明确报错**（「无法定位 Trae 客户端数据目录」），
///   而不是静默写进一个用户根本没在用的目录。
///
/// 把 `.filter(|dir| dir.is_dir())` 留在调用点，是为了让「谁要求存在」在代码里一眼可见，
/// 而不是被取值点悄悄统一掉。
///
/// ## 取值点唯一 ≠ 构造同源：切换链还要**显式传值**
///
/// 把取值点收敛到一处，只消除了「同一份逻辑里两处各自取目录」；**同一份值**仍可能
/// 被取两次而只是**今天恰好相等**（「**约定同源**」）。[`switch_account`] 的
/// 「恢复 → 复核」链要求更强：目录算**一次**，由调用方把**同一个值**分别交给
/// 写入（[`restore_from_slot_in_dir`]）与复核（[`verify_restored_login_in`]）
/// —— 即「**构造同源**」，两者**在类型层面**是同一个值、无法分叉。
/// 复核**不得**自行再调本函数。
fn snapshot_data_dir_for(variant: TraeVariant) -> Option<PathBuf> {
    platform::detect_data_dir_for(variant)
}

/// 把客户端当前的登录态复制到指定槽位（默认变体，兼容壳）。
pub fn backup_to_slot(slot: &str) -> Result<u64, String> {
    backup_to_slot_for(TraeVariant::default(), slot)
}

/// 把客户端当前的登录态复制到指定槽位（按变体分家）。
///
/// 返回复制的文件数。客户端 userData 目录不存在时返回 `Err`——
/// 这通常意味着 Trae 从未启动过，继续「备份」只会产出一个空快照，
/// 让用户以为已经存过。
pub fn backup_to_slot_for(variant: TraeVariant, slot: &str) -> Result<u64, String> {
    if !paths::safe_slot_name(slot) {
        return Err(format!("非法的槽位名: {slot}"));
    }
    // 快照源目录：唯一取值点。**要求存在**（不存在时下面的 `ok_or` 给出可操作提示）。
    let source_root = snapshot_data_dir_for(variant)
        .filter(|dir| dir.is_dir())
        .ok_or("未找到 Trae 客户端数据目录，请先启动一次 Trae 并登录")?;
    let target_root = paths::profiles_dir_for(variant).join(slot);

    let mut copied = 0u64;
    for entry in CORE_ENTRIES {
        copied += copy_entry(
            &entry.resolve(&source_root),
            &entry.resolve(&target_root),
            entry.kind,
        )?;
    }
    if copied == 0 {
        return Err("未找到任何登录态文件，请确认已在 Trae 中登录".into());
    }
    // ★ issue #239 第 2 条：**写完当场自检**。
    //
    // 快照是「切到该账号时要回灌的登录态」，写完解不开就等于存了一份废票 ——
    // 而且发现得越晚越糟：客户端目录里此刻往往还有能用的历史信封可回捞，
    // 等用户切换失败再回头找，那份现场可能已经被覆盖了。
    //
    // `LAST_SLOT`（回滚槽）豁免：它的语义是「切换前的**现场**」，客户端未登录时
    // 也必须照存不误，否则回滚能力就没了。对它只告警不失败 —— 调用方
    // （`switch_account` 第 2 步）本来就把这一步当 `skip` 处理。
    if slot != LAST_SLOT {
        if let Err(reason) = assert_snapshot_envelope_readable(&target_root, variant) {
            return Err(format!(
                "该账号的登录态快照已写出，但其中的 iCube 信封无法解密 —— \
                 切过去客户端会停在登录页，故未保存。{reason}"
            ));
        }
    }
    store::atomic_write_text(&target_root.join(".source"), &source_root.to_string_lossy())?;
    Ok(copied)
}

/// 快照里的 cloudide 信封必须**能被我们解开**（写完自检 / 切换前预检查共用）。
///
/// 只看「键在不在」还不够 —— 键在但解不开正是 #239 的现场形态。
/// 键不在时返回 `Ok(())`：那是「该目录没登录过」，不是坏快照。
fn assert_snapshot_envelope_readable(
    snapshot_dir: &Path,
    variant: TraeVariant,
) -> Result<(), String> {
    match icube::cloudide_auth_info_from_dir(snapshot_dir, variant) {
        Ok(_) => Ok(()),
        Err(error) if has_cloudide_envelope(snapshot_dir) => Err(format!(
            "（{}）请在 Trae 客户端里重新登录并重新保存该账号的登录态。",
            error.user_message(variant)
        )),
        Err(_) => Ok(()),
    }
}

/// 客户端**当前**登录态是否结构完整。
///
/// ## 判据（2026-09-29 真机实测）
///
/// | 状态 | `cloudide` 明文键数 | `iCubeServerData` |
/// |:---|:---|:---|
/// | 完整（客户端自己登录后写的） | 9 | **在** |
/// | 被外部写坏的 | 7 | **不在**（客户端把整份判为无效后删掉了它） |
///
/// 判据取「服务端下发的那份缓存在不在」，而不是「键数」—— 键数会随客户端版本变。
/// 读不到 / 解不开 / 缺键一律返回 `false`：**宁可少写一次槽位，也不要把坏状态灌进去**。
///
/// ## 为什么必须有这条（第二次报障的根因）
///
/// 切换流程的第 2/3 步会把「客户端当前状态」写进**槽位**（`last` 与「当前账号自己的槽位」），
/// 而这两处写入都是**覆盖**式的。一份**坏的**当前状态因此会被流程**持续回灌**：
/// 它自报的 uid 与槽位名一致，`ensure_save_target_matches_client` 那条守卫**看不出问题**
/// —— 守卫查的是「是不是同一个账号」，不是「这份状态完不完整」。
///
/// 后果（2026-09-29 12:01 实测）：客户端被写坏后自报 `uid=Jackey`，第 3 步就把这份坏状态
/// 写回 `profiles/1189017012674171`；用户再切到 Jackey，恢复出来的就是它 ⇒ **又变成未登录**。
/// 而且 `last`（回滚兜底）同样被它覆盖 ⇒ 回滚能力一起消失。
fn client_state_looks_complete(dir: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(icube::storage_path_in_dir(dir)) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    value.get(icube::CLOUDIDE_KEY).is_some() && value.get(icube::SERVER_DATA_KEY).is_some()
}

/// 写前留档保留份数（见 [`backup_storage_before_write`]）。
const STORAGE_BACKUP_KEEP: usize = 20;

/// 写客户端登录态**之前**，把 `storage.json` 留一份带时间戳的档（**只增不改**）。
///
/// ## 为什么不能只靠 `last` 槽位（2026-09-29 事故的根因之一）
///
/// `last` 每切一次就被 [`backup_to_slot_for`] **整体覆盖** —— 它是「上一次的状态」，
/// 不是「历史」。事故当天，唯一一份原始 `cloudide`（含**服务端下发**的 `account` 富对象）
/// 就是这么没的：当前状态一旦被写坏，`last` 也跟着变成坏的，**再没有可回退的副本**，
/// 只能靠账号库里的 JWT 重建一份**残缺**的登录态。
///
/// 本函数提供那个缺失的「只增不改的载体」：按 UTC 时间戳命名，**永不覆盖**。
///
/// ## 形态与保留策略
///
/// `trae/backups/storage/<变体>/<UTC 时间戳>.json`。文件名带毫秒 ⇒ 同一秒内两次调用
/// 也不会互相覆盖。只保留最近 [`STORAGE_BACKUP_KEEP`] 份（文件名即时间戳，字典序 = 时间序）。
///
/// ## 失败**不阻断**写入
///
/// 与 `region_migrate::write_backup` 同一取舍：磁盘满 / 权限异常时留档失败，
/// 不该让用户连账号都切不了。但**调用方必须把失败报出来**（`warning` 步），不许静默。
pub fn backup_storage_before_write(dir: &Path, variant: TraeVariant) -> Result<String, String> {
    let source = icube::storage_path_in_dir(dir);
    if !source.is_file() {
        return Err(format!("客户端还没有 storage.json：{}", source.display()));
    }
    let dest_dir = paths::trae_dir()
        .join("backups")
        .join("storage")
        .join(variant.as_str());
    std::fs::create_dir_all(&dest_dir).map_err(|e| format!("创建留档目录失败：{e}"))?;
    let stamp = chrono::Utc::now()
        .format("%Y-%m-%dT%H-%M-%S-%3fZ")
        .to_string();
    // 同一毫秒内的两次调用也不能互相覆盖 —— 「只增不改」这条不能靠时钟精度来保证。
    let mut dest = dest_dir.join(format!("{stamp}.json"));
    let mut suffix = 2;
    while dest.exists() {
        dest = dest_dir.join(format!("{stamp}-{suffix}.json"));
        suffix += 1;
    }
    std::fs::copy(&source, &dest).map_err(|e| format!("留档失败：{e}"))?;
    prune_storage_backups(&dest_dir, STORAGE_BACKUP_KEEP)?;
    Ok(dest.to_string_lossy().to_string())
}

/// 只保留最近 `keep` 份留档。抽出来是为了能用一个小的 `keep` 直接测「只增不改 + 有上限」。
fn prune_storage_backups(dir: &Path, keep: usize) -> Result<(), String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map_err(|e| format!("读留档目录失败：{e}"))?
        .flatten()
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .filter(|name| name.ends_with(".json"))
        .collect();
    if names.len() <= keep {
        return Ok(());
    }
    names.sort();
    for stale in &names[..names.len() - keep] {
        let _ = std::fs::remove_file(dir.join(stale));
    }
    Ok(())
}

/// 把指定槽位的快照恢复到客户端（默认变体，兼容壳）。
pub fn restore_from_slot(slot: &str) -> Result<u64, String> {
    restore_from_slot_for(TraeVariant::default(), slot)
}

/// 把指定槽位的快照恢复到客户端（按变体分家）。
///
/// 返回恢复的文件数。槽位不存在时报错，而不是「静默成功」——
/// 切换流程据此判定失败并停下，避免留下「关掉了客户端但没恢复」的中间态。
///
/// ## 两步，顺序不可颠倒
///
/// 1. **先清「清单外的凭据来源」**（[`RESTORE_PURGE_RELATIVES`]）；
/// 2. **再用快照覆盖「清单内条目」**（[`CORE_ENTRIES`]）。
///
/// 先清后覆盖有两个理由：一是覆盖期间旧日志/旧 WAL 不应与新库并存；
/// 二是将来若有条目同时出现在两份清单里，**快照内容应当胜出**。
/// 不变式的完整说明见 [`CORE_ENTRIES`]。
pub fn restore_from_slot_for(variant: TraeVariant, slot: &str) -> Result<u64, String> {
    // 目标目录取「快照类操作的唯一取值点」，并要求**存在** —— 与 `backup_to_slot_for`
    // 用**同一个存在性判定**（见 `snapshot_data_dir_for` 的「写侧判定必须对称」一节）。
    // 目录不存在时明确报错，而不是把它 `create_dir_all` 出来：
    // 凭空造出 `names[0]`（本机形态就是造 `TRAE SOLO CN`）会让「切换成功但账号没变」。
    let target_root = snapshot_data_dir_for(variant)
        .filter(|dir| dir.is_dir())
        .ok_or("无法定位 Trae 客户端数据目录")?;
    restore_from_slot_in_dir(&target_root, variant, slot)
}

/// 把指定槽位的快照恢复到**指定目标目录**（显式目录；构造同源）。
///
/// ## 与 [`restore_from_slot_for`] 的关系
///
/// 后者是「取目录 + 委托本函数」的薄封装（公开签名与行为均不变）。本函数把目标目录
/// 变成**显式入参**，使调用方能把它**同一个值**同时交给「写入」与「复核」，
/// 而不是让两边各自再推导一次。
///
/// ## 为什么必须是显式入参（I-4 同源不变式）
///
/// 不变式：**校验的输入必须取自被校验操作将要作用的那个对象。**
/// 恢复后的复核要读「刚被写入的那个目录」；若复核自己去调一次取值点，
/// 就只是「**约定同源**」——两次调用**今天恰好同值**，一旦取值点被改成依赖
/// 运行时状态（活跃度、环境变量等），写入与复核就会**静默分叉**：
/// 复核读到另一个目录，把正常切换误报成失败（或反过来盖章）。
/// 显式传参是「**构造同源**」：两者**在类型层面**就是同一个值，无法分叉。
///
/// ## 行为
///
/// 与原先的 [`restore_from_slot_for`] 函数体逐条一致，只把目标目录的来源换成入参：
/// 先校验槽位名 → 确认快照存在 → `create_dir_all(target_root)` → 清「清单外的凭据来源」
/// → 覆盖清单内条目 → 清单实例锁 → 失败项写日志。
fn restore_from_slot_in_dir(
    target_root: &Path,
    variant: TraeVariant,
    slot: &str,
) -> Result<u64, String> {
    if !paths::safe_slot_name(slot) {
        return Err(format!("非法的槽位名: {slot}"));
    }
    let source_root = paths::profiles_dir_for(variant).join(slot);
    if !source_root.is_dir() {
        return Err(format!("槽位 {slot} 的登录态快照不存在"));
    }
    std::fs::create_dir_all(target_root).map_err(|e| format!("创建客户端数据目录失败: {e}"))?;

    let unpurged = purge_restore_relatives(target_root);

    let mut restored = 0u64;
    for entry in CORE_ENTRIES {
        restored += copy_entry(
            &entry.resolve(&source_root),
            &entry.resolve(target_root),
            entry.kind,
        )?;
    }

    // 客户端单实例锁残留会让下次启动直接退出（Electron 常见困局），
    // 恢复后一并清掉，代价极小。
    let _ = std::fs::remove_file(target_root.join("code.lock"));

    // 不变式被破坏时必须留痕（不阻断切换，理由见 `purge_restore_relatives`）。
    if !unpurged.is_empty() {
        store::append_log(
            &paths::switcher_log_file_for(variant),
            &format!(
                "恢复快照时未能清除 {} 项「清单外的凭据来源」：{}。\
                 这些来源可能仍残留上一账号的内容，下次切换前请先关闭客户端再试",
                unpurged.len(),
                unpurged.join("、")
            ),
        );
    }

    Ok(restored)
}

/// 清除 [`RESTORE_PURGE_RELATIVES`] 列出的「清单外的凭据来源」。
///
/// 返回**未能清除**的项（`"<相对路径>（<原因>）"`），全部清干净时返回空表。
///
/// ## 为什么是「尽力而为」而不是硬失败
///
/// Windows 上 `taskkill /F` 之后文件句柄不一定立刻释放（`platform::kill_client_for`
/// 的 Windows 分支不会等待），此时删 `logs/` 下的个别文件会失败。
/// 让整次切换因此失败**比残留一份日志更糟**：用户会卡在「切不了」，
/// 而且没有任何替代路径（恢复已经被拒绝，客户端也已经被关掉了）。
///
/// 但**不静默**：调用方把失败项写进 `switcher.log`，
/// 使「不变式被破坏」这件事始终有人知道。
/// 这与本模块既有的取舍一致（见 [`copy_dir_recursive`] 对单文件失败的容忍）。
fn purge_restore_relatives(target_root: &Path) -> Vec<String> {
    let mut failed = Vec::new();
    for relative in RESTORE_PURGE_RELATIVES {
        let path = relative
            .split('/')
            .fold(target_root.to_path_buf(), |acc, part| acc.join(part));
        // 不存在 ⇒ 不变式已满足，静默跳过（不是错误）。
        let result = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else if path.is_file() {
            std::fs::remove_file(&path)
        } else {
            continue;
        };
        if let Err(error) = result {
            failed.push(format!("{relative}（{error}）"));
        }
    }
    failed
}

/// 删除指定槽位的快照（默认变体，兼容壳）。
pub fn delete_slot(slot: &str) -> Result<(), String> {
    delete_slot_for(TraeVariant::default(), slot)
}

/// 删除指定槽位的快照（按变体分家）。
///
/// 槽位不存在视为成功（幂等）：删除是「让状态变成不存在」，重复执行语义相同。
pub fn delete_slot_for(variant: TraeVariant, slot: &str) -> Result<(), String> {
    if !paths::safe_slot_name(slot) {
        return Err(format!("非法的槽位名: {slot}"));
    }
    let dir = paths::profiles_dir_for(variant).join(slot);
    if !dir.exists() {
        return Ok(());
    }
    std::fs::remove_dir_all(&dir).map_err(|e| format!("删除快照失败: {e}"))
}

/// 预检查失败（目标快照不存在）时的**可操作**原因。
///
/// ## 为什么必须分两支（2026-09-29 用户报障现场）
///
/// 「快照不存在」有**两种成因**，下一步动作完全不同，一句话盖不住：
///
/// | 成因 | 事实 | 用户该做什么 |
/// |:---|:---|:---|
/// | 客户端数据目录在，只是这个账号没存过 | `profiles*/<uid>` 缺失 | 去点「保存登录态」 |
/// | 客户端数据目录**不在**（多半是从没启动过） | `%APPDATA%\<客户端>` 缺失 | **保存也做不到**，得先启动客户端并登录 |
///
/// 第二支若仍说「请先保存该账号的登录态」，就是个**死循环** —— 用户照着做，
/// 得到的下一句是「未找到 Trae 客户端数据目录」，永远切不成功。报障原文即：
/// 「切换成功（提示）但程序没打开、标记也没变」。
///
/// ## 判据必须由调用方从**写侧唯一取值点**算出来
///
/// `can_save` 只能由 [`snapshot_data_dir_for`]（**写侧**来源，与 [`backup_to_slot_for`]
/// 的源、[`switch_account`] step 6 的恢复目标**同一个函数**）加 `is_dir()` 得出。
/// **不得**用 [`platform::select_data_dir_for`]（读 / 展示侧、按活跃度）：它在
/// 「一个变体多个候选目录」的机器上会给出另一个目录，把「能保存」误判成「不能保存」
/// —— 那是同一类错误的镜像（见 `ensure_save_target_matches_client` 的 P0 记录）。
///
/// ## 第二支复用 [`platform::data_dir_missing_reason`]，不另拼一套说法
///
/// 那个函数已经在「导入 / OAuth 前置」两条路径上回答「为什么读不到数据目录」，
/// 且能区分「装了但从未启动」与「真的没装」。这里再写一句，迟早出现
/// 「一处说没装、另一处说没启动」的自相矛盾。
fn missing_snapshot_reason(variant: TraeVariant, target: &str, can_save: bool) -> String {
    let base = if can_save {
        format!("账号 {target} 的登录态快照不存在，请先保存该账号的登录态")
    } else {
        format!(
            "账号 {target} 的登录态快照不存在，且现在也无法保存 —— {}",
            platform::data_dir_missing_reason(variant)
        )
    };
    // ★ issue #152：把「快照**实际**在哪一格」直接写进文案。
    //
    // 报告原文（macOS 国内版）：「说什么登陆态快照不存在，请先保存该账号的登陆态」——
    // 而用户早就存过。这类现场靠猜是猜不出来的：快照可能在**历史池**（合并前存的，
    // 见 [`super::snapshot_migrate`]）、也可能属于**另一个区域**（国内版账号被建到国际版）。
    // 把磁盘上的真实位置报出来，下一次报告就能一次定死，而不是再来一轮问答。
    let elsewhere = snapshot_locations_for(target);
    if !elsewhere.is_empty() {
        return format!(
            "{base}（该账号的快照实际在：{} —— 可能属于另一条产品线/另一个区域，切到对应区域再试）",
            elsewhere
                .iter()
                .map(|dir| dir.display().to_string())
                .collect::<Vec<_>>()
                .join("、")
        );
    }
    /* ★ issue #152 第二轮（报障截图复现）：**合并池与历史池都查过、确实没有**时，光说
       「请先保存」会让人对着同一个按钮反复点 —— 因为他以为自己早就存过了。

       这里补三件他真正缺的信息：
       ① 保存拷的是**客户端此刻**的登录态，不是账号库里的凭据（这是最容易误解的一步）；
       ② 我们把哪些池都查过了（否则「找不到」像是工具没找对地方）；
       ③ 客户端此刻登着的账号是谁（若那个账号已有快照 ⇒ 说明之前存给了另一个号）。
    */
    if !can_save {
        return base;
    }
    let mut message = format!(
        "{base}（合并池与历史池里都没有它的快照）。\
         注意「保存登录态」拷的是**客户端此刻**的登录态：需要先把 {target} 登录到 Trae 客户端里，再点保存"
    );
    if let Some(current) = client_login_uid_for(variant) {
        if current != target {
            message.push_str(&format!("；客户端此刻登录的是 {current}"));
        }
    }
    let searched = paths::profile_dirs_for_region(variant.region(), target);
    if !searched.is_empty() {
        message.push_str(&format!(
            "。已查过的池：{}",
            searched
                .iter()
                .map(|dir| dir.display().to_string())
                .collect::<Vec<_>>()
                .join("、")
        ));
    }
    message
}

/// 这个账号的快照**实际**躺在哪些池里（跨区域、含历史池）—— **只用于诊断文案**。
///
/// 返回空 ≠ 错误：那正是「真的没存过」的形态。判据只看目录是否存在，
/// 不读任何文件、不改任何东西。
fn snapshot_locations_for(user_id: &str) -> Vec<PathBuf> {
    use crate::modules::trae::region::TraeRegion;
    let mut out: Vec<PathBuf> = Vec::new();
    for region in [TraeRegion::Cn, TraeRegion::Global] {
        for dir in paths::profile_dirs_for_region(region, user_id) {
            if dir.is_dir() && !out.contains(&dir) {
                out.push(dir);
            }
        }
    }
    out
}

/// 切换失败后的**回滚**：把 `last` 槽（切换前的现场）恢复回客户端，并把客户端拉回来。
///
/// ## 为什么必须有
///
/// 没有它，一次「恢复动作成功、但恢复进去的内容不对」的切换会把用户**留在坏状态**里
/// （客户端未登录），而 `last` 槽里明明躺着切换前那份好的。用户看到的就只是
/// 「切了个寂寞」—— 既没换成，还回不去了。
///
/// 同类实现的「恢复后校验回滚」正是这一步，它的注释写得很直白：恢复后 0 项、
/// 或关键文件缺失 ⇒ 判定快照无效 ⇒ **从 `last` 回滚到切换前状态并重启客户端**，
/// 再报 fatal 说明原因。
///
/// ## 失败不再递归
///
/// 回滚本身失败时**只把原因并进报错**，不再尝试第二次回滚 —— 把一个失败变成一串失败
/// 只会让用户更难判断该做什么。
///
/// ## 返回
///
/// `(步骤列表, None)` = 回滚成功（或客户端已拉回）；
/// `(步骤列表, Some(原因))` = 回滚失败，调用方应把它并进 fatal。
///
/// 刻意**返回步骤而不是直接 emit**：调用点的 `emit` 闭包已经可变借用了 `on_step`，
/// 再传一个 `&mut dyn FnMut` 进去会撞两次可变借用。返回步骤让调用方按原样 emit，
/// 既绕开借用冲突，也保证步骤顺序仍由调用方一处决定。
fn rollback_after_failed_switch(
    restore_dir: &Path,
    variant: TraeVariant,
    launch: bool,
) -> (Vec<SwitchStep>, Option<String>) {
    let mut steps = Vec::new();

    match restore_from_slot_in_dir(restore_dir, variant, LAST_SLOT) {
        Ok(count) => steps.push(SwitchStep::new(
            "rollback",
            "ok",
            format!("已回滚到切换前的状态（{count} 个文件）"),
        )),
        Err(error) => {
            let message = format!("回滚到切换前状态也失败了: {error}");
            steps.push(SwitchStep::new("rollback", "fail", message.clone()));
            return (steps, Some(message));
        }
    }

    // 回滚的目的是「当作没切过」⇒ 客户端该是开着的。切换流程在关客户端那一步已经把它
    // 关了，这里必须拉回来，否则用户会面对一个「没切换成功、客户端还关了」的界面。
    if launch {
        match platform::detect_install_for(variant).exe {
            Some(exe) => {
                if let Err(error) = platform::launch_client_for(variant, &exe, None) {
                    steps.push(SwitchStep::new(
                        "rollback",
                        "skip",
                        format!("已回滚，但重新启动客户端失败: {error}"),
                    ));
                }
            }
            None => steps.push(SwitchStep::new(
                "rollback",
                "skip",
                "已回滚，但找不到客户端可执行文件，未能重新启动",
            )),
        }
    }
    (steps, None)
}

/// 执行一次完整的账号切换。
///
/// 流程（**顺序不可调整**，见模块头注释）：
/// ① 预检查目标快照 → ③ **关闭客户端** → ④ 保存当前到 `last` →
/// ④b（已知 uid 时）保存当前到其槽位 → ⑥ 恢复目标快照 → ⑥b 写前留档 →
/// ⑥.5 复核 → ⑥.8（可选）重置设备标识 → ⑦（可选）启动客户端。
///
/// ★ 设备标识重置（⑥.8）必须在恢复快照**之后**：快照自带 `machineid` / `aha` /
/// `storage.json` 遥测键，放在恢复前会被快照原样盖回（issue #304）。
///
/// ## ★★ ③ 必须在 ④/④b **之前**（2026-09-29 对照参考实现修正）
///
/// 备份是**文件拷贝**，而客户端运行时会**独占锁定**若干登录态文件
/// （`Network/Cookies`、`Local Storage/leveldb`、`state.vscdb` 的 WAL…）。
/// 在锁下拷贝只有两种结局：**报错**，或者更糟——**拿到陈旧内容却「看起来成功」**。
/// 两种情况都会产出一份**坏快照**，恢复后的症状是「切换后客户端变成未登录」。
///
/// 本函数原先正是「先备份后关客户端」（第 2/3 步在第 5 步之前），已按参考实现的
/// `switch_flow` 顺序（先 `stop_app` 再 `backup_current`）改正。
/// ⚠️ `save_current_login_for`（「保存登录态」按钮）**仍然是旧顺序**——它需要在
/// 关客户端之前先具备「优雅关闭」（否则强杀会丢用户未保存的编辑器状态），
/// 而那一步尚未实现。见该函数的说明。
pub fn switch_account<F>(options: &SwitchOptions, mut on_step: F) -> SwitchOutcome
where
    F: FnMut(&SwitchStep),
{
    let variant = options.variant;
    let mut outcome = SwitchOutcome::default();
    let mut emit = |outcome: &mut SwitchOutcome, step: SwitchStep| {
        on_step(&step);
        outcome.steps.push(step);
    };

    let target = options.user_id.trim().to_string();
    if !paths::safe_slot_name(&target) {
        let step = SwitchStep::new("fatal", "fail", format!("非法的账号 ID: {target}"));
        emit(&mut outcome, step);
        outcome.error = Some("非法的账号 ID".into());
        return outcome;
    }

    // 1. 预检查：目标快照必须存在，否则后面的「关闭客户端」会造成一个无法恢复的中间态。
    //
    // ★ 失败原因**分两支**，且判据与 step 6 的恢复目标**同源**（同一个
    //   `snapshot_data_dir_for` + `is_dir`）—— 见 [`missing_snapshot_reason`]。
    //
    // ★★ 这里**曾经**还有第二条路：目标账号没有快照时，用账号库里的凭据合成一份
    //    登录态**直接写进客户端**（`materialize_login_in_dir`），想做到「与 WorkBuddy
    //    的切换＝写认证文件同形」。**2026-09-29 真机实测后整条移除**：
    //    客户端的登录态不是「一个 token」，`cloudide` 明文里还有服务端下发的
    //    `account` 富对象与 `iCubeServerData` 缓存（账号库里没有、也造不出来）。
    //    客户端读到缺 `iCubeServerData` 的 `cloudide` 后**把整份登录态判为无效并清掉**
    //    ⇒ 用户的两个客户端双双变成未登录。实测取证与结论见
    //    `docs/history/trae-login-materialize-probe-2026-09-29.md`。
    // ★ issue #152：目标槽位不在**合并池**时，先补搬一次历史池再判。
    //
    // 合并前存的快照躺在 `profiles` / `profiles_trae_cn` / `profiles_global*` 里；
    // 页面加载时会搬一次（`carry_merged_snapshots`），但「切号」可能发生在搬完之前，
    // 也可能那次搬运里有失败项。不补搬的后果就是 #152 的原话：**用户早就存过**，
    // 却被告知「请先保存该账号的登录态」（与 issue #28 完全同款的症状）。
    //
    // 补搬是幂等、只增不改、只复制的（`snapshot_migrate` 的三条硬约束），
    // 而且只在这条**失败路径**上执行 ⇒ 正常切换的耗时与行为都不变。
    let mut target_slot = paths::profile_dir_for(variant, &target).filter(|dir| dir.is_dir());
    if target_slot.is_none() {
        let carried = super::snapshot_migrate::carry_merged_snapshots();
        if carried.carries.iter().any(|entry| entry.slot == target) {
            emit(
                &mut outcome,
                SwitchStep::new(
                    "migrate",
                    "ok",
                    format!("已从历史快照池补搬账号 {target} 的登录态"),
                ),
            );
        }
        if !carried.errors.is_empty() {
            emit(
                &mut outcome,
                SwitchStep::new(
                    "migrate",
                    "skip",
                    format!("历史快照搬运有失败项：{}", carried.errors.join("；")),
                ),
            );
        }
        target_slot = paths::profile_dir_for(variant, &target).filter(|dir| dir.is_dir());
    }
    let Some(target_slot) = target_slot else {
        let can_save = snapshot_data_dir_for(variant)
            .filter(|dir| dir.is_dir())
            .is_some();
        let message = missing_snapshot_reason(variant, &target, can_save);
        emit(
            &mut outcome,
            SwitchStep::new("fatal", "fail", message.clone()),
        );
        outcome.error = Some(message);
        return outcome;
    };
    if let Err(error) = prepare_target_snapshot_credentials(variant, &target, &target_slot) {
        emit(
            &mut outcome,
            SwitchStep::new("precheck", "fail", error.clone()),
        );
        emit(
            &mut outcome,
            SwitchStep::new("fatal", "fail", error.clone()),
        );
        outcome.error = Some(error);
        return outcome;
    }
    if let Some(message) = target_snapshot_login_problem(&target_slot, variant, &target) {
        emit(
            &mut outcome,
            SwitchStep::new("precheck", "fail", message.clone()),
        );
        emit(
            &mut outcome,
            SwitchStep::new("fatal", "fail", message.clone()),
        );
        outcome.error = Some(message);
        return outcome;
    }
    let _ = target_slot;
    emit(
        &mut outcome,
        SwitchStep::new("precheck", "ok", "目标账号快照已就绪"),
    );

    // 2. 设备标识重置（可选）—— **必须放在第 6 步恢复快照之后**（issue #304）。
    //
    // 快照的 `CORE_ENTRIES` 包含 `machineid`、`aha` 与 `User/globalStorage/storage.json`
    // （`telemetry.machineId` / `aha.device.device_id` 都在里面）。以前把它放在这里
    // （恢复之前），第 6 步一把目标快照铺进来就把刚重置的设备标识**原样盖回去**，
    // 勾了「同时重置设备标识」也等于没重置。真正的执行点见第 6.8 步。

    // 3. 关闭客户端（**必须先关**：备份与恢复都在文件锁下会失败/拿到陈旧内容）。
    match platform::kill_client_for(variant) {
        Ok(true) => emit(
            &mut outcome,
            SwitchStep::new("stop", "ok", "已关闭 Trae 客户端"),
        ),
        Ok(false) => emit(
            &mut outcome,
            SwitchStep::new("stop", "skip", "Trae 客户端未在运行"),
        ),
        Err(error) => {
            // 关不掉就不能恢复：此时恢复必然被客户端覆盖，会造成「看起来切了实际没切」。
            emit(
                &mut outcome,
                SwitchStep::new("fatal", "fail", format!("无法关闭 Trae 客户端: {error}")),
            );
            outcome.error = Some(error);
            return outcome;
        }
    }

    // 4. 保存当前登录态到 last 槽位（强制，可回滚兜底）。
    //
    // ★ 但**结构不完整的当前状态不许覆盖 last**：`last` 是回滚兜底，被一份坏状态盖掉
    //   就等于回滚能力一起消失（2026-09-29 实测发生过）。见 [`client_state_looks_complete`]。
    //
    // ★★ `previous_account` 取**客户端此刻实际登录的账号**，而不是 `current_account.txt`
    //    这个标记文件（2026-09-29 修正）。标记文件只在「本程序成功切过/存过」之后才更新，
    //    而用户完全可能刚在客户端里**手动登录**了另一个账号 —— 此时标记还停在旧值。
    //
    //    后果（第 4b 步）：拿旧值当 `previous` ⇒ 守卫发现「客户端登录的是 B、却要写 A 的槽位」
    //    ⇒ 跳过 ⇒ **B 的快照永远建不出来**。用户于是以为「必须手动点一次保存登录态」，
    //    而这正是「明明登录过了，却还是要我先存快照」这个抱怨的机制。
    //    取实测值后：手动登录 B、再切到 A，**B 的快照会被自动补上**。
    //
    //    目录取**写侧**（`snapshot_data_dir_for`，与第 4b 步的备份目标同源）——
    //    不能借道 `client_login_uid_for` 的「最近活跃」目录，那是另一个来源。
    let client_dir = snapshot_data_dir_for(variant).filter(|dir| dir.is_dir());
    let previous_account = client_dir
        .as_deref()
        .and_then(|dir| client_login_uid_in(dir, variant))
        .or_else(|| current_account_for(variant));
    let current_state_complete = client_dir
        .as_deref()
        .map(client_state_looks_complete)
        .unwrap_or(false);
    if current_state_complete {
        match backup_to_slot_for(variant, LAST_SLOT) {
            Ok(count) => emit(
                &mut outcome,
                SwitchStep::new(
                    "backup",
                    "ok",
                    format!("当前登录态已保存到 last 槽位（{count} 个文件）"),
                ),
            ),
            Err(error) => emit(
                &mut outcome,
                SwitchStep::new(
                    "backup",
                    "skip",
                    format!("当前登录态未能保存（{error}），继续切换"),
                ),
            ),
        }
    } else {
        emit(
            &mut outcome,
            SwitchStep::new(
                "backup",
                "skip",
                "客户端当前登录态不完整（缺服务端数据），不覆盖 last 槽位 —— 保留上一次可回滚的现场",
            ),
        );
    }

    // 4b. 若已知当前账号，额外保存到它自己的槽位，使该账号可被再次切回。
    //
    // ★ 不变式：**凡把「客户端当前状态」写入「账号槽位」的路径，都必须过守卫；
    //   `LAST_SLOT`（回滚槽）是唯一豁免。**
    //
    // 本步写的是**账号槽位**（`previous` 是 userId），且写入是**覆盖**式的：
    // `LAST_SLOT` 里已经存了「切换前的现场」，`previous` 原本可能正确的旧快照一旦被
    // 未登录态覆盖就**不可逆**了（回滚槽救不回来）。所以这一步必须先过
    // `ensure_save_target_matches_client`，失败时**降级为 skip**、不影响后续切换。
    //
    // ★★ 但 `ensure_save_target_matches_client` 只查「是不是同一个账号」，**查不出
    //   「这份状态完不完整」**。2026-09-29 第二次报障正是这么来的：客户端被写坏后
    //   自报 `uid=Jackey`，本步就把那份坏状态写回 `profiles/1189017012674171`，
    //   用户再切到 Jackey 恢复出来的就是它 ⇒ 又变成未登录。所以**先过完整性判定**。
    //
    // 注意 `LAST_SLOT` 的豁免理由：它的语义就是「切换前的现场」，必须允许在客户端
    // 未登录时也照旧写入，否则回滚能力就没了（见第 2 步与守卫的文档）。
    if let Some(previous) = previous_account.as_deref().filter(|uid| *uid != target) {
        if !current_state_complete {
            emit(
                &mut outcome,
                SwitchStep::new(
                    "backup-current",
                    "skip",
                    format!(
                        "跳过更新 {previous} 的快照：客户端当前登录态不完整（缺服务端数据）——\
                         写进去会把坏状态灌回槽位，之后切到该账号会恢复出未登录"
                    ),
                ),
            );
        } else {
            match ensure_save_target_matches_client(variant, previous) {
                Err(error) => emit(
                    &mut outcome,
                    SwitchStep::new(
                        "backup-current",
                        "skip",
                        format!("跳过更新 {previous} 的快照：{error}"),
                    ),
                ),
                Ok(()) => match backup_to_slot_for(variant, previous) {
                    Ok(count) => {
                        // ★ issue #314：刚从客户端备份进槽位，里面可能带着客户端自行
                        //   轮换出的更新一代 JWT/refresh_token。立刻回写账号库，
                        //   否则下次自动续期会拿旧 refresh_token 去 ExchangeToken。
                        if let Err(error) = account::reconcile_from_snapshot_for(variant, previous)
                        {
                            crate::modules::runtime_log::warn(
                                "trae-switch",
                                format!(
                                    "账号 {previous} 的快照已更新，但同步回账号库失败（不影响切换）：{error}"
                                ),
                            );
                        }
                        emit(
                            &mut outcome,
                            SwitchStep::new(
                                "backup-current",
                                "ok",
                                format!("当前账号 {previous} 的登录态已更新（{count} 个文件）"),
                            ),
                        )
                    }
                    Err(error) => emit(
                        &mut outcome,
                        SwitchStep::new(
                            "backup-current",
                            "skip",
                            format!("更新 {previous} 失败: {error}"),
                        ),
                    ),
                },
            }
        }
    }

    // 6. 恢复目标快照。
    //
    // ★ 目标目录在这里**只算一次**，并把它**显式传给**第 6 步（写入）与第 6.5 步（复核）。
    //   这是 I-4 同源不变式要求的**构造同源**：写入与复核共用同一个值，
    //   而不是各自再去取一次目录（「约定同源」——两次取值今天恰好同值，明天可能分叉）。
    //
    //   位置刻意留在第 5 步（关客户端）**之后**：accessor 取不到目录时，用户看到的
    //   失败步骤与文案必须与「由 `restore_from_slot_for` 内部报错」时**逐字一致**
    //   （stage=fatal / status=fail / 「恢复失败: 无法定位 Trae 客户端数据目录」）。
    //
    //   ★ 存在性判定与 `backup_to_slot_for` **完全对称**（`.filter(|d| d.is_dir())`）。
    //     R3 之后 `snapshot_data_dir_for` 在「候选都不存在」时会回落到主候选名
    //     （展示值）—— 若这里不过滤，`create_dir_all` 会把它**凭空造出来**
    //     （本机形态就是造 `TRAE SOLO CN`），症状是「切换成功但账号没变」。
    //     宁可明确报错：不能往一个没装、也没启动过的客户端里恢复登录态。
    let restore_dir = match snapshot_data_dir_for(variant).filter(|dir| dir.is_dir()) {
        Some(dir) => dir,
        None => {
            let message = "无法定位 Trae 客户端数据目录".to_string();
            emit(
                &mut outcome,
                SwitchStep::new("fatal", "fail", format!("恢复失败: {message}")),
            );
            outcome.error = Some(message);
            return outcome;
        }
    };

    // 6b. ★ 写前留档：把**即将被覆盖的那份** `storage.json` 复制到只增不改的时间戳文件里。
    //
    // 位置刻意在这里（目录已定、尚未写入）。失败只报警告不阻断 —— 留档是保险，
    // 不该让用户因此切不了账号；但也**不许静默**，所以状态是 `skip` 而不是 `ok`。
    match backup_storage_before_write(&restore_dir, variant) {
        Ok(path) => emit(
            &mut outcome,
            SwitchStep::new("backup-storage", "ok", format!("写前已留档：{path}")),
        ),
        Err(error) => emit(
            &mut outcome,
            SwitchStep::new(
                "backup-storage",
                "skip",
                format!("写前留档失败（不阻断切换）：{error}"),
            ),
        ),
    }

    match restore_from_slot_in_dir(&restore_dir, variant, &target) {
        // ★ 0 项恢复 = 快照空或损坏。此时客户端的旧凭据**已经被清过**
        //   （`restore_from_slot_in_dir` 先跑 `purge_restore_relatives`），继续往下走
        //   只会把用户留在一个坏状态里 ⇒ 立刻从 `last` 回滚。
        Ok(0) => {
            emit(
                &mut outcome,
                SwitchStep::new("restore", "fail", "目标快照为空或损坏（0 项恢复）"),
            );
            let (steps, rollback_error) = rollback_after_failed_switch(&restore_dir, variant, true);
            for step in steps {
                emit(&mut outcome, step);
            }
            let message = match rollback_error {
                None => format!(
                    "账号 {target} 的快照为空或损坏，已回滚到切换前状态。\
                     请在 Trae 客户端里登录 {target} 后重新保存该账号的登录态，再切换。"
                ),
                Some(reason) => format!(
                    "账号 {target} 的快照为空或损坏，且{reason}。请在客户端里确认当前登录状态。"
                ),
            };
            emit(
                &mut outcome,
                SwitchStep::new("fatal", "fail", message.clone()),
            );
            outcome.error = Some(message);
            return outcome;
        }
        Ok(count) => emit(
            &mut outcome,
            SwitchStep::new(
                "restore",
                "ok",
                format!("已恢复 {target} 的登录态（{count} 个文件）"),
            ),
        ),
        Err(error) => {
            emit(
                &mut outcome,
                SwitchStep::new("fatal", "fail", format!("恢复失败: {error}")),
            );
            outcome.error = Some(error);
            return outcome;
        }
    }

    // 6.5 恢复后**复核**：客户端实际登录的账号必须等于目标账号。
    //
    // 为什么必须有：`restore_from_slot_in_dir` 只保证「文件被覆盖了」，不保证
    // 「覆盖进去的就是 target 的登录态」—— `profiles/<target>/` 可能是被历史上
    // 那条「把当前登录态存进别人槽位」的缺陷**污染过的快照**。没有这一步，
    // 用户看到的是「切换成功」，然后发现还是同一个人（正是报障的那个症状）。
    //
    // ★ 复核**复用 `restore_dir` 这个值**（构造同源），不再自取目录。
    match verify_restored_login_in(&restore_dir, variant, &target) {
        RestoreCheck::Confirmed => emit(
            &mut outcome,
            SwitchStep::new("verify", "ok", format!("已确认客户端当前登录为 {target}")),
        ),
        RestoreCheck::Mismatch { actual } => {
            // ★ 恢复动作成功、但恢复进去的**内容属于别人** ⇒ 立刻回滚，
            //   别把用户留在一个「切了但没换人」的坏状态里（`last` 里有切换前那份好的）。
            emit(
                &mut outcome,
                SwitchStep::new(
                    "verify",
                    "fail",
                    format!("恢复后客户端实际登录的是 {actual}，不是目标账号 {target}"),
                ),
            );
            let (steps, rollback_error) = rollback_after_failed_switch(&restore_dir, variant, true);
            for step in steps {
                emit(&mut outcome, step);
            }
            let message = match rollback_error {
                None => format!(
                    "切换未生效：恢复后客户端实际登录的是 {actual}，而不是目标账号 {target}。\
                     该槽位的快照可能是在「保存守卫」上线前被写坏的（内容属于另一个账号），\
                     已回滚到切换前状态。请在 Trae 客户端里登录 {target} 后重新保存该账号的登录态，再切换。"
                ),
                Some(reason) => format!(
                    "切换未生效：恢复后客户端实际登录的是 {actual}，而不是目标账号 {target}，\
                     且{reason}。请在客户端里确认当前登录状态。"
                ),
            };
            emit(
                &mut outcome,
                SwitchStep::new("fatal", "fail", message.clone()),
            );
            outcome.error = Some(message);
            return outcome;
        }
        RestoreCheck::Expired => {
            emit(
                &mut outcome,
                SwitchStep::new("verify", "fail", "目标快照中的 Trae 登录凭据已过期"),
            );
            let (steps, rollback_error) = rollback_after_failed_switch(&restore_dir, variant, true);
            for step in steps {
                emit(&mut outcome, step);
            }
            let message = match rollback_error {
                None => format!(
                    "切换未完成：账号 {target} 的快照登录凭据已过期，已回滚到切换前状态。\
                     请在 Trae 中重新登录该账号并保存登录态后重试。"
                ),
                Some(reason) => format!(
                    "切换未完成：账号 {target} 的快照登录凭据已过期，且{reason}。\
                     请在 Trae 中重新确认当前登录状态。"
                ),
            };
            emit(
                &mut outcome,
                SwitchStep::new("fatal", "fail", message.clone()),
            );
            outcome.error = Some(message);
            return outcome;
        }
        RestoreCheck::Unreadable { reason } => {
            // ★ issue #239：信封解不开 ≠ 读不到。恢复进去的是一份客户端自己也读不出
            //   的登录态，客户端启动后会 `clearUserInfo` 直接落到登录页。这种状态下
            //   报 success 等于把用户扔进登录页还说「切好了」，必须回滚 + fatal。
            emit(
                &mut outcome,
                SwitchStep::new(
                    "verify",
                    "fail",
                    format!("目标快照的 iCube 登录态信封无法解密：{reason}"),
                ),
            );
            let (steps, rollback_error) = rollback_after_failed_switch(&restore_dir, variant, true);
            for step in steps {
                emit(&mut outcome, step);
            }
            let message = match rollback_error {
                None => format!(
                    "切换未完成：账号 {target} 的快照登录态信封已损坏（无法解密），已回滚到切换前状态。\
                     客户端读不出这份凭据，切过去只会停在登录页。\
                     下一步：在 Trae 客户端里重新登录 {target} 并重新保存该账号的登录态。"
                ),
                Some(reason) => format!(
                    "切换未完成：账号 {target} 的快照登录态信封已损坏（无法解密），且{reason}。\
                     请在客户端里确认当前登录状态后重新登录 {target}。"
                ),
            };
            emit(
                &mut outcome,
                SwitchStep::new("fatal", "fail", message.clone()),
            );
            outcome.error = Some(message);
            return outcome;
        }
        RestoreCheck::Unverifiable => emit(
            &mut outcome,
            SwitchStep::new(
                "verify",
                "skip",
                "无法从客户端读取当前账号（该目录没有 iCube 登录态副本），跳过复核",
            ),
        ),
    }

    // 6.8 设备标识重置（可选，issue #304）。
    //
    // 位置必须在第 6 步「恢复目标快照」**之后**：快照自带旧的 `machineid` / `aha` /
    // `storage.json` 遥测键，先重置再恢复会被快照覆盖回旧值。写入完成且复核通过后
    // 再换一套新设备标识，客户端启动时读到的就是全新的设备身份。
    if options.reset_device {
        match crate::modules::trae::platform::reset_device_identity_for(variant) {
            Ok(report) => {
                let ok = report
                    .get("resetCount")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                emit(
                    &mut outcome,
                    SwitchStep::new("device", "ok", format!("设备标识已重置（{ok} 项）")),
                );
            }
            Err(error) => emit(
                &mut outcome,
                SwitchStep::new("device", "skip", format!("设备标识重置被跳过: {error}")),
            ),
        }
    }

    // 记录当前账号（仅在前几步都成功后写，避免把失败态记成「已切换」）。
    if let Err(error) = set_current_account_for(variant, &target) {
        emit(
            &mut outcome,
            SwitchStep::new("record", "skip", format!("记录当前账号失败: {error}")),
        );
    }

    // 7. 启动客户端。
    if options.launch {
        match crate::modules::trae::platform::detect_install_for(variant) {
            probe if probe.installed => match probe.exe {
                Some(exe) => match platform::launch_client_for(variant, &exe, options.proxy_port) {
                    Ok(()) => emit(
                        &mut outcome,
                        SwitchStep::new("launch", "ok", "已启动 Trae 客户端"),
                    ),
                    Err(error) => emit(
                        &mut outcome,
                        SwitchStep::new("launch", "fail", format!("启动失败: {error}")),
                    ),
                },
                None => emit(
                    &mut outcome,
                    SwitchStep::new("launch", "skip", "未找到客户端可执行文件，请手动启动"),
                ),
            },
            _ => emit(
                &mut outcome,
                SwitchStep::new(
                    "launch",
                    "skip",
                    "未检测到本地 Trae 安装，请在设置中指定客户端路径",
                ),
            ),
        }
    }

    // ★ issue #304：切号只替换登录态文件，默认不重置设备标识。若上游按设备做单点会话约束，
    // 同设备的其他账号（乃至目标账号）令牌可能在切号后失效（签到/刷新返回 4014）。
    // 把风险写进结果的 `warnings`，由前端在「切换完成」提示里醒目带出，而不是只留一句完成。
    if outcome.error.is_none() {
        let others = super::account::entries_for(variant)
            .into_iter()
            .filter(|(uid, _)| uid != &target)
            .count();
        if others > 0 {
            outcome.warnings.push(if options.reset_device {
                format!(
                    "已同时重置设备标识。同设备上的另外 {others} 个账号仍可能被上游按设备吊销令牌（4014）：\
                     若签到或续期提示 4014 / 登录失效，请在 Trae 客户端重新登录该账号并保存登录态。"
                )
            } else {
                format!(
                    "切号未重置设备标识：同设备上的另外 {others} 个账号（以及目标账号）的令牌可能已被上游吊销（4014）。\
                     若签到或续期提示 4014 / 登录失效，请在 Trae 客户端重新登录该账号并保存登录态；\
                     也可在切号确认框勾选「同时重置设备标识」降低概率。"
                )
            });
        }
    }

    outcome.success = outcome.error.is_none();
    emit(&mut outcome, SwitchStep::new("done", "ok", "账号切换完成"));
    outcome
}

/// 恢复后复核的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
enum RestoreCheck {
    /// 客户端**实际**登录的账号 == 目标账号。
    Confirmed,
    /// 实际登录的是另一个账号 —— 切换没有生效。
    Mismatch { actual: String },
    /// 凭据可读且能确定用户，但 access token 明确过期；不得降级为跳过复核。
    Expired,
    /// 信封**键存在**却读不出（magic / AES / SHA512 / JSON 任一步失败）。
    ///
    /// ★ issue #239：这一格以前被并进 [`RestoreCheck::Unverifiable`]，于是
    /// 「快照信封已被写坏」被当成「读不到」⇒ `verify/skip` + `success=true`，
    /// 用户切进登录页却零告警。**可解性是硬门槛**：键在就说明客户端本该有登录态，
    /// 解不开就是坏，必须响亮失败。
    Unreadable { reason: String },
    /// 客户端没装 / 该目录没有存储文件 / **根本没有** cloudide 键 ⇒ fail-open。
    ///
    /// 与 [`RestoreCheck::Unreadable`] 的分界线是「**键在不在**」，不是「解密成功与否」：
    /// 没有键说明这条产品线就没在该目录登录过，把这种情况判失败会挡掉正常切换；
    /// 有键解不开则一定是坏状态，两种下一步完全不同。
    Unverifiable,
}

/// `storage.json` 里是否有 cloudide 键（只看键名、不解密）。
///
/// 复核与预检查都要靠它把「没有登录态」和「登录态坏了」分开；
/// 与 [`local_login_from_dir`] 的 R6 收口用的是**同一个判据**，不能各写一份。
fn has_cloudide_envelope(dir: &Path) -> bool {
    storage_has_key(dir, icube::CLOUDIDE_KEY)
}

/// 复核逻辑本体：读**显式传入的目录**，判断客户端此刻登录着谁。
///
/// ## ★ 目录必须与「写入」是**同一个值**（构造同源，I-4 同源不变式）
///
/// 本函数是复核的**唯一实现**，目录是**显式入参**——由调用方
/// （[`switch_account`]）把 [`restore_from_slot_in_dir`] 刚写入的那个目录
/// **原样传进来**。这与 [`restore_from_slot_for`] 的写入目标必然一致：
/// 二者**在类型层面**是同一个值，不存在「各自再推导一次」的可能。
///
/// 历史上这里曾有一个无参薄封装 `verify_restored_login_for`，它自己再调一次目录取值点
/// —— 那只是「**约定同源**」（两次取值今天恰好同值）。取值点一旦依赖运行时状态
/// （活跃度、环境变量等），写入与复核就会**静默分叉**：复核读到另一个目录，
/// 把正常切换误报成失败。该封装已删除，改由调用方显式传值。
///
/// 因此**不要**在此函数内部再引入任何目录选择器 —— 那会把构造同源退回约定同源。
///
/// ## fail-open 仅在**没有信封键**时
///
/// 客户端没装、快照里没有存储文件、或该目录从来没登录过（没有 cloudide 键），
/// 都属「读不到」；把「读不到」当成失败会让正常切换被误挡。
///
/// ★ 但**键存在却解不开**是另一回事（issue #239）：那说明客户端本该有登录态，
/// 而这份信封已经坏了。以前这一格被并进 fail-open，于是切换照常报 success、
/// 用户切进登录页却没有任何告警。现在它单独走 [`RestoreCheck::Unreadable`]。
fn verify_restored_login_in(root: &Path, variant: TraeVariant, target: &str) -> RestoreCheck {
    match icube::cloudide_auth_info_from_dir(root, variant) {
        Ok(info) => {
            let authorization = jwt::authorization_header(&info.token);
            let parsed = jwt::parse(&authorization);
            let exp = info.expired_at.or(parsed.exp_timestamp).unwrap_or(0);
            if exp > 0 && exp < chrono::Utc::now().timestamp() {
                return RestoreCheck::Expired;
            }
            if let Some(actual) = info
                .user_id
                .filter(|value| !value.is_empty())
                .or(parsed.user_id)
            {
                return if actual == target {
                    RestoreCheck::Confirmed
                } else {
                    RestoreCheck::Mismatch { actual }
                };
            }
        }
        Err(reason) => {
            // 键在 ⇒ 这不是「没登录」，是「登录态坏了」，不许降级成跳过。
            if has_cloudide_envelope(root) {
                return RestoreCheck::Unreadable {
                    reason: reason.user_message(variant),
                };
            }
        }
    }
    match extract_local_jwt_from_dir(root, variant) {
        Ok((actual, _)) if actual == target => RestoreCheck::Confirmed,
        Ok((actual, _)) => RestoreCheck::Mismatch { actual },
        // 走到这里仍可能是「键在但解不开」：上面已经从信封路径返回，只在
        // 「信封可读但解析不出 uid」或「根本没有键」时才会落到明文兜底。
        Err(_) if has_cloudide_envelope(root) => RestoreCheck::Unreadable {
            reason: format!(
                "【{}】的快照里有 iCube 登录态副本，但读不出账号归属",
                variant.display_name()
            ),
        },
        Err(_) => RestoreCheck::Unverifiable,
    }
}

/// 在关闭客户端前把账号库中更新的令牌补到目标快照，并拒绝已知过期快照。
///
/// 账号库和快照都可能含有完整的真实 cloudide 信封；只取 JWT 到期较晚的一对
/// token/refreshToken，不合成缺少 `iCubeServerData` 的新登录态。
fn prepare_target_snapshot_credentials(
    variant: TraeVariant,
    user_id: &str,
    snapshot_dir: &Path,
) -> Result<(), String> {
    // ★ issue #314：目标槽位可能比账号库更新（客户端自己在槽位里轮换过）。
    //   先反向回写账号库，避免后面拿旧库凭据反向覆盖较新的快照，也避免自动续期用旧 rt。
    if let Err(error) = account::reconcile_from_snapshot_for(variant, user_id) {
        crate::modules::runtime_log::warn(
            "trae-switch",
            format!("账号 {user_id} 的目标快照同步回账号库失败（继续切换）：{error}"),
        );
    }
    // ★ issue #239：信封**键在却解不开**必须先于一切判失败。
    //
    // 旧实现 `let Ok(snapshot) = … else { return Ok(()) }` 把「解不开」和「没有信封」
    // 一起当成「不需要补票」放过去：后面 `snapshot_has_expired_login` 也返回 false
    // （读不出 ⇒ 判不出过期），复核又降级为 skip ⇒ 整条链路对坏快照零告警。
    // 现在先看键：键不在才是「这目录没登录过」，键在就必须能读。
    let snapshot = match icube::cloudide_auth_info_from_dir(snapshot_dir, variant) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            return if has_cloudide_envelope(snapshot_dir) {
                Err(format!(
                    "切换未开始：账号 {user_id} 的登录态快照里 iCube 信封无法解密，\
                     切过去客户端会停在登录页。下一步：在 Trae 客户端里重新登录该账号并重新保存登录态。\n（{error_msg}）",
                    error_msg = error.user_message(variant)
                ))
            } else {
                // 该目录没有信封键 ⇒ 确实没有可补的票，交给后面「快照不存在」的提示。
                Ok(())
            };
        }
    };
    let Some(account) = account::find_for(variant, user_id) else {
        return Ok(());
    };
    let db_exp = jwt::parse(&account.jwt).exp_timestamp.unwrap_or(0);
    let snapshot_exp = snapshot
        .expired_at
        .or_else(|| jwt::parse(&snapshot.token).exp_timestamp)
        .unwrap_or(0);
    let mut credentials_patched = false;
    if db_exp > snapshot_exp {
        let db_uid = jwt::user_id_of(&account.jwt);
        if db_uid.as_deref() != Some(user_id) {
            return Err(
                "账号库中的更新凭据无法确认属于目标账号；为保护当前登录态，已取消切换。".into(),
            );
        }
        backup_storage_before_write(snapshot_dir, variant)
            .map_err(|error| format!("更新目标快照前留档失败，切换已取消：{error}"))?;
        icube::patch_cloudide_credentials_in_dir(
            snapshot_dir,
            variant,
            &account.jwt,
            account.refresh_token.as_deref(),
        )
        .map_err(|error| format!("账号库凭据较新，但更新目标快照失败，切换已取消：{error}"))?;
        credentials_patched = true;
    }

    /* ★ issue #274：`refresh_token` 已死的号，**切换过去也必须能用**。
    客户端判「要不要换票」看的是信封里的 `tokenReleaseAt`（上次签发时刻）：
    `(expiredAt - tokenReleaseAt) / 3 > 剩余期` ⇒ NEED_REFRESH。本仓换票链路对
    `RefreshDead` 必然失败（401），客户端随即清登录态 —— 用户看到「切过去就掉登录」。
    把 `tokenReleaseAt` 改写成现在，让客户端以 VALID_TOKEN 用完 JWT 的真实剩余期；
    硬天花板仍是 JWT exp（见 `icube::extend_token_release_in_dir`）。
    刚补过凭据时也要写：`expiredAt` 被推后会让「全期」变大，旧 `tokenReleaseAt`
    反而更容易触发 NEED_REFRESH。
    失败只记日志：元数据是「锦上添花」，不能反过来挡切换。 */
    if credentials_patched || refresh_token_is_dead(variant, user_id) {
        if let Err(error) = icube::extend_token_release_in_dir(snapshot_dir, variant) {
            crate::modules::runtime_log::warn(
                "trae-switch",
                format!("账号 {user_id} 的 tokenReleaseAt 续写失败（不影响切换）：{error}"),
            );
        }
    }
    Ok(())
}

/// 该账号的 `refresh_token` 是否已被上游判死（`RefreshDead`）。
///
/// 只认**仍然对当前凭据生效**的判定：换过票 / 重新登录后 `exp` 变了，
/// 旧判定必须自动失效（[`credits::CooldownEntry::matches_credential`]）。
fn refresh_token_is_dead(variant: TraeVariant, user_id: &str) -> bool {
    let Some(account) = account::find_for(variant, user_id) else {
        return false;
    };
    let current_exp = jwt::parse(&account.jwt).exp_timestamp;
    crate::modules::trae::credits::load_cooldowns_for(variant)
        .cooldowns
        .get(user_id)
        .is_some_and(|entry| {
            entry.error_type == crate::modules::trae::credits::REFRESH_DEAD
                && entry.matches_credential(current_exp)
        })
}

/// 一键「延长本机可用期」（issue #274）。
///
/// 把账号槽位（下次切换要恢复的那份）与**当前正在使用**的活动登录目录里的
/// cloudide 信封 `tokenReleaseAt` 改写成现在，让客户端在 JWT 到期前不再尝试换票。
///
/// ## 边界
///
/// - **只延长到 JWT 的真实 `exp`**：不会伪造更长的有效期（理由见
///   [`icube::extend_token_release_in_dir`]）。
/// - **JWT 已过期** ⇒ 直接报错并给出到期时刻：这时候唯一出路是重新登录。
/// - 活动目录只在**确实登录着该账号**时才写 —— 不能把元数据写到别的账号头上。
/// - 客户端正在运行时文件可能被它内存里的旧值覆盖 ⇒ 返回 `clientRunning`，
///   由前端提示「重启客户端后生效」。
pub fn extend_local_availability_for(variant: TraeVariant, user_id: &str) -> Result<Value, String> {
    let user_id = user_id.trim();
    if user_id.is_empty() {
        return Err("缺少 userId".into());
    }
    let account = account::find_for(variant, user_id)
        .ok_or_else(|| format!("账号 {user_id} 不在当前 Trae 账号库里"))?;
    let exp = jwt::parse(&account.jwt)
        .exp_timestamp
        .ok_or_else(|| "该账号的 JWT 没有可解析的到期时间，无法延长本机可用期".to_string())?;
    let now = chrono::Utc::now().timestamp();
    if exp <= now {
        let at = chrono::DateTime::from_timestamp(exp, 0)
            .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
            .unwrap_or_else(|| exp.to_string());
        return Err(format!(
            "该账号的 JWT 已于 {at} 到期，本机可用期无法延长，只能重新登录"
        ));
    }

    let mut patched: Vec<&str> = Vec::new();
    let mut problems: Vec<String> = Vec::new();

    if let Some(slot) = paths::profile_dir_for(variant, user_id) {
        if slot.is_dir() && client_login_uid_in(&slot, variant).as_deref() == Some(user_id) {
            match icube::extend_token_release_in_dir(&slot, variant) {
                Ok(_) => patched.push("slot"),
                Err(error) => problems.push(format!("账号槽位：{error}")),
            }
        }
    }

    if let Some(live) = snapshot_data_dir_for(variant) {
        if live.is_dir() && client_login_uid_in(&live, variant).as_deref() == Some(user_id) {
            match icube::extend_token_release_in_dir(&live, variant) {
                Ok(_) => patched.push("active"),
                Err(error) => problems.push(format!("当前登录目录：{error}")),
            }
        }
    }

    if patched.is_empty() {
        let detail = if problems.is_empty() {
            "没有找到该账号的本地登录目录。先在 Trae 客户端里切换到该账号一次，或重新保存登录态后再试。".to_string()
        } else {
            problems.join("；")
        };
        return Err(format!("延长本机可用期失败：{detail}"));
    }

    let client_running = platform::is_running_for(variant);
    Ok(json!({
        "userId": user_id,
        "jwtExpTimestamp": exp.saturating_mul(1000),
        "patched": patched,
        "clientRunning": client_running,
        "problems": problems,
    }))
}

/// 目标快照的登录态是否**明确**已过期。
///
/// ★ issue #239：读不出时不再返回 `false`（那是把「不知道」说成「没过期」）。
/// 可解性已经由 [`prepare_target_snapshot_credentials`] 在更前面判成 fatal，
/// 这里只需对「读得出」的情形判到期；读不出就走 `true`，宁可挡下也不要放一份
/// 客户端自己都解不开的快照过去。
fn snapshot_has_expired_login(snapshot_dir: &Path, variant: TraeVariant) -> bool {
    let info = match icube::cloudide_auth_info_from_dir(snapshot_dir, variant) {
        Ok(info) => info,
        Err(_) => return has_cloudide_envelope(snapshot_dir),
    };
    let exp = info
        .expired_at
        .or_else(|| jwt::parse(&info.token).exp_timestamp)
        .unwrap_or(0);
    exp > 0 && exp < chrono::Utc::now().timestamp()
}

/// 目标快照在切过去之前能否被**客户端**读出来；有问题时返回可直接展示的中文原因。
///
/// 一把尺子量两件事，且**顺序固定**：
/// 1. 信封键在却解不开 ⇒ 坏快照（客户端读不出 ⇒ 必然落到登录页），先报这个；
/// 2. 信封可解但已过期 ⇒ 旧凭据，报「过期」。
///
/// 两条都返回 `None` 之外的文案时，`switch_account` 的预检查会判 `fail` + 中断，
/// 而不是记一条 `skip` 继续往下走 —— 那正是 #239 里「切换报成功、用户切进登录页」的成因。
fn target_snapshot_login_problem(
    snapshot_dir: &Path,
    variant: TraeVariant,
    target: &str,
) -> Option<String> {
    if let Err(error) = icube::cloudide_auth_info_from_dir(snapshot_dir, variant) {
        if has_cloudide_envelope(snapshot_dir) {
            return Some(format!(
                "切换未开始：账号 {target} 的登录态快照里 iCube 信封无法解密，\
                 切过去客户端会停在登录页。客户端读不出这份凭据，只能重新登录后重存。\
                 下一步：在 Trae 客户端里登录 {target}，再点「保存该账号的登录态」。\n（{}）",
                error.user_message(variant)
            ));
        }
    }
    snapshot_has_expired_login(snapshot_dir, variant).then(|| {
        format!(
            "切换未开始：账号 {target} 的登录凭据已过期，且没有可用的新凭据。\
             请在 Trae 客户端里重新登录并保存该账号的登录态后重试。"
        )
    })
}

/// 保存前的守卫：客户端**此刻实际登录**的账号必须与目标槽位一致。
///
/// ## 为什么必须有它
///
/// [`backup_to_slot_for`] 的源是 [`snapshot_data_dir_for`]（该变体**首个存在**的候选，
/// R3 之后不再恒等于候选表首位），也就是
/// **客户端此刻真实的登录态**。若调用方指定的槽位是另一个账号，快照就会被贴到错误的账号名下：
/// `profiles/<B>/` 里装的是 A 的内容，`currentAccount` 却记成 B ⇒ 之后切到 B，
/// 恢复出来的还是 A。用户看到的症状是「**切换怎么切都是同一个账号**」。
///
/// 这不是假想：参考实现把它当**实测事故**修过（`switch.rs` 的「F2-5 保存守卫」——
/// CodeBuddy 两个槽位互相污染后内容完全相同，切换怎么切都是同一个账号）。
///
/// ## 校验依据必须是「客户端实际状态」，不能是程序自己写的标签
///
/// `currentAccount` 这类由本程序自己维护的标签**正是被这条缺陷写坏的** ——
/// 拿它做门禁，等于用被污染的值去判断污染。所以这里回到
/// [`extract_local_jwt_from_dir`] 读客户端真实凭据。
///
/// ## ★ 必须读**被守护操作所读的那个目录**（曾经在这里踩过一个 P0）
///
/// 本模块有两个目录选择器：`select_data_dir_for`（最近活跃，**读 / 展示侧**）与
/// `detect_data_dir_for`（首个存在，**写侧来源**），**同一台机器上可能给出不同目录**
/// （实测 Trae Work：`select` → `TRAE SOLO`、`detect` → `TRAE SOLO CN`）。
/// [`backup_to_slot_for`] 用的是 **`detect_data_dir_for`**。
///
/// 本函数曾用 `extract_local_jwt_for`（内部走 `select_data_dir_for`）取证，于是：
///
/// - **假阴性**：`select` 那个目录没有凭据 ⇒ 取证失败 ⇒ fail-open **静默放行**，
///   守卫在真机上等于不存在；
/// - **假阳性**（更坏）：两个目录各有登录态且**属于不同账号** ⇒ 取证读到 A 判定
///   「就是 A」⇒ 放行，而 `backup_to_slot_for` 从 `detect` 目录拷的是 B 的状态
///   存进 A 的槽位 —— 守卫**为一次错误的保存盖了章**。
///
/// 故此处走 [`snapshot_data_dir_for`]（唯一取值点，内部即 `detect_data_dir_for`），
/// 与 [`backup_to_slot_for`] 严格同目录。
/// 改这一行前请先读 [`extract_local_jwt_from_dir`] 与 [`snapshot_data_dir_for`] 的文档。
///
/// ## 为什么不能放进 `backup_to_slot_for`（`LAST_SLOT` 是唯一豁免）
///
/// **不变式：凡把「客户端当前状态」写入「账号槽位」的路径，都必须过本守卫；
/// [`LAST_SLOT`]（回滚槽）是唯一豁免。**
///
/// [`switch_account`] 自己会调 `backup_to_slot_for(variant, LAST_SLOT)`
/// 把当前状态存进**回滚槽**。`last` 不是 userId，拿 uid 比必然不等 ⇒
/// 若把守卫下沉到 `backup_to_slot_for`，守卫会**整体废掉切换的回滚兜底**。
///
/// 两条语义决定了这个豁免：
///
/// - [`LAST_SLOT`] 的语义是「**切换前的现场**」——它**必须**允许在客户端未登录时
///   也照旧写入，否则「切坏了再回滚」的能力就没了；
/// - 「账号槽位」（以 userId 命名）的语义是「**该账号的可用登录态**」——
///   绝不能被未登录态污染，且写入是**覆盖**式的，会毁掉原本正确的旧快照。
///
/// 因此守卫加在「把当前状态写进**账号槽位**」的**全部**路径上：
/// [`save_current_login_for`]、[`crate::modules::trae::handlers::backup_profile_for`]，
/// 以及 [`switch_account`] 的第 3 步（`backup-current`）。
///
/// ## 只放行一种情形：**源目录不存在**（R5 修正）
///
/// 本函数有**两个**出口，语义必须区分开：
///
/// - **出口①「源目录不存在」⇒ 放行**。此时「客户端到底登录着谁」这个问题本身
///   不成立（没有客户端数据），把报错留给 [`backup_to_slot_for`] 的
///   「未找到 Trae 客户端数据目录…」，用户看到的是**可操作**的原因；
/// - **出口②「目录在、但读不出登录态」⇒ 拒绝**。曾经的实现也在这里放行，
///   于是产生一条**静默**的坏路径：`backup_to_slot_for` 只要求目录存在，
///   它会照旧复制 `Local Storage/`、`Network/`、`machineid` 等**与登录无关**的文件
///   ⇒ `copied > 0` ⇒ 返回 `Ok`。于是一份「看起来正常、内容却是未登录态」的快照被
///   存进账号槽位并被记成当前账号；之后切到该账号，恢复出来的是**未登录态**。
///
/// 「从未登录」与「凭据读不出来」都属于出口②，**都必须拒绝**：
/// 本程序的职责是把「客户端此刻的登录态」存进「该账号的槽位」，
/// 没有登录态就没有可存的东西，继续存只会污染槽位。
///
/// ## 为什么不做「四态枚举」
///
/// [`extract_local_jwt_from_dir`] 的 `Err` 至少有 5 种成因（没有 `storage.json` /
/// 没有 cloudide 键 / 信封解不开 / **凭据已过期** / uid 解不出）。要把它们映射成
/// 「未登录」与「读不出来」两张语义不同的脸，需要一张**没有依据**的对照表，
/// 且「已过期」两类都不合适。故只用「读得到 / 读不到」二分。
pub(crate) fn ensure_save_target_matches_client(
    variant: TraeVariant,
    user_id: &str,
) -> Result<(), String> {
    // 取证目录 = 被守护操作（`backup_to_slot_for`）所读的那个目录。
    // 两者都必须走 `snapshot_data_dir_for` 这个**唯一取值点**，否则「校验读了 A、操作改了 B」。
    let Some(dir) = snapshot_data_dir_for(variant).filter(|dir| dir.is_dir()) else {
        // 出口①：源目录不存在 ⇒ 放行，报错交给 `backup_to_slot_for`。
        return Ok(());
    };
    let (client_uid, _) = match extract_local_jwt_from_dir(&dir, variant) {
        Ok(pair) => pair,
        Err(reason) => {
            // 出口②：目录在、但读不出登录态 ⇒ **拒绝**。
            // **透传底层原因**（R6）：`extract_local_jwt_from_dir` 的 `Err` 至少有 5 种成因
            // （没有 `storage.json` / 没有 cloudide 键 / 信封解不开 / 凭据已过期 / uid 解不出），
            // 旧实现把它们**统一替换**成「没有登录态」—— 对「信封已过期」这类是**误归因**
            // （我们确实读到了，只是过期了），而且丢掉了最可操作的那句「请重新登录」。
            // 顺序**先后果、后原因**：先说清「这次保存会毁掉什么」，再给底层事实。
            // 文案必须与出口③ 可区分：这里没有 `client_uid` 这个值，绝不能复用
            // 「另一个账号」的措辞（该约束落在 `local_login_from_dir` 的 doc 上）。
            return Err(format!(
                "不能把【{}】客户端当前的登录态保存到【{user_id}】名下\
                 （这份快照会缺少可用的登录态，之后切到该账号会变成未登录）。原因：{reason}",
                variant.display_name()
            ));
        }
    };
    if client_uid == user_id {
        return Ok(());
    }
    // 出口③：读到了登录态，但属于另一个账号。
    Err(format!(
        "客户端当前登录的是另一个账号（{client_uid}），不能把它的登录态保存到【{user_id}】名下 —— \
         否则之后切到该账号，恢复出来的还是现在这个人（症状：切换怎么切都是同一个账号）。\
         请先在 Trae 客户端里登录【{user_id}】再保存，或改用「OAuth 网页登录」。"
    ))
}

/// 保存当前登录态到指定账号槽位（不切换、不重启客户端；默认变体，兼容壳）。
pub fn save_current_login(user_id: &str) -> Result<u64, String> {
    save_current_login_for(TraeVariant::default(), user_id)
}

/// 保存当前登录态到指定账号槽位（不切换、不重启客户端；按变体分家）。
///
/// 先过 [`ensure_save_target_matches_client`]：客户端登录着谁，就只能存进谁的槽位。
/// ## ★★ 会**先关闭客户端、备份、再重新拉起**（2026-09-29 修正）
///
/// 备份是**文件拷贝**，而 `Network/Cookies`、`Local Storage/leveldb`、`state.vscdb`
/// 的 WAL 在客户端运行时被**独占锁定**：拷贝要么报错，要么更糟地拿到**陈旧内容却
/// 「看起来成功」**—— 产出一份**坏快照**，之后切到该账号就恢复出未登录。
///
/// 本函数原先正是「客户端运行时直接拷」，已改为「**先关 → 备份 → 跑过才拉回**」
/// （与同类实现的 `SaveCurrentLogin` 同序）。关客户端走
/// [`platform::kill_client_for`] 的**三级策略**（优雅关闭 → 强杀 → 等退出）——
/// 优雅关闭这一步是这条修正的**前置**：没有它，「保存登录态」就成了一次强杀，
/// 会把用户未保存的编辑器状态一起带走。
///
/// 只在该客户端**本来就在运行**时才重新拉起 —— 不给用户凭空开一个窗口。
pub fn save_current_login_for(variant: TraeVariant, user_id: &str) -> Result<u64, String> {
    ensure_save_target_matches_client(variant, user_id)?;

    // ★★ 先确认「确实有东西可备份」，**再**决定要不要关客户端（2026-09-29 修正）。
    //
    // 源目录不存在时**直接返回 `backup_to_slot_for` 的报错、完全不碰客户端**：
    // ① 保留守卫「源目录不存在 ⇒ 放行、报错交给下游」的既定语义
    //    （见 `save_guard_fails_open_only_when_the_source_dir_is_absent`）；
    // ② 更要紧的是——**没有东西可备份却先把用户的客户端关了**，是纯粹的破坏：
    //    实测踩到过（既有用例走这条路径时，把用户正在用的 Trae 关掉，并因为随后
    //    反复查进程而把测试挂住 12 分钟）。
    if snapshot_data_dir_for(variant)
        .filter(|dir| dir.is_dir())
        .is_none()
    {
        return backup_to_slot_for(variant, user_id);
    }

    let was_running = platform::is_running_for(variant);
    if was_running {
        platform::kill_client_for(variant)?;
    }

    let backup = backup_to_slot_for(variant, user_id);

    // 无论备份成败都要把客户端拉回来 —— 否则「保存登录态」失败一次就把用户的 IDE 关了。
    let restart = if was_running {
        match platform::detect_install_for(variant).exe {
            Some(exe) => platform::launch_client_for(variant, &exe, None),
            None => Err("找不到客户端可执行文件，未能重新启动".to_string()),
        }
    } else {
        Ok(())
    };

    let count = match backup {
        Ok(count) => count,
        Err(error) => {
            if let Err(restart_error) = restart {
                store::append_log(
                    &paths::switcher_log_file_for(variant),
                    &format!("保存登录态失败后重新启动客户端也失败: {restart_error}"),
                );
            }
            return Err(error);
        }
    };
    // 备份已经成功，此时启动失败要如实报出来（否则用户以为客户端还开着）。
    restart?;

    let _ = set_current_account_for(variant, user_id);
    store::append_log(
        &paths::switcher_log_file_for(variant),
        &format!("保存登录态: user={user_id} 文件数={count}（已先关闭客户端再备份）"),
    );
    Ok(count)
}

/// 快照总览（线上形态）：槽位列表 + 当前账号 + 客户端数据目录（默认变体，兼容壳）。
pub fn overview() -> Value {
    overview_for(TraeVariant::default())
}

/// 快照总览（线上形态；按变体分家）。
///
/// `dataDir` / `clientRunning` 都取**该变体**的视角 —— 与槽位列表同源，
/// 否则会出现「列出了 Trae CN 的快照，却说 Trae Work 的客户端在运行」。
///
/// `dataDir` **刻意取写侧来源**（[`snapshot_data_dir_for`]，即 `detect_data_dir_for`）
/// 而不是「最近活跃」的那个：本字段的用途是让用户核对「切换器**正在操作哪个目录**」，
/// 与快照的读写目标同源才有意义。「用户最近在用哪个」是另一个问题，
/// 由 [`platform::select_data_dir_for`] 回答（见 `platform::variants_status` 的 `dataDir`）。
///
/// ⚠️ 取值**必须**经 [`snapshot_data_dir_for`] 这个唯一取值点，不得直调
/// `platform::detect_data_dir_for`：后者今天是前者的薄封装、两者同值，
/// 但一旦写侧的选择器策略调整（R1 之后只允许改这一个地方），直调会让本字段
/// **悄悄停留在旧语义**，而注释还在声称「同源」。
///
/// ## `currentAccount` 与 `currentAccountName` 必须**同时**下发的理由
///
/// 前者是身份（uid），后者是给人看的名字（账号库 `name`），两者都源自
/// **同一时刻的同一个 uid**。只发一个都不行：
/// 只有 uid ⇒ 界面上「已登录」是一串 16 位数字；只有名字 ⇒ 前端无法判断
/// 卡片上哪个账号是当前账号（相等比较必须比身份）。分两次请求各取一个则会出现
/// 「名字已更新、身份还是旧的」这种半更新状态。
///
/// ## `currentAccount` 的取值来源：**客户端优先，本应用记账兜底**（★ 2026-09-24 改）
///
/// 曾经只读 [`current_account_for`]（`current_account.txt`）。那是**本应用自己的记账**，
/// 只在「切换」与「保存登录态」两条路径上写 ⇒ 用户在客户端里自己登录、或走
/// 「OAuth 网页登录」（只落账号库），状态条就**恒报「未登录」**。用户报障原文：
/// 「TraeWork 登录了还显示未登录」。现在先问客户端（[`client_login_uid_for`]），
/// 读不到才回落到记账文件 —— 回落的理由：客户端信封解不开/不存在时，
/// 本应用记下的那个 uid 仍是「上一次确知的状态」，比凭空报「未登录」更有信息量。
///
/// ⚠️ 顺带修正一处**旧注释的过度承诺**：本字段曾经声称与 [`snapshot_data_dir_for`]
/// 的目录「同源」，但它读的从来是 `profiles*/current_account.txt`，与客户端数据目录
/// **没有任何关系**（`dataDir` 才是那个字段）。现已删掉该说法。
pub fn overview_for(variant: TraeVariant) -> Value {
    let current = client_login_uid_for(variant).or_else(|| current_account_for(variant));
    // 「当前账号」是**两个事实**，刻意不合并成一个字段：
    // `currentAccount` 是**身份**（uid，前端拿它做 `logins[x] === account.userId` 这类相等比较），
    // `currentAccountName` 只是**展示名**（账号库里的 `name`；库里没有该 uid 时为 `null`，
    // 由界面回落 uid —— 见 `account::display_name_for` 的说明）。
    // 合并会两头都坏：前端拿名字比较会在**改名**后失配；后端若为「好看」把身份换成人名，
    // 就等于拿展示值当身份。故两个都出，调用方各取所需。
    let current_name = current
        .as_deref()
        .and_then(|user_id| account::display_name_for(variant, user_id));
    json!({
        "profiles": list_profiles_for(variant).iter().map(ProfileInfo::to_json).collect::<Vec<_>>(),
        "currentAccount": current,
        "currentAccountName": current_name,
        "dataDir": snapshot_data_dir_for(variant).map(|dir| dir.to_string_lossy().to_string()),
        "clientRunning": platform::is_running_for(variant),
        "coreEntryCount": CORE_ENTRIES.len(),
    })
}

#[cfg(test)]
// 本模块的 fixture 辅助（`base64url` / `fixture_uids` 等）只被 `#[cfg(windows)]`
// 用例消费（真机 `storage.json` 布局与 mtime 活跃度都是 Windows 特有语义）。
// Linux / macOS 上那些用例被 cfg 掉，辅助函数便无人引用 —— 而 CI 的 `cargo test`
// 带 `-D warnings`，会把「平台裁剪造成的假未使用」判成编译错误。
// 只在非 Windows 放行：Windows 上它们确实被用到，放行反而会掩盖真实的未使用项。
#[cfg_attr(not(windows), allow(dead_code))]
mod tests {
    use super::*;

    #[test]
    fn core_entries_cover_the_login_state_categories() {
        // 与参考实现的精准备份清单逐条对齐（**允许更多，但这几类必须在列**）。
        // 2026-09-29 补上四项：SQLite 的 `-wal`/`-shm`（强杀时最新登录写入常只在这里）
        // 与 `Local Storage/leveldb` / `Session Storage`（web 侧登录 KV）。
        // 漏掉它们 ⇒ 快照缺最新登录数据 ⇒ 客户端恢复后变成未登录。
        let relatives: Vec<&str> = CORE_ENTRIES.iter().map(|e| e.relative).collect();
        for required in [
            "User/globalStorage/storage.json",
            "User/globalStorage/state.vscdb",
            "User/globalStorage/state.vscdb-wal",
            "User/globalStorage/state.vscdb-shm",
            "machineid",
            "aha",
            "Preferences",
            "Local State",
            "Local Storage/leveldb",
            "Local Storage/config.db",
            "Session Storage",
            "Network",
            "Partitions/trae-webview",
        ] {
            assert!(relatives.contains(&required), "核心文件清单缺少 {required}");
        }
        assert!(CORE_ENTRIES.len() >= 13, "至少覆盖 13 类核心文件");
    }

    /// ★ `-wal` / `-shm` 必须**同时在**「快照清单」与「清除清单」里。
    ///
    /// 只在清除侧 ⇒ 强杀时尚未 checkpoint 的最新登录写入被永久丢掉（症状：恢复后客户端
    /// 变成未登录，2026-09-29 实测）；只在快照侧 ⇒ 客户端残留的旧 WAL 与快照主库错配，
    /// SQLite 打开时回放上一账号的事务。**两条都不能省。**
    #[test]
    fn sqlite_sidecars_are_both_snapshotted_and_purged() {
        let relatives: Vec<&str> = CORE_ENTRIES.iter().map(|e| e.relative).collect();
        for sidecar in [
            "User/globalStorage/state.vscdb-wal",
            "User/globalStorage/state.vscdb-shm",
        ] {
            assert!(
                relatives.contains(&sidecar),
                "{sidecar} 必须在**快照**清单里（否则强杀时留在 WAL 的最新登录写入会丢）"
            );
            assert!(
                RESTORE_PURGE_RELATIVES.contains(&sidecar),
                "{sidecar} 必须在**清除**清单里（否则客户端残留的旧 WAL 会与快照主库错配）"
            );
        }
    }

    #[test]
    fn core_entry_paths_are_relative_and_normalized() {
        for entry in CORE_ENTRIES {
            assert!(!entry.relative.starts_with('/'), "{}", entry.relative);
            assert!(!entry.relative.contains('\\'), "{}", entry.relative);
            assert!(!entry.relative.contains(".."), "{}", entry.relative);
            assert!(!entry.label.is_empty(), "{}", entry.relative);
        }
    }

    #[test]
    fn core_entry_resolve_uses_platform_separator() {
        let root = Path::new("/data");
        let resolved = CORE_ENTRIES[0].resolve(root);
        assert!(resolved.starts_with(root));
        // 必须真的分成多级目录，而不是把 '/' 当成文件名的一部分
        assert!(resolved.ends_with("storage.json"));
        assert!(resolved.to_string_lossy().contains("globalStorage"));
    }

    #[test]
    fn last_slot_name_is_valid_slot() {
        assert!(paths::safe_slot_name(LAST_SLOT));
    }

    // -----------------------------------------------------------------------
    // 日志来源：新版客户端凭据的唯一明文出口
    // -----------------------------------------------------------------------

    /// 造一个临时 userData 目录，可指定日志文件（相对 `logs/` 的路径 → 内容）。
    fn temp_data_dir(tag: &str, logs: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "trae-profile-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("建临时目录失败");
        for (relative, content) in logs {
            let path = root.join("logs").join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).expect("建日志子目录失败");
            std::fs::write(&path, content).expect("写日志失败");
        }
        root
    }

    #[test]
    fn collect_log_candidates_finds_nested_logs_and_skips_non_logs() {
        let root = temp_data_dir(
            "cands",
            &[
                ("20260101T000000/main.log", "a"),
                (
                    "20260102T000000/window1/exthost/trae.ai-code-completion/completion.log",
                    "b",
                ),
                // 非 .log 不能被当成候选
                ("20260102T000000/main.log.bak", "c"),
                ("20260102T000000/notes.txt", "d"),
            ],
        );
        let found = collect_log_candidates(&root);
        let names: Vec<String> = found
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(found.len(), 2, "应只收 .log：{names:?}");
        assert!(names.iter().all(|n| n.ends_with(".log")));
        // 深层目录里的那个也必须被找到——真实凭据正是在 exthost 深层。
        assert!(
            found.iter().any(|p| p
                .to_string_lossy()
                .replace('\\', "/")
                .contains("exthost/trae.ai-code-completion/completion.log")),
            "深层扩展日志未被递归找到: {found:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn collect_log_candidates_returns_empty_without_logs_dir() {
        let root = std::env::temp_dir().join(format!("trae-profile-nologs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        assert!(collect_log_candidates(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn collect_log_candidates_is_capped() {
        // 造出超过上限的日志文件，确认截断生效（否则长期使用的机器会扫上千个文件）。
        let root = std::env::temp_dir().join(format!("trae-profile-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for i in 0..(LOG_SCAN_MAX_FILES + 7) {
            let path = root
                .join("logs")
                .join(format!("run{i:04}"))
                .join("main.log");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "x").unwrap();
        }
        assert_eq!(collect_log_candidates(&root).len(), LOG_SCAN_MAX_FILES);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn read_capped_stops_at_limit_and_ignores_the_rest() {
        let root =
            std::env::temp_dir().join(format!("trae-profile-cap-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("big.log");
        std::fs::write(&path, b"0123456789").unwrap();

        assert_eq!(read_capped(&path, 4).unwrap(), b"0123");
        // 上限大于文件长度时必须完整读出，不能把文件读空。
        assert_eq!(read_capped(&path, 100).unwrap(), b"0123456789");
        assert!(read_capped(&root.join("missing.log"), 10).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 端到端：凭据只存在于扩展日志（`storage.json` / `state.vscdb` 无明文）时，
    /// `extract_local_jwt` 仍必须能取到它。
    ///
    /// 这是「为什么识别不到 Trae CN」的直接回归护栏 —— 修之前只扫两个登录态文件，
    /// 而 1.107.x 那两处已无明文，于是导入恒失败。
    ///
    /// 用 `APPDATA` 把「客户端数据目录」指向临时目录（Windows 上
    /// `platform::data_dir_base()` 优先读它），从而真正走一遍 `extract_local_jwt`。
    #[cfg(windows)]
    #[test]
    fn extract_local_jwt_falls_back_to_extension_log() {
        let exp = chrono::Utc::now().timestamp() + 3600;
        let payload = format!(r#"{{"exp":{exp},"data":{{"id":"9988776655443322"}}}}"#);
        let token = format!(
            "{}.{}.{}",
            base64url(r#"{"alg":"RS256","typ":"JWT"}"#),
            base64url(&payload),
            "c2lnbmF0dXJl"
        );

        let base =
            std::env::temp_dir().join(format!("trae-profile-appdata-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        // 候选目录名必须取自 `platform::data_dir_names()` 的固定列表
        // （★ issue #28 收敛后主候选是 `Trae CN` —— 老值 `TRAE SOLO CN` 已不在跨变体候选里）。
        let client = base.join(platform::data_dir_names()[0]);
        std::fs::create_dir_all(client.join("User").join("globalStorage")).unwrap();
        // 造一个「活跃标志」文件，使该候选按最近活跃排到第一。
        std::fs::write(
            client
                .join("User")
                .join("globalStorage")
                .join("storage.json"),
            r#"{"telemetry":{}}"#,
        )
        .unwrap();
        let log = client
            .join("logs")
            .join("20260917T174358")
            .join("window1")
            .join("exthost")
            .join("trae.ai-code-completion")
            .join("completion.log");
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        std::fs::write(
            &log,
            format!(
                r#"2026-09-17T17:44:00.000+08:00 [info] request: headers: {{"X-App-Id":"abc","Authorization":"Cloud-IDE-JWT {token}"}}"#
            ),
        )
        .unwrap();

        // 改进程级 `APPDATA`，必须持 env 锁；这里**不调** `HomeOverrideGuard::set()`
        // （那个是覆盖 BUDDY_SWITCH_HOME 的），故按仓库约定自行加锁。
        let _lock = crate::modules::config::env_lock();
        let original = std::env::var("APPDATA").ok();
        std::env::set_var("APPDATA", &base);

        let result = extract_local_jwt();

        match original {
            Some(value) => std::env::set_var("APPDATA", value),
            None => std::env::remove_var("APPDATA"),
        }
        let _ = std::fs::remove_dir_all(&base);

        let (uid, found) = result.expect("应能从扩展日志取到凭据");
        assert_eq!(uid, "9988776655443322");
        // 返回值是**完整请求头值**：明文兜底捞出的是裸 token，落库前统一补前缀
        // （与 tc 信封主来源、与 OAuth 路径三者同形）。
        assert_eq!(found, format!("Cloud-IDE-JWT {token}"));
    }

    /// `storage_device_entry_count` 必须**只**数 `iCubeAuthInfo://icube-dc:*` 前缀的键。
    ///
    /// 它不是业务逻辑，而是诊断文案的事实依据（「客户端是否在此目录启动过」）。
    /// 早先它数的是全部 `iCubeAuthInfo://*` 键，于是真机 `TRAE SOLO`（只有一个
    /// `icube-dc`、没有登录态副本）被诊断成「该客户端确实已登录」，与同一段文案里
    /// 「没有登录态副本键」**自相矛盾**。数多了会把「没登录」说成「登录了」，
    /// 两种错法都会把用户引向错误的排障方向。
    #[test]
    fn storage_device_entry_count_excludes_the_login_state_copy() {
        let root = std::env::temp_dir().join(format!("trae-device-count-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let global = root.join("User").join("globalStorage");
        std::fs::create_dir_all(&global).unwrap();
        let path = global.join("storage.json");
        std::fs::write(
            &path,
            r#"{
                "iCubeAuthInfo://icube-dc:2292929806738024": "tC\u0005\u0010AAAA",
                "iCubeAuthInfo://icube.cloudide": "tC\u0005\u0010BBBB",
                "iCubeAuthInfo://usertag": "tC\u0005\u0010CCCC",
                "telemetry.machineId": "abc",
                "icubeAuthInfo://icube-dc:lowercase": "should-not-count"
            }"#,
        )
        .unwrap();

        // 三个 iCube 键里只有一个是设备身份 —— 登录态副本与 usertag 都不算。
        assert_eq!(
            storage_device_entry_count(&root),
            1,
            "只有 icube-dc: 前缀算设备身份；登录态副本与 usertag 不得计入"
        );

        // 只有登录态副本、没有设备身份时必须是 0（反向：两者不能互相顶替）。
        std::fs::write(
            &path,
            r#"{"iCubeAuthInfo://icube.cloudide": "tC\u0005\u0010BBBB"}"#,
        )
        .unwrap();
        assert_eq!(
            storage_device_entry_count(&root),
            0,
            "登录态副本不得被当成设备身份"
        );

        // 三种退化输入都必须是 0，而不是 panic —— 诊断函数在读失败时也要能出文案。
        std::fs::write(&path, r#"{"iCubeAuthInfo://x":"y""#).unwrap();
        assert_eq!(storage_device_entry_count(&root), 0, "JSON 损坏时返回 0");
        std::fs::write(&path, r#"["not","an","object"]"#).unwrap();
        assert_eq!(storage_device_entry_count(&root), 0, "顶层不是对象时返回 0");
        let _ = std::fs::remove_file(&path);
        assert_eq!(storage_device_entry_count(&root), 0, "文件缺失时返回 0");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 诊断文案必须**可操作**：说清是哪条产品线、缺的是哪一类来源、下一步该做什么。
    ///
    /// 这是「用户反复重试导入」的根治点 —— 笼统的「没找到凭据」会让人以为是
    /// 代码 bug，而去重装客户端、重启、重登录，全都无效。
    #[test]
    fn diagnose_missing_credential_names_variant_and_next_step() {
        let root = std::env::temp_dir().join(format!("trae-diag-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("logs")).unwrap();
        let global = root.join("User").join("globalStorage");
        std::fs::create_dir_all(&global).unwrap();
        std::fs::write(
            global.join("storage.json"),
            r#"{"iCubeAuthInfo://icube.cloudide":"tC\u0005\u0010AAAA"}"#,
        )
        .unwrap();

        let text = diagnose_missing_credential(&root, TraeVariant::TraeWork);
        assert!(text.contains("OAuth"), "必须给出可行替代路径：{text}");
        // 该 fixture 只有登录态副本、**没有** `icube-dc` 设备身份 ⇒ 第三条 bullet
        // 必须说「没检测到设备身份」。设备身份与登录态是两件事，不得互相顶替。
        assert!(
            text.contains("未检测到设备身份"),
            "必须如实报告设备身份缺失：{text}"
        );
        assert!(
            text.contains("trae.ai-code-completion"),
            "必须点明缺失的明文来源：{text}"
        );
        assert!(
            text.contains(&root.display().to_string()),
            "必须回显实际检查的数据目录，便于用户核对：{text}"
        );
        assert!(
            text.lines().count() >= 4,
            "多行诊断才装得下三块信息，实际：{text}"
        );

        // 无 logs/ 时必须换一套说法（提示先启动客户端），不能照搬"有日志但没凭据"。
        std::fs::remove_dir_all(root.join("logs")).unwrap();
        let no_logs = diagnose_missing_credential(&root, TraeVariant::TraeWork);
        assert!(
            no_logs.contains("日志目录不存在"),
            "缺 logs/ 时应提示先启动客户端：{no_logs}"
        );

        // storage.json 整个不存在时必须换另一套说法：主来源缺失 + 从未在此目录启动过。
        std::fs::remove_file(global.join("storage.json")).unwrap();
        let no_storage = diagnose_missing_credential(&root, TraeVariant::TraeWork);
        assert!(
            no_storage.contains("没有 iCube 登录态副本键"),
            "缺 storage.json 时应报主来源缺失：{no_storage}"
        );
        assert!(
            no_storage.contains("未检测到设备身份"),
            "缺 storage.json 时应报设备身份缺失：{no_storage}"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 诊断标签必须严格等于**传入的变体**，不受全局探测影响。
    ///
    /// 这是 Bug 1 的文案护栏：旧实现调全局 `detected_variant()`，
    /// 于是「在 Trae Work 分区导入失败」会显示成 Trae CN（本机 CN 更活跃）。
    #[test]
    fn diagnose_missing_credential_label_follows_passed_variant_not_global_probe() {
        let root = std::env::temp_dir().join(format!("trae-diag-label-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        // 同一个目录、同一个 data_dir，只有变体不同 → 标签必须跟着变体走。
        let work = diagnose_missing_credential(&root, TraeVariant::TraeWork);
        assert!(
            work.contains(&format!("【{}】", TraeVariant::TraeWork.display_name())),
            "应显示传入变体的展示名 Trae Work：{work}"
        );
        assert!(
            !work.contains(&format!("【{}】", TraeVariant::Trae.display_name())),
            "不得出现另一条产品线的标签：{work}"
        );

        let cn = diagnose_missing_credential(&root, TraeVariant::Trae);
        assert!(
            cn.contains(&format!("【{}】", TraeVariant::Trae.display_name())),
            "应显示传入变体的展示名 Trae CN：{cn}"
        );
        assert!(
            !cn.contains(&format!("【{}】", TraeVariant::TraeWork.display_name())),
            "不得出现另一条产品线的标签：{cn}"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// **Bug 1 的核心回归护栏**：两条产品线目录都存在、且另一条更「活跃」时，
    /// `extract_local_jwt_for(TraeWork)` 必须**只读 TraeWork 的目录**，绝不回落到 Trae CN。
    ///
    /// 复现原始缺陷的关键在于「让 Trae CN 更活跃」—— 旧实现走跨变体的
    /// `detect_data_dir()`，会按最近活跃挑中 Trae CN，于是 TraeWork 分区的导入
    /// 读到了 Trae CN 的凭据。这里故意把 `Trae CN` 的 storage.json 造得更新。
    #[cfg(windows)]
    #[test]
    fn extract_local_jwt_for_reads_only_the_requested_variant() {
        // Trae Work 目录里的凭据（uid 归属 A）。
        let work_exp = chrono::Utc::now().timestamp() + 3600;
        let work_payload = format!(r#"{{"exp":{work_exp},"data":{{"id":"1111111111111111"}}}}"#);
        let work_token = format!(
            "{}.{}.{}",
            base64url(r#"{"alg":"RS256","typ":"JWT"}"#),
            base64url(&work_payload),
            "d29ya3NpZw"
        );

        // Trae CN 目录里的另一套凭据（uid 归属 B）——它会被造得更活跃。
        let cn_exp = chrono::Utc::now().timestamp() + 7200;
        let cn_payload = format!(r#"{{"exp":{cn_exp},"data":{{"id":"2222222222222222"}}}}"#);
        let cn_token = format!(
            "{}.{}.{}",
            base64url(r#"{"alg":"RS256","typ":"JWT"}"#),
            base64url(&cn_payload),
            "Y25zaWc"
        );

        let base = std::env::temp_dir().join(format!("trae-variant-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);

        let work_dir = base.join("TRAE SOLO CN");
        let work_log = work_dir
            .join("logs")
            .join("20260101T000000")
            .join("window1")
            .join("exthost")
            .join("trae.ai-code-completion")
            .join("completion.log");
        std::fs::create_dir_all(work_log.parent().unwrap()).unwrap();
        std::fs::write(
            &work_log,
            format!(r#"request: headers: {{"Authorization":"Cloud-IDE-JWT {work_token}"}}"#),
        )
        .unwrap();

        let cn_dir = base.join("Trae CN");
        let cn_log = cn_dir
            .join("logs")
            .join("20260101T000000")
            .join("window1")
            .join("exthost")
            .join("trae.ai-code-completion")
            .join("completion.log");
        std::fs::create_dir_all(cn_log.parent().unwrap()).unwrap();
        std::fs::write(
            &cn_log,
            format!(r#"request: headers: {{"Authorization":"Cloud-IDE-JWT {cn_token}"}}"#),
        )
        .unwrap();

        // 故意把 Trae CN 造得「更活跃」：更新的 storage.json（`data_dir_activity` 的判定依据）。
        let _lock = crate::modules::config::env_lock();
        let original = std::env::var("APPDATA").ok();
        std::env::set_var("APPDATA", &base);
        std::thread::sleep(std::time::Duration::from_millis(40));
        let cn_storage = cn_dir
            .join("User")
            .join("globalStorage")
            .join("storage.json");
        std::fs::create_dir_all(cn_storage.parent().unwrap()).unwrap();
        std::fs::write(&cn_storage, r#"{"telemetry":{}}"#).unwrap();

        let work_result = extract_local_jwt_for(TraeVariant::TraeWork);
        let cn_result = extract_local_jwt_for(TraeVariant::Trae);

        match original {
            Some(value) => std::env::set_var("APPDATA", value),
            None => std::env::remove_var("APPDATA"),
        }
        let _ = std::fs::remove_dir_all(&base);

        // 无论另一条产品线多活跃，TraeWork 请求都只能取到 TraeWork 的凭据。
        // 返回值是**完整请求头值**（主来源与明文兜底同形），故这里带前缀比对。
        let (work_uid, work_found) = work_result.expect("应取到 Trae Work 目录里的凭据");
        assert_eq!(work_uid, "1111111111111111", "不得回落到 Trae CN 的凭据");
        assert_eq!(work_found, format!("Cloud-IDE-JWT {work_token}"));

        // 反向也成立：Trae 请求只取自己目录里的凭据。
        let (cn_uid, cn_found) = cn_result.expect("应取到 Trae CN 目录里的凭据");
        assert_eq!(cn_uid, "2222222222222222");
        assert_eq!(cn_found, format!("Cloud-IDE-JWT {cn_token}"));
    }

    /// 该变体一个候选目录都不存在时，错误必须**指向该变体**，而不是含糊的「未检测到」。
    #[cfg(windows)]
    #[test]
    fn extract_local_jwt_for_reports_variant_specific_missing_dir() {
        // 空 base：两条产品线的目录都不存在。
        let base =
            std::env::temp_dir().join(format!("trae-variant-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let _lock = crate::modules::config::env_lock();
        let original = std::env::var("APPDATA").ok();
        std::env::set_var("APPDATA", &base);

        let error = extract_local_jwt_for(TraeVariant::TraeWork)
            .expect_err("两条候选目录都不存在时必须报错");
        let cn_error =
            extract_local_jwt_for(TraeVariant::Trae).expect_err("两条候选目录都不存在时必须报错");

        match original {
            Some(value) => std::env::set_var("APPDATA", value),
            None => std::env::remove_var("APPDATA"),
        }
        let _ = std::fs::remove_dir_all(&base);

        assert!(
            error.contains(TraeVariant::TraeWork.display_name()),
            "报错必须点名 Trae Work：{error}"
        );
        assert!(
            cn_error.contains(TraeVariant::Trae.display_name()),
            "报错必须点名 Trae CN：{cn_error}"
        );
    }

    /// 快照目录必须按变体分家，且**默认变体沿用旧目录名**（老用户快照零失效）。
    ///
    /// 反例（改坏会红）：若 `profiles_dir_for` 忽略变体、一律返回 `profiles/`，
    /// 则两条产品线的快照会互相可见 —— 更糟的是「恢复」会把一条产品线的登录态
    /// 灌进另一条产品线的客户端 userData。
    #[test]
    fn profile_paths_split_by_variant_and_default_reuses_legacy_name() {
        // 只断言 basename：这些是无参全局路径函数，每次调用都重读进程级
        // `BUDDY_SWITCH_HOME`。断言绝对路径会被并行跑的其它用例改 home 而"假红"
        // （症状是左右目录名差一个 PID 后缀），只比 basename 天然免疫。
        let cn = paths::profiles_dir_for(TraeVariant::TraeMerged);
        let global = paths::profiles_dir_for(TraeVariant::GlobalTraeMerged);

        // ★ issue #28：默认变体是 CN 合并版，目录名一律走 `profiles_<as_str>` 规则。
        //   老目录 `profiles` 不再是任何写路径的落点（它只是迁移来源），
        //   所以这里**不再**断言「默认变体沿用旧名」。
        assert_eq!(
            cn.file_name().and_then(|n| n.to_str()),
            Some("profiles_trae_merged"),
            "默认变体（CN 合并版）的目录名必须是 profiles_<as_str>"
        );
        assert_eq!(
            global.file_name().and_then(|n| n.to_str()),
            Some("profiles_global_trae_merged"),
            "国际合并版用独立目录名"
        );
        assert_ne!(cn, global, "两个区域的快照目录绝不该是同一个");

        // 单个账号的快照目录同样分家。
        assert_ne!(
            paths::profile_dir_for(TraeVariant::TraeMerged, "u1"),
            paths::profile_dir_for(TraeVariant::GlobalTraeMerged, "u1"),
            "同一个 uid 在两个区域下必须是两个槽位"
        );
    }

    /// 「当前活跃账号」是**每条产品线各自的事实**，不能共用一份。
    ///
    /// 反例（改坏会红）：`current_account_for` 忽略变体 → 两条线互相冒充，
    /// UI 上会把 A 线的当前账号显示成 B 线的。
    #[test]
    fn current_account_is_tracked_per_variant() {
        let dir = std::env::temp_dir().join(format!("trae-cur-acct-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        set_current_account_for(TraeVariant::TraeWork, "u-work").unwrap();
        set_current_account_for(TraeVariant::Trae, "u-cn").unwrap();

        assert_eq!(
            current_account_for(TraeVariant::TraeWork).as_deref(),
            Some("u-work")
        );
        assert_eq!(
            current_account_for(TraeVariant::Trae).as_deref(),
            Some("u-cn")
        );

        // 覆盖其中一条不得影响另一条。
        set_current_account_for(TraeVariant::Trae, "u-cn-2").unwrap();
        assert_eq!(
            current_account_for(TraeVariant::TraeWork).as_deref(),
            Some("u-work"),
            "改 Trae CN 的当前账号把 Trae Work 的也改了 —— 这就是串味"
        );
    }

    /// 快照列表必须按变体分家：A 线写的槽位，B 线列不出来。
    #[test]
    fn list_profiles_is_scoped_to_the_variant() {
        let dir = std::env::temp_dir().join(format!("trae-list-prof-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        // 只往 Trae CN 的目录里放一个槽位。
        let cn_slot = paths::profiles_dir_for(TraeVariant::Trae).join("cn-only");
        std::fs::create_dir_all(&cn_slot).unwrap();
        std::fs::write(cn_slot.join("marker.txt"), b"x").unwrap();

        let cn_slots: Vec<String> = list_profiles_for(TraeVariant::Trae)
            .into_iter()
            .map(|info| info.slot)
            .collect();
        let work_slots: Vec<String> = list_profiles_for(TraeVariant::TraeWork)
            .into_iter()
            .map(|info| info.slot)
            .collect();

        assert!(
            cn_slots.contains(&"cn-only".to_string()),
            "Trae CN 应看到自己的槽位"
        );
        assert!(
            !work_slots.contains(&"cn-only".to_string()),
            "Trae Work 看到了 Trae CN 的槽位 —— 这就是串味"
        );
    }

    /// `overview` 的每个字段都必须取自**传入变体**（不能只有槽位列表分家）。
    ///
    /// ## 为什么从 `HomeOverrideGuard` 换成 `TempEnv`（★ 2026-09-24）
    ///
    /// `currentAccount` 改为「客户端优先」之后，本用例会去读**客户端 userData**
    /// （`platform::data_dir_base()` 在 Windows 上读 `APPDATA`）。只隔离
    /// `BUDDY_SWITCH_HOME` 的旧写法于是会读到**真机**的 Trae 目录 ——
    /// 真机上恰好登着账号时，`TraeWork` 那两条 `None` 断言就会红。
    /// 这正是 [`crate::modules::trae::test_support`] 模块头第 3 条错法
    /// （「只隔离其中一个变量」）的现场，故改用 `TempEnv`（两个变量一起隔离）。
    ///
    /// fixture 只铺 `iCubeAuthInfo://icube-dc:*` 设备凭证、**没有** cloudide 信封
    /// ⇒ 客户端探测必然读空，本用例断言的就仍是「记账文件按变体分家」这一件事。
    #[test]
    fn overview_is_scoped_to_the_variant() {
        let _env = crate::modules::trae::test_support::TempEnv::with_device_fixture();

        set_current_account_for(TraeVariant::Trae, "u-cn").unwrap();
        let cn_slot = paths::profiles_dir_for(TraeVariant::Trae).join("u-cn");
        std::fs::create_dir_all(&cn_slot).unwrap();

        let cn = overview_for(TraeVariant::Trae);
        let work = overview_for(TraeVariant::TraeWork);

        assert_eq!(
            cn.get("currentAccount").and_then(Value::as_str),
            Some("u-cn")
        );
        assert_eq!(
            work.get("currentAccount").and_then(Value::as_str),
            None,
            "Trae Work 的当前账号是空的，不该读到 Trae CN 的"
        );
        assert_eq!(
            cn.get("profiles").and_then(Value::as_array).map(Vec::len),
            Some(1)
        );
        assert_eq!(
            work.get("profiles").and_then(Value::as_array).map(Vec::len),
            Some(0)
        );
        // `dataDir` 也必须是该变体的视角。
        assert_ne!(
            cn.get("dataDir").and_then(Value::as_str),
            work.get("dataDir").and_then(Value::as_str),
            "两条产品线的客户端数据目录本就不同，overview 不该共用"
        );
    }

    /// ★ 状态条的「已登录」必须来自**客户端**，而不是本应用的记账文件。
    ///
    /// ## 对应用户报障
    ///
    /// 「TraeWork 登录了还显示未登录」。真因：标记只读 `current_account.txt`，
    /// 而它只在「切换」与「保存登录态」两条路径上写 —— 用户走「OAuth 网页登录」
    /// （只落账号库）或在客户端里自己登录，标记就永远是「未登录」。
    ///
    /// ## 反例（改坏会红）
    ///
    /// 把 `overview_for` 的取值改回 `current_account_for(variant)` ⇒ 本用例第一段断言红。
    ///
    /// ## 为什么用「末位候选装着登录态」
    ///
    /// 与真机同形（首位 `TRAE SOLO CN`、登录态只在其一）。若实现退化成读
    /// `snapshot_data_dir_for`（首个存在的候选），就会读到一个**没有信封**的目录 ⇒
    /// 报「未登录」⇒ 本用例红。这正是「目录选择必须与导入侧同源」的护栏。
    #[cfg(windows)]
    #[test]
    fn overview_reports_the_client_login_even_without_a_bookkeeping_file() {
        let exp = chrono::Utc::now().timestamp() + 3600;
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let count = platform::data_dir_names_for(variant).len();

        // 全部候选都存在；**只有末位**装着登录态、且它最活跃。
        let mut cells = vec![(true, false, false); count];
        cells[count - 1] = (true, true, true);
        let grid = icube::test_support::write_selection_grid(&env.appdata(), variant, &cells, exp);
        let client_uid = grid.cells[count - 1].user_id.clone();

        // 前置：**没有**记账文件（复现用户现场）。这一条不过，本用例就证明不了什么。
        assert_eq!(
            current_account_for(variant),
            None,
            "前置：必须没有 current_account.txt，否则复现不出用户现场"
        );

        let value = overview_for(variant);
        assert_eq!(
            value.get("currentAccount").and_then(Value::as_str),
            Some(client_uid.as_str()),
            "客户端登着 {client_uid}，状态条不得报「未登录」"
        );
        // 展示名键必须仍在（值可以是 null：账号库还没采集到这条记录）。
        assert!(
            value.get("currentAccountName").is_some(),
            "currentAccountName 键不得缺失"
        );
    }

    /// ★ 展示端**不得**走明文兜底：客户端没有登录态时，日志里的旧 token 不算「已登录」。
    ///
    /// ## 为什么这条必须单独钉（R6 在**展示**侧的对应物）
    ///
    /// [`local_login_from_dir`] 在「该目录没有信封**键**」时会去扫 `logs/` 里的明文 ——
    /// 那是**跨账号留存**的：客户端切换过账号之后，上一账号的 token 仍在日志里。
    /// 导入侧早已按「键存在与否」收口（R6）。展示侧若图省事直接调 `local_login_from_dir`，
    /// 就会把一个**客户端此刻并未登录**的账号报成「已登录: 那个人」——
    /// 比报「未登录」更坏：用户会以为切换器管着那个账号。
    ///
    /// 反例：把 `client_login_uid_for` 的实现换成 `local_login_from_dir` ⇒ 本用例红。
    #[cfg(windows)]
    #[test]
    fn overview_never_reports_a_plaintext_log_token_as_the_current_login() {
        let exp = chrono::Utc::now().timestamp() + 3600;
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;

        // 客户端**没有**登录态信封（只有设备无关的普通键），但日志里躺着一条有效 token。
        let count = platform::data_dir_names_for(variant).len();
        let cells = vec![(true, false, true); count];
        let _grid = icube::test_support::write_selection_grid(&env.appdata(), variant, &cells, exp);
        write_stale_plaintext_logs(&env, variant, "5555555555555555", exp);

        let value = overview_for(variant);
        assert_eq!(
            value.get("currentAccount"),
            Some(&Value::Null),
            "日志里的旧 token 不得被当成「当前登录」——那会把上一账号报成当前账号"
        );
    }

    /// 客户端打包后的 JS（模板串 `Cloud-IDE-JWT ${e}`）不得被误当成凭据。
    #[test]
    fn scan_jwt_tokens_ignores_js_templates() {
        let js = r#"if(n.headers={...t.headers,Authorization:`Cloud-IDE-JWT ${e}`},null==a)"#;

        assert!(
            scan_jwt_tokens(js).is_empty(),
            "JS 模板串被误判成 token：{:?}",
            scan_jwt_tokens(js)
        );
    }

    fn base64url(input: &str) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let bytes = input.as_bytes();
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
            out.push(TABLE[(n >> 18) as usize & 63] as char);
            out.push(TABLE[(n >> 12) as usize & 63] as char);
            if chunk.len() > 1 {
                out.push(TABLE[(n >> 6) as usize & 63] as char);
            }
            if chunk.len() > 2 {
                out.push(TABLE[n as usize & 63] as char);
            }
        }
        out
    }

    #[test]
    fn format_size_is_human_readable() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(2048), "2.0 KB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_size(3 * 1024 * 1024 * 1024), "3.00 GB");
    }

    #[test]
    fn switch_rejects_unsafe_or_missing_target_without_touching_client() {
        // 关键护栏：目标非法/快照缺失时必须在「关闭客户端」之前就失败，
        // 不能留下「客户端已关但没恢复」的中间态。
        let options = SwitchOptions {
            user_id: "../escape".into(),
            ..Default::default()
        };
        let outcome = switch_account(&options, |_| {});
        assert!(!outcome.success);
        assert!(outcome.error.is_some());
        let stages: Vec<&str> = outcome.steps.iter().map(|s| s.stage).collect();
        assert!(stages.contains(&"fatal"));
        assert!(!stages.contains(&"stop"), "不应关闭客户端: {stages:?}");
        assert!(!stages.contains(&"restore"));
    }

    #[test]
    fn switch_reports_missing_snapshot_as_fatal() {
        // ★ 预检查现在会在「槽位缺失」时**补搬一次历史池**（issue #152）⇒ 必须隔离 home，
        //   否则单测会读/写用户真实的 `~/.buddy-switch/trae`（测试纪律：无参全局路径函数）。
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-switch-missing-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("临时 home 应能创建");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);

        let options = SwitchOptions {
            user_id: "definitely_no_such_account_slot".into(),
            launch: true,
            proxy_port: None,
            reset_device: false,
            variant: TraeVariant::default(),
        };
        let outcome = switch_account(&options, |_| {});
        assert!(!outcome.success);
        // 文案本身由 `missing_snapshot_reason_distinguishes_cannot_save_from_not_saved`
        // 分两支钉住（这里取哪一支取决于**本机有没有该变体的客户端数据目录**，
        // 断言具体措辞会让本用例在换台机器后假失败）。本用例只管三件事：
        // 失败原因**点明是哪个账号**、直接 fatal、**不碰客户端**。
        let error = outcome.error.expect("失败必须给出原因");
        assert!(
            error.contains("definitely_no_such_account_slot"),
            "失败原因必须点明是哪个账号（否则用户无从下手）: {error}"
        );
        let stages: Vec<&str> = outcome.steps.iter().map(|s| s.stage).collect();
        // 预检查失败 → 直接 fatal，不进入停止/恢复流程
        assert_eq!(stages.first().copied(), Some("fatal"));
        assert!(!stages.contains(&"stop"));
    }

    /// ★ 「客户端当前登录态是否完整」必须认**服务端下发的那份缓存**在不在。
    ///
    /// 反例（改坏会红）：把判据改成「只看 `cloudide` 在不在」⇒ 被写坏的那份
    /// （有 `cloudide`、**没有** `iCubeServerData`）会被判成完整，于是它被写回槽位，
    /// 用户切到该账号又变成未登录 —— 这正是 2026-09-29 的第二次报障。
    #[test]
    fn client_state_completeness_requires_the_server_data_cache() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-state-complete-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(dir.join("User").join("globalStorage")).expect("建临时 userData");
        let storage = icube::storage_path_in_dir(&dir);

        // ① 完整：两个键都在（真机 9 键状态的必要项）。
        std::fs::write(
            &storage,
            r#"{"iCubeAuthInfo://icube.cloudide":"x","iCubeServerData://icube.cloudide":"{}"}"#,
        )
        .expect("铺完整态");
        assert!(client_state_looks_complete(&dir), "两个键都在必须判为完整");

        // ② 被写坏的：只有 `cloudide` —— 复刻 2026-09-29 那份 7 键状态。
        std::fs::write(&storage, r#"{"iCubeAuthInfo://icube.cloudide":"x"}"#).expect("铺坏态");
        assert!(
            !client_state_looks_complete(&dir),
            "缺服务端数据必须判为**不完整**（否则坏状态会被回灌进槽位）"
        );

        // ③ 读不到 / 不是 JSON ⇒ 一律不完整（宁可少写一次槽位，也不要把坏状态灌进去）。
        std::fs::remove_file(&storage).expect("删 storage");
        assert!(!client_state_looks_complete(&dir));
        std::fs::write(&storage, "not json").expect("铺非 JSON");
        assert!(!client_state_looks_complete(&dir));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ★ 写前留档必须**只增不改**：连续两次留档要得到**两个**文件，内容各自保留。
    ///
    /// 反例（改坏会红）：文件名不带时间戳（或同名直接覆盖）⇒ 第二次盖掉第一次，
    /// `assert_ne!(first, second)` 失败。**这条正是 2026-09-29 事故缺的那块**：
    /// `last` 槽位每切一次就被整体覆盖，于是「唯一一份原始登录态」没有副本可回退，
    /// 只能拿账号库里的 JWT 重建一份**残缺**的。
    #[test]
    fn backup_storage_before_write_never_overwrites() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-storage-backup-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let client = home.join("TRAE SOLO CN");
        std::fs::create_dir_all(client.join("User").join("globalStorage"))
            .expect("建临时 userData");
        let storage = icube::storage_path_in_dir(&client);
        let guard = crate::modules::config::HomeOverrideGuard::set(&home);

        std::fs::write(&storage, r#"{"first":1}"#).expect("铺第一版");
        let first =
            backup_storage_before_write(&client, TraeVariant::TraeWork).expect("第一次留档");
        std::fs::write(&storage, r#"{"second":2}"#).expect("铺第二版");
        let second =
            backup_storage_before_write(&client, TraeVariant::TraeWork).expect("第二次留档");

        assert_ne!(first, second, "两次留档必须是两个文件，不能互相覆盖");
        assert_eq!(
            std::fs::read_to_string(&first).expect("读第一份"),
            r#"{"first":1}"#,
            "第一份的内容必须原样留着"
        );
        assert_eq!(
            std::fs::read_to_string(&second).expect("读第二份"),
            r#"{"second":2}"#
        );

        drop(guard);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// ★ 留档不能无限增长：只保留文件名最大的 `keep` 份（文件名即 UTC 时间戳 ⇒ 字典序 = 时间序）。
    #[test]
    fn prune_storage_backups_keeps_the_newest() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-storage-prune-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("建临时目录");
        for name in ["c.json", "a.json", "d.json", "b.json"] {
            std::fs::write(dir.join(name), "x").expect("铺留档");
        }
        prune_storage_backups(&dir, 2).expect("裁剪");
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .expect("列目录")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        left.sort();
        assert_eq!(
            left,
            vec!["c.json".to_string(), "d.json".to_string()],
            "必须保留文件名最大的两份"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ★ 预检查失败的两支文案：**有数据目录** ⇒ 让用户去保存；**没有** ⇒ 必须解释为什么存不了。
    ///
    /// 反例（改坏会红）：两支合并回一句「请先保存该账号的登录态」—— 那在「客户端装了
    /// 但从没启动过」的机器上是**死循环**（保存同样做不到），正是 2026-09-29 的报障现场：
    /// 用户看到「切换TraeCode账号完成」，而真机后端其实返回 `success:false`。
    ///
    /// 判据 `can_save` 是显式入参，因此**两支都能在本机被跑到**（不受本机装没装影响），
    /// 不会退化成「只有一支恒真的空护栏」。
    /// ★ issue #152：快照躺在**历史池**里时，失败文案必须指出它**实际在哪**。
    ///
    /// 报告原文（macOS 国内版）：「说什么登陆态快照不存在，请先保存该账号的登陆态」——
    /// 用户早就存过，只是存在合并前的池子里。文案不给位置，下一轮只能继续猜。
    #[test]
    fn missing_snapshot_reason_points_at_where_the_snapshot_actually_is() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-missing-hint-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("临时 home 应能创建");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);

        // 历史池（合并前 CN TraeWork 的目录名）里有一份该账号的快照。
        let legacy = paths::trae_dir().join("profiles").join("u-legacy");
        std::fs::create_dir_all(&legacy).unwrap();

        let message = missing_snapshot_reason(TraeVariant::default(), "u-legacy", true);
        assert!(message.contains("u-legacy"), "{message}");
        assert!(
            message.contains(&legacy.display().to_string()),
            "必须把快照**实际**的路径报出来（否则用户/维护者只能继续猜）: {message}"
        );
        assert!(
            message.contains("另一条产品线") || message.contains("另一个区域"),
            "要点明「可能是区域/产品线不对」这条最可能的原因: {message}"
        );

        // 真的没存过 ⇒ 不加尾巴（不许编一个位置出来）。
        let none = missing_snapshot_reason(TraeVariant::default(), "u-never-saved", true);
        assert!(!none.contains("实际在"), "{none}");
    }

    /// 快照位置查询必须**跨区域**看：国内版账号被建到国际版上是最常见的误配。
    #[test]
    fn snapshot_locations_look_across_regions() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-missing-regions-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("临时 home 应能创建");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);

        let cn = paths::profiles_dir_for(TraeVariant::default()).join("u-both");
        std::fs::create_dir_all(&cn).unwrap();
        let global = paths::trae_dir()
            .join("profiles_global_trae_merged")
            .join("u-both");
        std::fs::create_dir_all(&global).unwrap();

        let found = snapshot_locations_for("u-both");
        assert!(found.contains(&cn), "{found:?}");
        assert!(found.contains(&global), "跨区域也要报出来: {found:?}");
        assert!(snapshot_locations_for("u-nowhere").is_empty());
    }

    #[test]
    fn missing_snapshot_reason_distinguishes_cannot_save_from_not_saved() {
        // 第二支会经 `platform::data_dir_missing_reason` → `detect_install_for` → `settings::load()`
        // 读 `store_dir()`，必须持 env 锁（见验证纪律「无参全局路径函数」一条）。
        let _lock = crate::modules::config::env_lock();
        let variant = TraeVariant::default();
        let target = "u-target";

        let saved_able = missing_snapshot_reason(variant, target, true);
        assert!(saved_able.contains(target), "{saved_able}");
        assert!(
            saved_able.contains("请先保存该账号的登录态"),
            "有数据目录 ⇒ 结论就是「去保存」: {saved_able}"
        );
        assert!(
            !saved_able.contains("无法保存"),
            "有数据目录时不得说存不了: {saved_able}"
        );

        let cannot_save = missing_snapshot_reason(variant, target, false);
        assert!(cannot_save.contains(target), "{cannot_save}");
        assert!(
            !cannot_save.contains("请先保存该账号的登录态"),
            "没有数据目录时不得再让用户去保存（那是死循环）: {cannot_save}"
        );
        // 复用 `data_dir_missing_reason` 的结论：两处不得各说一套（改坏任一侧即红）。
        assert!(
            cannot_save.contains(&platform::data_dir_missing_reason(variant)),
            "第二支必须逐字复用 data_dir_missing_reason 的结论: {cannot_save}"
        );
        // 两支必须**真的不同** —— 否则「分两支」是假的。
        assert_ne!(saved_able, cannot_save);
    }

    /// ★ issue #152 第二轮：**哪里都没有**该账号的快照时（报障截图的形态），文案必须
    /// 交代「保存拷的是客户端此刻的登录态」+「查过哪些池」。
    ///
    /// 反例（改坏会红）：只留一句「请先保存该账号的登录态」—— 用户以为自己早就存过，
    /// 只会对着同一个按钮反复点，而每次都得到同一句话。
    #[test]
    fn missing_snapshot_reason_explains_what_saving_actually_copies() {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-missing-prereq-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&home).expect("临时 home 应能创建");
        let _guard = crate::modules::config::HomeOverrideGuard::set(&home);

        let message = missing_snapshot_reason(TraeVariant::default(), "u-absent", true);
        assert!(message.contains("u-absent"), "{message}");
        assert!(
            message.contains("客户端此刻"),
            "必须点明「保存」拷的是客户端当前的登录态，不是账号库里的凭据: {message}"
        );
        assert!(
            message.contains("已查过的池"),
            "必须列出查过的池（否则用户以为工具没找对地方）: {message}"
        );
        // 空池上也**不许**编一个位置出来。
        assert!(!message.contains("实际在"), "{message}");
    }

    #[test]
    fn safe_slot_rejects_traversal_slots() {
        for bad in ["..", "../x", "a/b", "", "a\\b"] {
            assert!(!paths::safe_slot_name(bad), "{bad} 不应通过校验");
        }
        assert!(delete_slot("../x").unwrap_err().contains("非法"));
    }

    #[test]
    fn delete_slot_is_idempotent() {
        // 不存在的槽位删除应当成功（幂等），而不是报错。
        let slot = format!("__nonexistent_slot_{}", std::process::id());
        assert!(delete_slot(&slot).is_ok());
        assert!(delete_slot(&slot).is_ok());
    }

    #[test]
    fn copy_dir_recursive_copies_nested_tree() {
        let base = std::env::temp_dir().join(format!("trae-copy-{}", std::process::id()));
        let source = base.join("src");
        let target = base.join("dst");
        std::fs::create_dir_all(source.join("nested")).unwrap();
        std::fs::write(source.join("a.txt"), b"a").unwrap();
        std::fs::write(source.join("nested").join("b.txt"), b"b").unwrap();

        let copied = copy_dir_recursive(&source, &target).unwrap();
        assert_eq!(copied, 2);
        assert!(target.join("a.txt").is_file());
        assert!(target.join("nested").join("b.txt").is_file());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn copy_entry_replaces_existing_directory_instead_of_merging() {
        // 目录类条目必须整体替换：合并会把目标账号的残留凭据留在快照里。
        let base = std::env::temp_dir().join(format!("trae-replace-{}", std::process::id()));
        let source = base.join("src");
        let target = base.join("dst");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(source.join("new.txt"), b"n").unwrap();
        std::fs::write(target.join("stale.txt"), b"s").unwrap();

        copy_entry(&source, &target, EntryKind::Dir).unwrap();
        assert!(target.join("new.txt").is_file());
        assert!(!target.join("stale.txt").exists(), "旧文件必须被整体替换掉");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn copy_entry_skips_missing_source_without_error() {
        let base = std::env::temp_dir().join(format!("trae-missing-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&base);
        let copied = copy_entry(
            &base.join("nope.txt"),
            &base.join("out.txt"),
            EntryKind::File,
        )
        .unwrap();
        assert_eq!(copied, 0);
        assert!(!base.join("out.txt").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn switch_step_json_is_camel_case_and_shaped_for_ndjson() {
        let step = SwitchStep::new("restore", "ok", "已恢复");
        let value = step.to_json();
        assert_eq!(value.get("stage").unwrap().as_str(), Some("restore"));
        assert_eq!(value.get("status").unwrap().as_str(), Some("ok"));
        assert!(value.get("time").is_some());
        assert!(value.get("message").is_some());
    }

    #[test]
    fn profile_info_json_exposes_size_text() {
        let info = ProfileInfo {
            slot: "123".into(),
            size_bytes: 2048,
            file_count: 3,
            last_modified: "2026-01-01 00:00:00".into(),
        };
        let value = info.to_json();
        assert_eq!(value.get("sizeBytes").unwrap().as_u64(), Some(2048));
        assert_eq!(value.get("sizeText").unwrap().as_str(), Some("2.0 KB"));
        assert_eq!(value.get("fileCount").unwrap().as_u64(), Some(3));
        assert!(value.get("size_bytes").is_none());
    }

    /// `currentAccountName` 取自账号库：查得到给名字，查不到给 **`null`**（键始终在）。
    ///
    /// 反例（改坏会红）：
    /// - 把 uid 当展示名下发 → 界面又变回那串 16 位数字，正是本次要修的；
    /// - 查不到时伪造「未知账号」这类**非空**文案 → 调用方再也分不清
    ///   「真有个叫未知账号的人」与「库里没有这条记录」；
    /// - 展示名覆盖身份字段 → 前端的相等比较会在改名后失配。
    #[test]
    fn overview_resolves_current_account_name_from_the_library() {
        let _env = crate::modules::trae::test_support::TempEnv::with_device_fixture();
        let variant = TraeVariant::Trae;
        set_current_account_for(variant, "u-named").unwrap();

        // 库里还没有这条记录（用户刚在客户端里登录、尚未采集）⇒ 键在、值为 null。
        let before = overview_for(variant);
        assert_eq!(before.get("currentAccountName"), Some(&Value::Null));
        assert_eq!(
            before.get("currentAccount").and_then(Value::as_str),
            Some("u-named")
        );

        let mut file = account::load_accounts_for(variant);
        file.accounts.push(account::RawAccount {
            name: "JackDev".into(),
            user_id: Some("u-named".into()),
            jwt: String::new(),
            refresh_token: None,
            added_at: None,
            updated_at: None,
            remark: None,
        });
        account::save_accounts_for(variant, &file).unwrap();

        let after = overview_for(variant);
        assert_eq!(
            after.get("currentAccountName").and_then(Value::as_str),
            Some("JackDev")
        );
        // 身份字段**不因展示名而变**：卡片上的相等比较靠它。
        assert_eq!(
            after.get("currentAccount").and_then(Value::as_str),
            Some("u-named")
        );
    }

    #[test]
    fn overview_never_panics() {
        let value = overview();
        for key in [
            "profiles",
            "currentAccount",
            // 展示名：**必须有这个键**（值可以是 `null`）—— 前端按它渲染
            // 「已登录: <名字>」，键缺失会让界面回落到 uid，静默退化成本次要修的样子。
            "currentAccountName",
            "dataDir",
            "clientRunning",
            "coreEntryCount",
        ] {
            assert!(value.get(key).is_some(), "缺少字段 {key}");
        }
        assert!(value.get("profiles").unwrap().is_array());
    }

    #[test]
    fn scan_extracts_prefixed_jwt_from_json_text() {
        let text = r#"{"trae.auth":"Cloud-IDE-JWT eyJhbGciOiJIUzI1NiJ9.eyJkYXRhIjp7ImlkIjoiNzUxMjM0NTY3ODkwMTIzNDU2NyJ9fQ.sig"}"#;
        let tokens = scan_jwt_tokens(text);
        assert_eq!(tokens.len(), 1);
        assert!(tokens[0].starts_with("eyJhbGciOiJIUzI1NiJ9."));
    }

    #[test]
    fn scan_tolerates_binary_noise_and_dedupes() {
        // 模拟 SQLite 二进制内容：JWT 前后有非 UTF-8 字节，且同一 token 出现两次。
        let token = "header111.payload222.signature333";
        let text =
            format!("\u{fffd}\u{0}Cloud-IDE-JWT {token}\u{1}\u{2}again Cloud-IDE-JWT {token}",);
        let tokens = scan_jwt_tokens(&text);
        assert_eq!(tokens, vec![token.to_string()], "同 token 必须去重");
    }

    #[test]
    fn scan_ignores_incomplete_tokens() {
        // 只有两段的半截匹配、以及没有点的噪声，都必须被过滤。
        let text = "Cloud-IDE-JWT only.two Cloud-IDE-JWT nodots Cloud-IDE-JWT a.b.c";
        let tokens = scan_jwt_tokens(text);
        assert_eq!(tokens, vec!["a.b.c".to_string()]);
    }

    #[test]
    fn scan_stops_token_at_non_base64_boundary() {
        // token 之后紧跟引号/逗号时，不能把引号吞进 token。
        let text = r#"k":"Cloud-IDE-JWT aaa.bbb.ccc","next":1"#;
        assert_eq!(scan_jwt_tokens(text), vec!["aaa.bbb.ccc".to_string()]);
    }

    // -----------------------------------------------------------------------
    // 导入来源：tc 信封（主来源）
    // -----------------------------------------------------------------------

    /// 从 fixture 列表里挑出某个变体的候选目录对应的 `userId`。
    fn fixture_uids(fixtures: &[(String, String)], variant: TraeVariant) -> Vec<String> {
        let names = platform::data_dir_names_for(variant);
        fixtures
            .iter()
            .filter(|(_, name)| names.contains(&name.as_str()))
            .map(|(uid, _)| uid.clone())
            .collect()
    }

    /// 往该变体**每一个**候选目录的扩展日志里写一条**仍然有效**的明文 token。
    ///
    /// 写进全部候选（而不是某一个）是刻意的：用例于是**不依赖**目录选择器选中哪一个 ——
    /// 无论选中谁，明文来源都"看得到"那个 token，R6 的收口若失效就必然被这条用例抓住。
    #[cfg(windows)]
    fn write_stale_plaintext_logs(
        env: &crate::modules::trae::test_support::TempEnv,
        variant: TraeVariant,
        uid: &str,
        exp: i64,
    ) {
        let token = icube::test_support::bare_jwt(uid, exp);
        for name in platform::data_dir_names_for(variant) {
            let log = env
                .appdata()
                .join(name)
                .join("logs")
                .join("20260918T000000")
                .join("window1")
                .join("exthost")
                .join("trae.ai-code-completion")
                .join("completion.log");
            std::fs::create_dir_all(log.parent().unwrap()).unwrap();
            std::fs::write(
                &log,
                format!(r#"{{"Authorization":"Cloud-IDE-JWT {token}"}}"#),
            )
            .unwrap();
        }
    }

    /// ★ Trae Work 的「导入本机账号」必须成功：凭据**只在 tc 信封里**时也要能导入。
    ///
    /// fixture 刻意做成「只有 tc 信封」：没有 `icube-dc` 设备凭证、没有任何明文
    /// `Cloud-IDE-JWT`、**连 `logs/` 目录都没有** —— 这正是 `TRAE SOLO CN`
    /// （Trae Work）的真机形态（实测 355 个日志文件、0 个 `completion.log`、0 处明文）。
    ///
    /// 修之前该产品线**恒导入失败**：旧实现只扫明文，而明文在它身上不存在。
    /// 反向验证：删掉 `extract_local_jwt_for` 里取主来源那一步，本用例必红。
    #[cfg(windows)]
    #[test]
    fn extract_local_jwt_reads_the_icube_envelope_when_no_plaintext_exists() {
        let exp = chrono::Utc::now().timestamp() + 3600;
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let fixtures = icube::test_support::write_cloudide_only_user_data(&env.appdata(), exp);

        let work_uids = fixture_uids(&fixtures, TraeVariant::TraeWork);
        let cn_uids = fixture_uids(&fixtures, TraeVariant::Trae);
        // 候选目录数 = 该程序位的 userData 名候选数。
        // TraeWork 仍是 2（`TRAE SOLO CN` + 国际版那条 `TRAE SOLO`，登记的待修重叠）；
        // **Trae CN 从 2 变成 1**（2026-09-28，issue #3）：裸名 `Trae` 已归国际版
        // TraeCode，不再是国内 TraeCode 的次候选 —— 见 `variant::TRAE_CN_SPEC`。
        assert_eq!(work_uids.len(), 2, "Trae Work 应有两个候选目录");
        assert_eq!(cn_uids.len(), 1, "Trae CN 只有一个候选目录（Trae CN）");

        let (work_uid, work_header) =
            extract_local_jwt_for(TraeVariant::TraeWork).expect("Trae Work 必须能从 tc 信封导入");
        let (cn_uid, cn_header) =
            extract_local_jwt_for(TraeVariant::Trae).expect("Trae CN 必须能从 tc 信封导入");

        assert!(
            work_uids.contains(&work_uid),
            "读到了别的目录的账号：{work_uid}"
        );
        assert!(cn_uids.contains(&cn_uid), "读到了别的目录的账号：{cn_uid}");
        assert_ne!(work_uid, cn_uid, "两条产品线必须各自读到自己的目录");

        // 落库形态：**完整请求头值**（含 `Cloud-IDE-JWT ` 前缀），与 OAuth 路径一致。
        for (label, header) in [("TraeWork CN", &work_header), ("TraeCode CN", &cn_header)] {
            assert!(
                header.starts_with("Cloud-IDE-JWT "),
                "{label} 的落库值必须含前缀，实际：{header}"
            );
            assert_eq!(
                header.matches('.').count(),
                2,
                "{label} 补前缀后仍应是三段 JWT：{header}"
            );
        }
        // 前缀之后必须**逐字**等于信封里那个裸 token（证明是「补前缀」而不是另造）。
        assert_eq!(
            jwt::normalize(&work_header),
            icube::test_support::bare_jwt(&work_uid, exp),
            "前缀后必须逐字等于信封里的裸 token"
        );
    }

    /// ★ tc 信封**优先于**明文兜底 —— 「切换后账号不变」的直接护栏。
    ///
    /// 场景：客户端当前登录的是 A（tc 信封里是 A），但 `logs/` 里残留着上一账号 B
    /// 的明文 token，且 **B 的 `exp` 更晚**。旧实现按 `exp` 取最大 ⇒ 导入到 B。
    /// tc 信封才是客户端**当前**登录态，因此必须返回 A。
    #[cfg(windows)]
    #[test]
    fn extract_local_jwt_prefers_icube_envelope_over_stale_plaintext_log() {
        let now = chrono::Utc::now().timestamp();
        let env = crate::modules::trae::test_support::TempEnv::empty();
        // A：信封里的当前登录态（exp 较近）。
        let fixtures =
            icube::test_support::write_cloudide_only_user_data(&env.appdata(), now + 600);
        let work_uids = fixture_uids(&fixtures, TraeVariant::TraeWork);

        // B：上一账号，明文残留在**每一个** Trae Work 候选目录的日志里，且 exp 更晚
        //    （这样用例不依赖 `select_data_dir_for` 选中哪个候选目录）。
        let stale_uid = "1111222233334444";
        let stale = icube::test_support::bare_jwt(stale_uid, now + 86_400);
        for name in platform::data_dir_names_for(TraeVariant::TraeWork) {
            let log = env
                .appdata()
                .join(name)
                .join("logs")
                .join("20260918T000000")
                .join("window1")
                .join("exthost")
                .join("trae.ai-code-completion")
                .join("completion.log");
            std::fs::create_dir_all(log.parent().unwrap()).unwrap();
            std::fs::write(
                &log,
                format!(r#"{{"Authorization":"Cloud-IDE-JWT {stale}"}}"#),
            )
            .unwrap();
        }

        let (uid, _) =
            extract_local_jwt_for(TraeVariant::TraeWork).expect("有 tc 信封时导入必须成功");
        assert_ne!(uid, stale_uid, "不得读回上一账号（尽管它的 exp 更晚）");
        assert!(work_uids.contains(&uid), "应返回信封里的账号，实际：{uid}");
    }

    /// ★【R6 / 护栏 #17】信封**已过期**时，导入必须**拒绝**回落到明文。
    ///
    /// 否则会捞到 `logs/` 里上一账号**仍然有效**的 token ⇒ **静默导入到另一个账号**。
    /// 这是**实测可达**的真缺陷（不是推演）：上一条用例覆盖的是「信封**有效**」，
    /// 而这里信封一过期就被整条丢弃，那条「tc 优先于明文」的不变式随之被绕过。
    ///
    /// 反向验证：删掉 `local_login_from_dir` 里的收口分支 ⇒ 本用例必红。
    #[cfg(windows)]
    #[test]
    fn import_refuses_plaintext_when_the_envelope_is_expired() {
        let now = chrono::Utc::now().timestamp();
        let env = crate::modules::trae::test_support::TempEnv::empty();
        // 信封**存在且解得出**，但 `expiredAt` 已过期。
        icube::test_support::write_cloudide_only_user_data(&env.appdata(), now - 3600);

        // 上一账号的 token 仍有效，且残留在**每一个**候选目录的日志里。
        let stale_uid = "1111222233334444";
        write_stale_plaintext_logs(&env, TraeVariant::TraeWork, stale_uid, now + 86_400);

        let error = extract_local_jwt_for(TraeVariant::TraeWork)
            .expect_err("信封已过期时必须拒绝，不得回落到跨账号留存的明文日志");
        assert!(
            !error.contains(stale_uid),
            "错误里不得出现另一个账号的 uid：{error}"
        );
        assert!(error.contains("重新登录"), "文案要给出下一步：{error}");
        assert!(
            error.contains("OAuth"),
            "文案要给出不依赖本地文件的替代路径：{error}"
        );
    }

    /// ★【R6 / 护栏 #18】`storage.json` 存在但**没有**信封键 ⇒ 明文兜底**仍须可用**。
    ///
    /// 它钉住「授权位是**键**，不是文件」：若把收口写成「`storage.json` 存在就不许回落」，
    /// 本用例会红 —— 而旧版布局（凭据只落在明文里）的用户将再也导入不了。
    #[cfg(windows)]
    #[test]
    fn import_still_uses_plaintext_when_the_envelope_key_is_absent() {
        let now = chrono::Utc::now().timestamp();
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let uid = "1111222233334444";
        // 每个候选目录都有 storage.json，但**不含** cloudide 键（旧版布局）。
        for name in platform::data_dir_names_for(TraeVariant::TraeWork) {
            let dir = env.appdata().join(name).join("User").join("globalStorage");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("storage.json"), r#"{"aha":{"account":"legacy"}}"#).unwrap();
        }
        write_stale_plaintext_logs(&env, TraeVariant::TraeWork, uid, now + 86_400);

        let (imported, header) = extract_local_jwt_for(TraeVariant::TraeWork)
            .expect("没有信封键时，明文兜底必须仍然可用（旧版布局的唯一来源）");
        assert_eq!(imported, uid);
        assert!(
            header.starts_with("Cloud-IDE-JWT "),
            "明文来源捞出的是裸 token，落库前必须补前缀：{header}"
        );
    }

    /// ★【R6 / 护栏 #19】信封**解不开**时同样必须拒绝回落。
    ///
    /// 这一条是「收口范围是『**键存在**』而不是『已过期』」的**证明**：
    /// 若只按 `exp` 收口（即「过期才不回落」），本用例会红而 #17 仍绿。
    /// 「解不开」与「已过期」在可达性上没有区别（都让主来源给不出凭据），
    /// 而回落的后果完全相同 —— 捞到另一个账号的明文 token。
    #[cfg(windows)]
    #[test]
    fn import_refuses_plaintext_when_the_envelope_is_undecryptable() {
        let now = chrono::Utc::now().timestamp();
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let stale_uid = "1111222233334444";
        // 每个候选目录都写一个**坏**信封值：键在、值解不开。
        for name in platform::data_dir_names_for(TraeVariant::TraeWork) {
            let dir = env.appdata().join(name).join("User").join("globalStorage");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("storage.json"),
                format!(r#"{{"{}":"tC-not-a-valid-envelope"}}"#, icube::CLOUDIDE_KEY),
            )
            .unwrap();
        }
        write_stale_plaintext_logs(&env, TraeVariant::TraeWork, stale_uid, now + 86_400);

        let error = extract_local_jwt_for(TraeVariant::TraeWork)
            .expect_err("信封解不开时同样不得回落到明文");
        assert!(
            !error.contains(stale_uid),
            "错误里不得出现另一个账号的 uid：{error}"
        );
    }

    // -----------------------------------------------------------------------
    // issue #344：信封归属与令牌归属一致性校验
    // -----------------------------------------------------------------------

    /// 归属一致性纯函数：两侧都存在才比对，任一缺失不构成冲突。
    #[test]
    fn envelope_token_uid_consistent_checks_both_sides() {
        assert!(envelope_token_uid_consistent(Some("111"), Some("111")));
        assert!(
            envelope_token_uid_consistent(Some(" 111 "), Some("111")),
            "两侧去空白后应视为相等"
        );
        assert!(!envelope_token_uid_consistent(Some("111"), Some("222")));
        // 任一缺失 ⇒ 沿用能取到的那个，不判冲突。
        assert!(envelope_token_uid_consistent(Some("111"), None));
        assert!(envelope_token_uid_consistent(None, Some("222")));
        assert!(envelope_token_uid_consistent(None, None));
    }

    /// 信封 `userId` 与令牌自身 uid 分家（串号 / 损坏信封）时，导入必须拒绝采用，
    /// 不得把这份凭据挂到任一账号记录上。
    #[cfg(windows)]
    #[test]
    fn import_rejects_envelope_when_envelope_and_token_uid_diverge() {
        let now = chrono::Utc::now().timestamp();
        let token_uid = "2222222222222222";
        let envelope_uid = "1111111111111111";
        let token = icube::test_support::bare_jwt(token_uid, now + 3600);
        let plain = json!({
            "token": token,
            "refreshToken": "rt-mismatch",
            "host": "https://api.trae.cn",
            "userId": envelope_uid,
            "expiredAt": now + 3600,
        })
        .to_string();
        let sealed = icube::test_support::seal(plain.as_bytes());

        let dir = std::env::temp_dir().join(format!("trae-uid-mismatch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let storage_dir = dir.join("User").join("globalStorage");
        std::fs::create_dir_all(&storage_dir).unwrap();
        std::fs::write(
            storage_dir.join("storage.json"),
            json!({ icube::CLOUDIDE_KEY: sealed }).to_string(),
        )
        .unwrap();

        let error = local_login_from_dir(&dir, TraeVariant::Trae)
            .expect_err("信封归属与令牌归属不一致时必须拒绝采用");
        assert!(
            error.contains("归属不一致"),
            "错误必须点明归属不一致：{error}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 活跃账号归属口径（刷新周期 / 展示侧同源）：信封里是当前账号、日志残留上一账号
    /// 明文时，必须判定为信封账号，而不是被陈旧明文带偏。
    #[cfg(windows)]
    #[test]
    fn client_login_uid_prefers_envelope_over_stale_plaintext() {
        let now = chrono::Utc::now().timestamp();
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let fixtures =
            icube::test_support::write_cloudide_only_user_data(&env.appdata(), now + 600);
        let work_uids = fixture_uids(&fixtures, TraeVariant::TraeWork);

        // 上一账号的明文残留在每一个候选目录日志里（exp 更晚，刻意制造「旧凭据更新」的诱惑）。
        let stale_uid = "1111222233334444";
        write_stale_plaintext_logs(&env, TraeVariant::TraeWork, stale_uid, now + 86_400);

        let uid = client_login_uid_for(TraeVariant::TraeWork);
        let uid = uid.expect("有信封时应能读出当前登录账号");
        assert!(work_uids.contains(&uid), "应取信封里的账号，实际：{uid}");
        assert_ne!(uid, stale_uid, "不得读回日志里的上一账号");
    }

    /// ★【R6 / 护栏 #20】**守卫链同一处收口**：写侧目录的信封过期时，守卫必须 `Err`
    /// （拒绝写槽位），而不是拿日志里残留的明文 token 给这次保存「盖章」。
    ///
    /// 它钉住「一处收口、两条链受益」：R6 的分支在 [`local_login_from_dir`] 里，
    /// 守卫（[`save_current_login_for`] → `ensure_save_target_matches_client`）
    /// 与导入共用它 —— **不需要**在守卫里再写一遍。
    ///
    /// 明文 token 的 uid 与要保存的目标账号**故意一致**：旧实现因此会放行，
    /// 把「客户端其实没登录（凭据已过期）」的状态当成「已登录这个账号」存进槽位。
    #[cfg(windows)]
    #[test]
    fn save_guard_refuses_when_the_envelope_is_expired() {
        let now = chrono::Utc::now().timestamp();
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        // 写侧目录（首个存在的候选）的信封**已过期**。
        let fixtures =
            icube::test_support::write_cloudide_only_user_data(&env.appdata(), now - 3600);
        let first_name = platform::data_dir_names_for(variant)[0];
        let first_uid = fixtures
            .iter()
            .find(|(_, name)| name == first_name)
            .map(|(uid, _)| uid.clone())
            .expect("首位候选必须在 fixture 里");
        write_stale_plaintext_logs(&env, variant, &first_uid, now + 86_400);

        save_current_login_for(variant, &first_uid)
            .expect_err("信封过期时守卫必须拒绝，而不是拿残留明文给这次保存盖章");
    }

    /// 诊断必须说清**主来源**（tc 信封）的状态。
    ///
    /// 它现在是 Trae Work 唯一可用的来源，所以「在不在、为什么用不上」不能缺席：
    /// 否则用户会把「凭据已过期 / 解不开」误判成「没登录」，去重装客户端。
    #[test]
    fn diagnose_reports_the_icube_envelope_state() {
        let root = std::env::temp_dir().join(format!("trae-diag-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let global = root.join("User").join("globalStorage");
        std::fs::create_dir_all(&global).unwrap();

        // ① 信封键存在（哪怕内容解不开）⇒ 必须说「存在但用不上」并给出下一步。
        std::fs::write(
            global.join("storage.json"),
            r#"{"iCubeAuthInfo://icube.cloudide":"tC\u0005\u0010AAAA"}"#,
        )
        .unwrap();
        let with_key = diagnose_missing_credential(&root, TraeVariant::TraeWork);
        assert!(
            with_key.contains("登录态副本键"),
            "必须报告主来源：{with_key}"
        );
        assert!(with_key.contains("重新登录"), "必须给出下一步：{with_key}");

        // ② 信封键不存在 ⇒ 必须明说主来源缺失，而不是笼统的「没找到凭据」。
        std::fs::write(
            global.join("storage.json"),
            r#"{"telemetry.machineId":"x"}"#,
        )
        .unwrap();
        let without_key = diagnose_missing_credential(&root, TraeVariant::TraeWork);
        assert!(
            without_key.contains("没有 iCube 登录态副本键"),
            "必须报告主来源缺失：{without_key}"
        );

        // ③ **只有设备身份、没有登录态副本** ⇒ 文案不得自相矛盾。
        //
        // 真机 `TRAE SOLO` 就是这个形态（客户端首次启动过、用户从未登录），
        // 而早先的实现会因为「有一条 iCubeAuthInfo 记录」直接断言「该客户端确实已登录」，
        // 与同一段里的「没有登录态副本键」正面冲突。设备身份不是登录证据。
        std::fs::write(
            global.join("storage.json"),
            r#"{"iCubeAuthInfo://icube-dc:2292929806738024":"tC\u0005\u0010AAAA"}"#,
        )
        .unwrap();
        let device_only = diagnose_missing_credential(&root, TraeVariant::TraeWork);
        assert!(
            device_only.contains("不代表登录过"),
            "设备身份必须与登录态分开陈述：{device_only}"
        );
        assert!(
            !device_only.contains("确实已登录"),
            "只有设备身份时不得断言已登录：{device_only}"
        );
        assert!(
            device_only.contains("没有 iCube 登录态副本键"),
            "设备身份存在也不影响「主来源缺失」这一事实：{device_only}"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    // -----------------------------------------------------------------------
    // 快照 / 恢复：切换不变式与主干往返
    // -----------------------------------------------------------------------

    /// ★ 恢复快照必须清掉「清单外的凭据来源」—— 这是 [`CORE_ENTRIES`] 的切换不变式。
    ///
    /// fixture：目标客户端里有上一账号的两类残留 ——
    /// `logs/`（明文 JWT，`extract_local_jwt_for` 会扫）与 SQLite 边车文件
    /// （`-wal`/`-shm`/`-journal`，SQLite 下次打开会**回放**）。
    /// 恢复之后这两类都必须不存在；不清就会「切换后账号不变」。
    #[cfg(windows)]
    #[test]
    fn restore_purges_sources_outside_the_snapshot() {
        let _env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let target = platform::detect_data_dir_for(variant).expect("临时 APPDATA 下应能定位目录");

        // 「上一账号」的残留。
        let stale_log = target
            .join("logs")
            .join("20260918T000000")
            .join("window1")
            .join("exthost")
            .join("trae.ai-code-completion")
            .join("completion.log");
        std::fs::create_dir_all(stale_log.parent().unwrap()).unwrap();
        std::fs::write(&stale_log, "Authorization: Cloud-IDE-JWT old.old.old").unwrap();
        let global = target.join("User").join("globalStorage");
        std::fs::create_dir_all(&global).unwrap();
        for sidecar in ["state.vscdb-wal", "state.vscdb-shm", "state.vscdb-journal"] {
            std::fs::write(global.join(sidecar), b"stale").unwrap();
        }

        // 快照：只放 `CORE_ENTRIES` 里的一件文件 —— 正好证明「清单外的东西不进快照」。
        let slot = "acctA";
        let snapshot = paths::profiles_dir_for(variant).join(slot);
        std::fs::create_dir_all(snapshot.join("User").join("globalStorage")).unwrap();
        std::fs::write(
            snapshot
                .join("User")
                .join("globalStorage")
                .join("storage.json"),
            br#"{"aha":{"account":"A"}}"#,
        )
        .unwrap();

        let restored = restore_from_slot_for(variant, slot).expect("恢复应成功");
        assert_eq!(restored, 1, "快照里只有一件文件");

        assert!(
            !target.join("logs").exists(),
            "logs/ 必须被清除，否则导入会读到上一账号的明文 token"
        );
        for sidecar in ["state.vscdb-wal", "state.vscdb-shm", "state.vscdb-journal"] {
            assert!(
                !global.join(sidecar).exists(),
                "{sidecar} 必须被清除，否则 SQLite 会回放旧事务"
            );
        }
        // 正向对照：快照内容确实到位了（别把「清干净」做成「什么都没恢复」）。
        assert!(global.join("storage.json").is_file(), "快照内容必须被恢复");
    }

    /// ★ 切换的主干：A → B → A 之后，**A 的登录态真的回来了**。
    ///
    /// 现有用例只覆盖 precheck / 形状（缺快照、非法 userId），主干（备份 → 恢复）
    /// 一直没有正向护栏。本用例在**文件级**做完整的 A→B→A 往返，并再切一次到 B
    /// 证明恢复是**双向**的、不是「只认第一份」。
    ///
    /// **刻意不调 `switch_account`**：那条路径会走 `platform::kill_client_for`，
    /// 在开发机上会**真的杀掉用户正在用的 Trae**。这里只测快照/恢复的实体部分，
    /// 也就是「登录态有没有真的换回来」。
    #[cfg(windows)]
    #[test]
    fn snapshot_round_trip_restores_account_a_login_state() {
        let _env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let target = platform::detect_data_dir_for(variant).expect("临时 APPDATA 下应能定位目录");
        let storage = target
            .join("User")
            .join("globalStorage")
            .join("storage.json");
        std::fs::create_dir_all(storage.parent().unwrap()).unwrap();

        // A 登录 → 存快照。
        std::fs::write(&storage, br#"{"aha":{"account":"A"}}"#).unwrap();
        backup_to_slot_for(variant, "acctA").expect("A 的登录态应能快照");

        // 切到 B（客户端文件被 B 覆盖）→ 存快照。
        std::fs::write(&storage, br#"{"aha":{"account":"B"}}"#).unwrap();
        backup_to_slot_for(variant, "acctB").expect("B 的登录态应能快照");

        // 切回 A。
        restore_from_slot_for(variant, "acctA").expect("恢复 A 应成功");
        assert_eq!(
            std::fs::read_to_string(&storage).unwrap(),
            r#"{"aha":{"account":"A"}}"#,
            "A 的登录态必须真的回来"
        );

        // 再切到 B：证明双向。
        restore_from_slot_for(variant, "acctB").expect("恢复 B 应成功");
        assert_eq!(
            std::fs::read_to_string(&storage).unwrap(),
            r#"{"aha":{"account":"B"}}"#,
            "恢复必须是双向的，不能只认第一份快照"
        );

        // `restore_from_slot_for` 是**纯文件操作**：记录「当前账号」是 `switch_account`
        // 的职责（且只在整个流程都成功后写）。这条把两者的边界钉住。
        assert_eq!(
            current_account_for(variant),
            None,
            "只做快照恢复不应凭空产生「当前账号」记录"
        );
    }

    // -----------------------------------------------------------------------
    // 保存守卫：客户端登录着谁，就只能存进谁的槽位
    // -----------------------------------------------------------------------

    /// ★ 客户端登录着 A 时，不得把 A 的登录态存进 B 的槽位。
    ///
    /// 这是用户报障「**切换怎么切都是同一个账号**」的直接成因：快照的源是客户端
    /// 此刻的真实登录态，槽位却是调用方指定的 userId ⇒ 存错槽位后
    /// `profiles/<B>/` 装的是 A 的内容，切到 B 恢复出来还是 A。
    /// 参考实现把它当**实测事故**修过（两个槽位被污染成完全相同）。
    ///
    /// ## 为什么必须断言「内容归属」，不能只断言 `currentAccount` / `count`
    ///
    /// 那两个值都是**本程序自己写的**，正是被这条缺陷污染的东西 —— 只断言它们，
    /// 测试会在「守卫放行了一次错误保存」时照样变绿。所以这里把快照**读回来、
    /// 解出信封里的 uid**，直接比对归属。
    ///
    /// （这不是假设：本用例最初只断言 `currentAccount` 与 `count > 0`，在守卫
    /// **读错目录**的那个 P0 下**一直是绿的**，同时演示着它要防的那个 bug。）
    #[cfg(windows)]
    #[test]
    fn save_refuses_to_store_the_client_state_under_another_account() {
        let exp = chrono::Utc::now().timestamp() + 3600;
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let fixtures = icube::test_support::write_cloudide_only_user_data(&env.appdata(), exp);
        let variant = TraeVariant::TraeWork;
        let work_uids = fixture_uids(&fixtures, variant);
        assert!(
            work_uids.len() >= 2,
            "需要至少两个候选目录才能构造「存错槽位」"
        );

        // 前置：fixture 必须让两个选择器分叉 —— 否则本用例证明不了「同目录」这件事。
        let op_dir = platform::detect_data_dir_for(variant).expect("临时 APPDATA 下应能定位目录");
        let active_dir = platform::select_data_dir_for(variant).expect("应能定位活跃目录");
        assert_ne!(
            op_dir, active_dir,
            "前置：fixture 必须让「首位候选」与「最近活跃」指向不同目录"
        );

        // 客户端「实际登录的账号」= **被守护操作所读目录**里的那个 uid。
        let (client_uid, _) =
            extract_local_jwt_from_dir(&op_dir, variant).expect("fixture 必须可读");
        let other_uid = work_uids
            .iter()
            .find(|uid| uid.as_str() != client_uid)
            .expect("必须存在一个与客户端不同的账号")
            .clone();
        let other_slot = paths::profiles_dir_for(TraeVariant::TraeWork).join(&other_uid);

        // ① 存到**别人**的槽位 ⇒ 必须拒绝，且不得留下半个槽位目录。
        let error = save_current_login_for(variant, &other_uid)
            .expect_err("登录着 A 却往 B 的槽位存，必须被拒绝");
        assert!(
            error.contains(&client_uid),
            "错误必须说清客户端当前是谁：{error}"
        );
        assert!(
            error.contains(&other_uid),
            "错误必须说清目标槽位是谁：{error}"
        );
        assert!(
            !other_slot.exists(),
            "被拒绝的保存不得留下槽位目录：{}",
            other_slot.display()
        );

        // ② `backup_profile_for` 是同一操作的另一条入口，必须同样被拦 ——
        //    只在 `save_login` 上加守卫，等于留下一扇可绕过的大门。
        let backup_error = crate::modules::trae::handlers::backup_profile_for(variant, &other_uid)
            .expect_err("另一条入口也必须被拦");
        assert!(
            backup_error.contains(&other_uid),
            "另一条入口的报错同样要说清目标槽位：{backup_error}"
        );
        assert!(!other_slot.exists(), "另一条入口也不得留下槽位目录");

        // ③ 存到**自己**的槽位 ⇒ 必须成功（守卫不得把正常流程一起挡掉）。
        let count = save_current_login_for(variant, &client_uid)
            .expect("客户端登录着 A、存进 A 的槽位必须成功");
        assert!(count > 0, "必须真的复制到文件");
        assert_eq!(
            current_account_for(variant).as_deref(),
            Some(client_uid.as_str())
        );

        // ④ ★ **核心断言**：把快照读回来、解出信封里的 uid，归属必须 == 槽位 uid。
        //    这一条才是「切换不会切到同一个人」的证明；上面那两个自写标签证明不了。
        let own_slot = paths::profiles_dir_for(variant).join(&client_uid);
        let (saved_uid, _) = extract_local_jwt_from_dir(&own_slot, variant)
            .expect("快照里必须能解出凭据（否则这条断言证明不了归属）");
        assert_eq!(
            saved_uid, client_uid,
            "★ 快照内容的归属必须等于槽位 uid —— 否则切过去还是现在这个人"
        );
    }

    /// ★ 守卫的证据来源必须与被守护的操作**同一个目录**（曾经读错，守卫在真机上静默失效）。
    ///
    /// fixture 构造成**首位候选有凭据、最近活跃的那个没有** —— 真机 Trae Work 就是这个形态
    /// （`TRAE SOLO CN` 有登录态、`TRAE SOLO` 更活跃但没有）。
    /// 旧实现用 `extract_local_jwt_for`（当时走 `select_data_dir_for`）取证 ⇒ 读不到 ⇒
    /// fail-open ⇒ **静默放行**，守卫等于不存在。
    ///
    /// ⚠️ T13-3 之后 `extract_local_jwt_for` 已改为「**先找装着登录态的目录**」，
    /// 所以**不能**再用它来陈述「读活跃目录会失败」这个前置（它现在会成功）。
    /// 本用例改用**显式传入活跃目录**的读取来陈述同一事实 ——
    /// 「守卫必须自己传目录、不得回头调选择器」这个结论不因那条语义变化而改变。
    #[cfg(windows)]
    #[test]
    fn save_guard_reads_the_same_dir_as_the_guarded_operation() {
        let exp = chrono::Utc::now().timestamp() + 3600;
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let fixtures = icube::test_support::write_cloudide_only_user_data(&env.appdata(), exp);
        let variant = TraeVariant::TraeWork;

        let first_name = platform::data_dir_names_for(variant)[0];
        let first_dir = env.appdata().join(first_name);
        let first_uid = fixtures
            .iter()
            .find(|(_, name)| name == first_name)
            .map(|(uid, _)| uid.clone())
            .expect("首位候选必须在 fixture 里");

        // 把**非首位**候选清空（写成空对象）并弄成最新 ⇒ `select` 指向它，而它没有登录态。
        for (_, name) in &fixtures {
            if name == first_name {
                continue;
            }
            let storage = env
                .appdata()
                .join(name)
                .join("User")
                .join("globalStorage")
                .join("storage.json");
            std::fs::write(&storage, b"{}").unwrap();
        }

        // 前置：两个选择器确实分叉，且「活跃目录读不到凭据」而「首位目录读得到」。
        assert_ne!(
            platform::detect_data_dir_for(variant).unwrap(),
            platform::select_data_dir_for(variant).unwrap(),
            "前置：fixture 必须让两个选择器分叉"
        );
        // ⚠️ 这里**不能**用 `extract_local_jwt_for` 来证明「活跃目录没凭据」：
        // T13-3 之后它会先找装着登录态的目录（首位有凭据）⇒ 会成功。
        // 直接读**活跃目录**才是这条前置要陈述的事实。
        let active_dir = platform::select_data_dir_for(variant).expect("活跃候选应存在");
        assert!(
            extract_local_jwt_from_dir(&active_dir, variant).is_err(),
            "前置：活跃目录没有凭据 —— 守卫若从活跃目录取证就会静默 fail-open"
        );
        assert_eq!(
            extract_local_jwt_from_dir(&first_dir, variant)
                .expect("前置：首位目录必须有凭据")
                .0,
            first_uid
        );

        // 核心：守卫的证据来自**首位目录**，所以它必须拦得住存错槽位。
        let error = save_current_login_for(variant, "9999999999999999")
            .expect_err("守卫必须读首位目录；读活跃目录会在这里静默放行");
        assert!(
            error.contains(&first_uid),
            "报错必须说清客户端当前是谁：{error}"
        );
    }

    /// 守卫**不得**下沉到 `backup_to_slot_for`：`switch_account` 的回滚槽
    /// （[`LAST_SLOT`]，不是 userId）必须照旧可用。
    ///
    /// 天真实现会把守卫放进 `backup_to_slot_for`，于是「切换前先把当前状态存进
    /// `last`」这一步拿 `"last"` 去和客户端 uid 比、必然不等 ⇒
    /// **整个回滚兜底失效**（切换失败时救不回来）。
    #[cfg(windows)]
    #[test]
    fn backup_primitive_still_accepts_non_account_slots() {
        let _env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let target = platform::detect_data_dir_for(variant).expect("临时 APPDATA 下应能定位目录");
        let storage = target
            .join("User")
            .join("globalStorage")
            .join("storage.json");
        std::fs::create_dir_all(storage.parent().unwrap()).unwrap();
        std::fs::write(&storage, br#"{"aha":{"account":"A"}}"#).unwrap();

        backup_to_slot_for(variant, LAST_SLOT).expect("回滚槽不是 userId，必须照旧可用");
        assert!(paths::profiles_dir_for(variant).join(LAST_SLOT).is_dir());
    }

    /// ★【R3】只存在**次位候选**（`TRAE SOLO`）且它**已登录** ⇒ 备份与恢复都必须可用。
    ///
    /// 改前 `detect_data_dir_for` 恒取 `names[0]`（`TRAE SOLO CN`）—— 在只装了
    /// `TRAE SOLO` 的机器上那是一个**不存在**的路径，于是备份 / 恢复 / 守卫全部落空。
    /// 本用例钉住「写侧必须取首个**存在**的候选」。
    ///
    /// fixture 用四格显式构造：首位 `(不存在)`、次位 `(存在 + 有登录态 + 活跃)`。
    #[cfg(windows)]
    #[test]
    fn backup_and_restore_work_when_only_the_secondary_candidate_exists() {
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let grid = icube::test_support::write_selection_grid(
            &env.appdata(),
            variant,
            &[(false, false, false), (true, true, true)],
            chrono::Utc::now().timestamp() + 3600,
        );
        let secondary = &grid.cells[1];
        assert!(
            secondary.exists && secondary.logged_in,
            "前置：次位必须是「存在 + 已登录」"
        );

        // 写侧解析到的必须是次位候选，而不是不存在的首位。
        let op_dir = snapshot_data_dir_for(variant).expect("应解析到存在的候选");
        assert_eq!(
            op_dir, secondary.dir,
            "写侧必须解析到首个**存在**的候选（{}），而不是不存在的首位",
            secondary.name
        );

        // 备份：必须真的拷出登录态，且内容归属 == 该目录的 userId。
        let count =
            backup_to_slot_for(variant, "acct-r3").expect("只存在次位候选且已登录时，备份必须可用");
        assert!(count > 0, "必须真的复制到文件");
        let slot = paths::profiles_dir_for(variant).join("acct-r3");
        let (saved_uid, _) =
            extract_local_jwt_from_dir(&slot, variant).expect("快照里必须能解出凭据");
        assert_eq!(
            saved_uid, secondary.user_id,
            "快照内容的归属必须是被备份的那个账号"
        );

        // 恢复：必须能写回同一个目录。
        let restored = restore_from_slot_for(variant, "acct-r3")
            .expect("只存在次位候选且已登录时，恢复必须可用");
        assert!(restored > 0, "必须真的写回文件");
    }

    /// ★【R3 附带】候选目录**一个都不存在**时，`restore_from_slot_for` 必须**明确报错**，
    /// 而不是把回落的展示值（`names[0]`）**凭空 `create_dir_all` 出来**。
    ///
    /// 这是 backup / restore 存在性判定**对称**的护栏：不对称时 `create_dir_all` 会造出
    /// 一个用户根本没在用的目录（本机形态就是 `TRAE SOLO CN`），
    /// 症状是「切换成功但账号没变」。
    #[cfg(windows)]
    #[test]
    fn restore_refuses_instead_of_creating_a_dir_when_no_candidate_exists() {
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let _grid = icube::test_support::write_selection_grid(
            &env.appdata(),
            variant,
            &[(false, false, false), (false, false, false)],
            chrono::Utc::now().timestamp() + 3600,
        );
        // 造一个**存在**的槽位快照，使失败点唯一地落在「目标目录」上。
        let slot = paths::profiles_dir_for(variant).join("acct-nodir");
        std::fs::create_dir_all(&slot).unwrap();
        std::fs::write(slot.join("marker"), b"x").unwrap();

        let error = restore_from_slot_for(variant, "acct-nodir")
            .expect_err("候选目录都不存在时必须报错，而不是凭空造目录");
        assert!(
            error.contains("无法定位 Trae 客户端数据目录"),
            "报错必须是「无法定位…」：{error}"
        );
        let fallback = env.appdata().join(platform::data_dir_names_for(variant)[0]);
        assert!(
            !fallback.is_dir(),
            "不得凭空造出回落的展示目录：{}",
            fallback.display()
        );
    }

    /// 守卫必须**拒绝**「客户端读不到登录态」时的保存（R5）。
    ///
    /// ## ⚠️ 本用例由旧用例**改名 + 语义反转**而来
    ///
    /// 旧名 `save_guard_fails_open_when_the_client_state_is_unreadable`，旧断言是
    /// 「读不到客户端状态时**必须放行**」—— 它把一条有害行为**钉成了正确行为**。
    /// 该行为允许把一份**未登录态**的快照静默存进账号槽位：
    /// [`backup_to_slot_for`] 只要求目录存在，会照旧复制 `Local Storage/`、`Network/`、
    /// `machineid` 等与登录无关的文件 ⇒ `copied > 0` ⇒ 返回 `Ok`。之后切到该账号，
    /// 恢复出来的是未登录态。
    ///
    /// 现语义：**只有「源目录不存在」放行**；「从未登录」「凭据读不出来」都属于出口② ⇒ 拒绝。
    #[cfg(windows)]
    #[test]
    fn save_refuses_when_the_client_has_no_login_state() {
        // 四格**显式**构造：两个候选都「存在 + 活跃」，但都**没有登录态**
        //（`storage.json` 里只有 `aha.account` 这类与登录无关的内容）。
        // 这一格正是 R5 护栏需要的形状 —— 目录在、能拷到文件，却没有登录态。
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let grid = icube::test_support::write_selection_grid(
            &env.appdata(),
            variant,
            &[(true, false, true), (true, false, true)],
            chrono::Utc::now().timestamp() + 3600,
        );
        assert!(
            grid.cells.iter().all(|cell| cell.exists && !cell.logged_in),
            "前置：本 fixture 必须是「存在 + 无登录态」格"
        );

        // 前置断言打在**守卫真正读的那个目录**上（`detect_data_dir_for`）——
        // 打在活跃目录上会掩盖「两个选择器分叉」这类问题。
        let op_dir = platform::detect_data_dir_for(variant).expect("临时 APPDATA 下应能定位目录");
        assert!(
            extract_local_jwt_from_dir(&op_dir, variant).is_err(),
            "前置条件：本 fixture 必须读不到客户端登录态"
        );

        let error = save_current_login_for(variant, "1234567890123456")
            .expect_err("客户端没有登录态时必须拒绝，而不是把未登录态存进账号槽位");
        // 断言**底层原因被透传**（R6）：`extract_local_jwt_from_dir` 的 `Err` 应原样出现在
        // 守卫消息里（此处是 `diagnose_missing_credential` 的诊断）。旧断言找的是守卫
        // 自己那句已被删除的「无法读取…」—— 那等于**奖励**「把底层原因丢掉」的实现。
        assert!(
            error.contains("找到可用的登录凭据"),
            "报错必须透传底层原因（诊断），而不是换成守卫自己的一句笼统话：{error}"
        );
        assert!(
            error.contains("不能把【"),
            "报错必须带守卫出口② 的固定前缀：{error}"
        );
        assert!(
            !error.contains("另一个账号"),
            "出口② 不得复用出口③（uid 不匹配）的措辞：{error}"
        );
        let slot = paths::profile_dir_for(variant, "1234567890123456")
            .expect("合法 userId 应能定位槽位目录");
        assert!(
            !slot.exists(),
            "被拒绝的保存不得留下槽位目录：{}",
            slot.display()
        );
    }

    /// 守卫的 fail-open **唯一出口**：源目录不存在时放行，把报错留给 `backup_to_slot_for`。
    ///
    /// 与 [`save_refuses_when_the_client_has_no_login_state`] 成对：那条证明「目录在、读不到
    /// ⇒ 拒绝」，本条证明「目录不存在 ⇒ 放行」。若实现把「目录不存在」也改成拒绝，
    /// 本用例会红（报错会变成守卫出口② 的「不能把【…】…保存到…名下」，而不是
    /// `backup_to_slot_for` 的「未找到 Trae 客户端数据目录…」）。
    #[cfg(windows)]
    #[test]
    fn save_guard_fails_open_only_when_the_source_dir_is_absent() {
        let _env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let op_dir = platform::detect_data_dir_for(variant).expect("临时 APPDATA 下应能定位目录");
        assert!(
            !op_dir.is_dir(),
            "前置条件：本 fixture 必须没有客户端数据目录（{}）",
            op_dir.display()
        );

        let error = save_current_login_for(variant, "1234567890123456")
            .expect_err("源目录不存在时，报错应由 backup_to_slot_for 给出");
        assert!(
            error.contains("未找到 Trae 客户端数据目录"),
            "报错必须来自 backup_to_slot_for（而不是守卫）：{error}"
        );
        // ⚠️ 这是**代理断言**：它要证明的是「拦截不是守卫做的」，所以锚点必须是
        // **守卫出口② 的固定前缀**（`不能把【`），而不是某句随时会被改写的文案。
        // 旧锚点「无法读取」在 R6 把守卫文案换成「透传底层原因」之后会**永远为真**，
        // 退化成一句装饰 —— 本轮的换锚点就是为它做的。
        assert!(
            !error.contains("不能把【"),
            "守卫不得在「源目录不存在」时拦截：{error}"
        );
    }

    // -----------------------------------------------------------------------
    // 切换后复核：恢复完了要确认客户端**真的**换了人
    // -----------------------------------------------------------------------

    /// ★ 复核逻辑本体读的是**它收到的那个目录**，而不是活跃目录。
    ///
    /// fixture 让两个选择器分叉、且各自装着**不同**账号：首位目录 = `first_uid`、
    /// 活跃目录 = 另一个 uid。
    ///
    /// 改造成**构造同源**后，复核不再自取目录（见
    /// [`switch_passes_the_same_dir_to_restore_and_verification`] 的结构断言），
    /// 故本用例改为把目录**显式喂进去**：
    ///
    /// - 喂**写入目标**（首位候选）⇒ `Confirmed`；
    /// - 喂**活跃目录** ⇒ `Mismatch`（读到的是另一个人）。
    ///
    /// 第二条证明「复核确实在读它收到的目录并做比较」，不是恒真。
    #[cfg(windows)]
    #[test]
    fn restore_verification_reads_the_write_target_not_the_active_dir() {
        let exp = chrono::Utc::now().timestamp() + 3600;
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let fixtures = icube::test_support::write_cloudide_only_user_data(&env.appdata(), exp);
        let variant = TraeVariant::TraeWork;

        let first_name = platform::data_dir_names_for(variant)[0];
        let first_uid = fixtures
            .iter()
            .find(|(_, name)| name == first_name)
            .map(|(uid, _)| uid.clone())
            .expect("首位候选必须在 fixture 里");
        let active_uid = fixtures
            .iter()
            .find(|(_, name)| name != first_name)
            .map(|(uid, _)| uid.clone())
            .expect("非首位候选必须在 fixture 里");
        assert_ne!(first_uid, active_uid, "fixture 必须给两个目录不同 uid");

        // `snapshot_data_dir_for` 就是 `restore_from_slot_in_dir` 的写入目标来源。
        let write_target = snapshot_data_dir_for(variant).expect("临时 APPDATA 下应能定位目录");
        let active_dir = platform::select_data_dir_for(variant).expect("活跃候选应存在");
        assert_ne!(
            write_target, active_dir,
            "前置：fixture 必须让两个选择器分叉"
        );

        assert_eq!(
            verify_restored_login_in(&write_target, variant, &first_uid),
            RestoreCheck::Confirmed,
            "写入目标里的账号 == 目标 ⇒ 必须 Confirmed"
        );
        // 反向：喂活跃目录 ⇒ 读到的是另一个人 ⇒ Mismatch（证明复核真的在用收到的目录）。
        assert_eq!(
            verify_restored_login_in(&active_dir, variant, &first_uid),
            RestoreCheck::Mismatch {
                actual: active_uid.clone()
            },
            "喂活跃目录时必须读到活跃账号并报 Mismatch（否则本用例证明不了什么）"
        );
    }

    /// 从源码里取某个函数的函数体（花括号配平），供结构断言用。
    fn fn_body_in_source(source: &str, name: &str) -> String {
        let needle = format!("fn {name}");
        let start = source
            .find(&needle)
            .unwrap_or_else(|| panic!("源码里必须存在 {needle}"));
        let open = start
            + source[start..]
                .find('{')
                .unwrap_or_else(|| panic!("{needle} 必须有函数体"));
        let mut depth = 0i32;
        for (offset, ch) in source[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return source[open + 1..open + offset].to_string();
                    }
                }
                _ => {}
            }
        }
        panic!("{needle} 的花括号不配平");
    }

    /// ★ **构造同源**的结构断言：`switch_account` 必须把**同一个**目录值
    /// 同时交给「写入」与「复核」。
    ///
    /// ## 为什么是结构断言而不是运行时断言
    ///
    /// 「复核是否复用写入目录」**只体现在调用形态上**；而运行 `switch_account` 会走到
    /// 第 5 步 `kill_client_for`，在开发机上会真的杀掉用户正在用的 Trae
    /// （本模块既有约定：切换流程只测各步骤的本体，见
    /// [`restore_verification_reports_mismatch_for_a_polluted_snapshot`]）。
    ///
    /// 因此直接读模块自身源码（`include_str!`）断言：两处都必须收到**同一个标识符**
    /// `restore_dir`，且不得再出现「自取目录」的旧封装 `verify_restored_login_for`。
    ///
    /// ## 反向验证
    ///
    /// 把 `verify_restored_login_in(&restore_dir, …)` 换回
    /// `verify_restored_login_for(variant, …)`，本用例必须报红。
    #[test]
    fn switch_passes_the_same_dir_to_restore_and_verification() {
        let body = fn_body_in_source(include_str!("profile.rs"), "switch_account");
        assert!(
            body.contains("restore_from_slot_in_dir(&restore_dir,"),
            "写入（step 6）必须收到显式目录 `restore_dir`（构造同源）"
        );
        assert!(
            body.contains("verify_restored_login_in(&restore_dir,"),
            "复核（step 6.5）必须复用同一个 `restore_dir`，而不是自取目录（否则退回约定同源）"
        );
        assert!(
            !body.contains("verify_restored_login_for("),
            "复核不得再走「自取目录」的旧封装（该封装已删除）"
        );
    }

    /// ★ 恢复后**复核**：快照里装的是别人 ⇒ 必须响亮失败，而不是记成「已切换」。
    ///
    /// 这条覆盖「历史污染快照」：`profiles/<B>/` 里其实是 A 的登录态
    /// （守卫上线前被写坏的）。切换流程若不复核，用户会看到「切换成功」然后发现还是同一个人。
    ///
    /// 只测**复核逻辑本体**（显式目录），不跑完整切换流程 —— 仓库既有约定：
    /// `switch_account` 会 `kill_client_for`，在开发机上会真的杀掉用户正在用的 Trae。
    #[cfg(windows)]
    #[test]
    fn restore_verification_reports_mismatch_for_a_polluted_snapshot() {
        let exp = chrono::Utc::now().timestamp() + 3600;
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let fixtures = icube::test_support::write_cloudide_only_user_data(&env.appdata(), exp);
        let variant = TraeVariant::TraeWork;
        let uids = fixture_uids(&fixtures, variant);
        let (owner, target) = (uids[0].clone(), uids[1].clone());
        assert_ne!(owner, target);

        // 模拟一个被污染的槽位目录：槽位名是 `target`，内容却是 `owner` 的。
        let polluted = paths::profiles_dir_for(variant).join(&target);
        let src = env
            .appdata()
            .join(platform::data_dir_names_for(variant)[0])
            .join("User")
            .join("globalStorage");
        std::fs::create_dir_all(polluted.join("User").join("globalStorage")).unwrap();
        std::fs::copy(
            src.join("storage.json"),
            polluted
                .join("User")
                .join("globalStorage")
                .join("storage.json"),
        )
        .unwrap();

        assert_eq!(
            verify_restored_login_in(&polluted, variant, &target),
            RestoreCheck::Mismatch { actual: owner },
            "内容属于 owner 却切到 target ⇒ 必须响亮失败"
        );

        // 同一份内容，目标改成它真正的归属 ⇒ 必须 Confirmed（证明上一条不是恒真）。
        assert_eq!(
            verify_restored_login_in(&polluted, variant, &uids[0]),
            RestoreCheck::Confirmed
        );

        // 读不到（目录里没有 storage.json）⇒ Unverifiable（fail-open，不得误判为失败）。
        let empty = paths::profiles_dir_for(variant).join("empty-slot");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(
            verify_restored_login_in(&empty, variant, &target),
            RestoreCheck::Unverifiable,
            "读不到时必须 fail-open，不能把正常切换判成失败"
        );
    }

    /// ★ 回归 #239：信封**键在却解不开** ⇒ 必须是 `Unreadable`（fail-closed），
    /// 不能退化成 `Unverifiable` 让 `switch_account` 记一条 `verify/skip` 就报 success。
    ///
    /// 现场形态：客户端自动续期写出了坏信封（盐长度不对 / 换了方案），
    /// 工具这边三步全部静默放行 ⇒ 用户切进登录页、界面却显示「切换成功」。
    ///
    /// 可证伪：把 `verify_restored_login_in` 的 `has_cloudide_envelope` 分支删掉，
    /// 本用例立刻红（会退回 `Unverifiable`）。
    #[cfg(windows)]
    #[test]
    fn verify_reports_unreadable_envelope_instead_of_silently_skipping() {
        let exp = chrono::Utc::now().timestamp() + 3600;
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let fixtures = icube::test_support::write_cloudide_only_user_data(&env.appdata(), exp);
        let variant = TraeVariant::TraeWork;
        let uids = fixture_uids(&fixtures, variant);

        // 槽位目录要先有 storage.json —— 从客户端目录复制一份（与真机形态一致）。
        let source = env
            .appdata()
            .join(platform::data_dir_names_for(variant)[0])
            .join("User")
            .join("globalStorage");
        let slot = paths::profiles_dir_for(variant).join(&uids[0]);
        let slot_storage_dir = slot.join("User").join("globalStorage");
        std::fs::create_dir_all(&slot_storage_dir).unwrap();
        std::fs::copy(
            source.join("storage.json"),
            slot_storage_dir.join("storage.json"),
        )
        .unwrap();

        // 把槽位里的信封改成一个「magic 正常、但密文解不开」的值 —— 这正是坏信封的形态。
        let storage = slot_storage_dir.join("storage.json");
        let mut object: serde_json::Map<String, Value> =
            serde_json::from_str(&std::fs::read_to_string(&storage).unwrap()).unwrap();
        object.insert(
            icube::CLOUDIDE_KEY.to_string(),
            Value::String("746305100000".to_string() + &"A".repeat(64)),
        );
        std::fs::write(
            &storage,
            serde_json::to_string(&Value::Object(object)).unwrap(),
        )
        .unwrap();

        match verify_restored_login_in(&slot, variant, &uids[0]) {
            RestoreCheck::Unreadable { reason } => {
                assert!(
                    reason.contains("信封"),
                    "原因必须说清是信封读不出，而不是笼统的失败：{reason}"
                );
            }
            other => panic!("坏信封必须 fail-closed，实际得到 {other:?}"),
        }

        // 反向：把键**删掉**（该目录没登录过）⇒ 仍要 fail-open，不许把正常切换误挡。
        let no_envelope = paths::profiles_dir_for(variant).join("no-envelope-slot");
        std::fs::create_dir_all(no_envelope.join("User").join("globalStorage")).unwrap();
        std::fs::write(
            no_envelope
                .join("User")
                .join("globalStorage")
                .join("storage.json"),
            r#"{"machineId":"m"}"#,
        )
        .unwrap();
        assert_eq!(
            verify_restored_login_in(&no_envelope, variant, &uids[0]),
            RestoreCheck::Unverifiable,
            "没有信封键 ⇒ 该目录从未登录，必须保持 fail-open"
        );
    }

    /// ★ 回归 #239：切换前的**预检查**必须拦下坏信封，并给出可操作文案。
    ///
    /// `target_snapshot_login_problem` 是 precheck 的唯一判据；它返回 `Some` 时
    /// `switch_account` 会 `fail` + 中断，而不是往下走到「切换成功」。
    #[cfg(windows)]
    #[test]
    fn precheck_refuses_a_snapshot_whose_envelope_cannot_be_decrypted() {
        let exp = chrono::Utc::now().timestamp() + 3600;
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let fixtures = icube::test_support::write_cloudide_only_user_data(&env.appdata(), exp);
        let variant = TraeVariant::TraeWork;
        let uids = fixture_uids(&fixtures, variant);
        let source = env
            .appdata()
            .join(platform::data_dir_names_for(variant)[0])
            .join("User")
            .join("globalStorage");

        // 好快照 ⇒ 没有问题（证明下面的判据不是恒真）。
        let good = paths::profiles_dir_for(variant).join(&uids[0]);
        std::fs::create_dir_all(good.join("User").join("globalStorage")).unwrap();
        std::fs::copy(
            source.join("storage.json"),
            good.join("User").join("globalStorage").join("storage.json"),
        )
        .unwrap();
        assert_eq!(
            target_snapshot_login_problem(&good, variant, &uids[0]),
            None
        );

        let bad = paths::profiles_dir_for(variant).join(&uids[1]);
        let bad_storage_dir = bad.join("User").join("globalStorage");
        std::fs::create_dir_all(&bad_storage_dir).unwrap();
        let storage = bad_storage_dir.join("storage.json");
        std::fs::copy(source.join("storage.json"), &storage).unwrap();
        let mut object: serde_json::Map<String, Value> =
            serde_json::from_str(&std::fs::read_to_string(&storage).unwrap()).unwrap();
        object.insert(
            icube::CLOUDIDE_KEY.to_string(),
            Value::String("746305100000".to_string() + &"A".repeat(64)),
        );
        std::fs::write(
            &storage,
            serde_json::to_string(&Value::Object(object)).unwrap(),
        )
        .unwrap();

        let message = target_snapshot_login_problem(&bad, variant, &uids[1])
            .expect("坏信封不得放行——这正是 #239 的现场");
        assert!(
            message.contains("无法解密"),
            "文案必须说明是信封解不开，用户才知道要重新登录：{message}"
        );
        assert!(
            message.contains("重新登录"),
            "文案必须给出下一步动作：{message}"
        );
    }

    /// ★ 回归 #239：`backup_to_slot_for` 写完**当场自检** —— 源目录信封坏掉时，
    /// 不许把它当成一份「可用的账号快照」存进槽位。
    ///
    /// 为什么必须在写侧拦：坏信封一旦存进槽位，切换时会静默恢复成未登录；
    /// 而此刻客户端目录里往往还有历史可解信封，越早报错越容易救。
    #[cfg(windows)]
    #[test]
    fn backup_refuses_to_store_a_snapshot_with_an_unreadable_envelope() {
        let exp = chrono::Utc::now().timestamp() + 3600;
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let fixtures = icube::test_support::write_cloudide_only_user_data(&env.appdata(), exp);
        let variant = TraeVariant::TraeWork;
        let uids = fixture_uids(&fixtures, variant);

        // 源目录（客户端当前目录）= 槽位内容；先证明它能被正常存一次。
        let source_dir = env.appdata().join(platform::data_dir_names_for(variant)[0]);
        backup_to_slot_for(variant, "healthy").expect("好信封必须能存");

        // 把源目录的信封打坏，再存一个新槽位 ⇒ 必须报错，且不得留下「看起来正常」的槽位。
        let storage = source_dir
            .join("User")
            .join("globalStorage")
            .join("storage.json");
        let mut object: serde_json::Map<String, Value> =
            serde_json::from_str(&std::fs::read_to_string(&storage).unwrap()).unwrap();
        object.insert(
            icube::CLOUDIDE_KEY.to_string(),
            Value::String("746305100000".to_string() + &"A".repeat(64)),
        );
        std::fs::write(
            &storage,
            serde_json::to_string(&Value::Object(object)).unwrap(),
        )
        .unwrap();

        let error = backup_to_slot_for(variant, "broken").expect_err("坏信封不得存进槽位");
        assert!(
            error.contains("无法解密"),
            "报错必须点明信封解不开：{error}"
        );

        // 回滚槽 `last` 必须仍然可用（客户端未登录时也要能存现场，否则回滚能力没了）。
        backup_to_slot_for(variant, LAST_SLOT).expect("last 槽位必须豁免自检");
        let _ = uids;
    }

    // ---------- T13-3：导入侧先找「装着登录态」的目录 ----------

    /// ★【T13-3 核心】登录态在**不活跃**的候选、活跃候选**没有** ⇒ 导入仍必须成功，
    /// 且 `source_dir` 指向**装着登录态的那个** —— 这就是用户机器上的形态
    /// （`TRAE SOLO CN` 有登录态、更活跃的 `TRAE SOLO` 没有）。
    ///
    /// 旧实现只取「最近活跃」⇒ 读不到凭据 ⇒「导入必然失败」，且**必然复现**。
    #[cfg(windows)]
    #[test]
    fn import_local_login_reads_the_dir_that_holds_the_credential_not_the_active_one() {
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let grid = icube::test_support::write_selection_grid(
            &env.appdata(),
            variant,
            &[(true, false, true), (true, true, false)],
            chrono::Utc::now().timestamp() + 3600,
        );
        // 前置：活跃的那个**没有**登录态、有登录态的那个**不活跃**。
        // 若两者恰好一致，本用例证明不了任何事（假绿）。
        assert!(
            grid.cells[0].active && !grid.cells[0].logged_in,
            "前置：首位必须活跃且无登录态"
        );
        assert!(
            !grid.cells[1].active && grid.cells[1].logged_in,
            "前置：次位必须不活跃且有登录态"
        );

        let login = import_local_login_for(variant).expect("登录态在次位候选，导入必须成功");
        assert_eq!(
            login.user_id, grid.cells[1].user_id,
            "必须导入**装着登录态**那个目录的账号"
        );
        assert_eq!(
            login.source_dir, grid.cells[1].dir,
            "source_dir 必须是实际读的那个目录"
        );
        assert_eq!(login.source, "iCube 登录态副本");
        assert!(
            login.authorization.starts_with("Cloud-IDE-JWT "),
            "落库形态必须含 Cloud-IDE-JWT 前缀（不打印值，见脱敏红线）"
        );

        // 对照：活跃目录选择器给的是**首位** —— 两个问题答案不同，别混用。
        assert_eq!(
            platform::select_data_dir_for(variant)
                .and_then(|dir| dir.file_name().map(|n| n.to_string_lossy().to_string())),
            Some(grid.cells[0].name.to_string()),
            "对照：select_data_dir_for 仍取最近活跃的那个（首位）"
        );
    }

    /// 两个候选**都有**登录态 ⇒ 取 [`icube::login_state_dir_for`] 认定的那个
    /// （即**最活跃**的），而不是「候选表首个」。
    #[cfg(windows)]
    #[test]
    fn import_local_login_prefers_the_active_one_when_both_hold_a_credential() {
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let grid = icube::test_support::write_selection_grid(
            &env.appdata(),
            variant,
            &[(true, true, false), (true, true, true)],
            chrono::Utc::now().timestamp() + 3600,
        );
        assert!(
            !grid.cells[0].active && grid.cells[1].active,
            "前置：次位必须活跃"
        );

        let login = import_local_login_for(variant).expect("两个候选都有登录态，必须成功");
        assert_eq!(
            login.source_dir, grid.cells[1].dir,
            "两处都有登录态时应取**最活跃**的那个（用户在活跃客户端刚登录完）"
        );
        assert_eq!(login.user_id, grid.cells[1].user_id);
    }

    /// 任何候选都**没有**登录态 ⇒ 报错指向该变体，且**不**指向写侧目录。
    ///
    /// fixture 让「最近活跃」与「写侧（首个存在）」指向**不同**目录，
    /// 这样「回落的是活跃目录、不是写侧目录」才可区分 —— 两者同目录时本用例证明不了。
    #[cfg(windows)]
    #[test]
    fn import_local_login_reports_variant_specific_error_without_falling_back_to_write_side() {
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let grid = icube::test_support::write_selection_grid(
            &env.appdata(),
            variant,
            &[(true, false, false), (true, false, true)],
            chrono::Utc::now().timestamp() + 3600,
        );
        // 前置：活跃的是**次位**、写侧（首个存在）是**首位** —— 两者不同目录。
        assert!(!grid.cells[0].active && grid.cells[1].active);
        assert_eq!(
            snapshot_data_dir_for(variant)
                .and_then(|dir| dir.file_name().map(|n| n.to_string_lossy().to_string())),
            Some(grid.cells[0].name.to_string()),
            "前置：写侧来源必须解析到首位"
        );

        let error = import_local_login_for(variant).expect_err("两处都没有登录态，必须报错");
        assert!(error.contains("TraeWork CN"), "错误必须指向该变体: {error}");
        assert!(
            error.contains(&grid.cells[1].dir.display().to_string()),
            "诊断应显示**导入侧实际选定**的目录（活跃的那个）: {error}"
        );
        assert!(
            !error.contains(&grid.cells[0].dir.display().to_string()),
            "诊断**不得**指向写侧目录（那是另一个问题）: {error}"
        );
    }

    /// ★ 导入的 `device_id` 必须取自**同一个 `source_dir`**；那里取不到就是 `None`，
    /// **不得**回头去别的候选目录取 —— 否则「凭据来自 A、设备身份来自 B」。
    #[cfg(windows)]
    #[test]
    fn import_local_login_never_takes_device_id_from_another_dir() {
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        // 首位：有登录态、**没有** `icube-dc`；次位：**有** `icube-dc`、没有登录态。
        let grid = icube::test_support::write_selection_grid(
            &env.appdata(),
            variant,
            &[(true, true, false), (true, false, true)],
            chrono::Utc::now().timestamp() + 3600,
        );
        icube::test_support::attach_device_entry(
            &env.appdata(),
            grid.cells[1].name,
            "22929298067000009",
        );

        let login = import_local_login_for(variant).expect("首位有登录态，必须成功");
        assert_eq!(login.source_dir, grid.cells[0].dir);
        assert!(
            login.device_id.is_none(),
            "source_dir 里没有 icube-dc ⇒ 必须为 None，**不得**去次位取: {:?}",
            login.device_id
        );
    }

    /// `source_dir` 里**有** `icube-dc` 时，`device_id` 必须取到（同源）。
    #[cfg(windows)]
    #[test]
    fn import_local_login_takes_device_id_from_the_same_dir() {
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let grid = icube::test_support::write_selection_grid(
            &env.appdata(),
            variant,
            &[(true, true, true), (true, false, false)],
            chrono::Utc::now().timestamp() + 3600,
        );
        let device_id = "22929298067000007";
        icube::test_support::attach_device_entry(&env.appdata(), grid.cells[0].name, device_id);

        let login = import_local_login_for(variant).expect("首位有登录态，必须成功");
        assert_eq!(login.source_dir, grid.cells[0].dir);
        assert_eq!(login.device_id.as_deref(), Some(device_id));
    }

    /// `extract_local_jwt_for` 退化为兼容壳后，**签名与返回形态不变**，
    /// 且与 [`import_local_login_for`] **同一个实现**（不允许两套目录选择）。
    #[cfg(windows)]
    #[test]
    fn extract_local_jwt_for_stays_a_compatible_shell_over_import_local_login() {
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let grid = icube::test_support::write_selection_grid(
            &env.appdata(),
            variant,
            &[(true, false, true), (true, true, false)],
            chrono::Utc::now().timestamp() + 3600,
        );

        let (uid, header) = extract_local_jwt_for(variant).expect("兼容壳也必须走新目录选择");
        assert_eq!(
            uid, grid.cells[1].user_id,
            "兼容壳必须与 import_local_login_for 同源（不得读活跃目录）"
        );
        assert!(
            header.starts_with("Cloud-IDE-JWT "),
            "返回形态不变：第二个值恒含前缀"
        );

        let login = import_local_login_for(variant).unwrap();
        assert_eq!(uid, login.user_id);
        assert_eq!(header, login.authorization, "两者必须是同一个实现");
    }
}
