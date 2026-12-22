//! A4-07 从 session.rs 纯搬移的子模块（list 域）。
//! 父模块 session/mod.rs 通过 pub use list::* 重导出，crate::modules::session::Foo 路径不变。
use super::*;

/// 打开数据库并设置 busy_timeout（对照 Python `sqlite3.connect(timeout=5)`）。
pub(crate) fn open_db(path: &Path, read_only: bool) -> Option<Connection> {
    let conn = if read_only {
        Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?
    } else {
        Connection::open(path).ok()?
    };
    let _ = conn.busy_timeout(Duration::from_secs(5));
    Some(conn)
}

/// 客户端会话数据目录（CN `.workbuddy` / Global `.workbuddy-ai`）。
pub fn session_data_dir(region: Region) -> PathBuf {
    let name = match region {
        Region::Cn => ".workbuddy",
        Region::Global => ".workbuddy-ai",
    };
    home_dir().join(name)
}

/// CN 会话数据库路径。
pub fn workbuddy_db_path() -> PathBuf {
    workbuddy_db_path_for(Region::Cn)
}

/// 按 region 会话数据库路径。
pub fn workbuddy_db_path_for(region: Region) -> PathBuf {
    session_data_dir(region).join("workbuddy.db")
}

/// CN 会话边车映射数据库路径（旧签名，仅供单测使用）。
#[cfg(test)]
pub(super) fn edge_sync_db_path() -> PathBuf {
    edge_sync_db_path_for(Region::Cn)
}

/// 边车映射库的文件名前缀 / 后缀（`edge-sync-mapping-v{N}.db`）。
pub(super) const EDGE_SYNC_DB_PREFIX: &str = "edge-sync-mapping-v";
pub(super) const EDGE_SYNC_DB_SUFFIX: &str = ".db";

/// 老客户端用的档位名：一个都不存在时回落到它（保持历史行为）。
pub(super) const EDGE_SYNC_DB_LEGACY: &str = "edge-sync-mapping-v2.db";

/// region 会话边车映射数据库路径。
///
/// # 为什么要**动态发现档位号**（2026-09-24 真机实测）
///
/// 客户端把该库的档位号一路往上搬：真机上 `~/.workbuddy/` 只剩 **v4**（v2 已迁走），
/// `~/.workbuddy-ai/` 同时留着 **v3 与 v4**（v3 的 WAL 停在 09-23 19:24，v4 的一直在写）。
/// 写死 v2 的后果**不是报错**而是**静默**：`insert_edge_sync_mapping` 会新建一个空的
/// v2 库、找不到 `edge_sync_mapping` 表、返回 `false` ⇒ 每次会话复制都提示
/// 「云端映射注册失败」。
///
/// # 取法：**档位号最大**的那个已存在的库
///
/// - 只有 v4 ⇒ v4（真机国内版的形态）；
/// - v3 与 v4 并存 ⇒ **v4**（v3 是上一代、客户端已不再读它；写进去等于没写）；
/// - 只有 v2 ⇒ v2（老客户端）；
/// - 一个都没有 ⇒ 回落 v2（历史默认；客户端不存在时建哪个都是空的）。
///
/// ⚠️ 刻意**不**用「最低档位优先」：那会在 v3/v4 并存的机器上选中已经没人读的 v3，
/// 把「静默失效」换个地方重演。也不写死 v4：档位号还会继续涨。
pub(super) fn edge_sync_db_path_for(region: Region) -> PathBuf {
    let dir = session_data_dir(region);
    match latest_edge_sync_db_version(&dir) {
        Some(version) => dir.join(format!(
            "{EDGE_SYNC_DB_PREFIX}{version}{EDGE_SYNC_DB_SUFFIX}"
        )),
        None => dir.join(EDGE_SYNC_DB_LEGACY),
    }
}

/// 扫目录取 `edge-sync-mapping-v{N}.db` 里**最大**的 N；一个都没有返回 `None`。
///
/// 只认 `.db` 本体：`-shm` / `-wal` 是 SQLite 的边车文件，不参与选档
/// （`edge-sync-mapping-v3.db-wal` 的 `strip_suffix(".db")` 天然失败，自动排除）。
pub(super) fn latest_edge_sync_db_version(dir: &Path) -> Option<u32> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let name = entry.file_name();
            let version = name
                .to_str()?
                .strip_prefix(EDGE_SYNC_DB_PREFIX)?
                .strip_suffix(EDGE_SYNC_DB_SUFFIX)?;
            version.parse::<u32>().ok()
        })
        .max()
}

/// 当前认证账号的 uid（CN 认证文件 account.uid）。
pub fn current_user_uid() -> Option<String> {
    current_user_uid_for(Region::Cn)
}

/// 按 region 当前认证账号的 uid（认证文件 account.uid）。
pub fn current_user_uid_for(region: Region) -> Option<String> {
    let auth = auth_file::read_auth_file_for(region)?;
    auth.get("account")
        .and_then(|a| a.get("uid"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

pub(super) fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [name],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0)
        == 1
}

pub(super) fn column_exists(conn: &Connection, table: &str, column: &str) -> bool {
    let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info({table})")) else {
        return false;
    };
    let Ok(iter) = stmt.query_map([], |row| row.get::<_, String>(1)) else {
        return false;
    };
    let names: Vec<String> = iter.flatten().collect();
    names.iter().any(|name| name == column)
}

pub(super) fn nonempty_text(value: Option<String>) -> Option<String> {
    value
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// WorkBuddy 侧栏展示名：优先 custom_title（用户改名 / 定时任务名），否则 title。
pub(super) fn session_display_title(title: Option<String>, custom_title: Option<String>) -> String {
    nonempty_text(custom_title)
        .or_else(|| nonempty_text(title))
        .unwrap_or_else(|| "(无标题)".to_string())
}

/// Claw 是账号绑定的 IM 渠道工作区，复制会话行不够，目标账号也用不了。
pub(super) fn is_claw_workspace(cwd: &str) -> bool {
    cwd.trim()
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case("claw"))
}

/// 列出某账号未删除的会话（CN；workbuddy.db sessions 表，db 为准）。
///
/// `title` 为 WorkBuddy 侧栏同款展示名；`isPlayground` 对应侧栏「任务」，
/// 其余按 `cwd` 最后一段归入「空间」。
pub fn list_sessions_for_user(uid: &str) -> Value {
    list_sessions_for_user_for(Region::Cn, uid)
}

/// 按 region 列出某账号未删除的会话。
///
/// 归属匹配见 `USER_SCOPE_STRICT` / `USER_SCOPE_WIDENED`：当前账号的行**并上**「空归属」行，
/// 避免客户端把 `user_id` 落成空串时被误判成「账号无会话」。
pub fn list_sessions_for_user_for(region: Region, uid: &str) -> Value {
    let db = workbuddy_db_path_for(region);
    if !db.is_file() {
        return json!([]);
    }
    let Some(conn) = open_db(&db, true) else {
        return json!([]);
    };
    if !table_exists(&conn, "sessions") {
        return json!([]);
    }
    let has_custom = column_exists(&conn, "sessions", "custom_title");
    let has_playground = column_exists(&conn, "sessions", "is_playground");
    let columns = match (has_custom, has_playground) {
        (true, true) => "id, cwd, title, custom_title, updated_at, is_playground",
        (true, false) => "id, cwd, title, custom_title, updated_at, 0",
        (false, true) => "id, cwd, title, NULL, updated_at, is_playground",
        (false, false) => "id, cwd, title, NULL, updated_at, 0",
    };
    // ★ `hasHistory` 需要「这份会话有没有 jsonl 正文」。`projects/` 的两层目录**只扫一次**
    //   （[`build_projects_index_for`]），之后每行只是一次 HashMap 查询。
    //   ⚠️ 旧实现对**每一行**调 [`find_project_jsonl_for`]（每次重扫两层目录）—— 真机
    //   Global 分区 12k 行 × 22 个工作区目录 ≈ 27 万次 syscall，是「会话页加载很久」的
    //   第二大来源。索引只建一次成本极低（22 次 `read_dir`）。
    let projects = build_projects_index_for(region);

    // 归属匹配 = 严格命中当前账号的行 **∪** 「空归属」行（见 `USER_SCOPE_*`）。
    // 取并集而不是「严格为空才放宽」：后者在「既有当前账号的会话、又有旧空归属行」的库里
    // 仍然看不到旧会话（用户现场：索引恢复后切换弹窗里依然列不出来）。
    let mut sessions = query_session_rows(&conn, columns, USER_SCOPE_STRICT, uid, &projects);
    if !uid.is_empty() {
        for s in query_session_rows(&conn, columns, USER_SCOPE_WIDENED, uid, &projects) {
            if !sessions.iter().any(|e| e.get("id") == s.get("id")) {
                sessions.push(s);
            }
        }
        // 两段各自按 updatedAt 倒序，合并后需重排，保持「最近活动在前」。
        sessions.sort_by(|a, b| {
            let ka = a.get("updatedAt").and_then(Value::as_i64).unwrap_or(0);
            let kb = b.get("updatedAt").and_then(Value::as_i64).unwrap_or(0);
            kb.cmp(&ka)
        });
    }
    json!(sessions)
}

/// `sessions.user_id` 的归属过滤：`STRICT` 命中当前账号，`WIDENED` 额外纳入「空归属」行。
///
/// **为什么要纳入空归属行**：实测（2026-09-23，本机 18:47 的 Global 库备份）**116 条会话的
/// `user_id` 全是空字符串** —— 这是客户端某些版本 / 迁移后的落库形态，不是损坏，也**不该**
/// 被当成「账号没有会话」。严格过滤会让 UI 静默退化成「账号暂无会话」并**禁用复制**
/// （用户现场报障：切换账号时无法复制会话）。
///
/// 取并集（而非「严格命中 0 行才放宽」）：库里同时存在当前账号的行与旧空归属行时，
/// 旧会话同样必须列得出来。
///
/// 边界：**只纳入 `NULL` / 空串**（本机这份库里「没人认领」的行），**不会**把别的非空 uid
/// 的会话列出来（负向对照见 `list_sessions_does_not_widen_to_other_accounts`）；
/// 当前 uid 为空串时不做合并（两段会完全重叠）。
pub(super) const USER_SCOPE_STRICT: &str = "user_id = ?1";
pub(super) const USER_SCOPE_WIDENED: &str = "(user_id = ?1 OR user_id IS NULL OR user_id = '')";

/// 会话主文件字节数：元数据缺失 / 非普通文件时给 0（纯函数，便于单测）。
pub(super) fn session_file_size(meta: Option<std::fs::Metadata>) -> u64 {
    meta.filter(|m| m.is_file()).map(|m| m.len()).unwrap_or(0)
}

/// 按给定归属范围查会话行并映射成前端结构；任何一步失败都返回空表（**绝不报错**，
/// 让上层能继续走降级扫描）。
///
/// `projects` = `cid → jsonl 路径` 索引（[`build_projects_index_for`]，调用方**建一次**）。
/// ⚠️ 不在这里自己扫目录：这个函数按行调用，内部扫目录就是 O(行数 × 工作区数)。
pub(super) fn query_session_rows(
    conn: &Connection,
    columns: &str,
    scope: &str,
    uid: &str,
    projects: &HashMap<String, PathBuf>,
) -> Vec<Value> {
    let sql = format!(
        "SELECT {columns} FROM sessions WHERE {scope} AND deleted_at IS NULL \
         ORDER BY updated_at DESC"
    );
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([uid], |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<i64>>(4)?,
            row.get::<_, Option<i64>>(5)?,
        ))
    }) else {
        return Vec::new();
    };

    let mut sessions: Vec<Value> = Vec::new();
    for r in rows.flatten() {
        let (cid, cwd, title, custom_title, updated_at, is_playground) = r;
        let cid = cid.unwrap_or_default();
        let cwd = cwd.unwrap_or_default();
        if is_claw_workspace(&cwd) {
            continue;
        }
        // sizeBytes：主会话 jsonl 文件字节数（projects 索引里的路径）；读不到给 0，绝不报错。
        let size_bytes = session_file_size(
            projects
                .get(&cid)
                .and_then(|path| std::fs::metadata(path).ok()),
        );
        sessions.push(json!({
            "id": cid,
            "title": session_display_title(title, custom_title),
            "cwd": cwd,
            "updatedAt": updated_at.unwrap_or(0),
            "hasHistory": projects.contains_key(&cid),
            "sizeBytes": size_bytes,
            "isPlayground": is_playground.unwrap_or(0) != 0,
        }));
    }
    sessions
}

/// 按 region 列出某账号未删除的会话，db 不可读 / 为空时降级扫描 projects 目录。
///
/// 返回结构（与 `list_sessions_for_user_for` 不同的、更结构化的形态）：
///   {
///     "sessions": [...],
///     "source": "db" | "scan" | "empty" | "no-dir",
///     "warning"?: "..." // source != "db" 时给出
///   }
///
/// `source == "no-dir"` 表示**数据目录里根本没有会话数据**（`workbuddy.db` 与 `projects/` 都不存在）
/// —— 典型成因是客户端刚被重装 / 重置（2026-09-23 现场：整个 `~/.workbuddy` 被重建为空）。
/// 它必须与「账号确实没有会话」区分开：后者报成前者会**误导用户**（UI 会显示「当前账号暂无会话」，
/// 而真实原因是数据目录空了）。
///
/// 命令层（`commands.rs::list_sessions`、`api.rs::api_sessions`）直接透传给前端；
/// 旧 `list_sessions_for_user_for` 保持纯数组形态、继续给单测和只关心 session 数组
/// 的调用方使用，避免一处改动牵动全栈。
///
/// 优先级：db 读到非空 → "db"；db 读到空但 projects 有 jsonl → "scan"；
/// 两者都空且数据目录存在 → "empty"；数据目录里连 db / projects 都没有 → "no-dir"。
/// **绝不让 UI 把「db 损坏」误显示成「账号无会话」**。
pub fn list_sessions_with_fallback_for(region: Region, uid: &str) -> Value {
    let from_db = list_sessions_for_user_for(region, uid);
    let db_count = from_db.as_array().map(|a| a.len()).unwrap_or(0);
    if db_count > 0 {
        return json!({
            "sessions": from_db,
            "source": "db",
        });
    }
    let scanned = scan_sessions_from_jsonl_for(region);
    if !scanned.is_empty() {
        return json!({
            "sessions": scanned,
            "source": "scan",
            "warning": "数据库索引不可读，已从会话文件扫描；元数据可能不完整（如 customTitle / 任务/空间归属）",
        });
    }
    if !data_dir_has_session_data(region) {
        return json!({
            "sessions": [],
            "source": "no-dir",
        });
    }
    json!({
        "sessions": [],
        "source": "empty",
    })
}

/// 数据目录里是否存在任何会话数据载体（`workbuddy.db` 或 `projects/`）。
///
/// 两者皆无 ⇒ 客户端的会话数据不在本机（重装 / 重置 / 从未登录过），
/// 与「账号在这份库里没有会话」是两回事，必须让 UI 分辨得出。
pub(super) fn data_dir_has_session_data(region: Region) -> bool {
    workbuddy_db_path_for(region).is_file() || session_data_dir(region).join("projects").is_dir()
}

/// 按 region 在 `{data_dir}/projects/{workspace}/{cid}.jsonl` 定位会话正文。
pub(super) fn find_project_jsonl_for(region: Region, cid: &str) -> Option<PathBuf> {
    find_project_jsonl_in(&session_data_dir(region).join("projects"), cid)
}

/// [`find_project_jsonl_for`] 的**可重定向**版本（根目录由调用方给 ⇒ 单测不碰真实 home）。
pub(super) fn find_project_jsonl_in(projects: &Path, cid: &str) -> Option<PathBuf> {
    if !projects.is_dir() {
        return None;
    }
    let direct = projects.join(format!("{cid}.jsonl"));
    if direct.is_file() {
        return Some(direct);
    }
    for entry in std::fs::read_dir(projects).ok()?.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let p = entry.path().join(format!("{cid}.jsonl"));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// 一次 `read_dir` 建出 `cid → jsonl 路径` 索引（**批量复制的 phase A/B 共用**）。
///
/// ## 为什么批量必须建索引
///
/// [`find_project_jsonl_for`] 每次调用都要把 `projects/` 的两层目录**重新扫一遍**
/// （直立在先、逐子目录兜底）。单次成本不大，但批量复制对**每个会话**都要找正文 ——
/// N 个会话就是 N 遍全目录扫描；真机 `projects/` 有几百个工作区目录时，
/// 这部分纯 syscall 开销随 N 线性叠上来。索引只建一次，之后全是 HashMap 查询。
///
/// 布局语义与 [`find_project_jsonl_for`] **逐条对齐**（改一处必须同步另一处）：
/// - 只收 `.jsonl`（`.file-rollback.ndjson` / `.meta.json` / 子代理文件不参与）；
/// - **直立在先**：`projects/{cid}.jsonl` 与子目录里的同名文件并存时，直立赢；
/// - 子目录兜底：`projects/{workspace}/{cid}.jsonl`。
pub(crate) fn build_projects_index_for(region: Region) -> HashMap<String, PathBuf> {
    build_projects_index_in(&session_data_dir(region).join("projects"))
}

/// [`build_projects_index_for`] 的**可重定向**版本（根目录由调用方给 ⇒ 单测不碰真实 home）。
pub(super) fn build_projects_index_in(projects: &Path) -> HashMap<String, PathBuf> {
    let mut index: HashMap<String, PathBuf> = HashMap::new();
    let Ok(entries) = std::fs::read_dir(projects) else {
        return index;
    };
    let mut subdirs: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            subdirs.push(path);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            // 直立案直接 insert：万一子目录里也有同名文件，直立在查找顺序里优先。
            index.insert(stem.to_string(), path);
        }
    }
    for dir in subdirs {
        let Ok(children) = std::fs::read_dir(&dir) else {
            continue;
        };
        for child in children.flatten() {
            let path = child.path();
            if !path.is_file() {
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                index.entry(stem.to_string()).or_insert(path);
            }
        }
    }
    index
}

