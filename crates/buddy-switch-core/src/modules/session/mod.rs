//! 会话列表与按需复制（路径 B：生成新 id，云端可正常同步）。
//!
//! 对照 server.py `current_user_uid` / `list_sessions_for_user` /
//! `_find_project_jsonl` / `copy_session_to_user` / `_register_edge_sync_mapping` /
//! `copy_sessions_for_switch` / `backup_workbuddy_db` / `workbuddy_db_path`。
//!
//! ## 批量复制（切换流程）的三段管线
//!
//! [`copy_sessions_for_switch_cross`] 不走「一个会话一路做到底」的旧循环，而是分三段：
//! ① **phase 0（顺序、只读）**：账本去重 + Claw 判定 + 读源行 + 解析 jsonl 路径
//!    （源 / 目标 db、边车库、projects 索引、账本都**只开一次**，全程复用）；
//! ② **phase A（并行、纯文件）**：多线程复制 jsonl 正文（`read → replace(cid) → write`）——
//!    正文是 GB 级 I/O（真机 524 个 jsonl ≈ 1GB），这是切换等待的大头；
//! ③ **phase B（顺序、写库）**：**整批只备份一次** workbuddy.db，再逐会话插索引行 /
//!    注册云端映射；账本内存累积、末尾一次落盘。
//!
//! 三段的分界即安全边界：db 写全部集中在 phase B 的顺序段（客户端此刻已关闭），
//! 并行段只碰**互不相干的新文件**，不共享任何可变状态。
//!
//! WorkBuddy 5.x 数据三件套（缺一不可）：
//!   1) 正文：`~/.workbuddy/projects/{workspace}/{cid}.jsonl`（JSONL 含 sessionId 字段）
//!   2) 元数据：`~/.workbuddy/workbuddy.db` sessions 表（id = conversation id = UUID）
//!   3) 云端映射：`~/.workbuddy/edge-sync-mapping-v{N}.db` edge_sync_mapping
//!      （session_id=conversation_id，msg_channel=convmsg:{uid} 决定云端归属）
//!      ⚠️ 档位号 **N 会随客户端升级往上搬**（实测 v2 → v3 → v4），由
//!      [`edge_sync_db_path_for`] 动态发现，**不要写死**。

use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

/// 源会话行：(列名, 列值)。两处「读源会话行」共用同一份返回形状，
/// 抽成别名避免同一条深嵌套签名在 impl 里写两遍（clippy::type_complexity）。
type SessionRow = (Vec<String>, Vec<rusqlite::types::Value>);
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::modules::auth_file;
use crate::modules::config::{backup_dir, home_dir, now_ms, now_secs, utc_iso};
use crate::modules::region::Region;

mod workbench;
pub(crate) use workbench::ensure_link_store;
pub(crate) use workbench::restore_link_pair_legacy_baseline;
pub use workbench::{
    copy_linked_sessions_for_switch, linked_replica_batch, list_linked_replica_groups_for,
    manage_linked_sessions_for, preview_linked_switch, prune_linked_replicas_for,
    recover_linked_sessions_for, sync_linked_sessions_for_switch,
};

// A4-07：session 按域拆为目录模块；以下子模块为纯搬移，pub 项经 pub use 重导出，
// crate::modules::session::Foo 路径保持不变。
mod list;
mod fingerprint;
mod sync;
mod jsonl_backup;
mod copies;
mod ledger;
pub use list::*;
pub use fingerprint::*;
pub use sync::*;
// jsonl_backup 内全部为私有项（无对外 pub 符号），用私有 use 引入父模块作用域即可；
// 兄弟子模块经 `use super::*` 可见。
use jsonl_backup::*;
pub use copies::*;
pub use ledger::*;
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn session_file_size_defaults_to_zero_without_metadata() {
        assert_eq!(session_file_size(None), 0);
    }

    #[test]
    fn session_file_size_reads_regular_file_length() {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-size-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("session.jsonl");
        std::fs::write(&file, b"0123456789").unwrap();
        let meta = std::fs::metadata(&file).unwrap();
        assert_eq!(session_file_size(Some(meta)), 10);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ★ 备份失败**不得**谎报有备份（本次修复的护栏）。
    ///
    /// 现场：三个副本原先都用 `let _ = std::fs::copy(..)` 吞掉错误、然后**无条件**
    /// 返回备份路径 ⇒ 报告里 `backup` 字段永远有值，用户以为有回滚点，
    /// 真出事时才发现备份目录是空的（比不备份更坏）。
    ///
    /// 可证伪：把 `backup_db_to` 改回「忽略 `copy` 结果、无条件返回路径」，
    /// 「必须报错」的两条断言即红。
    ///
    /// ⚠️ 失败分支的构造方式：不能拿**目录**当源库 —— 那会被 `is_file()` 挡在
    /// 前面、走「无需备份」分支（本用例初版就这么写错了，红得毫无意义）。
    /// 这里改用两种真的会失败、且三平台行为一致的构造。
    #[test]
    fn backup_failure_is_reported_instead_of_faked() {
        let root = std::env::temp_dir().join(format!(
            "buddy-switch-backup-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();

        // 1) 源库不存在 ⇒ `Ok(None)`：「无需备份」不是失败。
        let missing = root.join("nope.db");
        assert_eq!(backup_db_to(missing, &root.join("dest")).unwrap(), None);

        // 2) 备份目录建不出来（父路径是个普通文件）⇒ 必须 Err，不得返回路径。
        let source = root.join("real.db");
        create_tiny_sessions_db(&source, &["cid-1", "cid-2"]);
        let blocker = root.join("blocker");
        std::fs::write(&blocker, b"not a dir").unwrap();
        let error = backup_db_to(source.clone(), &blocker.join("dest"))
            .expect_err("备份目录建不出来时必须报错");
        assert!(
            error.contains("创建备份目录失败"),
            "文案应指明原因：{error}"
        );

        // 3) 目标位置已被一个**目录**占住 ⇒ 必须 Err（不能让 SQLite 给一个含糊的 open 失败）。
        let occupied = root.join("occupied");
        std::fs::create_dir_all(occupied.join("workbuddy.db")).unwrap();
        let error = backup_db_to(source.clone(), &occupied).expect_err("目标被占住时必须报错");
        assert!(
            error.contains("已被一个目录占住"),
            "文案应指明是目标被占：{error}"
        );

        // 4) ★ 源库**不是**一个有效 SQLite 库 ⇒ 必须 Err。
        //    ⚠️ 这是 P14 S3 的**语义变化**：旧实现（`fs::copy`）会「成功地」拷一份垃圾，
        //    报告里 `backup` 字段有值、用户以为有回滚点 —— 那正是「失败谎报成功」。
        //    在线备份 API 打不开源库 ⇒ 直接失败，**不产出**任何文件。
        let garbage = root.join("garbage.db");
        std::fs::write(&garbage, b"sqlite-ish").unwrap();
        let garbage_dest = root.join("garbage-dest");
        let error = backup_db_to(garbage, &garbage_dest).expect_err("非 SQLite 源库必须报错");
        assert!(error.contains("备份失败"), "文案应指明备份失败：{error}");
        assert!(
            !garbage_dest.join("workbuddy.db").exists(),
            "失败时**不得**留下半截产物（看起来像可用备份，比没有更坏）"
        );

        // 5) 阳性对照：真实库 ⇒ 真的产出快照，且返回目标路径。
        let dest = root.join("dest");
        let path = backup_db_to(source, &dest)
            .unwrap()
            .expect("源库存在时必须备份成功");
        assert_eq!(path, dest.join("workbuddy.db"));
        assert!(
            verify_sqlite_snapshot(&path).is_ok(),
            "产出的快照必须自己就能过 integrity_check"
        );

        std::fs::remove_dir_all(root).unwrap();
    }

    /// ★★ P14 S3：备份必须是**自包含的单文件快照** —— 只拿走 `workbuddy.db` 也完整。
    ///
    /// ## 这就是本条的**证伪点**
    ///
    /// 旧实现（`fs::copy` 三件套）在源库处于 **WAL 模式且 WAL 未 checkpoint** 时，
    /// 新数据其实躺在 `-wal` 里 ⇒ **单独**打开那个 `workbuddy.db` 会**少一大截行**，
    /// 而且备份目录里会多出 `-wal` / `-shm` 两个文件（本测试第 ① 条断言直接红）。
    ///
    /// ⚠️ 必须**保持源连接打开**：SQLite 在**最后一条连接关闭**时会自动 checkpoint
    /// 并删掉 `-wal` —— 那时旧实现也能「碰巧」通过，测试就失去了鉴别力。
    #[test]
    fn db_backup_is_a_self_contained_snapshot() {
        let root = std::env::temp_dir().join(format!(
            "buddy-switch-online-backup-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("workbuddy.db");

        // 建库 + WAL 模式 + 写入若干行；**连接保持打开**（WAL 不会被 checkpoint 掉）。
        let conn = Connection::open(&source).unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            mode, "wal",
            "夹具必须真的把库切到 WAL，否则本测试没有鉴别力"
        );
        conn.execute_batch("CREATE TABLE sessions (id TEXT PRIMARY KEY, user_id TEXT);")
            .unwrap();
        for index in 0..500 {
            conn.execute(
                "INSERT INTO sessions (id, user_id) VALUES (?1, 'uid-a')",
                [format!("cid-{index:04}")],
            )
            .unwrap();
        }
        assert!(
            source.with_file_name("workbuddy.db-wal").is_file(),
            "夹具必须真的留下一个 -wal（否则测不出「单文件是否自包含」）"
        );

        let dest = root.join("snapshot");
        let path = backup_db_to(source.clone(), &dest)
            .unwrap()
            .expect("备份应成功");

        // ① 备份目录里**只有** workbuddy.db（不再有 -wal / -shm 边车）。
        let names: Vec<String> = std::fs::read_dir(&dest)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            vec!["workbuddy.db".to_string()],
            "在线备份产物必须**只有一个文件**：{names:?}"
        );

        // ② 把它**单独**挪到一个空目录（模拟「用户只拿走 workbuddy.db」）⇒ 仍必须读到全部 500 行。
        let lone_dir = root.join("lone");
        std::fs::create_dir_all(&lone_dir).unwrap();
        let lone = lone_dir.join("workbuddy.db");
        std::fs::copy(&path, &lone).unwrap();
        let rows: i64 = Connection::open(&lone)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))
            .expect("单文件备份必须自包含");
        assert_eq!(
            rows, 500,
            "只拿走 workbuddy.db 也必须是完整快照（旧实现会少一大截）"
        );

        // ③ 自检本身也要有阳性对照：备份能过 `integrity_check`。
        assert!(verify_sqlite_snapshot(&path).is_ok());

        drop(conn);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// 建一个最小的合法 `sessions` 表（`create_sessions_db` 是完整版，这里只要「是有效 SQLite 库」）。
    fn create_tiny_sessions_db(path: &Path, cids: &[&str]) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch("CREATE TABLE sessions (id TEXT PRIMARY KEY, user_id TEXT);")
            .unwrap();
        for cid in cids {
            conn.execute(
                "INSERT INTO sessions (id, user_id) VALUES (?1, 'uid-a')",
                [*cid],
            )
            .unwrap();
        }
    }

    #[test]
    fn db_paths_point_to_home() {
        // 用 Path 组件比较，避免 Windows `\` / Unix `/` 分隔符差异。
        // ⚠️ 边车映射库**不在这里断言文件名**：它按档位动态发现（见下一条用例），
        // 而本用例读的是**真实 home**，真机上只有 v4 ⇒ 写死 v2 的断言会假失败。
        assert!(
            workbuddy_db_path().ends_with(std::path::Path::new(".workbuddy").join("workbuddy.db"))
        );
    }

    /// 边车映射库的档位发现：**取最大档位**、只认 `.db` 本体、都没有才回落 v2。
    ///
    /// 现场（2026-09-24 真机）：`~/.workbuddy/` 只有 v4；`~/.workbuddy-ai/` 同时有
    /// v3 与 v4。写死 v2 会让 `insert_edge_sync_mapping` 建空库、找不到表、返回
    /// `false` ⇒ 每次会话复制都提示「云端映射注册失败」（**静默**，不报错）。
    #[test]
    fn edge_sync_db_version_is_discovered_not_hardcoded() {
        let root = std::env::temp_dir().join(format!(
            "buddy-switch-edge-sync-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let cn_dir = root.join(".workbuddy");
        std::fs::create_dir_all(&cn_dir).expect("create dir");
        let guard = crate::modules::config::HomeOverrideGuard::set(&root);

        // 一个都没有 ⇒ 回落 v2（历史默认；客户端不在时建哪个都是空的）。
        assert_eq!(latest_edge_sync_db_version(&cn_dir), None);
        assert_eq!(edge_sync_db_path(), cn_dir.join("edge-sync-mapping-v2.db"));

        // 真机国内版形态：只有 v4 ⇒ v4。
        std::fs::write(cn_dir.join("edge-sync-mapping-v4.db"), b"x").expect("seed v4");
        assert_eq!(edge_sync_db_path(), cn_dir.join("edge-sync-mapping-v4.db"));

        // 上一代残留 v3 与 v4 并存 ⇒ 必须取 v4（v3 客户端已不再读，写进去等于没写）。
        std::fs::write(cn_dir.join("edge-sync-mapping-v3.db"), b"x").expect("seed v3");
        assert_eq!(
            edge_sync_db_path(),
            cn_dir.join("edge-sync-mapping-v4.db"),
            "并存的低档位不得把高档位顶掉"
        );

        // SQLite 边车文件不参与选档：`v7.db-wal` 的 `strip_suffix(".db")` 天然失败。
        std::fs::write(cn_dir.join("edge-sync-mapping-v7.db-wal"), b"x").expect("seed wal");
        assert_eq!(
            latest_edge_sync_db_version(&cn_dir),
            Some(4),
            "-wal / -shm 不得被当成独立档位"
        );

        // 前向兼容：档位号还会继续涨，不能只认 v2/v4 两张白名单。
        std::fs::write(cn_dir.join("edge-sync-mapping-v9.db"), b"x").expect("seed v9");
        assert_eq!(latest_edge_sync_db_version(&cn_dir), Some(9));

        // 老客户端只有 v2 ⇒ v2（v3 / v4 / v9 与边车文件都要先清掉）。
        std::fs::remove_file(cn_dir.join("edge-sync-mapping-v3.db")).expect("remove v3");
        std::fs::remove_file(cn_dir.join("edge-sync-mapping-v4.db")).expect("remove v4");
        std::fs::remove_file(cn_dir.join("edge-sync-mapping-v9.db")).expect("remove v9");
        std::fs::remove_file(cn_dir.join("edge-sync-mapping-v7.db-wal")).expect("remove wal");
        assert_eq!(edge_sync_db_path(), cn_dir.join("edge-sync-mapping-v2.db"));

        // 目录不存在 ⇒ 同样回落 v2（不得 panic）。
        assert_eq!(latest_edge_sync_db_version(&root.join("nope")), None);

        drop(guard);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 会话目录与数据库路径必须按 region 隔离（PRD G1 / D2）。
    ///
    /// CN 用 `~/.workbuddy`，Global 用 `~/.workbuddy-ai`；两版若共用一个目录，
    /// 会话库会互相覆盖。
    #[test]
    fn session_paths_are_region_scoped() {
        // 读要**原子**：本用例把早先算出的目录与稍后重算的 `home_dir()` 相比，
        // 并行用例改 `BUDDY_SWITCH_HOME` 时中途换根就会随机红。
        let _lock = crate::modules::config::env_lock();
        let cn_dir = session_data_dir(Region::Cn);
        let global_dir = session_data_dir(Region::Global);

        assert_eq!(
            cn_dir.file_name().and_then(|n| n.to_str()),
            Some(".workbuddy"),
            "CN 会话目录名"
        );
        assert_eq!(
            global_dir.file_name().and_then(|n| n.to_str()),
            Some(".workbuddy-ai"),
            "Global 会话目录名"
        );
        assert_ne!(cn_dir, global_dir, "CN / Global 会话目录必须隔离");
        // 同一 home，仅目录名不同。
        assert_eq!(cn_dir.parent(), global_dir.parent());
        assert_eq!(
            cn_dir,
            crate::modules::config::home_dir().join(".workbuddy")
        );
        assert_eq!(
            global_dir,
            crate::modules::config::home_dir().join(".workbuddy-ai")
        );

        // 数据库路径由会话目录派生，同样必须按 region 隔离。
        assert_eq!(
            workbuddy_db_path_for(Region::Cn),
            cn_dir.join("workbuddy.db")
        );
        assert_eq!(
            workbuddy_db_path_for(Region::Global),
            global_dir.join("workbuddy.db")
        );
        assert_ne!(
            workbuddy_db_path_for(Region::Cn),
            workbuddy_db_path_for(Region::Global)
        );
        // CN 兼容路径与 region 化路径一致，避免两处逻辑漂移。
        assert_eq!(workbuddy_db_path(), workbuddy_db_path_for(Region::Cn));
    }

    fn temp_db(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "buddy_switch_test_{}_{name}.db",
            uuid::Uuid::new_v4().simple()
        ))
    }

    #[test]
    fn insert_session_copy_duplicates_row_with_target_uid() {
        let db = temp_db("sessions");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL,
                title TEXT,
                cwd TEXT,
                created_at INTEGER,
                updated_at INTEGER,
                deleted_at INTEGER,
                payload BLOB
            );",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions (id, user_id, title, cwd, created_at, updated_at, deleted_at, payload)
             VALUES ('src-1', 'uid-a', '旧标题', '/ws', 1000, 2000, NULL, x'DEADBEEF')",
            [],
        )
        .unwrap();

        insert_session_copy(&db, &db, "new-uuid-1", "src-1", "uid-a", "uid-b").unwrap();

        let (id, user_id, title, deleted_at): (String, String, String, Option<i64>) = conn
            .query_row(
                "SELECT id, user_id, title, deleted_at FROM sessions WHERE id = 'new-uuid-1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(id, "new-uuid-1");
        assert_eq!(user_id, "uid-b");
        assert_eq!(title, "旧标题"); // 普通列原样保留
        assert_eq!(deleted_at, None); // deleted_at 置空

        // 源行保持不变
        let src_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sessions WHERE id = 'src-1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(src_count, 1);
    }

    #[test]
    fn insert_session_copy_missing_source_is_noop() {
        let db = temp_db("noop");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, user_id TEXT, title TEXT, created_at INTEGER, updated_at INTEGER, deleted_at INTEGER);",
        )
        .unwrap();
        insert_session_copy(&db, &db, "new-1", "missing", "uid-a", "uid-b").unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn insert_session_copy_missing_db_is_ok() {
        let db = temp_db("missing");
        // 不创建文件
        assert!(insert_session_copy(&db, &db, "new-1", "src-1", "a", "b").is_ok());
    }

    /// 跨库复制：源行只出现在源库，副本只出现在目标库。
    ///
    /// 这是跨版本复制的核心断言 —— 若实现仍把「读」和「写」绑在同一个 db 上，
    /// 要么副本没进目标库（用户看不到），要么源库被写脏。
    #[test]
    fn insert_session_copy_across_databases() {
        let src_db = temp_db("xsrc");
        let dst_db = temp_db("xdst");
        for db in [&src_db, &dst_db] {
            let conn = Connection::open(db).unwrap();
            conn.execute_batch(
                "CREATE TABLE sessions (
                    id TEXT PRIMARY KEY,
                    user_id TEXT NOT NULL,
                    title TEXT,
                    created_at INTEGER,
                    updated_at INTEGER,
                    deleted_at INTEGER
                 );",
            )
            .unwrap();
        }
        Connection::open(&src_db)
            .unwrap()
            .execute(
                "INSERT INTO sessions (id, user_id, title, created_at, updated_at, deleted_at)
                 VALUES ('src-1', 'uid-a', '跨版本标题', 1000, 2000, NULL)",
                [],
            )
            .unwrap();

        insert_session_copy(&src_db, &dst_db, "new-1", "src-1", "uid-a", "uid-b").unwrap();

        let dst = Connection::open(&dst_db).unwrap();
        let (title, user_id): (String, String) = dst
            .query_row(
                "SELECT title, user_id FROM sessions WHERE id = 'new-1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(title, "跨版本标题");
        assert_eq!(user_id, "uid-b", "副本必须归属目标账号");

        let src_rows: i64 = Connection::open(&src_db)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(src_rows, 1, "源库不得被写入");
    }

    #[test]
    fn insert_edge_sync_mapping_registers_channel() {
        let db = temp_db("edge");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE edge_sync_mapping (
                session_id TEXT,
                conversation_id TEXT,
                msg_channel TEXT,
                created_at INTEGER
            );",
        )
        .unwrap();
        assert!(insert_edge_sync_mapping(&db, "new-1", "uid-b"));
        let (sid, cid, channel): (String, String, String) = conn
            .query_row(
                "SELECT session_id, conversation_id, msg_channel FROM edge_sync_mapping",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(sid, "new-1");
        assert_eq!(cid, "new-1");
        assert_eq!(channel, "convmsg:uid-b");
    }

    #[test]
    fn insert_edge_sync_mapping_missing_table_false() {
        let db = temp_db("edge-no-table");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch("CREATE TABLE other (x INTEGER);")
            .unwrap();
        assert!(!insert_edge_sync_mapping(&db, "new-1", "uid-b"));
    }

    /// 写源 region 的认证文件（`account.uid` = 源 uid）。
    ///
    /// `copy_sessions_for_switch_cross` 的源 uid 取自**源版本**的认证文件 ——
    /// 夹具必须把它写对，否则批量复制会因「源 uid 取不到」整批跳过。
    fn write_source_auth(home: &Path, region: Region, uid: &str) {
        // 与 `auth_file::auth_candidates_for` **独立编码**（不 import 被测路径，
        // 保证「写错位置 ⇒ 测试红」是可证伪的）。
        #[cfg(target_os = "windows")]
        let dir = "AppData/Local/CodeBuddyExtension/Data/Public/auth";
        #[cfg(target_os = "macos")]
        let dir = "Library/Application Support/CodeBuddyExtension/Data/Public/auth";
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let dir = ".local/share/CodeBuddyExtension/Data/Public/auth";
        let filename = match region {
            Region::Cn => "workbuddy-desktop.info",
            Region::Global => "workbuddy-desktop-ai.info",
        };
        let path = home.join(dir).join(filename);
        std::fs::create_dir_all(path.parent().expect("auth parent")).unwrap();
        std::fs::write(path, format!(r#"{{"account":{{"uid":"{uid}"}}}}"#)).unwrap();
    }

    /// 批量复制夹具：源 region 一个库，`uid-src` 名下 `count` 个会话，
    /// 每个都带 jsonl 正文（正文里嵌着自己的 cid —— 与真机同形态，副本必须替换它）。
    /// 认证文件一并写好（源 uid = `uid-src`）。返回 (home, cids)。
    fn seed_batch_copy_home(label: &str, count: usize) -> (PathBuf, Vec<String>) {
        let home = make_temp_home(label);
        let dir = home.join(".workbuddy");
        let ws = dir.join("projects").join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let mut cids: Vec<String> = Vec::with_capacity(count);
        for index in 0..count {
            cids.push(format!("cid-batch-{index:04}-aaaa-bbbb-cccc-ddddeeeeffff"));
        }
        let rows: Vec<(&str, &str, &str)> = cids
            .iter()
            .map(|cid| (cid.as_str(), "/proj/ws", "批量会话"))
            .collect();
        create_sessions_db(&dir.join("workbuddy.db"), "uid-src", &rows);
        for (index, cid) in cids.iter().enumerate() {
            std::fs::write(
                ws.join(format!("{cid}.jsonl")),
                format!(
                    "{{\"sessionId\":\"{cid}\",\"cwd\":\"/proj/ws\",\"text\":\"消息 {index}\"}}\n"
                ),
            )
            .unwrap();
        }
        write_source_auth(&home, Region::Cn, "uid-src");
        (home, cids)
    }

    /// ★ 批量复制必须逐会话推送进度（切换剧本里唯一的「等待可视化」出口）。
    ///
    /// 现场：旧实现在整个复制批次期间只推一条「正在复制会话到目标账号…」，
    /// 正文是 GB 级 I/O ⇒ 用户盯着一行消息几十秒，完全看不出「还在动」。
    ///
    /// 可证伪：把 `run_copy_batch` phase A 里的逐会话 `p(&format!(...))` 删掉，
    /// 「每个会话一条 (i/N) 步进」的两条断言即红（`contains` 0 命中）。
    #[test]
    fn batch_copy_reports_per_session_progress() {
        let (home, cids) = seed_batch_copy_home("batch-progress", 3);
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);

        let messages = std::sync::Mutex::new(Vec::new());
        let report = copy_sessions_for_switch_cross(
            Region::Cn,
            Region::Cn,
            Some(&|message: &str| {
                messages.lock().unwrap().push(message.to_string());
            }),
            &json!({ "uid": "uid-dst" }),
            &cids,
        )
        .expect("批量复制应产出报告");

        assert_eq!(
            report["copied"].as_array().expect("copied").len(),
            3,
            "3 个会话都应复制成功：{report}"
        );
        let messages = messages.into_inner().unwrap();
        let steps: Vec<&String> = messages
            .iter()
            .filter(|message| message.contains("/3）"))
            .collect();
        assert_eq!(steps.len(), 3, "每个会话都要有一条步进进度：{messages:?}");
        assert!(
            messages.iter().any(|message| message.contains("（1/3）")),
            "步进必须从 1 开始：{messages:?}"
        );
        assert!(
            messages.iter().any(|message| message.contains("（3/3）")),
            "步进必须到 N 收尾：{messages:?}"
        );
        cleanup_temp_home(&home);
    }

    /// ★ 整批只备份**一次**，且备份的是复制**前**的库。
    ///
    /// 旧实现对每个会话各调一次 `backup_workbuddy_db`：N 个会话 = N 份整库拷贝，
    /// 且第 2..N 份里已经掺进了前面会话插进去的副本行（**不是**纯粹的复制前快照）。
    ///
    /// 可证伪：把 `CopyBatch::ensure_backup` 改回「每会话备一次」
    /// （例如把 `backup_attempted` 闸去掉），「备份行数 = 3」即红 ——
    /// 最后一个备份里会含 3 + 2 = 5 行（前两个会话的副本）。
    #[test]
    fn batch_copy_backs_up_db_once_before_any_write() {
        let (home, cids) = seed_batch_copy_home("batch-backup", 3);
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);

        let report = copy_sessions_for_switch_cross(
            Region::Cn,
            Region::Cn,
            None,
            &json!({ "uid": "uid-dst" }),
            &cids,
        )
        .expect("批量复制应产出报告");
        let copied = report["copied"].as_array().expect("copied");
        assert_eq!(copied.len(), 3);

        let backups: Vec<&str> = copied
            .iter()
            .map(|item| item["backup"].as_str().expect("backup 路径"))
            .collect();
        assert!(
            backups.windows(2).all(|pair| pair[0] == pair[1]),
            "整批必须共用同一个备份点：{backups:?}"
        );

        // 备份内容 = 复制**前**的库：只有 3 个源行，不含任何副本。
        let backup_rows: i64 = Connection::open(Path::new(backups[0]))
            .expect("打开备份库")
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
            .expect("count backup rows");
        assert_eq!(
            backup_rows, 3,
            "备份必须是复制前的快照（3 源行；按会话各备一份会掺进副本行）"
        );

        // 收尾核对：目标库里应多出 3 行归属 uid-dst 的副本。
        let db = home.join(".workbuddy").join("workbuddy.db");
        let copied_rows: i64 = Connection::open(&db)
            .expect("打开目标库")
            .query_row(
                "SELECT COUNT(*) FROM sessions WHERE user_id = 'uid-dst'",
                [],
                |r| r.get(0),
            )
            .expect("count copied rows");
        assert_eq!(copied_rows, 3, "3 个会话都应写入索引行");
        cleanup_temp_home(&home);
    }

    /// ★★ P14 S2：**复制成功** ⇒ 为「源 cid × 新 cid」记一条基线（= 上次一致点）。
    ///
    /// 可证伪：删掉 `run_copy_batch` phase B 里的 `batch.record_baseline(...)`
    /// （或删掉末尾的 `batch.flush_baselines()`）⇒ 基线表为空 ⇒ 红。
    #[test]
    fn copy_records_a_baseline_for_each_copied_pair() {
        let (home, cids) = seed_batch_copy_home("baseline-copy", 3);
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);

        let report = copy_sessions_for_switch_cross(
            Region::Cn,
            Region::Cn,
            None,
            &json!({ "uid": "uid-dst" }),
            &cids,
        )
        .expect("批量复制应产出报告");
        let copied = report["copied"].as_array().expect("copied");
        assert_eq!(copied.len(), 3);

        let baselines = load_session_baselines_at(&session_baseline_path_for(Region::Cn));
        assert_eq!(baselines.len(), 3, "每个成功复制的会话都应有一条基线");
        for item in copied {
            let source_cid = item["id"].as_str().unwrap();
            let new_cid = item["newId"].as_str().unwrap();
            let entry = baselines
                .get(&baseline_key(source_cid, new_cid))
                .unwrap_or_else(|| panic!("缺少 {source_cid} → {new_cid} 的基线"));
            let parsed: PairBaseline =
                serde_json::from_value(entry.clone()).expect("基线结构必须能读回");
            assert!(
                parsed.line_count > 0,
                "一致点的行数必须是**真读出来**的（不是编的 0）"
            );
            assert!(
                !parsed.prefix_hashes.is_empty(),
                "基线必须带逐行 hash —— 否则「前缀验证」无从谈起"
            );
        }

        cleanup_temp_home(&home);
    }

    /// phase A 的并行复制必须**一个都不落**：8 个会话（跨多个 worker）全部落盘，
    /// 且每份副本都换成了新 id（不残留源 cid）—— 这是并行化正确性的总断言。
    #[test]
    fn batch_copy_parallel_phase_writes_every_jsonl() {
        let (home, cids) = seed_batch_copy_home("batch-parallel", 8);
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);

        let report = copy_sessions_for_switch_cross(
            Region::Cn,
            Region::Cn,
            None,
            &json!({ "uid": "uid-dst" }),
            &cids,
        )
        .expect("批量复制应产出报告");
        let copied = report["copied"].as_array().expect("copied");
        assert_eq!(copied.len(), 8, "8 个会话都应复制：{report}");

        let ws = home.join(".workbuddy").join("projects").join("ws");
        for (index, item) in copied.iter().enumerate() {
            assert_eq!(item["jsonlCopied"], true, "第 {index} 份正文必须落盘");
            let new_cid = item["newId"].as_str().expect("newId");
            let text = std::fs::read_to_string(ws.join(format!("{new_cid}.jsonl")))
                .unwrap_or_else(|e| panic!("副本正文应存在（{new_cid}）：{e}"));
            assert!(text.contains(new_cid), "副本正文必须换成新 id：{text}");
            assert!(
                !text.contains(&cids[index]),
                "副本不得残留源会话 id：{text}"
            );
        }

        // 账本整批一次落盘：8 条登记，键形如 source␟target␟cid。
        let ledger_text = std::fs::read_to_string(
            home.join(".workbuddy")
                .join("buddy-switch-copy-ledger.json"),
        )
        .expect("账本应落盘");
        for cid in &cids {
            assert!(ledger_text.contains(cid), "账本应登记 {cid}：{ledger_text}");
        }
        cleanup_temp_home(&home);
    }

    /// 同一 id 在一次批量里重复传入只复制一次，第二次进 `skipped`
    /// （旧实现靠「账本落盘后再读」撞对；现在批内记账，语义不变）。
    #[test]
    fn batch_copy_skips_duplicate_ids_within_one_batch() {
        let (home, cids) = seed_batch_copy_home("batch-dup", 2);
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);

        let report = copy_sessions_for_switch_cross(
            Region::Cn,
            Region::Cn,
            None,
            &json!({ "uid": "uid-dst" }),
            &[cids[0].clone(), cids[1].clone(), cids[0].clone()],
        )
        .expect("批量复制应产出报告");

        assert_eq!(report["copied"].as_array().expect("copied").len(), 2);
        let skipped = report["skipped"].as_array().expect("skipped");
        assert_eq!(skipped.len(), 1, "重复的那次必须进 skipped：{report}");
        assert_eq!(
            skipped[0]["id"].as_str(),
            Some(cids[0].as_str()),
            "skipped 必须指回重复的源会话"
        );
        assert_eq!(
            skipped[0]["deduplicated"], true,
            "批内重复同样按「已存在」归类"
        );
        cleanup_temp_home(&home);
    }

    #[test]
    fn session_display_title_prefers_custom_title() {
        assert_eq!(
            session_display_title(Some("自动标题".into()), Some("美团每日自动领券".into())),
            "美团每日自动领券"
        );
        assert_eq!(
            session_display_title(None, Some("美团每日自动领券".into())),
            "美团每日自动领券"
        );
        assert_eq!(
            session_display_title(Some("汉字详情页".into()), None),
            "汉字详情页"
        );
        assert_eq!(session_display_title(None, None), "(无标题)");
        assert_eq!(
            session_display_title(Some("  ".into()), Some("".into())),
            "(无标题)"
        );
    }

    #[test]
    fn claw_workspace_detected_by_folder_name() {
        assert!(is_claw_workspace("/Users/apple/WorkBuddy/Claw"));
        assert!(is_claw_workspace("/Users/apple/WorkBuddy/claw/"));
        assert!(is_claw_workspace(r"C:\Users\me\WorkBuddy\Claw"));
        assert!(!is_claw_workspace("/Users/apple/WorkBuddy/ClawBot"));
        assert!(!is_claw_workspace(
            "/Users/apple/Documents/AI-PROJECT/LetterTotTown"
        ));
    }

    /// 账本键必须同时区分源账号、目标账号与源会话：任一维度不同即为不同条目，
    /// 否则「A→C 复制过 x」会错误阻断「B→C 复制 x」。
    #[test]
    fn copy_ledger_key_separates_all_three_dimensions() {
        let base = copy_ledger_key("uid-a", "uid-b", "cid-1");
        assert_ne!(
            base,
            copy_ledger_key("uid-a2", "uid-b", "cid-1"),
            "源账号区分"
        );
        assert_ne!(
            base,
            copy_ledger_key("uid-a", "uid-b2", "cid-1"),
            "目标账号区分"
        );
        assert_ne!(
            base,
            copy_ledger_key("uid-a", "uid-b", "cid-2"),
            "源会话区分"
        );
        assert_eq!(base, copy_ledger_key("uid-a", "uid-b", "cid-1"));
        // 分隔符不得与字段内容混淆：把分隔符塞进字段值也必须产生不同键。
        assert_ne!(
            copy_ledger_key("uid-a", "uid-b", "cid-1"),
            copy_ledger_key("uid-a\u{1f}uid-b", "", "cid-1"),
            "字段内容中的分隔符不得造成键碰撞"
        );
    }

    /// 跨版本账本键必须带源 region 前缀，同版本必须保持原键。
    ///
    /// 两个方向都要钉住：加前缀是为了「CN 的 uid-a」与「Global 的 uid-a」不共用登记；
    /// 同版本不加是为了既有账本不失配（否则老用户会被判成没复制过而重复复制）。
    #[test]
    fn cross_region_ledger_key_is_namespaced_by_source_region() {
        let same = copy_ledger_key_for(Region::Cn, Region::Cn, "uid-a", "uid-b", "cid-1");
        let cross = copy_ledger_key_for(Region::Cn, Region::Global, "uid-a", "uid-b", "cid-1");
        let reverse = copy_ledger_key_for(Region::Global, Region::Cn, "uid-a", "uid-b", "cid-1");

        assert_eq!(
            same,
            copy_ledger_key("uid-a", "uid-b", "cid-1"),
            "同版本键不得变"
        );
        assert_ne!(same, cross, "跨版本必须与同版本区分");
        assert_ne!(cross, reverse, "方向不同必须是不同条目");
        assert!(cross.starts_with("cn\u{1f}"), "前缀应为源 region: {cross}");
        assert!(
            reverse.starts_with("global\u{1f}"),
            "前缀应为源 region: {reverse}"
        );
    }

    /// 会话正文副本必须落在**目标**版本的 projects 下。
    ///
    /// 若沿用源目录，副本会写进源版本目录，目标版本的 WorkBuddy 根本看不到它 ——
    /// 这正是「跨版本不支持」时期最隐蔽的失败形态（不报错，只是没搬过去）。
    #[test]
    fn cross_region_jsonl_copy_lands_in_target_region_projects() {
        // ⚠️ `session_data_dir` 是**无参全局路径函数**（每次调用都重读 `BUDDY_SWITCH_HOME`）。
        //    本用例原先在断言两侧各求值一次 ⇒ 并行单测里只要有别的用例换了 home，
        //    两次就会读到**两个不同的根** ⇒「单独跑绿、全量跑红」。
        //    这正是本仓记过四次的「假失败」模式（确定性缺陷，不是竞态）。
        //    ⇒ 用 `HomeOverrideGuard` 把 home **钉住**，两次求值必然同源。
        //    ⚠️ 不要在这里再手动 `env_lock()` —— `set()` 内部已经取了，不可重入会自锁死。
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-session-paths-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let _guard = crate::modules::config::HomeOverrideGuard::set(&dir);

        let src = session_data_dir(Region::Cn)
            .join("projects")
            .join("ws")
            .join("cid-1.jsonl");

        let same = target_jsonl_path_for(Region::Cn, Region::Cn, &src, "new-1");
        assert_eq!(
            same,
            session_data_dir(Region::Cn)
                .join("projects")
                .join("ws")
                .join("new-1.jsonl"),
            "同版本必须原地换名，行为零变化"
        );

        let cross = target_jsonl_path_for(Region::Cn, Region::Global, &src, "new-1");
        assert_eq!(
            cross,
            session_data_dir(Region::Global)
                .join("projects")
                .join("ws")
                .join("new-1.jsonl"),
            "跨版本必须换到目标版本目录"
        );
        assert_ne!(same, cross);

        drop(_guard);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 账本读写往返：写入后能读回，且未命中项返回 None。
    ///
    /// 全程只操作临时文件，**不得触碰真实 `~/.workbuddy` 账本**。
    #[test]
    fn copy_ledger_roundtrip_and_miss() {
        let region = Region::Cn;
        let dir = std::env::temp_dir().join(format!(
            "buddy_switch_ledger_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(COPY_LEDGER_FILE);

        assert!(
            load_copy_ledger_at(&path).is_empty(),
            "账本不存在时应视为空"
        );

        assert!(record_copy_ledger_at(
            region,
            region,
            Some(&path),
            "uid-a",
            "uid-b",
            "cid-1",
            "new-1"
        ));

        let reloaded = load_copy_ledger_at(&path);
        assert_eq!(
            reloaded
                .get(&copy_ledger_key("uid-a", "uid-b", "cid-1"))
                .and_then(Value::as_str),
            Some("new-1")
        );
        assert!(
            reloaded
                .get(&copy_ledger_key("uid-a", "uid-b", "other"))
                .is_none(),
            "未登记的源会话不得命中"
        );

        // 同一键再次登记应覆盖而不是新增条目。
        assert!(record_copy_ledger_at(
            region,
            region,
            Some(&path),
            "uid-a",
            "uid-b",
            "cid-1",
            "new-2"
        ));
        let overwritten = load_copy_ledger_at(&path);
        assert_eq!(overwritten.len(), 1, "同一键不得产生第二条");
        assert_eq!(
            overwritten
                .get(&copy_ledger_key("uid-a", "uid-b", "cid-1"))
                .and_then(Value::as_str),
            Some("new-2")
        );

        // 测试过程不得在真实数据目录留下账本。
        assert!(
            !copy_ledger_path_for(region).exists() || copy_ledger_path_for(region).is_file(),
            "账本路径形态异常"
        );

        std::fs::remove_dir_all(dir).unwrap();
    }

    // -----------------------------------------------------------------------
    // 降级路径：db 不可读 / 为空时从 projects 目录扫描 jsonl
    // -----------------------------------------------------------------------
    //
    // 这些测试把进程级 home 重定向到**临时目录**（via `HomeOverrideGuard`，drop 时
    // 还原），绝不触碰真实 `~/.workbuddy{,-ai}`。home 是进程级全局状态，故一律先取
    // `env_lock`（已在 `HomeOverrideGuard::set` 内串行化），避免与并行测试互相踩踏。

    /// 在临时目录建一个「已存在」的 home（validate_home_override 要求绝对且已存在）。
    fn make_temp_home(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "buddy_switch_fb_{}_{label}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 删掉临时 home；失败忽略（仅泄漏临时文件，不影响断言）。
    fn cleanup_temp_home(dir: &Path) {
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 建一个合法 sessions 表，写入若干属于 `uid` 的未删除会话。
    fn create_sessions_db(db: &Path, uid: &str, rows: &[(&str, &str, &str)]) {
        if let Some(parent) = db.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let conn = Connection::open(db).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL,
                title TEXT,
                cwd TEXT,
                created_at INTEGER,
                updated_at INTEGER,
                deleted_at INTEGER
            );",
        )
        .unwrap();
        for (cid, cwd, title) in rows {
            conn.execute(
                "INSERT INTO sessions (id, user_id, title, cwd, created_at, updated_at, deleted_at)
                 VALUES (?1, ?2, ?3, ?4, 1000, 2000, NULL)",
                rusqlite::params![cid, uid, title, cwd],
            )
            .unwrap();
        }
    }

    /// db 完全缺失 → 降级扫描 projects → source == "scan"，并列出 jsonl 会话。
    ///
    /// 这正是用户现场的根因：workbuddy.db 损坏后 UI 误判「账号无会话」、禁用复制。
    /// 降级路径必须让 UI 仍能看到（至少）jsonl 里存在的会话。
    #[test]
    fn list_sessions_falls_back_to_scan_when_db_missing() {
        let home = make_temp_home("missing-db");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        // 只放 jsonl，不放 workbuddy.db
        let ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(
            ws.join("cid-A.jsonl"),
            "{\"cwd\":\"/proj/alpha\",\"title\":\"Alpha 会话\"}\n",
        )
        .unwrap();

        let resp = list_sessions_with_fallback_for(Region::Cn, "uid-x");
        assert_eq!(
            resp.get("source").and_then(Value::as_str),
            Some("scan"),
            "db 缺失应降级到 scan"
        );
        let sessions = resp.get("sessions").and_then(Value::as_array).unwrap();
        assert_eq!(sessions.len(), 1, "应扫描到 1 个 jsonl 会话");
        let s = &sessions[0];
        assert_eq!(s.get("id").and_then(Value::as_str), Some("cid-A"));
        assert_eq!(s.get("title").and_then(Value::as_str), Some("Alpha 会话"));
        assert_eq!(s.get("cwd").and_then(Value::as_str), Some("/proj/alpha"));
        assert_eq!(
            s.get("degraded").and_then(Value::as_bool),
            Some(true),
            "扫描得到的会话应标 degraded"
        );
        assert!(resp.get("warning").is_some(), "降级应给出 warning");
        cleanup_temp_home(&home);
    }

    /// db 存在但**不是合法 sqlite**（磁盘镜像损坏）→ 同样降级到 scan。
    ///
    /// 死磕这条：真实 bug 就是 `database disk image is malformed`。必须证明「损坏」
    /// 不再被静默成空数组，而是走 scan 降级。
    #[test]
    fn list_sessions_falls_back_to_scan_when_db_corrupt() {
        let home = make_temp_home("corrupt-db");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        std::fs::create_dir_all(home.join(".workbuddy")).unwrap();
        std::fs::write(
            home.join(".workbuddy").join("workbuddy.db"),
            b"this is not a sqlite database file at all",
        )
        .unwrap();
        let ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(
            ws.join("cid-B.jsonl"),
            "{\"cwd\":\"/proj/beta\",\"title\":\"Beta\"}\n",
        )
        .unwrap();

        let resp = list_sessions_with_fallback_for(Region::Cn, "uid-x");
        assert_eq!(
            resp.get("source").and_then(Value::as_str),
            Some("scan"),
            "损坏 db 必须降级到 scan，而不是静默空数组"
        );
        assert_eq!(
            resp.get("sessions")
                .and_then(Value::as_array)
                .unwrap()
                .len(),
            1
        );
        cleanup_temp_home(&home);
    }

    /// db 可读且有该账号的会话 → source == "db"，**不**重复列出 projects 里的 jsonl。
    ///
    /// 证明正常路径优先级最高，降级只是兜底；否则 db 行与扫描结果会重复。
    #[test]
    fn list_sessions_prefers_db_when_readable() {
        let home = make_temp_home("db-ok");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        create_sessions_db(
            &home.join(".workbuddy").join("workbuddy.db"),
            "uid-x",
            &[("cid-DB", "/proj/db", "DB 会话")],
        );
        // 同时放一个其它 cid 的 jsonl：db 优先，绝不应被重复列。
        let ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(
            ws.join("cid-OTHER.jsonl"),
            "{\"cwd\":\"/x\",\"title\":\"X\"}\n",
        )
        .unwrap();

        let resp = list_sessions_with_fallback_for(Region::Cn, "uid-x");
        assert_eq!(resp.get("source").and_then(Value::as_str), Some("db"));
        let sessions = resp.get("sessions").and_then(Value::as_array).unwrap();
        assert_eq!(sessions.len(), 1, "只应列 db 中的 1 条，jsonl 不重复");
        assert_eq!(
            sessions[0].get("id").and_then(Value::as_str),
            Some("cid-DB")
        );
        assert_eq!(
            sessions[0].get("degraded").and_then(Value::as_bool),
            None,
            "db 源不应标 degraded"
        );
        assert!(resp.get("warning").is_none(), "db 源不应有 warning");
        cleanup_temp_home(&home);
    }

    /// ★ 客户端某些版本把会话行的 `user_id` 落成**空串**（2026-09-23 实测：本机 116/116 全为空串）
    /// ⇒ 严格匹配 0 行时必须放宽到「空归属」行，否则 UI 会静默显示「当前账号暂无会话」并禁用复制。
    #[test]
    fn list_sessions_widens_scope_when_strict_uid_matches_nothing() {
        let home = make_temp_home("uid-empty");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        // 库里的行归属为空串，而当前登录 uid 是真实 uuid。
        create_sessions_db(
            &home.join(".workbuddy").join("workbuddy.db"),
            "",
            &[("cid-EMPTY-UID", "/proj/empty", "空归属会话")],
        );

        let resp = list_sessions_with_fallback_for(Region::Cn, "uid-real");
        assert_eq!(
            resp.get("source").and_then(Value::as_str),
            Some("db"),
            "空归属行仍属 db 源"
        );
        let sessions = resp.get("sessions").and_then(Value::as_array).unwrap();
        assert_eq!(
            sessions.len(),
            1,
            "严格匹配为空时应放宽到空归属行，而不是报告「账号无会话」"
        );
        assert_eq!(
            sessions[0].get("id").and_then(Value::as_str),
            Some("cid-EMPTY-UID")
        );
        cleanup_temp_home(&home);
    }

    /// 负向对照：放宽**不得**扩到别的账号 —— 库里只有别人的（非空 uid）会话时仍应视为无会话。
    #[test]
    fn list_sessions_does_not_widen_to_other_accounts() {
        let home = make_temp_home("uid-other");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        create_sessions_db(
            &home.join(".workbuddy").join("workbuddy.db"),
            "uid-someone-else",
            &[("cid-OTHER-UID", "/proj/other", "别人的会话")],
        );

        let resp = list_sessions_with_fallback_for(Region::Cn, "uid-real");
        let sessions = resp.get("sessions").and_then(Value::as_array).unwrap();
        assert!(
            sessions.is_empty(),
            "别人的账号（非空 uid）不得被放宽列出来"
        );
        cleanup_temp_home(&home);
    }

    /// 部分命中：库里既有当前账号的行、又有旧「空归属」行 ⇒ 两类都必须列出（**并集**）。
    ///
    /// 这正是用户现场恢复索引后的形态：新会话带真实 uid、旧会话 `user_id` 为空串。
    /// 若只做「严格命中 0 行才放宽」，这类库仍然列不出旧会话。
    #[test]
    fn list_sessions_unions_own_rows_with_legacy_empty_uid_rows() {
        let home = make_temp_home("uid-mixed");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        let db = home.join(".workbuddy").join("workbuddy.db");
        create_sessions_db(&db, "uid-mine", &[("cid-MINE", "/proj/mine", "我的会话")]);
        // 追加一条旧「空归属」行（不能复用 create_sessions_db：表已存在）。
        let conn = Connection::open(&db).unwrap();
        conn.execute(
            "INSERT INTO sessions (id, user_id, title, cwd, created_at, updated_at, deleted_at)
             VALUES ('cid-LEGACY', '', '旧会话', '/proj/legacy', 1000, 3000, NULL)",
            [],
        )
        .unwrap();
        drop(conn);

        let resp = list_sessions_with_fallback_for(Region::Cn, "uid-mine");
        let sessions = resp.get("sessions").and_then(Value::as_array).unwrap();
        let ids: Vec<&str> = sessions
            .iter()
            .filter_map(|s| s.get("id").and_then(Value::as_str))
            .collect();
        assert!(ids.contains(&"cid-MINE"), "当前账号自己的会话必须列出");
        assert!(
            ids.contains(&"cid-LEGACY"),
            "旧空归属会话必须一并列出（并集）"
        );
        assert_eq!(sessions.len(), 2, "并集不得产生重复行");
        cleanup_temp_home(&home);
    }

    /// 数据目录里连 `workbuddy.db` / `projects/` 都没有 → source == "no-dir"。
    ///
    /// 现场（2026-09-23）：客户端重装把 `~/.workbuddy` 重建为空，UI 却显示「当前账号暂无会话」
    /// —— 用户以为账号没会话，实际是整个数据目录空了。两种情形必须能分辨。
    #[test]
    fn list_sessions_reports_no_dir_when_data_dir_is_gone() {
        let home = make_temp_home("no-dir");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        let resp = list_sessions_with_fallback_for(Region::Cn, "uid-x");
        assert_eq!(resp.get("source").and_then(Value::as_str), Some("no-dir"));
        assert_eq!(
            resp.get("sessions")
                .and_then(Value::as_array)
                .unwrap()
                .len(),
            0
        );
        cleanup_temp_home(&home);
    }

    /// 数据目录在、库也在，只是当前账号没有会话 → source == "empty"
    /// （UI 这才显示「当前账号暂无会话」，措辞必须与 no-dir 区分）。
    #[test]
    fn list_sessions_reports_empty_when_db_exists_but_has_no_sessions() {
        let home = make_temp_home("empty");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        // 合法空库：表在、行数为 0。
        create_sessions_db(&home.join(".workbuddy").join("workbuddy.db"), "uid-x", &[]);
        let resp = list_sessions_with_fallback_for(Region::Cn, "uid-x");
        assert_eq!(resp.get("source").and_then(Value::as_str), Some("empty"));
        assert_eq!(
            resp.get("sessions")
                .and_then(Value::as_array)
                .unwrap()
                .len(),
            0
        );
        cleanup_temp_home(&home);
    }

    /// 扫描应跳过 Claw 工作区，与 db 版语义对齐。
    #[test]
    fn scan_skips_claw_workspaces() {
        let home = make_temp_home("claw");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        let ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(
            ws.join("cid-normal.jsonl"),
            "{\"cwd\":\"/proj/normal\",\"title\":\"N\"}\n",
        )
        .unwrap();
        std::fs::write(
            ws.join("cid-claw.jsonl"),
            "{\"cwd\":\"/proj/Claw\",\"title\":\"C\"}\n",
        )
        .unwrap();

        let sessions = scan_sessions_from_jsonl_for(Region::Cn);
        assert_eq!(sessions.len(), 1, "Claw 工作区必须被跳过");
        assert_eq!(
            sessions[0].get("id").and_then(Value::as_str),
            Some("cid-normal")
        );
        cleanup_temp_home(&home);
    }

    /// ★ 子代理记录不是会话：`projects/<ws>/<cid>/subagents/agent-*.jsonl` 必须被跳过。
    ///
    /// 实测现场（2026-09-24）：国内版 `projects/` 下 391 个真会话旁边躺着 **81 个**子代理文件。
    /// 无界递归会把它们当成会话，切换弹窗里凭空多出几十条 `agent-xxxx`。
    #[test]
    fn scan_skips_subagent_transcripts() {
        let home = make_temp_home("subagent");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        let ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(
            ws.join("cid-real.jsonl"),
            "{\"cwd\":\"/proj/real\",\"aiTitle\":\"真会话\"}\n",
        )
        .unwrap();
        // 更深一层：<cid>/subagents/agent-*.jsonl（子代理记录）
        let sub = ws.join("cid-real").join("subagents");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(
            sub.join("agent-6a07c65d.jsonl"),
            "{\"cwd\":\"/proj/real\",\"aiTitle\":\"子代理\"}\n",
        )
        .unwrap();

        let sessions = scan_sessions_from_jsonl_for(Region::Cn);
        let ids: Vec<&str> = sessions
            .iter()
            .filter_map(|s| s.get("id").and_then(Value::as_str))
            .collect();
        assert_eq!(ids, vec!["cid-real"], "只应列出真会话，子代理记录必须跳过");
        cleanup_temp_home(&home);
    }

    /// 扫描从 jsonl 首行解析 cwd / title；缺字段时用「(无标题)」。
    #[test]
    fn scan_parses_cwd_and_title_from_jsonl() {
        let home = make_temp_home("meta");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        let ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        // 首行是纯数据行（无 cwd/title），meta 写在第二行 —— 容忍前几行。
        std::fs::write(
            ws.join("cid-meta.jsonl"),
            "{\"role\":\"user\",\"content\":\"hi\"}\n{\"cwd\":\"/proj/m\",\"title\":\"M 会话\"}\n",
        )
        .unwrap();
        // 首行无任何可解析字段 → 标题回退「(无标题)」。
        std::fs::write(ws.join("cid-anon.jsonl"), "{\"role\":\"assistant\"}\n").unwrap();

        let mut sessions = scan_sessions_from_jsonl_for(Region::Cn);
        // 按 id 查表更稳（mtime 在新文件上等同，顺序不可靠）。
        sessions.sort_by_key(|s| {
            s.get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        });
        assert_eq!(sessions.len(), 2);
        let by_id: std::collections::HashMap<String, Value> = sessions
            .iter()
            .map(|s| {
                (
                    s.get("id").and_then(Value::as_str).unwrap().to_string(),
                    s.clone(),
                )
            })
            .collect();
        let meta = by_id.get("cid-meta").unwrap();
        assert_eq!(meta.get("cwd").and_then(Value::as_str), Some("/proj/m"));
        assert_eq!(meta.get("title").and_then(Value::as_str), Some("M 会话"));
        let anon = by_id.get("cid-anon").unwrap();
        assert_eq!(
            anon.get("title").and_then(Value::as_str),
            Some("(无标题)"),
            "无标题应回退占位符"
        );
        cleanup_temp_home(&home);
    }

    /// **真实 jsonl 格式**：`cwd` 在**每一行**上，标题字段叫 `aiTitle`（实测在第 3 行）。
    ///
    /// 这条用例锁的就是当年那个缺陷：旧实现找的是 `title` 字段，真实文件里根本没有
    /// ⇒ 每个会话都退化成「(无标题)」，而单测用的自制 fixture 恰好有 `title` ⇒ 全绿。
    #[test]
    fn scan_reads_real_format_ai_title() {
        let home = make_temp_home("real-fmt");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        let ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        // 逐行模仿实测格式：第 1 行 message 带 cwd，第 2 行无标题，第 3 行 ai-title 带 aiTitle。
        std::fs::write(
            ws.join("cid-real.jsonl"),
            concat!(
                "{\"type\":\"message\",\"cwd\":\"/proj/real\",\"role\":\"user\",\"content\":\"hi\"}\n",
                "{\"type\":\"message\",\"cwd\":\"/proj/real\",\"role\":\"assistant\",\"content\":\"yo\"}\n",
                "{\"type\":\"ai-title\",\"cwd\":\"/proj/real\",\"aiTitle\":\"真实自动标题\"}\n",
            ),
        )
        .unwrap();

        let sessions = scan_sessions_from_jsonl_for(Region::Cn);
        assert_eq!(sessions.len(), 1);
        assert_eq!(
            sessions[0].get("cwd").and_then(Value::as_str),
            Some("/proj/real")
        );
        assert_eq!(
            sessions[0].get("title").and_then(Value::as_str),
            Some("真实自动标题"),
            "标题必须取自 aiTitle（真实格式），不是 title"
        );
        cleanup_temp_home(&home);
    }

    /// 用户改过名的会话以 `customTitle` 为准 —— 与 db 版 [`session_display_title`] 同优先级。
    #[test]
    fn scan_prefers_custom_title_over_ai_title() {
        let home = make_temp_home("custom-title");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        let ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        // customTitle 实测出现得很靠后（第 56 行），这里刻意也放远一点，顺便验证窗口够宽。
        let mut body = String::from(
            "{\"type\":\"message\",\"cwd\":\"/proj/c\",\"role\":\"user\",\"content\":\"hi\"}\n\
             {\"type\":\"ai-title\",\"cwd\":\"/proj/c\",\"aiTitle\":\"自动标题\"}\n",
        );
        for i in 0..40 {
            body.push_str(&format!(
                "{{\"type\":\"message\",\"cwd\":\"/proj/c\",\"role\":\"assistant\",\"content\":\"line {i}\"}}\n"
            ));
        }
        body.push_str(
            "{\"type\":\"custom-title\",\"cwd\":\"/proj/c\",\"customTitle\":\"我改的名字\"}\n",
        );
        std::fs::write(ws.join("cid-custom.jsonl"), body).unwrap();

        let sessions = scan_sessions_from_jsonl_for(Region::Cn);
        assert_eq!(sessions.len(), 1);
        assert_eq!(
            sessions[0].get("title").and_then(Value::as_str),
            Some("我改的名字"),
            "customTitle 优先于 aiTitle"
        );
        cleanup_temp_home(&home);
    }

    /// 头部读取有**行数**上限：元数据落在 128 行之后就读不到（回退「(无标题)」）。
    ///
    /// 这是刻意的成本闸 —— 一行的**字节**长度不受控，只靠字节上限会被一行超长内容拖死。
    #[test]
    fn scan_stops_at_line_cap() {
        let home = make_temp_home("line-cap");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        let ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let mut body = String::new();
        for i in 0..200 {
            body.push_str(&format!(
                "{{\"type\":\"message\",\"role\":\"user\",\"n\":{i}}}\n"
            ));
        }
        body.push_str("{\"cwd\":\"/proj/late\",\"aiTitle\":\"来晚了\"}\n");
        std::fs::write(ws.join("cid-late.jsonl"), body).unwrap();

        let sessions = scan_sessions_from_jsonl_for(Region::Cn);
        assert_eq!(sessions.len(), 1);
        assert_eq!(
            sessions[0].get("title").and_then(Value::as_str),
            Some("(无标题)"),
            "第 201 行的元数据不该被读到"
        );
        cleanup_temp_home(&home);
    }

    /// 头部读取有**字节**上限：前 100 行各 1KB（≈100KB > 64KB）时，第 101 行的元数据读不到。
    ///
    /// 与上一条互补：这条里行数（101 < 128）没超，**只有**字节上限生效 ⇒ 两条分别锁定两个闸。
    #[test]
    fn scan_stops_at_byte_cap() {
        let home = make_temp_home("byte-cap");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        let ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let filler = "x".repeat(1000);
        let mut body = String::new();
        for i in 0..100 {
            body.push_str(&format!(
                "{{\"type\":\"message\",\"role\":\"user\",\"n\":{i},\"pad\":\"{filler}\"}}\n"
            ));
        }
        body.push_str("{\"cwd\":\"/proj/far\",\"aiTitle\":\"太远了\"}\n");
        std::fs::write(ws.join("cid-far.jsonl"), body).unwrap();

        let sessions = scan_sessions_from_jsonl_for(Region::Cn);
        assert_eq!(sessions.len(), 1);
        assert_eq!(
            sessions[0].get("title").and_then(Value::as_str),
            Some("(无标题)")
        );
        assert_eq!(sessions[0].get("cwd").and_then(Value::as_str), Some(""));
        cleanup_temp_home(&home);
    }

    /// 头部有**非 JSON** 噪声（真实文件首行可能是半截 / 非 JSON）时不能整条丢弃，
    /// 后续行的元数据仍要能解析出来。
    #[test]
    fn scan_tolerates_garbage_head_lines() {
        let home = make_temp_home("garbage-head");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        let ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(
            ws.join("cid-garbage.jsonl"),
            "not json at all\n\n{\"cwd\":\"/proj/g\"}\n{\"aiTitle\":\"幸存标题\"}\n",
        )
        .unwrap();

        let sessions = scan_sessions_from_jsonl_for(Region::Cn);
        assert_eq!(sessions.len(), 1);
        assert_eq!(
            sessions[0].get("cwd").and_then(Value::as_str),
            Some("/proj/g")
        );
        assert_eq!(
            sessions[0].get("title").and_then(Value::as_str),
            Some("幸存标题")
        );
        cleanup_temp_home(&home);
    }

    /// 跨 region 扫描隔离：Global 的 projects 不应出现在 CN 的扫描结果里。
    #[test]
    fn scan_is_region_scoped() {
        let home = make_temp_home("region-scope");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        let cn_ws = home.join(".workbuddy").join("projects").join("ws");
        let g_ws = home.join(".workbuddy-ai").join("projects").join("ws");
        std::fs::create_dir_all(&cn_ws).unwrap();
        std::fs::create_dir_all(&g_ws).unwrap();
        std::fs::write(
            cn_ws.join("cid-cn.jsonl"),
            "{\"cwd\":\"/cn\",\"title\":\"C\"}\n",
        )
        .unwrap();
        std::fs::write(
            g_ws.join("cid-g.jsonl"),
            "{\"cwd\":\"/g\",\"title\":\"G\"}\n",
        )
        .unwrap();

        let cn = scan_sessions_from_jsonl_for(Region::Cn);
        assert_eq!(cn.len(), 1);
        assert_eq!(cn[0].get("id").and_then(Value::as_str), Some("cid-cn"));
        let g = scan_sessions_from_jsonl_for(Region::Global);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].get("id").and_then(Value::as_str), Some("cid-g"));
        cleanup_temp_home(&home);
    }

    /// 复制降级：源 jsonl 存在但 workbuddy.db 缺失 → 仍复制正文，索引行写不进时给 warning。
    ///
    /// 这对应「目标账号 db 也坏了」的最坏情形：jsonl 正文仍落到目标账号，但**索引行写不了**。
    /// ★ 这里断言的是「报告必须说实话」（`sessionRowWritten: false` + 可诊断的
    /// `sessionRowError` + 批次 `failed`），**不是**「重启客户端会自动重建索引」——
    /// 那条旧承诺从未成立，客户端不会从 jsonl 反推索引（issue #146）。
    #[test]
    fn copy_session_degrades_when_db_missing() {
        let home = make_temp_home("copy-degraded");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        // 源 region 放 jsonl，但**没有** workbuddy.db（既不读索引、也写不进目标索引）。
        let src_ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&src_ws).unwrap();
        std::fs::write(
            src_ws.join("cid-S.jsonl"),
            "{\"cwd\":\"/proj/s\",\"title\":\"S\",\"sessionId\":\"cid-S\"}\n",
        )
        .unwrap();

        let result =
            copy_session_to_user_cross(Region::Cn, Region::Cn, "cid-S", "uid-src", "uid-dst")
                .expect("降级复制不应报错");
        assert_eq!(
            result.get("jsonlCopied").and_then(Value::as_bool),
            Some(true),
            "jsonl 必须被复制"
        );
        assert_eq!(
            result.get("sessionRowWritten").and_then(Value::as_bool),
            Some(false),
            "db 缺失则索引行没写"
        );
        assert_eq!(
            result.get("mappingWritten").and_then(Value::as_bool),
            Some(false),
            "edge_sync 映射库缺失则注册失败（不致命）"
        );
        assert!(
            result.get("warning").is_some(),
            "应给出降级 warning（索引未写入），但**不得**承诺重启后客户端会重建索引"
        );
        assert!(
            result.get("sessionRowError").is_some(),
            "失败原因必须可诊断，不能只留一句泛化 warning"
        );
        assert_eq!(
            result.get("failed").and_then(Value::as_bool),
            Some(true),
            "索引行写失败时整批必须标记 failed"
        );
        assert_eq!(
            result.get("deduplicated").and_then(Value::as_bool),
            Some(false)
        );

        // 副本应落在同版本 projects 下、使用新 cid。
        let copied = std::fs::read_dir(&src_ws)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .any(|name| name.ends_with(".jsonl") && name != "cid-S.jsonl");
        assert!(copied, "应生成新 cid 的 jsonl 副本");
        cleanup_temp_home(&home);
    }

    /// ★ issue #146 回归：源账号在 `sessions` 表里没有该 cid 的行（全新账号 / 列表来自
    /// jsonl 反扫），复制必须**合成**索引行 —— 只复制正文会让目标账号永远「暂无任务」。
    #[test]
    fn copy_synthesizes_index_row_when_source_row_missing() {
        let home = make_temp_home("copy-synth-row");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        let ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(
            ws.join("cid-S.jsonl"),
            "{\"cwd\":\"/proj/s\",\"title\":\"S\",\"sessionId\":\"cid-S\"}\n",
        )
        .unwrap();
        // 目标库存在，但 `cid-S` 属于别的账号（源账号是全新的，库里没有它的行）。
        let db = workbuddy_db_path_for(Region::Cn);
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL,
                cwd TEXT,
                title TEXT,
                status TEXT,
                transport TEXT,
                created_at INTEGER,
                updated_at INTEGER,
                deleted_at INTEGER
            );",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions (id, user_id, cwd, title, status, transport, created_at, updated_at)
             VALUES ('cid-S', 'uid-other', '/x', 'old', 'completed', 'local', 1, 1)",
            [],
        )
        .unwrap();
        drop(conn);

        let result =
            copy_session_to_user_cross(Region::Cn, Region::Cn, "cid-S", "uid-src", "uid-dst")
                .expect("复制不应报错");
        assert_eq!(
            result.get("sessionRowWritten").and_then(Value::as_bool),
            Some(true),
            "源行缺失时必须合成索引行：{result}"
        );
        assert!(result.get("sessionRowError").is_none(), "{result}");
        assert!(result.get("failed").is_none(), "{result}");

        let conn = Connection::open(&db).unwrap();
        let (count, cwd): (i64, String) = conn
            .query_row(
                "SELECT COUNT(*), COALESCE(MAX(cwd), '') FROM sessions WHERE user_id = 'uid-dst'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(count, 1, "目标账号必须拿到 1 条索引行");
        assert_eq!(cwd, "/proj/s", "cwd 应从 jsonl 取，供客户端工作区分组");
        cleanup_temp_home(&home);
    }

    /// 复制降级：源 db 损坏（读不到 cwd）→ 从 jsonl 推断 Claw，Claw 仍被拒绝。
    #[test]
    fn copy_session_rejects_claw_even_when_db_corrupt() {
        let home = make_temp_home("copy-claw");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        std::fs::create_dir_all(home.join(".workbuddy")).unwrap();
        std::fs::write(
            home.join(".workbuddy").join("workbuddy.db"),
            b"corrupt sqlite",
        )
        .unwrap();
        let src_ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&src_ws).unwrap();
        std::fs::write(
            src_ws.join("cid-claw.jsonl"),
            "{\"cwd\":\"/proj/Claw\",\"title\":\"C\"}\n",
        )
        .unwrap();

        let err =
            copy_session_to_user_cross(Region::Cn, Region::Cn, "cid-claw", "uid-src", "uid-dst")
                .expect_err("Claw 工作区必须被拒绝");
        assert!(err.contains("Claw"), "拒绝原因应为 Claw: {err}");
        cleanup_temp_home(&home);
    }

    /// 损坏的账本必须退化为「无登记」而不是报错或丢弃已有副本。
    #[test]
    fn corrupt_copy_ledger_is_treated_as_empty() {
        let dir = std::env::temp_dir().join(format!(
            "buddy_switch_ledger_corrupt_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(COPY_LEDGER_FILE);

        for payload in ["not-json", "[1,2,3]", "\"text\"", "null", ""] {
            std::fs::write(&path, payload).unwrap();
            assert!(
                load_copy_ledger_at(&path).is_empty(),
                "损坏内容应视为空账本：{payload}"
            );
        }

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★ P8 T02：账本边 → 连通分量（副本组）；只读、只回 ledger 里确有的字段。
    ///
    /// 可证伪：把 `replica_groups_from_ledger` 改成「每条边各成一组」（不连通），
    /// 「共享源会话的两条边应合成一组」即红；把返回值加上 `title` 等臆造字段，
    /// 「副本行只应有三个字段」即红。
    #[test]
    fn replica_groups_connect_edges_into_components() {
        let dir = std::env::temp_dir().join(format!(
            "buddy_switch_replica_groups_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(COPY_LEDGER_FILE);
        let ledger = json!({
            copy_ledger_key("uid-a", "uid-b", "cid-1"): "new-1",
            copy_ledger_key("uid-a", "uid-c", "cid-1"): "new-2",
            copy_ledger_key("uid-x", "uid-y", "cid-9"): "new-9",
        });
        std::fs::write(&path, serde_json::to_string(&ledger).unwrap()).unwrap();

        let out = list_replica_groups_at(Region::Cn, Some(&path));
        assert_eq!(out.get("source").and_then(Value::as_str), Some("ledger"));
        let groups = out.get("groups").and_then(Value::as_array).unwrap();
        assert_eq!(groups.len(), 2, "共享源会话的两条边应连通成一组");

        // 第一组：uid-a 的 cid-1 复制到 uid-b / uid-c ⇒ 三个顶点（组键 = 字典序最小顶点）。
        let first = &groups[0];
        assert_eq!(
            first.get("key").and_then(Value::as_str),
            Some(replica_vertex_key("uid-a", "cid-1").as_str()),
            "组键应取分量内字典序最小的顶点"
        );
        let replicas = first.get("replicas").and_then(Value::as_array).unwrap();
        assert_eq!(replicas.len(), 3, "共享源会话应连通成 3 个顶点");
        let has = |uid: &str, cid: &str| {
            replicas.iter().any(|r| {
                r.get("accountUid").and_then(Value::as_str) == Some(uid)
                    && r.get("sessionId").and_then(Value::as_str) == Some(cid)
            })
        };
        assert!(has("uid-a", "cid-1"), "源端顶点");
        assert!(has("uid-b", "new-1"), "目标端顶点");
        assert!(has("uid-c", "new-2"), "第二个目标端顶点");

        // 只回 ledger 里确有的字段（后端**不臆造** title / updatedAt / hasHistory）。
        for replica in replicas {
            let obj = replica.as_object().unwrap();
            assert_eq!(obj.len(), 3, "副本行只应有 accountUid / sessionId / region");
            assert!(obj.contains_key("accountUid"));
            assert!(obj.contains_key("sessionId"));
            assert_eq!(obj.get("region").and_then(Value::as_str), Some("cn"));
        }

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★ P8 T02：跨 region 四元键**不引入**；缺失 / 空账本 ⇒ `source: "empty"`。
    ///
    /// 可证伪：让 `parse_copy_ledger_key_same_region` 接受四元键（去掉长度判断），
    /// 第二条断言即红（跨 region 边会被引入）。
    #[test]
    fn replica_groups_ignore_cross_region_and_empty_ledger() {
        let dir = std::env::temp_dir().join(format!(
            "buddy_switch_replica_groups_cross_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(COPY_LEDGER_FILE);

        // 文件缺失 ⇒ 空。
        let missing = dir.join("nope.json");
        let out = list_replica_groups_at(Region::Cn, Some(&missing));
        assert_eq!(out.get("source").and_then(Value::as_str), Some("empty"));
        assert!(out
            .get("groups")
            .and_then(Value::as_array)
            .unwrap()
            .is_empty());

        // 只有跨 region 四元键（带源 region 前缀）⇒ 本期不引入 ⇒ 空。
        let cross = json!({
            copy_ledger_key_for(Region::Global, Region::Cn, "uid-a", "uid-b", "cid-1"): "new-1",
        });
        std::fs::write(&path, serde_json::to_string(&cross).unwrap()).unwrap();
        let out = list_replica_groups_at(Region::Cn, Some(&path));
        assert_eq!(
            out.get("source").and_then(Value::as_str),
            Some("empty"),
            "跨 region 边本期不引入"
        );
        assert!(out
            .get("groups")
            .and_then(Value::as_array)
            .unwrap()
            .is_empty());

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// issue #203: the replica page reads the copy ledger, but client-side session
    /// deletion does not remove ledger edges. Cleanup may remove only members that
    /// are proven absent; cross-region and malformed keys are never inferred.
    ///
    /// Falsifiable: removing the existence check deletes live rows (first assert
    /// turns red); accepting four-part cross-region keys turns the last asserts red.
    #[test]
    fn prune_deleted_replica_edges_removes_only_confirmed_missing_members() {
        let root = std::env::temp_dir().join(format!(
            "buddy_switch_prune_replicas_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let projects = root.join("projects").join("workspace");
        std::fs::create_dir_all(&projects).unwrap();
        for cid in ["src-live", "dst-live"] {
            std::fs::write(
                projects.join(format!("{cid}.jsonl")),
                "{\"type\":\"message\"}\n",
            )
            .unwrap();
        }
        let db_path = root.join("workbuddy.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, user_id TEXT, deleted_at INTEGER);\
                 INSERT INTO sessions VALUES ('src-live','uid-a',NULL);\
                 INSERT INTO sessions VALUES ('dst-live','uid-b',NULL);\
                 INSERT INTO sessions VALUES ('dst-deleted','uid-b',12345);",
            )
            .unwrap();
        }
        let ledger_path = root.join(COPY_LEDGER_FILE);
        let keep_live = copy_ledger_key("uid-a", "uid-b", "src-live");
        let drop_source_only = copy_ledger_key("uid-a", "uid-b", "src-only");
        let drop_target = copy_ledger_key("uid-a", "uid-b", "dst-deleted");
        let drop_orphan = copy_ledger_key("uid-a", "uid-c", "dst-orphan");
        let cross_region = copy_ledger_key_for(Region::Global, Region::Cn, "uid-a", "uid-b", "x");
        let malformed = "not-a-ledger-key".to_string();
        let ledger = json!({
            keep_live.clone(): "dst-live",
            drop_source_only.clone(): "dst-missing-1",
            drop_target.clone(): "dst-deleted",
            drop_orphan.clone(): "dst-orphan",
            cross_region.clone(): "dst-cross",
            malformed.clone(): "dst-bad",
        });
        std::fs::write(&ledger_path, serde_json::to_string(&ledger).unwrap()).unwrap();

        let report = prune_deleted_replica_edges_at(
            Region::Cn,
            &db_path,
            &root.join("projects"),
            &ledger_path,
        );
        assert_eq!(report["removed"], 3, "{report}");
        assert_eq!(report["kept"], 3, "{report}");
        let remaining = load_copy_ledger_at(&ledger_path);
        assert!(
            remaining.contains_key(&keep_live),
            "both endpoints still exist"
        );
        assert!(
            !remaining.contains_key(&drop_source_only),
            "missing target is a stale endpoint"
        );
        assert!(
            !remaining.contains_key(&drop_target),
            "target is soft-deleted and has no body"
        );
        assert!(
            !remaining.contains_key(&drop_orphan),
            "missing target body and DB row"
        );
        assert!(
            remaining.contains_key(&cross_region),
            "cross-region edge is out of scope"
        );
        assert!(
            remaining.contains_key(&malformed),
            "malformed key cannot be judged"
        );

        std::fs::remove_dir_all(root).unwrap();
    }

    /// ★ issue #147：账本值必须同时读得懂旧格式（裸字符串）与新格式（带血缘对象）。
    ///
    /// 变异：把 `ledger_new_of` 改回 `value.as_str()` ⇒ 升级后所有旧账本失配、
    /// 全部会话被重新复制一遍（正是本次事故的放大器）。
    #[test]
    fn ledger_value_supports_legacy_and_bloodline_shapes() {
        assert_eq!(
            ledger_new_of(&json!("copy-1")).as_deref(),
            Some("copy-1"),
            "旧账本（裸字符串）必须继续可读"
        );
        let value = json!({"new": "copy-2", "originUid": "uid-a", "originCid": "cid-1"});
        assert_eq!(ledger_new_of(&value).as_deref(), Some("copy-2"));
        assert_eq!(
            ledger_origin_of(&value),
            Some(("uid-a".to_string(), "cid-1".to_string()))
        );
        assert_eq!(ledger_origin_of(&json!("copy-1")), None, "旧格式没有血缘");
        assert_eq!(ledger_new_of(&json!({})), None);
        assert_eq!(ledger_new_of(&json!("   ")), None);
    }

    /// 账本键 → `target_uid`：同 region 三元与跨 region 四元都要认。
    #[test]
    fn ledger_key_target_reads_both_key_shapes() {
        let sep = LEDGER_SEP;
        assert_eq!(
            ledger_key_target(&format!("a{sep}b{sep}c")),
            Some("b".to_string())
        );
        assert_eq!(
            ledger_key_target(&format!("cn{sep}a{sep}b{sep}c")),
            Some("b".to_string())
        );
        assert_eq!(ledger_key_target("nonsense"), None);
    }

    /// 副本识别索引：能回答「这个 cid 是哪个原始会话的副本」「已复制给谁」。
    #[test]
    fn origin_indexes_answer_bloodline_questions() {
        let sep = LEDGER_SEP;
        let mut map = serde_json::Map::new();
        map.insert(
            format!("uid-a{sep}uid-b{sep}cid-1"),
            json!({"new": "copy-1", "originUid": "uid-a", "originCid": "cid-1"}),
        );
        // 旧格式条目：无血缘 ⇒ 不进索引（不能凭空猜）。
        map.insert(format!("uid-x{sep}uid-y{sep}cid-9"), json!("copy-9"));

        let (origins, copied) = build_origin_indexes(&map);
        assert_eq!(
            origins.get("copy-1").cloned(),
            Some(("uid-a".to_string(), "cid-1".to_string()))
        );
        assert!(!origins.contains_key("copy-9"), "旧条目没有血缘可查");
        assert!(copied.contains(&("cid-1".to_string(), "uid-b".to_string())));
        assert!(!copied.contains(&("cid-1".to_string(), "uid-a".to_string())));
    }

    /// ★ issue #147 端到端：把副本当源再复制时，必须被血缘判定拦下（skipped），
    /// 而不是再造一代副本。
    #[test]
    fn copying_a_replica_back_is_skipped_by_bloodline() {
        let home = make_temp_home("copy-replica-skip");
        let _g = crate::modules::config::HomeOverrideGuard::set(&home);
        let ws = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(ws.join("cid-1.jsonl"), "{\"cwd\":\"/p\",\"title\":\"T\"}\n").unwrap();
        // B 的副本（上一次 A→B 的产物）
        std::fs::write(
            ws.join("copy-1.jsonl"),
            "{\"cwd\":\"/p\",\"title\":\"T\"}\n",
        )
        .unwrap();

        let mut map = serde_json::Map::new();
        map.insert(
            format!("uid-a{LEDGER_SEP}uid-b{LEDGER_SEP}cid-1"),
            json!({"new": "copy-1", "originUid": "uid-a", "originCid": "cid-1"}),
        );
        std::fs::write(
            copy_ledger_path_for(Region::Cn),
            serde_json::to_string(&Value::Object(map)).unwrap(),
        )
        .unwrap();

        // B 的副本再复制回 A（origin 就是 A 自己的会话）⇒ 必须跳过。
        let result = copy_session_to_user_cross(Region::Cn, Region::Cn, "copy-1", "uid-b", "uid-a")
            .expect("副本识别不应报错");
        assert_eq!(
            result.get("deduplicated").and_then(Value::as_bool),
            Some(true),
            "副本回流必须判为去重跳过：{result}"
        );
        let files = std::fs::read_dir(&ws).unwrap().flatten().count();
        assert_eq!(files, 2, "不得生成新一代副本：{files}");
        cleanup_temp_home(&home);
    }

    /// 账本命中还必须要求副本仍存活：副本被删则允许重新复制。
    #[test]
    fn ledger_only_hits_when_copy_still_alive() {
        let db = temp_db("ledger-alive");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL,
                title TEXT,
                deleted_at INTEGER
            );",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions (id, user_id, deleted_at) VALUES ('copy-1', 'uid-b', NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions (id, user_id, deleted_at) VALUES ('copy-2', 'uid-b', 12345)",
            [],
        )
        .unwrap();

        // 直接验证存活判定语义（账本文件 + db 路径由 region 派生，无法在本单测内重定向）。
        let alive = |cid: &str| -> bool {
            conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM sessions \
                 WHERE id = ?1 AND user_id = 'uid-b' AND deleted_at IS NULL)",
                rusqlite::params![cid],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n != 0)
            .unwrap()
        };
        assert!(alive("copy-1"), "未删除的副本应视为存活");
        assert!(!alive("copy-2"), "已删除的副本不应视为存活");
        assert!(!alive("missing"), "不存在的副本不应视为存活");
    }
}

/// P8 内容指纹的单测（**与文件读写解耦** —— 只测纯函数，不需要真实 jsonl）。
#[cfg(test)]
mod fingerprint_tests {
    use super::*;

    fn fp(line_count: usize, prefix_hashes: Vec<u64>) -> SessionFingerprint {
        // 整份摘要由逐行 hash **确定性**折出来：内容不同 ⇒ `full_hash` 不同（与本文件的
        // 真实口径无关，测试只关心「相等 / 不相等」这一层语义）。
        let full_hash = prefix_hashes.iter().fold(FNV_OFFSET_BASIS, |state, hash| {
            fnv_step(state, &hash.to_string())
        });
        SessionFingerprint {
            line_count,
            prefix_hashes,
            full_hash,
        }
    }

    #[test]
    fn hash_line_is_stable_and_change_sensitive() {
        assert_eq!(hash_line("abc"), hash_line("abc"), "同一行必须同 hash");
        assert_ne!(
            hash_line("abc"),
            hash_line("abd"),
            "一个字节变化必须换 hash"
        );
        assert_ne!(hash_line("abc"), hash_line("abc "), "尾部空格也算变化");
    }

    #[test]
    fn common_prefix_counts_shared_lines() {
        // a 与 b 前 2 行一致 ⇒ 「共同旧版」= 2 条；a 多 3 条、b 多 1 条（**内容级 delta**）。
        let a = fp(5, vec![1, 2, 3, 4, 5]);
        let b = fp(3, vec![1, 2, 9]);
        assert_eq!(
            common_prefix_len(&a, &b),
            2,
            "前 2 行一致 ⇒ 共同旧版 = 2 条"
        );
    }

    #[test]
    fn common_prefix_zero_when_first_line_differs() {
        let a = fp(2, vec![7, 8]);
        let b = fp(2, vec![1, 2]);
        assert_eq!(common_prefix_len(&a, &b), 0, "首行即不同 ⇒ 无共同旧版");
    }

    #[test]
    fn common_prefix_is_bounded_by_shorter_side() {
        let a = fp(10, vec![1, 2, 3]);
        let b = fp(2, vec![1, 2]);
        assert_eq!(common_prefix_len(&a, &b), 2, "不得超出较短的一方");
    }

    // ---------------------------------------------------------------- P8 安全同步

    /// 建一个临时目录（会话同步用例专用；**不碰真实 home**）。
    fn sync_tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-sync-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 正向：目标是源的**严格前缀** ⇒ 只追加差量，**且目标原有字节逐字不变**。
    ///
    /// 可证伪：把实现里的 `append(true)` 换成 `write(true)`（截断重写）即变红 ——
    /// `starts_with(before)` 会失败。这正是「同步是加法」这条硬约束的护栏。
    #[test]
    fn sync_appends_only_the_delta_and_leaves_existing_bytes_untouched() {
        let dir = sync_tmp_dir("append");
        let src = dir.join("src.jsonl");
        let dst = dir.join("dst.jsonl");

        std::fs::write(&src, "{\"a\":1}\n{\"a\":2}\n{\"a\":3}\n{\"a\":4}\n").unwrap();
        std::fs::write(&dst, "{\"a\":1}\n{\"a\":2}\n").unwrap();
        let before = std::fs::read(&dst).unwrap();

        let report = append_delta_between_files(&src, &dst, "cid-a", "cid-a").unwrap();
        assert_eq!(report.appended_lines, 2, "只该追加后 2 行");
        assert_eq!(report.base_lines, 2);
        assert_eq!(report.total_lines, 4);

        let after = std::fs::read(&dst).unwrap();
        assert!(
            after.starts_with(&before),
            "目标原有字节必须逐字不变（加法语义）"
        );
        assert_eq!(
            String::from_utf8(after).unwrap(),
            "{\"a\":1}\n{\"a\":2}\n{\"a\":3}\n{\"a\":4}\n"
        );

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★★ 分歧必须 fail-closed：**报错，且一个字节都不写**。
    ///
    /// 这是本功能最重要的一条 —— 「猜一个合并策略」会静默毁掉用户数据。
    /// 可证伪：删掉实现里 `if common < dst_lines.len()` 那个分支，本用例即红。
    #[test]
    fn sync_refuses_on_divergence_and_writes_nothing() {
        let dir = sync_tmp_dir("diverge");
        let src = dir.join("src.jsonl");
        let dst = dir.join("dst.jsonl");

        // 前 2 行相同，第 3 行**各自不同** ⇒ 有分歧。
        std::fs::write(&src, "{\"a\":1}\n{\"a\":2}\nsrc-only\n").unwrap();
        std::fs::write(&dst, "{\"a\":1}\n{\"a\":2}\ndst-only\n").unwrap();
        let before = std::fs::read(&dst).unwrap();

        let error = append_delta_between_files(&src, &dst, "cid-a", "cid-a")
            .expect_err("有分歧时必须拒绝，不得猜合并策略");
        assert!(error.contains("各自有改动"), "文案应指明是分歧：{error}");

        assert_eq!(
            std::fs::read(&dst).unwrap(),
            before,
            "拒绝时目标文件必须一个字节都没变"
        );

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 已一致 ⇒ 无事可做，`appendedLines = 0`，且**不写**。
    ///
    /// 同时覆盖「目标比源多」（目标更新）—— 那种情况同样不该写。
    #[test]
    fn sync_is_a_noop_when_target_is_not_behind() {
        let dir = sync_tmp_dir("noop");
        let src = dir.join("src.jsonl");
        let dst = dir.join("dst.jsonl");

        std::fs::write(&src, "{\"a\":1}\n{\"a\":2}\n").unwrap();
        std::fs::write(&dst, "{\"a\":1}\n{\"a\":2}\n").unwrap();
        let report = append_delta_between_files(&src, &dst, "cid-a", "cid-a").unwrap();
        assert_eq!(report.appended_lines, 0, "已一致时不该追加");
        assert_eq!(std::fs::read(&dst).unwrap(), b"{\"a\":1}\n{\"a\":2}\n");

        // 目标比源多（目标更新）⇒ 同样是 0，且不截断目标。
        std::fs::write(&src, "{\"a\":1}\n").unwrap();
        let report = append_delta_between_files(&src, &dst, "cid-a", "cid-a").unwrap();
        assert_eq!(report.appended_lines, 0, "目标不落后时不该追加");
        assert_eq!(
            std::fs::read(&dst).unwrap(),
            b"{\"a\":1}\n{\"a\":2}\n",
            "目标更新时更不许动它"
        );

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 追加的行里要把**源 cid** 换成**目标 cid**，且**只改追加的那部分**。
    ///
    /// 可证伪：去掉实现里的 `delta.replace(src_cid, dst_cid)` 即变红；
    /// 若改成对**整份文件**做 replace（而不是只对 delta），第一行也会被改写 ⇒ 红。
    #[test]
    fn sync_rewrites_source_cid_only_in_appended_lines() {
        let dir = sync_tmp_dir("rewrite");
        let src = dir.join("src.jsonl");
        let dst = dir.join("dst.jsonl");

        std::fs::write(&src, "{\"id\":\"SRC\"}\n{\"id\":\"SRC\",\"n\":2}\n").unwrap();
        std::fs::write(&dst, "{\"id\":\"DST\"}\n").unwrap();

        append_delta_between_files(&src, &dst, "SRC", "DST").unwrap();
        assert_eq!(
            String::from_utf8(std::fs::read(&dst).unwrap()).unwrap(),
            "{\"id\":\"DST\"}\n{\"id\":\"DST\",\"n\":2}\n",
            "追加行的 SRC 应改成 DST，且原有首行不受影响"
        );

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 目标末行没有换行符时，必须先补 `\n` —— 否则新记录与旧记录粘成一行，JSON 即坏。
    ///
    /// 可证伪：删掉实现里补 `\n` 的那段，断言里的行数/内容即红。
    #[test]
    fn sync_repairs_a_target_that_lacks_a_trailing_newline() {
        let dir = sync_tmp_dir("nonl");
        let src = dir.join("src.jsonl");
        let dst = dir.join("dst.jsonl");

        std::fs::write(&src, "{\"a\":1}\n{\"a\":2}\n").unwrap();
        std::fs::write(&dst, "{\"a\":1}").unwrap(); // ← 末行无换行

        append_delta_between_files(&src, &dst, "cid-a", "cid-a").unwrap();
        assert_eq!(
            String::from_utf8(std::fs::read(&dst).unwrap()).unwrap(),
            "{\"a\":1}\n{\"a\":2}\n",
            "补上换行后应成为两条合法记录，而不是粘成一行"
        );

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 源 = 目标（同一路径）⇒ 直接拒绝，绝不自己追加给自己。
    #[test]
    fn sync_refuses_when_source_and_target_are_the_same_file() {
        let dir = sync_tmp_dir("same");
        let only = dir.join("only.jsonl");
        std::fs::write(&only, "{\"a\":1}\n").unwrap();

        let error = append_delta_between_files(&only, &only, "cid-a", "cid-a")
            .expect_err("同一文件必须拒绝");
        assert!(error.contains("同一个文件"), "文案应指明原因：{error}");
        assert_eq!(std::fs::read(&only).unwrap(), b"{\"a\":1}\n");

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★★ 指纹必须**按内容**可比，不能把「各自的 sessionId」算进去。
    ///
    /// 现场（实测）：真实会话 jsonl 的**几乎每一行**都带 `"sessionId":"<cid>"` ——
    /// 一份 15 行的会话里 14 行含该 cid。而副本是**另一个 cid**
    /// （复制时整份 `text.replace(cid, new_cid)`）。
    /// ⇒ 若按原始行 hash，两个**内容完全一致**的副本公共前缀恒为 0 ⇒
    /// `derive_content_status` 会把**每个组都判成 `diverge`**（假分歧）。
    ///
    /// 可证伪：把 `fingerprint_of_text` 里那行按需归一化（`line.replace(cid, …)`）去掉
    /// （改回直接 hash 原始行），本用例即红。
    #[test]
    fn fingerprint_ignores_the_replicas_own_session_id() {
        let dir = sync_tmp_dir("fp-id");
        let a = dir.join("a.jsonl");
        let b = dir.join("b.jsonl");
        let cid_a = "aaaaaaaa-1111-2222-3333-444444444444";
        let cid_b = "bbbbbbbb-5555-6666-7777-888888888888";

        // 同一份内容，只有各自的 sessionId 不同（模拟「复制出来的副本」）。
        let body = |cid: &str| {
            format!(
                "{{\"type\":\"message\",\"sessionId\":\"{cid}\",\"text\":\"hello\"}}\n\
                 {{\"type\":\"message\",\"sessionId\":\"{cid}\",\"text\":\"world\"}}\n"
            )
        };
        std::fs::write(&a, body(cid_a)).unwrap();
        std::fs::write(&b, body(cid_b)).unwrap();

        let fa = fingerprint_of_file(&a, cid_a).unwrap();
        let fb = fingerprint_of_file(&b, cid_b).unwrap();
        assert_eq!(fa.line_count, 2);
        assert_eq!(
            common_prefix_len(&fa, &fb),
            2,
            "内容一致的两个副本必须**整段**可比 —— 否则组状态恒为 diverge（假分歧）"
        );

        // 阳性对照：内容真的不同 ⇒ 必须**不**判成一致（证明上面的 2 不是因为「hash 恒等」）。
        std::fs::write(&b, body(cid_b).replace("world", "WORLD")).unwrap();
        let fb2 = fingerprint_of_file(&b, cid_b).unwrap();
        assert_eq!(common_prefix_len(&fa, &fb2), 1, "内容变化必须被指纹看见");

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 建一个「隔离 home + 两个真实会话 jsonl」的现场（`projects/ws/{src,dst}.jsonl`）。
    ///
    /// ⚠️ 必须走 `HomeOverrideGuard`：`session_data_dir` 是**无参全局路径函数**，
    /// 不钉住 home 就会读到真实 `~/.workbuddy`（本仓踩过四次）。
    /// ⚠️ **不要**再手动 `env_lock()` —— `set()` 内部已取，不可重入会自锁死。
    fn sync_fixture(
        tag: &str,
        src_body: &str,
        dst_body: &str,
    ) -> (
        PathBuf,
        crate::modules::config::HomeOverrideGuard,
        &'static str,
    ) {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-batch-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let projects = home.join(".workbuddy").join("projects").join("ws");
        std::fs::create_dir_all(&projects).unwrap();
        std::fs::write(projects.join("src-cid.jsonl"), src_body).unwrap();
        std::fs::write(projects.join("dst-cid.jsonl"), dst_body).unwrap();
        let guard = crate::modules::config::HomeOverrideGuard::set(&home);
        (home, guard, "ws")
    }

    /// ★★ 批量：**一条失败不得让其余白跑**（部分失败是 `PLAN.md` §3.6 的硬要求）。
    ///
    /// 可证伪：把 `sync_session_replicas_for` 里的 `Err` 分支改成 `return`（整批中止），
    /// 则 `okCount` 会变 0 ⇒ 红。
    #[test]
    fn batch_sync_reports_partial_failure_without_aborting_the_rest() {
        // 源 3 行；目标 1 行（落后，可同步）；另有「分歧目标」。
        let (home, guard, ws) = sync_fixture(
            "partial",
            "{\"n\":1}\n{\"n\":2}\n{\"n\":3}\n",
            "{\"n\":1}\n",
        );
        // 造一个与源**分歧**的目标（第 2 行不同）。
        let projects = home.join(".workbuddy").join("projects").join(ws);
        std::fs::write(projects.join("div-cid.jsonl"), "{\"n\":1}\n{\"n\":9}\n").unwrap();
        let div_before = std::fs::read(projects.join("div-cid.jsonl")).unwrap();

        let report = sync_session_replicas_for(
            Region::Cn,
            &[
                json!({ "sourceCid": "src-cid", "targetCid": "dst-cid" }),
                json!({ "sourceCid": "src-cid", "targetCid": "div-cid" }),
            ],
        );

        assert_eq!(report["okCount"], json!(1), "落后那条应当成功");
        assert_eq!(report["failCount"], json!(1), "分歧那条应当失败");
        assert_eq!(report["results"][0]["ok"], json!(true));
        assert_eq!(
            report["results"][0]["appendedLines"],
            json!(2),
            "源 3 行 − 目标 1 行 = 追加 2 行"
        );
        assert_eq!(report["results"][1]["ok"], json!(false));
        assert!(
            report["results"][1]["error"]
                .as_str()
                .unwrap_or_default()
                .contains("各自有改动"),
            "失败原因要如实说明是分歧：{}",
            report["results"][1]["error"]
        );

        // 真的写进去了，且分歧那条**一个字节都没动**。
        assert_eq!(
            String::from_utf8(std::fs::read(projects.join("dst-cid.jsonl")).unwrap()).unwrap(),
            "{\"n\":1}\n{\"n\":2}\n{\"n\":3}\n"
        );
        assert_eq!(
            std::fs::read(projects.join("div-cid.jsonl")).unwrap(),
            div_before
        );

        drop(guard);
        std::fs::remove_dir_all(home).unwrap();
    }

    /// 空 id ⇒ 该条直接判失败，**不进**文件层（也不影响同批其它条）。
    #[test]
    fn batch_sync_rejects_empty_ids() {
        let (home, guard, _ws) = sync_fixture("empty-id", "{\"n\":1}\n{\"n\":2}\n", "{\"n\":1}\n");

        let report = sync_session_replicas_for(
            Region::Cn,
            &[
                json!({ "sourceCid": "", "targetCid": "dst-cid" }),
                json!({ "sourceCid": "src-cid", "targetCid": "   " }),
                json!({ "sourceCid": "src-cid", "targetCid": "dst-cid" }),
            ],
        );

        assert_eq!(report["okCount"], json!(1), "只有第三条该成功");
        assert_eq!(report["failCount"], json!(2));
        assert!(report["results"][0]["error"]
            .as_str()
            .unwrap_or_default()
            .contains("不能为空"));
        assert!(report["results"][1]["error"]
            .as_str()
            .unwrap_or_default()
            .contains("不能为空"));

        drop(guard);
        std::fs::remove_dir_all(home).unwrap();
    }

    // ---------------------------------------------------------------- P14 S1 乐观令牌

    /// 在 [`sync_fixture`] 之上再写一份**账本**（组结构 = 一条边 `uid-a␟src-cid → uid-b␟dst-cid`）。
    ///
    /// 账本路径 = `<home>/.workbuddy/buddy-switch-copy-ledger.json` —— 与生产路径
    /// [`copy_ledger_path_for`] **同一个**，靠 `HomeOverrideGuard` 重定向，**不碰真实 home**。
    fn sync_fixture_with_ledger(
        tag: &str,
        src_body: &str,
        dst_body: &str,
    ) -> (PathBuf, crate::modules::config::HomeOverrideGuard, PathBuf) {
        let (home, guard, _ws) = sync_fixture(tag, src_body, dst_body);
        let ledger_path = home.join(".workbuddy").join(COPY_LEDGER_FILE);
        let ledger = json!({
            copy_ledger_key("uid-a", "uid-b", "src-cid"): "dst-cid",
        });
        std::fs::write(&ledger_path, serde_json::to_string(&ledger).unwrap()).unwrap();
        (home, guard, ledger_path)
    }

    /// ★ P14 S1：组指纹的三条契约 —— **顺序无关** / **重复顶点折叠** / **成员变了就变**。
    ///
    /// 可证伪：删掉 `group_fingerprint` 里的 `keys.sort(); keys.dedup();` ⇒ 第一条红；
    /// 把成员内容排除出 hash（改成返回常量）⇒ 第三条红。
    #[test]
    fn group_fingerprint_contract() {
        let one = vec![("uid-a".to_string(), "cid-1".to_string())];
        let mut two = one.clone();
        two.push(("uid-b".to_string(), "cid-2".to_string()));

        // ① 顺序无关：账本的插入顺序不该改变指纹（调用方可能从任意顺序的 map 迭代）。
        let mut reversed = two.clone();
        reversed.reverse();
        assert_eq!(
            group_fingerprint(&two),
            group_fingerprint(&reversed),
            "成员顺序不该改变指纹"
        );

        // ② 重复顶点折叠：同一个副本登记两次 = 一个副本。
        let mut duplicated = one.clone();
        duplicated.push(one[0].clone());
        assert_eq!(group_fingerprint(&one), group_fingerprint(&duplicated));

        // ③ 阳性对照：成员变了 ⇒ 必须变（证明上面的相等不是因为「恒返回常量」）。
        assert_ne!(
            group_fingerprint(&one),
            group_fingerprint(&two),
            "多一个成员必须改变指纹"
        );
        assert_ne!(
            group_fingerprint(&[]),
            group_fingerprint(&one),
            "空组与单成员组不该同指纹"
        );
    }

    /// ★ P14 S1：**指纹算法冻结** —— 钉住具体输出值。
    ///
    /// 为什么值得钉两个「魔法值」：演示夹具（`src/lib/screenshot-demo.ts` 的
    /// `demoSessionReplicas`）里必须放**真实算法算出来的**令牌 —— 本仓红线是
    /// 「演示数据不许自造结构」（`GAP-ANALYSIS §4.2`），随便编一个 hex 会让演示站
    /// 与真机走两套形状。那两个常量是照本算法手算的 ⇒ 在这里钉住：
    /// 算法一改，演示夹具就会**静默**失真，这条断言就是那个警报。
    ///
    /// 可证伪：改 `group_fingerprint` 的任何一步（少长度前缀 / 不排序 / 换初始值 /
    /// 不折叠重复）⇒ 立刻红。
    #[test]
    fn group_fingerprint_values_are_frozen_for_demo_fixtures() {
        let group1 = vec![
            ("demo-user-001".to_string(), "demo-session-1".to_string()),
            (
                "demo-user-002".to_string(),
                "demo-session-1-copy".to_string(),
            ),
        ];
        let group2 = vec![
            ("demo-user-001".to_string(), "demo-session-2".to_string()),
            (
                "demo-user-003".to_string(),
                "demo-session-2-copy".to_string(),
            ),
        ];
        assert_eq!(group_fingerprint(&group1), "71186784553e0e0b");
        assert_eq!(group_fingerprint(&group2), "7f64fb4bd44b030c");
    }

    /// ★ P14 S1：**出给前端的令牌**与**写入口复核用的指纹**必须同源。
    ///
    /// 这是本切片最容易踩的坑：两边各算一份组结构 ⇒ 前端拿到一个**永远过不了**的令牌
    /// （表现为「每次点同步都提示请刷新」，极难查）。
    ///
    /// 可证伪：让 `replica_groups_from_ledger` 自己重算一遍成员（不走
    /// [`replica_group_members_from_ledger`]）⇒ 这里立刻红。
    #[test]
    fn group_token_matches_the_writer_side_fingerprint() {
        let dir = std::env::temp_dir().join(format!(
            "buddy_switch_group_token_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(COPY_LEDGER_FILE);
        let ledger = json!({
            copy_ledger_key("uid-a", "uid-b", "cid-1"): "new-1",
            copy_ledger_key("uid-a", "uid-c", "cid-1"): "new-2",
        });
        std::fs::write(&path, serde_json::to_string(&ledger).unwrap()).unwrap();

        let out = list_replica_groups_at(Region::Cn, Some(&path));
        let group = &out["groups"][0];
        let members: Vec<(String, String)> = vec![
            ("uid-a".to_string(), "cid-1".to_string()),
            ("uid-b".to_string(), "new-1".to_string()),
            ("uid-c".to_string(), "new-2".to_string()),
        ];
        let expected = group_fingerprint(&members);
        assert_eq!(
            group["previewToken"].as_str(),
            Some(expected.as_str()),
            "出给前端的令牌必须与写入口的指纹同源"
        );

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★★ P14 S1：令牌不符 ⇒ 该条失败，且目标**一个字节都没写**；换新令牌则通过。
    ///
    /// 可证伪：把 `sync_session_replicas_for` 里的 `verify_preview_token` 调用删掉
    /// ⇒ `okCount` 变成 1、目标被追加 2 行 ⇒ 红。
    #[test]
    fn stale_preview_token_is_rejected_without_writing_a_byte() {
        let (home, guard, ledger_path) = sync_fixture_with_ledger(
            "token-stale",
            "{\"n\":1}\n{\"n\":2}\n{\"n\":3}\n",
            "{\"n\":1}\n",
        );
        // ① 按**当前**账本取令牌 —— 这就是前端此刻会拿到的那个。
        let groups = list_replica_groups_at(Region::Cn, Some(&ledger_path));
        let group_key = groups["groups"][0]["key"].as_str().unwrap().to_string();
        let stale_token = groups["groups"][0]["previewToken"]
            .as_str()
            .unwrap()
            .to_string();

        // ② 账本变了：同一源会话又多复制到一个账号 ⇒ 组里多一个成员。
        let ledger = json!({
            copy_ledger_key("uid-a", "uid-b", "src-cid"): "dst-cid",
            copy_ledger_key("uid-a", "uid-c", "src-cid"): "dst-cid-2",
        });
        std::fs::write(&ledger_path, serde_json::to_string(&ledger).unwrap()).unwrap();

        let projects = home.join(".workbuddy").join("projects").join("ws");
        let before = std::fs::read(projects.join("dst-cid.jsonl")).unwrap();

        // ③ 拿**旧**令牌提交 ⇒ 必须被拒，且目标逐字节未变。
        let report = sync_session_replicas_for(
            Region::Cn,
            &[json!({
                "sourceCid": "src-cid",
                "targetCid": "dst-cid",
                "groupKey": group_key,
                "previewToken": stale_token,
            })],
        );
        assert_eq!(report["okCount"], json!(0), "陈旧令牌必须被拒");
        assert_eq!(report["failCount"], json!(1));
        assert!(
            report["results"][0]["error"]
                .as_str()
                .unwrap_or_default()
                .contains("已被其他操作修改"),
            "失败原因要如实说明是组变了：{}",
            report["results"][0]["error"]
        );
        assert_eq!(
            std::fs::read(projects.join("dst-cid.jsonl")).unwrap(),
            before,
            "被拒的条目**一个字节都不许写**"
        );

        // ④ 阳性对照：拿**新**令牌提交 ⇒ 必须通过并真的追加（证明拒绝是因为令牌，不是别的）。
        let fresh = list_replica_groups_at(Region::Cn, Some(&ledger_path));
        let fresh_token = fresh["groups"][0]["previewToken"]
            .as_str()
            .unwrap()
            .to_string();
        assert_ne!(fresh_token, stale_token, "组变了，指纹必须跟着变");
        let report = sync_session_replicas_for(
            Region::Cn,
            &[json!({
                "sourceCid": "src-cid",
                "targetCid": "dst-cid",
                "groupKey": fresh["groups"][0]["key"].as_str().unwrap(),
                "previewToken": fresh_token,
            })],
        );
        assert_eq!(report["okCount"], json!(1), "新令牌必须通过");
        assert_eq!(report["results"][0]["appendedLines"], json!(2));

        drop(guard);
        std::fs::remove_dir_all(home).unwrap();
    }

    /// ★ P14 S1：令牌**复核在备份之前** —— 否则「拒绝」也会留下一个备份目录（副作用）。
    ///
    /// 可证伪：把 `unify_session_replicas_for` 里的 `verify_preview_token` 挪到
    /// `unify_replica_between_files` 之后 ⇒ `sessions-unify` 目录会出现 ⇒ 红。
    #[test]
    fn stale_preview_token_is_rejected_before_any_backup() {
        let (home, guard, ledger_path) = sync_fixture_with_ledger(
            "token-unify",
            "{\"id\":\"SRC\",\"n\":1}\n{\"id\":\"SRC\",\"n\":2}\n",
            "{\"id\":\"DST\",\"n\":1}\n{\"id\":\"DST\",\"n\":9}\n",
        );
        let groups = list_replica_groups_at(Region::Cn, Some(&ledger_path));
        let group_key = groups["groups"][0]["key"].as_str().unwrap().to_string();

        let projects = home.join(".workbuddy").join("projects").join("ws");
        let before = std::fs::read(projects.join("dst-cid.jsonl")).unwrap();

        let report = unify_session_replicas_for(
            Region::Cn,
            &[json!({
                "sourceCid": "src-cid",
                "targetCid": "dst-cid",
                "groupKey": group_key,
                "previewToken": "0000000000000000",
            })],
        );
        assert_eq!(report["okCount"], json!(0), "伪造令牌必须被拒");
        assert_eq!(
            std::fs::read(projects.join("dst-cid.jsonl")).unwrap(),
            before,
            "被拒的分歧统一**一个字节都不许写**"
        );
        assert!(
            !home
                .join(".buddy-switch")
                .join("backups")
                .join("sessions-unify")
                .exists(),
            "被拒的条目不该留下任何备份目录（复核必须在备份之前）"
        );

        drop(guard);
        std::fs::remove_dir_all(home).unwrap();
    }

    /// ★ P14 S1：**未携带令牌 ⇒ 退化为今天的行为**（令牌是可选参数，见 P14-TASKS S1 回滚口径）。
    ///
    /// 可证伪：把 `verify_preview_token` 改成「没有令牌就报错」⇒ 这里红。
    #[test]
    fn missing_preview_token_falls_back_to_previous_behavior() {
        let (home, guard, _ledger) = sync_fixture_with_ledger(
            "token-absent",
            "{\"n\":1}\n{\"n\":2}\n{\"n\":3}\n",
            "{\"n\":1}\n",
        );
        let report = sync_session_replicas_for(
            Region::Cn,
            &[json!({ "sourceCid": "src-cid", "targetCid": "dst-cid" })],
        );
        assert_eq!(report["okCount"], json!(1), "不带令牌 ⇒ 与旧行为一致");

        drop(guard);
        std::fs::remove_dir_all(home).unwrap();
    }

    /// ★ P14 S1：组键在账本里找不到（组被删了 / 被别的操作改写）⇒ 拒绝，不写字节。
    #[test]
    fn unknown_group_key_is_rejected() {
        let (home, guard, _ledger) = sync_fixture_with_ledger(
            "token-unknown",
            "{\"n\":1}\n{\"n\":2}\n{\"n\":3}\n",
            "{\"n\":1}\n",
        );
        let projects = home.join(".workbuddy").join("projects").join("ws");
        let before = std::fs::read(projects.join("dst-cid.jsonl")).unwrap();

        let report = sync_session_replicas_for(
            Region::Cn,
            &[json!({
                "sourceCid": "src-cid",
                "targetCid": "dst-cid",
                "groupKey": "uid-z\u{1f}cid-z",
                "previewToken": "0123456789abcdef",
            })],
        );
        assert_eq!(report["okCount"], json!(0));
        assert!(
            report["results"][0]["error"]
                .as_str()
                .unwrap_or_default()
                .contains("已不存在"),
            "失败原因要说明组没了：{}",
            report["results"][0]["error"]
        );
        assert_eq!(
            std::fs::read(projects.join("dst-cid.jsonl")).unwrap(),
            before
        );

        drop(guard);
        std::fs::remove_dir_all(home).unwrap();
    }

    // ---------------------------------------------------------------- P14 S2 基线对

    /// ★ P14 S2：基线键**与方向无关**，且能解析回两端。
    ///
    /// 可证伪：把 `baseline_key` 里的 `if a <= b` 去掉 ⇒ 第一条红。
    #[test]
    fn baseline_key_is_direction_agnostic() {
        assert_eq!(
            baseline_key("cid-a", "cid-b"),
            baseline_key("cid-b", "cid-a")
        );
        let key = baseline_key("cid-b", "cid-a");
        assert_eq!(
            parse_baseline_key(&key),
            Some(("cid-a".to_string(), "cid-b".to_string())),
            "解析必须回到**有序**的两端"
        );
        // 结构不符 / 段数不对 ⇒ None（当作没有基线，而不是猜）。
        assert_eq!(parse_baseline_key(""), None);
        assert_eq!(parse_baseline_key("only-one"), None);
        assert_eq!(
            parse_baseline_key(&format!("a{BASELINE_SEP}b{BASELINE_SEP}c")),
            None
        );
    }

    /// ★ P14 S2：基线只挂到**两端成员都在组内**的组上。
    ///
    /// 可证伪：把 `replica_groups_from_ledger` 里的双端判定改成只判一端
    /// ⇒ 「组 B 不该挂上别人的基线」红。
    #[test]
    fn group_baselines_are_scoped_to_the_group() {
        let dir = std::env::temp_dir().join(format!(
            "buddy_switch_group_baselines_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let ledger_path = dir.join(COPY_LEDGER_FILE);
        let ledger = json!({
            copy_ledger_key("uid-a", "uid-b", "cid-1"): "new-1",
            copy_ledger_key("uid-x", "uid-y", "cid-9"): "new-9",
        });
        std::fs::write(&ledger_path, serde_json::to_string(&ledger).unwrap()).unwrap();

        let mut baselines = serde_json::Map::new();
        // 组 A 内部的一对。
        baselines.insert(
            baseline_key("cid-1", "new-1"),
            json!({ "createdAt": 200, "lineCount": 12, "prefixHashes": [1, 2] }),
        );
        // **跨组**的一对（一端在 A、一端在 B）⇒ 两边都不该挂。
        baselines.insert(
            baseline_key("new-1", "cid-9"),
            json!({ "createdAt": 300, "lineCount": 99, "prefixHashes": [] }),
        );
        std::fs::write(
            dir.join(SESSION_BASELINE_FILE),
            serde_json::to_string(&baselines).unwrap(),
        )
        .unwrap();

        let out = list_replica_groups_at(Region::Cn, Some(&ledger_path));
        let groups = out["groups"].as_array().unwrap();
        assert_eq!(groups.len(), 2);

        let group_a = groups
            .iter()
            .find(|g| g["key"].as_str().unwrap().contains("cid-1"))
            .expect("组 A");
        // ★ 组上只出**最近一次**一致点（前端不用再自己挑；逐行 hash 不外泄）。
        assert_eq!(group_a["baseline"]["lineCount"], json!(12));
        assert_eq!(group_a["baseline"]["a"], json!("cid-1"));
        assert_eq!(group_a["baseline"]["b"], json!("new-1"));
        assert_eq!(group_a["baseline"]["createdAt"], json!(200));
        // ⚠️ 逐行 hash **不进响应**（那是 200 MB 级的历史包袱，校验在 core 做）。
        assert!(
            group_a["baseline"].get("prefixHashes").is_none(),
            "组响应里不该出现 prefixHashes"
        );

        let group_b = groups
            .iter()
            .find(|g| g["key"].as_str().unwrap().contains("cid-9"))
            .expect("组 B");
        assert!(
            group_b["baseline"].is_null(),
            "组 B 不该挂上别人的基线（跨组的那对两端不都在组内）"
        );

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★ P14 S2：基线文件损坏 ⇒ 视为**没有基线**（不臆造一致点），且**不影响**副本组本身。
    #[test]
    fn corrupt_baseline_file_is_treated_as_no_baseline() {
        let dir = std::env::temp_dir().join(format!(
            "buddy_switch_baselines_corrupt_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let ledger_path = dir.join(COPY_LEDGER_FILE);
        let ledger = json!({ copy_ledger_key("uid-a", "uid-b", "cid-1"): "new-1" });
        std::fs::write(&ledger_path, serde_json::to_string(&ledger).unwrap()).unwrap();

        for payload in ["not-json", "[1,2,3]", "\"text\"", "null", ""] {
            std::fs::write(dir.join(SESSION_BASELINE_FILE), payload).unwrap();
            let out = list_replica_groups_at(Region::Cn, Some(&ledger_path));
            let groups = out["groups"].as_array().unwrap();
            assert_eq!(groups.len(), 1, "损坏的基线不该影响副本组：{payload}");
            assert!(
                groups[0]["baseline"].is_null(),
                "损坏的基线必须视为「没有基线」：{payload}"
            );
        }

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★★ P14 S2：**分歧统一成功**才刷新一致点；**被拒** ⇒ 一个字节不写、也**不建**基线。
    ///
    /// 可证伪：把 `record_pair_baseline_for` 调用挪到令牌复核**之前**（或删掉
    /// `if report.overwritten` 判断）⇒ 第一条断言红。
    #[test]
    fn unify_records_a_baseline_only_when_it_really_overwrote() {
        let (home, guard, ledger_path) = sync_fixture_with_ledger(
            "baseline-unify",
            "{\"id\":\"SRC\",\"n\":1}\n{\"id\":\"SRC\",\"n\":2}\n",
            "{\"id\":\"DST\",\"n\":1}\n{\"id\":\"DST\",\"n\":9}\n",
        );
        let baseline_path = home.join(".workbuddy").join(SESSION_BASELINE_FILE);
        let groups = list_replica_groups_at(Region::Cn, Some(&ledger_path));
        let group_key = groups["groups"][0]["key"].as_str().unwrap().to_string();

        // ① 被拒（伪造令牌）⇒ 不建基线。
        let report = unify_session_replicas_for(
            Region::Cn,
            &[json!({
                "sourceCid": "src-cid",
                "targetCid": "dst-cid",
                "groupKey": group_key,
                "previewToken": "0000000000000000",
            })],
        );
        assert_eq!(report["okCount"], json!(0));
        assert!(
            load_session_baselines_at(&baseline_path).is_empty(),
            "被拒的操作不该留下任何基线（否则会污染「上次一致点」）"
        );

        // ② 正常统一 ⇒ 建一条基线，行数 = 源的行数。
        let token = groups["groups"][0]["previewToken"]
            .as_str()
            .unwrap()
            .to_string();
        let report = unify_session_replicas_for(
            Region::Cn,
            &[json!({
                "sourceCid": "src-cid",
                "targetCid": "dst-cid",
                "groupKey": group_key,
                "previewToken": token,
            })],
        );
        assert_eq!(report["okCount"], json!(1));
        assert_eq!(report["results"][0]["overwritten"], json!(true));

        let baselines = load_session_baselines_at(&baseline_path);
        let entry = baselines
            .get(&baseline_key("src-cid", "dst-cid"))
            .expect("统一成功应留下一条基线");
        let parsed: PairBaseline = serde_json::from_value(entry.clone()).expect("基线结构");
        assert_eq!(parsed.line_count, 2, "一致点 = 源的行数");

        // ③ 再统一一次：此时两份已一致 ⇒ `overwritten == false` ⇒ **不刷新**一致点
        //    （否则会把更早的、更有信息量的一致点覆盖掉）。
        let report = unify_session_replicas_for(
            Region::Cn,
            &[json!({
                "sourceCid": "src-cid",
                "targetCid": "dst-cid",
                "groupKey": group_key,
                "previewToken": token,
            })],
        );
        assert_eq!(report["results"][0]["overwritten"], json!(false));
        let after = load_session_baselines_at(&baseline_path);
        assert_eq!(
            after.get(&baseline_key("src-cid", "dst-cid")).unwrap()["createdAt"],
            entry["createdAt"],
            "「本来就一致」不是一次新的会合 ⇒ 一致点不该被刷新"
        );

        drop(guard);
        std::fs::remove_dir_all(home).unwrap();
    }

    // ---------------------------------------------------------------- P8 分歧处理

    /// ★ 分歧处理：把选定的一份统一到目标 ⇒ **覆盖**，且如实报出「丢了多少条」+ 备份原文件。
    ///
    /// 可证伪：把 `unify_replica_between_files` 改成「追加」（复用 `append`）即红 ——
    /// 分歧两边各自都有对方没有的内容，追加**永远**合不到一起，`dst == src` 断言必失败。
    #[test]
    fn unify_overwrites_target_and_reports_what_is_lost() {
        let dir = sync_tmp_dir("unify");
        let src = dir.join("src.jsonl");
        let dst = dir.join("dst.jsonl");
        let backup = dir.join("backup");

        // 前 1 行相同，第 2 行**各自不同** ⇒ 真分歧。
        std::fs::write(&src, "{\"id\":\"SRC\",\"n\":1}\n{\"id\":\"SRC\",\"n\":2}\n").unwrap();
        std::fs::write(&dst, "{\"id\":\"DST\",\"n\":1}\n{\"id\":\"DST\",\"n\":9}\n").unwrap();

        let report = unify_replica_between_files(&src, &dst, "SRC", "DST", &backup).unwrap();
        assert!(report.overwritten, "分歧必须真的覆盖");
        assert_eq!(report.previous_lines, 2);
        assert_eq!(report.total_lines, 2);
        assert_eq!(report.lost_lines, 1, "目标第 2 行是它独有的 ⇒ 丢 1 条");

        // 目标内容 = 源内容（且 id 已归一化成目标自己的 id）。
        assert_eq!(
            String::from_utf8(std::fs::read(&dst).unwrap()).unwrap(),
            "{\"id\":\"DST\",\"n\":1}\n{\"id\":\"DST\",\"n\":2}\n",
            "覆盖后目标应与选定的一份一致，且 id 归一化"
        );

        // ★ 备份必须**真的**存在，且内容是**覆盖前**的目标原文（否则「可回滚」是假的）。
        let backup_path = std::path::PathBuf::from(report.backup.clone().expect("应给出备份路径"));
        assert!(backup_path.is_file(), "备份文件不存在：{backup_path:?}");
        assert_eq!(
            String::from_utf8(std::fs::read(&backup_path).unwrap()).unwrap(),
            "{\"id\":\"DST\",\"n\":1}\n{\"id\":\"DST\",\"n\":9}\n",
            "备份必须是覆盖前的原文"
        );

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 已一致 ⇒ 不写盘、不备份（`overwritten: false`，`backup: None`）。
    #[test]
    fn unify_is_a_noop_when_already_consistent() {
        let dir = sync_tmp_dir("unify-noop");
        let src = dir.join("src.jsonl");
        let dst = dir.join("dst.jsonl");
        let backup = dir.join("backup");

        std::fs::write(&src, "{\"id\":\"A\",\"n\":1}\n{\"id\":\"A\",\"n\":2}\n").unwrap();
        std::fs::write(&dst, "{\"id\":\"A\",\"n\":1}\n{\"id\":\"A\",\"n\":2}\n").unwrap();
        let before = std::fs::read(&dst).unwrap();

        let report = unify_replica_between_files(&src, &dst, "A", "A", &backup).unwrap();
        assert!(!report.overwritten, "一致时不该覆盖");
        assert_eq!(report.lost_lines, 0);
        assert!(report.backup.is_none(), "一致时不该产生备份");
        assert_eq!(std::fs::read(&dst).unwrap(), before, "一致时不许动目标");
        assert!(!backup.exists(), "一致时不该建备份目录");

        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ★★ **备份失败 ⇒ 绝不覆盖**（本仓「谎报有回滚点」事故的同一纪律）。
    ///
    /// 可证伪：把 `create_dir_all(...).map_err(...)?` 改成 `let _ = ...`（吞掉错误），
    /// 目标就会被覆盖 ⇒ `dst 逐字节不变` 的断言即红。
    #[test]
    fn unify_refuses_and_writes_nothing_when_backup_fails() {
        let dir = sync_tmp_dir("unify-nobackup");
        let src = dir.join("src.jsonl");
        let dst = dir.join("dst.jsonl");

        std::fs::write(&src, "{\"n\":1}\n{\"n\":2}\n").unwrap();
        std::fs::write(&dst, "{\"n\":1}\n{\"n\":9}\n").unwrap();
        let before = std::fs::read(&dst).unwrap();

        // 备份根目录的**父路径是个普通文件** ⇒ `create_dir_all` 必失败。
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, b"not a dir").unwrap();

        let error = unify_replica_between_files(&src, &dst, "cid-a", "cid-a", &blocker.join("sub"))
            .expect_err("备份建不出来时必须报错");
        assert!(
            error.contains("创建备份目录失败"),
            "文案应指明原因：{error}"
        );
        assert_eq!(
            std::fs::read(&dst).unwrap(),
            before,
            "备份失败时目标必须一个字节都没变"
        );

        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// ★ 会话页性能地基的单测：**索引 / 缓存 / 组状态算法**。
///
/// 全部用临时目录（**不碰真实 home**）—— 这是本仓踩过四次的坑（见模块头）。
#[cfg(test)]
mod content_status_tests {
    use super::*;

    /// 建一个临时 `projects/` 根 + 若干 jsonl（返回 `(根, 清理 guard)`）。
    fn temp_projects(tag: &str) -> (PathBuf, PathBuf) {
        let home = std::env::temp_dir().join(format!(
            "buddy-switch-status-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let projects = home.join("projects");
        std::fs::create_dir_all(projects.join("ws-a")).unwrap();
        (home, projects)
    }

    /// 写一份会话正文（每行一条「消息」；含本会话 id —— 与真机形态对齐）。
    fn write_jsonl(projects: &Path, workspace: &str, cid: &str, lines: usize) {
        let mut body = String::new();
        for index in 0..lines {
            body.push_str(&format!(
                "{{\"type\":\"message\",\"sessionId\":\"{cid}\",\"n\":{index}}}\n"
            ));
        }
        let dir = projects.join(workspace);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{cid}.jsonl")), body).unwrap();
    }

    /// ★ 索引与「逐次查找」**逐条等价**（含「直立案优先于子目录」这条）。
    ///
    /// 可证伪：把 `build_projects_index_in` 里直立案的 `insert` 改成 `or_insert`
    /// ⇒ 子目录里的同名文件会赢 ⇒ 第二条断言红。
    #[test]
    fn projects_index_matches_per_lookup_path() {
        let (home, projects) = temp_projects("index-parity");
        write_jsonl(&projects, "ws-a", "cid-in-subdir", 3);
        // 直立案与子目录同名文件并存：**直立必须赢**（`find_project_jsonl_in` 的语义）。
        std::fs::write(
            projects.join("cid-direct.jsonl"),
            "{\"type\":\"message\"}\n",
        )
        .unwrap();
        write_jsonl(&projects, "ws-a", "cid-direct", 99);
        // 非 `.jsonl` 一律不参与（.meta.json / .file-rollback.ndjson 是边车）。
        std::fs::write(projects.join("ws-a").join("cid-meta.meta.json"), "{}").unwrap();

        let index = build_projects_index_in(&projects);
        for cid in [
            "cid-in-subdir",
            "cid-direct",
            "cid-missing",
            "cid-meta.meta",
        ] {
            assert_eq!(
                index.get(cid).cloned(),
                find_project_jsonl_in(&projects, cid),
                "索引与逐次查找必须给出同一条路径：{cid}"
            );
        }
        assert_eq!(
            index
                .get("cid-direct")
                .map(|p| p.parent().unwrap().to_path_buf()),
            Some(projects.clone()),
            "直立文件必须赢过子目录里的同名文件"
        );
        std::fs::remove_dir_all(home).unwrap();
    }

    /// ★★★ 「全体一致的公共前缀」== 「两两公共前缀的最小值」。
    ///
    /// 这是把 O(N²·512) 降成 O(N·512) 的**唯一依据**，所以必须拿**参考实现**
    /// （`common_prefix_len` 的两两版本）逐组对拍，不能只靠推导。
    ///
    /// 可证伪：把 `derive_content_status` 里「扫一遍找首个不一致」换成「只看第 0 个
    /// 成员与其他成员」之类的不完整实现 ⇒ 第三条（第 2 个成员先分叉的构造）红。
    #[test]
    fn all_agree_prefix_equals_min_pairwise_prefix() {
        // 构造：a 与 b 在前 4 行一致；c 在第 2 行就分叉（首个不一致 = 索引 2）。
        let a = SessionFingerprint {
            line_count: 9,
            prefix_hashes: vec![1, 2, 3, 4, 5],
            full_hash: 0,
        };
        let b = SessionFingerprint {
            line_count: 7,
            prefix_hashes: vec![1, 2, 3, 4, 6],
            full_hash: 0,
        };
        let c = SessionFingerprint {
            line_count: 6,
            prefix_hashes: vec![1, 2, 9, 9, 9],
            full_hash: 0,
        };
        let fps = vec![Some(a.clone()), Some(b.clone()), Some(c.clone())];

        let reference = [
            common_prefix_len(&a, &b),
            common_prefix_len(&a, &c),
            common_prefix_len(&b, &c),
        ]
        .into_iter()
        .min()
        .unwrap();
        assert_eq!(reference, 2, "参考实现：第 2 行即分叉");

        let members: Vec<(String, String)> = ["a", "b", "c"]
            .iter()
            .map(|cid| ("uid".to_string(), cid.to_string()))
            .collect();
        let status = derive_content_status(&members, &fps, None, &mut |_, _| None);
        assert_eq!(
            status["commonPrefix"],
            json!(2),
            "一遍扫过全体 = 两两最小值"
        );
        assert_eq!(status["deltas"]["a"], json!(7), "9 - 2");
        assert_eq!(status["deltas"]["b"], json!(5), "7 - 2");
        assert_eq!(status["deltas"]["c"], json!(4), "6 - 2");
        assert_eq!(status["latestLineCount"], json!(9));
        // 公共前缀（2）没覆盖到最短副本（6 行）⇒ 分叉。
        assert_eq!(status["status"], json!(STATUS_DIVERGE));

        // 全体一致 ⇒ latest；行数不等但前缀覆盖最短 ⇒ behind。
        // ⚠️ 构造必须**自洽**：`prefix_hashes.len() <= line_count`（超过 512 行时才截断），
        // 否则「公共前缀 < 行数」会把它判成分叉 —— 这正是本条断言要挡的假数据。
        let full = SessionFingerprint {
            line_count: 5,
            prefix_hashes: vec![1, 2, 3, 4, 5],
            full_hash: 0,
        };
        let same = vec![Some(full.clone()), Some(full)];
        let equal = derive_content_status(&members[..2], &same, None, &mut |_, _| None);
        assert_eq!(equal["status"], json!(STATUS_LATEST));
        assert_eq!(equal["commonPrefix"], json!(5));
        assert_eq!(equal["latestLineCount"], json!(5));
        let prefix_only = vec![
            Some(a.clone()),
            Some(SessionFingerprint {
                line_count: 3,
                prefix_hashes: vec![1, 2, 3],
                full_hash: 0,
            }),
        ];
        let behind = derive_content_status(&members[..2], &prefix_only, None, &mut |_, _| None);
        assert_eq!(behind["status"], json!(STATUS_BEHIND));
        assert_eq!(
            behind["commonPrefix"],
            json!(3),
            "公共前缀 = 3（覆盖到最短副本）"
        );

        // 缺一个指纹 ⇒ 整体 unknown（**不臆造**）。
        let missing = vec![Some(a), None];
        assert_eq!(
            derive_content_status(&members[..2], &missing, None, &mut |_, _| None)["status"],
            json!(STATUS_UNKNOWN)
        );
    }

    /// ★ 缓存按 **(size, mtime)** 失效：**只追加几行**就必须给出新读数。
    ///
    /// 可证伪：把 `FingerprintStore::valid` 里的判据删成「存在即命中」
    /// ⇒ 第二条断言红（会拿到追加前的行数）。
    #[test]
    fn fingerprint_store_invalidates_when_file_grows() {
        let (home, projects) = temp_projects("cache");
        write_jsonl(&projects, "ws-a", "cid-1", 5);
        let index = build_projects_index_in(&projects);
        let members = vec![("uid-a".to_string(), "cid-1".to_string())];

        let mut store = FingerprintStore::default();
        let first = fingerprints_for_members(&mut store, Region::Cn, &index, &members);
        assert_eq!(first[0].as_ref().unwrap().line_count, 5);

        // 命中：缓存里的读数被复用（内容未变 ⇒ 行数不变）。
        let cached = fingerprints_for_members(&mut store, Region::Cn, &index, &members);
        assert_eq!(cached[0].as_ref().unwrap().line_count, 5);

        // 追加一行（客户端继续对话）⇒ **必须**读到新行数。
        let path = projects.join("ws-a").join("cid-1.jsonl");
        let mut body = std::fs::read_to_string(&path).unwrap();
        body.push_str("{\"type\":\"message\",\"sessionId\":\"cid-1\",\"n\":5}\n");
        std::fs::write(&path, body).unwrap();

        let after = fingerprints_for_members(&mut store, Region::Cn, &index, &members);
        assert_eq!(
            after[0].as_ref().unwrap().line_count,
            6,
            "文件变长 ⇒ 缓存必须失效（否则会一直显示旧行数）"
        );
        std::fs::remove_dir_all(home).unwrap();
    }

    /// ★ 端到端（**不碰真实 home**）：目录里的 jsonl → 指纹 → 组状态。
    ///
    /// 这条覆盖「索引 + 并行读取 + 归一化 + 派生」的整条接线 —— 上面的用例各自
    /// 只覆盖一段，缺了它，「接线错了但每段都对」不会被发现。
    #[test]
    fn content_status_end_to_end_from_disk() {
        let (home, projects) = temp_projects("e2e");
        // 副本 a：12 行；副本 a-copy：内容相同（id 已归一化）⇒ 应当「已一致」。
        write_jsonl(&projects, "ws-a", "cid-a", 12);
        write_jsonl(&projects, "ws-b", "cid-a-copy", 12);
        // 副本 c：前缀 10 行 + 自己 2 行 ⇒ 相对最短副本（12）是**追加** ⇒ behind。
        write_jsonl(&projects, "ws-c", "cid-c", 14);

        let index = build_projects_index_in(&projects);
        let mut store = FingerprintStore::default();
        let members = vec![
            ("uid-a".to_string(), "cid-a".to_string()),
            ("uid-b".to_string(), "cid-a-copy".to_string()),
        ];
        let fingerprints = fingerprints_for_members(&mut store, Region::Cn, &index, &members);
        let status = derive_content_status(&members, &fingerprints, None, &mut |_, _| None);
        assert_eq!(
            status["status"],
            json!(STATUS_LATEST),
            "两份同名内容（换了 id）必须判「已一致」—— 归一化没生效就会误判分叉"
        );
        assert_eq!(status["commonPrefix"], json!(12));

        // 三副本：c 多 2 行 ⇒ behind（公共前缀仍是 12，覆盖到最短副本）。
        let mut three = members.clone();
        three.push(("uid-c".to_string(), "cid-c".to_string()));
        let fingerprints = fingerprints_for_members(&mut store, Region::Cn, &index, &three);
        let status = derive_content_status(&three, &fingerprints, None, &mut |_, _| None);
        assert_eq!(status["status"], json!(STATUS_BEHIND));
        assert_eq!(status["latestLineCount"], json!(14));
        assert_eq!(status["deltas"]["cid-c"], json!(2));
        assert_eq!(status["deltas"]["cid-a"], json!(0));

        // 目录里没有的 cid ⇒ `None`（**没有内容可读**不是错误）⇒ 整体 unknown。
        let ghost = vec![
            ("uid-a".to_string(), "cid-a".to_string()),
            ("uid-b".to_string(), "cid-ghost".to_string()),
        ];
        let fingerprints = fingerprints_for_members(&mut store, Region::Cn, &index, &ghost);
        assert!(fingerprints[1].is_none());
        assert_eq!(
            derive_content_status(&ghost, &fingerprints, None, &mut |_, _| None)["status"],
            json!(STATUS_UNKNOWN)
        );
        std::fs::remove_dir_all(home).unwrap();
    }

    // ------------------------------------------------------- issue #141：超窗口的长会话

    /// 写一份会话正文，并允许改写**指定行**（用来造「窗口之外才分叉」的现场）。
    fn write_jsonl_with(
        projects: &Path,
        workspace: &str,
        cid: &str,
        lines: usize,
        rewrite: impl Fn(usize, String) -> String,
    ) {
        let mut body = String::new();
        for index in 0..lines {
            let line = format!("{{\"type\":\"message\",\"sessionId\":\"{cid}\",\"n\":{index}}}");
            body.push_str(&rewrite(index, line));
            body.push('\n');
        }
        let dir = projects.join(workspace);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{cid}.jsonl")), body).unwrap();
    }

    /// 生产同款探针（缓存 → 只读到第 N 行 → 回填缓存）。
    fn probe_for<'a>(
        store: &'a mut FingerprintStore,
        index: &'a HashMap<String, PathBuf>,
        members: &'a [(String, String)],
        fingerprints: &'a [Option<SessionFingerprint>],
    ) -> impl FnMut(usize, usize) -> Option<u64> + 'a {
        move |position: usize, offset: usize| {
            let fingerprint = fingerprints.get(position)?.as_ref()?;
            if offset >= fingerprint.line_count {
                return Some(fingerprint.full_hash);
            }
            let (_uid, cid) = members.get(position)?;
            let path = index.get(cid)?;
            let key = fingerprint_key(Region::Cn, cid);
            if let Some(digest) = store.probe(&key, offset) {
                return Some(digest);
            }
            let digest = prefix_digest_of_file(path, cid, offset)?;
            store.record_probe(&key, offset, digest);
            Some(digest)
        }
    }

    /// ★ issue #141 的核心回归：**逐字节相同的长会话不许被判成「有分歧」**。
    ///
    /// 620 行 > [`PREFIX_HASH_LIMIT`] ⇒ 旧判据 `common(512) < min_lines(620)` **恒为真**，
    /// 会无条件报 `diverge`（用户点「处理分歧」又什么都不发生 —— 全量比对认为本来就一致）。
    ///
    /// 可证伪：把 `truncated` 分支里的 `full_hash` 比较删掉 / 恒为 `false` ⇒ 本条红。
    #[test]
    fn long_identical_copies_are_not_reported_as_divergent() {
        let (home, projects) = temp_projects("long-identical");
        write_jsonl(&projects, "ws-a", "cid-a", 620);
        write_jsonl(&projects, "ws-b", "cid-a-copy", 620);
        let index = build_projects_index_in(&projects);
        let mut store = FingerprintStore::default();
        let members = vec![
            ("uid-a".to_string(), "cid-a".to_string()),
            ("uid-b".to_string(), "cid-a-copy".to_string()),
        ];
        let fingerprints = fingerprints_for_members(&mut store, Region::Cn, &index, &members);
        // 行数相同 ⇒ 不该碰探针（零额外 IO）。
        let mut probe = |_: usize, _: usize| -> Option<u64> { panic!("行数相同不该读盘") };
        let status = derive_content_status(&members, &fingerprints, None, &mut probe);
        assert_eq!(
            status["status"],
            json!(STATUS_LATEST),
            "两份 620 行、内容逐字节相同（只换了 id）⇒ 必须「已一致」"
        );
        assert_eq!(status["commonPrefix"], json!(620));
        assert_eq!(status["commonPrefixExact"], json!(true));
        assert_eq!(status["deltas"]["cid-a"], json!(0));
        std::fs::remove_dir_all(home).unwrap();
    }

    /// ★ 超窗口的「只追加」必须仍判 `behind`（旧判据下 `behind` 对长会话**永不可达**）。
    ///
    /// 同时钉住探针：620 行那份是 660 行那份的**真前缀** ⇒ 公共前缀 = 620（不是 512）。
    #[test]
    fn long_copy_that_only_grew_is_behind_with_exact_prefix() {
        let (home, projects) = temp_projects("long-behind");
        write_jsonl(&projects, "ws-a", "cid-a", 620);
        write_jsonl(&projects, "ws-b", "cid-b", 660);
        let index = build_projects_index_in(&projects);
        let mut store = FingerprintStore::default();
        let members = vec![
            ("uid-a".to_string(), "cid-a".to_string()),
            ("uid-b".to_string(), "cid-b".to_string()),
        ];
        let fingerprints = fingerprints_for_members(&mut store, Region::Cn, &index, &members);
        let status = derive_content_status(
            &members,
            &fingerprints,
            None,
            &mut probe_for(&mut store, &index, &members, &fingerprints),
        );
        assert_eq!(
            status["status"],
            json!(STATUS_BEHIND),
            "短的那份是长的真前缀 ⇒ 只追加即可，不是分歧"
        );
        assert_eq!(
            status["commonPrefix"],
            json!(620),
            "公共前缀必须给出**真值**（不是窗口上限 512）"
        );
        assert_eq!(status["commonPrefixExact"], json!(true));
        assert_eq!(status["deltas"]["cid-a"], json!(0));
        assert_eq!(status["deltas"]["cid-b"], json!(40));
        // ★ 探针已记进缓存 ⇒ 第二次开页零 IO（`list_replica_groups_for` 的承诺）。
        let key = fingerprint_key(Region::Cn, "cid-b");
        assert!(
            store.probe(&key, 620).is_some(),
            "验证过的前缀摘要必须留在缓存里（否则每次开页都要重读）"
        );
        // ★ 而且必须**随缓存落盘**：不落盘的话，「重启后第一次开页」仍然要重读长文件，
        //   「命中零 IO」这条承诺就是空话。
        let cache = home.join("cache.bin");
        assert!(store.save_if_worthwhile(&cache), "有新条目 ⇒ 必须落盘");
        let reloaded = FingerprintStore::load_from(&cache);
        assert_eq!(
            reloaded.probe(&key, 620),
            store.probe(&key, 620),
            "探针没有往返 ⇒ 落盘格式漏了这一节"
        );
        std::fs::remove_dir_all(home).unwrap();
    }

    /// ★ 超窗口的**真分歧**：行数相同但正文在窗口之外改过 ⇒ `diverge`，且公共前缀只是下界。
    #[test]
    fn long_copies_with_rewritten_tail_are_divergent() {
        let (home, projects) = temp_projects("long-diverge-same");
        write_jsonl(&projects, "ws-a", "cid-a", 620);
        // 第 600 行（窗口之外）换掉一个字符 ⇒ 前 512 行仍然全同。
        write_jsonl_with(&projects, "ws-b", "cid-b", 620, |index, line| {
            if index == 600 {
                line.replace("\"n\":600", "\"n\":600,\"edited\":true")
            } else {
                line
            }
        });
        let index = build_projects_index_in(&projects);
        let mut store = FingerprintStore::default();
        let members = vec![
            ("uid-a".to_string(), "cid-a".to_string()),
            ("uid-b".to_string(), "cid-b".to_string()),
        ];
        let fingerprints = fingerprints_for_members(&mut store, Region::Cn, &index, &members);
        let status = derive_content_status(
            &members,
            &fingerprints,
            None,
            &mut probe_for(&mut store, &index, &members, &fingerprints),
        );
        assert_eq!(status["status"], json!(STATUS_DIVERGE));
        assert_eq!(
            status["commonPrefixExact"],
            json!(false),
            "窗口之外改过 ⇒ 512 只是**下界**，界面不许说「共同旧版 512 条」"
        );
        std::fs::remove_dir_all(home).unwrap();
    }

    /// ★ 超窗口 + 行数不等 + 窗口之外改过 ⇒ 前缀关系不成立 ⇒ `diverge`（不是 `behind`）。
    ///
    /// 这一条挡的是「为了修 #141 就把长会话一律当 `behind`」的偷懒修法 ——
    /// 那会让「只追加」把分叉行覆盖成一段混合历史。
    #[test]
    fn long_copy_with_divergent_middle_is_not_behind() {
        let (home, projects) = temp_projects("long-diverge-diff");
        write_jsonl(&projects, "ws-a", "cid-a", 620);
        write_jsonl_with(&projects, "ws-b", "cid-b", 660, |index, line| {
            if index == 590 {
                line.replace("\"n\":590", "\"n\":590,\"edited\":true")
            } else {
                line
            }
        });
        let index = build_projects_index_in(&projects);
        let mut store = FingerprintStore::default();
        let members = vec![
            ("uid-a".to_string(), "cid-a".to_string()),
            ("uid-b".to_string(), "cid-b".to_string()),
        ];
        let fingerprints = fingerprints_for_members(&mut store, Region::Cn, &index, &members);
        let status = derive_content_status(
            &members,
            &fingerprints,
            None,
            &mut probe_for(&mut store, &index, &members, &fingerprints),
        );
        assert_eq!(
            status["status"],
            json!(STATUS_DIVERGE),
            "短的那份不是长的前缀 ⇒ 只能走覆盖式统一"
        );
        std::fs::remove_dir_all(home).unwrap();
    }

    /// ★ 取不到前缀摘要 ⇒ `unknown`（**不把「读不到」当成「相同」**）。
    #[test]
    fn long_group_without_probe_stays_unknown() {
        let (home, projects) = temp_projects("long-unknown");
        write_jsonl(&projects, "ws-a", "cid-a", 620);
        write_jsonl(&projects, "ws-b", "cid-b", 660);
        let index = build_projects_index_in(&projects);
        let mut store = FingerprintStore::default();
        let members = vec![
            ("uid-a".to_string(), "cid-a".to_string()),
            ("uid-b".to_string(), "cid-b".to_string()),
        ];
        let fingerprints = fingerprints_for_members(&mut store, Region::Cn, &index, &members);
        let status = derive_content_status(&members, &fingerprints, None, &mut |_, _| None);
        assert_eq!(status["status"], json!(STATUS_UNKNOWN));
        assert_eq!(status["commonPrefix"], Value::Null);
        std::fs::remove_dir_all(home).unwrap();
    }

    // ---------------------------------------------------------------- 落盘缓存

    /// ★ 落盘缓存**往返**：写出去再读回来，读数与身份逐条一致。
    ///
    /// 可证伪：把 `save_if_worthwhile` 里的 `line_count` 改成不写（写 0）⇒ 第二条断言红。
    #[test]
    fn fingerprint_cache_round_trips() {
        let (home, projects) = temp_projects("cache-roundtrip");
        let cache = home.join("cache.bin");
        write_jsonl(&projects, "ws-a", "cid-1", 7);

        let mut store = FingerprintStore::default();
        store.put(
            fingerprint_key(Region::Cn, "cid-1"),
            1234,
            1_700_000_000_123,
            SessionFingerprint {
                line_count: 7,
                prefix_hashes: vec![10, 20, 30],
                full_hash: 0,
            },
        );
        assert!(store.save_if_worthwhile(&cache), "有改动就必须落盘");
        assert!(
            !store.save_if_worthwhile(&cache),
            "落盘后不再是 dirty（全命中的开页一个字节都不写）"
        );

        let reloaded = FingerprintStore::load_from(&cache);
        let entry = reloaded
            .entries
            .get(&fingerprint_key(Region::Cn, "cid-1"))
            .unwrap();
        assert_eq!(entry.size, 1234);
        assert_eq!(entry.mtime_ms, 1_700_000_000_123);
        assert_eq!(entry.fingerprint.line_count, 7);
        assert_eq!(entry.fingerprint.prefix_hashes, vec![10, 20, 30]);
        assert_eq!(
            entry.fingerprint.full_hash, 0,
            "整份摘要必须一起往返（#141 的超窗口判定全靠它）"
        );
        assert!(
            !reloaded.dirty,
            "载入不算改动（否则每次开页都会白写一份 106 MB）"
        );

        std::fs::remove_dir_all(home).unwrap();
    }

    /// ★★★ 跨「重启」复用：**没有重新读正文**也能拿到读数。
    ///
    /// 证明方式（唯一可靠的一种）：把文件内容**换成等长的另一份**、并把 mtime **改回去** ——
    /// 此时 (size, mtime) 与缓存一致 ⇒ 命中路径**必须**给出**旧**行数。
    /// 若读到的是新内容（行数变了），说明它根本没走缓存、偷偷读了盘。
    ///
    /// 这同时把「同尺寸同 mtime 改写会被漏掉」这条**已知边界**钉成断言：它是**刻意**接受的
    /// （客户端追加式写入必然改 size 或 mtime；为它每次开页重读 66 GB 是本末倒置）。
    #[test]
    fn persisted_cache_is_reused_without_reading_content() {
        let (home, projects) = temp_projects("cache-reuse");
        let cache = home.join("cache.bin");
        write_jsonl(&projects, "ws-a", "cid-1", 3);
        let path = projects.join("ws-a").join("cid-1.jsonl");
        let original_mtime = std::fs::metadata(&path).unwrap().modified().unwrap();

        // 第一趟：真读一遍并落盘。
        let mut store = FingerprintStore::default();
        let members = vec![("uid-a".to_string(), "cid-1".to_string())];
        let index = build_projects_index_in(&projects);
        let first = fingerprints_for_members(&mut store, Region::Cn, &index, &members);
        assert_eq!(first[0].as_ref().unwrap().line_count, 3);
        assert!(store.save_if_worthwhile(&cache));

        // 「重启」：新进程只有磁盘上的缓存。
        let mut store = FingerprintStore::load_from(&cache);

        // 等长改写 + mtime 改回去 ⇒ 按 (size, mtime) 判据**仍是命中**。
        let rewritten = "{\"type\":\"message\",\"sessionId\":\"cid-1\",\"n\":9}\n".repeat(3);
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            rewritten.len() as u64,
            "构造前提：两份内容必须等长"
        );
        std::fs::write(&path, &rewritten).unwrap();
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(original_mtime).unwrap();
        drop(file);

        let reused = fingerprints_for_members(&mut store, Region::Cn, &index, &members);
        // 行数仍是 3（两份都 3 行）⇒ 用 hash 证明：命中的是**旧**内容的前缀 hash。
        assert_eq!(
            reused[0].as_ref().unwrap().prefix_hashes,
            first[0].as_ref().unwrap().prefix_hashes,
            "同 (size, mtime) ⇒ 必须直接复用缓存读数；hash 变了说明它偷读了盘"
        );

        // 反向对照：mtime 变了（正常的追加）⇒ **必须**重读，hash 随之变化。
        let appended = format!("{rewritten}{{\"type\":\"message\"}}\n");
        std::fs::write(&path, &appended).unwrap();
        let refreshed = fingerprints_for_members(&mut store, Region::Cn, &index, &members);
        assert_eq!(
            refreshed[0].as_ref().unwrap().line_count,
            4,
            "尺寸变了必须重读"
        );
        assert_ne!(
            refreshed[0].as_ref().unwrap().prefix_hashes,
            first[0].as_ref().unwrap().prefix_hashes,
            "内容变了 hash 必须变（证明上面那条不是「hash 恒等」）"
        );

        std::fs::remove_dir_all(home).unwrap();
    }

    /// ★ 缓存文件损坏 / 版本不符 ⇒ **不 panic、不给定错误读数**（fail-safe 成空表）。
    ///
    /// ⚠️ 魔数不符必须**整体丢弃**：那是「布局变了」，按新布局读老字节会得到静默的错读数。
    #[test]
    fn corrupt_fingerprint_cache_degrades_to_empty() {
        let (home, projects) = temp_projects("cache-corrupt");
        let cache = home.join("cache.bin");
        write_jsonl(&projects, "ws-a", "cid-1", 2);

        let mut store = FingerprintStore::default();
        store.put(
            fingerprint_key(Region::Cn, "cid-1"),
            10,
            20,
            SessionFingerprint {
                line_count: 2,
                prefix_hashes: vec![1, 2],
                full_hash: 0,
            },
        );
        assert!(store.save_if_worthwhile(&cache));
        let good = std::fs::read(&cache).unwrap();

        // 魔数不符 ⇒ 空（不是「按新布局硬读」）。
        let mut wrong_magic = good.clone();
        wrong_magic[..8].copy_from_slice(b"BSFPC999");
        std::fs::write(&cache, &wrong_magic).unwrap();
        assert_eq!(
            FingerprintStore::load_from(&cache).entries.len(),
            0,
            "版本 / 魔数不符必须整体丢弃"
        );

        // 中途截断 ⇒ 保留已解析部分，**不 panic**。
        std::fs::write(&cache, &good[..good.len() - 5]).unwrap();
        let truncated = FingerprintStore::load_from(&cache);
        assert!(truncated.entries.len() <= 1, "截断最多留下完整解析的那几条");

        // 空文件 / 垃圾字节 ⇒ 空表。
        for payload in [Vec::new(), b"not-a-cache".to_vec(), vec![0u8; 64]] {
            std::fs::write(&cache, &payload).unwrap();
            assert_eq!(FingerprintStore::load_from(&cache).entries.len(), 0);
        }
        // 文件根本不存在 ⇒ 空表（首次运行）。
        assert_eq!(
            FingerprintStore::load_from(&home.join("nope.bin"))
                .entries
                .len(),
            0
        );

        std::fs::remove_dir_all(home).unwrap();
    }

    /// ★ 落盘**不是**「有改动就写」：条目集合没变、且新读数太少时**不写**（106 MB 整份重写）。
    ///
    /// 可证伪：把 `save_if_worthwhile` 里的 `structural` / `fresh_reads` 判据删掉
    /// （退回「dirty 就写」）⇒ 第一条「不该写」断言红。
    #[test]
    fn cache_write_is_skipped_for_tiny_updates() {
        let (home, projects) = temp_projects("cache-threshold");
        let cache = home.join("cache.bin");
        write_jsonl(&projects, "ws-a", "cid-1", 3);
        let path = projects.join("ws-a").join("cid-1.jsonl");

        // 模拟「上一次已经落过盘」：1 条条目，`entries_at_load` 与之一致。
        let mut store = FingerprintStore::default();
        store.put(
            fingerprint_key(Region::Cn, "cid-1"),
            1,
            1,
            SessionFingerprint {
                line_count: 3,
                prefix_hashes: vec![1],
                full_hash: 0,
            },
        );
        assert!(
            store.save_if_worthwhile(&cache),
            "首次构建（条目数变了）必须写"
        );
        let after_first = std::fs::read(&cache).unwrap();

        // 内容变了（模拟用户聊了几句）⇒ 只有 1 条新读数、条目数不变 ⇒ **不该重写 106 MB**。
        let fingerprint = fingerprint_of_file(&path, "cid-1").unwrap();
        store.put(fingerprint_key(Region::Cn, "cid-1"), 99, 99, fingerprint);
        assert!(
            !store.save_if_worthwhile(&cache),
            "只有 1 条新读数、条目数没变 ⇒ 不值得重写整份缓存"
        );
        assert_eq!(
            std::fs::read(&cache).unwrap(),
            after_first,
            "跳过落盘时文件必须**一个字节都没变**"
        );

        // 攒够 32 条 ⇒ 值得写。
        for index in 0..FINGERPRINT_CACHE_MIN_PERSIST_READS {
            store.put(
                fingerprint_key(Region::Cn, &format!("filler-{index}")),
                1,
                1,
                SessionFingerprint {
                    line_count: 1,
                    prefix_hashes: vec![index as u64],
                    full_hash: 0,
                },
            );
        }
        // ⚠️ 注意：上面这轮 **条目数变了** ⇒ `structural` 也为真；这里要单独验的是
        //    「fresh_reads 判据本身有效」—— 所以再补一次只有读数、没有新条目的场景。
        assert!(store.save_if_worthwhile(&cache), "条目数变了 ⇒ 必须写");

        let mut store = FingerprintStore::load_from(&cache);
        let before = std::fs::read(&cache).unwrap();
        for _ in 0..FINGERPRINT_CACHE_MIN_PERSIST_READS {
            store.put(
                fingerprint_key(Region::Cn, "cid-1"),
                2,
                2,
                SessionFingerprint {
                    line_count: 3,
                    prefix_hashes: vec![2],
                    full_hash: 0,
                },
            );
        }
        assert!(
            store.save_if_worthwhile(&cache),
            "同一个键重读 32 次 ⇒ fresh_reads 达标 ⇒ 必须写（证明该判据真的在起作用）"
        );
        assert_ne!(std::fs::read(&cache).unwrap(), before, "这次必须真的重写了");

        std::fs::remove_dir_all(home).unwrap();
    }

    /// ★ 剪枝：只清「本 region 且本次没请求」的条目 —— 别的 region 与本次请求过的必须留。
    ///
    /// 可证伪：把 `prune_region` 里的前缀判断去掉（退化成按 key 是否存在）
    /// ⇒ 别的 region 的条目会被连坐清掉 ⇒ 第一条保留断言红。
    #[test]
    fn prune_region_keeps_other_regions() {
        let mut store = FingerprintStore::default();
        for (region, cid) in [
            (Region::Cn, "keep"),
            (Region::Cn, "stale"),
            (Region::Global, "other-region"),
        ] {
            store.put(
                fingerprint_key(region, cid),
                1,
                1,
                SessionFingerprint {
                    line_count: 1,
                    prefix_hashes: vec![7],
                    full_hash: 0,
                },
            );
        }
        let mut keep = std::collections::HashSet::new();
        keep.insert(fingerprint_key(Region::Cn, "keep"));
        let removed = store.prune_region(Region::Cn, &keep);

        assert_eq!(removed, 1, "只该剪掉 CN 里没被请求的那一条");
        assert!(store
            .entries
            .contains_key(&fingerprint_key(Region::Cn, "keep")));
        assert!(!store
            .entries
            .contains_key(&fingerprint_key(Region::Cn, "stale")));
        assert!(
            store
                .entries
                .contains_key(&fingerprint_key(Region::Global, "other-region")),
            "别的 region 的条目与本次剪枝无关"
        );
    }

    /// ★ P14 S2：基线的**前缀验证**在 core（原先在前端）—— 验证不过 ⇒ `null`，不编数。
    #[test]
    fn since_baseline_requires_a_verified_prefix() {
        let baseline = GroupBaseline {
            a: "cid-a".to_string(),
            b: "cid-b".to_string(),
            created_at: 1,
            line_count: 3,
            prefix_hashes: vec![1, 2, 3],
        };
        let members = vec![
            ("uid-a".to_string(), "cid-a".to_string()),
            ("uid-b".to_string(), "cid-b".to_string()),
            ("uid-c".to_string(), "cid-c".to_string()),
        ];

        // 前缀仍是真前缀 ⇒ 给出诚实增量（5 - 3 = 2）。
        let good = vec![
            Some(SessionFingerprint {
                line_count: 5,
                prefix_hashes: vec![1, 2, 3, 4, 5],
                full_hash: 0,
            }),
            Some(SessionFingerprint {
                line_count: 3,
                prefix_hashes: vec![1, 2, 3],
                full_hash: 0,
            }),
            Some(SessionFingerprint {
                line_count: 3,
                prefix_hashes: vec![1, 2, 3],
                full_hash: 0,
            }),
        ];
        let status = derive_content_status(&members, &good, Some(&baseline), &mut |_, _| None);
        assert_eq!(status["sinceBaseline"]["cid-a"], json!(2));
        assert_eq!(status["sinceBaseline"]["cid-b"], json!(0));
        // 基线是**成对**的：与它无关的成员**不在表里**（不是 0）。
        assert!(status["sinceBaseline"].get("cid-c").is_none());

        // 改写了更早的内容（第 3 行变了）⇒ 验证不过 ⇒ `null`（「新增几条」不成立）。
        let rewritten = vec![
            Some(SessionFingerprint {
                line_count: 5,
                prefix_hashes: vec![1, 2, 9, 4, 5],
                full_hash: 0,
            }),
            Some(SessionFingerprint {
                line_count: 3,
                prefix_hashes: vec![1, 2, 3],
                full_hash: 0,
            }),
            Some(SessionFingerprint {
                line_count: 3,
                prefix_hashes: vec![1, 2, 3],
                full_hash: 0,
            }),
        ];
        let status = derive_content_status(&members, &rewritten, Some(&baseline), &mut |_, _| None);
        assert!(status["sinceBaseline"]["cid-a"].is_null());
    }
}
