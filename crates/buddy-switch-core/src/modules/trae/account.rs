//! Trae 账号库、分组与账号视图。
//!
//! ## 两种形态，两套命名约定（重要）
//!
//! 1. **持久化形态**：`trae/checkin_accounts.json` / `trae/groups.json`。
//!    字段名与参考实现逐字对齐（含 `UserID` 这个非常规的大写键），因为这两个文件
//!    是**跨工具共享**的——参考实现的 `device_proxy.py`、用户的既有备份都按这个
//!    形状读写。改动键名会让既有数据静默丢失。
//! 2. **线上形态**（Tauri invoke / HTTP 响应）：一律 camelCase，用 `json!` 显式构造。
//!    这是本仓库的统一约定（见 `modules::account::account_meta`）。
//!
//! 两套形态之间的转换集中在 [`account_view`]，**不要在别处临时拼装**：
//! 任一通道漏一个字段，前端就会在某些入口拿到 `undefined`，而这在编译期看不出来。

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::modules::product::{scope_of_trae_region, Scope as PlatformScope};
use crate::modules::trae::credits::CooldownsFile;
use crate::modules::trae::icube::{self, ProofSigFormat};
use crate::modules::trae::jwt;
use crate::modules::trae::oauth;
use crate::modules::trae::paths;
use crate::modules::trae::region::TraeRegion;
use crate::modules::trae::store;
use crate::modules::trae::variant::{OAuthLine, TraeVariant};
use crate::modules::trae::{
    device, TRAE_EXCHANGE_TOKEN_LEGACY_PATH, TRAE_EXCHANGE_TOKEN_PATH, TRAE_OAUTH_APP_ID,
    TRAE_PAGE_PLATFORM_CODE,
};

/// 账号库中的一条账号记录（持久化形态，键名与参考实现一致）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawAccount {
    /// 展示名。
    #[serde(default)]
    pub name: String,
    /// 用户 ID。参考实现用大写 `UserID`，保留以兼容既有数据。
    #[serde(rename = "UserID", default)]
    pub user_id: Option<String>,
    /// 完整的 `Cloud-IDE-JWT <token>` 或裸 token。
    #[serde(default)]
    pub jwt: String,
    /// OAuth 刷新令牌；仅 OAuth 登录的账号具备。
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// 首次写入时间。
    #[serde(default)]
    pub added_at: Option<String>,
    /// 最近更新（改名 / 换 JWT / 刷新令牌）时间。
    #[serde(default)]
    pub updated_at: Option<String>,
    /// 用户自填备注（例如「DS4.1 额度 · 10/03 解禁」）。
    ///
    /// 与 WorkBuddy 账号库的 `remark` 同义，但**不参与** `updated_at`：
    /// 那个字段的语义是「改名 / 换 JWT / 刷新令牌」，改备注不是账号本身变了。
    ///
    /// `skip_serializing_if`：没有备注就**不写出这个键**。账号库是与参考实现
    /// `device_proxy.py` 及用户既有备份**跨工具共享**的文件（见模块头注释），
    /// 不给没写备注的账号平白多出一个键 —— 空表时序列化结果与改造前逐字一致。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remark: Option<String>,
}

/// 账号库文件（**G-b**：设备绑定放「文件容器」，不放账号记录）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AccountsFile {
    #[serde(default)]
    pub accounts: Vec<RawAccount>,
    /// `uid → iCubeAuthInfo://icube-dc:<deviceId>` 内嵌的 `<deviceId>`。
    ///
    /// ## 为什么放在容器键而不是 `RawAccount.device_id`
    ///
    /// 它是**本机绑定**，不是账号的可携带属性：
    /// 1. `export_accounts_for` 逐条 `serde_json::to_value(record)` ⇒ 放在记录里会被写进
    ///    **给另一台机器导入**的导出文件，把本机 `deviceId` 泄漏出去；
    /// 2. `merge_import_record` 的覆盖分支是 `*existing = replaced` ⇒ 放在记录里会被
    ///    一份不含该字段的导入文件**静默抹掉**。
    ///
    /// 容器键两个问题都不存在：合并逻辑的签名只收 `&mut Vec<RawAccount>`，**结构上碰不到**它。
    ///
    /// ## 为什么需要它
    ///
    /// 续期（DeviceProof 签名）**必须**用「这个账号当初登录/导入时那台设备」的私钥。
    /// 客户端换过设备、或本变体有多个候选 userData 目录时，「活跃目录里的那一条」
    /// 未必是账号绑定的那台 —— 用错私钥会被服务端拒绝（20403/20405）。
    ///
    /// ## 三条不变式（改「uid ↔ 记录」对应关系的路径必须全部遵守）
    ///
    /// | # | 路径 | 规则 |
    /// |:--|:--|:--|
    /// | I-1 | [`crate::modules::trae::export_import::import_accounts_for`] | 回存**整个** `AccountsFile`，不得字面重建容器（否则清空全部绑定） |
    /// | I-2 | [`delete_for`] | 删账号时一并 `remove(uid)` |
    /// | I-3 | [`update_for`] | 换 JWT 导致 uid 变化时删**旧 uid** 的绑定；新 uid 留空 |
    ///
    /// 空表不落盘（`skip_serializing_if`）：不产生绑定时，账号库文件与改造前**逐字一致**，
    /// 既有备份 / 参考实现的 `device_proxy.py` 读到的形状不变。
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub device_bindings: HashMap<String, String>,
}

/// 把 `uid` 绑定到某个 `device_id`（**只写不删**：`None` / 空串不改变既有绑定）。
///
/// 删除一律由各调用点显式 `remove` —— 「`None` 该不该清掉旧绑定」
/// 在不同路径上答案不同（例如账号迁移、会话替换），
/// 由本函数统一猜会让其中一条悄悄变错。
fn bind_device(file: &mut AccountsFile, uid: &str, device_id: Option<&str>) {
    if let Some(device_id) = device_id.map(str::trim).filter(|value| !value.is_empty()) {
        file.device_bindings
            .insert(uid.to_string(), device_id.to_string());
    }
}

/// 分组。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub order: i32,
}

/// 分组文件：分组定义 + `user_id -> group_id` 成员关系。
///
/// 成员关系与分组定义放在同一文件：两者必须同步更新（删分组要同时摘掉成员），
/// 分文件会让「删了分组但成员关系残留」成为可能。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GroupsFile {
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub membership: HashMap<String, String>,
}

// ---------------------------------------------------------------------------
// 读写
// ---------------------------------------------------------------------------

/// 读取账号库（默认变体，兼容壳）。
pub fn load_accounts() -> AccountsFile {
    load_accounts_for(TraeVariant::default())
}

/// 读取账号库（按变体分家）。
///
/// **两条产品线的账号库必须分开读**：它们的 `user_id` 空间不同、凭据形态不同，
/// 混读的后果不是报错而是"看起来正常"—— 界面上会列出另一条产品线的账号。
pub fn load_accounts_for(variant: TraeVariant) -> AccountsFile {
    store::read_json(&paths::accounts_file_for(variant))
}

fn with_accounts_file_lock<T>(
    path: &Path,
    operation: impl FnOnce(&Path) -> Result<T, String>,
) -> Result<T, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建账号库目录失败: {error}"))?;
    }
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    let lock_path = path.with_file_name(format!("{file_name}.lock"));
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let lock = options
        .open(&lock_path)
        .map_err(|error| format!("打开账号库锁失败: {error}"))?;
    lock.lock()
        .map_err(|error| format!("锁定账号库失败: {error}"))?;
    operation(path)
}

fn read_accounts_for_write(path: &Path) -> Result<AccountsFile, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AccountsFile::default());
        }
        Err(error) => return Err(format!("读取账号库失败: {error}")),
    };
    serde_json::from_slice(&bytes).map_err(|error| format!("解析账号库失败，已拒绝覆盖: {error}"))
}

fn save_accounts_at(path: &Path, accounts: &AccountsFile) -> Result<(), String> {
    with_accounts_file_lock(path, |path| {
        let current = read_accounts_for_write(path)?;
        for (uid, current_device_id) in &current.device_bindings {
            let current_account = current
                .accounts
                .iter()
                .find(|account| resolve_user_id(account) == *uid);
            let Some(current_account) = current_account else {
                continue;
            };
            let next_account = accounts
                .accounts
                .iter()
                .find(|account| resolve_user_id(account) == *uid);
            let Some(next_account) = next_account else {
                continue;
            };

            // This is a complete-snapshot compatibility API, including normal
            // metadata edits. It must reject only a stale credential or binding
            // version, not an intentionally changed display name / remark.
            let credentials_unchanged = next_account.user_id == current_account.user_id
                && next_account.jwt == current_account.jwt
                && next_account.refresh_token == current_account.refresh_token;
            let binding_unchanged =
                accounts.device_bindings.get(uid).map(String::as_str) == Some(current_device_id);
            if credentials_unchanged && binding_unchanged {
                continue;
            }
            return Err(format!(
                "账号 {uid} 的身份、认证凭据或设备绑定与当前账号库不同，已拒绝覆盖；请重新加载后重试"
            ));
        }
        store::write_json(path, accounts)
    })
}

fn mutate_accounts_at<T>(
    path: &Path,
    operation: impl FnOnce(&mut AccountsFile) -> Result<T, String>,
) -> Result<T, String> {
    with_accounts_file_lock(path, |path| {
        let mut accounts = read_accounts_for_write(path)?;
        let original = accounts.clone();
        let result = operation(&mut accounts)?;
        if accounts != original {
            store::write_json(path, &accounts)?;
        }
        Ok(result)
    })
}

/// 在同一把跨进程文件锁下重新读取、修改并写回账号库。
pub fn mutate_accounts_for<T>(
    variant: TraeVariant,
    operation: impl FnOnce(&mut AccountsFile) -> Result<T, String>,
) -> Result<T, String> {
    mutate_accounts_at(&paths::accounts_file_for(variant), operation)
}

fn load_accounts_checked_for(variant: TraeVariant) -> Result<AccountsFile, String> {
    let path = paths::accounts_file_for(variant);
    with_accounts_file_lock(&path, read_accounts_for_write)
}

/// 按区域在同一把跨进程文件锁下重新读取、修改并写回账号库。
pub fn mutate_accounts_for_region<T>(
    region: super::region::TraeRegion,
    operation: impl FnOnce(&mut AccountsFile) -> Result<T, String>,
) -> Result<T, String> {
    mutate_accounts_at(&paths::accounts_file_for_region(region), operation)
}

/// 写入账号库（默认变体，兼容壳）。
pub fn save_accounts(accounts: &AccountsFile) -> Result<(), String> {
    save_accounts_for(TraeVariant::default(), accounts)
}

/// 写入账号库完整快照（按变体分家）。
///
/// 已绑定账号的 UID、认证凭据与绑定必须仍等于磁盘上的最新值，否则拒绝旧快照覆盖。
/// 展示名、备注和时间戳属于可变元数据，不参与认证冲突判断；生产环境中的增量改动
/// 仍应使用 [`mutate_accounts_for`]，避免快照覆盖并发发生的元数据修改。
pub fn save_accounts_for(variant: TraeVariant, accounts: &AccountsFile) -> Result<(), String> {
    save_accounts_at(&paths::accounts_file_for(variant), accounts)
}

/// 读取分组（默认变体，兼容壳）。
pub fn load_groups() -> GroupsFile {
    load_groups_for(TraeVariant::default())
}

/// 读取分组（按变体分家）。
pub fn load_groups_for(variant: TraeVariant) -> GroupsFile {
    store::read_json(&paths::groups_file_for(variant))
}

/// 写入分组（默认变体，兼容壳）。
pub fn save_groups(groups: &GroupsFile) -> Result<(), String> {
    save_groups_for(TraeVariant::default(), groups)
}

/// 写入分组（按变体分家）。
pub fn save_groups_for(variant: TraeVariant, groups: &GroupsFile) -> Result<(), String> {
    store::write_json(&paths::groups_file_for(variant), groups)
}

/// 解析账号的 userId：优先记录里已存的 `UserID`，其次从 JWT 现算。
///
/// 回落顺序不可颠倒：旧的 `checkin_accounts.json` 可能存在 `UserID` 与 JWT 不一致的
/// 脏数据（用户手改过），而以记录为准能保持分组、设备映射、积分历史这些**按 uid 索引**
/// 的数据不断链。
pub fn resolve_user_id(account: &RawAccount) -> String {
    account
        .user_id
        .clone()
        .filter(|uid| !uid.trim().is_empty())
        .unwrap_or_else(|| jwt::user_id_of(&account.jwt).unwrap_or_default())
}

/// 读取账号并附带其解析后的 uid，过滤掉无法确定 uid 的脏记录（默认变体，兼容壳）。
pub fn entries() -> Vec<(String, RawAccount)> {
    entries_for(TraeVariant::default())
}

/// 读取账号并附带其解析后的 uid，过滤掉无法确定 uid 的脏记录（按变体分家）。
///
/// 返回 `Vec` 而非 `HashMap`：账号库的顺序即用户可见顺序，不能被打乱。
pub fn entries_for(variant: TraeVariant) -> Vec<(String, RawAccount)> {
    load_accounts_for(variant)
        .accounts
        .into_iter()
        .map(|account| (resolve_user_id(&account), account))
        .filter(|(uid, _)| !uid.is_empty())
        .collect()
}

// ---------------------------------------------------------------------------
// 区域轴读取（新代码请优先用这一族）
// ---------------------------------------------------------------------------
//
// `*_for(variant)` 那一族仍然可用，但它们内部都按 `variant.region()` 落到**同一本区域库**
// （国内两条产品线共用一本，见 `paths::scoped_file` 的说明）。想明确表达「按区域」时
// 用下面这族，避免读者误以为参数还分家。

/// 读取某**区域**的账号库。
pub fn load_accounts_for_region(region: super::region::TraeRegion) -> AccountsFile {
    store::read_json(&paths::accounts_file_for_region(region))
}

/// 写入某**区域**的账号库完整快照。
///
/// ⚠️ 必须**整体回存** `AccountsFile`，不得字面重建容器 —— 否则 `device_bindings`
/// 会被清空（见该字段的三条不变式）。
/// 已绑定账号的 UID、认证凭据与绑定必须仍等于磁盘上的最新值，否则拒绝旧快照覆盖。
/// 展示名、备注和时间戳属于可变元数据，不参与认证冲突判断；生产环境中的增量改动
/// 仍应使用 [`mutate_accounts_for_region`]，避免快照覆盖并发发生的元数据修改。
pub fn save_accounts_for_region(
    region: super::region::TraeRegion,
    accounts: &AccountsFile,
) -> Result<(), String> {
    save_accounts_at(&paths::accounts_file_for_region(region), accounts)
}

/// 读取某区域的账号并附带解析后的 uid（过滤掉无法确定 uid 的脏记录）。
///
/// gateway 的账号池按**区域**取号：国内两套产品线共用一本库，池也必须按区域建，
/// 否则会出现「两个池服务同一批账号」（选号、冷却、日志归属全部对不上）。
pub fn entries_for_region(region: super::region::TraeRegion) -> Vec<(String, RawAccount)> {
    load_accounts_for_region(region)
        .accounts
        .into_iter()
        .map(|account| (resolve_user_id(&account), account))
        .filter(|(uid, _)| !uid.is_empty())
        .collect()
}

/// 查找单个账号（默认变体，兼容壳）。
pub fn find(user_id: &str) -> Option<RawAccount> {
    find_for(TraeVariant::default(), user_id)
}

/// 查找单个账号（按变体分家）。
///
/// **注意跨变体查不到是正确行为**：同一个 `user_id` 在两条产品线里
/// 是两个不同的账号，绝不能让查找横跨账号库。
pub fn find_for(variant: TraeVariant, user_id: &str) -> Option<RawAccount> {
    entries_for(variant)
        .into_iter()
        .find(|(uid, _)| uid == user_id)
        .map(|(_, account)| account)
}

/// 按 uid 取账号库里的**展示名**（[`RawAccount::name`]）；查不到或名字为空白 → `None`。
///
/// ## 用途：界面上「已登录: `<谁>`」该给人看的东西
///
/// 「当前登录账号」对外是**两个不同的事实**，不能合并成一个字段：
///
/// | 事实 | 载体 | 谁在用 |
/// |:--|:--|:--|
/// | 身份 | `currentAccount`（uid） | 前端的相等比较（卡片上「是不是当前账号」） |
/// | 展示 | 本函数的结果 | 状态条第二行「已登录: …」 |
///
/// 拿展示名去做身份比较会在**改名**后立刻失配（把当前账号显示成"未启用"）；
/// 反过来，把 uid 直接摆到界面上就是改造前的样子 —— 16 位数字，用户认不出是谁。
///
/// ## 调用方拿到 `None` 时必须回落 uid，不得显示「未知账号」
///
/// 「客户端正登录着一个本机账号库里还没有的账号」是**正常状态**：用户刚在客户端里
/// 手动登录、还没做采集/导入。此时 uid 仍是有效且可行动的线索（用户能拿它去客户端
/// 里对照），报成「未知账号」反而把唯一可用的信息抹掉了。
/// 这一条与 WorkBuddy 侧 `presenceText` 的回落链（`nickname → email → uid`）同构。
///
/// 名字为空白同样视为**无名**：`name` 是 `#[serde(default)]`，
/// 参考工具写出的老文件里有空串记录。
pub fn display_name_for(variant: TraeVariant, user_id: &str) -> Option<String> {
    find_for(variant, user_id)
        .map(|account| account.name.trim().to_string())
        .filter(|name| !name.is_empty())
}

/// 按 uid 取展示名（默认变体，兼容壳）。
pub fn display_name(user_id: &str) -> Option<String> {
    display_name_for(TraeVariant::default(), user_id)
}

// ---------------------------------------------------------------------------
// 视图（线上形态：camelCase）
// ---------------------------------------------------------------------------

/// 把一条账号记录 + 各附属数据聚合成前端消费的视图对象。
///
/// 聚合的字段与来源：
/// - `jwtExpHours` / `jwtExpTimestamp` / `jwtStatus`：现算 JWT 到期
/// - `groupId`：分组成员关系
/// - `deviceIdMasked`：设备映射（脱敏）
/// - `remainingCredits` / `creditsExpireAt`：剩余积分缓存
/// - `cooldownType` / `cooldownUntil` / `cooldownReason`：冷却状态（仅未到期时暴露）
/// - `checkedToday`：今日签到摘要
/// - `remark`：用户自填备注（未设置时 `null`）
#[allow(clippy::too_many_arguments)]
pub fn account_view(
    account: &RawAccount,
    user_id: &str,
    group_id: Option<String>,
    device_id: Option<&str>,
    remaining_credits: Option<f64>,
    credits_expire_at: Option<i64>,
    cooldown: Option<&crate::modules::trae::credits::CooldownEntry>,
    checked_today: bool,
    latest_credits: Option<i64>,
    // 该账号是否绑定了「登录/导入时那台设备」（见 `AccountsFile::device_bindings`）。
    // 传 `false` 表示**无绑定** —— 续期会回落「活跃目录那一条」设备私钥，
    // 私钥对不上时上游回 20403/20405。界面只据此给提示，不阻断任何操作。
    device_bound: bool,
) -> Value {
    let info = jwt::parse(&account.jwt);
    let has_refresh_token = account
        .refresh_token
        .as_ref()
        .map(|token| !token.is_empty())
        .unwrap_or(false);
    let needs_refresh = needs_jwt_refresh(account);

    let now = chrono::Local::now().timestamp();
    // ★ issue #108 §P0-A：冷却记录必须**自证**它判的是哪一份凭据。
    //
    // 改造前这里只有 `until > now` 一个条件，而 `SessionDead` 的 `until` 是
    // `9_999_999_999` ⇒ 恒成立 ⇒ 卡片永远显示「需重新登录」，即使凭据已经换成
    // 有效期 336 小时的新令牌、积分也刷得出来。重新登录只写账号库、不碰冷却表，
    // 于是重启多少次都一样。
    //
    // 现在比对「判定时的 JWT `exp`」与「当前 JWT 的 `exp`」：不一致 ⇒ 那条判定针对的是
    // 上一份凭据 ⇒ 自动失效，**不需要任何调用点配合**。
    // 反向约束（同批钉住）：`exp` 未变（保活刷新只换了 access token）时**不得**失效。
    let active_cooldown = cooldown.filter(|entry| {
        entry.until > now
            && !entry.error_type.is_empty()
            && entry.matches_credential(info.exp_timestamp)
    });

    json!({
        "userId": user_id,
        "name": account.name,
        "groupId": group_id,
        "jwt": account.jwt,
        "jwtExpHours": info.exp_hours,
        // ★ issue #181：JWT 的 `exp` 是**秒**（10 位），而前端所有时间字段的契约是
        // **毫秒**（WB / Qoder 的 `expiresAt` 都是 13 位）。此前把秒直接发出去，
        // 卡片按毫秒格式化 ⇒ 显示「1970-01-22 并即将过期」。
        // 只在这个**视图出口**换算：内部（冷却匹配、快照、账号池）仍用秒，
        // 那是与上游 `exp` 直接对照的地方，换算过去会让「同一份凭据」判不出来。
        "jwtExpTimestamp": info.exp_timestamp.map(|seconds| seconds * 1000),
        "jwtStatus": info.status(),
        "checkedToday": checked_today,
        "credits": latest_credits,
        "remainingCredits": remaining_credits,
        "creditsExpireAt": credits_expire_at,
        "deviceIdMasked": device_id.map(store::mask),
        "cooldownType": active_cooldown.map(|entry| entry.error_type.clone()),
        "cooldownUntil": active_cooldown.map(|entry| entry.until),
        "cooldownReason": active_cooldown
            .map(|entry| entry.reason.clone())
            .filter(|reason| !reason.is_empty()),
        // 判定写入时刻（Unix 秒）。前端据此把「很久以前失败过一次」与「刚刚又失败了」
        // 区分开 —— 只给 reason 原文会让用户误判为后者（issue #108 §P1-A）。
        "cooldownSince": active_cooldown.and_then(|entry| entry.judged_at),
        "hasRefreshToken": has_refresh_token,
        // ★ 该账号是否绑定了「登录/导入时那台设备」（`AccountsFile::device_bindings`）。
        //
        // `false` 不阻断任何功能，但它是一个**可观测的隐患**：续期时会回落
        // 「当前活跃目录那一条」设备私钥（日志留痕），而私钥与账号当初用的那台
        // 不一致时，上游会回 `20403 / 20405`（设备不匹配）——那也是不可自动恢复的。
        //
        // 界面据此给一句「重新导入可重建设备绑定」的提示，比让用户等到某次
        // 续期突然失败再排查要好得多。旧账号（本字段引入前导入的）普遍是 `false`。
        "deviceBound": device_bound,
        "jwtAutoRefresh": needs_refresh,
        "addedAt": account.added_at,
        "updatedAt": account.updated_at,
        // 用户自填备注：未设置时是 JSON `null`（不是缺键）—— 前端类型是
        // `string | null`，两种形态都会渲染成「没有备注」。
        "remark": account.remark,
    })
}

/// 构建全部账号视图（按变体分家），含各附属数据的一次性加载。
///
/// 附属数据一次性读入后再遍历账号，而不是「每个账号各读一遍文件」：
/// 账套规模通常是几十个，逐账号读文件会产生 O(n) 次磁盘 IO 且可能读到不一致的快照。
///
/// **本函数必须整条链路用同一个 `variant`**：账号库、分组、设备映射、剩余积分、
/// 冷却、签到摘要、积分明细——七处全部按变体分家。漏掉任何一处，
/// 就会把另一条产品线的数据混进这个视图（例如把 Trae CN 的积分显示在 Trae Work 账号上）。
pub fn list_account_views_for(variant: TraeVariant) -> Vec<Value> {
    let accounts = load_accounts_for(variant);
    let groups = load_groups_for(variant);
    let device_map = device::load_map_for(variant);
    let remaining = crate::modules::trae::credits::load_remaining_for(variant);
    let cooldowns: CooldownsFile = store::read_json(&paths::cooldowns_file_for(variant));

    // 「今日已签到」的**唯一来源**是当日台账（跨运行累积、按 userId 记），并兜上当日积分明细
    // （升级当天台账还是空的，见 `credits::checked_in_today_for` 的两条理由）。
    //
    // 曾经这里读的是 `checkin_summary.json`（最近一次运行的结果）并按 `name` 匹配，
    // 两个缺陷叠在一起：
    //   ① 摘要每轮整体覆盖 ⇒ 上一轮签过、本轮因 `skip_checked_in` 未被处理的账号
    //      会丢掉标记。实测：Jackey 已 claim 成功（`credits_history` 有 delta=150），
    //      却因为随后一轮只处理了 JackDev 而显示「未签到」；
    //   ② 用显示名做键 ⇒ 同名账号互相冒充。
    let checked_user_ids: std::collections::HashSet<String> =
        crate::modules::trae::credits::checked_in_today_for(variant);

    let credits_history = crate::modules::trae::credits::load_history_for(variant);

    accounts
        .accounts
        .iter()
        .filter_map(|account| {
            let uid = resolve_user_id(account);
            if uid.is_empty() {
                return None;
            }
            let latest_credits = credits_history
                .records
                .iter()
                .filter(|record| record.user_id == uid)
                // 同日期取较大值、跨日期取较新日期：避免展示历史峰值而非当前余额。
                .fold(
                    None::<&crate::modules::trae::credits::CreditRecord>,
                    |best, record| match best {
                        None => Some(record),
                        Some(current) => {
                            if record.date > current.date
                                || (record.date == current.date && record.credits > current.credits)
                            {
                                Some(record)
                            } else {
                                Some(current)
                            }
                        }
                    },
                )
                .map(|record| record.credits);
            Some(account_view(
                account,
                &uid,
                groups.membership.get(&uid).cloned(),
                device_map.get(&uid).map(|entry| entry.device_id.as_str()),
                remaining.credits.get(&uid).copied(),
                remaining.expire_times.get(&uid).copied(),
                cooldowns.cooldowns.get(&uid),
                checked_user_ids.contains(&uid),
                latest_credits,
                accounts.device_bindings.contains_key(&uid),
            ))
        })
        .collect()
}

/// 分组视图（默认变体，兼容壳）。
pub fn list_group_views() -> Vec<Value> {
    list_group_views_for(TraeVariant::default())
}

/// 分组视图（按变体分家），含成员数，按 `order` 升序、其次按创建顺序。
pub fn list_group_views_for(variant: TraeVariant) -> Vec<Value> {
    let groups = load_groups_for(variant);
    let mut views: Vec<Value> = groups
        .groups
        .iter()
        .map(|group| {
            let count = groups
                .membership
                .values()
                .filter(|gid| *gid == &group.id)
                .count();
            json!({
                "id": group.id,
                "name": group.name,
                "color": group.color,
                "order": group.order,
                "count": count,
            })
        })
        .collect();
    views.sort_by_key(|view| {
        view.get("order")
            .and_then(|v| v.as_i64())
            .unwrap_or(i64::MAX)
    });
    views
}

// ---------------------------------------------------------------------------
// 账号写操作
// ---------------------------------------------------------------------------

/// 手动添加账号（从 JWT 解析 uid；默认变体，兼容壳）。
pub fn add_manual(name: &str, raw_jwt: &str, group_id: Option<String>) -> Result<String, String> {
    add_manual_for(TraeVariant::default(), name, raw_jwt, group_id)
}

/// 手动添加账号（按变体分家）。
///
/// 重复账号直接报错而不是静默覆盖：静默覆盖会丢掉用户已有的 refresh_token。
///
/// **去重只在变体内进行**：同一个 uid 在另一条产品线里是合法的新账号，
/// 跨库去重会让用户无法把同一账号分别加进两条产品线。
pub fn add_manual_for(
    variant: TraeVariant,
    name: &str,
    raw_jwt: &str,
    group_id: Option<String>,
) -> Result<String, String> {
    let jwt_value = raw_jwt.trim();
    if jwt_value.is_empty() {
        return Err("JWT 不能为空".into());
    }
    let uid = jwt::user_id_of(jwt_value)
        .filter(|uid| !uid.is_empty())
        .ok_or("无法从 JWT 解析 UserID，请检查格式")?;

    let name = if name.trim().is_empty() {
        // 未提供名字时用 uid 尾 6 位兜底，保证列表里可区分。
        format!("账号{}", &uid[uid.len().saturating_sub(6)..])
    } else {
        name.trim().to_string()
    };

    let now = store::now_iso();
    mutate_accounts_for(variant, |accounts| {
        if accounts
            .accounts
            .iter()
            .any(|account| resolve_user_id(account) == uid)
        {
            return Err("该账号已存在".into());
        }
        accounts.accounts.push(RawAccount {
            name,
            user_id: Some(uid.clone()),
            jwt: jwt_value.to_string(),
            refresh_token: None,
            added_at: Some(now.clone()),
            updated_at: Some(now),
            remark: None,
        });
        Ok(())
    })?;

    if let Some(group) = group_id.filter(|g| !g.trim().is_empty()) {
        move_to_group_for(variant, &uid, Some(group))?;
    }
    Ok(uid)
}

/// 从客户端登录态导入当前账号（对齐 WorkBuddy 的「导入本机账号」）。
///
/// 与 [`add_manual`] 的差别只在凭据来源：这里不要求用户粘贴 JWT，
/// 而是从 Trae 客户端 userData 的持久化登录态里提取（见 `profile::extract_local_jwt`）。
///
/// **重复时是覆盖而不是报错**：同 uid 存在时更新 JWT，并从同一份客户端登录态同步
/// refresh token；若来源不含 refresh token，则清除旧 token，避免把新 JWT 与旧 token 配对。
/// `name` / `added_at` 等用户维护字段仍保留。
pub fn import_local() -> Result<RawAccount, String> {
    import_local_for(TraeVariant::default())
}

/// 按**产品线变体**从客户端登录态导入当前账号。
///
/// 旧签名 [`import_local`] 是它的薄封装（固定用 [`TraeVariant::default`]），
/// 既有调用点零改动、行为不变。
///
/// 变体影响**两件事**（两处都必须用它，缺一即串味）：
/// 1. 读哪个 userData 目录（见 [`crate::modules::trae::profile::extract_local_jwt_for`]）；
/// 2. 写进哪个账号库（见 [`paths::accounts_file_for`]）—— 两条产品线的账号库彼此独立。
///
/// 本机导入不会用当前设备身份覆盖已有绑定。客户端升级可能让当前设备 ID 漂移，
/// 但旧会话仍绑定原设备；现有数据模型没有服务端会话 ID，无法仅凭 JWT 字符串判断
/// 这次导入是否建立了新会话。检测到设备 ID 与已有绑定冲突时拒绝导入，要求显式重新授权。
pub fn import_local_for(variant: TraeVariant) -> Result<RawAccount, String> {
    // 用 `import_local_login_for` 而不是 `extract_local_jwt_for`：除了 uid 与凭据，
    // 还需要它一并给出的 `device_id` —— 那是**同一个来源目录**里的设备身份，
    // 续期要用它的私钥签名。分两次取会让「凭据来自 A、设备身份来自 B」。
    let login = crate::modules::trae::profile::import_local_login_for(variant)?;
    let uid = login.user_id;
    let jwt_value = login.authorization;
    let device_id = login.device_id;
    let refresh_token = login.refresh_token;
    // 服务端下发的昵称（信封 `account.username`）。取不到才是 `None` —— 那说明
    // 这份登录态里本来就没有资料，只能沿用旧的机械兜底名。
    let nickname = login
        .nickname
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());

    let imported_device_id = device_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let record = mutate_accounts_for(variant, |accounts| {
        if let Some(bound_device_id) = accounts.device_bindings.get(&uid) {
            let Some(current_device_id) = imported_device_id else {
                return Err(
                    "本机 Trae 登录态未提供设备身份，无法验证它是否仍对应此账号已保存的设备绑定。本次导入已取消；请恢复设备身份信息，或通过 Buddy Switch 重新授权该账号后再导入。".into(),
                );
            };
            if current_device_id != bound_device_id.trim() {
                return Err(
                    "本机 Trae 登录态的设备身份与此账号已保存的绑定不一致。为避免把旧会话错绑到新设备，本次导入已取消；请通过 Buddy Switch 重新授权该账号后再导入。".into(),
                );
            }
        }
        let now = store::now_iso();
        let record = match accounts
            .accounts
            .iter_mut()
            .find(|account| resolve_user_id(account) == uid)
        {
            Some(existing) => {
                existing.jwt = jwt_value.clone();
                existing.refresh_token = refresh_token.clone();
                existing.user_id = Some(uid.clone());
                existing.updated_at = Some(now);
                existing.clone()
            }
            None => {
                // 展示名优先用信封里的服务端昵称；没有才回落 `账号{uid后 6 位}`。
                // **只在新建时用**：已存在账号的 `name` 可能是 OAuth 昵称或用户认得的
                // 旧名，导入不该把它冲掉（与 `login_with_exchanged_tokens_for` 的
                // 「传了昵称才覆盖」同一约定）。
                let record = RawAccount {
                    name: nickname
                        .clone()
                        .unwrap_or_else(|| format!("账号{}", &uid[uid.len().saturating_sub(6)..])),
                    user_id: Some(uid.clone()),
                    jwt: jwt_value.clone(),
                    refresh_token: refresh_token.clone(),
                    added_at: Some(now.clone()),
                    updated_at: Some(now),
                    remark: None,
                };
                accounts.accounts.push(record.clone());
                record
            }
        };

        // 已有绑定只能由 OAuth 明确创建新会话时更新；普通导入只补尚不存在的绑定。
        if !accounts.device_bindings.contains_key(&uid) {
            bind_device(accounts, &uid, imported_device_id);
        }
        Ok(record)
    })?;
    if let Some(snapshot) = paths::profile_dir_for(variant, &uid).filter(|path| path.is_dir()) {
        let sync_result =
            crate::modules::trae::profile::backup_storage_before_write(&snapshot, variant)
                .and_then(|_| {
                    crate::modules::trae::icube::patch_cloudide_credentials_in_dir(
                        &snapshot,
                        variant,
                        &record.jwt,
                        refresh_token.as_deref(),
                    )
                });
        if let Err(error) = sync_result {
            store::append_log(
                &paths::checkin_log_file_for(variant),
                &format!(
                    "账号导入完成，但快照凭据同步失败: user={uid} 原因={}",
                    error.chars().take(300).collect::<String>()
                ),
            );
        }
    }
    Ok(record)
}

// ---------------------------------------------------------------------------
// 软删除 + 回收站（P5 §2.7）—— Trae 侧同构实现（刻意与 WB 侧不去重，见共享知识）
// ---------------------------------------------------------------------------
//
// 删除不再从账号库直接抹掉，而是**移入** `checkin_accounts.trash.<region>.json`。除账号记录外，
// **设备绑定**（I-2）与**分组关系**也一并移入回收站 ⇒ 恢复时原样还原（无损）。purge 是唯一
// 不可逆步：一并销毁登录态快照目录。留存策略：30 天 + 上限 200 条，由 `StartupMaintenance`
// 跑 [`sweep_all_trash`]。

/// 回收站留存窗口（毫秒）：30 天。与 WorkBuddy 侧同值。
pub const TRASH_RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// 回收站条数上限（先到先出）。
pub const TRASH_MAX_ENTRIES: usize = 200;

/// Trae 回收站条目（持久化形态）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashEntry {
    /// 原账号记录（原样保留 ⇒ 恢复无损）。
    pub account: RawAccount,
    /// 删除时间（ms）。
    pub deleted_at: i64,
    /// 到期时间（ms）= `deleted_at + TRASH_RETENTION_MS`。
    pub expires_at: i64,
    /// 冗余存作用域，便于跨 scope 审计（恢复不依赖它）。
    pub origin_scope: PlatformScope,
    /// 删除时摘下的设备绑定（恢复时还原；`None` = 原本无绑定）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    /// 删除时该账号所属分组（恢复时还原；`None` = 未分组）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
}

/// 读取某区域回收站（文件缺失 / 损坏 ⇒ 空表）。
pub fn load_trash_for_region(region: TraeRegion) -> Vec<TrashEntry> {
    store::read_json(&paths::accounts_trash_file_for_region(region))
}

/// 留存策略（**纯函数**）：清过期 + 裁上限（先到先出）。返回清理条数。
pub fn sweep_trash_entries(entries: &mut Vec<TrashEntry>, now: i64) -> usize {
    let before = entries.len();
    entries.retain(|entry| entry.expires_at > now);
    if entries.len() > TRASH_MAX_ENTRIES {
        entries.sort_by_key(|entry| entry.deleted_at);
        let excess = entries.len() - TRASH_MAX_ENTRIES;
        entries.drain(0..excess);
    }
    before - entries.len()
}

/// 软删除（按区域）：把账号记录 + 设备绑定 + 分组关系**移入**回收站。
///
/// 账号不存在 ⇒ `Err`（**不静默成功**，与 WorkBuddy 侧同形）。
pub fn trash_for_region(region: TraeRegion, user_id: &str) -> Result<(), String> {
    let (account, device_id) = mutate_accounts_for_region(region, |accounts| {
        let Some(index) = accounts
            .accounts
            .iter()
            .position(|account| resolve_user_id(account) == user_id)
        else {
            return Err("账号不存在".into());
        };
        let account = accounts.accounts.remove(index);
        // I-2：删账号一并摘下设备绑定 —— 但**移入回收站**（而非丢弃），恢复时还原。
        let device_id = accounts.device_bindings.remove(user_id);
        Ok((account, device_id))
    })?;

    // 分组关系同样移入回收站（恢复时还原），并从 live 分组文件移除（避免「孤儿成员」复活）。
    let groups_path = paths::groups_file_for_region(region);
    let mut groups: GroupsFile = store::read_json(&groups_path);
    let group_id = groups.membership.remove(user_id);

    let now = chrono::Local::now().timestamp_millis();
    let mut trash = load_trash_for_region(region);
    trash.push(TrashEntry {
        account,
        deleted_at: now,
        expires_at: now + TRASH_RETENTION_MS,
        origin_scope: scope_of_trae_region(region),
        device_id,
        group_id,
    });
    sweep_trash_entries(&mut trash, now);

    store::write_json(&paths::accounts_trash_file_for_region(region), &trash)?;
    store::write_json(&groups_path, &groups)?;
    Ok(())
}

/// 恢复（按区域）：把账号记录 + 设备绑定 + 分组关系从回收站移回 live。
///
/// live 已存在同 uid ⇒ `Err`（**不覆盖**，避免把现有账号冲掉而丢数据）。
pub fn restore_for_region(region: TraeRegion, user_id: &str) -> Result<(), String> {
    let mut trash = load_trash_for_region(region);
    let Some(index) = trash
        .iter()
        .position(|entry| resolve_user_id(&entry.account) == user_id)
    else {
        return Err("回收站中没有该账号".into());
    };
    let entry = trash[index].clone();
    mutate_accounts_for_region(region, |accounts| {
        if accounts
            .accounts
            .iter()
            .any(|account| resolve_user_id(account) == user_id)
        {
            return Err("账号库中已存在该账号，无法恢复".into());
        }
        // 还原设备绑定（I-2 的逆操作）。
        if let Some(device_id) = entry.device_id.clone() {
            accounts
                .device_bindings
                .insert(user_id.to_string(), device_id);
        }
        accounts.accounts.push(entry.account.clone());
        Ok(())
    })?;
    trash.remove(index);
    // 还原分组关系。
    if let Some(group_id) = entry.group_id.clone() {
        let groups_path = paths::groups_file_for_region(region);
        let mut groups: GroupsFile = store::read_json(&groups_path);
        groups.membership.insert(user_id.to_string(), group_id);
        store::write_json(&groups_path, &groups)?;
    }
    store::write_json(&paths::accounts_trash_file_for_region(region), &trash)?;
    Ok(())
}

/// 永久删除（**唯一不可逆步**）：从回收站真删 + 销毁关联登录态快照。
///
/// 凭据（`jwt` / `refresh_token`）内嵌在记录里，随记录一并销毁；**快照是独立目录**，
/// 必须显式删 —— 否则「删了账号，登录态快照还在」（安全：已删账号的登录态不应留存）。
///
/// ★ issue #28：删的是**该区域名下每一个快照池**（合并版池 + 历史池），走
/// [`paths::profile_dirs_for_region`]。本函数原先遍历
/// `variants_of_region(region) == [TraeWork, Trae] / [Global, GlobalTraeCode]`
/// —— 那是 issue #28 收敛前的两条程序位，而它们的客户端已被官方合并卸载、
/// 快照池也不再被写入 ⇒ **真正的合并版池一个都没删到**，症状是
/// 「永久删除了账号，它的登录态快照还躺在磁盘上」。
pub fn purge_for_region(region: TraeRegion, user_id: &str) -> Result<(), String> {
    let mut trash = load_trash_for_region(region);
    let Some(index) = trash
        .iter()
        .position(|entry| resolve_user_id(&entry.account) == user_id)
    else {
        return Err("回收站中没有该账号".into());
    };
    trash.remove(index);
    for dir in paths::profile_dirs_for_region(region, user_id) {
        let _ = std::fs::remove_dir_all(dir);
    }
    store::write_json(&paths::accounts_trash_file_for_region(region), &trash)?;
    Ok(())
}

/// 清空某区域回收站，返回删除条数（**不可逆**）。
pub fn clear_trash_for_region(region: TraeRegion) -> usize {
    let before = load_trash_for_region(region).len();
    if before > 0 {
        let _ = store::write_json(
            &paths::accounts_trash_file_for_region(region),
            &Vec::<TrashEntry>::new(),
        );
    }
    before
}

/// 留存清理（单区域）：清过期 + 裁上限。返回清理条数。
pub fn sweep_trash_for_region(region: TraeRegion, now: i64) -> usize {
    let mut trash = load_trash_for_region(region);
    let removed = sweep_trash_entries(&mut trash, now);
    if removed > 0 {
        let _ = store::write_json(&paths::accounts_trash_file_for_region(region), &trash);
    }
    removed
}

/// 全部 Trae region 的回收站留存清理（`StartupMaintenance` 调用）。
pub fn sweep_all_trash() -> usize {
    let now = chrono::Local::now().timestamp_millis();
    TraeRegion::all()
        .iter()
        .map(|region| sweep_trash_for_region(*region, now))
        .sum()
}

/// 回收站条目的**线上形态**（camelCase）。
fn trash_entry_view(entry: &TrashEntry) -> Value {
    let uid = resolve_user_id(&entry.account);
    json!({
        "key": uid,
        "userId": uid,
        "name": entry.account.name,
        "deletedAt": entry.deleted_at,
        "expiresAt": entry.expires_at,
        "originScope": entry.origin_scope.as_str(),
    })
}

/// 回收站列表的线上形态：`{ scope, entries }`（按删除时间倒序，最新在前）。
pub fn trash_list_value_for_region(region: TraeRegion) -> Value {
    let mut entries = load_trash_for_region(region);
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.deleted_at));
    let views: Vec<Value> = entries.iter().map(trash_entry_view).collect();
    json!({ "scope": scope_of_trae_region(region).as_str(), "entries": views })
}

/// 删除账号（默认变体，兼容壳）。
pub fn delete(user_id: &str, delete_profile: bool) -> Result<(), String> {
    delete_for(TraeVariant::default(), user_id, delete_profile)
}

/// 删除账号（按变体分家）—— **软删除**：移入回收站，可恢复（P5 §2.7）。
///
/// 账号记录、设备绑定、分组关系一并**移入**回收站（[`trash_for_region`]）⇒ 恢复无损。
///
/// `delete_profile = true` 时**额外**删除登录态快照目录。默认不删：
/// 快照可能包含用户还未备份的登录态，误删成本高于磁盘占用。
///
/// **删快照必须覆盖该区域名下每一个池**（issue #28）：issue #28 收敛后每个区域只剩
/// **一条程序位**（合并版），但历史池目录仍在磁盘上（迁移是幂等的、尽力而为的）。
/// 只删「当前变体那一个目录」会留下历史池里的同名快照 ⇒ 症状是「永久删除了账号，
/// 它的登录态快照还躺在磁盘上」。因此走 [`paths::profile_dirs_for_region`]，
/// 它按**区域**枚举全部池，不会删到另一区域的快照。
pub fn delete_for(variant: TraeVariant, user_id: &str, delete_profile: bool) -> Result<(), String> {
    trash_for_region(variant.region(), user_id)?;
    if delete_profile {
        for dir in paths::profile_dirs_for_region(variant.region(), user_id) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
    Ok(())
}

/// 更新账号（改名 / 换 JWT；默认变体，兼容壳）。
pub fn update(user_id: &str, name: Option<String>, raw_jwt: Option<String>) -> Result<(), String> {
    update_for(TraeVariant::default(), user_id, name, raw_jwt)
}

/// 更新账号（按变体分家）。
///
/// **I-3**：换 JWT 可能换掉账号主体（`:543-546` 同步改 uid），此时**旧 uid 的绑定必须删掉**
/// —— 它属于**旧账号**，留着就是错配；新 uid **不搬**旧绑定（旧设备的私钥对新账号不适用），
/// 留空后续期回落活跃目录并留痕。uid 未变时，普通账号信息更新保留绑定；若手动替换了
/// 已绑定账号的 JWT，则拒绝更新，因为该接口拿不到新凭据对应的设备身份。
pub fn update_for(
    variant: TraeVariant,
    user_id: &str,
    name: Option<String>,
    raw_jwt: Option<String>,
) -> Result<(), String> {
    let previous_uid = user_id.to_string();
    mutate_accounts_for(variant, |accounts| {
        let mut next_uid = previous_uid.clone();
        let device_bindings = &accounts.device_bindings;
        let account = accounts
            .accounts
            .iter_mut()
            .find(|account| resolve_user_id(account) == user_id)
            .ok_or("账号不存在")?;

        if let Some(name) = name {
            let name = name.trim().to_string();
            if !name.is_empty() {
                account.name = name;
            }
        }
        if let Some(raw_jwt) = raw_jwt {
            let raw_jwt = raw_jwt.trim().to_string();
            if !raw_jwt.is_empty() {
                let uid = jwt::user_id_of(&raw_jwt)
                    .filter(|uid| !uid.trim().is_empty())
                    .ok_or("无法从 JWT 解析 UserID，请检查格式")?;
                if uid == previous_uid
                    && jwt::normalize(&raw_jwt) != jwt::normalize(&account.jwt)
                    && device_bindings.contains_key(&previous_uid)
                {
                    return Err(
                        "该账号已绑定设备，无法确认手动替换的 JWT 是否属于同一设备会话。为避免续期时使用错误设备凭证，请通过 OAuth 重新授权后更新账号。".into(),
                    );
                }
                // JWT 可能换了账号：同步 uid，否则分组/积分/设备会错挂到旧 uid 上。
                account.user_id = Some(uid.clone());
                next_uid = uid;
                account.jwt = raw_jwt;
            }
        }
        account.updated_at = Some(store::now_iso());
        // I-3：uid 变了 ⇒ 旧绑定属于旧账号，删除（**不**搬给新 uid）。
        if next_uid != previous_uid {
            accounts.device_bindings.remove(&previous_uid);
        }
        Ok(())
    })
}

/// 设置账号备注（**字段级**更新，按 uid 定位；按变体分家）。
///
/// ## 为什么不并进 [`update_for`]
///
/// `update_for` 的 `name` 语义是「空串＝不动」（`Some("")` 被静默忽略）。
/// 备注必须支持**清空**，而清空就是空串 —— 两种语义挤进同一个参数位，
/// 迟早在某条调用路径上静默错一边（用户按了删除，界面收起，备注却还在）。
///
/// ## 空备注 = 删键，而不是写空串
///
/// 账号库是**用户可见**、且与参考实现跨工具共享的文件：没有备注就不该多出一个键。
///
/// ## 保留其余一切
///
/// 整份 `AccountsFile` 读改写（含 `device_bindings`），只动目标记录的一个键 ——
/// 与 [`update_for`] 同一条路径，因此 JWT / refresh token / 设备绑定都不会被抹掉。
///
/// `updated_at` **刻意不动**：它的语义是「改名 / 换 JWT / 刷新令牌」（见
/// [`RawAccount::updated_at`]），改备注不是账号本身变了。卡片页脚的「最近更新」
/// 因此保持原意，不会因为随手写了一句备注而跳。
pub fn set_remark_for(
    variant: TraeVariant,
    user_id: &str,
    remark: Option<&str>,
) -> Result<(), String> {
    mutate_accounts_for(variant, |accounts| {
        let account = accounts
            .accounts
            .iter_mut()
            .find(|account| resolve_user_id(account) == user_id)
            .ok_or("账号不存在")?;
        account.remark = remark
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string);
        Ok(())
    })
}

/// 创建分组，返回新分组 ID（默认变体，兼容壳）。
pub fn group_create(name: &str, color: &str) -> Result<String, String> {
    group_create_for(TraeVariant::default(), name, color)
}

/// 创建分组，返回新分组 ID（按变体分家）。
pub fn group_create_for(variant: TraeVariant, name: &str, color: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("分组名不能为空".into());
    }
    let mut groups = load_groups_for(variant);
    if groups.groups.iter().any(|group| group.name == name) {
        return Err("同名分组已存在".into());
    }
    let id = format!("g_{}", chrono::Local::now().timestamp_millis());
    let order = groups.groups.len() as i32 + 1;
    groups.groups.push(Group {
        id: id.clone(),
        name: name.to_string(),
        color: color.to_string(),
        order,
    });
    save_groups_for(variant, &groups)?;
    Ok(id)
}

/// 更新分组字段（默认变体，兼容壳）。
pub fn group_update(
    id: &str,
    name: Option<String>,
    color: Option<String>,
    order: Option<i32>,
) -> Result<(), String> {
    group_update_for(TraeVariant::default(), id, name, color, order)
}

/// 更新分组字段（按变体分家）。
pub fn group_update_for(
    variant: TraeVariant,
    id: &str,
    name: Option<String>,
    color: Option<String>,
    order: Option<i32>,
) -> Result<(), String> {
    let mut groups = load_groups_for(variant);
    let group = groups
        .groups
        .iter_mut()
        .find(|group| group.id == id)
        .ok_or("分组不存在")?;
    if let Some(name) = name.filter(|n| !n.trim().is_empty()) {
        group.name = name.trim().to_string();
    }
    if let Some(color) = color {
        group.color = color;
    }
    if let Some(order) = order {
        group.order = order;
    }
    save_groups_for(variant, &groups)
}

/// 删除分组；成员回落为「未分组」（即从 membership 中移除）；默认变体，兼容壳。
pub fn group_delete(id: &str) -> Result<(), String> {
    group_delete_for(TraeVariant::default(), id)
}

/// 删除分组（按变体分家）；成员回落为「未分组」（即从 membership 中移除）。
pub fn group_delete_for(variant: TraeVariant, id: &str) -> Result<(), String> {
    let mut groups = load_groups_for(variant);
    groups.groups.retain(|group| group.id != id);
    groups.membership.retain(|_, gid| gid != id);
    save_groups_for(variant, &groups)
}

/// 把账号移入/移出分组（`None` 表示移出到「未分组」）；默认变体，兼容壳。
pub fn move_to_group(user_id: &str, group_id: Option<String>) -> Result<(), String> {
    move_to_group_for(TraeVariant::default(), user_id, group_id)
}

/// 把账号移入/移出分组（按变体分家；`None` 表示移出到「未分组」）。
pub fn move_to_group_for(
    variant: TraeVariant,
    user_id: &str,
    group_id: Option<String>,
) -> Result<(), String> {
    let mut groups = load_groups_for(variant);
    match group_id.filter(|gid| !gid.trim().is_empty()) {
        Some(group_id) => {
            if !groups.groups.iter().any(|group| group.id == group_id) {
                return Err("目标分组不存在".into());
            }
            groups.membership.insert(user_id.to_string(), group_id);
        }
        None => {
            groups.membership.remove(user_id);
        }
    }
    save_groups_for(variant, &groups)
}

// ---------------------------------------------------------------------------
// 执行范围
// ---------------------------------------------------------------------------

/// 签到/切换的执行范围。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// 全部账号。
    All,
    /// 指定分组。
    Group(String),
    /// 显式选中的账号。
    Selected(Vec<String>),
}

impl Scope {
    /// 解析 `all` / `group:<id>` / `selected`。
    ///
    /// 未知输入返回 `Err` 而非静默当成 `All`：把范围解析错误当成「全量执行」
    /// 会让用户以为只签了一组，实际签了全部账号，属于不可接受的静默行为放大。
    pub fn parse(raw: &str) -> Result<Scope, String> {
        let raw = raw.trim();
        match raw {
            "all" | "" => Ok(Scope::All),
            "selected" => Ok(Scope::Selected(Vec::new())),
            other => match other.strip_prefix("group:") {
                Some(group_id) if !group_id.is_empty() => Ok(Scope::Group(group_id.to_string())),
                _ => Err(format!("未知的执行范围: {other}")),
            },
        }
    }
}

/// 按范围解析目标 userId 列表（默认变体，兼容壳）。
pub fn resolve_user_ids(scope: &Scope, user_ids: Option<Vec<String>>) -> Vec<String> {
    resolve_user_ids_for(TraeVariant::default(), scope, user_ids)
}

/// 按范围解析目标 userId 列表（按变体分家）。
///
/// `Selected` 会与 `user_ids` 参数合并；`All` / `Group` 忽略 `user_ids`
/// （前端切换范围时可能残留上一次的勾选，忽略比取交集更符合直觉）。
///
/// **`All` 指的是「该变体的全部账号」**，不是「全部账号」——
/// 这正是「Trae CN 签到不该动到 Trae Work 账号」的落点。
pub fn resolve_user_ids_for(
    variant: TraeVariant,
    scope: &Scope,
    user_ids: Option<Vec<String>>,
) -> Vec<String> {
    let groups = load_groups_for(variant);
    match scope {
        Scope::All => entries_for(variant)
            .into_iter()
            .map(|(uid, _)| uid)
            .collect(),
        Scope::Group(group_id) => entries_for(variant)
            .into_iter()
            .filter(|(uid, _)| groups.membership.get(uid) == Some(group_id))
            .map(|(uid, _)| uid)
            .collect(),
        Scope::Selected(explicit) => {
            let mut wanted = explicit.clone();
            if let Some(extra) = user_ids {
                for uid in extra {
                    if !wanted.contains(&uid) {
                        wanted.push(uid);
                    }
                }
            }
            wanted
        }
    }
}

// ---------------------------------------------------------------------------
// 令牌交换（AuthCode 落库 / refreshToken 刷新）
// ---------------------------------------------------------------------------

/// `ExchangeToken` 的响应摘要：新 JWT + 可能轮换过的 refresh_token。
#[derive(Debug, Clone)]
pub(crate) struct ExchangedToken {
    /// 完整 `Cloud-IDE-JWT <token>` 头值。
    pub(crate) jwt: String,
    /// 上游若轮换了 refresh_token 则带上；否则 `None`（沿用旧的）。
    pub(crate) refresh_token: Option<String>,
}

/// refresh 交换的失败详情。
///
/// 三态（**三者不得混为一谈**，用户动作完全不同）：
/// - `server_rejected = true`：服务端**明确拒绝**（旧形态数字 `code != 0`）
///   ⇒ refresh_token 已确定失效 ⇒ 文案「凭据已失效，请重新登录该账号」；
/// - `invalid_param = true`：上游判**请求参数无效**（火山 `10101/040004` 一类）
///   ⇒ **请求形状**与上游协议不符，与凭据无关 ⇒ 文案必须指向「工具需要更新」，
///   而不是「稍后重试」（后者会让死配置无限重试，正是 2026-10-22 的缺陷形态：
///   refresh 体缺 `DeviceInfo`/`IDEVersion` 被拒，重试了 14 天没人知道）；
/// - 两者皆假：网络 / 解析等**短暂**失败 ⇒ 文案「暂时失败，可稍后重试」。
///
/// ★ **不得**把异构响应（无 `code`/`message` 的信封）误判为「凭据失效」——
/// 参考 `oauth.rs:859` 记录了这正是旧实现的缺陷（`unwrap_or(-1)` 误判）。
#[derive(Debug, Clone)]
pub(crate) struct RefreshExchangeError {
    /// 失败原因（可进日志与错误文案；**不含任何令牌正文**）。
    pub(crate) message: String,
    /// 是否属于「服务端明确拒绝」。
    pub(crate) server_rejected: bool,
    /// 是否属于「上游判定请求参数无效」（协议/形状问题，不是凭据问题）。
    pub(crate) invalid_param: bool,
    /// ★ 是否属于「refresh_token 本身已彻底失效」——**重试永远不会成功**。
    ///
    /// ## 为什么必须与 `invalid_param` / 瞬时失败分开
    ///
    /// 上游对「这枚 refresh_token 不认」回的是火山信封
    /// `code=20101/040012: Token 无效：refresh token is invalid`。它不是
    /// 「参数形状错」（`10101/040004`），也不是网络抖动 —— 它是**凭据被判死**。
    ///
    /// 改造前它落进「协议级失败、继续探测」那一支，最终被
    /// [`refresh_error_message`] 映射成「刷新暂时失败，可稍后重试」。后果是
    /// 后台每轮重试同一条死凭据、**永远失败**，而用户只会在某天发现账号不能用了
    /// （实测：两个账号各失败 26 / 23 次、0 成功，界面上零提示）。
    ///
    /// ⇒ 这一位为真时，调用方必须：① 停止重试；② 落一条**终态**冷却记录；
    /// ③ 让界面显示「需重新登录」。
    pub(crate) terminal: bool,
}

impl RefreshExchangeError {
    fn transport(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            server_rejected: false,
            invalid_param: false,
            terminal: false,
        }
    }

    /// 火山信封里「参数无效」的两种码：`Code=10101` 与 `StandardCode=040004`。
    ///
    /// 实测真机响应：`code=10101/040004: 无效参数：{__Message.field}` —— 消息里的
    /// 字段名还是**未替换的占位符**，所以只能靠码判定，不能靠文案。
    fn params_invalid(code: &str, standard: &str) -> bool {
        code == "10101" || standard == "040004"
    }

    /// 火山信封里「refresh_token 已失效」的码：`Code=20101` 与 `StandardCode=040012`。
    ///
    /// ## 判据必须是**码**，不能是文案
    ///
    /// 上游的 `Message` 是英文自由文本（`Token 无效：refresh token is invalid`），
    /// 措辞会漂；而 `StandardCode=040012` 是稳定的机器码。两者都收是为了容忍
    /// 只回其一的形态（与 [`Self::params_invalid`] 同一取舍）。
    ///
    /// ⚠️ 反例（**不要**把这些也判成终态）：`20403` / `20405` 是**设备凭证**
    /// 不匹配，换对私钥就可能成功 —— 那是可恢复的，按可重试处理。
    fn token_revoked(code: &str, standard: &str) -> bool {
        code == "20101" || standard == "040012"
    }
}

/// 一个刷新变体（**纯数据**，便于单测断言顺序与签名路径）。
#[derive(Debug, Clone)]
pub(crate) struct RefreshVariant {
    /// 诊断标签（错误消息里逐变体列出）。
    pub(crate) tag: String,
    /// 完整请求 URL。
    pub(crate) url: String,
    /// DeviceProof 的签名路径（无 Proof 的变体为空串）。
    pub(crate) sign_path: &'static str,
    /// 请求体。
    pub(crate) payload: Value,
    /// 是否带 `x-cloudide-token: ""`（空串头）。
    pub(crate) with_cloudide_token: bool,
}

/// refresh 请求体（**逐字对齐客户端 1.107.1 的 `exchangeTokenByRefreshToken`**）：
///
/// ```text
/// { ClientID, ClientSecret:"", RefreshToken, DeviceInfo, DeviceProof, IDEVersion }
/// ```
///
/// ## 2026-10-22 真机缺陷（本次修复的对象）
///
/// 改造前的形状是 `{ClientID, RefreshToken, DeviceID, PlatformCode, DeviceProof}`
/// —— 扁平设备字段、**没有 `DeviceInfo`/`IDEVersion`**。上游对它的回答是
/// `10101/040004 无效参数`（四步变体全挂），于是：
/// 账号 JWT 到期后自动续期 100% 失败，而错误被归成「暂时失败，可稍后重试」⇒
/// 后台每 12 小时重试一次死配置，用户只看到卡片上「凭据已过期」，日志里零痕迹。
///
/// 客户端源码（`out/main.js`，`_buildDeviceInfo` + `exchangeTokenByRefreshToken`）
/// 是本函数的唯一依据：AuthCode 与 refresh **发同一个 `DeviceInfo`**，字段一个不能少。
///
/// `ClientSecret` 是**空串**（不是 `oauth_client::DEFAULT_CLIENT_SECRET`）——
/// 客户端原文 `ClientSecret:""`，旧协议里的 `"-"` 与之无关。
pub(crate) fn build_refresh_payload(
    client_id: &str,
    refresh_token: &str,
    device_info: Value,
    app_version: &str,
    proof: Option<Value>,
) -> Value {
    let mut payload = serde_json::Map::new();
    payload.insert("ClientID".into(), json!(client_id));
    payload.insert("ClientSecret".into(), json!(""));
    payload.insert("RefreshToken".into(), json!(refresh_token));
    payload.insert("DeviceInfo".into(), device_info);
    // 无设备私钥时（导入/备份搬来的账号）**不发 proof**：签名原文必须用私钥，
    // 编一个出来只会让上游回 20405。少一个字段是「诚实地说我没有私钥」。
    if let Some(proof) = proof {
        payload.insert("DeviceProof".into(), proof);
    }
    payload.insert("IDEVersion".into(), json!(app_version));
    Value::Object(payload)
}

/// 构造 refresh 的**变体链**（顺序即优先级，纯函数 ⇒ 可单测）。
///
/// ## 变体维度（三条，与客户端 1.107.1 的失败面一一对应）
///
/// | 维度 | 取值 | 为什么 |
/// |:--|:--|:--|
/// | 端点 | 新路径 `account_base` / 旧端点 `icube_base` | 客户端 `this.apiHost` vs 旧 cloudide 路由 |
/// | 签名 | P1363 / DER | 私钥编码形态 |
/// | **产品线** | 变体自己的线 / **另一条线** | ★ refresh_token 绑的是**签发它的那把钥匙** |
///
/// ## ★ 为什么必须试「另一条线」（2026-10-22 真机根因）
///
/// 上游对「拿 A 线的 refresh_token 去换 B 线的 token」的回答是
/// `10101/040004` + `Data.__Message.error = "refresh token is not matched to the client"`
/// —— 而且**官方客户端自己也会撞上**（真机日志 2026-10-20 18:01，Trae CN 客户端
/// 用自己的 storage 里的 refresh_token 连试 27 次，全是这个错）。
///
/// 也就是说：一个账号的 refresh_token 可能属于**另一条产品线的客户端**
/// （同一台机器上装了 SOLO_CN 与 TRAE_CN 两个客户端时极常见），
/// 而我们的账号库**按区域分家**（SOLO 与 TRAE 共用同一本 CN 库）⇒
/// 库里的 token 与「本变体该用的钥匙」可能对不上。
///
/// 因此链的末尾追加「另一条线」的两个变体（带 proof / 不带 proof）：
/// 本线的钥匙被拒时再试另一把，成功即写回。
///
/// 变体清单：
/// | 步 | 端点 | 请求体 | DeviceProof | 产品线 |
/// |:--|:---|:---|:---|:---|
/// | 1 | `${account_base}/trae/api/v3/oauth/ExchangeToken` | 客户端体 | P1363 | 本线 |
/// | 2 | 同 1 | 同 1 | DER | 本线 |
/// | 3 | `${icube_base}/cloudide/api/v3/trae/oauth/ExchangeToken` | 同 1 | P1363 | 本线 |
/// | 4 | `${account_base}/trae/api/v3/oauth/ExchangeToken` | 同 1 但**无** proof | 无 | 本线 |
/// | 5 | 同 1 | 同 1 | P1363 | **另一条线** |
/// | 6 | 同 1 | 同 1 但**无** proof | 无 | **另一条线** |
fn build_refresh_variants(
    variant: TraeVariant,
    refresh_token: &str,
    secret: Option<&icube::DeviceSecret>,
) -> Vec<RefreshVariant> {
    let endpoints = crate::modules::trae::endpoints_for(variant);
    let new_url = format!("{}{TRAE_EXCHANGE_TOKEN_PATH}", endpoints.account_base);
    let legacy_url = format!("{}{TRAE_EXCHANGE_TOKEN_LEGACY_PATH}", endpoints.icube_base);

    // ★ 请求体骨架与 AuthCode 链**同源**：[`oauth::ClientFacts`] 是 `DeviceInfo`
    //   与 `IDEVersion` 的唯一派生点。没有设备身份（客户端从没启动过）时这两项
    //   没有可信取值 ⇒ 只能退化成「无 proof」形态，由上游判定。
    let base_facts =
        secret.map(|secret| oauth::ClientFacts::from_identity(secret.identity.clone()));

    let own_line = variant.oauth_line();
    let other_line = match own_line {
        OAuthLine::Solo => OAuthLine::Trae,
        OAuthLine::Trae => OAuthLine::Solo,
    };

    let mut variants = Vec::with_capacity(6);
    for (line, tag_prefix) in [(own_line, ""), (other_line, "OtherLine/")] {
        let line_client_id = crate::modules::trae::oauth_client::oauth_client().client_id_for(line);
        let Some(facts) = base_facts.as_ref().map(|facts| facts.with_line(line)) else {
            // 没有设备身份 ⇒ 只能发「无 proof」形态（且只需要试一次）。
            variants.push(RefreshVariant {
                tag: format!("{tag_prefix}Refresh/NoProof"),
                url: new_url.clone(),
                sign_path: "",
                payload: build_refresh_payload(
                    line_client_id,
                    refresh_token,
                    Value::Null,
                    "",
                    None,
                ),
                with_cloudide_token: true,
            });
            continue;
        };
        let device_info = oauth::device_info_payload(&facts);
        let app_version = facts.app_version();

        // 本线：P1363 / DER（新端点）+ P1363（旧端点）+ 无 proof（新端点）。
        // 另一条线：P1363（新端点）+ 无 proof（新端点）—— 线是兜底轴，不必铺满。
        let plans: Vec<(&str, &str, Option<ProofSigFormat>)> = if tag_prefix.is_empty() {
            vec![
                (
                    new_url.as_str(),
                    TRAE_EXCHANGE_TOKEN_PATH,
                    Some(ProofSigFormat::P1363),
                ),
                (
                    new_url.as_str(),
                    TRAE_EXCHANGE_TOKEN_PATH,
                    Some(ProofSigFormat::Der),
                ),
                (
                    legacy_url.as_str(),
                    TRAE_EXCHANGE_TOKEN_LEGACY_PATH,
                    Some(ProofSigFormat::P1363),
                ),
                (new_url.as_str(), TRAE_EXCHANGE_TOKEN_PATH, None),
            ]
        } else {
            vec![
                (
                    new_url.as_str(),
                    TRAE_EXCHANGE_TOKEN_PATH,
                    Some(ProofSigFormat::P1363),
                ),
                (new_url.as_str(), TRAE_EXCHANGE_TOKEN_PATH, None),
            ]
        };

        for (index, (url, sign_path, format)) in plans.into_iter().enumerate() {
            // 签名失败（私钥形态变化）时**跳过该变体**而不是整体失败：
            // 后面还有无 proof 的兜底，多一条路总比直接放弃好。
            let proof = match format {
                Some(format) => {
                    let Some(secret) = secret else { continue };
                    match icube::device_proof(
                        &secret.credential,
                        sign_path,
                        line_client_id,
                        refresh_token,
                        format,
                    ) {
                        Ok(proof) => Some(proof),
                        Err(_) => continue,
                    }
                }
                None => None,
            };
            let tag = match (format, index) {
                (Some(ProofSigFormat::P1363), 0) => format!("{tag_prefix}Refresh/Proof/P1363"),
                (Some(ProofSigFormat::Der), 1) => format!("{tag_prefix}Refresh/Proof/DER"),
                (Some(ProofSigFormat::P1363), 2) => {
                    format!("{tag_prefix}Refresh/LegacyEndpoint/Proof/P1363")
                }
                _ => format!("{tag_prefix}Refresh/NoProof"),
            };
            variants.push(RefreshVariant {
                tag,
                url: url.to_string(),
                sign_path: if proof.is_some() { sign_path } else { "" },
                payload: build_refresh_payload(
                    line_client_id,
                    refresh_token,
                    device_info.clone(),
                    &app_version,
                    proof,
                ),
                with_cloudide_token: true,
            });
        }
    }

    variants
}

/// 读某账号**绑定的**设备身份（[`refresh_jwt_for`] 的唯一取值点）。
///
/// 抽成具名函数而不是内联在 `refresh_jwt_for` 里：一是与 `snapshot_data_dir_for`
/// 同一套「唯一取值点」写法，二是让「绑定读得到 / 读不到」这条**可单测**
/// （`refresh_jwt_for` 本体要发网络请求，测不动）。
/// 「读到的值确实被传下去」由签名保证：`exchange_token_for` 必须收第三个实参。
#[cfg(test)]
fn bound_device_id(variant: TraeVariant, user_id: &str) -> Option<String> {
    load_accounts_for(variant)
        .device_bindings
        .get(user_id)
        .cloned()
}

/// 解析本次续期要用的**设备凭证**（**同源优先**，[`exchange_token_for`] 的唯一取值点）。
///
/// - `Some(id)` ⇒ [`icube::device_secret_by_device_id`] **按 id 精确取**，不依赖活跃度；
/// - `None`（旧账号 / 无绑定）⇒ [`icube::device_secret_for`] 回落「当前目录的那一条」，
///   并**写一条留痕日志** —— 这条路径拿到的私钥可能与账号当初用的那台不一致，
///   出问题时必须能从日志里看出来「这次是猜的」。
///
/// 抽出来是为了**可测**：`exchange_token_for` 的其余部分要发网络请求，
/// 而「到底取了哪台设备的私钥」正是 T13-4 要钉住的那件事。
fn resolve_refresh_secret(
    variant: TraeVariant,
    device_id: Option<&str>,
) -> Result<icube::DeviceSecret, icube::IcubeError> {
    match device_id.map(str::trim).filter(|value| !value.is_empty()) {
        Some(device_id) => icube::device_secret_by_device_id(variant, device_id),
        None => {
            // 留痕：不阻塞流程，但必须留下「这次没有绑定、是猜的」这个事实。
            store::append_log(
                &paths::checkin_log_file_for(variant),
                &format!(
                    "设备凭证回落：账号无绑定 deviceId，改用【{}】当前目录的那一条\
                     （续期若报 20403/20405，请重新从客户端导入账号以重建绑定）",
                    variant.display_name()
                ),
            );
            icube::device_secret_for(variant)
        }
    }
}

/// 调 `ExchangeToken` 把 refresh_token 换成 access token（**四步变体链**）。
///
/// **不做任何落盘**：调用方决定「这条凭据属于谁、要不要写回」。
/// 抽出来是为了让两个调用方共享同一份线上协议：
/// - [`refresh_jwt_for`]（已存在账号的续期）：先用旧记录定位账号，再校验 uid 一致后写回；
/// - `oauth::perform_login` 的**兼容路径**（回调直接给 refreshToken，老形态）。
///
/// ## 为什么这是本轮的核心修复之一
///
/// 改造前这里只发 `{ClientID, RefreshToken, ClientSecret, UserID}` —— 那正是参考项目
/// **自己排在最后、并标注「保留至固化协议验证期结束」的旧协议兜底**，且全仓
/// `DeviceProof` 零命中 ⇒ 自动续期走的是一条上游很可能已不接受的路径。
/// ## 设备凭证的来源（**同源优先**）
///
/// `device_id` = 该账号**绑定的**那台设备（[`AccountsFile::device_bindings`]，G-b）：
/// - `Some(id)` ⇒ [`icube::device_secret_by_device_id`] **按 id 精确取**
///   （不依赖活跃度）—— 客户端换过设备、或本变体有多个候选目录时，
///   「活跃目录里的那一条」未必是这台，用错私钥会被上游拒（20403/20405）；
/// - `None`（旧账号 / 无绑定）⇒ [`icube::device_secret_for`] 回落「当前目录的那一条」，
///   并**写一条留痕日志**：这条路径拿到的私钥可能与账号当初用的那台不一致，
///   出问题时必须能从日志里看出来「这次是猜的」。
pub(crate) async fn exchange_token_for(
    variant: TraeVariant,
    refresh_token: &str,
    device_id: Option<&str>,
) -> Result<ExchangedToken, RefreshExchangeError> {
    let secret = resolve_refresh_secret(variant, device_id);
    let secret_note = secret
        .as_ref()
        .err()
        .map(|error| format!("{}（kind={}）", error.user_message(variant), error.kind()));
    let secret = secret.ok();

    // `x-device-id`：有设备凭证时与 DeviceProof 的 DeviceID 同源（参考
    // `load_or_create_oauth_device` 正是把 oauth 设备 id 覆盖成 icube 的 deviceId）。
    //
    // ★ 无凭证时**不发这个头**，绝不回落到任何「本机自造」的 device_id：
    // 自造值与签名私钥不匹配，上游只会回 20403/20405（参考自己的注释已经写明）。
    // 少一个头是「诚实地说我没有设备身份」，编一个出来是「撒谎」。
    let header_device_id = secret
        .as_ref()
        .map(|secret| secret.credential.device_id.clone());

    // ★ `ClientID` 按**产品线**取（SOLO 与 TRAE 各有独立的一把钥匙，见
    // `OAuthLine::default_client_id`）。它与授权 URL / AuthCode 交换用的是同一个
    // 取值函数 —— 三处必须同源，否则等于拿 A 线的钥匙兑 B 线的 token。
    // ★ `ClientID` **按产品线**取（SOLO 与 TRAE 各有一把钥匙，见
    // `OAuthLine::default_client_id`），且**每个变体各取各的** ——
    // refresh_token 是「签发它的那把钥匙」的凭证，拿错钥匙上游会回
    // `refresh token is not matched to the client`（2026-10-22 真机实测，
    // 官方客户端自己也会撞）。取值函数由 `build_refresh_variants` 内部统一调用。
    let variants = build_refresh_variants(variant, refresh_token, secret.as_ref());

    let mut errors: Vec<String> = Vec::new();
    let mut last_error: Option<RefreshExchangeError> = None;
    for plan in &variants {
        match try_refresh_variant(plan, header_device_id.as_deref()).await {
            Ok((access_token, refresh_token, _body)) => {
                return Ok(ExchangedToken {
                    jwt: jwt::authorization_header(&access_token),
                    refresh_token,
                });
            }
            Err(error) => {
                // 旧形态数字 code != 0：服务端明确拒绝，立即采纳不再探测。
                if error.server_rejected {
                    return Err(error);
                }
                // ★ refresh_token 已失效 ⇒ **立即采纳，不再探测其余变体**。
                //
                // 判据是「上游说这枚 token 不认」，与走哪条签名路径 / 哪个
                // ClientID 无关 —— 再换三个变体只会对上游多打三次注定失败的
                // 请求（实测这会让日志被同一条错误刷屏，也增加了触发风控的机会）。
                if error.terminal {
                    return Err(error);
                }
                // 签名路径一并进错误消息：20405 的首要排查项就是「签名原文里的路径
                // 与请求 URL 的路径是否匹配」，不给出来用户只能靠猜。
                errors.push(if plan.sign_path.is_empty() {
                    format!("{}: {}", plan.tag, error.message)
                } else {
                    format!(
                        "{}（签名路径 {}）: {}",
                        plan.tag, plan.sign_path, error.message
                    )
                });
                last_error = Some(error);
            }
        }
    }

    // 全部失败：**逐变体列出**（否则用户无从判断是协议问题还是凭据问题）。
    let mut message = format!("全部刷新变体失败 → {}", errors.join(" | "));
    if let Some(note) = secret_note {
        message.push_str(&format!("；未取到设备凭证：{note}"));
    }
    Err(RefreshExchangeError {
        message,
        server_rejected: last_error
            .as_ref()
            .map(|error| error.server_rejected)
            .unwrap_or(false),
        invalid_param: last_error
            .as_ref()
            .map(|error| error.invalid_param)
            .unwrap_or(false),
        terminal: last_error
            .as_ref()
            .map(|error| error.terminal)
            .unwrap_or(false),
    })
}

/// 把刷新失败映射成**可操作**的用户文案（纯函数，可单测）。
///
/// 四态映射（与 [`RefreshExchangeError`] 的字段一一对应）：
/// - 「refresh_token 已失效」⇒ **终态**，重新登录才有效（重试没有意义）；
/// - 「凭据已失效」 ⇒ 重新登录（重试没有意义）；
/// - 「上游判参数无效」 ⇒ **请求形状**不对（协议变更/字段缺失），重试同样没有意义，
///   必须让用户看到「这不是等一下就好」；
/// - 其余 ⇒ 网络/解析抖动，稍后重试有用。
///
/// 2026-10-22 的缺陷正是把第二种混进第三种：`10101/040004` 被当成「暂时失败」，
/// 后台每轮重试同一条死配置、日志又不留痕，用户只看到卡片上「凭据已过期」。
/// 2026-12-01 再次踩到同型缺陷：`20101/040012`（refresh_token 已失效）也被当成
/// 「暂时失败」，两个账号各空转 26 / 23 轮而界面零提示。
pub(crate) fn refresh_error_message(error: &RefreshExchangeError) -> String {
    if error.terminal {
        // ★ 文案必须点明「重试无用、要重新登录」：这条会被后台循环与账号卡片
        //   同时消费，写成「暂时失败」会让用户一直等一个不会到来的恢复。
        format!(
            "refresh_token 已失效（{}）—— 重试无效，请重新登录该账号",
            error.message
        )
    } else if error.server_rejected {
        format!("凭据已失效，请重新登录该账号（{}）", error.message)
    } else if error.invalid_param {
        format!(
            "上游拒绝续期请求的参数 —— 请求形状与上游协议不符，重试无用；请先手动重新登录/重新导入该账号，并反馈此问题（{}）",
            error.message
        )
    } else {
        format!("刷新暂时失败，可稍后重试（{}）", error.message)
    }
}

/// 单个刷新变体尝试：设备头请求 → 火山信封错误解析 → token 提取。
///
/// 与 AuthCode 场景的差异：
/// - refresh_token 可能**不轮换**：响应缺 `RefreshToken` 视为成功（调用方保留旧值）；
/// - 仅旧形态数字 `code != 0` 判为「服务端明确拒绝」（`server_rejected = true`）；
///   火山错误信封（20403/20405 等设备/协议错误）视为变体失败、继续探测。
async fn try_refresh_variant(
    plan: &RefreshVariant,
    device_id: Option<&str>,
) -> Result<(String, Option<String>, Value), RefreshExchangeError> {
    let client = crate::modules::trae::credits::trae_http_client();
    let mut request = client
        .post(&plan.url)
        .header("content-type", "application/json")
        .header("accept", "*/*")
        // 设备头（F-70 情报：ExchangeToken 专属错误码 20403=Device not match /
        // 20405=Device proof required ⇒ 交换与设备绑定强相关）。
        // `x-device-id` 只在**取到 icube 设备凭证**时带（见 `exchange_token_for`）。
        .header("x-app-id", TRAE_OAUTH_APP_ID)
        .header("x-platform-code", TRAE_PAGE_PLATFORM_CODE);
    if let Some(device_id) = device_id {
        request = request.header("x-device-id", device_id);
    }
    if plan.with_cloudide_token {
        // 实测：`x-cloudide-token` 必须为**空字符串**——带旧 token 报 20405，
        // 完全不带该头报 20403。
        request = request.header("x-cloudide-token", "");
    }
    let response = request.json(&plan.payload).send().await.map_err(|e| {
        // 与签到路径同一出口：展开 source 链，否则只剩「请求失败: error sending
        // request for url (…)」，用户无从判断是重试还是修网络。
        RefreshExchangeError::transport(format!(
            "请求失败: {}",
            crate::modules::net::describe_transport_error(&e)
        ))
    })?;

    let status = response.status().as_u16();
    let body: Value = response.json().await.map_err(|e| {
        RefreshExchangeError::transport(format!("解析响应失败 (HTTP {status}): {e}"))
    })?;

    // 火山信封错误：协议级失败（可能是 DeviceProof/设备问题），继续探测下一变体。
    if let Some(code) = dig_string(&body, &["ResponseMetadata", "Error", "Code"]) {
        if code != "0" {
            let message = dig_string(&body, &["ResponseMetadata", "Error", "Message"])
                .unwrap_or_else(|| "未知错误".into());
            let standard = dig_string(&body, &["ResponseMetadata", "Error", "StandardCode"])
                .unwrap_or_default();
            // ★ `10101/040004` = 「参数无效」⇒ 请求**形状**问题，不是凭据问题。
            //   必须与网络抖动分开：它重试一万次也不会成功（2026-10-22 缺陷）。
            // ★ `20101/040012` = 「refresh_token 已失效」⇒ **终态**，重试同样无用
            //   （改造前被当成「暂时失败」，后台空转 26 轮而界面无声）。
            return Err(RefreshExchangeError {
                message: format!("code={code}/{standard}: {message}"),
                server_rejected: false,
                invalid_param: RefreshExchangeError::params_invalid(&code, &standard),
                terminal: RefreshExchangeError::token_revoked(&code, &standard),
            });
        }
    }
    // 旧形态数字 code：**唯一可信的**「服务端明确拒绝」信号。
    if let Some(code) = body.get("code").and_then(|value| value.as_i64()) {
        if code != 0 {
            let message = body
                .get("message")
                .and_then(|value| value.as_str())
                .unwrap_or("未知错误");
            return Err(RefreshExchangeError {
                message: format!("code={code}: {message}"),
                server_rejected: true,
                invalid_param: false,
                terminal: false,
            });
        }
    }

    let access = find_token_value(&body, ACCESS_TOKEN_KEYS).filter(|token| !token.is_empty());
    let refresh = find_token_value(&body, REFRESH_TOKEN_KEYS).filter(|token| !token.is_empty());
    match access {
        Some(access) => Ok((access, refresh, body)),
        None => Err(RefreshExchangeError::transport(format!(
            "响应中未找到 AccessToken 字段（响应键：{}）",
            key_paths(&body).join(" | ")
        ))),
    }
}

/// 按路径逐层取值并转成字符串（数字也接受）。
fn dig_string(value: &Value, path: &[&str]) -> Option<String> {
    let mut current = value;
    for key in path {
        current = current.get(*key)?;
    }
    if let Some(text) = current.as_str() {
        return Some(text.to_string());
    }
    current.as_i64().map(|number| number.to_string())
}

/// access token 的候选键（精确名优先，其次大小写不敏感）。
const ACCESS_TOKEN_KEYS: &[&str] = &["AccessToken", "access_token", "token", "Jwt", "JWT"];
/// refresh token 的候选键。
const REFRESH_TOKEN_KEYS: &[&str] = &["RefreshToken", "refresh_token"];

/// 在 JSON 树中递归查找指定键（大小写不敏感）的首个非空字符串值。
fn find_token_value(value: &Value, keys: &[&str]) -> Option<String> {
    match value {
        Value::Object(map) => {
            // 精确匹配优先，其次大小写不敏感。
            for key in keys {
                if let Some(found) = map.get(*key).and_then(|v| v.as_str()) {
                    if !found.is_empty() {
                        return Some(found.to_string());
                    }
                }
            }
            for (key, candidate) in map {
                if keys.iter().any(|k| k.eq_ignore_ascii_case(key)) {
                    if let Some(found) = candidate.as_str() {
                        if !found.is_empty() {
                            return Some(found.to_string());
                        }
                    }
                }
            }
            for candidate in map.values() {
                if let Some(found) = find_token_value(candidate, keys) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(items) => items.iter().find_map(|item| find_token_value(item, keys)),
        _ => None,
    }
}

/// 收集 JSON 的键路径（**只有键名、不含值**），用于「找不到 token」时的诊断。
fn key_paths(value: &Value) -> Vec<String> {
    fn walk(value: &Value, prefix: &str, depth: usize, out: &mut Vec<String>) {
        if depth > 6 || out.len() >= 40 {
            return;
        }
        match value {
            Value::Object(map) => {
                for (key, child) in map {
                    let path = if prefix.is_empty() {
                        key.clone()
                    } else {
                        format!("{prefix}.{key}")
                    };
                    out.push(path.clone());
                    walk(child, &path, depth + 1, out);
                }
            }
            Value::Array(items) => {
                for (index, child) in items.iter().enumerate().take(3) {
                    walk(child, &format!("{prefix}[{index}]"), depth + 1, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(value, "", 0, &mut out);
    out
}

/// 用 AuthCode 交换得到的 `(jwt, refresh_token)` 落库（OAuth 登录的收尾动作）。
///
/// 与 [`add_manual`] 的差别就是**本模块原先最大的缺口**：粘贴式账号
/// `refresh_token` 恒为 `None`，因此 JWT 到期后只能重新粘贴；OAuth 登录的账号
/// 从这里起就带着 refresh_token，[`refresh_jwt`] 之后能自动续期。
///
/// ## 已存在同 uid 时的合并语义（每一步都必须有理由）
///
/// | 字段 | 动作 | 为什么 |
/// |:---|:---|:---|
/// | `jwt` | **覆盖** | 本次登录的唯一产物，不覆盖等于没登录 |
/// | `refresh_token` | 传了才覆盖 | 上游可能不轮换；用 `None` 清空会让刚登录的账号立刻失去自动续期 |
/// | `user_id` | 覆盖并补全 | 旧记录可能只靠 JWT 现算 uid，落成显式值能抗 JWT 解析失败 |
/// | `name` | 传了才覆盖 | 用户在库里改过备注名时，不该被上游昵称冲掉 |
/// | `added_at` | 保留 | 是「首次添加」，不是「本次更新」 |
/// | `updated_at` | 刷新 | 语义就是最近更新时间 |
///
/// `name` 那一行容易写错成「总是覆盖」——上游昵称常常是一串无意义默认值，
/// 覆盖掉用户自己起的名字是纯损失。
///
/// **变体在这里有两处作用，缺一即错**：写进该变体的账号库；uid 与 JWT 都来自该变体
/// 的交换结果。若写错变体，就会产生「账号出现了但凭据对该产品线无效」——
/// 报错指向上游，用户永远查不到原因。
///
/// 返回 `(落盘后的账号记录, 新 JWT)`。
///
/// `device_id` 是**登录时实际使用的那台设备**（OAuth 三方同源的那个 `identity.device_id`），
/// 落库时写进 [`AccountsFile::device_bindings`]（G-b）—— 续期要复用它签名。
/// 传 `None` 时不写（**不动**既有绑定，见 [`bind_device`]）。
pub fn login_with_exchanged_tokens_for(
    variant: TraeVariant,
    exchanged_jwt: String,
    refresh_token: Option<String>,
    display_name: Option<String>,
    device_id: Option<&str>,
) -> Result<(RawAccount, String), String> {
    // uid 以上游签发的 JWT 为准，而不是信任本地传入的任何 ID：
    // 这条路径上本来没有可信的 uid 来源（账号可能还不存在）。
    let uid = jwt::parse(&exchanged_jwt)
        .user_id
        .filter(|uid| !uid.trim().is_empty())
        .ok_or("无法从新 JWT 解析 UserID，已拒绝写库")?;

    let refresh_token = refresh_token
        .map(|token| token.trim().to_string())
        .filter(|token| !token.is_empty());

    let now = store::now_iso();
    let trimmed_name = display_name
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty());

    let record = mutate_accounts_for(variant, |accounts| {
        let record = match accounts
            .accounts
            .iter_mut()
            .find(|account| resolve_user_id(account) == uid)
        {
            Some(existing) => {
                existing.jwt = exchanged_jwt.clone();
                if let Some(token) = refresh_token.clone() {
                    existing.refresh_token = Some(token);
                }
                existing.user_id = Some(uid.clone());
                if let Some(name) = trimmed_name.clone() {
                    existing.name = name;
                }
                existing.updated_at = Some(now.clone());
                existing.clone()
            }
            None => {
                let record = RawAccount {
                    // 上游没给昵称时用 uid 尾 6 位兜底，与 `add_manual` 同一约定，
                    // 保证列表里能区分多个「账号」。
                    name: trimmed_name
                        .clone()
                        .unwrap_or_else(|| format!("账号{}", &uid[uid.len().saturating_sub(6)..])),
                    user_id: Some(uid.clone()),
                    jwt: exchanged_jwt.clone(),
                    refresh_token: refresh_token.clone(),
                    added_at: Some(now.clone()),
                    updated_at: Some(now.clone()),
                    remark: None,
                };
                accounts.accounts.push(record.clone());
                record
            }
        };

        // OAuth 登录是明确建立新会话的路径，允许更新此账号的设备绑定。
        bind_device(accounts, &uid, device_id);
        Ok(record)
    })?;
    Ok((record, exchanged_jwt))
}

/// 刷新后的 uid 一致性校验（纯函数，便于单测）。
///
/// 不一致说明 refresh_token 属于另一个账号 —— 此时**拒绝写回**，
/// 否则会把账号 A 的凭据写进账号 B 的记录里（用户看到的是「刷新成功但账号串了」）。
///
/// 新 JWT 解析不出 uid 时**放行**：上游可能不总是带 `data.id`，
/// 而这里没有更可信的来源；拒绝反而会让正常续期失败。
fn ensure_refreshed_uid_matches(expected: &str, actual: Option<&str>) -> Result<(), String> {
    match actual {
        Some(actual) if actual != expected => Err(format!(
            "刷新后 user_id 不匹配: 期望={expected}, 实际={actual}；已拒绝写回"
        )),
        _ => Ok(()),
    }
}

/// 该账号**是否需要（也允许）自动续期**。
///
/// 两条同时成立才算：
/// 1. **有 `refresh_token`** —— 没有它就没有可换的东西（代理抓取 / 手动粘贴得到的账号
///    只能重新登录），这一条同时回答了「能不能续期」；
/// 2. **JWT 剩余有效期 ≤ [`TRAE_JWT_WARN_HOURS`]，或解析不出 `exp`**。
///
/// ## ★ 窗口必须同时盖住 refresh_token 的**闲置寿命**（issue #270）
///
/// refresh_token 有两条独立时钟：JWT 的 336h 剩余寿命，和上游对**长期未使用**的
/// refresh_token 约 7 天的作废线。判据只跟着前者走，就等于「每轮换一次 JWT 才
/// touch 一次 refresh_token」—— 而轮换节奏（窗口 240h ⇒ 96h 一次）必须**短于**闲置
/// 作废线，否则账号会在两次续期之间自己死掉（2026-12-07 实测 4/7 个账号同时
/// `20101/040012`）。窗口取值与实测依据见 [`TRAE_JWT_WARN_HOURS`] 的注释。
///
/// ## ⚠️ 「解析不出 `exp`」按**需要续期**处理（不是「不用管」）
///
/// 拿不到到期时间**不等于**凭据还有效。按「不用续期」处理，会让这类账号一直躺在
/// 账号库里、直到某次真实调用突然 401 —— 而那一刻用户看到的是「账号又掉线了」，
/// 完全联想不到「它的 JWT 从来没被续过」。
///
/// ## ★ 本函数是「要不要续期」的**唯一判据**
///
/// 两个消费方：账号卡片的 `jwtAutoRefresh` 标记（界面说「可以自动续期」）与
/// 后台续期任务（真的去换）。两处各写一遍判据必然漂移成
/// **「卡片说可以自动续期，后台却一个账号都不动」**——那正是本轮修复的缺陷形态。
pub fn needs_jwt_refresh(account: &RawAccount) -> bool {
    let has_refresh_token = account
        .refresh_token
        .as_ref()
        .map(|token| !token.is_empty())
        .unwrap_or(false);
    has_refresh_token
        && jwt::parse(&account.jwt)
            .exp_hours
            .map(|hours| hours <= crate::modules::trae::TRAE_JWT_WARN_HOURS)
            .unwrap_or(true)
}

/// 从账号槽位快照的 cloudide 信封回写账号库（issue #314）。
///
/// 背景：用户切到账号 A 后在 Trae 客户端里正常使用，客户端会在槽位 A（或活动目录，
/// 切走时由 `backup_to_slot_for` 备份进槽位 A）里把 JWT 换成更新的一代。若账号库仍停在旧代，
/// 下一次自动续期会拿**已被客户端轮换掉的旧 refresh_token** 去 ExchangeToken ⇒ 被上游拒绝，
/// 并落 `RefreshDead` 冷却（之后只能重新登录）。
///
/// 只有同时满足以下条件才写回，否则返回 `Ok(None)`（账号库一字不动）：
/// 1. 槽位存在，且槽位里实际登录的 uid == `user_id`（防脏槽位 / 串号）；
/// 2. 快照 JWT 解析出的 uid == `user_id`；
/// 3. 快照 JWT 的 `exp` **严格晚于**账号库当前 JWT（只升不降）；
/// 4. 账号库中存在该 uid 的记录。
///
/// 只更新 `jwt` / `refresh_token` / `updated_at`，名称、备注、设备绑定等一律保留。
pub fn reconcile_from_snapshot_for(
    variant: TraeVariant,
    user_id: &str,
) -> Result<Option<RawAccount>, String> {
    let user_id = user_id.trim();
    if user_id.is_empty() {
        return Ok(None);
    }
    let Some(slot_dir) = paths::profile_dir_for(variant, user_id).filter(|dir| dir.is_dir()) else {
        return Ok(None);
    };
    if crate::modules::trae::profile::client_login_uid_in(&slot_dir, variant).as_deref()
        != Some(user_id)
    {
        return Ok(None);
    }
    let snapshot = match icube::cloudide_auth_info_from_dir(&slot_dir, variant) {
        Ok(snapshot) => snapshot,
        Err(_) => return Ok(None),
    };
    let snapshot_jwt = jwt::normalize(&snapshot.token).to_string();
    if snapshot_jwt.is_empty() {
        return Ok(None);
    }
    let snapshot_uid = jwt::user_id_of(&snapshot_jwt).or_else(|| snapshot.user_id.clone());
    if snapshot_uid.as_deref() != Some(user_id) {
        return Ok(None);
    }
    let snapshot_exp = snapshot
        .expired_at
        .or_else(|| jwt::parse(&snapshot_jwt).exp_timestamp)
        .unwrap_or(0);
    if snapshot_exp <= 0 {
        return Ok(None);
    }
    let snapshot_refresh = snapshot
        .refresh_token
        .trim()
        .to_string();

    let mut reconciled: Option<RawAccount> = None;
    mutate_accounts_for(variant, |accounts| {
        let Some(account) = accounts
            .accounts
            .iter_mut()
            .find(|account| resolve_user_id(account) == user_id)
        else {
            return Ok(());
        };
        let db_exp = jwt::parse(&account.jwt).exp_timestamp.unwrap_or(0);
        if snapshot_exp <= db_exp {
            return Ok(());
        }
        account.jwt = snapshot_jwt.clone();
        if !snapshot_refresh.is_empty() {
            account.refresh_token = Some(snapshot_refresh.clone());
        }
        account.updated_at = Some(store::now_iso());
        reconciled = Some(account.clone());
        Ok(())
    })?;
    Ok(reconciled)
}

/// 用 `refresh_token` 换新 JWT（ExchangeToken）；默认变体，兼容壳。
pub async fn refresh_jwt(user_id: &str) -> Result<String, String> {
    refresh_jwt_for(TraeVariant::default(), user_id).await
}

/// 用 `refresh_token` 换新 JWT（ExchangeToken；按变体分家）。
///
/// **只对 OAuth 登录的账号可用**：代理/浏览器抓取得到的 JWT 没有 refresh_token，
/// 报错文案直接指向补救动作（重新抓取），而不是让用户对着「刷新失败」猜。
///
/// 刷新后校验 uid 一致：不一致说明 refresh_token 属于另一个账号，
/// 此时**拒绝写回**，否则会把账号 A 的凭据写进账号 B 的记录里。
///
/// **设备身份取自账号绑定**（[`AccountsFile::device_bindings`]，G-b）：
/// 续期必须用「这个账号当初登录 / 导入时那台设备」的私钥签名。旧账号没有绑定 ⇒
/// 透传 `None`，由 [`exchange_token_for`] 回落当前目录并**留痕**。
pub async fn refresh_jwt_for(variant: TraeVariant, user_id: &str) -> Result<String, String> {
    // ★ issue #314：刷新前先看账号槽位快照是否已由客户端轮换出更新代次。
    //   有就直接回写账号库并返回这份最新 JWT，不再拿账号库里已被轮换掉的旧
    //   refresh_token 去 ExchangeToken（那会被上游拒绝并落 RefreshDead 冷却）。
    if let Some(reconciled) = reconcile_from_snapshot_for(variant, user_id)? {
        crate::modules::runtime_log::info(
            "trae-refresh",
            format!("账号 {user_id} 已从本地快照回捕更新代次的 JWT，跳过本次 ExchangeToken"),
        );
        return Ok(reconciled.jwt);
    }
    let region_key = variant.region().as_str();
    let _risk_permit =
        crate::modules::risk_control::admit_platform_request("trae", region_key, user_id)
            .await
            .map_err(|error| format!("风控准入拦截：{error}"))?;
    // 凭据与设备绑定必须来自同一份锁内快照，避免 OAuth 重新授权恰好插在两次读取之间。
    let snapshot = load_accounts_checked_for(variant)?;
    let account = snapshot
        .accounts
        .into_iter()
        .find(|account| resolve_user_id(account) == user_id)
        .ok_or("账号不存在")?;
    let refresh_token = account
        .refresh_token
        .as_ref()
        .filter(|token| !token.is_empty())
        .ok_or("该账号无 refresh_token（抓取得到的账号不支持自动刷新），请重新获取 JWT")?
        .clone();
    // 绑定可能不存在（旧账号 / 刚换过 uid）—— 那正是回落分支存在的意义，不是错误。
    let device_binding = snapshot.device_bindings.get(user_id).cloned();

    let exchanged =
        match exchange_token_for(variant, &refresh_token, device_binding.as_deref()).await {
            Ok(value) => value,
            Err(error) => {
                let lower = error.message.to_ascii_lowercase();
                let code = if lower.contains("401") {
                    401
                } else if lower.contains("403") {
                    403
                } else if lower.contains("429") {
                    429
                } else {
                    0
                };
                let _ = crate::modules::risk_control::record_platform_response(
                    "trae",
                    region_key,
                    user_id,
                    code,
                    error.message.clone(),
                );
                // ★ refresh_token 已彻底失效 ⇒ 落一条**终态**冷却记录。
                //
                // 这一步是「失败要可见」的落点：`account_view` 读冷却表决定卡片是否
                // 显示「需重新登录」，而 `run_jwt_refresh_cycle` 读同一张表决定
                // 「这一轮还要不要试」。
                //
                // ## 为什么是 `RefreshDead` 而不是 `SessionDead`（issue #270 附记）
                //
                // 这里原来复用 `SessionDead`，理由是「`until = -1` 的语义一样，新造类型
                // 要三处各加分支」。但两者证明的东西不同：
                //
                // - `SessionDead` = **会话**被上游作废（12153）—— 现在这份 JWT 也废了；
                // - `RefreshDead` = **续期凭据**被作废（20101/040012）—— 这份 JWT 在
                //   `exp` 之前照常可用，签到、走网关都还能用几天。
                //
                // 复用造成的后果（现场证据见 issue #270）：积分探测成功 → `should_thaw`
                // 把这条终态记录**当证据清掉** → 卡片上「需重新登录」消失，可实际上
                // refresh_token 已经死了、到期后必然掉线。用户看到的是绿的，直到某天
                // 突然不可用 —— 比一直红着坏得多。
                //
                // 拆开之后：`should_thaw` 明确不认 `RefreshDead`（JWT 能用 ≠ 能续期），
                // 而可用性语义（不禁用路由、照常签到）由各消费点按类型放行。
                if error.terminal {
                    let credential_exp = jwt::parse(&account.jwt).exp_timestamp;
                    crate::modules::trae::credits::save_cooldown_with_credential_for(
                        variant,
                        user_id,
                        crate::modules::trae::credits::REFRESH_DEAD,
                        -1,
                        &refresh_error_message(&error),
                        credential_exp,
                    );
                }
                return Err(refresh_error_message(&error));
            }
        };
    let new_jwt = exchanged.jwt;
    let info = jwt::parse(&new_jwt);
    ensure_refreshed_uid_matches(user_id, info.user_id.as_deref())?;

    apply_refreshed_tokens_for(
        variant,
        user_id,
        &account.jwt,
        &refresh_token,
        device_binding.as_deref(),
        &new_jwt,
        exchanged.refresh_token,
    )?;

    store::append_log(
        &paths::checkin_log_file_for(variant),
        &format!(
            "JWT 自动刷新成功: user={user_id} 新到期={}",
            info.exp_hours
                .map(|hours| format!("{hours:.1}h"))
                .unwrap_or_else(|| "?".into())
        ),
    );

    Ok(new_jwt)
}

/// 把一次刷新的结果写回账号库（**纯落盘，不发网络**，故可直接单测）。
///
/// ## 三条语义各自都容易写错，且错了都不会编译报错
///
/// 1. `jwt` **必须覆盖**——本次刷新的唯一产物，不覆盖等于没刷新；
/// 2. `Result.RefreshToken` 存在时**必须覆盖**——上游可能轮换 refresh token，
///    丢弃轮换值 ⇒ 下次刷新拿旧 token 必然失败。**这是「账号过一阵子掉线」的
///    另一半根因**（另一半是 refresh 走的协议已过时，见 [`exchange_token_for`]）；
///    `None` 时**保留旧值**（上游可能不轮换，清空会让账号立刻失去自动续期）；
/// 3. 必须写回**该变体**的账号库——改造前这里调的是无参 `save_accounts`，
///    会把 Trae CN 的续期结果写进 Trae Work 的库（静默串号）。
///
/// 重新读文件而不是复用调用方的快照：刷新期间用户可能在前端改过这个账号。
fn apply_refreshed_tokens_for(
    variant: TraeVariant,
    user_id: &str,
    expected_jwt: &str,
    expected_refresh_token: &str,
    expected_device_binding: Option<&str>,
    new_jwt: &str,
    rotated_refresh_token: Option<String>,
) -> Result<(), String> {
    let refresh_token = mutate_accounts_for(variant, |accounts| {
        let target = accounts
            .accounts
            .iter_mut()
            .find(|account| resolve_user_id(account) == user_id)
            .ok_or("账号不存在")?;
        if target.jwt != expected_jwt
            || target.refresh_token.as_deref() != Some(expected_refresh_token)
            || accounts.device_bindings.get(user_id).map(String::as_str) != expected_device_binding
        {
            return Err(
                "账号凭据或设备绑定在刷新期间已更新，已拒绝写回旧会话的刷新结果；请重新尝试刷新。"
                    .into(),
            );
        }
        target.jwt = new_jwt.to_string();
        if let Some(refresh_token) = rotated_refresh_token {
            target.refresh_token = Some(refresh_token);
        }
        target.updated_at = Some(store::now_iso());
        Ok(target.refresh_token.clone())
    })?;

    // 账号库刷新成功后，同步快照内同一 uid 的凭据副本，避免下次切换恢复旧 refresh token。
    // 不写正在运行的客户端目录：其 refresh token 由客户端自身持有并轮换。
    if let (Some(refresh_token), Some(snapshot)) = (
        refresh_token,
        paths::profile_dir_for(variant, user_id).filter(|path| path.is_dir()),
    ) {
        let sync_result =
            crate::modules::trae::profile::backup_storage_before_write(&snapshot, variant)
                .and_then(|_| {
                    crate::modules::trae::icube::patch_cloudide_credentials_in_dir(
                        &snapshot,
                        variant,
                        new_jwt,
                        Some(&refresh_token),
                    )
                });
        if let Err(error) = sync_result {
            store::append_log(
                &paths::checkin_log_file_for(variant),
                &format!(
                    "JWT 已刷新，但账号快照凭据同步失败: user={user_id} 原因={}",
                    error.chars().take(300).collect::<String>()
                ),
            );
        }
    }
    Ok(())
}

/// 上游签到/积分接口的完整 URL 构造（集中一处，便于测试与替换上游）。
///
/// 端点按**变体**查表派生（见 [`crate::modules::trae::variant`]）。
/// 实测两条 CN 产品线的取值逐字相同，故本函数的输出与改造前一致。
pub fn checkin_url() -> String {
    checkin_url_for(TraeVariant::default())
}

/// 按变体派生的 [`checkin_url`]。
pub fn checkin_url_for(variant: TraeVariant) -> String {
    let base = crate::modules::trae::endpoints_for(variant).account_base;
    format!("{base}{}", crate::modules::trae::TRAE_CHECKIN_PATH)
}

#[cfg(test)]
// 同 `profile.rs`：本模块的 fixture 辅助只被 `#[cfg(windows)]` 用例消费，
// Linux / macOS 上必然「未使用」，而 CI 的 `cargo test` 带 `-D warnings`。
#[cfg_attr(not(windows), allow(dead_code))]
mod tests {
    use super::*;
    // 只在测试里用（造「当前池 / 历史池」两份快照），放模块顶层会变成非测试构建的
    // unused import —— 本仓要求零警告，故就近引入。
    use crate::modules::trae::region::TraeProgram;
    use std::sync::{Arc, Mutex};

    #[test]
    fn scope_parse_accepts_all_group_selected() {
        assert_eq!(Scope::parse("all").unwrap(), Scope::All);
        assert_eq!(Scope::parse("").unwrap(), Scope::All);
        assert_eq!(
            Scope::parse("group:g_1").unwrap(),
            Scope::Group("g_1".into())
        );
        assert_eq!(Scope::parse(" selected ").unwrap(), Scope::Selected(vec![]));
    }

    #[test]
    fn scope_parse_rejects_unknown_instead_of_defaulting_to_all() {
        // 关键护栏：未知范围不能被当成 All，否则「只签一组」会静默变成「全签」。
        assert!(Scope::parse("grup:g_1").is_err());
        assert!(Scope::parse("group:").is_err());
        assert!(Scope::parse("whatever").is_err());
    }

    #[test]
    fn resolve_user_id_prefers_stored_then_jwt() {
        let stored = RawAccount {
            name: "n".into(),
            user_id: Some("stored-uid".into()),
            jwt: String::new(),
            refresh_token: None,
            added_at: None,
            updated_at: None,
            remark: None,
        };
        assert_eq!(resolve_user_id(&stored), "stored-uid");

        // 记录里没有 uid 时从 JWT 现算
        let jwt_value = crate::modules::trae::jwt::authorization_header("x");
        let _ = jwt_value;
        let mut fallback = stored.clone();
        fallback.user_id = None;
        assert_eq!(resolve_user_id(&fallback), "");

        // 空白 UserID 视为缺失，不能产出 "  " 这种 uid
        let mut blank = stored.clone();
        blank.user_id = Some("   ".into());
        assert_eq!(resolve_user_id(&blank), "");
    }

    /// 展示名取自账号库的 `name`，且**绝不**把 uid 当展示名返回。
    ///
    /// 反例（改坏会红）：
    /// - 名字空白时返回 `Some("")` → 状态条渲染成「已登录: 」；
    /// - 查不到时回落 `user_id` → 界面又变回那串 16 位数字，正是本次要修的；
    /// - 查找横跨变体 → 国际版会读到国内库的名字。
    #[test]
    fn display_name_reads_the_library_and_refuses_blanks() {
        let _env = crate::modules::trae::test_support::TempEnv::with_device_fixture();

        let mut file = AccountsFile::default();
        file.accounts.push(RawAccount {
            name: "JackDev".into(),
            user_id: Some("u-cn".into()),
            jwt: String::new(),
            refresh_token: None,
            added_at: None,
            updated_at: None,
            remark: None,
        });
        file.accounts.push(RawAccount {
            name: "   ".into(),
            user_id: Some("u-blank".into()),
            jwt: String::new(),
            refresh_token: None,
            added_at: None,
            updated_at: None,
            remark: None,
        });
        save_accounts_for(TraeVariant::Trae, &file).unwrap();

        assert_eq!(
            display_name_for(TraeVariant::Trae, "u-cn").as_deref(),
            Some("JackDev")
        );
        // 空白名 = 无名（不是 `Some("")`）。
        assert_eq!(display_name_for(TraeVariant::Trae, "u-blank"), None);
        // 库里没有这个 uid ⇒ 无名，回落与否交给调用方。
        assert_eq!(display_name_for(TraeVariant::Trae, "u-absent"), None);
        // 国内两条产品线**共用一本库** ⇒ 换程序位也读得到。
        assert_eq!(
            display_name_for(TraeVariant::TraeWork, "u-cn").as_deref(),
            Some("JackDev")
        );
        // 国际版是另一本库 ⇒ 读不到（跨区域冒充会在这里红）。
        assert_eq!(display_name_for(TraeVariant::Global, "u-cn"), None);
    }

    /// 参考实现格式的 `checkin_accounts.json` 必须能被直接读入（跨工具共享契约）。
    ///
    /// 这是「与既有 Trae 账号数据兼容」的核心断言：用户从参考工具迁移过来时，
    /// 磁盘上已有的账号库不能因为字段命名差异而读空。
    /// 反例（会让本测试失败的真实回归）：
    /// - 把 `UserID` 改成 `user_id` 且不加 alias → `user_id` 解析为 None，uid 落空；
    /// - 给任一字段去掉 `#[serde(default)]` → 旧文件缺该键时整个文件解析失败、回落空列表。
    #[test]
    fn reference_format_accounts_file_deserializes() {
        // 逐字取自参考实现 `device_proxy.py` 写出的形状（含非常规大写 UserID）。
        let raw = r#"{
          "accounts": [
            {
              "name": "主账号",
              "UserID": "7512345678901234567",
              "jwt": "Cloud-IDE-JWT eyJhbGciOiJIUzI1NiJ9.eyJ1c2VyX2lkIjoiNzUxMjM0NTY3ODkwMTIzNDU2NyJ9.x",
              "refresh_token": "rt-abc",
              "added_at": "2026-01-01T10:00:00",
              "updated_at": "2026-02-01T10:00:00"
            },
            {
              "name": "仅抓取的账号",
              "UserID": "7512345678901234568",
              "jwt": "Cloud-IDE-JWT eyJhbGciOiJIUzI1NiJ9.eyJ1c2VyX2lkIjoiNzUxMjM0NTY3ODkwMTIzNDU2OCJ9.y"
            }
          ]
        }"#;

        let file: AccountsFile =
            serde_json::from_str(raw).expect("参考实现格式必须可解析，否则既有账号库会读空");
        assert_eq!(file.accounts.len(), 2);

        // 大写 UserID 落到 user_id 字段
        assert_eq!(
            file.accounts[0].user_id.as_deref(),
            Some("7512345678901234567")
        );
        assert_eq!(file.accounts[0].name, "主账号");
        assert_eq!(file.accounts[0].refresh_token.as_deref(), Some("rt-abc"));
        // 缺失的可选字段（第二条没有 refresh_token / added_at / updated_at）必须容忍
        assert!(file.accounts[1].refresh_token.is_none());
        assert!(file.accounts[1].added_at.is_none());
        assert!(file.accounts[1].updated_at.is_none());

        // 解析出的 uid 必须与参考实现一致（以记录里的 UserID 为准）
        for account in &file.accounts {
            assert!(
                !resolve_user_id(account).is_empty(),
                "参考格式账号必须能解析出 uid"
            );
        }
    }

    /// 带未知字段的账号库必须可解析（前向兼容）。
    ///
    /// 参考工具后续版本可能加入新字段；本仓库不能用 `deny_unknown_fields`
    /// 让整个账号库解析失败——那是升级时的静默数据丢失。
    #[test]
    fn accounts_file_tolerates_unknown_fields() {
        let raw = r#"{
          "accounts": [
            {"name": "a", "UserID": "u1", "jwt": "j", "future_field": {"nested": 1}},
            {"name": "b", "UserID": "u2", "jwt": "j", "some_new_flag": true}
          ],
          "schema_version": 99
        }"#;
        let file: AccountsFile = serde_json::from_str(raw).expect("未知字段不得导致解析失败");
        assert_eq!(file.accounts.len(), 2);
        assert_eq!(file.accounts[1].user_id.as_deref(), Some("u2"));
    }

    /// 账号库序列化回磁盘后必须保留大写 `UserID`。
    ///
    /// 若写回时变成 `user_id`，参考实现的 `device_proxy.py` 就读不到了——
    /// 反向兼容同样必须成立（本工具不只是消费者，也是生产者）。
    #[test]
    fn accounts_file_roundtrip_keeps_reference_keys() {
        let account = RawAccount {
            name: "往返".into(),
            user_id: Some("7512345678901234567".into()),
            jwt: "j".into(),
            refresh_token: Some("rt".into()),
            added_at: Some("2026-01-01T00:00:00".into()),
            updated_at: None,
            remark: None,
        };
        let file = AccountsFile {
            accounts: vec![account],
            // 无绑定：本用例还要证明「空表不落盘」—— 序列化结果与改造前**逐字一致**。
            device_bindings: HashMap::new(),
        };
        let text = serde_json::to_string(&file).expect("序列化");
        // 关键：键名必须是参考实现的大写 UserID，而不是 user_id
        assert!(
            text.contains("\"UserID\""),
            "写回必须保留大写 UserID 键，实际: {text}"
        );
        assert!(
            !text.contains("\"user_id\""),
            "不得写回 snake_case 键，实际: {text}"
        );
        // 新增的容器键在**空表时不得出现**：否则既有备份 / 参考实现的 `device_proxy.py`
        // 读到的形状就变了（N-8：只新增一个可选键，不动既有键，也不无端多一个空键）。
        assert!(
            !text.contains("device_bindings"),
            "无绑定时不得写出 device_bindings 键，实际: {text}"
        );
        // 备注同理：没写过备注的账号不该多出一个 `remark: null`。
        assert!(
            !text.contains("remark"),
            "无备注时不得写出 remark 键，实际: {text}"
        );
        // 且能再次读回
        let back: AccountsFile = serde_json::from_str(&text).expect("回读");
        assert_eq!(back.accounts[0].user_id, file.accounts[0].user_id);
        assert!(back.device_bindings.is_empty());
        assert!(back.accounts[0].remark.is_none());
    }

    /// 空账号库与缺 `accounts` 键的账号库都必须解析成功并给出空列表。
    #[test]
    fn accounts_file_handles_empty_and_missing_array() {
        assert!(serde_json::from_str::<AccountsFile>("{}")
            .expect("缺 accounts 键应回落空列表")
            .accounts
            .is_empty());
        assert!(serde_json::from_str::<AccountsFile>(r#"{"accounts": []}"#)
            .expect("空数组")
            .accounts
            .is_empty());
    }

    /// ★ issue #181：`jwtExpTimestamp` 必须是**毫秒**（前端所有时间字段的契约）。
    ///
    /// 反例（改坏会红）：原样发出 JWT 的秒级 `exp` ⇒ 卡片按毫秒格式化显示
    /// 「1970-01-22 02:21 并即将过期」，而 `jwtStatus` 明明是 `ok`。
    #[test]
    fn jwt_exp_timestamp_is_exposed_in_milliseconds() {
        use base64::Engine;
        let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let jwt = format!(
            "{}.{}.sig",
            engine.encode(br#"{"alg":"none"}"#),
            // exp = 1_800_000_000 秒（2027-01-15 附近），10 位 = 秒级特征。
            engine.encode(br#"{"exp":1800000000,"data":{"id":"42"}}"#),
        );
        let account = RawAccount {
            name: "毫秒断言".into(),
            user_id: Some("42".into()),
            jwt,
            refresh_token: None,
            added_at: None,
            updated_at: None,
            remark: None,
        };
        let view = account_view(
            &account, "42", None, None, None, None, None, false, None, true,
        );
        assert_eq!(
            view["jwtExpTimestamp"].as_i64(),
            Some(1_800_000_000_000),
            "秒必须换成毫秒再出门（否则前端按毫秒格式化会得到 1970）"
        );
    }

    #[test]
    fn account_view_exposes_camel_case_wire_fields() {
        let account = RawAccount {
            name: "测试账号".into(),
            user_id: Some("1234567890123456".into()),
            jwt: "not-a-jwt".into(),
            refresh_token: Some("rt".into()),
            added_at: Some("2026-01-01T00:00:00".into()),
            updated_at: None,
            remark: Some("DS4.1 · 10/03 解禁".into()),
        };
        let view = account_view(
            &account,
            "1234567890123456",
            Some("g_1".into()),
            Some("123456789012345"),
            Some(12.5),
            Some(1_800_000_000),
            None,
            true,
            Some(30),
            true,
        );
        // 线上形态必须是 camelCase —— 前端 TS 类型按此定义。
        for key in [
            "userId",
            "groupId",
            "jwtExpHours",
            "jwtExpTimestamp",
            "jwtStatus",
            "checkedToday",
            "remainingCredits",
            "creditsExpireAt",
            "deviceIdMasked",
            "hasRefreshToken",
            "jwtAutoRefresh",
            "addedAt",
            "updatedAt",
            "remark",
        ] {
            assert!(view.get(key).is_some(), "缺少线上字段 {key}");
        }
        // 持久化键名（大写 UserID）绝不能泄漏到线上形态
        assert!(view.get("UserID").is_none());
        assert!(view.get("user_id").is_none());
        assert_eq!(view.get("checkedToday").unwrap().as_bool(), Some(true));
        assert_eq!(view.get("remainingCredits").unwrap().as_f64(), Some(12.5));
        assert_eq!(
            view.get("deviceIdMasked").unwrap().as_str(),
            Some("1234…2345")
        );
        // 备注按原样透出（前端 `TraeAccount.remark` 直接渲染它）。
        assert_eq!(
            view.get("remark").unwrap().as_str(),
            Some("DS4.1 · 10/03 解禁")
        );
        // 无 JWT 时必须给出 unknown 而不是崩溃
        assert_eq!(view.get("jwtStatus").unwrap().as_str(), Some("unknown"));
    }

    /// 备注必须**可写、可清、可留白**，且不许碰到凭据与设备绑定。
    ///
    /// 三条断言各自对应一种会真实出错的实现：
    /// 1. 「清空」被当成「不动」⇒ 用户删了备注、界面收起，重进还在；
    /// 2. 首尾空白没去掉 ⇒ 卡片上出现一条看不见的备注，`remark ? …` 判定恒真；
    /// 3. 用脱敏 meta 读改写 ⇒ JWT / refresh token 被抹掉，账号当场失效**且不报错**
    ///    （WorkBuddy 侧同款实现踩过，见 `modules::account::set_remark_in_path` 的说明）。
    #[test]
    fn set_remark_writes_trims_and_clears_without_touching_credentials() {
        with_temp_home(|| {
            let variant = TraeVariant::TraeWork;
            let mut file = load_accounts_for(variant);
            file.accounts.push(RawAccount {
                name: "n".into(),
                user_id: Some("u-1".into()),
                jwt: "Cloud-IDE-JWT jwt-value".into(),
                refresh_token: Some("rt-value".into()),
                added_at: None,
                updated_at: None,
                remark: None,
            });
            file.device_bindings.insert("u-1".into(), "dev-1".into());
            save_accounts_for(variant, &file).expect("写账号库");

            // ① 写入：首尾空白必须去掉。
            set_remark_for(variant, "u-1", Some("  DS4.1 · 10/03 解禁  ")).expect("写备注");
            let stored = find_for(variant, "u-1").expect("账号还在");
            assert_eq!(stored.remark.as_deref(), Some("DS4.1 · 10/03 解禁"));
            assert_eq!(stored.jwt, "Cloud-IDE-JWT jwt-value", "备注不得碰到 JWT");
            assert_eq!(
                stored.refresh_token.as_deref(),
                Some("rt-value"),
                "备注不得碰到 refresh token"
            );
            assert_eq!(
                load_accounts_for(variant)
                    .device_bindings
                    .get("u-1")
                    .map(String::as_str),
                Some("dev-1"),
                "备注不得碰到设备绑定"
            );
            // 视图是唯一转换点：它不带出去，界面就永远拿不到。
            assert_eq!(
                list_account_views_for(variant)[0]
                    .get("remark")
                    .and_then(Value::as_str),
                Some("DS4.1 · 10/03 解禁")
            );

            // ② 清空：空串与全空白都必须**删键**，而不是写一个空串。
            set_remark_for(variant, "u-1", Some("   ")).expect("清空备注");
            assert!(find_for(variant, "u-1").expect("账号还在").remark.is_none());
            // ⚠️ 必须连引号一起匹配：uid 里出现 `remark` 子串（例如 "u-remark"）时，
            // 只匹配裸词会让这条断言**恒真、永不报警**。
            let raw =
                std::fs::read_to_string(paths::accounts_file_for(variant)).expect("读回账号库");
            assert!(
                !raw.contains("\"remark\""),
                "清空后账号库不该再有 remark 键: {raw}"
            );

            // ③ 账号不存在要报错，而不是静默成功。
            assert!(set_remark_for(variant, "nope", Some("x")).is_err());
        });
    }

    /// ★ 回归：`checkedToday` 必须取自**当日台账**，不能取自「最近一次签到摘要」。
    ///
    /// 现场（2026-09-21 用户报障「多账号签到只有一个显示成功」）：
    /// Jackey 15:03:57 claim 成功（`credits_history` 里确有 delta=150），
    /// 紧接着 15:04:36 那一轮只处理了 JackDev（摘要被整体覆盖成只含 JackDev），
    /// 旧实现按 `name` 匹配摘要 ⇒ Jackey 的徽章翻回「未签到」，
    /// 且下一轮 `skip_checked_in` 会把已经签过的账号再探一遍。
    #[test]
    fn checked_today_comes_from_the_ledger_not_the_last_run_summary() {
        let _env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::default();
        let jack_dev = "3604620555324748";
        let jackey = "1189017012674171";

        let mut file = load_accounts_for(variant);
        file.accounts.push(raw(jack_dev, "JackDev"));
        file.accounts.push(raw(jackey, "Jackey"));
        save_accounts_for(variant, &file).expect("造账号库");

        // 今天两个账号都签过 ⇒ 台账两条（跨运行累积）。
        crate::modules::trae::credits::mark_checked_in_for(variant, jack_dev).unwrap();
        crate::modules::trae::credits::mark_checked_in_for(variant, jackey).unwrap();
        // 而「最近一次摘要」只含最后一轮处理过的 JackDev —— 旧实现唯一的数据源。
        crate::modules::trae::credits::save_summary_for(
            variant,
            &crate::modules::trae::credits::CheckinSummary {
                time: Some(store::now_iso()),
                results: vec![json!({
                    "name": "JackDev",
                    "userId": jack_dev,
                    "ok": true,
                    "action": "skip_already",
                })],
                already: 1,
                ..Default::default()
            },
        )
        .expect("造摘要");

        let views = list_account_views_for(variant);
        let checked = |uid: &str| {
            views
                .iter()
                .find(|view| view.get("userId").and_then(Value::as_str) == Some(uid))
                .and_then(|view| view.get("checkedToday").and_then(Value::as_bool))
                .unwrap_or(false)
        };
        assert!(checked(jack_dev), "JackDev 在台账里 ⇒ 已签到");
        assert!(
            checked(jackey),
            "Jackey 今天已 claim 成功（摘要里没有它，但台账里有）⇒ 必须仍是已签到"
        );
    }

    /// 台账按 `userId` 记 ⇒ **同名**账号不会互相冒充（旧实现按 `name` 匹配摘要）。
    #[test]
    fn checked_today_is_keyed_by_user_id_not_display_name() {
        let _env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::default();
        let checked_uid = "1111111111111111";
        let unchecked_uid = "2222222222222222";

        let mut file = load_accounts_for(variant);
        file.accounts.push(raw(checked_uid, "同名"));
        file.accounts.push(raw(unchecked_uid, "同名"));
        save_accounts_for(variant, &file).expect("造账号库");

        crate::modules::trae::credits::mark_checked_in_for(variant, checked_uid).unwrap();

        let views = list_account_views_for(variant);
        let checked = |uid: &str| {
            views
                .iter()
                .find(|view| view.get("userId").and_then(Value::as_str) == Some(uid))
                .and_then(|view| view.get("checkedToday").and_then(Value::as_bool))
                .unwrap_or(false)
        };
        assert!(checked(checked_uid), "签过的那个必须已签到");
        assert!(!checked(unchecked_uid), "同名的另一个不得被冒充成已签到");
    }

    #[test]
    fn account_view_hides_expired_cooldown() {
        let account = RawAccount {
            name: "n".into(),
            user_id: Some("u".into()),
            jwt: "x".into(),
            refresh_token: None,
            added_at: None,
            updated_at: None,
            remark: None,
        };
        let expired = crate::modules::trae::credits::CooldownEntry {
            error_type: "Server".into(),
            until: chrono::Local::now().timestamp() - 10,
            reason: "旧错误".into(),
            error_count: 1,
            credential_exp: None,
            judged_at: None,
        };
        let view = account_view(
            &account,
            "u",
            None,
            None,
            None,
            None,
            Some(&expired),
            false,
            None,
            true,
        );
        // 已过期的冷却不能继续显示为「冷却中」，否则 UI 会永久禁用账号操作。
        assert!(view.get("cooldownType").unwrap().is_null());
        assert!(view.get("cooldownUntil").unwrap().is_null());

        let active = crate::modules::trae::credits::CooldownEntry {
            error_type: "SessionDead".into(),
            until: 9_999_999_999,
            reason: String::new(),
            error_count: 0,
            credential_exp: None,
            judged_at: None,
        };
        let view = account_view(
            &account,
            "u",
            None,
            None,
            None,
            None,
            Some(&active),
            false,
            None,
            true,
        );
        assert_eq!(
            view.get("cooldownType").unwrap().as_str(),
            Some("SessionDead")
        );
        // 原因为空时不下发空串，前端用 null 判定「无原因」
        assert!(view.get("cooldownReason").unwrap().is_null());
    }

    /// 构造一个真实形态的 JWT（只用于本地解析 `exp`，签名段是假的）。
    fn jwt_with_exp(uid: &str, exp: i64) -> String {
        use base64::Engine as _;
        let payload = serde_json::json!({ "data": { "id": uid }, "exp": exp });
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(payload.to_string());
        format!("header.{encoded}.sig")
    }

    /// ★★ issue #108 §P0-A：**凭据换新后，「需重新登录」必须自己消失**。
    ///
    /// 报障现场：卡片红色徽标「需重新登录」+ 一行 11 小时前的 401 原文，而同一张卡片上
    /// JWT 剩余 336 小时、积分也刷得出来。原因就是这条判定没有「失效路径」——
    /// 重新登录只写账号库，冷却表一个字不动。
    ///
    /// 现在判据是「判定时的 `exp`」与「当前 `exp`」是否一致。三条断言必须同批：
    /// ① `exp` 变了 ⇒ 失效；② `exp` 未变 ⇒ 仍生效（否则保活刷新会洗白禁用）；
    /// ③ 旧数据无指纹 ⇒ 保守照旧生效（不误放行）。
    #[test]
    fn session_dead_cooldown_self_heals_after_credential_change() {
        let old_exp = 1_700_000_000_i64;
        let new_exp = 1_800_000_000_i64;
        let account = RawAccount {
            name: "n".into(),
            user_id: Some("u".into()),
            jwt: jwt_with_exp("u", new_exp),
            refresh_token: None,
            added_at: None,
            updated_at: None,
            remark: None,
        };
        let dead = crate::modules::trae::credits::CooldownEntry {
            error_type: "SessionDead".into(),
            until: 9_999_999_999,
            reason: "账号「A」上游失败（HTTP 401）".into(),
            error_count: 0,
            credential_exp: Some(old_exp),
            judged_at: None,
        };

        // ① 凭据已换新（exp 不同）⇒ 旧判定必须失效。
        let view = account_view(
            &account,
            "u",
            None,
            None,
            None,
            None,
            Some(&dead),
            false,
            None,
            true,
        );
        assert!(
            view.get("cooldownType").unwrap().is_null(),
            "凭据换新后不得再显示 SessionDead（否则重登永远修不好）"
        );
        assert!(view.get("cooldownReason").unwrap().is_null());

        // ② 反向对照：`exp` 未变（只换了 access token 原文）⇒ 判定继续生效。
        let same = crate::modules::trae::credits::CooldownEntry {
            credential_exp: Some(new_exp),
            ..dead.clone()
        };
        let view = account_view(
            &account,
            "u",
            None,
            None,
            None,
            None,
            Some(&same),
            false,
            None,
            true,
        );
        assert_eq!(
            view.get("cooldownType").unwrap().as_str(),
            Some("SessionDead"),
            "保活刷新不得洗白永久禁用（三振机制依赖这条）"
        );

        // ③ 旧数据（无指纹）⇒ 照旧生效，保守方向不误放行。
        let legacy = crate::modules::trae::credits::CooldownEntry {
            credential_exp: None,
            ..dead.clone()
        };
        let view = account_view(
            &account,
            "u",
            None,
            None,
            None,
            None,
            Some(&legacy),
            false,
            None,
            true,
        );
        assert_eq!(
            view.get("cooldownType").unwrap().as_str(),
            Some("SessionDead")
        );
    }

    #[test]
    fn account_view_auto_refresh_flag_requires_refresh_token() {
        let mut account = RawAccount {
            name: "n".into(),
            user_id: Some("u".into()),
            jwt: "x".into(),
            refresh_token: None,
            added_at: None,
            updated_at: None,
            remark: None,
        };
        // 没有 refresh_token：即便 JWT 无法解析也不该提示「可自动刷新」
        let view = account_view(
            &account, "u", None, None, None, None, None, false, None, true,
        );
        assert_eq!(view.get("hasRefreshToken").unwrap().as_bool(), Some(false));
        assert_eq!(view.get("jwtAutoRefresh").unwrap().as_bool(), Some(false));

        account.refresh_token = Some("rt".into());
        let view = account_view(
            &account, "u", None, None, None, None, None, false, None, true,
        );
        assert_eq!(view.get("hasRefreshToken").unwrap().as_bool(), Some(true));
        assert_eq!(view.get("jwtAutoRefresh").unwrap().as_bool(), Some(true));
    }

    /// 造一个 `hours` 小时后到期的 Trae JWT（`needs_jwt_refresh` 的窗口探针）。
    fn jwt_expiring_in_hours(uid: &str, hours: i64) -> String {
        use base64::Engine as _;
        let payload = serde_json::json!({
            "data": { "id": uid },
            "exp": chrono::Utc::now().timestamp() + hours * 3600,
        });
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&payload).unwrap());
        format!("Cloud-IDE-JWT header.{encoded}.signature")
    }

    fn account_with(jwt_value: &str, refresh_token: Option<&str>) -> RawAccount {
        RawAccount {
            name: "n".into(),
            user_id: Some("u".into()),
            jwt: jwt_value.into(),
            refresh_token: refresh_token.map(str::to_string),
            added_at: None,
            updated_at: None,
            remark: None,
        }
    }

    /// ★ 续期判据：**窗口内 + 有 refresh_token** 才算「需要续期」，且它与卡片标记同源。
    ///
    /// 可证伪性（逐条都有对应的错法）：
    /// - 把 `<=` 写成 `<` 或拿掉窗口判断 ⇒ 窗口边界两条里必有一条红；
    /// - 漏掉 `has_refresh_token` ⇒ 「无 refresh_token」那条红（会去换一个换不了的东西）；
    /// - 把「解析不出 exp」当**不需要**续期（`.unwrap_or(false)`）⇒ 最后一条红
    ///   （凭据会在没人管的情况下过期）；
    /// - 卡片标记与判据**各写一份**（本仓库最常见的漂移）⇒ 第二条循环断言红。
    #[test]
    fn needs_jwt_refresh_is_the_single_predicate_for_window_and_token() {
        let cases: [(RawAccount, bool, &str); 8] = [
            (
                account_with(&jwt_expiring_in_hours("u", 1), Some("rt")),
                true,
                "1h 内到期",
            ),
            (
                account_with(&jwt_expiring_in_hours("u", 23), Some("rt")),
                true,
                "23h（窗口内）",
            ),
            (
                account_with(&jwt_expiring_in_hours("u", 113), Some("rt")),
                true,
                "113h（仍早于 Trae 客户端约 112h 的本地刷新红线）",
            ),
            (
                account_with(&jwt_expiring_in_hours("u", 167), Some("rt")),
                true,
                "167h（窗口内）",
            ),
            (
                account_with(&jwt_expiring_in_hours("u", 239), Some("rt")),
                true,
                "239h（240h 窗口内 ⇒ 距上次轮换约 97h）",
            ),
            (
                // ★ 边界另一侧：241h 在 240h 窗口外，不白打上游。
                account_with(&jwt_expiring_in_hours("u", 241), Some("rt")),
                false,
                "241h（窗口外，不白打上游）",
            ),
            (
                account_with(&jwt_expiring_in_hours("u", 1), None),
                false,
                "没有 refresh_token（换不了，只能重新登录）",
            ),
            (
                account_with("x", Some("rt")),
                true,
                "解析不出 exp（不能当成还有效）",
            ),
        ];

        for (account, expected, why) in &cases {
            assert_eq!(
                needs_jwt_refresh(account),
                *expected,
                "needs_jwt_refresh 判错: {why}"
            );
            // ★ 卡片标记必须与判据**同源**：界面说「可以自动续期」的账号，
            // 正是后台真的会去换的那一批。
            let view = account_view(
                account, "u", None, None, None, None, None, false, None, true,
            );
            assert_eq!(
                view.get("jwtAutoRefresh").unwrap().as_bool(),
                Some(*expected),
                "卡片标记与 needs_jwt_refresh 漂移了: {why}"
            );
        }
    }

    #[test]
    fn checkin_url_uses_trae_api_base() {
        assert_eq!(
            checkin_url(),
            "https://api.trae.cn/trae/api/v2/ug/checkin_credits/claim"
        );
        // 变体化之后两条产品线的 CN 签到端点必须仍然逐字相同
        // （实测：产品线不改变端点，region 才改变端点）。
        // ★ 只断言**国内区域**的可选变体：收敛后 `all()` 覆盖两个区域，
        //   而国际区域的签到端点本就不同（`grow-normal.trae.ai`）。
        for variant in TraeVariant::all()
            .into_iter()
            .filter(|v| v.region() == crate::modules::trae::region::TraeRegion::Cn)
        {
            assert_eq!(
                checkin_url_for(variant),
                "https://api.trae.cn/trae/api/v2/ug/checkin_credits/claim",
                "变体 {variant:?} 的签到端点与 CN 实测值不一致"
            );
        }
    }

    /// ★ 核心护栏：两条产品线的账号库**真的物理分开**。
    ///
    /// 这条测试走完整的「写 A → 写 B → 各自读回」路径，而不是只比路径字符串：
    /// 路径不同但读写函数用错变体（例如 `save_accounts_for` 内部仍读默认变体）
    /// 时，只有端到端断言才抓得住。
    ///
    /// 若这个测试红了，症状就是用户会看到的
    /// 「Trae CN 的账号出现在 Trae Work 的列表里」（或反之）。
    #[test]
    fn 两条产品线的账号库互不污染() {
        let temp =
            std::env::temp_dir().join(format!("buddy-switch-trae-variant-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp);
        let _guard = crate::modules::config::HomeOverrideGuard::set(&temp);

        let work = TraeVariant::TraeWork;
        let cn = TraeVariant::Global;

        // 各写一条**不同**账号进各自的书。
        let mut work_file = load_accounts_for(work);
        work_file.accounts.push(RawAccount {
            name: "work-account".into(),
            user_id: Some("1111111111111111".into()),
            jwt: "Cloud-IDE-JWT work.jwt".into(),
            refresh_token: None,
            added_at: None,
            updated_at: None,
            remark: None,
        });
        save_accounts_for(work, &work_file).expect("写 TraeWork 账号库");

        let mut cn_file = load_accounts_for(cn);
        cn_file.accounts.push(RawAccount {
            name: "cn-account".into(),
            user_id: Some("2222222222222222".into()),
            jwt: "Cloud-IDE-JWT cn.jwt".into(),
            refresh_token: None,
            added_at: None,
            updated_at: None,
            remark: None,
        });
        save_accounts_for(cn, &cn_file).expect("写 Trae 账号库");

        // 各自只读到自己那条 —— 绝不能互相看见。
        let work_uids: Vec<String> = entries_for(work).into_iter().map(|(uid, _)| uid).collect();
        let cn_uids: Vec<String> = entries_for(cn).into_iter().map(|(uid, _)| uid).collect();
        assert_eq!(work_uids, vec!["1111111111111111".to_string()]);
        assert_eq!(cn_uids, vec!["2222222222222222".to_string()]);

        // 跨变体查找必须**查不到**：同一 uid 在另一条产品线里是另一个账号。
        assert!(
            find_for(work, "2222222222222222").is_none(),
            "跨变体查到了账号"
        );
        assert!(
            find_for(cn, "1111111111111111").is_none(),
            "跨变体查到了账号"
        );
        // 本变体内查得到。
        assert!(find_for(work, "1111111111111111").is_some());
        assert!(find_for(cn, "2222222222222222").is_some());

        // 两个文件必须真的落在磁盘上的不同文件里。
        let work_path = paths::accounts_file_for(work);
        let cn_path = paths::accounts_file_for(cn);
        assert!(work_path.is_file(), "TraeWork 账号库未落盘: {work_path:?}");
        assert!(cn_path.is_file(), "Trae 账号库未落盘: {cn_path:?}");
        assert_ne!(work_path, cn_path);

        let _ = std::fs::remove_dir_all(&temp);
    }

    /// `resolve_user_ids(All)` 必须限定在**该变体内**。
    ///
    /// 这是「Trae CN 签到不该动到 Trae Work 账号」的落点：
    /// 若 `All` 跨了变体，一次「全部签到」会把另一条产品线的账号也签一遍。
    #[test]
    fn 全部范围只覆盖本变体的账号() {
        let temp =
            std::env::temp_dir().join(format!("buddy-switch-trae-scope-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp);
        let _guard = crate::modules::config::HomeOverrideGuard::set(&temp);

        let work = TraeVariant::TraeWork;
        let cn = TraeVariant::Global;

        save_accounts_for(
            work,
            &AccountsFile {
                accounts: vec![RawAccount {
                    name: "w".into(),
                    user_id: Some("w-uid".into()),
                    jwt: String::new(),
                    refresh_token: None,
                    added_at: None,
                    updated_at: None,
                    remark: None,
                }],
                device_bindings: HashMap::new(),
            },
        )
        .expect("写 TraeWork");
        save_accounts_for(
            cn,
            &AccountsFile {
                accounts: vec![RawAccount {
                    name: "c".into(),
                    user_id: Some("c-uid".into()),
                    jwt: String::new(),
                    refresh_token: None,
                    added_at: None,
                    updated_at: None,
                    remark: None,
                }],
                device_bindings: HashMap::new(),
            },
        )
        .expect("写 Trae");

        assert_eq!(
            resolve_user_ids_for(work, &Scope::All, None),
            vec!["w-uid".to_string()]
        );
        assert_eq!(
            resolve_user_ids_for(cn, &Scope::All, None),
            vec!["c-uid".to_string()]
        );

        let _ = std::fs::remove_dir_all(&temp);
    }

    // -----------------------------------------------------------------------
    // refreshToken 刷新：四步变体链（W13 的修复本体）
    // -----------------------------------------------------------------------

    /// 测试用 EC P-256 私钥（openssl 生成，**仅供测试**）。
    const TEST_PRIVATE_KEY_PEM: &str = "-----BEGIN PRIVATE KEY-----\n\
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgfMhArVaVsHbRHQHS\n\
hLkrYGiVNhsErnjKIgS7/EIHdsihRANCAARznG0WLhenNiMW5jA3SwFpTNyet2zw\n\
1YDTNTiZI0L4egFQ0IzlUPgrZK/O5nwkmNJR0MukWZH7NgvdoDLsS0NB\n\
-----END PRIVATE KEY-----";

    /// 测试用公钥 PEM（内容不参与任何验签，只需非空、形态像 PEM）。
    const TEST_PUBLIC_KEY_PEM: &str =
        "-----BEGIN PUBLIC KEY-----\nTESTTEST\n-----END PUBLIC KEY-----";

    /// 一台设备的**身份 + 私钥**（refresh 请求体的完整输入）。
    ///
    /// `machine_id` / `app_version` 显式给值：留空会触发 `authorize_machine_id` 的
    /// 「本机自造」回落，那会去读**真实 home** 下的 `oauth_device.json`（测试副作用）。
    fn test_secret() -> icube::DeviceSecret {
        let variant = TraeVariant::TraeWork;
        icube::DeviceSecret {
            identity: icube::DeviceIdentity {
                variant,
                device_id: "2292929806738024".into(),
                machine_id: "machine-for-tests".into(),
                app_version: "0.1.69".into(),
                public_key_pem: TEST_PUBLIC_KEY_PEM.to_string(),
                source_app: "TRAE SOLO CN".into(),
            },
            credential: icube::DeviceCredential {
                variant,
                device_id: "2292929806738024".into(),
                private_key_pem: TEST_PRIVATE_KEY_PEM.to_string(),
                source_app: "TRAE SOLO CN".into(),
            },
        }
    }

    /// 造一个真实形态的 Trae JWT（`Cloud-IDE-JWT` + 载荷 `data.id`）。
    fn make_jwt(user_id: &str) -> String {
        use base64::Engine as _;
        let payload = serde_json::json!({
            "data": { "id": user_id },
            "exp": chrono::Utc::now().timestamp() + 48 * 3600,
        });
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&payload).unwrap());
        format!("Cloud-IDE-JWT header.{encoded}.signature")
    }

    fn with_temp_home<T>(f: impl FnOnce() -> T) -> T {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-account-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("临时 home 应能创建");
        let guard = crate::modules::config::HomeOverrideGuard::set(&dir);
        let out = f();
        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
        out
    }

    /// ★ 链的顺序、端点与签名路径 —— **依据是客户端 1.107.1 源码**，不是「固化协议」。
    ///
    /// 端点分两类（2026-10-22 缺陷的一半）：新路径打 `account_base`（CN =
    /// `https://api.trae.cn`，客户端 `this.apiHost`），旧端点打 `icube_base`
    /// （CN = `https://api.trae.com.cn`）。改造前两步都用 `icube_base`。
    #[test]
    fn refresh_chain_order_is_new_p1363_then_new_der_then_old_p1363_then_no_proof() {
        let secret = test_secret();
        let variants = build_refresh_variants(TraeVariant::TraeWork, "rt", Some(&secret));

        let tags: Vec<&str> = variants.iter().map(|v| v.tag.as_str()).collect();
        assert_eq!(
            tags,
            vec![
                "Refresh/Proof/P1363",
                "Refresh/Proof/DER",
                "Refresh/LegacyEndpoint/Proof/P1363",
                "Refresh/NoProof",
                // ★ 另一条产品线是**兜底轴**：本线钥匙被拒时再试它
                // （上游错误原文 "refresh token is not matched to the client"）。
                "OtherLine/Refresh/Proof/P1363",
                "OtherLine/Refresh/NoProof",
            ],
            "变体链的顺序漂了"
        );

        let endpoints = crate::modules::trae::endpoints_for(TraeVariant::TraeWork);
        let new_url = format!("{}{}", endpoints.account_base, TRAE_EXCHANGE_TOKEN_PATH);
        let legacy_url = format!(
            "{}{}",
            endpoints.icube_base, TRAE_EXCHANGE_TOKEN_LEGACY_PATH
        );

        // 步 1/2 用**新端点 + 新签名路径**。
        assert_eq!(variants[0].url, new_url);
        assert_eq!(variants[0].sign_path, TRAE_EXCHANGE_TOKEN_PATH);
        assert_eq!(variants[1].url, new_url);
        assert_eq!(variants[1].sign_path, TRAE_EXCHANGE_TOKEN_PATH);
        // 步 3 用**旧端点 + 旧签名路径**（路径必须与 URL 匹配，否则验签必失败）。
        assert_eq!(variants[2].url, legacy_url);
        assert_eq!(variants[2].sign_path, TRAE_EXCHANGE_TOKEN_LEGACY_PATH);
        // 步 4 是无 proof 兜底，仍打新端点。
        assert_eq!(variants[3].url, new_url);
        // 步 5/6（另一条线）也打新端点。
        assert_eq!(variants[4].url, new_url);
        assert_eq!(variants[5].url, new_url);

        // 六步都带空 `x-cloudide-token`（客户端 refresh 路径恒带该头）。
        assert!(variants.iter().all(|variant| variant.with_cloudide_token));

        // 两个 P1363 步骤的签名必须**不同**（同一时间戳下也如此，因为有随机 nonce）。
        let sig = |index: usize| {
            variants[index]
                .payload
                .get("DeviceProof")
                .and_then(|proof| proof.get("Signature"))
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_string()
        };
        assert!(!sig(0).is_empty());
        assert!(!sig(2).is_empty());
        assert_ne!(sig(0), sig(2));
        // 兜底步**没有** DeviceProof（没有私钥就不能编一个）。
        assert!(variants[3].payload.get("DeviceProof").is_none());
        assert!(variants[5].payload.get("DeviceProof").is_none());

        // ★ 两条线必须用**各自的 ClientID**（refresh_token 绑的是签发它的那把钥匙）。
        let own = crate::modules::trae::oauth_client::oauth_client()
            .client_id_for(TraeVariant::TraeWork.oauth_line());
        let other = crate::modules::trae::oauth_client::oauth_client().client_id_for(
            match TraeVariant::TraeWork.oauth_line() {
                OAuthLine::Solo => OAuthLine::Trae,
                OAuthLine::Trae => OAuthLine::Solo,
            },
        );
        assert_ne!(own, other, "两条线的 ClientID 必须不同");
        assert_eq!(
            variants[0].payload.get("ClientID").and_then(Value::as_str),
            Some(own)
        );
        assert_eq!(
            variants[4].payload.get("ClientID").and_then(Value::as_str),
            Some(other)
        );
        // `PlatformCode` 同样随线变（在 `DeviceInfo` 里面）。
        let platform = |index: usize| {
            variants[index]
                .payload
                .get("DeviceInfo")
                .and_then(|info| info.get("PlatformCode"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        assert_eq!(
            platform(0),
            TraeVariant::TraeWork.oauth_line().platform_code()
        );
        assert_ne!(platform(0), platform(4));
    }

    /// ★ 请求体必须与客户端 `exchangeTokenByRefreshToken` 的字段集**逐字对齐**。
    ///
    /// 可证伪性：把 `DeviceInfo`/`IDEVersion` 去掉（回到 2026-10-22 之前的形状），
    /// 本用例立刻变红 —— 那个形状被上游回 `10101/040004 无效参数`。
    #[test]
    fn build_refresh_payload_matches_client_1071_body() {
        let secret = test_secret();
        let facts = oauth::ClientFacts::from_identity(secret.identity.clone());
        let proof = serde_json::json!({"Signature":"s","Timestamp":1,"Nonce":"n"});
        let payload = build_refresh_payload(
            "ono9krqynydwx5",
            "rt",
            oauth::device_info_payload(&facts),
            &facts.app_version(),
            Some(proof),
        );

        let object = payload.as_object().expect("请求体必须是对象");
        let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec![
                "ClientID",
                "ClientSecret",
                "DeviceInfo",
                "DeviceProof",
                "IDEVersion",
                "RefreshToken"
            ],
            "请求体字段集与客户端不一致: {keys:?}"
        );

        // 客户端原文是 `ClientSecret: ""`（不是旧协议的 `"-"`）。
        assert_eq!(object.get("ClientSecret").and_then(Value::as_str), Some(""));
        // 旧的扁平字段**不得**再出现（它们属于被拒的那一版形状）。
        assert!(object.get("DeviceID").is_none(), "{payload}");
        assert!(object.get("PlatformCode").is_none(), "{payload}");

        // DeviceInfo 的 12 个字段一个不能少 —— 上游按缺参拒。
        let info = object
            .get("DeviceInfo")
            .and_then(Value::as_object)
            .expect("必须有 DeviceInfo 对象");
        for expected in [
            "DeviceID",
            "MachineID",
            "PlatformCode",
            "DeviceType",
            "DeviceName",
            "DeviceModel",
            "ClientVersion",
            "DevicePublicKey",
            "DeviceBrand",
            "DeviceCPU",
            "OSInfo",
            "OSVersion",
        ] {
            assert!(
                info.contains_key(expected),
                "DeviceInfo 缺 {expected}: {info:?}"
            );
        }
        assert_eq!(info.len(), 12, "DeviceInfo 字段集漂了: {info:?}");
        assert_eq!(
            info.get("DeviceID").and_then(Value::as_str),
            Some("2292929806738024")
        );
        assert_eq!(
            info.get("MachineID").and_then(Value::as_str),
            Some("machine-for-tests")
        );
        assert_eq!(
            info.get("DevicePublicKey").and_then(Value::as_str),
            Some(TEST_PUBLIC_KEY_PEM)
        );
        // 两条链同源：`ClientVersion` 与顶层 `IDEVersion` 必须相等。
        assert_eq!(
            info.get("ClientVersion").and_then(Value::as_str),
            object.get("IDEVersion").and_then(Value::as_str)
        );
    }

    /// `DeviceProof.Timestamp` 必须是 **JSON int**（字符串会被服务端 schema 拒绝）。
    #[test]
    fn refresh_payload_timestamp_is_json_int() {
        let secret = test_secret();
        let variants = build_refresh_variants(TraeVariant::TraeWork, "rt", Some(&secret));
        for variant in variants.iter().take(3) {
            let timestamp = variant
                .payload
                .get("DeviceProof")
                .and_then(|proof| proof.get("Timestamp"))
                .expect("带 Proof 的变体必须有 Timestamp");
            assert!(
                timestamp.is_u64() || timestamp.is_i64(),
                "{} 的 Timestamp 不是 JSON int: {timestamp}",
                variant.tag
            );
        }
    }

    /// ★ 取不到设备私钥时只剩**无 proof 兜底**，且它仍是客户端形状
    /// （有 `DeviceInfo`、`ClientSecret: ""`），不是改造前那条已死的旧协议体。
    #[test]
    fn refresh_chain_falls_back_to_no_proof_when_secret_missing() {
        let variants = build_refresh_variants(TraeVariant::TraeMerged, "rt", None);
        assert_eq!(variants.len(), 2, "无凭证时每条线各一个「无 proof」变体");
        assert_eq!(variants[0].tag, "Refresh/NoProof");
        assert_eq!(variants[1].tag, "OtherLine/Refresh/NoProof");
        for variant in &variants {
            assert!(variant.with_cloudide_token);
            assert!(variant.payload.get("DeviceProof").is_none());
            assert_eq!(
                variant.payload.get("ClientSecret").and_then(|v| v.as_str()),
                Some("")
            );
            assert_eq!(
                variant.url,
                format!(
                    "{}{}",
                    crate::modules::trae::endpoints_for(TraeVariant::TraeMerged).account_base,
                    TRAE_EXCHANGE_TOKEN_PATH
                ),
                "兜底步也必须打 account_base（客户端 apiHost）"
            );
        }
        // 两条线的 ClientID 必须不同。
        assert_ne!(
            variants[0].payload.get("ClientID").and_then(Value::as_str),
            variants[1].payload.get("ClientID").and_then(Value::as_str)
        );

        // 错误消息必须能指出「没取到设备凭证」（否则用户无从判断是协议还是凭证问题）。
        //
        // ⚠️ 这里**刻意不再锚某个具体词**（原来断言的是 `contains("未找到")`）：
        // 那是**代理断言** —— 它用「文案里出现『未找到』」代理「文案说清了原因是凭证」。
        // 2026-09-24 把文案改成「已检测到【Trae Work】客户端（…），但它**从未启动过** ——
        // 设备凭证是客户端首次启动时才写入的…」之后它就**恒为假**：
        // **不是文案变差了，是锚选错了**（用户报障的原话正是「已经安装了，为什么检查不到
        // 安装的客户端」，旧文案确实没把原因说清）。
        //
        // 现在锚两处**稳定标记**：
        //   ① `kind()` —— 结构化判据，调用方与日志真正依赖的那一个（换文案不会动它）；
        //   ② 文案必须**点明产品线**且**提到「设备凭证」** —— 领域名词，跨改写稳定。
        // ★ 判据必须与**真机装没装**无关：文案分两支（装了但没启动过 / 根本没装），
        //   只有前者带「设备凭证」三个字。这里显式给该区域配一条指向真实存在的
        //   假 exe 的自定义路径，把「装好了但没启动过」这一支钉死
        //   （这条用例此前就栽在「依赖真机恰好没装 TraeWork」上，记忆里有登记）。
        let _env = crate::modules::trae::test_support::TempEnv::empty();
        let fake_exe = std::env::temp_dir().join(format!(
            "fake-trae-refresh-{}.exe",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::write(&fake_exe, b"fake").expect("假 exe 应能写入");
        let mut settings = crate::modules::trae::settings::load();
        settings.set_path_for(
            crate::modules::trae::region::TraeRegion::Cn,
            Some(&fake_exe.to_string_lossy()),
        );
        crate::modules::trae::settings::save(&settings).expect("自定义客户端路径应能落盘");

        let credential_error = crate::modules::trae::icube::IcubeError::DataDirMissing;
        let message = credential_error.user_message(TraeVariant::TraeMerged);
        assert!(
            message.contains(TraeVariant::TraeMerged.display_name()),
            "文案必须点明是哪个客户端: {message}"
        );
        assert!(
            message.contains("设备凭证"),
            "文案必须把原因说到「设备凭证」上（否则用户会以为是网络/协议问题）: {message}"
        );
        assert_eq!(credential_error.kind(), "dataDirMissing");
    }

    /// ★ 三态必须分得开：服务端拒绝 / 参数无效 / 短暂失败，用户动作各不相同。
    #[test]
    fn refresh_error_distinguishes_rejection_param_invalid_and_transport() {
        let rejected = RefreshExchangeError {
            message: "code=1001: invalid refresh token".into(),
            server_rejected: true,
            invalid_param: false,
            terminal: false,
        };
        let transport = RefreshExchangeError::transport("请求失败: connection reset");
        assert!(rejected.server_rejected);
        assert!(!transport.server_rejected);
        assert!(!transport.invalid_param);

        // 异构响应（无 code/message）不得被判为「凭据失效」——
        // 参考 `oauth.rs:859` 记录了旧实现 `unwrap_or(-1)` 正是这么误判的。
        let heterogeneous = RefreshExchangeError::transport("响应中未找到 AccessToken 字段");
        assert!(!heterogeneous.server_rejected);

        // ★ 火山「参数无效」两个码都要认（真机实测 `code=10101/040004`）。
        assert!(RefreshExchangeError::params_invalid("10101", "040004"));
        assert!(RefreshExchangeError::params_invalid("10101", ""));
        assert!(RefreshExchangeError::params_invalid("", "040004"));
        // 20403/20405 是设备相关错误码，**不**归到「参数无效」。
        assert!(!RefreshExchangeError::params_invalid("20403", ""));
        assert!(!RefreshExchangeError::params_invalid("0", "0"));

        // ★ 终态判据：`20101/040012` = refresh_token 已失效 ⇒ 终态。
        //
        // 真机实测（2026-12-01）：两个账号各失败 26 / 23 轮，日志里 49 条全部是
        // `code=20101/040012: Token 无效：refresh token is invalid`。改造前它落进
        // 「协议级失败、继续探测」那一支，最终被映射成「暂时失败，可稍后重试」，
        // 于是后台永远重试、界面永远沉默。
        assert!(RefreshExchangeError::token_revoked("20101", "040012"));
        assert!(RefreshExchangeError::token_revoked("20101", ""));
        assert!(RefreshExchangeError::token_revoked("", "040012"));
        // ⚠️ 设备类错误码**不是**终态：换对私钥就可能成功，必须保持可重试。
        //    这条断言是「不要把可恢复的错也判死」的护栏。
        assert!(!RefreshExchangeError::token_revoked("20403", ""));
        assert!(!RefreshExchangeError::token_revoked("", "20405"));
        // 参数无效与终态是两件不同的事（都不可重试，但用户动作不同）。
        assert!(!RefreshExchangeError::token_revoked("10101", "040004"));
        assert!(!RefreshExchangeError::params_invalid("20101", "040012"));
    }

    /// ★ 三种失败 → 三种用户动作；尤其是「参数无效」**不得**说成「稍后重试」。
    ///
    /// 可证伪性：把 `invalid_param` 分支删掉（回到「非拒绝就是暂时失败」），
    /// 第三条断言立刻变红 —— 那正是 2026-10-22「重试 14 天没人知道」的成因。
    #[test]
    fn refresh_jwt_for_maps_rejection_to_relogin_hint() {
        let rejected = RefreshExchangeError {
            message: "code=1001: invalid".into(),
            server_rejected: true,
            invalid_param: false,
            terminal: false,
        };
        let message = refresh_error_message(&rejected);
        assert!(message.contains("凭据已失效"), "{message}");
        assert!(message.contains("重新登录"), "{message}");

        let invalid = RefreshExchangeError {
            message: "code=10101/040004: 无效参数".into(),
            server_rejected: false,
            invalid_param: true,
            terminal: false,
        };
        let message = refresh_error_message(&invalid);
        assert!(message.contains("拒绝续期请求的参数"), "{message}");
        assert!(message.contains("重试无用"), "{message}");
        assert!(!message.contains("稍后重试"), "{message}");
        assert!(!message.contains("凭据已失效"), "{message}");

        let transient = RefreshExchangeError::transport("请求失败: timeout");
        let message = refresh_error_message(&transient);
        assert!(message.contains("暂时失败"), "{message}");
        assert!(message.contains("稍后重试"), "{message}");
        assert!(!message.contains("凭据已失效"), "{message}");

        // ★ 终态（refresh_token 已失效）的文案必须点明「重试无效 + 重新登录」。
        //
        // 可证伪性：把 `terminal` 分支删掉 ⇒ 它会落进 transport 那一支，
        // 输出「暂时失败，可稍后重试」，下面两条断言立刻变红 —— 那正是
        // 2026-12-01 实测到的缺陷（两个账号空转 26 轮、界面零提示）。
        let terminal = RefreshExchangeError {
            message: "code=20101/040012: Token 无效：refresh token is invalid".into(),
            server_rejected: false,
            invalid_param: false,
            terminal: true,
        };
        let message = refresh_error_message(&terminal);
        assert!(message.contains("refresh_token 已失效"), "{message}");
        assert!(message.contains("重新登录"), "{message}");
        assert!(message.contains("重试无效"), "{message}");
        assert!(
            !message.contains("稍后重试"),
            "终态不得引导用户「等一下」: {message}"
        );
    }

    /// ★ 终态失效必须**一路走到卡片**：终态 → 落 `RefreshDead` 冷却 → 卡片显示
    /// 「需重新登录」；换成新凭据后自动消失。
    ///
    /// ## 这条测试钉的是哪件事
    ///
    /// 2026-12-01 实测：两个账号的 refresh_token 被上游判死（`20101/040012`），
    /// 各失败 26 / 23 轮、**0 成功**，而界面上没有任何提示 —— 因为失败被归成
    /// 「暂时失败」，从未落到冷却表。用户只能自己某天发现账号不能用了。
    ///
    /// 改造后 `refresh_jwt_for` 在 `terminal` 时写一条 `RefreshDead`（`until = -1`
    /// ⇒ 9_999_999_999）并带**凭据指纹**。本测试用同样的形状构造那条记录，断言
    /// 卡片确实把它读成「需重新登录」。
    ///
    /// ★ issue #270 附记：类型从 `SessionDead` 改成 `RefreshDead` —— 记录的是
    /// 「续期凭据死了」，不是「会话死了」。两者在卡片上都是「需重新登录」，
    /// 但可用性不同：`RefreshDead` 不禁止签到、不摘出网关账号池。
    ///
    /// 可证伪性：若 `account_view` 的冷却过滤条件被放宽/收紧到看不见这条记录，
    /// 第一条断言立刻变红；若指纹机制失效，第二条（换凭据后应消失）会红。
    #[test]
    fn terminal_refresh_failure_surfaces_as_need_relogin_on_the_card() {
        let old_exp = 1_700_000_000_i64;
        let account = account_with(&jwt_with_exp("u", old_exp), Some("rt"));

        // `save_cooldown_with_credential_for(.., REFRESH_DEAD, -1, ..)` 写出的形状：
        // `until = 9_999_999_999`（-1 的语义，见 credits.rs）、`credential_exp = Some(旧 exp)`。
        let dead = crate::modules::trae::credits::CooldownEntry {
            error_type: crate::modules::trae::credits::REFRESH_DEAD.into(),
            until: 9_999_999_999,
            reason:
                "refresh_token 已失效（code=20101/040012: Token 无效）—— 重试无效，请重新登录该账号"
                    .into(),
            error_count: 0,
            credential_exp: Some(old_exp),
            judged_at: Some(chrono::Local::now().timestamp()),
        };

        // ① 同一份凭据 ⇒ 卡片必须显示「需重新登录」。
        let view = account_view(
            &account,
            "u",
            None,
            None,
            None,
            None,
            Some(&dead),
            false,
            None,
            true,
        );
        assert_eq!(
            view.get("cooldownType").and_then(Value::as_str),
            Some(crate::modules::trae::credits::REFRESH_DEAD),
            "终态失效必须在卡片上显示为需重新登录: {view}"
        );
        assert!(
            view.get("cooldownReason")
                .and_then(Value::as_str)
                .is_some_and(|reason| reason.contains("重新登录")),
            "原因文案必须引导重新登录: {view}"
        );
        // 永久冷却：`until` 是 9999999999，远大于当下。
        assert_eq!(
            view.get("cooldownUntil").and_then(Value::as_i64),
            Some(9_999_999_999)
        );

        // ② 重新登录换成新凭据（exp 变了）⇒ 这条判定必须自动失效。
        //    否则「重登也修不好」——那正是 issue #108 P0-A 的缺陷形态。
        let renewed = account_with(&jwt_with_exp("u", 1_800_000_000), Some("rt2"));
        let view = account_view(
            &renewed,
            "u",
            None,
            None,
            None,
            None,
            Some(&dead),
            false,
            None,
            true,
        );
        assert!(
            view.get("cooldownType").is_none() || view["cooldownType"].is_null(),
            "换新凭据后不得再显示需重新登录: {view}"
        );
    }

    /// 刷新后 uid 不一致必须**拒绝写回**（否则会把 A 的凭据写进 B 的记录）。
    #[test]
    fn refresh_jwt_rejects_uid_mismatch_without_writing_back() {
        assert!(ensure_refreshed_uid_matches("1111111111111111", Some("1111111111111111")).is_ok());
        // 解析不出 uid 时放行（上游可能不带 data.id）。
        assert!(ensure_refreshed_uid_matches("1111111111111111", None).is_ok());
        let error = ensure_refreshed_uid_matches("1111111111111111", Some("2222222222222222"))
            .expect_err("uid 不一致必须拒绝");
        assert!(error.contains("已拒绝写回"), "{error}");
        assert!(error.contains("1111111111111111"));
        assert!(error.contains("2222222222222222"));
    }

    /// ★ AuthCode 落库：覆盖 jwt、保留 added_at、`name` 传了才覆盖。
    #[test]
    fn login_with_exchanged_tokens_for_merges_without_clobbering_name() {
        with_temp_home(|| {
            let variant = TraeVariant::TraeWork;
            let uid = "1111111111111111";
            let jwt = make_jwt(uid);

            // 首次落库：新账号。
            let (record, returned) = login_with_exchanged_tokens_for(
                variant,
                jwt.clone(),
                Some("rt-1".into()),
                Some("小明".into()),
                None,
            )
            .expect("首次落库不应失败");
            assert_eq!(returned, jwt);
            assert_eq!(record.name, "小明");
            assert_eq!(record.refresh_token.as_deref(), Some("rt-1"));
            let added_at = record.added_at.clone().expect("新账号必须有 added_at");
            assert_eq!(entries_for(variant).len(), 1);

            // 再次落库：`name` 不传 ⇒ 保留用户自己的名字；jwt/refresh_token 覆盖。
            let jwt2 = make_jwt(uid);
            let (updated, _) = login_with_exchanged_tokens_for(
                variant,
                jwt2.clone(),
                Some("rt-2".into()),
                None,
                None,
            )
            .expect("重复落库不应失败");
            assert_eq!(updated.name, "小明", "name 不该被上游空值冲掉");
            assert_eq!(updated.refresh_token.as_deref(), Some("rt-2"));
            assert_eq!(updated.jwt, jwt2);
            assert_eq!(
                updated.added_at.as_deref(),
                Some(added_at.as_str()),
                "added_at 是「首次添加」，不得被覆盖"
            );
            assert_eq!(entries_for(variant).len(), 1, "不该产生重复账号");

            // refresh_token 传 None ⇒ **保留**旧值（清空会让账号失去自动续期）。
            let (kept, _) =
                login_with_exchanged_tokens_for(variant, make_jwt(uid), None, None, None).unwrap();
            assert_eq!(kept.refresh_token.as_deref(), Some("rt-2"));

            // 另一条产品线**看不到**这条账号（变体隔离）。
            assert!(entries_for(TraeVariant::Global).is_empty());
        });
    }

    /// 无法从 JWT 解析 uid ⇒ 拒绝写库（不能让一条无主凭据进库）。
    #[test]
    fn login_with_exchanged_tokens_for_rejects_unparsable_jwt() {
        with_temp_home(|| {
            let error = login_with_exchanged_tokens_for(
                TraeVariant::TraeWork,
                "not-a-jwt".into(),
                None,
                None,
                None,
            )
            .expect_err("解析不出 uid 必须拒绝");
            assert!(error.contains("UserID"), "{error}");
            assert!(entries_for(TraeVariant::TraeWork).is_empty());
        });
    }

    /// ★ 上游轮换 `RefreshToken` 时必须**写回**（否则下次刷新用旧值必掉线）。
    ///
    /// 这是「账号过一阵子掉线」的另一半根因的护栏：另一半是 refresh 走的协议过时
    /// （见 `exchange_token_for` 的四步链）。
    #[test]
    fn rotated_refresh_token_is_written_back() {
        with_temp_home(|| {
            let variant = TraeVariant::TraeWork;
            let uid = "3333333333333333";
            let initial_jwt = make_jwt(uid);
            login_with_exchanged_tokens_for(
                variant,
                initial_jwt.clone(),
                Some("rt-old".into()),
                None,
                None,
            )
            .expect("造账号不应失败");

            // 上游轮换了 refresh token ⇒ 必须覆盖。
            apply_refreshed_tokens_for(
                variant,
                uid,
                &initial_jwt,
                "rt-old",
                None,
                &make_jwt(uid),
                Some("rt-new".into()),
            )
            .expect("写回不应失败");
            let stored = find_for(variant, uid).expect("账号应还在");
            assert_eq!(
                stored.refresh_token.as_deref(),
                Some("rt-new"),
                "丢弃轮换后的 refresh_token ⇒ 下次刷新必掉线"
            );

            // 上游没轮换（None）⇒ **保留**旧值，不得清空。
            let expected_jwt = stored.jwt.clone();
            apply_refreshed_tokens_for(
                variant,
                uid,
                &expected_jwt,
                "rt-new",
                None,
                &make_jwt(uid),
                None,
            )
            .expect("写回不应失败");
            let stored = find_for(variant, uid).expect("账号应还在");
            assert_eq!(
                stored.refresh_token.as_deref(),
                Some("rt-new"),
                "上游未轮换时清空 refresh_token 会让账号立刻失去自动续期"
            );

            // 变体隔离：另一条产品线不得出现这条账号。
            assert!(find_for(TraeVariant::Global, uid).is_none());
        });
    }

    /// 取 `source` 里每个 `callee(` 调用点的**顶层实参**（已 `trim`）。
    ///
    /// 只做括号配平（`()` / `[]` / `{}`），并跳过**注释行**（行首非空白以 `//` 开头）。
    /// 不处理字符串字面量里的括号 —— 本项目在调用点不写这种实参；万一将来写了，
    /// 本函数会**多切**，断言随之**报红**而不是静默放过（宁可吵，不可哑）。
    fn call_arguments(source: &str, callee: &str) -> Vec<Vec<String>> {
        let mut found = Vec::new();
        let mut from = 0usize;
        while let Some(rel) = source[from..].find(callee) {
            let at = from + rel;
            from = at + callee.len();

            // 标识符边界：`xxx_exchange_token_for` 不算。
            if let Some(prev) = source[..at].chars().next_back() {
                if prev.is_alphanumeric() || prev == '_' {
                    continue;
                }
            }
            // 定义处（`… fn exchange_token_for(`）不算 —— 那是形参表，不是调用。
            if source[..at].trim_end().ends_with("fn") {
                continue;
            }
            // 注释行不算（docblock 里会引用签名，例如 `…(variant, refresh_token, device_id)`）。
            let line_start = source[..at].rfind('\n').map_or(0, |index| index + 1);
            if source[line_start..at].trim_start().starts_with("//") {
                continue;
            }
            // 后面必须紧跟 `(`（允许空白）。
            let tail = &source[at + callee.len()..];
            let trimmed = tail.trim_start();
            if !trimmed.starts_with('(') {
                continue;
            }
            let open = at + callee.len() + (tail.len() - trimmed.len());

            let mut depth = 0i32;
            let mut args: Vec<String> = Vec::new();
            let mut current = String::new();
            for ch in source[open..].chars() {
                match ch {
                    '(' | '[' | '{' => {
                        depth += 1;
                        if depth > 1 {
                            current.push(ch);
                        }
                    }
                    ')' | ']' | '}' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                        current.push(ch);
                    }
                    ',' if depth == 1 => {
                        args.push(current.trim().to_string());
                        current.clear();
                    }
                    _ => current.push(ch),
                }
            }
            args.push(current.trim().to_string());
            found.push(args);
        }
        found
    }

    /// ★【T13-4 / A】`exchange_token_for` 的第三个实参**不得是硬编码 `None`**。
    ///
    /// ## 为什么需要这条：签名挡不住「主动放弃绑定」
    ///
    /// `exchange_token_for(variant, refresh_token, device_id)` 的签名只保证
    /// 「**传了**第三个实参」，不保证「传的是**从绑定读出来的那个值**」。
    /// 有人把调用点改成 `…, None)` ⇒ 编译过、`bound_device_id` 的用例照样绿、
    /// 回落用例照样绿 ⇒ **绑定被静默忽略 → 退回猜活跃目录 → 上游 20403/20405**，
    /// 而**没有任何测试会红**。这条断言就是补这个洞。
    ///
    /// ## 为什么是结构断言
    ///
    /// `refresh_jwt_for` 本体要发网络请求，跑不起来（同
    /// `switch_passes_the_same_dir_to_restore_and_verification` 的理由）。
    ///
    /// ## 与 R1-4 那条的区别：**锚点不是名字**
    ///
    /// R1-4 锚定的是**一个业务函数体**（`switch_account`）与**一个局部变量名**
    /// （`restore_dir`）—— 改名即失配。本条锚定的是**被调 API 的调用形态**：
    /// 扫本文件里**所有** `exchange_token_for(…)` 调用点，逐个看第三个实参。
    /// 于是「把这段逻辑挪进别的函数」「换个变量名」都不影响它；
    /// 只有「改被调函数名 / 改参数个数」会让它失配 —— 而那两件事**必须**有人来看这里，
    /// 所以「一个调用点都没找到」时本断言**报红**，绝不静默通过。
    ///
    /// ## 已知边界（耦合点登记）
    ///
    /// - 只扫 `account.rs`：`oauth.rs` 的兼容路径**刻意**传 `None`（那一刻账号绑定
    ///   尚未落库，已裁定接受），不在范围内；
    /// - 认的是**字面量** `None`：写成 `Option::<&str>::None`、或先 `let none = None;`
    ///   再传变量，本断言抓不到 —— 但那已不是「顺手写个 `None`」，需要刻意绕；
    /// - 依赖「注释行以 `//` 开头」来跳过 docblock 里的签名引用（本文件风格如此）。
    ///
    /// ## 反向验证
    ///
    /// 把调用点的第三实参改成字面量 `None` ⇒ 本用例必须报红。
    #[test]
    fn refresh_never_passes_a_hardcoded_none_device_id() {
        let calls = call_arguments(include_str!("account.rs"), "exchange_token_for");
        assert!(
            !calls.is_empty(),
            "一个 `exchange_token_for` 调用点都没找到 —— 要么被改名/加参数，要么调用点被搬走；\
             两种情况都必须有人来复核本断言，故此处报红"
        );
        for args in &calls {
            assert_eq!(
                args.len(),
                3,
                "`exchange_token_for` 应当是 3 参调用，实际实参：{args:?}"
            );
            assert_ne!(
                args[2], "None",
                "第三个实参不得是硬编码 `None`：那会让账号绑定被静默忽略\
                 （退回猜活跃目录 ⇒ 上游 20403/20405），且现有测试全都不会红"
            );
        }
    }

    /// ★ refresh 的 URL 必须由**该变体的端点表**拼成，与回调 `host` 无关；
    /// 且**新路径走 `account_base`**（客户端 `this.apiHost`），不是 `icube_base`。
    ///
    /// refresh 是**离线触发**（没有浏览器回调），根本没有 host 可传；
    /// `exchange_token_for(variant, refresh_token, device_id)` 的签名里也确实没有 host 形参
    /// （编译期护栏：多一个 `host` 参数本用例就编不过）。
    #[test]
    fn refresh_url_is_built_from_variant_endpoints() {
        let secret = test_secret();
        for variant in TraeVariant::all() {
            let endpoints = crate::modules::trae::endpoints_for(variant);
            let variants = build_refresh_variants(variant, "rt", Some(&secret));
            assert_eq!(
                variants.len(),
                6,
                "有凭证时必须是六步链（本线 4 + 另一条线 2）"
            );
            for plan in &variants {
                // 新端点（步 1/2/4）打 account_base；旧端点（步 3）打 icube_base。
                let expected_base = if plan.sign_path == TRAE_EXCHANGE_TOKEN_LEGACY_PATH {
                    endpoints.icube_base
                } else {
                    endpoints.account_base
                };
                assert!(
                    plan.url.starts_with(expected_base),
                    "变体 {variant:?} 的 refresh URL 不是由 {expected_base} 拼成的: {}",
                    plan.url
                );
                assert!(
                    !plan.url.contains("127.0.0.1"),
                    "refresh URL 里出现了回调 host，说明复用了浏览器回调地址: {}",
                    plan.url
                );
            }
        }
    }

    /// 起一个本地 mock HTTP 上游（只服务一次），返回 `(端口, 捕获的原始请求)`。
    ///
    /// 与 `oauth.rs` 测试里的同名助手**刻意各写一份**：AuthCode 与 refresh 是两条
    /// 独立的请求路径，各自都要有一条「空串头」护栏；共用一个助手会让「某一边忘了
    /// 加头」表现成「两边一起绿」——那就不再是护栏了。
    async fn mock_upstream_once(response_body: String) -> (u16, Arc<Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("mock 上游应能绑定端口");
        let port = listener.local_addr().unwrap().port();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let sink = captured.clone();

        tokio::spawn(async move {
            let Ok((mut stream, _peer)) = listener.accept().await else {
                return;
            };
            // 读到「请求头 + Content-Length 指定的正文」为止，避免把 body 截断。
            let mut buf: Vec<u8> = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let read = match stream.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                buf.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(headers_end) = text.find("\r\n\r\n") {
                    let head_len = headers_end + 4;
                    let content_length = text[..headers_end]
                        .lines()
                        .find_map(|line| {
                            let (key, value) = line.split_once(':')?;
                            if key.trim().eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    if buf.len() >= head_len + content_length {
                        break;
                    }
                }
            }
            sink.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buf).into_owned());
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\
                 content-length: {}\r\nconnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            let _ = stream.write_all(response.as_bytes()).await;
            let _ = stream.flush().await;
        });

        (port, captured)
    }

    /// ★ refresh 请求头必须带 `x-cloudide-token: ""`（空串）—— 20403 的直接护栏。
    ///
    /// 与 `oauth.rs` 的 `exchange_request_sends_empty_cloudide_token_header` 构成
    /// **两条路径各自**的护栏：空串头是两条路径共同的硬要求，缺失报 20403、
    /// 带旧 token 报 20405。
    #[tokio::test]
    async fn refresh_request_carries_empty_cloudide_token_header() {
        let body = json!({"Result": {"AccessToken": "at-1", "RefreshToken": "rt-2"}}).to_string();
        let (port, captured) = mock_upstream_once(body).await;

        let secret = test_secret();
        let facts = oauth::ClientFacts::from_identity(secret.identity.clone());
        let plan = RefreshVariant {
            tag: "Refresh/Proof/P1363".into(),
            url: format!("http://127.0.0.1:{port}{TRAE_EXCHANGE_TOKEN_PATH}"),
            sign_path: TRAE_EXCHANGE_TOKEN_PATH,
            payload: build_refresh_payload(
                "cid",
                "rt-1",
                oauth::device_info_payload(&facts),
                &facts.app_version(),
                Some(
                    icube::device_proof(
                        &secret.credential,
                        TRAE_EXCHANGE_TOKEN_PATH,
                        "cid",
                        "rt-1",
                        ProofSigFormat::P1363,
                    )
                    .expect("合成私钥应能签名"),
                ),
            ),
            with_cloudide_token: true,
        };

        let (access, refresh, _) = try_refresh_variant(&plan, Some(&secret.credential.device_id))
            .await
            .expect("mock 上游应返回成功");
        assert_eq!(access, "at-1");
        assert_eq!(refresh.as_deref(), Some("rt-2"));

        let requests = captured.lock().unwrap().clone();
        let request = &requests[0];
        let header = request
            .lines()
            .find(|line| line.to_ascii_lowercase().starts_with("x-cloudide-token:"))
            .expect("refresh 必须发送 x-cloudide-token 头（缺失报 20403）");
        assert_eq!(
            header.split_once(':').unwrap().1.trim(),
            "",
            "x-cloudide-token 必须为空串: {header:?}"
        );
        // 设备头与 DeviceProof 的 DeviceID 同源。
        let device = request
            .lines()
            .find(|line| line.to_ascii_lowercase().starts_with("x-device-id:"))
            .expect("有设备凭证时必须发送 x-device-id");
        assert_eq!(
            device.split_once(':').unwrap().1.trim(),
            secret.credential.device_id
        );
        assert!(request.contains("\"DeviceProof\""), "{request}");
        // ★ 设备信息现在在 `DeviceInfo` 对象里（客户端 1.107.1 形状），
        //   `PlatformCode` 也在**里面**，不再是顶层扁平字段。
        assert!(request.contains("\"DeviceInfo\""), "{request}");
        assert!(
            request.contains(&format!(
                "\"PlatformCode\":\"{}\"",
                TraeVariant::TraeWork.oauth_line().platform_code()
            )),
            "{request}"
        );
        assert!(request.contains("\"IDEVersion\""), "{request}");
        assert!(
            request.contains(&format!("\"DeviceID\":\"{}\"", secret.credential.device_id)),
            "{request}"
        );
    }

    // -----------------------------------------------------------------------
    // T13-4：账号 ↔ 设备身份绑定（G-b）
    //
    // 绑定键是 uid ⇒ 「账号被删 / uid 变了」时必须清理（I-2 / I-3）；
    // 而 `import_accounts_for` 一旦字面重建容器就会清空全部绑定（I-1，护栏在
    // `export_import.rs` 的 `import_accounts_keeps_device_bindings`）。
    // -----------------------------------------------------------------------

    /// 造一份 Trae Work 的候选目录 fixture，并给**指定下标**的候选挂上 `device_id`。
    ///
    /// 活跃度由网格构造器用 `File::set_modified` **显式钉死**，不依赖写入顺序 ——
    /// 否则 Windows 约 15.6ms 的时间粒度会让「谁更活跃」变成掷骰子（P0-2 的成因）。
    #[cfg(windows)]
    fn work_grid_with_devices(
        env: &crate::modules::trae::test_support::TempEnv,
        cells: &[(bool, bool, bool)],
        devices: &[(usize, &str)],
    ) -> crate::modules::trae::icube::test_support::SelectionGrid {
        use crate::modules::trae::icube::test_support as fixtures;
        let grid = fixtures::write_selection_grid(
            &env.appdata(),
            TraeVariant::TraeWork,
            cells,
            chrono::Utc::now().timestamp() + 3600,
        );
        for (index, device_id) in devices {
            fixtures::attach_device_entry(&env.appdata(), grid.cells[*index].name, device_id);
        }
        grid
    }

    /// 造一条最小可用的账号记录。
    fn raw(uid: &str, name: &str) -> RawAccount {
        RawAccount {
            name: name.to_string(),
            user_id: Some(uid.to_string()),
            jwt: make_jwt(uid),
            refresh_token: None,
            added_at: None,
            updated_at: None,
            remark: None,
        }
    }

    /// ★【T13-4 ①】导入必须把**来源目录那台设备**记成账号绑定。
    ///
    /// fixture 是用户机器形态：首位**活跃但无登录态**、次位**不活跃但有登录态 + 设备身份**。
    /// ⇒ 「绑定取自活跃目录」的退化实现会去首位找设备身份（那里没有）⇒ 绑定落空。
    #[cfg(windows)]
    #[test]
    fn import_local_for_writes_the_device_binding() {
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let bound = "22929298067000007";
        let grid = work_grid_with_devices(
            &env,
            &[(true, false, true), (true, true, false)],
            &[(1, bound)],
        );
        assert!(
            grid.cells[0].active && !grid.cells[0].logged_in,
            "前置：活跃目录没有登录态"
        );
        assert!(
            !grid.cells[1].active && grid.cells[1].logged_in,
            "前置：登录态在次位候选"
        );

        let record = import_local_for(TraeVariant::TraeWork).expect("导入必须成功");
        let uid = resolve_user_id(&record);
        assert_eq!(
            uid, grid.cells[1].user_id,
            "必须导入次位（装着登录态）那个账号"
        );

        let stored = load_accounts_for(TraeVariant::TraeWork);
        assert_eq!(
            stored.device_bindings.get(&uid).map(String::as_str),
            Some(bound),
            "绑定必须是**来源目录**那台设备（而不是活跃目录的设备）"
        );
    }

    /// issue #83 ②：信封里的 `account.username` 必须成为新建账号的展示名。
    ///
    /// 反例：把 `CloudideAuthInfo.account` 当成字符串解析 ⇒ 解出 `None`，
    /// 这里会得到 `账号{uid后 6 位}`，而夹具给的是 `user-{uid}`。
    #[test]
    fn import_local_for_uses_envelope_nickname_for_new_account() {
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let fixtures = crate::modules::trae::icube::test_support::write_cloudide_only_user_data(
            &env.appdata(),
            chrono::Utc::now().timestamp() + 3600,
        );
        assert!(!fixtures.is_empty(), "前置：夹具必须铺出候选目录");

        let record = import_local_for(TraeVariant::TraeWork).expect("导入必须成功");
        let uid = resolve_user_id(&record);
        assert_eq!(
            record.name,
            format!("user-{uid}"),
            "展示名必须取信封里的 account.username"
        );
    }

    /// Metadata-only edits are legitimate snapshot updates. Rejecting them as a
    /// concurrent credential change makes normal account management unusable.
    #[test]
    fn snapshot_save_allows_metadata_edit_without_changing_credentials_or_binding() {
        with_temp_home(|| {
            let variant = TraeVariant::TraeWork;
            let mut initial = load_accounts_for(variant);
            initial.accounts.push(raw("u-meta", "Old name"));
            initial.accounts[0].remark = Some("old remark".into());
            initial
                .device_bindings
                .insert("u-meta".into(), "dev-bound".into());
            save_accounts_for(variant, &initial).expect("seed account");

            let mut edited = load_accounts_for(variant);
            edited.accounts[0].name = "New name".into();
            edited.accounts[0].remark = Some("new remark".into());
            edited.accounts[0].updated_at = Some(store::now_iso());
            save_accounts_for(variant, &edited)
                .expect("metadata changes must not be mistaken for stale credentials");

            let stored = load_accounts_for(variant);
            assert_eq!(stored.accounts[0].name, "New name");
            assert_eq!(stored.accounts[0].remark.as_deref(), Some("new remark"));
            assert_eq!(
                stored.device_bindings.get("u-meta").map(String::as_str),
                Some("dev-bound")
            );
        });
    }

    /// A genuinely stale credential must still fail closed.
    #[test]
    fn snapshot_save_rejects_stale_credentials() {
        with_temp_home(|| {
            let variant = TraeVariant::TraeWork;
            let mut initial = load_accounts_for(variant);
            initial.accounts.push(raw("u-creds", "Stable name"));
            initial
                .device_bindings
                .insert("u-creds".into(), "dev-bound".into());
            save_accounts_for(variant, &initial).expect("seed account");

            let mut stale = load_accounts_for(variant);
            // Credential rotations are incremental writes in production; the
            // complete-snapshot API intentionally cannot advance a binding itself.
            mutate_accounts_for(variant, |newer| {
                if let Some(account) = newer
                    .accounts
                    .iter_mut()
                    .find(|account| resolve_user_id(account) == "u-creds")
                {
                    account.jwt = "jwt-newer".into();
                }
                Ok(())
            })
            .expect("write newer credential snapshot");

            stale.accounts[0].jwt = "jwt-stale".into();
            assert!(save_accounts_for(variant, &stale).is_err());
            assert_eq!(load_accounts_for(variant).accounts[0].jwt, "jwt-newer");
        });
    }
    /// 有既有绑定但取不到设备身份时必须拒绝导入，不能把无法验证的凭据覆盖到绑定账号。
    #[cfg(windows)]
    #[test]
    fn import_local_for_rejects_existing_binding_when_device_identity_is_missing() {
        let env = crate::modules::trae::test_support::TempEnv::empty();
        // 有登录态，但**一条 `icube-dc` 都没有**（客户端从未注册设备身份）。
        let grid = work_grid_with_devices(&env, &[(true, true, true), (false, false, false)], &[]);
        let uid = grid.cells[0].user_id.clone();

        let mut file = load_accounts_for(TraeVariant::TraeWork);
        file.device_bindings.insert(uid.clone(), "dev-old".into());
        save_accounts_for(TraeVariant::TraeWork, &file).expect("造绑定");

        assert!(
            import_local_for(TraeVariant::TraeWork).is_err(),
            "有既有设备绑定但无法读取本机身份时必须拒绝覆盖"
        );

        assert_eq!(
            bound_device_id(TraeVariant::TraeWork, &uid).as_deref(),
            Some("dev-old"),
            "拒绝导入时必须保留既有绑定"
        );
        assert!(load_accounts_for(TraeVariant::TraeWork).accounts.is_empty());
    }

    /// ★【T13-4 ④】`refresh_jwt_for` 的设备身份来自**账号绑定**（唯一取值点 [`bound_device_id`]）。
    ///
    /// 「读到的值确实被传下去」由签名保证：`exchange_token_for` 必须收第三个实参，
    /// 少传一个就编不过 —— 所以这里钉的是**值的来源**，不是传参动作本身。
    #[test]
    fn refresh_reads_the_account_device_binding() {
        with_temp_home(|| {
            let variant = TraeVariant::TraeWork;
            assert_eq!(bound_device_id(variant, "u1"), None, "无绑定时必须是 None");

            let mut file = load_accounts_for(variant);
            file.device_bindings.insert("u1".into(), "dev-1".into());
            save_accounts_for(variant, &file).expect("写绑定");

            assert_eq!(bound_device_id(variant, "u1").as_deref(), Some("dev-1"));
            // 变体分家：另一条线读不到这条绑定。
            assert_eq!(
                bound_device_id(TraeVariant::Global, "u1"),
                None,
                "绑定必须按变体分家"
            );
        });
    }

    /// ★【T13-4 ②】绑定生效时取的是**绑定那台设备**的凭证，且**与活跃度无关**：
    /// 活跃目录翻转后仍取同一台。
    ///
    /// 判据用 `source_app`（凭证来自哪个候选目录）而不是私钥字节 ——
    /// 合成 fixture 里各目录的设备信封共用同一份测试私钥，比不出差别。
    #[cfg(windows)]
    #[test]
    fn refresh_credential_follows_the_binding_across_an_activity_flip() {
        use crate::modules::trae::icube::test_support as fixtures;
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        // 两个候选都注册了设备身份，各给不同 deviceId；首位活跃。
        let cells = fixtures::write_device_entries_grid(
            &env.appdata(),
            variant,
            &[(true, true), (true, false)],
        );
        let (bound_id, bound_name, bound_dir) = &cells[1];
        let (other_id, other_name, other_dir) = &cells[0];
        assert_ne!(bound_id, other_id, "前置：两台设备必须是不同的 id");

        let secret = resolve_refresh_secret(variant, Some(bound_id)).expect("绑定的设备必须能找到");
        assert_eq!(secret.credential.device_id.as_str(), bound_id.as_str());
        // ★ 身份与私钥必须来自**同一条条目**（DeviceInfo 与 DeviceProof 不能跨设备）。
        assert_eq!(secret.identity.device_id.as_str(), bound_id.as_str());
        assert_eq!(
            secret.credential.source_app.as_str(),
            *bound_name,
            "必须取**绑定**那台设备的私钥"
        );

        // 翻转活跃度：把**绑定那台**（次位）钉旧、把首位钉新。
        let storage =
            |dir: &std::path::Path| dir.join("User").join("globalStorage").join("storage.json");
        fixtures::pin_activity(&storage(other_dir), 0);
        fixtures::pin_activity(&storage(bound_dir), 24);

        // 先证明翻转**真的生效**，否则下面那条断言是空的（「碰巧一致」= 假绿）。
        let fallback = resolve_refresh_secret(variant, None).expect("无绑定回落时也应能取到凭证");
        assert_eq!(
            fallback.credential.source_app.as_str(),
            *other_name,
            "前置：活跃度翻转未生效，下一条断言就没有意义"
        );

        let still = resolve_refresh_secret(variant, Some(bound_id)).expect("仍应能找到");
        assert_eq!(
            still.credential.source_app.as_str(),
            *bound_name,
            "活跃目录翻转后，绑定仍必须指向**来源设备**"
        );
        assert_ne!(still.credential.source_app, fallback.credential.source_app);
    }

    /// ★【T13-4 ③ / ⑤】无绑定（旧账号）⇒ 回落「当前目录的那一条」，**且必须留痕**。
    ///
    /// 留痕不是装饰：这条路径拿到的私钥可能与账号当初用的那台不一致，
    /// 出问题时（20403/20405）必须能从日志里看出「这次是猜的」。
    #[cfg(windows)]
    #[test]
    fn refresh_credential_falls_back_and_leaves_a_trace_when_binding_is_absent() {
        use crate::modules::trae::icube::test_support as fixtures;
        let env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let cells = fixtures::write_device_entries_grid(
            &env.appdata(),
            variant,
            &[(true, true), (true, false)],
        );
        let (_, active_name, _) = &cells[0];

        let secret = resolve_refresh_secret(variant, None).expect("有设备身份，应能取到");
        assert_eq!(
            secret.credential.source_app.as_str(),
            *active_name,
            "无绑定应回落**当前目录**那一条"
        );

        let log = std::fs::read_to_string(paths::checkin_log_file_for(variant))
            .expect("回落必须写一条留痕日志");
        assert!(log.contains("回落"), "日志必须写明「回落」：{log}");
    }

    /// ★【T13-4 ⑦ / I-2】删账号必须一并删绑定，且**另一 uid 的绑定不受影响**。
    #[test]
    fn delete_account_removes_device_binding() {
        with_temp_home(|| {
            let variant = TraeVariant::TraeWork;
            let mut file = load_accounts_for(variant);
            file.accounts.push(raw("u1", "一号"));
            file.accounts.push(raw("u2", "二号"));
            file.device_bindings.insert("u1".into(), "dev-1".into());
            file.device_bindings.insert("u2".into(), "dev-2".into());
            save_accounts_for(variant, &file).expect("造绑定");

            delete_for(variant, "u1", false).expect("删除应成功");

            let after = load_accounts_for(variant);
            assert!(
                !after.device_bindings.contains_key("u1"),
                "被删账号的绑定必须一并删除，否则 uid 被复用时拿旧设备的私钥去签名"
            );
            assert_eq!(
                after.device_bindings.get("u2").map(String::as_str),
                Some("dev-2"),
                "另一 uid 的绑定不得受影响"
            );
        });
    }

    /// ★【T13-4 ⑧ / I-3】换 JWT 导致 uid 变化时，旧 uid 的绑定被删除、新 uid **无绑定**；
    /// uid 未变时绑定保留。
    #[test]
    fn update_for_clears_binding_when_uid_changes() {
        with_temp_home(|| {
            let variant = TraeVariant::TraeWork;
            let mut file = load_accounts_for(variant);
            file.accounts.push(raw("old-uid", "旧号"));
            file.device_bindings
                .insert("old-uid".into(), "dev-old".into());
            save_accounts_for(variant, &file).expect("造绑定");

            // ① uid 未变（只改名）⇒ 绑定必须保留。
            update_for(variant, "old-uid", Some("改名".into()), None).expect("改名应成功");
            assert_eq!(
                bound_device_id(variant, "old-uid").as_deref(),
                Some("dev-old"),
                "uid 未变时绑定不得被清掉"
            );

            // ② 换 JWT ⇒ uid 变化 ⇒ 旧绑定删除、新 uid 不继承。
            update_for(variant, "old-uid", None, Some(make_jwt("new-uid"))).expect("换 JWT 应成功");
            assert_eq!(
                bound_device_id(variant, "old-uid"),
                None,
                "旧 uid 的绑定属于旧账号，必须删除"
            );
            assert_eq!(
                bound_device_id(variant, "new-uid"),
                None,
                "旧设备的私钥对新账号本就不适用，不得搬过去"
            );
            assert!(
                find_for(variant, "new-uid").is_some(),
                "账号应已改挂到新 uid"
            );
        });
    }

    /// ★【T13-4 ⑨】同一 uid 在两条产品线各绑不同设备，**互不污染**。
    #[test]
    fn same_uid_binds_independently_per_variant() {
        with_temp_home(|| {
            let mut work = load_accounts_for(TraeVariant::TraeWork);
            work.device_bindings
                .insert("same-uid".into(), "dev-work".into());
            save_accounts_for(TraeVariant::TraeWork, &work).expect("写 TraeWork 绑定");

            let mut cn = load_accounts_for(TraeVariant::Global);
            cn.device_bindings
                .insert("same-uid".into(), "dev-cn".into());
            save_accounts_for(TraeVariant::Global, &cn).expect("写 Trae 绑定");

            assert_eq!(
                bound_device_id(TraeVariant::TraeWork, "same-uid").as_deref(),
                Some("dev-work")
            );
            assert_eq!(
                bound_device_id(TraeVariant::Global, "same-uid").as_deref(),
                Some("dev-cn")
            );

            // 只清一条线，另一条不得受影响。
            mutate_accounts_for(TraeVariant::TraeWork, |work| {
                work.device_bindings.remove("same-uid");
                Ok(())
            })
            .expect("清 TraeWork 绑定");

            assert_eq!(bound_device_id(TraeVariant::TraeWork, "same-uid"), None);
            assert_eq!(
                bound_device_id(TraeVariant::Global, "same-uid").as_deref(),
                Some("dev-cn"),
                "另一条产品线的绑定不得被污染"
            );
        });
    }

    /// ★【P5 §2.7】软删除把账号记录 + 设备绑定 + 分组关系**移入**回收站；恢复**无损**还原。
    ///
    /// 可证伪性：若 `trash_for_region` 只搬账号记录（丢掉绑定 / 分组），恢复后
    /// `bound_device_id` / `membership` 会空 ⇒ 第二、三条恢复断言红；若恢复不写回 live
    /// （只在回收站内挪动），`find_for` 会 `None` ⇒ 第一条恢复断言红。
    #[test]
    fn soft_delete_moves_account_device_and_group_into_trash_and_restores_losslessly() {
        with_temp_home(|| {
            let region = TraeRegion::Cn;
            let variant = TraeVariant::TraeWork;
            let mut file = load_accounts_for_region(region);
            file.accounts.push(raw("u1", "一号"));
            file.device_bindings.insert("u1".into(), "dev-1".into());
            save_accounts_for_region(region, &file).expect("造账号 + 绑定");

            let groups_path = paths::groups_file_for_region(region);
            let mut groups: GroupsFile = store::read_json(&groups_path);
            groups.membership.insert("u1".into(), "g-1".into());
            store::write_json(&groups_path, &groups).expect("造分组关系");

            trash_for_region(region, "u1").expect("软删除应成功");

            // live 侧三项全部消失（但只是「移走」，并未销毁）。
            assert!(find_for(variant, "u1").is_none(), "live 账号库必须不再有它");
            assert_eq!(bound_device_id(variant, "u1"), None, "绑定必须离开 live");
            let groups: GroupsFile = store::read_json(&groups_path);
            assert!(
                !groups.membership.contains_key("u1"),
                "分组关系必须离开 live"
            );

            // 回收站侧三项齐全，且带 30 天到期时间。
            let trash = load_trash_for_region(region);
            assert_eq!(trash.len(), 1, "回收站应恰有一条");
            assert_eq!(
                trash[0].device_id.as_deref(),
                Some("dev-1"),
                "设备绑定必须移入回收站（否则恢复后拿不到旧设备私钥）"
            );
            assert_eq!(
                trash[0].group_id.as_deref(),
                Some("g-1"),
                "分组关系必须移入回收站"
            );
            assert_eq!(trash[0].origin_scope, scope_of_trae_region(region));
            assert!(
                trash[0].expires_at > trash[0].deleted_at,
                "必须带 30 天留存到期时间"
            );

            restore_for_region(region, "u1").expect("恢复应成功");

            let restored = find_for(variant, "u1").expect("恢复后 live 必须重新出现");
            assert_eq!(restored.name, "一号", "记录必须原样还原");
            assert_eq!(
                bound_device_id(variant, "u1").as_deref(),
                Some("dev-1"),
                "绑定必须还原"
            );
            let groups: GroupsFile = store::read_json(&groups_path);
            assert_eq!(
                groups.membership.get("u1").map(String::as_str),
                Some("g-1"),
                "分组关系必须还原"
            );
            assert!(
                load_trash_for_region(region).is_empty(),
                "恢复后回收站必须清空该条"
            );
        });
    }

    /// ★【P5 §2.7】purge 是**唯一不可逆步**：删回收站条目 + 销毁该区域**每一个**快照池的目录。
    ///
    /// issue #28 之后每个区域只剩一条程序位（合并版池），但**历史池目录仍在磁盘上**
    /// （迁移是幂等的、尽力而为的）。故这里造两份：合并版池 + CN 的历史池（`profiles`）。
    ///
    /// 可证伪性：若 purge 只删回收站条目、不删快照 ⇒ 快照断言红（「删了账号，登录态还在」）；
    /// 若又退回「只删当前变体那一个目录」⇒ 历史池那条断言红。
    #[test]
    fn purge_removes_trash_entry_and_all_program_snapshots() {
        with_temp_home(|| {
            let region = TraeRegion::Cn;
            let mut file = load_accounts_for_region(region);
            file.accounts.push(raw("u1", "一号"));
            save_accounts_for_region(region, &file).expect("造账号");
            trash_for_region(region, "u1").expect("软删除");

            // 当前池（合并版）与历史池（CN 的 `profiles`，收敛前 TraeWork 的位置）。
            let merged_snap = paths::profiles_dir_for_program(region, TraeProgram::Trae).join("u1");
            let legacy_snap =
                paths::profiles_dir_for_program(region, TraeProgram::TraeWork).join("u1");
            std::fs::create_dir_all(&merged_snap).expect("造合并版快照");
            std::fs::create_dir_all(&legacy_snap).expect("造历史池快照");

            purge_for_region(region, "u1").expect("永久删除应成功");

            assert!(
                load_trash_for_region(region).is_empty(),
                "回收站条目必须被销毁"
            );
            assert!(!merged_snap.exists(), "合并版池的快照必须被销毁");
            assert!(
                !legacy_snap.exists(),
                "历史池的快照也必须被销毁（issue #28：按区域枚举全部池）"
            );
        });
    }

    /// ★【P5 §2.7】留存策略：过期清理 + 上限裁剪（先到先出）。纯函数，可无文件系统验证。
    #[test]
    fn sweep_trash_enforces_retention_window_and_cap() {
        let now = 1_700_000_000_000_i64;
        let entry = |deleted_at: i64| TrashEntry {
            account: raw("u", "n"),
            deleted_at,
            expires_at: deleted_at + TRASH_RETENTION_MS,
            origin_scope: scope_of_trae_region(TraeRegion::Cn),
            device_id: None,
            group_id: None,
        };

        // ① 超过 30 天必须清掉，未过期保留。
        let mut entries = vec![
            entry(now - TRASH_RETENTION_MS - 1), // 已过期
            entry(now - 1_000),                  // 未过期
        ];
        assert_eq!(
            sweep_trash_entries(&mut entries, now),
            1,
            "应只清掉过期那条"
        );
        assert_eq!(entries.len(), 1);
        assert!(entries[0].expires_at > now, "保留的必须是未过期条目");

        // ② 超过上限 ⇒ 裁最旧的（先到先出）。
        let total = TRASH_MAX_ENTRIES as i64 + 5;
        let mut many: Vec<TrashEntry> = (0..total).map(|i| entry(now - (total - i))).collect();
        assert_eq!(sweep_trash_entries(&mut many, now), 5, "应裁掉超出的 5 条");
        assert_eq!(many.len(), TRASH_MAX_ENTRIES, "必须裁到上限");
        assert!(
            many.iter()
                .all(|e| e.deleted_at >= now - TRASH_MAX_ENTRIES as i64),
            "保留的必须是较新的（先到先出）"
        );
    }

    /// ★【P5 §2.7】软删除 / 恢复 / 永久删除对**不存在**的 uid 必须报错（**不静默成功**）。
    ///
    /// 可证伪性：若任一函数在找不到目标时静默返回 `Ok`，对应断言红 —— 这正是「批量删除
    /// 移 0 条却报成功」这类缺陷的防线。
    #[test]
    fn trash_restore_purge_error_on_unknown_uid() {
        with_temp_home(|| {
            let region = TraeRegion::Cn;
            assert!(
                trash_for_region(region, "ghost").is_err(),
                "软删除不存在的账号必须报错"
            );
            assert!(
                delete_for(TraeVariant::TraeWork, "ghost", false).is_err(),
                "删除不存在的账号必须报错，不得静默成功"
            );
            assert!(
                restore_for_region(region, "ghost").is_err(),
                "恢复不存在的条目必须报错"
            );
            assert!(
                purge_for_region(region, "ghost").is_err(),
                "永久删除不存在的条目必须报错"
            );
        });
    }

    /// ★ issue #314：槽位快照比账号库新时，必须把新 JWT / refresh_token 回写账号库；
    /// 只看同一 uid，且只升不降。
    #[cfg(windows)]
    #[test]
    fn reconcile_from_snapshot_upgrades_only_same_uid_and_newer_generation() {
        let _env = crate::modules::trae::test_support::TempEnv::empty();
        let variant = TraeVariant::TraeWork;
        let now = chrono::Utc::now().timestamp();
        let exp_old = now + 3600;
        let exp_new = now + 86_400 * 3;

        // 账号库：旧代次 + 需要保留的备注。
        let mut file = AccountsFile::default();
        file.accounts.push(RawAccount {
            name: "A".into(),
            user_id: Some("u-a".into()),
            jwt: icube::test_support::bare_jwt("u-a", exp_old),
            refresh_token: Some("rt-old-a".into()),
            added_at: None,
            updated_at: None,
            remark: Some("保留我".into()),
        });
        file.accounts.push(RawAccount {
            name: "B".into(),
            user_id: Some("u-b".into()),
            jwt: icube::test_support::bare_jwt("u-b", exp_old),
            refresh_token: Some("rt-old-b".into()),
            added_at: None,
            updated_at: None,
            remark: None,
        });
        save_accounts_for(variant, &file).unwrap();

        // 槽位 A：客户端自行轮换出的更新代次。
        let write_slot = |uid: &str, envelope_uid: &str, exp: i64| {
            let slot = paths::profiles_dir_for(variant).join(uid);
            let dir = slot.join("User").join("globalStorage");
            std::fs::create_dir_all(&dir).unwrap();
            let storage = json!({
                icube::CLOUDIDE_KEY: icube::test_support::synthetic_cloudide_envelope(envelope_uid, exp),
            });
            std::fs::write(
                dir.join("storage.json"),
                serde_json::to_vec(&storage).unwrap(),
            )
            .unwrap();
        };
        write_slot("u-a", "u-a", exp_new);
        // 槽位 B 里装的是别人的信封（脏槽位）⇒ 绝不能串号写进 B。
        write_slot("u-b", "u-other", exp_new);

        let updated = reconcile_from_snapshot_for(variant, "u-a")
            .expect("reconcile 应成功")
            .expect("更新代次应回写");
        assert_eq!(updated.jwt, icube::test_support::bare_jwt("u-a", exp_new));
        assert_eq!(updated.refresh_token.as_deref(), Some("rt-u-a"));
        assert_eq!(updated.remark.as_deref(), Some("保留我"));
        let stored_a = find_for(variant, "u-a").expect("账号 A 仍在库中");
        assert_eq!(stored_a.jwt, icube::test_support::bare_jwt("u-a", exp_new));
        assert_eq!(stored_a.refresh_token.as_deref(), Some("rt-u-a"));

        // 再跑一次：不是更新代次 ⇒ 不回写。
        assert!(
            reconcile_from_snapshot_for(variant, "u-a")
                .expect("reconcile 应成功")
                .is_none(),
            "同代次不得重复改写账号库"
        );
        // uid 不匹配的槽位必须不动账号 B。
        assert!(
            reconcile_from_snapshot_for(variant, "u-b")
                .expect("reconcile 应成功")
                .is_none(),
            "槽位信封 uid 不匹配时绝不能回写"
        );
        let stored_b = find_for(variant, "u-b").expect("账号 B 仍在库中");
        assert_eq!(stored_b.jwt, icube::test_support::bare_jwt("u-b", exp_old));
        assert_eq!(stored_b.refresh_token.as_deref(), Some("rt-old-b"));
    }
}
