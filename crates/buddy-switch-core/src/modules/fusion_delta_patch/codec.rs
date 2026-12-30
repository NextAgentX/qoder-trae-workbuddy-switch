//! RFC 8878 zstd raw-dictionary（`--patch-from`）差分帧编解码。
//!
//! 解码：`ruzstd` `FrameDecoder`，上游 zstd `WithDecoderDictRaw(0, base)` 的等价姿势——
//! 先用模板字节构造合法 `Dictionary`，再把 `dict_content` 改成源文件 `base`、
//! `offset_hist` 重置为 `[1, 4, 8]`；帧头省略 `Dictionary_ID` 时用
//! `init` + `force_dict` 显式注入字典（不经过会二次 `init` 的 `StreamingDecoder`）。
//!
//! 编码：真实 LZ77（源文件 `base` 字典 + 已发射目标历史自引用），序列按
//! `(ll_code, of_code, ml_code)` 相同分组打包成标准 compressed block；超长纯字面量
//! 间隙拆成多个 `num_sequences = 0` 的独立 compressed literal block，每块解压字节数
//! 与字面量字节数都低于 RFC 128 KiB 块上限。
//!
//! 上游锚点：`internal/update/delta/delta.go`（`MaxWindow`、`Apply`、`Tree`）、
//! `internal/update/patch.go`（`patchTo` 流式写盘 + 哈希不符删产物）。

use ruzstd::decoding::{Dictionary, FrameDecoder, StreamingDecoder};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Cursor, Read};

use super::error::DeltaError;

/// 补丁帧允许的最大回溯窗口（上游 `delta.MaxWindow = 1 << 30`，1 GiB）。
pub const MAX_WINDOW: u32 = 1 << 30;

/// 解码输出字节硬顶默认值：2 GiB（防恶意补丁解压炸弹撑爆内存；CI / 调用方可按
/// 清单预期大小 + 容差收紧）。
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 2 * 1024 * 1024 * 1024;

/// 单个 zstd 块解压后字节数预算（小于 RFC 128 KiB 块上限，留序列/字面量头余量）。
const BLOCK_OUT_BUDGET: u32 = 110_000;

/// 单个块内原始字面量字节预算（同上，低于 128 KiB）。
const BLOCK_LIT_BUDGET: usize = 110_000;

/// 自匹配扫描的最长 match 长度上限。
const MAX_MATCH_LEN: usize = 60_000;

/// 能被接受的最短 match 长度。
const MIN_MATCH_LEN: usize = 8;

/// 补丁字典内固定使用的 Dictionary_ID（帧头可省略；`force_dict` 显式注入）。
const PATCH_DICT_ID: u32 = 1;

// ---------------------------------------------------------------------------
// 共享哈希工具
// ---------------------------------------------------------------------------

/// 计算字节的 SHA-256，返回小写 hex 字符串。
pub fn sha256_hex(bytes: &[u8]) -> String {
    let h = Sha256::digest(bytes);
    h.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------
// 序列编码表（RFC 8878 literal-length / match-length 码表，与上游 zstd 一致）
// ---------------------------------------------------------------------------

const LL_TABLE: [(u32, u8); 36] = [
    (0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (5, 0), (6, 0), (7, 0),
    (8, 0), (9, 0), (10, 0), (11, 0), (12, 0), (13, 0), (14, 0), (15, 0),
    (16, 1), (18, 1), (20, 1), (22, 1), (24, 2), (28, 2), (32, 3), (40, 3),
    (48, 4), (64, 6), (128, 7), (256, 8), (512, 9), (1024, 10), (2048, 11),
    (4096, 12), (8192, 13), (16384, 14), (32768, 15), (65536, 16),
];

const ML_TABLE: [(u32, u8); 53] = [
    (3, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 0), (9, 0), (10, 0),
    (11, 0), (12, 0), (13, 0), (14, 0), (15, 0), (16, 0), (17, 0), (18, 0),
    (19, 0), (20, 0), (21, 0), (22, 0), (23, 0), (24, 0), (25, 0), (26, 0),
    (27, 0), (28, 0), (29, 0), (30, 0), (31, 0), (32, 0), (33, 0), (34, 0),
    (35, 1), (37, 1), (39, 1), (41, 1), (43, 2), (47, 2), (51, 3), (59, 3),
    (67, 4), (83, 4), (99, 5), (131, 7), (259, 8), (515, 9), (1027, 10),
    (2051, 11), (4099, 12), (8195, 13), (16387, 14), (32771, 15), (65539, 16),
];

fn code_for_ll(ll: u32) -> Result<(u8, u32, u8), String> {
    for c in (0..LL_TABLE.len()).rev() {
        let (base, bits) = LL_TABLE[c];
        if ll >= base && (ll - base) < (1u32 << bits) {
            return Ok((c as u8, ll - base, bits));
        }
    }
    Err(format!("literal length out of range: {ll}"))
}

fn code_for_ml(ml: u32) -> Result<(u8, u32, u8), String> {
    if ml < 3 {
        return Err(format!("match length too small: {ml}"));
    }
    for c in (0..ML_TABLE.len()).rev() {
        let (base, bits) = ML_TABLE[c];
        if ml >= base && (ml - base) < (1u32 << bits) {
            return Ok((c as u8, ml - base, bits));
        }
    }
    Err(format!("match length out of range: {ml}"))
}

fn push_msb_bits(out: &mut Vec<bool>, value: u32, bits: u8) {
    for i in (0..bits).rev() {
        out.push(((value >> i) & 1) != 0);
    }
}

/// 序列载荷反转位流：停止标记 `1` + 载荷，按字节翻转序输出（RFC 8878）。
fn build_reverse_bitstream(payload: &[bool]) -> Vec<u8> {
    let total_with_marker = 1 + payload.len();
    let pad_len = (8 - (total_with_marker % 8)) % 8;
    let mut bits: Vec<bool> = Vec::with_capacity(total_with_marker + pad_len);
    bits.resize(pad_len, false);
    bits.push(true);
    bits.extend_from_slice(payload);
    let mut chunks = Vec::with_capacity(bits.len() / 8);
    for chunk in bits.chunks(8) {
        let mut b = 0u8;
        for &bit in chunk {
            b = (b << 1) | u8::from(bit);
        }
        chunks.push(b);
    }
    chunks.reverse();
    chunks
}

/// 原始字面量段头（未压缩 literals）。
fn encode_raw_literals_header(lit_len: usize, out: &mut Vec<u8>) -> Result<(), String> {
    if lit_len < 32 {
        out.push((lit_len << 3) as u8);
    } else if lit_len < 4096 {
        out.push((((lit_len & 0xF) << 4) | 0x04) as u8);
        out.push((lit_len >> 4) as u8);
    } else if lit_len < (1 << 20) {
        out.push((((lit_len & 0xF) << 4) | 0x0C) as u8);
        out.push(((lit_len >> 4) & 0xFF) as u8);
        out.push(((lit_len >> 12) & 0xFF) as u8);
    } else {
        return Err(format!("literals too long: {lit_len}"));
    }
    Ok(())
}

/// 打包一个 zstd 块头（块类型 2 = compressed）。
fn wrap_block(payload: &[u8], is_last: bool) -> Result<Vec<u8>, String> {
    if payload.len() > 131_071 {
        return Err(format!("block payload too large: {}", payload.len()));
    }
    let header_val = ((payload.len() as u32) << 3) | (2 << 1) | u32::from(is_last);
    Ok(vec![
        (header_val & 0xFF) as u8,
        ((header_val >> 8) & 0xFF) as u8,
        ((header_val >> 16) & 0xFF) as u8,
    ])
    .map(|mut h| {
        h.extend_from_slice(payload);
        h
    })
}

/// 一个压缩块内的序列。
#[derive(Clone)]
struct Seq {
    ll: u32,
    ml: u32,
    of_value: u32,
}

/// 打包一个 compressed block：同组序列共享 RLE 编码（ll / of / ml 各一个码），
/// 字面量从 `target` 的 `cursor_pos` 起按各序列 `ll` 切片。
fn build_group_block(
    target: &[u8],
    cursor_pos: &mut usize,
    seqs: &[Seq],
    is_last: bool,
) -> Result<(Vec<u8>, u32), String> {
    if seqs.is_empty() || seqs.len() > 64 {
        return Err("group size must be 1..=64".into());
    }
    let (ll_code, _, _) = code_for_ll(seqs[0].ll)?;
    let (ml_code, _, _) = code_for_ml(seqs[0].ml)?;
    let of_code = (31 - seqs[0].of_value.leading_zeros()) as u8;

    let mut literals = Vec::new();
    let mut total_out = 0u32;
    let mut payload_bits: Vec<bool> = Vec::new();

    for s in seqs {
        if s.ll > BLOCK_LIT_BUDGET as u32 || s.ml > MAX_MATCH_LEN as u32 {
            return Err("single sequence too long for block budget".into());
        }
        let end = *cursor_pos + s.ll as usize;
        if end > target.len() {
            return Err("sequence literals exceed target".into());
        }
        literals.extend_from_slice(&target[*cursor_pos..end]);
        *cursor_pos = end + s.ml as usize;
        total_out += s.ll + s.ml;

        let (_, ll_add, ll_bits) = code_for_ll(s.ll)?;
        let (_, ml_add, ml_bits) = code_for_ml(s.ml)?;
        let obits = s.of_value - (1u32 << of_code);
        push_msb_bits(&mut payload_bits, obits, of_code);
        push_msb_bits(&mut payload_bits, ml_add, ml_bits);
        push_msb_bits(&mut payload_bits, ll_add, ll_bits);
    }
    if total_out > BLOCK_OUT_BUDGET {
        return Err(format!("block decompressed size budget exceeded: {total_out}"));
    }
    if literals.len() > BLOCK_LIT_BUDGET {
        return Err(format!("block literals budget exceeded: {}", literals.len()));
    }

    let mut payload = Vec::with_capacity(literals.len() + payload_bits.len() / 8 + 16);
    encode_raw_literals_header(literals.len(), &mut payload)?;
    payload.extend_from_slice(&literals);

    payload.push(seqs.len() as u8);
    payload.push(0x54); // LL=RLE, OF=RLE, ML=RLE
    payload.push(ll_code);
    payload.push(of_code);
    payload.push(ml_code);
    payload.extend_from_slice(&build_reverse_bitstream(&payload_bits));

    Ok((wrap_block(&payload, is_last)?, total_out))
}

/// 打包一个纯字面量 compressed block（`num_sequences = 0`）。
fn build_literal_block(lits: &[u8], is_last: bool) -> Result<Vec<u8>, String> {
    let mut payload = Vec::with_capacity(lits.len() + 4);
    encode_raw_literals_header(lits.len(), &mut payload)?;
    payload.extend_from_slice(lits);
    payload.push(0); // num_sequences = 0
    wrap_block(&payload, is_last)
}

// ---------------------------------------------------------------------------
// 解码
// ---------------------------------------------------------------------------

/// 用 `base` 作为原始字典构造 `FrameDecoder`（模板字典 + 覆盖 `dict_content` /
/// `offset_hist`），窗口上限 [`MAX_WINDOW`]。
fn make_raw_dict_decoder(base: &[u8], dict_id: u32) -> Result<FrameDecoder, String> {
    let mut raw = Vec::new();
    // 字典模板：magic + dict_id u32 LE
    raw.extend_from_slice(&[0x37, 0xA4, 0x30, 0xEC]);
    raw.extend_from_slice(&dict_id.to_le_bytes());
    // Huffman RLE 权重 2 字节（1 个显式权重 = 1，隐式第二权重 = 1）
    raw.extend_from_slice(&[0x80, 0x10]);
    // 3 个 FSE NCount 表各 2 字节（offsets / match_lengths / literal_lengths）
    for _ in 0..3 {
        raw.extend_from_slice(&[0xF0, 0x03]);
    }
    // 初始 rep 偏移 1, 4, 8
    raw.extend_from_slice(&1u32.to_le_bytes());
    raw.extend_from_slice(&4u32.to_le_bytes());
    raw.extend_from_slice(&8u32.to_le_bytes());
    raw.extend_from_slice(base);

    let mut d = Dictionary::decode_dict(&raw).map_err(|e| format!("decode_dict err: {e:?}"))?;
    d.dict_content = base.to_vec();
    d.offset_hist = [1, 4, 8];

    let mut dec = FrameDecoder::new();
    dec.set_max_window_size(MAX_WINDOW as u64);
    dec.add_dict(d).map_err(|e| format!("add_dict err: {e:?}"))?;
    Ok(dec)
}

/// 把 `patch` 差分帧应用到 `base` 上，返回解码后的目标字节。
///
/// `max_output_bytes` 为解压输出硬顶；解码失败（损坏帧 / 截断 / 字典不匹配 / 超预算）
/// 一律返回 `Err`，调用方不得把部分输出当作产物（对齐上游 `patchTo` 失败删产物）。
pub fn apply_patch(
    base: &[u8],
    patch: &[u8],
    max_output_bytes: usize,
) -> Result<Vec<u8>, String> {
    let mut dec = make_raw_dict_decoder(base, PATCH_DICT_ID)?;
    let mut src = Cursor::new(patch);
    // init 读取帧头（帧头带 dictID 会自动匹配字典；省略 dictID 也不报错）
    dec.init(&mut src).map_err(|e| format!("frame init err: {e:?}"))?;
    // 紧接着强制注入原始字典，不要再走 new_with_decoder（会二次 init 冲掉 force_dict）
    dec.force_dict(PATCH_DICT_ID).map_err(|e| format!("force_dict err: {e:?}"))?;

    let mut out = Vec::new();
    let mut buf = vec![0u8; 8192];
    loop {
        dec
            .decode_blocks(&mut src, ruzstd::decoding::BlockDecodingStrategy::UptoBytes(256 * 1024))
            .map_err(|e| format!("decode_blocks err: {e:?}"))?;
        loop {
            let n = Read::read(&mut dec, &mut buf).map_err(|e| format!("read err: {e}"))?;
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n]);
            if out.len() > max_output_bytes {
                return Err(format!(
                    "decompressed output exceeds budget: {} > {max_output_bytes}",
                    out.len()
                ));
            }
        }
        if dec.is_finished() {
            break;
        }
    }
    Ok(out)
}

/// 解码一个普通（无字典）zstd 帧，校验不是私有格式；用于自检与兼容回归。
pub fn decode_plain_frame(frame: &[u8], max_output_bytes: usize) -> Result<Vec<u8>, String> {
    let mut sd = StreamingDecoder::new(Cursor::new(frame)).map_err(|e| format!("new decoder: {e:?}"))?;
    let mut out = Vec::new();
    let mut buf = vec![0u8; 8192];
    loop {
        let n = Read::read(&mut sd, &mut buf).map_err(|e| format!("read err: {e}"))?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
        if out.len() > max_output_bytes {
            return Err(format!(
                "decompressed output exceeds budget: {} > {max_output_bytes}",
                out.len()
            ));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 编码
// ---------------------------------------------------------------------------

/// 贪心 LZ77：在 `base` 字典与已发射目标历史里找最长 match。
fn lz77_seqs(base: &[u8], target: &[u8]) -> Vec<Seq> {
    let mut index: HashMap<u32, Vec<u32>> = HashMap::new();
    let hash4 = |b: &[u8]| -> u32 { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) };

    if base.len() >= 4 {
        for i in (0..base.len() - 3).step_by(2) {
            index.entry(hash4(&base[i..i + 4])).or_default().push(i as u32);
        }
    }

    struct RawMatch {
        start: usize,
        ml: usize,
        mpos: usize,
        from_base: bool,
    }
    let mut matches: Vec<RawMatch> = Vec::new();
    let mut pos = 0usize;
    let mut target_index: HashMap<u32, Vec<u32>> = HashMap::new();

    while pos + 4 <= target.len() {
        let key = hash4(&target[pos..pos + 4]);
        let mut best_ml = 0usize;
        let mut best_mpos = 0usize;
        let mut best_base = false;

        // 1) 字典候选（base）
        if let Some(cands) = index.get(&key) {
            for &c in cands.iter().rev().take(32) {
                let m = c as usize;
                let limit = (target.len() - pos).min(base.len() - m).min(MAX_MATCH_LEN);
                if limit <= best_ml {
                    continue;
                }
                let mut l = 0usize;
                while l < limit && base[m + l] == target[pos + l] {
                    l += 1;
                }
                if l > best_ml {
                    best_ml = l;
                    best_mpos = m;
                    best_base = true;
                }
            }
        }

        // 2) 已发射目标历史自引用（非重叠，距离 >= 3；步长 4，候选上限 32）
        if let Some(cands) = target_index.get(&key) {
            for &c in cands.iter().rev().take(32) {
                let m = c as usize;
                let d = pos - m;
                if d < 3 {
                    continue;
                }
                let limit = (target.len() - pos).min(d).min(MAX_MATCH_LEN);
                if limit <= best_ml {
                    continue;
                }
                let mut l = 0usize;
                while l < limit && target[m + l] == target[pos + l] {
                    l += 1;
                }
                if l > best_ml {
                    best_ml = l;
                    best_mpos = m;
                    best_base = false;
                }
            }
        }

        if best_ml >= MIN_MATCH_LEN {
            matches.push(RawMatch {
                start: pos,
                ml: best_ml,
                mpos: best_mpos,
                from_base: best_base,
            });
            for i in (pos..pos + best_ml).step_by(4) {
                if i + 4 <= target.len() {
                    target_index
                        .entry(hash4(&target[i..i + 4]))
                        .or_default()
                        .push(i as u32);
                }
            }
            pos += best_ml;
        } else {
            if pos + 4 <= target.len() {
                target_index
                    .entry(hash4(&target[pos..pos + 4]))
                    .or_default()
                    .push(pos as u32);
            }
            pos += 1;
        }
    }

    // 转换为序列：ll = 距上一条序列结束的字面量间隙。
    let mut seqs: Vec<Seq> = Vec::new();
    let mut cursor = 0usize;
    for m in &matches {
        if m.start < cursor {
            continue;
        }
        let ll = m.start - cursor;
        let distance = if m.from_base {
            (m.start as isize - (m.mpos as isize - base.len() as isize)) as u32
        } else {
            (m.start - m.mpos) as u32
        };
        if distance == 0 {
            cursor = m.start + m.ml;
            continue;
        }
        seqs.push(Seq {
            ll: ll as u32,
            ml: m.ml as u32,
            of_value: distance + 3,
        });
        cursor = m.start + m.ml;
    }
    seqs
}

/// 以 `base` 为原始字典生成 `target` 的差分补丁帧。
///
/// 输入字节不变；返回标准 RFC 8878 zstd 帧（可被 [`apply_patch`] 还原）。
pub fn create_patch_from(base: &[u8], target: &[u8]) -> Result<Vec<u8>, String> {
    let seqs = lz77_seqs(base, target);

    // 窗口描述符：从 10 开始随目标长度增长，封顶 22（4 MiB），远小于 1 GiB MaxWindow。
    let mut window_log = 10u32;
    while window_log < 22 && (1usize << window_log) < target.len().max(65_536) {
        window_log += 1;
    }
    let exponent = window_log - 10;

    let mut out = Vec::new();
    // Frame header：magic + FHD + Window_Descriptor + Dictionary_ID + FCS
    out.extend_from_slice(&[0x28, 0xB5, 0x2F, 0xFD, 0x81, (exponent << 3) as u8, PATCH_DICT_ID as u8]);
    out.extend_from_slice(&(target.len() as u32).to_le_bytes());

    // 按相同码值分组；块预算内最多 64 条序列。
    let mut groups: Vec<Vec<Seq>> = Vec::new();
    let mut i = 0usize;
    while i < seqs.len() {
        let k0 = seqs[i].clone();
        let (lc0, _, _) = code_for_ll(k0.ll)?;
        let (mc0, _, _) = code_for_ml(k0.ml)?;
        let oc0 = 31 - k0.of_value.leading_zeros();
        let mut g = Vec::new();
        let mut total_out = 0u32;
        while i < seqs.len() && g.len() < 64 {
            let s = seqs[i].clone();
            let (lc, _, _) = code_for_ll(s.ll)?;
            let (mc, _, _) = code_for_ml(s.ml)?;
            let oc = 31 - s.of_value.leading_zeros();
            if lc != lc0 || mc != mc0 || oc != oc0 {
                break;
            }
            if total_out + s.ll + s.ml > BLOCK_OUT_BUDGET || s.ll > BLOCK_LIT_BUDGET as u32 {
                break;
            }
            total_out += s.ll + s.ml;
            g.push(s);
            i += 1;
        }
        if g.is_empty() {
            g.push(seqs[i].clone());
            i += 1;
        }
        groups.push(g);
    }

    let mut cursor_pos = 0usize;
    for g in groups.iter() {
        // 超长纯字面量间隙：先把超出单块字面量预算的部分拆成 num_sequences=0 块。
        let mut group = g.clone();
        while group[0].ll > BLOCK_LIT_BUDGET as u32 {
            let excess = group[0].ll - BLOCK_LIT_BUDGET as u32;
            let lit = &target[cursor_pos..cursor_pos + excess as usize];
            out.extend_from_slice(&build_literal_block(lit, false)?);
            cursor_pos += excess as usize;
            group[0].ll = BLOCK_LIT_BUDGET as u32;
        }
        let (blk, _) = build_group_block(target, &mut cursor_pos, &group, false)?;
        out.extend_from_slice(&blk);
    }

    // 末尾剩余字面量（或空字面量尾块）关闭帧。
    let trailing = if cursor_pos <= target.len() {
        &target[cursor_pos..]
    } else {
        &[][..]
    };
    out.extend_from_slice(&build_literal_block(trailing, true)?);
    Ok(out)
}

/// 便捷解码：把补丁应用到 `base` 后比对目标 SHA-256，返回解码字节与目标哈希。
pub fn apply_patch_checked(
    base: &[u8],
    patch: &[u8],
    expected_target_sha256: &str,
    max_output_bytes: usize,
) -> Result<Vec<u8>, DeltaError> {
    let decoded = apply_patch(base, patch, max_output_bytes).map_err(DeltaError::codec)?;
    let got = sha256_hex(&decoded);
    if !got.eq_ignore_ascii_case(expected_target_sha256) {
        return Err(DeltaError::verify(format!(
            "patched output SHA-256 {got} does not match expected {expected_target_sha256}"
        )));
    }
    Ok(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pseudo(len: usize, seed: u64) -> Vec<u8> {
        let mut s = seed;
        let mut v = Vec::with_capacity(len);
        for i in 0..len {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            if (i / 1024) % 3 == 0 {
                v.push(b'a' + (i % 26) as u8);
            } else {
                v.push(((s >> 32) & 0xFF) as u8);
            }
        }
        v
    }

    #[test]
    fn empty_base_and_target_roundtrip() {
        let patch = create_patch_from(&[], &[]).unwrap();
        let out = apply_patch(&[], &patch, DEFAULT_MAX_OUTPUT_BYTES).unwrap();
        assert_eq!(out, b"");
    }

    #[test]
    fn small_changed_file_roundtrip_hash_matches() {
        let base = pseudo(8192, 1);
        let mut target = base.clone();
        target[..128].copy_from_slice(&pseudo(128, 7));
        target.extend_from_slice(b"tail bytes for roundtrip");

        let patch = create_patch_from(&base, &target).unwrap();
        let out = apply_patch(&base, &patch, DEFAULT_MAX_OUTPUT_BYTES).unwrap();
        assert_eq!(sha256_hex(&out), sha256_hex(&target));
        assert_eq!(out, target);
    }

    #[test]
    fn large_binary_with_mixed_changes_roundtrips() {
        let base = pseudo(64 * 1024, 3);
        let mut target = base.clone();
        for off in (0..target.len()).step_by(4096) {
            let end = (off + 256).min(target.len());
            target[off..end].copy_from_slice(&pseudo(end - off, off as u64));
        }
        target.extend_from_slice(&pseudo(4096, 99));

        let patch = create_patch_from(&base, &target).unwrap();
        let out = apply_patch(&base, &patch, DEFAULT_MAX_OUTPUT_BYTES).unwrap();
        assert_eq!(out, target);
    }

    #[test]
    fn long_pure_literal_gap_is_split_into_literal_blocks() {
        let base = pseudo(16 * 1024, 5);
        // 目标前半段保留字典引用，后半段插入 200 KB 全新纯字面量。
        let mut target = base[..8192].to_vec();
        target.extend_from_slice(&pseudo(200 * 1024, 42));
        target.extend_from_slice(&base[8192..]);

        let patch = create_patch_from(&base, &target).unwrap();
        let out = apply_patch(&base, &patch, DEFAULT_MAX_OUTPUT_BYTES).unwrap();
        assert_eq!(out, target);
    }

    #[test]
    fn target_self_reference_match_is_decodable() {
        let base = pseudo(8 * 1024, 11);
        let mut target = base.clone();
        let dup = target[..512].to_vec();
        target.splice(2048..2048, dup.iter().copied().collect::<Vec<_>>());
        let patch = create_patch_from(&base, &target).unwrap();
        let out = apply_patch(&base, &patch, DEFAULT_MAX_OUTPUT_BYTES).unwrap();
        assert_eq!(out, target);
    }

    #[test]
    fn corrupted_patch_is_rejected() {
        let base = pseudo(4096, 1);
        let target = pseudo(4096, 2);
        let patch = create_patch_from(&base, &target).unwrap();
        let mut bad = patch.clone();
        if !bad.is_empty() {
            let idx = bad.len() / 2;
            bad[idx] ^= 0xFF;
        }
        let target_sha = sha256_hex(&target);
        // 解码失败或目标哈希不符，都必须被判定为拒绝，绝不静默接受半补丁产物。
        assert!(
            apply_patch_checked(&base, &bad, &target_sha, DEFAULT_MAX_OUTPUT_BYTES).is_err()
        );
    }

    #[test]
    fn output_budget_exceeded_is_rejected() {
        let base = pseudo(1024, 1);
        let target = pseudo(64 * 1024, 2);
        let patch = create_patch_from(&base, &target).unwrap();
        let err = apply_patch(&base, &patch, 4096).unwrap_err();
        assert!(err.contains("budget"));
    }

    #[test]
    fn plain_frame_is_not_treated_as_dict_patch() {
        let plain = ruzstd::encoding::compress_to_vec(
            std::io::Cursor::new(pseudo(2048, 20)),
            ruzstd::encoding::CompressionLevel::Fastest,
        );
        let direct = decode_plain_frame(&plain, DEFAULT_MAX_OUTPUT_BYTES).unwrap();
        assert_eq!(direct.len(), 2048);
    }
}
