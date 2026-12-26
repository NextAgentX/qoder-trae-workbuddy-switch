//! 图片文字脱敏（对齐 Magpie `internal/imgmask`）：本机 OCR 读图 -> 用文本规则找出敏感值
//! -> 在对应词框上涂黑覆盖 -> 重新编码为 PNG，保持图片可发送且尺寸不变。
//!
//! 文字识别只在本机进行（Windows 使用系统自带 `Windows.Media.Ocr`，其余系统暂返回 unread），
//! 不调用任何外部服务。读不出文字的图片按 Magpie 语义保持原样（不谎称已脱敏）。

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;

use super::engine::{mask, Hit, MaskOptions};

/// Magpie `imgmask.MaxPixels`。
const MAX_PIXELS: u64 = 64 << 20;

#[derive(Debug, Clone)]
pub struct ImageMaskOutcome {
    pub media_type: String,
    pub data_base64: String,
    pub changed: bool,
    pub hits: Vec<Hit>,
    pub blocked: bool,
    /// 图片文字读取失败的原因；此时原图保持不变（诊断 / 后续 UI 可读取）。
    #[allow(dead_code)]
    pub unread: Option<String>,
}

impl ImageMaskOutcome {
    fn untouched(media_type: &str, data: &str, unread: Option<String>) -> Self {
        Self {
            media_type: media_type.to_string(),
            data_base64: data.to_string(),
            changed: false,
            hits: Vec::new(),
            blocked: false,
            unread,
        }
    }
}

/// 拆 `data:image/png;base64,xxxx` 形式的 data URL。
pub fn split_data_url(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    let media = meta.strip_suffix(";base64")?;
    if !media.starts_with("image/") {
        return None;
    }
    Some((media, data))
}

/// 对 base64 图片执行 OCR + 文本规则 + 涂黑。任何识别失败都返回原图并带 `unread` 原因。
pub fn mask_image_base64(media_type: &str, data_b64: &str, opts: &MaskOptions) -> ImageMaskOutcome {
    let media = media_type.to_ascii_lowercase();
    if !media.starts_with("image/") {
        return ImageMaskOutcome::untouched(media_type, data_b64, None);
    }
    let bytes = match decode_base64(data_b64) {
        Some(b) => b,
        None => {
            return ImageMaskOutcome::untouched(
                media_type,
                data_b64,
                Some("图片 base64 无法解码".to_string()),
            )
        }
    };
    let reader = match image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format()
    {
        Ok(r) => r,
        Err(e) => {
            return ImageMaskOutcome::untouched(
                media_type,
                data_b64,
                Some(format!("图片格式无法读取: {e}")),
            )
        }
    };
    let (w, h) = match reader.into_dimensions() {
        Ok(d) => d,
        Err(e) => {
            return ImageMaskOutcome::untouched(
                media_type,
                data_b64,
                Some(format!("图片尺寸无法读取: {e}")),
            )
        }
    };
    if w == 0 || h == 0 || (w as u64).saturating_mul(h as u64) > MAX_PIXELS {
        return ImageMaskOutcome::untouched(
            media_type,
            data_b64,
            Some(format!("图片尺寸 {w}×{h} 超出本机识别上限")),
        );
    }

    let words = match ocr_words(&bytes) {
        Ok(words) => words,
        Err(e) => return ImageMaskOutcome::untouched(media_type, data_b64, Some(e)),
    };
    if words.is_empty() {
        return ImageMaskOutcome::untouched(media_type, data_b64, None);
    }

    // OCR 文本按词过文本规则；不能识别的图像字段上下文清空（和 Magpie `Drawn` 一致）。
    let mut word_opts = opts.clone();
    word_opts.field_name = None;
    let mut hits: Vec<Hit> = Vec::new();
    let mut boxes = Vec::new();
    for word in &words {
        if word.text.trim().is_empty() {
            continue;
        }
        let result = mask(&word.text, &word_opts);
        if result.hits.is_empty() {
            continue;
        }
        let should_cover = result.hits.iter().any(|h| {
            h.action == "mask" || (h.action != "warn" && h.action != "block")
        });
        hits.extend(result.hits.iter().cloned());
        if should_cover {
            boxes.push(word.rect);
        }
    }
    let blocked = hits.iter().any(|h| h.action == "block");
    if hits.is_empty() {
        return ImageMaskOutcome::untouched(media_type, data_b64, None);
    }
    if boxes.is_empty() {
        // 全部是 warn / block：warn 不涂，block 由调用方直接拒绝请求。
        return ImageMaskOutcome {
            media_type: media_type.to_string(),
            data_base64: data_b64.to_string(),
            changed: false,
            hits,
            blocked,
            unread: None,
        };
    }

    let img = match image::load_from_memory_with_format(&bytes, image::guess_format(&bytes).unwrap_or(image::ImageFormat::Png)) {
        Ok(img) => img.to_rgba8(),
        Err(_) => match image::load_from_memory(&bytes) {
            Ok(img) => img.to_rgba8(),
            Err(e) => {
                return ImageMaskOutcome::untouched(
                    media_type,
                    data_b64,
                    Some(format!("图片像素解码失败: {e}")),
                )
            }
        },
    };
    let mut out = img;
    let (iw, ih) = out.dimensions();
    for rect in boxes {
        let pad = 2u32;
        let x0 = rect.x.saturating_sub(pad).min(iw);
        let y0 = rect.y.saturating_sub(pad).min(ih);
        let x1 = rect.x.saturating_add(rect.w).saturating_add(pad).min(iw);
        let y1 = rect.y.saturating_add(rect.h).saturating_add(pad).min(ih);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        for y in y0..y1 {
            for x in x0..x1 {
                out.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
            }
        }
    }
    let mut png = std::io::Cursor::new(Vec::new());
    let parser = image::codecs::png::PngEncoder::new(&mut png);
    use image::ImageEncoder as _;
    if let Err(e) = parser.write_image(
        out.as_raw(),
        iw,
        ih,
        image::ExtendedColorType::Rgba8,
    ) {
        return ImageMaskOutcome::untouched(
            media_type,
            data_b64,
            Some(format!("脱敏图片编码失败: {e}")),
        );
    }
    ImageMaskOutcome {
        media_type: "image/png".to_string(),
        data_base64: STANDARD.encode(png.into_inner()),
        changed: true,
        hits,
        blocked,
        unread: None,
    }
}

fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let trimmed: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    STANDARD
        .decode(&trimmed)
        .ok()
        .or_else(|| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&trimmed).ok())
}

#[derive(Debug, Clone)]
struct OcrWord {
    text: String,
    rect: PixelRect,
}

#[derive(Debug, Clone, Copy)]
struct PixelRect {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

fn decode_to_rgba(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("图片格式无法读取: {e}"))?;
    let img = reader
        .decode()
        .map_err(|e| format!("图片像素解码失败: {e}"))?;
    Ok(img.to_rgba8())
}

#[cfg(windows)]
fn ocr_words(bytes: &[u8]) -> Result<Vec<OcrWord>, String> {
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Security::Cryptography::CryptographicBuffer;
    use windows::Win32::System::WinRT::{
        RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED,
    };
    use windows::core::HSTRING;

    let initialized = unsafe { RoInitialize(RO_INIT_MULTITHREADED).is_ok() };
    let result = (|| -> Result<Vec<OcrWord>, String> {
        let engine = {
            let mut engine = None;
            if let Ok(lang) = Language::CreateLanguage(&HSTRING::from("en-US")) {
                if OcrEngine::IsLanguageSupported(&lang).unwrap_or(false) {
                    engine = OcrEngine::TryCreateFromLanguage(&lang).ok();
                }
            }
            engine
                .or_else(|| OcrEngine::TryCreateFromUserProfileLanguages().ok())
                .ok_or_else(|| "当前 Windows 没有可用的 OCR 语言包".to_string())?
        };
        let max_dim = OcrEngine::MaxImageDimension().unwrap_or(10000).max(1);
        let img = decode_to_rgba(bytes)?;
        let (w, h) = img.dimensions();
        let longest = w.max(h);
        let (src, scale_x, scale_y) = if longest > max_dim {
            let ratio = longest as f32 / max_dim as f32;
            let nw = ((w as f32) / ratio).round().max(1.0) as u32;
            let nh = ((h as f32) / ratio).round().max(1.0) as u32;
            let resized = image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle);
            let sx = w as f32 / nw as f32;
            let sy = h as f32 / nh as f32;
            (resized, sx, sy)
        } else {
            (img, 1.0, 1.0)
        };
        let (sw, sh) = src.dimensions();
        let mut bgra = Vec::with_capacity((sw * sh * 4) as usize);
        for px in src.pixels() {
            let [r, g, b, a] = px.0;
            bgra.extend_from_slice(&[b, g, r, a]);
        }
        let buffer = CryptographicBuffer::CreateFromByteArray(&bgra)
            .map_err(|e| format!("WinRT CryptographicBuffer 失败: {e}"))?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            sw as i32,
            sh as i32,
        )
        .map_err(|e| format!("WinRT SoftwareBitmap 失败: {e}"))?;
        let async_op = engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| format!("Windows OCR 启动失败: {e}"))?;
        let ocr = async_op
            .get()
            .map_err(|e| format!("Windows OCR 识别失败: {e}"))?;
        let lines = ocr
            .Lines()
            .map_err(|e| format!("Windows OCR 结果读取失败: {e}"))?;
        let mut words = Vec::new();
        let line_count = lines.Size().unwrap_or(0);
        for i in 0..line_count {
            let Ok(line) = lines.GetAt(i) else { continue };
            let Ok(line_words) = line.Words() else { continue };
            let count = line_words.Size().unwrap_or(0);
            for j in 0..count {
                let Ok(word) = line_words.GetAt(j) else { continue };
                let text = word.Text().map(|h| h.to_string()).unwrap_or_default();
                let Ok(rect) = word.BoundingRect() else { continue };
                if rect.X < 0.0 || rect.Y < 0.0 || rect.Width <= 0.0 || rect.Height <= 0.0 {
                    continue;
                }
                let x = (rect.X * scale_x).floor().max(0.0) as u32;
                let y = (rect.Y * scale_y).floor().max(0.0) as u32;
                // 外扩 1px 吸收缩放误差，避免字符边缘残留。
                let x2 = ((rect.X + rect.Width) * scale_x).ceil().max(0.0) as u32 + 1;
                let y2 = ((rect.Y + rect.Height) * scale_y).ceil().max(0.0) as u32 + 1;
                words.push(OcrWord {
                    text,
                    rect: PixelRect {
                        x,
                        y,
                        w: x2.saturating_sub(x),
                        h: y2.saturating_sub(y),
                    },
                });
            }
        }
        Ok(words)
    })();
    if initialized {
        unsafe { RoUninitialize() };
    }
    result
}

#[cfg(not(windows))]
fn ocr_words(_bytes: &[u8]) -> Result<Vec<OcrWord>, String> {
    Err("当前系统没有图片文字识别引擎（本机 OCR 目前支持 Windows）".to_string())
}

/// 生成给测试用的极简小图（不依赖外部素材）：白底 + 黑色文字不好内置字体，改成黑底
/// 带白色条纹；真正的 OCR 测试只验证无文字图片原样返回 / 不可识别格式返回 unread。
#[cfg(test)]
pub(crate) fn tiny_png(width: u32, height: u32) -> (String, String) {
    let mut img = image::RgbaImage::new(width, height);
    for px in img.pixels_mut() {
        *px = image::Rgba([255, 255, 255, 255]);
    }
    let mut png = std::io::Cursor::new(Vec::new());
    let enc = image::codecs::png::PngEncoder::new(&mut png);
    use image::ImageEncoder as _;
    enc.write_image(img.as_raw(), width, height, image::ExtendedColorType::Rgba8)
        .unwrap();
    ("image/png".to_string(), STANDARD.encode(png.into_inner()))
}

