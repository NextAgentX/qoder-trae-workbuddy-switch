//! 纯 Rust RFC 8032 Ed25519（`ed25519` pure 变体）签名与验签，零新增 crate 依赖（仅用 `sha2::Sha512`）。
//!
//! 行为严格对齐 Go `crypto/ed25519.Verify`（ref10 经典规则，见 Go `crypto/ed25519/ed25519.go`）：
//! - `sig` 必须为 64 字节且 `sig[63] & 224 == 0`；
//! - `S` 必须 `< L`（非规范 `S >= L` 拒绝）；
//! - 公钥 `A` 解压沿用 ref10 规则（`y` 未约简的非规范编码按 mod p 约简处理、`x=0` 符号位为 1 允许）；
//! - `R` 不解码直接比较：重算余因子方程 `[S]B + [k](-A)` 的**规范压缩点字节**并与 `sig[:32]` 逐字节比较
//!   （因此非规范 `R` 与低阶残差分量按 Go 规则判定为无效）。
//! - 与 Go 唯一的有意差异：Go 在公钥长度非 32 时 panic，本实现对任意输入长度一律安全返回 `false`，不 panic。

use sha2::{Digest, Sha512};
use std::sync::OnceLock;

const MASK51: u64 = (1u64 << 51) - 1;
/// p = 2^255 - 19 的 5×51-bit 表示。
const FE_P_LIMBS: [u64; 5] = [
    2251799813685229,
    2251799813685247,
    2251799813685247,
    2251799813685247,
    2251799813685247,
];
/// 曲线参数 d 的 5×51-bit limbs（d = -121665/121666 mod p）。
const FE_D_LIMBS: [u64; 5] = [
    929955233495203,
    466365720129213,
    1662059464998953,
    2033849074728123,
    1442794654840575,
];
/// 群阶 L = 2^252 + 27742317777372353535851937790883648493 的 4×64-bit limbs。
const SC_L_LIMBS: [u64; 4] = [
    6346243789798364141,
    1503914060200516822,
    0,
    1152921504606846976,
];

fn hex_to_vec(s: &str) -> Vec<u8> {
    fn nib(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => 0,
        }
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0;
    while i + 1 < b.len() {
        out.push((nib(b[i]) << 4) | nib(b[i + 1]));
        i += 2;
    }
    out
}

fn fe_d() -> Fe {
    Fe(FE_D_LIMBS)
}

fn fe_two_d() -> Fe {
    static V: OnceLock<Fe> = OnceLock::new();
    *V.get_or_init(|| {
        let v = hex_to_vec("59f1b226949bd6eb56b183829a14e00030d1f3eef2808e19e7fcdf56dcd90624");
        Fe::from_bytes_canonical_mod(&v).0
    })
}

fn fe_sqrt_m1() -> Fe {
    static V: OnceLock<Fe> = OnceLock::new();
    *V.get_or_init(|| {
        let v = hex_to_vec("b0a00e4a271beec478e42fad0618432fa7d7fb3d99004d2b0bdfc14f8024832b");
        Fe::from_bytes_canonical_mod(&v).0
    })
}

const EXP_P_MINUS_2_HEX: &str = "ebffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f";
const EXP_P_PLUS_3_8_HEX: &str = "feffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff0f";

#[derive(Clone, Copy, Debug)]
struct Fe([u64; 5]);

impl PartialEq for Fe {
    fn eq(&self, other: &Self) -> bool {
        self.to_bytes() == other.to_bytes()
    }
}
impl Eq for Fe {}

impl Fe {
    const fn zero() -> Self {
        Fe([0; 5])
    }
    const fn one() -> Self {
        Fe([1, 0, 0, 0, 0])
    }

    /// 进位传播使所有 limb `< 2^51`（允许极小的二阶余量）。
    fn carry_reduce(self) -> Self {
        let mut l = self.0;
        for _ in 0..2 {
            for i in 0..4 {
                let c = l[i] >> 51;
                l[i] &= MASK51;
                l[i + 1] = l[i + 1].wrapping_add(c);
            }
            let c4 = l[4] >> 51;
            l[4] &= MASK51;
            l[0] = l[0].wrapping_add(c4 * 19);
        }
        let c0 = l[0] >> 51;
        l[0] &= MASK51;
        l[1] = l[1].wrapping_add(c0);
        if l[1] >= (1u64 << 51) {
            let c = l[1] >> 51;
            l[1] &= MASK51;
            l[2] += c;
        }
        Fe(l)
    }

    fn canonical_limbs(self) -> [u64; 5] {
        let l = self.carry_reduce().0;
        // l < 2^255；若 l >= p 则减一次 p（p = 2^255 - 19）。
        if ge_limbs5(&l, &FE_P_LIMBS) {
            sub_limbs5(&l, &FE_P_LIMBS)
        } else {
            l
        }
    }

    fn from_bytes_canonical_mod(b: &[u8]) -> (Self, bool) {
        if b.len() != 32 {
            return (Fe::zero(), false);
        }
        // 与 Go field.Element.SetBytes 相同的 limb 位提取（自动忽略 bit 255 符号位）。
        let u64_at = |off: usize| -> u64 {
            let mut a = [0u8; 8];
            a.copy_from_slice(&b[off..off + 8]);
            u64::from_le_bytes(a)
        };
        let l = [
            u64_at(0) & MASK51,
            (u64_at(6) >> 3) & MASK51,
            (u64_at(12) >> 6) & MASK51,
            (u64_at(19) >> 1) & MASK51,
            (u64_at(24) >> 12) & MASK51,
        ];
        let l = if ge_limbs5(&l, &FE_P_LIMBS) {
            sub_limbs5(&l, &FE_P_LIMBS)
        } else {
            l
        };
        (Fe(l), true)
    }

    fn to_bytes(self) -> [u8; 32] {
        let c = self.canonical_limbs();
        // 用 u128 精确累积 5 个 51-bit limb（每次残余 bits < 8，acc 宽度 <= 58 bit），拆成 32 字节 LE
        let mut out = [0u8; 32];
        let mut acc: u128 = 0;
        let mut bits: u32 = 0;
        let mut out_idx = 0usize;
        for limb in c {
            acc |= (limb as u128) << bits;
            bits += 51;
            while bits >= 8 {
                if out_idx < 32 {
                    out[out_idx] = (acc & 0xff) as u8;
                    out_idx += 1;
                }
                acc >>= 8;
                bits -= 8;
            }
        }
        if out_idx < 32 {
            out[out_idx] = (acc & 0xff) as u8;
        }
        out
    }

    fn add(self, rhs: Self) -> Self {
        let mut l = [0u64; 5];
        for i in 0..5 {
            l[i] = self.0[i] + rhs.0[i];
        }
        Fe(l).carry_reduce()
    }

    fn sub(self, rhs: Self) -> Self {
        let a = self.carry_reduce().0;
        let b = rhs.carry_reduce().0;
        let mut l = [0u64; 5];
        for i in 0..5 {
            let p2 = FE_P_LIMBS[i] * 2;
            l[i] = a[i] + p2 - b[i];
        }
        Fe(l).carry_reduce()
    }

    fn neg(self) -> Self {
        Fe::zero().sub(self)
    }

    fn mul(self, rhs: Self) -> Self {
        let a0 = self.carry_reduce().0;
        let b = rhs.carry_reduce().0;
        let a: [u128; 5] = [a0[0] as u128, a0[1] as u128, a0[2] as u128, a0[3] as u128, a0[4] as u128];
        let bb: [u128; 5] = [b[0] as u128, b[1] as u128, b[2] as u128, b[3] as u128, b[4] as u128];
        let m1 = bb[1] * 19;
        let m2 = bb[2] * 19;
        let m3 = bb[3] * 19;
        let m4 = bb[4] * 19;
        let mut c = [
            a[0] * bb[0] + a[1] * m4 + a[2] * m3 + a[3] * m2 + a[4] * m1,
            a[0] * bb[1] + a[1] * bb[0] + a[2] * m4 + a[3] * m3 + a[4] * m2,
            a[0] * bb[2] + a[1] * bb[1] + a[2] * bb[0] + a[3] * m4 + a[4] * m3,
            a[0] * bb[3] + a[1] * bb[2] + a[2] * bb[1] + a[3] * bb[0] + a[4] * m4,
            a[0] * bb[4] + a[1] * bb[3] + a[2] * bb[2] + a[3] * bb[1] + a[4] * bb[0],
        ];
        let mask = MASK51 as u128;
        for _ in 0..2 {
            for i in 0..4 {
                let carry = c[i] >> 51;
                c[i] &= mask;
                c[i + 1] += carry;
            }
            let carry4 = c[4] >> 51;
            c[4] &= mask;
            c[0] += carry4 * 19;
        }
        Fe([c[0] as u64, c[1] as u64, c[2] as u64, c[3] as u64, c[4] as u64]).carry_reduce()
    }

    fn sq(self) -> Self {
        self.mul(self)
    }

    fn pow(self, exp_le: &[u8]) -> Self {
        let mut res = Fe::one();
        for &byte in exp_le.iter().rev() {
            for bit in (0..8).rev() {
                res = res.sq();
                if ((byte >> bit) & 1) == 1 {
                    res = res.mul(self);
                }
            }
        }
        res
    }

    fn invert(self) -> Self {
        let exp = hex_to_vec(EXP_P_MINUS_2_HEX);
        self.pow(&exp)
    }

    fn is_negative(self) -> bool {
        self.to_bytes()[0] & 1 == 1
    }

    fn is_zero(self) -> bool {
        self.to_bytes() == [0u8; 32]
    }
}

fn ge_limbs5(a: &[u64; 5], b: &[u64; 5]) -> bool {
    for i in (0..5).rev() {
        if a[i] != b[i] {
            return a[i] > b[i];
        }
    }
    true
}

fn sub_limbs5(a: &[u64; 5], b: &[u64; 5]) -> [u64; 5] {
    let mut out = [0u64; 5];
    let mut borrow = false;
    for i in 0..5 {
        let (d1, b1) = a[i].overflowing_sub(b[i]);
        let (d2, b2) = d1.overflowing_sub(borrow as u64);
        out[i] = d2;
        borrow = b1 || b2;
    }
    out
}

/// 计算 `u/v` 的非负（偶数）平方根，返回 `(根, 是否存在平方根)`；与 Go `SqrtRatio` + `Absolute` 一致。
fn sqrt_ratio_nonneg(u: Fe, v: Fe) -> (Fe, bool) {
    if v.is_zero() {
        return (Fe::zero(), false);
    }
    let x = u.mul(v.invert());
    let exp = hex_to_vec(EXP_P_PLUS_3_8_HEX);
    let mut r = x.pow(&exp);
    if r.sq() != x {
        r = r.mul(fe_sqrt_m1());
    }
    if r.sq() != x {
        return (Fe::zero(), false);
    }
    if r.is_negative() {
        r = r.neg();
    }
    (r, true)
}

/// 扩展 Twisted Edwards 坐标点 `(X:Y:Z:T)`，满足 `x=X/Z, y=Y/Z, xy=T/Z`。
#[derive(Clone, Copy, Debug)]
struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

impl Point {
    fn identity() -> Self {
        Point { x: Fe::zero(), y: Fe::one(), z: Fe::one(), t: Fe::zero() }
    }

    fn basepoint() -> Self {
        static B: OnceLock<Point> = OnceLock::new();
        *B.get_or_init(|| {
            let bx_v = hex_to_vec("1ad5258f602d56c9b2a7259560c72c695cdcd6fd31e2a4c0fe536ecdd3366921");
            let by_v = hex_to_vec("5866666666666666666666666666666666666666666666666666666666666666");
            let bx = Fe::from_bytes_canonical_mod(&bx_v).0;
            let by = Fe::from_bytes_canonical_mod(&by_v).0;
            Point { x: bx, y: by, z: Fe::one(), t: bx.mul(by) }
        })
    }

    /// RFC 8032 §5.1.4 加法公式（a = -1 完全加法公式）。
    fn add(&self, q: &Point) -> Point {
        let a = self.y.sub(self.x).mul(q.y.sub(q.x));
        let b = self.y.add(self.x).mul(q.y.add(q.x));
        let c = self.t.mul(fe_two_d()).mul(q.t);
        let zz = self.z.mul(q.z);
        let d = zz.add(zz);
        let e = b.sub(a);
        let f = d.sub(c);
        let g = d.add(c);
        let h = b.add(a);
        Point { x: e.mul(f), y: g.mul(h), t: e.mul(h), z: f.mul(g) }
    }

    /// RFC 8032 §5.1.5 倍点公式（a = -1）。
    fn double(&self) -> Point {
        let a = self.x.sq();
        let b = self.y.sq();
        let zz = self.z.sq();
        let c = zz.add(zz);
        let d = a.neg();
        let xy = self.x.add(self.y);
        let e = xy.sq().sub(a).sub(b);
        let g = d.add(b);
        let f = g.sub(c);
        let h = d.sub(b);
        Point { x: e.mul(f), y: g.mul(h), t: e.mul(h), z: f.mul(g) }
    }

    fn negate(&self) -> Point {
        Point { x: self.x.neg(), y: self.y, z: self.z, t: self.t.neg() }
    }

    fn select(a: &Point, b: &Point, choose_b: bool) -> Point {
        let m = 0u64.wrapping_sub(choose_b as u64);
        let sel_fe = |x: Fe, y: Fe| -> Fe {
            let mut l = [0u64; 5];
            for i in 0..5 {
                l[i] = (x.0[i] & !m) | (y.0[i] & m);
            }
            Fe(l)
        };
        Point {
            x: sel_fe(a.x, b.x),
            y: sel_fe(a.y, b.y),
            z: sel_fe(a.z, b.z),
            t: sel_fe(a.t, b.t),
        }
    }

    fn scalar_mul(&self, scalar_32_le: &[u8; 32]) -> Point {
        let mut r = Point::identity();
        for i in (0..256).rev() {
            r = r.double();
            let bit = ((scalar_32_le[i / 8] >> (i % 8)) & 1) == 1;
            let sum = r.add(self);
            r = Point::select(&r, &sum, bit);
        }
        r
    }

    fn compress(&self) -> [u8; 32] {
        let zinv = self.z.invert();
        let ax = self.x.mul(zinv);
        let ay = self.y.mul(zinv);
        let mut b = ay.to_bytes();
        if ax.is_negative() {
            b[31] |= 0x80;
        }
        b
    }
}

/// 解压公钥字节，语义严格对齐 Go `Point.SetBytes`（允许非规范 y mod p 与 x=0 负零符号位）。
fn decompress_point(b: &[u8]) -> Option<Point> {
    if b.len() != 32 {
        return None;
    }
    let (y, _) = Fe::from_bytes_canonical_mod(b);
    let y2 = y.sq();
    let u = y2.sub(Fe::one());
    let v = y2.mul(fe_d()).add(Fe::one());
    let (x0, ok) = sqrt_ratio_nonneg(u, v);
    if !ok {
        return None;
    }
    let sign_bit = (b[31] >> 7) & 1;
    let x = if sign_bit == 1 { x0.neg() } else { x0 };
    Some(Point { x, y, z: Fe::one(), t: x.mul(y) })
}

fn sc_cmp(a: &[u64; 4], b: &[u64; 4]) -> std::cmp::Ordering {
    for i in (0..4).rev() {
        if a[i] != b[i] {
            return a[i].cmp(&b[i]);
        }
    }
    std::cmp::Ordering::Equal
}

fn sc_sub(a: &[u64; 4], b: &[u64; 4]) -> [u64; 4] {
    let mut out = [0u64; 4];
    let mut borrow = false;
    for i in 0..4 {
        let (d1, b1) = a[i].overflowing_sub(b[i]);
        let (d2, b2) = d1.overflowing_sub(borrow as u64);
        out[i] = d2;
        borrow = b1 || b2;
    }
    out
}

fn sc_add_mod(a: &[u64; 4], b: &[u64; 4]) -> [u64; 4] {
    // 前提：a, b < L（L < 2^253），故 a+b < 2^254，绝不溢出 256 位。
    let mut s = [0u64; 4];
    let mut carry = 0u128;
    for i in 0..4 {
        let v = a[i] as u128 + b[i] as u128 + carry;
        s[i] = (v & ((1u128 << 64) - 1)) as u64;
        carry = v >> 64;
    }
    debug_assert!(carry == 0);
    if sc_cmp(&s, &SC_L_LIMBS) != std::cmp::Ordering::Less {
        sc_sub(&s, &SC_L_LIMBS)
    } else {
        s
    }
}

fn sc_mul_mod(a: &[u64; 4], b: &[u64; 4]) -> [u64; 4] {
    let mut res = [0u64; 4];
    let mut cur = *a;
    for i in 0..256 {
        let bit = ((b[i / 64] >> (i % 64)) & 1) == 1;
        let m = 0u64.wrapping_sub(bit as u64);
        let sum = sc_add_mod(&res, &cur);
        for j in 0..4 {
            res[j] = (res[j] & !m) | (sum[j] & m);
        }
        cur = sc_add_mod(&cur, &cur);
    }
    res
}

fn sc_reduce_le(bytes: &[u8]) -> [u64; 4] {
    let mut r = [0u64; 4];
    for &byte in bytes.iter().rev() {
        for bit in (0..8).rev() {
            // r << 1（r < L < 2^253 不会溢出 4×64）
            let mut carry = 0u64;
            for limb in r.iter_mut() {
                let nc = *limb >> 63;
                *limb = (*limb << 1) | carry;
                carry = nc;
            }
            if ((byte >> bit) & 1) == 1 {
                r[0] |= 1;
            }
            if sc_cmp(&r, &SC_L_LIMBS) != std::cmp::Ordering::Less {
                r = sc_sub(&r, &SC_L_LIMBS);
            }
        }
    }
    r
}

fn sc_to_le32(s: &[u64; 4]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for i in 0..4 {
        out[i * 8..(i + 1) * 8].copy_from_slice(&s[i].to_le_bytes());
    }
    out
}

fn sc_from_le32(b: &[u8]) -> [u64; 4] {
    let mut out = [0u64; 4];
    for i in 0..4 {
        let mut w = [0u8; 8];
        w.copy_from_slice(&b[i * 8..(i + 1) * 8]);
        out[i] = u64::from_le_bytes(w);
    }
    out
}

fn sha512_multi(parts: &[&[u8]]) -> [u8; 64] {
    let mut h = Sha512::new();
    for p in parts {
        h.update(p);
    }
    let d = h.finalize();
    let mut out = [0u8; 64];
    out.copy_from_slice(&d);
    out
}

/// 验证 Ed25519 签名（对齐 Go `ed25519.Verify`；公钥非 32 字节或签名非 64 字节安全返回 `false`）。
pub fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    if public_key.len() != 32 || signature.len() != 64 {
        return false;
    }
    if signature[63] & 224 != 0 {
        return false;
    }
    let Some(a_point) = decompress_point(public_key) else {
        return false;
    };
    let s_limbs = sc_from_le32(&signature[32..]);
    if sc_cmp(&s_limbs, &SC_L_LIMBS) != std::cmp::Ordering::Less {
        return false;
    }
    let s_32 = sc_to_le32(&s_limbs);

    let hram = sha512_multi(&[&signature[..32], public_key, message]);
    let k_limbs = sc_reduce_le(&hram);
    let k_32 = sc_to_le32(&k_limbs);

    let minus_a = a_point.negate();
    let sb = Point::basepoint().scalar_mul(&s_32);
    let ka = minus_a.scalar_mul(&k_32);
    let r_calc = sb.add(&ka);
    r_calc.compress().as_slice() == &signature[..32]
}

/// 由 32 字节种子派生公钥（RFC 8032 §5.1.5/§5.1.6）。
pub fn public_key_from_seed(seed: &[u8; 32]) -> [u8; 32] {
    let h = sha512_multi(&[seed]);
    let mut a = [0u8; 32];
    a.copy_from_slice(&h[..32]);
    a[0] &= 248;
    a[31] &= 63;
    a[31] |= 64;
    Point::basepoint().scalar_mul(&a).compress()
}

/// 使用 32 字节种子对消息做确定性 RFC 8032 Ed25519 签名，返回 64 字节签名。
pub fn sign(seed: &[u8; 32], message: &[u8]) -> [u8; 64] {
    let h = sha512_multi(&[seed]);
    let mut a_clamped = [0u8; 32];
    a_clamped.copy_from_slice(&h[..32]);
    a_clamped[0] &= 248;
    a_clamped[31] &= 63;
    a_clamped[31] |= 64;

    let pk = Point::basepoint().scalar_mul(&a_clamped).compress();
    let mut hram_r_in = Vec::with_capacity(32 + message.len());
    hram_r_in.extend_from_slice(&h[32..]);
    hram_r_in.extend_from_slice(message);
    let h_r = Sha512::digest(&hram_r_in);
    let r_limbs = sc_reduce_le(&h_r);
    let r_32 = sc_to_le32(&r_limbs);
    let r_point = Point::basepoint().scalar_mul(&r_32).compress();

    let k_digest = sha512_multi(&[&r_point, &pk, message]);
    let k_limbs = sc_reduce_le(&k_digest);
    let a_limbs = sc_reduce_le(&a_clamped);
    let s_limbs = sc_add_mod(&r_limbs, &sc_mul_mod(&k_limbs, &a_limbs));
    let s_32 = sc_to_le32(&s_limbs);

    let mut sig = [0u8; 64];
    sig[..32].copy_from_slice(&r_point);
    sig[32..].copy_from_slice(&s_32);
    sig
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dehex(s: &str) -> Vec<u8> {
        hex::decode_simple(s)
    }

    // 轻量本地 hex 解码（不引入 hex crate）
    mod hex {
        pub fn decode_simple(s: &str) -> Vec<u8> {
            fn v(c: u8) -> u8 {
                match c {
                    b'0'..=b'9' => c - b'0',
                    b'a'..=b'f' => c - b'a' + 10,
                    b'A'..=b'F' => c - b'A' + 10,
                    _ => panic!("bad hex char"),
                }
            }
            let b = s.as_bytes();
            let mut out = Vec::with_capacity(b.len() / 2);
            for i in (0..b.len()).step_by(2) {
                out.push((v(b[i]) << 4) | v(b[i + 1]));
            }
            out
        }
    }

    #[test]
    fn basepoint_encoding_and_group_order_match_ed25519() {
        assert_eq!(
            Point::basepoint().compress().to_vec(),
            dehex("5866666666666666666666666666666666666666666666666666666666666666")
        );
        // [L]B = O（群阶验证）
        let l_bytes = sc_to_le32(&SC_L_LIMBS);
        let lb = Point::basepoint().scalar_mul(&l_bytes);
        assert_eq!(lb.compress(), Point::identity().compress());
    }

    #[test]
    fn point_add_double_identity_and_linear_relations() {
        let b = Point::basepoint();
        let p = b.scalar_mul(&{
            let mut s = [0u8; 32];
            s[..2].copy_from_slice(&12345u16.to_le_bytes());
            s
        });
        let q = b.scalar_mul(&{
            let mut s = [0u8; 32];
            s[1] = 99;
            s[0] = 7;
            s
        });
        assert_eq!(p.add(&q).compress(), q.add(&p).compress(), "加法交换律");
        assert_eq!(p.double().compress(), p.add(&p).compress(), "倍点等于自加");
        assert_eq!(p.add(&p.negate()).compress(), Point::identity().compress());
        assert_eq!(p.add(&Point::identity()).compress(), p.compress());
        // sqrt_ratio 非平方拒绝测试：曲线方程左右两侧闭环
        let p_dec = decompress_point(&p.compress()).expect("合法点可解压");
        assert_eq!(p_dec.compress(), p.compress());
        let mut on_b = vec![0u8; 32]; on_b[0] = 3;
        let mut off_b = vec![0u8; 32]; off_b[0] = 2;
        assert!(decompress_point(&on_b).is_some(), "y=3 应在曲线上可解压");
        assert!(decompress_point(&off_b).is_none(), "y=2 无平方根必须拒绝");
    }

    #[test]
    fn field_arithmetic_self_consistency() {
        let a = Fe::from_bytes_canonical_mod(&dehex("7f7296c3a3a36f21dfdc101c5581d6fd040376856c95d9dc1883ed6cace80ca7")).0;
        let b = Fe::from_bytes_canonical_mod(&dehex("e3e241d3ca309400584842e97537d556c1c9a8b4d30a925b43c55c6ca1b5320f")).0;
        let a = Fe([a.0[0], a.0[1], a.0[2], a.0[3], a.0[4]]);
        assert_eq!(a.mul(b).to_bytes(), b.mul(a).to_bytes());
        assert_eq!(a.add(b).sub(b).to_bytes(), a.to_bytes());
        assert_eq!(a.mul(a.invert()).to_bytes(), Fe::one().to_bytes());
    }

    #[test]
    fn go_cross_vectors_verify_all_match_go_ground_truth() {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("data/go_cross_vectors.json")).unwrap();
        let arr = v["verifyVectors"].as_array().unwrap();
        assert!(arr.len() >= 90, "向量数量必须 >= 90，实际 {}", arr.len());
        for item in arr {
            let name = item["name"].as_str().unwrap_or("?");
            let pk = dehex(item["pkHex"].as_str().unwrap());
            let sig = dehex(item["sigHex"].as_str().unwrap());
            let msg = dehex(item["msgHex"].as_str().unwrap());
            let expected = item["valid"].as_bool().unwrap();
            let got = verify(&pk, &msg, &sig);
            assert_eq!(got, expected, "向量 {name} 与 Go ed25519.Verify 不一致：got={got} expected={expected}");
        }
    }

    #[test]
    fn go_cross_vectors_sign_byte_identical_to_go() {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("data/go_cross_vectors.json")).unwrap();
        let arr = v["signVectors"].as_array().unwrap();
        assert!(arr.len() >= 40);
        for item in arr {
            let seed: [u8; 32] = dehex(item["seedHex"].as_str().unwrap()).try_into().unwrap();
            let pk = dehex(item["pkHex"].as_str().unwrap());
            let msg = dehex(item["msgHex"].as_str().unwrap());
            let expected_sig = dehex(item["sigHex"].as_str().unwrap());
            assert_eq!(public_key_from_seed(&seed).to_vec(), pk, "公钥派生不一致");
            let sig = sign(&seed, &msg);
            assert_eq!(sig.to_vec(), expected_sig, "Rust 签名与 Go ed25519.Sign 输出不一致");
            assert!(verify(&pk, &msg, &sig), "自签自验必须通过");
        }
    }

    #[test]
    fn wrong_lengths_and_random_garbage_never_panic() {
        for plen in [0usize, 1, 16, 31, 33, 64] {
            for slen in [0usize, 1, 32, 63, 65, 128] {
                let pk = vec![0xabu8; plen];
                let sig = vec![0x55u8; slen];
                assert!(!verify(&pk, b"hello", &sig), "长度非法必须拒绝且不 panic");
            }
        }
        // 固定种子构造 200 组随机 32/64 字节畸形输入（仅确认不 panic）
        let mut seed = 0x12345678u64;
        for _ in 0..200 {
            let mut pk = [0u8; 32];
            let mut sig = [0u8; 64];
            for b in pk.iter_mut().chain(sig.iter_mut()) {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                *b = (seed >> 32) as u8;
            }
            let _ = verify(&pk, b"probe", &sig);
        }
    }

    #[test]
    fn deterministic_sign_large_message_and_public_key_consistency() {
        let mut seed = [0u8; 32];
        for (i, b) in seed.iter_mut().enumerate() { *b = (i * 37) as u8; }
        let msg: Vec<u8> = (0..65536).map(|i| ((i * 131 + 17) & 0xff) as u8).collect();
        let pk = public_key_from_seed(&seed);
        let s1 = sign(&seed, &msg);
        let s2 = sign(&seed, &msg);
        assert_eq!(s1, s2, "RFC 8032 确定性签名必须逐字节相同");
        assert!(verify(&pk, &msg, &s1));
        assert!(!verify(&pk, &msg[..msg.len() - 1], &s1), "少一字节消息验签必失败");
    }

    #[test]
    fn identity_pubkey_and_s_malleability_vectors_covered() {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("data/go_cross_vectors.json")).unwrap();
        let arr = v["verifyVectors"].as_array().unwrap();
        // 确保测试集确实包含低阶公钥（crafted cofactorless 被 Go 接受）与普通签名拒绝案例
        let names: Vec<&str> = arr.iter().map(|x| x["name"].as_str().unwrap()).collect();
        assert!(names.iter().any(|n| n.starts_with("loworder-") && n.contains("crafted")));
        assert_eq!(arr.len(), 99);
        assert_eq!(arr.iter().filter(|x| x["valid"].as_bool().unwrap()).count(), 76);
        assert_eq!(arr.iter().filter(|x| !x["valid"].as_bool().unwrap()).count(), 23);
        for named in [
            ("baseline-valid", true),
            ("S-equals-L", false),
            ("S-equals-L-plus-1", false),
            ("R-identity-y1", false),
            ("R-y-equals-p-noncanon", false),
            ("tampered-msg", false),
            ("rfc8032-1", true),
        ] {
            let row = arr.iter().find(|x| x["name"].as_str() == Some(named.0))
                .unwrap_or_else(|| panic!("缺少命名向量 {}", named.0));
            assert_eq!(row["valid"].as_bool().unwrap(), named.1, "Go 对 {} 的判定不符合预期", named.0);
        }
    }
}
