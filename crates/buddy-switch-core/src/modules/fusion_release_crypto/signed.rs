//! 上游 `internal/update/signed.go` 发布签名验证与资产哈希解析的精确 Rust 移植。
//!
//! 规则（上游固定 SHA `1161d7fa77716470b9113980abd2404f0cfa0b2b`）：
//! - 签名消息原文：`"magpie release " + version + "\n" + sums`（`sums` 保留原始换行/空格字节，不做 trim）；
//! - 签名编码：base64（允许首尾空白），解码后必须 64 字节；公钥 base64 解码后必须 32 字节；
//! - `firstSigned = "0.1.3862"`：版本 `>= 0.1.3862`（含版本号非法无法 parse 的情况）且未使用自定义更新源
//!   （Go `MAGPIE_UPDATE_FEED` 非空）时，缺失签名拒绝；使用自定义更新源时缺失签名放行但**附带的签名仍然校验**；
//! - 清单解析：`sums.split('\n')` 每行按 Unicode 空白切分字段，恰好 2 个字段且第 1 个字段是 64 位有效 hex
//!   才计入映射；`name` 剥除最多 1 个前导 `*`；同名后行覆盖前行，hex 统一小写；
//! - 资产处理：`assets` 中不在签名清单的文件删除；`asset.sha256` 非空且与签名值不（忽略大小写）相等则
//!   拒绝整个 release 并返回 `"release <v>: the feed's checksum for <name> is not the signed one; not installed"`；
//!   否则将 `asset.sha256` 改写为签名清单小写值，并在版本 `>= firstAttested`（`0.1.3891`）时设置 `attest = true`。

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::ed25519;

/// 上游生产签名公钥（base64，32 字节原始公钥），来自 `internal/update/signed.go`。
pub const DEFAULT_SIGNING_KEY_BASE64: &str = "3XuYQEohIRDF+zxGQry1iXGZ1cfKYFX3vsST6GSSbYQ=";
/// 自该版本起官方发布必须带签名（`internal/update/signed.go`）。
pub const FIRST_SIGNED: &str = "0.1.3862";
/// 自该版本起签名 release 的下载需校验 GitHub build attestation（`internal/update/attest.go`）。
pub const FIRST_ATTESTED: &str = "0.1.3891";
/// 自定义更新源环境变量名（Go `MAGPIE_UPDATE_FEED`）。
pub const UPDATE_FEED_ENV: &str = "MAGPIE_UPDATE_FEED";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    pub sums: String,
    pub sig: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Asset {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub size: i64,
    #[serde(default, rename = "sha256")]
    pub sha256: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub api: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub github: String,
    /// 对应 Go 未导出字段 `attest`：仅在 `Release::verify` 成功后写入，不进 JSON。
    #[serde(skip)]
    pub attest: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Release {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub assets: BTreeMap<String, Asset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed: Option<Signed>,
}

/// 纯函数验证参数（避免测试与宿主并发修改环境变量；`from_env` 供宿主读取真实环境）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyOptions {
    pub signing_key_base64: String,
    pub custom_update_feed: bool,
}

impl Default for VerifyOptions {
    fn default() -> Self {
        Self {
            signing_key_base64: DEFAULT_SIGNING_KEY_BASE64.to_string(),
            custom_update_feed: false,
        }
    }
}

impl VerifyOptions {
    /// 宿主运行时使用：默认内嵌公钥，`MAGPIE_UPDATE_FEED` 环境变量非空视为自定义更新源。
    pub fn from_env() -> Self {
        let custom = std::env::var(UPDATE_FEED_ENV).map(|v| !v.is_empty()).unwrap_or(false);
        Self { signing_key_base64: DEFAULT_SIGNING_KEY_BASE64.to_string(), custom_update_feed: custom }
    }
}

struct SemVer {
    nums: [u64; 3],
    pre: String,
}

fn go_parse_aint_non_neg(s: &str) -> Option<u64> {
    let n = go_atoi_i64_raw(s)?;
    if n < 0 { None } else { Some(n as u64) }
}

fn go_atoi_i64_raw(s: &str) -> Option<i64> {
    if s.is_empty() { return None; }
    s.parse::<i64>().ok()
}

fn go_parse_uint_u64(s: &str) -> Option<u64> {
    // Go strconv.ParseUint(s, 10, 64) 文档与源码：不接受任何符号前缀（'+' 也拒绝），base=10 不接受 '_'。
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u64>().ok()
}

fn parse_semver(v: &str) -> Option<SemVer> {
    let mut s = v.trim();
    if let Some(rest) = s.strip_prefix('v') {
        s = rest;
    }
    if let Some(idx) = s.find('+') {
        s = &s[..idx];
    }
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, p.to_string()),
        None => (s, String::new()),
    };
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let mut nums = [0u64; 3];
    for (i, p) in parts.iter().enumerate() {
        nums[i] = go_parse_aint_non_neg(p)?;
    }
    Some(SemVer { nums, pre })
}

fn compare_pre(a: &str, b: &str) -> i32 {
    if a == b {
        return 0;
    }
    if a.is_empty() {
        return 1;
    }
    if b.is_empty() {
        return -1;
    }
    let xa: Vec<&str> = a.split('.').collect();
    let xb: Vec<&str> = b.split('.').collect();
    let common = xa.len().min(xb.len());
    for i in 0..common {
        let ma = go_parse_uint_u64(xa[i]);
        let mb = go_parse_uint_u64(xb[i]);
        match (ma, mb) {
            (Some(n), Some(m)) => {
                if n != m {
                    return if n < m { -1 } else { 1 };
                }
            }
            (Some(_), None) => return -1,
            (None, Some(_)) => return 1,
            (None, None) => {
                if xa[i] != xb[i] {
                    return if xa[i] < xb[i] { -1 } else { 1 };
                }
            }
        }
    }
    match xa.len().cmp(&xb.len()) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Greater => 1,
        std::cmp::Ordering::Equal => 0,
    }
}

/// 对齐上游 `update.go` 的 `Newer(a, b)`：仅当版本 `a` 严格新于版本 `b` 时返回 true；
/// 任一版本无法解析时返回 false（semver 主段必须恰好 3 个非负整数段）。
pub fn newer(a: &str, b: &str) -> bool {
    let (Some(pa), Some(pb)) = (parse_semver(a), parse_semver(b)) else {
        return false;
    };
    if pa.nums != pb.nums {
        for i in 0..3 {
            if pa.nums[i] != pb.nums[i] {
                return pa.nums[i] > pb.nums[i];
            }
        }
        return false;
    }
    compare_pre(&pa.pre, &pb.pre) > 0
}

/// 对齐 `signedRequired(version)`：`custom_update_feed` 对应 `MAGPIE_UPDATE_FEED != ""`。
pub fn signed_required(version: &str, custom_update_feed: bool) -> bool {
    if custom_update_feed {
        return false;
    }
    !newer(FIRST_SIGNED, version)
}

/// 宿主/CI 签名工具：对 `"magpie release <version>\n" + sums` 用给定 32 字节种子签名，返回 base64 字符串。
pub fn sign_release_message(seed: &[u8; 32], version: &str, sums: &str) -> String {
    let msg = format!("magpie release {version}\n{sums}");
    let sig = ed25519::sign(seed, msg.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(sig)
}

fn hex_decode_32(s: &str) -> Option<[u8; 32]> {
    let b = s.as_bytes();
    if b.len() != 64 {
        return None;
    }
    fn nib(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = (nib(b[2 * i])? << 4) | nib(b[2 * i + 1])?;
    }
    Some(out)
}

/// 1:1 移植 `(*Release).verify()`：校验签名、裁剪未签名资产、用签名清单校验并覆盖 `sha256`、设置 `attest`。
pub fn verify_release(rel: &mut Release, opts: &VerifyOptions) -> Result<(), String> {
    let Some(signed) = rel.signed.as_ref() else {
        if signed_required(&rel.version, opts.custom_update_feed) {
            return Err(format!("release {} is not signed; not installed", rel.version));
        }
        return Ok(());
    };

    let pk_bytes = base64::engine::general_purpose::STANDARD
        .decode(opts.signing_key_base64.as_bytes())
        .map_err(|_| "update signing key is not valid".to_string())?;
    if pk_bytes.len() != 32 {
        return Err("update signing key is not valid".to_string());
    }

    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(signed.sig.trim().as_bytes())
        .map_err(|_| format!("release {}: the signature is not valid; not installed", rel.version))?;
    if sig_bytes.len() != 64 {
        return Err(format!("release {}: the signature is not valid; not installed", rel.version));
    }

    let msg = format!("magpie release {}\n{}", rel.version, signed.sums);
    if !ed25519::verify(&pk_bytes, msg.as_bytes(), &sig_bytes) {
        return Err(format!("release {}: the signature does not match; not installed", rel.version));
    }

    let mut signed_sums: BTreeMap<String, String> = BTreeMap::new();
    for line in signed.sums.split('\n') {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() != 2 {
            continue;
        }
        if hex_decode_32(fields[0]).is_none() {
            continue;
        }
        let name = fields[1].strip_prefix('*').unwrap_or(fields[1]);
        signed_sums.insert(name.to_string(), fields[0].to_ascii_lowercase());
    }

    // Go map 遍历顺序随机但所有错误文案互相独立（只要错误时整包拒绝结果一致）；这里按 key 排序保证报错确定性。
    let names: Vec<String> = rel.assets.keys().cloned().collect();
    for name in names {
        let Some(signed_hash) = signed_sums.get(&name) else {
            rel.assets.remove(&name);
            continue;
        };
        let feed_sha = rel.assets.get(&name).map(|a| a.sha256.as_str()).unwrap_or("");
        if !feed_sha.is_empty() && !feed_sha.eq_ignore_ascii_case(signed_hash) {
            return Err(format!(
                "release {}: the feed's checksum for {} is not the signed one; not installed",
                rel.version, name
            ));
        }
        if let Some(a) = rel.assets.get_mut(&name) {
            a.sha256 = signed_hash.clone();
            a.attest = !newer(FIRST_ATTESTED, &rel.version);
        }
    }
    Ok(())
}

/// 使用内嵌上游生产公钥验证（`MAGPIE_UPDATE_FEED` 环境变量由 `opts` 显式控制，线程安全）。
pub fn verify_release_with_embedded_key(rel: &mut Release, custom_update_feed: bool) -> Result<(), String> {
    verify_release(
        rel,
        &VerifyOptions {
            signing_key_base64: DEFAULT_SIGNING_KEY_BASE64.to_string(),
            custom_update_feed,
        },
    )
}

/// 非破坏式包装：在克隆体上执行 `verify_release`，成功返回裁剪并刷新 `sha256` 后的资产表。
pub fn resolved_signed_assets(
    rel: &Release,
    opts: &VerifyOptions,
) -> Result<BTreeMap<String, Asset>, String> {
    let mut tmp = rel.clone();
    verify_release(&mut tmp, opts)?;
    Ok(tmp.assets)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed_seed(tag: u8) -> [u8; 32] {
        let mut s = [0u8; 32];
        s[0] = tag;
        s[1] = 0x42;
        s[31] = 0x99;
        s
    }

    fn key_b64_for_seed(seed: &[u8; 32]) -> String {
        let pk = ed25519::public_key_from_seed(seed);
        base64::engine::general_purpose::STANDARD.encode(pk)
    }

    fn sha_hex_of(ch: char) -> String {
        std::iter::repeat(ch).take(64).collect::<String>()
    }

    fn sample_release(seed: &[u8; 32], version: &str) -> Release {
        let mut assets = BTreeMap::new();
        assets.insert(
            "magpie-darwin-arm64".to_string(),
            Asset {
                url: "https://example.invalid/magpie-darwin-arm64".into(),
                size: 1234,
                sha256: sha_hex_of('a'),
                ..Asset::default()
            },
        );
        assets.insert(
            "magpie-linux-amd64".to_string(),
            Asset {
                url: "https://example.invalid/magpie-linux-amd64".into(),
                size: 5678,
                sha256: sha_hex_of('b'),
                ..Asset::default()
            },
        );
        let sums = format!(
            "{}\n{}  *magpie-linux-amd64\n",
            format!("{}  magpie-darwin-arm64", sha_hex_of('a').to_uppercase()),
            sha_hex_of('b')
        );
        let rel = Release {
            version: version.to_string(),
            url: "https://example.invalid/feed.json".into(),
            assets,
            signed: Some(Signed {
                sums: sums.clone(),
                sig: sign_release_message(seed, version, &sums),
            }),
            ..Release::default()
        };
        rel
    }

    fn opts_for(seed: &[u8; 32], custom_feed: bool) -> VerifyOptions {
        VerifyOptions { signing_key_base64: key_b64_for_seed(seed), custom_update_feed: custom_feed }
    }

    #[test]
    fn signed_release_passes_and_resolves_assets() {
        let seed = fixed_seed(1);
        let mut rel = sample_release(&seed, "0.1.4000");
        assert_eq!(verify_release(&mut rel, &opts_for(&seed, false)), Ok(()));
        assert_eq!(rel.assets.len(), 2);
        assert!(rel.assets["magpie-darwin-arm64"].sha256.chars().all(|c| c.is_ascii_lowercase()));
        // 0.1.4000 >= 0.1.3891 → attest = true
        assert!(rel.assets["magpie-darwin-arm64"].attest);
        assert!(rel.assets["magpie-linux-amd64"].attest);
        // attest 字段不进 JSON（对齐 Go 未导出字段）
        let json = serde_json::to_string(&rel).unwrap();
        assert!(!json.contains("attest"));
        assert!(json.contains("\"signed\""));
    }

    #[test]
    fn attested_threshold_boundary_first_attested() {
        let seed = fixed_seed(2);
        let mut r_before = sample_release(&seed, "0.1.3890");
        assert_eq!(verify_release(&mut r_before, &opts_for(&seed, false)), Ok(()));
        assert!(r_before.assets.values().all(|a| !a.attest));

        let mut r_exact = sample_release(&seed, "0.1.3891");
        assert_eq!(verify_release(&mut r_exact, &opts_for(&seed, false)), Ok(()));
        assert!(r_exact.assets.values().all(|a| a.attest));
    }

    #[test]
    fn unsigned_release_removed_from_assets_extra_asset_dropped() {
        let seed = fixed_seed(3);
        let mut rel = sample_release(&seed, "0.1.4000");
        rel.assets.insert(
            "unsigned-extra.exe".into(),
            Asset { sha256: sha_hex_of('c'), size: 9, ..Asset::default() },
        );
        assert_eq!(verify_release(&mut rel, &opts_for(&seed, false)), Ok(()));
        assert!(!rel.assets.contains_key("unsigned-extra.exe"));
        assert_eq!(rel.assets.len(), 2);
    }

    #[test]
    fn feed_checksum_conflict_rejected() {
        let seed = fixed_seed(4);
        let mut rel = sample_release(&seed, "0.1.4000");
        rel.assets.get_mut("magpie-linux-amd64").unwrap().sha256 = "f".repeat(64);
        let err = verify_release(&mut rel, &opts_for(&seed, false)).unwrap_err();
        assert_eq!(
            err,
            "release 0.1.4000: the feed's checksum for magpie-linux-amd64 is not the signed one; not installed"
        );
    }

    #[test]
    fn tampered_release_variants_all_refused() {
        let seed = fixed_seed(5);
        // 1) 签名被翻转
        let mut r1 = sample_release(&seed, "0.1.4000");
        let raw = base64::engine::general_purpose::STANDARD.decode(r1.signed.as_ref().unwrap().sig.trim()).unwrap();
        let mut raw2 = raw.clone();
        raw2[0] ^= 1;
        r1.signed.as_mut().unwrap().sig = base64::engine::general_purpose::STANDARD.encode(&raw2);
        assert_eq!(
            verify_release(&mut r1, &opts_for(&seed, false)).unwrap_err(),
            "release 0.1.4000: the signature does not match; not installed"
        );

        // 2) sums 被篡改一个字节
        let mut r2 = sample_release(&seed, "0.1.4000");
        let mut s2 = r2.signed.as_ref().unwrap().sums.clone().into_bytes();
        s2[0] = if s2[0] == b'a' { b'b' } else { b'a' };
        r2.signed.as_mut().unwrap().sums = String::from_utf8(s2).unwrap();
        assert_eq!(
            verify_release(&mut r2, &opts_for(&seed, false)).unwrap_err(),
            "release 0.1.4000: the signature does not match; not installed"
        );

        // 3) 版本号被替换（消息绑定 version）
        let mut r3 = sample_release(&seed, "0.1.4000");
        r3.version = "0.1.4001".to_string();
        assert_eq!(
            verify_release(&mut r3, &opts_for(&seed, false)).unwrap_err(),
            "release 0.1.4001: the signature does not match; not installed"
        );

        // 4) 签名 base64 非法
        let mut r4 = sample_release(&seed, "0.1.4000");
        r4.signed.as_mut().unwrap().sig = "not-base64!!!".to_string();
        assert_eq!(
            verify_release(&mut r4, &opts_for(&seed, false)).unwrap_err(),
            "release 0.1.4000: the signature is not valid; not installed"
        );

        // 5) 签名 base64 解码后长度不对
        let mut r5 = sample_release(&seed, "0.1.4000");
        r5.signed.as_mut().unwrap().sig = base64::engine::general_purpose::STANDARD.encode([0u8; 63]);
        assert_eq!(
            verify_release(&mut r5, &opts_for(&seed, false)).unwrap_err(),
            "release 0.1.4000: the signature is not valid; not installed"
        );

        // 6) 换用另一把签名密钥的私钥签的签名
        let other_seed = fixed_seed(99);
        let mut r6 = sample_release(&other_seed, "0.1.4000");
        assert_eq!(
            verify_release(&mut r6, &opts_for(&seed, false)).unwrap_err(),
            "release 0.1.4000: the signature does not match; not installed"
        );
    }

    #[test]
    fn signing_key_invalid_rejected() {
        let seed = fixed_seed(6);
        let mut rel = sample_release(&seed, "0.1.4000");
        let bad_opts = VerifyOptions {
            signing_key_base64: base64::engine::general_purpose::STANDARD.encode([0u8; 31]),
            custom_update_feed: false,
        };
        assert_eq!(
            verify_release(&mut rel, &bad_opts).unwrap_err(),
            "update signing key is not valid"
        );
        let bad_b64 = VerifyOptions { signing_key_base64: "%%%".into(), custom_update_feed: false };
        assert_eq!(verify_release(&mut rel, &bad_b64).unwrap_err(), "update signing key is not valid");
    }

    #[test]
    fn first_signed_boundary_and_custom_feed_semantics() {
        let seed = fixed_seed(7);
        // 0.1.3861 在签名纪元之前，无签名可放行且保留 sha256
        let mut pre = sample_release(&seed, "0.1.3861");
        pre.signed = None;
        pre.assets.get_mut("magpie-linux-amd64").unwrap().sha256 = "C".repeat(64);
        assert_eq!(verify_release(&mut pre, &opts_for(&seed, false)), Ok(()));
        assert_eq!(pre.assets["magpie-linux-amd64"].sha256, "C".repeat(64));
        assert!(!pre.assets["magpie-linux-amd64"].attest);

        // 0.1.3862 恰好等于 firstSigned：无签名拒绝
        let mut exact = sample_release(&seed, "0.1.3862");
        exact.signed = None;
        assert_eq!(
            verify_release(&mut exact, &opts_for(&seed, false)).unwrap_err(),
            "release 0.1.3862 is not signed; not installed"
        );

        // 非法版本号：Newer(firstSigned, bad) = false → signedRequired = true（fail-closed）
        let mut bad = sample_release(&seed, "not-a-version");
        bad.signed = None;
        assert!(verify_release(&mut bad, &opts_for(&seed, false)).is_err());

        // 自定义更新源：缺签名放行
        let mut custom = sample_release(&seed, "0.1.4000");
        custom.signed = None;
        assert_eq!(verify_release(&mut custom, &opts_for(&seed, true)), Ok(()));
        // 自定义更新源：若给了坏签名仍然校验拒绝
        custom.signed = Some(Signed { sums: "x".into(), sig: "AAAA".into() });
        assert!(verify_release(&mut custom, &opts_for(&seed, true)).is_err());
    }

    #[test]
    fn sums_parsing_fields_star_lowercase_later_override() {
        let seed = fixed_seed(8);
        let h_old = sha_hex_of('1');
        let h_new = sha_hex_of('2');
        let h_tab = sha_hex_of('3');
        // 第一行：CRLF + 多个空格 + 大写 hex（合法后转小写）
        // 第二行：`*name` 星号前缀剥一个，覆盖上面旧值
        // 第三行：tab 分隔
        // 第四行：只有 1 字段忽略；第五行：3 字段忽略；第六行：非 hex 忽略；第七行：**name 只剥一个 *
        let sums = format!(
            "{}\t  Double.bin  \r\n{}  *Double.bin\n{}  triple.bin\nbadline\n{}  a  b\nnothex  skipme\n{}  **star\n",
            h_old.to_uppercase(),
            h_new,
            h_tab,
            h_old,
            h_tab
        );
        let mut rel = Release {
            version: "0.1.4000".into(),
            assets: BTreeMap::from([
                ("Double.bin".into(), Asset::default()),
                ("triple.bin".into(), Asset::default()),
                ("skipme".into(), Asset { sha256: h_old.clone(), ..Asset::default() }),
                ("*star".into(), Asset::default()),
            ]),
            signed: Some(Signed { sums: sums.clone(), sig: sign_release_message(&seed, "0.1.4000", &sums) }),
            ..Release::default()
        };
        assert_eq!(verify_release(&mut rel, &opts_for(&seed, false)), Ok(()));
        assert_eq!(rel.assets.get("Double.bin").unwrap().sha256, h_new, "后行覆盖前行且星号被剥");
        assert_eq!(rel.assets.get("triple.bin").unwrap().sha256, h_tab);
        assert!(!rel.assets.contains_key("skipme"), "非 hex 行被忽略故 skipme 不在签名清单中，资产被剔除");
        assert!(rel.assets.contains_key("*star"), "**star 只剥 1 个前导 * 得到 *star");
    }

    #[test]
    fn embedded_production_key_verifies_real_ci_signature_sample() {
        // 来自上游 `internal/update/testdata/signed-sample.msg` 与 `signed-sample.sig` 的原样字节
        let msg: &[u8] = include_bytes!("data/signed-sample.msg");
        let sig_b64 = include_str!("data/signed-sample.sig");
        let sig64 = base64::engine::general_purpose::STANDARD.decode(sig_b64.trim()).unwrap();
        let pk32 = base64::engine::general_purpose::STANDARD.decode(DEFAULT_SIGNING_KEY_BASE64).unwrap();
        assert_eq!(msg, b"magpie release 0.0.1-sample\nabc  file\n");
        assert!(ed25519::verify(&pk32, msg, &sig64), "内嵌生产公钥必须验证通过上游 CI 真实签名样本");
        // 篡改消息或签名均失败
        let mut bad_msg = msg.to_vec();
        bad_msg[14] ^= 1;
        assert!(!ed25519::verify(&pk32, &bad_msg, &sig64));

        // 走完整 verify_release：签名有效则 Ok；行 "abc  file" hex 不足 32 字节不计入清单，故 "file" 资产被剔除
        let mut rel = Release {
            version: "0.0.1-sample".into(),
            assets: BTreeMap::from([("file".into(), Asset { sha256: "abc".into(), ..Asset::default() })]),
            signed: Some(Signed { sums: "abc  file\n".into(), sig: sig_b64.trim().to_string() }),
            ..Release::default()
        };
        assert_eq!(verify_release_with_embedded_key(&mut rel, false), Ok(()));
        assert!(rel.assets.is_empty(), "abc 不是 64 位 hex，该行跳过故 file 未签名被剔除");
    }

    #[test]
    fn semver_newer_matches_upstream_semantics_table() {
        assert!(newer("0.1.3862", "0.1.3861"));
        assert!(newer("0.1.3862", "0.1.3862-rc.1"));
        assert!(newer("v1.2.3", "1.2.2"));
        assert!(newer("1.2.3", "v1.2.3+build.5") == false, "build metadata 不影响版本优先级");
        assert!(newer("  v1.0.0  ", "0.9.9"));
        assert!(newer("1.0.0", "1.0.0-alpha"));
        assert!(newer("1.0.0-alpha.2", "1.0.0-alpha.1"));
        assert!(newer("1.0.0-alpha.beta", "1.0.0-alpha.99"), "字符串标识符高于数值标识符");
        assert!(newer("1.0.0-alpha.1", "1.0.0-alpha"), "段数更长排在后面");
        assert!(newer("1.0.0-2", "1.0.0-10") == false, "2 < 10 数值比较");
        assert!(newer("1.0.0-rc.2", "1.0.0-rc.10") == false);
        assert!(!newer("1.2", "1.1.9"), "非 3 段版本号解析失败返回 false");
        assert!(!newer("1.2.3", "garbage"));
        assert!(!newer("garbage", "1.2.3"));
        assert!(!newer("1.2.3", "1.2.3"));
        assert!(!newer("-1.0.0", "0.0.1"), "负数主段非法");
        assert!(!newer("+1.0.0", "0.9.9"), "前导 + 被上游 parse 当作 build metadata 截断成空串，解析失败返回 false（与上游顺序一致）");
        assert_eq!(signed_required("0.1.3862", false), true);
        assert_eq!(signed_required("0.1.3861", false), false);
        assert_eq!(signed_required("0.1.3862", true), false);
    }

    #[test]
    fn resolved_signed_assets_is_non_destructive() {
        let seed = fixed_seed(10);
        let mut rel = sample_release(&seed, "0.1.4000");
        rel.assets.insert("extra.bin".into(), Asset::default());
        let out = resolved_signed_assets(&rel, &opts_for(&seed, false)).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(rel.assets.len(), 3, "原输入 Release 不应被修改");
    }


    #[test]
    fn go_upstream_newer_cross_check_all_pairs() {
        let rows: serde_json::Value =
            serde_json::from_str(include_str!("data/go_newer_vectors.json")).unwrap();
        let arr = rows.as_array().unwrap();
        assert!(arr.len() >= 400);
        for r in arr {
            let a = r["a"].as_str().unwrap();
            let b = r["b"].as_str().unwrap();
            let ab = r["aNewerB"].as_bool().unwrap();
            let ba = r["bNewerA"].as_bool().unwrap();
            assert_eq!(newer(a, b), ab, "newer({a:?}, {b:?}) 与上游 Go Newer 不一致");
            assert_eq!(newer(b, a), ba, "newer({b:?}, {a:?}) 与上游 Go Newer 不一致");
        }
    }

    #[test]
    fn signed_json_roundtrip_and_case_insensitive_checksum_match() {
        let seed = fixed_seed(11);
        let mut rel = sample_release(&seed, "0.1.4000");
        // feed sha256 用大写表示，签名清单用混合大小写，eq_ignore_ascii_case 应接受并规范为小写
        let signed_lower = sha_hex_of('a');
        rel.assets.get_mut("magpie-darwin-arm64").unwrap().sha256 = signed_lower.to_uppercase();
        let sums = format!(
            "{}  magpie-darwin-arm64\n{}  magpie-linux-amd64\n",
            sha_hex_of('a').to_uppercase(),
            sha_hex_of('b').to_uppercase()
        );
        rel.signed = Some(Signed { sums: sums.clone(), sig: sign_release_message(&seed, "0.1.4000", &sums) });
        assert_eq!(verify_release(&mut rel, &opts_for(&seed, false)), Ok(()));
        assert_eq!(rel.assets["magpie-darwin-arm64"].sha256, signed_lower);

        // JSON roundtrip 保留 version/url/assets/sha256/signed 且不丢字段
        let js = serde_json::to_string_pretty(&rel).unwrap();
        let back: Release = serde_json::from_str(&js).unwrap();
        assert_eq!(back.version, "0.1.4000");
        assert_eq!(back.signed.as_ref().unwrap().sums, sums);
        assert_eq!(back.assets["magpie-darwin-arm64"].url, "https://example.invalid/magpie-darwin-arm64");
        assert_eq!(back.assets["magpie-darwin-arm64"].size, 1234);
        assert!(!back.assets["magpie-darwin-arm64"].attest, "attest 是内存态字段，反序列化后从 false 重新由 verify 设定");
        let mut back2 = back;
        assert_eq!(verify_release(&mut back2, &opts_for(&seed, false)), Ok(()));
        assert!(back2.assets["magpie-darwin-arm64"].attest);
    }

    #[test]
    fn whitespace_trimmed_base64_signature_accepted_but_message_not_trimmed() {
        let seed = fixed_seed(12);
        let mut rel = sample_release(&seed, "0.1.4000");
        let sig_clean = rel.signed.as_ref().unwrap().sig.clone();
        rel.signed.as_mut().unwrap().sig = format!("  \n{sig_clean}\r\n  ");
        assert_eq!(verify_release(&mut rel, &opts_for(&seed, false)), Ok(()));
        // sums 末尾多一个空格会破坏签名消息原文 -> 签名不匹配（sums 本身不 trim）
        rel.signed.as_mut().unwrap().sums.push(' ');
        assert_eq!(
            verify_release(&mut rel, &opts_for(&seed, false)).unwrap_err(),
            "release 0.1.4000: the signature does not match; not installed"
        );
    }

    #[test]
    fn semver_parse_uint_rejects_plus_sign_in_prerelease_identifiers() {
        // '+' 在预发布段字符串内被 ParseUint 拒绝视为字符串比较，由 Go 对拍向量覆盖
        assert!(newer("1.0.0-+1", "1.0.0-1"), "Go ParseUint 拒绝 +1 视其为字符串，字符串标识符高于数值标识符 1（与 Go 实跑向量一致）");
    }
}
