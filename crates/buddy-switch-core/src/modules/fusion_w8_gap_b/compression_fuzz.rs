//! COMP-03 子项：`fusion_wire_compression` 解码模糊测试（≥600 样本，无 panic / 预算熔断 / 炸弹拦截）。
//!
//! 覆盖 gzip / deflate(zlib+raw 回退) / zstd 合法流、截断流、乱码、空体、随机字节与
//! 全零压缩炸弹；br 侧因本仓依赖仅暴露解压实现，样本以截断 / 乱码 / 随机字节为主。
//! 所有解码调用经 `catch_unwind` 隔离；`Ok(Some)` 输出不得超过 `DecodeLimits` 预算。

use crate::modules::fusion_wire_compression::decode::{
    decompress_body, DecodeError, DecodeLimits,
};
use flate2::write::{GzEncoder, ZlibEncoder};
use flate2::Compression;
use ruzstd::encoding::{compress_to_vec, CompressionLevel};
use std::io::Cursor;
use std::panic::catch_unwind;

/// 确定性 SplitMix64（与路由向量同一族，便于复现）。
struct Prng {
    s: u64,
}

impl Prng {
    fn new(seed: u64) -> Self {
        Self { s: seed }
    }
    fn next_u64(&mut self) -> u64 {
        self.s = self.s.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    fn next_bytes(&mut self, len: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        while out.len() < len {
            let mut w = self.next_u64();
            for _ in 0..8 {
                if out.len() == len {
                    break;
                }
                out.push((w & 0xFF) as u8);
                w >>= 8;
            }
        }
        out
    }
    fn next_range(&mut self, n: u64) -> usize {
        (self.next_u64() % n) as usize
    }
}

fn plain_text(prng: &mut Prng, len: usize) -> Vec<u8> {
    let alphabet = b"abcdefghijklmnopqrstuvwxyz 0123456789\n";
    (0..len)
        .map(|_| alphabet[prng.next_range(alphabet.len() as u64)] as u8)
        .collect()
}

fn compress_gzip(plain: &[u8]) -> Vec<u8> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    std::io::Write::write_all(&mut enc, plain).expect("gzip 写入");
    enc.finish().expect("gzip 压缩完成")
}

fn compress_zlib(plain: &[u8]) -> Vec<u8> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    std::io::Write::write_all(&mut enc, plain).expect("zlib 写入");
    enc.finish().expect("zlib 压缩完成")
}

fn compress_zstd(plain: &[u8]) -> Vec<u8> {
    compress_to_vec(Cursor::new(plain), CompressionLevel::Fastest)
}

fn decode_sample(
    coding: Option<&str>,
    body: &[u8],
    limits: &DecodeLimits,
) -> Result<Option<Vec<u8>>, DecodeError> {
    decompress_body(coding, body, limits)
}

#[test]
fn compression_fuzz_600_samples_no_panic_and_within_budget() {
    let mut prng = Prng::new(0xB5_1337);
    let limits = DecodeLimits::default();
    let mut total = 0usize;
    let mut ok_some = 0usize;
    let mut ok_none = 0usize;
    let mut err_io = 0usize;
    let mut err_too_large = 0usize;
    let mut err_unsupported = 0usize;
    let mut round_trip_ok = 0usize;

    let codings: &[(&str, fn(&[u8]) -> Vec<u8>)] = &[
        ("gzip", compress_gzip),
        ("deflate", compress_zlib),
        ("zstd", compress_zstd),
    ];

    for (coding, compress) in codings {
        for i in 0..150 {
            let plain_len = prng.next_range(4096) as usize;
            let plain = plain_text(&mut prng, plain_len);
            let valid = compress(&plain);
            let body: Vec<u8> = match i % 5 {
                0 | 1 => valid.clone(),
                2 => {
                    let cut = 1 + prng.next_range(valid.len().max(1) as u64) as usize;
                    valid[..cut.min(valid.len())].to_vec()
                }
                3 => {
                    let n = 1 + prng.next_range(64) as usize;
                    prng.next_bytes(n)
                }
                _ => Vec::new(),
            };
            let expected_plain = if body == valid { Some(plain.clone()) } else { None };

            let outcome = catch_unwind(|| decode_sample(Some(coding), &body, &limits));
            let outcome = outcome.expect("解码不得 panic");

            match outcome {
                Ok(Some(out)) => {
                    ok_some += 1;
                    assert!(
                        out.len() <= limits.max_output_bytes,
                        "解压输出超出预算 {} 字节",
                        limits.max_output_bytes
                    );
                    if let Some(want) = expected_plain {
                        if out == want {
                            round_trip_ok += 1;
                        }
                    }
                }
                Ok(None) => ok_none += 1,
                Err(DecodeError::TooLarge { .. }) => err_too_large += 1,
                Err(DecodeError::UnsupportedEncoding(_)) => err_unsupported += 1,
                Err(DecodeError::Io(_)) => err_io += 1,
            }
            total += 1;
        }
    }

    // br 侧：依赖仅暴露解压，样本以截断 / 乱码 / 空体 / 随机字节施压。
    for _i in 0..100 {
        let body_len = 1 + prng.next_range(64) as usize;
        let body = prng.next_bytes(body_len);
        let outcome = catch_unwind(|| decode_sample(Some("br"), &body, &limits));
        match outcome.expect("br 解码不得 panic") {
            Ok(Some(out)) => {
                ok_some += 1;
                assert!(out.len() <= limits.max_output_bytes);
            }
            Ok(None) => ok_none += 1,
            Err(DecodeError::TooLarge { .. }) => err_too_large += 1,
            Err(DecodeError::UnsupportedEncoding(_)) => err_unsupported += 1,
            Err(DecodeError::Io(_)) => err_io += 1,
        }
        total += 1;
    }

    // 边缘：未提供编码、堆叠编码、未知编码、空体、纯随机明文。
    for i in 0..100 {
        let body_len = prng.next_range(512) as usize;
        let body = prng.next_bytes(body_len);
        let coding = match i % 5 {
            0 => None,
            1 => Some("gzip,deflate"),
            2 => Some("br,deflate"),
            3 => Some("snappy"),
            _ => Some(""),
        };
        let outcome = catch_unwind(|| decode_sample(coding, &body, &limits));
        match outcome.expect("边缘样本解码不得 panic") {
            Ok(Some(out)) => {
                ok_some += 1;
                assert!(out.len() <= limits.max_output_bytes);
            }
            Ok(None) => ok_none += 1,
            Err(DecodeError::TooLarge { .. }) => err_too_large += 1,
            Err(DecodeError::UnsupportedEncoding(_)) => err_unsupported += 1,
            Err(DecodeError::Io(_)) => err_io += 1,
        }
        total += 1;
    }

    println!(
        "[COMPRESS_FUZZ] total={total} ok_some={ok_some} ok_none={ok_none} err_io={err_io} \
         err_too_large={err_too_large} err_unsupported={err_unsupported} round_trip_ok={round_trip_ok}"
    );
    assert!(total >= 600, "模糊样本数必须 ≥600，实际 {total}");
    // 合法流必须能 round-trip 回来一部分（三个编码各 60 条左右合法样本）。
    assert!(round_trip_ok >= 60, "合法解压 round-trip 数量异常: {round_trip_ok}");
}

#[test]
fn compression_bomb_zero_budget_rejected_or_bounded() {
    // 全零 1 MiB 压缩炸弹：64 KiB 输出预算内必须被熔断，绝不展开成超预算输出。
    let plain = vec![0u8; 1 << 20];
    let limits = DecodeLimits {
        max_output_bytes: 64 * 1024,
        max_expansion_ratio: 1000,
        exempt_input_bytes: 1024,
    };
    for coding in ["gzip", "deflate", "zstd"] {
        let compressed = match coding {
            "gzip" => compress_gzip(&plain),
            "deflate" => compress_zlib(&plain),
            _ => compress_zstd(&plain),
        };
        let outcome = catch_unwind(|| decode_sample(Some(coding), &compressed, &limits))
            .expect("炸弹解码不得 panic");
        match outcome {
            Ok(Some(out)) => assert!(
                out.len() <= limits.max_output_bytes,
                "炸弹解压输出超预算: {}",
                out.len()
            ),
            Ok(None) => {}
            Err(DecodeError::TooLarge { .. }) => {}
            Err(DecodeError::Io(_)) => {}
            Err(DecodeError::UnsupportedEncoding(_)) => {}
        }
    }
}
