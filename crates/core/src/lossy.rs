use crate::config::{LossyConfig, StripMode};
use crate::engine::DEFAULT_MAX_DECOMPRESSED_BYTES;
use png::{BitDepth, ColorType, Compression, Decoder, Encoder, Info, Limits, Transformations};
use std::borrow::Cow;
use std::io::Cursor;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LossyError {
    #[error("PNG 解码失败: {0}")]
    Decode(#[from] png::DecodingError),
    #[error("PNG 编码失败: {0}")]
    Encode(#[from] png::EncodingError),
    #[error("图像尺寸过大（超过安全解压内存上限）")]
    ImageTooLarge,
    #[error("不支持的 PNG 像素格式: {0:?}")]
    UnsupportedColorType(ColorType),
    #[error("有损量化失败: {0}")]
    Quantize(#[from] imagequant::Error),
}

/// Outcome of the `imagequant` palette-quantization pass before `oxipng` lossless refinement.
#[derive(Debug)]
pub enum QuantizeOutcome {
    Quantized {
        png_bytes: Vec<u8>,
        palette_colors: u16,
        quality_score: Option<u8>,
    },
    /// Quantization could not meet `LossyConfig::min_quality`; caller should fall back to lossless.
    SkippedQualityTooLow,
}

/// Decodes a static PNG into 8-bit RGBA, quantizes it to an indexed palette with full alpha (`tRNS`)
/// via `imagequant`, and re-encodes it into an indexed PNG ready for `oxipng` post-optimization.
pub fn quantize_png_to_indexed(
    input_bytes: &[u8],
    lossy: &LossyConfig,
    strip: StripMode,
) -> Result<QuantizeOutcome, LossyError> {
    let limits = Limits {
        bytes: DEFAULT_MAX_DECOMPRESSED_BYTES,
    };
    let mut decoder = Decoder::new_with_limits(Cursor::new(input_bytes), limits);
    decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);

    let mut reader = decoder.read_info()?;
    let output_buf_size = reader
        .output_buffer_size()
        .ok_or(LossyError::ImageTooLarge)?;
    if output_buf_size > DEFAULT_MAX_DECOMPRESSED_BYTES {
        return Err(LossyError::ImageTooLarge);
    }

    let mut raw = vec![0u8; output_buf_size];
    let frame_info = reader.next_frame(&mut raw)?;
    let frame_bytes = &raw[..frame_info.buffer_size()];

    let width = frame_info.width as usize;
    let height = frame_info.height as usize;
    let pixel_count = width.checked_mul(height).ok_or(LossyError::ImageTooLarge)?;
    let rgba_bytes = pixel_count
        .checked_mul(4)
        .ok_or(LossyError::ImageTooLarge)?;
    if pixel_count == 0 || rgba_bytes > DEFAULT_MAX_DECOMPRESSED_BYTES {
        return Err(LossyError::ImageTooLarge);
    }

    let rgba_pixels = to_rgba_pixels(frame_bytes, frame_info.color_type, pixel_count)?;

    let src_info = reader.info();
    let gamma = src_info
        .source_gamma
        .map(|g| f64::from(g.into_value()))
        .filter(|g| g.is_finite() && *g > 0.0 && *g <= 1.0)
        .unwrap_or(0.0);

    let mut attr = imagequant::new();
    let speed = i32::from(lossy.speed.clamp(1, 10));
    let max_colors = u32::from(lossy.max_colors.clamp(2, 256));
    let max_q = lossy.max_quality.min(100);
    let min_q = if lossy.fallback_to_lossless {
        lossy.min_quality.min(max_q)
    } else {
        0
    };

    attr.set_speed(speed)?;
    attr.set_max_colors(max_colors)?;
    attr.set_quality(min_q, max_q)?;

    let mut img = attr.new_image(rgba_pixels, width, height, gamma)?;
    let mut res = match attr.quantize(&mut img) {
        Ok(res) => res,
        Err(imagequant::Error::QualityTooLow) => return Ok(QuantizeOutcome::SkippedQualityTooLow),
        Err(err) => return Err(LossyError::Quantize(err)),
    };

    let dither = f32::from(lossy.dithering.min(100)) / 100.0;
    res.set_dithering_level(dither)?;

    let (palette, indexed_pixels) = res.remapped(&mut img)?;
    let quality_score = res.quantization_quality();
    let palette_colors = palette.len().min(256) as u16;

    // Build PLTE (RGB triplets) and trimmed tRNS (alpha entries up to last non-opaque color).
    let mut plte = Vec::with_capacity(palette.len() * 3);
    for c in &palette {
        plte.push(c.r);
        plte.push(c.g);
        plte.push(c.b);
    }

    let last_transparent_idx = palette.iter().rposition(|c| c.a < 255);
    let trns =
        last_transparent_idx.map(|last| palette[..=last].iter().map(|c| c.a).collect::<Vec<u8>>());

    // Re-encode to an indexed PNG with fast compression; oxipng will perform optimal deflate & bit-depth reduction next.
    let mut out_info = Info::with_size(frame_info.width, frame_info.height);
    out_info.color_type = ColorType::Indexed;
    out_info.bit_depth = BitDepth::Eight;
    out_info.palette = Some(Cow::Owned(plte));
    if let Some(trns_bytes) = trns {
        out_info.trns = Some(Cow::Owned(trns_bytes));
    }

    // Preserve rendering-critical color & DPI metadata unless StripMode::All is requested.
    if strip != StripMode::All {
        out_info.pixel_dims = src_info.pixel_dims;
        if let Some(srgb) = src_info.srgb {
            out_info.srgb = Some(srgb);
            out_info.source_gamma = src_info.source_gamma;
            out_info.source_chromaticities = src_info.source_chromaticities;
        } else {
            out_info.icc_profile = src_info.icc_profile.clone();
            out_info.source_gamma = src_info.source_gamma;
            out_info.source_chromaticities = src_info.source_chromaticities;
        }
    }

    let mut encoded = Vec::with_capacity(indexed_pixels.len() / 2 + 1024);
    {
        let mut encoder = Encoder::with_info(&mut encoded, out_info)?;
        encoder.set_compression(Compression::Fast);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&indexed_pixels)?;
    }

    Ok(QuantizeOutcome::Quantized {
        png_bytes: encoded,
        palette_colors,
        quality_score,
    })
}

fn to_rgba_pixels(
    src: &[u8],
    color_type: ColorType,
    pixel_count: usize,
) -> Result<Vec<imagequant::RGBA>, LossyError> {
    let mut out = Vec::with_capacity(pixel_count);
    match color_type {
        ColorType::Rgba => {
            if src.len() < pixel_count * 4 {
                return Err(LossyError::ImageTooLarge);
            }
            for &[r, g, b, a] in src[..pixel_count * 4].as_chunks::<4>().0 {
                out.push(imagequant::RGBA::new(r, g, b, a));
            }
        }
        ColorType::Rgb => {
            if src.len() < pixel_count * 3 {
                return Err(LossyError::ImageTooLarge);
            }
            for &[r, g, b] in src[..pixel_count * 3].as_chunks::<3>().0 {
                out.push(imagequant::RGBA::new(r, g, b, 255));
            }
        }
        ColorType::GrayscaleAlpha => {
            if src.len() < pixel_count * 2 {
                return Err(LossyError::ImageTooLarge);
            }
            for &[g, a] in src[..pixel_count * 2].as_chunks::<2>().0 {
                out.push(imagequant::RGBA::new(g, g, g, a));
            }
        }
        ColorType::Grayscale => {
            if src.len() < pixel_count {
                return Err(LossyError::ImageTooLarge);
            }
            for &g in &src[..pixel_count] {
                out.push(imagequant::RGBA::new(g, g, g, 255));
            }
        }
        other => return Err(LossyError::UnsupportedColorType(other)),
    }
    Ok(out)
}
