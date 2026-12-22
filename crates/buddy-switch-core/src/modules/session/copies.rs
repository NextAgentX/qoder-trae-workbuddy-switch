//! A4-07 从 session.rs 纯搬移的子模块（copies 域）。
//! 父模块 session/mod.rs 通过 pub use copies::* 重导出，crate::modules::session::Foo 路径不变。
use super::*;

/// 把 source_uid 的一个会话复制为 target_uid 的新会话（路径 B：生成新 id）。
///
/// 全部按「新 id」复制一份给目标账号，源账号数据完全不动。
/// 新 id 必须用带连字符的 UUID 格式（`Uuid::new_v4().to_string()`），与官方一致；
/// 32 位无连字符形式会导致 WorkBuddy 无法识别新会话。
pub fn copy_session_to_user(
    cid: &str,
    source_uid: &str,
    target_uid: &str,
) -> Result<Value, String> {
    copy_session_to_user_for(Region::Cn, cid, source_uid, target_uid)
}

/// 按 region（同一版本内）把 source_uid 的一个会话复制为 target_uid 的新会话（路径 B）。
pub fn copy_session_to_user_for(
    region: Region,
    cid: &str,
    source_uid: &str,
    target_uid: &str,
) -> Result<Value, String> {
    copy_session_to_user_cross(region, region, cid, source_uid, target_uid)
}

/// 跨版本复制：正文与元数据**读自 `source_region`**，副本与云端映射**写入 `target_region`**。
///
/// **去重**：若该源会话此前已复制给同一目标账号且副本仍在，则不重复复制，
/// 直接返回既有副本（`deduplicated: true`）。语义与 [`copy_sessions_for_switch_cross`]
/// 报告里的 `skipped` 条目逐字一致（同一条管线的两个出口）。
///
/// **降级**：源 sessions 表不可读时，从 jsonl 第一行推断 cwd 做 Claw 检查；
/// 源行缺失（全新账号 / 仅 jsonl 存在）时**合成最小索引行**（issue #146）。
/// 目标 sessions 表不可写时，jsonl 仍能复制，但报告 `sessionRowWritten: false` +
/// `sessionRowError` + 批次 `failed: true` —— **不得**承诺「重启后客户端会重建索引」：
/// 客户端只认 `sessions` 表，不会从 jsonl 反推。
///
/// 单发入口：内部走与批量复制**同一条**三段管线（见模块文档），
/// 再把唯一一个会话的结局还原成旧签名的 `Result`（Claw 拒绝 → `Err`）。
pub fn copy_session_to_user_cross(
    source_region: Region,
    target_region: Region,
    cid: &str,
    source_uid: &str,
    target_uid: &str,
) -> Result<Value, String> {
    let ids = [cid.to_string()];
    let report = run_copy_batch(
        source_region,
        target_region,
        source_uid,
        target_uid,
        &ids,
        None,
    );
    // 批量报告里只有一个元素：把三种结局还原成旧签名的返回值。
    if let Some(errors) = report.get("errors").and_then(Value::as_array) {
        if let Some(first) = errors.first() {
            if first.get("id").and_then(Value::as_str) == Some(cid) {
                return Err(first
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("复制失败")
                    .to_string());
            }
        }
    }
    if let Some(skipped) = report.get("skipped").and_then(Value::as_array) {
        if let Some(first) = skipped.first() {
            return Ok(first.clone());
        }
    }
    report
        .get("copied")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .cloned()
        .ok_or_else(|| format!("会话未复制: {cid}"))
}

// ---------------------------------------------------------------------------
// 批量复制（切换流程专用）：三段管线
// ---------------------------------------------------------------------------

/// jsonl 正文复制的并行度上限。
///
/// 为什么是 4：正文复制是纯文件 I/O（读 → replace → 写），机械硬盘上加线程无用、
/// SSD 上 4 条队列基本能吃满；再加只会让 `projects/` 目录同时出现更多新文件，
/// 抢同一个目录 inode 锁的副作用大于收益。会话数更少时按需下调（见 phase A）。
pub(super) const MAX_JSONL_COPY_WORKERS: usize = 4;

/// 一次批量复制的**共享上下文**：三段管线全程复用同一批资源。
///
/// 旧实现是「一个会话一路做到底」，每个会话都要：开源库读 cwd、再开源库读整行、
/// **整库备份一次**、开目标库插行、开边车库注册、读写一遍账本、全目录扫一遍
/// projects —— 这些**与会话数成正比**的常数开销叠起来，就是「复制会话让切换等
/// 很久」的大头之一。本结构把它们全部收敛为「整批一次」。
pub(super) struct CopyBatch {
    source_region: Region,
    target_region: Region,
    source_uid: String,
    target_uid: String,
    /// 源 workbuddy.db（只读，懒开）—— phase 0 读源行共用。
    src_conn: Option<Connection>,
    /// 目标 workbuddy.db（读写，懒开）—— 去重存活判定与插索引行共用。
    dst_conn: Option<Connection>,
    /// 目标边车映射库（读写，懒开）—— 注册云端映射共用。
    edge_conn: Option<Connection>,
    /// 目标 sessions 表的列名清单（懒取一次；目标库不可用时为空表）。
    dst_columns: Option<Vec<String>>,
    /// projects 目录的 cid → 正文路径索引（懒建一次）。
    projects_index: Option<HashMap<String, PathBuf>>,
    /// 复制账本（整批一次读入内存；`dirty` 控制末尾落盘）。
    ledger: serde_json::Map<String, Value>,
    /// 副本 id → 血缘 `(origin_uid, origin_cid)`（issue #147；加载时构建、登记时增量更新）。
    copy_origins: HashMap<String, (String, String)>,
    /// `(origin_cid, target_uid)`：该原始会话是否已复制给目标账号（跨代去重）。
    origin_copied: HashSet<(String, String)>,
    ledger_path: PathBuf,
    ledger_dirty: bool,
    /// **整批一次**的库备份（懒触发：第一个真正复制的会话之前）。
    backup_attempted: bool,
    backup: Option<PathBuf>,
    backup_error: Option<String>,
    /// ★ P14 S2：基线表（整批一次读入；`dirty` 控制末尾落盘）。
    baselines: serde_json::Map<String, Value>,
    baselines_path: PathBuf,
    baselines_dirty: bool,
}

/// 一个待复制会话的执行计划（phase 0 产出，phase A/B 消费）。
pub(super) struct CopyPlan {
    cid: String,
    /// 进度展示名（custom_title 优先，与侧栏同口径）。
    title: String,
    /// 新会话 id（带连字符 UUID；WorkBuddy 只认这种形式）。
    new_cid: String,
    /// phase 0 读出的源行（列名 + 值）；`None` = 源行缺失（降级：只复制正文）。
    row: Option<(Vec<String>, Vec<rusqlite::types::Value>)>,
    /// 源正文路径（`None` = 该会话没有正文文件）。
    jsonl_src: Option<PathBuf>,
    /// 副本正文落点（与 `jsonl_src` 同生同灭）。
    jsonl_dst: Option<PathBuf>,
}

impl CopyBatch {
    fn new(
        source_region: Region,
        target_region: Region,
        source_uid: &str,
        target_uid: &str,
    ) -> Self {
        // 账本整批一次读入（旧实现每个会话都读一遍、写完再读一遍）。
        let ledger_path = copy_ledger_path_for(target_region);
        let ledger = load_copy_ledger_at(&ledger_path);
        // ★ issue #147：血缘索引同一次加载时构建，复制前的「副本识别」靠它。
        let (copy_origins, origin_copied) = build_origin_indexes(&ledger);
        // 基线表同样整批一次读入（与账本**同 region 目录**，见 `session_baseline_path_for`）。
        let baselines_path = session_baseline_path_for(target_region);
        let baselines = load_session_baselines_at(&baselines_path);
        Self {
            source_region,
            target_region,
            source_uid: source_uid.to_string(),
            target_uid: target_uid.to_string(),
            src_conn: None,
            dst_conn: None,
            edge_conn: None,
            dst_columns: None,
            projects_index: None,
            ledger,
            copy_origins,
            origin_copied,
            ledger_path,
            ledger_dirty: false,
            backup_attempted: false,
            backup: None,
            backup_error: None,
            baselines,
            baselines_path,
            baselines_dirty: false,
        }
    }

    /// 源库只读连接（懒开；库不存在时为 None）。
    fn src_conn(&mut self) -> Option<&Connection> {
        if self.src_conn.is_none() {
            self.src_conn = open_db(&workbuddy_db_path_for(self.source_region), true);
        }
        self.src_conn.as_ref()
    }

    /// 目标库读写连接（懒开；**库文件不存在时绝不去建** —— 与旧实现的 `is_file` 闸对齐）。
    fn dst_conn(&mut self) -> Option<&Connection> {
        if self.dst_conn.is_none() {
            let path = workbuddy_db_path_for(self.target_region);
            if path.is_file() {
                self.dst_conn = open_db(&path, false);
            }
        }
        self.dst_conn.as_ref()
    }

    /// 目标 sessions 表列名（懒取；表 / 库不可用 → 空表）。
    fn dst_columns(&mut self) -> Vec<String> {
        if self.dst_columns.is_none() {
            let columns = match self.dst_conn() {
                Some(conn) if table_exists(conn, "sessions") => table_columns(conn, "sessions"),
                _ => Vec::new(),
            };
            self.dst_columns = Some(columns);
        }
        self.dst_columns.clone().unwrap_or_default()
    }

    /// 目标边车映射库连接（懒开；库不存在时为 None —— 不得新建空库，
    /// 见 [`edge_sync_db_path_for`] 的「写死档位号 = 静默失效」说明）。
    fn edge_conn(&mut self) -> Option<&Connection> {
        if self.edge_conn.is_none() {
            let path = edge_sync_db_path_for(self.target_region);
            if path.is_file() {
                self.edge_conn = open_db(&path, false);
            }
        }
        self.edge_conn.as_ref()
    }

    /// 读源会话行（列名 + 值）；源库 / 表 / 行缺失 → `Ok(None)`；Claw → `Err`。
    fn read_session_row(&mut self, cid: &str) -> Result<Option<SessionRow>, String> {
        let source_uid = self.source_uid.clone();
        let Some(conn) = self.src_conn() else {
            return Ok(None);
        };
        read_session_row(conn, cid, &source_uid)
    }

    /// 目标账号下该副本是否仍存活（去重判据的一半）。
    fn session_exists(&mut self, cid: &str, uid: &str) -> bool {
        let Some(conn) = self.dst_conn() else {
            return false;
        };
        session_exists_with(conn, cid, uid)
    }

    /// 账本命中**且副本仍存活** → 既有副本 id（语义与旧 `ledger_hit_for` 一致）。
    fn ledger_hit(&mut self, cid: &str) -> Option<String> {
        let key = copy_ledger_key_for(
            self.source_region,
            self.target_region,
            &self.source_uid,
            &self.target_uid,
            cid,
        );
        let new_cid = ledger_new_of(self.ledger.get(&key)?)?;
        let target_uid = self.target_uid.clone();
        self.session_exists(&new_cid, &target_uid)
            .then_some(new_cid)
    }

    /// 该 cid 本身是副本时返回它的血缘 `(origin_uid, origin_cid)`（issue #147）。
    fn copy_origin(&self, cid: &str) -> Option<(String, String)> {
        self.copy_origins.get(cid).cloned()
    }

    /// 该原始会话是否**已经复制给当前目标账号**（issue #147 的跨代去重判据）。
    fn origin_already_copied(&self, origin_cid: &str) -> bool {
        self.origin_copied
            .contains(&(origin_cid.to_string(), self.target_uid.clone()))
    }

    /// 登记一次复制（先进内存；落盘见 [`Self::flush_ledger`]）。
    ///
    /// ★ issue #147：值里带**血缘**。源会话本身是副本时沿用它的 origin，否则
    /// origin 就是「源账号 + 源 cid」。没有血缘时账本只能回答「谁复制过谁」，
    /// 无法回答「这个 cid 是不是副本」⇒ 副本会被当成源会话再复制一代（雪崩）。
    fn ledger_record(&mut self, source_cid: &str, new_cid: &str) {
        let key = copy_ledger_key_for(
            self.source_region,
            self.target_region,
            &self.source_uid,
            &self.target_uid,
            source_cid,
        );
        let origin = self
            .copy_origins
            .get(source_cid)
            .cloned()
            .unwrap_or_else(|| (self.source_uid.clone(), source_cid.to_string()));
        let value = json!({
            "new": new_cid,
            "originUid": origin.0,
            "originCid": origin.1,
        });
        self.ledger.insert(key, value);
        self.origin_copied
            .insert((origin.1.clone(), self.target_uid.clone()));
        self.copy_origins.insert(new_cid.to_string(), origin);
        self.ledger_dirty = true;
    }

    /// 账本整批一次落盘；无新登记时视为成功（不写文件）。
    fn flush_ledger(&mut self) -> bool {
        if !self.ledger_dirty {
            return true;
        }
        let ok = save_copy_ledger_at(&self.ledger_path, &self.ledger);
        if ok {
            self.ledger_dirty = false;
        }
        ok
    }

    /// ★ P14 S2：复制成功 ⇒ 把「此刻两份内容一致」记成一条基线。
    ///
    /// ## 为什么指纹从**刚落盘的目标副本**上读，而不是在 phase A 顺手算
    ///
    /// phase A 那边正文已经在内存里（零额外 I/O），但**不动它**更划算：
    /// 那一段有「并行复制一个都不落」的变异护栏，为省一次「刚写过、必然在页缓存里」
    /// 的读去改它，风险与收益不成比例。将来若真成瓶颈，再把指纹搬回 phase A
    /// （`fingerprint_of_text` 已经备好）。
    ///
    /// ## 失败即**不建**基线
    ///
    /// 读不到副本 / 正文为空 ⇒ **不写**这条基线。宁可「没有一致点」（界面不显示），
    /// 也不臆造一个 —— 基线的全部意义就是「这两个内容曾经逐行相同」。
    fn record_baseline(&mut self, source_cid: &str, new_cid: &str, dst: &Path) {
        let Some(fingerprint) = baseline_fingerprint_of(dst, new_cid) else {
            return;
        };
        self.baselines.insert(
            baseline_key(source_cid, new_cid),
            baseline_value(&fingerprint),
        );
        self.baselines_dirty = true;
    }

    /// 账本已命中时，只有能证明「源正文在共同基线之后变化、目标正文未变」才自动更新目标。
    ///
    /// 没有基线时两份当前指纹不同并不能证明谁更新，必须留给用户处理；旧基线超过
    /// 512 行时若前缀不足以证明两端状态，也同样保守跳过。
    fn sync_ledger_replica(&mut self, source_cid: &str, target_cid: &str) -> Value {
        let Some(source_path) = self.find_jsonl(source_cid) else {
            return json!({ "status": "unavailable", "message": "找不到来源会话正文，未同步已有副本" });
        };
        let target_path = target_jsonl_path_for(
            self.source_region,
            self.target_region,
            &source_path,
            target_cid,
        );
        if !target_path.is_file() {
            return json!({ "status": "unavailable", "message": "找不到目标副本正文，未同步" });
        }
        let (Some(source_fp), Some(target_fp)) = (
            fingerprint_of_file(&source_path, source_cid),
            fingerprint_of_file(&target_path, target_cid),
        ) else {
            return json!({ "status": "unavailable", "message": "无法稳定读取会话正文，未同步" });
        };
        if source_fp.line_count == target_fp.line_count
            && source_fp.prefix_hashes == target_fp.prefix_hashes
            && source_fp.full_hash == target_fp.full_hash
        {
            return json!({ "status": "unchanged", "message": "来源与目标副本内容一致" });
        }

        let baseline = self.baselines.get(&baseline_key(source_cid, target_cid));
        let Some(baseline) = baseline else {
            return json!({ "status": "needs_review", "message": "副本缺少共同基线，无法判断哪份更新；未覆盖" });
        };
        let (Some(source_unchanged), Some(target_unchanged)) = (
            fingerprint_matches_baseline(&source_fp, baseline),
            fingerprint_matches_baseline(&target_fp, baseline),
        ) else {
            return json!({ "status": "needs_review", "message": "共同基线不足以确认更新方向；未覆盖" });
        };
        if source_unchanged && target_unchanged {
            return json!({ "status": "needs_review", "message": "会话指纹不同但未能证明更新方向；未覆盖" });
        }
        if !source_unchanged && !target_unchanged {
            return json!({ "status": "diverged", "message": "来源与目标副本都在共同基线后发生变化；未覆盖" });
        }
        if source_unchanged {
            return json!({ "status": "target_ahead", "message": "目标副本在共同基线后发生变化；保留目标内容" });
        }

        let backup_root = backup_dir().join("sessions-sync").join(utc_iso());
        match unify_replica_between_files(
            &source_path,
            &target_path,
            source_cid,
            target_cid,
            &backup_root,
        ) {
            Ok(report) => {
                self.record_baseline(source_cid, target_cid, &target_path);
                json!({
                    "status": "updated",
                    "message": "来源会话有新内容，已安全同步到已有副本",
                    "backup": report.backup,
                    "lostLines": report.lost_lines,
                })
            }
            Err(error) => json!({ "status": "failed", "message": error }),
        }
    }

    /// 基线表整批一次落盘；无新基线时视为成功（不写文件）。
    fn flush_baselines(&mut self) -> bool {
        if !self.baselines_dirty {
            return true;
        }
        let ok = save_session_baselines_at(&self.baselines_path, &self.baselines);
        if ok {
            self.baselines_dirty = false;
        }
        ok
    }

    /// **整批一次**备份（懒触发；已触发过直接复用同一路径）。
    ///
    /// 旧实现对**每个会话**各拍一份 `workbuddy.db`（含 -wal/-shm）—— N 个会话就是
    /// N 次整库拷贝，而它们拍的都是同一时刻之前的状态，纯浪费。现在整批只拍一次，
    /// 且仍然只在「第一个真正复制的会话」之前拍（没有会话要写库时完全不拍）。
    fn ensure_backup(&mut self) -> Option<PathBuf> {
        if !self.backup_attempted {
            self.backup_attempted = true;
            let root = backup_dir().join("sessions").join(utc_iso());
            match backup_workbuddy_db(self.target_region, &root) {
                Ok(path) => self.backup = path,
                Err(error) => self.backup_error = Some(error),
            }
        }
        self.backup.clone()
    }

    /// 源会话正文路径（走整批索引；索引懒建一次）。
    fn find_jsonl(&mut self, cid: &str) -> Option<PathBuf> {
        if self.projects_index.is_none() {
            self.projects_index = Some(build_projects_index_for(self.source_region));
        }
        self.projects_index
            .as_ref()
            .and_then(|index| index.get(cid).cloned())
    }
}

/// 去重命中的报告条目（与旧实现的独占返回逐字一致：`deduplicated: true`）。
pub(super) fn dedup_report(cid: &str, existing: &str) -> Value {
    json!({
        "id": cid,
        "newId": existing,
        "jsonlCopied": false,
        "mappingWritten": false,
        "backup": Value::Null,
        "deduplicated": true,
    })
}

/// 从源行里取进度展示名（`custom_title` 优先，与 [`session_display_title`] 同优先级）。
pub(crate) fn row_title(cols: &[String], vals: &[rusqlite::types::Value]) -> String {
    let column = |name: &str| -> Option<String> {
        let index = cols.iter().position(|c| c == name)?;
        match vals.get(index)? {
            rusqlite::types::Value::Text(text) => Some(text.clone()),
            _ => None,
        }
    };
    session_display_title(column("title"), column("custom_title"))
}

/// phase A 的单条正文复制：`read → replace(cid → new_cid) → write`。
///
/// 线程安全：只碰本计划自己的两个文件，**无任何共享可变状态** —— 这是敢把
/// GB 级正文复制丢进线程池的前提。
pub(super) fn copy_jsonl_for_plan(plan: &CopyPlan) -> bool {
    let (Some(src), Some(dst)) = (&plan.jsonl_src, &plan.jsonl_dst) else {
        return false;
    };
    if let Some(parent) = dst.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let Ok(text) = std::fs::read_to_string(src) else {
        return false;
    };
    // 替换 sessionId 等旧 id 引用（与 id 归一化规则同源）。
    let text = text.replace(&plan.cid, &plan.new_cid);
    std::fs::write(dst, text).is_ok()
}

/// 批量复制主管线（三段）。`session_ids` 的顺序即报告顺序；`progress` 可空。
///
/// 三段的分界即安全边界：phase 0 / B 是顺序段（db 读写都在这里，客户端此刻已关闭），
/// phase A 是并行段但只复制**互不相干的新文件**。详见模块文档。
pub(super) fn run_copy_batch(
    source_region: Region,
    target_region: Region,
    source_uid: &str,
    target_uid: &str,
    session_ids: &[String],
    progress: Option<&(dyn Fn(&str) + Send + Sync)>,
) -> Value {
    let mut batch = CopyBatch::new(source_region, target_region, source_uid, target_uid);

    // ---- phase 0：顺序、只读（去重 / Claw / 读行 / 定路径）----
    let mut plans: Vec<CopyPlan> = Vec::new();
    // 批内已排上计划的源会话 → 新 id：同一 id 在一次批量里只排一次。
    // （旧实现靠「账本落盘后再读」撞对；批内记账更快，也不会因插行软失败而重复复制。）
    let mut planned: HashMap<&str, String> = HashMap::new();
    let mut skipped: Vec<Value> = Vec::new();
    let mut errors: Vec<Value> = Vec::new();
    for cid in session_ids {
        // ⓪ 副本识别（issue #147）：源会话本身是某次复制的产物 ⇒ 按血缘去重。
        //    没有这一步，B 的副本会在下一次切换时被当成「源会话」再复制一代，
        //    每切一次账号副本就翻一倍（现场实测 18 个真实会话堆成 300+ 个 jsonl）。
        if let Some((origin_uid, origin_cid)) = batch.copy_origin(cid) {
            let reason = if origin_uid == target_uid {
                Some("该会话是副本，原始会话属于目标账号")
            } else if batch.origin_already_copied(&origin_cid) {
                Some("该会话是副本，原始会话已复制到目标账号")
            } else {
                None
            };
            if let Some(reason) = reason {
                skipped.push(json!({
                    "id": cid,
                    "deduplicated": true,
                    "reason": reason,
                }));
                continue;
            }
        }
        // ① 账本去重（内存账本 + 副本存活判定）
        if let Some(existing) = batch.ledger_hit(cid) {
            let sync = batch.sync_ledger_replica(cid, &existing);
            let mut report = dedup_report(cid, &existing);
            if let Some(object) = report.as_object_mut() {
                object.insert("sync".into(), sync);
            }
            skipped.push(report);
            continue;
        }
        // ② 批内去重：同一 id 重复勾选 / 重复传入时，只复制第一个
        if let Some(existing) = planned.get(cid.as_str()) {
            skipped.push(dedup_report(cid, existing));
            continue;
        }
        // ③ 读源行（Claw 判定也在内）；源库不可用时降级从 jsonl 推断 cwd
        let row = match batch.read_session_row(cid) {
            Ok(row) => row,
            Err(reason) => {
                errors.push(json!({ "id": cid, "error": reason }));
                continue;
            }
        };
        if row.is_none() {
            let cwd = batch
                .find_jsonl(cid)
                .as_deref()
                .and_then(read_jsonl_meta)
                .map(|meta| meta.cwd)
                .unwrap_or_default();
            if !cwd.is_empty() && is_claw_workspace(&cwd) {
                errors.push(json!({
                    "id": cid,
                    "error": "Claw 工作区绑定当前账号渠道，不支持复制",
                }));
                continue;
            }
        }
        let new_cid = uuid::Uuid::new_v4().to_string();
        let title = row
            .as_ref()
            .map(|(cols, vals)| row_title(cols, vals))
            .unwrap_or_else(|| "(无标题)".to_string());
        let jsonl_src = batch.find_jsonl(cid);
        let jsonl_dst = jsonl_src
            .as_ref()
            .map(|src| target_jsonl_path_for(source_region, target_region, src, &new_cid));
        planned.insert(cid.as_str(), new_cid.clone());
        plans.push(CopyPlan {
            cid: cid.clone(),
            title,
            new_cid,
            row,
            jsonl_src,
            jsonl_dst,
        });
    }

    // ---- phase A：并行复制正文（纯文件；线程间零共享可变状态）----
    let total = plans.len();
    let mut jsonl_copied = vec![false; total];
    if total > 0 {
        if let Some(p) = progress {
            p(&format!("正在复制 {total} 个会话的聊天记录到目标账号…"));
        }
        let next = AtomicUsize::new(0);
        let done = AtomicUsize::new(0);
        let flags: Vec<AtomicBool> = (0..total).map(|_| AtomicBool::new(false)).collect();
        let plan_refs: Vec<&CopyPlan> = plans.iter().collect();
        let workers = total.min(MAX_JSONL_COPY_WORKERS);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                let next = &next;
                let done = &done;
                let flags = &flags;
                let plan_refs = &plan_refs;
                scope.spawn(move || loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= total {
                        break;
                    }
                    flags[index].store(copy_jsonl_for_plan(plan_refs[index]), Ordering::Relaxed);
                    let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if let Some(p) = progress {
                        p(&format!(
                            "正在复制会话（{finished}/{total}）：{}",
                            plan_refs[index].title
                        ));
                    }
                });
            }
        });
        for (index, flag) in flags.iter().enumerate() {
            jsonl_copied[index] = flag.load(Ordering::Relaxed);
        }
    }

    // ---- phase B：顺序写库（整批一次备份；共享连接逐会话插行）----
    let target_uid = batch.target_uid.clone();
    let mut copied: Vec<Value> = Vec::with_capacity(total);
    for (index, plan) in plans.iter().enumerate() {
        // 备份整批只做一次：在**第一个**真正复制的会话之前拍快照。
        let backup = batch.ensure_backup();
        let columns = batch.dst_columns();
        // ★ issue #146：源行缺失（全新账号 / 仅 jsonl 存在）时**合成**最小索引行。
        //   跳过写库 = 目标账号在客户端里永远「暂无任务」，且下次切换会把刚复制出的
        //   副本当成源会话再复制一遍（雪崩，见 #147）。
        let session_row = match (plan.row.as_ref(), batch.dst_conn()) {
            (Some((cols, vals)), Some(dst)) => {
                insert_session_row(dst, &columns, cols, vals, &plan.new_cid, &target_uid)
            }
            (None, Some(dst)) => {
                let (cols, vals) = synthesize_session_row(&columns, plan);
                insert_session_row(dst, &columns, &cols, &vals, &plan.new_cid, &target_uid)
            }
            (_, None) => Err("目标库不可用（workbuddy.db 不存在）".to_string()),
        };
        let session_row_written = session_row.is_ok();
        let mapping_written = match batch.edge_conn() {
            Some(edge) => insert_edge_sync_mapping_conn(edge, &plan.new_cid, &target_uid),
            None => false,
        };
        batch.ledger_record(&plan.cid, &plan.new_cid);

        // 降级警告优先级不变：备份失败最优先（关系还有没有回滚点），
        // 其次才是索引行 / 云端映射。
        let jsonl_ok = jsonl_copied[index];
        // ★ P14 S2：正文**真的**复制成功 ⇒ 记一条「上次一致点」。
        //   ⚠️ 只在 `jsonl_ok` 时记 —— 没复制出正文就没有「一致」可言（**不臆造**）。
        if jsonl_ok {
            if let Some(dst) = &plan.jsonl_dst {
                batch.record_baseline(&plan.cid, &plan.new_cid, dst);
            }
        }
        let warning = match &batch.backup_error {
            Some(error) => Some(format!(
                "复制前备份失败（{error}）；本次复制没有可回滚的备份点，请手动备份后重试"
            )),
            None if jsonl_ok && !session_row_written => Some(format!(
                "会话索引未写入（{}）；目标账号在客户端里看不到该会话",
                session_row
                    .as_ref()
                    .err()
                    .map(String::as_str)
                    .unwrap_or("原因未知")
            )),
            None if jsonl_ok && !mapping_written => {
                Some("云端映射注册失败；新会话暂时无法在 WorkBuddy 中显示云端历史".to_string())
            }
            None => None,
        };
        let mut report = json!({
            "id": plan.cid,
            "newId": plan.new_cid,
            "jsonlCopied": jsonl_ok,
            "sessionRowWritten": session_row_written,
            "mappingWritten": mapping_written,
            "backup": backup.map(|path| path.to_string_lossy().to_string()),
            "deduplicated": false,
            "ledgerWritten": false,
        });
        if let Some(warning) = warning {
            report["warning"] = json!(warning);
        }
        // ★ issue #146：失败原因必须可诊断，不能只留一句泛化的 warning。
        if let Err(error) = &session_row {
            report["sessionRowError"] = json!(error);
            report["failed"] = json!(true);
        }
        copied.push(report);
    }

    // 账本整批一次落盘（失败不致命：下次会重新复制）。
    if batch.flush_ledger() {
        for item in copied.iter_mut() {
            item["ledgerWritten"] = json!(true);
        }
    }
    // ★ P14 S2：基线表同样整批一次落盘（失败不致命：下次复制会重建）。
    batch.flush_baselines();

    // 会话复制备份的自动保留：本批（可能）刚拍了一份 `backups/sessions/<utc>`，
    // 超出 `SESSION_BACKUP_KEEP` 的旧份在这里清掉 —— 否则每批复制留一份、无界增长
    // （现场曾累积 3042 份 / 18GB）。显式清理入口见 `cache::clear`。
    crate::modules::cache::prune_session_backup_dirs(crate::modules::cache::SESSION_BACKUP_KEEP);

    let mut report = json!({
        "sourceUid": batch.source_uid,
        "targetUid": batch.target_uid,
        "sourceRegion": source_region.as_str(),
        "targetRegion": target_region.as_str(),
        "copied": copied,
    });
    if !skipped.is_empty() {
        report["skipped"] = json!(skipped);
    }
    if !errors.is_empty() {
        report["errors"] = json!(errors);
    }
    // ★ issue #146：索引行写失败时整批标记 failed —— 「报告成功但目标账号看不到」
    //   是本次事故最坏的一面，不能再让调用方从 `copied` 计数里猜。
    if copied
        .iter()
        .any(|item| item.get("sessionRowError").is_some())
    {
        report["failed"] = json!(true);
    }
    report
}

/// 会话正文副本的落点：保持「相对 projects 目录的子路径」不变，换到目标版本目录下。
///
/// 同版本时结果与原实现完全一致（同一 workspace 目录、只换文件名）；
/// 跨版本时把正文搬到 `target_region` 的 projects，否则副本写进源版本目录、
/// 目标版本的 WorkBuddy 根本看不到它。
pub(super) fn target_jsonl_path_for(
    source_region: Region,
    target_region: Region,
    src_jsonl: &Path,
    new_cid: &str,
) -> PathBuf {
    let source_projects = session_data_dir(source_region).join("projects");
    let target_projects = session_data_dir(target_region).join("projects");
    let in_target = match src_jsonl.strip_prefix(&source_projects) {
        Ok(rel) => target_projects.join(rel),
        Err(_) => target_projects,
    };
    in_target.with_file_name(format!("{new_cid}.jsonl"))
}

/// 表的列名清单（按 PRAGMA 顺序）；表不存在时为空。
pub(crate) fn table_columns(conn: &Connection, table: &str) -> Vec<String> {
    let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info({table})")) else {
        return Vec::new();
    };
    let Ok(iter) = stmt.query_map([], |row| row.get::<_, String>(1)) else {
        return Vec::new();
    };
    iter.flatten().collect()
}

/// 读出源会话行的列名与值；顺带做 Claw 判定。
///
/// 源库不存在 / 无 sessions 表 / 无此行 → `Ok(None)`（对照 Python 版静默跳过）。
///
/// 入参是**连接**而不是路径：批量管线的 phase 0 对每个会话都要读行，
/// 连接由调用方（[`CopyBatch`]）整批复用 —— 旧实现每个会话各开一次库。
pub(crate) fn read_session_row(
    conn: &Connection,
    cid: &str,
    source_uid: &str,
) -> Result<Option<SessionRow>, String> {
    if !table_exists(conn, "sessions") {
        return Ok(None);
    }
    let mut stmt = conn
        .prepare("SELECT * FROM sessions WHERE id = ?1 AND user_id = ?2")
        .map_err(|e| e.to_string())?;
    let cols: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows = stmt
        .query(rusqlite::params![cid, source_uid])
        .map_err(|e| e.to_string())?;
    let Some(row) = rows.next().map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let mut vals: Vec<rusqlite::types::Value> = Vec::with_capacity(cols.len());
    for (i, col) in cols.iter().enumerate() {
        let v = row
            .get::<_, rusqlite::types::Value>(i)
            .unwrap_or(rusqlite::types::Value::Null);
        if col == "cwd" {
            if let rusqlite::types::Value::Text(ref path) = v {
                if is_claw_workspace(path) {
                    return Err("Claw 工作区绑定当前账号渠道，不支持复制".into());
                }
            }
        }
        vals.push(v);
    }
    Ok(Some((cols, vals)))
}

/// 源会话行缺失时合成的最小索引行（issue #146）。
///
/// ## 为什么不能「跳过写库」
///
/// 全新账号在 `sessions` 表里 0 行 ⇒ 会话列表退回 jsonl 反扫（`degraded: true`），
/// 这些 cid 在库里**属于别的账号或根本不存在** ⇒ [`read_session_row`] 必然返回 `None`。
/// 旧实现在这里直接不写索引行，只留一条「请重启 WorkBuddy 让其重建索引」的 warning ——
/// 而客户端**不会**从 jsonl 重建索引，于是目标账号永远显示「暂无任务」，
/// 且下次切换会把刚复制出的副本当成源会话再复制一遍（雪崩，见 #147）。
///
/// 合成行只填客户端要求的非空列（`id` / `user_id` / `cwd` / `status` / `transport` /
/// 两个时间戳）；`id` 与 `user_id` 由 [`insert_session_row`] 统一覆盖，这里给占位值。
/// 目标库缺的列直接不出现，其余列交给库默认值 —— 真失败由写后回读报错，不再静默。
pub(super) fn synthesize_session_row(dst_cols: &[String], plan: &CopyPlan) -> SessionRow {
    let meta = plan.jsonl_src.as_deref().and_then(read_jsonl_meta);
    let cwd = meta
        .as_ref()
        .map(|meta| meta.cwd.clone())
        .unwrap_or_default();
    // 标题与侧栏同口径：jsonl 里的（customTitle > aiTitle）优先，退回 phase 0 算出的展示名。
    let title = meta
        .as_ref()
        .map(|meta| meta.title.clone())
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| plan.title.clone());
    let now = now_ms();
    let candidates: Vec<(&str, rusqlite::types::Value)> = vec![
        ("id", rusqlite::types::Value::Text(String::new())),
        ("user_id", rusqlite::types::Value::Text(String::new())),
        ("cwd", rusqlite::types::Value::Text(cwd)),
        ("title", rusqlite::types::Value::Text(title)),
        (
            "status",
            rusqlite::types::Value::Text("completed".to_string()),
        ),
        (
            "transport",
            rusqlite::types::Value::Text("local".to_string()),
        ),
        ("created_at", rusqlite::types::Value::Integer(now)),
        ("updated_at", rusqlite::types::Value::Integer(now)),
    ];
    let mut cols = Vec::with_capacity(candidates.len());
    let mut vals = Vec::with_capacity(candidates.len());
    for (col, value) in candidates {
        if !dst_cols.iter().any(|existing| existing == col) {
            continue;
        }
        cols.push(col.to_string());
        vals.push(value);
    }
    (cols, vals)
}

/// 把**已读出的源行**写入目标库（动态列，覆盖 id/user_id/时间戳）。
///
/// 源与目标可以是两个版本的 db。目标库缺某一列时**丢弃该列**而不是整条失败 ——
/// 两版 schema 高度同源但允许有差异，丢弃比让整次复制失败更接近用户预期。
///
/// ## 返回值语义（issue #146）
///
/// `Ok(())` = 目标库**回读确认**该行存在且 `user_id` 就是目标账号；
/// `Err(原因)` = 没写成 / 写歪了。旧实现返回 `bool` 并把 `rusqlite::Error` 整个丢掉，
/// 调用方无法区分「表不存在」「NOT NULL 违约」「归属被改」—— 于是只能笼统地报
/// 「索引不可写，请重启客户端」，把可诊断的失败变成了玄学。
///
/// ★ 必须回读：`execute` 成功只代表语句没报错，触发器 / 约束 / 主键冲突都可能让行
/// 落到别处或根本不存在，而「报告成功但目标账号看不到」正是本次事故的根因。
/// Claw 拒绝发生在**读行**阶段（[`read_session_row`]），与本函数无关。
pub(crate) fn insert_session_row(
    dst: &Connection,
    dst_cols: &[String],
    cols: &[String],
    vals: &[rusqlite::types::Value],
    new_cid: &str,
    target_uid: &str,
) -> Result<(), String> {
    if !table_exists(dst, "sessions") {
        return Err("目标库没有 sessions 表".to_string());
    }
    let mut insert_cols: Vec<&str> = Vec::with_capacity(cols.len());
    let mut insert_vals: Vec<rusqlite::types::Value> = Vec::with_capacity(vals.len());
    for (col, v) in cols.iter().zip(vals) {
        if !dst_cols.iter().any(|c| c == col) {
            continue;
        }
        let v = match col.as_str() {
            "id" => rusqlite::types::Value::Text(new_cid.to_string()),
            "user_id" => rusqlite::types::Value::Text(target_uid.to_string()),
            "created_at" | "updated_at" => rusqlite::types::Value::Integer(now_ms()),
            "deleted_at" => rusqlite::types::Value::Null,
            _ => v.clone(),
        };
        insert_cols.push(col.as_str());
        insert_vals.push(v);
    }
    if insert_cols.is_empty() {
        return Err("目标库 sessions 表没有可写列".to_string());
    }

    let placeholders = insert_cols
        .iter()
        .map(|_| "?")
        .collect::<Vec<_>>()
        .join(", ");
    let colnames = insert_cols.join(", ");
    let sql = format!("INSERT OR REPLACE INTO sessions ({colnames}) VALUES ({placeholders})");
    let params: Vec<&rusqlite::types::Value> = insert_vals.iter().collect();
    dst.execute(&sql, rusqlite::params_from_iter(params))
        .map_err(|e| format!("写入会话索引失败：{e}"))?;

    // ★ 写后回读：确认这一行真的属于目标账号（issue #146 的验收口径）。
    let owner = dst
        .query_row(
            "SELECT user_id FROM sessions WHERE id = ?1",
            rusqlite::params![new_cid],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(|e| format!("回读会话索引失败：{e}"))?;
    match owner.flatten() {
        Some(uid) if uid == target_uid => Ok(()),
        Some(uid) => Err(format!("会话索引归属不是目标账号（{uid}）")),
        None => Err("会话索引写入后回读不到该行".to_string()),
    }
}

/// 按**路径**的插入入口（`#[cfg(test)]`：只服务单测）。
///
/// 生产路径一律走 [`run_copy_batch`] 的三段管线（连接整批复用），这里留一份
/// 「开库 → 读行 → 插行」的薄包装，让行变换逻辑可以被**不经整条管线**地直接断言
/// （动态列丢弃 / id 覆盖 / deleted_at 置空 / 跨库不写脏源库）。
#[cfg(test)]
pub(super) fn insert_session_copy(
    src_db_path: &Path,
    dst_db_path: &Path,
    new_cid: &str,
    cid: &str,
    source_uid: &str,
    target_uid: &str,
) -> Result<bool, String> {
    if !src_db_path.is_file() {
        return Ok(false);
    }
    let Some(src) = open_db(src_db_path, true) else {
        return Ok(false);
    };
    let Some((cols, vals)) = read_session_row(&src, cid, source_uid)? else {
        return Ok(false);
    };
    if !dst_db_path.is_file() {
        return Ok(false);
    }
    let Some(dst) = open_db(dst_db_path, false) else {
        return Ok(false);
    };
    let dst_cols = table_columns(&dst, "sessions");
    insert_session_row(&dst, &dst_cols, &cols, &vals, new_cid, target_uid).map(|()| true)
}

/// 把新会话注册进 edge_sync_mapping（云端归属关键）。失败不致命，返回 False。
///
/// 连接版：批量管线整批只开一次边车库（见 [`CopyBatch::edge_conn`]）；
/// 路径版留给单测与按路径调用方。**表不存在 → false，绝不新建空库**。
pub(super) fn insert_edge_sync_mapping_conn(conn: &Connection, new_cid: &str, target_uid: &str) -> bool {
    if !table_exists(conn, "edge_sync_mapping") {
        return false;
    }
    let created_at = now_secs();
    conn.execute(
        "INSERT OR REPLACE INTO edge_sync_mapping \
         (session_id, conversation_id, msg_channel, created_at) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![
            new_cid,
            new_cid,
            format!("convmsg:{target_uid}"),
            created_at
        ],
    )
    .is_ok()
}

/// 把新会话注册进 edge_sync_mapping 的**路径版**（`#[cfg(test)]`：只服务单测）。
///
/// 生产路径走 [`CopyBatch::edge_conn`] + [`insert_edge_sync_mapping_conn`]（整批一次连接）。
#[cfg(test)]
pub(super) fn insert_edge_sync_mapping(db_path: &Path, new_cid: &str, target_uid: &str) -> bool {
    if !db_path.is_file() {
        return false;
    }
    let Some(conn) = open_db(db_path, false) else {
        return false;
    };
    insert_edge_sync_mapping_conn(&conn, new_cid, target_uid)
}

// ---------------------------------------------------------------------------
// 复制去重账本（同一源会话 → 同一目标账号只复制一次）
// ---------------------------------------------------------------------------

