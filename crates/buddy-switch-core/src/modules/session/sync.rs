//! A4-07 从 session.rs 纯搬移的子模块（sync 域）。
//! 父模块 session/mod.rs 通过 pub use sync::* 重导出，crate::modules::session::Foo 路径不变。
use super::*;

/// P8 安全同步（增量追加）的执行报告。
///
/// `appendedLines = 0` 表示「本来就一致」，**不是失败** —— 调用方据此区分
/// 「无事可做」与「出错」（后者是 `Err`）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppendDeltaReport {
    /// 实际追加的行数（0 = 已一致，未写入任何字节）。
    pub appended_lines: usize,
    /// 追加前目标的完整行数（= 共同旧版条数）。
    pub base_lines: usize,
    /// 追加后目标应有的完整行数（= 源的行数）。
    pub total_lines: usize,
}

/// ★ P8「安全同步」：把 `src` 里**目标还没有的尾部行**追加到 `dst`。
///
/// ## 语义（`PLAN.md` §3.15.4）
///
/// - **同步是加法**：只 `append`，**绝不删除 / 改写目标已有内容**。这是用户对
///   「同步」最大的恐惧（被覆盖）⇒ 它是**硬约束**，不是实现细节。
/// - **只处理「落后」**：目标的每一行必须与源**逐字相同**（即目标是源的**严格前缀**）。
/// - **分歧 fail-closed**：公共前缀 < 目标行数 ⇒ 双方在共同旧版之后**各自改过**
///   ⇒ **返回 `Err`，且一个字节都不写**。绝不「猜一个合并策略」。
/// - **判据是内容，不是时间**：`P8-ARCH.md` §3.15.2「时间新 ≠ 内容新」——
///   本函数**不看** `updatedAt` / mtime，只看行内容。
///
/// ## id 重写
///
/// 会话 jsonl 里嵌着对自己 id 的引用，而副本是**另一个 cid** ⇒ 追加的行必须把
/// `src_cid` 换成 `dst_cid`。规则与 [`copy_session_to_user_cross`] 的整份复制**同源**
/// （那边是 `text.replace(cid, &new_cid)`）—— 两处必须一致，否则「复制出的副本」
/// 与「同步过去的增量」会写出两种 id 形态。
///
/// ## 为什么是「文件级」函数
///
/// 路径由调用方给出 ⇒ 单测只需两个临时文件，**不必**动 `BUDDY_SWITCH_HOME`。
/// （无参全局路径函数 + 并行单测 = 假失败，本仓踩过四次。）
pub fn append_delta_between_files(
    src: &Path,
    dst: &Path,
    src_cid: &str,
    dst_cid: &str,
) -> Result<AppendDeltaReport, String> {
    use std::io::Write;

    if src == dst {
        return Err("源与目标是同一个文件，拒绝同步".into());
    }
    let src_text = std::fs::read_to_string(src).map_err(|e| format!("读取源会话失败：{e}"))?;
    let dst_text = std::fs::read_to_string(dst).map_err(|e| format!("读取目标会话失败：{e}"))?;

    // ★ 比较前**必须**把源自己的 cid 换成目标的 cid（与 [`SESSION_ID_PLACEHOLDER`] 同源的
    //   那个坑）：副本的每一行都带**各自的** `sessionId`，不归一化就永远「分歧」。
    let src_normalized = if src_cid == dst_cid {
        src_text.clone()
    } else {
        src_text.replace(src_cid, dst_cid)
    };
    let src_lines = logical_lines(&src_normalized);
    let dst_lines = logical_lines(&dst_text);

    let common = src_lines
        .iter()
        .zip(dst_lines.iter())
        .take_while(|(a, b)| a == b)
        .count();

    // ★ 分歧判据：**公共前缀 < 较短的一方** ⇒ 双方在共同旧版之后各自改过。
    //   （注意不能写成 `< 目标行数`：目标比源长且源是其前缀时，那是「目标更新」，不是分歧。）
    let shorter = src_lines.len().min(dst_lines.len());
    if common < shorter {
        return Err(format!(
            "目标会话与源在共同旧版之后各自有改动（共同旧版 {common} 行，源 {} 行 / 目标 {} 行）⇒ 不做追加",
            src_lines.len(),
            dst_lines.len()
        ));
    }

    let base_lines = dst_lines.len();
    if base_lines >= src_lines.len() {
        // 目标不比源少 ⇒ 已一致（或目标更新）⇒ 无事可做，且**不写任何字节**。
        return Ok(AppendDeltaReport {
            appended_lines: 0,
            base_lines,
            total_lines: base_lines,
        });
    }

    // jsonl 是行式记录：追加块必须以 `\n` 收尾，否则下一次追加会与这一条粘成一行。
    let mut delta = src_lines[base_lines..].join("\n");
    delta.push('\n');

    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(dst)
        .map_err(|e| format!("打开目标会话失败：{e}"))?;
    // 目标末行若没有换行符，先补一个 —— 否则新记录会与旧记录粘成一行（JSON 解析即坏）。
    if !dst_text.is_empty() && !dst_text.ends_with('\n') {
        file.write_all(b"\n")
            .map_err(|e| format!("写入目标会话失败：{e}"))?;
    }
    file.write_all(delta.as_bytes())
        .map_err(|e| format!("写入目标会话失败：{e}"))?;

    Ok(AppendDeltaReport {
        appended_lines: src_lines.len() - base_lines,
        base_lines,
        total_lines: src_lines.len(),
    })
}

/// 逻辑行：按 `\n` 切分，并丢掉「文件以换行结尾」产生的那一个空尾元素。
///
/// ⚠️ 不能用 `split_inclusive('\n')` 直接比较：末行有没有 `\n` 会让**同一行**看起来不同
/// （`"a\n"` vs `"a"`）⇒ 会把「目标末行缺换行」误判成分歧。
pub(super) fn logical_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if matches!(lines.last(), Some(&"")) {
        lines.pop();
    }
    lines
}

/// 解析「源 / 目标会话正文」两个路径；任一侧缺失 ⇒ `Err`（**fail-closed**，宁可不做也不猜路径）。
pub(super) fn resolve_jsonl_pair(
    source_region: Region,
    source_cid: &str,
    target_region: Region,
    target_cid: &str,
) -> Result<(PathBuf, PathBuf), String> {
    let src = find_project_jsonl_for(source_region, source_cid)
        .ok_or_else(|| format!("找不到源会话正文（{source_cid}）"))?;
    let dst = find_project_jsonl_for(target_region, target_cid)
        .ok_or_else(|| format!("找不到目标会话正文（{target_cid}）"))?;
    Ok((src, dst))
}

/// 按 region / cid 解析真实路径后执行 [`append_delta_between_files`]。
///
/// 两侧任一会话正文找不到 ⇒ `Err`（**fail-closed**：宁可不做，也不猜路径）。
pub fn sync_session_replica_for(
    source_region: Region,
    source_cid: &str,
    target_region: Region,
    target_cid: &str,
) -> Result<AppendDeltaReport, String> {
    let (src, dst) = resolve_jsonl_pair(source_region, source_cid, target_region, target_cid)?;
    append_delta_between_files(&src, &dst, source_cid, target_cid)
}

/// ★ P14 S1：写入口复核令牌时需要的「组快照」。
///
/// 只有两样东西：**结构指纹**（组还是不是你看到的那个组）+ **成员 cid 集合**
/// （你提交的这条任务属不属于这个组）。
pub(super) struct GroupGuard {
    fingerprint: String,
    session_ids: BTreeSet<String>,
}

/// ★ P14 S1：账本 → `组键 → 组快照`。
///
/// **只在真需要时才构建**：调用方先扫一遍 items 看有没有令牌，没有就完全不读账本
/// ⇒ 老调用方零成本（与「令牌是可选参数」的回滚口径一致）。
///
/// ⚠️ 与 [`replica_groups_from_ledger`] 共用 [`replica_group_members_from_ledger`] ——
/// **不许各算一份**，否则前端拿到的令牌与这里算出来的指纹会永远对不上。
pub(super) fn group_guard_index(region: Region) -> BTreeMap<String, GroupGuard> {
    let ledger = load_copy_ledger_at(&copy_ledger_path_for(region));
    replica_group_members_from_ledger(&ledger)
        .into_iter()
        .map(|(key, members)| {
            let session_ids = members.iter().map(|(_, cid)| cid.clone()).collect();
            (
                key,
                GroupGuard {
                    fingerprint: group_fingerprint(&members),
                    session_ids,
                },
            )
        })
        .collect()
}

/// 该条任务携带的乐观令牌（`previewToken` 非空）。
pub(super) fn item_has_preview_token(item: &Value) -> bool {
    item.get("previewToken")
        .and_then(Value::as_str)
        .map(str::trim)
        .is_some_and(|token| !token.is_empty())
}

/// 该条任务携带的会话组键（空 / 缺失 ⇒ `None`）。
///
/// **回显给前端**：批量提交里一条失败之后，前端要能按**组**重算任务再重试
/// —— 见 `SessionsPage.retrySync`（直接复用旧 items 会把旧令牌再送一遍，必然再失败）。
pub(super) fn item_group_key(item: &Value) -> Option<String> {
    item.get("groupKey")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_string)
}

/// ★ P14 S1：**令牌复核**。`Err(原因)` ⇒ 该条**直接判失败、不进文件层**（同批其余照跑）。
///
/// ## 三种情形
///
/// - **未携带令牌** ⇒ `Ok(())`，**退化为今天的行为**。这是刻意的：令牌是**可选参数**
///   （见 `docs/specs/P14-TASKS.md` S1 的回滚口径），旧调用方不传也能跑。
///   ⚠️ **代价要如实记住**：不传 = 不做陈旧检测。**前端一律传**，所以线上等价于强制。
/// - **组键在账本里找不到** ⇒ `Err`（组已被删除，或账本被别的操作改过）；
/// - **指纹不符** ⇒ `Err`（组结构变了：多了 / 少了成员）。
///
/// ## 为什么还要校验「两个 cid 属于同一组」
///
/// 令牌只证明「**组**没变」，不证明「**你提交的这条任务**属于这个组」。两者都验才算把
/// 「前端算出来的任务清单」与「后端眼里的组」对齐 —— 而这层校验在今天**完全不存在**。
pub(super) fn verify_preview_token(
    item: &Value,
    source_cid: &str,
    target_cid: &str,
    index: Option<&BTreeMap<String, GroupGuard>>,
) -> Result<(), String> {
    if !item_has_preview_token(item) {
        return Ok(());
    }
    let group_key = item
        .get("groupKey")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if group_key.is_empty() {
        return Err("提交缺少会话组标识，请刷新后重试".to_string());
    }
    // 调用方保证：只要有任一条带了令牌，`index` 一定已构建。
    let Some(index) = index else {
        return Err("会话组索引不可用，请刷新后重试".to_string());
    };
    let Some(guard) = index.get(group_key) else {
        return Err("会话组已不存在（可能已被删除或被其他操作改写），请刷新后重试".to_string());
    };
    let token = item
        .get("previewToken")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if guard.fingerprint != token {
        return Err("会话组已被其他操作修改，请刷新后重试".to_string());
    }
    if !guard.session_ids.contains(source_cid) || !guard.session_ids.contains(target_cid) {
        return Err("提交的会话不属于该会话组，请刷新后重试".to_string());
    }
    Ok(())
}

/// P8 安全同步的**批量**入口（逐条执行 + **部分失败**）—— 两宿主共用。
///
/// `items` 形状：`[{ "sourceCid": "…", "targetCid": "…" }, …]`（camelCase，与前端一致）。
/// 返回 `{ results: [...], okCount, failCount }`，每条含 `ok` / `appendedLines` / `error`。
///
/// ## 为什么是批量 + 逐条返回
///
/// 一次同步多个落后副本是**批量写操作** ⇒ 必须能表达**部分失败**（`PLAN.md` §3.6）：
/// 调用方据此给「汇总条 + 只重试失败项」的出口 —— 一条分歧不该让其余全部白跑。
///
/// ## 为什么循环放在 core（而不是两个宿主各写一遍）
///
/// 与 [`list_replica_groups_for`] 同款：**判据属于 core**，宿主只做「取参数 / 鉴权 /
/// 丢到阻塞线程」。循环写两遍迟早漂移（一边漏了空 id 校验、一边漏了失败计数）。
pub fn sync_session_replicas_for(region: Region, items: &[Value]) -> Value {
    let mut results: Vec<Value> = Vec::with_capacity(items.len());
    let mut ok_count = 0usize;

    // ★ P14 S1：**只在真有令牌时**才读账本建索引（老调用方零成本）。
    let guard_index = items
        .iter()
        .any(item_has_preview_token)
        .then(|| group_guard_index(region));

    for item in items {
        let source_cid = item
            .get("sourceCid")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        let target_cid = item
            .get("targetCid")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();

        // 空 id 直接判失败，**不进**文件层（否则会拿空串去 replace，语义无意义）。
        if source_cid.is_empty() || target_cid.is_empty() {
            results.push(json!({
                "sourceCid": source_cid,
                "targetCid": target_cid,
                "groupKey": item_group_key(item),
                "ok": false,
                "error": "源 / 目标会话 id 不能为空",
            }));
            continue;
        }

        // ★ P14 S1：令牌复核 —— 不符即该条失败，**一个字节都不写**（同批其余照跑）。
        if let Err(error) =
            verify_preview_token(item, &source_cid, &target_cid, guard_index.as_ref())
        {
            results.push(json!({
                "sourceCid": source_cid,
                "targetCid": target_cid,
                "groupKey": item_group_key(item),
                "ok": false,
                "error": error,
            }));
            continue;
        }

        // ⚠️ 方向由调用方给（源应是行数更多的那份）。给反了**不会写坏数据** ——
        //    目标不落后 ⇒ 走「已一致」分支 ⇒ `ok: true, appendedLines: 0`。
        match sync_session_replica_for(region, &source_cid, region, &target_cid) {
            Ok(report) => {
                ok_count += 1;
                results.push(json!({
                    "sourceCid": source_cid,
                    "targetCid": target_cid,
                    "groupKey": item_group_key(item),
                    "ok": true,
                    "appendedLines": report.appended_lines,
                }));
            }
            Err(error) => results.push(json!({
                "sourceCid": source_cid,
                "targetCid": target_cid,
                "groupKey": item_group_key(item),
                "ok": false,
                "error": error,
            })),
        }
    }

    let fail_count = results.len() - ok_count;
    json!({
        "results": results,
        "okCount": ok_count,
        "failCount": fail_count,
    })
}

/// P8 分歧处理的执行报告。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifyReport {
    /// 是否真的覆盖了目标（`false` = 本来就与源一致 ⇒ **未写盘、也未备份**）。
    pub overwritten: bool,
    /// 目标原有的行数。
    pub previous_lines: usize,
    /// 覆盖后的行数（= 源的行数）。
    pub total_lines: usize,
    /// ★ 用户**会丢掉的**条数（目标相对共同旧版多出来的那部分）—— 供 UI **如实告知**。
    pub lost_lines: usize,
    /// 备份路径（`overwritten: false` 时为 `None`）。**没备份成功就不覆盖**。
    pub backup: Option<String>,
}

/// ★ P8 **分歧处理**：把**选定的那一份**统一到目标副本 —— 这是**覆盖**，不是加法。
///
/// ## 为什么必须是「覆盖」
///
/// 分歧的定义就是「双方在共同旧版之后**各自改过**」⇒ 加法**无法**让两边一致
/// （各自都有对方没有的内容）。`PLAN.md` §3.15.2 因此写死：
/// 「**有分叉时必须先选保留哪一份**才能统一（**不许静默覆盖**）」。
/// 用户显式选了「保留哪一份」，其余副本的分歧内容**会被丢弃** ⇒
/// UI 必须把 `lost_lines` **如实**告诉用户，并给二次确认（§3.5 不许假承诺）。
///
/// ## 三条安全约束
///
/// 1. **先备份再覆盖**：目标 jsonl 原样存到 `backup_root/<dst_cid>.jsonl`；
///    **备份写不成就不覆盖** —— 与 `backup_failure_is_reported_instead_of_faked` 同一纪律：
///    谎报「有回滚点」比不备份更坏；
/// 2. **一致就不动**：内容已与源一致 ⇒ `overwritten: false`，**不写盘也不备份**；
/// 3. **id 归一化**：写进去的内容要把 `src_cid` 换成 `dst_cid`（同 [`copy_session_to_user_cross`]）。
pub fn unify_replica_between_files(
    src: &Path,
    dst: &Path,
    src_cid: &str,
    dst_cid: &str,
    backup_root: &Path,
) -> Result<UnifyReport, String> {
    if src == dst {
        return Err("源与目标是同一个文件，拒绝统一".into());
    }
    let src_text = std::fs::read_to_string(src).map_err(|e| format!("读取源会话失败：{e}"))?;
    let dst_text = std::fs::read_to_string(dst).map_err(|e| format!("读取目标会话失败：{e}"))?;

    // 与「安全同步」同源的 id 归一化：副本每行都带**各自的** sessionId。
    let normalized = if src_cid == dst_cid {
        src_text.clone()
    } else {
        src_text.replace(src_cid, dst_cid)
    };
    let src_lines = logical_lines(&normalized);
    let dst_lines = logical_lines(&dst_text);

    let common = src_lines
        .iter()
        .zip(dst_lines.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let lost_lines = dst_lines.len().saturating_sub(common);

    // ① 逐行相同且行数相同 ⇒ 本来就一致，**不写盘**。
    if common == src_lines.len() && src_lines.len() == dst_lines.len() {
        return Ok(UnifyReport {
            overwritten: false,
            previous_lines: dst_lines.len(),
            total_lines: src_lines.len(),
            lost_lines: 0,
            backup: None,
        });
    }

    // ② 先备份；**备份不成功就绝不覆盖**。
    std::fs::create_dir_all(backup_root).map_err(|e| format!("创建备份目录失败：{e}"))?;
    let backup_path = backup_root.join(format!("{dst_cid}.jsonl"));
    std::fs::copy(dst, &backup_path)
        .map_err(|e| format!("备份目标会话失败（**未做任何覆盖**）：{e}"))?;
    // ★ 复核备份**真的落盘且字节数一致** —— 只信 `copy` 的返回值不够
    //   （本仓有过「吞掉错误、无条件返回备份路径」的事故）。
    let backed_up = std::fs::metadata(&backup_path)
        .map(|m| m.len())
        .unwrap_or(0);
    let original = std::fs::metadata(dst).map(|m| m.len()).unwrap_or(0);
    if backed_up != original {
        return Err(format!(
            "备份校验失败（备份 {backed_up} 字节 / 原文件 {original} 字节）⇒ **未做任何覆盖**"
        ));
    }

    // ③ 覆盖 —— 这一行是**破坏性**的：目标原有的分歧内容就此丢弃（已有备份兜底）。
    std::fs::write(dst, normalized.as_bytes()).map_err(|e| format!("写入目标会话失败：{e}"))?;

    Ok(UnifyReport {
        overwritten: true,
        previous_lines: dst_lines.len(),
        total_lines: src_lines.len(),
        lost_lines,
        backup: Some(backup_path.to_string_lossy().into_owned()),
    })
}

/// P8 分歧处理的**批量**入口（逐条执行 + **部分失败**）—— 两宿主共用。
///
/// `items` 形状：`[{ "sourceCid": "…", "targetCid": "…" }, …]`，其中 `sourceCid` 是
/// **用户选定要保留的那一份**，`targetCid` 是**被它覆盖**的其余副本。
///
/// 返回 `{ results: [...], okCount, failCount }`，每条含
/// `overwritten` / `lostLines` / `previousLines` / `totalLines` / `backup` / `error`。
///
/// ⚠️ 与 [`sync_session_replicas_for`] 的两点差别（**别混用**）：
/// - 这里**会删内容**（覆盖），同步只追加；UI 必须对这里做二次确认；
/// - 备份目录按**本次调用**共用（`sessions-unify/<utc>`），不是每条一个目录。
pub fn unify_session_replicas_for(region: Region, items: &[Value]) -> Value {
    let backup_root = backup_dir().join("sessions-unify").join(utc_iso());
    let mut results: Vec<Value> = Vec::with_capacity(items.len());
    let mut ok_count = 0usize;

    // ★ P14 S1：同 [`sync_session_replicas_for`] —— 只在真有令牌时才读账本建索引。
    let guard_index = items
        .iter()
        .any(item_has_preview_token)
        .then(|| group_guard_index(region));

    for item in items {
        let source_cid = item
            .get("sourceCid")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        let target_cid = item
            .get("targetCid")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();

        if source_cid.is_empty() || target_cid.is_empty() {
            results.push(json!({
                "sourceCid": source_cid,
                "targetCid": target_cid,
                "groupKey": item_group_key(item),
                "ok": false,
                "error": "源 / 目标会话 id 不能为空",
            }));
            continue;
        }

        // ★ P14 S1：令牌复核 —— 必须在**备份 / 覆盖之前**，否则「拒绝」也会留下副作用。
        if let Err(error) =
            verify_preview_token(item, &source_cid, &target_cid, guard_index.as_ref())
        {
            results.push(json!({
                "sourceCid": source_cid,
                "targetCid": target_cid,
                "groupKey": item_group_key(item),
                "ok": false,
                "error": error,
            }));
            continue;
        }

        let outcome =
            resolve_jsonl_pair(region, &source_cid, region, &target_cid).and_then(|(src, dst)| {
                let report = unify_replica_between_files(
                    &src,
                    &dst,
                    &source_cid,
                    &target_cid,
                    &backup_root,
                )?;
                // 把 `dst` 一起带出来 —— 记基线要读**覆盖后**的目标副本。
                Ok((report, dst))
            });

        match outcome {
            Ok((report, dst)) => {
                ok_count += 1;
                // ★ P14 S2：**真的覆盖了**才刷新一致点（「本来就一致」不是一次新的会合，
                //   见 `record_pair_baseline_for` 的说明）。
                if report.overwritten {
                    record_pair_baseline_for(region, &source_cid, &target_cid, &dst);
                }
                results.push(json!({
                    "sourceCid": source_cid,
                    "targetCid": target_cid,
                    "groupKey": item_group_key(item),
                    "ok": true,
                    "overwritten": report.overwritten,
                    "previousLines": report.previous_lines,
                    "totalLines": report.total_lines,
                    "lostLines": report.lost_lines,
                    "backup": report.backup,
                }));
            }
            Err(error) => results.push(json!({
                "sourceCid": source_cid,
                "targetCid": target_cid,
                "groupKey": item_group_key(item),
                "ok": false,
                "error": error,
            })),
        }
    }

    let fail_count = results.len() - ok_count;
    // 分歧处理同样会往 `backups/sessions-unify/<utc>` 拍备份 ⇒ 一并做自动保留
    // （与 `run_copy_batch` 同一条保留纪律，见 `cache::prune_session_backup_dirs`）。
    crate::modules::cache::prune_session_backup_dirs(crate::modules::cache::SESSION_BACKUP_KEEP);
    json!({
        "results": results,
        "okCount": ok_count,
        "failCount": fail_count,
    })
}

