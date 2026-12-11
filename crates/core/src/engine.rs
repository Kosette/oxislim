use crate::config::{InterlaceMode, OptimizeConfig, OutputMode, StripMode};
use crate::io_safe::{IoSafeError, has_png_magic, resolve_output_path, write_optimized_safely};
use oxipng::{Deflater, Options, StripChunks, ZopfliOptions};
use std::fs;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("不是有效的 PNG 文件（文件头校验失败）")]
    InvalidPngHeader,
    #[error("文件读写失败: {0}")]
    Io(#[from] IoSafeError),
    #[error("oxipng 优化失败: {0}")]
    Oxipng(#[from] oxipng::PngError),
}

/// Lightweight PNG header summary parsed directly from IHDR without decoding pixel data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PngMetadata {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub color_type: &'static str,
    pub interlaced: bool,
    pub is_apng: bool,
}

/// Result of optimizing a single PNG file.
#[derive(Debug, Clone)]
pub struct OptimizeOutcome {
    pub original_size: u64,
    pub optimized_size: u64,
    pub output_path: PathBuf,
    pub already_optimal: bool,
    pub elapsed: Duration,
    pub metadata: Option<PngMetadata>,
}

impl OptimizeOutcome {
    pub fn saved_bytes(&self) -> u64 {
        self.original_size.saturating_sub(self.optimized_size)
    }

    pub fn saved_ratio(&self) -> f64 {
        if self.original_size == 0 {
            0.0
        } else {
            (self.saved_bytes() as f64) / (self.original_size as f64)
        }
    }
}

/// Converts UI `OptimizeConfig` into `oxipng::Options`.
pub fn build_oxipng_options(cfg: &OptimizeConfig) -> Options {
    let mut opts = Options::from_preset(cfg.level.min(6));

    opts.strip = match cfg.strip {
        StripMode::None => StripChunks::None,
        StripMode::Safe => StripChunks::Safe,
        StripMode::All => StripChunks::All,
    };

    opts.interlace = match cfg.interlace {
        InterlaceMode::Keep => None,
        InterlaceMode::Strip => Some(false),
        InterlaceMode::Enable => Some(true),
    };

    opts.optimize_alpha = cfg.optimize_alpha;
    opts.bit_depth_reduction = cfg.bit_depth_reduction;
    opts.color_type_reduction = cfg.color_type_reduction;
    opts.palette_reduction = cfg.palette_reduction;
    opts.grayscale_reduction = cfg.grayscale_reduction;
    opts.fast_evaluation = cfg.fast_evaluation;

    if cfg.use_zopfli {
        let iters = u64::from(cfg.zopfli_iterations.max(1));
        opts.deflater = Deflater::Zopfli(ZopfliOptions {
            iteration_count: NonZeroU64::new(iters).unwrap_or(NonZeroU64::MIN),
            ..Default::default()
        });
    }

    // We handle size comparison & atomic replacement ourselves for overwrite safety.
    opts.force = false;
    opts
}

/// Parses basic PNG metadata directly from the IHDR chunk (and checks for `acTL` APNG chunk).
pub fn inspect_png_metadata(bytes: &[u8]) -> Option<PngMetadata> {
    if !has_png_magic(bytes) || bytes.len() < 33 {
        return None;
    }
    // First chunk must be IHDR (length=13 at offset 8..12, type at 12..16, data at 16..29).
    if &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    let bit_depth = bytes[24];
    let color_type = match bytes[25] {
        0 => "灰度",
        2 => "RGB",
        3 => "索引调色板",
        4 => "灰度+Alpha",
        6 => "RGBA",
        _ => "未知",
    };
    let interlaced = bytes[28] != 0;

    // Quickly scan early chunk headers for `acTL` to detect APNG without scanning IDAT payloads.
    let mut is_apng = false;
    let mut cursor = 8usize;
    let mut inspected_chunks = 0usize;
    while cursor + 12 <= bytes.len() && inspected_chunks < 24 {
        let len = u32::from_be_bytes([
            bytes[cursor],
            bytes[cursor + 1],
            bytes[cursor + 2],
            bytes[cursor + 3],
        ]) as usize;
        let chunk_type = &bytes[cursor + 4..cursor + 8];
        if chunk_type == b"acTL" {
            is_apng = true;
            break;
        }
        if chunk_type == b"IDAT" || chunk_type == b"IEND" {
            break;
        }
        cursor = cursor.saturating_add(12).saturating_add(len);
        inspected_chunks += 1;
    }

    Some(PngMetadata {
        width,
        height,
        bit_depth,
        color_type,
        interlaced,
        is_apng,
    })
}

/// Optimizes a single PNG file on disk using `oxipng::optimize_from_memory` and writes output safely.
///
/// Designed to run inside a shared `rayon::ThreadPool` so both batch file parallelism and
/// `oxipng`'s internal filter/deflate parallelism cooperate via work-stealing without oversubscription.
pub fn optimize_file(
    src: &Path,
    root_dir: Option<&Path>,
    cfg: &OptimizeConfig,
) -> Result<OptimizeOutcome, EngineError> {
    let start = Instant::now();

    let input_bytes = fs::read(src).map_err(IoSafeError::ReadFailed)?;
    let original_size = input_bytes.len() as u64;

    if !has_png_magic(&input_bytes) {
        return Err(EngineError::InvalidPngHeader);
    }

    let metadata = inspect_png_metadata(&input_bytes);
    let output_path = resolve_output_path(src, root_dir, cfg)?;
    let oxipng_opts = build_oxipng_options(cfg);

    let optimized_bytes = oxipng::optimize_from_memory(&input_bytes, &oxipng_opts)?;
    let optimized_size = optimized_bytes.len() as u64;

    // Release input buffer early when not needed for fallback copy.
    if optimized_size < original_size {
        drop(input_bytes);
        write_optimized_safely(src, &output_path, &optimized_bytes, cfg)?;
        Ok(OptimizeOutcome {
            original_size,
            optimized_size,
            output_path,
            already_optimal: false,
            elapsed: start.elapsed(),
            metadata,
        })
    } else {
        // Output did not shrink: never overwrite original; for Suffix/Directory modes, copy original bytes.
        if cfg.output_mode != OutputMode::Overwrite && output_path != src {
            write_optimized_safely(src, &output_path, &input_bytes, cfg)?;
        }
        Ok(OptimizeOutcome {
            original_size,
            optimized_size: original_size,
            output_path,
            already_optimal: true,
            elapsed: start.elapsed(),
            metadata,
        })
    }
}
