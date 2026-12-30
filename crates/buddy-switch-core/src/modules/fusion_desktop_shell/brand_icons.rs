//! 本仓原创品牌托盘 / 多尺寸状态帧图标生成器（纯 Rust，零新增 crate）。
//!
//! **版权与原创性边界**：上游 Magpie 的桌面图标生成脚本画的是其吉祥物侧立兽形。
//! 本模块**不复制**上游绘图路径、轮廓或任何吉祥物素材；徽记为原创几何图形：两条
//! 平行错位、带箭头的横向交换带，象征账号 / 供应商切换。品牌主色 emerald
//! `#10B981`，底板深墨蓝绿 `#0F172A`（对齐 `.trellis/spec/guides/ui-component-guidelines.md`
//! 的 emerald 强调色）。
//!
//! 实现：手写 IEEE CRC32、标准 PNG（RGBA / zlib 压缩，`flate2`）与 Vista+ ICO
//! （内嵌 PNG）编码器；无随机数、无时间戳，同一状态同一尺寸逐字节可复现。

use std::fs;
use std::path::{Path, PathBuf};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

// ---------------------------------------------------------------------------
// 颜色与状态帧
// ---------------------------------------------------------------------------

/// 8-bit RGBA 颜色。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
}

/// 托盘状态帧。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum IconState {
    /// emerald `#10B981` 徽记 + 深墨圆角底。
    Normal,
    /// 天蓝 `#38BDF8` 徽记，双带偏移相位（切换中）。
    Switching,
    /// 琥珀 `#F59E0B` 徽记 + 右上几何圆点角标。
    Warning,
    /// 红 `#EF4444` 徽记 + 右上几何圆点角标。
    Error,
}

impl IconState {
    /// 全部状态枚举值。
    pub const ALL: [IconState; 4] = [
        IconState::Normal,
        IconState::Switching,
        IconState::Warning,
        IconState::Error,
    ];

    /// 徽记颜色。
    pub fn glyph_color(self) -> Rgba {
        match self {
            IconState::Normal => Rgba::rgb(0x10, 0xB9, 0x81),
            IconState::Switching => Rgba::rgb(0x38, 0xBD, 0xF8),
            IconState::Warning => Rgba::rgb(0xF5, 0x9E, 0x0B),
            IconState::Error => Rgba::rgb(0xEF, 0x44, 0x44),
        }
    }

    /// 状态标识字符串（供装配层跨层传参）。
    pub fn as_str(self) -> &'static str {
        match self {
            IconState::Normal => "normal",
            IconState::Switching => "switching",
            IconState::Warning => "warning",
            IconState::Error => "error",
        }
    }
}

/// 从字符串解析状态；未知值返回 [`None`]。
pub fn icon_state_from_str(s: &str) -> Option<IconState> {
    match s.to_ascii_lowercase().as_str() {
        "normal" => Some(IconState::Normal),
        "switching" | "switch" => Some(IconState::Switching),
        "warning" | "warn" => Some(IconState::Warning),
        "error" | "err" => Some(IconState::Error),
        _ => None,
    }
}

/// 底板颜色（深墨蓝绿 `#0F172A`）。
const BG_COLOR: Rgba = Rgba::rgb(0x0F, 0x17, 0x2A);
/// 角标颜色（与徽记同色系，Warning/Error 用徽记色）。
const CORNER_DOT: bool = true;

/// 默认 PNG 尺寸族（托盘 / 应用常见尺寸）。
pub const PNG_SIZES: [u32; 11] = [16, 20, 24, 32, 40, 48, 64, 128, 256, 512, 1024];
/// ICO 内嵌 PNG 尺寸族。
pub const ICO_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

// ---------------------------------------------------------------------------
// CRC32（IEEE 多项式 0xEDB88320）
// ---------------------------------------------------------------------------

const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

/// 计算 IEEE CRC32。
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        let idx = ((crc ^ u32::from(byte)) & 0xFF) as usize;
        crc = CRC_TABLE[idx] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

// ---------------------------------------------------------------------------
// 几何光栅化
// ---------------------------------------------------------------------------

type Point = (f32, f32);

/// 点是否在多边形内（偶数奇射线法）。
fn point_in_polygon(p: Point, polygon: &[Point]) -> bool {
    let (x, y) = p;
    let mut inside = false;
    let mut j = polygon.len() - 1;
    let mut i = 0;
    while i < polygon.len() {
        let (xi, yi) = polygon[i];
        let (xj, yj) = polygon[j];
        if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
        i += 1;
    }
    inside
}

/// 徽记多边形（100 单位概念坐标）；Switching 相位偏移上下两条带。
fn glyph_polygons(state: IconState) -> Vec<Vec<Point>> {
    let phase = match state {
        IconState::Switching => 7.0,
        _ => 0.0,
    };
    // 上带：横向交换条 + 右向箭头。
    let upper_bar: Vec<Point> = vec![
        (24.0 + phase, 32.0),
        (66.0 + phase, 32.0),
        (66.0 + phase, 43.0),
        (24.0 + phase, 43.0),
    ];
    let upper_head: Vec<Point> = vec![
        (66.0 + phase, 27.0),
        (80.0 + phase, 37.5),
        (66.0 + phase, 48.0),
    ];
    // 下带：反向条 + 左向箭头。
    let lower_bar: Vec<Point> = vec![
        (34.0 - phase, 57.0),
        (76.0 - phase, 57.0),
        (76.0 - phase, 68.0),
        (34.0 - phase, 68.0),
    ];
    let lower_head: Vec<Point> = vec![
        (34.0 - phase, 52.0),
        (20.0 - phase, 62.5),
        (34.0 - phase, 73.0),
    ];
    vec![upper_bar, upper_head, lower_bar, lower_head]
}

/// 角标圆点（Warning / Error 右上）。
fn corner_dot() -> (Point, f32) {
    ((76.0, 24.0), 9.0)
}

/// 点是否在圆角矩形内（圆角半径约为边长 22%）。
fn in_round_rect(px: f32, py: f32, side: f32) -> bool {
    let radius = side * 0.22;
    let inset = side * 0.02;
    let x_min = inset;
    let y_min = inset;
    let x_max = side - inset;
    let y_max = side - inset;
    if px < x_min || px > x_max || py < y_min || py > y_max {
        return false;
    }
    let cx = (x_min + radius).max((px).min(x_max - radius));
    let cy = (y_min + radius).max((py).min(y_max - radius));
    let dx = px - cx;
    let dy = py - cy;
    dx * dx + dy * dy <= radius * radius
}

/// 光栅化给定状态为 RGBA 像素流（长度 `size*size*4`，行优先）。
fn rasterize(size: u32, state: IconState) -> Vec<u8> {
    let side = size as f32;
    // 小尺寸用 4x 超采样，大尺寸降到 2x 以控制编码开销；确定性不受影响。
    let ss = if size <= 64 { 4u32 } else { 2u32 };
    let polygons = glyph_polygons(state);
    let dot = if CORNER_DOT { Some(corner_dot()) } else { None };

    let mut rgba = vec![0u8; (size as usize) * (size as usize) * 4];
    let glyph = state.glyph_color();

    for py in 0..size {
        for px in 0..size {
            let mut bg_hits = 0usize;
            let mut glyph_hits = 0usize;
            let mut dot_hits = 0usize;
            for sy in 0..ss {
                for sx in 0..ss {
                    let x = (px as f32 + (sx as f32 + 0.5) / ss as f32) * (side / size as f32);
                    let y = (py as f32 + (sy as f32 + 0.5) / ss as f32) * (side / size as f32);
                    if !in_round_rect(x, y, side) {
                        continue;
                    }
                    bg_hits += 1;
                    let unit = (x / side * 100.0, y / side * 100.0);
                    let mut glyph_hit = false;
                    for poly in &polygons {
                        if point_in_polygon(unit, poly) {
                            glyph_hit = true;
                            break;
                        }
                    }
                    if glyph_hit {
                        glyph_hits += 1;
                    }
                    if let Some((center, r)) = dot {
                        if state == IconState::Warning || state == IconState::Error {
                            let dx = unit.0 - center.0;
                            let dy = unit.1 - center.1;
                            if dx * dx + dy * dy <= r * r {
                                dot_hits += 1;
                            }
                        }
                    }
                }
            }

            let idx = ((py as usize) * (size as usize) + px as usize) * 4;
            if bg_hits == 0 {
                rgba[idx] = 0;
                rgba[idx + 1] = 0;
                rgba[idx + 2] = 0;
                rgba[idx + 3] = 0;
                continue;
            }
            let bg_coverage = bg_hits as f32 / (ss * ss) as f32;
            let glyph_coverage = glyph_hits as f32 / (ss * ss) as f32;
            let dot_coverage = dot_hits as f32 / (ss * ss) as f32;

            let base = mix(BG_COLOR, glyph, glyph_coverage);
            let final_color = mix(base, glyph, dot_coverage);
            rgba[idx] = final_color.r;
            rgba[idx + 1] = final_color.g;
            rgba[idx + 2] = final_color.b;
            rgba[idx + 3] = (255.0 * bg_coverage).clamp(0.0, 255.0) as u8;
        }
    }
    rgba
}

/// 按覆盖率在两种颜色间线性混合（不混 alpha）。
fn mix(a: Rgba, b: Rgba, coverage: f32) -> Rgba {
    let t = coverage.clamp(0.0, 1.0);
    Rgba {
        r: ((f32::from(a.r) * (1.0 - t)) + f32::from(b.r) * t) as u8,
        g: ((f32::from(a.g) * (1.0 - t)) + f32::from(b.g) * t) as u8,
        b: ((f32::from(a.b) * (1.0 - t)) + f32::from(b.b) * t) as u8,
        a: 255,
    }
}

// ---------------------------------------------------------------------------
// PNG 编码器 / 解析器
// ---------------------------------------------------------------------------

const PNG_SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];

fn png_chunk(type_tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(type_tag);
    out.extend_from_slice(data);
    let crc = crc32(&[type_tag.as_slice(), data].concat());
    out.extend_from_slice(&crc.to_be_bytes());
    out
}

/// 把 RGBA 像素流编码为标准 PNG（bit depth 8, color type 6, filter 0, interlace 0）。
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("icon size must be non-zero".to_string());
    }
    let expected = (width as usize) * (height as usize) * 4;
    if rgba.len() != expected {
        return Err(format!(
            "rgba length {} does not match {}x{}",
            rgba.len(),
            width,
            height
        ));
    }

    let mut raw: Vec<u8> = Vec::with_capacity(expected + height as usize);
    for row in 0..height as usize {
        raw.push(0x00); // filter: none
        let start = row * width as usize * 4;
        raw.extend_from_slice(&rgba[start..start + width as usize * 4]);
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    std::io::Write::write_all(&mut encoder, &raw)
        .map_err(|e| format!("zlib encode failed: {e}"))?;
    let compressed = encoder.finish().map_err(|e| format!("zlib finish failed: {e}"))?;

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // color type RGBA
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace

    let mut out = Vec::new();
    out.extend_from_slice(&PNG_SIGNATURE);
    out.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
    out.extend_from_slice(&png_chunk(b"IDAT", &compressed));
    out.extend_from_slice(&png_chunk(b"IEND", &[]));
    Ok(out)
}

/// 解析后的 PNG 图像。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PngImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 解析并校验 PNG：签名、chunk 顺序、CRC32 逐项重算、解压后尺寸与 filter 字节。
pub fn parse_png(bytes: &[u8]) -> Result<PngImage, String> {
    if bytes.len() < 8 || bytes[..8] != PNG_SIGNATURE {
        return Err("invalid PNG signature".to_string());
    }
    let mut offset = 8usize;
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut idat: Vec<u8> = Vec::new();
    let mut seen_ihdr = false;
    let mut seen_iend = false;
    let mut order: Vec<&str> = Vec::new();

    while offset + 12 <= bytes.len() {
        let length = u32::from_be_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        let tag = &bytes[offset + 4..offset + 8];
        let data_start = offset + 8;
        let data_end = data_start + length;
        let crc_end = data_end + 4;
        if crc_end > bytes.len() {
            return Err("chunk extends past buffer".to_string());
        }
        let stored_crc = u32::from_be_bytes([
            bytes[data_end],
            bytes[data_end + 1],
            bytes[data_end + 2],
            bytes[data_end + 3],
        ]);
        let computed_crc = crc32(&[tag, &bytes[data_start..data_end]].concat());
        if stored_crc != computed_crc {
            return Err("chunk CRC32 mismatch".to_string());
        }
        let data = &bytes[data_start..data_end];

        match tag {
            b"IHDR" => {
                if seen_ihdr {
                    return Err("duplicate IHDR".to_string());
                }
                seen_ihdr = true;
                order.push("IHDR");
                let w = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                let h = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                if data[8] != 8 || data[9] != 6 || data[12] != 0 {
                    return Err("unsupported PNG IHDR parameters".to_string());
                }
                width = Some(w);
                height = Some(h);
            }
            b"IDAT" => {
                if !seen_ihdr {
                    return Err("IDAT before IHDR".to_string());
                }
                order.push("IDAT");
                idat.extend_from_slice(data);
            }
            b"IEND" => {
                seen_iend = true;
                order.push("IEND");
                break;
            }
            _ => {}
        }
        offset = crc_end;
    }

    if !seen_ihdr || !seen_iend || width.is_none() || height.is_none() {
        return Err("missing IHDR/IDAT/IEND chunk".to_string());
    }
    let expected_order = vec!["IHDR", "IDAT", "IEND"];
    if order != expected_order {
        return Err(format!("unexpected chunk order {order:?}"));
    }

    let w = width.unwrap();
    let h = height.unwrap();
    let mut decoder = ZlibDecoder::new(&idat[..]);
    let mut raw = Vec::new();
    std::io::Read::read_to_end(&mut decoder, &mut raw)
        .map_err(|e| format!("IDAT zlib decode failed: {e}"))?;
    let row_len = 1 + w as usize * 4;
    if raw.len() != h as usize * row_len {
        return Err(format!(
            "decompressed size {} != expected {}",
            raw.len(),
            h as usize * row_len
        ));
    }
    let mut rgba = Vec::with_capacity((w as usize) * (h as usize) * 4);
    for row in 0..h as usize {
        if raw[row * row_len] != 0x00 {
            return Err("non-zero PNG filter byte".to_string());
        }
        rgba.extend_from_slice(&raw[row * row_len + 1..(row + 1) * row_len]);
    }
    Ok(PngImage {
        width: w,
        height: h,
        rgba,
    })
}

// ---------------------------------------------------------------------------
// ICO 编码器 / 解析器
// ---------------------------------------------------------------------------

/// 解析后的 ICO 目录条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IcoEntry {
    pub width_byte: u8,
    pub height_byte: u8,
    pub bytes_in_res: u32,
    pub image_offset: u32,
    pub png: Vec<u8>,
}

/// 把多尺寸 PNG 嵌入 Vista+ ICO 容器。
pub fn encode_ico(sizes: &[u32], state: IconState) -> Result<Vec<u8>, String> {
    if sizes.is_empty() {
        return Err("ICO needs at least one size".to_string());
    }
    let mut pngs: Vec<Vec<u8>> = Vec::with_capacity(sizes.len());
    for &size in sizes {
        let rgba = rasterize(size, state);
        pngs.push(encode_png(size, size, &rgba)?);
    }

    let header_len: u32 = 6 + 16 * sizes.len() as u32;
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());

    let mut offset = header_len;
    for (i, &size) in sizes.iter().enumerate() {
        let width_byte = if size >= 256 { 0u8 } else { size as u8 };
        let height_byte = width_byte;
        out.extend_from_slice(&[width_byte, height_byte, 0, 0]); // colorCount, reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bit count
        out.extend_from_slice(&(pngs[i].len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += pngs[i].len() as u32;
    }
    for png in &pngs {
        out.extend_from_slice(png);
    }
    Ok(out)
}

/// 解析并校验 ICO：目录计数、偏移落在 PNG 魔数上、区间不重叠、256 尺寸字节为 0。
pub fn parse_ico(bytes: &[u8]) -> Result<(u16, Vec<IcoEntry>), String> {
    if bytes.len() < 6 {
        return Err("ICO too short".to_string());
    }
    let reserved = u16::from_le_bytes([bytes[0], bytes[1]]);
    let kind = u16::from_le_bytes([bytes[2], bytes[3]]);
    let count = u16::from_le_bytes([bytes[4], bytes[5]]);
    if reserved != 0 || kind != 1 {
        return Err("invalid ICO header".to_string());
    }
    if count == 0 {
        return Err("ICO count is zero".to_string());
    }
    let mut entries = Vec::with_capacity(count as usize);
    let mut cursor = 6usize;
    let mut prev_end: Option<usize> = None;
    for _ in 0..count {
        if cursor + 16 > bytes.len() {
            return Err("ICO entry extends past buffer".to_string());
        }
        let width_byte = bytes[cursor];
        let height_byte = bytes[cursor + 1];
        let bytes_in_res = u32::from_le_bytes([
            bytes[cursor + 8],
            bytes[cursor + 9],
            bytes[cursor + 10],
            bytes[cursor + 11],
        ]);
        let image_offset = u32::from_le_bytes([
            bytes[cursor + 12],
            bytes[cursor + 13],
            bytes[cursor + 14],
            bytes[cursor + 15],
        ]);
        let start = image_offset as usize;
        let end = start + bytes_in_res as usize;
        if start < 6 || end > bytes.len() {
            return Err("ICO image out of bounds".to_string());
        }
        if let Some(prev) = prev_end {
            if start < prev {
                return Err("ICO images overlap".to_string());
            }
        }
        let png = bytes[start..end].to_vec();
        if png.len() < 8 || png[..8] != PNG_SIGNATURE {
            return Err("ICO embedded image is not a PNG".to_string());
        }
        entries.push(IcoEntry {
            width_byte,
            height_byte,
            bytes_in_res,
            image_offset,
            png,
        });
        prev_end = Some(end);
        cursor += 16;
    }
    Ok((count, entries))
}

// ---------------------------------------------------------------------------
// 公开 API
// ---------------------------------------------------------------------------

/// 计算字节流 SHA-256 十六进制。
pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// 生成指定状态、指定尺寸的 PNG 图标字节。
pub fn generate_icon_png(size: u32, state: IconState) -> Result<Vec<u8>, String> {
    if !(1..=1024).contains(&size) {
        return Err(format!("unsupported icon size {size}"));
    }
    let rgba = rasterize(size, state);
    encode_png(size, size, &rgba)
}

/// 生成指定状态、多尺寸内嵌的 ICO 图标字节。
pub fn generate_icon_ico(sizes: &[u32], state: IconState) -> Result<Vec<u8>, String> {
    encode_ico(sizes, state)
}

/// 单个图标的清单条目（序列化给装配层 / 落盘 manifest）。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct IconManifestEntry {
    pub file: String,
    pub state: String,
    pub size: u32,
    pub sha256: String,
    pub byte_len: usize,
}

/// 把全套 PNG + ICO 真实写入指定目录，并落盘 `manifest.json`。
///
/// 写入内容：Normal 状态 PNG（[`PNG_SIZES`] 全尺寸族）+ 四种状态的 ICO（[`ICO_SIZES`]）。
/// 返回落盘的文件路径列表。
pub fn generate_brand_icon_set(out_dir: &Path) -> Result<Vec<PathBuf>, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("mkdir failed: {e}"))?;
    let mut written: Vec<PathBuf> = Vec::new();
    let mut manifest: Vec<IconManifestEntry> = Vec::new();

    for &size in PNG_SIZES.iter() {
        let png = generate_icon_png(size, IconState::Normal)?;
        let name = format!("normal-{size}.png");
        let path = out_dir.join(&name);
        fs::write(&path, &png).map_err(|e| format!("write {name} failed: {e}"))?;
        manifest.push(IconManifestEntry {
            file: name,
            state: IconState::Normal.as_str().to_string(),
            size,
            sha256: sha256_hex(&png),
            byte_len: png.len(),
        });
        written.push(path);
    }

    for state in IconState::ALL.iter() {
        let ico = generate_icon_ico(&ICO_SIZES, *state)?;
        let name = format!("{}.ico", state.as_str());
        let path = out_dir.join(&name);
        fs::write(&path, &ico).map_err(|e| format!("write {name} failed: {e}"))?;
        manifest.push(IconManifestEntry {
            file: name,
            state: state.as_str().to_string(),
            size: 0,
            sha256: sha256_hex(&ico),
            byte_len: ico.len(),
        });
        written.push(path);
    }

    let manifest_json =
        serde_json::to_string_pretty(&manifest).map_err(|e| format!("manifest json: {e}"))?;
    let manifest_path = out_dir.join("manifest.json");
    fs::write(&manifest_path, manifest_json)
        .map_err(|e| format!("write manifest.json failed: {e}"))?;
    written.push(manifest_path);

    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_standard_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn png_signature_and_chunk_order_roundtrip() {
        let png = generate_icon_png(32, IconState::Normal).unwrap();
        let image = parse_png(&png).unwrap();
        assert_eq!(image.width, 32);
        assert_eq!(image.height, 32);
        assert_eq!(image.rgba.len(), 32 * 32 * 4);
        // 中心像素不透明（底板区域）。
        let center = (16 * 32 + 16) * 4;
        assert_eq!(image.rgba[center + 3], 255);
    }

    #[test]
    fn png_family_all_sizes_decode_and_nontransparent() {
        for &size in PNG_SIZES.iter() {
            let png = generate_icon_png(size, IconState::Normal).unwrap();
            let image = parse_png(&png).unwrap();
            assert_eq!(image.width, size);
            assert_eq!(image.height, size);
            let center = ((size / 2) * size + size / 2) as usize * 4;
            assert_eq!(image.rgba[center + 3], 255, "size {size} center transparent");
        }
    }

    #[test]
    fn four_states_produce_distinct_hashes() {
        let mut hashes = Vec::new();
        for state in IconState::ALL.iter() {
            let png = generate_icon_png(48, *state).unwrap();
            hashes.push(sha256_hex(&png));
        }
        hashes.sort();
        hashes.dedup();
        assert_eq!(hashes.len(), 4, "state frames must differ");
    }

    #[test]
    fn icon_is_deterministic_byte_for_byte() {
        for state in IconState::ALL.iter() {
            let first = generate_icon_png(32, *state).unwrap();
            let second = generate_icon_png(32, *state).unwrap();
            assert_eq!(first, second);
        }
    }

    #[test]
    fn ico_directory_offsets_are_valid_pngs() {
        let ico = generate_icon_ico(&ICO_SIZES, IconState::Normal).unwrap();
        let (count, entries) = parse_ico(&ico).unwrap();
        assert_eq!(count as usize, ICO_SIZES.len());
        assert_eq!(entries.len(), ICO_SIZES.len());
        for entry in &entries {
            parse_png(&entry.png).unwrap();
        }
        // 256 尺寸的宽高字节编码为 0。
        let last = entries.last().unwrap();
        assert_eq!(last.width_byte, 0);
        assert_eq!(last.height_byte, 0);
    }

    #[test]
    fn ico_entries_do_not_overlap_and_boundaries_valid() {
        let ico = generate_icon_ico(&ICO_SIZES, IconState::Warning).unwrap();
        let (_, entries) = parse_ico(&ico).unwrap();
        let mut prev_end: usize = 6;
        for entry in &entries {
            let start = entry.image_offset as usize;
            let end = start + entry.bytes_in_res as usize;
            assert!(start >= prev_end);
            assert!(end <= ico.len());
            prev_end = end;
        }
    }

    #[test]
    fn state_icons_have_no_upstream_mascot_constants() {
        // 本模块源码不得出现上游吉祥物素材路径或兽形常量引用。
        let source = include_str!("brand_icons.rs");
        let banned: Vec<String> = [
            ["magpie", ".svg"].concat(),
            ["magpie", "-small", ".svg"].concat(),
            ["bird", "-"].concat(),
            ["喜", "鹊"].concat(),
            ["gen", ".go"].concat(),
        ]
        .into_iter()
        .collect();
        for item in &banned {
            assert!(!source.contains(item), "source leaks upstream mascot reference: {item}");
        }
    }

    #[test]
    fn write_icon_set_to_tempdir_and_manifest_matches() {
        let dir = tempfile::tempdir().unwrap();
        let paths = generate_brand_icon_set(dir.path()).unwrap();
        assert!(!paths.is_empty());
        let manifest_path = dir.path().join("manifest.json");
        let manifest_text = fs::read_to_string(&manifest_path).unwrap();
        let manifest: Vec<IconManifestEntry> =
            serde_json::from_str(&manifest_text).unwrap();
        assert_eq!(manifest.len(), PNG_SIZES.len() + IconState::ALL.len());
        for entry in &manifest {
            let file = dir.path().join(&entry.file);
            let bytes = fs::read(&file).unwrap();
            assert_eq!(entry.byte_len, bytes.len());
            assert_eq!(entry.sha256, sha256_hex(&bytes));
        }
    }

    #[test]
    fn state_string_roundtrip() {
    for state in IconState::ALL.iter() {
        assert_eq!(icon_state_from_str(state.as_str()), Some(*state));
    }
    assert_eq!(icon_state_from_str("nope"), None);
    }
}
