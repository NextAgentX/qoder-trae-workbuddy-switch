//! A4-07 从 session.rs 纯搬移的子模块（fingerprint 域）。
//! 父模块 session/mod.rs 通过 pub use fingerprint::* 重导出，crate::modules::session::Foo 路径不变。
use super::*;

/// 逐行 hash 的**上限** —— 公共前缀不可能超过较短的那个，且分歧多数发生在近期。
/// 只存前 N 行 hash ⇒ 批量调用时**响应体可控**（不随会话长度线性膨胀）。
pub const PREFIX_HASH_LIMIT: usize = 512;

/// 一个会话 jsonl 的**内容指纹**（P8「组状态派生」的数据源）。
///
/// ## 为什么是「指纹」而不是「消息数」
///
/// 原型要的「落后 N 条 / 有分歧」需要**内容级**判据 —— `updatedAt` **不能**表达
/// 「谁落后」（`P8-ARCH.md` §1.2：「**时间新 ≠ 内容新**」；用时间冒充内容是**撒谎**）。
/// 本函数从 jsonl 取两样东西：
///
/// - `lineCount`：**完整**行数（实测每行一条 `type:"message"` ⇒ ≈ 消息数）；
/// - `prefixHashes`：**前 [`PREFIX_HASH_LIMIT`] 行**的逐行 hash（**只存 hash，不落盘正文**）。
///
/// ⇒ 两副本的**公共前缀长度** = 两个 `prefixHashes` 的最长公共前缀 ⇒ 那才是「共同旧版」；
/// 各自的 `lineCount - 公共前缀` = 各自新增的条数（**内容级 delta**）。
///
/// ⚠️ **只读**：不改写任何会话文件。
/// ⚠️ **本函数每次都会真读文件**；要复用请走 [`FingerprintStore`]（按 `size + mtime` 失效）。
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFingerprint {
    pub line_count: usize,
    pub prefix_hashes: Vec<u64>,
    /// **整份正文**的累计摘要（逐行 FNV，行间续入 `\n`；与 `prefix_hashes` 同一套归一化）。
    ///
    /// ## 为什么必须有它（issue #141）
    ///
    /// `prefix_hashes` 只覆盖**前 [`PREFIX_HASH_LIMIT`] 行**，而判据曾经写成
    /// 「公共前缀 < 最短副本行数 ⇒ `diverge`」⇒ 任何 **> 512 行**的组，公共前缀的
    /// **上限**就是 512，`common < min_lines` **恒为真** ⇒ 逐字节相同的长会话也被报成
    /// 「有分歧」（且 `behind` 对长会话永不可达，「处理分歧」走全量比对又认为本来就一致
    /// ⇒ 点完什么都不发生，用户看到的是死循环）。
    ///
    /// 整份摘要给出一个**窗口之外**的判据：行数相同 + 摘要相同 ⇒ 内容相同（`latest`），
    /// 不必把窗口放大到全文（那会让响应体与落盘缓存随会话长度线性膨胀）。
    /// 行数不同时仍需验证「短的是不是长的前缀」，见 [`prefix_digest_of_file`]。
    ///
    /// ⚠️ **代价**：算它要把**每一行**都过一遍 FNV（原先只 hash 前 512 行）。冷缓存那一次
    /// 会多出约 66 GB 的纯 CPU 哈希（真机账本口径），相对 7 分钟的 IO 约一成；而结果随
    /// `(size, mtime)` 落盘复用 ⇒ 同一份文件只付一次。**不要**为了省这点 CPU 把它改成
    /// 「只对长会话算」：那会让 `full_hash` 的含义随文件长度变化，判据更难推理。
    #[serde(skip)]
    pub full_hash: u64,
}

/// 读一个会话的**内容指纹**；jsonl 不存在 / 不可读时返回 `None`（**fail-closed**）。
/// 指纹里用来**替换「本会话自己的 id」**的固定占位符。
///
/// ## 为什么必须归一化（**实测发现的假分歧**）
///
/// WorkBuddy 的会话 jsonl **几乎每一行都嵌着 `"sessionId":"<cid>"`** ——
/// 实测一份 15 行的真实会话里 **14 行**含该 cid（唯一不含的是 `file-history-snapshot`）。
/// 而副本是**另一个 cid**（复制时整份 `text.replace(cid, new_cid)`）。
///
/// ⇒ 若直接对**原始行**做 hash，两个副本**永远没有公共前缀** ⇒
/// `derive_content_status` 会把**每一个组都判成 `diverge`**（**假分歧**）——
/// 明明内容一致，却告诉用户「有分歧」，比不显示更坏（§3.10 第 1 条「图不能撒谎」）。
///
/// ⇒ hash 前把本会话的 cid 换成这个占位符，使指纹表达的是**内容**，而不是「谁的副本」。
/// 占位符选得足够独特，避免与真实正文撞车。
pub const SESSION_ID_PLACEHOLDER: &str = "\u{1f}buddy-switch-session-id\u{1f}";

/// 文件级指纹（路径由调用方给出 ⇒ 单测只需临时文件，**不碰真实 home**）。
pub fn fingerprint_of_file(path: &Path, cid: &str) -> Option<SessionFingerprint> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(fingerprint_of_text(&text, cid))
}

// ---------------------------------------------------------------------------
// ★ 会话页性能地基：指纹复用（size + mtime）与有界并行读取
// ---------------------------------------------------------------------------

/// 读指纹时的并行度上限。
///
/// 正文在**磁盘**上（真机 Global 分区 66 GB）⇒ 再多线程也只是互相抢磁道。
/// 4 是「能把 NVMe 队列喂饱、又不至于让机械盘彻底抖动」的稳妥值。
pub(super) const FINGERPRINT_READ_THREADS: usize = 4;

/// 缓存条目的本体：指纹 + **失效判据**（大小 / mtime）+ 一个**前缀探针**。
#[derive(Clone)]
pub(super) struct CachedFingerprint {
    // `pub(super)`：父模块 session/mod.rs 单测需断言缓存条目字段。
    pub(super) size: u64,
    pub(super) mtime_ms: i64,
    pub(super) fingerprint: SessionFingerprint,
    /// 探针：`(前 N 行的累计摘要)`，N 由**搭档副本的行数**决定。
    ///
    /// 只留**一个**槽位而不是一张表：同一份文件在一组里通常只被同一个搭档追问，
    /// 而每多留一个槽位就要为 25k 个条目各付 16 字节。换搭档 ⇒ 覆盖重算（读一次）。
    probe: Option<(usize, u64)>,
}

/// ★ 指纹缓存（键 = `region ␟ cid`）—— **进程内 + 落盘**两级。
///
/// ## 为什么必须有它
///
/// 会话页要给账本里**每个副本**算内容状态。真机实测（2026-10-14，Global 分区）：
/// 账本 25,078 条边 → 409 组 / 25,487 个副本 → **66 GB** 正文；原始读吞吐 150 MB/s
/// ⇒ 全量读一遍 7 分钟以上（Python 参照实现带解析只有 92 MB/s）。「每次开页都重算」
/// 因此完全不可接受。
///
/// 指纹只由 **(路径, 大小, mtime)** 决定 ⇒ 三者未变即可复用，**命中时零 IO**。
/// 客户端在会话里继续打字只会让文件变长 ⇒ 只有**活跃的那几份**会被重读。
///
/// ## 落盘（本步新增）
///
/// 进程内缓存只解决「同一个应用会话里重复开页」；**重启后第一次**开页仍要读 66 GB。
/// ⇒ 把条目落到 `store_dir()/session-fingerprints.bin`（**应用自有目录**，不写进
/// 客户端数据目录），下次启动直接复用。
///
/// 格式是**定长二进制**（`magic + 条目数 + 条目×N`）：25,487 个副本 ≈ **106 MB**
/// （每条 = cid + size + mtime + lineCount + ≤512 个 u64）。JSON 存同样的东西要
/// 转义 + 十进制编码（约 300 MB），纯浪费；这也是**刻意不用 JSON** 的唯一理由。
///
/// ⚠️ **不落盘的诱惑要顶住一半**：只在「本次真的读过盘 / 条目集合变了」时才重写
/// （`dirty`），全命中的开页**一个字节都不写**。
///
/// ⚠️ **失效判据仍只有 (size, mtime)**：文件被**同尺寸同 mtime** 改写（同一毫秒内
/// 覆写，且长度恰好相等）会读到旧读数。这是**刻意接受**的已知边界 —— 客户端追加式
/// 写入几乎必然改尺寸或 mtime，而引入内容校验就等于每次开页重读 66 GB（本末倒置）。
#[derive(Default)]
pub struct FingerprintStore {
    // `pub(super)`：父模块 `session/mod.rs` 的单测需要直接断言缓存条目 / dirty 位。
    pub(super) entries: HashMap<String, CachedFingerprint>,
    /// 是否有未落盘的改动（`put` / `prune` 置位，成功保存后清位）。
    pub(super) dirty: bool,
    /// 自上次落盘以来**真的读过盘**的条目数（命中不算）。
    fresh_reads: usize,
    /// 上次落盘时的条目数 —— 用来识别「条目集合变了（新增 / 剪枝）」这类值得写的改动。
    entries_at_load: usize,
}

/// 落盘缓存的文件名（位于 [`crate::modules::config::store_dir`]，即应用自有目录）。
pub(super) const FINGERPRINT_CACHE_FILE: &str = "session-fingerprints.bin";

/// 落盘格式的魔数 + 版本。**改格式必须换它** —— 否则老文件会被按新布局解读，
/// 读出满屏垃圾读数（比缓存失效坏得多，因为它是**静默的错**）。
///
/// 版本史：`BSFPC001` 初版 → `BSFPC002` 加 `lineCount` → `BSFPC003` 加
/// `full_hash`（整份摘要）与探针位（issue #141 的前缀验证）。
pub(super) const FINGERPRINT_CACHE_MAGIC: &[u8; 8] = b"BSFPC003";

/// 条目数上限：超过就不落盘（内存缓存照常工作）。
///
/// 每条 ≈ 4.2 KB ⇒ 50,000 条 ≈ 210 MB，已经是「为省一次 66 GB 读而付的合理代价」的
/// 上限。再大宁可退化成进程内缓存，也不在用户磁盘上无声堆一个 GB 级文件。
pub(super) const FINGERPRINT_CACHE_MAX_ENTRIES: usize = 50_000;

/// **值得重写整份缓存**的最少新增读数。
///
/// 落盘是**整份重写**（106 MB）⇒ 为了「刚才聊天让 3 个会话变长了」就重写一次，
/// 代价与收益完全不成比例。规则：**条目集合变了**（首次构建 / 剪枝）或**攒够**
/// [`FINGERPRINT_CACHE_MIN_PERSIST_READS`] 条新读数才写。
///
/// ⚠️ 攒不够就不写是**安全**的：文件里留着的是**旧 (size, mtime)**，重启后照常被
/// 判为失效、重读那几份 —— 只是多读几十 MB，不会给出错误读数。
pub(super) const FINGERPRINT_CACHE_MIN_PERSIST_READS: usize = 32;

/// 落盘缓存的路径（应用自有 store 目录；`BUDDY_SWITCH_HOME` 会被一并重定向 ⇒ 单测安全）。
pub(super) fn fingerprint_cache_path() -> PathBuf {
    crate::modules::config::store_dir().join(FINGERPRINT_CACHE_FILE)
}

/// 进程内共享的指纹缓存（**首次使用时**才从磁盘载入 —— 冷启动不为它读盘）。
pub(super) static FINGERPRINTS: OnceLock<Mutex<FingerprintStore>> = OnceLock::new();

pub(super) fn fingerprint_store() -> &'static Mutex<FingerprintStore> {
    FINGERPRINTS.get_or_init(|| Mutex::new(FingerprintStore::load_from(&fingerprint_cache_path())))
}

/// 缓存键：**region 分家**（CN / Global 的 cid 是两套 uuid 空间，不许互相命中）。
pub(super) fn fingerprint_key(region: Region, cid: &str) -> String {
    format!("{}{LEDGER_SEP}{cid}", region.as_str())
}

/// 文件 mtime（ms）。取不到 ⇒ `-1`：仍是**可用**的判据（同一路径每次都得到 `-1`，
/// 退化成「只要 size 不变就复用」），不是错误。
pub(super) fn mtime_ms_of(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(-1)
}

/// 读一份**内容稳定**的指纹：读前 / 读后各 stat 一次，`size` 与 `mtime` 都没变才采信。
///
/// ## 为什么必须校验稳定性
///
/// 会话文件在**用户正在用**的时候会被客户端追加。若在追加中途读完，拿到的是**撕裂的**
/// 内容 —— 行数偏少、前缀 hash 也可能对不上，据此判出来的「谁落后几条」是错的
/// （比不显示更坏）。判据是**读前后一致**：不一致就重试一次，仍不稳定 ⇒ `None`
/// （本次落 `unknown`，**不臆造**），且**不写缓存**（免得把撕裂的读数钉死）。
pub(super) fn read_stable_fingerprint(path: &Path, cid: &str) -> Option<(SessionFingerprint, u64, i64)> {
    for _ in 0..2 {
        let before = std::fs::metadata(path).ok()?;
        let fingerprint = fingerprint_of_file(path, cid)?;
        let after = std::fs::metadata(path).ok()?;
        if before.len() == after.len() && mtime_ms_of(&before) == mtime_ms_of(&after) {
            return Some((fingerprint, after.len(), mtime_ms_of(&after)));
        }
    }
    None
}

impl FingerprintStore {
    /// 取一份**仍然有效**的缓存读数（`size` / `mtime` 都未变）；否则 `None`。
    fn valid(&self, key: &str, path: &Path) -> Option<SessionFingerprint> {
        let cached = self.entries.get(key)?;
        let meta = std::fs::metadata(path).ok()?;
        if meta.len() != cached.size || mtime_ms_of(&meta) != cached.mtime_ms {
            return None;
        }
        Some(cached.fingerprint.clone())
    }

    /// 登记一份刚读出来的读数（含它对应的身份）。
    pub(super) fn put(
        &mut self,
        key: String,
        size: u64,
        mtime_ms: i64,
        fingerprint: SessionFingerprint,
    ) {
        self.entries.insert(
            key,
            CachedFingerprint {
                size,
                mtime_ms,
                fingerprint,
                probe: None,
            },
        );
        self.dirty = true;
        self.fresh_reads += 1;
    }

    /// 取**已记录的前缀探针**（`offset` = 需要的行数）：命中且行数相同 ⇒ 直接给摘要。
    pub(super) fn probe(&self, key: &str, offset: usize) -> Option<u64> {
        match self.entries.get(key)?.probe {
            Some((cached_offset, digest)) if cached_offset == offset => Some(digest),
            _ => None,
        }
    }

    /// 记下**刚算出来**的前缀探针（随条目一起落盘 ⇒ 下次开页零 IO）。
    pub(super) fn record_probe(&mut self, key: &str, offset: usize, digest: u64) {
        let Some(entry) = self.entries.get_mut(key) else {
            return;
        };
        entry.probe = Some((offset, digest));
        self.dirty = true;
    }

    /// 从磁盘载入（**fail-safe**：文件缺失 / 魔数不符 / 中途损坏都退化成空表）。
    ///
    /// ⚠️ 中途损坏时**保留已解析的部分**而不是整体丢弃：缓存只是为了省一次读，
    /// 部分可用也比全废好。但**魔数 / 版本不符 ⇒ 整体丢弃** —— 那是布局变了，
    /// 按新布局读老字节会得到**静默的错误读数**。
    pub(super) fn load_from(path: &Path) -> FingerprintStore {
        let mut store = FingerprintStore::default();
        let Ok(bytes) = std::fs::read(path) else {
            return store;
        };
        let Some(body) = bytes.strip_prefix(FINGERPRINT_CACHE_MAGIC.as_slice()) else {
            return store;
        };
        let mut cursor = 0usize;
        let Some(count) = read_u64(body, &mut cursor) else {
            return store;
        };
        for _ in 0..count {
            let Some(key_len) = read_u16(body, &mut cursor) else {
                return store;
            };
            let Some(key) = read_bytes(body, &mut cursor, key_len as usize).map(String::from_utf8)
            else {
                return store;
            };
            let Ok(key) = key else {
                return store;
            };
            let (Some(size), Some(mtime_ms), Some(line_count)) = (
                read_u64(body, &mut cursor),
                read_i64(body, &mut cursor),
                read_u64(body, &mut cursor),
            ) else {
                return store;
            };
            let Some(hash_len) = read_u16(body, &mut cursor) else {
                return store;
            };
            let mut prefix_hashes: Vec<u64> = Vec::with_capacity(hash_len as usize);
            for _ in 0..hash_len {
                let Some(hash) = read_u64(body, &mut cursor) else {
                    return store;
                };
                prefix_hashes.push(hash);
            }
            let (Some(full_hash), Some(probe_offset), Some(probe_digest)) = (
                read_u64(body, &mut cursor),
                read_u64(body, &mut cursor),
                read_u64(body, &mut cursor),
            ) else {
                return store;
            };
            store.entries.insert(
                key,
                CachedFingerprint {
                    size,
                    mtime_ms,
                    fingerprint: SessionFingerprint {
                        line_count: line_count as usize,
                        prefix_hashes,
                        full_hash,
                    },
                    // `offset == 0` 是「没有探针」的哨兵（行数 0 的探针没有意义）。
                    probe: (probe_offset > 0).then_some((probe_offset as usize, probe_digest)),
                },
            );
        }
        // 载入不是「改动」：紧接着的保存只应发生在真有新读数时。
        store.dirty = false;
        store
    }

    /// 按 `region` 剪掉**本次没被请求**的条目（一个会话被删掉后，它的条目就永远取不到了）。
    ///
    /// ⚠️ 只在**本次账本读成功**（有组）时调用 —— 账本损坏读到空时剪枝会把整份缓存清空，
    /// 那正好是最需要它的时候。
    pub(super) fn prune_region(&mut self, region: Region, keep: &std::collections::HashSet<String>) -> usize {
        let prefix = format!("{}{LEDGER_SEP}", region.as_str());
        let before = self.entries.len();
        self.entries
            .retain(|key, _| !key.starts_with(&prefix) || keep.contains(key));
        let removed = before - self.entries.len();
        if removed > 0 {
            self.dirty = true;
        }
        removed
    }

    /// 值得写才落盘；返回是否真的写了。
    ///
    /// 两个判据（见 [`FINGERPRINT_CACHE_MIN_PERSIST_READS`]）：
    /// ① **条目集合变了**（首次构建、剪枝）—— 这是结构性变化，必须落盘；
    /// ② **攒够新读数** —— 避免「聊几句天就重写 106 MB」。
    /// 另外条目太多 ⇒ 不写（见 [`FINGERPRINT_CACHE_MAX_ENTRIES`]）。
    ///
    /// ⚠️ 不满足条件时**不清 `dirty` / 计数器** —— 改动攒着，下次接着算。
    pub(super) fn save_if_worthwhile(&mut self, path: &Path) -> bool {
        if !self.dirty || self.entries.len() > FINGERPRINT_CACHE_MAX_ENTRIES {
            return false;
        }
        let structural = self.entries.len() != self.entries_at_load;
        if !structural && self.fresh_reads < FINGERPRINT_CACHE_MIN_PERSIST_READS {
            return false;
        }
        let mut bytes: Vec<u8> = Vec::with_capacity(16 + self.entries.len() * 4200);
        bytes.extend_from_slice(FINGERPRINT_CACHE_MAGIC);
        bytes.extend_from_slice(&(self.entries.len() as u64).to_le_bytes());
        for (key, entry) in &self.entries {
            bytes.extend_from_slice(&(key.len() as u16).to_le_bytes());
            bytes.extend_from_slice(key.as_bytes());
            bytes.extend_from_slice(&entry.size.to_le_bytes());
            bytes.extend_from_slice(&entry.mtime_ms.to_le_bytes());
            bytes.extend_from_slice(&(entry.fingerprint.line_count as u64).to_le_bytes());
            let hashes = &entry.fingerprint.prefix_hashes;
            bytes.extend_from_slice(&(hashes.len() as u16).to_le_bytes());
            for hash in hashes {
                bytes.extend_from_slice(&hash.to_le_bytes());
            }
            bytes.extend_from_slice(&entry.fingerprint.full_hash.to_le_bytes());
            let (probe_offset, probe_digest) = entry.probe.unwrap_or((0, 0));
            bytes.extend_from_slice(&(probe_offset as u64).to_le_bytes());
            bytes.extend_from_slice(&probe_digest.to_le_bytes());
        }
        if crate::modules::config::atomic_write_bytes(path, &bytes).is_err() {
            // 写失败**不清 dirty**：下次还有机会重写（否则一次瞬时失败就永久停写）。
            return false;
        }
        self.dirty = false;
        self.fresh_reads = 0;
        self.entries_at_load = self.entries.len();
        true
    }
}

/// 从 `cursor` 处读一个 `u16`（越界 ⇒ `None`）。
pub(super) fn read_u16(buf: &[u8], cursor: &mut usize) -> Option<u16> {
    let end = *cursor + 2;
    let slice = buf.get(*cursor..end)?;
    *cursor = end;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

/// 从 `cursor` 处读一个 `u64`（越界 ⇒ `None`）。
pub(super) fn read_u64(buf: &[u8], cursor: &mut usize) -> Option<u64> {
    let end = *cursor + 8;
    let slice = buf.get(*cursor..end)?;
    *cursor = end;
    Some(u64::from_le_bytes(slice.try_into().ok()?))
}

/// 从 `cursor` 处读一个 `i64`（越界 ⇒ `None`）。
pub(super) fn read_i64(buf: &[u8], cursor: &mut usize) -> Option<i64> {
    read_u64(buf, cursor).map(|value| value as i64)
}

/// 从 `cursor` 处读 `len` 字节（越界 ⇒ `None`）。
pub(super) fn read_bytes(buf: &[u8], cursor: &mut usize, len: usize) -> Option<Vec<u8>> {
    let end = *cursor + len;
    let slice = buf.get(*cursor..end)?;
    *cursor = end;
    Some(slice.to_vec())
}

/// 有界并行地把 `cid → 路径` 读成指纹（**顺序与入参一一对应**）。
///
/// ## 为什么是「分块」而不是工作窃取
///
/// 并行段**零共享可变状态**（`session.rs` 模块头那条安全边界）：任务切成
/// [`FINGERPRINT_READ_THREADS`] 份、每份自有所有权、最后按序拼回 ——
/// 不需要原子计数、不需要锁，也就没有「并行段的锁把顺序段拖慢」这一类问题。
pub(super) fn read_fingerprints_parallel(
    jobs: &[(String, PathBuf)],
) -> Vec<Option<(SessionFingerprint, u64, i64)>> {
    if jobs.is_empty() {
        return Vec::new();
    }
    let workers = jobs.len().min(FINGERPRINT_READ_THREADS);
    let chunk = jobs.len().div_ceil(workers);
    let mut out: Vec<Option<(SessionFingerprint, u64, i64)>> = Vec::with_capacity(jobs.len());
    std::thread::scope(|scope| {
        let handles: Vec<_> = jobs
            .chunks(chunk)
            .map(|part| {
                scope.spawn(move || {
                    part.iter()
                        .map(|(cid, path)| read_stable_fingerprint(path, cid))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for handle in handles {
            // 线程 panic 不该让整页加载失败：拿不到的那部分就是 `None`（诚实落 unknown）。
            out.extend(handle.join().unwrap_or_default());
        }
    });
    out
}

/// 把 `members` 的指纹**从缓存复用 / 必要时读盘**（并行）取回，顺序与 `members` 对齐。
///
/// `store` 显式传入（**不用全局**）—— 单测要能拿一个只属于它的临时缓存，
/// 否则会读写真实用户的 `~/.buddy-switch/session-fingerprints.bin`（本仓踩过四次的坑）。
pub(super) fn fingerprints_for_members(
    store: &mut FingerprintStore,
    region: Region,
    projects: &HashMap<String, PathBuf>,
    members: &[(String, String)],
) -> Vec<Option<SessionFingerprint>> {
    let mut out: Vec<Option<SessionFingerprint>> = vec![None; members.len()];
    // ① 先在缓存里找（命中零 IO）；缺失的登记为待读任务。
    let mut pending: Vec<(usize, String, PathBuf)> = Vec::new();
    for (index, (_uid, cid)) in members.iter().enumerate() {
        match projects.get(cid) {
            // ⚠️ 目录里没有这份 jsonl ⇒ **没有内容可读**（不是错误）⇒ 留 `None`。
            None => continue,
            Some(path) => {
                let key = fingerprint_key(region, cid);
                match store.valid(&key, path) {
                    Some(hit) => out[index] = Some(hit),
                    None => pending.push((index, cid.clone(), path.clone())),
                }
            }
        }
    }
    if pending.is_empty() {
        return out;
    }

    // ② 未命中的并行读（读盘是本函数的全部成本）。
    let jobs: Vec<(String, PathBuf)> = pending
        .iter()
        .map(|(_, cid, path)| (cid.clone(), path.clone()))
        .collect();
    let reads = read_fingerprints_parallel(&jobs);

    // ③ 回填：**只有稳定读数才写**（见 `read_stable_fingerprint`）。
    for ((index, cid, _), read) in pending.into_iter().zip(reads) {
        let Some((fingerprint, size, mtime_ms)) = read else {
            continue;
        };
        store.put(
            fingerprint_key(region, &cid),
            size,
            mtime_ms,
            fingerprint.clone(),
        );
        out[index] = Some(fingerprint);
    }
    out
}

/// 正文级指纹（**纯函数**）—— [`fingerprint_of_file`] 的内核。
///
/// 单独抽出来的理由：调用方**手上已经有正文**时不该再读一遍盘。
/// （P14 S2 的基线若在 phase A 顺手算就能零额外 I/O；本期刻意没走那条路，
/// 见 [`CopyBatch::record_baseline`] 的说明。）
///
/// ★ 性能：归一化**逐行按需**做 —— 不再对整份正文做一次 `text.replace(cid, …)`。
/// 那一版会为每个会话额外分配一份与正文等大的字符串（真机均值 2.85 MB × 25k 个副本
/// ≈ 70 GB 的纯分配/拷贝）。只有**真的含本会话 id** 的那一行才需要替换，其余行直接 hash。
pub fn fingerprint_of_text(text: &str, cid: &str) -> SessionFingerprint {
    let mut line_count = 0usize;
    let mut prefix_hashes: Vec<u64> = Vec::new();
    let mut full_hash = FNV_OFFSET_BASIS;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        line_count += 1;
        // ★ 先 trim 再归一化：占位符不含空白 ⇒ 与「先整串 replace 再 trim」等价。
        let normalized = normalized_line(line, cid);
        if prefix_hashes.len() < PREFIX_HASH_LIMIT {
            prefix_hashes.push(hash_line(&normalized));
        }
        // ★ 整份摘要与逐行 hash **同一套归一化**（否则两个副本的 `full_hash` 永远不等）。
        full_hash = fnv_step(full_hash, &normalized);
    }
    SessionFingerprint {
        line_count,
        prefix_hashes,
        full_hash,
    }
}

/// 一行正文的**归一化**形态（把本会话自己的 cid 换成占位符）。
///
/// 逐行按需替换：整串 `replace` 会为每个会话多分配一份与正文等大的字符串
/// （真机均值 2.85 MB × 25k 副本 ≈ 70 GB 的纯拷贝）。
pub(super) fn normalized_line<'a>(line: &'a str, cid: &str) -> std::borrow::Cow<'a, str> {
    if cid.is_empty() || !line.contains(cid) {
        std::borrow::Cow::Borrowed(line)
    } else {
        std::borrow::Cow::Owned(line.replace(cid, SESSION_ID_PLACEHOLDER))
    }
}

/// 只读**前 `upto` 行**算累计摘要（与 [`SessionFingerprint::full_hash`] 同口径）。
///
/// ## 用途（issue #141）
///
/// 判「短副本是不是长副本的**前缀**」（即 `behind`）需要长副本**前 N 行**的摘要，
/// 而指纹里只存了整份摘要与前 512 行的逐行 hash。这里**只读到第 N 行就停**
/// （不是读全文），并允许调用方把它记进 [`FingerprintStore`] 的探针位 —— 于是同一对
/// 文件第二次开页**零 IO**。
///
/// ⚠️ 行数不足 `upto` ⇒ `None`：那说明文件比指纹记录的短（正在被改写 / 已被截断），
/// 此时**不给结论**（宁可 `unknown`，也不把「读不到」当成「前缀相同」）。
pub(super) fn prefix_digest_of_file(path: &Path, cid: &str, upto: usize) -> Option<u64> {
    use std::io::BufRead as _;
    if upto == 0 {
        return Some(FNV_OFFSET_BASIS);
    }
    let file = std::fs::File::open(path).ok()?;
    let mut state = FNV_OFFSET_BASIS;
    let mut seen = 0usize;
    for line in std::io::BufReader::new(file).lines() {
        let line = line.ok()?;
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        seen += 1;
        state = fnv_step(state, &normalized_line(line, cid));
        if seen >= upto {
            return Some(state);
        }
    }
    None
}

/// FNV-1a 64 的初始值与乘数（**不引第三方依赖**：本 crate 的依赖面刻意保持小）。
///
/// ⚠️ 本仓**刻意不用 `sha2`**：本模块的 hash **只在进程内比较、不落盘为「内容身份」**
/// ⇒ 参考实现换 `sha2` 的理由（跨进程 / 跨版本稳定）在本仓**不成立**。
/// 唯一例外是要落盘的那份摘要 —— 那属于 P14 S2，届时单独引入。
pub(super) const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
pub(super) const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// 把 `bytes` 续进一个 FNV-1a 64 状态（**可增量** ⇒ 多段能拼成一次 hash）。
pub(super) fn fnv1a(bytes: &[u8], mut state: u64) -> u64 {
    for b in bytes {
        state ^= *b as u64;
        state = state.wrapping_mul(FNV_PRIME);
    }
    state
}

/// 把**一行**续进累计摘要：先并入行字节，再并入 `\n`（行分隔也参与 hash ⇒
/// 「同样的字节被切成不同行」不会撞成同一个摘要）。
///
/// ⚠️ 必须是**可增量**的：`prefix_digest_of_file` 要能算出「前 N 行」的摘要并与
/// 整份摘要比较，靠的就是同一套逐步累积。
pub(super) fn fnv_step(state: u64, line: &str) -> u64 {
    fnv1a(b"\n", fnv1a(line.as_bytes(), state))
}

/// 稳定 hash（FNV-1a 64）—— **不引第三方依赖**（本 crate 只有 `serde_json`）。
///
/// 同一行的**任何**字节变化都会改变结果 ⇒ 可用于判「这一行是否与对方相同」。
pub(super) fn hash_line(line: &str) -> u64 {
    fnv1a(line.as_bytes(), FNV_OFFSET_BASIS)
}

/// 两个指纹的**公共前缀长度**（「共同旧版」的条数）。
///
/// ⚠️ 返回的是**行数**，不是字节 —— 语义即「双方一致到第几条」。
pub fn common_prefix_len(a: &SessionFingerprint, b: &SessionFingerprint) -> usize {
    a.prefix_hashes
        .iter()
        .zip(b.prefix_hashes.iter())
        .take_while(|(x, y)| x == y)
        .count()
}

