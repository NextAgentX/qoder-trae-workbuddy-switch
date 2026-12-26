//! 本地小模型 PII 检测：Magpie `internal/pii/astrlink.go` + `internal/pii/guard`
//! 的 Rust 1:1 移植（AstrLink Guard，QuantumNous/astrlink-guard，Apache-2.0）。
//!
//! 模型文件不在仓库内：首次启用（或首次调用）时按 Magpie 相同的 Hugging Face
//! revision 与 sha256 下载到 `<store_dir>/privacy_models/astrlink-guard/<rev12>/`，
//! 也可用环境变量 `BUDDY_SWITCH_GUARD_DIR` 指向已有的模型目录离线使用。
//!
//! 推理链路与 Magpie 完全一致：
//! - `tokenizer.json`：SentencePiece Precompiled 归一化（charsmap 双数组 trie）、
//!   空白切分、Metaspace `▁`、Unigram Viterbi；
//! - `model_int8.onnx` + `model_int8.onnx_data`：只读初始化权重（int8/per-column），
//!   按 `bert.go` 的 12 层 BERT（hidden 384 / 12 heads / inter 1536 / 512 pos）前向，
//!   DynamicQuantizeLinear 输入量化，输出 21 个 BIO 标签；
//! - 512 token 窗口（正文 510，重叠 128），按窗口内边距选标签，解码 BIO span，
//!   丢弃低于 `FLOOR`（0.5）的 span；上层再按 `MIN_SCORE`（0.8）过滤。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::Value;
use sha2::{Digest, Sha256};
use unicode_segmentation::UnicodeSegmentation;

pub const GUARD_REV: &str = "7216b6a3b897ef903d4b1ba367ae6fb95b0fa5e4";
pub const GUARD_BASE: &str = "https://huggingface.co/QuantumNous/astrlink-guard/resolve/";

/// 发布方默认阈值（Magpie `guard.MinScore`）：masking 丢弃低于它的 span。
pub const MIN_SCORE: f64 = 0.8;
/// 模型自身丢弃阈值（Magpie `guard.Floor`）。
pub const FLOOR: f64 = 0.5;

/// 与 Magpie `guardFiles` 完全一致的三个文件（仓库内路径、字节数、sha256）。
pub const GUARD_FILES: [(&str, usize, &str); 3] = [
    (
        "int8/model_int8.onnx",
        330_781,
        "0a070d3113615e33ba3b84d6bd486f663a377c04c4b056e7381732179f51832a",
    ),
    (
        "int8/model_int8.onnx_data",
        37_124_608,
        "0ba34216ceead01e0ae2dfd8e46d52b67e7aee80b04f722d9b758613a91c0067",
    ),
    (
        "int8/tokenizer.json",
        1_502_881,
        "0cf3b235ef125658015a6c8026a5fe6f28088bf825101a990ec18a10200feef4",
    ),
];

/// 模型缓存目录（或 `BUDDY_SWITCH_GUARD_DIR` 覆盖目录）。
pub fn model_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("BUDDY_SWITCH_GUARD_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    buddy_switch_core::modules::config::store_dir()
        .join("privacy_models")
        .join("astrlink-guard")
        .join(&GUARD_REV[..12])
}

fn env_override() -> bool {
    std::env::var("BUDDY_SWITCH_GUARD_DIR")
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
}

fn file_name_of(repo_path: &str) -> &str {
    repo_path.rsplit('/').next().unwrap_or(repo_path)
}

/// 三个文件都在且大小一致。
pub fn installed() -> bool {
    let dir = model_dir();
    GUARD_FILES.iter().all(|(repo_path, size, _)| {
        fs::metadata(dir.join(file_name_of(repo_path)))
            .map(|m| m.len() as usize == *size)
            .unwrap_or(false)
    })
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

fn download_to(url: &str, dest: &Path) -> Result<Vec<u8>, String> {
    // 在独立线程 + 独立 current-thread runtime 中同步下载，避免在网关异步
    // worker 里阻塞或嵌套 runtime 出错。
    let url = url.to_string();
    let dest = dest.to_path_buf();
    let handle = std::thread::spawn(move || -> Result<Vec<u8>, String> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("runtime: {e}"))?;
        rt.block_on(async move {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(240))
                .build()
                .map_err(|e| format!("client: {e}"))?;
            let resp = client
                .get(&url)
                .send()
                .await
                .map_err(|e| format!("request: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("HTTP {}", resp.status()));
            }
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| format!("read: {e}"))?
                .to_vec();
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let tmp = dest.with_extension("part");
            fs::write(&tmp, &bytes).map_err(|e| format!("write: {e}"))?;
            fs::rename(&tmp, &dest).map_err(|e| format!("rename: {e}"))?;
            Ok(bytes)
        })
    });
    handle
        .join()
        .map_err(|_| "download thread panicked".to_string())?
}

/// 确保三个模型文件已在缓存目录（缺失/大小不符则按固定 revision 下载并校验 sha256）。
pub fn ensure_installed() -> Result<(), String> {
    let dir = model_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    for (repo_path, size, sha) in GUARD_FILES {
        let name = file_name_of(repo_path);
        let path = dir.join(name);
        if let Ok(meta) = fs::metadata(&path) {
            if meta.len() as usize == size {
                if let Ok(data) = fs::read(&path) {
                    if sha256_hex(&data) == sha {
                        continue;
                    }
                }
            }
        }
        if env_override() {
            return Err(format!("{} 缺失或损坏（已设置 BUDDY_SWITCH_GUARD_DIR）", path.display()));
        }
        let url = format!("{}{}/{}", GUARD_BASE, GUARD_REV, repo_path);
        let data = download_to(&url, &path).map_err(|e| format!("下载 {name} 失败: {e}"))?;
        if data.len() != size {
            let _ = fs::remove_file(&path);
            return Err(format!("{name} 大小不符: {} != {size}", data.len()));
        }
        let got = sha256_hex(&data);
        if got != sha {
            let _ = fs::remove_file(&path);
            return Err(format!("{name} sha256 不符: {got} != {sha}"));
        }
    }
    Ok(())
}

/* ── 结果与全局模型缓存 ─────────────────────────────────────────────── */

#[derive(Debug, Clone)]
pub struct ModelSpan {
    pub start: usize,
    pub end: usize,
    pub label: String,
    pub score: f64,
}

#[derive(Default)]
struct ModelState {
    model: Option<Arc<GuardModel>>,
    last_attempt: Option<Instant>,
    last_error: Option<String>,
}

static STATE: OnceLock<Mutex<ModelState>> = OnceLock::new();
static LOAD_LOCK: Mutex<()> = Mutex::new(());

fn state() -> &'static Mutex<ModelState> {
    STATE.get_or_init(|| Mutex::new(ModelState::default()))
}

fn lock_state() -> std::sync::MutexGuard<'static, ModelState> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}

/// 清空已加载模型与失败缓存（测试/配置切换用）。
pub fn reset_model_cache() {
    let mut s = lock_state();
    s.model = None;
    s.last_attempt = None;
    s.last_error = None;
}

fn get_model() -> Option<Arc<GuardModel>> {
    {
        let s = lock_state();
        if let Some(m) = &s.model {
            return Some(m.clone());
        }
        if let Some(t) = s.last_attempt {
            if t.elapsed() < Duration::from_secs(30) {
                return None;
            }
        }
    }
    let _guard = LOAD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    {
        let s = lock_state();
        if let Some(m) = &s.model {
            return Some(m.clone());
        }
    }
    let result = (|| -> Result<Arc<GuardModel>, String> {
        ensure_installed()?;
        let m = GuardModel::load(&model_dir())?;
        Ok(Arc::new(m))
    })();
    let mut s = lock_state();
    s.last_attempt = Some(Instant::now());
    match result {
        Ok(m) => {
            s.model = Some(m.clone());
            s.last_error = None;
            Some(m)
        }
        Err(e) => {
            s.last_error = Some(e);
            None
        }
    }
}

/// 最近一次加载失败原因（供状态/诊断用）。
pub fn last_error() -> Option<String> {
    lock_state().last_error.clone()
}

/// 模型状态摘要（供控制面展示，不含权重内容）。
pub fn status() -> Value {
    let s = lock_state();
    let is_installed = installed();
    serde_json::json!({
        "id": "astrlink-guard",
        "revision": &GUARD_REV[..12],
        "installed": is_installed,
        "loaded": s.model.is_some(),
        "sizeBytes": GUARD_FILES.iter().map(|(_, n, _)| *n as u64).sum::<u64>(),
        "dir": model_dir().display().to_string(),
        "minScore": MIN_SCORE,
        "error": s.last_error,
    })
}

/// 对文本跑本地模型，返回 Magpie `guard.Find` 语义的 span（已丢弃 < FLOOR）。
/// 模型未安装时尝试自动下载；任何失败返回 `None`（上层退回仅规则脱敏）。
pub fn find(text: &str) -> Option<Vec<ModelSpan>> {
    if text.len() < 3 {
        return Some(Vec::new());
    }
    let model = get_model()?;
    Some(model.find(text))
}

/// 仅查看结果、不触发下载/加载（测试/诊断）。
pub fn find_if_loaded(text: &str) -> Option<Vec<ModelSpan>> {
    let model = lock_state().model.clone()?;
    Some(model.find(text))
}

/* ── 分词器（tokenizer.go 的移植） ─────────────────────────────────── */

const VOCAB_SIZE: usize = 40_003;

#[derive(Clone)]
struct Special {
    text: String,
    id: i32,
    lstrip: bool,
}

#[derive(Clone, Copy)]
struct Token {
    id: i32,
    start: usize,
    end: usize,
}

#[derive(Clone, Copy)]
struct NChar {
    r: char,
    s: usize,
    e: usize,
}

struct Tokenizer {
    pieces: HashMap<Vec<u8>, i32>,
    scores: Vec<f64>,
    max_len: usize,
    unk: i32,
    unk_cost: f64,
    special: Vec<Special>,
    trie: Vec<u32>,
    norm: Vec<u8>,
    drop_space: bool,
}

impl Tokenizer {
    fn load(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|e| format!("read tokenizer: {e}"))?;
        let j: Value = serde_json::from_slice(&bytes).map_err(|e| format!("tokenizer json: {e}"))?;
        if j["model"]["type"].as_str() != Some("Unigram") {
            return Err("tokenizer: not a Unigram model".into());
        }
        let unk = j["model"]["unk_id"].as_i64().unwrap_or(0) as i32;
        let vocab = j["model"]["vocab"]
            .as_array()
            .ok_or("tokenizer: missing model.vocab")?;
        let mut pieces: HashMap<Vec<u8>, i32> = HashMap::with_capacity(vocab.len());
        let mut scores = Vec::with_capacity(vocab.len());
        let mut max_len = 0usize;
        let mut least = 0.0f64;
        for (id, entry) in vocab.iter().enumerate() {
            let Some(pair) = entry.as_array() else { continue };
            let piece = pair.first().and_then(Value::as_str).unwrap_or("").as_bytes().to_vec();
            let score = pair.get(1).and_then(Value::as_f64).unwrap_or(0.0);
            max_len = max_len.max(piece.len());
            least = least.min(score);
            pieces.entry(piece).or_insert(id as i32);
            scores.push(score);
        }
        if scores.len() != VOCAB_SIZE {
            return Err(format!("tokenizer: {} pieces, want {VOCAB_SIZE}", scores.len()));
        }
        let mut special = Vec::new();
        if let Some(added) = j["added_tokens"].as_array() {
            for a in added {
                if a["special"].as_bool().unwrap_or(false) {
                    special.push(Special {
                        text: a["content"].as_str().unwrap_or("").to_string(),
                        id: a["id"].as_i64().unwrap_or(0) as i32,
                        lstrip: a["lstrip"].as_bool().unwrap_or(false),
                    });
                }
            }
        }
        let normalizer = &j["normalizer"];
        let mut cm = normalizer["precompiled_charsmap"].as_str().unwrap_or("");
        if normalizer["type"].as_str() == Some("Sequence") {
            if let Some(ns) = normalizer["normalizers"].as_array() {
                if ns.len() == 1 {
                    cm = ns[0]["precompiled_charsmap"].as_str().unwrap_or("");
                }
            }
        }
        let drop_space = j["pre_tokenizer"]["pretokenizers"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(|p| p["type"].as_str())
            == Some("WhitespaceSplit");
        let raw = base64::engine::general_purpose::STANDARD
            .decode(cm)
            .map_err(|e| format!("tokenizer charsmap base64: {e}"))?;
        if raw.len() < 4 {
            return Err("tokenizer: no precompiled charsmap".into());
        }
        let n = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
        if !n.is_multiple_of(4) || 4 + n > raw.len() {
            return Err("tokenizer: bad precompiled charsmap".into());
        }
        let trie = raw[4..4 + n]
            .as_chunks::<4>().0.iter()
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        let norm = raw[4 + n..].to_vec();
        Ok(Self {
            pieces,
            scores,
            max_len,
            unk,
            unk_cost: least - 10.0,
            special,
            trie,
            norm,
            drop_space,
        })
    }

    fn transform(&self, s: &[u8]) -> Option<String> {
        let unit = |i: u32| -> Option<u32> { self.trie.get(i as usize).copied() };
        let offset = |u: u32| -> u32 { (u >> 10) << ((u & (1 << 9)) >> 6) };
        let mut pos: u32 = 0;
        let mut u = unit(pos)?;
        pos ^= offset(u);
        for &c in s {
            let c = c as u32;
            if c == 0 {
                break;
            }
            pos ^= c;
            u = unit(pos)?;
            if (u & ((1u32 << 31) | 0xFF)) != c {
                return None;
            }
            pos ^= offset(u);
            if ((u >> 8) & 1) == 1 {
                let v = unit(pos)?;
                let at = (v & 0x7FFF_FFFF) as usize;
                if at > self.norm.len() {
                    return None;
                }
                let end = self.norm[at..]
                    .iter()
                    .position(|&b| b == 0)
                    .map(|p| at + p)
                    .unwrap_or(self.norm.len());
                return String::from_utf8(self.norm[at..end].to_vec()).ok();
            }
        }
        None
    }

    fn normalize(&self, text: &str, base: usize) -> Vec<NChar> {
        let mut out: Vec<NChar> = Vec::with_capacity(text.len());
        fn add(out: &mut Vec<NChar>, part: &str, at: usize, base: usize, to: &str) {
            let mut orig: Vec<(usize, usize)> = Vec::new();
            let mut i = 0usize;
            while i < part.len() {
                let ch = part[i..].chars().next().unwrap();
                let size = ch.len_utf8();
                orig.push((base + at + i, base + at + i + size));
                i += size;
            }
            if orig.is_empty() {
                return;
            }
            for (k, r) in to.chars().enumerate() {
                let (s, e) = orig[k.min(orig.len() - 1)];
                out.push(NChar { r, s, e });
            }
        }
        let mut at = 0usize;
        for gr in text.graphemes(true) {
            let gr_at = at;
            at += gr.len();
            if gr.len() < 6 {
                if let Some(to) = self.transform(gr.as_bytes()) {
                    add(&mut out, gr, gr_at, base, &to);
                    continue;
                }
            }
            let mut i = 0usize;
            while i < gr.len() {
                let ch = gr[i..].chars().next().unwrap();
                let size = ch.len_utf8();
                let part = &gr[i..i + size];
                if let Some(to) = self.transform(part.as_bytes()) {
                    add(&mut out, part, gr_at + i, base, &to);
                } else {
                    out.push(NChar {
                        r: ch,
                        s: base + gr_at + i,
                        e: base + gr_at + i + size,
                    });
                }
                i += size;
            }
        }
        out
    }

    fn unigram(&self, out: &mut Vec<Token>, word: &[NChar]) {
        let n = word.len();
        if n == 0 {
            return;
        }
        let mut at = Vec::with_capacity(n + 1);
        let mut buf: Vec<u8> = Vec::new();
        for c in word {
            at.push(buf.len());
            let mut tmp = [0u8; 4];
            buf.extend_from_slice(c.r.encode_utf8(&mut tmp).as_bytes());
        }
        at.push(buf.len());
        #[derive(Clone, Copy, Default)]
        struct Node {
            score: f64,
            from: usize,
            id: i32,
            set: bool,
        }
        let mut best = vec![Node::default(); n + 1];
        best[0].set = true;
        for ci in 0..n {
            if !best[ci].set {
                continue;
            }
            let from = at[ci];
            let base = best[ci].score;
            let mut single = false;
            let mut cj = ci + 1;
            while cj <= n && at[cj] - from <= self.max_len {
                let slice = &buf[from..at[cj]];
                if let Some(&id) = self.pieces.get(slice) {
                    let c = base + self.scores[id as usize];
                    if !best[cj].set || c > best[cj].score {
                        best[cj] = Node { score: c, from: ci, id, set: true };
                    }
                    if cj == ci + 1 {
                        single = true;
                    }
                }
                cj += 1;
            }
            if !single {
                let c = base + self.unk_cost;
                if !best[ci + 1].set || c > best[ci + 1].score {
                    best[ci + 1] = Node { score: c, from: ci, id: self.unk, set: true };
                }
            }
        }
        let mut rev: Vec<Token> = Vec::new();
        let mut cj = n;
        while cj > 0 {
            let nd = best[cj];
            if nd.from >= cj {
                break;
            }
            rev.push(Token {
                id: nd.id,
                start: word[nd.from].s,
                end: word[cj - 1].e,
            });
            cj = nd.from;
        }
        for i in (0..rev.len()).rev() {
            let tk = rev[i];
            if tk.id == self.unk
                && !out.is_empty()
                && out[out.len() - 1].id == self.unk
                && i < rev.len() - 1
            {
                let last = out.len() - 1;
                out[last].end = tk.end;
                continue;
            }
            out.push(tk);
        }
    }

    fn encode_plain(&self, out: &mut Vec<Token>, text: &str, base: usize) {
        if text.is_empty() {
            return;
        }
        let norm = self.normalize(text, base);
        let pieces = pretokenize(&norm, self.drop_space);
        for mut piece in pieces {
            for c in &mut piece {
                if c.r == ' ' {
                    c.r = '\u{2581}';
                }
            }
            if piece.is_empty() {
                continue;
            }
            if piece[0].r != '\u{2581}' {
                let first = piece[0];
                piece.insert(
                    0,
                    NChar {
                        r: '\u{2581}',
                        s: first.s,
                        e: first.e,
                    },
                );
            }
            let mut w = 0usize;
            let mut i = 1usize;
            while i <= piece.len() {
                if i == piece.len() || piece[i].r == '\u{2581}' {
                    self.unigram(out, &piece[w..i]);
                    w = i;
                }
                i += 1;
            }
        }
    }

    fn next_special(&self, text: &str, at: usize) -> Option<(usize, usize, i32)> {
        let mut best: Option<(usize, usize, i32)> = None;
        let tail = &text[at..];
        for sp in &self.special {
            if sp.text.is_empty() {
                continue;
            }
            let Some(i) = tail.find(&sp.text) else { continue };
            let mut s = at + i;
            let e = s + sp.text.len();
            if sp.lstrip {
                while s > at {
                    let prev = text[at..s].chars().next_back().unwrap();
                    if !prev.is_whitespace() {
                        break;
                    }
                    s -= prev.len_utf8();
                }
            }
            let take = match best {
                None => true,
                Some((bs, be, _)) => s < bs || (s == bs && e > be),
            };
            if take {
                best = Some((s, e, sp.id));
            }
        }
        best
    }

    fn encode(&self, text: &str) -> Vec<Token> {
        let mut out = Vec::new();
        let mut at = 0usize;
        while at < text.len() {
            match self.next_special(text, at) {
                Some((s, e, id)) => {
                    self.encode_plain(&mut out, &text[at..s], at);
                    out.push(Token { id, start: s, end: e });
                    at = e;
                }
                None => {
                    self.encode_plain(&mut out, &text[at..], at);
                    break;
                }
            }
        }
        out
    }
}

#[allow(clippy::needless_range_loop)]
fn pretokenize(cs: &[NChar], drop: bool) -> Vec<Vec<NChar>> {
    let mut out: Vec<Vec<NChar>> = Vec::new();
    let mut w: Option<usize> = None;
    let mut i = 0usize;
    while i < cs.len() {
        if !cs[i].r.is_whitespace() {
            if w.is_none() {
                w = Some(i);
            }
            i += 1;
            continue;
        }
        if let Some(start) = w.take() {
            out.push(cs[start..i].to_vec());
        }
        let mut j = i;
        while j < cs.len() && cs[j].r.is_whitespace() {
            j += 1;
        }
        if !drop && i > 0 && cs[i - 1].r.is_ascii_digit() {
            for k in i..j {
                out.push(vec![cs[k]]);
            }
        }
        i = j;
    }
    if let Some(start) = w {
        out.push(cs[start..cs.len()].to_vec());
    }
    out
}

/* ── ONNX 初始化权重读取（onnx.go 的移植） ─────────────────────────── */

#[derive(Debug)]
struct Tensor {
    dims: Vec<i64>,
    dtype: i32,
    raw: Vec<u8>,
}

impl Tensor {
    fn floats(&self) -> Vec<f32> {
        self.raw
            .as_chunks::<4>().0.iter()
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }
    fn int64s(&self) -> Vec<i64> {
        self.raw
            .as_chunks::<8>().0.iter()
            .map(|c| i64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]))
            .collect()
    }
}

struct Field<'a> {
    num: u64,
    wire: u64,
    v: u64,
    data: &'a [u8],
}

fn uvarint(b: &[u8]) -> Result<(u64, usize), String> {
    let mut x: u64 = 0;
    let mut shift = 0u32;
    for (i, &byte) in b.iter().enumerate() {
        if i >= 10 {
            return Err("bad varint".into());
        }
        x |= ((byte & 0x7F) as u64) << shift;
        if byte & 0x80 == 0 {
            return Ok((x, i + 1));
        }
        shift += 7;
    }
    Err("bad varint".into())
}

fn fields<'a>(mut b: &'a [u8]) -> Result<Vec<Field<'a>>, String> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let (key, n) = uvarint(b)?;
        b = &b[n..];
        let num = key >> 3;
        let wire = key & 7;
        let mut v = 0u64;
        let mut data: &[u8] = &[];
        match wire {
            0 => {
                let (x, n) = uvarint(b)?;
                v = x;
                b = &b[n..];
            }
            1 => {
                if b.len() < 8 {
                    return Err("short fixed64".into());
                }
                v = u64::from_le_bytes(b[..8].try_into().unwrap());
                b = &b[8..];
            }
            5 => {
                if b.len() < 4 {
                    return Err("short fixed32".into());
                }
                v = u32::from_le_bytes(b[..4].try_into().unwrap()) as u64;
                b = &b[4..];
            }
            2 => {
                let (l, n) = uvarint(b)?;
                let l = l as usize;
                if n + l > b.len() {
                    return Err("bad length".into());
                }
                data = &b[n..n + l];
                b = &b[n + l..];
            }
            _ => return Err(format!("wire type {wire}")),
        }
        out.push(Field { num, wire, v, data });
    }
    Ok(out)
}

fn parse_varints(data: &[u8]) -> Result<Vec<u64>, String> {
    let mut out = Vec::new();
    let mut b = data;
    while !b.is_empty() {
        let (x, n) = uvarint(b)?;
        out.push(x);
        b = &b[n..];
    }
    Ok(out)
}

fn read_tensor(
    b: &[u8],
    dir: &Path,
    ext: &mut HashMap<String, Vec<u8>>,
) -> Result<(String, Tensor), String> {
    let mut dims: Vec<i64> = Vec::new();
    let mut dtype = 0i32;
    let mut name = String::new();
    let mut raw: Option<Vec<u8>> = None;
    let mut floats: Vec<f32> = Vec::new();
    let mut ints: Vec<i64> = Vec::new();
    let mut location = String::new();
    let mut offset: i64 = 0;
    let mut length: i64 = -1;
    let mut external = false;
    for f in fields(b)? {
        match f.num {
            1 => {
                if f.wire == 2 {
                    for x in parse_varints(f.data)? {
                        dims.push(x as i64);
                    }
                } else {
                    dims.push(f.v as i64);
                }
            }
            2 => dtype = f.v as i32,
            4 => {
                if f.wire == 2 {
                    for c in f.data.as_chunks::<4>().0 {
                        floats.push(f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
                    }
                } else if f.wire == 5 {
                    floats.push(f32::from_bits(f.v as u32));
                }
            }
            5 | 7 => {
                if f.wire == 2 {
                    for x in parse_varints(f.data)? {
                        ints.push(x as i64);
                    }
                } else {
                    ints.push(f.v as i64);
                }
            }
            8 => name = String::from_utf8_lossy(f.data).into_owned(),
            9 => raw = Some(f.data.to_vec()),
            13 => {
                let mut k = String::new();
                let mut val = String::new();
                for sub in fields(f.data)? {
                    if sub.num == 1 {
                        k = String::from_utf8_lossy(sub.data).into_owned();
                    } else if sub.num == 2 {
                        val = String::from_utf8_lossy(sub.data).into_owned();
                    }
                }
                match k.as_str() {
                    "location" => location = val,
                    "offset" => offset = val.parse().unwrap_or(0),
                    "length" => length = val.parse().unwrap_or(-1),
                    _ => {}
                }
            }
            14 => external = f.v == 1,
            _ => {}
        }
    }
    let mut n: i64 = 1;
    for &d in &dims {
        n *= d;
    }
    let size: i64 = match dtype {
        1 => 4,
        2 | 3 => 1,
        6 => 4,
        7 => 8,
        other => return Err(format!("initializer {name}: element type {other}")),
    };
    let raw_bytes: Vec<u8> = if external {
        if location.contains('/') || location.contains('\\') {
            return Err(format!("initializer {name}: external data at {location}"));
        }
        if !ext.contains_key(&location) {
            let data = fs::read(dir.join(&location))
                .map_err(|e| format!("read external {}: {e}", dir.join(&location).display()))?;
            ext.insert(location.clone(), data);
        }
        let data = &ext[&location];
        let len = if length < 0 { n * size } else { length } as usize;
        let off = offset.max(0) as usize;
        if off + len > data.len() {
            return Err(format!("initializer {name}: external data out of range"));
        }
        data[off..off + len].to_vec()
    } else if let Some(r) = raw {
        r
    } else if !floats.is_empty() {
        let mut out = Vec::with_capacity(floats.len() * 4);
        for f in floats {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out
    } else if !ints.is_empty() {
        let mut out = Vec::with_capacity(ints.len() * size as usize);
        for x in ints {
            match size {
                1 => out.push(x as u8),
                4 => out.extend_from_slice(&(x as u32).to_le_bytes()),
                8 => out.extend_from_slice(&(x as u64).to_le_bytes()),
                _ => {}
            }
        }
        out
    } else {
        Vec::new()
    };
    if raw_bytes.len() as i64 != n * size {
        return Err(format!(
            "initializer {name}: {} bytes for {n} elements",
            raw_bytes.len()
        ));
    }
    Ok((
        name,
        Tensor {
            dims,
            dtype,
            raw: raw_bytes,
        },
    ))
}

fn read_onnx(path: &Path) -> Result<HashMap<String, Tensor>, String> {
    let bytes = fs::read(path).map_err(|e| format!("read onnx: {e}"))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    let top = fields(&bytes)?;
    let graph = top
        .iter()
        .find(|f| f.num == 7 && f.wire == 2)
        .ok_or("onnx: no graph")?;
    let mut out = HashMap::new();
    let mut ext: HashMap<String, Vec<u8>> = HashMap::new();
    for f in fields(graph.data)? {
        if f.num == 5 && f.wire == 2 {
            let (name, t) = read_tensor(f.data, dir, &mut ext)?;
            out.insert(name, t);
        }
    }
    Ok(out)
}

/* ── BERT 前向（bert.go / kernel.go 的移植） ───────────────────────── */

const HIDDEN: usize = 384;
const HEADS: usize = 12;
const INTER: usize = 1536;
const LAYERS: usize = 12;
const MAX_POS: usize = 512;
const WINDOW: usize = MAX_POS - 2;
const OVERLAP: usize = 128;

const LABELS: [&str; 21] = [
    "O",
    "B-email",
    "I-email",
    "B-phone",
    "I-phone",
    "B-account",
    "I-account",
    "B-payment_card",
    "I-payment_card",
    "B-ip_address",
    "I-ip_address",
    "B-url",
    "I-url",
    "B-common_secret",
    "I-common_secret",
    "B-private_address",
    "I-private_address",
    "B-private_date",
    "I-private_date",
    "B-private_person",
    "I-private_person",
];

struct QMat {
    k: usize,
    n: usize,
    w: Vec<i8>,
    scale: Vec<f32>,
    zp: Vec<i32>,
    sum: Vec<i32>,
}

impl QMat {
    fn from_quantized(ts: &HashMap<String, Tensor>, prefix: &str, k: usize, n_hint: i64) -> Result<Self, String> {
        let q = get_tensor(ts, &format!("{prefix}_quantized"), 3, &[k as i64, n_hint])?;
        let n = q.dims[1] as usize;
        let s = get_tensor(ts, &format!("{prefix}_scale"), 1, &[n as i64])?;
        let z = get_tensor(ts, &format!("{prefix}_zero_point"), 3, &[n as i64])?;
        let scale = s.floats();
        let mut w = vec![0i8; k * n];
        let mut sum = vec![0i32; n];
        for r in 0..k {
            for c in 0..n {
                let v = q.raw[r * n + c] as i8;
                w[c * k + r] = v;
                sum[c] += v as i32;
            }
        }
        let zp = z.raw.iter().map(|&b| b as i8 as i32).collect();
        Ok(Self { k, n, w, scale, zp, sum })
    }

    fn matmul(&self, x: &[f32]) -> Vec<f32> {
        let k = self.k;
        let n = self.n;
        let rows = x.len() / k;
        let (q, xs, xz) = quant(x);
        let mut xsum = vec![0i32; rows];
        for r in 0..rows {
            let mut s = 0i32;
            for &v in &q[r * k..r * k + k] {
                s += v as i32;
            }
            xsum[r] = s;
        }
        let mut out = vec![0f32; rows * n];
        for r in 0..rows {
            let qr = &q[r * k..r * k + k];
            for c in 0..n {
                let qdot = dot_u8_i8(qr, &self.w[c * k..c * k + k]) as i64;
                let wz = self.zp[c] as i64;
                let wsum = self.sum[c] as i64;
                let v = qdot - wz * xsum[r] as i64 - (xz as i64) * wsum + (k as i64) * (xz as i64) * wz;
                out[r * n + c] = v as f32 * (xs * self.scale[c]);
            }
        }
        out
    }
}

fn get_tensor<'a>(
    ts: &'a HashMap<String, Tensor>,
    name: &str,
    dtype: i32,
    dims: &[i64],
) -> Result<&'a Tensor, String> {
    let t = ts.get(name).ok_or_else(|| format!("model has no {name}"))?;
    if t.dtype != dtype || t.dims.len() != dims.len() {
        return Err(format!("{name}: dtype {} or dims {:?} mismatch", t.dtype, t.dims));
    }
    for (i, &d) in dims.iter().enumerate() {
        if d >= 0 && t.dims[i] != d {
            return Err(format!("{name}: dims {:?} mismatch", t.dims));
        }
    }
    Ok(t)
}

fn get_floats(ts: &HashMap<String, Tensor>, name: &str, n: i64) -> Result<Vec<f32>, String> {
    Ok(get_tensor(ts, name, 1, &[n])?.floats())
}

#[allow(clippy::type_complexity)]
fn emb_quantized(
    ts: &HashMap<String, Tensor>,
    name: &str,
    rows: i64,
) -> Result<(Vec<u8>, Vec<f32>, Vec<i32>), String> {
    let q = get_tensor(ts, &format!("{name}.weight_quantized"), 2, &[rows, HIDDEN as i64])?;
    let s = get_tensor(ts, &format!("{name}.weight_scale"), 1, &[HIDDEN as i64])?;
    let z = get_tensor(ts, &format!("{name}.weight_zero_point"), 2, &[HIDDEN as i64])?;
    Ok((
        q.raw.clone(),
        s.floats(),
        z.raw.iter().map(|&b| b as i32).collect(),
    ))
}

fn emb_dequantized(ts: &HashMap<String, Tensor>, name: &str, rows: i64) -> Result<Vec<f32>, String> {
    let (q, sc, zp) = emb_quantized(ts, name, rows)?;
    let mut out = vec![0f32; q.len()];
    for (i, &b) in q.iter().enumerate() {
        let c = i % HIDDEN;
        out[i] = (b as i32 - zp[c]) as f32 * sc[c];
    }
    Ok(out)
}

struct Layer {
    qkv: QMat,
    qkv_bias: Vec<f32>,
    attn_out: QMat,
    attn_bias: Vec<f32>,
    ln1w: Vec<f32>,
    ln1b: Vec<f32>,
    up: QMat,
    up_bias: Vec<f32>,
    smooth: Vec<f32>,
    down: QMat,
    down_bias: Vec<f32>,
    ln2w: Vec<f32>,
    ln2b: Vec<f32>,
}

struct Net {
    word: Vec<u8>,
    word_scale: Vec<f32>,
    word_zp: Vec<i32>,
    pos: Vec<f32>,
    typ: Vec<f32>,
    pos_ids: Vec<i64>,
    emb_ln_w: Vec<f32>,
    emb_ln_b: Vec<f32>,
    layers: Vec<Layer>,
    cls: QMat,
    cls_bias: Vec<f32>,
    labels: usize,
}

impl Net {
    fn load(path: &Path) -> Result<Self, String> {
        let ts = read_onnx(path)?;
        let (word, word_scale, word_zp) =
            emb_quantized(&ts, "inner.bert.embeddings.word_embeddings", VOCAB_SIZE as i64)?;
        let pos = emb_dequantized(&ts, "inner.bert.embeddings.position_embeddings", MAX_POS as i64)?;
        let typ = emb_dequantized(&ts, "inner.bert.embeddings.token_type_embeddings", 2)?;
        let pos_ids = if let Ok(t) = get_tensor(&ts, "onnx::Slice_206", 7, &[1, MAX_POS as i64]) {
            t.int64s()
        } else {
            (0..MAX_POS as i64).collect()
        };
        let emb_ln_w = get_floats(&ts, "inner.bert.embeddings.LayerNorm.weight", HIDDEN as i64)?;
        let emb_ln_b = get_floats(&ts, "inner.bert.embeddings.LayerNorm.bias", HIDDEN as i64)?;
        let mut layers = Vec::with_capacity(LAYERS);
        for i in 0..LAYERS {
            let p = format!("inner.bert.encoder.layer.{i}.");
            let m = 1299 + 16 * i;
            layers.push(Layer {
                qkv: QMat::from_quantized(&ts, &format!("Attention_{i}_qkv_weight"), HIDDEN, 3 * HIDDEN as i64)?,
                qkv_bias: get_floats(&ts, &format!("Attention_{i}_qkv_bias"), 3 * HIDDEN as i64)?,
                attn_out: QMat::from_quantized(&ts, &format!("onnx::MatMul_{m}"), HIDDEN, HIDDEN as i64)?,
                attn_bias: get_floats(&ts, &format!("{p}attention.output.dense.bias"), HIDDEN as i64)?,
                ln1w: get_floats(&ts, &format!("{p}attention.output.LayerNorm.weight"), HIDDEN as i64)?,
                ln1b: get_floats(&ts, &format!("{p}attention.output.LayerNorm.bias"), HIDDEN as i64)?,
                up: QMat::from_quantized(&ts, &format!("onnx::MatMul_{}", m + 1), HIDDEN, INTER as i64)?,
                up_bias: get_floats(&ts, &format!("{p}intermediate.dense.bias"), INTER as i64)?,
                smooth: get_floats(&ts, &format!("r15_smooth_inv_s_{i}"), INTER as i64)?,
                down: QMat::from_quantized(&ts, &format!("onnx::MatMul_{}", m + 2), INTER, HIDDEN as i64)?,
                down_bias: get_floats(&ts, &format!("{p}output.dense.bias"), HIDDEN as i64)?,
                ln2w: get_floats(&ts, &format!("{p}output.LayerNorm.weight"), HIDDEN as i64)?,
                ln2b: get_floats(&ts, &format!("{p}output.LayerNorm.bias"), HIDDEN as i64)?,
            });
        }
        let cls = QMat::from_quantized(&ts, "onnx::MatMul_1478", HIDDEN, -1)?;
        let labels = cls.n;
        if labels != LABELS.len() {
            return Err(format!("model: {labels} labels, not {}", LABELS.len()));
        }
        let cls_bias = get_floats(&ts, "inner.classifier.bias", labels as i64)?;
        Ok(Self {
            word,
            word_scale,
            word_zp,
            pos,
            typ,
            pos_ids,
            emb_ln_w,
            emb_ln_b,
            layers,
            cls,
            cls_bias,
            labels,
        })
    }

    fn embed(&self, ids: &[usize]) -> Vec<f32> {
        let n = ids.len();
        let mut x = vec![0f32; n * HIDDEN];
        for (t, &id) in ids.iter().enumerate() {
            let row = &mut x[t * HIDDEN..t * HIDDEN + HIDDEN];
            let w = &self.word[id * HIDDEN..id * HIDDEN + HIDDEN];
            let p = &self.pos[(self.pos_ids[t] as usize) * HIDDEN..];
            for i in 0..HIDDEN {
                row[i] = ((w[i] as i32 - self.word_zp[i]) as f32 * self.word_scale[i] + self.typ[i]) + p[i];
            }
        }
        layer_norm(&mut x, n, &self.emb_ln_w, &self.emb_ln_b);
        x
    }

    fn hidden(&self, mut x: Vec<f32>, n: usize) -> Vec<f32> {
        for l in &self.layers {
            let mut qkv = l.qkv.matmul(&x);
            for t in 0..n {
                let row = &mut qkv[t * 3 * HIDDEN..t * 3 * HIDDEN + 3 * HIDDEN];
                for i in 0..3 * HIDDEN {
                    row[i] += l.qkv_bias[i];
                }
            }
            let ctx = attention(&qkv, n);
            let mut a = l.attn_out.matmul(&ctx);
            skip_norm(&mut a, &x, n, &l.attn_bias, &l.ln1w, &l.ln1b);
            x = a;
            let mut h = l.up.matmul(&x);
            for t in 0..n {
                gelu_row(&mut h[t * INTER..t * INTER + INTER], &l.up_bias, &l.smooth);
            }
            let mut o = l.down.matmul(&h);
            skip_norm(&mut o, &x, n, &l.down_bias, &l.ln2w, &l.ln2b);
            x = o;
        }
        x
    }

    fn logits(&self, ids: &[usize]) -> Vec<f32> {
        let n = ids.len();
        let x = self.embed(ids);
        let x = self.hidden(x, n);
        let mut out = self.cls.matmul(&x);
        for t in 0..n {
            let row = &mut out[t * self.labels..t * self.labels + self.labels];
            for i in 0..self.labels {
                row[i] += self.cls_bias[i];
            }
        }
        out
    }
}

/* ── 数学内核（kernel.go 的移植） ──────────────────────────────────── */

fn dot_u8_i8(a: &[u8], b: &[i8]) -> i32 {
    #[cfg(target_arch = "x86_64")]
    {
        if avx2_available() {
            // SAFETY: 运行时已确认 AVX2，长度在函数内自行处理。
            return unsafe { dot_u8_i8_avx2(a, b) };
        }
    }
    let n = a.len().min(b.len());
    let mut s = [0i32; 8];
    let mut i = 0usize;
    while i + 8 <= n {
        for j in 0..8 {
            s[j] += a[i + j] as i32 * b[i + j] as i32;
        }
        i += 8;
    }
    let mut total: i32 = s.iter().sum();
    while i < n {
        total += a[i] as i32 * b[i] as i32;
        i += 1;
    }
    total
}

#[cfg(target_arch = "x86_64")]
fn avx2_available() -> bool {
    static AVX2: OnceLock<bool> = OnceLock::new();
    *AVX2.get_or_init(|| std::arch::is_x86_feature_detected!("avx2"))
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn dot_u8_i8_avx2(a: &[u8], b: &[i8]) -> i32 {
    use std::arch::x86_64::*;
    let n = a.len().min(b.len());
    let mut i = 0usize;
    let mut acc = _mm256_setzero_si256();
    let ones = _mm256_set1_epi16(1);
    while i + 16 <= n {
        let av = _mm_loadu_si128(a.as_ptr().add(i) as *const __m128i);
        let bv = _mm_loadu_si128(b.as_ptr().add(i) as *const __m128i);
        let a16 = _mm256_cvtepu8_epi16(av);
        let b16 = _mm256_cvtepi8_epi16(bv);
        let prod = _mm256_mullo_epi16(a16, b16);
        let pairs = _mm256_madd_epi16(prod, ones);
        acc = _mm256_add_epi32(acc, pairs);
        i += 16;
    }
    let mut tmp = [0i32; 8];
    _mm256_storeu_si256(tmp.as_mut_ptr() as *mut __m256i, acc);
    let mut total: i32 = tmp.iter().sum();
    while i < n {
        total += a[i] as i32 * b[i] as i32;
        i += 1;
    }
    total
}

fn quant(x: &[f32]) -> (Vec<u8>, f32, i32) {
    let mut lo = 0f32;
    let mut hi = 0f32;
    for &v in x {
        if v < lo {
            lo = v;
        } else if v > hi {
            hi = v;
        } else if v.is_nan() {
            return (vec![0u8; x.len()], f32::NAN, 0);
        }
    }
    let mut scale = 1f32;
    if hi != lo {
        scale = (hi - lo) / 255.0;
    }
    let zn = (0.0f32 - lo / scale).clamp(0.0, 255.0) as f64;
    let zp = zn.round_ties_even() as i32;
    let q = x
        .iter()
        .map(|&v| {
            let r = ((v / scale) as f64).round_ties_even() as i32 + zp;
            r.clamp(0, 255) as u8
        })
        .collect();
    (q, scale, zp)
}

fn layer_norm(x: &mut [f32], rows: usize, w: &[f32], b: &[f32]) {
    for r in 0..rows {
        let row = &mut x[r * HIDDEN..r * HIDDEN + HIDDEN];
        let mut mean = 0f32;
        for &v in row.iter() {
            mean += v;
        }
        mean /= HIDDEN as f32;
        let mut vr = 0f32;
        for &v in row.iter() {
            let d = v - mean;
            vr += d * d;
        }
        vr /= HIDDEN as f32;
        let inv = (1.0 / (vr as f64 + 1e-12).sqrt()) as f32;
        for i in 0..HIDDEN {
            row[i] = (row[i] - mean) * inv * w[i] + b[i];
        }
    }
}

fn skip_norm(out: &mut [f32], skip: &[f32], rows: usize, bias: &[f32], w: &[f32], b: &[f32]) {
    for r in 0..rows {
        let o = &mut out[r * HIDDEN..r * HIDDEN + HIDDEN];
        let s = &skip[r * HIDDEN..r * HIDDEN + HIDDEN];
        for i in 0..HIDDEN {
            o[i] = o[i] + s[i] + bias[i];
        }
    }
    layer_norm(out, rows, w, b);
}

fn max_of(p: &[f32]) -> f32 {
    let mut mx = f32::NEG_INFINITY;
    for &s in p {
        if s > mx {
            mx = s;
        } else if s.is_nan() {
            return s;
        }
    }
    mx
}

#[allow(clippy::approx_constant)]
fn expf(x: f32) -> f32 {
    if x < -87.3 {
        return 0.0;
    }
    if x > 88.7 {
        return f32::INFINITY;
    }
    let n = ((x as f64 * 1.442_695_040_888_963_4 + 0.5).floor()) as f32;
    let mut x = x - n * 0.693_359_4;
    x -= n * -2.121_944_4e-4;
    let z = x * x;
    let y = ((((1.987_569_1e-4 * x + 1.398_199_9e-3) * x + 8.333_452e-3) * x
        + 4.166_579_6e-2)
        * x
        + 1.666_666_6e-1)
        * x
        + 5e-1;
    let y = y * z + x + 1.0;
    f32::from_bits(y.to_bits().wrapping_add((n as i32 as u32) << 23))
}

fn gelu(x: f32) -> f32 {
    let z = x * 0.707_106_77;
    let a = z.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * a);
    let mut e = 1.0
        - (((((1.061_405_4 * t - 1.453_152_1) * t) + 1.421_413_8) * t - 0.284_496_72) * t
            + 0.254_829_6)
            * t
            * expf(-a * a);
    if z < 0.0 {
        e = -e;
    }
    0.5 * x * (1.0 + e)
}

fn gelu_row(row: &mut [f32], bias: &[f32], smooth: &[f32]) {
    for i in 0..row.len() {
        row[i] = gelu(row[i] + bias[i]) * smooth[i];
    }
}

fn attention(qkv: &[f32], n: usize) -> Vec<f32> {
    const D: usize = HIDDEN / HEADS;
    let scale = (1.0 / (D as f64).sqrt()) as f32;
    let mut ctx = vec![0f32; n * HIDDEN];
    let np = (n + 15) & !15;
    let mut q = vec![0f32; HEADS * n * D];
    let mut kt = vec![0f32; HEADS * D * np];
    let mut v = vec![0f32; HEADS * n * D];
    for t in 0..n {
        let row = &qkv[t * 3 * HIDDEN..t * 3 * HIDDEN + 3 * HIDDEN];
        for h in 0..HEADS {
            let o = (h * n + t) * D;
            q[o..o + D].copy_from_slice(&row[h * D..h * D + D]);
            v[o..o + D].copy_from_slice(&row[2 * HIDDEN + h * D..2 * HIDDEN + h * D + D]);
            for i in 0..D {
                kt[(h * D + i) * np + t] = row[HIDDEN + h * D + i];
            }
        }
    }
    for h in 0..HEADS {
        for t in 0..n {
            let mut qs = [0f32; D];
            let qrow = &q[(h * n + t) * D..(h * n + t) * D + D];
            for i in 0..D {
                qs[i] = qrow[i] * scale;
            }
            let kth = &kt[h * D * np..(h + 1) * D * np];
            let mut p = vec![0f32; np];
            for i in 0..D {
                let w = qs[i];
                let krow = &kth[i * np..i * np + np];
                for u in 0..np {
                    p[u] += w * krow[u];
                }
            }
            let ps = &mut p[..n];
            let mx = max_of(ps);
            for x in ps.iter_mut() {
                *x = expf(*x - mx);
            }
            let sum: f32 = ps.iter().sum();
            let inv = 1.0 / sum;
            for x in ps.iter_mut() {
                *x *= inv;
            }
            let vh = &v[h * n * D..(h + 1) * n * D];
            let mut c = [0f32; D];
            for u in 0..n {
                let w = ps[u];
                for i in 0..D {
                    c[i] += w * vh[u * D + i];
                }
            }
            ctx[t * HIDDEN + h * D..t * HIDDEN + h * D + D].copy_from_slice(&c);
        }
    }
    ctx
}

/* ── 模型与窗口解码（guard.go 的移植） ─────────────────────────────── */

struct GuardModel {
    tok: Tokenizer,
    net: Net,
}

impl GuardModel {
    fn load(dir: &Path) -> Result<Self, String> {
        let tok = Tokenizer::load(&dir.join("tokenizer.json")).map_err(|e| format!("tokenizer: {e}"))?;
        let net = Net::load(&dir.join("model_int8.onnx")).map_err(|e| format!("model: {e}"))?;
        Ok(Self { tok, net })
    }

    fn find(&self, text: &str) -> Vec<ModelSpan> {
        let toks = self.tok.encode(text);
        let n = toks.len();
        if n == 0 {
            return Vec::new();
        }
        let mut starts = Vec::new();
        let mut start = 0usize;
        loop {
            starts.push(start);
            if start + WINDOW >= n {
                break;
            }
            start += WINDOW - OVERLAP;
        }
        let mut lgs: Vec<Vec<f32>> = Vec::with_capacity(starts.len());
        for &st in &starts {
            let end = (st + WINDOW).min(n);
            let mut ids = Vec::with_capacity(end - st + 2);
            ids.push(0usize); // <s>
            for t in &toks[st..end] {
                ids.push(t.id as usize);
            }
            ids.push(2usize); // </s>
            lgs.push(self.net.logits(&ids));
        }
        let k = LABELS.len();
        let mut lab = vec![0usize; n];
        let mut prob = vec![0f64; n];
        let mut margin = vec![-1i32; n];
        for (w, &st) in starts.iter().enumerate() {
            let end = (st + WINDOW).min(n);
            let lg = &lgs[w];
            for i in 0..(end - st) {
                let j = st + i;
                let mg = i.min(end - st - 1 - i) as i32;
                if mg <= margin[j] {
                    continue;
                }
                let row = &lg[(i + 1) * k..(i + 2) * k];
                let mut best = 0usize;
                let mut mx = row[0];
                for (c, &v) in row.iter().enumerate() {
                    if v > mx {
                        best = c;
                        mx = v;
                    }
                }
                let mut sum = 0f64;
                for &v in row {
                    sum += ((v - mx) as f64).exp();
                }
                margin[j] = mg;
                lab[j] = best;
                prob[j] = 1.0 / sum;
            }
        }
        decode(&toks, &lab, &prob)
    }
}

fn decode(toks: &[Token], lab: &[usize], prob: &[f64]) -> Vec<ModelSpan> {
    let mut spans: Vec<ModelSpan> = Vec::new();
    let mut cur: Option<usize> = None;
    for (j, t) in toks.iter().enumerate() {
        if t.start == t.end {
            continue;
        }
        let tag = LABELS[lab[j]];
        if tag == "O" {
            cur = None;
            continue;
        }
        let kind = &tag[2..];
        let is_b = tag.as_bytes()[0] == b'B';
        if is_b || cur.is_none() || spans[cur.unwrap()].label != kind {
            spans.push(ModelSpan {
                start: t.start,
                end: t.end,
                label: kind.to_string(),
                score: prob[j],
            });
            cur = Some(spans.len() - 1);
            continue;
        }
        let c = cur.unwrap();
        spans[c].end = t.end;
        spans[c].score = spans[c].score.min(prob[j]);
    }
    spans.into_iter().filter(|s| s.score >= FLOOR).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_model_files_pinned_like_magpie() {
        assert_eq!(GUARD_FILES.len(), 3);
        assert_eq!(GUARD_REV.len(), 40);
        assert_eq!(GUARD_FILES[1].1, 37_124_608);
        assert_eq!(&GUARD_REV[..12], "7216b6a3b897");
    }

    #[test]
    fn live_guard_find_probe() {
        let Ok(dir) = std::env::var("BUDDY_SWITCH_GUARD_DIR") else {
            return;
        };
        let m = GuardModel::load(Path::new(&dir)).expect("load guard model");
        let spans = m.find("my email is alice@acme.org and key sk-abcdefghijklmnopqrstuvwx");
        eprintln!("guard spans: {spans:?}");
        assert!(spans.iter().any(|s| s.label == "private_email" || s.label == "email"));
        for text in [
            "Please send the contract to John Smith at 42 Wallaby Way, Sydney.",
            "Tell Anna Kowalska that her password is correct-horse-battery for the wifi.",
            "Call me on +1 415 555 0132, my name is Michael Brown.",
            "The server address is 10.20.30.40 and customer is Zhang Wei.",
        ] {
            let spans = m.find(text);
            eprintln!("TEXT: {text}\n  => {spans:?}");
        }
    }

    #[test]
    fn live_guard_masks_email_and_secret_through_engine() {
        let Ok(dir) = std::env::var("BUDDY_SWITCH_GUARD_DIR") else {
            return;
        };
        let _ = dir;
        let opts = crate::privacy_mask::MaskOptions {
            local_model: true,
            ..crate::privacy_mask::MaskOptions::mask_mode(crate::privacy_mask::Action::Mask)
        };
        let r = crate::privacy_mask::mask(
            "Please send the contract to John Smith at 42 Wallaby Way, Sydney.",
            &opts,
        );
        eprintln!("engine local model: text={} hits={:?}", r.text, r.hits);
        assert!(r.hits.iter().any(|h| h.kind == "PERSON" && h.by == "model"));
        assert!(r.hits.iter().any(|h| h.kind == "ADDRESS" && h.by == "model"));
        let back = crate::privacy_mask::restore(&r.text);
        assert!(back.contains("John Smith"));
        assert!(back.contains("42 Wallaby Way"));
        // 模型关闭时同一句不应被遮（证明命中确实来自本地模型）。
        let off = crate::privacy_mask::MaskOptions::mask_mode(crate::privacy_mask::Action::Mask);
        let plain = crate::privacy_mask::mask("Please send the contract to John Smith at 42 Wallaby Way, Sydney.", &off);
        assert!(plain.hits.iter().all(|h| h.by != "model"));
        assert!(plain.text.contains("John Smith"));
    }
}
