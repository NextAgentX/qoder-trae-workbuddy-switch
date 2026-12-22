//! A4-07 从 session.rs 纯搬移的子模块（jsonl_backup 域）。
//! 父模块 session/mod.rs 通过 pub use jsonl_backup::* 重导出，crate::modules::session::Foo 路径不变。
use super::*;

/// jsonl 头部能拿到的最小元数据（cwd / 标题）。
///
/// ## ★ 字段名是实测出来的，别照字面猜
///
/// WorkBuddy 5.5.x 的会话 jsonl 里，元数据**不在首行的同一个对象上**（实测三份真实会话）：
/// - `cwd`：**每一行都带**（首行 `type:"message"` 也有），值是真实路径（如 `d:\_03_WorkBuddy\workbuddy-switch`）；
/// - 标题：在 `type:"ai-title"` 那一行的 **`aiTitle`** 字段（实测**第 3 行**）；
/// - `customTitle`（用户改名 / 定时任务名）出现在**更靠后**的记录里（实测第 56 行）。
///
/// ⚠️ 早期实现只认 `title` ⇒ 标题**永远取不到**，降级扫描出来的会话**全是「(无标题)」**。
/// 而 db 的 `title` 列实测**就等于 `aiTitle`**（逐条比对过），`custom_title` 是另一列
/// ⇒ 优先级与 [`session_display_title`] 对齐：**`customTitle` > `aiTitle`**
/// （`title` 作为兼容别名一起认，供旧格式与既有测试夹具使用）。
#[derive(Debug, Default, Clone)]
pub(super) struct JsonlMeta {
    pub(super) cwd: String,
    pub(super) title: String,
}

/// 只读文件头这么多字节去找元数据。
///
/// **刻意不读整个文件**：会话正文实测可到 2.3MB，而 `projects/**` 动辄几百个文件；
/// cwd / 标题都在前几行。旧实现 `read_to_string` 把整份读进来只取前 8 行，
/// 且扫描器对同一文件**调了两次** —— 等于每个文件读两遍全文（现已合并为 [`push_jsonl_session`] 里的一次）。
pub(super) const JSONL_META_HEAD_BYTES: u64 = 64 * 1024;

/// 头部内最多看多少行。实测元数据在第 3 / 第 56 行，128 行留足余量；
/// 真正的成本闸是上面的**字节**上限（一行超长时不会白扫）。
pub(super) const JSONL_META_MAX_LINES: usize = 128;

/// 从 jsonl 头部解析 cwd / 标题。文件不存在 / 不可读 / 非 JSON / 字段缺失
/// 均返回 `None`，**绝不报错**（降级路径的目标是「让 UI 至少列得出来」）。
pub(super) fn read_jsonl_meta(path: &Path) -> Option<JsonlMeta> {
    let file = std::fs::File::open(path).ok()?;
    let mut head = Vec::new();
    file.take(JSONL_META_HEAD_BYTES)
        .read_to_end(&mut head)
        .ok()?;
    // 头部可能正好切在一行中间（甚至多字节字符中间）⇒ 有损解码，末行解析失败会被跳过。
    let text = String::from_utf8_lossy(&head);

    let mut cwd = String::new();
    let mut ai_title = String::new();
    let mut custom_title = String::new();
    for line in text.lines().take(JSONL_META_MAX_LINES) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if cwd.is_empty() {
            cwd = text_field(&v, "cwd");
        }
        if ai_title.is_empty() {
            ai_title = text_field(&v, "aiTitle");
            if ai_title.is_empty() {
                ai_title = text_field(&v, "title");
            }
        }
        if custom_title.is_empty() {
            custom_title = text_field(&v, "customTitle");
        }
        // 三项都齐了就不必再解析后面的行（正常格式第 3 行就该齐）。
        if !cwd.is_empty() && !ai_title.is_empty() && !custom_title.is_empty() {
            break;
        }
    }
    let title = if custom_title.is_empty() {
        ai_title
    } else {
        custom_title
    };
    if cwd.is_empty() && title.is_empty() {
        return None;
    }
    Some(JsonlMeta { cwd, title })
}

/// 取字符串字段并 trim；缺失 / 非字符串（脏值）一律给空串，不参与展示。
pub(super) fn text_field(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

/// 从 `~/.workbuddy{,-ai}/projects/` 扫描会话 jsonl，从文件名得到 cid、
/// 从**文件头**（见 [`read_jsonl_meta`]）解析 cwd / 标题。**仅在 sessions 表不可读 / 为空时调用**。
///
/// **只在两层内取文件**：`projects/<cid>.jsonl`（扁平布局）与 `projects/<workspace>/<cid>.jsonl`。
/// ⚠️ **刻意不再往下递归**：`projects/<workspace>/<cid>/subagents/agent-*.jsonl` 是**子代理**
/// 记录，不是会话 —— 实测（2026-09-24）国内版 `projects/` 里 391 个真会话旁边躺着 **81 个**
/// 子代理文件；无界递归会把它们当成会话，切换弹窗里凭空多出几十条 `agent-xxxx` 假条目。
/// （本函数此前的注释写着「层数写死」，但实现是无界递归 —— 这里把注释与实现对齐。）
///
/// 返回顺序：按文件 mtime DESC（最近活动在前），与 db 版同语义。
/// Claw 工作区会被跳过，与 db 版语义对齐（缺 cwd 时不判 Claw）。
///
/// 限制：仅扫描 `.jsonl`；`.file-rollback.ndjson` / `.meta.json` 等忽略。
pub(super) fn scan_sessions_from_jsonl_for(region: Region) -> Vec<Value> {
    let projects = session_data_dir(region).join("projects");
    if !projects.is_dir() {
        return Vec::new();
    }
    // ★ issue #147：反扫列表必须能标出「这条其实是副本」—— 否则用户会把上一代副本
    //   当成源会话再勾选一遍（前端据此默认不勾选）。
    let ledger = load_copy_ledger_at(&copy_ledger_path_for(region));
    let (copy_origins, _) = build_origin_indexes(&ledger);
    let mut sessions: Vec<(i64, Value)> = Vec::new();
    let Ok(entries) = std::fs::read_dir(&projects) else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            push_jsonl_session(&path, &copy_origins, &mut sessions);
            continue;
        }
        let Ok(children) = std::fs::read_dir(&path) else {
            continue;
        };
        for child in children.flatten() {
            push_jsonl_session(&child.path(), &copy_origins, &mut sessions);
        }
    }
    sessions.sort_by_key(|s| std::cmp::Reverse(s.0));
    sessions.into_iter().map(|(_, v)| v).collect()
}

/// 把单个路径收成一条会话记录；不是 `.jsonl` 文件 / 读不出元数据时跳过（**绝不报错**）。
///
/// `copy_origins` 是账本血缘索引：命中即说明该 cid 是某次复制生成的副本，
/// 条目上打 `isCopy: true`（issue #147）。
pub(super) fn push_jsonl_session(
    path: &Path,
    copy_origins: &HashMap<String, (String, String)>,
    out: &mut Vec<(i64, Value)>,
) {
    if path.extension().and_then(|s| s.to_str()) != Some("jsonl") {
        return;
    }
    let Some(cid) = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    let Ok(md) = std::fs::metadata(path) else {
        return;
    };
    if !md.is_file() {
        return;
    }
    // **只读一次**：cwd 与标题同在这一个头部里，读两遍等于每个文件读两遍全文。
    let meta = read_jsonl_meta(path);
    let cwd = meta.as_ref().map(|m| m.cwd.clone()).unwrap_or_default();
    if !cwd.is_empty() && is_claw_workspace(&cwd) {
        return;
    }
    let title = meta
        .map(|m| m.title)
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "(无标题)".to_string());
    let mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    out.push((
        mtime,
        json!({
            "id": cid,
            "title": title,
            "cwd": cwd,
            "updatedAt": mtime,
            "hasHistory": true,
            "sizeBytes": md.len(),
            "isPlayground": false,
            "degraded": true,
            // ★ issue #147：副本标记 —— 前端据此默认不勾选，避免「副本的副本」。
            "isCopy": copy_origins.contains_key(cid),
        }),
    ));
}

/// 备份 workbuddy.db（**SQLite 在线备份 API**，产物是自包含单文件快照）。
///
/// 返回值刻意用 `Result<Option<PathBuf>, String>` 三态，而不是 `Option<PathBuf>`：
///
/// | 返回 | 含义 |
/// | --- | --- |
/// | `Ok(Some(path))` | 备份成功 |
/// | `Ok(None)` | **无需**备份（源库不存在）—— 不是失败 |
/// | `Err(msg)` | **备份失败** —— 必须让用户知道 |
///
/// 为什么不能只用 `Option`：`None` 会把「无需备份」与「备份失败」压成同一个值，
/// 调用方就无法只对后者报警。这正是本次修的缺陷 —— 三个副本原先都用
/// `let _ = std::fs::copy(..)` 吞掉错误、然后**无条件**返回备份路径，
/// 于是报告里 `backup` 字段永远有值，用户以为有回滚点，真出事才发现备份目录是空的。
/// （纪律：**失败不得谎报成功**。）
pub(super) fn backup_workbuddy_db(region: Region, backup_root: &Path) -> Result<Option<PathBuf>, String> {
    backup_db_to(workbuddy_db_path_for(region), backup_root)
}

/// 在线备份的分步页数（每步拷贝多少页）。
///
/// 分步的意义：`Backup` 每步之后会把读锁放开，源库被别的进程写时才不会把我们
/// 卡在 `Busy` 上死等；一次拷完在大库上会长时间持锁（本仓的 `workbuddy.db` 可以很大）。
pub(super) const DB_BACKUP_PAGES_PER_STEP: i32 = 1024;

/// [`backup_workbuddy_db`] 的**纯函数形态**（显式入参，测试用，不碰进程级 home）。
///
/// 与 `account::library_display_name_in` 同款拆分理由：单测不该依赖 `BUDDY_SWITCH_HOME`。
///
/// ## ★ 为什么不是 `fs::copy`（P14 S3 的改动）
///
/// 旧实现把 `workbuddy.db` + `-wal` + `-shm` **三个文件各拷一次**，三个问题：
///
/// 1. **三次拷贝发生在不同时刻** ⇒ 三者可能互相对不上（源库此刻正在写）；
/// 2. **`-shm` 是派生文件**（SQLite 官方明说它不该被复制，应由进程自行重建）；
/// 3. 结果是「备份**必须**三个文件一起保留才**可能**可用」—— 用户一旦只拿走
///    `workbuddy.db`（备份最自然的用法：一个文件就是一份快照），就**静默丢数据**。
///
/// 在线备份 API 产出的是**单文件、自包含、某一时刻的一致快照**：拷到哪儿都完整，
/// 而且能被 `PRAGMA integrity_check` 验。**这两条都有单测钉着**
/// （`db_backup_is_a_self_contained_snapshot`）。
///
/// ## 失败一律**清掉半截产物**
///
/// 一个不完整 / 校验不过的 `workbuddy.db` 看起来像可用备份，**比没有更坏**
/// （用户以为有回滚点）。⇒ 任何一步失败都 `remove_file` 再返回 `Err`。
pub(super) fn backup_db_to(db: PathBuf, backup_root: &Path) -> Result<Option<PathBuf>, String> {
    if !db.is_file() {
        return Ok(None);
    }
    std::fs::create_dir_all(backup_root).map_err(|e| format!("创建备份目录失败: {e}"))?;
    let target = backup_root.join("workbuddy.db");
    // 目标位置被一个**目录**占住 ⇒ 明确报错（不要让 SQLite 给出一个含糊的 open 失败）。
    if target.is_dir() {
        return Err(format!(
            "备份失败：{} 已被一个目录占住，无法写入快照",
            target.display()
        ));
    }
    // 清掉上一轮的残留（含旧版本会留下的 -wal / -shm —— 单文件快照旁边不该躺着无关边车）。
    for path in snapshot_sidecars(&target) {
        let _ = std::fs::remove_file(path);
    }

    // 连接全部收在**闭包**里：Windows 上「文件仍被打开」时删不掉
    //（下面的失败清理依赖这一点）。
    let outcome = (|| -> Result<(), String> {
        // 源库**只读**打开：备份绝不该写用户客户端的数据。
        let source = Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| format!("备份失败：打不开源库 {}（{e}）", db.display()))?;
        let mut dest =
            Connection::open(&target).map_err(|e| format!("备份失败：建不了目标库（{e}）"))?;

        {
            let backup = rusqlite::backup::Backup::new(&source, &mut dest)
                .map_err(|e| format!("备份失败：{e}"))?;
            backup
                .run_to_completion(DB_BACKUP_PAGES_PER_STEP, Duration::from_millis(50), None)
                .map_err(|e| format!("备份失败：{e}"))?;
            // ⚠️ rusqlite **不暴露** `finish()` —— 收尾在 `Backup` 的 `Drop` 里
            //    （`sqlite3_backup_finish`）⇒ 必须让它**出作用域**，不能 `mem::forget`。
        }

        // ★ 让快照落成**单文件**。
        //
        // `journal_mode` 是**持久化在库头里的属性**：从 WAL 源库备份出来的库**也是 WAL**
        // ⇒ 旁边照样会生成 `-wal` / `-shm`，用户只拿走 `workbuddy.db` 就**又丢数据**。
        // 切回 rollback journal（`DELETE`）会把 WAL 内容并回主库并删掉边车。
        let mode: String = dest
            .query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))
            .map_err(|e| format!("备份失败：快照落盘（{e}）"))?;
        if !mode.eq_ignore_ascii_case("delete") {
            return Err(format!(
                "备份失败：快照未能落成单文件（journal_mode={mode}）"
            ));
        }
        Ok(())
    })();

    if let Err(error) = outcome {
        // ⚠️ 连接已在闭包里全部析构 —— Windows 上文件仍被打开时 `remove_file` 会**静默失败**。
        let _ = std::fs::remove_file(&target);
        for path in snapshot_sidecars(&target) {
            let _ = std::fs::remove_file(path);
        }
        return Err(error);
    }

    // ★ 自检：备份必须真的是一份**可读且完整**的库 —— 不信「API 返回 Ok」。
    if let Err(error) = verify_sqlite_snapshot(&target) {
        let _ = std::fs::remove_file(&target);
        return Err(format!("备份校验失败（**已丢弃该备份**）：{error}"));
    }

    Ok(Some(target))
}

/// 一个 SQLite 主库文件旁边**可能**出现的边车文件（`-wal` / `-shm`）。
pub(super) fn snapshot_sidecars(db: &Path) -> Vec<PathBuf> {
    ["-wal", "-shm"]
        .iter()
        .map(|suffix| PathBuf::from(format!("{}{suffix}", db.to_string_lossy())))
        .collect()
}

/// `PRAGMA integrity_check` —— 备份产物必须**自己就能过**。
///
/// 只读打开（校验不该动它）。返回 `Err(说明)` 时调用方会**丢弃**该备份。
pub(super) fn verify_sqlite_snapshot(path: &Path) -> Result<(), String> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("打不开备份文件：{e}"))?;
    let verdict: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(|e| format!("完整性检查无法执行：{e}"))?;
    if verdict == "ok" {
        Ok(())
    } else {
        Err(format!("完整性检查未通过：{verdict}"))
    }
}

