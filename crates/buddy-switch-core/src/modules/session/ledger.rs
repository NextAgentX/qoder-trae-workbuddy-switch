//! A4-07 从 session.rs 纯搬移的子模块（ledger 域）。
//! 父模块 session/mod.rs 通过 pub use ledger::* 重导出，crate::modules::session::Foo 路径不变。
use super::*;

/// 复制去重账本相对于 session 数据目录的文件名。
///
/// 存放形如 `{ "source_uid\u{1f}target_uid\u{1f}source_cid": new_cid }` 的映射。
pub(super) const COPY_LEDGER_FILE: &str = "buddy-switch-copy-ledger.json";

/// 复合键分隔符（Unit Separator；正常 uid / uuid 不会包含）。
pub(super) const LEDGER_SEP: char = '\u{1f}';

pub(super) fn copy_ledger_path_for(region: Region) -> PathBuf {
    session_data_dir(region).join(COPY_LEDGER_FILE)
}

/// Whether a replica endpoint is still materialized for this region.
///
/// A row counts as present when either:
/// - the project index contains its `.jsonl` body, or
/// - the sessions table has a live (`deleted_at IS NULL`) row owned by that uid.
///
/// Missing `workbuddy.db` or an unreadable table returns `None`: "cannot prove
/// absent" must never prune a ledger edge.
pub(super) fn replica_endpoint_is_live(
    conn: Option<&Connection>,
    projects: &HashMap<String, PathBuf>,
    uid: &str,
    cid: &str,
) -> Option<bool> {
    if projects.contains_key(cid) {
        return Some(true);
    }
    let conn = conn?;
    if !table_exists(conn, "sessions") {
        return None;
    }
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sessions \
         WHERE id = ?1 AND (user_id = ?2 OR user_id IS NULL OR user_id = '') \
         AND deleted_at IS NULL)",
        rusqlite::params![cid, uid],
        |row| row.get::<_, i64>(0),
    )
    .ok()
    .map(|count| count != 0)
}

/// Prune ledger edges whose **target endpoint** no longer exists (issue #203).
///
/// The copy ledger is a dedupe mechanism, so deleting a client-side session does
/// not remove its edge. The replica page then renders ghost nodes forever.
///
/// Safety boundary:
/// - only same-region three-part keys are considered;
/// - malformed keys, cross-region keys, missing ledger and unreadable DB are kept;
/// - source endpoints are not pruned: source sessions may belong to another
///   account whose local DB row is not enough to prove absence;
/// - a target is removed only when `replica_endpoint_is_live` returns `Some(false)`.
pub(super) fn prune_deleted_replica_edges_at(
    region: Region,
    db_path: &Path,
    projects_root: &Path,
    ledger_path: &Path,
) -> Value {
    let mut ledger = load_copy_ledger_at(ledger_path);
    if ledger.is_empty() {
        return json!({
            "region": region.as_str(),
            "scanned": 0,
            "removed": 0,
            "kept": 0,
            "removedKeys": [],
        });
    }
    let projects = build_projects_index_in(projects_root);
    let conn = open_db(db_path, true);
    let conn = conn.as_ref();
    let mut removed = Vec::new();
    let mut kept = 0usize;

    let keys: Vec<String> = ledger.keys().cloned().collect();
    for key in keys {
        let Some((_source_uid, target_uid, _source_cid)) = parse_copy_ledger_key_same_region(&key)
        else {
            kept += 1;
            continue;
        };
        let Some(target_cid) = ledger.get(&key).and_then(ledger_new_of) else {
            kept += 1;
            continue;
        };
        match replica_endpoint_is_live(conn, &projects, &target_uid, &target_cid) {
            Some(false) => {
                ledger.remove(&key);
                removed.push(key);
            }
            _ => kept += 1,
        }
    }

    let removed_count = removed.len();
    if removed_count > 0 && !save_copy_ledger_at(ledger_path, &ledger) {
        return json!({
            "region": region.as_str(),
            "scanned": kept + removed_count,
            "removed": 0,
            "kept": kept + removed_count,
            "error": "failed to write ledger",
            "removedKeys": [],
        });
    }
    json!({
        "region": region.as_str(),
        "scanned": kept + removed_count,
        "removed": removed_count,
        "kept": kept,
        "removedKeys": removed,
    })
}

/// Prune stale replica edges for the active store and return a structured report.
pub fn prune_deleted_replica_edges_for(region: Region) -> Value {
    prune_deleted_replica_edges_at(
        region,
        &workbuddy_db_path_for(region),
        &session_data_dir(region).join("projects"),
        &copy_ledger_path_for(region),
    )
}

// ---------------------------------------------------------------------------
// P14 S2 · 基线对（「上次一致点」）
// ---------------------------------------------------------------------------

/// 基线文件的文件名（region 由**目录**分家，与 [`COPY_LEDGER_FILE`] 同款）。
///
/// ⚠️ 与账本**分开两个文件**：账本是「谁复制过谁」的**去重机制**（改它会静默改变
/// P8 行为），基线是「上次一致到第几条」的**附属信息**。混在一起会让「清基线」
/// 这种无害操作变成「清去重记录」——那是不可逆的。
pub(super) const SESSION_BASELINE_FILE: &str = "buddy-switch-session-baselines.json";

/// 基线键的分隔符（Record Separator）。
///
/// ⚠️ **必须与顶点键内部的 `\u{1f}` 不同**，否则解析键时会与顶点自带的分隔符混淆。
pub(super) const BASELINE_SEP: char = '\u{1e}';

/// 一对副本的「**上次一致点**」—— 内容身份的**稳定**快照。
///
/// ## 为什么可以落盘（与「本模块刻意不用 sha2」不矛盾）
///
/// [`SessionFingerprint`] 的 hash 是 FNV-1a：**纯函数**，同一份字节在任何进程 /
/// 任何版本里都得到同一个值 ⇒ 落盘安全。参考实现之所以改用 `sha2`，是因为它用的是
/// `DefaultHasher`（那个才跨版本不稳）。**本仓没有那个问题，所以不引入 `sha2` 依赖。**
///
/// ## 与 `prefixHashes` 上限的关系
///
/// 逐行 hash 只取**前 [`PREFIX_HASH_LIMIT`] 行**（与 [`fingerprint_of_file`] 同一口径）。
/// 超长会话的「一致点」在 512 行之后**不可分辨** —— 这是本仓既有取舍，基线**沿用**它，
/// 不偷偷放大（两套上限并存会让「共同旧版」与「上次一致点」在不同尺度上打架）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairBaseline {
    /// 建立时刻（ms）。
    pub created_at: i64,
    /// 一致点的行数。
    pub line_count: usize,
    /// 前 N 行的逐行 hash（见结构体文档）。
    pub prefix_hashes: Vec<u64>,
}

pub(super) fn session_baseline_path_for(region: Region) -> PathBuf {
    session_data_dir(region).join(SESSION_BASELINE_FILE)
}

/// 基线键：两个会话 id 的**有序**拼接（`a < b`）⇒ 与「谁复制给谁」的方向无关。
///
/// ⚠️ 用 **cid** 而不是 `uid␟cid`：建立基线时手边只有 cid（`unify` 路径拿不到 uid），
/// 而 cid 是 UUID ⇒ 同一 region 内不会撞。顶点键是给**组连通**用的，两者键空间不同，
/// **不要互相套用**。
pub(super) fn baseline_key(a: &str, b: &str) -> String {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    format!("{lo}{BASELINE_SEP}{hi}")
}

/// 读取基线表；文件缺失 / 损坏 / 结构不符 ⇒ 空表（视为**没有基线**，**不臆造**）。
pub(super) fn load_session_baselines_at(path: &Path) -> serde_json::Map<String, Value> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return serde_json::Map::new();
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    }
}

/// 原子写回基线表。失败不致命（下次复制会重建），返回是否成功。
pub(super) fn save_session_baselines_at(path: &Path, baselines: &serde_json::Map<String, Value>) -> bool {
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let content =
        serde_json::to_string_pretty(&Value::Object(baselines.clone())).unwrap_or_default();
    crate::modules::config::atomic_write(path, &content).is_ok()
}

/// 读一份**可用于基线**的指纹：读不到 / 正文为空 ⇒ `None`（**不建**一个空的一致点）。
pub(super) fn baseline_fingerprint_of(path: &Path, cid: &str) -> Option<SessionFingerprint> {
    let fingerprint = fingerprint_of_file(path, cid)?;
    (fingerprint.line_count > 0).then_some(fingerprint)
}

/// 一条基线的 JSON 形态 —— **两条写入路径共用**（`CopyBatch` 的复制、`unify` 的覆盖）。
///
/// 抽出来的理由：两条路径若各写一份字段，迟早一边多一个 `sourceUid`、一边少一个
/// `lineCount`，而「上次一致点」在两个来源上就**不可比**了。
pub(super) fn baseline_value(fingerprint: &SessionFingerprint) -> Value {
    json!({
        "createdAt": now_ms(),
        "lineCount": fingerprint.line_count,
        "prefixHashes": fingerprint.prefix_hashes,
    })
}

/// 当前指纹是否仍与持久化基线一致。`None` 表示基线前缀太短，无法证明正文未变。
pub(super) fn fingerprint_matches_baseline(current: &SessionFingerprint, baseline: &Value) -> Option<bool> {
    let line_count = baseline.get("lineCount")?.as_u64()? as usize;
    let hashes: Vec<u64> = baseline
        .get("prefixHashes")?
        .as_array()?
        .iter()
        .map(Value::as_u64)
        .collect::<Option<Vec<_>>>()?;
    if current.line_count != line_count {
        return Some(false);
    }
    let comparable = line_count.min(PREFIX_HASH_LIMIT);
    if hashes.len() < comparable || current.prefix_hashes.len() < comparable {
        return None;
    }
    if current.prefix_hashes[..comparable] != hashes[..comparable] {
        return Some(false);
    }
    (line_count <= hashes.len()).then_some(true)
}

/// ★ P14 S2：**分歧统一**成功（真的覆盖了）⇒ 记一条基线。
///
/// 与 [`CopyBatch::record_baseline`] **同口径**（都走 [`baseline_value`]）：
/// 覆盖之后两份内容逐行一致 ⇒ 这一刻就是新的「上次一致点」。
///
/// ⚠️ 只在 `overwritten == true` 时调用 —— 「本来就一致」的那条分支**没写盘**，
/// 不是一次新的会合，不该刷新一致点（否则会把旧的、更早的一致点覆盖掉，
/// 反而丢掉「他们从什么时候开始分叉」这条信息）。
pub(super) fn record_pair_baseline_for(region: Region, source_cid: &str, target_cid: &str, dst: &Path) {
    let Some(fingerprint) = baseline_fingerprint_of(dst, target_cid) else {
        return;
    };
    let path = session_baseline_path_for(region);
    let mut baselines = load_session_baselines_at(&path);
    baselines.insert(
        baseline_key(source_cid, target_cid),
        baseline_value(&fingerprint),
    );
    save_session_baselines_at(&path, &baselines);
}

/// 解析账本路径：仅用于单测把读写重定向到临时目录，**普通调用一律传 `None`**。
pub(super) fn resolve_ledger_path(region: Region, override_path: Option<&Path>) -> PathBuf {
    match override_path {
        Some(p) => p.to_path_buf(),
        None => copy_ledger_path_for(region),
    }
}

/// 构造账本复合键：`source_uid ␟ target_uid ␟ source_cid`。
///
/// 三元组缺一不可：同一源会话复制给不同目标账号是两次独立操作；
/// 同一目标账号从不同源账号复制同名 cid 也应各自成条。
pub(super) fn copy_ledger_key(source_uid: &str, target_uid: &str, source_cid: &str) -> String {
    format!("{source_uid}{LEDGER_SEP}{target_uid}{LEDGER_SEP}{source_cid}")
}

/// 跨版本复制的账本键：在三元键前加**源 region** 前缀。
///
/// 同版本刻意保持原键 —— 否则既有账本全部失配，老用户会被判成「没复制过」而重复复制；
/// 跨版本必须加前缀 —— 否则「CN 的 uid-a 复制给 X」与「Global 的 uid-a 复制给 X」
/// 会共用一条登记，其中一侧被错误跳过。
pub(super) fn copy_ledger_key_for(
    source_region: Region,
    target_region: Region,
    source_uid: &str,
    target_uid: &str,
    source_cid: &str,
) -> String {
    let base = copy_ledger_key(source_uid, target_uid, source_cid);
    if source_region == target_region {
        base
    } else {
        format!("{}{LEDGER_SEP}{base}", source_region.as_str())
    }
}

/// 账本值里的字段名（issue #147：值从裸 `new_cid` 升级为带血缘的对象）。
///
/// 旧值是字符串 `"<new_cid>"`，新值是
/// `{"new": "<new_cid>", "originUid": "<原始账号>", "originCid": "<原始会话>"}`。
/// 两种都要能读 —— 用户升级前的账本不能作废（否则所有会话被重新复制一遍）。
pub(super) const LEDGER_NEW: &str = "new";
pub(super) const LEDGER_ORIGIN_UID: &str = "originUid";
pub(super) const LEDGER_ORIGIN_CID: &str = "originCid";

/// 从账本值取副本 id：兼容旧格式（裸字符串）与新格式（对象）。
pub(super) fn ledger_new_of(value: &Value) -> Option<String> {
    let new = match value {
        Value::String(text) => Some(text.as_str()),
        Value::Object(map) => map.get(LEDGER_NEW).and_then(Value::as_str),
        _ => None,
    }?;
    let trimmed = new.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// 从账本值取血缘 `(origin_uid, origin_cid)`；旧格式（无血缘）返回 `None`。
pub(super) fn ledger_origin_of(value: &Value) -> Option<(String, String)> {
    let map = value.as_object()?;
    let uid = map.get(LEDGER_ORIGIN_UID)?.as_str()?.trim();
    let cid = map.get(LEDGER_ORIGIN_CID)?.as_str()?.trim();
    (!uid.is_empty() && !cid.is_empty()).then(|| (uid.to_string(), cid.to_string()))
}

/// 读取「副本会话 → 来源账号/会话/目标账号」索引，供今日用量按复制时刻切分归属。
///
/// 旧格式账本没有 lineage；调用方仍能识别副本与目标账号，但复制前的用量只能进 unknown。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CopyLedgerLineage {
    pub(crate) origin_uid: Option<String>,
    pub(crate) origin_cid: Option<String>,
    pub(crate) target_uid: String,
}

pub(crate) fn copy_ledger_lineage_for(region: Region) -> HashMap<String, CopyLedgerLineage> {
    let ledger = load_copy_ledger_at(&copy_ledger_path_for(region));
    let mut lineage = HashMap::new();
    let mut ambiguous = BTreeSet::new();
    for (key, value) in ledger {
        let parts: Vec<&str> = key.split(LEDGER_SEP).collect();
        let target_uid = match parts.as_slice() {
            [source_uid, target_uid, source_cid]
                if !source_uid.is_empty() && !target_uid.is_empty() && !source_cid.is_empty() =>
            {
                *target_uid
            }
            [source_region, source_uid, target_uid, source_cid]
                if matches!(*source_region, "cn" | "global")
                    && !source_uid.is_empty()
                    && !target_uid.is_empty()
                    && !source_cid.is_empty() =>
            {
                *target_uid
            }
            _ => continue,
        };
        let Some(new_cid) = ledger_new_of(&value) else {
            continue;
        };
        if ambiguous.contains(&new_cid) {
            continue;
        }
        let (origin_uid, origin_cid) = ledger_origin_of(&value)
            .map(|(uid, cid)| (Some(uid), Some(cid)))
            .unwrap_or((None, None));
        let mapped = CopyLedgerLineage {
            origin_uid,
            origin_cid,
            target_uid: target_uid.to_string(),
        };
        match lineage.get(&new_cid) {
            Some(previous) if previous != &mapped => {
                lineage.remove(&new_cid);
                ambiguous.insert(new_cid);
            }
            Some(_) => {}
            None => {
                lineage.insert(new_cid, mapped);
            }
        }
    }
    lineage
}

/// 从账本键里取 `target_uid`（键形如 `[region␟]source␟target␟cid`）。
pub(super) fn ledger_key_target(key: &str) -> Option<String> {
    let parts: Vec<&str> = key.split(LEDGER_SEP).collect();
    match parts.as_slice() {
        [_, target, _] => Some((*target).to_string()),
        [_, _, target, _] => Some((*target).to_string()),
        _ => None,
    }
}

/// 从账本构建两个血缘索引（issue #147）。
///
/// - `copy_origins`：副本 id → `(origin_uid, origin_cid)` —— 回答「这个 cid 是哪个原始会话的副本」；
/// - `origin_copied`：`(origin_cid, target_uid)` —— 回答「该原始会话是否已复制给目标账号」。
///
/// 旧格式条目（值是裸字符串）没有血缘 ⇒ 只能当「它不是副本」，两个索引里都不出现。
// 两个血缘索引同返回，容器 + 元组嵌套较深；局部放行 type_complexity，不改变索引构建语义。
#[allow(clippy::type_complexity)]
pub(super) fn build_origin_indexes(
    ledger: &serde_json::Map<String, Value>,
) -> (HashMap<String, (String, String)>, HashSet<(String, String)>) {
    let mut copy_origins = HashMap::new();
    let mut origin_copied = HashSet::new();
    for (key, value) in ledger {
        let Some(new_cid) = ledger_new_of(value) else {
            continue;
        };
        let Some(origin) = ledger_origin_of(value) else {
            continue;
        };
        if let Some(target) = ledger_key_target(key) {
            origin_copied.insert((origin.1.clone(), target));
        }
        copy_origins.insert(new_cid, origin);
    }
    (copy_origins, origin_copied)
}

/// 读取复制账本；文件缺失 / 损坏 / 结构不符时返回空表（视为无登记）。
pub(super) fn load_copy_ledger_at(path: &Path) -> serde_json::Map<String, Value> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return serde_json::Map::new();
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    }
}

/// 原子写回复制账本。写入失败不致命（下次会重新复制），返回是否成功。
pub(super) fn save_copy_ledger_at(path: &Path, ledger: &serde_json::Map<String, Value>) -> bool {
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let content = serde_json::to_string_pretty(&Value::Object(ledger.clone())).unwrap_or_default();
    crate::modules::config::atomic_write(path, &content).is_ok()
}

/// 该账号名下是否存在未删除的指定会话（db 为准；**连接由调用方给**）。
///
/// 连接版供批量管线整批复用（[`CopyBatch::dst_conn`]）—— 旧实现每次判定都重开一次库。
pub(super) fn session_exists_with(conn: &Connection, cid: &str, uid: &str) -> bool {
    if !table_exists(conn, "sessions") {
        return false;
    }
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sessions \
         WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL)",
        rusqlite::params![cid, uid],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| n != 0)
    .unwrap_or(false)
}

/// 在账本中登记一次成功的复制（`#[cfg(test)]`：只服务单测按路径重定向）。
///
/// ⚠️ 生产路径走 [`CopyBatch::ledger_record`] + [`CopyBatch::flush_ledger`]（整批一次落盘），
/// 本函数只服务「单测把账本读写重定向到临时目录」的场景；改去重语义前先读
/// [`list_replica_groups_for`] 头部那段警告。
#[cfg(test)]
pub(super) fn record_copy_ledger_at(
    source_region: Region,
    target_region: Region,
    override_path: Option<&Path>,
    source_uid: &str,
    target_uid: &str,
    source_cid: &str,
    new_cid: &str,
) -> bool {
    let path = resolve_ledger_path(target_region, override_path);
    let mut ledger = load_copy_ledger_at(&path);
    ledger.insert(
        copy_ledger_key_for(
            source_region,
            target_region,
            source_uid,
            target_uid,
            source_cid,
        ),
        Value::String(new_cid.to_string()),
    );
    save_copy_ledger_at(&path, &ledger)
}

/// 副本组的顶点标识：`uid␟cid`（仅用于本次连通计算，**不外泄**）。
pub(super) fn replica_vertex_key(uid: &str, cid: &str) -> String {
    format!("{uid}{LEDGER_SEP}{cid}")
}

/// ★ P14 S1：**组结构指纹**（乐观令牌的本体）—— 只由「组里有哪些副本」决定。
///
/// ## 它挡的是什么
///
/// 用户看到的副本组是**某一时刻**的账本快照。若在用户点「同步 / 统一」之前账本又变了
/// （复制到新账号 ⇒ 组里多一个成员），前端算出来的任务清单就是**对着旧组**算的：
/// 源副本的选取、要覆盖的目标集合都可能已经不对。⇒ **指纹不符即拒绝提交，让用户刷新**。
///
/// ## 三条设计约束
///
/// 1. **顺序无关**：账本的插入顺序不该改变指纹（调用方可能从任意顺序的 map 迭代出来）；
/// 2. **不读 jsonl**：只吃「成员顶点」这一份**已经在手**的数据 —— [`replica_groups_from_ledger`]
///    是**纯函数**（无 IO），指纹必须保持这一点，否则它的可测性就没了；
/// 3. **不落盘**：与参考实现不同（那边把令牌写成 `previews/{id}.json`，为的是跨
///    「预览 → 确认弹窗 → 提交」三段存活）。本仓的提交是**同进程内的连续动作**，且后端
///    **本来就会独立复核内容**（[`append_delta_between_files`] 的 `common < shorter` 拒绝）
///    ⇒ 落盘是过度设计。令牌随 `list_session_replicas` 的响应返回、由前端原样带回。
///
/// ## ⚠️ 这是「陈旧检测」，不是「安全边界」
///
/// 64 位 FNV 可以被构造碰撞，但伪造令牌在这里**换不到任何东西** —— 真正的写入门禁是
/// 后端对**内容**的独立复核（见 [`append_delta_between_files`] / [`unify_replica_between_files`]）。
/// **不要**把它当鉴权用，也不要因为它可碰撞就认为它没用：它挡的是**误操作**，不是攻击者。
///
/// 返回 16 位小写十六进制（稳定 ⇒ 可直接进 JSON、可当 React key 的一部分）。
pub fn group_fingerprint(members: &[(String, String)]) -> String {
    let mut keys: Vec<String> = members
        .iter()
        .map(|(uid, cid)| replica_vertex_key(uid, cid))
        .collect();
    keys.sort();
    keys.dedup();

    let mut state = fnv1a(&(keys.len() as u64).to_be_bytes(), FNV_OFFSET_BASIS);
    for key in &keys {
        // ★ 长度前缀：否则 ["ab","c"] 与 ["a","bc"] 会拼成同一串字节（撞指纹）。
        state = fnv1a(&(key.len() as u64).to_be_bytes(), state);
        state = fnv1a(key.as_bytes(), state);
    }
    format!("{state:016x}")
}

/// 把账本键解析回**同 region** 的 `(source_uid, target_uid, source_cid)`。
///
/// **只接受三元键**（同 region 复制）。跨 region 的四元键（带源 region 前缀，见
/// [`copy_ledger_key_for`]）本期**不引入**（P8 ✅ #2）⇒ 返回 `None`。
///
/// ⚠️ 键格式的定义在 [`copy_ledger_key`] / [`copy_ledger_key_for`] —— 解析与构造必须
/// **同处一地维护**（这正是下面 [`list_replica_groups_for`] 函数头那条注释要守的同一件事）。
pub(super) fn parse_copy_ledger_key_same_region(key: &str) -> Option<(String, String, String)> {
    let mut parts = key.split(LEDGER_SEP);
    let source_uid = parts.next()?;
    let target_uid = parts.next()?;
    let source_cid = parts.next()?;
    // 还有第 4 段 ⇒ 跨 region 四元键 ⇒ 本期不引入。
    if parts.next().is_some() {
        return None;
    }
    if source_uid.is_empty() || target_uid.is_empty() || source_cid.is_empty() {
        return None;
    }
    Some((
        source_uid.to_string(),
        target_uid.to_string(),
        source_cid.to_string(),
    ))
}

/// ★ 只读：把 copy ledger 的边连通成「会话副本组」（P8 T02）。
///
/// ⚠️ **这是一个内部去重账本被提升为产品语义；改动去重逻辑前先看这里。**
///    ledger 本是「同一源会话 → 同一目标账号只复制一次」的去重机制（[`CopyBatch::ledger_hit`] /
///    [`CopyBatch::ledger_record`]），P8 把它当作「副本边」的数据源暴露给前端。**优化 / 重构去重
///    会静默改变 P8 的行为**（那是最难查的一类缺陷）—— 改前先读本注释，并跑
///    `replica_groups_*` 的单测。
///
/// ## 数据源与范围
/// - 数据源 = `buddy-switch-copy-ledger.json`（[`COPY_LEDGER_FILE`]），**只读**（绝不写回）。
/// - **只读当前 region** 的账本（P8 ✅ #2）：跨 region 的四元键**不引入**（语义不清）。
/// - **不改 ledger 结构、不新增模型** —— 只是把既有边读出来连通。
///
/// ## 「组」的定义
/// 把 `(source_uid, source_cid)` 与 `(target_uid, new_cid)` 当作图的顶点、账本条当作边，
/// **连通即一组**（连通分量）。返回值**只含 ledger 里确有的字段**（`accountUid` /
/// `sessionId` / `region`）；`title` / `updatedAt` / `hasHistory` **不在 ledger 里**
/// ⇒ 由**前端**用 `list_sessions` / 账号 store join 补齐，**后端不臆造**。
///
/// ## ⚠️ 返回值无内容信息
/// 值是 `new_cid`（字符串，无消息计数 / base）⇒ 前端**推不出**「落后 / 分叉」
/// （§3.15.2「时间新 ≠ 内容新」）。本命令**不得**被用来派生组状态。
///
/// 返回：
/// ```json
/// { "groups": [ { "key": "…", "replicas": [ { "accountUid": "…", "sessionId": "…", "region": "cn" } ] } ],
///   "source": "ledger" | "empty" }
/// ```
pub fn list_replica_groups_for(region: Region) -> Value {
    let (entries, source) = replica_group_entries(region, None);
    render_replica_groups(region, entries, source)
}

pub(super) fn render_replica_groups(region: Region, entries: Vec<ReplicaGroupEntry>, source: &str) -> Value {
    if entries.is_empty() {
        // 无可用登记（文件缺失 / 空 / 只有跨 region 边）⇒ 前端渲染结构化空态。
        // ⚠️ **此时不动缓存**：账本损坏读到空时剪枝 / 落盘会把好端端的一份缓存毁掉。
        return json!({ "groups": [], "source": "empty" });
    }
    // ★ 内容状态：**在这里算完**，只把每组几个整数回给前端（见 [`derive_content_status`]）。
    //   `projects/` 索引只建一次 —— 逐副本重扫目录是「加载很久」的第二大来源。
    let projects: HashMap<_, _> = entries
        .iter()
        .flat_map(|entry| entry.regions.iter().copied())
        .collect::<HashSet<_>>()
        .into_iter()
        .map(|member_region| (member_region, build_projects_index_for(member_region)))
        .collect();
    let mut store = fingerprint_store().lock().unwrap();
    let mut groups: Vec<Value> = Vec::with_capacity(entries.len());
    // 本次真的请求过的键 ⇒ 用来剪掉「会话已被删掉」的陈旧条目（缓存不无限长）。
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for entry in &entries {
        let mut fingerprints = vec![None; entry.members.len()];
        for member_region in Region::all() {
            let Some(index) = projects.get(&member_region) else {
                continue;
            };
            let (positions, members): (Vec<_>, Vec<_>) = entry
                .members
                .iter()
                .enumerate()
                .filter(|(position, _)| entry.regions[*position] == member_region)
                .map(|(position, member)| (position, member.clone()))
                .unzip();
            let reads = fingerprints_for_members(&mut store, member_region, index, &members);
            for (position, fingerprint) in positions.into_iter().zip(reads) {
                fingerprints[position] = fingerprint;
                seen.insert(fingerprint_key(member_region, &entry.members[position].1));
            }
        }
        let baseline = newest_baseline(&entry.baselines);
        let mut json = entry.json.clone();
        // ★ issue #141：超窗口组的前缀验证。**只有**「最短副本 > 512 行且行数不等」时才会
        //   真的读盘，且只读到第 N 行就停（不是读全文）；算出来的摘要记进探针位随缓存落盘
        //   ⇒ 同一对文件下次开页**零 IO**（`FingerprintStore` 的「命中不读盘」不被破坏）。
        let mut probe = |index: usize, offset: usize| -> Option<u64> {
            let fingerprint = fingerprints.get(index)?.as_ref()?;
            if offset >= fingerprint.line_count {
                return Some(fingerprint.full_hash);
            }
            let (_uid, cid) = entry.members.get(index)?;
            let member_region = *entry.regions.get(index)?;
            let path = projects.get(&member_region)?.get(cid)?;
            let key = fingerprint_key(member_region, cid);
            if let Some(digest) = store.probe(&key, offset) {
                return Some(digest);
            }
            let digest = prefix_digest_of_file(path, cid, offset)?;
            store.record_probe(&key, offset, digest);
            Some(digest)
        };
        if let Some(object) = json.as_object_mut() {
            object.insert(
                "content".to_string(),
                derive_content_status(&entry.members, &fingerprints, baseline, &mut probe),
            );
        }
        groups.push(json);
    }
    // ★ 落盘：全命中时 `dirty` 为假 ⇒ **一个字节都不写**（见 [`FingerprintStore`] 的说明）。
    //   载入失败 / 写失败都不影响本次读数（缓存只是加速器）。
    store.prune_region(region, &seen);
    let cache_path = fingerprint_cache_path();
    store.save_if_worthwhile(&cache_path);
    json!({ "groups": groups, "source": source })
}

/// [`list_replica_groups_for`] 的**纯结构**版本（**不读 jsonl**，仅单测重定向账本用）。
///
/// ⚠️ 与 [`list_replica_groups_for`] 的差别只有「有没有 `content`」这一块 ——
/// 这是刻意的：单测必须能在**不碰真实 home** 的前提下断言组结构与「上次一致点」的归属，
/// 而内容状态天然要读盘（走 [`replica_group_entries`] + 显式传入的 projects 根）。
#[cfg(test)]
pub(super) fn list_replica_groups_at(region: Region, override_path: Option<&Path>) -> Value {
    let (entries, source) = replica_group_entries(region, override_path);
    let groups: Vec<Value> = entries.into_iter().map(|entry| entry.json).collect();
    if groups.is_empty() {
        json!({ "groups": [], "source": "empty" })
    } else {
        json!({ "groups": groups, "source": source })
    }
}

/// 一个副本组的**内部形态**：结构（`json`，给前端）+ 成员顶点（给内容状态）。
pub(super) struct ReplicaGroupEntry {
    /// 成员顶点 `(uid, cid)`，已排序、已去重。
    members: Vec<(String, String)>,
    regions: Vec<Region>,
    /// 该组在组内命中的基线（两端成员都在组内），**已按 `createdAt` 升序**。
    baselines: Vec<GroupBaseline>,
    /// 出给前端的 JSON（`key` / `replicas` / `previewToken` / `baseline`）。
    /// ⚠️ **不含逐行 hash** —— 那是 200 MB 级的历史包袱（见 [`GroupContentStatus`]）。
    json: Value,
}

/// 账本 + 基线表 → 组（**唯一**的组结构来源，纯函数；`override_path` 只服务单测）。
pub(super) fn replica_group_entries(
    region: Region,
    override_path: Option<&Path>,
) -> (Vec<ReplicaGroupEntry>, &'static str) {
    let path = resolve_ledger_path(region, override_path);
    let ledger = load_copy_ledger_at(&path);
    // ★ P14 S2：基线表与账本**同目录**（`session_baseline_path_for` 也是
    //   `session_data_dir(region).join(…)`）⇒ 给了账本重定向时基线也跟着重定向，
    //   单测**不会摸到真实 home**（这是本仓踩过四次的坑）。
    let baselines_path = match override_path {
        Some(path) => path.with_file_name(SESSION_BASELINE_FILE),
        None => session_baseline_path_for(region),
    };
    let baselines = load_session_baselines_at(&baselines_path);
    let entries = replica_groups_from_ledger(region, &ledger, &parse_group_baselines(&baselines));
    let source = if entries.is_empty() {
        "empty"
    } else {
        "ledger"
    };
    (entries, source)
}

/// 把账本（`键 → new_cid`）连通成 `(组键, 成员顶点)`；输出**稳定**（组与组内成员都排序）。
///
/// ## 为什么单独抽出来
///
/// 这是 [`replica_groups_from_ledger`]（出 JSON 给前端）与 [`group_fingerprint_index`]
/// （出令牌给写入口复核）的**共同底座**。两处必须看到**同一份**组结构 —— 否则
/// 前端拿到的令牌与后端复核时算出来的指纹会永远对不上（一类极难查的「莫名失效」）。
///
/// 组键 = 分量内字典序最小的 `uid␟cid`（稳定、可复现；用于 React key / 抽屉定位）。
pub(super) fn replica_group_members_from_ledger(
    ledger: &serde_json::Map<String, Value>,
) -> Vec<(String, Vec<(String, String)>)> {
    // 邻接表：顶点键 `uid␟cid` → 邻居集合；`label` 供输出还原 `(uid, cid)`。
    let mut adjacency: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut label: HashMap<String, (String, String)> = HashMap::new();

    for (key, value) in ledger {
        // 只认**同 region 三元键**；跨 region 四元键本期不引入（✅ #2）。
        let Some((source_uid, target_uid, source_cid)) = parse_copy_ledger_key_same_region(key)
        else {
            continue;
        };
        // 值为空串 / 空对象的登记视作无登记（与 `CopyBatch::ledger_hit` 的判据一致）。
        // ★ issue #147：值可能是 `{new, originUid, originCid}` 对象，统一走 `ledger_new_of`。
        let Some(new_cid) = ledger_new_of(value) else {
            continue;
        };
        let source_key = replica_vertex_key(&source_uid, &source_cid);
        let target_key = replica_vertex_key(&target_uid, &new_cid);
        label
            .entry(source_key.clone())
            .or_insert((source_uid, source_cid));
        label
            .entry(target_key.clone())
            .or_insert((target_uid, new_cid.clone()));
        adjacency
            .entry(source_key.clone())
            .or_default()
            .insert(target_key.clone());
        adjacency.entry(target_key).or_default().insert(source_key);
    }

    // 顶点按字典序遍历，保证组内成员与组间顺序都可复现。
    let mut vertices: Vec<String> = adjacency.keys().cloned().collect();
    vertices.sort();

    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut groups: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for start in &vertices {
        if visited.contains(start) {
            continue;
        }
        // BFS 取连通分量。
        let mut queue: VecDeque<String> = VecDeque::new();
        queue.push_back(start.clone());
        visited.insert(start.clone());
        let mut members: Vec<(String, String)> = Vec::new();
        while let Some(current) = queue.pop_front() {
            if let Some((uid, cid)) = label.get(&current) {
                members.push((uid.clone(), cid.clone()));
            }
            if let Some(neighbors) = adjacency.get(&current) {
                for neighbor in neighbors {
                    if visited.insert(neighbor.clone()) {
                        queue.push_back(neighbor.clone());
                    }
                }
            }
        }
        members.sort();
        members.dedup();
        let group_key = members
            .first()
            .map(|(uid, cid)| replica_vertex_key(uid, cid))
            .unwrap_or_default();
        groups.push((group_key, members));
    }

    groups.sort_by(|left, right| left.0.cmp(&right.0));
    groups
}

/// 解析基线键（`cid\u{1e}cid`）→ `(a, b)`；结构不符 ⇒ `None`（**当作没有基线**）。
///
/// ⚠️ 键的构造与解析必须**同处一地维护**（同 [`copy_ledger_key`] 的纪律）。
pub(super) fn parse_baseline_key(key: &str) -> Option<(String, String)> {
    let mut parts = key.split(BASELINE_SEP);
    let a = parts.next()?;
    let b = parts.next()?;
    if parts.next().is_some() || a.is_empty() || b.is_empty() {
        return None;
    }
    Some((a.to_string(), b.to_string()))
}

/// 组内的一条「上次一致点」（含两端 cid —— 键里的信息，值里没有）。
#[derive(Clone)]
pub(super) struct GroupBaseline {
    // `pub(super)`：父模块 session/mod.rs 单测需构造 / 断言基线字段。
    pub(super) a: String,
    pub(super) b: String,
    pub(super) created_at: i64,
    pub(super) line_count: usize,
    pub(super) prefix_hashes: Vec<u64>,
}

/// 基线表 → 结构化条目（一次解析，各组复用）。结构不符的条目**当作没有基线**。
pub(super) fn parse_group_baselines(baselines: &serde_json::Map<String, Value>) -> Vec<GroupBaseline> {
    baselines
        .iter()
        .filter_map(|(key, value)| {
            let (a, b) = parse_baseline_key(key)?;
            Some(GroupBaseline {
                a,
                b,
                created_at: value.get("createdAt").and_then(Value::as_i64).unwrap_or(0),
                line_count: value.get("lineCount").and_then(Value::as_u64).unwrap_or(0) as usize,
                prefix_hashes: value
                    .get("prefixHashes")
                    .and_then(Value::as_array)
                    .map(|hashes| hashes.iter().filter_map(Value::as_u64).collect())
                    .unwrap_or_default(),
            })
        })
        .collect()
}

/// 本组**最近一次**一致点：`createdAt` 最大；并列时按 `(a, b)` 字典序取最大。
///
/// ⚠️ 并列必须**确定性**地取同一个 —— 否则同一次加载的两次渲染可能选到不同基线
/// （与前端原实现 `newestBaseline` 同判据，逐条对齐）。
pub(super) fn newest_baseline(baselines: &[GroupBaseline]) -> Option<&GroupBaseline> {
    let mut best: Option<&GroupBaseline> = None;
    for candidate in baselines {
        best = Some(match best {
            None => candidate,
            Some(current) => {
                let better = if candidate.created_at != current.created_at {
                    candidate.created_at > current.created_at
                } else if candidate.a != current.a {
                    candidate.a > current.a
                } else {
                    candidate.b > current.b
                };
                if better {
                    candidate
                } else {
                    current
                }
            }
        });
    }
    best
}

/// 把账本连通成副本组（内部形态：结构 JSON + 成员顶点 + 组内基线）。
///
/// 组上只回 ledger 里确有的字段（`accountUid` / `sessionId` / `region`）外加：
/// - `previewToken`（= [`group_fingerprint`]）—— 前端提交时原样带回，供 [`verify_preview_token`] 复核；
/// - `baseline`（★ P14 S2）—— 本组**两端成员都在组内**的最近一次一致点（`createdAt` /
///   `lineCount` / `a` / `b`），无基线 ⇒ `null`（**不臆造**一个一致点）。
///
/// ⚠️ **不回 `prefixHashes`**：验证「基线是不是当前内容的真前缀」需要逐行 hash，
/// 但那是**后端**的活（[`derive_content_status`]）；把它塞进列表响应曾是 200 MB 级的
/// 包袱。前端只需要**结论**（`content.sinceBaseline`）。
pub(super) fn replica_groups_from_ledger(
    region: Region,
    ledger: &serde_json::Map<String, Value>,
    baselines: &[GroupBaseline],
) -> Vec<ReplicaGroupEntry> {
    replica_group_members_from_ledger(ledger)
        .into_iter()
        .map(|(key, members)| {
            let regions = vec![region; members.len()];
            replica_group_entry(key, members, regions, baselines)
        })
        .collect()
}

pub(super) fn replica_group_entry(
    key: String,
    members: Vec<(String, String)>,
    regions: Vec<Region>,
    baselines: &[GroupBaseline],
) -> ReplicaGroupEntry {
    let cids: BTreeSet<&str> = members.iter().map(|(_, cid)| cid.as_str()).collect();
    let mut group_baselines: Vec<GroupBaseline> = baselines
        .iter()
        .filter(|baseline| cids.contains(baseline.a.as_str()) && cids.contains(baseline.b.as_str()))
        .cloned()
        .collect();
    // 稳定输出：`createdAt` 升序，其次 `a` / `b` 字典序。
    group_baselines.sort_by(|left, right| {
        (left.created_at, &left.a, &left.b).cmp(&(right.created_at, &right.a, &right.b))
    });

    let replicas: Vec<Value> = members
        .iter()
        .zip(&regions)
        .map(|((uid, cid), region)| {
            json!({
                "accountUid": uid,
                "sessionId": cid,
                "region": region.as_str(),
            })
        })
        .collect();
    let baseline_json = newest_baseline(&group_baselines)
        .map(|baseline| {
            json!({
                "a": baseline.a,
                "b": baseline.b,
                "createdAt": baseline.created_at,
                "lineCount": baseline.line_count,
            })
        })
        .unwrap_or(Value::Null);
    let json = json!({
        "key": key,
        "replicas": replicas,
        "previewToken": group_fingerprint(&members),
        "baseline": baseline_json,
    });
    ReplicaGroupEntry {
        members,
        regions,
        baselines: group_baselines,
        json,
    }
}

// ---------------------------------------------------------------------------
// ★ 组内容状态（原先在前端派生，现收口到 core）
// ---------------------------------------------------------------------------

/// 组状态（与前端 `SessionGroupStatus` **同取值、同判据**）。
pub const STATUS_LATEST: &str = "latest";
pub const STATUS_BEHIND: &str = "behind";
pub const STATUS_DIVERGE: &str = "diverge";
pub const STATUS_UNKNOWN: &str = "unknown";

/// 一组副本的**内容级**状态 —— 会话列表要展示的**全部**内容结论。
///
/// ## 为什么必须搬到 core
///
/// 前端要自己算这个状态，就得拿到**每个副本**的前 512 行逐行 hash：真机账本
/// 25,487 个副本 ⇒ 约 **200 MB** JSON 过 IPC（1300 万个整数），再在 JS 里逐对比较。
/// 后果是会话页**永远转圈**（JSON.parse + O(N²·512) 双重爆炸）。而结论本身只有
/// **每组几个整数** ⇒ 在 core 算完再回。
///
/// ## 算法：O(N·512) 而不是 O(N²·512)
///
/// 「两两公共前缀的**最小值**」与「**全体一致**的最大前缀长度 `k`」恒等：
/// 任意一对至少有 `k` 行相同 ⇒ 两两最小 ≥ `k`；又因 `k` 极大，必存在两个成员在第
/// `k+1` 行不同（否则 `k` 可以取更大）⇒ 两两最小 ≤ `k`。⇒ 取等。
/// 于是只需**一遍扫过全体成员**，不必逐对比较（真机最大组 1338 个成员：
/// 两两 = 89 万对 ≈ 4.6 亿次比较 → 变成 68 万次）。
///
/// ## 判据（与前端逐字对齐，改一处必须同步另一处）
///
/// - `latest`：行数全相同且内容相同（公共前缀 = 行数；超窗口时用整份摘要）；
/// - `behind`：行数不等，但**最短副本是其余成员的前缀** ⇒ 只是有人多写了，无分叉；
/// - `diverge`：在共同旧版之后各自改过（窗口内即分叉，或前缀关系不成立）；
/// - `unknown`：**有副本取不到指纹**，或**超窗口且无法验证前缀关系**
///   ⇒ 诚实标注，**不臆造**。
///
/// ## ★ issue #141：窗口被截断时**不许**拿 512 当全文
///
/// `prefix_hashes` 最多 [`PREFIX_HASH_LIMIT`] 项，而旧判据是「公共前缀 < 最短副本行数
/// ⇒ `diverge`」⇒ 只要组内最短副本 **> 512 行**，`common ≤ 512 < min_lines` **恒为真**
/// ⇒ 逐字节相同的长会话也报「有分歧」。连带三个后果：`behind` 对长会话**永不可达**
/// （「安全同步（只追加）」按钮再也不出现）、用户被引向**覆盖式**统一（会丢目标侧新行）、
/// `deltas` 虚增（800 行的会话被算成「落后 288 条」）。
///
/// 现在的处置分三档（只在**窗口被截断**时才多走两步）：
///
/// 1. 行数全相同 ⇒ 比 `full_hash`：全等 ⇒ `latest`，否则 `diverge`（**精确**，零额外 IO）；
/// 2. 行数不等 ⇒ 逐成员验证「它是不是**最长副本**的前缀」：取最长副本**前 N 行**的累计
///    摘要（`probe`，N = 该成员行数）与它的 `full_hash` 比。全过 ⇒ `behind`；
///    有一条不过 ⇒ `diverge`；取不到摘要 ⇒ `unknown`（**不把读不到当成相同**）；
/// 3. `commonPrefix` 在「超窗口 + 有分叉」时只是**下界**（≥512）⇒ 用
///    `commonPrefixExact: false` 标出来，界面据此说「至少 N 条」而不是「N 条」。
///
/// ⚠️ **不得**用 `updatedAt` 派生本状态（`P8-ARCH.md` §1.2「时间新 ≠ 内容新」）。
/// 本函数**根本不接触**会话行 —— 输入只有指纹、基线与一个按需取摘要的 `probe`。
pub(super) fn derive_content_status(
    members: &[(String, String)],
    fingerprints: &[Option<SessionFingerprint>],
    baseline: Option<&GroupBaseline>,
    probe: &mut dyn FnMut(usize, usize) -> Option<u64>,
) -> Value {
    if members.len() < 2 {
        return unknown_content_status();
    }
    let mut list: Vec<&SessionFingerprint> = Vec::with_capacity(fingerprints.len());
    for fingerprint in fingerprints {
        // 缺一个 ⇒ 整体 `unknown`（宁可说「未知」，也不用部分数据冒充完整结论）。
        let Some(fingerprint) = fingerprint.as_ref() else {
            return unknown_content_status();
        };
        list.push(fingerprint);
    }

    // ★ 一遍扫过全体成员：公共前缀 = 所有成员都一致的最大前缀长度（见函数头证明）。
    let shortest_prefix = list
        .iter()
        .map(|f| f.prefix_hashes.len())
        .min()
        .unwrap_or(0);
    let mut common = shortest_prefix;
    for index in 0..shortest_prefix {
        let first = list[0].prefix_hashes[index];
        if list.iter().any(|f| f.prefix_hashes[index] != first) {
            common = index;
            break;
        }
    }

    let counts: Vec<usize> = list.iter().map(|f| f.line_count).collect();
    let min_lines = counts.iter().copied().min().unwrap_or(0);
    let max_lines = counts.iter().copied().max().unwrap_or(0);

    // ★ 窗口真的被截断了？「最短的前缀窗口用满了」**且**「还有窗口之外的行」。
    //   两者缺一都不算截断：例如 512 行的会话，窗口恰好覆盖全文。
    let truncated = shortest_prefix == PREFIX_HASH_LIMIT && min_lines > PREFIX_HASH_LIMIT;

    let mut exact = true;
    let status: &str = if common < shortest_prefix {
        // 窗口内就已经分叉 ⇒ 与窗口大小无关的**确定**结论。
        STATUS_DIVERGE
    } else if !truncated {
        // 公共前缀覆盖到了最短副本（窗口没被用满）⇒ 旧判据在这里本来就是精确的。
        if max_lines == min_lines {
            STATUS_LATEST
        } else {
            STATUS_BEHIND
        }
    } else if max_lines == min_lines {
        // 截断 + 行数相同：窗口之外只可能「全同」或「有改写」，整份摘要一次判定。
        if list.iter().all(|f| f.full_hash == list[0].full_hash) {
            common = min_lines;
            STATUS_LATEST
        } else {
            // 有改写 ⇒ 公共前缀至少 512，但**具体多少**不知道 ⇒ 下界。
            exact = false;
            STATUS_DIVERGE
        }
    } else {
        // 截断 + 行数不等：验证「每个成员都是最长副本的前缀」。
        let longest = counts
            .iter()
            .enumerate()
            .max_by_key(|(_, lines)| **lines)
            .map(|(index, _)| index)
            .unwrap_or(0);
        let mut verdict = Some(true);
        for (index, fingerprint) in list.iter().enumerate() {
            if index == longest {
                continue;
            }
            let digest = if fingerprint.line_count == list[longest].line_count {
                // 同长 ⇒ 前缀即全文。
                Some(list[longest].full_hash)
            } else {
                probe(longest, fingerprint.line_count)
            };
            match digest {
                Some(digest) if digest == fingerprint.full_hash => {}
                Some(_) => {
                    verdict = Some(false);
                    break;
                }
                None => {
                    verdict = None;
                    break;
                }
            }
        }
        match verdict {
            // 全体都是最长副本的前缀 ⇒ 最短那份的**全文**就是全组公共前缀。
            Some(true) => {
                common = min_lines;
                STATUS_BEHIND
            }
            Some(false) => {
                exact = false;
                STATUS_DIVERGE
            }
            None => return unknown_content_status(),
        }
    };

    // 增量按 **cid** 聚合（同 cid 出现在不同账号 ⇒ 读数相同；与前端 `Map` 口径一致）。
    let mut deltas: BTreeMap<String, usize> = BTreeMap::new();
    for ((_, cid), fingerprint) in members.iter().zip(list.iter()) {
        deltas.insert(cid.clone(), fingerprint.line_count.saturating_sub(common));
    }

    // ★ P14 S2：相对「上次一致点」的增量 —— **先验证基线仍是当前内容的真前缀**。
    //   验证不过 ⇒ `null`（该副本改写过更早的内容，「新增了几条」这个问题不成立），
    //   **不编一个数**。基线是**成对**的 ⇒ 只给它的两端读数。
    let mut since_baseline: BTreeMap<String, Option<usize>> = BTreeMap::new();
    if let Some(baseline) = baseline {
        for ((_, cid), fingerprint) in members.iter().zip(list.iter()) {
            if *cid != baseline.a && *cid != baseline.b {
                continue;
            }
            let verified = baseline.line_count <= fingerprint.line_count
                && baseline.prefix_hashes.len() <= fingerprint.prefix_hashes.len()
                && baseline
                    .prefix_hashes
                    .iter()
                    .enumerate()
                    .all(|(index, hash)| fingerprint.prefix_hashes[index] == *hash);
            since_baseline.insert(
                cid.clone(),
                verified.then(|| fingerprint.line_count - baseline.line_count),
            );
        }
    }

    json!({
        "status": status,
        "commonPrefix": common,
        // ★ `false` ⇒ 上面的数只是**下界**（窗口被截断且确有分叉）。
        "commonPrefixExact": exact,
        "deltas": deltas,
        "latestLineCount": max_lines,
        "sinceBaseline": since_baseline,
    })
}

/// 取不到任何内容结论时的**诚实**形态（与前端 `empty` 常量同款）。
pub(super) fn unknown_content_status() -> Value {
    json!({
        "status": STATUS_UNKNOWN,
        "commonPrefix": Value::Null,
        "commonPrefixExact": false,
        "deltas": BTreeMap::<String, usize>::new(),
        "latestLineCount": Value::Null,
        "sinceBaseline": BTreeMap::<String, Option<usize>>::new(),
    })
}

/// 切换前把勾选的会话复制到目标账号（CN，路径 B）。返回复制报告。
pub fn copy_sessions_for_switch(
    progress: Option<&(dyn Fn(&str) + Send + Sync)>,
    target_acc: &Value,
    session_ids: &[String],
) -> Option<Value> {
    copy_sessions_for_switch_for(Region::Cn, progress, target_acc, session_ids)
}

/// 按 region（同一版本内）切换前把勾选的会话复制到目标账号（路径 B）。返回复制报告。
pub fn copy_sessions_for_switch_for(
    region: Region,
    progress: Option<&(dyn Fn(&str) + Send + Sync)>,
    target_acc: &Value,
    session_ids: &[String],
) -> Option<Value> {
    copy_sessions_for_switch_cross(region, region, progress, target_acc, session_ids)
}

/// 跨版本：把 `source_region` 当前登录账号的勾选会话复制到 `target_region` 的目标账号。
///
/// 源 uid 取自**源版本**的认证文件 —— 这正是跨版本的关键：沿用目标版本去取，
/// 取到的是目标版本自己的登录账号，会把「另一个账号」的会话搬过去。
///
/// `progress` 非空时按会话推送「正在复制会话（i/N）：标题」—— 切换流程靠它把
/// GB 级正文复制的等待**切成可见的步进**，避免界面长时间停在一条消息上被当成卡死。
pub fn copy_sessions_for_switch_cross(
    source_region: Region,
    target_region: Region,
    progress: Option<&(dyn Fn(&str) + Send + Sync)>,
    target_acc: &Value,
    session_ids: &[String],
) -> Option<Value> {
    let target_uid = target_acc
        .get("uid")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if target_uid.is_empty() {
        return None;
    }
    let source_uid = current_user_uid_for(source_region)?;
    // 同版本同 uid = 自我复制，无意义；跨版本 uid 同文不算（两版 uid 不同源）。
    if source_region == target_region && source_uid == target_uid {
        return None;
    }

    Some(run_copy_batch(
        source_region,
        target_region,
        &source_uid,
        &target_uid,
        session_ids,
        progress,
    ))
}

